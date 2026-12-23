use map::claims::matches;
use map::gx::{self, P};
use map::area::ObservedMarking;
use observe::world::World;
use anyhow::Result;
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    lane: String,
    width: f64,
    line_width: f64,
    colour: String,
    end_skip: f64,
    step: f64,
    surface_kind: String,
    surface_type: String,
    band: f64,
    probe: f64,
    min_width: f64,
    share: f64,
}

fn measured(e: &observe::world::Edge, side: usize, areas: &[(geo::Rect, &geo::MultiPolygon)], d: &Def, total: f64, n: usize) -> bool {
    use geo::Contains;
    if areas.is_empty() {
        return false;
    }
    let pad = e.hw[side].unwrap_or(0.0).max(0.0) + d.band;
    let (mut x0, mut y0, mut x1, mut y1) = (f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
    for p in &e.pts {
        x0 = x0.min(p.x);
        y0 = y0.min(p.y);
        x1 = x1.max(p.x);
        y1 = y1.max(p.y);
    }
    let local: Vec<(geo::Rect, &geo::MultiPolygon)> = areas
        .iter()
        .copied()
        .filter(|(bb, _)| bb.max().x >= x0 - pad && bb.min().x <= x1 + pad && bb.max().y >= y0 - pad && bb.min().y <= y1 + pad)
        .collect();
    if local.is_empty() {
        return false;
    }
    let sg = if side == 0 { 1.0 } else { -1.0 };
    let steps = (d.band / d.probe).ceil() as usize;
    let need_across = (d.min_width / d.probe).ceil() as usize;
    let total_stations = n + 1;
    let need_stations = (d.share * total_stations as f64).floor() as usize + 1;
    let mut hits = 0usize;
    for i in 0..=n {
        if hits + (total_stations - i) < need_stations {
            return false;
        }
        let (p, t) = gx::along(&e.pts, d.end_skip + (total - 2.0 * d.end_skip) * i as f64 / n as f64);
        let perp = gx::perp(t);
        let mut across = 0usize;
        for j in 0..=steps {
            if across + (steps + 1 - j) < need_across {
                break;
            }
            let Some(hw_s) = e.hw[side] else { return false };
            let off = sg * (hw_s - j as f64 * d.probe);
            let q = gx::add(p, gx::mul(perp, off));
            if local.iter().any(|(bb, a)| q.x >= bb.min().x && q.x <= bb.max().x && q.y >= bb.min().y && q.y <= bb.max().y && a.contains(&geo::Point::new(q.x, q.y))) {
                across += 1;
                if across as f64 * d.probe >= d.min_width {
                    hits += 1;
                    if hits >= need_stations {
                        return true;
                    }
                    break;
                }
            }
        }
    }
    hits as f64 > d.share * total_stations as f64
}

pub fn run(w: &mut World) -> Result<()> {
    use geo::BoundingRect;
    use rayon::prelude::*;
    let d: Def = w.def("cycle_lane")?;
    let owned: Vec<geo::MultiPolygon> = w.facts.get(&d.surface_kind).iter().filter(|c| matches(c.s("type"), &d.surface_type)).filter_map(|c| c.area().cloned()).collect();
    let areas: Vec<(geo::Rect, &geo::MultiPolygon)> = owned.iter().filter_map(|a| a.bounding_rect().map(|bb| (bb, a))).collect();
    let edges: Vec<&observe::world::Edge> = w.net.edges.iter().filter(|e| !e.shared).collect();
    let per_edge: Vec<(Vec<ObservedMarking>, usize, usize, usize)> = edges
        .par_iter()
        .map(|e| {
            let (mut out, mut drawn, mut sideless, mut from_areas) = (vec![], 0, 0, 0);
            let st = &w.area.streets[e.street];
            let lane = |v: Option<&str>| matches(v, &d.lane);
            let both = lane(st.cycleway.first().map(|s| s.as_str()));
            let mut sides = [lane(st.cycleway.get(1).map(|s| s.as_str())), lane(st.cycleway.get(2).map(|s| s.as_str()))];
            if both {
                if st.oneway == Some(true) {
                    sideless += 1;
                } else {
                    sides = [true, true];
                }
            }
            let total = gx::length(&e.pts);
            if total <= 2.0 * d.end_skip {
                return (out, drawn, sideless, from_areas);
            }
            let n = ((total - 2.0 * d.end_skip) / d.step).ceil().max(1.0) as usize;
            for (k, side_on) in sides.iter_mut().enumerate() {
                if !*side_on && e.hw[k].is_some() && measured(e, k, &areas, &d, total, n) {
                    *side_on = true;
                    from_areas += 1;
                }
            }
            for (k, on) in sides.iter().enumerate() {
                let Some(hw_k) = e.hw[k] else { continue };
                if !on || hw_k <= d.width {
                    continue;
                }
                let off = if k == 0 { hw_k - d.width } else { -(hw_k - d.width) };
                let line: Vec<P> = (0..=n)
                    .map(|i| {
                        let (p, t) = gx::along(&e.pts, d.end_skip + (total - 2.0 * d.end_skip) * i as f64 / n as f64);
                        gx::add(p, gx::mul(gx::perp(t), off))
                    })
                    .collect();
                out.push(ObservedMarking { kind: "bike_lane".into(), line: gx::line_of(&line), width: Some(d.line_width), dash: None, color: Some(d.colour.clone()), source: st.source.clone(), attrs: Default::default() });
                drawn += 1;
            }
            (out, drawn, sideless, from_areas)
        })
        .collect();
    let (mut drawn, mut sideless, mut from_areas) = (0, 0, 0);
    for (out, dr, sl, fa) in per_edge {
        w.area.markings.extend(out);
        drawn += dr;
        sideless += sl;
        from_areas += fa;
    }
    w.ledger.observe("cycle lane lines from cycleway tags", drawn);
    w.ledger.observe("cycle lanes tagged without a side on one-way streets (not drawn)", sideless);
    w.ledger.observe("cycle lane sides measured from street-surface cycleway areas", from_areas);
    Ok(())
}
