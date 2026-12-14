//! mapmaker: builds a street-level map of a place from data fetched by code, and the review tools
//! that read a built map. One module per subcommand:
//!
//! mapmaker build <lat> <lon> [--half M] [--out DIR] [--label TEXT] [--progress]   (build.rs)
//! mapmaker build --address "TEXT" | --place ID | --site ID           (build.rs)
//! mapmaker verify --place ID | --site ID [--regime NAME]             (build.rs)
//! mapmaker probe <source id> <lat> <lon> [--half M] [--sources DIR]  (probe.rs: one source at a point)
//! mapmaker probe --all [--only PREFIX,..] [--blocked] | probe --index <manifest id>  (probe.rs)
//! mapmaker probe <map dir> <x> <y> [--r M] [--png OUT]               (map_probe.rs: the built map at a point)
//! mapmaker plan <map.json> <out.png> [--window x0,y0,x1,y1] [--px-per-m K]  (plan.rs)
//! mapmaker floorplan <map dir> <building id> <out.png> [--json cams.json]  (floorplan.rs)
//! mapmaker den_map <map dir> <out.png> [--json dens.json] [--shots shots.json]  (den_map.rs)
//! mapmaker kingdom_map <map dir> <out.png>                           (kingdom_map.rs)
//! mapmaker game <map dir> | game-check <map dir>                   (game_cmd.rs: the game layer again, its check)
//! mapmaker check <map dir> | photos <map dir> | places | dump ...
//! mapmaker photos-pose | photos-sheet | report | probe-map | views     (the photo and report tools, here)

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

const USAGE: &str = "usage: mapmaker places | probe <source id> <lat> <lon> [--half M] [--sources DIR] | probe --all [--only PREFIX,..] [--blocked] | probe --index <manifest id> | probe <map dir> <x> <y> [--r M] [--png OUT] | check <map dir> | game <map dir> | game-check <map dir> | photos <map dir> | photos-pose <map dir> | photos-pose --site ID | photos-pose --calibrate | photos-sheet <map dir> --out DIR [--label NAME] | report <map dir> [--floorplans] | probe-map <map dir> X,Y [--radius M] | views <map dir> | report --determinism --place ID | build <lat> <lon> [--half M] [--out DIR] [--progress] | build --address TEXT | build --place ID | build --site ID | verify --place ID [--regime NAME] | verify --site ID [--regime NAME] | plan <map.json> <out.png> [--window x0,y0,x1,y1] [--px-per-m K] | floorplan <map dir> <building id> <out.png> [--json cams.json] | den_map <map dir> <out.png> [--json dens.json] [--shots shots.json] | kingdom_map <map dir> <out.png> | dump ...";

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
        "probe" if args.get(1).map(|s| s.as_str()) == Some("--all") => probe::all(&args, &root),
        "probe" if args.get(1).map(|s| s.as_str()) == Some("--index") => probe::index(&args, &root),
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
        "photos" => verify::photos::run(Path::new(pos(&args, 1, "map directory")?)),
        "photos-pose" => {
            // the photo-only pose's accuracy on views of known pose: a built place's square, or a
            // development site's (--site ID), or every calibration site (--calibrate)
            let half = map::defs::load::<observe::build::BuildDef>("build")?.half;
            let sites: Vec<String> = match (arg(&args, "--site"), args.iter().any(|a| a == "--calibrate")) {
                (Some(id), _) => vec![id],
                (None, true) => verify::photos::accuracy::calibration_sites()?,
                (None, false) => vec![],
            };
            if sites.is_empty() {
                let dir = PathBuf::from(args.get(1).context("map directory")?);
                let m: map::schema::Map = serde_json::from_slice(&std::fs::read(dir.join("map.json"))?)?;
                let r = verify::photos::accuracy::measure(m.meta.lat, m.meta.lon, m.meta.half_size, &dir.join("photos"), &m.meta.label)?;
                println!("{}", verify::photos::accuracy::summary(&r));
            }
            for id in sites {
                let p = map::places::site(&id)?;
                let r = verify::photos::accuracy::measure(p.lat, p.lon, half, &root.join("out").join("sites").join(&id).join("photos"), &id)?;
                println!("{}", verify::photos::accuracy::summary(&r));
            }
            Ok(())
        }
        "report" => {
            // mapmaker report <map dir> [--floorplans] | probe-map <map dir> X,Y [--radius M] | views <map dir> | report --determinism --place ID
            if args.iter().any(|a| a == "--determinism") {
                let (place, out) = build::place_of(&args, &root)?;
                let (map, mut ledger) = observe::build::build(place, map::ledger::Ledger::default(), &concepts::run);
                let (map, layer) = map.and_then(|mut m| fill::run(&mut m, &mut ledger).map(|_| m)).and_then(|m| game::build(&m, &mut ledger).map(|g| (m, g)))?;
                let same = verify::report::determinism::compare(&out, &[("map.json", serde_json::to_vec(&map)?), ("game.json", serde_json::to_vec(&layer)?)])?;
                println!("rebuilt from the same inputs: {} -> {}", if same { "identical" } else { "DIFFERENT" }, out.join("determinism.json").display());
                if !same {
                    bail!("a rebuild from the same inputs differs (determinism.json names the layers)");
                }
                return Ok(());
            }
            let dir = PathBuf::from(args.get(1).context("map directory")?);
            if args.iter().any(|a| a == "--floorplans") {
                println!("{} interiors drawn -> {}", verify::report::floorplan::run(&dir)?, dir.join("floorplans").display());
            }
            verify::report::run(&dir)
        }
        "probe-map" => {
            // mapmaker probe-map <map dir> X,Y [--radius M]: everything in the built map near a spot
            let dir = PathBuf::from(args.get(1).context("map directory")?);
            let xy: Vec<f64> = args.get(2).context("X,Y")?.split(',').map(|v| v.trim().parse()).collect::<Result<_, _>>()?;
            anyhow::ensure!(xy.len() == 2, "X,Y");
            let radius = match arg(&args, "--radius") {
                Some(r) => r.parse()?,
                None => verify::photos::probe::default_radius()?,
            };
            println!("{}", serde_json::to_string_pretty(&verify::photos::probe::probe(&dir, xy[0], xy[1], radius)?)?);
            Ok(())
        }
        "views" => {
            let dir = PathBuf::from(args.get(1).context("map directory")?);
            println!("{} named viewpoints -> {}", verify::photos::views::run(&dir)?.len(), dir.join("views").display());
            Ok(())
        }
        "photos-sheet" => {
            let dir = PathBuf::from(args.get(1).context("map directory")?);
            let out = PathBuf::from(arg(&args, "--out").context("--out DIR")?);
            let label = arg(&args, "--label").unwrap_or_else(|| dir.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default());
            std::fs::create_dir_all(&out)?;
            println!("{}", verify::photos::sheet::run(&dir, &out, &label)?.display());
            Ok(())
        }
        _ => bail!("{USAGE}"),
    }
}
