//! Fill: what nothing observes, made so the neighbourhood is coherent. Runs after `observe` on the
//! finished map, module by module in the order of `fill` in `defs/pipeline.toml`; each module has
//! its values in `defs/fill/<module>.toml`. Everything a module adds carries `filled_by` (whole
//! objects) or is listed in its object's `filled` (attributes); nothing observed is changed.

use anyhow::{bail, Result};
use map::defs;
use map::ledger::Ledger;
use map::schema::Map;
use serde::Deserialize;
use std::time::Instant;

pub mod interior;

#[derive(Deserialize)]
struct Pipeline {
    #[serde(default)]
    fill: Vec<String>,
}

/// what a fill module works with
pub struct Ctx<'a> {
    pub map: &'a mut Map,
    pub ledger: &'a mut Ledger,
}

/// Run every fill module in pipeline order.
pub fn run(map: &mut Map, ledger: &mut Ledger) -> Result<()> {
    let p: Pipeline = defs::load("pipeline")?;
    for name in &p.fill {
        let t = Instant::now();
        let mut c = Ctx { map, ledger };
        step(name, &mut c)?;
        ledger.stage(&format!("fill/{name}"), t);
    }
    Ok(())
}

fn step(name: &str, c: &mut Ctx) -> Result<()> {
    match name {
        interior::levels::NAME => interior::levels::run(c),
        interior::rooms::NAME => interior::rooms::run(c),
        interior::connect::NAME => interior::connect::run(c),
        other => bail!("no fill module {other} (defs/pipeline.toml)"),
    }
}
