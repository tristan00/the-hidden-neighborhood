//! Blocks: the land between streets, railways and water, inside the map square.

use crate::core::claims::matches;
use crate::core::gx;
use crate::core::world::World;
use anyhow::Result;
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    rail_half_width: f64,
    /// rail claims of these types cut blocks (not trams running in the street)
    rail_types: String,
    /// water area types that are not land
    water: String,
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("block")?;
    let mut cut = vec![w.net.outer.clone()];
    for c in w.facts.get("rail") {
        if let Some(l) = c.line() {
            if matches(c.s("type"), &d.rail_types) && !c.s("bridge").is_some_and(|b| b != "no") && c.s("tunnel").is_none() {
                cut.push(gx::strip(l, d.rail_half_width, d.rail_half_width));
            }
        }
    }
    for c in w.facts.get("water") {
        if let Some(a) = c.area() {
            if matches(c.s("type"), &d.water) {
                cut.push(a.clone());
            }
        }
    }
    w.blocks = gx::minus(&w.bounds, &gx::union_all(&cut));
    w.ledger.observe("blocks", w.blocks.0.len());
    Ok(())
}
