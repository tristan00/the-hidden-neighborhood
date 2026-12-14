//! A roof's shape told from its fitted planes. The planes holding a real share of the samples are
//! its faces: level ones (under `level_deg`) and sloped ones, the sloped grouped by the bearing they
//! fall towards. Mostly level: flat. One bearing: skillion. Two opposite bearings: gabled, or gambrel
//! when each side breaks from a steep lower slope to a shallower upper one. Four bearings in two
//! opposite pairs: hipped, half-hipped when the end slopes start high (a gable clipped at its top;
//! also two bearings with small end faces that start high and reach the ridge), mansard when every
//! side breaks. Anything else, or a real share of level roof among slopes, is
//! complex. The eave and ridge are where the sloped faces' lower envelope meets the walls and where
//! it peaks inside the outline, kept only when that envelope fits the samples; else quantiles of the
//! samples' heights.

use super::planes::{ang, Pl};
use super::sample::quantile;
use crate::fit::z_at;
use map::gx::P;
use serde::Deserialize;

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct ShapeDef {
    /// a face slopes less than this (degrees): level
    pub level_deg: f64,
    /// a plane is a face with at least this share of the samples
    pub major_share: f64,
    /// sloped faces falling within this (degrees) of each other face one way
    pub az_tol: f64,
    /// level faces holding this share of the faces: flat; among slopes this share: complex
    pub flat_share: f64,
    pub complex_level: f64,
    /// a side breaks (gambrel, mansard) when its faces differ by this (degrees) across `break_deg`
    pub break_deg: f64,
    pub break_diff: f64,
    /// a hip starting this share of the rise above the eave clips a gable (half-hipped)
    pub half_hip: f64,
    /// the envelope is kept when this quantile of the samples' distances to it is within `fit_m`
    pub fit_q: f64,
    pub fit_m: f64,
    /// otherwise eave and ridge are these quantiles of the samples' heights
    pub eave_q: f64,
    pub ridge_q: f64,
}

#[derive(Debug, Clone)]
pub struct Told {
    pub shape: String,
    /// the compass bearing (degrees) of the ridge; for a skillion the bearing it falls towards
    pub dir: f64,
    /// the sloped faces' median pitch (degrees)
    pub pitch: Option<f64>,
    /// heights over the ground
    pub eave: f64,
    pub ridge: f64,
    /// the eave and ridge come from the envelope (else from quantiles)
    pub enveloped: bool,
    /// bearings of sloped faces (for a complex roof's summary)
    pub sides: usize,
}

/// sloped faces grouped by bearing: (bearing of the group's largest face, its faces)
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

/// a side whose faces break from steep to shallow
fn breaks(faces: &[&Pl], d: &ShapeDef) -> bool {
    let lo = faces.iter().map(|p| p.slope).fold(f64::INFINITY, f64::min);
    let hi = faces.iter().map(|p| p.slope).fold(f64::NEG_INFINITY, f64::max);
    faces.len() >= 2 && lo < d.break_deg && hi > d.break_deg && hi - lo >= d.break_diff
}

/// the roof told from its planes, the samples (x, y, height) and the outline's corners; None when
/// no plane holds a face's share
pub fn tell(planes: &[Pl], pts: &[[f64; 3]], corners: &[P], d: &ShapeDef) -> Option<Told> {
    let major: Vec<&Pl> = planes.iter().filter(|p| p.share >= d.major_share).collect();
    if major.is_empty() {
        return None;
    }
    let total: f64 = major.iter().map(|p| p.share).sum();
    let level: Vec<&Pl> = major.iter().copied().filter(|p| p.slope < d.level_deg).collect();
    let sloped: Vec<&Pl> = major.iter().copied().filter(|p| p.slope >= d.level_deg).collect();
    let level_share = level.iter().map(|p| p.share).sum::<f64>() / total;
    let mut zs: Vec<f64> = pts.iter().map(|p| p[2]).collect();
    let (qe, qr) = (quantile(&mut zs, d.eave_q), quantile(&mut zs, d.ridge_q));
    if level_share >= d.flat_share || sloped.is_empty() {
        // the largest level face is the roof's surface
        let top = level.iter().max_by(|a, b| a.share.total_cmp(&b.share)).map_or(qr, |p| (p.lo + p.hi) / 2.0);
        return Some(Told { shape: "flat".into(), dir: 0.0, pitch: None, eave: top, ridge: top, enveloped: true, sides: 0 });
    }
    let groups = sides(&sloped, d.az_tol);
    let opposite = |a: f64, b: f64| ang(a, b) >= ang(0.0, std::f64::consts::PI.to_degrees()) - d.az_tol;
    let quarter = std::f64::consts::FRAC_PI_2.to_degrees();
    let mut slopes: Vec<f64> = sloped.iter().map(|p| p.slope).collect();
    let pitch = Some(quantile(&mut slopes, 0.5));
    // the main pair: the largest side and the side facing it
    let share = |g: &(f64, Vec<&Pl>)| g.1.iter().map(|p| p.share).sum::<f64>();
    let main = groups[0].0;
    let ridge_dir = (main + quarter).rem_euclid(std::f64::consts::TAU.to_degrees());
    let (shape, dir) = if level_share >= d.complex_level {
        ("complex", ridge_dir)
    } else {
        match groups.len() {
            1 => ("skillion", main),
            2 if opposite(groups[0].0, groups[1].0) => {
                // a gable's top clipped by small end faces starting high and rising near the ridge: half-hipped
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
                            // the end faces' lowest samples over the main faces' (the eave)
                            let eave = a.1.iter().chain(&b.1).map(|p| p.lo).fold(f64::INFINITY, f64::min);
                            let top = a.1.iter().chain(&b.1).map(|p| p.hi).fold(f64::NEG_INFINITY, f64::max);
                            let ends = by.iter().filter(|g| !std::ptr::eq(*g, a) && !std::ptr::eq(*g, b)).flat_map(|g| g.1.iter()).map(|p| p.lo).fold(f64::INFINITY, f64::min);
                            (if top > eave && (ends - eave) / (top - eave) >= d.half_hip { "half-hipped" } else { "hipped" }, ridge_dir)
                        }
                    }
                    _ => ("complex", ridge_dir),
                }
            }
            3 => ("hipped", ridge_dir),
            _ => ("complex", ridge_dir),
        }
    };
    // the lower envelope of the sloped faces (a skillion's single face)
    let env = |x: f64, y: f64| sloped.iter().map(|p| z_at(&p.c, x, y)).fold(f64::INFINITY, f64::min);
    let mut off: Vec<f64> = pts.iter().map(|p| (env(p[0], p[1]) - p[2]).abs()).collect();
    let fits = shape != "complex" && quantile(&mut off, d.fit_q) <= d.fit_m;
    let (eave, ridge, enveloped) = if fits {
        let eave = corners.iter().map(|c| env(c.x, c.y)).fold(f64::INFINITY, f64::min);
        // the envelope peaks at a sample, a corner or where faces cross: the samples bound it
        let ridge = pts.iter().map(|p| env(p[0], p[1])).chain(corners.iter().map(|c| env(c.x, c.y))).fold(f64::NEG_INFINITY, f64::max);
        if eave.is_finite() && ridge > eave && eave > 0.0 { (eave, ridge, true) } else { (qe, qr, false) }
    } else {
        (qe, qr, false)
    };
    Some(Told { shape: shape.into(), dir, pitch, eave, ridge, enveloped, sides: groups.len() })
}

#[cfg(test)]
mod tests {
    use super::super::planes::{fit, PlaneDef};
    use super::*;

    fn defs() -> (PlaneDef, ShapeDef) {
        map::defs::init(&map::defs::test_root());
        let v = map::defs::raw("concepts/roof_lidar").unwrap();
        (map::defs::typed(v["planes"].clone(), "planes").unwrap(), map::defs::typed(v["shape"].clone(), "shape").unwrap())
    }

    /// samples every half metre over a w x l rectangle (x along l), heights from `z`, eave at 5 m
    fn cloud(l: f64, w: f64, z: impl Fn(f64, f64) -> f64) -> (Vec<[f64; 3]>, Vec<P>) {
        let mut pts = vec![];
        let (nx, ny) = ((l / 0.5) as usize, (w / 0.5) as usize);
        for i in 0..nx {
            for j in 0..ny {
                let (x, y) = (i as f64 * 0.5 + 0.25, j as f64 * 0.5 + 0.25);
                pts.push([x, y, z(x, y)]);
            }
        }
        (pts, vec![P { x: 0.0, y: 0.0 }, P { x: l, y: 0.0 }, P { x: l, y: w }, P { x: 0.0, y: w }])
    }

    fn told(pts: &[[f64; 3]], corners: &[P]) -> Told {
        let (pd, sd) = defs();
        let f = fit(pts, &pd);
        tell(&f.planes, pts, corners, &sd).unwrap()
    }

    #[test]
    fn synthetic_roofs_are_told_with_their_eave_and_ridge() {
        let k = 35f64.to_radians().tan();
        // flat at 7 m
        let (p, c) = cloud(16.0, 10.0, |_, _| 7.0);
        let t = told(&p, &c);
        assert_eq!((t.shape.as_str(), t.eave, t.ridge), ("flat", 7.0, 7.0));
        // gable along x, 10 m wide: ridge 5 + 5k
        let (p, c) = cloud(16.0, 10.0, |_, y| 5.0 + k * (5.0 - (y - 5.0).abs()));
        let t = told(&p, &c);
        assert_eq!(t.shape, "gabled");
        assert!((t.eave - 5.0).abs() < 0.3 && (t.ridge - (5.0 + 5.0 * k)).abs() < 0.3, "{t:?}");
        assert!(ang(t.dir, 90.0) < 5.0 || ang(t.dir, 270.0) < 5.0, "ridge along x: {t:?}");
        // hip: the ends slope too
        let (p, c) = cloud(16.0, 10.0, |x, y| 5.0 + k * (5.0 - (y - 5.0).abs()).min(x).min(16.0 - x));
        let t = told(&p, &c);
        assert_eq!(t.shape, "hipped", "{t:?}");
        assert!((t.eave - 5.0).abs() < 0.3 && (t.ridge - (5.0 + 5.0 * k)).abs() < 0.3, "{t:?}");
        // skillion falling to the south (y down): high at y = 10
        let (p, c) = cloud(16.0, 10.0, |_, y| 4.0 + 0.2 * y);
        let t = told(&p, &c);
        assert_eq!(t.shape, "skillion");
        assert!(ang(t.dir, 180.0) < 5.0, "{t:?}");
        assert!((t.eave - 4.0).abs() < 0.3 && (t.ridge - 6.0).abs() < 0.3, "{t:?}");
        // half-hip: the ends start sloping halfway up
        let (p, c) = cloud(16.0, 10.0, |x, y| 5.0 + k * (5.0 - (y - 5.0).abs()).min(x + 2.5).min(16.0 - x + 2.5));
        assert_eq!(told(&p, &c).shape, "half-hipped");
    }
}
