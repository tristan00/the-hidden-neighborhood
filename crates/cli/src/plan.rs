//! mapmaker plan <map.json> <out.png> [--window x0,y0,x1,y1] [--px-per-m K]: the top-down plan
//! (crates/verify/src/plan.rs).

use crate::{arg, pos};
use anyhow::{Context, Result};
use std::path::Path;

pub fn run(args: &[String]) -> Result<()> {
    let p = pos(args, 1, "map.json")?;
    let m: map::schema::Map = serde_json::from_slice(&std::fs::read(p).with_context(|| format!("reading {p}"))?)?;
    let window = match arg(args, "--window") {
        Some(w) => match w.split(',').map(|x| x.trim().parse()).collect::<Result<Vec<f64>, _>>()?[..] {
            [x0, y0, x1, y1] => Some([x0, y0, x1, y1]),
            _ => anyhow::bail!("--window is x0,y0,x1,y1"),
        },
        None => None,
    };
    let k = arg(args, "--px-per-m").map(|s| s.parse()).transpose()?;
    verify::plan::render(&m, Path::new(pos(args, 2, "out.png")?), window, k)
}
