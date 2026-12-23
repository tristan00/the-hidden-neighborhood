use geo::BoundingRect;
use map::gx;
use map::schema::{Building, Map, Pt, RoofFace};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::sync::OnceLock;

#[derive(Deserialize, Clone)]
struct RoofForm {
    kind: String,
    #[serde(default)]
    profile: Vec<[f64; 2]>,
    #[serde(default)]
    curve: Option<[f64; 2]>,
    #[serde(default)]
    segments: usize,
    #[serde(default)]
    ridge: f64,
    #[serde(default)]
    hip_from: f64,
    #[serde(default)]
    apex: bool,
}

impl RoofForm {
    fn half_profile(&self) -> Vec<[f64; 2]> {
        match self.curve {
            Some([a, b]) => (0..=self.segments.max(1))
                .map(|k| {
                    let q = k as f64 / self.segments.max(1) as f64;
                    [q, (1.0 - (1.0 - q).powf(a)).max(0.0).powf(b)]
                })
                .collect(),
            None => self.profile.clone(),
        }
    }
}

#[derive(Deserialize)]
struct RoofsDef {
    form: BTreeMap<String, RoofForm>,
}

fn form_of(name: &str) -> Option<RoofForm> {
    static CACHE: OnceLock<BTreeMap<String, RoofForm>> = OnceLock::new();
    if let Some(map) = CACHE.get() {
        return map.get(name).cloned();
    }
    if let Some(Ok(defs)) = map::defs::try_load::<RoofsDef>("render/roofs") {
        let map = CACHE.get_or_init(|| defs.form);
        return map.get(name).cloned();
    }
    match name {
        "flat" => Some(RoofForm { kind: "flat".into(), profile: vec![], curve: None, segments: 0, ridge: 0.0, hip_from: 0.0, apex: false }),
        "skillion" => Some(RoofForm { kind: "shed".into(), profile: vec![[0.0, 0.0], [1.0, 1.0]], curve: None, segments: 0, ridge: 0.0, hip_from: 0.0, apex: false }),
        _ => Some(RoofForm { kind: "ridge".into(), profile: vec![[0.0, 0.0], [1.0, 1.0]], curve: None, segments: 0, ridge: 0.5, hip_from: 1.0, apex: false }),
    }
}

fn open_ring(r: &[Pt]) -> &[Pt] {
    if r.len() > 1 && r[0] == r[r.len() - 1] {
        &r[..r.len() - 1]
    } else {
        r
    }
}

fn open_ring_3(r: &[[f64; 3]]) -> &[[f64; 3]] {
    if r.len() > 1 && r[0] == r[r.len() - 1] {
        &r[..r.len() - 1]
    } else {
        r
    }
}

fn signed_area(r: &[Pt]) -> f64 {
    let n = r.len();
    if n < 3 {
        return 0.0;
    }
    (0..n).map(|i| {
        let (a, c) = (r[i], r[(i + 1) % n]);
        a[0] * c[1] - c[0] * a[1]
    }).sum::<f64>() * 0.5
}

fn seg_dist(p: Pt, a: Pt, c: Pt) -> f64 {
    let (dx, dy) = (c[0] - a[0], c[1] - a[1]);
    let l2 = dx * dx + dy * dy;
    let t = if l2 > 0.0 { (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l2).clamp(0.0, 1.0) } else { 0.0 };
    (p[0] - (a[0] + dx * t)).hypot(p[1] - (a[1] + dy * t))
}

fn face_dist(ring: &[Pt], p: Pt) -> f64 {
    let closed = [ring.to_vec()];
    if super::inside(p, &closed) {
        return 0.0;
    }
    (0..ring.len()).map(|i| seg_dist(p, ring[i], ring[(i + 1) % ring.len()])).fold(f64::INFINITY, f64::min)
}

fn face_plane(r: &[[f64; 3]]) -> Option<[f64; 3]> {
    let mut n = [0.0; 3];
    for i in 0..r.len() {
        let (p, q) = (r[i], r[(i + 1) % r.len()]);
        n[0] += (p[1] - q[1]) * (p[2] + q[2]);
        n[1] += (p[2] - q[2]) * (p[0] + q[0]);
        n[2] += (p[0] - q[0]) * (p[1] + q[1]);
    }
    let k = r.len() as f64;
    let m = r.iter().fold([0.0; 3], |a, p| [a[0] + p[0] / k, a[1] + p[1] / k, a[2] + p[2] / k]);
    let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    if !(l > 0.0) || n[2].abs() / l < f64::EPSILON.sqrt() {
        return None;
    }
    Some([m[2] + (n[0] * m[0] + n[1] * m[1]) / n[2], -n[0] / n[2], -n[1] / n[2]])
}

fn eval_faces(faces: &[RoofFace], base: f64, eave: f64, ridge: f64, rings: &[Vec<Pt>], q: Pt) -> Option<f64> {
    if ridge <= eave + 0.05 || faces.is_empty() {
        return None;
    }
    let max_faces = rings.first().map_or(16, |r| r.len() * 2 + 8).min(24);
    if faces.len() > max_faces {
        return None;
    }
    let eave_rel = eave - base;
    let ridge_rel = ridge - base;
    struct ValidFace {
        ring: Vec<Pt>,
        c: [f64; 3],
        zmin: f64,
        zmax: f64,
    }
    let valid: Vec<ValidFace> = faces
        .iter()
        .filter_map(|f| {
            let r = open_ring_3(&f.ring);
            if r.len() < 3 {
                return None;
            }
            let ring: Vec<Pt> = r.iter().map(|v| [v[0], v[1]]).collect();
            if signed_area(&ring).abs() < 0.05 {
                return None;
            }
            let c = face_plane(r)?;
            if (1.0 + c[1] * c[1] + c[2] * c[2]).sqrt() > 2.5 {
                return None;
            }
            let (mut zmin, mut zmax) = (f64::INFINITY, f64::NEG_INFINITY);
            for v in r {
                zmin = zmin.min(v[2]);
                zmax = zmax.max(v[2]);
            }
            Some(ValidFace { ring, c, zmin, zmax })
        })
        .collect();
    if valid.is_empty() {
        return None;
    }
    let (mut all_min, mut all_max) = (f64::INFINITY, f64::NEG_INFINITY);
    for f in &valid {
        all_min = all_min.min(f.zmin);
        all_max = all_max.max(f.zmax);
        if f.zmin < eave_rel - 0.35 || f.zmax > ridge_rel + 1.5 {
            return None;
        }
        if f.zmin > eave_rel + 0.65 && valid.len() > 1 {
            let meets = valid.iter().any(|g| !std::ptr::eq(f, g) && (f.zmin - g.zmax).abs() <= 0.30);
            if !meets {
                return None;
            }
        }
    }
    if all_max < eave_rel + 0.05 || all_min > eave_rel + 0.45 {
        return None;
    }
    let fp_area: f64 = rings
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let a = signed_area(open_ring(r)).abs();
            if i == 0 { a } else { -a }
        })
        .sum::<f64>()
        .max(0.0);
    if fp_area > 1.0 {
        let cover: f64 = valid.iter().map(|f| signed_area(&f.ring).abs()).sum();
        if cover / fp_area < 0.90 {
            return None;
        }
        if let Some(bb) = gx::poly_of(&rings.to_vec()).bounding_rect() {
            let (mut inside_n, mut covered_n) = (0usize, 0usize);
            for iy in 0..14 {
                let y = bb.min().y + (iy as f64 + 0.5) * (bb.max().y - bb.min().y) / 14.0;
                for ix in 0..14 {
                    let x = bb.min().x + (ix as f64 + 0.5) * (bb.max().x - bb.min().x) / 14.0;
                    let pt = [x, y];
                    if super::inside(pt, rings) {
                        inside_n += 1;
                        if valid.iter().any(|f| face_dist(&f.ring, pt) <= 0.15) {
                            covered_n += 1;
                        }
                    }
                }
            }
            if inside_n >= 10 && (covered_n as f64) < 0.92 * inside_n as f64 {
                return None;
            }
        }
    }
    let ds: Vec<f64> = valid.iter().map(|f| face_dist(&f.ring, q)).collect();
    let near = ds.iter().copied().fold(f64::INFINITY, f64::min);
    let z = valid
        .iter()
        .zip(&ds)
        .filter(|(_, d)| **d <= near + 0.05)
        .map(|(f, _)| f.c[0] + f.c[1] * q[0] + f.c[2] * q[1])
        .fold(f64::NEG_INFINITY, f64::max);
    z.is_finite().then_some(base + z)
}

fn eval_parametric(rings: &[Vec<Pt>], eave: f64, ridge: f64, roof: &str, roof_dir: Pt, q: Pt) -> f64 {
    let rise = ridge - eave;
    let Some(form) = form_of(roof).filter(|f| f.kind != "flat" && rise > 0.0) else {
        return eave;
    };
    let Some(ring0) = rings.first().map(|r| open_ring(r)).filter(|r| r.len() >= 3) else {
        return eave;
    };
    let l = (roof_dir[0].powi(2) + roof_dir[1].powi(2)).sqrt();
    let d = if l > 0.0 { [roof_dir[0] / l, roof_dir[1] / l] } else { [1.0, 0.0] };
    let n = [-d[1], d[0]];
    let span = |f: &dyn Fn(Pt) -> f64| {
        let (mut lo, mut hi) = (f64::MAX, f64::MIN);
        for &pt in ring0 {
            let v = f(pt);
            lo = lo.min(v);
            hi = hi.max(v);
        }
        ((lo + hi) / 2.0, ((hi - lo) / 2.0).max(f64::MIN_POSITIVE))
    };
    let (tr, w) = span(&|pt| pt[0] * n[0] + pt[1] * n[1]);
    let (sr, hl) = span(&|pt| pt[0] * d[0] + pt[1] * d[1]);
    let prof = form.half_profile();
    let lines: Vec<[f64; 2]> = prof
        .windows(2)
        .filter(|seg| (seg[1][0] - seg[0][0]).abs() > 1e-12)
        .map(|seg| {
            let ([q0, h0], [q1, h1]) = (seg[0], seg[1]);
            let k = (h1 - h0) / (q1 - q0);
            [h0 - k * q0, k]
        })
        .collect();
    if lines.is_empty() {
        return eave;
    }
    let mut planes = Vec::new();
    let mut add = |c: f64, al: f64, be: f64, up: f64| {
        for [a, k] in &lines {
            let (c, al, be) = (a + up + k * c, k * al, k * be);
            planes.push([c - al * tr - be * sr, al * n[0] + be * d[0], al * n[1] + be * d[1]]);
        }
    };
    let mut floor = None;
    match form.kind.as_str() {
        "shed" => add(0.5, 0.0, -1.0 / (2.0 * hl), 0.0),
        "radial" => {
            let rn = ring0.len() as f64;
            let c = ring0.iter().fold([0.0, 0.0], |a, p| [a[0] + p[0] / rn, a[1] + p[1] / rn]);
            for i in 0..ring0.len() {
                let (a, e) = (ring0[i], ring0[(i + 1) % ring0.len()]);
                let el = ((e[0] - a[0]).powi(2) + (e[1] - a[1]).powi(2)).sqrt();
                if el <= 0.0 {
                    continue;
                }
                let mut o = [(e[1] - a[1]) / el, -(e[0] - a[0]) / el];
                if o[0] * (a[0] - c[0]) + o[1] * (a[1] - c[1]) < 0.0 {
                    o = [-o[0], -o[1]];
                }
                let dd = o[0] * (a[0] - c[0]) + o[1] * (a[1] - c[1]);
                if dd <= 0.0 {
                    continue;
                }
                let pq = [(o[0] * a[0] + o[1] * a[1]) / dd, -o[0] / dd, -o[1] / dd];
                for [h, k] in &lines {
                    planes.push([h + k * pq[0], k * pq[1], k * pq[2]]);
                }
            }
            floor = Some(0.0);
        }
        _ => {
            let r = form.ridge.clamp(1e-4, 1.0 - 1e-4);
            add(1.0 / (2.0 * r), 1.0 / (2.0 * w * r), 0.0, 0.0);
            add(1.0 / (2.0 * (1.0 - r)), -1.0 / (2.0 * w * (1.0 - r)), 0.0, 0.0);
            if form.hip_from < 1.0 {
                let e = if form.apex { hl } else { w.min(hl) };
                add(hl / e, 0.0, -1.0 / e, form.hip_from);
                add(hl / e, 0.0, 1.0 / e, form.hip_from);
            }
        }
    }
    if planes.is_empty() {
        return eave;
    }
    let share = |pt: Pt| -> f64 {
        let v = planes.iter().map(|c| c[0] + c[1] * pt[0] + c[2] * pt[1]).fold(f64::INFINITY, f64::min);
        floor.map_or(v, |f| v.max(f))
    };
    let mut top = f64::NEG_INFINITY;
    for &pt in ring0 {
        top = top.max(share(pt));
    }
    if form.kind == "ridge" {
        let t_ridge = tr + w * (2.0 * form.ridge - 1.0);
        for k in 0..=8 {
            let s_val = sr - hl + (2.0 * hl) * (k as f64 / 8.0);
            let pt = [n[0] * t_ridge + d[0] * s_val, n[1] * t_ridge + d[1] * s_val];
            if super::inside(pt, rings) {
                top = top.max(share(pt));
            }
        }
    }
    if let Some(bb) = gx::poly_of(&rings.to_vec()).bounding_rect() {
        for iy in 0..=8 {
            let y = bb.min().y + (iy as f64 / 8.0) * (bb.max().y - bb.min().y);
            for ix in 0..=8 {
                let x = bb.min().x + (ix as f64 / 8.0) * (bb.max().x - bb.min().x);
                let pt = [x, y];
                if super::inside(pt, rings) {
                    top = top.max(share(pt));
                }
            }
        }
    }
    if super::inside(q, rings) {
        top = top.max(share(q));
    }
    let top = if top > 0.0 { top } else { 1.0 };
    eave + rise * (share(q) / top).clamp(0.0, 1.0)
}

fn eval_volume(rings: &[Vec<Pt>], base: f64, eave: f64, ridge: f64, roof: &str, roof_dir: Pt, faces: &[RoofFace], q: Pt) -> f64 {
    if let Some(z) = eval_faces(faces, base, eave, ridge, rings, q) {
        return z;
    }
    eval_parametric(rings, eave, ridge, roof, roof_dir, q)
}

fn part_faces_for(b: &Building, p_rings: &[Vec<Pt>], p_base: f64, p_ridge: f64) -> Vec<RoofFace> {
    if b.roof_faces.is_empty() {
        return vec![];
    }
    let dz = p_base - b.base;
    b.roof_faces
        .iter()
        .filter(|f| {
            let n = f.ring.len();
            if n < 3 {
                return false;
            }
            let (mut sx, mut sy, mut zmin, mut zmax) = (0.0, 0.0, f64::INFINITY, f64::NEG_INFINITY);
            for v in &f.ring {
                sx += v[0];
                sy += v[1];
                zmin = zmin.min(v[2]);
                zmax = zmax.max(v[2]);
            }
            let c = [sx / n as f64, sy / n as f64];
            super::inside(c, p_rings) && zmax <= p_ridge + 2.0 && zmin >= p_base - b.base - 1.5
        })
        .map(|f| RoofFace {
            ring: f.ring.iter().map(|v| [v[0], v[1], v[2] - dz]).collect(),
            source: f.source.clone(),
            inferred: f.inferred,
        })
        .collect()
}

pub fn height_at(map: &Map, b: &Building, q: Pt) -> f64 {
    let ground = b.ground.unwrap_or_else(|| map.terrain.as_ref().map(|t| t.at(q)).unwrap_or(0.0));
    if !b.parts.is_empty() {
        let mut best: Option<f64> = None;
        for p in &b.parts {
            if super::inside(q, &p.rings) {
                let faces = part_faces_for(b, &p.rings, p.base, p.ridge);
                let z = eval_volume(&p.rings, p.base, p.eave, p.ridge, &p.roof, p.roof_dir, &faces, q);
                best = Some(best.map_or(z, |cur| cur.max(z)));
            }
        }
        if let Some(z) = best {
            return ground + z;
        }
    }
    ground + eval_volume(&b.rings, b.base, b.eave, b.ridge, &b.roof, b.roof_dir, &b.roof_faces, q)
}

pub fn pitch_at(b: &Building, q: Pt) -> f64 {
    let (rings, eave, ridge, roof, roof_dir) = b
        .parts
        .iter()
        .filter(|p| super::inside(q, &p.rings))
        .max_by(|a, c| a.ridge.total_cmp(&c.ridge))
        .map(|p| (&p.rings, p.eave, p.ridge, p.roof.as_str(), p.roof_dir))
        .unwrap_or((&b.rings, b.eave, b.ridge, b.roof.as_str(), b.roof_dir));
    let rise = (ridge - eave).max(0.0);
    if rise <= 0.0 || roof == "flat" {
        return 0.0;
    }
    let l = (roof_dir[0].powi(2) + roof_dir[1].powi(2)).sqrt();
    if l > 0.0 {
        if let Some(ring0) = rings.first().map(|r| open_ring(r)).filter(|r| !r.is_empty()) {
            let d = [roof_dir[0] / l, roof_dir[1] / l];
            let axis = if form_of(roof).is_some_and(|f| f.kind == "shed") { d } else { [-d[1], d[0]] };
            let (mut lo, mut hi) = (f64::MAX, f64::MIN);
            for &pt in ring0 {
                let v = pt[0] * axis[0] + pt[1] * axis[1];
                lo = lo.min(v);
                hi = hi.max(v);
            }
            let span = (hi - lo) * if form_of(roof).is_some_and(|f| f.kind == "shed") { 1.0 } else { 0.5 };
            if span > 0.0 {
                return (rise / span).atan().to_degrees();
            }
        }
    }
    match gx::obb(&gx::poly_of(&rings.to_vec())) {
        Some((_, _, _, hw)) if hw > 0.0 => (rise / hw).atan().to_degrees(),
        _ => 0.0,
    }
}
