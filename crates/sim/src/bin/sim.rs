//! sim: run the game's scenarios headless on a built place.
//!
//! sim <build dir | map.json> [--scenario NAME|all] [--journal]
//! sim <build dir | map.json> --api
//! sim <build dir | map.json> --play SPEC.json --for SECS [--press SECS:COMMAND]... [--trace OUT.tsv]
//! sim <build dir | map.json> --audit OUT.tsv
//!
//! Reads map.json and game.json (beside it; an empty game layer when there is none), runs each
//! scenario (crates/sim/src/replay/scenario.rs) and prints its journal and verdict. Exits 1 when
//! any scenario fails. --api serves the JSON-lines game API on stdin/stdout (replay/api.rs);
//! --play runs a world::Spec with scripted presses for the player, printing the player each second,
//! and writes the locomotion trace (body/audit.rs); --audit writes the collision audit.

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
    let opt = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    if args.iter().any(|a| a == "--api") {
        let stdin = std::io::stdin();
        return sim::replay::api::serve(&map, &layer, stdin.lock(), std::io::stdout().lock());
    }
    if let Some(out) = opt("--audit") {
        let start = sim::replay::scenario::start_at(&map, 1.0);
        std::fs::write(&out, sim::body::audit::collisions(&map, &layer, &start)?)?;
        println!("wrote {out}");
        return Ok(());
    }
    if let Some(spec) = opt("--play") {
        let spec: sim::world::Spec = serde_json::from_str(&std::fs::read_to_string(&spec).with_context(|| format!("reading {spec}"))?)?;
        let secs: f64 = opt("--for").context("--play needs --for SECS")?.parse()?;
        let presses: Vec<sim::replay::api::Press> = args.windows(2).filter(|w| w[0] == "--press").map(|w| sim::replay::api::Press::parse(&w[1])).collect::<Result<_>>()?;
        let mut s = sim::world::Sim::new(map, layer, spec)?;
        let (start, mut next, mut trace) = (s.now(), 0, String::from(sim::body::audit::TRACE_HEADER));
        let mut shown = start;
        while s.now() < start + secs {
            let cmds = sim::replay::api::due(&presses, start, s.now(), &mut next);
            s.step(&cmds);
            sim::body::audit::trace(&s, &mut trace);
            if s.now() >= shown + 1.0 {
                shown = s.now();
                if let Some(v) = s.player.and_then(|i| s.views().into_iter().find(|v| v.id == s.agents[i].id)) {
                    println!("{:.1} {}", s.now() - start, serde_json::to_string(&v)?);
                }
            }
        }
        if let Some(out) = opt("--trace") {
            std::fs::write(&out, trace)?;
            println!("wrote {out}");
        }
        return Ok(());
    }
    let pick = args.iter().position(|a| a == "--scenario").and_then(|i| args.get(i + 1)).map(String::as_str).unwrap_or("all");
    let names: Vec<&str> = if pick == "all" { sim::replay::scenario::ALL.to_vec() } else { vec![pick] };
    let map = std::sync::Arc::new(map);
    let layer = std::sync::Arc::new(layer);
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
