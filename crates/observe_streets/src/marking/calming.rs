//! What a source maps on the carriageway beyond paint: traffic calming (humps, tables, cushions,
//! raised crossings, chicanes) across the carriageway of the street it lies on, with the profile
//! its type has in the cited design guides; mini roundabouts as a painted disc of the stated
//! diameter (else the guides'), its arrows turning the way traffic goes round (anticlockwise where
//! traffic keeps right).

use super::Def as MDef;
use map::claims::matches;
use map::gx::{self, P};
use map::schema::Marking;
use observe::world::World;
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    kind: String,
    /// type -> [length along the street, height] (m)
    profile: BTreeMap<String, [f64; 2]>,
    /// types not across the whole carriageway (a cushion leaves room for wide wheelbases): share of its width
    partial: BTreeMap<String, f64>,
    reach: f64,
    mini_kind: String,
    mini_type: String,
    mini_diameter: f64,
    diameter_valid: [f64; 2],
    /// sides of the disc's outline
    sides: usize,
    ring_width: f64,
}

pub fn run(w: &mut World, md: &MDef, out: &mut Vec<Marking>) {
    let d = &md.calming;
    let edges = &w.net.edges;
    let mut idx = gx::SegIndex::new();
    for (i, e) in edges.iter().enumerate() {
        idx.add_line(&e.pts, i);
    }
    let (mut n, mut unknown) = (0, 0);
    for c in w.facts.get(&d.kind) {
        let Some(p) = c.point().filter(|p| w.in_bounds(*p)) else { continue };
        let ty = c.s("type").unwrap_or("");
        let Some(prof) = d.profile.iter().find(|(k, _)| matches(Some(ty), k)).map(|(_, v)| *v) else {
            unknown += 1;
            continue;
        };
        let Some((q, _, ei)) = idx.near(p, d.reach) else { continue };
        let e = &edges[ei];
        let (_, t) = gx::along(&e.pts, gx::line_closest(q, &e.pts).1);
        let nn = gx::perp(t);
        let share = d.partial.iter().find(|(k, _)| matches(Some(ty), k)).map(|(_, v)| *v).unwrap_or(1.0);
        let (a, b) = (gx::add(q, gx::mul(nn, e.hw[0] * share)), gx::sub(q, gx::mul(nn, e.hw[1] * share)));
        let mut attrs = BTreeMap::new();
        attrs.insert("type".to_string(), ty.to_string());
        attrs.insert("height".to_string(), format!("{}", prof[1]));
        out.push(Marking { kind: "traffic_calming".into(), line: vec![gx::round_pt(a), gx::round_pt(b)], width: prof[0], dash: [0.0, 0.0], color: String::new(), inferred: false, filled_by: String::new(), attrs });
        n += 1;
    }
    w.ledger.observe("traffic calming a source maps, across its carriageway", n);
    if unknown > 0 {
        w.ledger.gap("traffic calming", format!("{unknown} mapped of a type with no profile in marking.calming.profile"));
    }
    // mini roundabouts
    let side = w.map.meta.driving_side.clone();
    let mut minis = 0;
    for c in w.facts.get(&d.mini_kind).iter().filter(|c| matches(c.s("type"), &d.mini_type)) {
        let Some(p) = c.point().filter(|p| w.in_bounds(*p)) else { continue };
        let dia = c.f("diameter").filter(|x| *x >= d.diameter_valid[0] && *x <= d.diameter_valid[1]).unwrap_or(d.mini_diameter);
        let ring: Vec<P> = (0..=d.sides).map(|k| {
            let a = std::f64::consts::TAU * k as f64 / d.sides as f64;
            P { x: p.x + dia / 2.0 * a.cos(), y: p.y + dia / 2.0 * a.sin() }
        }).collect();
        let mut attrs = BTreeMap::new();
        attrs.insert("diameter".to_string(), format!("{dia}"));
        if !side.is_empty() {
            attrs.insert("turn".to_string(), if side == "right" { "anticlockwise" } else { "clockwise" }.to_string());
        }
        out.push(Marking { kind: "mini_roundabout".into(), line: gx::line_of(&ring), width: d.ring_width, dash: [0.0, 0.0], color: "white".into(), inferred: c.f("diameter").is_none(), filled_by: String::new(), attrs });
        minis += 1;
    }
    w.ledger.observe("mini roundabouts a source maps", minis);
}
