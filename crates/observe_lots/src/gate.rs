//! Gates: mapped gate nodes on a barrier line become gates there (a vehicle gate when its type
//! says so). Where an observed drive or walk of any lot crosses a barrier (its own lot's, or a
//! neighbour's), the barrier must open there: a gate as wide as the crossing (vehicle gate on a
//! drive), marked inferred; openings that overlap are one.

use map::gx::{self, P};
use map::schema::Gate;
use observe::world::World;
use anyhow::Result;
use geo::{Intersects, MultiPolygon};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    /// a gate node this close to a barrier line is on it
    snap: f64,
    width: f64,
    vehicle_width: f64,
    /// barrier kinds that get gates (not hedges: a gap)
    gated: String,
    sample: f64,
    /// gate node types that open for vehicles (OSM barrier=lift_gate|sliding_gate|swing_gate)
    vehicle_types: String,
}

/// arc-length intervals of a line inside an area
fn inside(l: &[P], m: &MultiPolygon, step: f64) -> Vec<(f64, f64)> {
    let total = gx::length(l);
    let n = (total / step).ceil().max(1.0) as usize;
    let mut out = vec![];
    let mut start: Option<f64> = None;
    for k in 0..=n {
        let s = total * k as f64 / n as f64;
        let inn = geo::Contains::contains(m, &geo::Point(gx::along(l, s).0));
        match (inn, start) {
            (true, None) => start = Some(s),
            (false, Some(a)) => {
                out.push((a, s));
                start = None;
            }
            _ => {}
        }
    }
    if let Some(a) = start {
        out.push((a, total));
    }
    out
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("gate")?;
    let nodes: Vec<(P, Option<f64>, bool)> = w.facts.get("gate").iter().filter_map(|c| Some((c.point()?, c.f("width"), map::claims::matches(c.s("type"), &d.vehicle_types)))).collect();
    let (mut mapped, mut crossed) = (0, 0);
    for b in w.map.barriers.iter_mut() {
        if !map::claims::matches(Some(&b.kind), &d.gated) {
            continue;
        }
        let l: Vec<P> = b.line.iter().map(|q| P { x: q[0], y: q[1] }).collect();
        for (p, width, vehicle) in &nodes {
            let (q, s, _) = gx::line_closest(*p, &l);
            if gx::dist(q, *p) <= d.snap {
                let wd = width.unwrap_or(if *vehicle { d.vehicle_width } else { d.width });
                b.gates.push(Gate { from: (s - wd / 2.0).max(0.0), to: s + wd / 2.0, vehicle: *vehicle, inferred: false, filled_by: String::new() });
                mapped += 1;
            }
        }
        let line = geo::LineString::new(l.clone());
        for lot in &w.lots {
            for (area, vehicle) in [(lot.drive.as_ref(), true), (lot.walk.as_ref(), false)] {
                let Some(a) = area.filter(|a| a.intersects(&line)) else { continue };
                for (s0, s1) in inside(&l, a, d.sample) {
                    if b.gates.iter().any(|g| g.from < s1 && g.to > s0) {
                        continue;
                    }
                    b.gates.push(Gate { from: s0, to: s1, vehicle, inferred: true, filled_by: String::new() });
                    crossed += 1;
                }
            }
        }
        b.gates.sort_by(|a, b| a.from.total_cmp(&b.from));
    }
    w.ledger.observe("gates from mapped gate nodes", mapped);
    w.ledger.infer("gates where an observed drive or walk crosses a barrier", crossed);
    Ok(())
}
