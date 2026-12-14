//! mapmaker build / verify: the place a command names, built (observe, fill, game) or checked
//! against held-out sources.

use crate::arg;
use anyhow::{Context, Result};
use map::{defs, ledger::Ledger};
use observe::{build, world::Place};
use std::path::{Path, PathBuf};

/// the place a command names (lat lon, or --address), with --half and --label, and its output folder
pub(crate) fn place_of(args: &[String], root: &Path) -> Result<(Place, PathBuf)> {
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

/// observe, fill and game; map.json, game.json and ledger.json in the output folder
pub fn build(args: &[String], root: &Path) -> Result<()> {
    let (place, out) = place_of(args, root)?;
    let t = std::time::Instant::now();
    let progress = Ledger { progress: args.iter().any(|a| a == "--progress"), ..Default::default() };
    let (map, mut ledger) = build::build(place, progress, &concepts::run);
    let made = map.and_then(|mut m| fill::run(&mut m, &mut ledger).map(|_| m)).and_then(|m| game::build(&m, &mut ledger).map(|g| (m, g)));
    std::fs::write(out.join("ledger.json"), serde_json::to_vec_pretty(&ledger)?)?;
    let (map, layer) = made?;
    let faults = map::integrity::check(&map);
    anyhow::ensure!(faults.is_empty(), "the map fails its integrity check and is not written:\n{}", faults.join("\n"));
    let bytes = serde_json::to_vec(&map)?;
    std::fs::write(out.join("map.json"), &bytes)?;
    std::fs::write(out.join("game.json"), serde_json::to_vec(&layer)?)?;
    // the written map's content hash and counts (SRC184): two builds that agree hash alike
    let o = &mut ledger.output;
    o.insert("map_hash".into(), serde_json::json!(sources::hash_bytes(&bytes)));
    for (k, n) in [("streets", map.streets.len()), ("lots", map.lots.len()), ("buildings", map.buildings.len()), ("barriers", map.barriers.len()), ("trees", map.trees.len()), ("surfaces", map.surfaces.len()), ("props", map.props.len()), ("shrubs", map.shrubs.len())] {
        o.insert(k.into(), serde_json::json!(n));
    }
    std::fs::write(out.join("ledger.json"), serde_json::to_vec_pretty(&ledger)?)?;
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

pub fn verify(args: &[String], root: &Path) -> Result<()> {
    let (place, out) = place_of(args, root)?;
    // --regime NAME: every build of the run withholds that regime's source families (defs/verify.toml)
    verify::heldout::run(place, &out, arg(args, "--regime").as_deref())
}
