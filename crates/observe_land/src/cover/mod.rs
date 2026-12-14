//! Ground cover: the aerial cover grid, mapped areas with their own surfaces, and the ground the
//! imagery shows everywhere else. Surfaces inside a mapped area of a use (a playground, a pitch, a
//! wood) carry that use, whoever lays them.

pub mod aerial_cover;
pub mod ground;
pub mod mapped_area;

use map::claims::matches;
use map::gx;
use observe::world::World;
use geo::{Intersects, MultiPolygon};
use serde::Deserialize;
use std::collections::BTreeMap;

/// claims that give the land they cover a use
#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct UseRule {
    pub kind: String,
    #[serde(default)]
    pub when: BTreeMap<String, String>,
    /// the attribute naming the use; empty: the claim kind is the use
    #[serde(default)]
    pub attr: String,
}

/// the use of one claim, by the first rule it matches
pub fn use_of(c: &map::claims::Claim, rules: &[UseRule]) -> Option<String> {
    let r = rules.iter().find(|r| r.kind == c.kind && r.when.iter().all(|(k, p)| matches(c.s(k), p)))?;
    Some(if r.attr.is_empty() { c.kind.clone() } else { c.s(&r.attr)?.to_string() })
}

/// mapped areas of a use over the map, earlier rules first (an area keeps the use of the first)
pub fn use_areas(w: &World, rules: &[UseRule]) -> Vec<(String, MultiPolygon)> {
    let mut out: Vec<(usize, String, MultiPolygon)> = vec![];
    for (ri, r) in rules.iter().enumerate() {
        for c in w.facts.get(&r.kind) {
            let Some(a) = c.area() else { continue };
            if !a.intersects(&w.bounds) || use_of(c, &rules[ri..ri + 1]).is_none() {
                continue;
            }
            out.push((ri, use_of(c, rules).unwrap_or_default(), gx::inter(a, &w.bounds)));
        }
    }
    out.sort_by_key(|x| x.0);
    out.into_iter().map(|x| (x.1, x.2)).collect()
}

/// lay a surface carrying the use of the area it lies in
pub fn surface_of_use(w: &mut World, kind: &str, m: &MultiPolygon, lot: Option<usize>, inferred: bool, source: &str, area_use: &str) {
    let n = w.map.surfaces.len();
    w.surface(kind, m, lot, inferred, source);
    for s in &mut w.map.surfaces[n..] {
        s.area_use = area_use.to_string();
    }
}
