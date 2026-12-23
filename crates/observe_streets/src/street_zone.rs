use map::gx::{self, P};
use observe::world::{Edge, World};
use anyhow::Result;
use geo::{Contains, MultiPolygon};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
struct WallFit {
    sample: f64,
}

#[derive(Deserialize)]
struct Def {
    wall: WallFit,
    curb_ratio: f64,
    joint_reach: f64,
    diameter_valid: [f64; 2],
    sliver: f64,
    node_snap: f64,
    bounds: Bounds,
}

#[derive(Deserialize)]
struct Bounds {
    wall_reach: f64,
}

fn key(p: P, snap: f64) -> (i64, i64) {
    ((p.x / snap).round() as i64, (p.y / snap).round() as i64)
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("street_zone")?;
    let edges = std::mem::take(&mut w.net.edges);
    let bld_idx = {
        let mut idx = gx::SegIndex::new();
        for (bi, b) in w.bld.iter().enumerate() {
            idx.add_mp(&b.poly, bi);
        }
        idx
    };
    let mut described = 0;
    {
        use rayon::prelude::*;
        let res: Vec<Vec<(String, String)>> = edges
            .par_iter()
            .map(|e| {
                let mut attrs_out: Vec<(String, String)> = Vec::with_capacity(4);
                let total = gx::length(&e.pts);
                let n = (total / d.wall.sample).ceil().max(1.0) as usize;
                for s in 0..2 {
                    let side_name = if s == 0 { "left" } else { "right" };
                    let sg = if s == 0 { 1.0 } else { -1.0 };
                    let outer_s = e.outer(s);
                    let mut fronts: Vec<f64> = vec![];
                    for k in 0..=n {
                        let (p, dir) = gx::along(&e.pts, total * k as f64 / n as f64);
                        let ray = gx::mul(gx::perp(dir), sg);
                        if let Some((t, _)) = bld_idx.ray(gx::add(p, gx::mul(ray, outer_s)), ray, d.bounds.wall_reach) {
                            fronts.push(t);
                        }
                    }
                    if !fronts.is_empty() {
                        fronts.sort_by(|a, b| a.total_cmp(b));
                        attrs_out.push((format!("setback_{side_name}"), format!("{:.1}", fronts[fronts.len() / 2])));
                    }
                    attrs_out.push((format!("wall_share_{side_name}"), format!("{:.2}", fronts.len() as f64 / (n + 1) as f64)));
                }
                attrs_out
            })
            .collect();
        for (e, attrs_out) in edges.iter().zip(res) {
            let st = &mut w.area.streets[e.street];
            if attrs_out.iter().any(|(k, _)| k.starts_with("setback_")) {
                described += 1;
            }
            for (k, v) in attrs_out {
                st.attrs.insert(k, v);
            }
        }
    }
    w.ledger.observe("street sides with a building setback measured beyond the street edge", described);
    let tc: Vec<(P, f64)> = w
        .facts
        .get("turning_circle")
        .iter()
        .filter_map(|c| {
            let r = c.f("diameter").filter(|x| *x >= d.diameter_valid[0] && *x <= d.diameter_valid[1]).map(|x| x / 2.0)?;
            Some((c.point()?, r))
        })
        .collect();
    w.ledger.observe("turning circles stating their diameter", tc.len());
    let mut at: BTreeMap<(i64, i64), Vec<usize>> = BTreeMap::new();
    for (ei, e) in edges.iter().enumerate() {
        if e.hw[0].is_some() && e.hw[1].is_some() {
            at.entry(key(e.pts[0], d.node_snap)).or_default().push(ei);
            at.entry(key(*e.pts.last().unwrap(), d.node_snap)).or_default().push(ei);
        }
    }
    let at_list: Vec<((i64, i64), Vec<usize>)> = at.into_iter().collect();
    let zone_with_parts = |off: &(dyn Fn(&Edge, usize) -> f64 + Sync), keep_parts: bool| -> (MultiPolygon, Vec<MultiPolygon>) {
        use rayon::prelude::*;
        let parts: Vec<MultiPolygon> = edges
            .par_iter()
            .map(|e| {
                if e.hw[0].is_some() && e.hw[1].is_some() {
                    gx::strip(&e.pts, off(e, 0), off(e, 1))
                } else {
                    gx::empty()
                }
            })
            .collect();
        let joints: Vec<MultiPolygon> = at_list
            .par_iter()
            .filter_map(|(k, es)| {
                let p = P { x: k.0 as f64 * d.node_snap, y: k.1 as f64 * d.node_snap };
                let tc_r = tc.iter().find(|q| gx::dist(q.0, p) <= d.node_snap).map(|q| q.1);
                let is_tc = tc_r.is_some();
                if es.len() < 2 && !is_tc {
                    return None;
                }
                let min_hw = es.iter().filter_map(|&i| edges[i].hw[0].zip(edges[i].hw[1]).map(|(a, b)| a.min(b))).fold(f64::INFINITY, f64::min);
                let max_off = es.iter().map(|&i| off(&edges[i], 0).max(off(&edges[i], 1))).fold(0.0, f64::max);
                let min_off = es.iter().map(|&i| off(&edges[i], 0).min(off(&edges[i], 1))).fold(f64::INFINITY, f64::min);
                if !min_hw.is_finite() {
                    return None;
                }
                if is_tc && es.len() == 1 {
                    return Some(geo::Buffer::buffer(&geo::Point(p), tc_r? + (min_off - min_hw)));
                }
                let r = d.curb_ratio * min_hw + (min_off - min_hw);
                let disc = geo::Buffer::buffer(&geo::Point(p), d.joint_reach * (max_off + r));
                let local = gx::union_all(&es.iter().map(|&i| parts[i].clone()).collect::<Vec<_>>());
                let joint = gx::union_all(&[local, geo::Buffer::buffer(&geo::Point(p), min_off)]);
                Some(gx::inter(&gx::close(&gx::inter(&joint, &disc), r), &disc))
            })
            .collect();
        let mut all = parts;
        all.extend(joints);
        let merged = gx::clean(gx::union_all(&all));
        (merged, if keep_parts { all } else { vec![] })
    };
    let hw_of = |e: &Edge, s: usize| e.hw[s].unwrap_or(0.0);
    let has_shared = edges.iter().any(|e| e.shared && e.hw[0].is_some() && e.hw[1].is_some());
    let has_verge = edges.iter().any(|e| e.verge[0].is_some_and(|v| v > 0.0) || e.verge[1].is_some_and(|v| v > 0.0));
    let has_outer_extra = edges.iter().any(|e| e.outer(0) > hw_of(e, 0) + e.verge[0].unwrap_or(0.0) || e.outer(1) > hw_of(e, 1) + e.verge[1].unwrap_or(0.0));
    let ((whole_raw, hw_parts), (verge_zone, outer_zone)) = rayon::join(
        || zone_with_parts(&|e, s| e.hw[s].unwrap_or(0.0), has_shared),
        || {
            rayon::join(
                || has_verge.then(|| zone_with_parts(&|e, s| e.hw[s].unwrap_or(0.0) + e.verge[s].unwrap_or(0.0), false).0),
                || has_outer_extra.then(|| zone_with_parts(&|e, s| e.outer(s), false).0),
            )
        },
    );
    let whole = gx::close(&whole_raw, d.sliver);
    let (shared, carriage) = if has_shared {
        let (lanes_strip, shared_strip) = rayon::join(
            || gx::union_all(&edges.iter().enumerate().filter(|(_, e)| !e.shared).map(|(i, _)| hw_parts[i].clone()).collect::<Vec<_>>()),
            || gx::union_all(&edges.iter().enumerate().filter(|(_, e)| e.shared).map(|(i, _)| hw_parts[i].clone()).collect::<Vec<_>>()),
        );
        let shared = gx::clean(gx::open(&gx::inter(&whole, &gx::minus(&shared_strip, &lanes_strip)), d.sliver));
        let carriage = gx::clean(gx::minus(&whole, &shared));
        (shared, carriage)
    } else {
        (gx::empty(), whole.clone())
    };
    let kerbside = match verge_zone {
        Some(v) => gx::union_all(&[whole.clone(), v]),
        None => whole.clone(),
    };
    let outer = match outer_zone {
        Some(o) => gx::union_all(&[kerbside.clone(), o]),
        None => kerbside.clone(),
    };
    let unplaced = tc.iter().filter(|q| !carriage.contains(&geo::Point(q.0))).count();
    w.ledger.observe("turning circles mapped off any carriageway", unplaced);
    w.net.edges = edges;
    w.net.carriage = carriage;
    w.net.shared = shared;
    w.net.kerbside = kerbside;
    w.net.outer = outer;
    Ok(())
}
