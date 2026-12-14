//! mapmaker: builds a street-level map of a place from data fetched by code.
//!
//! mapmaker build <lat> <lon> [--half M] [--out DIR] [--label TEXT]
//! mapmaker build --address "TEXT" [--half M] [--out DIR]
//! mapmaker build --place ID (a test place in defs/places.toml; out/ID)
//! mapmaker build --site ID (a development site in defs/site_list.toml; out/sites/ID)
//! mapmaker probe <source id> <lat> <lon> (one source alone at a point: what it gives)
//! mapmaker places (the test places as the table PLAN.md carries)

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
            verify::heldout::run(place, &out)
        }
        "probe" if args.get(1).map(|s| s.as_str()) == Some("--all") => {
            // mapmaker probe --all [--only PREFIX,PREFIX] [--blocked]: every source at its sample point
            let only: Vec<String> = arg(&args, "--only").map(|s| s.split(',').map(String::from).collect()).unwrap_or_default();
            let blocked = args.iter().any(|a| a == "--blocked");
            let dir = if blocked { root.join("sources").join("blocked") } else { root.join("sources") };
            let rows = sources::probe_all(&dir, &only)?;
            let out = root.join("out").join("probe");
            std::fs::create_dir_all(&out)?;
            let mut tsv = String::from("id\tsample\toutcome\tcount\tseconds\tnote\n");
            let mut tally: std::collections::BTreeMap<&str, usize> = Default::default();
            for r in &rows {
                *tally.entry(r.outcome).or_default() += 1;
                let sample = r.sample.map(|[a, b]| format!("{a},{b}")).unwrap_or_default();
                tsv += &format!("{}\t{sample}\t{}\t{}\t{:.1}\t{}\n", r.id, r.outcome, r.count, r.secs, r.note);
                if r.outcome != "answered" {
                    println!("{:<16} {} {}", r.outcome, r.id, r.note);
                }
            }
            let name = if blocked { "blocked.tsv" } else if only.is_empty() { "report.tsv" } else { "report_only.tsv" };
            std::fs::write(out.join(name), tsv)?;
            println!("{} sources: {tally:?}; report in {}", rows.len(), out.join(name).display());
            Ok(())
        }
        "probe" if args.get(1).map(|s| s.as_str()) == Some("--index") => {
            // mapmaker probe --index <manifest id>: each pinned layer of an arcgis_discover manifest at its own box centre
            let id = args.get(2).context("manifest id")?;
            let ms = sources::manifest::load_all(&root.join("sources"))?;
            let m = ms.iter().find(|m| &m.id == id).with_context(|| format!("no source {id}"))?;
            let rows = sources::arcgis::check_pinned(m, sources::probe::sample_half()?)?;
            let mut tsv = String::from("url\toutcome\tcount\tnote\n");
            let mut tally: std::collections::BTreeMap<&str, usize> = Default::default();
            for (u, o, n, note) in &rows {
                *tally.entry(o).or_default() += 1;
                tsv += &format!("{u}\t{o}\t{n}\t{note}\n");
            }
            let out = root.join("out").join("probe");
            std::fs::create_dir_all(&out)?;
            std::fs::write(out.join(format!("index_{id}.tsv")), tsv)?;
            println!("{id}: {} pinned layers: {tally:?}; report in {}", rows.len(), out.join(format!("index_{id}.tsv")).display());
            Ok(())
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
        "check" => verify::coherence::run(std::path::Path::new(args.get(1).context("map directory")?)),
        "photos" => verify::photos::run(std::path::Path::new(args.get(1).context("map directory")?), args.iter().any(|a| a == "--fitted")),
        _ => bail!("usage: mapmaker places | probe <source id> <lat> <lon> [--half M] [--sources DIR] | probe --all [--only PREFIX,..] [--blocked] | check <map dir> | photos <map dir> [--fitted] | build <lat> <lon> [--half M] [--out DIR] | build --address TEXT | build --place ID | build --site ID | verify --place ID | verify --site ID | plan <map.json> <out.png> [--window x0,y0,x1,y1] [--px-per-m K]"),
    }
}
