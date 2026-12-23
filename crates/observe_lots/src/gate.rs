use map::area::ObservedGate;
use map::gx::{self, P};
use observe::world::World;
use anyhow::Result;
use serde::Deserialize;

#[derive(Deserialize)]
struct Def {
    snap: f64,
    width: f64,
    vehicle_width: f64,
    gated: String,
    vehicle_types: String,
}

fn merge_gates(gates: &mut Vec<ObservedGate>) {
    gates.sort_by(|a, b| a.from.total_cmp(&b.from));
    let mut merged: Vec<ObservedGate> = Vec::with_capacity(gates.len());
    for g in gates.drain(..) {
        if let Some(last) = merged.last_mut() {
            if g.from <= last.to + 0.05 {
                last.to = last.to.max(g.to);
                last.vehicle |= g.vehicle;
                continue;
            }
        }
        merged.push(g);
    }
    *gates = merged;
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("gate")?;
    let nodes: Vec<(P, Option<f64>, bool, String)> = w.facts.get("gate").iter().filter_map(|c| Some((c.point()?, c.f("width"), map::claims::matches(c.s("type"), &d.vehicle_types), c.source.clone()))).collect();
    let mut mapped = 0;
    for b in w.area.barriers.iter_mut() {
        let is_gated = map::claims::matches(Some(&b.kind), &d.gated);
        let l: Vec<P> = b.line.iter().map(|q| P { x: q[0], y: q[1] }).collect();
        let total = gx::length(&l);
        if total <= 0.0 {
            continue;
        }
        if is_gated {
            for (p, width, vehicle, src) in &nodes {
                let (q, s, _) = gx::line_closest(*p, &l);
                if gx::dist(q, *p) <= d.snap {
                    let wd = width.unwrap_or(if *vehicle { d.vehicle_width } else { d.width });
                    b.gates.push(ObservedGate {
                        from: (s - wd / 2.0).max(0.0),
                        to: (s + wd / 2.0).min(total),
                        vehicle: *vehicle,
                        source: src.clone(),
                    });
                    mapped += 1;
                }
            }
        }
        if !b.gates.is_empty() {
            merge_gates(&mut b.gates);
        }
    }
    w.ledger.observe("gates mapped on barriers", mapped);
    Ok(())
}
