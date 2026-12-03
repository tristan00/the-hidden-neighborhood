
use crate::aerial::Aerial;
use crate::cover::{Cover, Kind};
use crate::ground::{self, Ground};
use crate::raster;
use crate::scene::{Lot, Scene, Source, Vec2, YardKind, YardObject};
use area::geom::{bbox, centroid, convex_hull, dist_seg, dist_to_boundary, dist_to_polygon, min_rect, point_in_polygon, signed_area, simplify_ring};
use rayon::prelude::*;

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
    Gravel = 11,
    Drive = 12,
}

pub struct ClassMap {
    pub w: usize,
    pub h: usize,
    pub px: Vec<Px>,
    pub mpp: f64,
    pub size: f64,
    pub shift_m: (f64, f64),
    pub has_nir: bool,
}

impl ClassMap {
    fn at(&self, c: usize, r: usize) -> Vec2 {
        Vec2::new(((c as f64 + 0.5) * self.mpp) as f32, (self.size - (r as f64 + 0.5) * self.mpp) as f32)
    }
    fn get(&self, c: i64, r: i64) -> Option<Px> {
        (c >= 0 && r >= 0 && (c as usize) < self.w && (r as usize) < self.h).then(|| self.px[r as usize * self.w + c as usize])
    }
    pub fn class_at(&self, p: Vec2) -> Option<Px> {
        self.get((p.x as f64 / self.mpp).floor() as i64, ((self.size - p.y as f64) / self.mpp).floor() as i64)
    }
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

pub struct Detections {
    pub objects: Vec<YardObject>,
    pub sheds: Vec<Vec<Vec2>>,
    pub trees: Vec<(Vec2, f32)>,
    pub classes: ClassMap,
    pub roof_rgb: Vec<Option<([u8; 3], f32)>>,
}


pub(crate) fn simplify(mut p: Vec<Vec2>, max: usize) -> Vec<Vec2> {
    while p.len() > max {
        let n = p.len();
        let (k, _) = (0..n)
            .map(|i| (i, (p[i] - p[(i + n - 1) % n]).cross(p[(i + 1) % n] - p[(i + n - 1) % n]).abs()))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .unwrap();
        p.remove(k);
    }
    p
}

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
    pub(crate) fn span(&self, lo: Vec2, hi: Vec2, pad: f64) -> (usize, usize, usize, usize) {
        let c0 = ((lo.x as f64 - pad) / self.mpp).floor().max(0.0) as usize;
        let c1 = (((hi.x as f64 + pad) / self.mpp).ceil().max(0.0) as usize).min(self.w);
        let r0 = ((self.size - hi.y as f64 - pad) / self.mpp).floor().max(0.0) as usize;
        let r1 = (((self.size - lo.y as f64 + pad) / self.mpp).ceil().max(0.0) as usize).min(self.h);
        (c0, c1, r0, r1)
    }
    pub(crate) fn fill_poly(&self, mask: &mut [bool], poly: &[Vec2]) {
        raster::fill_poly(self.w, self.h, self.mpp as f32, self.size as f32, true, poly, mask, true);
    }
    pub(crate) fn fill_way(&self, mask: &mut [bool], pts: &[Vec2], half: f32) {
        raster::fill_way(self.w, self.h, self.mpp as f32, self.size as f32, true, pts, half, mask, true);
    }
}

pub(crate) fn ndvi(a: &Aerial, i: usize, nir: bool) -> f32 {
    let (r, g, b) = (a.rgb[i * 3] as f32, a.rgb[i * 3 + 1] as f32, a.rgb[i * 3 + 2] as f32);
    if nir {
        let n = a.nir[i] as f32;
        (n - r) / (n + r + 1.0)
    } else {
        let rb = r.max(b);
        (g - rb) / (g + rb + 1.0) * 2.5
    }
}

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

pub(crate) fn register(a: &Aerial, m: &Scene) -> (Aerial, (i64, i64)) {
    register_veg(a, m, 0.12)
}

pub(crate) fn register_veg(a: &Aerial, m: &Scene, veg_ndvi: f32) -> (Aerial, (i64, i64)) {
    let rs = Raster { w: a.w, h: a.h, mpp: a.m_per_px(), size: a.size };
    let mut b = vec![false; a.w * a.h];
    for bd in m.buildings.iter().filter(|b| b.footprint.len() >= 3) {
        rs.fill_poly(&mut b, &bd.footprint);
    }
    let nir = a.has_nir();
    let veg: Vec<bool> = (0..a.w * a.h).into_par_iter().map(|i| ndvi(a, i, nir) > veg_ndvi).collect();
    let k = (MAX_SHIFT_M / rs.mpp).round() as i64;
    let idx: Vec<usize> = (0..a.w * a.h).filter(|&i| b[i]).collect();
    let eval = |dx: i64, dy: i64, step: usize| -> i64 {
        let mut score = 0i64;
        for &i in idx.iter().step_by(step) {
            let (c, r) = ((i % a.w) as i64 + dx, (i / a.w) as i64 + dy);
            if c >= 0 && r >= 0 && (c as usize) < a.w && (r as usize) < a.h {
                score += if veg[r as usize * a.w + c as usize] { -1 } else { 1 };
            }
        }
        score * 64 - (dx.abs() + dy.abs())
    };
    let coarse_step = if k > 12 { 4i64 } else { 1 };
    let coarse_shifts: Vec<(i64, i64)> = (-k..=k)
        .step_by(coarse_step as usize)
        .flat_map(|dy| (-k..=k).step_by(coarse_step as usize).map(move |dx| (dx, dy)))
        .collect();
    let (_, (cx, cy)) = coarse_shifts
        .par_iter()
        .map(|&(dx, dy)| (eval(dx, dy, if coarse_step > 1 { 12 } else { 3 }), (dx, dy)))
        .max_by_key(|v| v.0)
        .unwrap_or((i64::MIN, (0, 0)));
    let (mut dx, mut dy) = if coarse_step > 1 {
        let fine_shifts: Vec<(i64, i64)> = ((cy - coarse_step).max(-k)..=(cy + coarse_step).min(k))
            .flat_map(|y| ((cx - coarse_step).max(-k)..=(cx + coarse_step).min(k)).map(move |x| (x, y)))
            .collect();
        fine_shifts
            .par_iter()
            .map(|&(x, y)| (eval(x, y, 3), (x, y)))
            .max_by_key(|v| v.0)
            .map_or((0, 0), |v| v.1)
    } else {
        (cx, cy)
    };
    if dx.abs() >= k || dy.abs() >= k {
        dx = 0;
        dy = 0;
    }
    let mut out = a.clone();
    let shift_plane = |src: &[u8], dst: &mut [u8], ch: usize| {
        if src.is_empty() {
            return;
        }
        dst.par_chunks_mut(a.w * ch).enumerate().for_each(|(r, dst_row)| {
            let sr = r as i64 + dy;
            if sr < 0 || (sr as usize) >= a.h {
                dst_row.fill(0);
                return;
            }
            let srow = &src[sr as usize * a.w * ch..(sr as usize + 1) * a.w * ch];
            for c in 0..a.w {
                let sc = c as i64 + dx;
                if sc >= 0 && (sc as usize) < a.w {
                    let s = sc as usize * ch;
                    dst_row[c * ch..(c + 1) * ch].copy_from_slice(&srow[s..s + ch]);
                } else {
                    dst_row[c * ch..(c + 1) * ch].fill(0);
                }
            }
        });
    };
    shift_plane(&a.rgb, &mut out.rgb, 3);
    shift_plane(&a.nir, &mut out.nir, 1);
    (out, (dx, dy))
}

pub(crate) fn lean_mask(rs: &Raster, mask: &mut [bool], poly: &[Vec2], veg: &[bool]) {
    lean_mask_upto(rs, mask, poly, veg, LEAN_M)
}

pub(crate) fn lean_mask_upto(rs: &Raster, mask: &mut [bool], poly: &[Vec2], veg: &[bool], lean_m: f64) {
    let (lo, hi) = bbox(poly);
    let (c0, c1, r0, r1) = rs.span(lo, hi, rs.mpp);
    let mut px: Vec<(i64, i64)> = Vec::new();
    for r in r0..r1 {
        for c in c0..c1 {
            if point_in_polygon(rs.pt(c, r), poly) {
                px.push((c as i64, r as i64));
            }
        }
    }
    if px.is_empty() {
        return;
    }
    let k = (lean_m / rs.mpp).round() as i64;
    let score = |dx: i64, dy: i64, step: usize| -> f64 {
        let mut s = 0i64;
        let mut n = 0i64;
        for &(c, r) in px.iter().step_by(step) {
            let (cc, rr) = (c + dx, r + dy);
            if cc >= 0 && rr >= 0 && (cc as usize) < rs.w && (rr as usize) < rs.h {
                n += 1;
                s += (!veg[rr as usize * rs.w + cc as usize]) as i64;
            }
        }
        if n == 0 { 0.0 } else { s as f64 / n as f64 - 0.01 * ((dx * dx + dy * dy) as f64).sqrt() }
    };
    let coarse = if k > 6 { 3i64 } else { 1 };
    let coarse_step = if coarse > 1 { 4 } else { 2 };
    let mut best = (score(0, 0, coarse_step), 0i64, 0i64);
    for dy in (-k..=k).step_by(coarse as usize) {
        for dx in (-k..=k).step_by(coarse as usize) {
            let v = score(dx, dy, coarse_step);
            if v > best.0 + 1e-9 {
                best = (v, dx, dy);
            }
        }
    }
    if coarse > 1 {
        let (cx, cy) = (best.1, best.2);
        best = (score(cx, cy, 2), cx, cy);
        for dy in (cy - coarse).max(-k)..=(cy + coarse).min(k) {
            for dx in (cx - coarse).max(-k)..=(cx + coarse).min(k) {
                let v = score(dx, dy, 2);
                if v > best.0 + 1e-9 {
                    best = (v, dx, dy);
                }
            }
        }
    }
    let steps = best.1.abs().max(best.2.abs()).max(1);
    let pad = (0.5 / rs.mpp).round() as i64;
    let x_lo = (c0 as i64 + best.1.min(0) - pad).max(0) as usize;
    let x_hi = (c1 as i64 + best.1.max(0) + pad).min(rs.w as i64) as usize;
    let y_lo = (r0 as i64 + best.2.min(0) - pad).max(0) as usize;
    let y_hi = (r1 as i64 + best.2.max(0) + pad).min(rs.h as i64) as usize;
    let (bw, bh) = (x_hi.saturating_sub(x_lo), y_hi.saturating_sub(y_lo));
    if bw == 0 || bh == 0 {
        return;
    }
    let mut local = vec![false; bw * bh];
    for t in 0..=steps {
        let (ox, oy) = ((best.1 * t) as f64 / steps as f64, (best.2 * t) as f64 / steps as f64);
        for &(c, r) in &px {
            let (cc, rr) = ((c as f64 + ox).round() as i64 - x_lo as i64, (r as f64 + oy).round() as i64 - y_lo as i64);
            if cc >= 0 && rr >= 0 && (cc as usize) < bw && (rr as usize) < bh {
                local[rr as usize * bw + cc as usize] = true;
            }
        }
    }
    let dilated = raster::dilate_box(&local, bw, bh, pad.max(0) as usize);
    for r in 0..bh {
        for c in 0..bw {
            if dilated[r * bw + c] {
                mask[(y_lo + r) * rs.w + x_lo + c] = true;
            }
        }
    }
}

pub const LEAN_M: f64 = 2.4;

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
    out.par_chunks_mut(w).enumerate().for_each(|(r, dst)| {
        let (r0, r1) = (r.saturating_sub(k), (r + k + 1).min(h));
        for c in 0..w {
            let (c0, c1) = (c.saturating_sub(k), (c + k + 1).min(w));
            let n = ((r1 - r0) * (c1 - c0)) as f64;
            let sum = |t: &[f64]| t[r1 * (w + 1) + c1] - t[r0 * (w + 1) + c1] - t[r1 * (w + 1) + c0] + t[r0 * (w + 1) + c0];
            let mean = sum(&s) / n;
            dst[c] = (sum(&s2) / n - mean * mean).max(0.0).sqrt() as f32;
        }
    });
    out
}

pub(crate) fn box_sum(v: &[f32], w: usize, h: usize, k: usize) -> Vec<f32> {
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

pub(crate) fn box_blur(v: &[f32], w: usize, h: usize, k: usize) -> Vec<f32> {
    let mut out = box_sum(v, w, h, k);
    for r in 0..h {
        let rh = (r + k + 1).min(h) - r.saturating_sub(k);
        for c in 0..w {
            let cw = (c + k + 1).min(w) - c.saturating_sub(k);
            out[r * w + c] /= (rh * cw) as f32;
        }
    }
    out
}

fn neutral(a: &Aerial, way: &[bool], nir: bool) -> [f32; 3] {
    let mut sum = [0.0f64; 3];
    let mut n = 0usize;
    for i in (0..way.len()).filter(|&i| way[i] && ndvi(a, i, nir) <= 0.05) {
        for (c, s) in sum.iter_mut().enumerate() {
            *s += a.rgb[i * 3 + c] as f64;
        }
        n += 1;
    }
    let grey = (sum[0] + sum[1] + sum[2]) / 3.0;
    if n < 200 || grey <= 0.0 { [1.0; 3] } else { sum.map(|v| (grey / v.max(1.0)).clamp(0.7, 1.4) as f32) }
}

fn classes(a: &Aerial, m: &Scene, shift: (i64, i64), ground: Option<&Ground>, cover: Option<&Cover>) -> (ClassMap, Vec<f32>) {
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
        rs.fill_poly(&mut water, &ar.polygon);
    }
    let nir = a.has_nir();
    let tex_src: Vec<f32> = (0..n).map(|i| if nir { a.nir[i] as f32 } else { a.rgb[i * 3 + 1] as f32 }).collect();
    let k = ((0.75 / rs.mpp).round() as usize).max(1);
    let k2 = ((0.6 / rs.mpp).round() as usize).max(1);
    let tex = box_blur(&local_std(&tex_src, a.w, a.h, k), a.w, a.h, k2);
    let bright_src: Vec<f32> = (0..n).map(|i| (a.rgb[i * 3] as f32 + a.rgb[i * 3 + 1] as f32 + a.rgb[i * 3 + 2] as f32) / 3.0).collect();
    let bright_b = box_blur(&bright_src, a.w, a.h, k2);
    let gain = neutral(a, &wmask, nir);
    let mut px = vec![Px::Unknown; n];
    for i in 0..n {
        let [r, g, b] = [0, 1, 2].map(|c| a.rgb[i * 3 + c] as f32 * gain[c]);
        if r + g + b < 6.0 {
            continue;
        }
        px[i] = if bmask[i] {
            Px::Building
        } else if water[i] {
            Px::Water
        } else if wmask[i] && ndvi(a, i, nir) <= 0.14 {
            Px::Way
        } else {
            let v = ndvi(a, i, nir);
            let bright = (r + g + b) / 3.0;
            let sat = r.max(g).max(b) - r.min(g).min(b);
            let cyan = (g > r + 30.0 && bright > 80.0 && sat > 40.0) || (g > r + 20.0 && bright > 150.0);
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
    if let Some(g) = ground {
        let cell = crate::planes::MPP as f64;
        for r in 0..a.h {
            let j = ((r as f64 + 0.5) * rs.mpp / cell) as usize;
            for c in 0..a.w {
                let i = r * a.w + c;
                if matches!(px[i], Px::Building | Px::Way | Px::Water) || (a.rgb[i * 3] as u32 + a.rgb[i * 3 + 1] as u32 + a.rgb[i * 3 + 2] as u32) < 6 {
                    continue;
                }
                if g.drive(((c as f64 + 0.5) * rs.mpp / cell) as usize, j) {
                    px[i] = Px::Drive;
                    continue;
                }
                px[i] = match (g.cover(((c as f64 + 0.5) * rs.mpp / cell) as usize, j), px[i]) {
                    (ground::Cover::Paved, k) if matches!(k, Px::Pool | Px::Lawn | Px::Canopy | Px::Shadow) || cover.is_some_and(|v| v.at((c as f64 + 0.5) * rs.mpp, a.size - (r as f64 + 0.5) * rs.mpp) != Kind::Paved) => k,
                    (ground::Cover::Paved, _) => Px::Paved,
                    (ground::Cover::Pervious, Px::Paved | Px::Unknown | Px::Pool) => Px::Lawn,
                    (ground::Cover::Water, Px::Pool | Px::Unknown | Px::Paved | Px::Dark) => Px::Pool,
                    (ground::Cover::Bare, Px::Paved | Px::Unknown | Px::Lawn | Px::Pool) => Px::Soil,
                    (_, k) => k,
                };
            }
        }
    }
    let mpp = rs.mpp;
    if let Some(cover) = cover {
        let near_wall = if cover.complete { Vec::new() } else { raster::dilate_box(&bmask, a.w, a.h, (1.0 / mpp).round() as usize) };
        for i in 0..n {
            if matches!(px[i], Px::Building | Px::Way | Px::Water) {
                continue;
            }
            let (x, y) = (((i % a.w) as f64 + 0.5) * mpp, a.size - ((i / a.w) as f64 + 0.5) * mpp);
            if cover.complete {
                px[i] = match cover.at(x + shift.0 as f64 * mpp, y - shift.1 as f64 * mpp) {
                    Kind::Unknown | Kind::Building => Px::Unknown,
                    Kind::Paved => Px::Paved,
                    Kind::Gravel => Px::Gravel,
                    Kind::Soil => Px::Soil,
                    Kind::Water => Px::Water,
                    Kind::Pool => Px::Pool,
                    Kind::Lawn => Px::Lawn,
                    Kind::Shrub | Kind::Broadleaf | Kind::Conifer => Px::Canopy,
                };
            } else if cover.at(x, y) == Kind::Paved && !near_wall[i] && !matches!(px[i], Px::Pool | Px::Drive) {
                px[i] = Px::Paved;
            }
        }
    }
    (
        ClassMap { w: a.w, h: a.h, px, mpp, size: a.size, shift_m: (-shift.0 as f64 * mpp, shift.1 as f64 * mpp), has_nir: a.has_nir() },
        tex_src,
    )
}


struct Piece {
    px: Vec<usize>,
    by_way: bool,
    by_building: f64,
}

fn zones(cm: &ClassMap, lots: &[Lot]) -> Vec<u32> {
    if !lots.iter().any(|l| l.surveyed) {
        return vec![1; cm.w * cm.h];
    }
    let mut out = vec![0; cm.w * cm.h];
    for (li, l) in lots.iter().enumerate() {
        raster::fill_poly(cm.w, cm.h, cm.mpp as f32, cm.size as f32, true, &l.outline, &mut out, li as u32 + 1);
    }
    out
}

const DRIVE_EDGE_M: f32 = 1.0;

fn pieces(cm: &ClassMap, zone: &[u32], want: &[Px], min_px: usize) -> Vec<Piece> {
    let on: Vec<bool> = (0..cm.w * cm.h).map(|i| zone[i] != 0 && want.contains(&cm.px[i])).collect();
    raster::components(cm.w, cm.h, &on, Some(zone), true, min_px)
        .into_iter()
        .map(|px| {
            let (mut by_way, mut edge) = (false, 0usize);
            for &i in &px {
                let (c, r) = ((i % cm.w) as i64, (i / cm.w) as i64);
                let mut at_b = false;
                for dy in -1..=1 {
                    for dx in -1..=1 {
                        if let Some(k) = cm.get(c + dx, r + dy) {
                            by_way |= k == Px::Way;
                            at_b |= k == Px::Building;
                        }
                    }
                }
                edge += at_b as usize;
            }
            let by_building = edge as f64 / px.len().max(1) as f64;
            Piece { px, by_way, by_building }
        })
        .collect()
}

struct Shape {
    area: f64,
    centre: Vec2,
    rect: (Vec<Vec2>, f64, f64),
    hull: Vec<Vec2>,
    fill: f64,
}

fn shape(cm: &ClassMap, p: &Piece) -> Shape {
    let half = (cm.mpp / 2.0) as f32;
    let mut pts = Vec::with_capacity(p.px.len() * 4);
    let (mut sx, mut sy) = (0.0f64, 0.0f64);
    for &i in &p.px {
        let q = cm.at(i % cm.w, i / cm.w);
        sx += q.x as f64;
        sy += q.y as f64;
        pts.extend_from_slice(&[Vec2::new(q.x - half, q.y - half), Vec2::new(q.x + half, q.y - half), Vec2::new(q.x + half, q.y + half), Vec2::new(q.x - half, q.y + half)]);
    }
    let n = p.px.len() as f64;
    let area = n * cm.mpp * cm.mpp;
    let hl = convex_hull(&pts);
    let rect = min_rect(&hl).map_or_else(|| (hl.clone(), 0.0, 0.0), |(c, l, s, _)| (c.to_vec(), s as f64, l as f64));
    let ra = (rect.1 * rect.2).max(1e-9);
    Shape { area, centre: Vec2::new((sx / n) as f32, (sy / n) as f32), fill: area / ra, rect, hull: hl }
}

fn traced(cm: &ClassMap, p: &Piece, size: f64) -> Vec<Vec2> {
    let best = raster::trace_loops(cm.w, &p.px).into_iter().max_by_key(Vec::len).unwrap_or_default();
    let pts: Vec<Vec2> = best.iter().map(|&(c, r)| Vec2::new((c as f64 * cm.mpp).clamp(0.0, size) as f32, (size - r as f64 * cm.mpp).clamp(0.0, size) as f32)).collect();
    simplify_ring(&pts, (cm.mpp * 0.6) as f32)
}

fn outline(s: &Shape, size: f64) -> Vec<Vec2> {
    let src = if s.fill >= 0.72 { s.rect.0.clone() } else { simplify(s.hull.clone(), 14) };
    let lim = size as f32;
    src.into_iter().map(|p| Vec2::new(p.x.clamp(0.0, lim), p.y.clamp(0.0, lim))).collect()
}

pub(crate) fn circle(c: Vec2, r: f32, size: f64) -> Vec<Vec2> {
    (0..12)
        .map(|k| {
            let a = std::f32::consts::TAU * k as f32 / 12.0;
            Vec2::new((c.x + r * a.cos()).clamp(0.0, size as f32), (c.y + r * a.sin()).clamp(0.0, size as f32))
        })
        .collect()
}

pub(crate) fn lot_of(lots: &[Lot], p: Vec2) -> Option<&Lot> {
    lots.iter().find(|l| point_in_polygon(p, &l.outline))
}

pub(crate) fn main_building<'a>(m: &'a Scene, lot: &Lot) -> Option<&'a [Vec2]> {
    m.buildings
        .iter()
        .filter(|b| !matches!(b.kind, crate::scene::BuildingKind::Shed | crate::scene::BuildingKind::Garage))
        .filter(|b| point_in_polygon(centroid(&b.footprint), &lot.outline))
        .max_by(|a, b| signed_area(&a.footprint).abs().total_cmp(&signed_area(&b.footprint).abs()))
        .map(|b| b.footprint.as_slice())
}

pub(crate) fn near_building(m: &Scene, p: &[Vec2], r: f32) -> bool {
    m.buildings.iter().any(|b| p.iter().any(|q| dist_to_polygon(*q, &b.footprint) <= r))
}

const ASPHALT: f64 = 105.0;

fn grey_gain(reg: &Aerial, cm: &ClassMap) -> [f32; 3] {
    let mut sum = [0.0f64; 3];
    let mut n = 0usize;
    for (i, p) in cm.px.iter().enumerate() {
        let k = i * 3;
        let lum = reg.rgb[k] as u32 + reg.rgb[k + 1] as u32 + reg.rgb[k + 2] as u32;
        if *p == Px::Way && (120..600).contains(&lum) {
            for c in 0..3 {
                sum[c] += reg.rgb[k + c] as f64;
            }
            n += 1;
        }
    }
    if n < 200 {
        return [1.0; 3];
    }
    sum.map(|v| (ASPHALT * n as f64 / v.max(1.0)).clamp(0.55, 1.4) as f32)
}

fn roof_colour(reg: &Aerial, cm: &ClassMap, fp: &[Vec2], gain: [f32; 3]) -> Option<([u8; 3], f32)> {
    let mpp = cm.mpp as f32;
    let (lo, hi) = bbox(fp);
    let c0 = (lo.x / mpp).floor().max(0.0) as usize;
    let c1 = ((hi.x / mpp).ceil().max(0.0) as usize).min(cm.w);
    let r0 = ((cm.size as f32 - hi.y) / mpp).floor().max(0.0) as usize;
    let r1 = (((cm.size as f32 - lo.y) / mpp).ceil().max(0.0) as usize).min(cm.h);
    let mut px: Vec<[f32; 3]> = Vec::new();
    let mut total = 0usize;
    for r in r0..r1 {
        for c in c0..c1 {
            let p = cm.at(c, r);
            if !point_in_polygon(p, fp) || dist_to_boundary(fp, p) < 1.0 {
                continue;
            }
            total += 1;
            if cm.px[r * cm.w + c] != Px::Building {
                continue;
            }
            let k = (r * reg.w + c) * 3;
            px.push([0, 1, 2].map(|i| reg.rgb[k + i] as f32 * gain[i]));
        }
    }
    if px.len() < 6 {
        return None;
    }
    px.sort_by(|a, b| (a[0] + a[1] + a[2]).total_cmp(&(b[0] + b[1] + b[2])));
    let mid = &px[px.len() * 15 / 100..(px.len() * 60 / 100).max(px.len() * 15 / 100 + 1)];
    let mean = [0, 1, 2].map(|i| (mid.iter().map(|p| p[i]).sum::<f32>() / mid.len() as f32).round().clamp(0.0, 255.0) as u8);
    Some((mean, px.len() as f32 / total.max(1) as f32))
}

pub fn terracotta(rgb: [u8; 3]) -> bool {
    let (r, g, b) = (rgb[0] as f32, rgb[1] as f32, rgb[2] as f32);
    let lum = 0.3 * r + 0.59 * g + 0.11 * b;
    r > g + 22.0 && r > b + 35.0 && lum > 70.0
}

pub fn metal_roof(rgb: [u8; 3]) -> bool {
    let (r, g, b) = (rgb[0] as i32, rgb[1] as i32, rgb[2] as i32);
    (g > r + 18 && g >= b + 5) || (b > r + 25 && b > g + 5)
}

pub fn warm_roof(rgb: [u8; 3]) -> bool {
    let (r, g, b) = (rgb[0] as i32, rgb[1] as i32, rgb[2] as i32);
    r - b >= 25 && r >= g + 8 && r > 70
}

pub fn detect(a: &Aerial, m: &Scene, ground: Option<&Ground>, cover: Option<&Cover>) -> Detections {
    let (reg, shift) = register(a, m);
    let (cm, tex_src) = classes(&reg, m, shift, ground, cover);
    let size = cm.size;
    let px_m2 = cm.mpp * cm.mpp;
    let fine = cm.mpp <= 0.45;
    let model = ground.is_some();
    let mut objects = Vec::new();
    let mut sheds = Vec::new();
    let obj = |kind: YardKind, outline: Vec<Vec2>| YardObject { kind, outline, height_m: kind.default_height_m(), source: Source::Aerial, colour: None, surface: None };
    let residential_or_none = |c: Vec2| m.lots.is_empty() || lot_of(&m.lots, c).is_some_and(|l| l.residential);

    let zone = zones(&cm, &m.lots);
    for p in pieces(&cm, &zone, &[Px::Pool], (1.8 / px_m2).ceil() as usize) {
        let s = shape(&cm, &p);
        if s.area > 250.0 {
            continue;
        }
        let tub = s.area < 7.5 && s.rect.2 < 3.6;
        if s.fill < 0.6 || (if tub { cm.mpp > 0.25 || s.area < 2.5 } else { s.area < 9.0 || s.rect.1 < 2.0 }) {
            continue;
        }
        let kind = if tub { YardKind::HotTub } else { YardKind::Pool };
        objects.push(obj(kind, outline(&s, size)));
    }

    for p in pieces(&cm, &zone, &[Px::Drive], (8.0 / px_m2).ceil() as usize) {
        let s = shape(&cm, &p);
        if residential_or_none(s.centre) && s.area <= 600.0 && s.rect.1 >= 1.8 {
            let ring = if s.fill >= 0.8 { outline(&s, size) } else { simplify_ring(&traced(&cm, &p, size), DRIVE_EDGE_M) };
            if ring.len() >= 4 { objects.push(obj(YardKind::Driveway, ring)); }
        }
    }

    for p in pieces(&cm, &zone, &[Px::Paved], (4.0 / px_m2).ceil() as usize) {
        let s = shape(&cm, &p);
        if !residential_or_none(s.centre) || s.area > 400.0 {
            continue;
        }
        let ol = if model && s.fill < 0.72 { traced(&cm, &p, size) } else { outline(&s, size) };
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

    for p in pieces(&cm, &zone, &[Px::Soil], (1.2 / px_m2).ceil() as usize) {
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
            objects.push(obj(YardKind::GardenBed, ol));
        }
    }

    for p in pieces(&cm, &zone, &[Px::Dark], (5.0 / px_m2).ceil() as usize) {
        let s = shape(&cm, &p);
        if !residential_or_none(s.centre) {
            continue;
        }
        let r_eq = (s.area / std::f64::consts::PI).sqrt();
        let roundness = s.area / (std::f64::consts::PI * (s.rect.2 / 2.0).powi(2)).max(1e-9);
        if fine && (6.0..=24.0).contains(&s.area) && roundness >= 0.6 && s.rect.2 / s.rect.1.max(0.1) < 1.35 && !p.by_way {
            objects.push(obj(YardKind::Trampoline, circle(s.centre, r_eq as f32, size)));
        } else if p.by_way && s.area >= 12.0 && s.area <= 300.0 && ground.is_none() {
            objects.push(obj(YardKind::Driveway, outline(&s, size)));
        }
    }

    let trees = tree_tops(&cm, &tex_src);
    let gain = grey_gain(&reg, &cm);
    eprintln!("area_describer: aerial gain {:.2},{:.2},{:.2}", gain[0], gain[1], gain[2]);
    let roof_rgb = m.buildings.iter().map(|b| roof_colour(&reg, &cm, &b.footprint, gain)).collect();
    Detections { objects, sheds, trees, classes: cm, roof_rgb }
}

fn shed_like(m: &Scene, s: &Shape, ol: &[Vec2], fine: bool) -> bool {
    if !(4.0..=36.0).contains(&s.area) || s.fill < 0.8 || s.rect.2 > 3.0 * s.rect.1.max(0.5) || s.rect.1 < 1.6 {
        return false;
    }
    let Some(lot) = lot_of(&m.lots, s.centre) else { return false };
    let off_house = main_building(m, lot).is_none_or(|f| ol.iter().all(|q| dist_to_polygon(*q, f) >= 3.0));
    let by_line = dist_to_boundary(&lot.outline, s.centre) <= 4.5;
    off_house && by_line && (fine || s.area >= 8.0)
}

fn tree_tops(cm: &ClassMap, src: &[f32]) -> Vec<(Vec2, f32)> {
    let (w, h) = (cm.w, cm.h);
    let mpp = cm.mpp as f32;
    let canopy: Vec<bool> = cm.px.iter().map(|p| matches!(p, Px::Canopy | Px::Shadow)).collect();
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
