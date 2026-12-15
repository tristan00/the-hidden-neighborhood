//! Lidar published as whole LAS/LAZ tiles (plain or zipped): found through an index of tile
//! footprints answering GeoJSON over a lon/lat box (OGC API Features, STAC, WFS, ArcGIS), or named by
//! their place on a fixed grid in the points' own coordinates and looked up in a listing of the
//! published files (an S3 listing, a directory page). Whole tiles over the place are downloaded once
//! to the cache (a national server refuses the thousands of range requests a box takes); the runner
//! script of the point tiles (`ept`) reads the points over the square from them, a chunk at a time,
//! and rasterizes them.

use super::ept::{box_in, rasterize, Grid};
use sources_core::tile_index::{from_features, Tile};
use sources_core::template::fill;
use sources_core::Got;
use sources_core::manifest::Manifest;
use sources_core::net;
use map::proj::Proj;
use anyhow::{Context, Result};
use sources_core::net::NetMap;
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    /// how the tiles over the place are found
    tiles: Tiles,
    /// the points' coordinate system (an EPSG code or WKT)
    crs: String,
    /// PROJ grid files (urls) the transformation from `crs` needs to be exact; downloaded once
    #[serde(default)]
    grids: Vec<String>,
    cell: f64,
    fill: f64,
    ground: Vec<u8>,
    noise: Vec<u8>,
    above: f64,
    low_min: f64,
    mid: [f64; 2],
    /// edges (m over the ground) of the vertical return profile bands (prof0..)
    #[serde(default)]
    profile: Vec<f64>,
    /// classification codes of vegetation returns (ASPRS LAS 1.4: 3, 4, 5 low, medium, high vegetation)
    #[serde(default)]
    vegetation: Vec<u8>,
    /// a provider's own or synthetic classes read as standard ones: [from, to] (SRC9)
    #[serde(default)]
    remap: Vec<[u8; 2]>,
    script: String,
    python: String,
    packages: Vec<(String, String)>,
    bands: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, tag = "kind", rename_all = "snake_case")]
enum Tiles {
    /// GeoJSON tile footprints over a lon/lat box: `url` with {s} {w} {n} {e}, followed through
    /// `rel: next` links for at most `max_pages` pages. Templates (see `fill`) read the footprint's
    /// properties (and `id`).
    Features {
        url: String,
        max_pages: usize,
        /// a tile's identity: editions of one tile share it
        key: String,
        /// orders the editions of a tile: the greatest is read (numbers compare as numbers)
        edition: String,
        /// the tile file's url
        #[serde(default)]
        href: Option<String>,
        /// instead of `href`: the url of the item's asset whose href ends with this (STAC)
        #[serde(default)]
        asset_suffix: Option<String>,
        /// for a zipped tile: the member to read (absent: every .las/.laz member)
        #[serde(default)]
        member: Option<String>,
    },
    /// tiles named by their place on a grid (origin 0, 0) in the points' coordinates; templates
    /// read `x`, `y` (south-west corner), `x1`, `y1` (north-east corner), `letters` (see `Letters`)
    /// and `sheet` (when `sheet_boxes` names a table of `[name, minx, miny, maxx, maxy]` boxes)
    Grid {
        /// tile width and height in the points' units
        size: [f64; 2],
        name: String,
        #[serde(default)]
        letters: Option<Letters>,
        #[serde(default)]
        sheet_boxes: Option<String>,
        /// where tiles are published, most wanted first: a tile is read from the first that lists it
        editions: Vec<Edition>,
    },
    /// subtiles of map sheets listed in an index file (sheets.rs)
    Sheets(crate::sheets::Sheets),
}

/// lettered squares of a grid: level i cuts the plane into squares of `sizes[i]`, lettered from
/// `alphabet` row by row from the north-west, `per_side` to a side, counted from `origin`
/// (west, north); `{letters}` is one letter per level for the square holding the tile's centre
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Letters {
    alphabet: String,
    origin: [f64; 2],
    sizes: Vec<f64>,
    per_side: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Edition {
    label: String,
    /// a listing of published files (template; `name` is the tile's name)
    list: String,
    /// a file name in the listing sits between these
    open: String,
    close: String,
    /// the listed file that is the tile starts with `prefix`, ends with `suffix` and (if non-empty) contains `contains` (templates)
    prefix: String,
    suffix: String,
    #[serde(default)]
    contains: String,
    /// the file's url (template; `key` is the listed name)
    url: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SheetBoxes {
    #[allow(dead_code)]
    source: String,
    boxes: Vec<(String, f64, f64, f64, f64)>,
}


fn letters(l: &Letters, x: f64, y: f64) -> Result<String> {
    let a: Vec<char> = l.alphabet.chars().collect();
    let mut out = String::new();
    for (i, &size) in l.sizes.iter().enumerate() {
        let col = ((x - l.origin[0]) / size).floor() as i64;
        let row = ((l.origin[1] - y) / size).floor() as i64;
        let (col, row) = if i == 0 { (col, row) } else { (col.rem_euclid(l.per_side as i64), row.rem_euclid(l.per_side as i64)) };
        let k = row * l.per_side as i64 + col;
        let c = usize::try_from(k).ok().and_then(|k| a.get(k)).with_context(|| format!("{x} {y} lies outside the lettered grid"))?;
        out.push(*c);
    }
    Ok(out)
}

fn from_grid(cache: &std::path::Path, size: [f64; 2], name: &str, lt: &Option<Letters>, sheet_boxes: &Option<String>, editions: &[Edition], b: [f64; 4]) -> Result<(BTreeMap<String, Tile>, Vec<String>)> {
    let boxes: Option<Vec<(String, f64, f64, f64, f64)>> = match sheet_boxes {
        Some(rel) => {
            let path = map::defs::root().join(rel);
            let sb: SheetBoxes = serde_json::from_slice(&std::fs::read(&path).with_context(|| path.display().to_string())?)?;
            Some(sb.boxes)
        }
        None => None,
    };
    let mut tiles = BTreeMap::new();
    let mut missing = vec![];
    let mut y = (b[1] / size[1]).floor() * size[1];
    while y < b[3] {
        let mut x = (b[0] / size[0]).floor() * size[0];
        while x < b[2] {
            let (x1, y1) = (x + size[0], y + size[1]);
            let lets = lt.as_ref().map(|l| letters(l, x + size[0] / 2.0, y + size[1] / 2.0)).transpose()?;
            let sheets: Vec<Option<String>> = match &boxes {
                Some(bs) => bs.iter().filter(|(_, x0, y0, bx1, by1)| *bx1 >= x && *x0 <= x1 && *by1 >= y && *y0 <= y1).map(|(s, ..)| Some(s.clone())).collect(),
                None => vec![None],
            };
            let at = |sheet: &Option<String>, k: &str| -> Option<Value> {
                match k {
                    "x" => Some(x.into()),
                    "y" => Some(y.into()),
                    "x1" => Some(x1.into()),
                    "y1" => Some(y1.into()),
                    "letters" => lets.clone().map(Value::from),
                    "sheet" => sheet.clone().map(Value::from),
                    _ => None,
                }
            };
            let nm = fill(name, &|k| at(&None, k))?;
            let mut found = None;
            'ed: for ed in editions {
                for sh in &sheets {
                    let named = |k: &str| if k == "name" { Some(Value::from(nm.clone())) } else { at(sh, k) };
                    let list = fill(&ed.list, &named)?;
                    let (body, _) = net::cached_page(&cache.join(format!("list_{}.txt", net::hash8(&list))), || net::get(&list))?;
                    let text = String::from_utf8_lossy(&body);
                    let (pre, suf, mid) = (fill(&ed.prefix, &named)?, fill(&ed.suffix, &named)?, fill(&ed.contains, &named)?);
                    let listed = text
                        .split(ed.open.as_str())
                        .skip(1)
                        .filter_map(|s| s.split(ed.close.as_str()).next())
                        .filter(|k| k.starts_with(&pre) && k.ends_with(&suf) && (mid.is_empty() || k.contains(&mid)))
                        .max();
                    if let Some(k) = listed {
                        let key = k.to_string();
                        let url = fill(&ed.url, &|v: &str| if v == "key" { Some(Value::from(key.clone())) } else { named(v) })?;
                        found = Some(Tile { url, member: String::new(), edition: ed.label.clone() });
                        break 'ed;
                    }
                }
            }
            match found {
                Some(t) => {
                    tiles.insert(nm, t);
                }
                None => missing.push(nm),
            }
            x += size[0];
        }
        y += size[1];
    }
    Ok((tiles, missing))
}

pub fn fetch(m: &Manifest, proj: &Proj, half: f64) -> Result<Got> {
    let p: Params = serde_json::from_value(m.params.clone()).with_context(|| format!("{} params", m.id))?;
    let ll = proj.bbox(half + crate::buffer_m()?);
    let cache = net::cache_root().join(&m.id);
    let mut proj_dir = None;
    for g in &p.grids {
        let dir = cache.join("proj");
        net::download(g, &dir.join(g.rsplit('/').next().unwrap_or(g)))?;
        proj_dir = Some(dir.display().to_string());
    }
    let grid = Grid {
        cell: p.cell,
        fill: p.fill,
        ground: &p.ground,
        noise: &p.noise,
        above: p.above,
        low_min: p.low_min,
        mid: p.mid,
        profile: &p.profile,
        vegetation: &p.vegetation,
        remap: &p.remap,
        script: &p.script,
        python: &p.python,
        packages: &p.packages,
        bands: &p.bands,
        proj_dir,
    };
    let b = box_in(&grid, &p.crs, ll, &cache)?;
    let (tiles, missing) = match &p.tiles {
        Tiles::Features { url, max_pages, key, edition, href, asset_suffix, member } => (from_features(&cache, url, *max_pages, key, edition, href, asset_suffix, member, ll)?, vec![]),
        Tiles::Grid { size, name, letters, sheet_boxes, editions } => from_grid(&cache, *size, name, letters, sheet_boxes, editions, b)?,
        Tiles::Sheets(s) => (crate::sheets::tiles(s, b)?, vec![]),
    };
    if tiles.is_empty() {
        let why = if missing.is_empty() { "no lidar tile in the index covers the place".to_string() } else { format!("no lidar tile is published for {}", missing.join(", ")) };
        return Ok(Got::Nothing(why));
    }
    let got: Vec<Result<(PathBuf, bool)>> = tiles
        .values()
        .collect::<Vec<_>>()
        .net_map(|t| {
            let file = format!("{}_{}", net::hash8(&t.url), t.url.rsplit('/').next().unwrap_or(&t.url).split('?').next().unwrap_or(""));
            let path = cache.join("tiles").join(file);
            Ok((path.clone(), net::download(&t.url, &path)?))
        });
    let mut lines = vec![];
    let mut all_hit = true;
    for (g, t) in got.into_iter().zip(tiles.values()) {
        let (path, hit) = g?;
        all_hit &= hit;
        lines.push(format!("las\t{}\t{}\t{} {} {} {}", path.display(), t.member, b[0], b[1], b[2], b[3]));
    }
    let (r, hit, cloud) = rasterize(m, &grid, proj, ll, &lines, Some(p.crs.clone()), &cache)?;
    let mut note = format!("{} tiles ({})", tiles.len(), tiles.iter().map(|(k, t)| format!("{k} {}", t.edition)).collect::<Vec<_>>().join(", "));
    if !missing.is_empty() {
        note += &format!("; not published: {}", missing.join(", "));
    }
    Ok(Got::Raster(r, hit && all_hit, super::ept::with_cloud(note, &cloud)))
}
