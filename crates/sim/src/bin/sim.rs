//! sim: run the game's scenarios headless on a built place.
//!
//! sim <build dir | map.json> [--scenario NAME|all] [--journal]
//!
//! Reads map.json and game.json (beside it; an empty game layer when there is none), runs each
//! scenario (crates/sim/src/replay/scenario.rs) and prints its journal and verdict. Exits 1 when
//! any scenario fails.

use anyhow::{Context, Result};
use std::path::PathBuf;

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let root = std::env::var_os("MAPMAKER_ROOT").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
    map::defs::init(&root);
    let target = PathBuf::from(args.first().context("usage: sim <build dir | map.json> [--scenario NAME|all]")?);
    let map_path = if target.is_dir() { target.join("map.json") } else { target.clone() };
    let game_path = map_path.with_file_name("game.json");
    let map: map::schema::Map = serde_json::from_str(&std::fs::read_to_string(&map_path).with_context(|| format!("reading {}", map_path.display()))?)?;
    let layer: map::game::GameLayer = match std::fs::read_to_string(&game_path) {
        Ok(s) => serde_json::from_str(&s).with_context(|| format!("parsing {}", game_path.display()))?,
        Err(_) => Default::default(),
    };
    let pick = args.iter().position(|a| a == "--scenario").and_then(|i| args.get(i + 1)).map(String::as_str).unwrap_or("all");
    let names: Vec<&str> = if pick == "all" { sim::replay::scenario::ALL.to_vec() } else { vec![pick] };
    let mut failed = 0;
    for n in names {
        match sim::replay::scenario::run(n, &map, &layer) {
            Ok(o) => {
                println!("{} {}", if o.pass { "PASS" } else { "FAIL" }, o.name);
                for l in &o.lines {
                    println!("  {l}");
                }
                failed += usize::from(!o.pass);
            }
            Err(e) => {
                println!("FAIL {n}: {e:#}");
                failed += 1;
            }
        }
    }
    if failed > 0 {
        std::process::exit(1);
    }
    Ok(())
}
