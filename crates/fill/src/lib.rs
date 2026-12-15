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

pub struct Ctx<'a> {
    pub map: &'a mut Map,
    pub ledger: &'a mut Ledger,
    pub country: Option<String>,
}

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
