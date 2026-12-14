//! Lidar published as whole LAS/LAZ tiles (plain or zipped): found through an index of tile
//! footprints answering GeoJSON over a lon/lat box (OGC API Features, STAC, WFS, ArcGIS), or named by
//! their place on a fixed grid in the points' own coordinates and looked up in a listing of the
//! published files (an S3 listing, a directory page). Whole tiles over the place are downloaded once
//! to the cache (a national server refuses the thousands of range requests a box takes); the runner
//! script of the point tiles (`ept`) reads the points over the square from them, a chunk at a time,
//! and rasterizes them.

use super::ept::{box_in, rasterize, Grid};
use super::Got;
use crate::core::manifest::Manifest;
use crate::core::net;
use crate::core::proj::Proj;
use anyhow::{bail, Context, Result};
use rayon::prelude::*;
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
    /// read `x` and `y` (the tile's south-west corner) and `letters` (see `Letters`)
    Grid {
        /// tile width and height in the points' units
        size: [f64; 2],
        name: String,
        #[serde(default)]
        letters: Option<Letters>,
        /// where tiles are published, most wanted first: a tile is read from the first that lists it
        editions: Vec<Edition>,
    },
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
    /// the listed file that is the tile starts with `prefix` and ends with `suffix` (templates)
    prefix: String,
    suffix: String,
    /// the file's url (template; `key` is the listed name)
    url: String,
}

/// a template: `{v}` is the value `v`, `{v/1000}` its quotient by 1000 rounded down, `{v%100}`
/// the remainder, `{v:03}` zero-padded to 3 digits (in that order, each optional); filters after
/// `|`: `year` (the year of an epoch-milliseconds number or of an ISO date) and `after:X` (the
/// text after the last X). A value the template names that is missing is an error.
pub(crate) fn fill(t: &str, get: &dyn Fn(&str) -> Option<Value>) -> Result<String> {
    let mut out = String::new();
    let mut rest = t;
    while let Some(i) = rest.find('{') {
        out.push_str(&rest[..i]);
        let j = rest[i..].find('}').with_context(|| format!("unclosed {{ in {t}"))? + i;
        out.push_str(&field(&rest[i + 1..j], get).with_context(|| format!("template {t}"))?);
        rest = &rest[j + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

fn field(spec: &str, get: &dyn Fn(&str) -> Option<Value>) -> Result<String> {
    let mut filters = spec.split('|');
    let head = filters.next().unwrap_or("");
    let (head, pad) = match head.split_once(':') {
        Some((h, p)) => (h, Some(p.parse::<usize>().with_context(|| format!("width {p}"))?)),
        None => (head, None),
    };
    let (head, modulo) = match head.split_once('%') {
        Some((h, m)) => (h, Some(m.parse::<f64>().with_context(|| format!("modulus {m}"))?)),
        None => (head, None),
    };
    let (name, div) = match head.split_once('/') {
        Some((h, d)) => (h, Some(d.parse::<f64>().with_context(|| format!("divisor {d}"))?)),
        None => (head, None),
    };
    let v = get(name).with_context(|| format!("no value {name}"))?;
    let mut text = match &v {
        Value::String(s) => s.clone(),
        Value::Number(x) => x.to_string(),
        _ => bail!("{name} is {v}, not a value"),
    };
    if div.is_some() || modulo.is_some() {
        let mut x: f64 = text.parse().with_context(|| format!("{name} = {text} is not a number"))?;
        if let Some(d) = div {
            x = (x / d).floor();
        }
        if let Some(m) = modulo {
            x = x.rem_euclid(m);
        }
        text = format!("{x:.0}");
    }
    for f in filters {
        text = match f.split_once(':') {
            None if f == "year" => match text.parse::<f64>() {
                // epoch milliseconds: days since 1970-01-01 to a civil year (Hinnant's algorithm)
                Ok(ms) => civil_year((ms / 86_400_000.0).floor() as i64).to_string(),
                Err(_) => text.get(..4).with_context(|| format!("{name} = {text} has no year"))?.to_string(),
            },
            Some(("after", sep)) => text.rsplit(sep).next().unwrap_or("").to_string(),
            _ => bail!("unknown filter {f}"),
        };
    }
    if let Some(w) = pad {
        text = format!("{text:0>w$}");
    }
    Ok(text)
}

/// the proleptic Gregorian year of a day counted from 1970-01-01
fn civil_year(days: i64) -> i64 {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    yoe + era * 400 + if mp < 10 { 0 } else { 1 }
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

/// the lon/lat box of a GeoJSON geometry
fn geom_box(g: &Value) -> Option<[f64; 4]> {
    fn walk(v: &Value, b: &mut [f64; 4]) {
        match v.as_array() {
            Some(a) if a.len() >= 2 && a[0].is_number() => {
                let (x, y) = (a[0].as_f64().unwrap_or(f64::NAN), a[1].as_f64().unwrap_or(f64::NAN));
                *b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
            }
            Some(a) => a.iter().for_each(|c| walk(c, b)),
            None => {}
        }
    }
    let mut b = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
    walk(&g["coordinates"], &mut b);
    b[0].is_finite().then_some(b)
}

fn greater(a: &str, b: &str) -> bool {
    match (a.parse::<f64>(), b.parse::<f64>()) {
        (Ok(x), Ok(y)) => x > y,
        _ => a > b,
    }
}

/// one tile to read: its url, the zip member (empty: all), the edition it comes from
struct Tile {
    url: String,
    member: String,
    edition: String,
}

#[allow(clippy::too_many_arguments)]
fn from_features(cache: &std::path::Path, url: &str, max_pages: usize, key: &str, edition: &str, href: &Option<String>, asset_suffix: &Option<String>, member: &Option<String>, (s, w, n, e): (f64, f64, f64, f64)) -> Result<BTreeMap<String, Tile>> {
    let bx = |k: &str| -> Option<Value> {
        Some(match k {
            "s" => s.into(),
            "w" => w.into(),
            "n" => n.into(),
            "e" => e.into(),
            _ => return None,
        })
    };
    let mut next = Some(fill(url, &bx)?);
    let mut tiles: BTreeMap<String, Tile> = BTreeMap::new();
    let mut pages = 0;
    while let Some(q) = next.take() {
        if pages == max_pages {
            bail!("the tile index has more than {max_pages} pages over the place");
        }
        pages += 1;
        let (j, _) = net::cached_json(&cache.join(format!("index_{}.json", net::hash8(&q))), || net::get_json_named(&q))?;
        let feats = j["features"].as_array().with_context(|| format!("tile index answered without features: {}", net::excerpt(j.to_string().as_bytes())))?;
        for f in feats {
            // footprints that only touch the place hold none of it
            match geom_box(&f["geometry"]) {
                Some(b) if b[0] < e && b[2] > w && b[1] < n && b[3] > s => {}
                _ => continue,
            }
            let get = |k: &str| -> Option<Value> {
                if k == "id" {
                    return f.get("id").cloned();
                }
                f["properties"].get(k).filter(|v| !v.is_null()).cloned()
            };
            let k = fill(key, &get)?;
            let ed = fill(edition, &get)?;
            if tiles.get(&k).is_some_and(|t| !greater(&ed, &t.edition)) {
                continue;
            }
            let url = match (href, asset_suffix) {
                (Some(h), None) => fill(h, &get)?,
                (None, Some(sfx)) => {
                    let assets = f["assets"].as_object().context("index item has no assets")?;
                    let Some(h) = assets.values().filter_map(|a| a["href"].as_str()).find(|h| h.ends_with(sfx.as_str())) else { continue };
                    h.to_string()
                }
                _ => bail!("the tile index names one of href and asset_suffix"),
            };
            let member = member.as_ref().map(|m| fill(m, &get)).transpose()?.unwrap_or_default();
            tiles.insert(k, Tile { url, member, edition: ed });
        }
        if !feats.is_empty() {
            next = j["links"].as_array().and_then(|ls| ls.iter().find(|l| l["rel"] == "next")).and_then(|l| l["href"].as_str()).map(str::to_string);
        }
    }
    Ok(tiles)
}

fn from_grid(cache: &std::path::Path, size: [f64; 2], name: &str, lt: &Option<Letters>, editions: &[Edition], b: [f64; 4]) -> Result<(BTreeMap<String, Tile>, Vec<String>)> {
    let mut tiles = BTreeMap::new();
    let mut missing = vec![];
    let mut y = (b[1] / size[1]).floor() * size[1];
    while y < b[3] {
        let mut x = (b[0] / size[0]).floor() * size[0];
        while x < b[2] {
            let lets = lt.as_ref().map(|l| letters(l, x + size[0] / 2.0, y + size[1] / 2.0)).transpose()?;
            let at = |k: &str| -> Option<Value> {
                match k {
                    "x" => Some(x.into()),
                    "y" => Some(y.into()),
                    "letters" => lets.clone().map(Value::from),
                    _ => None,
                }
            };
            let nm = fill(name, &at)?;
            let named = |k: &str| if k == "name" { Some(Value::from(nm.clone())) } else { at(k) };
            let mut found = None;
            for ed in editions {
                let list = fill(&ed.list, &named)?;
                let (body, _) = net::cached_bytes(&cache.join(format!("list_{}.txt", net::hash8(&list))), || net::get(&list))?;
                let text = String::from_utf8_lossy(&body);
                let (pre, suf) = (fill(&ed.prefix, &named)?, fill(&ed.suffix, &named)?);
                let listed = text.split(ed.open.as_str()).skip(1).filter_map(|s| s.split(ed.close.as_str()).next()).filter(|k| k.starts_with(&pre) && k.ends_with(&suf)).max();
                if let Some(k) = listed {
                    let key = k.to_string();
                    let url = fill(&ed.url, &|v: &str| if v == "key" { Some(Value::from(key.clone())) } else { named(v) })?;
                    found = Some(Tile { url, member: String::new(), edition: ed.label.clone() });
                    break;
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
    let ll = proj.bbox(half);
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
        script: &p.script,
        python: &p.python,
        packages: &p.packages,
        bands: &p.bands,
        proj_dir,
    };
    let b = box_in(&grid, &p.crs, ll, &cache)?;
    let (tiles, missing) = match &p.tiles {
        Tiles::Features { url, max_pages, key, edition, href, asset_suffix, member } => (from_features(&cache, url, *max_pages, key, edition, href, asset_suffix, member, ll)?, vec![]),
        Tiles::Grid { size, name, letters, editions } => from_grid(&cache, *size, name, letters, editions, b)?,
    };
    if tiles.is_empty() {
        let why = if missing.is_empty() { "no lidar tile in the index covers the place".to_string() } else { format!("no lidar tile is published for {}", missing.join(", ")) };
        return Ok(Got::Nothing(why));
    }
    let got: Vec<Result<(PathBuf, bool)>> = tiles
        .values()
        .collect::<Vec<_>>()
        .par_iter()
        .map(|t| {
            let file = format!("{}_{}", net::hash8(&t.url), t.url.rsplit('/').next().unwrap_or(&t.url).split('?').next().unwrap_or(""));
            let path = cache.join("tiles").join(file);
            Ok((path.clone(), net::download(&t.url, &path)?))
        })
        .collect();
    let mut lines = vec![];
    let mut all_hit = true;
    for (g, t) in got.into_iter().zip(tiles.values()) {
        let (path, hit) = g?;
        all_hit &= hit;
        lines.push(format!("las\t{}\t{}\t{} {} {} {}", path.display(), t.member, b[0], b[1], b[2], b[3]));
    }
    let (r, hit) = rasterize(m, &grid, proj, ll, &lines, Some(p.crs.clone()), &cache)?;
    let mut note = format!("{} tiles ({})", tiles.len(), tiles.iter().map(|(k, t)| format!("{k} {}", t.edition)).collect::<Vec<_>>().join(", "));
    if !missing.is_empty() {
        note += &format!("; not published: {}", missing.join(", "));
    }
    Ok(Got::Raster(r, hit && all_hit, note))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn templates() {
        let get = |k: &str| -> Option<Value> {
            match k {
                "x" => Some(325_000.0.into()),
                "y" => Some(673_000.0.into()),
                "ms" => Some(1_609_459_200_000u64.into()),
                "id" => Some("swisssurface3d_2023_2600-1199".into()),
                _ => None,
            }
        };
        assert_eq!(fill("3dm_32_{x/1000}_{y/1000}_1_nw.laz", &get).unwrap(), "3dm_32_325_673_1_nw.laz");
        assert_eq!(fill("{x/1000%100:02}{y/1000%100:02}", &get).unwrap(), "2573");
        assert_eq!(fill("{ms|year}/{id|after:_}", &get).unwrap(), "2021/2600-1199");
        assert!(fill("{nothing}", &get).is_err());
    }

    #[test]
    fn lettered_squares() {
        // the Ordnance Survey national grid: 500 km and 100 km squares lettered A-Z without I, the
        // first 500 km square's north-west corner at (-1000 km, 2000 km) (OS, "A guide to
        // coordinate systems in Great Britain", section on the national grid)
        let l = Letters { alphabet: "ABCDEFGHJKLMNOPQRSTUVWXYZ".into(), origin: [-1_000_000.0, 2_000_000.0], sizes: vec![500_000.0, 100_000.0], per_side: 5 };
        assert_eq!(letters(&l, 325_500.0, 673_500.0).unwrap(), "NT");
        assert_eq!(letters(&l, 530_000.0, 180_000.0).unwrap(), "TQ");
        assert_eq!(letters(&l, 150_000.0, 30_000.0).unwrap(), "SW");
        assert_eq!(letters(&l, 450_000.0, 1_150_000.0).unwrap(), "HU");
    }
}
