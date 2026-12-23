pub mod access;
pub mod body;
pub mod drivable;
pub mod grid;
pub mod homes;
pub mod hours;
pub mod households;
pub mod path;
pub mod plan;
pub mod rng;
pub mod roads;
pub mod route;
pub mod schedule;
pub mod things;
pub mod traffic;
pub mod wildlife;

use anyhow::{bail, Result};
use map::defs;
use map::game::GameLayer;
use map::ledger::{Ledger, ProgressEvent};
use map::schema::Map;
use serde::Deserialize;
use std::time::Instant;

#[derive(Deserialize)]
struct Pipeline {
    #[serde(default)]
    game: Vec<String>,
}

pub struct Ctx<'a> {
    pub map: &'a Map,
    pub layer: &'a mut GameLayer,
    pub ledger: &'a mut Ledger,
    pub grid: Option<grid::Grid>,
}

impl Ctx<'_> {
    pub fn grid(&self) -> Result<&grid::Grid> {
        match &self.grid {
            Some(g) => Ok(g),
            None => bail!("the grid module must run before this one (defs/pipeline.toml game)"),
        }
    }
    pub fn note(&mut self, module: &str, what: &str, why: impl Into<String>) {
        let why = why.into();
        self.layer.notes.push(format!("{module}: {what}: {why}"));
        self.ledger.gap(&format!("game/{module}: {what}"), why);
    }
}

pub fn build(map: &Map, ledger: &mut Ledger) -> Result<GameLayer> {
    let p: Pipeline = defs::load("pipeline")?;
    let mut layer = GameLayer { map: map_id(map)?, seed: plan::seed()?, ..Default::default() };
    let mut c = Ctx { map, layer: &mut layer, ledger, grid: None };
    let total = p.game.len();
    for (index, name) in p.game.iter().enumerate() {
        if c.ledger.is_cancelled() {
            bail!("cancelled");
        }
        c.ledger.emit(ProgressEvent::StageStarted { phase: "game".into(), name: name.clone(), index, total });
        let t = Instant::now();
        step(name, &mut c)?;
        let secs = t.elapsed().as_secs_f64();
        c.ledger.stage(&format!("game/{name}"), t);
        c.ledger.emit(ProgressEvent::StageDone { phase: "game".into(), name: name.clone(), secs, index, total });
    }
    Ok(layer)
}

fn step(name: &str, c: &mut Ctx) -> Result<()> {
    match name {
        "plan" => plan::run(c),
        "grid" => grid::run(c),
        "route" => route::run(c),
        "roads" => roads::run(c),
        "homes" => homes::run(c),
        "things" => things::run(c),
        "schedule" => schedule::run(c),
        "traffic" => traffic::run(c),
        "wildlife" => wildlife::run(c),
        other => bail!("no game module {other} (defs/pipeline.toml)"),
    }
}

pub fn map_id(map: &Map) -> Result<String> {
    let mut w = rng::FnvWriter::default();
    serde_json::to_writer(&mut w, map)?;
    Ok(format!("{} {}", map.meta.generated_by, w.finish_hex()))
}

pub fn def<T: serde::de::DeserializeOwned>(name: &str) -> Result<T> {
    defs::load(&format!("game/{name}"))
}
