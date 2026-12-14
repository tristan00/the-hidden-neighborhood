//! The roof shape from slopes alone, where planes explain too little of a roof to be trusted (small
//! or noisy roofs): each sample gets a slope and the bearing it falls towards from the surface
//! around it, binned into `sectors` bearings. A roof mostly of level samples is flat. A roof mostly
//! of pitched samples is a skillion when they fall one way (one sector, or two neighbouring), gabled
//! when two opposite ways, hipped when four ways in two opposite pairs (half-hipped when the end
//! slopes start high up), and complex otherwise (cross gables, L and T roofs). The pitch is the
//! median slope of the pitched samples.

use super::sample::{quantile, Lidar};
use map::gx::{self, P};
use serde::Deserialize;

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct AspectDef {
    /// the slope is read over this distance (m) each side of a sample
    pub slope_reach: f64,
    /// pitched samples slope within this range (degrees); below it a sample is level, above it a
    /// wall, an edge or a crown
    pub pitch: [f64; 2],
    /// a roof is flat, or pitched, when that share of its samples (level and pitched together) is so
    pub decide_share: f64,
    /// bearings are binned into this many sectors
    pub sectors: usize,
    /// a sector holding at least this share of the pitched samples is a way the roof falls
    pub sector_share: f64,
    /// end slopes whose lowest samples stand this share of the rise up clip a gable (half-hipped)
    pub half_hip: f64,
    /// the low quantile of a sector's heights read as where it starts
    pub low_q: f64,
    /// the height band of an evenly pitched roof (BLD140): its quantiles `band_q` [low, mid, high];
    /// the mid must sit within `even_tol` of the band's middle (as a share of the band) for the
    /// heights to be spread evenly from eave to ridge; the eave is at least `eave_floor` (m)
    pub band_q: [f64; 3],
    pub even_tol: f64,
    pub eave_floor: f64,
}

/// eave and ridge (m over the ground) from the height band of an evenly pitched roof: the heights of
/// a plane roof spread evenly from eave to ridge, so the low and high quantiles stand that share of
/// the rise in from each; None where the band is uneven (the mid quantile off its middle), empty,
/// or the eave would fall under the floor
pub fn band(pts: &[[f64; 3]], d: &AspectDef) -> Option<(f64, f64)> {
    let mut z: Vec<f64> = pts.iter().map(|p| p[2]).collect();
    if z.is_empty() {
        return None;
    }
    let [ql, qm, qh] = d.band_q;
    let (lo, mid, hi) = (super::sample::quantile(&mut z, ql), super::sample::quantile(&mut z, qm), super::sample::quantile(&mut z, qh));
    let spread = hi - lo;
    if spread <= 0.0 || ((mid - lo) / spread - (qm - ql) / (qh - ql)).abs() > d.even_tol {
        return None;
    }
    let rise = spread / (qh - ql);
    let eave = lo - ql * rise;
    (eave >= d.eave_floor).then_some((eave, eave + rise))
}

/// what the slopes tell: shape, the bearing of the ridge (a skillion: the bearing it falls
/// towards), the median pitch (degrees); Err says why nothing is told
pub fn tell(l: &Lidar, pts: &[[f64; 3]], d: &AspectDef) -> std::result::Result<(String, f64, f64), &'static str> {
    let (lo, hi) = (d.pitch[0].to_radians().tan(), d.pitch[1].to_radians().tan());
    let k = d.slope_reach;
    let full = std::f64::consts::TAU;
    let (mut level, mut pitched) = (0usize, vec![]);
    for p in pts {
        let at = |dx: f64, dy: f64| l.surface(P { x: p[0] + dx, y: p[1] + dy });
        let (Some(e), Some(w), Some(n), Some(s)) = (at(k, 0.0), at(-k, 0.0), at(0.0, k), at(0.0, -k)) else { continue };
        let g = P { x: (e - w) / (2.0 * k), y: (n - s) / (2.0 * k) };
        let slope = gx::len(g);
        if slope < lo {
            level += 1;
        } else if slope <= hi {
            let az = (-g.x).atan2(-g.y).rem_euclid(full);
            let sector = ((az / full * d.sectors as f64).round() as usize) % d.sectors;
            pitched.push((slope, sector, p[2]));
        }
    }
    let told = level + pitched.len();
    if told == 0 {
        return Err("no slope read");
    }
    if level as f64 >= d.decide_share * told as f64 {
        return Ok(("flat".into(), 0.0, 0.0));
    }
    if (pitched.len() as f64) < d.decide_share * told as f64 {
        return Err("level and pitched samples mixed");
    }
    let mut sl: Vec<f64> = pitched.iter().map(|x| x.0).collect();
    let pitch = quantile(&mut sl, 0.5).atan().to_degrees();
    let mut count = vec![0usize; d.sectors];
    for x in &pitched {
        count[x.1] += 1;
    }
    let ways: Vec<usize> = (0..d.sectors).filter(|&s| count[s] as f64 >= d.sector_share * pitched.len() as f64).collect();
    let deg = |s: usize| (s as f64 / d.sectors as f64 * full).to_degrees();
    let half = d.sectors / 2;
    let quarter = d.sectors / 4;
    let opp = |a: usize, b: usize| (a + half) % d.sectors == b;
    let ridge = |s: usize| deg((s + quarter) % d.sectors);
    let neighbours = |a: usize, b: usize| (a + 1) % d.sectors == b || (b + 1) % d.sectors == a;
    let shape = match ways.as_slice() {
        [a] => ("skillion", deg(*a)),
        [a, b] if neighbours(*a, *b) => ("skillion", deg(if count[*a] >= count[*b] { *a } else { *b })),
        [a, b] if opp(*a, *b) => ("gabled", ridge(*a)),
        [a, b, c, e] if opp(*a, *c) && opp(*b, *e) => {
            // the main pair holds more samples; the ends start low (hipped) or high (half-hipped)
            let (main, ends) = if count[*a] + count[*c] >= count[*b] + count[*e] { ([*a, *c], [*b, *e]) } else { ([*b, *e], [*a, *c]) };
            let hs = |set: [usize; 2]| quantile(&mut pitched.iter().filter(|x| set.contains(&x.1)).map(|x| x.2).collect::<Vec<_>>(), d.low_q);
            let eave = hs(main);
            let top = pitched.iter().map(|x| x.2).fold(f64::NEG_INFINITY, f64::max);
            let end = hs(ends);
            (if top > eave && (end - eave) / (top - eave) >= d.half_hip { "half-hipped" } else { "hipped" }, ridge(main[0]))
        }
        _ => ("complex", ridge(*ways.first().unwrap_or(&0))),
    };
    Ok((shape.0.into(), shape.1, pitch))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn def() -> AspectDef {
        AspectDef { slope_reach: 0.5, pitch: [10.0, 60.0], decide_share: 0.6, sectors: 8, sector_share: 0.12, half_hip: 0.3, low_q: 0.05, band_q: [0.1, 0.5, 0.9], even_tol: 0.1, eave_floor: 2.0 }
    }

    #[test]
    fn an_even_band_gives_eave_and_ridge() {
        // a gable from 5 m eaves to a 8 m ridge: heights spread evenly
        let pts: Vec<[f64; 3]> = (0..=300).map(|i| [0.0, 0.0, 5.0 + 3.0 * i as f64 / 300.0]).collect();
        let (e, r) = band(&pts, &def()).unwrap();
        assert!((e - 5.0).abs() < 0.05 && (r - 8.0).abs() < 0.05, "{e} {r}");
        // most samples at one height (a flat roof with a few high objects) is not even
        let mut lumpy: Vec<[f64; 3]> = (0..270).map(|_| [0.0, 0.0, 6.0]).collect();
        lumpy.extend((0..30).map(|i| [0.0, 0.0, 6.0 + i as f64 * 0.1]));
        assert!(band(&lumpy, &def()).is_none());
        // a band under the eave floor is refused
        let low: Vec<[f64; 3]> = (0..=100).map(|i| [0.0, 0.0, 0.5 + i as f64 / 100.0]).collect();
        assert!(band(&low, &def()).is_none());
    }
}
