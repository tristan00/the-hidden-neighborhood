//! Coherence: what a built map must hold together, read from map.json (and game.json for the game
//! layer) alone. Each check counts what it tested, the hard failures and the soft flags, and names
//! them, so a failing map points at its faults. Checks never combine into a score and never pass by
//! a share: a hard bound is a fault whatever the count, a soft bound a case to look at. Bounds come
//! from a cited standard or are measured from the place's own data; they are in
//! `defs/coherence.toml`, one section per family.
//!
//! Where an observed thing breaks a placement rule the observation stands and the rule's flag is
//! soft (it points at whatever inferred thing it disagrees with); a filled thing breaking it fails.

mod barriers;
mod buildings;
mod doors;
mod explore;
mod grid;
mod heights;
mod interiors;
mod lots;
mod objects;
mod scene;
mod signs;
mod streets;
#[cfg(test)]
mod tests;

use anyhow::{Context, Result};
use map::defs;
use map::game::GameLayer;
use map::schema::Map;
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::Path;

/// `defs/coherence.toml`: one section per family
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Def {
    pub run: RunDef,
    pub common: scene::CommonDef,
    pub streets: streets::StreetsDef,
    pub signs: signs::SignsDef,
    pub lots: lots::LotsDef,
    pub buildings: buildings::BuildingsDef,
    pub barriers: barriers::BarriersDef,
    pub doors: doors::DoorsDef,
    pub heights: heights::HeightsDef,
    pub objects: objects::ObjectsDef,
    pub interiors: interiors::InteriorsDef,
    pub explore: explore::ExploreDef,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RunDef {
    /// failures and flags printed per check on the console (check.json lists them all)
    pub examples: usize,
}

/// one check: what it tested, what fails a hard bound, what passes a soft one, and measured values
#[derive(Default)]
pub struct Check {
    pub name: &'static str,
    pub tested: usize,
    /// beyond the hard bound (or breaking a rule that has no tolerance)
    pub failed: Vec<String>,
    /// beyond the soft bound only: worth a look, not a fault by itself
    pub flagged: Vec<String>,
    /// the bounds the check used, as written in the def
    pub bounds: String,
    /// values measured on the way (totals, distributions): never a pass rate
    pub info: Vec<String>,
}

impl Check {
    pub(crate) fn new(name: &'static str, bounds: String) -> Check {
        Check { name, bounds, ..Default::default() }
    }
}

/// every check on a map, with the bounds of `defs/coherence.toml` (no game layer)
pub fn check_map(map: &Map) -> Result<Vec<Check>> {
    check_all(map, None)
}

/// every check on a map and, when there is one, its game layer
pub fn check_all(map: &Map, game: Option<&GameLayer>) -> Result<Vec<Check>> {
    let d: Def = defs::load("coherence")?;
    let mut out = run_checks(map, game, &d);
    // what fill made: interiors and yards (crates/verify/src/fill.rs)
    out.extend(crate::fill::check_map(map)?);
    Ok(out)
}

pub(crate) fn run_checks(map: &Map, game: Option<&GameLayer>, d: &Def) -> Vec<Check> {
    let s = scene::Scene::new(map, game, d);
    let mut out = vec![];
    out.extend(streets::checks(&s, d));
    out.extend(signs::checks(&s, d));
    out.extend(lots::checks(&s, d));
    out.extend(buildings::checks(&s, d));
    out.extend(barriers::checks(&s, d));
    out.extend(doors::checks(&s, d));
    out.extend(heights::checks(&s, d));
    out.extend(objects::checks(&s, d));
    out.extend(interiors::checks(&s, d));
    out.extend(explore::checks(&s, d));
    out
}

/// `mapmaker check <dir>`: every check on <dir>/map.json (and <dir>/game.json when present), printed
/// and written to <dir>/check.json
pub fn run(dir: &Path) -> Result<()> {
    let d: Def = defs::load("coherence")?;
    let path = dir.join("map.json");
    let map: Map = serde_json::from_slice(&std::fs::read(&path).with_context(|| format!("reading {}", path.display()))?)?;
    let gpath = dir.join("game.json");
    let game: Option<GameLayer> = match std::fs::read(&gpath) {
        Ok(b) => Some(serde_json::from_slice(&b).with_context(|| format!("reading {}", gpath.display()))?),
        Err(_) => None,
    };
    let t = std::time::Instant::now();
    let checks = check_all(&map, game.as_ref())?;
    let mut out = serde_json::Map::new();
    let (mut failing, mut flagging) = (0, 0);
    for c in &checks {
        let eg = |v: &[String]| v.iter().take(d.run.examples).cloned().collect::<Vec<_>>().join("; ");
        println!("{:<52} {:>6} tested {:>5} failed {:>5} flagged  {}{}", c.name, c.tested, c.failed.len(), c.flagged.len(), eg(&c.failed), if c.failed.is_empty() { eg(&c.flagged) } else { String::new() });
        failing += (!c.failed.is_empty()) as usize;
        flagging += (!c.flagged.is_empty()) as usize;
        out.insert(c.name.into(), json!({"tested": c.tested, "failed": c.failed.len(), "flagged": c.flagged.len(), "bounds": c.bounds, "info": c.info, "failures": c.failed, "flags": c.flagged}));
    }
    out.insert("game_layer".into(), Value::from(game.is_some()));
    out.insert("seconds".into(), Value::from(t.elapsed().as_secs_f64()));
    std::fs::write(dir.join("check.json"), serde_json::to_vec_pretty(&Value::Object(out))?)?;
    println!("{} of {} checks fail, {} flag ({:.1}s) -> {}", failing, checks.len(), flagging, t.elapsed().as_secs_f64(), dir.join("check.json").display());
    Ok(())
}
