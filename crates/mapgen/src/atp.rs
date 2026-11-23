//! AllThePlaces (<https://www.alltheplaces.xyz/>): chain-store points scraped weekly from brand store locators.
//!
//! The run's PMTiles archive (one `alltheplaces` point layer, about 6 GB) is read with HTTP range requests:
//! the 127-byte header and the root directory (one request), the leaf directory that indexes the square's tiles,
//! then the tiles at the archive's top zoom (15) that touch the square. Tiles are Mapbox Vector Tiles, decoded
//! here (a minimal protobuf reader: layers, keys, values, point features). Only points inside the square are kept.
//!
//! * [`fetch`] / [`fetch_cached`]: the points of a box. `runs/latest.json` is cached for a day; every byte range
//!   is cached under `<cache_dir>/atp/<run id>/` (a run never changes, so ranges are reused until the next run).
//! * [`save_fixture`] / [`load_fixture`]: the compact file `atp_<s>_<w>_<n>_<e>.json` (a JSON array, sorted) and a
//!   `.txt` note with the run and the licence.
//!
//! The data is CC-0 (see [`LICENCE`]); the spiders are MIT.

use crate::json::{self, Json};
use crate::net;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

pub const LATEST_URL: &str = "https://data.alltheplaces.xyz/runs/latest.json";
/// As stated on <https://www.alltheplaces.xyz/> ("License").
pub const LICENCE: &str = "AllThePlaces data: released under Creative Commons' CC-0 waiver (https://www.alltheplaces.xyz/); spider software MIT";
/// `runs/latest.json` is refreshed when the cached copy is older than this.
pub const LATEST_MAX_AGE: Duration = Duration::from_secs(24 * 3600);
/// Tag keys tried, in order, for [`BrandPoint::category`].
pub const CATEGORY_KEYS: &[&str] = &["shop", "amenity", "healthcare", "office", "leisure", "tourism", "craft", "emergency", "man_made"];

/// One chain store (or other branded place).
#[derive(Clone, Debug, PartialEq)]
pub struct BrandPoint {
    pub lat: f64,
    pub lon: f64,
    pub brand: String,
    pub brand_wikidata: String,
    pub name: String,
    /// OSM-style `key=value`, e.g. `shop=supermarket`, `amenity=fast_food`; empty when the spider gives none.
    pub category: String,
    /// OSM `opening_hours` syntax; empty when the spider gives none.
    pub opening_hours: String,
    /// `atp:<spider>`.
    pub source: String,
}

// ------------------------------------------------------------------------------------------------ the run

/// One weekly run, from `runs/latest.json`.
#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    pub run_id: String,
    pub pmtiles_url: String,
    pub start_time: String,
    pub end_time: String,
}

pub fn parse_latest(text: &str) -> Result<Run, String> {
    let j = json::parse(text)?;
    let s = |k: &str| j.get(k).and_then(Json::as_str).unwrap_or("").to_string();
    let run = Run { run_id: s("run_id"), pmtiles_url: s("pmtiles_url"), start_time: s("start_time"), end_time: s("end_time") };
    if run.run_id.is_empty() || run.pmtiles_url.is_empty() {
        return Err("runs/latest.json: no run_id or pmtiles_url".into());
    }
    // The run id names a cache directory.
    if !run.run_id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
        return Err(format!("runs/latest.json: odd run id {:?}", run.run_id));
    }
    Ok(run)
}

/// The latest run: `<cache_dir>/atp/latest.json` while it is less than a day old, else fetched again (the stale
/// copy is used when the fetch fails).
pub fn latest_run(cache_dir: &Path) -> Result<Run, String> {
    let path = cache_dir.join("atp").join("latest.json");
    let fresh = std::fs::metadata(&path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| SystemTime::now().duration_since(t).ok())
        .is_some_and(|age| age < LATEST_MAX_AGE);
    if !fresh {
        match net::get_retry(LATEST_URL, 30, 3) {
            Ok(b) => {
                let text = String::from_utf8(b).map_err(|e| e.to_string())?;
                let run = parse_latest(&text)?;
                std::fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
                std::fs::write(&path, &text).map_err(|e| e.to_string())?;
                return Ok(run);
            }
            Err(e) if !path.exists() => return Err(e),
            Err(e) => eprintln!("mapgen: AllThePlaces runs/latest.json: {e}; using the cached copy"),
        }
    }
    parse_latest(&std::fs::read_to_string(&path).map_err(|e| e.to_string())?)
}

// ------------------------------------------------------------------------------------------------ varints, gzip

/// A protobuf / PMTiles unsigned varint at `b[*i..]`.
pub fn read_varint(b: &[u8], i: &mut usize) -> Result<u64, String> {
    let mut v = 0u64;
    for shift in (0..64).step_by(7) {
        let byte = *b.get(*i).ok_or("varint: truncated")?;
        *i += 1;
        v |= ((byte & 0x7f) as u64) << shift;
        if byte < 0x80 {
            return Ok(v);
        }
    }
    Err("varint: too long".into())
}

fn zigzag(v: u64) -> i64 {
    ((v >> 1) as i64) ^ -((v & 1) as i64)
}

/// Inflate a gzip member (RFC 1952). The CRC is not checked.
pub fn gunzip(b: &[u8]) -> Result<Vec<u8>, String> {
    if b.len() < 18 || b[0] != 0x1f || b[1] != 0x8b || b[2] != 8 {
        return Err("gzip: bad header".into());
    }
    let flags = b[3];
    let mut i = 10;
    if flags & 4 != 0 {
        let xlen = *b.get(i).ok_or("gzip: truncated")? as usize | (*b.get(i + 1).ok_or("gzip: truncated")? as usize) << 8;
        i += 2 + xlen;
    }
    for bit in [8u8, 16] {
        if flags & bit != 0 {
            while *b.get(i).ok_or("gzip: truncated")? != 0 {
                i += 1;
            }
            i += 1;
        }
    }
    if flags & 2 != 0 {
        i += 2;
    }
    let body = b.get(i..).ok_or("gzip: truncated")?;
    miniz_oxide::inflate::decompress_to_vec_with_limit(body, 256 << 20).map_err(|e| format!("gzip: {e:?}"))
}

/// Undo a PMTiles compression (1 none, 2 gzip; 0 "unknown" is sniffed).
pub fn decompress(b: &[u8], compression: u8) -> Result<Vec<u8>, String> {
    match compression {
        1 => Ok(b.to_vec()),
        2 => gunzip(b),
        0 if b.starts_with(&[0x1f, 0x8b]) => gunzip(b),
        0 => Ok(b.to_vec()),
        3 => Err("PMTiles: brotli compression is not supported".into()),
        4 => Err("PMTiles: zstd compression is not supported".into()),
        c => Err(format!("PMTiles: unknown compression {c}")),
    }
}

// ------------------------------------------------------------------------------------------------ PMTiles v3

/// The fixed 127-byte PMTiles v3 header.
#[derive(Clone, Debug, PartialEq)]
pub struct Header {
    pub root_offset: u64,
    pub root_length: u64,
    pub metadata_offset: u64,
    pub metadata_length: u64,
    pub leaf_offset: u64,
    pub leaf_length: u64,
    pub data_offset: u64,
    pub data_length: u64,
    pub addressed_tiles: u64,
    pub tile_entries: u64,
    pub tile_contents: u64,
    pub clustered: bool,
    pub internal_compression: u8,
    pub tile_compression: u8,
    /// 1 = MVT.
    pub tile_type: u8,
    pub min_zoom: u8,
    pub max_zoom: u8,
    /// (west, south, east, north) in degrees.
    pub bounds: (f64, f64, f64, f64),
}

pub const HEADER_LEN: usize = 127;
/// The spec keeps header + root directory within the first 16 KiB, so one request reads both.
pub const FIRST_READ: u64 = 16384;

pub fn parse_header(b: &[u8]) -> Result<Header, String> {
    if b.len() < HEADER_LEN || &b[..7] != b"PMTiles" {
        return Err("PMTiles: bad magic".into());
    }
    if b[7] != 3 {
        return Err(format!("PMTiles: version {} (only 3 is read)", b[7]));
    }
    let u = |k: usize| u64::from_le_bytes(b[8 + 8 * k..16 + 8 * k].try_into().unwrap());
    let e7 = |o: usize| i32::from_le_bytes(b[o..o + 4].try_into().unwrap()) as f64 / 1e7;
    Ok(Header {
        root_offset: u(0),
        root_length: u(1),
        metadata_offset: u(2),
        metadata_length: u(3),
        leaf_offset: u(4),
        leaf_length: u(5),
        data_offset: u(6),
        data_length: u(7),
        addressed_tiles: u(8),
        tile_entries: u(9),
        tile_contents: u(10),
        clustered: b[96] == 1,
        internal_compression: b[97],
        tile_compression: b[98],
        tile_type: b[99],
        min_zoom: b[100],
        max_zoom: b[101],
        bounds: (e7(102), e7(106), e7(110), e7(114)),
    })
}

/// A directory entry: a run of `run_length` tiles sharing one blob, or (`run_length` 0) a leaf directory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    pub tile_id: u64,
    pub offset: u64,
    pub length: u64,
    pub run_length: u64,
}

/// Decode a (decompressed) directory: count, then tile-id deltas, run lengths, lengths and offsets as varint
/// columns. Offset 0 after the first entry means "right after the previous entry"; others are stored plus one.
pub fn decode_directory(b: &[u8]) -> Result<Vec<Entry>, String> {
    let mut i = 0;
    let n = read_varint(b, &mut i)? as usize;
    if n > b.len() {
        return Err("PMTiles directory: bad entry count".into());
    }
    let mut e = vec![Entry { tile_id: 0, offset: 0, length: 0, run_length: 0 }; n];
    let mut last = 0u64;
    for x in e.iter_mut() {
        last += read_varint(b, &mut i)?;
        x.tile_id = last;
    }
    for x in e.iter_mut() {
        x.run_length = read_varint(b, &mut i)?;
    }
    for x in e.iter_mut() {
        x.length = read_varint(b, &mut i)?;
    }
    for k in 0..n {
        let v = read_varint(b, &mut i)?;
        e[k].offset = if v == 0 && k > 0 { e[k - 1].offset + e[k - 1].length } else { v.checked_sub(1).ok_or("PMTiles directory: bad offset")? };
    }
    Ok(e)
}

/// The entry that holds `tile_id`: the tile run that covers it, or the leaf directory to look in next.
pub fn find_entry(entries: &[Entry], tile_id: u64) -> Option<Entry> {
    let k = entries.partition_point(|e| e.tile_id <= tile_id);
    let e = *entries.get(k.checked_sub(1)?)?;
    if e.run_length == 0 || tile_id - e.tile_id < e.run_length {
        Some(e)
    } else {
        None
    }
}

/// PMTiles tile id: the tiles of all lower zooms, then the Hilbert-curve index of (x, y) at zoom z.
pub fn zxy_to_tile_id(z: u8, x: u64, y: u64) -> u64 {
    let acc = ((1u64 << (2 * z as u32)) - 1) / 3;
    let n = 1u64 << z;
    let (mut x, mut y) = (x, y);
    let mut d = 0u64;
    let mut s = n / 2;
    while s > 0 {
        let rx = u64::from(x & s > 0);
        let ry = u64::from(y & s > 0);
        d += s * s * ((3 * rx) ^ ry);
        if ry == 0 {
            if rx == 1 {
                x = n - 1 - x;
                y = n - 1 - y;
            }
            std::mem::swap(&mut x, &mut y);
        }
        s /= 2;
    }
    acc + d
}

/// Web-Mercator tile coordinates (fractional) of a point at zoom z.
pub fn tile_xy(lat: f64, lon: f64, z: u8) -> (f64, f64) {
    let n = (1u64 << z) as f64;
    let x = (lon + 180.0) / 360.0 * n;
    let y = (1.0 - lat.to_radians().tan().asinh() / std::f64::consts::PI) / 2.0 * n;
    (x, y)
}

/// Inverse of [`tile_xy`]: (lat, lon).
pub fn tile_latlon(x: f64, y: f64, z: u8) -> (f64, f64) {
    let n = (1u64 << z) as f64;
    let lon = x / n * 360.0 - 180.0;
    let lat = (std::f64::consts::PI * (1.0 - 2.0 * y / n)).sinh().atan().to_degrees();
    (lat, lon)
}

/// The tiles (x, y) at zoom z that touch the box (south, west, north, east), row by row.
pub fn tiles_covering((s, w, n, e): (f64, f64, f64, f64), z: u8) -> Vec<(u64, u64)> {
    let (x0, y0) = tile_xy(n, w, z);
    let (x1, y1) = tile_xy(s, e, z);
    let max = (1u64 << z) - 1;
    let c = |v: f64| (v.floor().max(0.0) as u64).min(max);
    let mut out = Vec::new();
    for y in c(y0)..=c(y1) {
        for x in c(x0)..=c(x1) {
            out.push((x, y));
        }
    }
    out
}

// ------------------------------------------------------------------------------------------------ MVT

/// A vector-tile property value.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Str(String),
    F64(f64),
    I64(i64),
    U64(u64),
    Bool(bool),
}

impl Value {
    pub fn text(&self) -> String {
        match self {
            Value::Str(s) => s.clone(),
            Value::F64(v) => format!("{v}"),
            Value::I64(v) => v.to_string(),
            Value::U64(v) => v.to_string(),
            Value::Bool(v) => if *v { "yes" } else { "no" }.to_string(),
        }
    }
}

/// A feature: its properties and, for point features (type 1), its points in tile units (y down).
#[derive(Clone, Debug, PartialEq)]
pub struct Feature {
    pub id: u64,
    pub geom_type: u32,
    pub props: Vec<(String, Value)>,
    pub points: Vec<(i64, i64)>,
    /// For polygon features (type 3): the rings in tile units (y down), outer rings clockwise in tile space.
    pub rings: Vec<Vec<(i64, i64)>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
    pub name: String,
    pub extent: u32,
    pub features: Vec<Feature>,
}

/// Minimal protobuf reader.
struct Pb<'a> {
    b: &'a [u8],
    i: usize,
}

impl<'a> Pb<'a> {
    fn new(b: &'a [u8]) -> Self {
        Pb { b, i: 0 }
    }
    fn varint(&mut self) -> Result<u64, String> {
        read_varint(self.b, &mut self.i)
    }
    /// (field number, wire type), or None at the end.
    fn key(&mut self) -> Result<Option<(u64, u8)>, String> {
        if self.i >= self.b.len() {
            return Ok(None);
        }
        let k = self.varint()?;
        Ok(Some((k >> 3, (k & 7) as u8)))
    }
    fn fixed(&mut self, n: usize) -> Result<&'a [u8], String> {
        let s = self.b.get(self.i..self.i + n).ok_or("protobuf: truncated")?;
        self.i += n;
        Ok(s)
    }
    fn bytes(&mut self) -> Result<&'a [u8], String> {
        let n = self.varint()? as usize;
        self.fixed(n)
    }
    fn skip(&mut self, wire: u8) -> Result<(), String> {
        match wire {
            0 => self.varint().map(|_| ()),
            1 => self.fixed(8).map(|_| ()),
            2 => self.bytes().map(|_| ()),
            5 => self.fixed(4).map(|_| ()),
            w => Err(format!("protobuf: wire type {w}")),
        }
    }
    /// A packed (or, for wire type 0, single) repeated varint field.
    fn packed(&mut self, wire: u8, out: &mut Vec<u64>) -> Result<(), String> {
        if wire == 0 {
            out.push(self.varint()?);
            return Ok(());
        }
        let b = self.bytes()?;
        let mut i = 0;
        while i < b.len() {
            out.push(read_varint(b, &mut i)?);
        }
        Ok(())
    }
}

fn str_of(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

fn decode_value(b: &[u8]) -> Result<Value, String> {
    let mut p = Pb::new(b);
    let mut v = Value::Str(String::new());
    while let Some((f, w)) = p.key()? {
        v = match (f, w) {
            (1, 2) => Value::Str(str_of(p.bytes()?)),
            (2, 5) => Value::F64(f32::from_le_bytes(p.fixed(4)?.try_into().unwrap()) as f64),
            (3, 1) => Value::F64(f64::from_le_bytes(p.fixed(8)?.try_into().unwrap())),
            (4, 0) => Value::I64(p.varint()? as i64),
            (5, 0) => Value::U64(p.varint()?),
            (6, 0) => Value::I64(zigzag(p.varint()?)),
            (7, 0) => Value::Bool(p.varint()? != 0),
            _ => {
                p.skip(w)?;
                continue;
            }
        };
    }
    Ok(v)
}

/// Points of a point geometry: MoveTo commands (id 1) with zigzag deltas; other commands end the decode.
fn decode_points(cmds: &[u64]) -> Vec<(i64, i64)> {
    let (mut x, mut y) = (0i64, 0i64);
    let mut out = Vec::new();
    let mut i = 0;
    while i < cmds.len() {
        let (id, count) = (cmds[i] & 7, (cmds[i] >> 3) as usize);
        i += 1;
        if id != 1 {
            break;
        }
        for _ in 0..count {
            let (Some(&dx), Some(&dy)) = (cmds.get(i), cmds.get(i + 1)) else { return out };
            x += zigzag(dx);
            y += zigzag(dy);
            out.push((x, y));
            i += 2;
        }
    }
    out
}

/// Rings of a polygon geometry: MoveTo (1), LineTo (2), ClosePath (7), zigzag deltas carried across commands.
fn decode_rings(cmds: &[u64]) -> Vec<Vec<(i64, i64)>> {
    let (mut x, mut y) = (0i64, 0i64);
    let mut rings = Vec::new();
    let mut cur: Vec<(i64, i64)> = Vec::new();
    let mut i = 0;
    while i < cmds.len() {
        let (id, count) = (cmds[i] & 7, (cmds[i] >> 3) as usize);
        i += 1;
        match id {
            1 | 2 => {
                for _ in 0..count {
                    let (Some(&dx), Some(&dy)) = (cmds.get(i), cmds.get(i + 1)) else { return rings };
                    x += zigzag(dx);
                    y += zigzag(dy);
                    if id == 1 && !cur.is_empty() {
                        rings.push(std::mem::take(&mut cur));
                    }
                    cur.push((x, y));
                    i += 2;
                }
            }
            7 => {
                if cur.len() >= 3 {
                    rings.push(std::mem::take(&mut cur));
                } else {
                    cur.clear();
                }
            }
            _ => break,
        }
    }
    if cur.len() >= 3 {
        rings.push(cur);
    }
    rings
}

#[cfg(test)]
#[test]
fn polygon_rings_decode_with_closepath() {
    // MoveTo(1) (2,2); LineTo(3) (+2,0) (0,+2) (-2,0); ClosePath; MoveTo(1) (+5,+5); LineTo(2) (1,0) (0,1); ClosePath.
    let z = |v: i64| ((v << 1) ^ (v >> 63)) as u64;
    let cmds = vec![9, z(2), z(2), 26, z(2), z(0), z(0), z(2), z(-2), z(0), 15, 9, z(5), z(5), 18, z(1), z(0), z(0), z(1), 15];
    let r = decode_rings(&cmds);
    assert_eq!(r, vec![vec![(2, 2), (4, 2), (4, 4), (2, 4)], vec![(7, 9), (8, 9), (8, 10)]]);
}

/// Decode a (decompressed) Mapbox Vector Tile.
pub fn decode_mvt(b: &[u8]) -> Result<Vec<Layer>, String> {
    let mut layers = Vec::new();
    let mut p = Pb::new(b);
    while let Some((f, w)) = p.key()? {
        if (f, w) != (3, 2) {
            p.skip(w)?;
            continue;
        }
        let mut lp = Pb::new(p.bytes()?);
        let (mut name, mut extent) = (String::new(), 4096u32);
        let (mut keys, mut values, mut raw) = (Vec::new(), Vec::new(), Vec::new());
        while let Some((f, w)) = lp.key()? {
            match (f, w) {
                (1, 2) => name = str_of(lp.bytes()?),
                (2, 2) => raw.push(lp.bytes()?),
                (3, 2) => keys.push(str_of(lp.bytes()?)),
                (4, 2) => values.push(decode_value(lp.bytes()?)?),
                (5, 0) => extent = lp.varint()? as u32,
                _ => lp.skip(w)?,
            }
        }
        let mut features = Vec::with_capacity(raw.len());
        for fb in raw {
            let mut fp = Pb::new(fb);
            let (mut id, mut geom_type, mut tags, mut geom) = (0, 0, Vec::new(), Vec::new());
            while let Some((f, w)) = fp.key()? {
                match (f, w) {
                    (1, 0) => id = fp.varint()?,
                    (2, _) => fp.packed(w, &mut tags)?,
                    (3, 0) => geom_type = fp.varint()? as u32,
                    (4, _) => fp.packed(w, &mut geom)?,
                    _ => fp.skip(w)?,
                }
            }
            let mut props = Vec::with_capacity(tags.len() / 2);
            for kv in tags.chunks_exact(2) {
                let k = keys.get(kv[0] as usize).ok_or("MVT: tag key out of range")?;
                let v = values.get(kv[1] as usize).ok_or("MVT: tag value out of range")?;
                props.push((k.clone(), v.clone()));
            }
            let points = if geom_type == 1 { decode_points(&geom) } else { Vec::new() };
            let rings = if geom_type == 3 { decode_rings(&geom) } else { Vec::new() };
            features.push(Feature { id, geom_type, props, points, rings });
        }
        layers.push(Layer { name, extent, features });
    }
    Ok(layers)
}

// ------------------------------------------------------------------------------------------------ points

/// Rounded to 1e-7 degrees (1 cm) so the fixture file reads back to exactly the same numbers.
fn round7(v: f64) -> f64 {
    (v * 1e7).round() / 1e7
}

/// The points of a point feature that its tile owns (inside 0..extent, not in the buffer it shares with the
/// neighbouring tiles) and that lie in `bbox` (south, west, north, east), as (lat, lon) rounded to 1e-7.
pub fn owned_points(f: &Feature, extent: u32, (x, y, z): (u64, u64, u8), (s, w, n, e): (f64, f64, f64, f64)) -> Vec<(f64, f64)> {
    if f.geom_type != 1 {
        return Vec::new();
    }
    let ext = extent.max(1) as i64;
    f.points
        .iter()
        .filter(|&&(px, py)| (0..ext).contains(&px) && (0..ext).contains(&py))
        .map(|&(px, py)| tile_latlon(x as f64 + px as f64 / ext as f64, y as f64 + py as f64 / ext as f64, z))
        .filter(|&(lat, lon)| (s..=n).contains(&lat) && (w..=e).contains(&lon))
        .map(|(lat, lon)| (round7(lat), round7(lon)))
        .collect()
}

/// The AllThePlaces points of one decoded tile (x, y, z) inside `bbox`.
pub fn points_in_tile(layers: &[Layer], xyz: (u64, u64, u8), bbox: (f64, f64, f64, f64)) -> Vec<BrandPoint> {
    let mut out = Vec::new();
    for l in layers {
        for f in &l.features {
            let pts = owned_points(f, l.extent, xyz, bbox);
            if pts.is_empty() {
                continue;
            }
            let get = |k: &str| f.props.iter().find(|(pk, _)| pk == k).map(|(_, v)| v.text()).unwrap_or_default();
            let category = CATEGORY_KEYS.iter().map(|k| (k, get(k))).find(|(_, v)| !v.is_empty()).map(|(k, v)| format!("{k}={v}")).unwrap_or_default();
            let spider = get("@spider");
            for (lat, lon) in pts {
                out.push(BrandPoint {
                    lat,
                    lon,
                    brand: get("brand"),
                    brand_wikidata: get("brand:wikidata"),
                    name: get("name"),
                    category: category.clone(),
                    opening_hours: get("opening_hours"),
                    source: format!("atp:{}", if spider.is_empty() { l.name.as_str() } else { spider.as_str() }),
                });
            }
        }
    }
    out
}

/// Sort into the fixture order (source, name, brand, category, hours, wikidata, lat, lon) and drop exact duplicates.
pub fn sort_points(v: &mut Vec<BrandPoint>) {
    v.sort_by(|a, b| {
        (&a.source, &a.name, &a.brand, &a.category, &a.opening_hours, &a.brand_wikidata)
            .cmp(&(&b.source, &b.name, &b.brand, &b.category, &b.opening_hours, &b.brand_wikidata))
            .then(a.lat.total_cmp(&b.lat))
            .then(a.lon.total_cmp(&b.lon))
    });
    v.dedup();
}

// ------------------------------------------------------------------------------------------------ fetch

/// What a fetch did (for the notes).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FetchInfo {
    pub run: Option<Run>,
    pub zoom: u8,
    /// Tiles touching the box, and how many of them exist in the archive.
    pub tiles: usize,
    pub tiles_present: usize,
    /// Byte ranges read (cached or not), and those that went to the network with their bytes.
    pub reads: usize,
    pub requests: usize,
    pub bytes: u64,
    pub secs: f64,
    /// Point features in the tiles read (whole tiles, before the box filter).
    pub features_in_tiles: usize,
    /// Features in the box flagged `clustered` by tippecanoe (should be 0 at the top zoom).
    pub clustered: usize,
    /// Property keys carried by the points in the box, sorted.
    pub keys: Vec<String>,
}

struct Ranges<'a> {
    url: &'a str,
    dir: PathBuf,
    info: &'a mut FetchInfo,
}

impl Ranges<'_> {
    fn read(&mut self, off: u64, len: u64) -> Result<Vec<u8>, String> {
        self.info.reads += 1;
        let path = self.dir.join(format!("{off}_{len}.bin"));
        let (url, info) = (self.url, &mut *self.info);
        net::cached(&path, || {
            info.requests += 1;
            let b = net::get_range(url, off, len)?;
            info.bytes += b.len() as u64;
            Ok(b)
        })
    }
}

/// A tile read from an archive: its (x, y, z) and its layers.
pub type Tile = ((u64, u64, u8), Vec<Layer>);

/// Read the tiles at the top zoom of the PMTiles archive at `url` that touch `bbox`: the header and root
/// directory (one request), the leaf directories on the way, then the tiles. Every byte range is cached under
/// `range_dir` (an archive at a versioned URL never changes).
pub fn read_tiles(url: &str, range_dir: &Path, bbox: (f64, f64, f64, f64), info: &mut FetchInfo) -> Result<Vec<Tile>, String> {
    let mut r = Ranges { url, dir: range_dir.to_path_buf(), info };
    let first = r.read(0, FIRST_READ)?;
    let h = parse_header(&first)?;
    if h.tile_type != 1 {
        return Err(format!("{url}: tile type {} is not MVT", h.tile_type));
    }
    let root_bytes = match first.get(h.root_offset as usize..(h.root_offset + h.root_length) as usize) {
        Some(b) => b.to_vec(),
        None => r.read(h.root_offset, h.root_length)?,
    };
    let root = decode_directory(&decompress(&root_bytes, h.internal_compression)?)?;
    let z = h.max_zoom;
    let tiles = tiles_covering(bbox, z);
    r.info.zoom = z;
    r.info.tiles = tiles.len();
    let mut out = Vec::new();
    for &(x, y) in &tiles {
        let id = zxy_to_tile_id(z, x, y);
        let mut dir = root.clone();
        let mut tile = None;
        for _depth in 0..4 {
            let Some(e) = find_entry(&dir, id) else { break };
            if e.run_length > 0 {
                tile = Some(r.read(h.data_offset + e.offset, e.length)?);
                break;
            }
            let leaf = r.read(h.leaf_offset + e.offset, e.length)?;
            dir = decode_directory(&decompress(&leaf, h.internal_compression)?)?;
        }
        let Some(raw) = tile else { continue };
        r.info.tiles_present += 1;
        let layers = decode_mvt(&decompress(&raw, h.tile_compression)?)?;
        r.info.features_in_tiles += layers.iter().map(|l| l.features.iter().filter(|f| f.geom_type == 1).count()).sum::<usize>();
        out.push(((x, y, z), layers));
    }
    Ok(out)
}

/// Note the property keys (sorted) and the `clustered` flags of the features inside `bbox`.
pub fn note_keys(tiles: &[Tile], bbox: (f64, f64, f64, f64), info: &mut FetchInfo) {
    let mut keys: Vec<String> = Vec::new();
    for (xyz, layers) in tiles {
        for l in layers {
            for f in l.features.iter().filter(|f| !owned_points(f, l.extent, *xyz, bbox).is_empty()) {
                keys.extend(f.props.iter().map(|(k, _)| k.clone()));
                info.clustered += usize::from(f.props.iter().any(|(k, v)| k == "clustered" && *v == Value::Bool(true)));
            }
        }
    }
    keys.sort();
    keys.dedup();
    info.keys = keys;
}

/// Fetch the AllThePlaces points inside `bbox` (south, west, north, east) from the latest run.
pub fn fetch(bbox: (f64, f64, f64, f64), cache_dir: &Path) -> Result<(Vec<BrandPoint>, FetchInfo), String> {
    let t = Instant::now();
    let run = latest_run(cache_dir)?;
    let mut info = FetchInfo { run: Some(run.clone()), ..Default::default() };
    let tiles = read_tiles(&run.pmtiles_url, &cache_dir.join("atp").join(&run.run_id), bbox, &mut info)?;
    note_keys(&tiles, bbox, &mut info);
    let mut points: Vec<BrandPoint> = tiles.iter().flat_map(|(xyz, layers)| points_in_tile(layers, *xyz, bbox)).collect();
    sort_points(&mut points);
    info.secs = t.elapsed().as_secs_f64();
    Ok((points, info))
}

/// [`fetch`] without the notes: the latest run's points in `bbox`, byte ranges cached under `cache_dir`.
pub fn fetch_cached(bbox: (f64, f64, f64, f64), cache_dir: &Path) -> Result<Vec<BrandPoint>, String> {
    fetch(bbox, cache_dir).map(|(p, _)| p)
}

// ------------------------------------------------------------------------------------------------ fixture

/// `atp_<s>_<w>_<n>_<e>.json` and `.txt` in `dir`.
pub fn fixture_paths(dir: &Path, (s, w, n, e): (f64, f64, f64, f64)) -> (PathBuf, PathBuf) {
    let stem = format!("atp_{s:.5}_{w:.5}_{n:.5}_{e:.5}");
    (dir.join(format!("{stem}.json")), dir.join(format!("{stem}.txt")))
}

fn json_str(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

/// The points as the fixture's JSON array, one object per line.
pub fn to_json(points: &[BrandPoint]) -> String {
    let mut o = String::from("[\n");
    for (k, p) in points.iter().enumerate() {
        o.push_str(&format!(
            "{{\"lat\":{:.7},\"lon\":{:.7},\"brand\":{},\"brand_wikidata\":{},\"name\":{},\"category\":{},\"opening_hours\":{},\"source\":{}}}{}\n",
            p.lat,
            p.lon,
            json_str(&p.brand),
            json_str(&p.brand_wikidata),
            json_str(&p.name),
            json_str(&p.category),
            json_str(&p.opening_hours),
            json_str(&p.source),
            if k + 1 < points.len() { "," } else { "" }
        ));
    }
    o.push_str("]\n");
    o
}

pub fn from_json(text: &str) -> Result<Vec<BrandPoint>, String> {
    let j = json::parse(text)?;
    let arr = j.as_arr().ok_or("brand points: not a JSON array")?;
    arr.iter()
        .map(|o| {
            let num = |k: &str| o.get(k).and_then(Json::as_f64).ok_or_else(|| format!("brand point without {k}"));
            let s = |k: &str| o.get(k).and_then(Json::as_str).unwrap_or("").to_string();
            Ok(BrandPoint {
                lat: num("lat")?,
                lon: num("lon")?,
                brand: s("brand"),
                brand_wikidata: s("brand_wikidata"),
                name: s("name"),
                category: s("category"),
                opening_hours: s("opening_hours"),
                source: s("source"),
            })
        })
        .collect()
}

/// Save the points for `bbox` in `dir` (`atp_<s>_<w>_<n>_<e>.json` + a `.txt` note).
pub fn save_fixture(points: &[BrandPoint], info: &FetchInfo, dir: &Path, bbox: (f64, f64, f64, f64)) -> Result<PathBuf, String> {
    let (js, txt) = fixture_paths(dir, bbox);
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let mut v = points.to_vec();
    sort_points(&mut v);
    std::fs::write(&js, to_json(&v)).map_err(|e| e.to_string())?;
    let run = info.run.clone().unwrap_or(Run { run_id: "?".into(), pmtiles_url: "?".into(), start_time: "?".into(), end_time: "?".into() });
    let mut brands: Vec<&str> = v.iter().map(|p| if p.brand.is_empty() { p.name.as_str() } else { p.brand.as_str() }).filter(|b| !b.is_empty()).collect();
    brands.sort();
    brands.dedup();
    let with = |f: fn(&BrandPoint) -> bool| v.iter().filter(|p| f(p)).count();
    let note = format!(
        "source: AllThePlaces (https://www.alltheplaces.xyz/), {LATEST_URL}\n\
         licence: {LICENCE}\n\
         run: {} (spiders ran {} .. {})\n\
         archive: {}\n\
         box (s, w, n, e): {:.6}, {:.6}, {:.6}, {:.6}\n\
         read: z{} tiles {} touching the box ({} in the archive), {} point features in them; {} byte ranges, {} from the network ({:.1} kB) in {:.1} s\n\
         points in the box: {} ({} with a brand, {} with brand:wikidata, {} with a category, {} with opening_hours; {} flagged clustered)\n\
         brands / names: {}\n\
         property keys on these points: {}\n",
        run.run_id,
        run.start_time,
        run.end_time,
        run.pmtiles_url,
        bbox.0,
        bbox.1,
        bbox.2,
        bbox.3,
        info.zoom,
        info.tiles,
        info.tiles_present,
        info.features_in_tiles,
        info.reads,
        info.requests,
        info.bytes as f64 / 1e3,
        info.secs,
        v.len(),
        with(|p| !p.brand.is_empty()),
        with(|p| !p.brand_wikidata.is_empty()),
        with(|p| !p.category.is_empty()),
        with(|p| !p.opening_hours.is_empty()),
        info.clustered,
        brands.join("; "),
        info.keys.join(" "),
    );
    std::fs::write(&txt, note).map_err(|e| e.to_string())?;
    Ok(js)
}

pub fn load_fixture(path: &Path) -> Result<Vec<BrandPoint>, String> {
    from_json(&std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?)
}

/// For a saved fixture: the compact file in `fixture_dir` if present, else fetched (byte ranges cached in
/// `cache_dir`) and saved there.
pub fn for_fixture(bbox: (f64, f64, f64, f64), fixture_dir: &Path, cache_dir: &Path) -> Result<Vec<BrandPoint>, String> {
    let (js, _) = fixture_paths(fixture_dir, bbox);
    if js.exists() {
        return load_fixture(&js);
    }
    let (p, info) = fetch(bbox, cache_dir)?;
    save_fixture(&p, &info, fixture_dir, bbox)?;
    load_fixture(&js)
}

#[cfg(test)]
mod tests {
    use super::*;

    // ---- tiny protobuf / PMTiles writers for the synthetic inputs
    fn put_varint(o: &mut Vec<u8>, mut v: u64) {
        while v >= 0x80 {
            o.push((v as u8) | 0x80);
            v >>= 7;
        }
        o.push(v as u8);
    }
    fn put_len(o: &mut Vec<u8>, field: u64, b: &[u8]) {
        put_varint(o, field << 3 | 2);
        put_varint(o, b.len() as u64);
        o.extend_from_slice(b);
    }
    fn put_packed(o: &mut Vec<u8>, field: u64, v: &[u64]) {
        let mut b = Vec::new();
        for &x in v {
            put_varint(&mut b, x);
        }
        put_len(o, field, &b);
    }
    fn zz(v: i64) -> u64 {
        ((v << 1) ^ (v >> 63)) as u64
    }
    fn encode_directory(e: &[Entry]) -> Vec<u8> {
        let mut o = Vec::new();
        put_varint(&mut o, e.len() as u64);
        let mut last = 0;
        for x in e {
            put_varint(&mut o, x.tile_id - last);
            last = x.tile_id;
        }
        for x in e {
            put_varint(&mut o, x.run_length);
        }
        for x in e {
            put_varint(&mut o, x.length);
        }
        for (k, x) in e.iter().enumerate() {
            let contiguous = k > 0 && x.offset == e[k - 1].offset + e[k - 1].length;
            put_varint(&mut o, if contiguous { 0 } else { x.offset + 1 });
        }
        o
    }
    fn gzip(b: &[u8]) -> Vec<u8> {
        let mut o = vec![0x1f, 0x8b, 8, 8, 0, 0, 0, 0, 0, 255];
        o.extend_from_slice(b"name.mvt\0");
        o.extend(miniz_oxide::deflate::compress_to_vec(b, 6));
        o.extend_from_slice(&[0; 8]);
        o
    }

    #[test]
    fn varints_and_zigzag() {
        let mut o = Vec::new();
        for v in [0u64, 1, 127, 128, 300, 16384, u32::MAX as u64, u64::MAX] {
            put_varint(&mut o, v);
        }
        assert_eq!(&o[..6], &[0, 1, 0x7f, 0x80, 0x01, 0xac]);
        let mut i = 0;
        for v in [0u64, 1, 127, 128, 300, 16384, u32::MAX as u64, u64::MAX] {
            assert_eq!(read_varint(&o, &mut i).unwrap(), v);
        }
        assert_eq!(i, o.len());
        assert!(read_varint(&[0x80, 0x80], &mut 0).is_err());
        for v in [0i64, -1, 1, -2048, 4095] {
            assert_eq!(zigzag(zz(v)), v);
        }
    }

    #[test]
    fn hilbert_tile_ids_match_the_spec() {
        // Values from the PMTiles v3 spec / reference implementation.
        assert_eq!(zxy_to_tile_id(0, 0, 0), 0);
        assert_eq!(zxy_to_tile_id(1, 0, 0), 1);
        assert_eq!(zxy_to_tile_id(1, 0, 1), 2);
        assert_eq!(zxy_to_tile_id(1, 1, 1), 3);
        assert_eq!(zxy_to_tile_id(1, 1, 0), 4);
        assert_eq!(zxy_to_tile_id(2, 0, 0), 5);
        assert_eq!(zxy_to_tile_id(3, 7, 0), 1 + 4 + 16 + 63);
        // Every tile of a zoom gets a distinct id in that zoom's range.
        let mut ids: Vec<u64> = (0..8).flat_map(|x| (0..8).map(move |y| zxy_to_tile_id(3, x, y))).collect();
        ids.sort();
        assert_eq!(ids, (21..85).collect::<Vec<_>>());
    }

    #[test]
    fn tile_coordinates_round_trip() {
        let (x, y) = tile_xy(42.2990, -71.3858, 15);
        assert_eq!((x.floor(), y.floor()), (9886.0, 12127.0));
        let (lat, lon) = tile_latlon(x, y, 15);
        assert!((lat - 42.2990).abs() < 1e-9 && (lon + 71.3858).abs() < 1e-9);
        let b = crate::build::Projection::with_size(42.2990, -71.3858, 300.0).bbox();
        let t = tiles_covering(b, 15);
        assert!(!t.is_empty() && t.len() <= 4 && t.contains(&(9886, 12127)));
    }

    #[test]
    fn directories_decode_and_find() {
        let e = vec![
            Entry { tile_id: 5, offset: 0, length: 100, run_length: 1 },
            Entry { tile_id: 6, offset: 100, length: 50, run_length: 3 },
            Entry { tile_id: 20, offset: 7, length: 30, run_length: 1 },
            Entry { tile_id: 40, offset: 1000, length: 200, run_length: 0 },
        ];
        let b = encode_directory(&e);
        assert_eq!(decode_directory(&b).unwrap(), e);
        assert_eq!(decode_directory(&gunzip(&gzip(&b)).unwrap()).unwrap(), e);
        assert_eq!(find_entry(&e, 4), None);
        assert_eq!(find_entry(&e, 5).unwrap().offset, 0);
        assert_eq!(find_entry(&e, 8).unwrap().offset, 100);
        assert_eq!(find_entry(&e, 9), None);
        assert_eq!(find_entry(&e, 20).unwrap().offset, 7);
        // Past a leaf entry: the leaf is where to look.
        assert_eq!(find_entry(&e, 1234).unwrap().run_length, 0);
        assert!(decode_directory(&[5, 1]).is_err());
    }

    #[test]
    fn header_parses() {
        let mut b = b"PMTiles\x03".to_vec();
        for v in [127u64, 5640, 5767, 107145, 112912, 11_000_000, 11_100_000, 6_000_000_000, 5_000_000, 4_000_000, 3_900_000] {
            b.extend_from_slice(&v.to_le_bytes());
        }
        b.extend_from_slice(&[1, 2, 2, 1, 0, 15]);
        for v in [-1_800_000_000i32, -850_511_290, 1_799_757_000, 850_511_290] {
            b.extend_from_slice(&v.to_le_bytes());
        }
        b.push(0);
        b.extend_from_slice(&[0; 8]);
        assert_eq!(b.len(), HEADER_LEN);
        let h = parse_header(&b).unwrap();
        assert_eq!((h.root_offset, h.root_length, h.data_offset), (127, 5640, 11_100_000));
        assert_eq!((h.clustered, h.internal_compression, h.tile_compression, h.tile_type, h.max_zoom), (true, 2, 2, 1, 15));
        assert!((h.bounds.0 + 180.0).abs() < 1e-9 && (h.bounds.3 - 85.051129).abs() < 1e-9);
        assert!(parse_header(b"PMTiles\x02").is_err());
    }

    #[test]
    fn mvt_points_and_properties_decode() {
        // Values: string, uint, double, bool, sint, float.
        let vals: Vec<Vec<u8>> = vec![
            {
                let mut v = Vec::new();
                put_len(&mut v, 1, b"Natick Burgers");
                v
            },
            vec![5 << 3, 7],
            {
                let mut v = vec![3 << 3 | 1];
                v.extend_from_slice(&2.5f64.to_le_bytes());
                v
            },
            vec![7 << 3, 1],
            vec![6 << 3, zz(-3) as u8],
            {
                let mut v = vec![2 << 3 | 5];
                v.extend_from_slice(&0.5f32.to_le_bytes());
                v
            },
        ];
        let mut f1 = Vec::new();
        put_varint(&mut f1, 1 << 3);
        put_varint(&mut f1, 42);
        put_packed(&mut f1, 2, &[0, 0, 1, 1, 2, 2, 3, 3]);
        put_varint(&mut f1, 3 << 3);
        put_varint(&mut f1, 1);
        put_packed(&mut f1, 4, &[1 << 3 | 1, zz(100), zz(4000)]);
        // A multipoint, and a line (ignored).
        let mut f2 = Vec::new();
        put_packed(&mut f2, 2, &[4, 4, 5, 5]);
        put_varint(&mut f2, 3 << 3);
        put_varint(&mut f2, 1);
        put_packed(&mut f2, 4, &[2 << 3 | 1, zz(10), zz(20), zz(-5), zz(5)]);
        let mut f3 = Vec::new();
        put_varint(&mut f3, 3 << 3);
        put_varint(&mut f3, 2);
        put_packed(&mut f3, 4, &[1 << 3 | 1, 0, 0, 1 << 3 | 2, zz(5), zz(5)]);
        let mut layer = Vec::new();
        put_varint(&mut layer, 15 << 3);
        put_varint(&mut layer, 2);
        put_len(&mut layer, 1, b"alltheplaces");
        for f in [&f1, &f2, &f3] {
            put_len(&mut layer, 2, f);
        }
        for k in ["name", "point_count", "x", "clustered", "s", "f"] {
            put_len(&mut layer, 3, k.as_bytes());
        }
        for v in &vals {
            put_len(&mut layer, 4, v);
        }
        put_varint(&mut layer, 5 << 3);
        put_varint(&mut layer, 4096);
        let mut tile = Vec::new();
        put_len(&mut tile, 3, &layer);
        let layers = decode_mvt(&gunzip(&gzip(&tile)).unwrap()).unwrap();
        assert_eq!(layers.len(), 1);
        let l = &layers[0];
        assert_eq!((l.name.as_str(), l.extent, l.features.len()), ("alltheplaces", 4096, 3));
        let f = &l.features[0];
        assert_eq!((f.id, f.geom_type, f.points.clone()), (42, 1, vec![(100, 4000)]));
        assert_eq!(
            f.props,
            vec![
                ("name".to_string(), Value::Str("Natick Burgers".into())),
                ("point_count".into(), Value::U64(7)),
                ("x".into(), Value::F64(2.5)),
                ("clustered".into(), Value::Bool(true)),
            ]
        );
        assert_eq!(l.features[1].props, vec![("s".to_string(), Value::I64(-3)), ("f".into(), Value::F64(0.5))]);
        assert_eq!(l.features[1].points, vec![(10, 20), (5, 25)]);
        assert!(l.features[2].points.is_empty());
        // Truncated input fails instead of panicking.
        assert!(decode_mvt(&tile[..tile.len() - 3]).is_err());
    }

    #[test]
    fn tile_points_become_brand_points() {
        let props = |spider: &str, name: &str| -> Vec<(String, Value)> {
            vec![
                ("@spider".into(), Value::Str(spider.into())),
                ("name".into(), Value::Str(name.into())),
                ("brand".into(), Value::Str(name.into())),
                ("amenity".into(), Value::Str("fast_food".into())),
                ("opening_hours".into(), Value::Str("Mo-Su 06:00-23:00".into())),
            ]
        };
        let (x, y, z) = (9886u64, 12127u64, 15u8);
        let layers = vec![Layer {
            name: "alltheplaces".into(),
            extent: 4096,
            features: vec![
                Feature { id: 1, geom_type: 1, props: props("a", "A"), points: vec![(2048, 2048)], rings: vec![] },
                // In the buffer: belongs to the next tile.
                Feature { id: 2, geom_type: 1, props: props("b", "B"), points: vec![(-10, 2048)], rings: vec![] },
            ],
        }];
        let (lat, lon) = tile_latlon(x as f64 + 0.5, y as f64 + 0.5, z);
        let p = points_in_tile(&layers, (x, y, z), (lat - 0.01, lon - 0.01, lat + 0.01, lon + 0.01));
        assert_eq!(p.len(), 1);
        assert_eq!((p[0].source.as_str(), p[0].category.as_str(), p[0].opening_hours.as_str()), ("atp:a", "amenity=fast_food", "Mo-Su 06:00-23:00"));
        assert!((p[0].lat - lat).abs() < 1e-6);
        assert!(points_in_tile(&layers, (x, y, z), (lat + 0.001, lon - 0.01, lat + 0.01, lon + 0.01)).is_empty());
    }

    #[test]
    fn json_round_trips() {
        let p = vec![BrandPoint {
            lat: 42.3005401,
            lon: -71.3834801,
            brand: "Dunkin'".into(),
            brand_wikidata: "Q847743".into(),
            name: "Caf\u{e9} \"Q\" \\ x".into(),
            category: "amenity=cafe".into(),
            opening_hours: String::new(),
            source: "atp:dunkin_us".into(),
        }];
        assert_eq!(from_json(&to_json(&p)).unwrap(), p);
        assert_eq!(from_json("[]\n").unwrap(), vec![]);
    }

    // ---- the Natick Route 9 fixture (offline)

    fn natick() -> ((f64, f64, f64, f64), PathBuf) {
        let bbox = crate::build::Projection::with_size(42.2990, -71.3858, 300.0).bbox();
        (bbox, crate::usfixtures::root().join("us-natick-rt9"))
    }

    fn near<'a>(v: &'a [BrandPoint], brand: &str, lat: f64, lon: f64, m: f64) -> Option<&'a BrandPoint> {
        v.iter().find(|p| {
            let (dy, dx) = ((p.lat - lat) * 111_195.0, (p.lon - lon) * 111_195.0 * lat.to_radians().cos());
            (p.brand == brand || p.name.starts_with(brand)) && (dx * dx + dy * dy).sqrt() < m
        })
    }

    #[test]
    fn natick_fixture_has_the_known_chains() {
        let (bbox, dir) = natick();
        let v = load_fixture(&fixture_paths(&dir, bbox).0).unwrap();
        assert_eq!(v.len(), 23);
        assert_eq!(v.iter().filter(|p| !p.brand.is_empty()).count(), 14);
        assert!(v.iter().all(|p| (bbox.0..=bbox.2).contains(&p.lat) && (bbox.1..=bbox.3).contains(&p.lon)));
        assert!(v.iter().all(|p| p.source.starts_with("atp:") && !p.category.is_empty()));
        // Stores also mapped in OSM (brand-tagged nodes, Overpass 2026-11-22): ATP is within 30 m of each.
        for (brand, lat, lon, category) in [
            ("Barnes & Noble", 42.2980627, -71.3863266, "shop=books"),
            ("Starbucks", 42.2980006, -71.3870017, "amenity=cafe"),
            ("The Paper Store", 42.2980282, -71.3859178, "shop=gift"),
            ("Skechers", 42.2981583, -71.3845591, "shop=shoes"),
            ("Bank of America", 42.2987138, -71.3855892, "amenity=atm"),
            ("Red E", 42.2986586, -71.3851267, "amenity=charging_station"),
        ] {
            let p = near(&v, brand, lat, lon, 30.0).unwrap_or_else(|| panic!("{brand} missing near {lat},{lon}"));
            assert_eq!(p.category, category, "{brand}");
            assert!(p.brand_wikidata.starts_with('Q'), "{brand}");
        }
        let bn = near(&v, "Barnes & Noble", 42.2980627, -71.3863266, 30.0).unwrap();
        assert_eq!((bn.brand_wikidata.as_str(), bn.opening_hours.as_str()), ("Q795454", "Mo-Sa 09:00-21:00; Su 10:00-19:00"));
        // Mall stores OSM does not have (ATP puts several at one point inside the mall).
        for brand in ["Hollister", "Abercrombie Kids", "GameStop", "Yankee Candle", "Gong Cha", "Dunkin'"] {
            assert!(v.iter().any(|p| p.brand == brand), "{brand}");
        }
        // Not in this run's square: McDonald's (42.30054, -71.38348) is 21 m north of it and the mcdonalds_us spider
        // returned 190 of ~13,000 stores this week; ATP puts The Cheesecake Factory at 42.30067, -71.38333, 130 m
        // north-east of the OSM building (42.30008, -71.38472) and outside the square.
        assert!(!v.iter().any(|p| p.brand == "McDonald's" || p.brand == "The Cheesecake Factory"));
    }

    #[test]
    fn natick_fixture_is_deterministic() {
        let (bbox, dir) = natick();
        let (js, _) = fixture_paths(&dir, bbox);
        let text = std::fs::read_to_string(&js).unwrap();
        let v = from_json(&text).unwrap();
        let mut sorted = v.clone();
        sort_points(&mut sorted);
        assert_eq!(sorted, v, "fixture is not in sorted order");
        assert_eq!(to_json(&v), text.replace("\r\n", "\n"));
        assert_eq!(load_fixture(&js).unwrap(), v);
    }
}
