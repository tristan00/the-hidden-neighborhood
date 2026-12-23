use super::sample::Lidar;
use map::gx::{self, P};
use serde::Deserialize;

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct AspectDef {
    pub slope_reach: f64,
    pub pitch: [f64; 2],
    pub decide_share: f64,
    pub sectors: usize,
    pub sector_share: f64,
    pub half_hip: f64,
    pub low_q: f64,
    pub band_q: [f64; 3],
    pub even_tol: f64,
    pub eave_floor: f64,
}

pub fn band(pts: &[[f64; 3]], d: &AspectDef) -> Option<(f64, f64)> {
    let mut z: Vec<f64> = pts.iter().map(|p| p[2]).collect();
    if z.is_empty() {
        return None;
    }
    let [ql, qm, qh] = d.band_q;
    let (lo, mid, hi) = (
        map::quantile(&mut z, ql).unwrap_or(f64::NAN),
        map::quantile(&mut z, qm).unwrap_or(f64::NAN),
        map::quantile(&mut z, qh).unwrap_or(f64::NAN),
    );
    let spread = hi - lo;
    if spread <= 0.0 || ((mid - lo) / spread - (qm - ql) / (qh - ql)).abs() > d.even_tol {
        return None;
    }
    let rise = spread / (qh - ql);
    let eave = lo - ql * rise;
    (eave >= d.eave_floor).then_some((eave, eave + rise))
}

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
    let pitch = map::quantile(&mut sl, 0.5).unwrap_or(f64::NAN).atan().to_degrees();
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
            let (main, ends) = if count[*a] + count[*c] >= count[*b] + count[*e] { ([*a, *c], [*b, *e]) } else { ([*b, *e], [*a, *c]) };
            let hs = |set: [usize; 2]| map::quantile(&mut pitched.iter().filter(|x| set.contains(&x.1)).map(|x| x.2).collect::<Vec<_>>(), d.low_q).unwrap_or(f64::NAN);
            let eave = hs(main);
            let top = pitched.iter().map(|x| x.2).fold(f64::NEG_INFINITY, f64::max);
            let end = hs(ends);
            (if top > eave && (end - eave) / (top - eave) >= d.half_hip { "half-hipped" } else { "hipped" }, ridge(main[0]))
        }
        _ => ("complex", ridge(*ways.first().unwrap_or(&0))),
    };
    Ok((shape.0.into(), shape.1, pitch))
}
