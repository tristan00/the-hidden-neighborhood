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

use anyhow::{Context, Result};
use map::defs;
use map::game::GameLayer;
use map::schema::Map;
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::Path;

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
    pub examples: usize,
}

#[derive(Default)]
pub struct Check {
    pub name: &'static str,
    pub tested: usize,
    pub failed: Vec<String>,
    pub flagged: Vec<String>,
    pub bounds: String,
    pub info: Vec<String>,
}

impl Check {
    pub(crate) fn new(name: &'static str, bounds: String) -> Check {
        Check { name, bounds, ..Default::default() }
    }
}

pub fn check_map(map: &Map) -> Result<Vec<Check>> {
    check_all(map, None)
}

pub fn check_all(map: &Map, game: Option<&GameLayer>) -> Result<Vec<Check>> {
    let d: Def = defs::load("coherence")?;
    let mut out = run_checks(map, game, &d);
    out.extend(crate::fill::check_map(map)?);
    out.extend(crate::stage3::check_map(map, game)?);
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

pub fn run(dir: &Path) -> Result<()> {
    let d: Def = defs::load("coherence")?;
    let path = dir.join("map.json");
    let map: Map = serde_json::from_slice(&std::fs::read(&path).with_context(|| format!("reading {}", path.display()))?)?;
    let gpath = dir.join("game.json");
    let game: Option<GameLayer> = match std::fs::read(&gpath) {
        Ok(b) => Some(serde_json::from_slice(&b).with_context(|| format!("reading {}", gpath.display()))?),
        Err(_) => None,
    };
    let lpath = dir.join("ledger.json");
    let ledger_json: Option<Value> = match std::fs::read(&lpath) {
        Ok(b) => match serde_json::from_slice(&b) {
            Ok(v) => Some(v),
            Err(_) => None,
        },
        Err(_) => None,
    };
    let t = std::time::Instant::now();
    let mut checks = check_all(&map, game.as_ref())?;
    let l_input = ledger_json.as_ref().map(crate::fill::LedgerInput::Json);
    checks.push(crate::fill::provenance_check(&map, l_input));
    let l_input = ledger_json.as_ref().map(crate::fill::LedgerInput::Json);
    checks.push(crate::fill::timing_checks(l_input));
    let l_input = ledger_json.as_ref().map(crate::fill::LedgerInput::Json);
    let prov = crate::fill::write_provenance(dir, &map, l_input)?;
    let mut out = serde_json::Map::new();
    let (mut failing, mut flagging) = (0, 0);
    for c in &checks {
        let eg = |v: &[String]| v.iter().take(d.run.examples).cloned().collect::<Vec<_>>().join("; ");
        println!("{:<52} {:>6} tested {:>5} failed {:>5} flagged  {}{}", c.name, c.tested, c.failed.len(), c.flagged.len(), eg(&c.failed), if c.failed.is_empty() { eg(&c.flagged) } else { String::new() });
        failing += (!c.failed.is_empty()) as usize;
        flagging += (!c.flagged.is_empty()) as usize;
        out.insert(c.name.into(), json!({"tested": c.tested, "failed": c.failed.len(), "flagged": c.flagged.len(), "bounds": c.bounds, "info": c.info, "failures": c.failed, "flags": c.flagged}));
    }
    out.insert("fill_provenance".into(), serde_json::to_value(&prov)?);
    out.insert("fill_stages_ms".into(), serde_json::to_value(&prov.fill_stages_ms)?);
    out.insert("game_layer".into(), Value::from(game.is_some()));
    out.insert("seconds".into(), Value::from(t.elapsed().as_secs_f64()));
    std::fs::write(dir.join("check.json"), serde_json::to_vec_pretty(&Value::Object(out))?)?;
    println!("{} of {} checks fail, {} flag ({:.1}s) -> {}", failing, checks.len(), flagging, t.elapsed().as_secs_f64(), dir.join("check.json").display());
    Ok(())
}
