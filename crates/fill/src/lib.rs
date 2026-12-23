pub mod anchor;
pub mod attribute;
pub mod backdrop;
pub mod check;
pub mod common;
pub mod complete;
pub mod facade;
pub mod lot;
pub mod network;
pub mod passages;
pub mod place;
pub mod signals;
pub mod street;
pub mod terrain;
pub mod interior;

use anyhow::{bail, Result};
use map::area::ObservedArea;
use map::defs;
use map::ledger::{Ledger, ProgressEvent};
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
    pub area: Option<&'a ObservedArea>,
    pub ledger: &'a mut Ledger,
    pub country: Option<String>,
}

pub fn complete(area: &ObservedArea, ledger: &mut Ledger) -> Result<Map> {
    let mut map = area.to_unfilled_map();
    run_with_area(&mut map, Some(area), ledger)?;
    Ok(map)
}

pub fn run(map: &mut Map, ledger: &mut Ledger) -> Result<()> {
    let area = ObservedArea::from_unfilled_map(map, ledger);
    run_with_area(map, Some(&area), ledger)
}

pub fn run_with_area(map: &mut Map, area: Option<&ObservedArea>, ledger: &mut Ledger) -> Result<()> {
    let p: Pipeline = defs::load("pipeline")?;
    let country = sources::countries::at(map.meta.lat, map.meta.lon)?;
    ledger.param("fill/country", serde_json::json!(country), true, 1);
    let total = p.fill.len();
    for (index, name) in p.fill.iter().enumerate() {
        if ledger.is_cancelled() {
            bail!("cancelled");
        }
        ledger.emit(ProgressEvent::StageStarted { phase: "fill".into(), name: name.clone(), index, total });
        let t = Instant::now();
        {
            let _span = tracing::info_span!("fill_step", step = name.as_str()).entered();
            ledger.record_path("fill", &format!("fill/step/{name}"), None);
            let mut c = Ctx { map, area, ledger, country: country.clone() };
            step(name, &mut c)?;
        }
        let secs = t.elapsed().as_secs_f64();
        ledger.stage(&format!("fill/{name}"), t);
        ledger.emit(ProgressEvent::StageDone { phase: "fill".into(), name: name.clone(), secs, index, total });
    }
    signals::finalize_provenance(ledger);
    Ok(())
}

fn step(name: &str, c: &mut Ctx) -> Result<()> {
    match name {
        "complete" => complete::run(c),
        terrain::NAME => terrain::run(c),
        interior::levels::NAME => interior::levels::run(c),
        interior::rooms::NAME => interior::rooms::run(c),
        interior::connect::NAME => interior::connect::run(c),
        interior::furnish::NAME => interior::furnish::run(c),
        "attribute" => attribute::run(c),
        "facade" => facade::run(c.map, c.ledger, c.country.as_deref()),
        facade::rooms::NAME => facade::rooms::run(c.map, c.ledger),
        "place" => place::run(c),
        "lot" => lot::run(c),
        "street" => street::run(c),
        "backdrop" => backdrop::run(c),
        "network" => network::run(c),
        other => bail!("no fill module {other} (defs/pipeline.toml)"),
    }
}
