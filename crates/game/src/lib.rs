//! The game layer: made from a finished map (observed and filled) and written to `game.json`
//! beside it, never into the map. Modules run in the order of `game` in `defs/pipeline.toml`, each
//! with its values in `defs/game/<module>.toml`. The same map, defs and seed give the same layer:
//! every draw comes from `rng::Rng` seeded by the plan's seed and the module's name, and every
//! collection that is iterated is ordered.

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
use map::ledger::Ledger;
use map::schema::Map;
use serde::Deserialize;
use std::time::Instant;

#[derive(Deserialize)]
struct Pipeline {
    #[serde(default)]
    game: Vec<String>,
}

/// what a game module works with: the map, read only, the layer being made, and what earlier
/// modules made that is not written out (the walk grid)
pub struct Ctx<'a> {
    pub map: &'a Map,
    pub layer: &'a mut GameLayer,
    pub ledger: &'a mut Ledger,
    pub grid: Option<grid::Grid>,
}

impl Ctx<'_> {
    /// the walk grid, made by the `grid` module (an error when the pipeline runs a module that
    /// needs it before `grid`)
    pub fn grid(&self) -> Result<&grid::Grid> {
        match &self.grid {
            Some(g) => Ok(g),
            None => bail!("the grid module must run before this one (defs/pipeline.toml game)"),
        }
    }
    /// something no source gave: in the layer's notes and the ledger's gaps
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
    for name in &p.game {
        let t = Instant::now();
        step(name, &mut c)?;
        c.ledger.stage(&format!("game/{name}"), t);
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

/// the map a layer belongs to: its generator and a hash of its bytes as written
pub fn map_id(map: &Map) -> Result<String> {
    let mut w = rng::FnvWriter::default();
    serde_json::to_writer(&mut w, map)?;
    Ok(format!("{} {}", map.meta.generated_by, w.finish_hex()))
}

/// a module's definition file, `defs/game/<name>.toml`
pub fn def<T: serde::de::DeserializeOwned>(name: &str) -> Result<T> {
    defs::load(&format!("game/{name}"))
}
