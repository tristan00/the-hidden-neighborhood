//! mapmaker probe <source id> <lat> <lon> [--half M] [--sources DIR]: one source alone at a point,
//! summarised for writing and testing a manifest. (A first argument that is a built map's
//! directory goes to map_probe.rs instead.)

use crate::{arg, num, pos};
use anyhow::{Context, Result};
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

/// mapmaker probe --all [--only PREFIX,PREFIX] [--blocked]: every source at its sample point
pub fn all(args: &[String], root: &Path) -> Result<()> {
    let only: Vec<String> = arg(args, "--only").map(|s| s.split(',').map(String::from).collect()).unwrap_or_default();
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

/// mapmaker probe --index <manifest id>: each pinned layer of an arcgis_discover manifest at its own box centre
pub fn index(args: &[String], root: &Path) -> Result<()> {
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
