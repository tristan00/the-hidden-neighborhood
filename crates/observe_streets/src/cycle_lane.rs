//! Painted cycle lanes where a source states them: a solid line one cycle lane's width in from the
//! carriageway's edge, on each side the tags name. A lane tagged without a side is on both sides of
//! a two-way street; on a one-way street its side is not stated, so it is logged and not drawn.
//! Where no tag states a lane, a side is measured from a street-surface layer's areas (STR038):
//! a cycleway area (claims `surface_kind` of type `surface_type`) at least `min_width` m across
//! the band beside the carriageway's edge on more than `share` of the side's stations makes a lane
//! there, observed.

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
    /// measured lanes: the surface claims read, how far in from the carriageway's edge a station
    /// probes (m) in steps of `probe` (m), the narrowest cycleway counted (m), the share
    surface_kind: String,
    surface_type: String,
    band: f64,
    probe: f64,
    min_width: f64,
    share: f64,
}

/// whether a cycleway area runs along this side: on more than `share` of the stations, at least
/// `min_width` of the band beside the edge lies in one
fn measured(e: &observe::world::Edge, side: usize, areas: &[geo::MultiPolygon], d: &Def, total: f64, n: usize) -> bool {
    use geo::Contains;
    if areas.is_empty() {
        return false;
    }
    let sg = if side == 0 { 1.0 } else { -1.0 };
    let steps = (d.band / d.probe).ceil() as usize;
    let hits = (0..=n)
        .filter(|i| {
            let (p, t) = gx::along(&e.pts, d.end_skip + (total - 2.0 * d.end_skip) * *i as f64 / n as f64);
            let across = (0..=steps).filter(|j| {
                // inside the carriageway, in from its edge (a separate track beside it is no lane)
                let off = sg * (e.hw[side] - *j as f64 * d.probe);
                let q = gx::add(p, gx::mul(gx::perp(t), off));
                areas.iter().any(|a| a.contains(&geo::Point::new(q.x, q.y)))
            });
            across.count() as f64 * d.probe >= d.min_width
        })
        .count();
    hits as f64 > d.share * (n + 1) as f64
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("cycle_lane")?;
    let (mut drawn, mut sideless, mut from_areas) = (0, 0, 0);
    let mut out = vec![];
    let areas: Vec<geo::MultiPolygon> = w.facts.get(&d.surface_kind).iter().filter(|c| matches(c.s("type"), &d.surface_type)).filter_map(|c| c.area().cloned()).collect();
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
        for k in 0..sides.len() {
            if !sides[k] && measured(e, k, &areas, &d, total, n) {
                sides[k] = true;
                from_areas += 1;
            }
        }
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
    w.ledger.observe("cycle lane sides measured from street-surface cycleway areas", from_areas);
    Ok(())
}
