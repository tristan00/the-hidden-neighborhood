
use crate::aerial::Aerial;
use crate::detect::{box_sum, lean_mask_upto, local_std, ndvi, simplify, Raster};
use crate::raster::{close_box as close, close_box_xy, dilate_box, open_box as open, open_box_xy};
use crate::authority::SourceKind;
use crate::scene::{AreaKind, Lot, Scene, Vec2, YardKind, YardObject};
use area::geom::{bbox, centroid, convex_hull, dist_to_boundary, dist_to_polygon, min_rect, overlap_ratio, point_in_polygon, signed_area};

fn blobs(m: &[bool], w: usize, h: usize, min_px: usize) -> Vec<Vec<usize>> {
    crate::raster::components(w, h, m, None, true, min_px)
}

#[derive(Clone, Debug)]
struct Geo {
    area: f64,
    centre: Vec2,
    rect: Vec<Vec2>,
    short: f64,
    long: f64,
    axis: (f64, f64),
    fill: f64,
    hull: Vec<Vec2>,
}

impl Geo {
    fn aspect(&self) -> f64 {
        self.long / self.short.max(1e-6)
    }
    fn roundness(&self) -> f64 {
        self.area / (std::f64::consts::PI * (self.long / 2.0).powi(2)).max(1e-9)
    }
    fn rect_v(&self, size: f64) -> Vec<Vec2> {
        let lim = size as f32;
        self.rect.iter().map(|p| Vec2::new(p.x.clamp(0.0, lim), p.y.clamp(0.0, lim))).collect()
    }
    fn outline(&self, size: f64) -> Vec<Vec2> {
        let src = if self.fill >= 0.75 { self.rect.clone() } else { simplify(self.hull.clone(), 16) };
        let lim = size as f32;
        src.into_iter().map(|p| Vec2::new(p.x.clamp(0.0, lim), p.y.clamp(0.0, lim))).collect()
    }
}

fn rect_at(c: (f64, f64), u: (f64, f64), long: f64, short: f64) -> Vec<(f64, f64)> {
    let v = (-u.1, u.0);
    let (a, b) = (long / 2.0, short / 2.0);
    [(-a, -b), (a, -b), (a, b), (-a, b)].iter().map(|&(s, t)| (c.0 + u.0 * s + v.0 * t, c.1 + u.1 * s + v.1 * t)).collect()
}

fn to_v(p: &[(f64, f64)], size: f64) -> Vec<Vec2> {
    p.iter().map(|&(x, y)| Vec2::new(x.clamp(0.0, size) as f32, y.clamp(0.0, size) as f32)).collect()
}


struct Ctx<'a> {
    m: &'a Scene,
    a: &'a Aerial,
    w: usize,
    h: usize,
    mpp: f64,
    mpp_y: f64,
    size: f64,
    br: Vec<f32>,
    ndvi: Vec<f32>,
    tex: Vec<f32>,
    bg: [Vec<f32>; 3],
    pave_bg: [Vec<f32>; 3],
    bld: Vec<bool>,
    foot: Vec<bool>,
    way: Vec<bool>,
    lot: Vec<i32>,
    taken: Vec<bool>,
    shadow: (f64, f64),
}

const ROOF_NDVI: f32 = -0.04;
const LEAN_M: f64 = 3.5;

const BG_M: f64 = 6.0;
const BG_IN_M: f64 = 2.5;
const PAVE_BG_M: f64 = 5.0;
const PAVE_BG_IN_M: f64 = 2.6;

fn masked_mean(a: &Aerial, keep: &[bool], k_out: (usize, usize), k_in: (usize, usize)) -> [Vec<f32>; 3] {
    let (w, h) = (a.w, a.h);
    let n = w * h;
    let wgt: Vec<f32> = keep.iter().map(|&k| k as u8 as f32).collect();
    let (wo, wi) = (box_sum(&wgt, w, h, k_out.0, k_out.1), box_sum(&wgt, w, h, k_in.0, k_in.1));
    [0, 1, 2].map(|ch| {
        let v: Vec<f32> = (0..n).map(|i| a.rgb[i * 3 + ch] as f32 * wgt[i]).collect();
        let (so, si) = (box_sum(&v, w, h, k_out.0, k_out.1), box_sum(&v, w, h, k_in.0, k_in.1));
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

fn robust_mean(a: &Aerial, keep: &[bool], k_out: (usize, usize), k_in: (usize, usize), tol: f32) -> [Vec<f32>; 3] {
    let first = masked_mean(a, keep, k_out, k_in);
    let keep2: Vec<bool> = (0..a.w * a.h)
        .map(|i| keep[i] && (0..3).map(|ch| (a.rgb[i * 3 + ch] as f32 - first[ch][i]).abs()).sum::<f32>() < tol)
        .collect();
    let second = masked_mean(a, &keep2, k_out, k_in);
    let wgt: Vec<f32> = keep2.iter().map(|&k| k as u8 as f32).collect();
    let wb = box_sum(&wgt, a.w, a.h, k_out.0, k_out.1);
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
    fn new(a: &'a Aerial, m: &'a Scene) -> Ctx<'a> {
        let (w, h) = (a.w, a.h);
        let n = w * h;
        let mpp = a.m_per_px();
        let mpp_y = a.m_per_px_y();
        let size = a.size;
        let rs = Raster { w, h, mpp, size };
        let nir = a.has_nir();
        let nd: Vec<f32> = (0..n).map(|i| ndvi(a, i, nir)).collect();
        let veg: Vec<bool> = nd.iter().map(|&v| v > ROOF_NDVI).collect();
        let mut bld = vec![false; n];
        let mut foot = vec![false; n];
        for b in m.buildings.iter().filter(|b| b.footprint.len() >= 3) {
            rs.fill_poly(&mut foot, &b.footprint);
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
            rs.fill_poly(&mut way, &ar.polygon);
        }
        let mut lot = vec![-1i32; n];
        for (li, l) in m.lots.iter().enumerate().rev().filter(|(_, l)| l.residential) {
            crate::raster::fill_poly(w, h, mpp as f32, mpp_y as f32, size as f32, true, &l.outline, &mut lot, li as i32);
        }
        let br: Vec<f32> = (0..n).map(|i| (a.rgb[i * 3] as f32 + a.rgb[i * 3 + 1] as f32 + a.rgb[i * 3 + 2] as f32) / 3.0).collect();
        let tex = local_std(&br, w, h, 2, 2);
        let yard: Vec<bool> = (0..n).map(|i| !bld[i] && !way[i] && br[i] > 2.0).collect();
        let k_xy = |metres: f64| ((metres / mpp).round() as usize, (metres / mpp_y).round() as usize);
        let bg = robust_mean(a, &yard, k_xy(BG_M), k_xy(BG_IN_M), 90.0);
        let pave: Vec<bool> = (0..n)
            .map(|i| {
                let p = &a.rgb[i * 3..i * 3 + 3];
                let sat = *p.iter().max().unwrap() as i32 - *p.iter().min().unwrap() as i32;
                !bld[i] && br[i] > 40.0 && (way[i] || (sat < 32 && nd[i] < -0.02 && (p[0] as i32 - p[2] as i32) < 15))
            })
            .collect();
        let pave_bg = robust_mean(a, &pave, k_xy(PAVE_BG_M), k_xy(PAVE_BG_IN_M), 75.0);
        let mut cx = Ctx { m, a, w, h, mpp, mpp_y, size, br, ndvi: nd, tex, bg, pave_bg, bld, foot, way, lot, taken: vec![false; n], shadow: (0.0, 1.0) };
        cx.shadow = cx.shadow_direction();
        cx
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
        self.a.at(i % self.w, i / self.w)
    }
    fn px_of(&self, x: f64, y: f64) -> Option<usize> {
        self.a.px(x, y).map(|(c, r)| r * self.w + c)
    }
    fn paved(&self, i: usize) -> bool {
        let p = self.rgb(i);
        !self.bld[i] && self.ndvi[i] < -0.02 && p[0] - p[2] < 15.0 && self.sat(i) < 32.0 && self.br[i] > 40.0
    }

    fn yard(&self, i: usize) -> bool {
        self.lot[i] >= 0 && !self.bld[i] && !self.way[i] && !self.taken[i] && self.br[i] > 2.0
    }

    fn geo(&self, px: &[usize]) -> Geo {
        let (hx, hy) = ((self.mpp / 2.0) as f32, (self.mpp_y / 2.0) as f32);
        let mut pts = Vec::with_capacity(px.len() * 4);
        let (mut sx, mut sy) = (0.0f64, 0.0f64);
        for &i in px {
            let q = self.pt(i);
            sx += q.x as f64;
            sy += q.y as f64;
            pts.extend_from_slice(&[Vec2::new(q.x - hx, q.y - hy), Vec2::new(q.x + hx, q.y - hy), Vec2::new(q.x + hx, q.y + hy), Vec2::new(q.x - hx, q.y + hy)]);
        }
        let n = px.len().max(1) as f64;
        let area = n * self.mpp * self.mpp_y;
        let hl = convex_hull(&pts);
        let (rect, short, long, axis) = min_rect(&hl).map_or_else(
            || (hl.clone(), 0.0, 0.0, (1.0, 0.0)),
            |(c, l, s, ang)| (c.to_vec(), s as f64, l as f64, (ang.cos() as f64, ang.sin() as f64)),
        );
        Geo { area, centre: Vec2::new((sx / n) as f32, (sy / n) as f32), fill: area / (short * long).max(1e-9), rect, short, long, axis, hull: hl }
    }

    fn ring(&self, poly: &[Vec2], d0: f32, d1: f32) -> Vec<usize> {
        let rs = Raster { w: self.w, h: self.h, mpp: self.mpp, size: self.size };
        let (lo, hi) = bbox(poly);
        let (c0, c1, r0, r1) = rs.span(lo, hi, d1 as f64 + self.mpp.max(self.mpp_y));
        let mut out = Vec::new();
        for r in r0..r1 {
            for c in c0..c1 {
                let p = rs.pt(c, r);
                if point_in_polygon(p, poly) {
                    continue;
                }
                let d = dist_to_polygon(p, poly);
                if d > d0 && d <= d1 {
                    out.push(r * self.w + c);
                }
            }
        }
        out
    }

    fn inner(&self, poly: &[Vec2]) -> Vec<usize> {
        let rs = Raster { w: self.w, h: self.h, mpp: self.mpp, size: self.size };
        let (lo, hi) = bbox(poly);
        let (c0, c1, r0, r1) = rs.span(lo, hi, self.mpp.max(self.mpp_y));
        let mut out = Vec::new();
        for r in r0..r1 {
            for c in c0..c1 {
                if point_in_polygon(rs.pt(c, r), poly) {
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

    fn shadow_direction(&self) -> (f64, f64) {
        let step = self.mpp.min(self.mpp_y);
        let mut sum = [0f64; 16];
        let mut cnt = [0usize; 16];
        for b in self.m.buildings.iter().filter(|b| signed_area(&b.footprint).abs() >= 40.0) {
            let c = centroid(&b.footprint);
            for (k, (s, n)) in sum.iter_mut().zip(cnt.iter_mut()).enumerate() {
                let t = std::f64::consts::TAU * k as f64 / 16.0;
                let u = (t.cos(), t.sin());
                let mut d = 0.0;
                let mut out_at = None;
                while d < 30.0 {
                    let Some(i) = self.px_of(c.x as f64 + u.0 * d, c.y as f64 + u.1 * d) else { break };
                    if !self.bld[i] {
                        out_at = Some(d);
                        break;
                    }
                    d += step;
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
                    dd += step;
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

    fn in_building_shadow(&self, px: &[usize], reach: f64) -> f64 {
        let step = self.mpp.min(self.mpp_y) * 2.0;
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
                d += step;
            }
        }
        hit as f64 / all.max(1) as f64
    }

    fn building_shadow(&self, px: &[usize]) -> f64 {
        if !self.near_mask(px, &self.bld, self.k_xy(1.0)) {
            return 0.0;
        }
        self.in_building_shadow(px, 8.0)
    }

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

    fn to_house(&self, poly: &[Vec2]) -> f32 {
        let c = centroid(poly);
        let Some(lot) = self.lot_of(c) else { return f32::MAX };
        let Some(f) = crate::detect::main_building(self.m, lot) else { return f32::MAX };
        poly.iter().map(|q| dist_to_polygon(*q, f)).fold(f32::MAX, f32::min)
    }

    fn to_lot_line(&self, p: Vec2) -> f32 {
        let Some(lot) = self.lot_of(p) else { return f32::MAX };
        dist_to_boundary(&lot.outline, p)
    }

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
    fn near_mask(&self, px: &[usize], mask: &[bool], (kx, ky): (usize, usize)) -> bool {
        let (kx, ky) = (kx as i64, ky as i64);
        px.iter().any(|&i| {
            let (c, r) = ((i % self.w) as i64, (i / self.w) as i64);
            [(-kx, 0), (kx, 0), (0, -ky), (0, ky), (-kx, -ky), (kx, ky), (-kx, ky), (kx, -ky)].iter().any(|&(dx, dy)| {
                let (cc, rr) = (c + dx, r + dy);
                cc >= 0 && rr >= 0 && (cc as usize) < self.w && (rr as usize) < self.h && mask[rr as usize * self.w + cc as usize]
            })
        })
    }

    fn k_xy(&self, metres: f64) -> (usize, usize) {
        (((metres / self.mpp).round() as usize).max(1), ((metres / self.mpp_y).round() as usize).max(1))
    }
    fn min_px(&self, m2: f64) -> usize {
        (m2 / (self.mpp * self.mpp_y)).ceil() as usize
    }
}

fn obj(kind: YardKind, outline: Vec<Vec2>) -> YardObject {
    YardObject { kind, outline, height_m: kind.default_height_m(), source: SourceKind::FineModel, colour: None, surface: None }
}

fn cars(cx: &mut Ctx) -> Vec<YardObject> {
    let (w, h) = (cx.w, cx.h);
    let n = w * h;
    let ok = |i: usize| !cx.foot[i] && cx.ndvi[i] < 0.1 && cx.br[i] > 3.0;
    let bright: Vec<bool> = (0..n).map(|i| ok(i) && cx.br[i] > cx.pave_br(i) + 24.0).collect();
    let dark: Vec<bool> = (0..n).map(|i| ok(i) && cx.br[i] < cx.pave_br(i) - 26.0 && cx.br[i] < 120.0).collect();
    let colour: Vec<bool> = (0..n).map(|i| ok(i) && cx.sat(i) > 30.0 && cx.cd_pave(i) > 50.0).collect();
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
    let any: Vec<bool> = (0..n).map(|i| bright[i] || dark[i] || colour[i]).collect();
    for (pass, mask) in [("bright", bright), ("colour", colour), ("dark", dark), ("any", any)] {
        let raw = close(&mask, w, h, 1);
        let mut label = vec![u32::MAX; n];
        let mut raw_geo: Vec<(f64, f64)> = Vec::new();
        for (k, px) in blobs(&raw, w, h, 1).into_iter().enumerate() {
            let g = if px.len() > 20 { let g = cx.geo(&px); (g.long, g.area) } else { (0.0, px.len() as f64 * cx.mpp * cx.mpp_y) };
            for i in px {
                label[i] = k as u32;
            }
            raw_geo.push(g);
        }
        let (ox, oy) = cx.k_xy(0.4);
        let mask = open_box_xy(&raw, w, h, ox, oy);
        for px in blobs(&mask, w, h, cx.min_px(3.5)) {
            let g = cx.geo(&px);
            if g.area > 60.0 {
                continue;
            }
            let own = label[px[px.len() / 2]];
            let (raw_long, raw_area) = raw_geo.get(own as usize).copied().unwrap_or((0.0, 0.0));
            if raw_long > (1.4 * g.long).max(9.0) || raw_area > 2.5 * g.area {
                continue;
            }
            let c = (g.centre.x as f64, g.centre.y as f64);
            let mut rects: Vec<Vec<(f64, f64)>> = Vec::new();
            let (s, l) = (g.short, g.long);
            let v = (-g.axis.1, g.axis.0);
            let max_w = if pass == "dark" || pass == "any" { 3.4 } else { 2.6 };
            if (1.4..=max_w).contains(&s) && (3.4..=21.0).contains(&l) && g.fill >= 0.6 {
                let k = ((l / 4.9).round() as usize).max(1);
                let seg = l / k as f64;
                if !(3.4..=6.2).contains(&seg) {
                    continue;
                }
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
                for side in [-1.0, 1.0] {
                    let off = s / 4.0 * side;
                    rects.push(rect_at((c.0 + v.0 * off, c.1 + v.1 * off), g.axis, l.min(5.4), (s / 2.0).min(2.1)));
                }
            } 
            for r in rects {
                let o = to_v(&r, cx.size);
                let oc = centroid(&o);
                if out.iter().any(|q| point_in_polygon(oc, &q.outline) || point_in_polygon(centroid(&q.outline), &o) || iou(&q.outline, &o) > 0.25) {
                    continue;
                }
                let ring = cx.ring(&o, 0.3, 1.5);
                let paved = cx.share(&ring, |i| cx.way[i] || cx.paved(i) || cx.taken[i]);
                let inner = cx.inner(&o);
                let on_bld = cx.share(&inner, |i| cx.foot[i]);
                let differs = cx.share(&inner, |i| cx.cd_pave(i) > 45.0);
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
                    continue;
                }
                cx.claim(&o);
                out.push(obj(YardKind::Car, o));
            }
        }
    }
    out
}

fn dark_mask(cx: &Ctx, contrast: f32) -> Vec<bool> {
    (0..cx.w * cx.h).map(|i| cx.yard(i) && cx.ndvi[i] < 0.0 && cx.br[i] < cx.bg_br(i) - contrast && cx.br[i] < 125.0).collect()
}

fn trampolines(cx: &mut Ctx) -> Vec<YardObject> {
    let (w, h) = (cx.w, cx.h);
    let base: Vec<bool> = dark_mask(cx, 15.0).iter().enumerate().map(|(i, &d)| d && cx.tex[i] < 14.0).collect();
    let (ox, oy) = cx.k_xy(0.3);
    let mask = open_box_xy(&close(&base, w, h, 1), w, h, ox, oy);
    let mut out = Vec::new();
    for px in blobs(&mask, w, h, cx.min_px(5.0)) {
        let g = cx.geo(&px);
        if !(6.0..=22.0).contains(&g.area) || g.aspect() > 1.25 || g.roundness() < 0.68 {
            continue;
        }
        let nd = cx.mean(&px, |i| cx.ndvi[i]);
        if nd > -0.03 || cx.near_mask(&px, &cx.way, cx.k_xy(0.5)) || cx.near_mask(&px, &cx.bld, cx.k_xy(0.8)) {
            continue;
        }
        if cx.building_shadow(&px) > 0.3 {
            continue;
        }
        let r = (g.area / std::f64::consts::PI).sqrt() as f32;
        let smooth = cx.mean(&cx.inner(&crate::detect::circle(g.centre, r * 0.7, cx.size)), |i| cx.tex[i]);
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
            continue;
        }
        let o = crate::detect::circle(g.centre, r + 0.5, cx.size);
        cx.claim(&o);
        out.push(obj(YardKind::Trampoline, o));
    }
    out
}

fn boxes(cx: &mut Ctx) -> Vec<YardObject> {
    let (w, h) = (cx.w, cx.h);
    let base: Vec<bool> = (0..w * h).map(|i| cx.yard(i) && cx.ndvi[i] < 0.02 && cx.tex[i] < 12.0 && cx.cd(i) > 50.0).collect();
    let mask = open(&close(&base, w, h, 1), w, h, 1);
    let mut objs = Vec::new();
    for px in blobs(&mask, w, h, cx.min_px(0.8)) {
        let g = cx.geo(&px);
        let (short, long) = (g.short + 0.3, g.long + 0.3);
        let area = short * long;
        if area > 40.0 || g.fill < 0.78 || long / short > 3.0 || cx.near_mask(&px, &cx.way, cx.k_xy(0.4)) || cx.near_mask(&px, &cx.bld, cx.k_xy(0.5)) {
            continue;
        }
        let o = to_v(&rect_at((g.centre.x as f64, g.centre.y as f64), g.axis, long, short), cx.size);
        let mean_br = cx.mean(&px, |i| cx.br[i]);
        let bg = cx.mean(&px, |i| cx.bg_br(i));
        let sat = cx.mean(&px, |i| cx.sat(i));
        let tex = cx.mean(&px, |i| cx.tex[i]);
        let house = cx.to_house(&o);
        let shade = cx.shadow_ratio(&o);
        if (1.6..=2.9).contains(&short) && long <= 3.1 && long / short <= 1.35 && house < 10.0 && mean_br < bg - 10.0 && shade < 0.92 {
            cx.claim(&o);
            objs.push(obj(YardKind::HotTub, o));
        } else if (2.0..=40.0).contains(&area) && short >= 1.2 && mean_br > 185.0 && sat < 45.0 && house >= 1.5 && tex >= 4.0 && shade < 0.95 {
            cx.claim(&o);
            objs.push(obj(YardKind::Greenhouse, o));
        }
    }
    objs
}

fn play_sets(cx: &mut Ctx) -> Vec<YardObject> {
    let (w, h) = (cx.w, cx.h);
    let base = dark_mask(cx, 10.0);
    let (kx, ky) = cx.k_xy(0.45);
    let mask = open_box_xy(&close_box_xy(&base, w, h, kx, ky), w, h, kx, ky);
    let mut out = Vec::new();
    for px in blobs(&mask, w, h, cx.min_px(9.0)) {
        let g = cx.geo(&px);
        if !(9.0..=70.0).contains(&g.area) || g.fill < 0.65 || g.short < 2.4 || g.aspect() > 2.5 {
            continue;
        }
        if cx.building_shadow(&px) > 0.3 {
            continue;
        }
        let o = g.rect_v(cx.size);
        if cx.to_house(&o) < 2.5 || cx.near_mask(&px, &cx.way, cx.k_xy(1.0)) {
            continue;
        }
        let paved = cx.share(&cx.ring(&o, 0.3, 1.5), |i| cx.paved(i));
        if paved > 0.35 {
            continue;
        }
        let inner = cx.inner(&o);
        let pad_br = cx.mean(&px, |i| cx.br[i]);
        let structure = cx.share(&inner, |i| !cx.bld[i] && (cx.br[i] > pad_br + 35.0 || cx.sat(i) > 45.0 || cx.tex[i] > 22.0));
        let plastic = cx.share(&inner, |i| {
            let p = cx.rgb(i);
            cx.sat(i) > 25.0 && !(p[0] > p[1] && p[1] > p[2]) && cx.ndvi[i] < 0.1
        });
        if !(0.04..=0.5).contains(&structure) || plastic < 0.01 {
            continue;
        }
        cx.claim(&o);
        out.push(obj(YardKind::PlaySet, o));
    }
    out
}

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
        if cx.near_mask(&px, &cx.bld, cx.k_xy(0.6)) || cx.near_mask(&px, &cx.way, cx.k_xy(0.6)) {
            continue;
        }
        let contrast = cx.mean(&px, |i| cx.bg_br(i) - cx.br[i]);
        let core = cx.core(&px, 2);
        let tex = if core.is_empty() { 0.0 } else { cx.mean(&core, |i| cx.tex[i]) };
        if contrast < 18.0 || tex > 10.0 {
            continue;
        }
        if cx.building_shadow(&px) > 0.3 {
            continue;
        }
        for &i in &px {
            all[i] = true;
        }
        cands.push((g, px));
    }
    let near_all = dilate_box(&all, w, h, 3);
    let mut out = Vec::new();
    for k in 0..cands.len() {
        let g = &cands[k].0;
        let like = cands
            .iter()
            .enumerate()
            .filter(|(j, (o, _))| {
                let (dx, dy) = ((o.centre.x - g.centre.x) as f64, (o.centre.y - g.centre.y) as f64);
                let d = dx.hypot(dy).max(1e-6);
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
            clutter < 0.25 && rtex < 15.0
        } else if row {
            clutter < 0.3 && rtex < 15.0 && g.aspect() >= 1.4 && g.area >= 1.4
        } else {
            g.fill >= 0.8 && g.area >= 1.2 && g.aspect() >= 1.3 && clutter < 0.08 && rtex < 7.0
        };
        let ok = ok && cx.to_house(&o) < 30.0;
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
    let (kx, ky) = cx.k_xy(0.3);
    let mask = open(&close_box_xy(&base, w, h, kx, ky), w, h, 1);
    let mut out = Vec::new();
    for px in blobs(&mask, w, h, cx.min_px(1.0)) {
        let g = cx.geo(&px);
        if !(0.5..=1.6).contains(&g.short) || !(1.6..=8.0).contains(&g.long) || g.aspect() < 2.2 || g.fill < 0.6 {
            continue;
        }
        let o = g.rect_v(cx.size);
        if cx.to_lot_line(g.centre) > 2.5 && !cx.near_mask(&px, &cx.bld, cx.k_xy(1.0)) {
            continue;
        }
        let ring = cx.ring(&o, 0.3, 2.0);
        let (rtex, shade) = (cx.mean(&ring, |i| cx.tex[i]), cx.shadow_ratio(&o));
        if rtex > 9.0 || shade > 0.85 || cx.near_mask(&px, &cx.way, cx.k_xy(1.0)) {
            continue;
        }
        cx.claim(&o);
        out.push(obj(YardKind::Woodpile, o));
    }
    out
}

fn garden_beds(cx: &mut Ctx) -> Vec<YardObject> {
    let (w, h) = (cx.w, cx.h);
    let base = soil_mask(cx);
    let (kx, ky) = cx.k_xy(0.3);
    let mask = open_box_xy(&close_box_xy(&base, w, h, kx, ky), w, h, kx, ky);
    let near_base = dilate_box(&mask, w, h, 3);
    let mut out = Vec::new();
    for px in blobs(&mask, w, h, cx.min_px(2.0)) {
        let g = cx.geo(&px);
        if !(2.0..=60.0).contains(&g.area) || g.short < 0.9 {
            continue;
        }
        let hull_area = signed_area(&g.hull).abs() as f64;
        let solidity = g.area / hull_area.max(1e-6);
        let contrast = cx.mean(&px, |i| cx.bg_br(i) - cx.br[i]);
        let core = cx.core(&px, 2);
        let tex = if core.is_empty() { 0.0 } else { cx.mean(&core, |i| cx.tex[i]) };
        if solidity < 0.65 || contrast < 20.0 || tex > 10.0 {
            continue;
        }
        let o = g.outline(cx.size);
        let ring: Vec<usize> = cx.ring(&o, 0.45, 2.5).into_iter().filter(|&i| !cx.bld[i] && !cx.way[i]).collect();
        let rtex = cx.mean(&ring, |i| cx.tex[i]);
        let clutter = cx.share(&ring, |i| near_base[i]);
        let house = cx.to_house(&o);
        if rtex > 7.5 || clutter > 0.12 || house > 20.0 {
            continue;
        }
        let shaded = cx.building_shadow(&px);
        if shaded > 0.3 {
            continue;
        }
        cx.claim(&o);
        out.push(obj(YardKind::GardenBed, o));
    }
    out
}

pub fn detect(photo: &Aerial, m: &Scene) -> Vec<YardObject> {
    let mut cx = Ctx::new(photo, m);
    let mut objects = Vec::new();
    objects.extend(cars(&mut cx));
    objects.extend(trampolines(&mut cx));
    objects.extend(boxes(&mut cx));
    objects.extend(play_sets(&mut cx));
    objects.extend(raised_beds(&mut cx));
    objects.extend(woodpiles(&mut cx));
    objects.extend(garden_beds(&mut cx));
    objects.retain(|o| o.outline.len() >= 3 && signed_area(&o.outline).abs() > 0.2);
    objects
}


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

pub fn iou(a: &[Vec2], b: &[Vec2]) -> f64 {
    let (aa, ab) = (signed_area(a).abs(), signed_area(b).abs());
    let inter = overlap_ratio(a, b, 12) * aa;
    (inter / (aa + ab - inter).max(1e-6)) as f64
}

fn same_thing(a: &YardObject, b: &YardObject) -> bool {
    let (ca, cb) = (centroid(&a.outline), centroid(&b.outline));
    let overlap = point_in_polygon(ca, &b.outline) || point_in_polygon(cb, &a.outline) || iou(&a.outline, &b.outline) >= 0.2;
    overlap && (a.kind == b.kind || (group(a.kind) == group(b.kind) && group(a.kind) != Group::Thing))
}

pub fn merge(naip: Vec<YardObject>, fine: Vec<YardObject>) -> Vec<YardObject> {
    let naip_water: Vec<&YardObject> = naip.iter().filter(|o| group(o.kind) == Group::Water).collect();
    let mut out: Vec<YardObject> = Vec::new();
    let fine: Vec<YardObject> = fine
        .into_iter()
        .filter(|f| {
            if f.kind == YardKind::Car {
                return true;
            }
            !naip_water.iter().any(|w| point_in_polygon(centroid(&f.outline), &w.outline) && !same_thing(w, f))
        })
        .collect();
    for n in naip {
        let replaced = fine.iter().any(|f| same_thing(&n, f));
        let covered = matches!(group(n.kind), Group::Bed | Group::Ground)
            && fine.iter().any(|f| group(f.kind) == Group::Thing && f.kind != YardKind::Car && (point_in_polygon(centroid(&n.outline), &f.outline) || iou(&n.outline, &f.outline) > 0.3));
        if !replaced && !covered {
            out.push(n);
        }
    }
    out.extend(fine);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merge_keeps_fine_hot_tub_even_when_naip_sees_other_objects() {
        let poly = |x: f32, y: f32, s: f32| vec![Vec2::new(x, y), Vec2::new(x + s, y), Vec2::new(x + s, y + s), Vec2::new(x, y + s)];
        let naip = vec![YardObject { kind: YardKind::Patio, outline: poly(5.0, 5.0, 4.0), height_m: 0.05, source: SourceKind::FineModel, colour: None, surface: None }];
        let fine = vec![YardObject { kind: YardKind::HotTub, outline: poly(15.0, 15.0, 2.0), height_m: 0.9, source: SourceKind::FineModel, colour: None, surface: None }];
        let merged = merge(naip, fine);
        assert!(merged.iter().any(|o| o.kind == YardKind::HotTub));
    }
}

