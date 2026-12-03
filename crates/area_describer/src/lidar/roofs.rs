use super::grid::{dilate, fit_plane, median, pct, Grids};
use super::{class, mix, Cloud};
use crate::scene::Vec2;
use area::geom::{bbox, centroid, dist_to_boundary, point_in_polygon, signed_area};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum RoofShape {
    Flat,
    Gabled,
    Gambrel,
    Hipped,
    Skillion,
    Complex,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RoofPlane {
    pub share: f32,
    pub slope_deg: f32,
    pub azimuth_deg: f32,
    pub coefficients: [f64; 3],
}

#[derive(Clone, Debug, PartialEq)]
pub struct RoofFit {
    pub shape: RoofShape,
    pub wing_eave_m: Option<f32>,
    pub wing_share: f32,
    pub eave_m: f32,
    pub ridge_m: f32,
    pub pitch_deg: f32,
    pub ridge_dir: Option<Vec2>,
    pub points: usize,
    pub fit_rms_m: f32,
    pub cover: f32,
    pub planes: Vec<RoofPlane>,
    pub shift: Vec2,
    pub ground_z: f32,
    pub ground_observed: bool,
    pub mask_cover: f32,
    pub plane_envelope: bool,
    pub boundary_support: f32,
    pub eave_support: f32,
    pub cloud: Vec<(f64, f64, f64)>,
    pub centre: Vec2,
}

pub fn storeys_from_eave_cut(eave_m: f32, cut: f32) -> u8 {
    if eave_m < cut {
        1
    } else {
        ((eave_m - 1.2) / 2.9).round().clamp(2.0, 60.0) as u8
    }
}

struct Rng(u64);
impl Rng {
    fn new(seed: u64) -> Rng {
        Rng(mix(seed) | 1)
    }
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545F4914F6CDD1D)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

fn best_shift(g: &Grids, base: &[usize], ring: &[usize], max_m: f32) -> (Vec2, f32) {
    let k = (max_m / g.cell).round() as i64;
    let at = |c: usize, di: i64, dj: i64| -> bool {
        let (i, j) = ((c % g.w) as i64 + di, (c / g.w) as i64 + dj);
        i >= 0 && j >= 0 && (i as usize) < g.w && (j as usize) < g.h && g.building[j as usize * g.w + i as usize]
    };
    let mut best = (f32::MIN, 0i64, 0i64, 0.0f32);
    for dj in -k..=k {
        for di in -k..=k {
            let a = base.iter().filter(|&&c| at(c, di, dj)).count() as f32 / base.len() as f32;
            let b = if ring.is_empty() { 0.0 } else { ring.iter().filter(|&&c| at(c, di, dj)).count() as f32 / ring.len() as f32 };
            let s = a - b - 0.005 * ((di * di + dj * dj) as f32).sqrt() * g.cell;
            if s > best.0 + 1e-6 {
                best = (s, di, dj, a);
            }
        }
    }
    (Vec2::new(best.1 as f32 * g.cell, best.2 as f32 * g.cell), best.3)
}

pub fn register(g: &Grids, footprint: &[Vec2], max_m: f32) -> (Vec2, f32) {
    let base = g.cells_in(footprint, Vec2::ZERO);
    if base.is_empty() {
        return (Vec2::ZERO, 0.0);
    }
    let inside: std::collections::BTreeSet<usize> = base.iter().copied().collect();
    let r = (1.0 / g.cell).round() as i64;
    let mut ring = std::collections::BTreeSet::new();
    for &c in &base {
        let (i, j) = ((c % g.w) as i64, (c / g.w) as i64);
        for dj in -r..=r {
            for di in -r..=r {
                let (a, b) = (i + di, j + dj);
                if a >= 0 && b >= 0 && (a as usize) < g.w && (b as usize) < g.h {
                    let d = b as usize * g.w + a as usize;
                    if !inside.contains(&d) {
                        ring.insert(d);
                    }
                }
            }
        }
    }
    let ring: Vec<usize> = ring.into_iter().collect();
    best_shift(g, &base, &ring, max_m)
}

pub fn registration(g: &Grids, footprints: &[&[Vec2]], max_m: f32) -> Vec2 {
    let mut inside = vec![false; g.w * g.h];
    for fp in footprints {
        for c in g.cells_in(fp, Vec2::ZERO) {
            inside[c] = true;
        }
    }
    let ring_m = dilate(&inside, g.w, g.h, 2);
    let base: Vec<usize> = (0..g.w * g.h).filter(|&c| inside[c]).collect();
    let ring: Vec<usize> = (0..g.w * g.h).filter(|&c| ring_m[c] && !inside[c]).collect();
    if base.is_empty() {
        return Vec2::ZERO;
    }
    let (shift, share) = best_shift(g, &base, &ring, max_m);
    let base_share = base.iter().filter(|&&c| g.building[c]).count() as f32 / base.len() as f32;
    if share < base_share { Vec2::ZERO } else { shift }
}

fn ransac_planes(pts: &[(f64, f64, f64)], rng: &mut Rng) -> Vec<(RoofPlane, f64, usize, f32)> {
    let total = pts.len();
    let min_in = (total as f64 * 0.08).max(25.0) as usize;
    let mut left: Vec<usize> = (0..total).collect();
    let mut out = Vec::new();
    while left.len() >= min_in && out.len() < 6 {
        let mut best: Option<Vec<usize>> = None;
        for _ in 0..250 {
            let s = [left[rng.below(left.len())], left[rng.below(left.len())], left[rng.below(left.len())]];
            let (p0, p1, p2) = (pts[s[0]], pts[s[1]], pts[s[2]]);
            let u = (p1.0 - p0.0, p1.1 - p0.1, p1.2 - p0.2);
            let v = (p2.0 - p0.0, p2.1 - p0.1, p2.2 - p0.2);
            let nrm = (u.1 * v.2 - u.2 * v.1, u.2 * v.0 - u.0 * v.2, u.0 * v.1 - u.1 * v.0);
            let nn = (nrm.0 * nrm.0 + nrm.1 * nrm.1 + nrm.2 * nrm.2).sqrt();
            if nn < 1e-6 || nrm.2.abs() / nn < 0.3 {
                continue;
            }
            let nrm = (nrm.0 / nn, nrm.1 / nn, nrm.2 / nn);
            let inl: Vec<usize> = left
                .iter()
                .copied()
                .filter(|&i| {
                    let p = pts[i];
                    ((p.0 - p0.0) * nrm.0 + (p.1 - p0.1) * nrm.1 + (p.2 - p0.2) * nrm.2).abs() < 0.15
                })
                .collect();
            if best.as_ref().is_none_or(|b| inl.len() > b.len()) {
                best = Some(inl);
            }
        }
        let Some(inl) = best.filter(|b| b.len() >= min_in) else { break };
        let q: Vec<(f64, f64, f64)> = inl.iter().map(|&i| pts[i]).collect();
        let Some(((a, b, c), rms)) = fit_plane(&q) else { break };
        let slope = (a.hypot(b)).atan().to_degrees();
        let az = ((-a).atan2(-b).to_degrees() + 360.0) % 360.0;
        let mut zs: Vec<f32> = q.iter().map(|p| p.2 as f32).collect();
        zs.sort_by(|a, b| a.total_cmp(b));
        out.push((
            RoofPlane { share: inl.len() as f32 / total as f32, slope_deg: slope as f32, azimuth_deg: az as f32, coefficients: [a, b, c] },
            rms,
            inl.len(),
            pct(&zs, 0.05),
        ));
        let set: std::collections::BTreeSet<usize> = inl.into_iter().collect();
        left.retain(|i| !set.contains(i));
    }
    out
}

fn ang_diff(a: f32, b: f32) -> f32 {
    let d = (a - b).rem_euclid(360.0);
    d.min(360.0 - d)
}

fn roof_shape(planes: &[RoofPlane]) -> RoofShape {
    let major: Vec<&RoofPlane> = planes.iter().filter(|p| p.share >= 0.12).collect();
    if major.is_empty() {
        return RoofShape::Complex;
    }
    let flat_share: f32 = major.iter().filter(|p| p.slope_deg < 6.0).map(|p| p.share).sum();
    let mut sloped: Vec<&&RoofPlane> = major.iter().filter(|p| p.slope_deg >= 6.0).collect();
    if sloped.is_empty() {
        return RoofShape::Flat;
    }
    sloped.sort_by(|a, b| b.share.total_cmp(&a.share));
    let mut azs: Vec<f32> = Vec::new();
    for p in &sloped {
        if azs.iter().all(|&a| ang_diff(p.azimuth_deg, a) > 35.0) {
            azs.push(p.azimuth_deg);
        }
    }
    let cover: f32 = major.iter().map(|p| p.share).sum();
    if flat_share > 0.25 {
        return RoofShape::Complex;
    }
    if azs.len() == 2
        && ang_diff(azs[0], azs[1]) > 145.0
        && planes.iter().filter(|p| p.share >= 0.08).map(|p| p.share).sum::<f32>() >= 0.8
        && azs.iter().all(|a| {
            let slopes: Vec<_> = planes
                .iter()
                .filter(|p| p.share >= 0.08 && p.slope_deg >= 6.0 && ang_diff(p.azimuth_deg, *a) <= 35.0)
                .map(|p| p.slope_deg)
                .collect();
            let low = slopes.iter().copied().fold(f32::INFINITY, f32::min);
            let high = slopes.iter().copied().fold(f32::NEG_INFINITY, f32::max);
            slopes.len() >= 2 && low < 45.0 && high > 45.0 && high - low >= 15.0
        })
    {
        return RoofShape::Gambrel;
    }
    match azs.len() {
        1 if cover > 0.6 => RoofShape::Skillion,
        2 if ang_diff(azs[0], azs[1]) > 145.0 => RoofShape::Gabled,
        3 | 4 => RoofShape::Hipped,
        _ => RoofShape::Complex,
    }
}

fn roof_envelope(planes: &[RoofPlane], shape: RoofShape, footprint: &[Vec2], centre: Vec2, points: &[(f64, f64, f64)]) -> Option<(f32, f32)> {
    if !matches!(shape, RoofShape::Gabled | RoofShape::Gambrel | RoofShape::Hipped | RoofShape::Skillion) {
        return None;
    }
    let major: Vec<_> = planes.iter().filter(|p| p.share >= if shape == RoofShape::Gambrel { 0.08 } else { 0.12 }).collect();
    if major.is_empty() || major.iter().map(|p| p.share).sum::<f32>() < 0.8 || major.iter().any(|p| p.slope_deg < 6.0) {
        return None;
    }
    let height = |x: f64, y: f64| {
        major
            .iter()
            .map(|p| {
                let [a, b, c] = p.coefficients;
                a * x + b * y + c
            })
            .fold(f64::INFINITY, f64::min)
    };
    let mut residuals: Vec<_> = points.iter().map(|p| (height(p.0, p.1) - p.2).abs() as f32).collect();
    residuals.sort_by(f32::total_cmp);
    if pct(&residuals, 0.9) > 0.35 {
        return None;
    }
    let poly: Vec<_> = footprint.iter().map(|&p| p - centre).collect();
    let mut candidates = poly.clone();
    for i in 0..major.len() {
        for j in i + 1..major.len() {
            let p = major[i].coefficients;
            let q = major[j].coefficients;
            let (a, b, c) = (p[0] - q[0], p[1] - q[1], p[2] - q[2]);
            for k in 0..poly.len() {
                let (u, v) = (poly[k], poly[(k + 1) % poly.len()]);
                let d0 = a * u.x as f64 + b * u.y as f64 + c;
                let d1 = a * v.x as f64 + b * v.y as f64 + c;
                if (d0 >= 0.0) != (d1 >= 0.0) {
                    let t = (d0 / (d0 - d1)) as f32;
                    candidates.push(u.lerp(v, t));
                }
            }
            for r in major.iter().skip(j + 1) {
                let (d, e, f) = (p[0] - r.coefficients[0], p[1] - r.coefficients[1], p[2] - r.coefficients[2]);
                let det = a * e - b * d;
                if det.abs() < 1e-6 {
                    continue;
                }
                let v = Vec2::new(((b * f - c * e) / det) as f32, ((c * d - a * f) / det) as f32);
                if point_in_polygon(v, &poly) {
                    candidates.push(v);
                }
            }
        }
    }
    let eave = poly.iter().map(|p| height(p.x as f64, p.y as f64) as f32).fold(f32::INFINITY, f32::min);
    let ridge = candidates.iter().map(|p| height(p.x as f64, p.y as f64) as f32).fold(f32::NEG_INFINITY, f32::max);
    (eave >= 1.0 && ridge > eave && ridge < 150.0 && ridge - eave <= 25.0).then_some((eave, ridge))
}

fn roof_boundary_support(planes: &[RoofPlane], footprint: &[Vec2], centre: Vec2, points: &[(f64, f64, f64)], eave: f32) -> (f32, f32) {
    let major: Vec<_> = planes.iter().filter(|p| p.share >= 0.08).collect();
    if major.is_empty() {
        return (0.0, 0.0);
    }
    let height = |x: f64, y: f64| {
        major.iter().map(|p| p.coefficients[0] * x + p.coefficients[1] * y + p.coefficients[2]).fold(f64::INFINITY, f64::min)
    };
    let supported: Vec<_> = points.iter().filter(|p| (height(p.0, p.1) - p.2).abs() <= 0.35).collect();
    let (mut all, mut hit, mut low, mut low_hit) = (0, 0, 0, 0);
    for i in 0..footprint.len() {
        let (a, b) = (footprint[i], footprint[(i + 1) % footprint.len()]);
        let n = a.dist(b).ceil().max(1.0) as usize;
        for j in 0..n {
            let t = (j as f32 + 0.5) / n as f32;
            let p = a.lerp(b, t) - centre;
            let (x, y) = (p.x as f64, p.y as f64);
            let seen = supported.iter().any(|p| (p.0 - x).hypot(p.1 - y) <= 1.25);
            all += 1;
            hit += seen as usize;
            if height(x, y) <= eave as f64 + 0.5 {
                low += 1;
                low_hit += seen as usize;
            }
        }
    }
    (hit as f32 / all.max(1) as f32, low_hit as f32 / low.max(1) as f32)
}

pub fn roof_of(cloud: &Cloud, g: &Grids, footprint: &[Vec2]) -> Option<RoofFit> {
    if footprint.len() < 3 {
        return None;
    }
    let small = signed_area(footprint).abs() < 40.0;
    let still = register(g, footprint, 0.0);
    let moved = register(g, footprint, 2.5);
    let (shift, mask_cover) = if still.1 >= 0.7 || moved.1 < still.1 + 0.2 { still } else { moved };
    let fp: Vec<Vec2> = footprint.iter().map(|&p| p + shift).collect();
    let cells = g.cells_in(footprint, shift);
    if cells.is_empty() {
        return None;
    }
    let ctr = centroid(&fp);
    let (lo, hi) = bbox(&fp);
    let mut ring = Vec::new();
    let mut inner_dtm = Vec::new();
    let (i0, j0) = (((lo.x - 3.0 - g.ox) / g.cell).floor().max(0.0) as usize, ((lo.y - 3.0 - g.oy) / g.cell).floor().max(0.0) as usize);
    let (i1, j1) = ((((hi.x + 3.0 - g.ox) / g.cell).ceil().max(0.0)) as usize, (((hi.y + 3.0 - g.oy) / g.cell).ceil().max(0.0)) as usize);
    for j in j0..j1.min(g.h) {
        for i in i0..i1.min(g.w) {
            let c = j * g.w + i;
            let p = g.centre(c);
            if point_in_polygon(p, &fp) {
                inner_dtm.push(g.dtm[c]);
                continue;
            }
            let d = dist_to_boundary(&fp, p);
            if (1.0..=3.0).contains(&d) && g.ground_seen[c] && !g.building[c] {
                ring.push(g.dtm[c]);
            }
        }
    }
    let ground_observed = ring.len() >= 4;
    let ground_z = if ground_observed { median(&mut ring)? } else { median(&mut inner_dtm)? };
    let collect = |allow_veg: bool| {
        let mut pts: Vec<(f64, f64, f64)> = Vec::new();
        for &c in &cells {
            if g.veg[c] && !allow_veg {
                continue;
            }
            for &k in g.pts_in(c) {
                let p = &cloud.points[k as usize];
                let h = p.z - ground_z;
                let veg_class = matches!(p.class, class::LOW_VEG | class::MED_VEG | class::HIGH_VEG);
                if h < 1.5 || p.class == class::GROUND || (veg_class && !allow_veg) {
                    continue;
                }
                if allow_veg && veg_class && !(p.nret == 1 && (2.0..=9.0).contains(&h)) {
                    continue;
                }
                if !(p.class == class::BUILDING || p.nret == 1) {
                    continue;
                }
                let q = Vec2::new(p.x, p.y);
                if dist_to_boundary(&fp, q) < 0.3 {
                    continue;
                }
                pts.push(((p.x - ctr.x) as f64, (p.y - ctr.y) as f64, h as f64));
            }
        }
        pts
    };
    let mut pts = collect(false);
    if pts.len() < 20 {
        pts = collect(true);
    }
    if pts.len() < 20 {
        return None;
    }
    let seed = ((ctr.x * 100.0).round() as i64 as u64).wrapping_mul(0x9E3779B97F4A7C15) ^ ((ctr.y * 100.0).round() as i64 as u64);
    let mut rng = Rng::new(seed);
    let mut sample = pts.clone();
    if sample.len() > 4000 {
        let mut idx: Vec<usize> = (0..sample.len()).collect();
        idx.sort_by_key(|&i| mix(i as u64 ^ seed));
        idx.truncate(4000);
        idx.sort_unstable();
        sample = idx.into_iter().map(|i| pts[i]).collect();
    }
    let planes = ransac_planes(&sample, &mut rng);
    let raw_planes: Vec<RoofPlane> = planes.iter().map(|p| p.0).collect();
    let mut shape = roof_shape(&raw_planes);
    let mut major: Vec<(RoofPlane, f64, usize, f32)> = planes.iter().copied().filter(|p| p.0.share >= if shape == RoofShape::Gambrel { 0.08 } else { 0.12 }).collect();
    major.sort_by(|a, b| b.0.share.total_cmp(&a.0.share));
    let envelope = roof_envelope(&raw_planes, shape, &fp, ctr, &pts);
    if shape == RoofShape::Gambrel && envelope.is_none() {
        shape = RoofShape::Complex;
    }
    let mut hs: Vec<f32> = pts.iter().map(|p| p.2 as f32).collect();
    hs.sort_by(|a, b| a.total_cmp(b));
    let (p10, p95, p98) = (pct(&hs, 0.10), pct(&hs, 0.95), pct(&hs, 0.98));
    let flat_top = if small && p95 - pct(&hs, 0.5) > 1.5 { pct(&hs, 0.5) } else { p95 };
    let mut eave = envelope.map_or_else(
        || match (shape, major.iter().find(|p| p.0.slope_deg >= 6.0)) {
            (RoofShape::Flat, _) => flat_top,
            (_, Some(p)) => p.3.max(p10),
            _ => p10,
        },
        |e| e.0,
    );
    let half_width = {
        let mut best = f32::MAX;
        for i in 0..fp.len() {
            let (a, b) = (fp[i], fp[(i + 1) % fp.len()]);
            let l = a.dist(b);
            if l < 0.5 {
                continue;
            }
            let d = (b - a) / l;
            let nrm = d.perp();
            let ext = |v: Vec2| fp.iter().fold((f32::MAX, f32::MIN), |(lo, hi), &p| (lo.min(p.dot(v)), hi.max(p.dot(v))));
            let (u, w) = (ext(d), ext(nrm));
            best = best.min((u.1 - u.0).min(w.1 - w.0) / 2.0);
        }
        best
    };
    let mut wing_eave = None;
    let mut wing_share = 0.0f32;
    if shape != RoofShape::Flat && envelope.is_none() {
        let mut inner: Vec<f32> = pts
            .iter()
            .filter(|p| dist_to_boundary(&fp, Vec2::new(ctr.x + p.0 as f32, ctr.y + p.1 as f32)) >= 1.5)
            .map(|p| p.2 as f32)
            .collect();
        inner.sort_by(|a, b| a.total_cmp(b));
        let mut high: Vec<f32> = hs.iter().copied().filter(|h| *h > eave + 2.0).collect();
        high.sort_by(|a, b| a.total_cmp(b));
        let deciles: Vec<f32> = (1..=9).map(|k| pct(&hs, k as f32 / 10.0)).collect();
        let low_flat = deciles.windows(2).enumerate().any(|(k, w)| w[1] - w[0] >= 1.5 && k < 7);
        let roof_band = high.len() >= 20 && pct(&high, 0.90) - pct(&high, 0.10) <= 3.0 && pct(&high, 0.90) <= eave + 7.0;
        let two_parts = low_flat && roof_band && high.len() as f32 >= 0.3 * hs.len() as f32;
        if two_parts {
            wing_eave = Some(pct(&high, 0.10));
            wing_share = high.len() as f32 / hs.len().max(1) as f32;
        }
        if roof_band && high.len() as f32 >= 0.6 * hs.len() as f32 {
            eave = pct(&high, 0.10);
        } else if inner.len() >= 20 {
            let inner_p10 = pct(&inner, 0.10);
            if inner_p10 - eave > 2.0 {
                eave = inner_p10;
            }
        }
    }
    let ridge = if let Some((_, ridge)) = envelope {
        ridge
    } else if shape == RoofShape::Flat {
        if flat_top < p95 { eave } else { p98.max(eave) }
    } else {
        let base = wing_eave.unwrap_or(eave).max(eave);
        pct(&hs, 0.90).min(base + 0.7 * half_width.max(1.0)).max(eave)
    };
    let pitch = major.first().map(|p| if p.0.slope_deg >= 6.0 { p.0.slope_deg } else { 0.0 }).unwrap_or(0.0);
    let main_sloped = major.iter().find(|p| p.0.slope_deg >= 6.0);
    let ridge_dir = match (shape, main_sloped) {
        (RoofShape::Flat, _) | (_, None) => None,
        (_, Some(p)) => {
            let a = (p.0.azimuth_deg + 90.0).rem_euclid(180.0).to_radians();
            Some(Vec2::new(a.sin(), a.cos()))
        }
    };
    let in_major: usize = major.iter().map(|p| p.2).sum();
    let rms = if in_major > 0 {
        (major.iter().map(|p| p.1 * p.1 * p.2 as f64).sum::<f64>() / in_major as f64).sqrt() as f32
    } else {
        f32::NAN
    };
    if matches!(shape, RoofShape::Gabled | RoofShape::Gambrel) {
        if let Some(d) = ridge_dir {
            let base = wing_eave.unwrap_or(eave);
            let upper: Vec<&(f64, f64, f64)> = pts.iter().filter(|p| wing_eave.is_none() || p.2 as f32 >= base - 0.3).collect();
            let along: Vec<f32> = upper.iter().map(|p| p.0 as f32 * d.x + p.1 as f32 * d.y).collect();
            let (a0, a1) = along.iter().fold((f32::MAX, f32::MIN), |(lo, hi), &a| (lo.min(a), hi.max(a)));
            if a1 - a0 > 6.0 {
                let mut ends: Vec<f32> = upper.iter().zip(&along).filter(|(_, a)| **a < a0 + 1.2 || **a > a1 - 1.2).map(|(p, _)| p.2 as f32).collect();
                ends.sort_by(|a, b| a.total_cmp(b));
                if ends.len() >= 10 && ridge - base > 1.0 && pct(&ends, 0.8) < base + 0.45 * (ridge - base) {
                    shape = RoofShape::Hipped;
                }
            }
        }
    }
    let major_planes: Vec<RoofPlane> = major.into_iter().map(|p| p.0).collect();
    let support = roof_boundary_support(&major_planes, &fp, ctr, &pts, eave);
    Some(RoofFit {
        centre: ctr - shift,
        plane_envelope: envelope.is_some(),
        boundary_support: support.0,
        eave_support: support.1,
        ground_observed,
        wing_eave_m: wing_eave,
        wing_share,
        shape,
        eave_m: eave,
        ridge_m: ridge,
        pitch_deg: pitch,
        ridge_dir,
        fit_rms_m: rms,
        cover: major_planes.iter().map(|p| p.share).sum(),
        planes: major_planes,
        shift,
        ground_z,
        points: pts.len(),
        cloud: pts,
        mask_cover,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lidar::Point;

    fn fitted(kind: usize, slope: f32) -> RoofFit {
        fitted_with_inset(kind, slope, 0.0)
    }

    fn fitted_with_inset(kind: usize, slope: f32, inset: f32) -> RoofFit {
        let footprint = vec![Vec2::new(10.0, 10.0), Vec2::new(26.0, 10.0), Vec2::new(26.0, 30.0), Vec2::new(10.0, 30.0)];
        let mut points = Vec::new();
        for y in 0..80 {
            for x in 0..80 {
                let (x, y) = ((x as f32 + 0.5) * 0.5, (y as f32 + 0.5) * 0.5);
                points.push(Point { x, y, z: 100.0, class: class::GROUND, ret: 1, nret: 1 });
                if point_in_polygon(Vec2::new(x, y), &footprint) && dist_to_boundary(&footprint, Vec2::new(x, y)) >= inset {
                    let height = match kind {
                        0 => 6.0,
                        1 => 3.0 + (8.0 - (x - 18.0).abs()) * slope,
                        2 => 3.0 + (8.0 - (x - 18.0).abs()).min(10.0 - (y - 20.0).abs()) * slope,
                        4 => {
                            let d = 8.0 - (x - 18.0).abs();
                            3.0 + d.min(2.0) * 1.8 + (d - 2.0).max(0.0) * 0.45
                        }
                        _ => 3.0 + (x - 10.0) * slope,
                    };
                    points.push(Point { x, y, z: 100.0 + height, class: class::BUILDING, ret: 1, nret: 1 });
                }
            }
        }
        let cloud = Cloud { raw_points: points.len() as u64, points, size: 40.0, work_unit: String::new(), year: 2022, date: String::new(), raster: false };
        let grid = Grids::new(&cloud);
        roof_of(&cloud, &grid, &footprint).unwrap()
    }

    #[test]
    fn physical_roof_dimensions_preserve_eaves_and_steep_ridges() {
        let mut max_error = 0.0f32;
        for (kind, slope) in [(0, 0.0), (1, 0.35), (1, 0.8), (1, 1.2), (2, 0.8), (3, 0.4)] {
            let fit = fitted(kind, slope);
            let (eave, ridge) = if kind == 0 { (6.0, 6.0) } else { (3.0, 3.0 + if kind == 3 { 16.0 } else { 8.0 } * slope) };
            println!("kind={kind} slope={slope} expected={eave:.2}/{ridge:.2} fit={:.2}/{:.2} shape={:?}", fit.eave_m, fit.ridge_m, fit.shape);
            max_error = max_error.max((fit.eave_m - eave).abs()).max((fit.ridge_m - ridge).abs());
        }
        assert!(max_error < 0.6, "max physical height error {max_error}");
    }

    #[test]
    fn two_pitch_roof_requires_opposed_supported_envelope() {
        let fit = fitted(4, 0.0);
        assert_eq!(fit.shape, RoofShape::Gambrel, "{:?}", fit.planes);
        assert!(fit.plane_envelope);
        assert!((fit.eave_m - 3.0).abs() < 0.6 && (fit.ridge_m - 9.3).abs() < 0.6);
        assert_eq!(fitted(1, 0.8).shape, RoofShape::Gabled);
    }

    #[test]
    fn upper_planes_do_not_establish_observed_eave_support() {
        let complete = fitted(1, 0.8);
        let partial = fitted_with_inset(1, 0.8, 2.0);
        assert!(complete.plane_envelope && partial.plane_envelope);
        assert!((complete.ridge_m - partial.ridge_m).abs() < 0.2);
        assert!(complete.eave_support > 0.8 && complete.boundary_support > 0.8);
        assert!(partial.eave_support < 0.2 && partial.boundary_support < 0.2);
    }
}
