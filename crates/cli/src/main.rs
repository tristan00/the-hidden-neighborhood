//! mapmaker: builds a street-level map of a place from data fetched by code.
//!
//! mapmaker build <lat> <lon> [--half M] [--out DIR] [--label TEXT]
//! mapmaker build --address "TEXT" [--half M] [--out DIR]
//! mapmaker build --place ID (a test place in defs/places.toml; out/ID)
//! mapmaker build --site ID (a development site in defs/site_list.toml; out/sites/ID)
//! mapmaker probe <source id> <lat> <lon> (one source alone at a point: what it gives)
//! mapmaker places (the test places as the table PLAN.md carries)
//! mapmaker game <map dir> (the game layer again from the folder's map.json)
//! mapmaker game-check <map dir> (what the game layer must hold: game_check.json)

use map::{defs, ledger::Ledger};
use observe::{build, world::Place};
use anyhow::{bail, Context, Result};
use std::path::PathBuf;

fn arg(args: &[String], k: &str) -> Option<String> {
    args.iter().position(|a| a == k).and_then(|i| args.get(i + 1).cloned())
}

/// the place a command names (lat lon, or --address), with --half and --label, and its output folder
fn place_of(args: &[String], root: &std::path::Path) -> Result<(Place, PathBuf)> {
    let bd: build::BuildDef = defs::load("build")?;
    let half = arg(args, "--half").map(|s| s.parse()).transpose()?.unwrap_or(bd.half);
    // a named test place (out/<id>) or a development site (out/sites/<id>)
    let named = match (arg(args, "--place"), arg(args, "--site")) {
        (Some(id), _) => Some(map::places::get(&id).map(|p| (p.lat, p.lon, format!("{}, {}, {}", p.name, p.city, p.country), PathBuf::from(&p.id)))?),
        (None, Some(id)) => Some(map::places::site(&id).map(|p| (p.lat, p.lon, format!("{} ({}), {}, {}", p.id, p.kind, p.region, p.country), PathBuf::from("sites").join(&p.id)))?),
        (None, None) => None,
    };
    let (lat, lon, label) = match (&named, arg(args, "--address")) {
        (Some((lat, lon, label, _)), _) => (*lat, *lon, label.clone()),
        (None, Some(a)) => sources::geocode::geocode(&a)?,
        (None, None) => {
            let lat: f64 = args.get(1).context("lat")?.parse()?;
            let lon: f64 = args.get(2).context("lon")?.parse()?;
            (lat, lon, format!("{lat:.5},{lon:.5}"))
        }
    };
    let label = arg(args, "--label").unwrap_or(label);
    let folder = match &named {
        Some((.., f)) => f.clone(),
        None => PathBuf::from(format!("{lat:.4}_{lon:.4}_{half:.0}")),
    };
    let out = PathBuf::from(arg(args, "--out").unwrap_or_else(|| root.join("out").join(folder).to_string_lossy().into()));
    std::fs::create_dir_all(&out)?;
    Ok((Place { lat, lon, half, label }, out))
}

fn main() -> Result<()> {
    let root = std::env::var_os("MAPMAKER_ROOT").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
    defs::init(&root);
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = args.first().map(String::as_str).unwrap_or("");
    match cmd {
        "build" => {
            let (place, out) = place_of(&args, &root)?;
            let t = std::time::Instant::now();
            let (map, mut ledger) = build::build(place, Ledger::default(), &concepts::run);
            let made = map.and_then(|mut m| fill::run(&mut m, &mut ledger).map(|_| m)).and_then(|m| game::build(&m, &mut ledger).map(|g| (m, g)));
            std::fs::write(out.join("ledger.json"), serde_json::to_vec_pretty(&ledger)?)?;
            let (map, layer) = made?;
            std::fs::write(out.join("map.json"), serde_json::to_vec(&map)?)?;
            std::fs::write(out.join("game.json"), serde_json::to_vec(&layer)?)?;
            eprintln!(
                "built {} in {:.1}s: {} streets, {} lots, {} buildings, {} barriers, {} trees, {} surfaces -> {}",
                map.meta.label,
                t.elapsed().as_secs_f64(),
                map.streets.len(),
                map.lots.len(),
                map.buildings.len(),
                map.barriers.len(),
                map.trees.len(),
                map.surfaces.len(),
                out.display()
            );
            Ok(())
        }
        "plan" => {
            let m: map::schema::Map = serde_json::from_slice(&std::fs::read(args.get(1).context("map.json")?)?)?;
            let window = match arg(&args, "--window") {
                Some(w) => {
                    let v: Vec<f64> = w.split(',').map(|x| x.trim().parse()).collect::<Result<_, _>>()?;
                    Some([v[0], v[1], v[2], v[3]])
                }
                None => None,
            };
            let k = arg(&args, "--px-per-m").map(|s| s.parse()).transpose()?;
            verify::plan::render(&m, std::path::Path::new(args.get(2).context("out.png")?), window, k)
        }
        "verify" => {
            let (place, out) = place_of(&args, &root)?;
            // --regime NAME: every build of the run withholds that regime's source families (defs/verify.toml)
            verify::heldout::run(place, &out, arg(&args, "--regime").as_deref())
        }
        "probe" => {
            // mapmaker probe <source id> <lat> <lon> [--half M]
            let id = args.get(1).context("source id")?;
            let lat: f64 = args.get(2).context("lat")?.parse()?;
            let lon: f64 = args.get(3).context("lon")?.parse()?;
            let bd: build::BuildDef = defs::load("build")?;
            let half = arg(&args, "--half").map(|s| s.parse()).transpose()?.unwrap_or(bd.half);
            // --sources DIR: draft manifests (with any they take rules from), not the live ones
            let dir = arg(&args, "--sources").map(PathBuf::from).unwrap_or_else(|| root.join("sources"));
            println!("{}", sources::probe(&dir, id, &map::proj::Proj::new(lat, lon), half)?);
            Ok(())
        }
        "places" => {
            print!("{}", map::places::table()?);
            Ok(())
        }
        "game" => {
            let dir = std::path::Path::new(args.get(1).context("map directory")?);
            let m: map::schema::Map = serde_json::from_slice(&std::fs::read(dir.join("map.json"))?)?;
            let mut ledger = Ledger::default();
            let layer = game::build(&m, &mut ledger)?;
            std::fs::write(dir.join("game.json"), serde_json::to_vec(&layer)?)?;
            std::fs::write(dir.join("game_ledger.json"), serde_json::to_vec_pretty(&ledger)?)?;
            eprintln!("game layer: {} homes, {} things, {} cars, {} dens, {} animals, {} kingdoms, {} notes", layer.homes.len(), layer.things.len(), layer.cars.len(), layer.dens.len(), layer.animals.len(), layer.kingdoms.len(), layer.notes.len());
            Ok(())
        }
        "game-check" => verify::game::run(std::path::Path::new(args.get(1).context("map directory")?)),
        "check" => verify::coherence::run(std::path::Path::new(args.get(1).context("map directory")?)),
        "photos" => verify::photos::run(std::path::Path::new(args.get(1).context("map directory")?)),
        "photos-pose" => {
            // the photo-only pose's accuracy on views of known pose: a built place's square, or a
            // development site's (--site ID), or every calibration site (--calibrate)
            let half = defs::load::<build::BuildDef>("build")?.half;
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
                let (place, out) = place_of(&args, &root)?;
                let (map, mut ledger) = build::build(place, Ledger::default(), &concepts::run);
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
        _ => bail!("usage: mapmaker places | probe <source id> <lat> <lon> [--half M] [--sources DIR] | check <map dir> | game <map dir> | game-check <map dir> | photos <map dir> | photos-pose <map dir> | photos-pose --site ID | photos-pose --calibrate | photos-sheet <map dir> --out DIR [--label NAME] | report <map dir> [--floorplans] | probe-map <map dir> X,Y [--radius M] | views <map dir> | report --determinism --place ID | build <lat> <lon> [--half M] [--out DIR] | build --address TEXT | build --place ID | build --site ID | verify --place ID [--regime NAME] | verify --site ID [--regime NAME] | plan <map.json> <out.png> [--window x0,y0,x1,y1] [--px-per-m K]"),
    }
}
