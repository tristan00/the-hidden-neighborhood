//! Fill: what nothing observes, made so the neighbourhood is coherent. Runs after `observe` on the
//! finished map, module by module in the order of `fill` in `defs/pipeline.toml`; each module has
//! its values in `defs/fill/<module>.toml`. Everything a module adds carries `filled_by` (whole
//! objects) or is listed in its object's `filled` (attributes); nothing observed is changed.
//!
//! Modules: `facade` (the walls' openings and dress), `attribute` (any missing attribute from the place's observed values), `place` (any
//! object at an anchor, as often as the observed ones), `lot` (fences, gates, drives, walks,
//! patios), `street` (paint, parking, ramps, stalls, road barriers), `network` (wires, drops,
//! drains); `interior` (levels, rooms, doors and stairs inside buildings); `check` says where a filled object may stand; `anchor` says where things can stand.

pub mod anchor;
pub mod attribute;
pub mod check;
pub mod common;
pub mod facade;
pub mod lot;
pub mod network;
pub mod place;
pub mod street;
pub mod terrain;
pub mod interior;

use anyhow::{bail, Result};
use map::defs;
use map::ledger::Ledger;
use map::schema::Map;
use serde::Deserialize;
use std::time::Instant;

#[derive(Deserialize)]
struct Pipeline {
    #[serde(default)]
    fill: Vec<String>,
}

/// what a fill module works with
pub struct Ctx<'a> {
    pub map: &'a mut Map,
    pub ledger: &'a mut Ledger,
    /// the country the place lies in (`defs/countries.toml` codes): which cited defaults cover it
    pub country: Option<String>,
}

/// Run every fill module in pipeline order.
pub fn run(map: &mut Map, ledger: &mut Ledger) -> Result<()> {
    let p: Pipeline = defs::load("pipeline")?;
    let country = sources::countries::at(map.meta.lat, map.meta.lon)?;
    ledger.param("fill/country", serde_json::json!(country), true, 1);
    for name in &p.fill {
        let t = Instant::now();
        let mut c = Ctx { map, ledger, country: country.clone() };
        step(name, &mut c)?;
        ledger.stage(&format!("fill/{name}"), t);
    }
    Ok(())
}

fn step(name: &str, c: &mut Ctx) -> Result<()> {
    match name {
        terrain::NAME => terrain::run(c),
        interior::levels::NAME => interior::levels::run(c),
        interior::rooms::NAME => interior::rooms::run(c),
        interior::connect::NAME => interior::connect::run(c),
        interior::furnish::NAME => interior::furnish::run(c),
        "attribute" => attribute::run(c),
        "facade" => facade::run(c.map, c.ledger),
        facade::rooms::NAME => facade::rooms::run(c.map, c.ledger),
        "place" => place::run(c),
        "lot" => lot::run(c),
        "street" => street::run(c),
        "network" => network::run(c),
        other => bail!("no fill module {other} (defs/pipeline.toml)"),
    }
}
