//! Furnish: furniture and fittings in the rooms `interior/rooms` made, by `place`'s rows at the
//! room anchors (`crates/fill/src/anchor/room.rs`), from the table `defs/fill/furnish.toml`. No
//! furniture is ever observed, so every row stands on its cited default share; each piece is a
//! prop in its level's `furniture`, marked `filled_by = "place"`.

use crate::check::Check;
use crate::place::{self, Row};
use crate::Ctx;
use anyhow::Result;
use map::defs;
use serde::Deserialize;
use std::collections::BTreeMap;

pub const NAME: &str = "interior/furnish";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    row: Vec<Row>,
}

pub fn run(c: &mut Ctx) -> Result<()> {
    let d: Def = defs::load("fill/furnish")?;
    let mut check = Check::new(c.map);
    let mut placed = BTreeMap::new();
    for row in &d.row {
        let got = place::place_row(c, row, &mut check, None, &placed)?;
        placed.entry(row.name.clone()).or_insert_with(Vec::new).extend(got);
    }
    Ok(())
}
