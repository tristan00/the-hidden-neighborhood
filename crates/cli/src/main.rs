//! mapmaker: builds a street-level map of a place from data fetched by code, and the review tools
//! that read a built map. One module per subcommand:
//!
//! mapmaker build <lat> <lon> [--half M] [--out DIR] [--label TEXT]   (build.rs)
//! mapmaker build --address "TEXT" | --place ID | --site ID           (build.rs)
//! mapmaker verify --place ID | --site ID                             (build.rs)
//! mapmaker probe <source id> <lat> <lon> [--half M] [--sources DIR]  (probe.rs: one source at a point)
//! mapmaker probe <map dir> <x> <y> [--r M] [--png OUT]               (map_probe.rs: the built map at a point)
//! mapmaker plan <map.json> <out.png> [--window x0,y0,x1,y1] [--px-per-m K]  (plan.rs)
//! mapmaker floorplan <map dir> <building id> <out.png> [--json cams.json]  (floorplan.rs)
//! mapmaker den_map <map dir> <out.png> [--json dens.json] [--shots shots.json]  (den_map.rs)
//! mapmaker kingdom_map <map dir> <out.png>                           (kingdom_map.rs)
//! mapmaker game <map dir> | game-check <map dir>                   (game_cmd.rs: the game layer again, its check)
//! mapmaker check <map dir> | photos <map dir> [--fitted] | places | dump ...

mod build;
mod den_map;
mod dump;
mod floorplan;
mod game_cmd;
mod kingdom_map;
mod map_probe;
mod plan;
mod probe;
mod sheet;

use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};

const USAGE: &str = "usage: mapmaker places | probe <source id> <lat> <lon> [--half M] [--sources DIR] | probe <map dir> <x> <y> [--r M] [--png OUT] | check <map dir> | game <map dir> | game-check <map dir> | photos <map dir> [--fitted] | build <lat> <lon> [--half M] [--out DIR] | build --address TEXT | build --place ID | build --site ID | verify --place ID | verify --site ID | plan <map.json> <out.png> [--window x0,y0,x1,y1] [--px-per-m K] | floorplan <map dir> <building id> <out.png> [--json cams.json] | den_map <map dir> <out.png> [--json dens.json] [--shots shots.json] | kingdom_map <map dir> <out.png> | dump ...";

/// the value after the flag `k`
pub(crate) fn arg(args: &[String], k: &str) -> Option<String> {
    args.iter().position(|a| a == k).and_then(|i| args.get(i + 1).cloned())
}

/// the positional argument `i` (flags and their values are not positional)
pub(crate) fn pos<'a>(args: &'a [String], i: usize, what: &str) -> Result<&'a str> {
    args.get(i).filter(|a| !a.starts_with("--")).map(String::as_str).with_context(|| format!("{what} missing\n{USAGE}"))
}

/// a number given on the command line
pub(crate) fn num(args: &[String], i: usize, what: &str) -> Result<f64> {
    pos(args, i, what)?.parse().with_context(|| format!("{what} is not a number"))
}

/// a built map's directory: the one holding map.json
pub(crate) fn is_map_dir(p: &str) -> bool {
    Path::new(p).join("map.json").is_file()
}

pub(crate) fn read_map(dir: &Path) -> Result<map::schema::Map> {
    let p = dir.join("map.json");
    serde_json::from_slice(&std::fs::read(&p).with_context(|| format!("reading {}", p.display()))?).with_context(|| format!("parsing {}", p.display()))
}

/// the game layer the build writes beside map.json
pub(crate) fn read_game(dir: &Path) -> Result<map::game::GameLayer> {
    let p = dir.join("game.json");
    serde_json::from_slice(&std::fs::read(&p).with_context(|| format!("reading {}", p.display()))?).with_context(|| format!("parsing {}", p.display()))
}

fn main() -> Result<()> {
    let root = std::env::var_os("MAPMAKER_ROOT").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
    map::defs::init(&root);
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = args.first().map(String::as_str).unwrap_or("");
    match cmd {
        "build" => build::build(&args, &root),
        "verify" => build::verify(&args, &root),
        "plan" => plan::run(&args),
        "probe" if args.get(1).is_some_and(|a| is_map_dir(a)) => map_probe::run(&args),
        "probe" => probe::run(&args, &root),
        "floorplan" => floorplan::run(&args),
        "den_map" => den_map::run(&args),
        "kingdom_map" => kingdom_map::run(&args),
        "dump" => dump::run(&args, &root),
        "game" => game_cmd::game(&args),
        "game-check" => game_cmd::check(&args),
        "places" => {
            print!("{}", map::places::table()?);
            Ok(())
        }
        "check" => verify::coherence::run(Path::new(pos(&args, 1, "map directory")?)),
        "photos" => verify::photos::run(Path::new(pos(&args, 1, "map directory")?), args.iter().any(|a| a == "--fitted")),
        _ => bail!("{USAGE}"),
    }
}
