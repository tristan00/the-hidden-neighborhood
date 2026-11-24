//! USGS 3DEP LiDAR (public domain) read straight from the public Entwine Point Tile (EPT) bucket
//! `s3-us-west-2.amazonaws.com/usgs-lidar-public`, keyless, and the products the map needs from it.
//!
//! Fetching ([`fetch_cached`]):
//! 1. Which work units cover the square: the bucket's boundary index (`resources.geojson`, one polygon per
//!    EPT resource, kept by the bucket's maintainers in `hobu/usgs-lidar`). Newest collection year first;
//!    the first whose points really cover the square wins.
//! 2. Its `ept.json` (bounds, SRS, which is EPSG:3857 for every 3DEP resource, metres) and the octree
//!    hierarchy, walked lazily: only nodes whose cube touches the square plus [`BUFFER_M`] are visited,
//!    down to the leaves (full density). EPT is additive, so the union of those nodes is every point.
//! 3. Each node's LAZ file, decoded with the pure-Rust `laz` crate (point formats 0-10), reprojected
//!    EPSG:3857 -> lat/lon -> map metres with the map's [`Projection`].
//!
//! Raw downloads are cached under `<cache_dir>/lidar_raw/`. The compact point file ([`save_fixture`],
//! [`load_fixture`]) is a few MB per 300 m square and needs no network.
//!
//! Heights: Z is metres as delivered (NAVD88 orthometric in the three test work units; the SRS in
//! `ept.json` gives no vertical datum). Only heights above the local ground ([`Grids::dtm`]) are used.
//!
//! Products, all deterministic: [`Grids`] (0.5 m DTM, DSM, nDSM), [`roof_of`] (roof shape, eave, ridge,
//! pitch, ridge direction, storeys), [`trees`] (canopy height model maxima), [`fences`] (thin returns
//! 0.6-2.6 m up, Hough + collinear merge, hedges told apart), [`height_stats`].

use crate::build::Projection;
use crate::json::{self, Json};
use crate::net;
use sim::map::Vec2;
use std::io::Cursor;
use std::path::{Path, PathBuf};

pub const BUCKET: &str = "https://s3-us-west-2.amazonaws.com/usgs-lidar-public";
/// One polygon per EPT resource in the bucket (name, point count, `ept.json` URL).
pub const INDEX_URL: &str = "https://raw.githubusercontent.com/hobu/usgs-lidar/master/boundaries/resources.geojson";
pub const ATTRIBUTION: &str = "USGS 3DEP LiDAR, public domain";
/// Points are kept this far outside the square (roofs and trees on the edge, the DTM's border).
pub const BUFFER_M: f64 = 10.0;
/// Grid cell of the derived surfaces, metres.
pub const CELL: f32 = 0.5;
/// A work unit is taken when it covers at least this share of the square's 5 m cells.
const MIN_COVER: f64 = 0.95;
/// Candidates tried before giving up on full cover (the best one so far is kept).
const MAX_TRIES: usize = 3;

/// ASPRS classes seen in 3DEP deliveries.
pub mod class {
    pub const UNCLASSIFIED: u8 = 1;
    pub const GROUND: u8 = 2;
    pub const LOW_VEG: u8 = 3;
    pub const MED_VEG: u8 = 4;
    pub const HIGH_VEG: u8 = 5;
    pub const BUILDING: u8 = 6;
    pub const LOW_NOISE: u8 = 7;
    pub const WATER: u8 = 9;
    pub const BRIDGE: u8 = 17;
    pub const HIGH_NOISE: u8 = 18;
    pub fn is_noise(c: u8) -> bool {
        c == LOW_NOISE || c == HIGH_NOISE
    }
}

/// One return, in map metres (x east, y north from the map's SW corner) and metres of height.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    /// ASPRS classification.
    pub class: u8,
    /// Return number (1 = first) and number of returns of the pulse.
    pub ret: u8,
    pub nret: u8,
}

/// The points over a map square (plus [`BUFFER_M`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Cloud {
    pub points: Vec<Point>,
    /// Map side, metres.
    pub size: f64,
    /// EPT resource (work unit) name, e.g. `MA_CentralEastern_1_2021`.
    pub work_unit: String,
    /// Collection year (from the work unit name).
    pub year: u32,
    /// Acquisition date(s) from the points' GPS time, `YYYY-MM-DD` or `first/last`, or empty.
    pub date: String,
    /// Points in the buffered square before thinning.
    pub raw_points: u64,
    /// Made from a surface and a terrain raster (one surface point per cell), not a point cloud: no returns per pulse,
    /// no classes, and anything 1 m across or less (a pole, a thin fence) may not show at all.
    pub raster: bool,
}

impl Cloud {
    /// Distinct classes present and how many points carry each, ascending.
    pub fn class_counts(&self) -> Vec<(u8, usize)> {
        let mut n = [0usize; 256];
        for p in &self.points {
            n[p.class as usize] += 1;
        }
        (0..256).filter(|&c| n[c] > 0).map(|c| (c as u8, n[c])).collect()
    }
    /// Move every point by `d` (map metres), e.g. `-registration(..)` to sit the cloud on OSM footprints.
    pub fn translate(&mut self, d: Vec2) {
        for p in &mut self.points {
            p.x += d.x;
            p.y += d.y;
        }
    }
    pub fn has_class(&self, c: u8) -> bool {
        self.points.iter().any(|p| p.class == c)
    }
}

// ------------------------------------------------------------------------------------------------ geometry

const R_EARTH_3857: f64 = 6378137.0;

/// EPSG:3857 metres -> (lat, lon) degrees.
pub fn merc_to_latlon(x: f64, y: f64) -> (f64, f64) {
    let lon = (x / R_EARTH_3857).to_degrees();
    let lat = (2.0 * (y / R_EARTH_3857).exp().atan() - std::f64::consts::FRAC_PI_2).to_degrees();
    (lat, lon)
}

/// (lat, lon) degrees -> EPSG:3857 metres.
pub fn latlon_to_merc(lat: f64, lon: f64) -> (f64, f64) {
    let x = R_EARTH_3857 * lon.to_radians();
    let y = R_EARTH_3857 * (std::f64::consts::FRAC_PI_4 + lat.to_radians() / 2.0).tan().ln();
    (x, y)
}

/// The square (south, west, north, east) grown by `m` metres on every side.
pub fn buffered((s, w, n, e): (f64, f64, f64, f64), m: f64) -> (f64, f64, f64, f64) {
    let dlat = m / 111_320.0;
    let dlon = m / (111_320.0 * ((s + n) / 2.0).to_radians().cos());
    (s - dlat, w - dlon, n + dlat, e + dlon)
}

// ------------------------------------------------------------------------------------------------ discovery

/// An EPT resource from the bucket's index.
#[derive(Clone, Debug, PartialEq)]
pub struct Resource {
    pub name: String,
    pub year: u32,
    pub points: u64,
    pub url: String,
}

/// Collection year from a work-unit name: the first 4-digit year token (`..._2021`,
/// `USGS_LPC_WI_SEWRPC_2017_LAS_2019` -> 2017), else a `B22`/`D24`-style batch token (-> 2022), else 0.
pub fn year_of(name: &str) -> u32 {
    let toks: Vec<&str> = name.split(['_', '-']).collect();
    for t in &toks {
        if t.len() == 4 && t.bytes().all(|b| b.is_ascii_digit()) {
            let y: u32 = t.parse().unwrap_or(0);
            if (1990..=2040).contains(&y) {
                return y;
            }
        }
    }
    for t in toks.iter().rev() {
        let b = t.as_bytes();
        if b.len() == 3 && b[0].is_ascii_uppercase() && b[1].is_ascii_digit() && b[2].is_ascii_digit() {
            return 2000 + t[1..].parse::<u32>().unwrap_or(0);
        }
    }
    0
}

fn point_in_ring(x: f64, y: f64, ring: &[(f64, f64)]) -> bool {
    let mut c = false;
    let mut j = ring.len().wrapping_sub(1);
    for i in 0..ring.len() {
        let (xi, yi) = ring[i];
        let (xj, yj) = ring[j];
        if (yi > y) != (yj > y) && x < (xj - xi) * (y - yi) / (yj - yi) + xi {
            c = !c;
        }
        j = i;
    }
    c
}

/// Does polygon `ring` (lon, lat) touch the box? Box sample points inside the ring, or ring vertices in the box.
fn ring_touches(ring: &[(f64, f64)], (s, w, n, e): (f64, f64, f64, f64)) -> bool {
    if ring.iter().any(|&(x, y)| x >= w && x <= e && y >= s && y <= n) {
        return true;
    }
    (0..=4).any(|i| (0..=4).any(|j| point_in_ring(w + (e - w) * i as f64 / 4.0, s + (n - s) * j as f64 / 4.0, ring)))
}

/// Resources in the index whose polygon touches `bbox`, newest first (then by name).
pub fn parse_index(text: &str, bbox: (f64, f64, f64, f64)) -> Result<Vec<Resource>, String> {
    let j = json::parse(text)?;
    let mut out = Vec::new();
    for f in j.get("features").and_then(Json::as_arr).unwrap_or(&[]) {
        let Some(p) = f.get("properties") else { continue };
        let Some(name) = p.get("name").and_then(Json::as_str) else { continue };
        let Some(g) = f.get("geometry") else { continue };
        let coords = g.get("coordinates").and_then(Json::as_arr).unwrap_or(&[]);
        let polys: Vec<&Json> = match g.get("type").and_then(Json::as_str) {
            Some("MultiPolygon") => coords.iter().collect(),
            Some("Polygon") => vec![g.get("coordinates").unwrap()],
            _ => continue,
        };
        let touches = polys.iter().any(|poly| {
            let Some(outer) = poly.as_arr().and_then(|r| r.first()).and_then(Json::as_arr) else { return false };
            let ring: Vec<(f64, f64)> = outer
                .iter()
                .filter_map(|c| {
                    let c = c.as_arr()?;
                    Some((c.first()?.as_f64()?, c.get(1)?.as_f64()?))
                })
                .collect();
            ring.len() >= 3 && ring_touches(&ring, bbox)
        });
        if touches {
            out.push(Resource {
                name: name.to_string(),
                year: year_of(name),
                points: p.get("count").and_then(Json::as_f64).unwrap_or(0.0) as u64,
                url: p.get("url").and_then(Json::as_str).map(str::to_string).unwrap_or_else(|| format!("{BUCKET}/{name}/ept.json")),
            });
        }
    }
    out.sort_by(|a, b| b.year.cmp(&a.year).then(a.name.cmp(&b.name)));
    Ok(out)
}

/// What `ept.json` says about a resource.
#[derive(Clone, Debug, PartialEq)]
pub struct EptInfo {
    /// Octree cube: minx, miny, minz, maxx, maxy, maxz (SRS units).
    pub bounds: [f64; 6],
    pub bounds_conforming: [f64; 6],
    pub points: u64,
    pub srs_epsg: Option<u32>,
    pub data_type: String,
}

pub fn parse_ept(text: &str) -> Result<EptInfo, String> {
    let j = json::parse(text)?;
    let six = |k: &str| -> Result<[f64; 6], String> {
        let a = j.get(k).and_then(Json::as_arr).ok_or(format!("ept.json: no {k}"))?;
        let v: Vec<f64> = a.iter().filter_map(Json::as_f64).collect();
        v.try_into().map_err(|_| format!("ept.json: {k} is not 6 numbers"))
    };
    let srs = j.get("srs");
    let epsg = srs.and_then(|s| s.get("horizontal")).and_then(|h| h.as_str().and_then(|t| t.parse().ok()).or(h.as_f64().map(|v| v as u32)));
    Ok(EptInfo {
        bounds: six("bounds")?,
        bounds_conforming: six("boundsConforming").or_else(|_| six("bounds"))?,
        points: j.get("points").and_then(Json::as_f64).unwrap_or(0.0) as u64,
        srs_epsg: epsg,
        data_type: j.get("dataType").and_then(Json::as_str).unwrap_or("").to_string(),
    })
}

/// An octree node key `D-X-Y-Z`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Key {
    pub d: u32,
    pub x: u64,
    pub y: u64,
    pub z: u64,
}

impl Key {
    pub fn parse(s: &str) -> Option<Key> {
        let mut it = s.split('-').map(|t| t.parse::<u64>().ok());
        let k = Key { d: it.next()?? as u32, x: it.next()??, y: it.next()??, z: it.next()?? };
        it.next().is_none().then_some(k)
    }
    pub fn name(&self) -> String {
        format!("{}-{}-{}-{}", self.d, self.x, self.y, self.z)
    }
    /// The node's cube (minx, miny, minz, maxx, maxy, maxz) inside the root cube.
    pub fn bounds(&self, root: &[f64; 6]) -> [f64; 6] {
        let f = (1u64 << self.d) as f64;
        let sp = [(root[3] - root[0]) / f, (root[4] - root[1]) / f, (root[5] - root[2]) / f];
        let mn = [root[0] + self.x as f64 * sp[0], root[1] + self.y as f64 * sp[1], root[2] + self.z as f64 * sp[2]];
        [mn[0], mn[1], mn[2], mn[0] + sp[0], mn[1] + sp[1], mn[2] + sp[2]]
    }
    pub fn children(&self) -> impl Iterator<Item = Key> + '_ {
        (0..8u64).map(move |i| Key {
            d: self.d + 1,
            x: 2 * self.x + (i & 1),
            y: 2 * self.y + ((i >> 1) & 1),
            z: 2 * self.z + ((i >> 2) & 1),
        })
    }
}

/// Parse one hierarchy file: node key -> point count (-1 = its sub-tree is in its own file).
pub fn parse_hierarchy(text: &str) -> Result<Vec<(Key, i64)>, String> {
    match json::parse(text)? {
        Json::Obj(v) => Ok(v.iter().filter_map(|(k, n)| Some((Key::parse(k)?, n.as_f64()? as i64))).collect()),
        _ => Err("hierarchy is not an object".into()),
    }
}

/// Query rectangle in EPSG:3857 (minx, miny, maxx, maxy).
fn touches_xy(b: &[f64; 6], q: (f64, f64, f64, f64)) -> bool {
    b[0] < q.2 && b[3] > q.0 && b[1] < q.3 && b[4] > q.1
}

/// The nodes with points whose cube touches `q`, sorted by key. `get(rel_path)` returns a file of the resource.
pub fn nodes_touching(
    root: &[f64; 6],
    q: (f64, f64, f64, f64),
    get: &dyn Fn(&str) -> Result<Vec<u8>, String>,
) -> Result<Vec<(Key, i64)>, String> {
    let mut hier: std::collections::BTreeMap<Key, i64> = Default::default();
    let load = |k: &Key, hier: &mut std::collections::BTreeMap<Key, i64>| -> Result<(), String> {
        let b = get(&format!("ept-hierarchy/{}.json", k.name()))?;
        for (kk, n) in parse_hierarchy(&String::from_utf8_lossy(&b))? {
            // A sub-tree file repeats its root with its real count; keep that over the -1 placeholder.
            hier.insert(kk, n);
        }
        Ok(())
    };
    let root_key = Key { d: 0, x: 0, y: 0, z: 0 };
    load(&root_key, &mut hier)?;
    let mut out = Vec::new();
    let mut stack = vec![root_key];
    while let Some(k) = stack.pop() {
        let Some(&n) = hier.get(&k) else { continue };
        if !touches_xy(&k.bounds(root), q) {
            continue;
        }
        let n = if n == -1 {
            load(&k, &mut hier)?;
            hier.get(&k).copied().unwrap_or(0)
        } else {
            n
        };
        if n > 0 {
            out.push((k, n));
        }
        stack.extend(k.children());
    }
    out.sort();
    Ok(out)
}

// ------------------------------------------------------------------------------------------------ LAZ / LAS

/// A decoded LAS/LAZ point before reprojection (SRS units, z as stored).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RawPoint {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub class: u8,
    pub ret: u8,
    pub nret: u8,
    pub gps: f64,
}

fn rd_u16(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}
fn rd_u32(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}
fn rd_i32(b: &[u8], o: usize) -> i32 {
    i32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}
fn rd_u64(b: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(b[o..o + 8].try_into().unwrap())
}
fn rd_f64(b: &[u8], o: usize) -> f64 {
    f64::from_le_bytes(b[o..o + 8].try_into().unwrap())
}

/// Decode a LAS or LAZ file (point formats 0-10).
pub fn decode_las(bytes: &[u8]) -> Result<Vec<RawPoint>, String> {
    let mut out = Vec::new();
    decode_las_each(bytes, &mut |p| out.push(p))?;
    Ok(out)
}

/// As [`decode_las`], handing each point to `f` as it is decoded (in batches, so a 14-million-point tile never sits
/// in memory whole).
pub fn decode_las_each(bytes: &[u8], f: &mut dyn FnMut(RawPoint)) -> Result<(), String> {
    if bytes.len() < 227 || &bytes[0..4] != b"LASF" {
        return Err("not a LAS file".into());
    }
    let minor = bytes[25];
    let header_size = rd_u16(bytes, 94) as usize;
    let data_off = rd_u32(bytes, 96) as usize;
    let n_vlr = rd_u32(bytes, 100) as usize;
    let fmt_byte = bytes[104];
    let compressed = fmt_byte & 0x80 != 0 || fmt_byte & 0x40 != 0;
    let fmt = fmt_byte & 0x3f;
    let rec_len = rd_u16(bytes, 105) as usize;
    let mut count = rd_u32(bytes, 107) as u64;
    if minor >= 4 && bytes.len() >= 255 && count == 0 {
        count = rd_u64(bytes, 247);
    }
    let scale = [rd_f64(bytes, 131), rd_f64(bytes, 139), rd_f64(bytes, 147)];
    let offset = [rd_f64(bytes, 155), rd_f64(bytes, 163), rd_f64(bytes, 171)];
    if fmt > 10 || rec_len < 20 || data_off > bytes.len() {
        return Err(format!("unsupported LAS point format {fmt} / record {rec_len}"));
    }
    let n = count as usize;
    let ext = fmt >= 6;
    let gps_off = match fmt {
        1 | 3 | 4 | 5 => Some(20),
        6..=10 => Some(22),
        _ => None,
    };
    let mut emit = |raw: &[u8]| {
        for r in raw.chunks_exact(rec_len) {
            let (ret, nret, class) = if ext { (r[14] & 0x0f, r[14] >> 4, r[16]) } else { (r[14] & 0x07, (r[14] >> 3) & 0x07, r[15] & 0x1f) };
            f(RawPoint {
                x: rd_i32(r, 0) as f64 * scale[0] + offset[0],
                y: rd_i32(r, 4) as f64 * scale[1] + offset[1],
                z: rd_i32(r, 8) as f64 * scale[2] + offset[2],
                class,
                ret,
                nret,
                gps: gps_off.filter(|&o| o + 8 <= rec_len).map(|o| rd_f64(r, o)).unwrap_or(0.0),
            });
        }
    };
    if compressed {
        // Find the LASzip VLR.
        let mut o = header_size;
        let mut vlr = None;
        for _ in 0..n_vlr {
            if o + 54 > bytes.len() {
                break;
            }
            let user = &bytes[o + 2..o + 18];
            let rid = rd_u16(bytes, o + 18);
            let len = rd_u16(bytes, o + 20) as usize;
            let body = o + 54;
            if user.starts_with(b"laszip encoded") && rid == 22204 && body + len <= bytes.len() {
                vlr = Some(laz::LazVlr::from_buffer(&bytes[body..body + len]).map_err(|e| format!("laz vlr: {e}"))?);
            }
            o = body + len;
        }
        let vlr = vlr.ok_or("LAZ file without a LASzip VLR")?;
        // The chunk table offset is absolute, so the decompressor reads the whole file from the data start.
        let mut cur = Cursor::new(bytes);
        cur.set_position(data_off as u64);
        let mut d = laz::LasZipDecompressor::new(cur, vlr).map_err(|e| format!("laz: {e}"))?;
        const BATCH: usize = 200_000;
        let mut buf = vec![0u8; BATCH.min(n.max(1)) * rec_len];
        let mut left = n;
        while left > 0 {
            let k = left.min(BATCH);
            d.decompress_many(&mut buf[..k * rec_len]).map_err(|e| format!("laz: {e}"))?;
            emit(&buf[..k * rec_len]);
            left -= k;
        }
    } else {
        let end = data_off + n * rec_len;
        if end > bytes.len() {
            return Err("LAS file is truncated".into());
        }
        emit(&bytes[data_off..end]);
    }
    Ok(())
}

/// Adjusted standard GPS time (GPS seconds - 1e9, what 3DEP stores) -> `YYYY-MM-DD`.
pub fn gps_date(t: f64) -> String {
    // GPS epoch 1980-01-06 = 3657 days after 1970-01-01; ignore leap seconds (dates only).
    let unix = t + 1e9 + 315_964_800.0;
    let days = (unix / 86400.0).floor() as i64;
    // Civil date from days since 1970-01-01 (H. Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("{y:04}-{m:02}-{d:02}")
}

// ------------------------------------------------------------------------------------------------ fetching

/// `<cache_dir>/lidar_raw`.
pub fn raw_dir(cache_dir: &Path) -> PathBuf {
    cache_dir.join("lidar_raw")
}

/// Compact cloud for a square: `lidar_<s>_<w>_<n>_<e>.bin` (+ `.txt`).
pub fn fixture_paths(dir: &Path, (s, w, n, e): (f64, f64, f64, f64)) -> (PathBuf, PathBuf) {
    let stem = format!("lidar_{s:.5}_{w:.5}_{n:.5}_{e:.5}");
    (dir.join(format!("{stem}.bin")), dir.join(format!("{stem}.txt")))
}

/// Download statistics of the last network fetch (for the notes).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FetchStats {
    pub nodes: usize,
    pub bytes: u64,
    pub secs: f64,
    pub tried: Vec<String>,
}

fn safe(name: &str) -> String {
    name.chars().map(|c| if c.is_ascii_alphanumeric() || "-_.".contains(c) { c } else { '_' }).collect()
}

/// One resource's points over a square: (points, GPS time range, bytes downloaded, nodes).
type ResourceRead = (Vec<Point>, (f64, f64), u64, usize);

/// Read one resource's points over `bbox` (+ buffer), reprojected to map metres.
fn read_resource(res: &Resource, bbox: (f64, f64, f64, f64), proj: &Projection, raw: &Path) -> Result<ResourceRead, String> {
    let dir = raw.join(safe(&res.name));
    let base = res.url.trim_end_matches("ept.json").to_string();
    let get = |rel: &str| -> Result<Vec<u8>, String> {
        let p = dir.join(rel.replace('/', std::path::MAIN_SEPARATOR_STR));
        net::cached(&p, || net::get_retry(&format!("{base}{rel}"), 300, 4))
    };
    let info = parse_ept(&String::from_utf8_lossy(&get("ept.json")?))?;
    if info.srs_epsg.is_some_and(|e| e != 3857) {
        return Err(format!("{}: SRS EPSG:{} (only 3857 is handled)", res.name, info.srs_epsg.unwrap()));
    }
    if !info.data_type.is_empty() && info.data_type != "laszip" && info.data_type != "laz" {
        return Err(format!("{}: EPT data type {} (only laszip is handled)", res.name, info.data_type));
    }
    let (s, w, n, e) = buffered(bbox, BUFFER_M);
    let (x0, y0) = latlon_to_merc(s, w);
    let (x1, y1) = latlon_to_merc(n, e);
    let q = (x0, y0, x1, y1);
    if !touches_xy(&info.bounds_conforming, q) {
        return Ok((Vec::new(), (0.0, 0.0), 0, 0));
    }
    let nodes = nodes_touching(&info.bounds, q, &get)?;
    // Download in parallel (8 at a time), decode in key order.
    let keys: Vec<Key> = nodes.iter().map(|n| n.0).collect();
    let files: Vec<Result<Vec<u8>, String>> = {
        let next = std::sync::atomic::AtomicUsize::new(0);
        type Slot = std::sync::Mutex<Option<Result<Vec<u8>, String>>>;
        let slots: Vec<Slot> = keys.iter().map(|_| std::sync::Mutex::new(None)).collect();
        std::thread::scope(|sc| {
            for _ in 0..8 {
                sc.spawn(|| loop {
                    let i = next.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    if i >= keys.len() {
                        break;
                    }
                    let r = get(&format!("ept-data/{}.laz", keys[i].name()));
                    *slots[i].lock().unwrap() = Some(r);
                });
            }
        });
        slots.into_iter().map(|m| m.into_inner().unwrap().unwrap_or(Err("not fetched".into()))).collect()
    };
    let (bs, bw, bn, be) = buffered(bbox, BUFFER_M);
    let mut pts = Vec::new();
    let mut bytes = 0u64;
    let (mut g0, mut g1) = (f64::MAX, f64::MIN);
    let mut gps_all = Vec::new();
    for f in files {
        let f = f?;
        bytes += f.len() as u64;
        for r in decode_las(&f)? {
            if !(r.x >= x0 && r.x <= x1 && r.y >= y0 && r.y <= y1) {
                continue;
            }
            let (lat, lon) = merc_to_latlon(r.x, r.y);
            if lat < bs || lat > bn || lon < bw || lon > be {
                continue;
            }
            let (mx, my) = proj.project((lat, lon));
            if r.gps != 0.0 {
                gps_all.push(r.gps);
            }
            pts.push(Point {
                x: mx as f32,
                y: my as f32,
                z: r.z as f32,
                class: r.class,
                ret: r.ret.max(1),
                nret: r.nret.max(r.ret).max(1),
            });
        }
    }
    if !gps_all.is_empty() {
        gps_all.sort_by(|a, b| a.total_cmp(b));
        g0 = gps_all[gps_all.len() / 100];
        g1 = gps_all[gps_all.len() * 99 / 100];
    }
    Ok((pts, (g0, g1), bytes, nodes.len()))
}

/// Share of the square's 5 m cells holding at least one point.
pub fn cover(points: &[Point], size: f64) -> f64 {
    let n = (size / 5.0).ceil() as usize;
    let mut c = vec![false; n * n];
    for p in points {
        let (i, j) = ((p.x as f64 / 5.0).floor(), (p.y as f64 / 5.0).floor());
        if i >= 0.0 && j >= 0.0 && (i as usize) < n && (j as usize) < n {
            c[j as usize * n + i as usize] = true;
        }
    }
    c.iter().filter(|&&v| v).count() as f64 / (n * n) as f64
}

/// [`canonical`] for other point sources (IGN LiDAR HD).
pub fn canonical_pub(points: &mut [Point]) {
    canonical(points)
}

/// Sort points into a canonical order (by cell, then height), so every decode gives the same cloud.
fn canonical(points: &mut [Point]) {
    points.sort_by(|a, b| {
        let ka = ((a.y / 2.56).floor() as i32, (a.x / 2.56).floor() as i32);
        let kb = ((b.y / 2.56).floor() as i32, (b.x / 2.56).floor() as i32);
        ka.cmp(&kb)
            .then(a.x.total_cmp(&b.x))
            .then(a.y.total_cmp(&b.y))
            .then(a.z.total_cmp(&b.z))
            .then((a.class, a.ret, a.nret).cmp(&(b.class, b.ret, b.nret)))
    });
}

/// The full-density cloud over `bbox` (south, west, north, east) from the network (raw files cached under
/// `<cache_dir>/lidar_raw`), newest covering 3DEP work unit. Not thinned, not saved compactly.
pub fn fetch_full(bbox: (f64, f64, f64, f64), proj: &Projection, cache_dir: &Path) -> Result<(Cloud, FetchStats), String> {
    let t0 = std::time::Instant::now();
    let raw = raw_dir(cache_dir);
    let index = net::cached(&raw.join("resources.geojson"), || net::get_retry(INDEX_URL, 300, 3))?;
    let cands = parse_index(&String::from_utf8_lossy(&index), bbox)?;
    if cands.is_empty() {
        return Err(format!("no USGS 3DEP LiDAR work unit in the index touches {bbox:?}"));
    }
    let mut stats = FetchStats::default();
    let mut best: Option<(f64, Cloud)> = None;
    for res in cands.iter().take(MAX_TRIES) {
        stats.tried.push(res.name.clone());
        let (mut pts, (g0, g1), bytes, nodes) = match read_resource(res, bbox, proj, &raw) {
            Ok(v) => v,
            Err(e) => {
                stats.tried.push(format!("({e})"));
                continue;
            }
        };
        stats.nodes += nodes;
        stats.bytes += bytes;
        let cv = cover(&pts, proj.size);
        canonical(&mut pts);
        let date = if g0 <= g1 {
            let (a, b) = (gps_date(g0), gps_date(g1));
            if a == b {
                a
            } else {
                format!("{a}/{b}")
            }
        } else {
            String::new()
        };
        let raw_points = pts.len() as u64;
        let c = Cloud { points: pts, size: proj.size, work_unit: res.name.clone(), year: res.year, date, raw_points, raster: false };
        if best.as_ref().is_none_or(|(b, _)| cv > *b) {
            best = Some((cv, c));
        }
        if cv >= MIN_COVER {
            break;
        }
    }
    stats.secs = t0.elapsed().as_secs_f64();
    match best {
        Some((cv, c)) if cv > 0.0 => Ok((c, stats)),
        _ => Err(format!("no USGS 3DEP LiDAR points over {bbox:?} (tried {})", stats.tried.join(", "))),
    }
}

/// Load the compact cloud for `bbox` from `cache_dir`, or fetch it (raw files cached under
/// `<cache_dir>/lidar_raw`), thin it to the fixture budget, save it there and return it.
pub fn fetch_cached(bbox: (f64, f64, f64, f64), proj: &Projection, cache_dir: &Path) -> Result<Cloud, String> {
    let (bin, _) = fixture_paths(cache_dir, bbox);
    if bin.exists() {
        return load_fixture(&bin);
    }
    let (full, stats) = fetch_full(bbox, proj, cache_dir)?;
    let c = thin_to(&full, budget_for(proj.size));
    save_fixture(&c, cache_dir, bbox, Some(&stats))?;
    Ok(c)
}

/// For the saved fixtures: the compact cloud in `fixture_dir` if present, else fetched with raw downloads
/// cached outside the repo (`$MAPGEN_LIDAR_CACHE`, default `<temp>/mapgen-lidar`) and saved compactly in
/// `fixture_dir`. `Ok(None)` when no 3DEP LiDAR covers the place.
pub fn for_fixture(bbox: (f64, f64, f64, f64), proj: &Projection, fixture_dir: &Path) -> Result<Option<Cloud>, String> {
    let (bin, _) = fixture_paths(fixture_dir, bbox);
    if bin.exists() {
        return load_fixture(&bin).map(Some);
    }
    let raw_cache = std::env::var_os("MAPGEN_LIDAR_CACHE").map(PathBuf::from).unwrap_or_else(|| std::env::temp_dir().join("mapgen-lidar"));
    match fetch_full(bbox, proj, &raw_cache) {
        Ok((full, stats)) => {
            let c = thin(&full);
            save_fixture(&c, fixture_dir, bbox, Some(&stats))?;
            Ok(Some(c))
        }
        Err(e) if e.starts_with("no USGS 3DEP") => Ok(None),
        Err(e) => Err(e),
    }
}

// ------------------------------------------------------------------------------------------------ fixture file

/// Compact files stay under this many bytes (a 300 m square: about 3 MB).
pub const FIXTURE_MAX_BYTES: usize = 3_000_000;
const MAGIC: &[u8; 8] = b"UL3DEP2\0";
/// Points are stored by 2.56 m tile with centimetre offsets in one byte each.
const TILE_CM: i64 = 256;

/// 3-bit class code of the compact file. Noise is never stored.
fn class_code(c: u8) -> u8 {
    match c {
        class::GROUND => 1,
        class::LOW_VEG => 2,
        class::MED_VEG => 3,
        class::HIGH_VEG => 4,
        class::BUILDING => 5,
        class::WATER => 6,
        class::BRIDGE => 7,
        _ => 0,
    }
}
const CODE_CLASS: [u8; 8] =
    [class::UNCLASSIFIED, class::GROUND, class::LOW_VEG, class::MED_VEG, class::HIGH_VEG, class::BUILDING, class::WATER, class::BRIDGE];

/// (return number, number of returns), 1 <= ret <= nret <= 7, as 0..28.
fn pair_code(ret: u8, nret: u8) -> u8 {
    let n = nret.clamp(1, 7);
    let r = ret.clamp(1, n);
    n * (n - 1) / 2 + (r - 1)
}
fn code_pair(c: u8) -> (u8, u8) {
    let mut n = 1u8;
    while (n + 1) * n / 2 <= c {
        n += 1;
    }
    (c - n * (n - 1) / 2 + 1, n)
}

fn put_varint(o: &mut Vec<u8>, mut v: u32) {
    loop {
        let b = (v & 0x7f) as u8;
        v >>= 7;
        if v == 0 {
            o.push(b);
            return;
        }
        o.push(b | 0x80);
    }
}
fn get_varint(b: &[u8], i: &mut usize) -> Result<u32, String> {
    let mut v = 0u32;
    for s in 0..5 {
        let x = *b.get(*i).ok_or("fixture truncated")?;
        *i += 1;
        v |= ((x & 0x7f) as u32) << (7 * s);
        if x & 0x80 == 0 {
            return Ok(v);
        }
    }
    Err("bad varint".into())
}

/// The compact encoding of a cloud (noise dropped; positions and heights to the centimetre).
///
/// Layout: magic `UL3DEP2\0`, u32 header length, header text (`key=value` lines), then one deflate stream of:
/// i64 origin (cm), i64 base height (cm), u32 tiles per side, u32 points, a varint point count per 2.56 m tile
/// (row-major from the south-west), then five byte planes over all points in tile order (points of a tile
/// sorted by x): x offset in the tile (cm, as the step from the previous point of the tile), y offset (cm),
/// height above the base (cm, low byte), (high byte), and `class code << 5 | return pair code`.
pub fn encode(c: &Cloud) -> Vec<u8> {
    let ox = -(BUFFER_M * 100.0).round() as i64;
    let tiles = ((c.size * 100.0 + 2.0 * BUFFER_M * 100.0) as i64 + TILE_CM) / TILE_CM;
    let pts: Vec<&Point> = c.points.iter().filter(|p| !class::is_noise(p.class)).collect();
    let zb = pts.iter().map(|p| (p.z as f64 * 100.0).round() as i64).min().unwrap_or(0);
    let mut keyed: Vec<(i64, i64, i64, i64, u8)> = pts
        .iter()
        .map(|p| {
            let x = ((p.x as f64 * 100.0).round() as i64 - ox).clamp(0, tiles * TILE_CM - 1);
            let y = ((p.y as f64 * 100.0).round() as i64 - ox).clamp(0, tiles * TILE_CM - 1);
            let z = ((p.z as f64 * 100.0).round() as i64 - zb).clamp(0, 65535);
            ((y / TILE_CM) * tiles + x / TILE_CM, x, y, z, class_code(p.class) << 5 | pair_code(p.ret, p.nret))
        })
        .collect();
    keyed.sort_unstable();
    let n = keyed.len();
    let mut body = Vec::with_capacity(n * 5 + 64 * 1024);
    body.extend_from_slice(&ox.to_le_bytes());
    body.extend_from_slice(&zb.to_le_bytes());
    body.extend_from_slice(&(tiles as u32).to_le_bytes());
    body.extend_from_slice(&(n as u32).to_le_bytes());
    let mut counts = vec![0u32; (tiles * tiles) as usize];
    for k in &keyed {
        counts[k.0 as usize] += 1;
    }
    for &cnt in &counts {
        put_varint(&mut body, cnt);
    }
    let mut planes: Vec<Vec<u8>> = (0..5).map(|_| Vec::with_capacity(n)).collect();
    let mut prev = (-1i64, 0i64);
    for &(t, x, y, z, k) in &keyed {
        let dx = x % TILE_CM;
        planes[0].push((dx - if prev.0 == t { prev.1 } else { 0 }) as u8);
        prev = (t, dx);
        planes[1].push((y % TILE_CM) as u8);
        planes[2].push((z & 0xff) as u8);
        planes[3].push((z >> 8) as u8);
        planes[4].push(k);
    }
    for p in &planes {
        body.extend_from_slice(p);
    }
    let header = format!(
        "work_unit={}\nyear={}\ndate={}\nraw_points={}\nsize={}\nbuffer={}\n",
        c.work_unit, c.year, c.date, c.raw_points, c.size, BUFFER_M
    );
    let mut o = Vec::new();
    o.extend_from_slice(MAGIC);
    o.extend_from_slice(&(header.len() as u32).to_le_bytes());
    o.extend_from_slice(header.as_bytes());
    o.extend_from_slice(&miniz_oxide::deflate::compress_to_vec(&body, 9));
    o
}

pub fn decode(b: &[u8]) -> Result<Cloud, String> {
    if b.len() < 12 || &b[0..8] != MAGIC {
        return Err("not a LiDAR fixture (or an older format)".into());
    }
    let hl = rd_u32(b, 8) as usize;
    if b.len() < 12 + hl {
        return Err("fixture truncated".into());
    }
    let header = String::from_utf8_lossy(&b[12..12 + hl]).to_string();
    let field = |k: &str| header.lines().find_map(|l| l.strip_prefix(&format!("{k}="))).unwrap_or("").to_string();
    let body = miniz_oxide::inflate::decompress_to_vec_with_limit(&b[12 + hl..], 64 << 20).map_err(|e| format!("fixture: {e:?}"))?;
    let b = &body[..];
    if b.len() < 24 {
        return Err("fixture truncated".into());
    }
    let ox = i64::from_le_bytes(b[0..8].try_into().unwrap());
    let zb = i64::from_le_bytes(b[8..16].try_into().unwrap());
    let tiles = rd_u32(b, 16) as i64;
    let n = rd_u32(b, 20) as usize;
    let mut i = 24;
    let mut counts = Vec::with_capacity((tiles * tiles) as usize);
    for _ in 0..tiles * tiles {
        counts.push(get_varint(b, &mut i)?);
    }
    if counts.iter().map(|&c| c as usize).sum::<usize>() != n || b.len() < i + n * 5 {
        return Err("fixture point count does not match".into());
    }
    let pl = |k: usize| &b[i + k * n..i + (k + 1) * n];
    let (px, py, zl, zh, kc) = (pl(0), pl(1), pl(2), pl(3), pl(4));
    let mut points = Vec::with_capacity(n);
    let mut q = 0;
    for (t, &cnt) in counts.iter().enumerate() {
        let (tx, ty) = (t as i64 % tiles, t as i64 / tiles);
        let mut dx = 0i64;
        for _ in 0..cnt {
            dx = (dx + px[q] as i64) & 0xff;
            let xc = tx * TILE_CM + dx + ox;
            let yc = ty * TILE_CM + py[q] as i64 + ox;
            let zc = (zl[q] as i64 | (zh[q] as i64) << 8) + zb;
            let (ret, nret) = code_pair(kc[q] & 0x1f);
            points.push(Point {
                x: (xc as f64 / 100.0) as f32,
                y: (yc as f64 / 100.0) as f32,
                z: (zc as f64 / 100.0) as f32,
                class: CODE_CLASS[(kc[q] >> 5) as usize],
                ret,
                nret,
            });
            q += 1;
        }
    }
    Ok(Cloud {
        points,
        size: field("size").parse().unwrap_or(300.0),
        work_unit: field("work_unit"),
        year: field("year").parse().unwrap_or(0),
        date: field("date"),
        raw_points: field("raw_points").parse().unwrap_or(0),
        raster: field("raster") == "1",
    })
}

/// Save the compact cloud for `bbox` in `dir` (`lidar_<s>_<w>_<n>_<e>.bin` + a `.txt` note).
pub fn save_fixture(c: &Cloud, dir: &Path, bbox: (f64, f64, f64, f64), stats: Option<&FetchStats>) -> Result<PathBuf, String> {
    let (bin, txt) = fixture_paths(dir, bbox);
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let bytes = encode(c);
    std::fs::write(&bin, &bytes).map_err(|e| e.to_string())?;
    let mut note = format!(
        "source: {ATTRIBUTION}\nwork unit: {} ({BUCKET}/{}/ept.json)\ncollection year: {} (from the work-unit name)\nacquired (GPS time, 1st-99th percentile of the points): {}\npoints in file: {} of {} in the square + {BUFFER_M} m buffer\n  kept first: lowest ground and highest return per {CELL} m cell, every return 0.4-3 m up, lowest raised return per cell; then the rest in a fixed pseudo-random order; noise dropped\nclasses kept: {:?}\nfile bytes: {}\n",
        c.work_unit,
        c.work_unit,
        c.year,
        if c.date.is_empty() { "unknown" } else { &c.date },
        c.points.len(),
        c.raw_points,
        c.class_counts(),
        bytes.len()
    );
    if let Some(s) = stats {
        note.push_str(&format!(
            "download: {} EPT nodes, {:.1} MB in {:.1} s; tried {}\n",
            s.nodes,
            s.bytes as f64 / 1e6,
            s.secs,
            s.tried.join(", ")
        ));
    }
    std::fs::write(&txt, note).map_err(|e| e.to_string())?;
    Ok(bin)
}

pub fn load_fixture(path: &Path) -> Result<Cloud, String> {
    decode(&std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?)
}

/// Deterministic 64-bit mix (splitmix64 finaliser).
fn mix(mut v: u64) -> u64 {
    v = (v ^ (v >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    v = (v ^ (v >> 27)).wrapping_mul(0x94d049bb133111eb);
    v ^ (v >> 31)
}

/// Thin a full-density cloud until its compact file fits [`FIXTURE_MAX_BYTES`], keeping first what the
/// products need: the lowest ground return of every 0.5 m cell (DTM) and the highest return of every raised
/// cell (DSM, roofs, tree tops); then every return 0.4-3 m above ground (fences, hedges, sheds); then the
/// lowest raised return of every cell (structure under canopy); then the rest in a fixed pseudo-random order.
/// Noise is dropped. A cloud already under the budget only loses its noise.
pub fn thin(c: &Cloud) -> Cloud {
    thin_to(c, FIXTURE_MAX_BYTES)
}

/// The fixture budget scaled to the square's area, so a live map keeps the point density the fixtures (300 m) were
/// tuned on: an 800 m map keeps ~7x the points, not the same 3 MB spread over 7x the ground.
pub fn budget_for(size: f64) -> usize {
    (FIXTURE_MAX_BYTES as f64 * (size / 300.0).powi(2).max(1.0)) as usize
}

/// [`thin`] to at most `max_bytes` of encoded cloud.
pub fn thin_to(c: &Cloud, max_bytes: usize) -> Cloud {
    let pts: Vec<Point> = c.points.iter().copied().filter(|p| !class::is_noise(p.class)).collect();
    let base = Cloud { points: pts, ..c.clone() };
    let full_bytes = encode(&base).len();
    if full_bytes <= max_bytes {
        return base;
    }
    let g = Grids::new(&base);
    let pts = &base.points;
    let n = pts.len();
    let mut prio = vec![3u8; n];
    let ncell = g.w * g.h;
    let mut low_g = vec![u32::MAX; ncell];
    let mut high = vec![u32::MAX; ncell];
    let mut low_e = vec![u32::MAX; ncell];
    for (i, p) in pts.iter().enumerate() {
        let Some(ci) = g.cell_of(p.x, p.y) else { continue };
        let h = g.hag[i];
        let better = |slot: &mut u32, lower: bool| {
            if *slot == u32::MAX || (lower && p.z < pts[*slot as usize].z) || (!lower && p.z > pts[*slot as usize].z) {
                *slot = i as u32;
            }
        };
        if p.class == class::GROUND {
            better(&mut low_g[ci], true);
        }
        if h > 0.3 {
            better(&mut high[ci], false);
        }
        if h > 3.0 {
            better(&mut low_e[ci], true);
        }
        if (0.4..3.0).contains(&h) && p.class != class::GROUND {
            prio[i] = 1;
        }
    }
    for (slots, pr) in [(&low_g, 0u8), (&high, 0), (&low_e, 2)] {
        for &s in slots.iter() {
            if s != u32::MAX {
                prio[s as usize] = prio[s as usize].min(pr);
            }
        }
    }
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by_key(|&i| (prio[i], mix(i as u64 ^ 0x5eed)));
    let take = |k: usize| -> Cloud {
        let mut idx: Vec<usize> = order[..k].to_vec();
        idx.sort_unstable();
        let mut kept: Vec<Point> = idx.into_iter().map(|i| pts[i]).collect();
        canonical(&mut kept);
        Cloud { points: kept, ..c.clone() }
    };
    // Largest prefix whose file fits: start a little above the bytes-per-point estimate, step down 2 %.
    let mut k = (((max_bytes as f64 / full_bytes as f64) * n as f64 * 1.15) as usize).min(n);
    loop {
        let t = take(k);
        if encode(&t).len() <= max_bytes || k < 1000 {
            return t;
        }
        k = k * 49 / 50;
    }
}

// ------------------------------------------------------------------------------------------------ grids

/// Gridded surfaces at [`CELL`] m over the square plus its buffer. Cell (i, j) covers
/// `ox + i*cell .. ox + (i+1)*cell` east and `oy + j*cell ..` north; index `j * w + i` (row 0 is south).
#[derive(Clone, Debug, PartialEq)]
pub struct Grids {
    pub cell: f32,
    pub ox: f32,
    pub oy: f32,
    pub w: usize,
    pub h: usize,
    /// Bare earth, metres (lowest ground return per cell; gaps filled from around).
    pub dtm: Vec<f32>,
    /// Highest return per cell (gaps filled from neighbours, then the DTM).
    pub dsm: Vec<f32>,
    /// `dsm - dtm`, never below 0.
    pub ndsm: Vec<f32>,
    pub ground_seen: Vec<bool>,
    /// Non-noise returns per cell.
    pub returns: Vec<u32>,
    /// Roof cells (from class 6 where the work unit classifies buildings, else from planarity).
    pub building: Vec<bool>,
    /// Raised vegetation cells (nDSM > 1 m, not roof).
    pub veg: Vec<bool>,
    /// Per cloud point: height above the DTM (NaN outside the grid).
    pub hag: Vec<f32>,
    /// Points by cell (CSR): `cell_pts[cell_start[c]..cell_start[c + 1]]` are indices into the cloud.
    pub cell_start: Vec<u32>,
    pub cell_pts: Vec<u32>,
    /// The work unit carries building and vegetation classes (else they come from point structure).
    pub classified: bool,
    /// Mean non-noise returns per square metre over the square.
    pub density: f32,
    /// From a raster surface model ([`Cloud::raster`]).
    pub raster: bool,
    /// The survey classes vegetation itself (swissSURFACE3D, IGN LiDAR HD), so a return's class tells a hedge from a
    /// fence. 3DEP's classes 3-5 are height bands of whatever is not ground or roof (fences included).
    pub veg_classed: bool,
    /// Per cell: returns 0.6-2.8 m up that are not ground, roof or noise, and of those the ones classed vegetation.
    pub band_n: Vec<u16>,
    pub band_veg: Vec<u16>,
    /// Per cell: the highest of those returns (NaN without): a fence's or hedge's top under tree cover, where the
    /// surface model holds the canopy.
    pub band_top: Vec<f32>,
}

impl Grids {
    pub fn cell_of(&self, x: f32, y: f32) -> Option<usize> {
        let i = ((x - self.ox) / self.cell).floor();
        let j = ((y - self.oy) / self.cell).floor();
        (i >= 0.0 && j >= 0.0 && (i as usize) < self.w && (j as usize) < self.h).then(|| j as usize * self.w + i as usize)
    }
    pub fn centre(&self, c: usize) -> Vec2 {
        Vec2::new(self.ox + ((c % self.w) as f32 + 0.5) * self.cell, self.oy + ((c / self.w) as f32 + 0.5) * self.cell)
    }
    pub fn dtm_at(&self, x: f32, y: f32) -> Option<f32> {
        self.cell_of(x, y).map(|c| self.dtm[c])
    }
    pub fn ndsm_at(&self, x: f32, y: f32) -> Option<f32> {
        self.cell_of(x, y).map(|c| self.ndsm[c])
    }
    /// Of the fence-height returns within `half` m of segment a-b, the share the survey classes vegetation; `None`
    /// where the survey does not class vegetation itself (3DEP's classes 3-5 are height bands of whatever is not ground
    /// or roof, and split pulses mark board fences under shrubs as often as hedges: Livermore) or there are under 6.
    pub fn veg_share_along(&self, a: Vec2, b: Vec2, half: f32) -> Option<f32> {
        if !self.veg_classed {
            return None;
        }
        let (x0, x1) = (a.x.min(b.x) - half, a.x.max(b.x) + half);
        let (y0, y1) = (a.y.min(b.y) - half, a.y.max(b.y) + half);
        let (i0, i1) = (((x0 - self.ox) / self.cell).floor().max(0.0) as usize, (((x1 - self.ox) / self.cell).ceil().max(0.0) as usize).min(self.w));
        let (j0, j1) = (((y0 - self.oy) / self.cell).floor().max(0.0) as usize, (((y1 - self.oy) / self.cell).ceil().max(0.0) as usize).min(self.h));
        let (mut n, mut v) = (0u32, 0u32);
        for j in j0..j1 {
            for i in i0..i1 {
                let c = j * self.w + i;
                if self.band_n[c] > 0 && dist_seg(self.centre(c), a, b) <= half {
                    n += self.band_n[c] as u32;
                    v += self.band_veg[c] as u32;
                }
            }
        }
        (n >= 6).then(|| v as f32 / n as f32)
    }
    fn pts_in(&self, c: usize) -> &[u32] {
        &self.cell_pts[self.cell_start[c] as usize..self.cell_start[c + 1] as usize]
    }

    pub fn new(cloud: &Cloud) -> Grids {
        let cell = CELL;
        let ox = -(BUFFER_M as f32);
        let w = ((cloud.size as f32 + 2.0 * BUFFER_M as f32) / cell).ceil() as usize;
        let h = w;
        let n = w * h;
        let mut g = Grids {
            cell,
            ox,
            oy: ox,
            w,
            h,
            dtm: vec![f32::NAN; n],
            dsm: vec![f32::NAN; n],
            ndsm: vec![0.0; n],
            ground_seen: vec![false; n],
            returns: vec![0; n],
            building: vec![false; n],
            veg: vec![false; n],
            hag: vec![f32::NAN; cloud.points.len()],
            cell_start: vec![0; n + 1],
            cell_pts: Vec::new(),
            classified: false,
            density: 0.0,
            raster: cloud.raster,
            veg_classed: matches!(cloud.work_unit.as_str(), "swissSURFACE3D" | "IGN_LiDAR_HD"),
            band_n: vec![0; n],
            band_veg: vec![0; n],
            band_top: vec![f32::NAN; n],
        };
        // CSR index and raw surfaces.
        let mut cells = vec![usize::MAX; cloud.points.len()];
        for (k, p) in cloud.points.iter().enumerate() {
            if class::is_noise(p.class) {
                continue;
            }
            let Some(c) = g.cell_of(p.x, p.y) else { continue };
            cells[k] = c;
            g.returns[c] += 1;
            if g.dsm[c].is_nan() || g.dsm[c] < p.z {
                g.dsm[c] = p.z;
            }
            if p.class == class::GROUND && (g.dtm[c].is_nan() || g.dtm[c] > p.z) {
                g.dtm[c] = p.z;
            }
        }
        let mut acc = 0u32;
        for c in 0..n {
            g.cell_start[c] = acc;
            acc += g.returns[c];
        }
        g.cell_start[n] = acc;
        let mut fill = g.cell_start.clone();
        g.cell_pts = vec![0; acc as usize];
        for (k, &c) in cells.iter().enumerate() {
            if c != usize::MAX {
                g.cell_pts[fill[c] as usize] = k as u32;
                fill[c] += 1;
            }
        }
        g.density = {
            let inner: u64 = (0..n)
                .filter(|&c| {
                    let p = g.centre(c);
                    p.x >= 0.0 && p.y >= 0.0 && p.x < cloud.size as f32 && p.y < cloud.size as f32
                })
                .map(|c| g.returns[c] as u64)
                .sum();
            inner as f32 / (cloud.size * cloud.size) as f32
        };
        // A cloud with too little ground (unclassified delivery): lowest return of each 2 m block stands in.
        let ground_cells = g.dtm.iter().filter(|v| v.is_finite()).count();
        if ground_cells < n / 50 {
            let b = 4;
            for bj in (0..h).step_by(b) {
                for bi in (0..w).step_by(b) {
                    let mut lo = f32::NAN;
                    let mut at = usize::MAX;
                    for j in bj..(bj + b).min(h) {
                        for i in bi..(bi + b).min(w) {
                            for &k in g.pts_in(j * w + i) {
                                let z = cloud.points[k as usize].z;
                                if lo.is_nan() || lo > z {
                                    lo = z;
                                    at = j * w + i;
                                }
                            }
                        }
                    }
                    if at != usize::MAX {
                        g.dtm[at] = lo;
                    }
                }
            }
        }
        g.ground_seen = g.dtm.iter().map(|v| v.is_finite()).collect();
        g.dtm = fill_holes(&g.dtm, w, h, 40);
        // DSM gaps: mean of observed neighbours (two passes), then bare earth.
        for _ in 0..2 {
            let prev = g.dsm.clone();
            for c in 0..n {
                if prev[c].is_finite() {
                    continue;
                }
                let (i, j) = ((c % w) as i64, (c / w) as i64);
                let (mut s, mut k) = (0.0f32, 0);
                for (di, dj) in [(-1, 0), (1, 0), (0, -1), (0, 1), (-1, -1), (1, 1), (-1, 1), (1, -1)] {
                    let (a, b) = (i + di, j + dj);
                    if a >= 0 && b >= 0 && (a as usize) < w && (b as usize) < h && prev[b as usize * w + a as usize].is_finite() {
                        s += prev[b as usize * w + a as usize];
                        k += 1;
                    }
                }
                if k >= 3 {
                    g.dsm[c] = s / k as f32;
                }
            }
        }
        for c in 0..n {
            if !g.dsm[c].is_finite() || g.dsm[c] < g.dtm[c] {
                g.dsm[c] = g.dtm[c];
            }
            g.ndsm[c] = (g.dsm[c] - g.dtm[c]).max(0.0);
        }
        for (k, &c) in cells.iter().enumerate() {
            if c != usize::MAX {
                g.hag[k] = cloud.points[k].z - g.dtm[c];
                let p = &cloud.points[k];
                if (0.6..=2.8).contains(&g.hag[k]) && p.class != class::GROUND && p.class != class::BUILDING {
                    g.band_n[c] = g.band_n[c].saturating_add(1);
                    if !(g.band_top[c] >= g.hag[k]) {
                        g.band_top[c] = g.hag[k];
                    }
                    if matches!(p.class, class::LOW_VEG | class::MED_VEG | class::HIGH_VEG) {
                        g.band_veg[c] = g.band_veg[c].saturating_add(1);
                    }
                }
            }
        }
        let n_b = cloud.points.iter().filter(|p| p.class == class::BUILDING).count();
        let n_v = cloud.points.iter().filter(|p| matches!(p.class, class::LOW_VEG | class::MED_VEG | class::HIGH_VEG)).count();
        g.classified = n_b * 200 >= cloud.points.len() && n_v * 200 >= cloud.points.len();
        g.classify(cloud);
        g
    }

    /// Roof and vegetation masks.
    fn classify(&mut self, cloud: &Cloud) {
        let (w, h) = (self.w, self.h);
        let n = w * h;
        let mut roof = vec![false; n];
        let mut resid = vec![f32::NAN; n];
        let mut multi = vec![f32::NAN; n];
        let mut nb = vec![0u32; n];
        let mut nv = vec![0u32; n];
        for c in 0..n {
            for &k in self.pts_in(c) {
                let p = &cloud.points[k as usize];
                if self.hag[k as usize] > 1.5 {
                    match p.class {
                        class::BUILDING => nb[c] += 1,
                        class::LOW_VEG | class::MED_VEG | class::HIGH_VEG => nv[c] += 1,
                        _ => {}
                    }
                }
            }
        }
        let mut xs: Vec<(f64, f64, f64)> = Vec::new();
        for c in 0..n {
            if self.ndsm[c] <= 1.0 {
                continue;
            }
            let (ci, cj) = ((c % w) as i64, (c / w) as i64);
            let ctr = self.centre(c);
            xs.clear();
            let (mut m, mut tot, mut sb, mut sv) = (0u32, 0u32, 0u32, 0u32);
            for dj in -1..=1i64 {
                for di in -1..=1i64 {
                    let (a, b) = (ci + di, cj + dj);
                    if a < 0 || b < 0 || a as usize >= w || b as usize >= h {
                        continue;
                    }
                    let cc = b as usize * w + a as usize;
                    sb += nb[cc];
                    sv += nv[cc];
                    for &k in self.pts_in(cc) {
                        let k = k as usize;
                        if self.hag[k] > 1.5 {
                            let p = &cloud.points[k];
                            tot += 1;
                            if p.nret > 1 {
                                m += 1;
                            }
                            xs.push(((p.x - ctr.x) as f64, (p.y - ctr.y) as f64, self.hag[k] as f64));
                        }
                    }
                }
            }
            if tot > 0 {
                multi[c] = m as f32 / tot as f32;
            }
            if let Some((_, rms)) = fit_plane(&xs) {
                resid[c] = rms as f32;
            }
            roof[c] = if self.classified {
                self.ndsm[c] > 2.0 && sb >= 1 && sb >= sv
            } else {
                self.ndsm[c] > 2.0 && tot >= 4 && resid[c] < 0.2 && multi[c] < 0.3
            };
        }
        let mut b = majority3(&roof, w, h);
        b = dilate(&erode(&b, w, h, 1), w, h, 1);
        b = erode(&dilate(&b, w, h, 2), w, h, 2);
        b = fill_enclosed(&b, w, h);
        b = drop_small(&b, w, h, (15.0 / (self.cell * self.cell)) as usize);
        let near_b = dilate(&b, w, h, 1);
        self.veg = (0..n)
            .map(|c| {
                self.ndsm[c] > 1.0
                    && !near_b[c]
                    && if self.classified {
                        nv[c] > 0 || nb[c] == 0 && (resid[c].is_nan() || resid[c] >= 0.2 || multi[c] >= 0.25)
                    } else {
                        multi[c].is_nan() || multi[c] >= 0.25 || resid[c].is_nan() || resid[c] >= 0.2 || self.ndsm[c] < 2.0
                    }
            })
            .collect();
        self.building = b;
    }

    /// Cells whose centre lies in `poly` shifted by `shift`.
    pub fn cells_in(&self, poly: &[Vec2], shift: Vec2) -> Vec<usize> {
        if poly.len() < 3 {
            return Vec::new();
        }
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for p in poly {
            x0 = x0.min(p.x + shift.x);
            y0 = y0.min(p.y + shift.y);
            x1 = x1.max(p.x + shift.x);
            y1 = y1.max(p.y + shift.y);
        }
        let i0 = (((x0 - self.ox) / self.cell).floor().max(0.0)) as usize;
        let j0 = (((y0 - self.oy) / self.cell).floor().max(0.0)) as usize;
        let i1 = (((x1 - self.ox) / self.cell).ceil().max(0.0) as usize).min(self.w);
        let j1 = (((y1 - self.oy) / self.cell).ceil().max(0.0) as usize).min(self.h);
        let mut out = Vec::new();
        for j in j0..j1 {
            for i in i0..i1 {
                let c = j * self.w + i;
                let p = self.centre(c);
                if crate::features::point_in(Vec2::new(p.x - shift.x, p.y - shift.y), poly) {
                    out.push(c);
                }
            }
        }
        out
    }
}

/// Least-squares plane z = a x + b y + c through `pts`; returns ((a, b, c), rms residual).
fn fit_plane(pts: &[(f64, f64, f64)]) -> Option<((f64, f64, f64), f64)> {
    if pts.len() < 4 {
        return None;
    }
    let n = pts.len() as f64;
    let (mx, my, mz) = pts.iter().fold((0.0, 0.0, 0.0), |a, p| (a.0 + p.0, a.1 + p.1, a.2 + p.2));
    let (mx, my, mz) = (mx / n, my / n, mz / n);
    let (mut sxx, mut sxy, mut syy, mut sxz, mut syz) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for &(x, y, z) in pts {
        let (x, y, z) = (x - mx, y - my, z - mz);
        sxx += x * x;
        sxy += x * y;
        syy += y * y;
        sxz += x * z;
        syz += y * z;
    }
    let det = sxx * syy - sxy * sxy;
    if det.abs() < 1e-9 * (sxx + syy).max(1e-12).powi(2) || det.abs() < 1e-12 {
        return None;
    }
    let a = (sxz * syy - syz * sxy) / det;
    let b = (syz * sxx - sxz * sxy) / det;
    let c = mz - a * mx - b * my;
    let ss: f64 = pts.iter().map(|&(x, y, z)| (z - (a * x + b * y + c)).powi(2)).sum();
    Some(((a, b, c), (ss / n).sqrt()))
}

/// Fill NaN cells: averages up a resolution pyramid, then down again, then `iters` Laplace passes over the
/// filled cells only (observed cells stay as they are).
fn fill_holes(v: &[f32], w: usize, h: usize, iters: usize) -> Vec<f32> {
    if v.iter().all(|x| x.is_finite()) {
        return v.to_vec();
    }
    if !v.iter().any(|x| x.is_finite()) {
        return vec![0.0; v.len()];
    }
    let mut levels: Vec<(Vec<f32>, usize, usize)> = vec![(v.to_vec(), w, h)];
    while levels.last().unwrap().0.iter().any(|x| !x.is_finite()) && levels.last().unwrap().1 > 1 {
        let (p, pw, ph) = levels.last().unwrap();
        let (nw, nh) = (pw.div_ceil(2), ph.div_ceil(2));
        let mut q = vec![f32::NAN; nw * nh];
        for j in 0..nh {
            for i in 0..nw {
                let (mut s, mut k) = (0.0f32, 0);
                for (a, b) in [(2 * i, 2 * j), (2 * i + 1, 2 * j), (2 * i, 2 * j + 1), (2 * i + 1, 2 * j + 1)] {
                    if a < *pw && b < *ph && p[b * pw + a].is_finite() {
                        s += p[b * pw + a];
                        k += 1;
                    }
                }
                if k > 0 {
                    q[j * nw + i] = s / k as f32;
                }
            }
        }
        levels.push((q, nw, nh));
    }
    for l in (0..levels.len() - 1).rev() {
        let (up, uw, _) = (levels[l + 1].0.clone(), levels[l + 1].1, levels[l + 1].2);
        let (cur, cw, ch) = &mut levels[l];
        for j in 0..*ch {
            for i in 0..*cw {
                if !cur[j * *cw + i].is_finite() {
                    cur[j * *cw + i] = up[(j / 2) * uw + i / 2];
                }
            }
        }
    }
    let mut out = levels.swap_remove(0).0;
    let holes: Vec<usize> = (0..w * h).filter(|&c| !v[c].is_finite()).collect();
    for _ in 0..iters {
        let prev = out.clone();
        for &c in &holes {
            let (i, j) = (c % w, c / w);
            let (mut s, mut k) = (0.0f32, 0);
            if i > 0 {
                s += prev[c - 1];
                k += 1;
            }
            if i + 1 < w {
                s += prev[c + 1];
                k += 1;
            }
            if j > 0 {
                s += prev[c - w];
                k += 1;
            }
            if j + 1 < h {
                s += prev[c + w];
                k += 1;
            }
            out[c] = s / k as f32;
        }
    }
    out
}

fn majority3(m: &[bool], w: usize, h: usize) -> Vec<bool> {
    (0..w * h)
        .map(|c| {
            let (i, j) = ((c % w) as i64, (c / w) as i64);
            let mut k = 0;
            for dj in -1..=1 {
                for di in -1..=1 {
                    let (a, b) = (i + di, j + dj);
                    if a >= 0 && b >= 0 && (a as usize) < w && (b as usize) < h && m[b as usize * w + a as usize] {
                        k += 1;
                    }
                }
            }
            k >= 5
        })
        .collect()
}

fn dilate(m: &[bool], w: usize, h: usize, r: usize) -> Vec<bool> {
    let mut cur = m.to_vec();
    for _ in 0..r {
        let prev = cur.clone();
        for c in 0..w * h {
            if prev[c] {
                continue;
            }
            let (i, j) = (c % w, c / w);
            cur[c] = (i > 0 && prev[c - 1]) || (i + 1 < w && prev[c + 1]) || (j > 0 && prev[c - w]) || (j + 1 < h && prev[c + w]);
        }
    }
    cur
}

fn erode(m: &[bool], w: usize, h: usize, r: usize) -> Vec<bool> {
    let inv: Vec<bool> = m.iter().map(|v| !v).collect();
    dilate(&inv, w, h, r).iter().map(|v| !v).collect()
}

/// Fill holes not connected to the grid border.
fn fill_enclosed(m: &[bool], w: usize, h: usize) -> Vec<bool> {
    let mut outside = vec![false; w * h];
    let mut stack: Vec<usize> = (0..w * h).filter(|&c| !m[c] && (c % w == 0 || c % w == w - 1 || c / w == 0 || c / w == h - 1)).collect();
    for &c in &stack {
        outside[c] = true;
    }
    while let Some(c) = stack.pop() {
        let (i, j) = (c % w, c / w);
        let mut nb = Vec::with_capacity(4);
        if i > 0 {
            nb.push(c - 1);
        }
        if i + 1 < w {
            nb.push(c + 1);
        }
        if j > 0 {
            nb.push(c - w);
        }
        if j + 1 < h {
            nb.push(c + w);
        }
        for d in nb {
            if !m[d] && !outside[d] {
                outside[d] = true;
                stack.push(d);
            }
        }
    }
    (0..w * h).map(|c| m[c] || !outside[c]).collect()
}

/// 4-connected components of `m`: (label per cell, 0 = none; sizes by label - 1).
fn components(m: &[bool], w: usize, h: usize) -> (Vec<u32>, Vec<usize>) {
    let mut lab = vec![0u32; w * h];
    let mut sizes = Vec::new();
    for s in 0..w * h {
        if !m[s] || lab[s] != 0 {
            continue;
        }
        let id = sizes.len() as u32 + 1;
        let mut stack = vec![s];
        lab[s] = id;
        let mut k = 0;
        while let Some(c) = stack.pop() {
            k += 1;
            let (i, j) = (c % w, c / w);
            for (ok, d) in [(i > 0, c.wrapping_sub(1)), (i + 1 < w, c + 1), (j > 0, c.wrapping_sub(w)), (j + 1 < h, c + w)] {
                if ok && m[d] && lab[d] == 0 {
                    lab[d] = id;
                    stack.push(d);
                }
            }
        }
        sizes.push(k);
    }
    (lab, sizes)
}

fn drop_small(m: &[bool], w: usize, h: usize, min_cells: usize) -> Vec<bool> {
    let (lab, sizes) = components(m, w, h);
    lab.iter().map(|&l| l != 0 && sizes[l as usize - 1] >= min_cells).collect()
}

fn median(v: &mut [f32]) -> Option<f32> {
    if v.is_empty() {
        return None;
    }
    v.sort_by(|a, b| a.total_cmp(b));
    Some(v[v.len() / 2])
}

fn pct(sorted: &[f32], q: f32) -> f32 {
    sorted[((sorted.len() - 1) as f32 * q).round() as usize]
}

/// (min, median, max) of the nDSM (height above ground, metres) over the cells inside `polygon`.
/// A patio reads (0, 0, ~0.2), a shed ~(0, 2.4, 2.8), a hedge 1-3 m, a lawn 0.
pub fn height_stats(g: &Grids, polygon: &[Vec2]) -> Option<(f32, f32, f32)> {
    let mut v: Vec<f32> = g.cells_in(polygon, Vec2::new(0.0, 0.0)).into_iter().map(|c| g.ndsm[c]).collect();
    if v.is_empty() {
        // Smaller than a cell: the cell under its centroid.
        let n = polygon.len().max(1) as f32;
        let c = Vec2::new(polygon.iter().map(|p| p.x).sum::<f32>() / n, polygon.iter().map(|p| p.y).sum::<f32>() / n);
        return g.ndsm_at(c.x, c.y).map(|z| (z, z, z));
    }
    v.sort_by(|a, b| a.total_cmp(b));
    Some((v[0], v[v.len() / 2], v[v.len() - 1]))
}

// ------------------------------------------------------------------------------------------------ roofs

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum RoofShape {
    Flat,
    Gabled,
    Hipped,
    /// One sloped plane (shed / lean-to).
    Skillion,
    Complex,
}

/// One roof plane found by RANSAC.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RoofPlane {
    /// Share of the roof points on it.
    pub share: f32,
    pub slope_deg: f32,
    /// Compass bearing (degrees, 0 = north, clockwise) the plane faces downhill.
    pub azimuth_deg: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RoofFit {
    pub shape: RoofShape,
    /// Where the returns form a flat one-storey part and a roof band a storey or more above it (a townhouse row with
    /// its garages under the same outline): the upper roof's eave. Only rows use it; on a detached house the low part
    /// is as often a porch in front of a main roof the main eave already reads right.
    pub wing_eave_m: Option<f32>,
    /// Share of the roof returns in the upper part of a two-part roof.
    pub wing_share: f32,
    /// Eave (low edge of the main sloped plane; top of a flat roof) and ridge (98th percentile of the roof
    /// returns) above the ground around the building, metres.
    pub eave_m: f32,
    pub ridge_m: f32,
    /// Slope of the largest plane, degrees (0 for flat).
    pub pitch_deg: f32,
    /// Ridge line direction (unit, x east / y north, x >= 0) for sloped roofs.
    pub ridge_dir: Option<Vec2>,
    /// Ridge compass bearing in 0..180 degrees.
    pub ridge_azimuth_deg: Option<f32>,
    /// From the eave height, [`storeys_from_eave`].
    pub storeys: u8,
    /// Roof returns used.
    pub points: usize,
    /// RMS distance of the roof points to their plane, metres.
    pub fit_rms_m: f32,
    /// Share of roof points on the major planes.
    pub cover: f32,
    /// The major planes (share >= 12 %), largest first.
    pub planes: Vec<RoofPlane>,
    /// Shift applied to the footprint to sit it on the LiDAR roof (metres east, north).
    pub shift: Vec2,
    /// Ground height used (DTM median in a ring 1-3 m outside the footprint), metres.
    pub ground_z: f32,
    /// Share of the shifted footprint's cells on the LiDAR roof mask.
    pub mask_cover: f32,
}

/// Storeys under an eave `eave_m` above grade: 2.9 m per storey above a first floor raised about 1.2 m
/// (basement houses). Fitted to the Massachusetts assessor storeys of the Arlington and Framingham fixtures:
/// 76 % agree (the reference's slab-on-grade `(eave + 0.3) / 2.9` gets 57 %).
pub fn storeys_from_eave(eave_m: f32) -> u8 {
    ((eave_m - 1.2) / 2.9).round().clamp(1.0, 60.0) as u8
}

/// The eave height that parts one-storey homes from two-storey ones in a place, from the place's own measured eaves:
/// the cut between the two groups they fall in (two-means), where they do fall in two: 8+ eaves, each group a tenth of
/// them, means 1.8 m or more apart, the cut 3.6-6 m up and a real gap at it (a tenth of the eaves or fewer within
/// 0.4 m: Livermore 8 %, Bern 6 %; Bordeaux's echoppes run on from 2.6 to 5.4 m without one). Storey heights differ by building tradition - framed North
/// American homes are lower a storey (Livermore: one storey under 3.5 m, two from 5.2 m), European masonry taller
/// (Bern's raised ground floors reach 4.5 m at one storey, Bordeaux's echoppes 5.2 m under an attic room) - and the
/// local eaves show which. Else 5.55 m.
pub fn storey_cut(eaves: &[f32]) -> f32 {
    let mut s: Vec<f32> = eaves.iter().copied().filter(|e| (2.2..=9.0).contains(e)).collect();
    if s.len() < 8 {
        return 5.55;
    }
    s.sort_by(|a, b| a.total_cmp(b));
    let n = s.len();
    let min_group = (n / 10).max(3);
    let mut best: Option<(f32, usize)> = None;
    for k in min_group..=n - min_group {
        let (lo, hi) = (&s[..k], &s[k..]);
        let (ml, mh) = (lo.iter().sum::<f32>() / k as f32, hi.iter().sum::<f32>() / (n - k) as f32);
        let sse: f32 = lo.iter().map(|x| (x - ml).powi(2)).sum::<f32>() + hi.iter().map(|x| (x - mh).powi(2)).sum::<f32>();
        if best.is_none_or(|(b, _)| sse < b) {
            best = Some((sse, k));
        }
    }
    let Some((_, k)) = best else { return 5.55 };
    let (ml, mh) = (s[..k].iter().sum::<f32>() / k as f32, s[k..].iter().sum::<f32>() / (n - k) as f32);
    let cut = (s[k - 1] + s[k]) / 2.0;
    let near = s.iter().filter(|e| (cut - 0.4..cut + 0.4).contains(*e)).count();
    if mh - ml >= 1.8 && (3.6..=6.0).contains(&cut) && near * 10 <= n {
        cut
    } else {
        5.55
    }
}

/// Storeys under an eave, with `cut` (see [`storey_cut`]) the line between one storey and two.
pub fn storeys_from_eave_cut(eave_m: f32, cut: f32) -> u8 {
    if eave_m < cut {
        1
    } else {
        ((eave_m - 1.2) / 2.9).round().clamp(2.0, 60.0) as u8
    }
}

/// xorshift64* (seeded; RANSAC and nothing else).
struct Rng(u64);
impl Rng {
    fn new(seed: u64) -> Rng {
        Rng(mix(seed) | 1)
    }
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545F4914F6CDD1D)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

fn dist_seg(p: Vec2, a: Vec2, b: Vec2) -> f32 {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let l2 = dx * dx + dy * dy;
    let t = if l2 < 1e-12 { 0.0 } else { (((p.x - a.x) * dx + (p.y - a.y) * dy) / l2).clamp(0.0, 1.0) };
    (p.x - a.x - dx * t).hypot(p.y - a.y - dy * t)
}

fn dist_boundary(p: Vec2, poly: &[Vec2]) -> f32 {
    (0..poly.len()).map(|i| dist_seg(p, poly[i], poly[(i + 1) % poly.len()])).fold(f32::MAX, f32::min)
}

/// Best shift (within `max_m`, 0.5 m steps) of a footprint onto the LiDAR roof mask: most roof cells inside,
/// fewest in a 1 m ring outside, a small cost per metre moved. Returns (shift, inside share at that shift).
pub fn register(g: &Grids, footprint: &[Vec2], max_m: f32) -> (Vec2, f32) {
    let k = (max_m / g.cell).round() as i64;
    let base = g.cells_in(footprint, Vec2::new(0.0, 0.0));
    if base.is_empty() {
        return (Vec2::new(0.0, 0.0), 0.0);
    }
    // The ring: cells within 1 m outside the footprint.
    let inside: std::collections::BTreeSet<usize> = base.iter().copied().collect();
    let r = (1.0 / g.cell).round() as i64;
    let mut ring = std::collections::BTreeSet::new();
    for &c in &base {
        let (i, j) = ((c % g.w) as i64, (c / g.w) as i64);
        for dj in -r..=r {
            for di in -r..=r {
                let (a, b) = (i + di, j + dj);
                if a >= 0 && b >= 0 && (a as usize) < g.w && (b as usize) < g.h {
                    let d = b as usize * g.w + a as usize;
                    if !inside.contains(&d) {
                        ring.insert(d);
                    }
                }
            }
        }
    }
    let ring: Vec<usize> = ring.into_iter().collect();
    let at = |c: usize, di: i64, dj: i64| -> bool {
        let (i, j) = ((c % g.w) as i64 + di, (c / g.w) as i64 + dj);
        i >= 0 && j >= 0 && (i as usize) < g.w && (j as usize) < g.h && g.building[j as usize * g.w + i as usize]
    };
    let mut best = (f32::MIN, 0i64, 0i64, 0.0f32);
    for dj in -k..=k {
        for di in -k..=k {
            let a = base.iter().filter(|&&c| at(c, di, dj)).count() as f32 / base.len() as f32;
            let b = if ring.is_empty() { 0.0 } else { ring.iter().filter(|&&c| at(c, di, dj)).count() as f32 / ring.len() as f32 };
            let s = a - b - 0.005 * ((di * di + dj * dj) as f32).sqrt() * g.cell;
            if s > best.0 + 1e-6 {
                best = (s, di, dj, a);
            }
        }
    }
    (Vec2::new(best.1 as f32 * g.cell, best.2 as f32 * g.cell), best.3)
}

/// The shift (metres east, north) that best moves all `footprints` together onto the LiDAR roof mask,
/// searched within `max_m` in 0.5 m steps. 3DEP clouds and OSM outlines often disagree by 1-3 m (datum
/// realisation, tracing on leaning roofs); `cloud.translate(-shift)` puts the cloud in the footprints' frame.
pub fn registration(g: &Grids, footprints: &[&[Vec2]], max_m: f32) -> Vec2 {
    let mut inside = vec![false; g.w * g.h];
    for fp in footprints {
        for c in g.cells_in(fp, Vec2::new(0.0, 0.0)) {
            inside[c] = true;
        }
    }
    let ring_m = dilate(&inside, g.w, g.h, 2);
    let base: Vec<usize> = (0..g.w * g.h).filter(|&c| inside[c]).collect();
    let ring: Vec<usize> = (0..g.w * g.h).filter(|&c| ring_m[c] && !inside[c]).collect();
    if base.is_empty() {
        return Vec2::new(0.0, 0.0);
    }
    let k = (max_m / g.cell).round() as i64;
    let at = |c: usize, di: i64, dj: i64| -> bool {
        let (i, j) = ((c % g.w) as i64 + di, (c / g.w) as i64 + dj);
        i >= 0 && j >= 0 && (i as usize) < g.w && (j as usize) < g.h && g.building[j as usize * g.w + i as usize]
    };
    let mut best = (f32::MIN, 0i64, 0i64);
    for dj in -k..=k {
        for di in -k..=k {
            let a = base.iter().filter(|&&c| at(c, di, dj)).count() as f32 / base.len() as f32;
            let b = ring.iter().filter(|&&c| at(c, di, dj)).count() as f32 / ring.len().max(1) as f32;
            let s = a - b - 0.005 * ((di * di + dj * dj) as f32).sqrt() * g.cell;
            if s > best.0 + 1e-6 {
                best = (s, di, dj);
            }
        }
    }
    // A shift that covers less of the footprints with roof returns is not a better fit, only a ring with fewer
    // eaves and unmapped neighbours (attached rows: Bordeaux's échoppes moved 1.4 m that way).
    let inside_share = |di: i64, dj: i64| base.iter().filter(|&&c| at(c, di, dj)).count() as f32 / base.len() as f32;
    if inside_share(best.1, best.2) < inside_share(0, 0) {
        return Vec2::new(0.0, 0.0);
    }
    Vec2::new(best.1 as f32 * g.cell, best.2 as f32 * g.cell)
}

/// RANSAC planes: up to 6, 0.15 m threshold, 250 tries each, near-vertical planes (walls) rejected.
/// Each plane: (plane, rms of its inliers, inlier count, 5th-percentile height of its inliers).
fn ransac_planes(pts: &[(f64, f64, f64)], rng: &mut Rng) -> Vec<(RoofPlane, f64, usize, f32)> {
    let total = pts.len();
    let min_in = (total as f64 * 0.08).max(25.0) as usize;
    let mut left: Vec<usize> = (0..total).collect();
    let mut out = Vec::new();
    while left.len() >= min_in && out.len() < 6 {
        let mut best: Option<Vec<usize>> = None;
        for _ in 0..250 {
            let s = [left[rng.below(left.len())], left[rng.below(left.len())], left[rng.below(left.len())]];
            let (p0, p1, p2) = (pts[s[0]], pts[s[1]], pts[s[2]]);
            let u = (p1.0 - p0.0, p1.1 - p0.1, p1.2 - p0.2);
            let v = (p2.0 - p0.0, p2.1 - p0.1, p2.2 - p0.2);
            let nrm = (u.1 * v.2 - u.2 * v.1, u.2 * v.0 - u.0 * v.2, u.0 * v.1 - u.1 * v.0);
            let nn = (nrm.0 * nrm.0 + nrm.1 * nrm.1 + nrm.2 * nrm.2).sqrt();
            if nn < 1e-6 || nrm.2.abs() / nn < 0.3 {
                continue;
            }
            let nrm = (nrm.0 / nn, nrm.1 / nn, nrm.2 / nn);
            let inl: Vec<usize> = left
                .iter()
                .copied()
                .filter(|&i| {
                    let p = pts[i];
                    ((p.0 - p0.0) * nrm.0 + (p.1 - p0.1) * nrm.1 + (p.2 - p0.2) * nrm.2).abs() < 0.15
                })
                .collect();
            if best.as_ref().is_none_or(|b| inl.len() > b.len()) {
                best = Some(inl);
            }
        }
        let Some(inl) = best.filter(|b| b.len() >= min_in) else { break };
        let q: Vec<(f64, f64, f64)> = inl.iter().map(|&i| pts[i]).collect();
        let Some(((a, b, _), rms)) = fit_plane(&q) else { break };
        let slope = (a.hypot(b)).atan().to_degrees();
        let az = ((-a).atan2(-b).to_degrees() + 360.0) % 360.0;
        let mut zs: Vec<f32> = q.iter().map(|p| p.2 as f32).collect();
        zs.sort_by(|a, b| a.total_cmp(b));
        out.push((
            RoofPlane { share: inl.len() as f32 / total as f32, slope_deg: slope as f32, azimuth_deg: az as f32 },
            rms,
            inl.len(),
            pct(&zs, 0.05),
        ));
        let set: std::collections::BTreeSet<usize> = inl.into_iter().collect();
        left.retain(|i| !set.contains(i));
    }
    out
}

fn ang_diff(a: f32, b: f32) -> f32 {
    let d = (a - b).rem_euclid(360.0);
    d.min(360.0 - d)
}

/// The reference's rules on the major planes (share >= 12 %).
fn roof_shape(planes: &[RoofPlane]) -> RoofShape {
    let major: Vec<&RoofPlane> = planes.iter().filter(|p| p.share >= 0.12).collect();
    if major.is_empty() {
        return RoofShape::Complex;
    }
    let flat_share: f32 = major.iter().filter(|p| p.slope_deg < 6.0).map(|p| p.share).sum();
    let mut sloped: Vec<&&RoofPlane> = major.iter().filter(|p| p.slope_deg >= 6.0).collect();
    if sloped.is_empty() {
        return RoofShape::Flat;
    }
    sloped.sort_by(|a, b| b.share.total_cmp(&a.share));
    let mut azs: Vec<f32> = Vec::new();
    for p in &sloped {
        if azs.iter().all(|&a| ang_diff(p.azimuth_deg, a) > 35.0) {
            azs.push(p.azimuth_deg);
        }
    }
    let cover: f32 = major.iter().map(|p| p.share).sum();
    if flat_share > 0.25 {
        return RoofShape::Complex;
    }
    match azs.len() {
        1 if cover > 0.6 => RoofShape::Skillion,
        2 if ang_diff(azs[0], azs[1]) > 145.0 => RoofShape::Gabled,
        3 | 4 => RoofShape::Hipped,
        _ => RoofShape::Complex,
    }
}

/// Fit the roof over an OSM (or any) footprint in map metres. The footprint is first shifted (up to 2.5 m)
/// onto the LiDAR roof mask, since OSM outlines are often 1-2 m off. `None` when fewer than 20 roof
/// returns fall inside.
pub fn roof_of(cloud: &Cloud, g: &Grids, footprint: &[Vec2]) -> Option<RoofFit> {
    if footprint.len() < 3 {
        return None;
    }
    let small = sim::map::signed_area(footprint).abs() < 40.0;
    let (shift, mask_cover) = register(g, footprint, 2.5);
    let fp: Vec<Vec2> = footprint.iter().map(|p| Vec2::new(p.x + shift.x, p.y + shift.y)).collect();
    let cells = g.cells_in(footprint, shift);
    if cells.is_empty() {
        return None;
    }
    // Ground: DTM median over observed ground 1-3 m outside.
    let n = fp.len() as f32;
    let ctr = Vec2::new(fp.iter().map(|p| p.x).sum::<f32>() / n, fp.iter().map(|p| p.y).sum::<f32>() / n);
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for p in &fp {
        x0 = x0.min(p.x);
        y0 = y0.min(p.y);
        x1 = x1.max(p.x);
        y1 = y1.max(p.y);
    }
    let mut ring = Vec::new();
    let mut inner_dtm = Vec::new();
    let (i0, j0) = (((x0 - 3.0 - g.ox) / g.cell).floor().max(0.0) as usize, ((y0 - 3.0 - g.oy) / g.cell).floor().max(0.0) as usize);
    let (i1, j1) = ((((x1 + 3.0 - g.ox) / g.cell).ceil().max(0.0)) as usize, (((y1 + 3.0 - g.oy) / g.cell).ceil().max(0.0)) as usize);
    for j in j0..j1.min(g.h) {
        for i in i0..i1.min(g.w) {
            let c = j * g.w + i;
            let p = g.centre(c);
            if crate::features::point_in(p, &fp) {
                inner_dtm.push(g.dtm[c]);
                continue;
            }
            let d = dist_boundary(p, &fp);
            if (1.0..=3.0).contains(&d) && g.ground_seen[c] && !g.building[c] {
                ring.push(g.dtm[c]);
            }
        }
    }
    let ground_z = if ring.len() >= 4 { median(&mut ring)? } else { median(&mut inner_dtm)? };
    // Roof returns: inside, 0.3 m in from the edge, raised, not vegetation; single returns unless classed building.
    let collect = |allow_veg: bool| {
        let mut pts: Vec<(f64, f64, f64)> = Vec::new();
        for &c in &cells {
            if g.veg[c] && !allow_veg {
                continue;
            }
            for &k in g.pts_in(c) {
                let p = &cloud.points[k as usize];
                let h = p.z - ground_z;
                let veg_class = matches!(p.class, class::LOW_VEG | class::MED_VEG | class::HIGH_VEG);
                if h < 1.5 || p.class == class::GROUND || (veg_class && !allow_veg) {
                    continue;
                }
                // A low-density survey's classifier can put a whole roof in vegetation: then single returns 2-9 m up
                // (a roof, not a canopy, which returns several) stand for it.
                if allow_veg && veg_class && !(p.nret == 1 && (2.0..=9.0).contains(&h)) {
                    continue;
                }
                if !(p.class == class::BUILDING || p.nret == 1) {
                    continue;
                }
                let q = Vec2::new(p.x, p.y);
                if dist_boundary(q, &fp) < 0.3 {
                    continue;
                }
                pts.push(((p.x - ctr.x) as f64, (p.y - ctr.y) as f64, h as f64));
            }
        }
        pts
    };
    let mut pts = collect(false);
    if pts.len() < 20 {
        pts = collect(true);
    }
    if pts.len() < 20 {
        return None;
    }
    // Same roof, same answer: seed from the footprint's position, sample a fixed subset.
    let seed = ((ctr.x * 100.0).round() as i64 as u64).wrapping_mul(0x9E3779B97F4A7C15) ^ ((ctr.y * 100.0).round() as i64 as u64);
    let mut rng = Rng::new(seed);
    let mut sample = pts.clone();
    if sample.len() > 4000 {
        let mut idx: Vec<usize> = (0..sample.len()).collect();
        idx.sort_by_key(|&i| mix(i as u64 ^ seed));
        idx.truncate(4000);
        idx.sort_unstable();
        sample = idx.into_iter().map(|i| pts[i]).collect();
    }
    let planes = ransac_planes(&sample, &mut rng);
    let mut shape = roof_shape(&planes.iter().map(|p| p.0).collect::<Vec<_>>());
    let mut major: Vec<(RoofPlane, f64, usize, f32)> = planes.iter().copied().filter(|p| p.0.share >= 0.12).collect();
    major.sort_by(|a, b| b.0.share.total_cmp(&a.0.share));
    let mut hs: Vec<f32> = pts.iter().map(|p| p.2 as f32).collect();
    hs.sort_by(|a, b| a.total_cmp(b));
    let (p10, p95, p98) = (pct(&hs, 0.10), pct(&hs, 0.95), pct(&hs, 0.98));
    // Eave: the low edge of the largest sloped plane (porches, wings and dormers are other planes), else
    // the 10th percentile; a flat roof's eave is its top.
    // A flat roof's top is its 95th percentile, unless on a small roof that stands 1.5 m or more over the median: then
    // it holds the eaves or branches of what is next to it (Bern: 2.5 m garages read 7 m), and the median is the roof.
    let flat_top = if small && p95 - pct(&hs, 0.5) > 1.5 { pct(&hs, 0.5) } else { p95 };
    let mut eave = match (shape, major.iter().find(|p| p.0.slope_deg >= 6.0)) {
        (RoofShape::Flat, _) => flat_top,
        (_, Some(p)) => p.3.max(p10),
        _ => p10,
    };
    let half_width = {
        let mut best = f32::MAX;
        for i in 0..fp.len() {
            let (a, b) = (fp[i], fp[(i + 1) % fp.len()]);
            let l = (b.x - a.x).hypot(b.y - a.y);
            if l < 0.5 {
                continue;
            }
            let (d, nrm) = (Vec2::new((b.x - a.x) / l, (b.y - a.y) / l), Vec2::new(-(b.y - a.y) / l, (b.x - a.x) / l));
            let ext = |v: Vec2| fp.iter().fold((f32::MAX, f32::MIN), |(lo, hi), p| (lo.min(p.x * v.x + p.y * v.y), hi.max(p.x * v.x + p.y * v.y)));
            let (u, w) = (ext(d), ext(nrm));
            best = best.min((u.1 - u.0).min(w.1 - w.0) / 2.0);
        }
        best
    };
    // A ground-floor skirt or porch roof round a two-storey house: the outer 1-1.5 m sits at one storey and everything
    // further in a storey higher. The main roof's eave is where it starts, 1.5 m in.
    let mut wing_eave = None;
    let mut wing_share = 0.0f32;
    if shape != RoofShape::Flat {
        let mut inner: Vec<f32> = pts
            .iter()
            .filter(|p| dist_boundary(Vec2::new(ctr.x + p.0 as f32, ctr.y + p.1 as f32), &fp) >= 1.5)
            .map(|p| p.2 as f32)
            .collect();
        inner.sort_by(|a, b| a.total_cmp(b));
        // Or a lower wing (a garage, a covered patio) under the same footprint: when most of the roof stands more than
        // a storey above that eave, the main roof's eave is the lowest of it.
        let mut high: Vec<f32> = hs.iter().copied().filter(|h| *h > eave + 2.0).collect();
        high.sort_by(|a, b| a.total_cmp(b));
        // A flat low wing beside a taller main roof splits the returns in two clusters with a gap between (a sloped or
        // hipped one-storey roof spreads them smoothly from eave to ridge): a jump of 1.5 m or more between neighbouring
        // deciles, with at least 30 % above it.
        let deciles: Vec<f32> = (1..=9).map(|k| pct(&hs, k as f32 / 10.0)).collect();
        let low_flat = deciles.windows(2).enumerate().any(|(k, w)| w[1] - w[0] >= 1.5 && k + 1 <= 7);
        // The upper part must be a roof (a band a few metres deep), not branches over the house.
        let roof_band = high.len() >= 20 && pct(&high, 0.90) - pct(&high, 0.10) <= 3.0 && pct(&high, 0.90) <= eave + 7.0;
        let two_parts = low_flat && roof_band && high.len() as f32 >= 0.3 * hs.len() as f32;
        if two_parts {
            wing_eave = Some(pct(&high, 0.10));
            wing_share = high.len() as f32 / hs.len().max(1) as f32;
        }
        if roof_band && high.len() as f32 >= 0.6 * hs.len() as f32 {
            eave = pct(&high, 0.10);
        } else if inner.len() >= 20 {
            let inner_p10 = pct(&inner, 0.10);
            if inner_p10 - eave > 2.0 {
                eave = inner_p10;
            }
        }
    }
    // Ridge: the 90th percentile (a branch or a chimney classed building tops the 98th), at most a 35-degree roof
    // over half the footprint's narrow side above the eave.
    let ridge = if shape == RoofShape::Flat { if flat_top < p95 { eave } else { p98.max(eave) } } else { {
        // Capped above the upper roof's eave on a two-part roof.
        let base = wing_eave.unwrap_or(eave).max(eave);
        pct(&hs, 0.90).min(base + 0.7 * half_width.max(1.0)).max(eave)
    } };
    let pitch = major.first().map(|p| if p.0.slope_deg >= 6.0 { p.0.slope_deg } else { 0.0 }).unwrap_or(0.0);
    let main_sloped = major.iter().find(|p| p.0.slope_deg >= 6.0);
    let (ridge_dir, ridge_az) = match (shape, main_sloped) {
        (RoofShape::Flat, _) | (_, None) => (None, None),
        (_, Some(p)) => {
            // Ridge runs across the downhill bearing.
            let a = (p.0.azimuth_deg + 90.0).rem_euclid(180.0);
            let d = Vec2::new(a.to_radians().sin(), a.to_radians().cos());
            (Some(d), Some(a))
        }
    };
    let in_major: usize = major.iter().map(|p| p.2).sum();
    let rms =
        if in_major > 0 { (major.iter().map(|p| p.1 * p.1 * p.2 as f64).sum::<f64>() / in_major as f64).sqrt() as f32 } else { f32::NAN };
    // A hipped roof's end triangles are often too small to come out as planes, so two opposite planes read as a
    // gable. On a gable the ridge runs to the end walls; on a hip the ends come down to the eave (Fresno: 3 of 7
    // hipped roofs read gabled).
    if shape == RoofShape::Gabled {
        if let Some(d) = ridge_dir {
            // On a two-part roof, the upper roof alone (a garage wing below is one end of the whole outline).
            let base = wing_eave.unwrap_or(eave);
            let upper: Vec<&(f64, f64, f64)> = pts.iter().filter(|p| wing_eave.is_none() || p.2 as f32 >= base - 0.3).collect();
            let along: Vec<f32> = upper.iter().map(|p| p.0 as f32 * d.x + p.1 as f32 * d.y).collect();
            let (a0, a1) = along.iter().fold((f32::MAX, f32::MIN), |(lo, hi), &a| (lo.min(a), hi.max(a)));
            if a1 - a0 > 6.0 {
                let mut ends: Vec<f32> = upper.iter().zip(&along).filter(|(_, a)| **a < a0 + 1.2 || **a > a1 - 1.2).map(|(p, _)| p.2 as f32).collect();
                ends.sort_by(|a, b| a.total_cmp(b));
                if ends.len() >= 10 && ridge - base > 1.0 && pct(&ends, 0.8) < base + 0.45 * (ridge - base) {
                    shape = RoofShape::Hipped;
                }
            }
        }
    }
    Some(RoofFit {
        wing_eave_m: wing_eave,
        wing_share,
        shape,
        eave_m: eave,
        ridge_m: ridge,
        pitch_deg: pitch,
        ridge_dir,
        ridge_azimuth_deg: ridge_az,
        storeys: storeys_from_eave(eave),
        points: pts.len(),
        fit_rms_m: rms,
        cover: major.iter().map(|p| p.0.share).sum(),
        planes: major.into_iter().map(|p| p.0).collect(),
        shift,
        ground_z,
        mask_cover,
    })
}

// ------------------------------------------------------------------------------------------------ trees

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TreeTop {
    pub pos: Vec2,
    pub height_m: f32,
    pub crown_radius_m: f32,
}

/// Mask of cells inside (or within `pad` m of) any of `polys`.
fn poly_mask(g: &Grids, polys: &[&[Vec2]], pad: usize) -> Vec<bool> {
    let mut m = vec![false; g.w * g.h];
    for p in polys {
        for c in g.cells_in(p, Vec2::new(0.0, 0.0)) {
            m[c] = true;
        }
    }
    if pad > 0 {
        m = dilate(&m, g.w, g.h, pad);
    }
    m
}

fn gauss_blur(v: &[f32], w: usize, h: usize, sigma_cells: f32) -> Vec<f32> {
    let r = (sigma_cells * 2.5).ceil() as i64;
    let k: Vec<f32> = (-r..=r).map(|d| (-(d * d) as f32 / (2.0 * sigma_cells * sigma_cells)).exp()).collect();
    let ks: f32 = k.iter().sum();
    let mut tmp = vec![0.0; w * h];
    for j in 0..h {
        for i in 0..w {
            let mut s = 0.0;
            for (t, kv) in k.iter().enumerate() {
                let a = (i as i64 + t as i64 - r).clamp(0, w as i64 - 1) as usize;
                s += v[j * w + a] * kv;
            }
            tmp[j * w + i] = s / ks;
        }
    }
    let mut out = vec![0.0; w * h];
    for j in 0..h {
        for i in 0..w {
            let mut s = 0.0;
            for (t, kv) in k.iter().enumerate() {
                let b = (j as i64 + t as i64 - r).clamp(0, h as i64 - 1) as usize;
                s += tmp[b * w + i] * kv;
            }
            out[j * w + i] = s / ks;
        }
    }
    out
}

/// Tree tops: maxima of the smoothed canopy height model (vegetation nDSM, not on roofs or within 1 m
/// of `buildings`), at least 3 m tall and 2.5 m apart; crown = the cells that climb to it.
/// Only tops inside the map square are returned.
pub fn trees(g: &Grids, buildings: &[&[Vec2]]) -> Vec<TreeTop> {
    let (w, h) = (g.w, g.h);
    let n = w * h;
    let excl = {
        let mut m = poly_mask(g, buildings, 2);
        let b = dilate(&g.building, w, h, 1);
        for c in 0..n {
            m[c] |= b[c];
        }
        m
    };
    let chm: Vec<f32> = (0..n).map(|c| if g.veg[c] && !excl[c] { g.ndsm[c] } else { 0.0 }).collect();
    let sm = gauss_blur(&chm, w, h, 1.0 / g.cell);
    let r = (2.5 / g.cell).round() as i64;
    let mut peaks: Vec<usize> = Vec::new();
    for c in 0..n {
        if chm[c] < 2.0 || sm[c] < 3.0 {
            continue;
        }
        let (i, j) = ((c % w) as i64, (c / w) as i64);
        let mut top = true;
        'scan: for dj in -r..=r {
            for di in -r..=r {
                if di * di + dj * dj > r * r || (di == 0 && dj == 0) {
                    continue;
                }
                let (a, b) = (i + di, j + dj);
                if a < 0 || b < 0 || a as usize >= w || b as usize >= h {
                    continue;
                }
                let d = b as usize * w + a as usize;
                // Ties go to the lower index, so a plateau yields one top.
                if sm[d] > sm[c] || (sm[d] == sm[c] && d < c) {
                    top = false;
                    break 'scan;
                }
            }
        }
        if top {
            peaks.push(c);
        }
    }
    // Crowns: every canopy cell climbs (steepest 8-neighbour ascent on the smoothed CHM) to a maximum;
    // maxima that are not tops join the nearest top within 3 m.
    let mut up = vec![usize::MAX; n];
    for c in 0..n {
        if chm[c] < 1.5 {
            continue;
        }
        let (i, j) = ((c % w) as i64, (c / w) as i64);
        let mut best = c;
        for (di, dj) in [(-1, -1), (0, -1), (1, -1), (-1, 0), (1, 0), (-1, 1), (0, 1), (1, 1)] {
            let (a, b) = (i + di, j + dj);
            if a < 0 || b < 0 || a as usize >= w || b as usize >= h {
                continue;
            }
            let d = b as usize * w + a as usize;
            if chm[d] >= 1.5 && sm[d] > sm[best] {
                best = d;
            }
        }
        up[c] = best;
    }
    let peak_id: std::collections::BTreeMap<usize, usize> = peaks.iter().enumerate().map(|(k, &c)| (c, k)).collect();
    let mut owner_of_max: std::collections::BTreeMap<usize, Option<usize>> = Default::default();
    let mut area = vec![0usize; peaks.len()];
    for c in 0..n {
        if up[c] == usize::MAX {
            continue;
        }
        let mut m = c;
        let mut steps = 0;
        while up[m] != m && up[m] != usize::MAX && steps < 10_000 {
            m = up[m];
            steps += 1;
        }
        let own = *owner_of_max.entry(m).or_insert_with(|| {
            if let Some(&k) = peak_id.get(&m) {
                return Some(k);
            }
            let p = g.centre(m);
            peaks
                .iter()
                .enumerate()
                .map(|(k, &pc)| {
                    let q = g.centre(pc);
                    (k, (q.x - p.x).hypot(q.y - p.y))
                })
                .filter(|&(_, d)| d <= 3.0)
                .min_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)))
                .map(|(k, _)| k)
        });
        if let Some(k) = own {
            area[k] += 1;
        }
    }
    let size = (g.w as f32 * g.cell) - 2.0 * BUFFER_M as f32;
    peaks
        .iter()
        .enumerate()
        .filter_map(|(k, &c)| {
            let pos = g.centre(c);
            if pos.x < 0.0 || pos.y < 0.0 || pos.x >= size || pos.y >= size {
                return None;
            }
            // Height: the highest canopy cell within 1 m of the top.
            let (i, j) = ((c % w) as i64, (c / w) as i64);
            let mut hm = chm[c];
            for dj in -2..=2i64 {
                for di in -2..=2i64 {
                    let (a, b) = (i + di, j + dj);
                    if a >= 0 && b >= 0 && (a as usize) < w && (b as usize) < h {
                        hm = hm.max(chm[b as usize * w + a as usize]);
                    }
                }
            }
            let a = area[k] as f32 * g.cell * g.cell;
            Some(TreeTop { pos, height_m: hm, crown_radius_m: (a / std::f32::consts::PI).sqrt().max(g.cell) })
        })
        .collect()
}

// ------------------------------------------------------------------------------------------------ fences

#[derive(Clone, Debug, PartialEq)]
pub struct FenceLine {
    /// End points (a straight run), map metres.
    pub points: Vec<Vec2>,
    /// Top above ground (90th percentile of its returns), metres.
    pub height_m: f32,
    /// A hedge: a dense band of vegetation 0.6-3 m wide, rather than a thin fence or wall.
    pub hedge: bool,
}

impl FenceLine {
    pub fn length(&self) -> f32 {
        self.points.windows(2).map(|w| (w[1].x - w[0].x).hypot(w[1].y - w[0].y)).sum()
    }
}

pub const FENCE_LOW_M: f32 = 0.6;
pub const FENCE_HIGH_M: f32 = 2.6;

#[derive(Clone, Copy, Debug)]
struct BandPt {
    p: Vec2,
    hag: f32,
    veg: bool,
}

#[derive(Clone, Copy, Debug)]
struct Seg {
    a: Vec2,
    b: Vec2,
    height: f32,
    hedge: bool,
}

/// Band points in a 1 m bucket grid for neighbourhood queries.
struct Buckets {
    w: usize,
    h: usize,
    ox: f32,
    start: Vec<u32>,
    idx: Vec<u32>,
}

impl Buckets {
    fn new(pts: &[BandPt], ox: f32, side: f32) -> Buckets {
        let w = side.ceil() as usize + 1;
        let h = w;
        let key = |p: Vec2| -> usize {
            let i = ((p.x - ox).floor().max(0.0) as usize).min(w - 1);
            let j = ((p.y - ox).floor().max(0.0) as usize).min(h - 1);
            j * w + i
        };
        let mut cnt = vec![0u32; w * h + 1];
        for p in pts {
            cnt[key(p.p)] += 1;
        }
        let mut start = vec![0u32; w * h + 1];
        let mut acc = 0;
        for c in 0..w * h {
            start[c] = acc;
            acc += cnt[c];
        }
        start[w * h] = acc;
        let mut fill = start.clone();
        let mut idx = vec![0u32; acc as usize];
        for (k, p) in pts.iter().enumerate() {
            let c = key(p.p);
            idx[fill[c] as usize] = k as u32;
            fill[c] += 1;
        }
        Buckets { w, h, ox, start, idx }
    }
    /// Indices of points within the box [x0, x1] x [y0, y1], in index order.
    fn in_box(&self, x0: f32, y0: f32, x1: f32, y1: f32) -> Vec<u32> {
        let i0 = ((x0 - self.ox).floor().max(0.0) as usize).min(self.w - 1);
        let i1 = ((x1 - self.ox).floor().max(0.0) as usize).min(self.w - 1);
        let j0 = ((y0 - self.ox).floor().max(0.0) as usize).min(self.h - 1);
        let j1 = ((y1 - self.ox).floor().max(0.0) as usize).min(self.h - 1);
        let mut v = Vec::new();
        for j in j0..=j1 {
            for i in i0..=i1 {
                let c = j * self.w + i;
                v.extend_from_slice(&self.idx[self.start[c] as usize..self.start[c + 1] as usize]);
            }
        }
        v.sort_unstable();
        v
    }
}

/// Judge a candidate run from `a` to `b` against every band point around it: a fence is thin (returns within
/// 0.3 m of the line, few 0.4-1.2 m to the side), alone (most returns within 1.5 m are on the line), continuous
/// and level-topped, more strictly under canopy; a hedge is a continuous band 0.6-3 m wide along the line, with
/// open ground beyond, at least 30 % split pulses, its own top 0.6-3.5 m up and no canopy over it.
fn judge(a: Vec2, b: Vec2, pts: &[BandPt], bk: &Buckets, per_m: f32, g: &Grids) -> Option<Seg> {
    let l = (b.x - a.x).hypot(b.y - a.y);
    if l < 2.0 {
        return None;
    }
    let u = Vec2::new((b.x - a.x) / l, (b.y - a.y) / l);
    let nrm = Vec2::new(-u.y, u.x);
    let ids = bk.in_box(a.x.min(b.x) - 2.7, a.y.min(b.y) - 2.7, a.x.max(b.x) + 2.7, a.y.max(b.y) + 2.7);
    let bin = if per_m >= 2.0 { 0.5 } else { 1.0 };
    let nb = ((l / bin).ceil() as usize).max(1);
    // Per bin along the line: top of the core returns, and whether the wide band has returns.
    let mut core_top = vec![f32::NAN; nb];
    let mut wide_bins = vec![false; nb];
    let (mut core, mut flank, mut outer, mut wide, mut wide_veg) = (0u32, 0u32, 0u32, 0u32, 0u32);
    let mut core_h = Vec::new();
    let mut wide_h = Vec::new();
    // Second moments of the wide band (along, signed across) for its principal direction and width.
    let mut across: Vec<f32> = Vec::new();
    let (mut st, mut ss, mut stt, mut sts, mut sss) = (0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32);
    for &k in &ids {
        let q = &pts[k as usize];
        let d = Vec2::new(q.p.x - a.x, q.p.y - a.y);
        let t = d.x * u.x + d.y * u.y;
        if t < 0.0 || t > l {
            continue;
        }
        let sg = d.x * nrm.x + d.y * nrm.y;
        if sg.abs() < 1.5 {
            across.push(sg);
            st += t;
            ss += sg;
            stt += t * t;
            sts += t * sg;
            sss += sg * sg;
        }
        let s = sg.abs();
        let bi = ((t / bin) as usize).min(nb - 1);
        if s < 0.3 {
            core += 1;
            if core_top[bi].is_nan() || core_top[bi] < q.hag {
                core_top[bi] = q.hag;
            }
            core_h.push(q.hag);
        } else if (0.4..1.2).contains(&s) {
            flank += 1;
        } else if (1.6..2.6).contains(&s) {
            outer += 1;
        }
        if s < 1.5 {
            wide += 1;
            wide_bins[bi] = true;
            wide_h.push(q.hag);
            if q.veg {
                wide_veg += 1;
            }
        }
    }
    let tops: Vec<f32> = core_top.iter().copied().filter(|v| v.is_finite()).collect();
    let cont = tops.len() as f32 / nb as f32;
    let top_mean = tops.iter().sum::<f32>() / tops.len().max(1) as f32;
    let top_sd = (tops.iter().map(|t| (t - top_mean).powi(2)).sum::<f32>() / tops.len().max(1) as f32).sqrt();
    let core_d = core as f32 / 0.6;
    let flank_d = flank as f32 / 1.6;
    let outer_d = outer as f32 / 2.0;
    let thin = core_d / (core_d + flank_d).max(1e-6);
    // The surface along the line: a hedge is its own top (0.6-3.5 m); canopy means tree cover over it.
    let ns = (l / 0.5).ceil() as usize + 1;
    let (mut low_top, mut canopy) = (0, 0);
    for k in 0..ns {
        let t = l * k as f32 / (ns - 1) as f32;
        let h = g.ndsm_at(a.x + u.x * t, a.y + u.y * t).unwrap_or(0.0);
        if (0.6..=3.5).contains(&h) {
            low_top += 1;
        }
        if h > 4.5 {
            canopy += 1;
        }
    }
    let (low_top, canopy) = (low_top as f32 / ns as f32, canopy as f32 / ns as f32);
    let p90 = |v: &mut Vec<f32>| {
        v.sort_by(|a, b| a.total_cmp(b));
        pct(v, 0.9)
    };
    // A fence stands alone: most returns within 1.5 m of the line are within 0.3 m of it. Under canopy,
    // saplings and branches make chance lines, so ask more there.
    let alone = core as f32 / wide.max(1) as f32;
    let under = canopy > 0.5;
    let fence = core as f32 >= per_m * l
        && thin >= 0.8
        && alone >= if under { 0.75 } else { 0.6 }
        && cont >= if under { 0.9 } else { 0.75 }
        && top_sd <= if under { 0.2 } else { 0.3 };
    // A wall or fence with shrubs planted against it: the shrubs spoil "thin" and "alone", but the line itself is
    // unbroken with a level top (a hedge mass is wider than 0.6 thin allows).
    let fence = fence || (g.density >= 6.0 && l >= 8.0 && canopy <= 0.1 && core as f32 >= per_m * l && thin >= 0.6 && cont >= 0.9 && top_sd <= 0.2);
    let wide_cont = wide_bins.iter().filter(|&&v| v).count() as f32 / nb as f32;
    // The band must run along the line (its principal axis within 10 degrees) and be 0.6-3 m wide.
    let m = across.len().max(1) as f32;
    let (vt, vs, cts) = (stt / m - (st / m).powi(2), sss / m - (ss / m).powi(2), sts / m - (st / m) * (ss / m));
    let axis_deg = (0.5 * (2.0 * cts).atan2(vt - vs)).to_degrees().abs();
    across.sort_by(|a, b| a.total_cmp(b));
    let width = if across.len() >= 10 { pct(&across, 0.9) - pct(&across, 0.1) } else { 0.0 };
    // Leaves and twigs split pulses; car roofs and walls do not.
    let veg_share = wide_veg as f32 / wide.max(1) as f32;
    let hedge = !fence
        && veg_share >= 0.3
        && axis_deg <= 10.0
        && (0.6..=3.0).contains(&width)
        && wide as f32 >= 3.0 * per_m * l
        && flank_d >= 0.35 * core_d
        && outer_d <= 0.3 * core_d.max(flank_d)
        && wide_cont >= 0.85
        && low_top >= 0.75
        && canopy <= 0.1;
    // Where the survey classes vegetation, a line whose returns are mostly vegetation is a hedge, however trim (a
    // clipped hedge is as thin and level as boards: Bern, 30 of 35 bounded lot lines hedges, read as boards).
    let classed_hedge = g.veg_classed && (fence || hedge) && g.veg_share_along(a, b, 0.5).is_some_and(|v| v >= 0.5);
    if fence && !classed_hedge {
        return Some(Seg { a, b, height: p90(&mut core_h), hedge: false });
    }
    if hedge || classed_hedge {
        let mut hs = if wide_h.len() >= core_h.len() { wide_h } else { core_h };
        return Some(Seg { a, b, height: p90(&mut hs), hedge: true });
    }
    None
}

/// Share of `s`'s length that runs along `t` (within `off` m and `deg` degrees).
fn along_share(s: &Seg, t: &Seg, off: f32, deg: f32) -> f32 {
    let ls = (s.b.x - s.a.x).hypot(s.b.y - s.a.y);
    let lt = (t.b.x - t.a.x).hypot(t.b.y - t.a.y);
    if ls < 1e-3 || lt < 1e-3 {
        return 0.0;
    }
    let u = Vec2::new((t.b.x - t.a.x) / lt, (t.b.y - t.a.y) / lt);
    let us = Vec2::new((s.b.x - s.a.x) / ls, (s.b.y - s.a.y) / ls);
    let cosang = (u.x * us.x + u.y * us.y).abs().min(1.0);
    if cosang.acos().to_degrees() > deg {
        return 0.0;
    }
    let n = 20;
    let mut k = 0;
    for i in 0..=n {
        let f = i as f32 / n as f32;
        let p = Vec2::new(s.a.x + (s.b.x - s.a.x) * f, s.a.y + (s.b.y - s.a.y) * f);
        let tt = (p.x - t.a.x) * u.x + (p.y - t.a.y) * u.y;
        let o = ((p.x - t.a.x) * -u.y + (p.y - t.a.y) * u.x).abs();
        if (-0.5..=lt + 0.5).contains(&tt) && o <= off {
            k += 1;
        }
    }
    k as f32 / (n + 1) as f32
}

/// Join pieces that continue or duplicate each other (<= 10 degrees, <= 0.5 m off the line (hedges 1 m), <= 1.5 m gap).
fn merge_collinear(mut segs: Vec<Seg>) -> Vec<Seg> {
    let len = |s: &Seg| (s.b.x - s.a.x).hypot(s.b.y - s.a.y);
    segs.sort_by(|x, y| len(y).total_cmp(&len(x)).then(x.a.x.total_cmp(&y.a.x)).then(x.a.y.total_cmp(&y.a.y)));
    let mut alive = vec![true; segs.len()];
    let mut out = Vec::new();
    for i in 0..segs.len() {
        if !alive[i] {
            continue;
        }
        alive[i] = false;
        let (mut p0, mut p1) = (segs[i].a, segs[i].b);
        let mut members = vec![i];
        loop {
            let l = (p1.x - p0.x).hypot(p1.y - p0.y);
            let u = Vec2::new((p1.x - p0.x) / l, (p1.y - p0.y) / l);
            let nrm = Vec2::new(-u.y, u.x);
            let a0 = u.y.atan2(u.x).to_degrees().rem_euclid(180.0);
            let mut grew = false;
            let (mut lo, mut hi) = (0.0f32, l);
            for j in 0..segs.len() {
                if !alive[j] || segs[j].hedge != segs[i].hedge {
                    continue;
                }
                let s = &segs[j];
                let aj = (s.b.y - s.a.y).atan2(s.b.x - s.a.x).to_degrees().rem_euclid(180.0);
                let da = (aj - a0).abs();
                if da.min(180.0 - da) > 10.0 {
                    continue;
                }
                let proj = |p: Vec2| ((p.x - p0.x) * u.x + (p.y - p0.y) * u.y, ((p.x - p0.x) * nrm.x + (p.y - p0.y) * nrm.y).abs());
                let (t0, o0) = proj(s.a);
                let (t1, o1) = proj(s.b);
                if o0.max(o1) > if s.hedge { 1.0 } else { 0.5 } || t0.min(t1) > l + 1.5 || t0.max(t1) < -1.5 {
                    continue;
                }
                alive[j] = false;
                members.push(j);
                lo = lo.min(t0.min(t1));
                hi = hi.max(t0.max(t1));
                grew = true;
            }
            let (q0, q1) = (Vec2::new(p0.x + u.x * lo, p0.y + u.y * lo), Vec2::new(p0.x + u.x * hi, p0.y + u.y * hi));
            p0 = q0;
            p1 = q1;
            if !grew {
                break;
            }
        }
        let wsum: f32 = members.iter().map(|&m| len(&segs[m])).sum();
        let height = members.iter().map(|&m| segs[m].height * len(&segs[m])).sum::<f32>() / wsum.max(1e-6);
        out.push(Seg { a: p0, b: p1, height, hedge: segs[i].hedge });
    }
    out
}

/// Fences, walls and hedges: returns 0.6-2.6 m above ground (any return: fences show through canopy), away
/// from roofs and `buildings`, found as straight runs by a Hough transform on 12 m tiles (6 m apart), each
/// judged thin and alone (fence) or a bounded band of split pulses with no canopy over it (hedge), then merged
/// along their lines; repeats of a longer run are dropped. Runs >= 3 m whose middle is inside the square.
pub fn fences(cloud: &Cloud, g: &Grids, buildings: &[&[Vec2]]) -> Vec<FenceLine> {
    let excl = {
        let mut m = poly_mask(g, buildings, 1);
        let b = dilate(&g.building, g.w, g.h, 1);
        for c in 0..m.len() {
            m[c] |= b[c];
        }
        m
    };
    let mut pts: Vec<BandPt> = Vec::new();
    for (k, p) in cloud.points.iter().enumerate() {
        let h = g.hag[k];
        if !(FENCE_LOW_M..=FENCE_HIGH_M).contains(&h) || class::is_noise(p.class) || p.class == class::GROUND {
            continue;
        }
        let Some(c) = g.cell_of(p.x, p.y) else { continue };
        if excl[c] {
            continue;
        }
        // 3DEP classes 3/4/5 are height bands of everything that is neither ground nor roof (fences included),
        // so vegetation is judged from the pulse: several returns.
        let veg = p.nret > 1;
        pts.push(BandPt { p: Vec2::new(p.x, p.y), hag: h, veg });
    }
    let side = g.w as f32 * g.cell;
    let bk = Buckets::new(&pts, g.ox, side);
    // Returns per metre a fence must show: a fence face catches roughly a 0.15 m strip of the pulse density
    // (1.3/m on the thinned Massachusetts fixtures at 8.7 returns/m2, 0.8/m on Bay View's 5/m2).
    let per_m = (g.density * 0.15).clamp(0.8, 4.0);
    let tile = 12.0f32;
    let stride = 6.0f32;
    let nt = ((side - tile) / stride).ceil() as usize + 1;
    const NTH: usize = 60;
    let (cos_t, sin_t): (Vec<f32>, Vec<f32>) = (0..NTH)
        .map(|t| ((t as f32 * std::f32::consts::PI / NTH as f32).cos(), (t as f32 * std::f32::consts::PI / NTH as f32).sin()))
        .unzip();
    let rho_step = 0.2f32;
    let rmax = tile * std::f32::consts::FRAC_1_SQRT_2 + 0.5;
    let nr = (2.0 * rmax / rho_step).ceil() as usize + 1;
    let min_votes = (per_m * 3.0).max(6.0) as u32;
    let mut segs = Vec::new();
    for tj in 0..nt {
        for ti in 0..nt {
            let (x0, y0) = (g.ox + ti as f32 * stride, g.oy + tj as f32 * stride);
            let ctr = Vec2::new(x0 + tile / 2.0, y0 + tile / 2.0);
            let mut local: Vec<u32> = bk
                .in_box(x0, y0, x0 + tile, y0 + tile)
                .into_iter()
                .filter(|&k| {
                    let p = pts[k as usize].p;
                    p.x >= x0 && p.x < x0 + tile && p.y >= y0 && p.y < y0 + tile
                })
                .collect();
            if (local.len() as u32) < min_votes {
                continue;
            }
            let mut acc = vec![0u32; NTH * nr];
            let vote = |acc: &mut Vec<u32>, k: u32, add: bool| {
                let p = pts[k as usize].p;
                let (x, y) = (p.x - ctr.x, p.y - ctr.y);
                for t in 0..NTH {
                    let r = ((x * cos_t[t] + y * sin_t[t] + rmax) / rho_step) as usize;
                    let r = r.min(nr - 1);
                    if add {
                        acc[t * nr + r] += 1;
                    } else {
                        acc[t * nr + r] -= 1;
                    }
                }
            };
            for &k in &local {
                vote(&mut acc, k, true);
            }
            for _ in 0..12 {
                let (mut bi, mut bv) = (0usize, 0u32);
                for (i, &v) in acc.iter().enumerate() {
                    if v > bv {
                        bv = v;
                        bi = i;
                    }
                }
                if bv < min_votes {
                    break;
                }
                let (t, r) = (bi / nr, bi % nr);
                let rho = (r as f32 + 0.5) * rho_step - rmax;
                let n0 = Vec2::new(cos_t[t], sin_t[t]);
                let near = |k: u32, n: Vec2, rho: f32, tol: f32| {
                    let p = pts[k as usize].p;
                    ((p.x - ctr.x) * n.x + (p.y - ctr.y) * n.y - rho).abs() < tol
                };
                let inl: Vec<u32> = local.iter().copied().filter(|&k| near(k, n0, rho, 0.3)).collect();
                // Refine the line by total least squares on its inliers.
                let m = inl.len() as f32;
                let (mx, my) = inl.iter().fold((0.0, 0.0), |a, &k| (a.0 + pts[k as usize].p.x - ctr.x, a.1 + pts[k as usize].p.y - ctr.y));
                let (mx, my) = (mx / m, my / m);
                let (mut sxx, mut sxy, mut syy) = (0.0f32, 0.0f32, 0.0f32);
                for &k in &inl {
                    let (dx, dy) = (pts[k as usize].p.x - ctr.x - mx, pts[k as usize].p.y - ctr.y - my);
                    sxx += dx * dx;
                    sxy += dx * dy;
                    syy += dy * dy;
                }
                let th = 0.5 * (2.0 * sxy).atan2(sxx - syy);
                let u = Vec2::new(th.cos(), th.sin());
                let n1 = Vec2::new(-u.y, u.x);
                let rho1 = mx * n1.x + my * n1.y;
                let on: Vec<u32> = local.iter().copied().filter(|&k| near(k, n1, rho1, 0.25)).collect();
                let mut along: Vec<f32> =
                    on.iter().map(|&k| (pts[k as usize].p.x - ctr.x) * u.x + (pts[k as usize].p.y - ctr.y) * u.y).collect();
                along.sort_by(|a, b| a.total_cmp(b));
                let gap = (2.5 / per_m).clamp(0.75, 2.0);
                let mut s = 0;
                for i in 1..=along.len() {
                    if i == along.len() || along[i] - along[i - 1] > gap {
                        let (t0, t1) = (along[s], along[i - 1]);
                        if t1 - t0 >= 2.0 {
                            let base = Vec2::new(ctr.x + n1.x * rho1, ctr.y + n1.y * rho1);
                            let a = Vec2::new(base.x + u.x * t0, base.y + u.y * t0);
                            let b = Vec2::new(base.x + u.x * t1, base.y + u.y * t1);
                            if let Some(sg) = judge(a, b, &pts, &bk, per_m, g) {
                                segs.push(sg);
                            }
                        }
                        s = i;
                    }
                }
                // Take the line's points out of the tile whether or not it made a fence.
                let mut gone: Vec<u32> = inl;
                gone.extend(on);
                gone.sort_unstable();
                gone.dedup();
                for &k in &gone {
                    vote(&mut acc, k, false);
                }
                local.retain(|k| gone.binary_search(k).is_err());
            }
        }
    }
    let size = side - 2.0 * BUFFER_M as f32;
    // Merge, then drop runs that mostly repeat a longer kept one (a fan of lines through one hedge).
    let mut merged = merge_collinear(segs);
    let len = |s: &Seg| (s.b.x - s.a.x).hypot(s.b.y - s.a.y);
    merged.sort_by(|x, y| len(y).total_cmp(&len(x)).then(x.a.x.total_cmp(&y.a.x)).then(x.a.y.total_cmp(&y.a.y)));
    let mut kept: Vec<Seg> = Vec::new();
    for sg in merged {
        let off = if sg.hedge { 1.5 } else { 0.75 };
        if !kept.iter().any(|k| k.hedge == sg.hedge && along_share(&sg, k, off, 20.0) > 0.5) {
            kept.push(sg);
        }
    }
    let merged = kept;
    let hedges: Vec<Seg> = merged.iter().copied().filter(|s| s.hedge).collect();
    let mut out: Vec<FenceLine> = merged
        .into_iter()
        .filter(|s| s.hedge || !hedges.iter().any(|h| along_share(s, h, 1.0, 15.0) > 0.5))
        .filter(|s| (s.b.x - s.a.x).hypot(s.b.y - s.a.y) >= 3.0)
        .filter(|s| {
            let m = Vec2::new((s.a.x + s.b.x) / 2.0, (s.a.y + s.b.y) / 2.0);
            m.x >= 0.0 && m.y >= 0.0 && m.x < size && m.y < size
        })
        .map(|s| FenceLine { points: vec![s.a, s.b], height_m: s.height, hedge: s.hedge })
        .collect();
    out.sort_by(|a, b| {
        a.points[0].x.total_cmp(&b.points[0].x).then(a.points[0].y.total_cmp(&b.points[0].y)).then(a.points[1].x.total_cmp(&b.points[1].x))
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::usfixtures::{find, UsFixture, US_FIXTURES};

    // ---------------------------------------------------------------- helpers

    /// OSM building outlines of a fixture, map metres.
    fn footprints(f: &UsFixture) -> Vec<Vec<Vec2>> {
        let text = std::fs::read_to_string(crate::fetch::cache_path_sized(&f.dir(), f.lat, f.lon, f.size)).unwrap();
        let osm = crate::osm::parse(&text).unwrap();
        let proj = Projection::with_size(f.lat, f.lon, f.size);
        osm.ways
            .iter()
            .filter(|w| w.tags.contains_key("building"))
            .map(|w| {
                let mut v: Vec<Vec2> = w
                    .geom
                    .iter()
                    .map(|&ll| {
                        let (x, y) = proj.project(ll);
                        Vec2::new(x as f32, y as f32)
                    })
                    .collect();
                if v.len() > 1 && v.first() == v.last() {
                    v.pop();
                }
                v
            })
            .filter(|v| v.len() >= 3)
            .collect()
    }

    fn centroid(fp: &[Vec2]) -> Vec2 {
        let n = fp.len() as f32;
        Vec2::new(fp.iter().map(|p| p.x).sum::<f32>() / n, fp.iter().map(|p| p.y).sum::<f32>() / n)
    }

    fn cloud_of(f: &UsFixture) -> Cloud {
        let (bin, _) = fixture_paths(&f.dir(), f.bbox());
        load_fixture(&bin).unwrap_or_else(|e| panic!("{}: {e}", f.name))
    }

    /// The fixture's cloud moved onto its OSM footprints, its grids, the footprints and the shift found.
    fn aligned(f: &UsFixture) -> (Cloud, Grids, Vec<Vec<Vec2>>, Vec2) {
        let mut c = cloud_of(f);
        let fps = footprints(f);
        let refs: Vec<&[Vec2]> = fps.iter().map(|v| v.as_slice()).collect();
        let d = registration(&Grids::new(&c), &refs, 5.0);
        c.translate(Vec2::new(-d.x, -d.y));
        let g = Grids::new(&c);
        (c, g, fps, d)
    }

    fn sorted(mut v: Vec<f32>) -> Vec<f32> {
        v.sort_by(|a, b| a.total_cmp(b));
        v
    }

    /// Ground on a 0.5 m lattice over a 100 m square at z = 100, plus `extra`.
    fn synthetic(extra: Vec<Point>) -> Cloud {
        let mut pts = Vec::new();
        for j in 0..200 {
            for i in 0..200 {
                pts.push(Point { x: i as f32 * 0.5 + 0.1, y: j as f32 * 0.5 + 0.1, z: 100.0, class: class::GROUND, ret: 1, nret: 1 });
            }
        }
        pts.extend(extra);
        Cloud { points: pts, size: 100.0, work_unit: "TEST".into(), year: 2024, date: String::new(), raw_points: 0, raster: false }
    }

    /// A gabled roof over x0..x1 by y0..y1, ridge along x at the middle, eave `eave` m up, `pitch` degrees.
    fn gable(x0: f32, x1: f32, y0: f32, y1: f32, eave: f32, pitch: f32) -> Vec<Point> {
        let ym = (y0 + y1) / 2.0;
        let mut v = Vec::new();
        let mut x = x0 + 0.05;
        while x < x1 {
            let mut y = y0 + 0.05;
            while y < y1 {
                let z = 100.0 + eave + ((ym - y0) - (y - ym).abs()) * pitch.to_radians().tan();
                v.push(Point { x, y, z, class: class::UNCLASSIFIED, ret: 1, nret: 1 });
                y += 0.3;
            }
            x += 0.3;
        }
        v
    }

    // ---------------------------------------------------------------- formats and discovery (no network)

    #[test]
    fn work_unit_years() {
        assert_eq!(year_of("MA_CentralEastern_1_2021"), 2021);
        assert_eq!(year_of("USGS_LPC_WI_SEWRPC_2017_LAS_2019"), 2017);
        assert_eq!(year_of("WI_12County_10_B22"), 2022);
        assert_eq!(year_of("AK_EMRI_1_D24"), 2024);
        assert_eq!(year_of("Something"), 0);
    }

    #[test]
    fn index_picks_touching_resources_newest_first() {
        let t = r#"{"type":"FeatureCollection","features":[
            {"type":"Feature","properties":{"name":"XX_Old_2015","count":5,"url":"u1"},"geometry":{"type":"Polygon","coordinates":[[[-72,42],[-71,42],[-71,43],[-72,43],[-72,42]]]}},
            {"type":"Feature","properties":{"name":"XX_New_2021","count":7,"url":"u2"},"geometry":{"type":"MultiPolygon","coordinates":[[[[-71.5,42.2],[-71.0,42.2],[-71.0,42.6],[-71.5,42.6],[-71.5,42.2]]]]}},
            {"type":"Feature","properties":{"name":"YY_Far_2023","count":9,"url":"u3"},"geometry":{"type":"Polygon","coordinates":[[[-90,30],[-89,30],[-89,31],[-90,31],[-90,30]]]}}]}"#;
        let v = parse_index(t, (42.41, -71.165, 42.414, -71.161)).unwrap();
        assert_eq!(v.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), ["XX_New_2021", "XX_Old_2015"]);
        assert_eq!((v[0].year, v[0].points, v[0].url.as_str()), (2021, 7, "u2"));
    }

    #[test]
    fn ept_and_hierarchy_parse() {
        let e = parse_ept(r#"{"bounds":[0,0,0,100,100,100],"boundsConforming":[10,10,1,90,90,50],"dataType":"laszip","points":12,"srs":{"horizontal":"3857"}}"#).unwrap();
        assert_eq!(
            (e.bounds[3], e.bounds_conforming[0], e.points, e.srs_epsg, e.data_type.as_str()),
            (100.0, 10.0, 12, Some(3857), "laszip")
        );
        let h = parse_hierarchy(r#"{"0-0-0-0": 40, "1-1-0-0": -1, "1-0-1-1": 3}"#).unwrap();
        assert_eq!(h[1], (Key { d: 1, x: 1, y: 0, z: 0 }, -1));
        let k = Key::parse("2-3-1-0").unwrap();
        assert_eq!(k.bounds(&[0.0, 0.0, 0.0, 100.0, 100.0, 100.0]), [75.0, 25.0, 0.0, 100.0, 50.0, 25.0]);
        assert_eq!(k.children().count(), 8);
        assert!(Key::parse("1-2-3").is_none());
        // The walk visits only nodes touching the query, loads sub-hierarchies, and sorts.
        let files = |rel: &str| -> Result<Vec<u8>, String> {
            match rel {
                "ept-hierarchy/0-0-0-0.json" => Ok(br#"{"0-0-0-0":5,"1-0-0-0":4,"1-1-1-0":-1}"#.to_vec()),
                "ept-hierarchy/1-1-1-0.json" => Ok(br#"{"1-1-1-0":6,"2-3-3-0":2,"2-2-2-0":0}"#.to_vec()),
                r => Err(format!("unexpected {r}")),
            }
        };
        let v = nodes_touching(&[0.0, 0.0, 0.0, 100.0, 100.0, 100.0], (80.0, 80.0, 90.0, 90.0), &files).unwrap();
        assert_eq!(v.iter().map(|n| n.0.name()).collect::<Vec<_>>(), ["0-0-0-0", "1-1-1-0", "2-3-3-0"]);
    }

    #[test]
    fn mercator_round_trip_and_gps_dates() {
        let (x, y) = latlon_to_merc(42.4127, -71.1630);
        let (lat, lon) = merc_to_latlon(x, y);
        assert!((lat - 42.4127).abs() < 1e-9 && (lon + 71.1630).abs() < 1e-9);
        // 2021-03-20 12:00 UTC (Unix 1_616_241_600) is GPS second 1_300_276_818 (18 leap seconds ahead).
        assert_eq!(gps_date(1_300_276_818.0 - 1e9), "2021-03-20");
    }

    #[test]
    fn plain_las_decodes() {
        // A LAS 1.2 file, point format 1, two points.
        let mut b = vec![0u8; 227];
        b[0..4].copy_from_slice(b"LASF");
        b[24] = 1;
        b[25] = 2;
        b[94..96].copy_from_slice(&227u16.to_le_bytes());
        b[96..100].copy_from_slice(&227u32.to_le_bytes());
        b[104] = 1;
        b[105..107].copy_from_slice(&28u16.to_le_bytes());
        b[107..111].copy_from_slice(&2u32.to_le_bytes());
        for (o, v) in [(131, 0.01f64), (139, 0.01), (147, 0.001), (155, 1000.0), (163, 2000.0), (171, 0.0)] {
            b[o..o + 8].copy_from_slice(&v.to_le_bytes());
        }
        for (x, y, z, rb, c) in [(100i32, 200i32, 5000i32, 1u8 | (2 << 3), 2u8), (-50, 0, 12345, 2 | (2 << 3), 5)] {
            let mut r = vec![0u8; 28];
            r[0..4].copy_from_slice(&x.to_le_bytes());
            r[4..8].copy_from_slice(&y.to_le_bytes());
            r[8..12].copy_from_slice(&z.to_le_bytes());
            r[14] = rb;
            r[15] = c;
            r[20..28].copy_from_slice(&3.0e8f64.to_le_bytes());
            b.extend(r);
        }
        let p = decode_las(&b).unwrap();
        assert_eq!(p.len(), 2);
        assert!((p[0].x - 1001.0).abs() < 1e-9 && (p[0].y - 2002.0).abs() < 1e-9 && (p[0].z - 5.0).abs() < 1e-9);
        assert_eq!((p[0].ret, p[0].nret, p[0].class, p[1].ret, p[1].class), (1, 2, 2, 2, 5));
        assert_eq!(p[1].gps, 3.0e8);
        assert!(decode_las(b"nope").is_err());
    }

    #[test]
    fn compact_encoding_round_trips() {
        for c in 0..28u8 {
            let (r, n) = code_pair(c);
            assert!(r >= 1 && r <= n && n <= 7);
            assert_eq!(pair_code(r, n), c);
        }
        let mut pts = Vec::new();
        for k in 0..5000u64 {
            let h = mix(k);
            pts.push(Point {
                x: (h % 32_000) as f32 / 100.0 - 10.0,
                y: ((h >> 16) % 32_000) as f32 / 100.0 - 10.0,
                z: 180.0 + ((h >> 32) % 4000) as f32 / 100.0,
                class: [1, 2, 3, 4, 5, 6, 9, 17][(h >> 40) as usize % 8],
                ret: 1 + (h >> 44) as u8 % 3,
                nret: 3,
            });
        }
        let c = Cloud { points: pts, size: 300.0, work_unit: "W".into(), year: 2020, date: "2020-04-01".into(), raw_points: 9, raster: false };
        let once = decode(&encode(&c)).unwrap();
        let twice = decode(&encode(&once)).unwrap();
        assert_eq!(once.points.len(), 5000);
        assert_eq!(once, twice);
        assert_eq!(encode(&once), encode(&twice));
        assert_eq!((once.work_unit.as_str(), once.year, once.date.as_str(), once.raw_points), ("W", 2020, "2020-04-01", 9));
        // Same points to the centimetre, same classes and returns.
        let key =
            |p: &Point| ((p.x * 100.0).round() as i64, (p.y * 100.0).round() as i64, (p.z * 100.0).round() as i64, p.class, p.ret, p.nret);
        let mut a: Vec<_> = c.points.iter().map(key).collect();
        let mut b: Vec<_> = once.points.iter().map(key).collect();
        a.sort_unstable();
        b.sort_unstable();
        assert_eq!(a, b);
    }

    #[test]
    fn holes_fill_smoothly() {
        let (w, h) = (20, 20);
        let mut v = vec![f32::NAN; w * h];
        for j in 0..h {
            for i in 0..w {
                if !(5..15).contains(&i) || !(5..15).contains(&j) {
                    v[j * w + i] = i as f32 * 0.1;
                }
            }
        }
        let f = fill_holes(&v, w, h, 200);
        // A tilted plane is filled close to the plane.
        assert!((0..w * h).all(|c| f[c].is_finite() && (f[c] - (c % w) as f32 * 0.1).abs() < 0.15), "{:?}", &f[200..220]);
    }

    #[test]
    fn storeys_from_eaves() {
        assert_eq!(storeys_from_eave(3.0), 1);
        assert_eq!(storeys_from_eave(6.5), 2);
        assert_eq!(storeys_from_eave(9.8), 3);
        assert_eq!(storeys_from_eave(0.5), 1);
        assert_eq!(storeys_from_eave_cut(5.2, 4.2), 2);
        assert_eq!(storeys_from_eave_cut(5.2, 5.5), 1);
        assert_eq!(storeys_from_eave_cut(9.8, 5.0), 3);
        // One-storey homes at about 3 m and two-storey ones at about 5.5 m: cut between them.
        let mut e = vec![2.8, 2.9, 3.0, 3.1, 3.2, 3.3];
        e.extend([5.2, 5.4, 5.6, 5.8, 6.0, 6.3]);
        let c = storey_cut(&e);
        assert!((3.3..5.2).contains(&c), "{c}");
        // All two-storey: no split, the default.
        assert_eq!(storey_cut(&[5.6, 5.8, 6.0, 6.1, 6.3, 6.5, 6.6, 6.9, 7.0]), 5.55);
        // A continuum (no gap): the default.
        assert_eq!(storey_cut(&[2.6, 2.9, 3.2, 3.5, 3.8, 4.1, 4.4, 4.7, 5.0, 5.3]), 5.55);
    }

    // ---------------------------------------------------------------- products on synthetic clouds

    #[test]
    fn a_synthetic_gable_and_flat_roof_are_measured() {
        let c = synthetic(gable(20.0, 32.0, 20.0, 28.0, 5.0, 35.0));
        let g = Grids::new(&c);
        let fp = [Vec2::new(20.0, 20.0), Vec2::new(32.0, 20.0), Vec2::new(32.0, 28.0), Vec2::new(20.0, 28.0)];
        let r = roof_of(&c, &g, &fp).unwrap();
        assert_eq!(r.shape, RoofShape::Gabled, "{r:?}");
        assert!((r.pitch_deg - 35.0).abs() < 2.0, "{r:?}");
        assert!((r.ridge_m - (5.0 + 4.0 * 35f32.to_radians().tan())).abs() < 0.3, "{r:?}");
        assert!((r.eave_m - 5.0).abs() < 0.6, "{r:?}");
        let d = r.ridge_dir.unwrap();
        assert!(d.x > 0.98, "ridge runs east-west: {d:?}");
        assert!(r.fit_rms_m < 0.05);
        // A footprint 1.5 m off still lands on the roof.
        let off: Vec<Vec2> = fp.iter().map(|p| Vec2::new(p.x + 1.5, p.y - 1.0)).collect();
        let r2 = roof_of(&c, &g, &off).unwrap();
        assert_eq!(r2.shape, RoofShape::Gabled);
        assert_eq!((r2.shift.x, r2.shift.y), (-1.5, 1.0));
        // A flat roof 6 m up.
        let mut flat = Vec::new();
        for i in 0..40 {
            for j in 0..30 {
                flat.push(Point {
                    x: 60.05 + i as f32 * 0.3,
                    y: 60.05 + j as f32 * 0.3,
                    z: 106.0,
                    class: class::UNCLASSIFIED,
                    ret: 1,
                    nret: 1,
                });
            }
        }
        let c = synthetic(flat);
        let g = Grids::new(&c);
        let fp = [Vec2::new(60.0, 60.0), Vec2::new(72.0, 60.0), Vec2::new(72.0, 69.0), Vec2::new(60.0, 69.0)];
        let r = roof_of(&c, &g, &fp).unwrap();
        assert_eq!(r.shape, RoofShape::Flat);
        assert!((r.eave_m - 6.0).abs() < 0.1 && (r.ridge_m - 6.0).abs() < 0.1 && r.ridge_dir.is_none(), "{r:?}");
        assert_eq!(r.storeys, 2);
    }

    #[test]
    fn synthetic_fence_hedge_tree_shed_and_patio() {
        let mut extra = Vec::new();
        // A 1.8 m fence along y = 40 from x = 30 to 45.
        for k in 0..150 {
            for h in [0.3f32, 0.7, 1.1, 1.5, 1.8] {
                extra.push(Point {
                    x: 30.0 + k as f32 * 0.1,
                    y: 40.0 + ((k * 7) % 5) as f32 * 0.02,
                    z: 100.0 + h,
                    class: class::UNCLASSIFIED,
                    ret: 1,
                    nret: 1,
                });
            }
        }
        // A hedge: a 1.4 m wide, up to 2 m tall band of split pulses along y = 60, x = 30..44.
        for k in 0..2800u64 {
            let r = mix(k ^ 77);
            let (x, dy, h) =
                (30.0 + (r % 1400) as f32 / 100.0, ((r >> 20) % 140) as f32 / 100.0 - 0.7, 0.4 + ((r >> 40) % 160) as f32 / 100.0);
            extra.push(Point { x, y: 60.0 + dy, z: 100.0 + h, class: class::LOW_VEG, ret: 1 + (k % 2) as u8, nret: 2 });
        }
        // A tree: 12 m tall dome of radius 3 m at (75, 30).
        for k in 0..4000u64 {
            let r = mix(k ^ 99);
            let (a, d) = ((r % 6283) as f32 / 1000.0, ((r >> 16) % 300) as f32 / 100.0);
            let h = 12.0 - 4.0 * (d / 3.0).powi(2);
            extra.push(Point { x: 75.0 + d * a.cos(), y: 30.0 + d * a.sin(), z: 100.0 + h, class: class::HIGH_VEG, ret: 1, nret: 2 });
        }
        // A 2.4 m shed (3 x 2 m) at (70..73, 70..72).
        for i in 0..10 {
            for j in 0..7 {
                extra.push(Point {
                    x: 70.05 + i as f32 * 0.3,
                    y: 70.05 + j as f32 * 0.3,
                    z: 102.4,
                    class: class::UNCLASSIFIED,
                    ret: 1,
                    nret: 1,
                });
            }
        }
        let c = synthetic(extra);
        let g = Grids::new(&c);
        let fs = fences(&c, &g, &[]);
        let fence: Vec<&FenceLine> = fs.iter().filter(|f| !f.hedge).collect();
        assert_eq!(fence.len(), 1, "{fs:?}");
        assert!(fence[0].length() > 13.0 && (1.4..=1.9).contains(&fence[0].height_m), "{:?}", fence[0]);
        assert!(fence[0].points.iter().all(|p| (p.y - 40.0).abs() < 0.3));
        let hedge: Vec<&FenceLine> = fs.iter().filter(|f| f.hedge).collect();
        assert_eq!(hedge.len(), 1, "{fs:?}");
        assert!(hedge[0].length() > 10.0 && hedge[0].points.iter().all(|p| (p.y - 60.0).abs() < 0.75), "{:?}", hedge[0]);
        let t = trees(&g, &[]);
        assert_eq!(t.len(), 1, "{t:?}");
        assert!((t[0].pos.x - 75.0).abs() < 1.0 && (t[0].pos.y - 30.0).abs() < 1.0 && (t[0].height_m - 12.0).abs() < 0.5, "{t:?}");
        assert!((1.5..=4.0).contains(&t[0].crown_radius_m), "{t:?}");
        let shed = height_stats(&g, &[Vec2::new(70.5, 70.5), Vec2::new(72.5, 70.5), Vec2::new(72.5, 71.5), Vec2::new(70.5, 71.5)]).unwrap();
        assert!((shed.1 - 2.4).abs() < 0.1, "{shed:?}");
        let patio =
            height_stats(&g, &[Vec2::new(10.0, 10.0), Vec2::new(14.0, 10.0), Vec2::new(14.0, 13.0), Vec2::new(10.0, 13.0)]).unwrap();
        assert_eq!(patio, (0.0, 0.0, 0.0));
    }

    // ---------------------------------------------------------------- the saved fixtures (offline)

    #[test]
    fn every_fixture_loads_offline() {
        let want = [
            ("us-arlington-ma", "MA_CentralEastern_1_2021"),
            ("us-framingham-ma", "MA_CentralEastern_1_2021"),
            ("us-bayview-wi", "USGS_LPC_WI_SEWRPC_2017_LAS_2019"),
        ];
        for (name, wu) in want {
            let f = find(name).unwrap();
            let (bin, txt) = fixture_paths(&f.dir(), f.bbox());
            let bytes = std::fs::read(&bin).unwrap();
            assert!(bytes.len() <= FIXTURE_MAX_BYTES, "{name}: {} bytes", bytes.len());
            assert!(std::fs::read_to_string(&txt).unwrap().contains("public domain"));
            let c = decode(&bytes).unwrap();
            assert_eq!(c.work_unit, wu);
            assert!(c.points.len() > 400_000 && c.raw_points as usize >= c.points.len(), "{name}: {} of {}", c.points.len(), c.raw_points);
            assert!(c.date.starts_with("20"), "{name}: {}", c.date);
            assert!(c.has_class(class::GROUND) && !c.points.iter().any(|p| class::is_noise(p.class)));
            // Re-encoding the loaded cloud gives the same file.
            assert!(encode(&c) == bytes, "{name}: re-encoding differs");
            // Everything lies in the square plus its buffer.
            let lim = (f.size + BUFFER_M + 0.5) as f32;
            assert!(c.points.iter().all(|p| p.x > -10.5 && p.y > -10.5 && p.x < lim && p.y < lim));
            // And the fixture loader hands it over.
            let l = crate::usfixtures::sources(f, &f.dir()).unwrap();
            assert_eq!(l.lidar.as_ref().map(|c| c.points.len()), Some(c.points.len()));
        }
    }

    #[test]
    fn the_ground_model_is_sane() {
        // Orthometric metres: Arlington and Framingham hills, Bay View on the bluff above Lake Michigan (176 m).
        for (name, lo, hi) in [("us-arlington-ma", 20.0, 80.0), ("us-framingham-ma", 50.0, 100.0), ("us-bayview-wi", 177.0, 210.0)] {
            let f = find(name).unwrap();
            let g = Grids::new(&cloud_of(f));
            assert!(g.dtm.iter().all(|v| v.is_finite() && (lo..hi).contains(v)), "{name}");
            assert!(g.ndsm.iter().all(|v| *v >= 0.0));
            let seen = g.ground_seen.iter().filter(|&&s| s).count() as f32 / g.ground_seen.len() as f32;
            // (Bay View's 2015 cloud has about 5 returns per square metre: a third of the 0.5 m cells.)
            assert!(seen > 0.3, "{name}: ground seen in {seen}");
            // Bare earth is smooth: neighbouring cells rarely differ by more than half a metre.
            let steps = sorted((0..g.w * g.h).filter(|c| c % g.w + 1 < g.w).map(|c| (g.dtm[c + 1] - g.dtm[c]).abs()).collect());
            assert!(pct(&steps, 0.99) < 0.5, "{name}: 99th percentile step {}", pct(&steps, 0.99));
            assert!(g.density > 4.0, "{name}: {} returns/m2", g.density);
            assert!(g.building.iter().filter(|&&b| b).count() > 20_000, "{name}: roof cells");
        }
    }

    #[test]
    fn footprints_register_within_a_few_metres() {
        for f in US_FIXTURES.iter().filter(|f| f.residential) {
            let (_, _, _, d) = aligned(f);
            assert!(d.x.hypot(d.y) <= 3.0, "{}: {d:?}", f.name);
        }
    }

    #[test]
    fn roofs_are_fitted_with_house_heights_and_storeys() {
        for f in US_FIXTURES.iter().filter(|f| f.residential) {
            let (c, g, fps, _) = aligned(f);
            let big: Vec<&Vec<Vec2>> = fps.iter().filter(|fp| sim::map::signed_area(fp).abs() >= 40.0).collect();
            let fits: Vec<(f32, RoofFit)> =
                big.iter().filter_map(|fp| Some((sim::map::signed_area(fp).abs(), roof_of(&c, &g, fp)?))).collect();
            assert!(fits.len() * 10 >= big.len() * 9, "{}: {} of {} roofs fitted", f.name, fits.len(), big.len());
            let houses: Vec<&RoofFit> = fits.iter().filter(|(a, _)| (60.0..400.0).contains(a)).map(|(_, r)| r).collect();
            let ok = houses.iter().filter(|r| (5.0..=12.0).contains(&r.ridge_m)).count();
            assert!(ok * 100 >= houses.len() * 85, "{}: {ok} of {} house ridges in 5-12 m", f.name, houses.len());
            assert!(houses.iter().all(|r| r.eave_m <= r.ridge_m && r.points >= 20), "{}", f.name);
            let sloped: Vec<&&RoofFit> = houses.iter().filter(|r| r.shape != RoofShape::Flat && r.ridge_dir.is_some()).collect();
            let pitches = sorted(sloped.iter().map(|r| r.pitch_deg).collect());
            assert!((15.0..=50.0).contains(&pct(&pitches, 0.5)), "{}: median pitch {}", f.name, pct(&pitches, 0.5));
            assert!(sloped.iter().all(|r| r.ridge_dir.is_some_and(|d| (d.x.hypot(d.y) - 1.0).abs() < 1e-3 && d.x >= -1e-6)));
            let rms = sorted(sloped.iter().map(|r| r.fit_rms_m).collect());
            assert!(pct(&rms, 0.5) < 0.1, "{}: median plane fit {}", f.name, pct(&rms, 0.5));
        }
        // Massachusetts assessors record storeys: the LiDAR estimate agrees for most homes.
        for name in ["us-arlington-ma", "us-framingham-ma"] {
            let f = find(name).unwrap();
            let (c, g, fps, _) = aligned(f);
            let proj = Projection::with_size(f.lat, f.lon, f.size);
            let p = crate::parcels::provider_for(f.lat, f.lon).unwrap();
            let parcels = crate::parcels::parse(p, &crate::parcels::fetch_cached(p, f.bbox(), &f.dir()).unwrap()).unwrap();
            let rings: Vec<(Vec<Vec2>, f32)> = parcels
                .iter()
                .filter_map(|p| {
                    let ring = p.ring.iter().map(|&ll| {
                        let (x, y) = proj.project(ll);
                        Vec2::new(x as f32, y as f32)
                    });
                    Some((ring.collect(), p.storeys?))
                })
                .collect();
            let (mut n, mut same) = (0, 0);
            for fp in &fps {
                let Some(r) = roof_of(&c, &g, fp) else { continue };
                if let Some((_, st)) = rings.iter().find(|(rg, _)| crate::features::point_in(centroid(fp), rg)) {
                    n += 1;
                    if st.floor() as u8 == r.storeys {
                        same += 1;
                    }
                }
            }
            assert!(n >= 30 && same * 100 >= n * 65, "{name}: storeys agree for {same} of {n}");
        }
    }

    /// Arlington roofs looked at on the NAIP photo in the fixture dir: footprint centroid (map metres, before
    /// the cloud's registration shift) and the shape seen there.
    /// The detached garage (pyramid roof), the big house north of it (several wings), the house by the pool
    /// (one ridge running north-north-east).
    const SPOT_CHECKS: &[(f32, f32, RoofShape)] =
        &[(212.1, 56.7, RoofShape::Hipped), (209.1, 74.4, RoofShape::Complex), (187.0, 82.8, RoofShape::Gabled)];

    #[test]
    fn arlington_is_mostly_gabled_and_spot_checks_match_the_photo() {
        let f = find("us-arlington-ma").unwrap();
        let (c, g, fps, _) = aligned(f);
        let fits: Vec<(Vec2, RoofFit)> = fps.iter().filter_map(|fp| Some((centroid(fp), roof_of(&c, &g, fp)?))).collect();
        let count = |s: RoofShape| fits.iter().filter(|(_, r)| r.shape == s).count();
        let (gabled, hipped) = (count(RoofShape::Gabled), count(RoofShape::Hipped));
        assert!(gabled * 100 >= fits.len() * 40, "{gabled} gabled of {}", fits.len());
        assert!(gabled > hipped && (gabled + hipped) * 100 >= fits.len() * 70, "{gabled} gabled, {hipped} hipped of {}", fits.len());
        let at =
            |x: f32, y: f32| &fits.iter().min_by(|a, b| (a.0.x - x).hypot(a.0.y - y).total_cmp(&(b.0.x - x).hypot(b.0.y - y))).unwrap().1;
        for (x, y, shape) in SPOT_CHECKS {
            let r = at(*x, *y);
            assert_eq!(r.shape, *shape, "roof near ({x}, {y}): {r:?}");
        }
    }

    #[test]
    fn trees_have_tree_heights() {
        for f in US_FIXTURES.iter().filter(|f| f.residential) {
            let (_, g, fps, _) = aligned(f);
            let refs: Vec<&[Vec2]> = fps.iter().map(|v| v.as_slice()).collect();
            let t = trees(&g, &refs);
            assert!(t.len() >= 150, "{}: {} trees", f.name, t.len());
            let ok = t.iter().filter(|t| (4.0..=35.0).contains(&t.height_m)).count();
            assert!(ok * 100 >= t.len() * 95, "{}: {ok} of {} in 4-35 m", f.name, t.len());
            assert!(t.iter().all(|t| (0.5..=15.0).contains(&t.crown_radius_m) && t.height_m >= 2.0));
            // Not on a house.
            assert!(t.iter().all(|t| !fps.iter().any(|fp| crate::features::point_in(t.pos, fp))), "{}", f.name);
        }
    }

    #[test]
    fn fences_are_found_in_arlington_and_bay_view() {
        for (name, min_fences, min_len) in [("us-arlington-ma", 40, 400.0), ("us-bayview-wi", 20, 120.0)] {
            let f = find(name).unwrap();
            let (c, g, fps, _) = aligned(f);
            let refs: Vec<&[Vec2]> = fps.iter().map(|v| v.as_slice()).collect();
            let fs = fences(&c, &g, &refs);
            let fence: Vec<&FenceLine> = fs.iter().filter(|f| !f.hedge).collect();
            let len: f32 = fence.iter().map(|f| f.length()).sum();
            assert!(fence.len() >= min_fences && len >= min_len, "{name}: {} fences, {len} m", fence.len());
            assert!(fs.iter().all(|f| f.length() >= 3.0 && (FENCE_LOW_M..=FENCE_HIGH_M).contains(&f.height_m) && f.points.len() == 2));
            // None run through a house.
            for x in &fs {
                let mid = Vec2::new((x.points[0].x + x.points[1].x) / 2.0, (x.points[0].y + x.points[1].y) / 2.0);
                assert!(!fps.iter().any(|fp| crate::features::point_in(mid, fp)), "{name}: {x:?}");
            }
        }
        let f = find("us-arlington-ma").unwrap();
        let (c, g, fps, _) = aligned(f);
        let refs: Vec<&[Vec2]> = fps.iter().map(|v| v.as_slice()).collect();
        assert!(fences(&c, &g, &refs).iter().filter(|f| f.hedge).count() >= 20, "Arlington hedges");
    }

    #[test]
    fn heights_tell_houses_from_open_ground() {
        for f in US_FIXTURES.iter().filter(|f| f.residential) {
            let (_, g, fps, _) = aligned(f);
            let houses: Vec<(f32, f32, f32)> =
                fps.iter().filter(|fp| sim::map::signed_area(fp).abs() >= 60.0).filter_map(|fp| height_stats(&g, fp)).collect();
            let tall = houses.iter().filter(|h| h.1 >= 3.0).count();
            assert!(tall * 10 >= houses.len() * 9, "{}: {tall} of {} footprints stand 3 m or more", f.name, houses.len());
            assert!(houses.iter().all(|h| h.0 <= h.1 && h.1 <= h.2));
        }
    }

    #[test]
    fn products_are_deterministic() {
        for name in ["us-arlington-ma", "us-bayview-wi"] {
            let f = find(name).unwrap();
            let run = || {
                let (c, g, fps, d) = aligned(f);
                let refs: Vec<&[Vec2]> = fps.iter().map(|v| v.as_slice()).collect();
                let roofs: Vec<Option<RoofFit>> = fps.iter().map(|fp| roof_of(&c, &g, fp)).collect();
                let (t, fs) = (trees(&g, &refs), fences(&c, &g, &refs));
                (d, g, roofs, t, fs)
            };
            // Bit-exact, NaN included (heights of points off the grid are NaN).
            let digest = |r: &(Vec2, Grids, Vec<Option<RoofFit>>, Vec<TreeTop>, Vec<FenceLine>)| {
                use std::hash::{Hash, Hasher};
                let mut h = std::collections::hash_map::DefaultHasher::new();
                for v in [&r.1.dtm, &r.1.dsm, &r.1.ndsm, &r.1.hag] {
                    v.iter().for_each(|x| x.to_bits().hash(&mut h));
                }
                (&r.1.building, &r.1.veg, &r.1.cell_pts).hash(&mut h);
                format!("{:?} {:?} {:?} {:?}", r.0, r.2, r.3, r.4).hash(&mut h);
                h.finish()
            };
            let (a, b) = (run(), run());
            assert_eq!(digest(&a), digest(&b), "{name}: two runs differ");
            assert!(a.3.len() > 100 && !a.4.is_empty());
        }
    }

    // ---------------------------------------------------------------- tools (ignored; run by hand)

    /// Re-fetch every fixture's cloud (raw downloads cached under `$MAPGEN_LIDAR_CACHE`, default
    /// `<temp>/mapgen-lidar`): `cargo test -p mapgen --release refetch_lidar_fixtures -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn refetch_lidar_fixtures() {
        for f in US_FIXTURES.iter().filter(|f| f.residential) {
            let (bin, _) = fixture_paths(&f.dir(), f.bbox());
            let _ = std::fs::remove_file(&bin);
            let proj = Projection::with_size(f.lat, f.lon, f.size);
            let c = for_fixture(f.bbox(), &proj, &f.dir()).unwrap().unwrap();
            println!("{}: {} {} points of {}", f.name, c.work_unit, c.points.len(), c.raw_points);
        }
    }

    /// Fetch any place through [`fetch_cached`] and print what came back:
    /// `LIDAR_PLACE=lat,lon,size LIDAR_CACHE=<dir> cargo test -p mapgen --release fetch_place -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn fetch_place() {
        let v: Vec<f64> = std::env::var("LIDAR_PLACE").expect("LIDAR_PLACE=lat,lon,size").split(',').map(|x| x.parse().unwrap()).collect();
        let proj = Projection::with_size(v[0], v[1], v[2]);
        let cache = std::path::PathBuf::from(std::env::var("LIDAR_CACHE").expect("LIDAR_CACHE=<dir>"));
        let t = std::time::Instant::now();
        match fetch_cached(proj.bbox(), &proj, &cache) {
            Ok(c) => {
                let g = Grids::new(&c);
                println!(
                    "{} ({}, acquired {}): {} points kept of {}, {:.1}/m2, classes {:?}, {:.1} s",
                    c.work_unit,
                    c.year,
                    c.date,
                    c.points.len(),
                    c.raw_points,
                    g.density,
                    c.class_counts(),
                    t.elapsed().as_secs_f32()
                );
                println!("trees {}, roof cells {}", trees(&g, &[]).len(), g.building.iter().filter(|&&b| b).count());
            }
            Err(e) => println!("error: {e}"),
        }
    }

    /// Per-fixture numbers for `docs/maps/lidar_notes.md`.
    #[test]
    #[ignore]
    fn summary() {
        for f in US_FIXTURES.iter().filter(|f| f.residential) {
            let t0 = std::time::Instant::now();
            let (c, g, fps, d) = aligned(f);
            let t1 = t0.elapsed().as_secs_f32();
            let refs: Vec<&[Vec2]> = fps.iter().map(|v| v.as_slice()).collect();
            println!(
                "== {} ({} {}, acquired {}): {} points kept of {}; {:.1} returns/m2 kept; classified {}; registration {:?}",
                f.name,
                c.work_unit,
                c.year,
                c.date,
                c.points.len(),
                c.raw_points,
                g.density,
                g.classified,
                d
            );
            println!("   classes {:?}", c.class_counts());
            let dtm = sorted(g.dtm.clone());
            let seen = 100.0 * g.ground_seen.iter().filter(|&&s| s).count() as f32 / g.ground_seen.len() as f32;
            println!(
                "   DTM {:.1}..{:.1} m, ground seen in {seen:.0} % of cells, roof cells {}, vegetation cells {}",
                dtm[0],
                dtm[dtm.len() - 1],
                g.building.iter().filter(|&&b| b).count(),
                g.veg.iter().filter(|&&b| b).count()
            );
            let mut shapes = std::collections::BTreeMap::new();
            let mut fits = Vec::new();
            for fp in &fps {
                if let Some(r) = roof_of(&c, &g, fp) {
                    *shapes.entry(format!("{:?}", r.shape)).or_insert(0) += 1;
                    fits.push((centroid(fp), sim::map::signed_area(fp).abs(), r));
                }
            }
            let t2 = t0.elapsed().as_secs_f32();
            println!("   roofs {} of {} footprints: {:?}", fits.len(), fps.len(), shapes);
            let ridges = sorted(fits.iter().filter(|f| (60.0..400.0).contains(&f.1)).map(|f| f.2.ridge_m).collect());
            let eaves = sorted(fits.iter().filter(|f| (60.0..400.0).contains(&f.1)).map(|f| f.2.eave_m).collect());
            let pitches = sorted(fits.iter().filter(|f| f.2.pitch_deg > 0.0).map(|f| f.2.pitch_deg).collect());
            let shifts = sorted(fits.iter().map(|f| f.2.shift.x.hypot(f.2.shift.y)).collect());
            println!(
                "   house ridge p10/50/90 {:.1}/{:.1}/{:.1} m, eave {:.1}/{:.1}/{:.1} m, pitch {:.0}/{:.0}/{:.0} deg, per-roof extra shift median {:.1} m",
                pct(&ridges, 0.1), pct(&ridges, 0.5), pct(&ridges, 0.9), pct(&eaves, 0.1), pct(&eaves, 0.5), pct(&eaves, 0.9), pct(&pitches, 0.1), pct(&pitches, 0.5), pct(&pitches, 0.9), pct(&shifts, 0.5)
            );
            for (p, a, r) in &fits {
                if std::env::var_os("ALL_ROOFS").is_some() {
                    println!("     roof at ({:.1}, {:.1}) {a:.0} m2: {:?} eave {:.1} ridge {:.1} pitch {:.0} ridge az {:?} storeys {} pts {} rms {:.2}", p.x, p.y, r.shape, r.eave_m, r.ridge_m, r.pitch_deg, r.ridge_azimuth_deg.map(|a| a.round()), r.storeys, r.points, r.fit_rms_m);
                }
            }
            let t = trees(&g, &refs);
            let t3 = t0.elapsed().as_secs_f32();
            let th = sorted(t.iter().map(|t| t.height_m).collect());
            let tr = sorted(t.iter().map(|t| t.crown_radius_m).collect());
            let tallest = t.iter().max_by(|a, b| a.height_m.total_cmp(&b.height_m)).unwrap();
            println!(
                "   trees {}: height p10/50/90/max {:.1}/{:.1}/{:.1}/{:.1} m, crown radius median {:.1} m; tallest at ({:.0}, {:.0})",
                t.len(),
                pct(&th, 0.1),
                pct(&th, 0.5),
                pct(&th, 0.9),
                th[th.len() - 1],
                pct(&tr, 0.5),
                tallest.pos.x,
                tallest.pos.y
            );
            let fs = fences(&c, &g, &refs);
            let t4 = t0.elapsed().as_secs_f32();
            for hedge in [false, true] {
                let v: Vec<&FenceLine> = fs.iter().filter(|f| f.hedge == hedge).collect();
                let hs = sorted(v.iter().map(|f| f.height_m).collect());
                if let Some(l) = v.iter().max_by(|a, b| a.length().total_cmp(&b.length())) {
                    println!(
                        "   {} {}: {:.0} m, height median {:.1} m; longest {:.1} m ({:.0},{:.0})-({:.0},{:.0}) {:.1} m tall",
                        if hedge { "hedges" } else { "fences" },
                        v.len(),
                        v.iter().map(|f| f.length()).sum::<f32>(),
                        pct(&hs, 0.5),
                        l.length(),
                        l.points[0].x,
                        l.points[0].y,
                        l.points[1].x,
                        l.points[1].y,
                        l.height_m
                    );
                }
            }
            println!("   times: load + grids {t1:.2} s, roofs {:.2} s, trees {:.2} s, fences {:.2} s", t2 - t1, t3 - t2, t4 - t3);
        }
    }

    fn cube(r: u8, g: u8, b: u8) -> u8 {
        let q = |v: u8| ((v as u16 * 6) / 256) as u8;
        q(r) * 36 + q(g) * 6 + q(b)
    }

    /// Overlay pictures (photo and LiDAR surfaces with footprints, ridge lines, fences, hedges and tree tops) in
    /// `$DBG_DIR`; `CROP=x0,y0,side,px_per_m` and `ONLY=<name part>` narrow them.
    #[test]
    #[ignore]
    fn debug_images() {
        let out = std::path::PathBuf::from(std::env::var("DBG_DIR").expect("set DBG_DIR"));
        std::fs::create_dir_all(&out).unwrap();
        let mut pal: Vec<[u8; 3]> = Vec::new();
        for r in 0..6u8 {
            for g in 0..6u8 {
                for b in 0..6u8 {
                    pal.push([r * 51, g * 51, b * 51]);
                }
            }
        }
        pal.extend_from_slice(&[
            [255, 0, 0],
            [0, 255, 0],
            [255, 255, 0],
            [0, 255, 255],
            [255, 0, 255],
            [255, 128, 0],
            [0, 0, 255],
            [255, 255, 255],
        ]);
        let (red, yel, cya, mag, ora, blu, wht) = (216u8, 218u8, 219u8, 220u8, 221u8, 222u8, 223u8);
        let crop: Vec<f32> = std::env::var("CROP").unwrap_or("0,0,300,3".into()).split(',').map(|v| v.parse().unwrap()).collect();
        let (x0, y0, side, scale) = (crop[0], crop[1], crop[2], crop[3]);
        let w = (side * scale) as usize;
        let to_px = |p: Vec2| -> Option<(usize, usize)> {
            let (x, y) = ((p.x - x0) * scale, (y0 + side - p.y) * scale);
            (x >= 0.0 && y >= 0.0 && (x as usize) < w && (y as usize) < w).then_some((x as usize, y as usize))
        };
        let line = |img: &mut [u8], a: Vec2, b: Vec2, col: u8| {
            let n = ((b.x - a.x).hypot(b.y - a.y) * scale * 2.0).ceil() as usize + 1;
            for k in 0..=n {
                let t = k as f32 / n as f32;
                if let Some((x, y)) = to_px(Vec2::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t)) {
                    img[y * w + x] = col;
                }
            }
        };
        let only = std::env::var("ONLY").unwrap_or_default();
        for f in US_FIXTURES.iter().filter(|f| f.name.contains(&only)) {
            let (c, g, fps, _) = aligned(f);
            let refs: Vec<&[Vec2]> = fps.iter().map(|v| v.as_slice()).collect();
            let a = crate::aerial::fetch_cached(f.bbox(), f.size, &f.dir()).unwrap();
            let mut photo = vec![0u8; w * w];
            let mut lid = vec![0u8; w * w];
            for r in 0..w {
                for col in 0..w {
                    let p = Vec2::new(x0 + (col as f32 + 0.5) / scale, y0 + side - (r as f32 + 0.5) / scale);
                    if let Some((pc, pr)) = a.px(p.x as f64, p.y as f64) {
                        let [rr, gg, bb] = a.rgb_at(pc, pr);
                        photo[r * w + col] = cube(rr, gg, bb);
                    }
                    if let Some(k) = g.cell_of(p.x, p.y) {
                        let h = (g.ndsm[k] * 10.0).min(255.0) as u8;
                        lid[r * w + col] = if g.building[k] {
                            cube(120 + h / 2, 60, 60)
                        } else if g.veg[k] {
                            cube(40, 80 + h / 2, 40)
                        } else {
                            cube(h, h, h)
                        };
                    }
                }
            }
            let fs = fences(&c, &g, &refs);
            let ts = trees(&g, &refs);
            for img in [&mut photo, &mut lid] {
                for fp in &fps {
                    for i in 0..fp.len() {
                        line(img, fp[i], fp[(i + 1) % fp.len()], blu);
                    }
                    if let Some(rf) = roof_of(&c, &g, fp) {
                        let col = match rf.shape {
                            RoofShape::Gabled => yel,
                            RoofShape::Hipped => ora,
                            RoofShape::Flat => wht,
                            RoofShape::Skillion => cya,
                            RoofShape::Complex => mag,
                        };
                        let m = centroid(fp);
                        let ctr = Vec2::new(m.x + rf.shift.x, m.y + rf.shift.y);
                        let d = rf.ridge_dir.unwrap_or(Vec2::new(0.5, 0.0));
                        line(img, Vec2::new(ctr.x - d.x * 4.0, ctr.y - d.y * 4.0), Vec2::new(ctr.x + d.x * 4.0, ctr.y + d.y * 4.0), col);
                    }
                }
                for x in &fs {
                    line(img, x.points[0], x.points[1], if x.hedge { cya } else { red });
                }
                for t in &ts {
                    line(img, Vec2::new(t.pos.x - 0.7, t.pos.y), Vec2::new(t.pos.x + 0.7, t.pos.y), mag);
                    line(img, Vec2::new(t.pos.x, t.pos.y - 0.7), Vec2::new(t.pos.x, t.pos.y + 0.7), mag);
                }
            }
            std::fs::write(out.join(format!("{}_photo.png", f.name)), crate::png::encode_png_with(w, w, &photo, &pal)).unwrap();
            std::fs::write(out.join(format!("{}_lidar.png", f.name)), crate::png::encode_png_with(w, w, &lid, &pal)).unwrap();
        }
    }
}
