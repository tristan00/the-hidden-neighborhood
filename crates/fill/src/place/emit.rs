//! What `place` reads and writes in the map: the objects of a kind already there (observed, or
//! filled by an earlier row), and the new object at a site.

use super::Row;
use crate::anchor::{Host, Site};
use crate::common::{p, pt, rect, yaw};
use map::gx::{self, P};
use map::layers::{Element, Opening};
use map::schema::{Map, Marking, Prop, Shrub, Surface};

/// an object of the row's kinds already in the map
pub struct Have {
    pub p: P,
    pub observed: bool,
    /// its height (m), 0 when it has none
    pub height: f64,
    /// its plan area (m²), 0 for points
    pub area: f64,
}

fn have(p: P, by: &str, height: f64, area: f64) -> Have {
    Have { p, observed: by.is_empty(), height, area }
}

fn ring_of(r: &[[f64; 2]]) -> (P, f64) {
    let l = crate::common::line(r);
    (crate::common::centroid(&l), crate::common::ring_area(&l))
}

/// objects of these kinds in the layer a row writes to (shrubs: all shrubs)
pub fn existing(m: &Map, emit: &str, kinds: &[String]) -> Vec<Have> {
    let has = |k: &str| kinds.iter().any(|x| x == k);
    match emit {
        "prop" => m.props.iter().filter(|o| has(&o.kind)).map(|o| have(p(o.p), &o.filled_by, o.height, 0.0)).collect(),
        "element" => m.buildings.iter().flat_map(|b| b.elements.iter()).filter(|e| has(&e.kind)).map(|e| have(p(e.p), &e.filled_by, e.size[2], 0.0)).collect(),
        "opening" => m
            .buildings
            .iter()
            .flat_map(|b| {
                let r = crate::common::outer(b);
                b.openings.iter().filter(|o| has(&o.kind)).filter_map(move |o| {
                    let (a, c) = (*r.get(o.edge)?, *r.get(o.edge + 1)?);
                    Some(have(gx::add(a, gx::mul(gx::norm(gx::sub(c, a)), o.along)), &o.filled_by, o.height, 0.0))
                })
            })
            .collect(),
        "shrub" => m.shrubs.iter().filter_map(|s| s.rings.first().map(|r| { let (c, a) = ring_of(r); have(c, &s.filled_by, s.height, a) })).collect(),
        "surface" => m.surfaces.iter().filter(|s| has(&s.kind)).filter_map(|s| s.rings.first().map(|r| { let (c, a) = ring_of(r); have(c, &s.filled_by, 0.0, a) })).collect(),
        "marking" => m.markings.iter().filter(|s| has(&s.kind)).filter_map(|s| s.line.get(s.line.len() / 2).map(|q| have(p(*q), &s.filled_by, 0.0, 0.0))).collect(),
        _ => vec![],
    }
}

/// put one object of `kind` at a site; false when the site cannot hold it (no wall for an opening)
/// `size` is the row's, with what the observed ones measure in its place (height, plan area)
pub fn put(m: &mut Map, row: &Row, size: [f64; 3], kind: &str, s: &Site) -> bool {
    let by = || "place".to_string();
    // a value "@tag" takes the site's tag (a building's dwelling count, a corner's street names)
    let attrs: std::collections::BTreeMap<String, String> = row.attrs.iter().map(|(k, v)| (k.clone(), v.strip_prefix('@').map(|t| s.tags.get(t).cloned().unwrap_or_default()).unwrap_or_else(|| v.clone()))).collect();
    let face = if row.yaw == "along" { gx::perp(s.dir) } else { s.dir };
    let [w, d, h] = size;
    match row.emit.as_str() {
        "prop" => m.props.push(Prop { kind: kind.into(), p: pt(s.p), yaw: yaw(face), height: h, text: s.tags.get("text").cloned().unwrap_or_default(), source: "fill".into(), inferred: false, attrs, filled_by: by() }),
        "element" => {
            let b = match s.host {
                Host::Wall { building, .. } | Host::Building(building) => building,
                _ => return false,
            };
            let z = row.z + if row.on_top { s.z } else { 0.0 };
            let height = if h > 0.0 { h } else { (s.z - z).max(0.0) };
            m.buildings[b].elements.push(Element { kind: kind.into(), p: pt(s.p), dir: pt(s.dir), z, size: [w, d, height], text: String::new(), colour: vec![], attrs, filled_by: by(), source: String::new() });
        }
        "opening" => {
            // wall anchors walk the outline: ring 0 of the building's own rings
            let Host::Wall { building, edge, along } = s.host else { return false };
            m.buildings[building].openings.push(Opening { kind: kind.into(), part: None, ring: 0, edge, along, sill: row.z, width: w, height: h, reveal: 0.0, attrs, filled_by: by(), source: String::new() });
        }
        // furniture: a prop on the floor of the site's room
        "furniture" => {
            let Host::Room { interior, level, .. } = s.host else { return false };
            // its plan size goes with it, so it is drawn as big as it was placed
            let mut attrs = attrs;
            attrs.insert("width".into(), format!("{w}"));
            attrs.insert("depth".into(), format!("{d}"));
            m.interiors[interior].levels[level].furniture.push(Prop { kind: kind.into(), p: pt(s.p), yaw: yaw(face), height: h, text: String::new(), source: "fill".into(), inferred: false, attrs, filled_by: by() });
        }
        "shrub" => m.shrubs.push(Shrub { rings: vec![rect(s.p, face, w, d.max(w))], height: h, source: "fill".into(), inferred: false, filled_by: by(), ..Default::default() }),
        "surface" => m.surfaces.push(Surface { kind: kind.into(), rings: vec![rect(s.p, face, w, d.max(w))], lot: None, inferred: false, source: "fill".into(), lift: 0.0, filled_by: by(), ..Default::default() }),
        "marking" => {
            let half = gx::mul(face, d.max(w) * 0.5);
            m.markings.push(Marking { kind: kind.into(), line: vec![pt(gx::sub(s.p, half)), pt(gx::add(s.p, half))], width: w, dash: [0.0, 0.0], color: row.attrs.get("colour").cloned().unwrap_or_default(), inferred: false, filled_by: by(), attrs: Default::default() });
        }
        _ => return false,
    }
    // a yard object's record (LOT106), whatever layer draws it
    if row.anchor.ends_with("yard") {
        m.yard_objects.push(map::schema::YardObject { kind: kind.into(), rings: vec![rect(s.p, face, w, d.max(w))], height: h, source: "fill".into(), filled_by: by(), ..Default::default() });
    }
    true
}
