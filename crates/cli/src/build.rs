use crate::arg;
use anyhow::{Context, Result};
use map::{defs, ledger::Ledger};
use observe::{build, world::Place};
use std::path::{Path, PathBuf};

pub(crate) fn place_of(args: &[String], root: &Path) -> Result<(Place, PathBuf)> {
    let bd: build::BuildDef = defs::load("build")?;
    let half = arg(args, "--half").map(|s| s.parse()).transpose()?.unwrap_or(bd.half);
    let named = match (arg(args, "--place"), arg(args, "--site")) {
        (Some(id), _) => Some(map::places::get(&id).map(|p| (p.lat, p.lon, format!("{}, {}, {}", p.name, p.city, p.country), PathBuf::from(&p.id)))?),
        (None, Some(id)) => Some(map::places::site(&id).map(|p| (p.lat, p.lon, format!("{} ({}), {}, {}", p.id, p.kind, p.region, p.country), PathBuf::from("sites").join(&p.id)))?),
        (None, None) => None,
    };
    let (lat, lon, label) = match (&named, arg(args, "--address")) {
        (Some((lat, lon, label, _)), _) => (*lat, *lon, label.clone()),
        (None, Some(a)) => {
            let hit = sources::address::resolve(&a)?;
            anyhow::ensure!(hit.precision != sources::geocode::Precision::Street,
                "House number not verified. {} ({:.6}, {:.6}). Specify a more precise address or use coordinates.", hit.label, hit.lat, hit.lon);
            (hit.lat, hit.lon, hit.label)
        }
        (None, None) => {
            let lat: f64 = args.get(1).context("lat")?.parse()?;
            let lon: f64 = args.get(2).context("lon")?.parse()?;
            (lat, lon, format!("{lat:.5},{lon:.5}"))
        }
    };
    let label = match arg(args, "--label") {
        Some(custom) => format!("Custom pin ({lat:.6}, {lon:.6}) - {custom}"),
        None => label,
    };
    let folder = match &named {
        Some((.., f)) => f.clone(),
        None => PathBuf::from(format!("{lat:.4}_{lon:.4}_{half:.0}")),
    };
    let out = PathBuf::from(arg(args, "--out").unwrap_or_else(|| root.join("out").join(folder).to_string_lossy().into()));
    std::fs::create_dir_all(&out)?;
    Ok((Place { lat, lon, half, label }, out))
}

pub fn build(args: &[String], _root: &Path) -> Result<()> {
    let (place, out) = place_of(args, _root)?;
    let mode = if args.iter().any(|a| a == "--if-stale") { build::BuildMode::IfStale } else { build::BuildMode::Always };
    let mut progress = Ledger::default();
    progress.progress = args.iter().any(|a| a == "--progress");
    let stats = build::run_pipeline(place, &out, progress, mode, &concepts::run, &fill::complete, &game::build)?;
    eprintln!(
        "{} {} in {:.1}s: {} streets, {} lots, {} buildings, {} barriers, {} trees, {} surfaces -> {}",
        if stats.cached { "up-to-date" } else { "built" },
        stats.label,
        stats.elapsed_s,
        stats.streets,
        stats.lots,
        stats.buildings,
        stats.barriers,
        stats.trees,
        stats.surfaces,
        out.display()
    );
    Ok(())
}

pub fn verify(args: &[String], root: &Path) -> Result<()> {
    let (place, out) = place_of(args, root)?;
    verify::heldout::run(place, &out, arg(args, "--regime").as_deref())
}

pub fn stage1(args: &[String], root: &Path) -> Result<()> {
    let (place, out) = place_of(args, root)?;
    let with_holdout = !args.iter().any(|a| a == "--no-holdout");
    let _ = verify::stage1::run(place, &out, arg(args, "--regime").as_deref(), with_holdout)?;
    Ok(())
}
