//! Bridges: road and rail decks where a source says a way is on a bridge. Things under a deck are
//! not at the deck's level (fences along a railway bridge do not cross the street below).

use crate::core::claims::matches;
use crate::core::gx;
use crate::core::map::Bridge;
use crate::core::world::World;
use anyhow::Result;
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    rail_half_width: f64,
    not_bridge: String,
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("bridge")?;
    let mut decks = vec![];
    for e in w.net.edges.iter().filter(|e| e.bridge) {
        decks.push(Bridge { kind: "road".into(), rings: gx::rings_of(&gx::inter(&gx::strip(&e.pts, e.outer(0), e.outer(1)), &w.bounds)) });
    }
    for c in w.facts.get("rail") {
        if let (Some(l), Some(b)) = (c.line(), c.s("bridge")) {
            if !matches(Some(b), &d.not_bridge) {
                decks.push(Bridge { kind: "rail".into(), rings: gx::rings_of(&gx::inter(&gx::strip(l, d.rail_half_width, d.rail_half_width), &w.bounds)) });
            }
        }
    }
    decks.retain(|b| !b.rings.is_empty());
    w.ledger.observe("bridge decks from a source", decks.len());
    w.map.bridges = decks;
    Ok(())
}
