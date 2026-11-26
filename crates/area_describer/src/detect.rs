//! Classical computer vision on an aerial photo (no learned models): what is really in the yards.
//!
//! 1. **Registration.** OSM footprints and the photo can be a metre or two apart. The shift (up to
//!    [`MAX_SHIFT_M`]) that puts the most non-vegetation pixels under the footprints is applied first.
//! 2. **Pixel classes** ([`Px`]) from colour, the near-infrared vegetation index (NDVI) and texture:
//!    pool water, lawn, tree canopy, paving, soil/mulch/timber, dark objects, shadow. Buildings and ways
//!    from the map are masked out.
//! 3. **Objects** from connected pieces of one class: pools and hot tubs, patios and driveways, decks,
//!    raised and ground-level beds, trampolines and sheds the map lacks. Shapes are the piece's
//!    minimum-area rectangle when it fills it, else its convex hull.
//! 4. **Trees**: crown tops are local maxima of the smoothed near-infrared inside canopy, a crown radius
//!    from how far the canopy reaches round each top.
//!
//! Thresholds were set by eye on US test squares, yard by yard against the photo. NAIP at 0.6 m (Wisconsin) is too
//! coarse for beds and trampolines:
//! those come out only where the photo is 0.3 m.

use crate::aerial::Aerial;
use crate::scene::{Lot, Scene, Source, Vec2, YardKind, YardObject};

/// Largest registration shift tried, metres.
pub const MAX_SHIFT_M: f64 = 6.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Px {
    Unknown = 0,
    Building = 1,
    Way = 2,
    Water = 3,
    Pool = 4,
    Lawn = 5,
    Canopy = 6,
    Paved = 7,
    Soil = 8,
    Dark = 9,
    Shadow = 10,
}

/// A per-pixel class map aligned with the map (after the registration shift).
pub struct ClassMap {
    pub w: usize,
    pub h: usize,
    pub px: Vec<Px>,
    /// Map metres per pixel.
    pub mpp: f64,
    pub size: f64,
    /// Shift applied to the photo, metres (east, north).
    pub shift_m: (f64, f64),
}

impl ClassMap {
    fn at(&self, c: usize, r: usize) -> Vec2 {
        Vec2::new(((c as f64 + 0.5) * self.mpp) as f32, (self.size - (r as f64 + 0.5) * self.mpp) as f32)
    }
    fn get(&self, c: i64, r: i64) -> Option<Px> {
        (c >= 0 && r >= 0 && (c as usize) < self.w && (r as usize) < self.h).then(|| self.px[r as usize * self.w + c as usize])
    }
    /// The class under a map point, if inside the photo.
    pub fn class_at(&self, p: Vec2) -> Option<Px> {
        self.get((p.x as f64 / self.mpp).floor() as i64, ((self.size - p.y as f64) / self.mpp).floor() as i64)
    }
    /// Share of pixels within `r` metres of segment a-b that are of one of `classes` (of those not masked).
    pub fn share_along(&self, a: Vec2, b: Vec2, r: f64, classes: &[Px]) -> f64 {
        let (x0, x1) = (a.x.min(b.x) as f64 - r, a.x.max(b.x) as f64 + r);
        let (y0, y1) = (a.y.min(b.y) as f64 - r, a.y.max(b.y) as f64 + r);
        let (c0, c1) = ((x0 / self.mpp).floor().max(0.0) as usize, ((x1 / self.mpp).ceil() as usize).min(self.w));
        let (r0, r1) = (((self.size - y1) / self.mpp).floor().max(0.0) as usize, (((self.size - y0) / self.mpp).ceil() as usize).min(self.h));
        let (mut hit, mut all) = (0usize, 0usize);
        for row in r0..r1 {
            for col in c0..c1 {
                let p = self.at(col, row);
                if dist_seg(p, a, b) as f64 > r {
                    continue;
                }
                let k = self.px[row * self.w + col];
                if matches!(k, Px::Building | Px::Way | Px::Water) {
                    continue;
                }
                all += 1;
                hit += classes.contains(&k) as usize;
            }
        }
        if all == 0 {
            0.0
        } else {
            hit as f64 / all as f64
        }
    }
}

/// What the photo shows.
pub struct Detections {
    pub objects: Vec<YardObject>,
    /// Outbuildings the map does not have: footprints for `BuildingKind::Shed`.
    pub sheds: Vec<Vec<Vec2>>,
    /// Tree crowns: (trunk position, crown radius in metres).
    pub trees: Vec<(Vec2, f32)>,
    pub classes: ClassMap,
    /// Per map building (by index): the median colour of the roof pixels the photo sees on it, at least 1 m in from
    /// the edge, and the share of the inset that is roof; `None` where too little roof shows (canopy, tiny sheds).
    pub roof_rgb: Vec<Option<([u8; 3], f32)>>,
}

// ---------- geometry ----------

pub(crate) fn dist_seg(p: Vec2, a: Vec2, b: Vec2) -> f32 {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let l2 = dx * dx + dy * dy;
    let t = if l2 < 1e-12 { 0.0 } else { (((p.x - a.x) * dx + (p.y - a.y) * dy) / l2).clamp(0.0, 1.0) };
    (p.x - a.x - dx * t).hypot(p.y - a.y - dy * t)
}

pub(crate) fn inside(p: Vec2, poly: &[Vec2]) -> bool {
    let mut c = false;
    let mut j = poly.len() - 1;
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[j]);
        if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x {
            c = !c;
        }
        j = i;
    }
    c
}

pub(crate) fn dist_poly(p: Vec2, poly: &[Vec2]) -> f32 {
    if inside(p, poly) {
        return 0.0;
    }
    (0..poly.len()).map(|i| dist_seg(p, poly[i], poly[(i + 1) % poly.len()])).fold(f32::MAX, f32::min)
}

fn cross(o: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
    (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0)
}

/// Convex hull (counter-clockwise), Andrew's monotone chain.
pub(crate) fn hull(mut pts: Vec<(f64, f64)>) -> Vec<(f64, f64)> {
    pts.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    pts.dedup();
    if pts.len() < 3 {
        return pts;
    }
    let mut lo: Vec<(f64, f64)> = Vec::new();
    for &p in &pts {
        while lo.len() >= 2 && cross(lo[lo.len() - 2], lo[lo.len() - 1], p) <= 0.0 {
            lo.pop();
        }
        lo.push(p);
    }
    let mut hi: Vec<(f64, f64)> = Vec::new();
    for &p in pts.iter().rev() {
        while hi.len() >= 2 && cross(hi[hi.len() - 2], hi[hi.len() - 1], p) <= 0.0 {
            hi.pop();
        }
        hi.push(p);
    }
    lo.pop();
    hi.pop();
    lo.extend(hi);
    lo
}

/// Minimum-area rectangle round a convex hull: (corners, width, length).
pub(crate) fn min_rect(h: &[(f64, f64)]) -> (Vec<(f64, f64)>, f64, f64) {
    let mut best: Option<(f64, Vec<(f64, f64)>, f64, f64)> = None;
    for i in 0..h.len() {
        let (a, b) = (h[i], h[(i + 1) % h.len()]);
        let l = ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt();
        if l < 1e-9 {
            continue;
        }
        let (ux, uy) = ((b.0 - a.0) / l, (b.1 - a.1) / l);
        let (mut u0, mut u1, mut v0, mut v1) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
        for p in h {
            let (u, v) = (p.0 * ux + p.1 * uy, -p.0 * uy + p.1 * ux);
            u0 = u0.min(u);
            u1 = u1.max(u);
            v0 = v0.min(v);
            v1 = v1.max(v);
        }
        let area = (u1 - u0) * (v1 - v0);
        if best.as_ref().is_none_or(|b| area < b.0) {
            let w = |u: f64, v: f64| (u * ux - v * uy, u * uy + v * ux);
            let (du, dv) = (u1 - u0, v1 - v0);
            best = Some((area, vec![w(u0, v0), w(u1, v0), w(u1, v1), w(u0, v1)], du.min(dv), du.max(dv)));
        }
    }
    best.map_or_else(|| (h.to_vec(), 0.0, 0.0), |b| (b.1, b.2, b.3))
}

/// Drop hull vertices with the least area until `max` are left (Visvalingam).
pub(crate) fn simplify(mut p: Vec<(f64, f64)>, max: usize) -> Vec<(f64, f64)> {
    while p.len() > max {
        let n = p.len();
        let (k, _) = (0..n)
            .map(|i| (i, cross(p[(i + n - 1) % n], p[i], p[(i + 1) % n]).abs()))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .unwrap();
        p.remove(k);
    }
    p
}

// ---------- registration and classes ----------

pub(crate) struct Raster {
    pub(crate) w: usize,
    pub(crate) h: usize,
    pub(crate) mpp: f64,
    pub(crate) size: f64,
}

impl Raster {
    pub(crate) fn pt(&self, c: usize, r: usize) -> Vec2 {
        Vec2::new(((c as f64 + 0.5) * self.mpp) as f32, (self.size - (r as f64 + 0.5) * self.mpp) as f32)
    }
    /// Pixel range (c0..c1, r0..r1) of a map-space box grown by `pad` metres.
    pub(crate) fn span(&self, lo: Vec2, hi: Vec2, pad: f64) -> (usize, usize, usize, usize) {
        let c0 = ((lo.x as f64 - pad) / self.mpp).floor().max(0.0) as usize;
        let c1 = (((hi.x as f64 + pad) / self.mpp).ceil().max(0.0) as usize).min(self.w);
        let r0 = ((self.size - hi.y as f64 - pad) / self.mpp).floor().max(0.0) as usize;
        let r1 = (((self.size - lo.y as f64 + pad) / self.mpp).ceil().max(0.0) as usize).min(self.h);
        (c0, c1, r0, r1)
    }
    pub(crate) fn fill_poly(&self, mask: &mut [bool], poly: &[Vec2], pad: f32) {
        let (lo, hi) = crate::scene::bbox(poly);
        let (c0, c1, r0, r1) = self.span(lo, hi, pad as f64 + self.mpp);
        for r in r0..r1 {
            for c in c0..c1 {
                let p = self.pt(c, r);
                if inside(p, poly) || (pad > 0.0 && dist_poly(p, poly) <= pad) {
                    mask[r * self.w + c] = true;
                }
            }
        }
    }
    pub(crate) fn fill_way(&self, mask: &mut [bool], pts: &[Vec2], half: f32) {
        for s in pts.windows(2) {
            let lo = Vec2::new(s[0].x.min(s[1].x), s[0].y.min(s[1].y));
            let hi = Vec2::new(s[0].x.max(s[1].x), s[0].y.max(s[1].y));
            let (c0, c1, r0, r1) = self.span(lo, hi, half as f64 + self.mpp);
            for r in r0..r1 {
                for c in c0..c1 {
                    if dist_seg(self.pt(c, r), s[0], s[1]) <= half {
                        mask[r * self.w + c] = true;
                    }
                }
            }
        }
    }
}

pub(crate) fn ndvi(a: &Aerial, i: usize, nir: bool) -> f32 {
    let (r, g, b) = (a.rgb[i * 3] as f32, a.rgb[i * 3 + 1] as f32, a.rgb[i * 3 + 2] as f32);
    if nir {
        let n = a.nir[i] as f32;
        (n - r) / (n + r + 1.0)
    } else {
        // No near-infrared (NSW, Queensland and Quebec photos): a green-excess stand-in on the same rough scale.
        // Plants are greener than both red and blue; pool water is as blue as it is green, so against red alone every
        // pool read as lawn (0 pools in Mosman).
        let rb = r.max(b);
        (g - rb) / (g + rb + 1.0) * 2.5
    }
}

/// Per elevation grid cell: whether the photo shows plants there (vegetation index over 0.12 at the cell's centre).
/// A raster surface model cannot tell a smooth tree crown from a roof; the photo can.
pub fn veg_cells(g: &crate::lidar::Grids, a: &Aerial) -> Vec<bool> {
    let nir = a.has_nir();
    let mpp = a.m_per_px() as f32;
    (0..g.w * g.h)
        .map(|c| {
            let p = g.centre(c);
            let (col, row) = ((p.x / mpp).floor(), ((a.size as f32 - p.y) / mpp).floor());
            if col < 0.0 || row < 0.0 || col as usize >= a.w || row as usize >= a.h {
                return false;
            }
            ndvi(a, row as usize * a.w + col as usize, nir) > 0.12
        })
        .collect()
}

/// Shift the photo (whole pixels) so footprints sit on roofs. Returns the shifted copy and the shift.
pub(crate) fn register(a: &Aerial, m: &Scene) -> (Aerial, (i64, i64)) {
    register_veg(a, m, 0.12)
}

/// [`register`] with the vegetation index above which a pixel counts as vegetation (not roof).
pub(crate) fn register_veg(a: &Aerial, m: &Scene, veg_ndvi: f32) -> (Aerial, (i64, i64)) {
    let rs = Raster { w: a.w, h: a.h, mpp: a.m_per_px(), size: a.size };
    let mut b = vec![false; a.w * a.h];
    for bd in m.buildings.iter().filter(|b| b.footprint.len() >= 3) {
        rs.fill_poly(&mut b, &bd.footprint, 0.0);
    }
    let nir = a.has_nir();
    let veg: Vec<bool> = (0..a.w * a.h).map(|i| ndvi(a, i, nir) > veg_ndvi).collect();
    let k = (MAX_SHIFT_M / rs.mpp).round() as i64;
    let idx: Vec<usize> = (0..a.w * a.h).filter(|&i| b[i]).collect();
    let mut best = (i64::MIN, (0i64, 0i64));
    for dy in -k..=k {
        for dx in -k..=k {
            let mut score = 0i64;
            for &i in idx.iter().step_by(3) {
                let (c, r) = ((i % a.w) as i64 + dx, (i / a.w) as i64 + dy);
                if c >= 0 && r >= 0 && (c as usize) < a.w && (r as usize) < a.h {
                    score += if veg[r as usize * a.w + c as usize] { -1 } else { 1 };
                }
            }
            // Prefer the smaller shift on a tie.
            let key = score * 64 - (dx.abs() + dy.abs());
            if key > best.0 {
                best = (key, (dx, dy));
            }
        }
    }
    let (mut dx, mut dy) = best.1;
    // A best shift on the edge of the search is no optimum at all (buildings on tree cover drag it outward, Bordeaux:
    // 8.5 m): leave the photo where it is.
    if dx.abs() >= k || dy.abs() >= k {
        dx = 0;
        dy = 0;
    }
    let mut out = a.clone();
    for r in 0..a.h {
        for c in 0..a.w {
            let (sc, sr) = (c as i64 + dx, r as i64 + dy);
            let i = r * a.w + c;
            if sc >= 0 && sr >= 0 && (sc as usize) < a.w && (sr as usize) < a.h {
                let j = sr as usize * a.w + sc as usize;
                out.rgb[i * 3..i * 3 + 3].copy_from_slice(&a.rgb[j * 3..j * 3 + 3]);
                out.nir[i] = a.nir[j];
            } else {
                out.rgb[i * 3..i * 3 + 3].fill(0);
                out.nir[i] = 0;
            }
        }
    }
    (out, (dx, dy))
}

/// Mask a building where the photo shows it. A tall roof leans away from its footprint in an orthophoto
/// (relief displacement), so the roof's own best fit within [`LEAN_M`] is found (most non-vegetation
/// under it, smaller shifts preferred) and everything from the footprint to the leaned roof is masked.
pub(crate) fn lean_mask(rs: &Raster, mask: &mut [bool], poly: &[Vec2], veg: &[bool]) {
    lean_mask_upto(rs, mask, poly, veg, LEAN_M)
}

/// [`lean_mask`] trying leans up to `lean_m` metres.
pub(crate) fn lean_mask_upto(rs: &Raster, mask: &mut [bool], poly: &[Vec2], veg: &[bool], lean_m: f64) {
    let mut own = vec![false; 0];
    let (lo, hi) = crate::scene::bbox(poly);
    let (c0, c1, r0, r1) = rs.span(lo, hi, rs.mpp);
    let mut px: Vec<(i64, i64)> = Vec::new();
    for r in r0..r1 {
        for c in c0..c1 {
            if inside(rs.pt(c, r), poly) {
                px.push((c as i64, r as i64));
            }
        }
    }
    let _ = &mut own;
    if px.is_empty() {
        return;
    }
    let k = (lean_m / rs.mpp).round() as i64;
    let score = |dx: i64, dy: i64| -> f64 {
        let mut s = 0i64;
        let mut n = 0i64;
        for &(c, r) in px.iter().step_by(2) {
            let (cc, rr) = (c + dx, r + dy);
            if cc >= 0 && rr >= 0 && (cc as usize) < rs.w && (rr as usize) < rs.h {
                n += 1;
                s += (!veg[rr as usize * rs.w + cc as usize]) as i64;
            }
        }
        if n == 0 { 0.0 } else { s as f64 / n as f64 - 0.01 * ((dx * dx + dy * dy) as f64).sqrt() }
    };
    let mut best = (score(0, 0), 0i64, 0i64);
    for dy in -k..=k {
        for dx in -k..=k {
            let v = score(dx, dy);
            if v > best.0 + 1e-9 {
                best = (v, dx, dy);
            }
        }
    }
    let steps = best.1.abs().max(best.2.abs()).max(1);
    let pad = (0.5 / rs.mpp).round() as i64;
    for t in 0..=steps {
        let (ox, oy) = ((best.1 * t) as f64 / steps as f64, (best.2 * t) as f64 / steps as f64);
        for &(c, r) in &px {
            for py in -pad..=pad {
                for pxx in -pad..=pad {
                    let (cc, rr) = ((c as f64 + ox).round() as i64 + pxx, (r as f64 + oy).round() as i64 + py);
                    if cc >= 0 && rr >= 0 && (cc as usize) < rs.w && (rr as usize) < rs.h {
                        mask[rr as usize * rs.w + cc as usize] = true;
                    }
                }
            }
        }
    }
}

/// Largest roof lean tried per building after the photo's overall shift, metres.
pub const LEAN_M: f64 = 2.4;

/// Local standard deviation of `v` in a (2k+1)^2 window, via summed-area tables.
pub(crate) fn local_std(v: &[f32], w: usize, h: usize, k: usize) -> Vec<f32> {
    let mut s = vec![0f64; (w + 1) * (h + 1)];
    let mut s2 = vec![0f64; (w + 1) * (h + 1)];
    for r in 0..h {
        for c in 0..w {
            let x = v[r * w + c] as f64;
            let i = (r + 1) * (w + 1) + c + 1;
            s[i] = x + s[i - 1] + s[i - (w + 1)] - s[i - (w + 1) - 1];
            s2[i] = x * x + s2[i - 1] + s2[i - (w + 1)] - s2[i - (w + 1) - 1];
        }
    }
    let mut out = vec![0f32; w * h];
    for r in 0..h {
        for c in 0..w {
            let (r0, r1, c0, c1) = (r.saturating_sub(k), (r + k + 1).min(h), c.saturating_sub(k), (c + k + 1).min(w));
            let n = ((r1 - r0) * (c1 - c0)) as f64;
            let sum = |t: &[f64]| t[r1 * (w + 1) + c1] - t[r0 * (w + 1) + c1] - t[r1 * (w + 1) + c0] + t[r0 * (w + 1) + c0];
            let mean = sum(&s) / n;
            out[r * w + c] = (sum(&s2) / n - mean * mean).max(0.0).sqrt() as f32;
        }
    }
    out
}

pub(crate) fn box_blur(v: &[f32], w: usize, h: usize, k: usize) -> Vec<f32> {
    let mut tmp = vec![0f32; w * h];
    for r in 0..h {
        for c in 0..w {
            let (c0, c1) = (c.saturating_sub(k), (c + k + 1).min(w));
            tmp[r * w + c] = v[r * w + c0..r * w + c1].iter().sum::<f32>() / (c1 - c0) as f32;
        }
    }
    let mut out = vec![0f32; w * h];
    for r in 0..h {
        for c in 0..w {
            let (r0, r1) = (r.saturating_sub(k), (r + k + 1).min(h));
            out[r * w + c] = (r0..r1).map(|q| tmp[q * w + c]).sum::<f32>() / (r1 - r0) as f32;
        }
    }
    out
}

/// Classify every pixel of the (registered) photo.
fn classes(a: &Aerial, m: &Scene, shift: (i64, i64), ndsm: Option<&crate::models::Ndsm>) -> (ClassMap, Vec<f32>) {
    let rs = Raster { w: a.w, h: a.h, mpp: a.m_per_px(), size: a.size };
    let n = a.w * a.h;
    let (mut bmask, mut wmask, mut water) = (vec![false; n], vec![false; n], vec![false; n]);
    let nir_ok = a.has_nir();
    let veg: Vec<bool> = (0..n).map(|i| ndvi(a, i, nir_ok) > 0.12).collect();
    for b in &m.buildings {
        lean_mask(&rs, &mut bmask, &b.footprint, &veg);
    }
    for ways in [&m.roads, &m.alleys, &m.paths, &m.railways] {
        for w in ways.iter() {
            rs.fill_way(&mut wmask, &w.points, w.width / 2.0 + 0.3);
        }
    }
    for ar in m.areas.iter().filter(|a| a.kind == crate::scene::AreaKind::Water) {
        rs.fill_poly(&mut water, &ar.polygon, 0.0);
    }
    // The ground surface model (`surface`), on the registered photo and the masks above.
    let dumping = std::env::var_os("AREA_DESCRIBER_DUMP").is_some_and(|d| !d.is_empty());
    let net = crate::surface::surface_net();
    let surf = if dumping || net.is_some() {
        let (sn, _, sin) = crate::models::surface_input(a, &bmask, &wmask, &water, ndsm);
        if dumping {
            crate::models::dump_surface(a, sn, &sin, (-shift.0 as f64 * rs.mpp, shift.1 as f64 * rs.mpp));
        }
        let out = net.map(|m| (sn, m.classes(), m.run(sn, &sin)));
        if let (true, Some((n, nc, prob))) = (dumping, &out) {
            // The model's classes (argmax), to check this inference against the Python one.
            let arg: Vec<u8> = (0..n * n).map(|q| (0..*nc).max_by(|&x, &y| prob[x * n * n + q].total_cmp(&prob[y * n * n + q])).unwrap_or(0) as u8).collect();
            if let Some(dir) = std::env::var_os("AREA_DESCRIBER_DUMP") {
                let _ = std::fs::write(std::path::Path::new(&dir).join("surface_pred.bin"), arg);
            }
        }
        out
    } else {
        None
    };
    let nir = a.has_nir();
    let tex_src: Vec<f32> = (0..n).map(|i| if nir { a.nir[i] as f32 } else { a.rgb[i * 3 + 1] as f32 }).collect();
    let k = ((0.75 / rs.mpp).round() as usize).max(1);
    // Texture and brightness are judged over about a metre, so a crown is not speckled with "lawn".
    let k2 = ((0.6 / rs.mpp).round() as usize).max(1);
    let tex = box_blur(&local_std(&tex_src, a.w, a.h, k), a.w, a.h, k2);
    let bright_src: Vec<f32> = (0..n).map(|i| (a.rgb[i * 3] as f32 + a.rgb[i * 3 + 1] as f32 + a.rgb[i * 3 + 2] as f32) / 3.0).collect();
    let bright_b = box_blur(&bright_src, a.w, a.h, k2);
    let mut px = vec![Px::Unknown; n];
    for i in 0..n {
        let [r, g, b] = [a.rgb[i * 3] as f32, a.rgb[i * 3 + 1] as f32, a.rgb[i * 3 + 2] as f32];
        if r + g + b < 6.0 {
            continue; // no data
        }
        px[i] = if bmask[i] {
            Px::Building
        } else if water[i] {
            Px::Water
        } else if wmask[i] {
            Px::Way
        } else {
            let v = ndvi(a, i, nir);
            let bright = (r + g + b) / 3.0;
            let sat = r.max(g).max(b) - r.min(g).min(b);
            // Pool water is cyan: saturated (California) or pale and very bright (Massachusetts: brightness 186-230,
            // saturation 32-58). Shade on 2022 California NAIP is a dim grey-blue that passes the bare hue test (5.8 %
            // of the Livermore square did, 638 "pools"), and solar panels are navy with green barely above red; neither
            // is that bright. Livermore: 15 blobs, 14 plain pools by eye; Framingham keeps its five.
            let cyan = (g > r + 30.0 && bright > 80.0 && sat > 40.0) || (g > r + 20.0 && bright > 150.0);
            // Water absorbs near-infrared, but a small pool among trees takes the trees' infrared on the 0.6 m photo
            // (a Livermore pool: NIR 134 against red 52). Deep cyan is never a plant, so it passes with more.
            let deep_cyan = b > r + 60.0 && g > r + 40.0 && sat > 60.0;
            if b > r + 25.0 && b + 12.0 >= g && cyan && (v < 0.02 || (deep_cyan && v < 0.5)) {
                Px::Pool
            } else if v > 0.14 {
                if bright < 42.0 {
                    Px::Shadow
                } else if tex[i] > 11.0 || bright_b[i] < 72.0 {
                    Px::Canopy
                } else {
                    Px::Lawn
                }
            } else if bright < 48.0 {
                if v > 0.04 {
                    Px::Shadow
                } else {
                    Px::Dark
                }
            } else if r > b + 16.0 && r + 6.0 >= g && sat > 16.0 && bright < 185.0 {
                Px::Soil
            } else if sat < 30.0 && bright > 90.0 {
                Px::Paved
            } else {
                Px::Unknown
            }
        };
    }
    // The model decides the ground: paved, pervious, water or bare. The colour classes stay where they agree with it
    // (canopy, shadow and lawn are all pervious; a pool is water) and refine it (dark pervious pieces are trampolines).
    if let Some((sn, nc, prob)) = &surf {
        let cell = crate::models::SURF_MPP;
        for r in 0..a.h {
            let j = (((r as f64 + 0.5) * rs.mpp / cell) as usize).min(sn - 1);
            for c in 0..a.w {
                let i = r * a.w + c;
                if matches!(px[i], Px::Building | Px::Way | Px::Water) || (a.rgb[i * 3] as u32 + a.rgb[i * 3 + 1] as u32 + a.rgb[i * 3 + 2] as u32) < 6 {
                    continue;
                }
                let k = (((c as f64 + 0.5) * rs.mpp / cell) as usize).min(sn - 1);
                let q = j * sn + k;
                let best = (0..*nc).max_by(|&x, &y| prob[x * sn * sn + q].total_cmp(&prob[y * sn * sn + q])).unwrap_or(1);
                px[i] = match (crate::models::SURF_CLASSES[best], px[i]) {
                    ("paved", Px::Pool) => Px::Pool,
                    ("paved", _) => Px::Paved,
                    ("pervious", Px::Paved | Px::Unknown | Px::Pool) => Px::Lawn,
                    ("pervious", k) => k,
                    // Water where the colours do not see a plant, shade or soil (Balma: every water pixel as pool
                    // water took pool precision from 72 % to 60 %).
                    ("water", Px::Pool | Px::Unknown | Px::Paved | Px::Dark) => Px::Pool,
                    ("water", k) => k,
                    ("bare", Px::Paved | Px::Unknown | Px::Lawn | Px::Pool) => Px::Soil,
                    (_, k) => k,
                };
            }
        }
    }
    let mpp = rs.mpp;
    (
        ClassMap { w: a.w, h: a.h, px, mpp, size: a.size, shift_m: (-shift.0 as f64 * mpp, shift.1 as f64 * mpp) },
        tex_src,
    )
}

// ---------- components ----------

struct Piece {
    px: Vec<usize>,
    /// Touches a way pixel (8-neighbourhood).
    by_way: bool,
    /// Share of its pixels next to a building pixel.
    by_building: f64,
}

/// Connected pieces of `want` (8-connected), at least `min_px` pixels, in scan order.
fn pieces(cm: &ClassMap, want: &[Px], min_px: usize) -> Vec<Piece> {
    let (w, h) = (cm.w, cm.h);
    let mut seen = vec![false; w * h];
    let mut out = Vec::new();
    let mut stack = Vec::new();
    for s in 0..w * h {
        if seen[s] || !want.contains(&cm.px[s]) {
            continue;
        }
        seen[s] = true;
        stack.push(s);
        let mut p = Piece { px: Vec::new(), by_way: false, by_building: 0.0 };
        let mut edge = 0usize;
        while let Some(i) = stack.pop() {
            p.px.push(i);
            let (c, r) = ((i % w) as i64, (i / w) as i64);
            let mut at_b = false;
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let Some(k) = cm.get(c + dx, r + dy) else { continue };
                    let j = (r + dy) as usize * w + (c + dx) as usize;
                    if k == Px::Way {
                        p.by_way = true;
                    }
                    at_b |= k == Px::Building;
                    if !seen[j] && want.contains(&k) {
                        seen[j] = true;
                        stack.push(j);
                    }
                }
            }
            edge += at_b as usize;
        }
        p.by_building = edge as f64 / p.px.len().max(1) as f64;
        if p.px.len() >= min_px {
            p.px.sort_unstable();
            out.push(p);
        }
    }
    out
}

struct Shape {
    area: f64,
    centre: Vec2,
    /// Rectangle corners, width, length (metres).
    rect: (Vec<(f64, f64)>, f64, f64),
    hull: Vec<(f64, f64)>,
    /// Pixel area over rectangle area.
    fill: f64,
}

fn shape(cm: &ClassMap, p: &Piece) -> Shape {
    let half = cm.mpp / 2.0;
    let mut pts = Vec::with_capacity(p.px.len() * 4);
    let (mut sx, mut sy) = (0.0, 0.0);
    for &i in &p.px {
        let q = cm.at(i % cm.w, i / cm.w);
        let (x, y) = (q.x as f64, q.y as f64);
        sx += x;
        sy += y;
        // Pixel corners on the outline only matter for the hull; all four corners keep it exact.
        pts.extend_from_slice(&[(x - half, y - half), (x + half, y - half), (x + half, y + half), (x - half, y + half)]);
    }
    let n = p.px.len() as f64;
    let area = n * cm.mpp * cm.mpp;
    let hl = hull(pts);
    let rect = min_rect(&hl);
    let ra = (rect.1 * rect.2).max(1e-9);
    Shape { area, centre: Vec2::new((sx / n) as f32, (sy / n) as f32), fill: area / ra, rect, hull: hl }
}

/// The piece's own outline: its outer boundary along pixel edges (the longest loop), simplified to within a third
/// of a pixel-metre. With the ground model a paved piece is as irregular as the paving, and its hull spread over the
/// lawn beside it (Winterthur: 3.8 % of yard pixels called paved where the model said lawn).
fn traced(cm: &ClassMap, p: &Piece, size: f64) -> Vec<Vec2> {
    use std::collections::{HashMap, HashSet};
    let set: HashSet<usize> = p.px.iter().copied().collect();
    let inside = |c: i64, r: i64| c >= 0 && r >= 0 && (c as usize) < cm.w && (r as usize) < cm.h && set.contains(&(r as usize * cm.w + c as usize));
    // Directed boundary edges between pixel corners (corner (c, r) is the pixel's top-left), piece on the right.
    let mut next: HashMap<(i64, i64), Vec<(i64, i64)>> = HashMap::new();
    for &i in &p.px {
        let (c, r) = ((i % cm.w) as i64, (i / cm.w) as i64);
        if !inside(c, r - 1) {
            next.entry((c, r)).or_default().push((c + 1, r));
        }
        if !inside(c + 1, r) {
            next.entry((c + 1, r)).or_default().push((c + 1, r + 1));
        }
        if !inside(c, r + 1) {
            next.entry((c + 1, r + 1)).or_default().push((c, r + 1));
        }
        if !inside(c - 1, r) {
            next.entry((c, r + 1)).or_default().push((c, r));
        }
    }
    let mut best: Vec<(i64, i64)> = Vec::new();
    let mut starts: Vec<(i64, i64)> = next.keys().copied().collect();
    starts.sort();
    for s0 in starts {
        while next.get(&s0).is_some_and(|v| !v.is_empty()) {
            let mut lp = vec![s0];
            let mut cur = s0;
            loop {
                let Some(v) = next.get_mut(&cur) else { break };
                let Some(n) = v.pop() else { break };
                if n == s0 {
                    break;
                }
                lp.push(n);
                cur = n;
                if lp.len() > 4 * p.px.len() + 8 {
                    break;
                }
            }
            if lp.len() > best.len() {
                best = lp;
            }
        }
    }
    let pts: Vec<(f64, f64)> = best.iter().map(|&(c, r)| (c as f64 * cm.mpp, size - r as f64 * cm.mpp)).collect();
    let pts = douglas_peucker(&pts, cm.mpp * 0.6);
    pts.iter().map(|&(x, y)| Vec2::new(x.clamp(0.0, size) as f32, y.clamp(0.0, size) as f32)).collect()
}

fn douglas_peucker(pts: &[(f64, f64)], tol: f64) -> Vec<(f64, f64)> {
    if pts.len() < 4 {
        return pts.to_vec();
    }
    // Closed ring: split at the point farthest from the first.
    let far = (1..pts.len()).max_by(|&a, &b| {
        let d = |k: usize| (pts[k].0 - pts[0].0).hypot(pts[k].1 - pts[0].1);
        d(a).total_cmp(&d(b))
    }).unwrap_or(1);
    fn rec(p: &[(f64, f64)], tol: f64, out: &mut Vec<(f64, f64)>) {
        let (a, b) = (p[0], p[p.len() - 1]);
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let l = dx.hypot(dy).max(1e-9);
        let (mut k, mut dm) = (0, 0.0);
        for (i, q) in p.iter().enumerate().take(p.len() - 1).skip(1) {
            let d = ((q.0 - a.0) * dy - (q.1 - a.1) * dx).abs() / l;
            if d > dm {
                dm = d;
                k = i;
            }
        }
        if dm > tol && k > 0 {
            rec(&p[..=k], tol, out);
            rec(&p[k..], tol, out);
        } else {
            out.push(a);
        }
    }
    let mut out = Vec::new();
    let mut first: Vec<(f64, f64)> = pts[..=far].to_vec();
    let mut second: Vec<(f64, f64)> = pts[far..].to_vec();
    second.push(pts[0]);
    rec(&first, tol, &mut out);
    rec(&second, tol, &mut out);
    first.clear();
    out
}

fn outline(s: &Shape, size: f64) -> Vec<Vec2> {
    let src = if s.fill >= 0.72 { s.rect.0.clone() } else { simplify(s.hull.clone(), 14) };
    src.iter().map(|&(x, y)| Vec2::new(x.clamp(0.0, size) as f32, y.clamp(0.0, size) as f32)).collect()
}

pub(crate) fn circle(c: Vec2, r: f32, size: f64) -> Vec<Vec2> {
    (0..12)
        .map(|k| {
            let a = std::f32::consts::TAU * k as f32 / 12.0;
            Vec2::new((c.x + r * a.cos()).clamp(0.0, size as f32), (c.y + r * a.sin()).clamp(0.0, size as f32))
        })
        .collect()
}

/// The lot holding a point, if any.
pub(crate) fn lot_of<'a>(lots: &'a [Lot], p: Vec2) -> Option<&'a Lot> {
    lots.iter().find(|l| inside(p, &l.outline))
}

/// The main building of a lot: the largest non-outbuilding footprint whose centre is inside it.
pub(crate) fn main_building<'a>(m: &'a Scene, lot: &Lot) -> Option<&'a [Vec2]> {
    m.buildings
        .iter()
        .filter(|b| !matches!(b.kind, crate::scene::BuildingKind::Shed | crate::scene::BuildingKind::Garage))
        .filter(|b| {
            let n = b.footprint.len() as f32;
            let c = Vec2::new(b.footprint.iter().map(|p| p.x).sum::<f32>() / n, b.footprint.iter().map(|p| p.y).sum::<f32>() / n);
            inside(c, &lot.outline)
        })
        .max_by(|a, b| crate::scene::signed_area(&a.footprint).abs().total_cmp(&crate::scene::signed_area(&b.footprint).abs()))
        .map(|b| b.footprint.as_slice())
}

pub(crate) fn near_building(m: &Scene, p: &[Vec2], r: f32) -> bool {
    m.buildings.iter().any(|b| p.iter().any(|q| dist_poly(*q, &b.footprint) <= r))
}

/// The median colour of the roof pixels inside a footprint (1 m in from its edge) on the registered photo.
fn roof_colour(reg: &Aerial, cm: &ClassMap, fp: &[Vec2]) -> Option<([u8; 3], f32)> {
    let mpp = cm.mpp as f32;
    let (lo, hi) = crate::scene::bbox(fp);
    let c0 = (lo.x / mpp).floor().max(0.0) as usize;
    let c1 = ((hi.x / mpp).ceil().max(0.0) as usize).min(cm.w);
    let r0 = ((cm.size as f32 - hi.y) / mpp).floor().max(0.0) as usize;
    let r1 = (((cm.size as f32 - lo.y) / mpp).ceil().max(0.0) as usize).min(cm.h);
    let (mut rs, mut gs, mut bs) = (Vec::new(), Vec::new(), Vec::new());
    let mut total = 0usize;
    for r in r0..r1 {
        for c in c0..c1 {
            let p = cm.at(c, r);
            if !inside(p, fp) || fp.iter().enumerate().any(|(i, a)| dist_seg(p, *a, fp[(i + 1) % fp.len()]) < 1.0) {
                continue;
            }
            total += 1;
            if cm.px[r * cm.w + c] != Px::Building {
                continue;
            }
            let k = (r * reg.w + c) * 3;
            rs.push(reg.rgb[k]);
            gs.push(reg.rgb[k + 1]);
            bs.push(reg.rgb[k + 2]);
        }
    }
    if rs.len() < 6 {
        return None;
    }
    let med = |v: &mut Vec<u8>| {
        v.sort_unstable();
        v[v.len() / 2]
    };
    let share = rs.len() as f32 / total.max(1) as f32;
    Some(([med(&mut rs), med(&mut gs), med(&mut bs)], share))
}

/// Whether a roof colour reads as clay tile (terracotta red-orange, not brown shingle or grey).
pub fn terracotta(rgb: [u8; 3]) -> bool {
    let (r, g, b) = (rgb[0] as f32, rgb[1] as f32, rgb[2] as f32);
    let lum = 0.3 * r + 0.59 * g + 0.11 * b;
    r > g + 22.0 && r > b + 35.0 && lum > 70.0
}

/// A painted sheet-metal roof seen from above: clearly green or blue (standing seam on a church, a hall, a barn), not
/// the grey or brown of shingle or the orange of tile.
pub fn metal_roof(rgb: [u8; 3]) -> bool {
    let (r, g, b) = (rgb[0] as i32, rgb[1] as i32, rgb[2] as i32);
    (g > r + 18 && g >= b + 5) || (b > r + 25 && b > g + 5)
}

/// A roof colour warmer than grey (red over blue and green): weathered clay tile in a 0.6 m photo, or brown shingle.
pub fn warm_roof(rgb: [u8; 3]) -> bool {
    let (r, g, b) = (rgb[0] as i32, rgb[1] as i32, rgb[2] as i32);
    r - b >= 10 && r >= g + 3 && r > 70
}

/// Run the whole detection on a photo of the map square.
pub fn detect(a: &Aerial, m: &Scene, ndsm: Option<&crate::models::Ndsm>) -> Detections {
    let (reg, shift) = register(a, m);
    let (cm, tex_src) = classes(&reg, m, shift, ndsm);
    let size = cm.size;
    let px_m2 = cm.mpp * cm.mpp;
    let fine = cm.mpp <= 0.45;
    let model = crate::surface::surface_net().is_some();
    let mut objects = Vec::new();
    let mut sheds = Vec::new();
    let obj = |kind: YardKind, outline: Vec<Vec2>| YardObject { kind, outline, height_m: kind.default_height_m(), source: Source::Aerial };
    let residential_or_none = |c: Vec2| m.lots.is_empty() || lot_of(&m.lots, c).is_some_and(|l| l.residential);

    // Pools and hot tubs.
    for p in pieces(&cm, &[Px::Pool], (1.8 / px_m2).ceil() as usize) {
        let s = shape(&cm, &p);
        if s.area > 250.0 {
            continue;
        }
        let kind = if s.area < 7.5 && s.rect.2 < 3.6 { YardKind::HotTub } else { YardKind::Pool };
        if kind == YardKind::Pool && s.area < 9.0 {
            continue;
        }
        objects.push(obj(kind, outline(&s, size)));
    }

    // Paving: driveways (touching a way), patios; small rectangles away from the house near the lot line are sheds.
    for p in pieces(&cm, &[Px::Paved], (4.0 / px_m2).ceil() as usize) {
        let s = shape(&cm, &p);
        if !residential_or_none(s.centre) || s.area > 400.0 {
            continue;
        }
        // With the ground model, an irregular piece keeps its own outline (its rectangle where it fills it).
        let ol = if model && s.fill < 0.72 { traced(&cm, &p, size) } else { outline(&s, size) };
        // A thin strip hugging a wall is roof edge or the registration's leftovers, not paving.
        // A big flat rectangle glued to a house is roof the footprint misses (an unmapped wing or porch roof).
        if s.rect.1 < 1.5 || (p.by_building > 0.25 && s.area < 12.0) || (p.by_building > 0.08 && s.area > 30.0 && s.fill > 0.7) {
            continue;
        }
        if shed_like(m, &s, &ol, fine) {
            sheds.push(ol);
        } else if p.by_way {
            objects.push(obj(YardKind::Driveway, ol));
        } else if s.area >= 5.0 {
            objects.push(obj(YardKind::Patio, ol));
        }
    }

    // Soil, mulch and timber: decks against the house, beds elsewhere.
    for p in pieces(&cm, &[Px::Soil], (1.2 / px_m2).ceil() as usize) {
        let s = shape(&cm, &p);
        if !residential_or_none(s.centre) || s.area > 80.0 {
            continue;
        }
        let ol = outline(&s, size);
        if s.rect.1 < 0.9 || (p.by_building > 0.2 && s.area < 5.0) {
            continue;
        }
        let at_house = near_building(m, &ol, 1.2);
        if at_house && s.area >= 5.0 && s.fill >= 0.6 {
            objects.push(obj(YardKind::Deck, ol));
        } else if shed_like(m, &s, &ol, fine) {
            sheds.push(ol);
        } else if fine && s.fill >= 0.7 && s.area <= 14.0 && s.rect.2 >= 1.4 * s.rect.1.max(0.3) && s.rect.1 <= 2.0 {
            objects.push(obj(YardKind::RaisedBed, ol));
        } else if s.area >= if fine { 3.0 } else { 4.0 } && s.area <= 25.0 && s.rect.1 <= 3.0 && !at_house && s.fill >= 0.45 && p.by_building == 0.0 {
            // A bed is a border or a plot: up to 25 m2 and 3 m across. A bigger soil-coloured piece is a brown lawn,
            // bare ground or gravel (Atlanta audit: 5 of 7 photo beds were lawn, asphalt or gravel at 49-74 m2).
            objects.push(obj(YardKind::GardenBed, ol));
        }
    }

    // Dark objects: trampolines (round, on grass) and dark asphalt driveways.
    for p in pieces(&cm, &[Px::Dark], (5.0 / px_m2).ceil() as usize) {
        let s = shape(&cm, &p);
        if !residential_or_none(s.centre) {
            continue;
        }
        let r_eq = (s.area / std::f64::consts::PI).sqrt();
        let roundness = s.area / (std::f64::consts::PI * (s.rect.2 / 2.0).powi(2)).max(1e-9);
        if fine && (6.0..=24.0).contains(&s.area) && roundness >= 0.6 && s.rect.2 / s.rect.1.max(0.1) < 1.35 && !p.by_way {
            objects.push(obj(YardKind::Trampoline, circle(s.centre, r_eq as f32, size)));
        } else if p.by_way && s.area >= 12.0 && s.area <= 300.0 && crate::surface::surface_net().is_none() {
            // (With the ground model, dark paving is already paved: what stays dark is shade or plants.)
            objects.push(obj(YardKind::Driveway, outline(&s, size)));
        }
    }

    let trees = tree_tops(&cm, &tex_src);
    let roof_rgb = m.buildings.iter().map(|b| roof_colour(&reg, &cm, &b.footprint)).collect();
    Detections { objects, sheds, trees, classes: cm, roof_rgb }
}

/// A small, compact rectangle that stands off the house and close to a lot line: a shed or garage roof.
fn shed_like(m: &Scene, s: &Shape, ol: &[Vec2], fine: bool) -> bool {
    if !(4.0..=36.0).contains(&s.area) || s.fill < 0.8 || s.rect.2 > 3.0 * s.rect.1.max(0.5) || s.rect.1 < 1.6 {
        return false;
    }
    let Some(lot) = lot_of(&m.lots, s.centre) else { return false };
    let off_house = main_building(m, lot).is_none_or(|f| ol.iter().all(|q| dist_poly(*q, f) >= 3.0));
    let by_line = (0..lot.outline.len()).any(|i| dist_seg(s.centre, lot.outline[i], lot.outline[(i + 1) % lot.outline.len()]) <= 4.5);
    off_house && by_line && (fine || s.area >= 8.0)
}

/// Tree crowns from the canopy mask: a crown's centre is the point farthest from the canopy's edge, so
/// crowns are local maxima of the distance to the nearest non-canopy pixel (near-infrared breaks ties), and
/// that distance is the crown radius. Tops closer than most of a crown radius are one tree.
fn tree_tops(cm: &ClassMap, src: &[f32]) -> Vec<(Vec2, f32)> {
    let (w, h) = (cm.w, cm.h);
    let mpp = cm.mpp as f32;
    let canopy: Vec<bool> = cm.px.iter().map(|p| matches!(p, Px::Canopy | Px::Shadow)).collect();
    // Chamfer distance transform (3-4), in pixels.
    let big = 1.0e6f32;
    let mut dt: Vec<f32> = canopy.iter().map(|&c| if c { big } else { 0.0 }).collect();
    for r in 0..h {
        for c in 0..w {
            let i = r * w + c;
            if dt[i] == 0.0 {
                continue;
            }
            let mut v = dt[i];
            if c > 0 { v = v.min(dt[i - 1] + 1.0); } else { v = v.min(1.0); }
            if r > 0 {
                v = v.min(dt[i - w] + 1.0);
                if c > 0 { v = v.min(dt[i - w - 1] + 1.4); }
                if c + 1 < w { v = v.min(dt[i - w + 1] + 1.4); }
            } else {
                v = v.min(1.0);
            }
            dt[i] = v;
        }
    }
    for r in (0..h).rev() {
        for c in (0..w).rev() {
            let i = r * w + c;
            if dt[i] == 0.0 {
                continue;
            }
            let mut v = dt[i];
            if c + 1 < w { v = v.min(dt[i + 1] + 1.0); } else { v = v.min(1.0); }
            if r + 1 < h {
                v = v.min(dt[i + w] + 1.0);
                if c + 1 < w { v = v.min(dt[i + w + 1] + 1.4); }
                if c > 0 { v = v.min(dt[i + w - 1] + 1.4); }
            } else {
                v = v.min(1.0);
            }
            dt[i] = v;
        }
    }
    let k = ((0.6 / cm.mpp).round() as usize).max(1);
    let nir = box_blur(src, w, h, k);
    let score: Vec<f32> = (0..w * h).map(|i| dt[i] * mpp + nir[i] * 0.002).collect();
    let mut cands: Vec<(f32, usize)> = Vec::new();
    for r in 0..h {
        for c in 0..w {
            let i = r * w + c;
            let d = dt[i] * mpp;
            if d < 1.0 {
                continue;
            }
            let rad = ((d * 0.6).max(1.5) / mpp).round() as i64;
            let v = score[i];
            let mut top = true;
            'win: for dy in -rad..=rad {
                for dx in -rad..=rad {
                    let (cc, rr) = (c as i64 + dx, r as i64 + dy);
                    if (dx, dy) != (0, 0) && cc >= 0 && rr >= 0 && (cc as usize) < w && (rr as usize) < h {
                        let j = rr as usize * w + cc as usize;
                        if score[j] > v || (score[j] == v && j < i) {
                            top = false;
                            break 'win;
                        }
                    }
                }
            }
            if top {
                cands.push((d, i));
            }
        }
    }
    cands.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    let mut tops: Vec<(Vec2, f32)> = Vec::new();
    for (d, i) in cands {
        let p = cm.at(i % w, i / w);
        if tops.iter().all(|(q, e)| (q.x - p.x).hypot(q.y - p.y) >= (0.8 * e.max(d)).max(3.0)) {
            tops.push((p, d));
        }
    }
    tops.into_iter().map(|(p, d)| (p, (d + 0.6).clamp(1.2, 9.0))).collect()
}
