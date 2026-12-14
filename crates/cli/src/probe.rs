//! mapmaker probe <source id> <lat> <lon> [--half M] [--sources DIR]: one source alone at a point,
//! summarised for writing and testing a manifest. (A first argument that is a built map's
//! directory goes to map_probe.rs instead.)

use crate::{arg, num, pos};
use anyhow::Result;
use map::defs;
use observe::build;
use std::path::{Path, PathBuf};

pub fn run(args: &[String], root: &Path) -> Result<()> {
    let id = pos(args, 1, "source id")?;
    let lat = num(args, 2, "lat")?;
    let lon = num(args, 3, "lon")?;
    let bd: build::BuildDef = defs::load("build")?;
    let half = arg(args, "--half").map(|s| s.parse()).transpose()?.unwrap_or(bd.half);
    // --sources DIR: draft manifests (with any they take rules from), not the live ones
    let dir = arg(args, "--sources").map(PathBuf::from).unwrap_or_else(|| root.join("sources"));
    println!("{}", sources::probe(&dir, id, &map::proj::Proj::new(lat, lon), half)?);
    Ok(())
}
