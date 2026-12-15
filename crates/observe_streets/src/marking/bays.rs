//! Car-park bays (LOT105). A mapped parking space (OSM amenity=parking_space) is a bay: its
//! outline is a bay line where the orthophoto shows paint along most of it (else it is left
//! unpainted), and the bay keeps its stated type (loading, disabled, charging, ...). Along each car
//! park aisle (OSM service=parking_aisle) inside a mapped car park, on each side where stall lines
//! were not read, a row of bays of the standard size is laid out, inferred: its bay lines run
//! across the row's depth, each bay's width apart, kept where the whole bay lies in the car park.

use super::Def as MDef;
use map::gx::{self, P};
use map::schema::Marking;
use observe::world::World;
use geo::Contains;
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    /// the claim kind of mapped spaces and car parks
    space_kind: String,
    park_kind: String,
    /// the street class of aisles
    aisle_class: String,
    /// stations along an outline every this (m); paint on this share of them makes it painted
    step: f64,
    paint_share: f64,
    /// the standard bay (width, depth m) and its line width (m)
    bay: [f64; 2],
    line_width: f64,
    /// a stall line read within this (m) of a laid bay's line means the row was read: lay none
    read_reach: f64,
}

pub fn run(w: &mut World, md: &MDef, rgb: &dyn Fn(P) -> Option<[f64; 3]>, out: &mut Vec<Marking>) {
    let d = &md.bays;
    let lum = |q: P| rgb(q).map(|c| super::luma(&c));
    // the paint test of the carriageway lines: brighter than the surface a run's width away
    let painted = |q: P, n: P| -> bool {
        let off = md.lines.run_width[1] * 2.0;
        match (lum(q), lum(gx::add(q, gx::mul(n, off))), lum(gx::sub(q, gx::mul(n, off)))) {
            (Some(at), Some(a), Some(b)) => at >= a.max(b) + md.lines.white_step,
            _ => false,
        }
    };
    let (mut seen, mut bare, mut typed) = (0, 0, 0);
    let spaces: Vec<(geo::MultiPolygon, String)> = w.facts.get(&d.space_kind).iter().filter_map(|c| c.area().map(|a| (a.clone(), c.s("type").unwrap_or("").to_string()))).collect();
    for (area, ty) in &spaces {
        for poly in &area.0 {
            let ring: Vec<P> = poly.exterior().coords().map(|c| P { x: c.x, y: c.y }).collect();
            if ring.len() < 3 || !w.in_bounds(ring[0]) {
                continue;
            }
            let (mut n, mut hit) = (0, 0);
            for s in ring.windows(2) {
                let len = gx::dist(s[0], s[1]);
                let Some(t) = (len > 0.0).then(|| gx::mul(gx::sub(s[1], s[0]), 1.0 / len)) else { continue };
                let mut a = d.step / 2.0;
                while a < len {
                    n += 1;
                    hit += painted(gx::add(s[0], gx::mul(t, a)), gx::perp(t)) as usize;
                    a += d.step;
                }
            }
            if n == 0 || (hit as f64) < d.paint_share * n as f64 {
                bare += 1;
                continue;
            }
            let mut attrs = BTreeMap::new();
            if !ty.is_empty() {
                attrs.insert("type".to_string(), ty.clone());
                typed += 1;
            }
            out.push(Marking { kind: "parking_bay".into(), line: gx::line_of(&ring), width: d.line_width, dash: [0.0, 0.0], color: "white".into(), inferred: false, filled_by: String::new(), attrs });
            seen += 1;
        }
    }
    w.ledger.observe("mapped parking spaces whose bay lines show in the orthophoto", seen);
    w.ledger.observe("mapped parking spaces with a stated type (loading, disabled, ...)", typed);
    if bare > 0 {
        w.ledger.gap("parking bay lines", format!("{bare} mapped spaces show no paint along their outline"));
    }
    // rows of standard bays along the aisles inside car parks
    let parks: Vec<geo::MultiPolygon> = w.facts.get(&d.park_kind).iter().filter_map(|c| c.area().cloned()).collect();
    let read: Vec<P> = out.iter().filter(|m| m.kind == "stall").flat_map(|m| m.line.iter().map(|q| P { x: q[0], y: q[1] })).collect();
    let [bw, bd] = d.bay;
    let mut laid = 0;
    for e in w.net.edges.iter().filter(|e| w.map.streets.get(e.street).is_some_and(|s| s.class == d.aisle_class)) {
        for (s, sg) in [(0usize, 1.0), (1, -1.0)] {
            let mut lines = vec![];
            let total: f64 = e.pts.windows(2).map(|p| gx::dist(p[0], p[1])).sum();
            let mut a = bw / 2.0;
            while a + bw / 2.0 <= total {
                let (p, t) = gx::along(&e.pts, a);
                if !w.in_bounds(p) {
                    a += bw;
                    continue;
                }
                let n = gx::mul(gx::perp(t), sg);
                let inner = gx::add(p, gx::mul(n, e.hw[s]));
                let outer = gx::add(inner, gx::mul(n, bd));
                // the whole bay in a car park
                let corners = [gx::sub(inner, gx::mul(t, bw / 2.0)), gx::add(inner, gx::mul(t, bw / 2.0)), gx::sub(outer, gx::mul(t, bw / 2.0)), gx::add(outer, gx::mul(t, bw / 2.0))];
                if corners.iter().all(|c| parks.iter().any(|pk| pk.contains(&geo::Point::new(c.x, c.y)))) {
                    lines.push((gx::sub(inner, gx::mul(t, bw / 2.0)), gx::sub(outer, gx::mul(t, bw / 2.0))));
                }
                a += bw;
            }
            // a row whose stall lines were read keeps those
            if lines.iter().any(|(i, o)| read.iter().any(|q| gx::dist(*q, *i) <= d.read_reach || gx::dist(*q, *o) <= d.read_reach)) {
                continue;
            }
            for (i, o) in lines {
                out.push(Marking { kind: "stall".into(), line: vec![gx::round_pt(i), gx::round_pt(o)], width: d.line_width, dash: [0.0, 0.0], color: "white".into(), inferred: true, filled_by: String::new(), attrs: BTreeMap::new() });
                laid += 1;
            }
        }
    }
    w.ledger.infer("bay lines laid at the standard bay along car park aisles where none were read", laid);
}
