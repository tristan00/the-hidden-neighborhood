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
    let (mut mapped, mut crossed, mut front_access) = (0, 0, 0);
    // door clearance and door-to-street access segments, so continuous cadastral fences/hedges
    // (which do not map garden gates) neither block doorways nor wall off buildings from the street
    let mut outer = gx::SegIndex::new();
    outer.add_mp(&w.net.outer, 0);
    let mut bld_walls = gx::SegIndex::new();
    for (i, b) in w.bld.iter().enumerate() {
        bld_walls.add_mp(&b.poly, i);
    }
    let mut front_paths: Vec<(P, P)> = vec![];
    for b in &w.bld {
        for door in b.b.doors.iter().filter(|dr| dr.kind != "garage") {
            let dp = P { x: door.p[0], y: door.p[1] };
            let dir = gx::norm(P { x: door.dir[0], y: door.dir[1] });
            front_paths.push((dp, gx::add(dp, gx::mul(dir, 2.0))));
            if let Some((q, dist, _)) = outer.near(dp, 60.0) {
                let step = gx::add(dp, gx::mul(dir, 0.25));
                let ray_d = gx::dist(step, q);
                let ray_u = gx::norm(gx::sub(q, step));
                if dist <= 0.5 || bld_walls.ray(step, ray_u, ray_d).is_none() {
                    front_paths.push((dp, q));
                }
            }
        }
    }
    for b in w.map.barriers.iter_mut() {
        if !map::claims::matches(Some(&b.kind), &d.gated) {
            continue;
        }
        let l: Vec<P> = b.line.iter().map(|q| P { x: q[0], y: q[1] }).collect();
        let total = gx::length(&l);
        for (p, width, vehicle) in &nodes {
            let (q, s, _) = gx::line_closest(*p, &l);
            if gx::dist(q, *p) <= d.snap {
                let wd = width.unwrap_or(if *vehicle { d.vehicle_width } else { d.width });
                b.gates.push(Gate { from: (s - wd / 2.0).max(0.0), to: (s + wd / 2.0).min(total), vehicle: *vehicle, inferred: false, filled_by: String::new() });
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
        for &(dp, fp) in &front_paths {
            let mut acc = 0.0;
            for seg in l.windows(2) {
                let slen = gx::dist(seg[0], seg[1]);
                if let Some((u, _)) = gx::seg_cross(seg[0], seg[1], dp, fp) {
                    let s = acc + u * slen;
                    let (s0, s1) = ((s - d.width / 2.0).max(0.0), (s + d.width / 2.0).min(total));
                    if !b.gates.iter().any(|g| g.from < s1 && g.to > s0) {
                        b.gates.push(Gate { from: s0, to: s1, vehicle: false, inferred: true, filled_by: String::new() });
                        front_access += 1;
                    }
                }
                acc += slen;
            }
        }
        b.gates.sort_by(|a, b| a.from.total_cmp(&b.from));
    }
    w.ledger.observe("gates from mapped gate nodes", mapped);
    w.ledger.infer("gates where an observed drive or walk crosses a barrier", crossed);
    w.ledger.infer("gates where a building's door-to-street path crosses a barrier", front_access);
    Ok(())
}
