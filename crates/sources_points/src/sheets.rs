//! Lidar tiles named by map sheet (las_tiles `Tiles::Sheets`): an index file lists each sheet's
//! name and its column and row on a grid of `sheet`-sized cells from `origin` in the points'
//! coordinates; each sheet is cut into `split` x `split` subtiles numbered from 1 row by row from the
//! north-west (the GeoTiles AHN subtiles, SRC7). The subtiles reaching the place's box are its tiles.

use anyhow::{Context, Result};
use serde::Deserialize;
use sources_core::tile_index::Tile;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Index {
    /// where the table was read
    #[allow(dead_code)]
    source: String,
    /// [name, column, row]
    sheets: Vec<(String, i64, i64)>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Sheets {
    /// the index file, under the defs root
    index: String,
    origin: [f64; 2],
    sheet: [f64; 2],
    split: usize,
    /// the subtile's url: {sheet} and {sub} (its number, zero-padded to the digits of split x split)
    url: String,
    edition: String,
}

/// the subtiles over the box [x0, y0, x1, y1] in the points' coordinates
pub(crate) fn tiles(s: &Sheets, b: [f64; 4]) -> Result<BTreeMap<String, Tile>> {
    let path = map::defs::root().join(&s.index);
    let idx: Index = serde_json::from_slice(&std::fs::read(&path).with_context(|| path.display().to_string())?)?;
    let n = s.split;
    let (sw, sh) = (s.sheet[0] / n as f64, s.sheet[1] / n as f64);
    let width = (n * n).to_string().len();
    let mut out = BTreeMap::new();
    for (name, col, row) in &idx.sheets {
        let (x, y) = (s.origin[0] + *col as f64 * s.sheet[0], s.origin[1] + *row as f64 * s.sheet[1]);
        if x > b[2] || x + s.sheet[0] < b[0] || y > b[3] || y + s.sheet[1] < b[1] {
            continue;
        }
        for i in 0..n {
            for j in 0..n {
                let (tx, ty) = (x + i as f64 * sw, y + j as f64 * sh);
                if tx > b[2] || tx + sw < b[0] || ty > b[3] || ty + sh < b[1] {
                    continue;
                }
                // numbered from 1 row by row from the north-west
                let sub = format!("{:0width$}", i + (n - 1 - j) * n + 1);
                let id = format!("{name}_{sub}");
                out.insert(id, Tile { url: s.url.replace("{sheet}", name).replace("{sub}", &sub), member: String::new(), edition: s.edition.clone() });
            }
        }
    }
    Ok(out)
}
