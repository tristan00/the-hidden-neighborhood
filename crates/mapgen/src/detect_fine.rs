//! Fine back-yard objects from the 15 cm MassGIS leaf-off orthophoto ([`crate::ortho`]), by classical
//! computer vision (no learned models), registered onto the map with [`crate::detect`]'s code for NAIP
//! (the whole-photo shift that puts roofs under the OSM footprints, then a per-building roof-lean mask).
//! Two settings differ for the leaf-off photo: "not roof" is NDVI above -0.04 (dormant lawn and litter sit
//! near zero, roofs well below), and roofs may lean up to 3.5 m.
//!
//! What 15 cm adds over NAIP's 30 cm: car-sized rectangles (cars in driveways and on streets), timber-edged
//! raised beds (about 1 x 2 m: 7 x 13 pixels instead of 3 x 7), trampolines with their mat and pad, play-set
//! pads, hot tubs, sheds with their cast shadow, and sharper outlines for patios, decks and driveways. Leaf-off
//! spring imagery also shows the ground under deciduous trees.
//!
//! The leaf-off spring photo has its own colours: lawns are only starting to green, leaf litter is tan, and
//! most built things have a *negative* vegetation index on the colour-infrared layer (NDVI here is roughly
//! -0.25 for pool covers and trampoline mats, -0.1 for paving, 0 for soil and litter, +0.2 for green lawn).
//! Everything is judged against a **local background**: the mean colour of the yard in a square annulus
//! 2.5 to 6 m round each pixel (the object itself left out), with buildings and ways left out and a second
//! pass that drops outliers; cars use the same over paving only. So a bed is "darker and browner than the
//! lawn round it", not "brown". Raised objects (sheds, hot tubs, greenhouses, decks) must cast a shadow on
//! the side the sun throws shadows to, which is measured from the houses ([`FineDetections::shadow_dir`]);
//! dark pieces that reach a building on its shadow side are taken for its shadow.
//!
//! Detectors run in a fixed order and each claims its pixels, so one patch of photo is one object:
//! cars, trampolines, covered pools, hot tubs, sheds/garages, greenhouses, play sets, raised beds,
//! woodpiles, decks, patios and driveways, garden beds.
//!
//! [`merge`] combines the result with the NAIP detection: the fine outline wins where both see the same
//! object, NAIP keeps what only it sees (pools open in summer, beds green in summer).
//!
//! Hand-check numbers (precision/recall per kind on the two Massachusetts fixtures) are in
//! `docs/maps/ortho_notes.md`.

use crate::aerial::Aerial;
use crate::detect::{dist_poly, hull, inside, lean_mask_upto, local_std, min_rect, ndvi, register_veg, simplify, Raster};
use sim::map::{AreaKind, Lot, MapData, Source, Vec2, YardKind, YardObject};

/// What the fine photo shows.
#[derive(Clone, Debug)]
pub struct FineDetections {
    /// Yard objects with real outlines in map metres, `source: Source::Aerial`.
    pub objects: Vec<YardObject>,
    /// Outbuildings the map does not have: (footprint, is_garage).
    pub outbuildings: Vec<(Vec<Vec2>, bool)>,
    /// Registration shift of the photo onto the map, metres (east, north), as `detect::ClassMap::shift_m`.
    pub shift_m: (f64, f64),
    /// The same shift in photo pixels: map pixel (c, r) shows photo pixel (c + dx, r + dy).
    pub shift_px: (i64, i64),
    /// Unit vector (east, north) along which shadows fall in this photo.
    pub shadow_dir: (f64, f64),
    pub m_per_px: f64,
}

// ---------- small raster tools ----------

/// Dilate a mask by a (2k+1)^2 square (separable running counts).
fn grow(m: &[bool], w: usize, h: usize, k: usize) -> Vec<bool> {
    if k == 0 {
        return m.to_vec();
    }
    let mut tmp = vec![false; w * h];
    for r in 0..h {
        let row = &m[r * w..(r + 1) * w];
        let mut cnt = 0i32;
        for c in 0..(k.min(w)) {
            cnt += row[c] as i32;
        }
        for c in 0..w {
            if c + k < w {
                cnt += row[c + k] as i32;
            }
            if c > k {
                cnt -= row[c - k - 1] as i32;
            }
            tmp[r * w + c] = cnt > 0;
        }
    }
    let mut out = vec![false; w * h];
    for c in 0..w {
        let mut cnt = 0i32;
        for r in 0..(k.min(h)) {
            cnt += tmp[r * w + c] as i32;
        }
        for r in 0..h {
            if r + k < h {
                cnt += tmp[(r + k) * w + c] as i32;
            }
            if r > k {
                cnt -= tmp[(r - k - 1) * w + c] as i32;
            }
            out[r * w + c] = cnt > 0;
        }
    }
    out
}

fn shrink(m: &[bool], w: usize, h: usize, k: usize) -> Vec<bool> {
    let inv: Vec<bool> = m.iter().map(|&v| !v).collect();
    grow(&inv, w, h, k).into_iter().map(|v| !v).collect()
}

/// Morphological opening: removes everything narrower than about 2k+1 pixels.
fn open(m: &[bool], w: usize, h: usize, k: usize) -> Vec<bool> {
    grow(&shrink(m, w, h, k), w, h, k)
}

/// Morphological closing: fills gaps narrower than about 2k+1 pixels.
fn close(m: &[bool], w: usize, h: usize, k: usize) -> Vec<bool> {
    shrink(&grow(m, w, h, k), w, h, k)
}

/// 8-connected pieces of a mask with at least `min_px` pixels, in scan order, pixels sorted.
fn blobs(m: &[bool], w: usize, h: usize, min_px: usize) -> Vec<Vec<usize>> {
    let mut seen = vec![false; w * h];
    let mut out = Vec::new();
    let mut stack = Vec::new();
    for s in 0..w * h {
        if seen[s] || !m[s] {
            continue;
        }
        seen[s] = true;
        stack.push(s);
        let mut px = Vec::new();
        while let Some(i) = stack.pop() {
            px.push(i);
            let (c, r) = ((i % w) as i64, (i / w) as i64);
            for dy in -1..=1i64 {
                for dx in -1..=1i64 {
                    let (cc, rr) = (c + dx, r + dy);
                    if cc < 0 || rr < 0 || cc as usize >= w || rr as usize >= h {
                        continue;
                    }
                    let j = rr as usize * w + cc as usize;
                    if !seen[j] && m[j] {
                        seen[j] = true;
                        stack.push(j);
                    }
                }
            }
        }
        if px.len() >= min_px {
            px.sort_unstable();
            out.push(px);
        }
    }
    out
}

fn centroid(p: &[Vec2]) -> Vec2 {
    let n = p.len().max(1) as f32;
    Vec2::new(p.iter().map(|q| q.x).sum::<f32>() / n, p.iter().map(|q| q.y).sum::<f32>() / n)
}

/// Shape of a blob in map metres.
#[derive(Clone, Debug)]
struct Geo {
    area: f64,
    centre: Vec2,
    /// Minimum-area rectangle corners, its short and long sides.
    rect: Vec<(f64, f64)>,
    short: f64,
    long: f64,
    /// Unit vector along the long side.
    axis: (f64, f64),
    /// Blob area over rectangle area.
    fill: f64,
    hull: Vec<(f64, f64)>,
}

impl Geo {
    fn aspect(&self) -> f64 {
        self.long / self.short.max(1e-6)
    }
    /// Area over the area of the circle through the rectangle's long side.
    fn roundness(&self) -> f64 {
        self.area / (std::f64::consts::PI * (self.long / 2.0).powi(2)).max(1e-9)
    }
    fn rect_v(&self, size: f64) -> Vec<Vec2> {
        self.rect.iter().map(|&(x, y)| Vec2::new(x.clamp(0.0, size) as f32, y.clamp(0.0, size) as f32)).collect()
    }
    /// The rectangle when the blob fills it, else the simplified hull.
    fn outline(&self, size: f64) -> Vec<Vec2> {
        let src = if self.fill >= 0.75 { self.rect.clone() } else { simplify(self.hull.clone(), 16) };
        src.iter().map(|&(x, y)| Vec2::new(x.clamp(0.0, size) as f32, y.clamp(0.0, size) as f32)).collect()
    }
}

/// Rectangle centred on `c` with long axis `u`, sides `long` x `short`.
fn rect_at(c: (f64, f64), u: (f64, f64), long: f64, short: f64) -> Vec<(f64, f64)> {
    let v = (-u.1, u.0);
    let (a, b) = (long / 2.0, short / 2.0);
    [(-a, -b), (a, -b), (a, b), (-a, b)].iter().map(|&(s, t)| (c.0 + u.0 * s + v.0 * t, c.1 + u.1 * s + v.1 * t)).collect()
}

fn to_v(p: &[(f64, f64)], size: f64) -> Vec<Vec2> {
    p.iter().map(|&(x, y)| Vec2::new(x.clamp(0.0, size) as f32, y.clamp(0.0, size) as f32)).collect()
}

// ---------- the photo, registered, with its features ----------

struct Ctx<'a> {
    m: &'a MapData,
    a: Aerial,
    w: usize,
    h: usize,
    mpp: f64,
    size: f64,
    br: Vec<f32>,
    ndvi: Vec<f32>,
    tex: Vec<f32>,
    /// Local yard background colour (buildings and ways left out), over about 5 m.
    bg: [Vec<f32>; 3],
    /// Local paving background colour (low-saturation, non-vegetation pixels), over about 7 m.
    pave_bg: [Vec<f32>; 3],
    bld: Vec<bool>,
    /// The footprints alone (no roof-lean margin).
    foot: Vec<bool>,
    way: Vec<bool>,
    /// Index of the residential lot holding the pixel, or -1.
    lot: Vec<i32>,
    taken: Vec<bool>,
    shadow: (f64, f64),
    dbg: Option<Vec2>,
}

/// NDVI above which a pixel is not roof in the leaf-off photo (registration and roof-lean masks).
const ROOF_NDVI: f32 = -0.04;
/// Largest roof lean tried per building, metres: the 2025 flights lean tall roofs further than NAIP.
const LEAN_M: f64 = 3.5;

/// Background radius for yard objects, metres (a play-set pad or trampoline must be well under half the window).
const BG_M: f64 = 6.0;
/// Inner half-side of the background annulus (the object itself is left out), metres.
const BG_IN_M: f64 = 2.5;
/// Background radius for cars on paving, metres.
const PAVE_BG_M: f64 = 5.0;
const PAVE_BG_IN_M: f64 = 2.6;

/// Sum of `v` over the (2k+1)^2 window round every pixel (clipped at the edges), via a summed-area table.
fn box_sum(v: &[f32], w: usize, h: usize, k: usize) -> Vec<f32> {
    let mut s = vec![0f64; (w + 1) * (h + 1)];
    for r in 0..h {
        let mut row = 0f64;
        for c in 0..w {
            row += v[r * w + c] as f64;
            s[(r + 1) * (w + 1) + c + 1] = s[r * (w + 1) + c + 1] + row;
        }
    }
    let mut out = vec![0f32; w * h];
    for r in 0..h {
        let (r0, r1) = (r.saturating_sub(k), (r + k + 1).min(h));
        for c in 0..w {
            let (c0, c1) = (c.saturating_sub(k), (c + k + 1).min(w));
            out[r * w + c] = (s[r1 * (w + 1) + c1] - s[r0 * (w + 1) + c1] - s[r1 * (w + 1) + c0] + s[r0 * (w + 1) + c0]) as f32;
        }
    }
    out
}

/// Mean colour of the `keep` pixels in a square annulus round every pixel (outer half-side `k_out`, inner
/// `k_in` pixels): the ground round an object without the object itself. Where the annulus keeps nothing,
/// the full square is used, and failing that the pixel itself.
fn masked_mean(a: &Aerial, keep: &[bool], k_out: usize, k_in: usize) -> [Vec<f32>; 3] {
    let (w, h) = (a.w, a.h);
    let n = w * h;
    let wgt: Vec<f32> = keep.iter().map(|&k| k as u8 as f32).collect();
    let (wo, wi) = (box_sum(&wgt, w, h, k_out), box_sum(&wgt, w, h, k_in));
    [0, 1, 2].map(|ch| {
        let v: Vec<f32> = (0..n).map(|i| a.rgb[i * 3 + ch] as f32 * wgt[i]).collect();
        let (so, si) = (box_sum(&v, w, h, k_out), box_sum(&v, w, h, k_in));
        (0..n)
            .map(|i| {
                let (cnt, sum) = (wo[i] - wi[i], so[i] - si[i]);
                if cnt > 4.0 {
                    sum / cnt
                } else if wo[i] > 0.5 {
                    so[i] / wo[i]
                } else {
                    a.rgb[i * 3 + ch] as f32
                }
            })
            .collect()
    })
}

/// [`masked_mean`] twice: the second pass leaves out pixels more than `tol` (summed over the channels)
/// from the first, so parked cars and other objects in the annulus do not pull the background.
fn robust_mean(a: &Aerial, keep: &[bool], k_out: usize, k_in: usize, tol: f32) -> [Vec<f32>; 3] {
    let first = masked_mean(a, keep, k_out, k_in);
    let keep2: Vec<bool> = (0..a.w * a.h)
        .map(|i| keep[i] && (0..3).map(|ch| (a.rgb[i * 3 + ch] as f32 - first[ch][i]).abs()).sum::<f32>() < tol)
        .collect();
    let second = masked_mean(a, &keep2, k_out, k_in);
    let wgt: Vec<f32> = keep2.iter().map(|&k| k as u8 as f32).collect();
    let wb = box_sum(&wgt, a.w, a.h, k_out);
    let mut out = second;
    for ch in 0..3 {
        for i in 0..a.w * a.h {
            if wb[i] < 4.0 {
                out[ch][i] = first[ch][i];
            }
        }
    }
    out
}

impl<'a> Ctx<'a> {
    fn new(photo: &Aerial, m: &'a MapData) -> (Ctx<'a>, (i64, i64)) {
        // Leaf-off spring: dormant lawn and leaf litter have an NDVI near zero and roofs a clearly negative
        // one, so "not roof" is NDVI above -0.04 here (NAIP in summer uses 0.12).
        let (a, shift) = register_veg(photo, m, ROOF_NDVI);
        let (w, h) = (a.w, a.h);
        let n = w * h;
        let mpp = a.m_per_px();
        let size = a.size;
        let rs = Raster { w, h, mpp, size };
        let nir = a.has_nir();
        let nd: Vec<f32> = (0..n).map(|i| ndvi(&a, i, nir)).collect();
        let veg: Vec<bool> = nd.iter().map(|&v| v > ROOF_NDVI).collect();
        let mut bld = vec![false; n];
        let mut foot = vec![false; n];
        for b in m.buildings.iter().filter(|b| b.footprint.len() >= 3) {
            rs.fill_poly(&mut foot, &b.footprint, 0.0);
        }
        for b in &m.buildings {
            lean_mask_upto(&rs, &mut bld, &b.footprint, &veg, LEAN_M);
        }
        let mut way = vec![false; n];
        for ways in [&m.roads, &m.alleys, &m.paths, &m.railways] {
            for wy in ways.iter() {
                rs.fill_way(&mut way, &wy.points, wy.width / 2.0 + 0.3);
            }
        }
        for ar in m.areas.iter().filter(|a| a.kind == AreaKind::Water) {
            rs.fill_poly(&mut way, &ar.polygon, 0.0);
        }
        let mut lot = vec![-1i32; n];
        for (li, l) in m.lots.iter().enumerate().filter(|(_, l)| l.residential) {
            let (lo, hi) = sim::map::bbox(&l.outline);
            let (c0, c1, r0, r1) = rs.span(lo, hi, mpp);
            for r in r0..r1 {
                for c in c0..c1 {
                    if lot[r * w + c] < 0 && inside(rs.pt(c, r), &l.outline) {
                        lot[r * w + c] = li as i32;
                    }
                }
            }
        }
        let br: Vec<f32> = (0..n).map(|i| (a.rgb[i * 3] as f32 + a.rgb[i * 3 + 1] as f32 + a.rgb[i * 3 + 2] as f32) / 3.0).collect();
        let tex = local_std(&br, w, h, 2);
        let yard: Vec<bool> = (0..n).map(|i| !bld[i] && !way[i] && br[i] > 2.0).collect();
        let bg = robust_mean(&a, &yard, (BG_M / mpp).round() as usize, (BG_IN_M / mpp).round() as usize, 90.0);
        let pave: Vec<bool> = (0..n)
            .map(|i| {
                let p = &a.rgb[i * 3..i * 3 + 3];
                let sat = *p.iter().max().unwrap() as i32 - *p.iter().min().unwrap() as i32;
                // Ways, and grey ground with a negative vegetation index (not tan leaf litter or dormant lawn).
                !bld[i] && br[i] > 40.0 && (way[i] || (sat < 32 && nd[i] < -0.02 && (p[0] as i32 - p[2] as i32) < 15))
            })
            .collect();
        let pave_bg = robust_mean(&a, &pave, (PAVE_BG_M / mpp).round() as usize, (PAVE_BG_IN_M / mpp).round() as usize, 75.0);
        let dbg = std::env::var("FINE_DEBUG").ok().and_then(|s| {
            let (x, y) = s.split_once(',')?;
            Some(Vec2::new(x.trim().parse().ok()?, y.trim().parse().ok()?))
        });
        let mut cx = Ctx { m, a, w, h, mpp, size, br, ndvi: nd, tex, bg, pave_bg, bld, foot, way, lot, taken: vec![false; n], shadow: (0.0, 1.0), dbg };
        cx.shadow = cx.shadow_direction();
        if let Some(p) = cx.dbg {
            if let Some(i) = cx.px_of(p.x as f64, p.y as f64) {
                eprintln!(
                    "pixel at ({:.1}, {:.1}): rgb {:?} br {:.0} ndvi {:.3} tex {:.1} bg {:.0} pave_bg {:.0} cd {:.0} cd_pave {:.0} foot {} bld {} way {} lot {}",
                    p.x, p.y, cx.rgb(i), cx.br[i], cx.ndvi[i], cx.tex[i], cx.bg_br(i), cx.pave_br(i), cx.cd(i), cx.cd_pave(i), cx.foot[i], cx.bld[i], cx.way[i], cx.lot[i]
                );
            }
        }
        (cx, shift)
    }

    /// Tuning aid: with `FINE_DEBUG=x,y` (map metres) set, say why pieces near that point were dropped.
    fn note(&self, at: Vec2, what: &str, why: impl FnOnce() -> String) {
        if let Some(p) = self.dbg {
            if (p.x - at.x).hypot(p.y - at.y) < 4.0 {
                eprintln!("{what} at ({:.1}, {:.1}): {}", at.x, at.y, why());
            }
        }
    }

    fn rgb(&self, i: usize) -> [f32; 3] {
        [self.a.rgb[i * 3] as f32, self.a.rgb[i * 3 + 1] as f32, self.a.rgb[i * 3 + 2] as f32]
    }
    fn sat(&self, i: usize) -> f32 {
        let p = self.rgb(i);
        p[0].max(p[1]).max(p[2]) - p[0].min(p[1]).min(p[2])
    }
    fn bg_br(&self, i: usize) -> f32 {
        (self.bg[0][i] + self.bg[1][i] + self.bg[2][i]) / 3.0
    }
    /// Colour distance to the yard background (sum of absolute channel differences).
    fn cd(&self, i: usize) -> f32 {
        let p = self.rgb(i);
        (0..3).map(|k| (p[k] - self.bg[k][i]).abs()).sum()
    }
    fn cd_pave(&self, i: usize) -> f32 {
        let p = self.rgb(i);
        (0..3).map(|k| (p[k] - self.pave_bg[k][i]).abs()).sum()
    }
    fn pave_br(&self, i: usize) -> f32 {
        (self.pave_bg[0][i] + self.pave_bg[1][i] + self.pave_bg[2][i]) / 3.0
    }
    fn pt(&self, i: usize) -> Vec2 {
        let (c, r) = (i % self.w, i / self.w);
        Vec2::new(((c as f64 + 0.5) * self.mpp) as f32, (self.size - (r as f64 + 0.5) * self.mpp) as f32)
    }
    fn px_of(&self, x: f64, y: f64) -> Option<usize> {
        let (c, r) = (x / self.mpp, (self.size - y) / self.mpp);
        (c >= 0.0 && r >= 0.0 && (c as usize) < self.w && (r as usize) < self.h).then(|| r as usize * self.w + c as usize)
    }
    /// Grey ground with a negative vegetation index: paving, not tan leaf litter or dormant lawn.
    fn paved(&self, i: usize) -> bool {
        let p = self.rgb(i);
        !self.bld[i] && self.ndvi[i] < -0.02 && p[0] - p[2] < 15.0 && self.sat(i) < 32.0 && self.br[i] > 40.0
    }

    /// A pixel open to yard detectors: in a home's lot, not building, way or already claimed.
    fn yard(&self, i: usize) -> bool {
        self.lot[i] >= 0 && !self.bld[i] && !self.way[i] && !self.taken[i] && self.br[i] > 2.0
    }

    fn geo(&self, px: &[usize]) -> Geo {
        let half = self.mpp / 2.0;
        let mut pts = Vec::with_capacity(px.len() * 4);
        let (mut sx, mut sy) = (0.0, 0.0);
        for &i in px {
            let q = self.pt(i);
            let (x, y) = (q.x as f64, q.y as f64);
            sx += x;
            sy += y;
            pts.extend_from_slice(&[(x - half, y - half), (x + half, y - half), (x + half, y + half), (x - half, y + half)]);
        }
        let n = px.len().max(1) as f64;
        let area = n * self.mpp * self.mpp;
        let hl = hull(pts);
        let (rect, short, long) = min_rect(&hl);
        // Long axis from the rectangle's corners.
        let (e1, e2) = if rect.len() == 4 {
            let d1 = ((rect[1].0 - rect[0].0), (rect[1].1 - rect[0].1));
            let d2 = ((rect[2].0 - rect[1].0), (rect[2].1 - rect[1].1));
            (d1, d2)
        } else {
            ((1.0, 0.0), (0.0, 1.0))
        };
        let (l1, l2) = (e1.0.hypot(e1.1), e2.0.hypot(e2.1));
        let axis = if l1 >= l2 { (e1.0 / l1.max(1e-9), e1.1 / l1.max(1e-9)) } else { (e2.0 / l2.max(1e-9), e2.1 / l2.max(1e-9)) };
        Geo { area, centre: Vec2::new((sx / n) as f32, (sy / n) as f32), fill: area / (short * long).max(1e-9), rect, short, long, axis, hull: hl }
    }

    /// Pixels whose distance from `poly` is in (d0, d1] metres (outside it).
    fn ring(&self, poly: &[Vec2], d0: f32, d1: f32) -> Vec<usize> {
        let rs = Raster { w: self.w, h: self.h, mpp: self.mpp, size: self.size };
        let (lo, hi) = sim::map::bbox(poly);
        let (c0, c1, r0, r1) = rs.span(lo, hi, d1 as f64 + self.mpp);
        let mut out = Vec::new();
        for r in r0..r1 {
            for c in c0..c1 {
                let p = rs.pt(c, r);
                if inside(p, poly) {
                    continue;
                }
                let d = dist_poly(p, poly);
                if d > d0 && d <= d1 {
                    out.push(r * self.w + c);
                }
            }
        }
        out
    }

    /// Pixels inside `poly`.
    fn inner(&self, poly: &[Vec2]) -> Vec<usize> {
        let rs = Raster { w: self.w, h: self.h, mpp: self.mpp, size: self.size };
        let (lo, hi) = sim::map::bbox(poly);
        let (c0, c1, r0, r1) = rs.span(lo, hi, self.mpp);
        let mut out = Vec::new();
        for r in r0..r1 {
            for c in c0..c1 {
                if inside(rs.pt(c, r), poly) {
                    out.push(r * self.w + c);
                }
            }
        }
        out
    }

    fn claim(&mut self, poly: &[Vec2]) {
        for i in self.inner(poly) {
            self.taken[i] = true;
        }
    }

    /// Where shadows fall: the direction (of 16) in which the ground just outside the houses is darkest.
    fn shadow_direction(&self) -> (f64, f64) {
        let mut sum = [0f64; 16];
        let mut cnt = [0usize; 16];
        for b in self.m.buildings.iter().filter(|b| sim::map::signed_area(&b.footprint).abs() >= 40.0) {
            let c = centroid(&b.footprint);
            for (k, (s, n)) in sum.iter_mut().zip(cnt.iter_mut()).enumerate() {
                let t = std::f64::consts::TAU * k as f64 / 16.0;
                let u = (t.cos(), t.sin());
                // Walk out of the building mask, then sample 0.6 to 2.4 m further.
                let mut d = 0.0;
                let mut out_at = None;
                while d < 30.0 {
                    let Some(i) = self.px_of(c.x as f64 + u.0 * d, c.y as f64 + u.1 * d) else { break };
                    if !self.bld[i] {
                        out_at = Some(d);
                        break;
                    }
                    d += self.mpp;
                }
                let Some(d0) = out_at else { continue };
                let mut dd = d0 + 0.6;
                while dd <= d0 + 2.4 {
                    if let Some(i) = self.px_of(c.x as f64 + u.0 * dd, c.y as f64 + u.1 * dd) {
                        if !self.bld[i] {
                            *s += self.br[i] as f64;
                            *n += 1;
                        }
                    }
                    dd += self.mpp;
                }
            }
        }
        let mut best = (f64::MAX, 4usize);
        for k in 0..16 {
            if cnt[k] > 0 {
                let v = sum[k] / cnt[k] as f64;
                if v < best.0 {
                    best = (v, k);
                }
            }
        }
        let t = std::f64::consts::TAU * best.1 as f64 / 16.0;
        (t.cos(), t.sin())
    }

    /// Share of `px` with a building towards the sun within `reach` metres: a dark piece that is mostly
    /// this is the building's shadow, not an object.
    fn in_building_shadow(&self, px: &[usize], reach: f64) -> f64 {
        let (ux, uy) = self.shadow;
        let (mut hit, mut all) = (0usize, 0usize);
        for &i in px.iter().step_by(3) {
            let p = self.pt(i);
            all += 1;
            let mut d = 0.3;
            while d <= reach {
                if let Some(j) = self.px_of(p.x as f64 - ux * d, p.y as f64 - uy * d) {
                    if self.bld[j] {
                        hit += 1;
                        break;
                    }
                }
                d += self.mpp * 2.0;
            }
        }
        hit as f64 / all.max(1) as f64
    }

    /// How much of a dark piece is a building's shadow: the share of it with a building towards the sun
    /// within 8 m, counted only when the piece reaches the building (a shadow starts at the wall).
    fn building_shadow(&self, px: &[usize]) -> f64 {
        if !self.near_mask(px, &self.bld, self.k(1.0) as i64) {
            return 0.0;
        }
        self.in_building_shadow(px, 8.0)
    }

    /// Mean brightness just outside `poly` on the shadow side over the sun side (below 1: it casts a shadow).
    fn shadow_ratio(&self, poly: &[Vec2]) -> f64 {
        let c = centroid(poly);
        let u = self.shadow;
        let ext = poly.iter().map(|p| ((p.x - c.x) as f64 * u.0 + (p.y - c.y) as f64 * u.1).abs()).fold(0.0, f64::max);
        let (mut s, mut ns, mut t, mut nt) = (0.0, 0usize, 0.0, 0usize);
        for i in self.ring(poly, 0.1, 1.0) {
            if self.bld[i] {
                continue;
            }
            let p = self.pt(i);
            let d = (p.x - c.x) as f64 * u.0 + (p.y - c.y) as f64 * u.1;
            if d > ext * 0.4 {
                s += self.br[i] as f64;
                ns += 1;
            } else if d < -ext * 0.4 {
                t += self.br[i] as f64;
                nt += 1;
            }
        }
        if ns == 0 || nt == 0 {
            return 1.0;
        }
        (s / ns as f64) / (t / nt as f64).max(1.0)
    }

    fn lot_of(&self, p: Vec2) -> Option<&'a Lot> {
        let i = self.px_of(p.x as f64, p.y as f64)?;
        let li = self.lot[i];
        (li >= 0).then(|| &self.m.lots[li as usize])
    }

    /// Distance from `p` to the main house of its lot (f32::MAX if none).
    fn to_house(&self, poly: &[Vec2]) -> f32 {
        let c = centroid(poly);
        let Some(lot) = self.lot_of(c) else { return f32::MAX };
        let Some(f) = crate::detect::main_building(self.m, lot) else { return f32::MAX };
        poly.iter().map(|q| dist_poly(*q, f)).fold(f32::MAX, f32::min)
    }

    /// Distance from `p` to its lot's boundary.
    fn to_lot_line(&self, p: Vec2) -> f32 {
        let Some(lot) = self.lot_of(p) else { return f32::MAX };
        let o = &lot.outline;
        (0..o.len()).map(|k| crate::detect::dist_seg(p, o[k], o[(k + 1) % o.len()])).fold(f32::MAX, f32::min)
    }

    /// Pixels of `px` at least `k` pixels inside it (all of the (2k+1)^2 window round them is in `px`).
    fn core(&self, px: &[usize], k: usize) -> Vec<usize> {
        let set: std::collections::BTreeSet<usize> = px.iter().copied().collect();
        let k = k as i64;
        px.iter()
            .copied()
            .filter(|&i| {
                let (c, r) = ((i % self.w) as i64, (i / self.w) as i64);
                (-k..=k).all(|dy| (-k..=k).all(|dx| {
                    let (cc, rr) = (c + dx, r + dy);
                    cc >= 0 && rr >= 0 && set.contains(&(rr as usize * self.w + cc as usize))
                }))
            })
            .collect()
    }

    /// Share of `px` that is building.
    fn share<F: Fn(usize) -> bool>(&self, px: &[usize], f: F) -> f64 {
        if px.is_empty() {
            return 0.0;
        }
        px.iter().filter(|&&i| f(i)).count() as f64 / px.len() as f64
    }
    fn mean<F: Fn(usize) -> f32>(&self, px: &[usize], f: F) -> f32 {
        if px.is_empty() {
            return 0.0;
        }
        px.iter().map(|&i| f(i)).sum::<f32>() / px.len() as f32
    }
    /// The mask grown by `k` pixels touches a building / way pixel.
    fn near_mask(&self, px: &[usize], mask: &[bool], k: i64) -> bool {
        px.iter().any(|&i| {
            let (c, r) = ((i % self.w) as i64, (i / self.w) as i64);
            [(-k, 0), (k, 0), (0, -k), (0, k), (-k, -k), (k, k), (-k, k), (k, -k)].iter().any(|&(dx, dy)| {
                let (cc, rr) = (c + dx, r + dy);
                cc >= 0 && rr >= 0 && (cc as usize) < self.w && (rr as usize) < self.h && mask[rr as usize * self.w + cc as usize]
            })
        })
    }

    fn k(&self, metres: f64) -> usize {
        ((metres / self.mpp).round() as usize).max(1)
    }
    fn min_px(&self, m2: f64) -> usize {
        (m2 / (self.mpp * self.mpp)).ceil() as usize
    }
}

fn obj(kind: YardKind, outline: Vec<Vec2>) -> YardObject {
    YardObject { kind, outline, height_m: kind.default_height_m(), source: Source::Aerial }
}

// ---------- detectors ----------
/// Cars on streets and on driveways: car-sized rectangles that differ from the paving round them.
/// Bright paint, dark paint and coloured paint are looked for separately, so a white car does not merge
/// with its own shadow or with the dark car parked behind it.
fn cars(cx: &mut Ctx) -> Vec<YardObject> {
    let (w, h) = (cx.w, cx.h);
    let n = w * h;
    // Only the footprints themselves are left out (not the roof-lean margin): cars park right by the wall.
    let ok = |i: usize| !cx.foot[i] && cx.ndvi[i] < 0.1 && cx.br[i] > 3.0;
    let bright: Vec<bool> = (0..n).map(|i| ok(i) && cx.br[i] > cx.pave_br(i) + 24.0).collect();
    let dark: Vec<bool> = (0..n).map(|i| ok(i) && cx.br[i] < cx.pave_br(i) - 26.0 && cx.br[i] < 120.0).collect();
    let colour: Vec<bool> = (0..n).map(|i| ok(i) && cx.sat(i) > 30.0 && cx.cd_pave(i) > 50.0).collect();
    // Sidewalks: long bright strips no wider than a car. Tree shadows cut them into car-sized pieces, so
    // pieces of a strip are not cars.
    let light: Vec<bool> = (0..n).map(|i| !cx.foot[i] && cx.ndvi[i] < 0.05 && cx.br[i] > cx.pave_br(i) + 12.0).collect();
    let light = close(&light, w, h, 2);
    let mut strip = vec![false; n];
    for px in blobs(&light, w, h, cx.min_px(8.0)) {
        let g = cx.geo(&px);
        if g.long >= 12.0 && g.area / g.long <= 2.6 {
            for i in px {
                strip[i] = true;
            }
        }
    }
    let mut out: Vec<YardObject> = Vec::new();
    // Last, any of them together: a white car is a bright roof and bonnet split by a dark windscreen.
    let any: Vec<bool> = (0..n).map(|i| bright[i] || dark[i] || colour[i]).collect();
    for (pass, mask) in [("bright", bright), ("colour", colour), ("dark", dark), ("any", any)] {
        // The piece before the opening: a car is an island of its own, a piece of sidewalk or roof edge
        // belongs to something much bigger.
        let raw = close(&mask, w, h, 1);
        let mut label = vec![u32::MAX; n];
        let mut raw_geo: Vec<(f64, f64)> = Vec::new();
        for (k, px) in blobs(&raw, w, h, 1).into_iter().enumerate() {
            let (lo, hi) = px.iter().fold((usize::MAX, 0), |(a, b), &i| (a.min(i % w).min(i / w * 0), b));
            let _ = (lo, hi);
            let g = if px.len() > 20 { let g = cx.geo(&px); (g.long, g.area) } else { (0.0, px.len() as f64 * cx.mpp * cx.mpp) };
            for i in px {
                label[i] = k as u32;
            }
            raw_geo.push(g);
        }
        let mask = open(&raw, w, h, cx.k(0.4));
        for px in blobs(&mask, w, h, cx.min_px(3.5)) {
            let g = cx.geo(&px);
            if g.area > 60.0 {
                cx.note(g.centre, "car", || format!("{pass}: blob of {:.0} m2", g.area));
                continue;
            }
            let own = label[px[px.len() / 2]];
            let (raw_long, raw_area) = raw_geo.get(own as usize).copied().unwrap_or((0.0, 0.0));
            if raw_long > (1.4 * g.long).max(9.0) || raw_area > 2.5 * g.area {
                cx.note(g.centre, "car", || format!("{pass}: part of a bigger piece ({raw_long:.1} m long, {raw_area:.0} m2)"));
                continue;
            }
            let c = (g.centre.x as f64, g.centre.y as f64);
            let mut rects: Vec<Vec<(f64, f64)>> = Vec::new();
            let (s, l) = (g.short, g.long);
            let v = (-g.axis.1, g.axis.0);
            // Car width (or the width of a dark car and its shadow), split into cars along the length.
            let max_w = if pass == "dark" || pass == "any" { 3.4 } else { 2.6 };
            if (1.4..=max_w).contains(&s) && (3.4..=21.0).contains(&l) && g.fill >= 0.6 {
                let k = ((l / 4.9).round() as usize).max(1);
                let seg = l / k as f64;
                if !(3.4..=6.2).contains(&seg) {
                    cx.note(g.centre, "car", || format!("{pass}: segment {seg:.1} m of {l:.1}"));
                    continue;
                }
                // A car and its shadow: keep the 1.9 m on the sun side.
                let (cc, width) = if s > 2.4 {
                    let side = if v.0 * cx.shadow.0 + v.1 * cx.shadow.1 > 0.0 { -1.0 } else { 1.0 };
                    let off = (s - 1.9) / 2.0 * side;
                    ((c.0 + v.0 * off, c.1 + v.1 * off), 1.9)
                } else {
                    (c, s.min(2.1))
                };
                for j in 0..k {
                    let off = (j as f64 + 0.5) * seg - l / 2.0;
                    rects.push(rect_at((cc.0 + g.axis.0 * off, cc.1 + g.axis.1 * off), g.axis, seg - if k > 1 { 0.3 } else { 0.0 }, width));
                }
            } else if (3.5..=4.8).contains(&s) && (4.0..=7.0).contains(&l) && g.fill >= 0.65 {
                // Two cars side by side.
                for side in [-1.0, 1.0] {
                    let off = s / 4.0 * side;
                    rects.push(rect_at((c.0 + v.0 * off, c.1 + v.1 * off), g.axis, l.min(5.4), (s / 2.0).min(2.1)));
                }
            } else {
                cx.note(g.centre, "car", || format!("{pass}: shape {s:.1} x {l:.1} fill {:.2}", g.fill));
            }
            for r in rects {
                let o = to_v(&r, cx.size);
                let oc = centroid(&o);
                if out.iter().any(|q| inside(oc, &q.outline) || inside(centroid(&q.outline), &o) || iou(&q.outline, &o) > 0.25) {
                    continue;
                }
                // It sits on paving (a way, or grey ground with a negative vegetation index).
                let ring = cx.ring(&o, 0.3, 1.5);
                let paved = cx.share(&ring, |i| cx.way[i] || cx.paved(i) || cx.taken[i]);
                let inner = cx.inner(&o);
                let on_bld = cx.share(&inner, |i| cx.foot[i]);
                // And it stands out: most of the rectangle differs from the paving.
                let differs = cx.share(&inner, |i| cx.cd_pave(i) > 45.0);
                // Windows, roof edges and mirrors make a car busy inside; a patch of paving or sidewalk is plain
                // inside (its edges are left out by shrinking the rectangle).
                let (rl, rw) = (r[0].0 - r[1].0, r[0].1 - r[1].1);
                let (ln, wd) = ((rl * rl + rw * rw).sqrt(), {
                    let (a2, b2) = (r[1].0 - r[2].0, r[1].1 - r[2].1);
                    (a2 * a2 + b2 * b2).sqrt()
                });
                let core = to_v(&rect_at((oc.x as f64, oc.y as f64), g.axis, (ln.max(wd) - 0.6).max(0.5), (ln.min(wd) - 0.6).max(0.3)), cx.size);
                let busy = cx.mean(&cx.inner(&core), |i| cx.tex[i]);
                let on_strip = cx.share(&cx.inner(&core), |i| strip[i]);
                let aspect = ln.max(wd) / ln.min(wd).max(0.1);
                if paved < 0.4 || on_bld > 0.15 || differs < 0.55 || busy < if pass == "dark" { 6.0 } else { 10.0 } || !(1.7..=3.6).contains(&aspect) || on_strip > 0.5 {
                    cx.note(oc, "car", || format!("{pass}: paved ring {paved:.2}, on building {on_bld:.2}, differs {differs:.2}, busy {busy:.1}, aspect {aspect:.1}, on a strip {on_strip:.2}"));
                    continue;
                }
                cx.claim(&o);
                out.push(obj(YardKind::Car, o));
            }
        }
    }
    out
}

/// Dark, uniform, man-made pieces in yards (trampoline mats, pool covers, hot-tub lids, play-set pads).
fn dark_mask(cx: &Ctx, contrast: f32) -> Vec<bool> {
    (0..cx.w * cx.h).map(|i| cx.yard(i) && cx.ndvi[i] < 0.0 && cx.br[i] < cx.bg_br(i) - contrast && cx.br[i] < 125.0).collect()
}

fn trampolines(cx: &mut Ctx) -> Vec<YardObject> {
    let (w, h) = (cx.w, cx.h);
    let base: Vec<bool> = dark_mask(cx, 15.0).iter().enumerate().map(|(i, &d)| d && cx.tex[i] < 14.0).collect();
    let mask = open(&close(&base, w, h, 1), w, h, cx.k(0.3));
    let mut out = Vec::new();
    for px in blobs(&mask, w, h, cx.min_px(5.0)) {
        let g = cx.geo(&px);
        if !(6.0..=22.0).contains(&g.area) || g.aspect() > 1.25 || g.roundness() < 0.68 {
            cx.note(g.centre, "trampoline", || format!("area {:.1}, aspect {:.2}, roundness {:.2}", g.area, g.aspect(), g.roundness()));
            continue;
        }
        let nd = cx.mean(&px, |i| cx.ndvi[i]);
        if nd > -0.03 || cx.near_mask(&px, &cx.way, cx.k(0.5) as i64) || cx.near_mask(&px, &cx.bld, cx.k(0.8) as i64) {
            cx.note(g.centre, "trampoline", || format!("ndvi {nd:.2} or by a way or building"));
            continue;
        }
        if cx.building_shadow(&px) > 0.3 {
            cx.note(g.centre, "trampoline", || "in a building's shadow".into());
            continue;
        }
        let r = (g.area / std::f64::consts::PI).sqrt() as f32;
        // The mat is smooth all over.
        let smooth = cx.mean(&cx.inner(&crate::detect::circle(g.centre, r * 0.7, cx.size)), |i| cx.tex[i]);
        // A pad or frame round the mat on most sides: of eight sectors of a ring just outside it, at least
        // five are clearly brighter than the mat (the shadow side need not be).
        let mat = cx.mean(&px, |i| cx.br[i]);
        let mut sec = [(0f32, 0usize); 8];
        for i in cx.ring(&crate::detect::circle(g.centre, r, cx.size), 0.05, 0.6) {
            let p = cx.pt(i);
            let a = ((p.y - g.centre.y) as f64).atan2((p.x - g.centre.x) as f64);
            let k = (((a + std::f64::consts::PI) / std::f64::consts::TAU * 8.0) as usize).min(7);
            sec[k].0 += cx.br[i];
            sec[k].1 += 1;
        }
        let lit = sec.iter().filter(|(s, n)| *n > 0 && s / *n as f32 > mat + 15.0).count();
        if smooth > 6.0 || lit < 5 {
            cx.note(g.centre, "trampoline", || format!("mat texture {smooth:.1}, bright sectors {lit}"));
            continue;
        }
        // The dark piece is the middle of the mat (its rim is lighter, then the pad): the whole trampoline
        // reaches about half a metre further.
        let o = crate::detect::circle(g.centre, r + 0.5, cx.size);
        cx.claim(&o);
        out.push(obj(YardKind::Trampoline, o));
    }
    out
}

/// Covered pools (spring): large, very uniform, strongly non-vegetation pieces in a back yard.
fn covered_pools(cx: &mut Ctx) -> Vec<YardObject> {
    let (w, h) = (cx.w, cx.h);
    let base: Vec<bool> = (0..w * h)
        .map(|i| {
            if !cx.yard(i) || cx.ndvi[i] > -0.06 || cx.tex[i] > 9.0 {
                return false;
            }
            let p = cx.rgb(i);
            // Cover colours: dark, or blue / green tarp.
            cx.br[i] < 115.0 || (p[2] > p[0] + 15.0) || (p[1] > p[0] + 15.0 && cx.ndvi[i] < -0.05)
        })
        .collect();
    let mask = open(&close(&base, w, h, cx.k(0.3)), w, h, cx.k(0.45));
    let mut out = Vec::new();
    for px in blobs(&mask, w, h, cx.min_px(14.0)) {
        let g = cx.geo(&px);
        if !(14.0..=110.0).contains(&g.area) || g.short < 2.8 || g.fill < 0.62 || g.aspect() > 3.0 {
            cx.note(g.centre, "pool", || format!("shape {:.1} x {:.1}, fill {:.2}", g.short, g.long, g.fill));
            continue;
        }
        if cx.near_mask(&px, &cx.way, cx.k(1.0) as i64) || cx.share(&px, |i| cx.tex[i] < 5.0) < 0.6 {
            cx.note(g.centre, "pool", || "by a way, or not smooth".into());
            continue;
        }
        let shaded = cx.building_shadow(&px);
        if shaded > 0.3 {
            cx.note(g.centre, "pool", || format!("{shaded:.2} in a building's shadow"));
            continue;
        }
        let o = g.outline(cx.size);
        // A cover is a thing of its own: the ground round it (coping, paving, lawn) is clearly different,
        // not more of the same surface (a sports court, a flat roof, a shadow).
        let mean: [f32; 3] = [0, 1, 2].map(|k| cx.mean(&px, |i| cx.rgb(i)[k]));
        let ring = cx.ring(&o, 0.3, 1.0);
        let distinct = cx.share(&ring, |i| {
            let p = cx.rgb(i);
            (0..3).map(|k| (p[k] - mean[k]).abs()).sum::<f32>() > 45.0
        });
        if distinct < 0.7 {
            cx.note(g.centre, "pool", || format!("edge distinct on {distinct:.2} of the ring"));
            continue;
        }
        cx.claim(&o);
        out.push(obj(YardKind::Pool, o));
    }
    out
}

/// Compact uniform pieces that stand out from the yard: hot tubs, sheds, greenhouses.
fn boxes(cx: &mut Ctx) -> (Vec<YardObject>, Vec<(Vec<Vec2>, bool)>) {
    let (w, h) = (cx.w, cx.h);
    // Uniform, not vegetation, clearly unlike the yard round it. The busy edge band of a roof or lid
    // (texture over 12) is left out, so sizes are measured on the plain middle and grown back by 0.15 m.
    let base: Vec<bool> = (0..w * h).map(|i| cx.yard(i) && cx.ndvi[i] < 0.02 && cx.tex[i] < 12.0 && cx.cd(i) > 50.0).collect();
    let mask = open(&close(&base, w, h, 1), w, h, 1);
    let (mut objs, mut sheds) = (Vec::new(), Vec::new());
    for px in blobs(&mask, w, h, cx.min_px(0.8)) {
        let g = cx.geo(&px);
        let (short, long) = (g.short + 0.3, g.long + 0.3);
        let area = short * long;
        if area > 90.0 || g.fill < 0.78 || long / short > 3.0 {
            cx.note(g.centre, "box", || format!("{short:.1} x {long:.1}, fill {:.2}", g.fill));
            continue;
        }
        if cx.near_mask(&px, &cx.way, cx.k(0.4) as i64) {
            cx.note(g.centre, "box", || "by a way".into());
            continue;
        }
        let o = to_v(&rect_at((g.centre.x as f64, g.centre.y as f64), g.axis, long, short), cx.size);
        let mean_br = cx.mean(&px, |i| cx.br[i]);
        let bg = cx.mean(&px, |i| cx.bg_br(i));
        let sat = cx.mean(&px, |i| cx.sat(i));
        let tex = cx.mean(&px, |i| cx.tex[i]);
        let house = cx.to_house(&o);
        let shade = cx.shadow_ratio(&o);
        let by_bld = cx.near_mask(&px, &cx.bld, cx.k(0.5) as i64);
        cx.note(g.centre, "box", || {
            format!("{short:.1} x {long:.1} m, fill {:.2}, br {mean_br:.0} (yard {bg:.0}), sat {sat:.0}, tex {tex:.1}, {house:.1} m from house, shade {shade:.2}, by building {by_bld}", g.fill)
        });
        if by_bld {
            continue;
        }
        if (1.6..=2.9).contains(&short) && long <= 3.1 && long / short <= 1.35 && house < 10.0 && mean_br < bg - 10.0 && shade < 0.92 {
            // A covered hot tub: a dark square lid near the house, standing up (it casts a shadow).
            cx.claim(&o);
            objs.push(obj(YardKind::HotTub, o));
        } else if (2.0..=40.0).contains(&area) && short >= 1.2 && mean_br > 185.0 && sat < 45.0 && house >= 1.5 && tex >= 4.0 && shade < 0.95 {
            // Glazing or plastic sheeting: very light, with the frame and plants inside showing through.
            cx.claim(&o);
            objs.push(obj(YardKind::Greenhouse, o));
        } else if (3.5..=90.0).contains(&area) && short >= 1.6 && g.fill >= 0.85 && house >= 2.0 && shade < 0.85 {
            // A roof standing off the house that casts a shadow: shed, or garage when big and on a driveway.
            cx.claim(&o);
            let garage = area >= 18.0 && (cx.near_mask(&px, &cx.way, cx.k(4.0) as i64) || driveway_next_to(cx, &o));
            sheds.push((o, garage));
        }
    }
    (objs, sheds)
}

/// Paving (low saturation, not vegetation) touching the outline.
fn driveway_next_to(cx: &Ctx, o: &[Vec2]) -> bool {
    let ring = cx.ring(o, 0.1, 1.2);
    cx.share(&ring, |i| cx.ndvi[i] < 0.03 && cx.sat(i) < 25.0 && cx.br[i] > 70.0 && cx.tex[i] < 12.0) > 0.25
}

/// Play sets: a pad of mulch or wood chips (dark, not vegetation) on the lawn with a structure on it
/// (bright, coloured or shadowed pieces that make the pad textured).
fn play_sets(cx: &mut Ctx) -> Vec<YardObject> {
    let (w, h) = (cx.w, cx.h);
    let base = dark_mask(cx, 10.0);
    let mask = open(&close(&base, w, h, cx.k(0.45)), w, h, cx.k(0.45));
    let mut out = Vec::new();
    for px in blobs(&mask, w, h, cx.min_px(9.0)) {
        let g = cx.geo(&px);
        if !(9.0..=70.0).contains(&g.area) || g.fill < 0.65 || g.short < 2.4 || g.aspect() > 2.5 {
            cx.note(g.centre, "play set", || format!("pad {:.1} x {:.1}, fill {:.2}", g.short, g.long, g.fill));
            continue;
        }
        if cx.building_shadow(&px) > 0.3 {
            cx.note(g.centre, "play set", || "in a building's shadow".into());
            continue;
        }
        let o = g.rect_v(cx.size);
        if cx.to_house(&o) < 2.5 || cx.near_mask(&px, &cx.way, cx.k(1.0) as i64) {
            cx.note(g.centre, "play set", || "by the house or a way".into());
            continue;
        }
        // On the lawn, not on a driveway (a dark car in a shadow is a dark pad too).
        let paved = cx.share(&cx.ring(&o, 0.3, 1.5), |i| cx.paved(i));
        if paved > 0.35 {
            cx.note(g.centre, "play set", || format!("on paving ({paved:.2})"));
            continue;
        }
        // The structure on the pad: bright timber, coloured plastic (slide, canopy), busy edges; and some
        // coloured plastic in particular (a dark patch of mulch with a stump on it has none).
        let inner = cx.inner(&o);
        let pad_br = cx.mean(&px, |i| cx.br[i]);
        let structure = cx.share(&inner, |i| !cx.bld[i] && (cx.br[i] > pad_br + 35.0 || cx.sat(i) > 45.0 || cx.tex[i] > 22.0));
        let plastic = cx.share(&inner, |i| {
            let p = cx.rgb(i);
            cx.sat(i) > 25.0 && !(p[0] > p[1] && p[1] > p[2]) && cx.ndvi[i] < 0.1
        });
        if !(0.04..=0.5).contains(&structure) || plastic < 0.01 {
            cx.note(g.centre, "play set", || format!("structure {structure:.3}, plastic {plastic:.3}"));
            continue;
        }
        cx.claim(&o);
        out.push(obj(YardKind::PlaySet, o));
    }
    out
}

/// Soil and mulch: darker and browner than the yard round it.
fn soil_mask(cx: &Ctx) -> Vec<bool> {
    (0..cx.w * cx.h)
        .map(|i| {
            if !cx.yard(i) {
                return false;
            }
            let p = cx.rgb(i);
            cx.br[i] < cx.bg_br(i) - 13.0 && cx.br[i] > 30.0 && p[0] > p[2] + 6.0 && cx.ndvi[i] < 0.16
        })
        .collect()
}

fn raised_beds(cx: &mut Ctx) -> Vec<YardObject> {
    let (w, h) = (cx.w, cx.h);
    let base = soil_mask(cx);
    let mask = open(&close(&base, w, h, 1), w, h, 1);
    let mut cands: Vec<(Geo, Vec<usize>)> = Vec::new();
    let mut all = vec![false; w * h];
    for px in blobs(&mask, w, h, cx.min_px(0.8)) {
        let g = cx.geo(&px);
        if !(0.8..=13.0).contains(&g.area) || !(0.6..=2.0).contains(&g.short) || !(1.0..=7.0).contains(&g.long) || g.fill < 0.74 {
            continue;
        }
        if cx.near_mask(&px, &cx.bld, cx.k(0.6) as i64) || cx.near_mask(&px, &cx.way, cx.k(0.6) as i64) {
            continue;
        }
        // Soil inside is plain; the timber edge is busy, so texture is judged away from the edge.
        let contrast = cx.mean(&px, |i| cx.bg_br(i) - cx.br[i]);
        let core = cx.core(&px, 2);
        let tex = if core.is_empty() { 0.0 } else { cx.mean(&core, |i| cx.tex[i]) };
        if contrast < 18.0 || tex > 10.0 {
            cx.note(g.centre, "raised bed", || format!("contrast {contrast:.0}, core texture {tex:.1}"));
            continue;
        }
        if cx.building_shadow(&px) > 0.3 {
            cx.note(g.centre, "raised bed", || "in a building's shadow".into());
            continue;
        }
        for &i in &px {
            all[i] = true;
        }
        cands.push((g, px));
    }
    // Beds come in rows: a bed with a like neighbour (parallel, within 5 m, as wide) needs less evidence.
    // Every bed must stand on clean ground (lawn, a mown or mulched plot): leaf litter under trees and
    // shrub borders are full of dark blotches and branch shadows, which is what the ring round it measures.
    // The candidates with their timber edges, left out of the ring round each.
    let near_all = grow(&all, w, h, 3);
    let mut out = Vec::new();
    for k in 0..cands.len() {
        let g = &cands[k].0;
        let like = cands
            .iter()
            .enumerate()
            .filter(|(j, (o, _))| {
                let (dx, dy) = ((o.centre.x - g.centre.x) as f64, (o.centre.y - g.centre.y) as f64);
                let d = dx.hypot(dy).max(1e-6);
                // Side by side or end to end along the bed's axis, not diagonally off.
                let along = ((dx * g.axis.0 + dy * g.axis.1) / d).abs();
                *j != k
                    && d < 5.0
                    && (o.axis.0 * g.axis.0 + o.axis.1 * g.axis.1).abs() > 0.94
                    && (o.short - g.short).abs() < 0.5
                    && (o.area / g.area).max(g.area / o.area) < 1.8
                    && (along < 0.45 || along > 0.88)
            })
            .count();
        let row = like >= 1;
        let o = g.rect_v(cx.size);
        let ring: Vec<usize> = cx.ring(&o, 0.45, 2.5).into_iter().filter(|&i| !near_all[i] && !cx.bld[i] && !cx.way[i]).collect();
        let clutter = cx.share(&ring, |i| base[i]);
        let rtex = cx.mean(&ring, |i| cx.tex[i]);
        let ok = if like >= 2 {
            // Three or more alike in a block: a vegetable garden.
            clutter < 0.25 && rtex < 15.0
        } else if row {
            // A matched pair of oblong beds: their own timber edges and the path between make the ground
            // round them busy, so the ring may be busier than for a lone bed.
            clutter < 0.3 && rtex < 15.0 && g.aspect() >= 1.4 && g.area >= 1.4
        } else {
            g.fill >= 0.8 && g.area >= 1.2 && g.aspect() >= 1.3 && clutter < 0.08 && rtex < 7.0
        };
        let ok = ok && cx.to_house(&o) < 30.0;
        cx.note(g.centre, "raised bed", || format!("ok {ok}: row {row}, fill {:.2}, area {:.1}, aspect {:.1}, clutter {clutter:.2}, ring texture {rtex:.1}", g.fill, g.area, g.aspect()));
        if !ok {
            continue;
        }
        out.push(obj(YardKind::RaisedBed, o));
    }
    for o in &out {
        cx.claim(&o.outline);
    }
    out
}

/// Woodpiles: long narrow stacks, textured (log ends) and brown or grey, against a fence, shed or lot line.
fn woodpiles(cx: &mut Ctx) -> Vec<YardObject> {
    let (w, h) = (cx.w, cx.h);
    let base: Vec<bool> = (0..w * h)
        .map(|i| {
            if !cx.yard(i) || cx.ndvi[i] > 0.03 {
                return false;
            }
            let p = cx.rgb(i);
            cx.tex[i] > 14.0 && p[0] + 4.0 >= p[2] && cx.br[i] > 50.0 && cx.br[i] < 190.0
        })
        .collect();
    let mask = open(&close(&base, w, h, cx.k(0.3)), w, h, 1);
    let mut out = Vec::new();
    for px in blobs(&mask, w, h, cx.min_px(1.0)) {
        let g = cx.geo(&px);
        if !(0.5..=1.6).contains(&g.short) || !(1.6..=8.0).contains(&g.long) || g.aspect() < 2.2 || g.fill < 0.6 {
            continue;
        }
        let o = g.rect_v(cx.size);
        if cx.to_lot_line(g.centre) > 2.5 && !cx.near_mask(&px, &cx.bld, cx.k(1.0) as i64) {
            continue;
        }
        // Not in the woods: the ground round it is not itself all branch shadow and litter.
        let ring = cx.ring(&o, 0.3, 2.0);
        let (rtex, shade) = (cx.mean(&ring, |i| cx.tex[i]), cx.shadow_ratio(&o));
        cx.note(g.centre, "woodpile", || format!("ring texture {rtex:.1}, shade {shade:.2}"));
        // A stack a metre high casts a clear shadow; a curb, a fence line or a strip of leaves does not.
        if rtex > 9.0 || shade > 0.85 || cx.near_mask(&px, &cx.way, cx.k(1.0) as i64) {
            continue;
        }
        cx.claim(&o);
        out.push(obj(YardKind::Woodpile, o));
    }
    out
}

/// Decks (timber against the house), patios (paving off the way) and driveways (paving touching it).
fn paving(cx: &mut Ctx) -> (Vec<YardObject>, Vec<(Vec<Vec2>, bool)>) {
    let mut sheds = Vec::new();
    let (w, h) = (cx.w, cx.h);
    let n = w * h;
    let mut out = Vec::new();
    // Timber: brown-grey, not darker than the yard, smooth, joined to the house.
    let wood: Vec<bool> = (0..n)
        .map(|i| {
            if !cx.yard(i) || cx.ndvi[i] > 0.02 {
                return false;
            }
            let p = cx.rgb(i);
            p[0] > p[2] + 8.0 && cx.br[i] > 75.0 && cx.br[i] < 185.0 && cx.br[i] > cx.bg_br(i) - 8.0 && cx.tex[i] < 16.0
        })
        .collect();
    let wood = open(&close(&wood, w, h, 1), w, h, cx.k(0.3));
    for px in blobs(&wood, w, h, cx.min_px(4.0)) {
        let g = cx.geo(&px);
        // Dormant lawn and bare ground next to a house have the same colour; a deck is a built rectangle,
        // raised (it casts a shadow), against the house.
        if !(4.0..=70.0).contains(&g.area) || g.fill < 0.78 || g.short < 2.0 {
            continue;
        }
        let o = g.rect_v(cx.size);
        if !cx.near_mask(&px, &cx.bld, cx.k(0.6) as i64) || cx.near_mask(&px, &cx.way, 2) {
            continue;
        }
        let shade = cx.shadow_ratio(&o);
        cx.note(g.centre, "deck", || format!("shade {shade:.2}"));
        if shade > 0.9 {
            continue;
        }
        cx.claim(&o);
        out.push(obj(YardKind::Deck, o));
    }
    // Paving: low saturation, light, smooth, not vegetation.
    // Dormant lawn and leaf litter are tan (red well above blue) with NDVI near zero; paving is grey with
    // a clearly negative NDVI on the colour-infrared layer.
    let pave: Vec<bool> = (0..n)
        .map(|i| {
            let p = cx.rgb(i);
            cx.yard(i) && cx.ndvi[i] < -0.03 && p[0] - p[2] < 16.0 && cx.sat(i) < 26.0 && cx.br[i] > 85.0 && cx.tex[i] < 14.0
        })
        .collect();
    let pave = open(&close(&pave, w, h, 1), w, h, cx.k(0.45));
    // Ways grown by 2.5 m: driveways meet the road's edge, and the mapped way is often narrower than the
    // paved road (parking lanes, gutters).
    let way_g = grow(&cx.way, w, h, cx.k(2.5));
    for px in blobs(&pave, w, h, cx.min_px(3.0)) {
        let g = cx.geo(&px);
        if g.area > 400.0 || g.short < 1.2 {
            continue;
        }
        let by_way = px.iter().any(|&i| way_g[i]);
        let by_bld = cx.share(&px, |i| {
            let (c, r) = (i % w, i / w);
            (c > 0 && cx.bld[i - 1]) || (c + 1 < w && cx.bld[i + 1]) || (r > 0 && cx.bld[i - w]) || (r + 1 < h && cx.bld[i + w])
        });
        // Roof the footprint misses (an unmapped wing): a big full rectangle glued to the house.
        if (by_bld > 0.06 && g.area > 30.0 && g.fill > 0.8) || (by_bld > 0.25 && g.area < 10.0) {
            continue;
        }
        // A grey roof looks like paving from above; it stands up, so it casts a shadow (a patio does not).
        if g.fill >= 0.8 && (4.0..=90.0).contains(&g.area) && g.aspect() <= 2.5 && g.short >= 1.6 {
            let r = g.rect_v(cx.size);
            let shade = cx.shadow_ratio(&r);
            cx.note(g.centre, "shed", || format!("paving-like roof, shade {shade:.2}"));
            if shade < 0.85 && cx.to_house(&r) >= 2.0 && by_bld < 0.02 {
                cx.claim(&r);
                let garage = g.area >= 18.0 && by_way;
                sheds.push((r, garage));
                continue;
            }
        }
        let o = g.outline(cx.size);
        if by_way && g.area >= 8.0 {
            cx.claim(&o);
            out.push(obj(YardKind::Driveway, o));
        } else if !by_way && {
            // Paving is smooth and lies on clean ground; grey leaf litter in the woods is neither.
            let core = cx.core(&px, 2);
            let ring = cx.ring(&o, 0.45, 2.5);
            cx.mean(&core, |i| cx.tex[i]) > 6.0 || cx.mean(&ring, |i| cx.tex[i]) > 10.0
        } {
            cx.note(g.centre, "patio", || "busy, or in the woods".into());
        } else if !by_way && cx.mean(&px, |i| cx.br[i]) < 110.0 && cx.building_shadow(&px) > 0.5 {
            // Dark grey in a house's shadow: shaded paving and the shaded side of a leaning roof look alike.
            cx.note(g.centre, "patio", || "dark, in a building's shadow".into());
        } else if !by_way && g.area >= 4.0 && g.short >= 1.5 && g.fill >= 0.5 && cx.to_house(&o) < 8.0 {
            cx.claim(&o);
            out.push(obj(YardKind::Patio, o));
        }
    }
    (out, sheds)
}

/// Ground-level beds of soil or mulch (vegetable plots, flower borders, mulched tree rings).
fn garden_beds(cx: &mut Ctx) -> Vec<YardObject> {
    let (w, h) = (cx.w, cx.h);
    let base = soil_mask(cx);
    let mask = open(&close(&base, w, h, cx.k(0.3)), w, h, cx.k(0.3));
    let near_base = grow(&mask, w, h, 3);
    let mut out = Vec::new();
    for px in blobs(&mask, w, h, cx.min_px(2.0)) {
        let g = cx.geo(&px);
        if !(2.0..=60.0).contains(&g.area) || g.short < 0.9 {
            continue;
        }
        let hull_area = sim::map::signed_area(&to_v(&g.hull, cx.size)).abs() as f64;
        let solidity = g.area / hull_area.max(1e-6);
        let contrast = cx.mean(&px, |i| cx.bg_br(i) - cx.br[i]);
        let core = cx.core(&px, 2);
        let tex = if core.is_empty() { 0.0 } else { cx.mean(&core, |i| cx.tex[i]) };
        if solidity < 0.65 || contrast < 20.0 || tex > 10.0 {
            cx.note(g.centre, "garden bed", || format!("solidity {solidity:.2}, contrast {contrast:.0}, core texture {tex:.1}"));
            continue;
        }
        // On clean ground (lawn, paving), not in the woods or a shrub border: leaf litter and branch
        // shadow round it are busy and full of other dark blotches.
        let o = g.outline(cx.size);
        let ring: Vec<usize> = cx.ring(&o, 0.45, 2.5).into_iter().filter(|&i| !cx.bld[i] && !cx.way[i]).collect();
        let rtex = cx.mean(&ring, |i| cx.tex[i]);
        let clutter = cx.share(&ring, |i| near_base[i]);
        // Beds are tended: within reach of the house, not out in the wooded back of a big lot.
        let house = cx.to_house(&o);
        if rtex > 7.5 || clutter > 0.12 || house > 20.0 {
            cx.note(g.centre, "garden bed", || format!("ring texture {rtex:.1}, clutter {clutter:.2}, {house:.0} m from the house"));
            continue;
        }
        // Not a shadow: a dark patch with a building just towards the sun is the building's shadow.
        let shaded = cx.building_shadow(&px);
        if shaded > 0.3 {
            cx.note(g.centre, "garden bed", || format!("{shaded:.2} in a building's shadow"));
            continue;
        }
        cx.claim(&o);
        out.push(obj(YardKind::GardenBed, o));
    }
    out
}

/// Run every fine detector on the 15 cm photo of the map square. `m` is the map as the NAIP detection
/// sees it (OSM import plus lots, before the fill).
pub fn detect(photo: &Aerial, m: &MapData) -> FineDetections {
    let (mut cx, shift) = Ctx::new(photo, m);
    let mut objects = Vec::new();
    objects.extend(cars(&mut cx));
    objects.extend(trampolines(&mut cx));
    objects.extend(covered_pools(&mut cx));
    let (bx, outbuildings) = boxes(&mut cx);
    objects.extend(bx);
    objects.extend(play_sets(&mut cx));
    objects.extend(raised_beds(&mut cx));
    objects.extend(woodpiles(&mut cx));
    let (pv, more_sheds) = paving(&mut cx);
    objects.extend(pv);
    let mut outbuildings = outbuildings;
    outbuildings.extend(more_sheds);
    objects.extend(garden_beds(&mut cx));
    if let Some(p) = cx.dbg {
        for o in objects.iter().filter(|o| (centroid(&o.outline).x - p.x).hypot(centroid(&o.outline).y - p.y) < 4.0) {
            eprintln!("found {:?} at {:?}", o.kind, centroid(&o.outline));
        }
    }
    // Outside the map square or degenerate outlines are dropped.
    objects.retain(|o| o.outline.len() >= 3 && sim::map::signed_area(&o.outline).abs() > 0.2);
    let mpp = cx.mpp;
    FineDetections {
        objects,
        outbuildings,
        shift_m: (-shift.0 as f64 * mpp, shift.1 as f64 * mpp),
        shift_px: shift,
        shadow_dir: cx.shadow,
        m_per_px: mpp,
    }
}

// ---------- merging with NAIP ----------

#[derive(PartialEq, Eq, Clone, Copy)]
enum Group {
    Water,
    Ground,
    Bed,
    Thing,
}

fn group(k: YardKind) -> Group {
    match k {
        YardKind::Pool | YardKind::HotTub => Group::Water,
        YardKind::Patio | YardKind::Driveway | YardKind::Deck => Group::Ground,
        YardKind::RaisedBed | YardKind::GardenBed => Group::Bed,
        _ => Group::Thing,
    }
}

/// Intersection over union of two outlines, sampled on a 0.2 m grid.
pub fn iou(a: &[Vec2], b: &[Vec2]) -> f64 {
    let (alo, ahi) = sim::map::bbox(a);
    let (blo, bhi) = sim::map::bbox(b);
    let (x0, y0) = (alo.x.min(blo.x), alo.y.min(blo.y));
    let (x1, y1) = (ahi.x.max(bhi.x), ahi.y.max(bhi.y));
    if alo.x > bhi.x || blo.x > ahi.x || alo.y > bhi.y || blo.y > ahi.y {
        return 0.0;
    }
    let step = 0.2f32;
    let (mut i, mut u) = (0usize, 0usize);
    let mut y = y0 + step / 2.0;
    while y < y1 {
        let mut x = x0 + step / 2.0;
        while x < x1 {
            let p = Vec2::new(x, y);
            let (ia, ib) = (inside(p, a), inside(p, b));
            i += (ia && ib) as usize;
            u += (ia || ib) as usize;
            x += step;
        }
        y += step;
    }
    if u == 0 {
        0.0
    } else {
        i as f64 / u as f64
    }
}

fn same_thing(a: &YardObject, b: &YardObject) -> bool {
    let (ca, cb) = (centroid(&a.outline), centroid(&b.outline));
    let overlap = inside(ca, &b.outline) || inside(cb, &a.outline) || iou(&a.outline, &b.outline) >= 0.2;
    overlap && (a.kind == b.kind || (group(a.kind) == group(b.kind) && group(a.kind) != Group::Thing))
}

/// Combine the NAIP detection with the fine one. Where both see the same object (same kind, or the same
/// family: water, paving, beds) the fine outline wins. NAIP keeps what only it sees, such as pools open in
/// summer. Where they disagree about what a spot is, NAIP water (an open pool in summer) beats a fine
/// non-water object on it (a covered pool misread in spring), and otherwise the fine photo wins (it sees
/// under the leaves at twice the resolution) for beds and paving under a fine object.
///
/// Water is the one exception to "the fine photo adds what only it sees": the summer photo is the
/// authority on open water, and a dark spring piece that NAIP saw no pool under was, on the fixtures, a
/// shadow on paving more often than a pool. So a fine pool or hot tub only refines a NAIP one (unless
/// there is no NAIP detection at all).
pub fn merge(naip: Vec<YardObject>, fine: Vec<YardObject>) -> Vec<YardObject> {
    let naip_water: Vec<&YardObject> = naip.iter().filter(|o| group(o.kind) == Group::Water).collect();
    let mut out: Vec<YardObject> = Vec::new();
    let fine: Vec<YardObject> = fine
        .into_iter()
        .filter(|f| {
            if group(f.kind) == Group::Water {
                return naip.is_empty() || naip_water.iter().any(|w| same_thing(w, f));
            }
            if f.kind == YardKind::Car {
                return true;
            }
            // A fine non-water object sitting on a summer pool is the pool's spring cover.
            !naip_water.iter().any(|w| inside(centroid(&f.outline), &w.outline) && !same_thing(w, f))
        })
        .collect();
    for n in naip {
        let replaced = fine.iter().any(|f| same_thing(&n, f));
        // A NAIP bed or patio under a fine trampoline / play set / woodpile / greenhouse was that object.
        let covered = matches!(group(n.kind), Group::Bed | Group::Ground)
            && fine.iter().any(|f| group(f.kind) == Group::Thing && f.kind != YardKind::Car && (inside(centroid(&n.outline), &f.outline) || iou(&n.outline, &f.outline) > 0.3));
        if !replaced && !covered {
            out.push(n);
        }
    }
    out.extend(fine);
    out
}

// ---------- debug pictures ----------

/// Outline colour per kind for the debug pictures.
pub fn kind_colour(k: YardKind) -> [u8; 3] {
    match k {
        YardKind::Pool => [0, 230, 255],
        YardKind::HotTub => [0, 120, 255],
        YardKind::Patio => [255, 255, 255],
        YardKind::Driveway => [160, 160, 160],
        YardKind::Deck => [255, 150, 40],
        YardKind::RaisedBed => [255, 0, 0],
        YardKind::GardenBed => [170, 90, 0],
        YardKind::Trampoline => [255, 0, 255],
        YardKind::PlaySet => [255, 255, 0],
        YardKind::Woodpile => [140, 60, 20],
        YardKind::Car => [0, 255, 0],
        YardKind::Greenhouse => [200, 255, 200],
        YardKind::Porch => [255, 200, 150],
        YardKind::Shrub => [0, 140, 0],
        YardKind::Bay => [240, 230, 210],
    }
}

/// The registered photo with every detection, the lot lines (yellow, dim), the footprints (red, dim) and a
/// 10 m grid drawn on it, for the box of photo pixels (c0, r0, side) at `zoom` output pixels per photo
/// pixel. Returns (width, height, RGB).
pub fn debug_picture(photo: &Aerial, m: &MapData, d: &FineDetections, (c0, r0, side): (usize, usize, usize), zoom: f64) -> (usize, usize, Vec<u8>) {
    let ow = (side as f64 * zoom) as usize;
    let mut img = vec![0u8; ow * ow * 3];
    let (dx, dy) = d.shift_px;
    for y in 0..ow {
        for x in 0..ow {
            let (c, r) = ((c0 as f64 + x as f64 / zoom) as i64 + dx, (r0 as f64 + y as f64 / zoom) as i64 + dy);
            if c >= 0 && r >= 0 && (c as usize) < photo.w && (r as usize) < photo.h {
                let p = photo.rgb_at(c as usize, r as usize);
                img[(y * ow + x) * 3..(y * ow + x) * 3 + 3].copy_from_slice(&p);
            }
        }
    }
    let mpp = d.m_per_px;
    let size = photo.size;
    let to = |p: Vec2| -> (f64, f64) { ((p.x as f64 / mpp - c0 as f64) * zoom, ((size - p.y as f64) / mpp - r0 as f64) * zoom) };
    let mut put = |x: i64, y: i64, col: [u8; 3], alpha: f32| {
        if x >= 0 && y >= 0 && (x as usize) < ow && (y as usize) < ow {
            let i = (y as usize * ow + x as usize) * 3;
            for k in 0..3 {
                img[i + k] = (img[i + k] as f32 * (1.0 - alpha) + col[k] as f32 * alpha) as u8;
            }
        }
    };
    // 10 m grid.
    let grid = 10.0 / mpp * zoom;
    let x_off = (c0 as f64 * mpp % 10.0) / mpp * zoom;
    let y_off = ((size - r0 as f64 * mpp) % 10.0) / mpp * zoom;
    let mut g = -x_off;
    while g < ow as f64 {
        let gx = (g + grid).round() as i64 - grid.round() as i64;
        for y in 0..ow as i64 {
            put(gx, y, [255, 255, 255], 0.18);
        }
        g += grid;
    }
    let mut g = -(grid - y_off);
    while g < ow as f64 {
        let gy = g.round() as i64 + grid.round() as i64;
        for x in 0..ow as i64 {
            put(x, gy, [255, 255, 255], 0.18);
        }
        g += grid;
    }
    let mut poly = |p: &[Vec2], col: [u8; 3], alpha: f32| {
        for k in 0..p.len() {
            let (a, b) = (to(p[k]), to(p[(k + 1) % p.len()]));
            let steps = ((b.0 - a.0).abs().max((b.1 - a.1).abs()).ceil() as usize).max(1);
            for s in 0..=steps {
                let t = s as f64 / steps as f64;
                put((a.0 + (b.0 - a.0) * t).round() as i64, (a.1 + (b.1 - a.1) * t).round() as i64, col, alpha);
            }
        }
    };
    for l in &m.lots {
        poly(&l.outline, [255, 230, 80], 0.35);
    }
    for b in &m.buildings {
        poly(&b.footprint, [255, 60, 60], 0.35);
    }
    for (o, garage) in &d.outbuildings {
        poly(o, if *garage { [255, 128, 0] } else { [180, 0, 255] }, 1.0);
    }
    for o in &d.objects {
        poly(&o.outline, kind_colour(o.kind), 1.0);
    }
    (ow, ow, img)
}

/// Print pixel features at photo pixels (unregistered), for tuning.
pub fn probe(a: &Aerial, pts: &[(usize, usize)]) {
    let keep = vec![true; a.w * a.h];
    let bg = masked_mean(a, &keep, (BG_M / a.m_per_px()).round() as usize, (BG_IN_M / a.m_per_px()).round() as usize);
    let br: Vec<f32> = (0..a.w * a.h).map(|i| (a.rgb[i * 3] as f32 + a.rgb[i * 3 + 1] as f32 + a.rgb[i * 3 + 2] as f32) / 3.0).collect();
    let tex = local_std(&br, a.w, a.h, 2);
    let nir = a.has_nir();
    for &(c, r) in pts {
        let i = r * a.w + c;
        println!(
            "({c},{r}) rgb {:?} nir {} ndvi {:.3} br {:.0} bg {:.0},{:.0},{:.0} tex {:.1}",
            a.rgb_at(c, r),
            a.nir[i],
            ndvi(a, i, nir),
            br[i],
            bg[0][i],
            bg[1][i],
            bg[2][i],
            tex[i]
        );
    }
}

/// How many of each kind (for reports), in `YardKind` order.
pub fn counts(objs: &[YardObject]) -> Vec<(YardKind, usize)> {
    let mut v: Vec<(YardKind, usize)> = Vec::new();
    for o in objs {
        match v.iter_mut().find(|(k, _)| *k == o.kind) {
            Some(e) => e.1 += 1,
            None => v.push((o.kind, 1)),
        }
    }
    v.sort_by_key(|(k, _)| *k as u8);
    v
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::usfixtures;
    use sim::map::{Building, BuildingKind};
    use std::sync::OnceLock;

    /// A synthetic photo of a `size` m square, `n` px a side, painted per map point.
    fn photo(size: f64, n: usize, paint: impl Fn(f64, f64) -> ([u8; 3], u8)) -> Aerial {
        let mut rgb = vec![0; n * n * 3];
        let mut nir = vec![0; n * n];
        for r in 0..n {
            for c in 0..n {
                let (x, y) = ((c as f64 + 0.5) * size / n as f64, size - (r as f64 + 0.5) * size / n as f64);
                let (col, ni) = paint(x, y);
                rgb[(r * n + c) * 3..(r * n + c) * 3 + 3].copy_from_slice(&col);
                nir[r * n + c] = ni;
            }
        }
        Aerial { w: n, h: n, size, rgb, nir, date: "2025-04-01".into(), items: "test".into() }
    }

    fn rect(x0: f32, y0: f32, x1: f32, y1: f32) -> Vec<Vec2> {
        vec![Vec2::new(x0, y0), Vec2::new(x1, y0), Vec2::new(x1, y1), Vec2::new(x0, y1)]
    }

    /// One home's lot over the whole square, optionally with its house.
    fn yard_map(size: f32, house: Option<Vec<Vec2>>) -> MapData {
        let mut m = sim::map::test_map();
        m.width = size;
        m.height = size;
        m.buildings.clear();
        m.roads.clear();
        m.paths.clear();
        m.alleys.clear();
        m.areas.clear();
        m.lots = vec![Lot { outline: rect(0.0, 0.0, size, size), storeys: 2.0, year_built: 1950, residential: true }];
        if let Some(f) = house {
            m.buildings.push(Building::new(BuildingKind::House, f, 7.0));
        }
        m
    }

    fn centre(o: &YardObject) -> Vec2 {
        centroid(&o.outline)
    }

    fn near(objs: &[YardObject], kind: YardKind, x: f32, y: f32, r: f32) -> bool {
        objs.iter().any(|o| o.kind == kind && (centre(o).x - x).hypot(centre(o).y - y) <= r)
    }

    #[test]
    fn morphology_opens_away_thin_lines_and_keeps_blocks() {
        let (w, h) = (40, 40);
        let mut m = vec![false; w * h];
        for r in 5..25 {
            m[r * w + 3] = true; // a 1 px line
            for c in 10..20 {
                m[r * w + c] = true; // a 10 px block
            }
        }
        let o = open(&m, w, h, 2);
        assert!(!o[10 * w + 3], "the line is gone");
        assert!(o[10 * w + 15] && o[5 * w + 10] && o[24 * w + 19], "the block keeps its corners");
        assert_eq!(blobs(&o, w, h, 1).len(), 1);
    }

    #[test]
    fn finds_a_trampoline_on_a_spring_lawn() {
        // 40 m at 0.15 m: a greening lawn with a 4.4 m trampoline (dark mat, light pad) centred at (20, 22).
        let a = photo(40.0, 266, |x, y| {
            let d = (x - 20.0).hypot(y - 22.0);
            if d < 1.9 {
                ([80, 90, 100], 55)
            } else if d < 2.2 {
                ([150, 170, 185], 140)
            } else {
                ([128, 138, 112], 190 + ((x * 7.0 + y * 3.0) as u8 % 5))
            }
        });
        let d = detect(&a, &yard_map(40.0, None));
        let t: Vec<&YardObject> = d.objects.iter().filter(|o| o.kind == YardKind::Trampoline).collect();
        assert_eq!(t.len(), 1, "{:?}", counts(&d.objects));
        assert!((centre(t[0]).x - 20.0).abs() < 0.4 && (centre(t[0]).y - 22.0).abs() < 0.4, "{:?}", centre(t[0]));
        let area = sim::map::signed_area(&t[0].outline).abs();
        assert!((9.0..=18.0).contains(&area), "{area} m2");
        assert_eq!(t[0].source, Source::Aerial);
    }

    #[test]
    fn finds_a_row_of_raised_beds_where_they_are() {
        // A dormant lawn, a house, and three 1.2 x 2.6 m beds of dark soil side by side.
        let house = rect(4.0, 30.0, 14.0, 38.0);
        let beds = [20.0, 22.0, 24.0];
        let a = photo(40.0, 266, |x, y| {
            if (4.0..14.0).contains(&x) && (30.0..38.0).contains(&y) {
                ([140, 140, 145], 100)
            } else if beds.iter().any(|&bx| (x - bx).abs() < 0.6) && (y - 15.0).abs() < 1.3 {
                ([100, 90, 80], 95)
            } else {
                ([152, 140, 126], 152)
            }
        });
        let d = detect(&a, &yard_map(40.0, Some(house)));
        let rb: Vec<&YardObject> = d.objects.iter().filter(|o| o.kind == YardKind::RaisedBed).collect();
        assert_eq!(rb.len(), 3, "{:?}", counts(&d.objects));
        for bx in beds {
            assert!(near(&d.objects, YardKind::RaisedBed, bx as f32, 15.0, 0.4), "no bed at ({bx}, 15)");
        }
        for b in rb {
            let (lo, hi) = sim::map::bbox(&b.outline);
            assert!((hi.x - lo.x - 1.2).abs() < 0.4 && (hi.y - lo.y - 2.6).abs() < 0.4, "{lo:?} {hi:?}");
        }
    }

    fn yo(kind: YardKind, o: Vec<Vec2>) -> YardObject {
        YardObject { kind, outline: o, height_m: kind.default_height_m(), source: Source::Aerial }
    }

    #[test]
    fn merge_prefers_the_fine_outline_and_keeps_what_only_naip_sees() {
        let naip = vec![
            yo(YardKind::Patio, rect(0.0, 0.0, 5.0, 4.0)),
            yo(YardKind::Pool, rect(20.0, 20.0, 28.0, 24.0)),
            yo(YardKind::GardenBed, rect(40.0, 40.0, 44.0, 44.0)),
        ];
        let fine = vec![
            // The same paving, sharper (a deck is of the paving family).
            yo(YardKind::Deck, rect(0.2, 0.1, 5.1, 3.9)),
            // What NAIP called a bed is a trampoline.
            yo(YardKind::Trampoline, crate::detect::circle(Vec2::new(42.0, 42.0), 2.0, 100.0)),
            yo(YardKind::Car, rect(60.0, 60.0, 61.8, 64.6)),
        ];
        let m = merge(naip, fine);
        let kinds: Vec<YardKind> = m.iter().map(|o| o.kind).collect();
        assert_eq!(kinds, vec![YardKind::Pool, YardKind::Deck, YardKind::Trampoline, YardKind::Car]);
    }

    #[test]
    fn a_summer_pool_beats_its_spring_cover() {
        let naip = vec![yo(YardKind::Pool, rect(20.0, 20.0, 28.0, 24.0))];
        // In spring the covered pool was read as a patio; the raised bed beside it is real.
        let fine = vec![yo(YardKind::Patio, rect(20.5, 20.5, 27.5, 23.5)), yo(YardKind::RaisedBed, rect(30.0, 20.0, 31.2, 22.4))];
        let m = merge(naip, fine);
        assert_eq!(m.iter().map(|o| o.kind).collect::<Vec<_>>(), vec![YardKind::Pool, YardKind::RaisedBed]);
        // The same pool seen in both keeps one outline, the fine one.
        let naip = vec![yo(YardKind::Pool, rect(20.0, 20.0, 28.0, 24.0))];
        let fine = vec![yo(YardKind::Pool, rect(20.2, 20.1, 28.1, 24.0))];
        assert_eq!(merge(naip, fine.clone()), fine);
        // A spring pool NAIP saw nothing under is dropped (on the fixtures those were shadows on paving).
        let naip = vec![yo(YardKind::Patio, rect(0.0, 0.0, 5.0, 4.0))];
        let fine = vec![yo(YardKind::Pool, rect(40.0, 40.0, 46.0, 44.0))];
        assert_eq!(merge(naip.clone(), fine), naip);
    }

    // ---------- the Massachusetts fixtures ----------

    /// Detections on a fixture, computed once for all the tests.
    fn fixture(name: &str) -> &'static (MapData, FineDetections) {
        static CACHE: OnceLock<Vec<(&'static str, (MapData, FineDetections))>> = OnceLock::new();
        let all = CACHE.get_or_init(|| {
            ["us-arlington-ma", "us-framingham-ma"]
                .iter()
                .map(|&n| {
                    let f = usfixtures::find(n).unwrap();
                    let l = usfixtures::sources(f, &f.dir()).unwrap();
                    let m = usfixtures::detection_map(f, &l).unwrap();
                    let d = detect(l.fine.as_ref().unwrap(), &m);
                    (n, (m, d))
                })
                .collect()
        });
        &all.iter().find(|(n, _)| *n == name).unwrap().1
    }

    #[test]
    fn the_fine_photos_load_on_the_map_grid_at_15_cm() {
        for name in ["us-arlington-ma", "us-framingham-ma"] {
            let f = usfixtures::find(name).unwrap();
            let l = usfixtures::sources(f, &f.dir()).unwrap();
            let a = l.fine.as_ref().expect("Massachusetts has the MassGIS photo");
            assert_eq!((a.w, a.h), (2000, 2000), "{name}");
            assert!((a.m_per_px() - 0.15).abs() < 1e-9 && (a.size - 300.0).abs() < 1e-9);
            assert!(a.has_nir(), "{name}: the colour-infrared layer gives near-infrared");
            assert_eq!(a.date, crate::ortho::DATE);
            assert!(a.items.contains("MassGIS"), "{}", a.items);
            assert!(crate::aerial::nodata_share(a) < 0.001, "{name}: the photo covers the whole square");
            // The same grid as NAIP over the same square, twice as fine.
            let naip = l.aerial.as_ref().unwrap();
            assert_eq!(a.w, naip.w * 2);
        }
        let bv = usfixtures::find("us-bayview-wi").unwrap();
        assert!(usfixtures::sources(bv, &bv.dir()).unwrap().fine.is_none(), "no MassGIS photo outside Massachusetts");
    }

    #[test]
    fn fine_detection_is_deterministic_and_well_formed() {
        let (m, d) = fixture("us-arlington-ma");
        let f = usfixtures::find("us-arlington-ma").unwrap();
        let l = usfixtures::sources(f, &f.dir()).unwrap();
        let again = detect(l.fine.as_ref().unwrap(), m);
        assert_eq!(d.objects, again.objects);
        assert_eq!(d.outbuildings, again.outbuildings);
        for name in ["us-arlington-ma", "us-framingham-ma"] {
            let (m, d) = fixture(name);
            assert!(d.shift_m.0.abs() <= crate::detect::MAX_SHIFT_M && d.shift_m.1.abs() <= crate::detect::MAX_SHIFT_M);
            for o in &d.objects {
                assert_eq!(o.source, Source::Aerial);
                assert_eq!(o.height_m, o.kind.default_height_m());
                assert!(o.outline.len() >= 3 && sim::map::signed_area(&o.outline).abs() > 0.2, "{o:?}");
                assert!(o.outline.iter().all(|p| (0.0..=m.width).contains(&p.x) && (0.0..=m.height).contains(&p.y)));
            }
            // Yard objects sit in homes' lots, never inside a mapped building.
            for o in d.objects.iter().filter(|o| o.kind != YardKind::Car) {
                let c = centre(o);
                assert!(m.lots.iter().any(|l| l.residential && inside(c, &l.outline)), "{name}: {:?} at {c:?} is in no home's lot", o.kind);
                assert!(!m.buildings.iter().any(|b| inside(c, &b.footprint)), "{name}: {:?} at {c:?} is inside a building", o.kind);
            }
        }
    }

    #[test]
    fn the_arlington_objects_checked_by_eye_are_found() {
        let (_, d) = fixture("us-arlington-ma");
        let o = &d.objects;
        // Two timber-edged vegetable beds side by side on a lawn in the north of the square.
        assert!(near(o, YardKind::RaisedBed, 196.9, 268.9, 1.5));
        assert!(near(o, YardKind::RaisedBed, 199.9, 267.5, 1.5));
        // The dark kidney-shaped water (covered pool or pond) inside its stone edge.
        assert!(near(o, YardKind::Pool, 101.6, 79.5, 2.0));
        // A white car on the street and a dark car in a parking lane.
        assert!(near(o, YardKind::Car, 174.6, 103.2, 1.5));
        assert!(near(o, YardKind::Car, 195.5, 138.1, 1.5));
    }

    #[test]
    fn the_framingham_objects_checked_by_eye_are_found() {
        let (_, d) = fixture("us-framingham-ma");
        let o = &d.objects;
        // The trampoline (dark mat, blue pad) and the play set on its mulch pad beside it.
        assert!(near(o, YardKind::Trampoline, 238.7, 249.3, 1.0));
        assert!(near(o, YardKind::PlaySet, 241.1, 239.9, 2.0));
        // Two of the three oblong vegetable beds in the block by the garage.
        assert!(near(o, YardKind::RaisedBed, 147.8, 228.9, 1.5));
        assert!(near(o, YardKind::RaisedBed, 149.6, 228.7, 1.5));
        // Three pools under their spring covers (the 2023 NAIP photo has them open).
        for (x, y) in [(223.4, 270.7), (11.5, 260.7), (133.4, 207.8)] {
            assert!(near(o, YardKind::Pool, x, y, 2.0), "no pool at ({x}, {y})");
        }
        // The shed on the pool deck.
        assert!(d.outbuildings.iter().any(|(s, _)| (centroid(s).x - 222.3).hypot(centroid(s).y - 279.6) < 2.0));
        // A white car in a driveway.
        assert!(near(o, YardKind::Car, 211.8, 23.6, 1.5));
    }
}
