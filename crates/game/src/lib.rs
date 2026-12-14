//! The game layer: made from a finished map (observed and filled) and written to `game.json`
//! beside it, never into the map. Modules run in the order of `game` in `defs/pipeline.toml`, each
//! with its values in `defs/game/<module>.toml`.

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

/// what a game module works with: the map, read only, and the layer being made
pub struct Ctx<'a> {
    pub map: &'a Map,
    pub layer: &'a mut GameLayer,
    pub ledger: &'a mut Ledger,
}

pub fn build(map: &Map, ledger: &mut Ledger) -> Result<GameLayer> {
    let p: Pipeline = defs::load("pipeline")?;
    let mut layer = GameLayer::default();
    for name in &p.game {
        let t = Instant::now();
        let mut c = Ctx { map, layer: &mut layer, ledger };
        step(name, &mut c)?;
        ledger.stage(&format!("game/{name}"), t);
    }
    Ok(layer)
}

fn step(name: &str, _c: &mut Ctx) -> Result<()> {
    match name {
        other => bail!("no game module {other} (defs/pipeline.toml)"),
    }
}
