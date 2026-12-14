//! Painted cycle lanes where a source states them: a solid line one cycle lane's width in from the
//! carriageway's edge, on each side the tags name. A lane tagged without a side is on both sides of
//! a two-way street; on a one-way street its side is not stated, so it is logged and not drawn.

use map::claims::matches;
use map::gx::{self, P};
use map::schema::Marking;
use observe::world::World;
use anyhow::Result;
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    /// cycleway tag values that are a painted lane
    lane: String,
    /// the lane's width (m), measured from the place's tags where they state it
    width: f64,
    line_width: f64,
    colour: String,
    /// stretches this close to an edge's ends (junctions) are left bare
    end_skip: f64,
    /// spacing (m) of the line's points
    step: f64,
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("cycle_lane")?;
    let (mut drawn, mut sideless) = (0, 0);
    let mut out = vec![];
    for e in w.net.edges.iter().filter(|e| !e.shared) {
        let st = &w.map.streets[e.street];
        let lane = |v: Option<&str>| matches(v, &d.lane);
        let both = lane(st.cycleway.get(0).map(|s| s.as_str()));
        let mut sides = [lane(st.cycleway.get(1).map(|s| s.as_str())), lane(st.cycleway.get(2).map(|s| s.as_str()))];
        if both {
            if st.oneway {
                sideless += 1;
            } else {
                sides = [true, true];
            }
        }
        let total = gx::length(&e.pts);
        if total <= 2.0 * d.end_skip {
            continue;
        }
        let n = ((total - 2.0 * d.end_skip) / d.step).ceil().max(1.0) as usize;
        for (k, on) in sides.iter().enumerate() {
            if !on || e.hw[k] <= d.width {
                continue;
            }
            let off = if k == 0 { e.hw[k] - d.width } else { -(e.hw[k] - d.width) };
            let line: Vec<P> = (0..=n)
                .map(|i| {
                    let (p, t) = gx::along(&e.pts, d.end_skip + (total - 2.0 * d.end_skip) * i as f64 / n as f64);
                    gx::add(p, gx::mul(gx::perp(t), off))
                })
                .collect();
            out.push(Marking { kind: "bike_lane".into(), line: gx::line_of(&line), width: d.line_width, dash: [0.0, 0.0], color: d.colour.clone(), inferred: false, filled_by: String::new(), attrs: Default::default() });
            drawn += 1;
        }
    }
    w.map.markings.extend(out);
    w.ledger.observe("cycle lane lines from cycleway tags", drawn);
    w.ledger.observe("cycle lanes tagged without a side on one-way streets (not drawn)", sideless);
    Ok(())
}
