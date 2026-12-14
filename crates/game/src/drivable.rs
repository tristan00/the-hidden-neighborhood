//! A drive's measure (GAM112): along a vehicle route, the length off drivable ground split into lawn
//! and building, sampled every `step_m`, and the barriers it crosses away from a vehicle gate at
//! least `gate_m` wide. Values in `defs/game/traffic.toml` [measure].

use crate::grid::Grid;
use map::gx::{self, P};
use map::schema::{Map, Pt};
use serde::Deserialize;

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct MeasureDef {
    pub step_m: f64,
    pub gate_m: f64,
}

/// what a route crosses that a car should not
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Measure {
    pub lawn_m: f64,
    pub building_m: f64,
    pub fences: usize,
}

fn pt(q: Pt) -> P {
    P { x: q[0], y: q[1] }
}

/// measure a route over the grid and the map's barriers
pub fn measure(map: &Map, g: &Grid, d: &MeasureDef, route: &[Pt]) -> Measure {
    let mut m = Measure::default();
    if route.len() < 2 {
        return m;
    }
    let line: Vec<P> = route.iter().map(|q| pt(*q)).collect();
    let n = (gx::length(&line) / d.step_m).floor() as usize;
    for i in 0..=n {
        let (q, _) = gx::along(&line, i as f64 * d.step_m);
        let Some(k) = g.f.at([q.x, q.y]) else { continue };
        if g.drive[k] || g.road[k] {
            continue;
        }
        if g.bld[k] != 0 {
            m.building_m += d.step_m;
        } else {
            m.lawn_m += d.step_m;
        }
    }
    for b in &map.barriers {
        let bl: Vec<P> = b.line.iter().map(|q| pt(*q)).collect();
        // distances along the barrier where the route crosses it
        let mut along = 0.0;
        for w in bl.windows(2) {
            for r in line.windows(2) {
                if let Some((_, t)) = gx::seg_cross(r[0], r[1], w[0], w[1]) {
                    let at = along + t * gx::dist(w[0], w[1]);
                    let open = b.gates.iter().any(|gt| gt.vehicle && gt.to - gt.from >= d.gate_m && (gt.from..=gt.to).contains(&at));
                    if !open {
                        m.fences += 1;
                    }
                }
            }
            along += gx::dist(w[0], w[1]);
        }
    }
    m
}
