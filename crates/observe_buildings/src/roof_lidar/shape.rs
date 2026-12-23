use super::planes::{ang, Pl};
use crate::fit::z_at;
use map::gx::P;
use serde::Deserialize;

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct ShapeDef {
    pub level_deg: f64,
    pub major_share: f64,
    pub az_tol: f64,
    pub flat_share: f64,
    pub complex_level: f64,
    pub break_deg: f64,
    pub break_diff: f64,
    pub half_hip: f64,
    pub fit_q: f64,
    pub fit_m: f64,
    pub eave_q: f64,
    pub ridge_q: f64,
}

#[derive(Debug, Clone)]
pub struct Told {
    pub shape: String,
    pub dir: f64,
    pub pitch: Option<f64>,
    pub eave: f64,
    pub ridge: f64,
    pub enveloped: bool,
    pub sides: usize,
}

fn sides<'a>(sloped: &[&'a Pl], tol: f64) -> Vec<(f64, Vec<&'a Pl>)> {
    let mut by: Vec<&Pl> = sloped.to_vec();
    by.sort_by(|a, b| b.share.total_cmp(&a.share));
    let mut out: Vec<(f64, Vec<&Pl>)> = vec![];
    for p in by {
        match out.iter_mut().find(|(a, _)| ang(*a, p.az) <= tol) {
            Some((_, v)) => v.push(p),
            None => out.push((p.az, vec![p])),
        }
    }
    out
}

fn breaks(faces: &[&Pl], d: &ShapeDef) -> bool {
    let lo = faces.iter().map(|p| p.slope).fold(f64::INFINITY, f64::min);
    let hi = faces.iter().map(|p| p.slope).fold(f64::NEG_INFINITY, f64::max);
    faces.len() >= 2 && lo < d.break_deg && hi > d.break_deg && hi - lo >= d.break_diff
}

fn main_plane<'a>(g: &[&'a Pl]) -> Option<&'a Pl> {
    g.iter().copied().max_by(|x, y| x.share.total_cmp(&y.share))
}

fn is_pyramidal(a: &[&Pl], b: &[&Pl], c: &[&Pl], e: &[&Pl], corners: &[P], pts: &[[f64; 3]]) -> bool {
    let (Some(pa), Some(pb), Some(pc), Some(pe)) = (main_plane(a), main_plane(b), main_plane(c), main_plane(e)) else {
        return false;
    };
    let nx = pa.c[1] - pb.c[1];
    let ny = pa.c[2] - pb.c[2];
    let d2 = nx * nx + ny * ny;
    if d2 <= 1e-12 {
        return false;
    }
    let inv = 1.0 / d2.sqrt();
    let p0 = P { x: (pb.c[0] - pa.c[0]) * nx / d2, y: (pb.c[0] - pa.c[0]) * ny / d2 };
    let u = P { x: -ny * inv, y: nx * inv };
    let v = P { x: nx * inv, y: ny * inv };
    let (mut min_u, mut max_u) = (f64::INFINITY, f64::NEG_INFINITY);
    let (mut min_v, mut max_v) = (f64::INFINITY, f64::NEG_INFINITY);
    if !corners.is_empty() {
        for q in corners {
            let pu = (q.x - p0.x) * u.x + (q.y - p0.y) * u.y;
            let pv = (q.x - p0.x) * v.x + (q.y - p0.y) * v.y;
            min_u = min_u.min(pu);
            max_u = max_u.max(pu);
            min_v = min_v.min(pv);
            max_v = max_v.max(pv);
        }
    } else {
        for p in pts {
            let pu = (p[0] - p0.x) * u.x + (p[1] - p0.y) * u.y;
            let pv = (p[0] - p0.x) * v.x + (p[1] - p0.y) * v.y;
            min_u = min_u.min(pu);
            max_u = max_u.max(pu);
            min_v = min_v.min(pv);
            max_v = max_v.max(pv);
        }
    }
    let span = (max_u - min_u).max(max_v - min_v);
    if !span.is_finite() || span <= 0.0 {
        return false;
    }
    let (mut t_lo, mut t_hi) = (min_u, max_u);
    let zr0 = z_at(&pa.c, p0.x, p0.y);
    let dzr = pa.c[1] * u.x + pa.c[2] * u.y;
    let mut signs = [0i8; 2];
    for (idx, end) in [pc, pe].iter().enumerate() {
        let ze0 = z_at(&end.c, p0.x, p0.y);
        let dze = end.c[1] * u.x + end.c[2] * u.y;
        let diff0 = zr0 - ze0;
        let diff1 = dzr - dze;
        if diff1.abs() <= 1e-6 {
            return false;
        }
        let t = -diff0 / diff1;
        if diff1 > 0.0 {
            t_hi = t_hi.min(t);
            signs[idx] = 1;
        } else {
            t_lo = t_lo.max(t);
            signs[idx] = -1;
        }
    }
    if signs[0] == signs[1] {
        return false;
    }
    let ridge_len = (t_hi - t_lo).max(0.0);
    ridge_len < 0.15 * span
}

pub fn tell(planes: &[Pl], pts: &[[f64; 3]], corners: &[P], inset: f64, tol: f64, eave_floor: f64, d: &ShapeDef) -> Option<Told> {
    let major: Vec<&Pl> = planes.iter().filter(|p| p.share >= d.major_share).collect();
    if major.is_empty() {
        return None;
    }
    let total: f64 = major.iter().map(|p| p.share).sum();
    let level: Vec<&Pl> = major.iter().copied().filter(|p| p.slope < d.level_deg).collect();
    let sloped: Vec<&Pl> = major.iter().copied().filter(|p| p.slope >= d.level_deg).collect();
    let level_share = level.iter().map(|p| p.share).sum::<f64>() / total;
    let mut zs: Vec<f64> = pts.iter().map(|p| p[2]).collect();
    let (qe, qr) = (map::quantile(&mut zs, d.eave_q).unwrap_or(f64::NAN), map::quantile(&mut zs, d.ridge_q).unwrap_or(f64::NAN));
    if level_share >= d.flat_share || sloped.is_empty() {
        let top = level.iter().max_by(|a, b| a.share.total_cmp(&b.share)).map_or(qr, |p| (p.lo + p.hi) / 2.0);
        return Some(Told { shape: "flat".into(), dir: 0.0, pitch: None, eave: top, ridge: top, enveloped: true, sides: 0 });
    }
    let groups = sides(&sloped, d.az_tol);
    let opposite = |a: f64, b: f64| ang(a, b) >= ang(0.0, std::f64::consts::PI.to_degrees()) - d.az_tol;
    let quarter = std::f64::consts::FRAC_PI_2.to_degrees();
    let mut slopes: Vec<f64> = sloped.iter().map(|p| p.slope).collect();
    let pitch = Some(map::quantile(&mut slopes, 0.5).unwrap_or(f64::NAN));
    let share = |g: &(f64, Vec<&Pl>)| g.1.iter().map(|p| p.share).sum::<f64>();
    let main = groups[0].0;
    let ridge_dir = (main + quarter).rem_euclid(std::f64::consts::TAU.to_degrees());
    let (shape, dir) = if level_share >= d.complex_level {
        ("complex", ridge_dir)
    } else {
        match groups.len() {
            1 => ("skillion", main),
            2 if opposite(groups[0].0, groups[1].0) => {
                let eave = groups.iter().flat_map(|g| g.1.iter()).map(|p| p.lo).fold(f64::INFINITY, f64::min);
                let top = groups.iter().flat_map(|g| g.1.iter()).map(|p| p.hi).fold(f64::NEG_INFINITY, f64::max);
                let clipped = planes.iter().filter(|p| p.share < d.major_share && p.slope >= d.level_deg && (ang(p.az, main) - quarter).abs() <= d.az_tol).any(|p| top > eave && (p.lo - eave) / (top - eave) >= d.half_hip && (p.hi - eave) / (top - eave) >= 1.0 - d.half_hip);
                (if groups.iter().all(|g| breaks(&g.1, d)) { "gambrel" } else if clipped { "half-hipped" } else { "gabled" }, ridge_dir)
            }
            4 => {
                let mut by = groups.clone();
                by.sort_by(|a, b| share(b).total_cmp(&share(a)));
                let (a, b) = (&by[0], by.iter().skip(1).find(|g| opposite(g.0, by[0].0)));
                match b {
                    Some(b) if by.iter().filter(|g| !std::ptr::eq(*g, a) && !std::ptr::eq(*g, b)).all(|g| ang(g.0, a.0) >= quarter - d.az_tol && ang(g.0, a.0) <= quarter + d.az_tol) => {
                        if by.iter().all(|g| breaks(&g.1, d)) {
                            ("mansard", ridge_dir)
                        } else {
                            let eave = a.1.iter().chain(&b.1).map(|p| p.lo).fold(f64::INFINITY, f64::min);
                            let top = a.1.iter().chain(&b.1).map(|p| p.hi).fold(f64::NEG_INFINITY, f64::max);
                            let end_groups: Vec<&(f64, Vec<&Pl>)> = by.iter().filter(|g| !std::ptr::eq(*g, a) && !std::ptr::eq(*g, b)).collect();
                            let ends = end_groups.iter().flat_map(|g| g.1.iter()).map(|p| p.lo).fold(f64::INFINITY, f64::min);
                            let s = if top > eave && (ends - eave) / (top - eave) >= d.half_hip {
                                "half-hipped"
                            } else if end_groups.len() == 2 && is_pyramidal(&a.1, &b.1, &end_groups[0].1, &end_groups[1].1, corners, pts) {
                                "pyramidal"
                            } else {
                                "hipped"
                            };
                            (s, ridge_dir)
                        }
                    }
                    _ => ("complex", ridge_dir),
                }
            }
            3 => ("hipped", ridge_dir),
            _ => ("complex", ridge_dir),
        }
    };
    let top_hi = sloped.iter().map(|p| p.hi).fold(f64::NEG_INFINITY, f64::max);
    let mut band_lo = sloped.iter().filter(|p| p.hi >= top_hi - tol).map(|p| p.lo).fold(f64::INFINITY, f64::min);
    loop {
        let next = sloped.iter().filter(|p| p.hi >= band_lo - tol).map(|p| p.lo).fold(band_lo, f64::min);
        if next >= band_lo {
            break;
        }
        band_lo = next;
    }
    let inset_drop = inset * pitch.unwrap_or(0.0).to_radians().tan();
    let eave_floor = (band_lo - inset_drop - tol).max(eave_floor);
    let ridge_ceil = top_hi + inset_drop + tol;
    let env = |x: f64, y: f64| sloped.iter().map(|p| z_at(&p.c, x, y)).fold(f64::INFINITY, f64::min);
    let mut off: Vec<f64> = pts.iter().map(|p| (env(p[0], p[1]) - p[2]).abs()).collect();
    let fits = shape != "complex" && map::quantile(&mut off, d.fit_q).unwrap_or(f64::NAN) <= d.fit_m;
    let fallback = || {
        let e = (band_lo - inset_drop).max(qe).max(eave_floor);
        let r = top_hi.max(qr);
        if band_lo.is_finite() && r > e { (e, r, false) } else { (qe.max(eave_floor), qr.max(eave_floor), false) }
    };
    let (eave, ridge, enveloped) = if fits {
        let c_eave = corners.iter().map(|c| env(c.x, c.y)).filter(|z| *z >= eave_floor).fold(f64::INFINITY, f64::min);
        let eave = if c_eave.is_finite() { c_eave } else { (band_lo - inset_drop).max(eave_floor) };
        let ridge = pts
            .iter()
            .map(|p| env(p[0], p[1]))
            .chain(corners.iter().map(|c| env(c.x, c.y)).filter(|z| *z <= ridge_ceil))
            .fold(f64::NEG_INFINITY, f64::max);
        if eave.is_finite() && ridge > eave && eave >= eave_floor { (eave, ridge, true) } else { fallback() }
    } else {
        fallback()
    };
    Some(Told { shape: shape.into(), dir, pitch, eave, ridge, enveloped, sides: groups.len() })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn def() -> ShapeDef {
        ShapeDef {
            level_deg: 6.5,
            major_share: 0.08,
            az_tol: 35.0,
            flat_share: 0.72,
            complex_level: 0.35,
            break_deg: 45.0,
            break_diff: 15.0,
            half_hip: 0.3,
            fit_q: 0.9,
            fit_m: 0.35,
            eave_q: 0.05,
            ridge_q: 0.95,
        }
    }

    #[test]
    fn protruding_low_extension_does_not_crush_gabled_eave() {
        let p_left = Pl { c: [6.0, 1.0, 0.0], share: 0.42, slope: 45.0, az: 270.0, lo: 6.5, hi: 9.8 };
        let p_right = Pl { c: [14.0, -1.0, 0.0], share: 0.42, slope: 45.0, az: 90.0, lo: 6.5, hi: 9.8 };
        let p_ext = Pl { c: [2.8, 0.0, 0.0], share: 0.16, slope: 0.0, az: 0.0, lo: 2.8, hi: 2.8 };
        let mut pts = vec![];
        for i in 1..=15 {
            let x = i as f64 * 0.5;
            let z = 10.0 - (x - 4.0).abs();
            for j in 1..=10 {
                pts.push([x, j as f64 * 0.5, z]);
            }
        }
        for i in 17..=24 {
            for j in 1..=4 {
                pts.push([i as f64 * 0.5, j as f64 * 0.5, 2.8]);
            }
        }
        let corners = vec![P { x: 0.0, y: 0.0 }, P { x: 13.0, y: 0.0 }, P { x: 13.0, y: 3.0 }, P { x: 8.0, y: 3.0 }, P { x: 8.0, y: 6.0 }, P { x: 0.0, y: 6.0 }];
        let t = tell(&[p_left, p_right, p_ext], &pts, &corners, 0.75, 0.15, 2.0, &def()).unwrap();
        assert_eq!(t.shape, "gabled");
        assert!(t.eave >= 5.5 && t.eave <= 6.5, "expected main eave near 6 m, got {:.2}", t.eave);
        assert!(t.ridge >= 9.5 && t.ridge <= 10.5, "expected ridge near 10 m, got {:.2}", t.ridge);
    }

    #[test]
    fn low_skirt_respects_eave_floor() {
        let p_left = Pl { c: [1.5, 1.0, 0.0], share: 0.48, slope: 45.0, az: 270.0, lo: 1.5, hi: 5.0 };
        let p_right = Pl { c: [8.5, -1.0, 0.0], share: 0.48, slope: 45.0, az: 90.0, lo: 1.5, hi: 5.0 };
        let mut pts = vec![];
        for i in 0..=14 {
            let x = i as f64 * 0.5;
            let z = (5.0 - (x - 3.5).abs()).max(1.2);
            for j in 0..=6 {
                pts.push([x, j as f64 * 0.5, z]);
            }
        }
        let corners = vec![P { x: -1.0, y: 0.0 }, P { x: 8.0, y: 0.0 }, P { x: 8.0, y: 3.0 }, P { x: -1.0, y: 3.0 }];
        let t = tell(&[p_left, p_right], &pts, &corners, 0.75, 0.15, 2.0, &def()).unwrap();
        assert!(t.eave >= 2.0, "expected eave >= 2.0 m, got {:.2}", t.eave);
        assert!(t.ridge > t.eave, "expected ridge > eave, got {:.2} <= {:.2}", t.ridge, t.eave);
    }

    #[test]
    fn square_four_hip_roof_classifies_as_pyramidal_and_long_hip_stays_hipped() {
        let p_w = Pl { c: [3.0, 1.0, 0.0], share: 0.25, slope: 45.0, az: 270.0, lo: 3.0, hi: 8.0 };
        let p_e = Pl { c: [13.0, -1.0, 0.0], share: 0.25, slope: 45.0, az: 90.0, lo: 3.0, hi: 8.0 };
        let p_s = Pl { c: [3.0, 0.0, 1.0], share: 0.25, slope: 45.0, az: 180.0, lo: 3.0, hi: 8.0 };
        let p_n = Pl { c: [13.0, 0.0, -1.0], share: 0.25, slope: 45.0, az: 0.0, lo: 3.0, hi: 8.0 };
        let mut pts = vec![];
        for i in 1..=19 {
            let x = i as f64 * 0.5;
            for j in 1..=19 {
                let y = j as f64 * 0.5;
                let z = (3.0 + x).min(13.0 - x).min(3.0 + y).min(13.0 - y);
                pts.push([x, y, z]);
            }
        }
        let sq_corners = vec![P { x: 0.0, y: 0.0 }, P { x: 10.0, y: 0.0 }, P { x: 10.0, y: 10.0 }, P { x: 0.0, y: 10.0 }];
        let t_pyr = tell(&[p_w.clone(), p_e.clone(), p_s.clone(), p_n], &pts, &sq_corners, 0.75, 0.15, 2.0, &def()).unwrap();
        assert_eq!(t_pyr.shape, "pyramidal");

        let p_n_long = Pl { c: [19.0, 0.0, -1.0], share: 0.25, slope: 45.0, az: 0.0, lo: 3.0, hi: 8.0 };
        let mut pts_long = vec![];
        for i in 1..=19 {
            let x = i as f64 * 0.5;
            for j in 1..=31 {
                let y = j as f64 * 0.5;
                let z = (3.0 + x).min(13.0 - x).min(3.0 + y).min(19.0 - y);
                pts_long.push([x, y, z]);
            }
        }
        let rect_corners = vec![P { x: 0.0, y: 0.0 }, P { x: 10.0, y: 0.0 }, P { x: 10.0, y: 16.0 }, P { x: 0.0, y: 16.0 }];
        let t_hip = tell(&[p_w, p_e, p_s, p_n_long], &pts_long, &rect_corners, 0.75, 0.15, 2.0, &def()).unwrap();
        assert_eq!(t_hip.shape, "hipped");
    }
}
