//! Yard objects sources tag or register (LOT107): one vocabulary over every source's claims (OSM
//! leisure=swimming_pool, AV Wasserbecken, BD TOPO bassin de natation all arrive as `pool` claims;
//! OSM amenity=parking_space as `parking_space`), kept where the table's tag patterns hold and,
//! where it asks, only on lots (bays on the street are the street surface's).

use super::{shape, Found};
use map::claims::matches;
use map::gx::{self, P};
use observe::world::World;
use geo::{Contains, InteriorPoint};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Def {
    pub kind: String,
    /// the claim kind
    facts: String,
    /// attribute patterns the claim must match
    #[serde(default)]
    when: BTreeMap<String, String>,
    /// keep only claims whose interior point lies in a lot
    #[serde(default)]
    on_lot: bool,
}

pub(super) fn find(w: &World, d: &Def) -> Vec<Found> {
    let mut out = vec![];
    for c in w.facts.get(&d.facts) {
        if !d.when.iter().all(|(k, p)| matches(c.s(k), p)) {
            continue;
        }
        let Some(a) = c.area() else { continue };
        let a = gx::inter(a, &w.bounds);
        let Some(ip) = a.interior_point() else { continue };
        if d.on_lot && !w.lots.iter().any(|l| l.poly.contains(&ip)) {
            continue;
        }
        // the axis of the outline's points (a mapped outline's own shape, not resampled)
        let pts: Vec<P> = a.0.iter().flat_map(|p| p.exterior().0.clone()).collect();
        let u = shape(&pts, 0.0).map_or(P { x: 1.0, y: 0.0 }, |s| s.u);
        let mut attrs = BTreeMap::new();
        attrs.insert("fid".into(), c.key());
        out.push(Found { kind: d.kind.clone(), outline: a.clone(), c: P { x: ip.x(), y: ip.y() }, u, height: 0.0, attrs, source: c.source.clone() });
    }
    out
}
