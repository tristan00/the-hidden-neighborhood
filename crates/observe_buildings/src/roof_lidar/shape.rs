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
pub fn tell(planes: &[Pl], pts: &[[f64; 3]], corners: &[P], inset: f64, tol: f64, d: &ShapeDef) -> Option<Told> {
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
    // height span of the upper sloped roof tier (faces vertically connected to the highest sloped
    // face, so a 1-storey flat extension or porch does not pull the main building's eave down)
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
    let eave_floor = (band_lo - inset_drop - tol).max(0.0);
    let ridge_ceil = top_hi + inset_drop + tol;
    // the lower envelope of the sloped faces (a skillion's single face)
    let env = |x: f64, y: f64| sloped.iter().map(|p| z_at(&p.c, x, y)).fold(f64::INFINITY, f64::min);
    let mut off: Vec<f64> = pts.iter().map(|p| (env(p[0], p[1]) - p[2]).abs()).collect();
    let fits = shape != "complex" && quantile(&mut off, d.fit_q) <= d.fit_m;
    let fallback = || {
        let e = (band_lo - inset_drop).max(qe).max(0.0);
        let r = top_hi.max(qr);
        if band_lo.is_finite() && r > e { (e, r, false) } else { (qe, qr, false) }
    };
    let (eave, ridge, enveloped) = if fits {
        // ignore protruding lower-wing corners where the extrapolated main slope drops below eave_floor
        let c_eave = corners.iter().map(|c| env(c.x, c.y)).filter(|z| *z >= eave_floor).fold(f64::INFINITY, f64::min);
        let eave = if c_eave.is_finite() { c_eave } else { (band_lo - inset_drop).max(0.0) };
        // the envelope peaks at a sample, a corner or where faces cross: the samples bound it
        let ridge = pts
            .iter()
            .map(|p| env(p[0], p[1]))
            .chain(corners.iter().map(|c| env(c.x, c.y)).filter(|z| *z <= ridge_ceil))
            .fold(f64::NEG_INFINITY, f64::max);
        if eave.is_finite() && ridge > eave && eave > 0.0 { (eave, ridge, true) } else { fallback() }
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
        // main gabled house x in [0, 8]: ridge at x=4, z=10; eaves at x=0 and x=8, z=6 (45 deg)
        // plus a 1-storey flat extension x in [8, 13] at z=2.8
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
        // extension samples at z = 2.8
        for i in 17..=24 {
            for j in 1..=4 {
                pts.push([i as f64 * 0.5, j as f64 * 0.5, 2.8]);
            }
        }
        let corners = vec![P { x: 0.0, y: 0.0 }, P { x: 13.0, y: 0.0 }, P { x: 13.0, y: 3.0 }, P { x: 8.0, y: 3.0 }, P { x: 8.0, y: 6.0 }, P { x: 0.0, y: 6.0 }];
        let t = tell(&[p_left, p_right, p_ext], &pts, &corners, 0.75, 0.15, &def()).unwrap();
        assert_eq!(t.shape, "gabled");
        assert!(t.eave >= 5.5 && t.eave <= 6.5, "expected main eave near 6 m, got {:.2}", t.eave);
        assert!(t.ridge >= 9.5 && t.ridge <= 10.5, "expected ridge near 10 m, got {:.2}", t.ridge);
    }
}
