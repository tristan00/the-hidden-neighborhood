use anyhow::{Context, Result};
use serde::Deserialize;
use sources_core::tile_index::Tile;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Index {
    #[serde(rename = "source")]
    _source: serde::de::IgnoredAny,
    sheets: Vec<(String, i64, i64)>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Sheets {
    index: String,
    origin: [f64; 2],
    sheet: [f64; 2],
    split: usize,
    url: String,
    edition: String,
}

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
                let sub = format!("{:0width$}", i + (n - 1 - j) * n + 1);
                let id = format!("{name}_{sub}");
                out.insert(id, Tile { url: s.url.replace("{sheet}", name).replace("{sub}", &sub), member: String::new(), edition: s.edition.clone() });
            }
        }
    }
    Ok(out)
}
