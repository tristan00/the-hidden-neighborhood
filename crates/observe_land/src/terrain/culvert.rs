//! Culvert ends: where a mapped culverted stretch of a waterway ends inside the map, its portal (a
//! headwall in the bank) faces along the stream, out of the culvert. Its width is the open water's
//! across the portal (else the culvert's stated width), its height the bank's over the water there
//! (the terrain beside the portal over the water body's level). The headwall form is not observed:
//! the prop is marked inferred. Runs after the prop concept, which writes the props it reads.

use map::claims::matches;
use map::gx::{self, P};
use map::schema::Prop;
use observe::world::World;
use anyhow::Result;
use geo::Contains;
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    kind: String,
    /// claims that are culverted stretches
    when: BTreeMap<String, String>,
    width_attr: String,
    /// the portal's prop kind and form
    prop: String,
    form: String,
    /// distance (m) beyond the portal at which the open water is measured
    step: f64,
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("culvert")?;
    let mut edges = gx::SegIndex::new();
    let polys: Vec<geo::MultiPolygon> = w.map.water.iter().map(|x| gx::poly_of(&x.rings)).collect();
    for (k, m) in polys.iter().enumerate() {
        edges.add_mp(m, k);
    }
    let mut ends = vec![];
    for c in w.facts.get(&d.kind) {
        let Some(l) = c.line() else { continue };
        if l.len() < 2 || !d.when.iter().all(|(k, p)| matches(c.s(k), p)) {
            continue;
        }
        for (end, prev) in [(l[l.len() - 1], l[l.len() - 2]), (l[0], l[1])] {
            if !w.in_bounds(end) {
                continue;
            }
            let dir = gx::norm(gx::sub(end, prev));
            let out = gx::add(end, gx::mul(dir, d.step));
            let body = polys.iter().position(|m| m.contains(&geo::Point(out)));
            // width: across the open water just beyond the portal
            let width = body.and_then(|_| {
                let n = gx::perp(dir);
                let a = edges.ray(out, n, f64::INFINITY)?.0;
                let b = edges.ray(out, gx::mul(n, -1.0), f64::INFINITY)?.0;
                Some(a + b)
            }).or_else(|| c.f(&d.width_attr));
            // height: the bank beside the portal over the water's level
            let height = match (body, &w.map.terrain, width) {
                (Some(k), Some(t), Some(wd)) => {
                    let n = gx::perp(dir);
                    let bank = |s: f64| t.at(gx::round_pt(gx::add(end, gx::mul(n, s * (wd / 2.0 + d.step)))));
                    ((bank(1.0) + bank(-1.0)) / 2.0 - w.map.water[k].level).max(0.0)
                }
                _ => 0.0,
            };
            let mut attrs = BTreeMap::new();
            attrs.insert("form".to_string(), d.form.clone());
            if let Some(wd) = width {
                attrs.insert("width".to_string(), format!("{}", gx::round_pt(P { x: wd, y: 0.0 })[0]));
            }
            ends.push(Prop { kind: d.prop.clone(), p: gx::round_pt(end), yaw: dir.x.atan2(dir.y), height: gx::round_pt(P { x: height, y: 0.0 })[0], text: String::new(), source: c.source.clone(), inferred: true, attrs, filled_by: String::new() });
        }
    }
    w.ledger.observe("culvert ends of mapped culverted waterways", ends.len());
    w.map.props.extend(ends);
    Ok(())
}
