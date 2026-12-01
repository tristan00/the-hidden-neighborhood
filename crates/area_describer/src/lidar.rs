
use crate::build::Projection;
use crate::json::{self, Json};
use crate::net;
use crate::scene::Vec2;
use std::io::Cursor;
use std::path::{Path, PathBuf};

pub const BUCKET: &str = "https://s3-us-west-2.amazonaws.com/usgs-lidar-public";
pub const INDEX_URL: &str = "https://raw.githubusercontent.com/hobu/usgs-lidar/master/boundaries/resources.geojson";
pub const ATTRIBUTION: &str = "USGS 3DEP LiDAR, public domain";
pub const BUFFER_M: f64 = 10.0;
pub const CELL: f32 = 0.5;

const MIN_COVER: f64 = 0.95;
const MAX_TRIES: usize = 3;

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

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub class: u8,
    pub ret: u8,
    pub nret: u8,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Cloud {
    pub points: Vec<Point>,
    pub size: f64,
    pub work_unit: String,
    pub year: u32,
    pub date: String,
    pub raw_points: u64,
    pub raster: bool,
}

impl Cloud {
    pub fn attribution(&self) -> &'static str {
        if let Some(p) = crate::elevation::PROVIDERS.iter().find(|p| p.name == self.work_unit) { return p.attribution; }
        match self.work_unit.as_str() {
            "IGN_LiDAR_HD" => "IGN LiDAR HD (Licence Ouverte 2.0)",
            "swissSURFACE3D" => "swissSURFACE3D, swisstopo (Open Government Data)",
            "NRW_3D_Messdaten" => "3D-Messdaten, Geobasis NRW (dl-de/zero-2-0)",
            "Bavaria_DOM20_DGM1" => "DOM20/DGM1, Bayerische Vermessungsverwaltung (CC BY 4.0)",
            "Scottish_Public_Sector_LiDAR" => "Scottish Public Sector LiDAR (Open Government Licence v3)",
            "AHN5" => "AHN5 point cloud via GeoTiles.nl (CC0)",
            "Welsh_Government_LiDAR" => "Welsh Government LiDAR 2020-23 (Open Government Licence v3)",
            "Saxony_DOM1_DGM1" => "DOM1 and DGM1, Landesamt fuer Geobasisinformation Sachsen (dl-de/by-2-0)",
            "EA_National_LIDAR" => "Environment Agency National LIDAR Programme (Open Government Licence v3; OSGB36/ODN)",
            _ => ATTRIBUTION,
        }
    }

    pub fn class_counts(&self) -> Vec<(u8, usize)> {
        let mut n = [0usize; 256];
        for p in &self.points {
            n[p.class as usize] += 1;
        }
        (0..256).filter(|&c| n[c] > 0).map(|c| (c as u8, n[c])).collect()
    }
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


const R_EARTH_3857: f64 = 6378137.0;

pub fn merc_to_latlon(x: f64, y: f64) -> (f64, f64) {
    let lon = (x / R_EARTH_3857).to_degrees();
    let lat = (2.0 * (y / R_EARTH_3857).exp().atan() - std::f64::consts::FRAC_PI_2).to_degrees();
    (lat, lon)
}

pub fn latlon_to_merc(lat: f64, lon: f64) -> (f64, f64) {
    let x = R_EARTH_3857 * lon.to_radians();
    let y = R_EARTH_3857 * (std::f64::consts::FRAC_PI_4 + lat.to_radians() / 2.0).tan().ln();
    (x, y)
}

pub fn buffered((s, w, n, e): (f64, f64, f64, f64), m: f64) -> (f64, f64, f64, f64) {
    let dlat = m / 111_320.0;
    let dlon = m / (111_320.0 * ((s + n) / 2.0).to_radians().cos());
    (s - dlat, w - dlon, n + dlat, e + dlon)
}


#[derive(Clone, Debug, PartialEq)]
pub struct Resource {
    pub name: String,
    pub year: u32,
    pub points: u64,
    pub url: String,
}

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

fn ring_touches(ring: &[(f64, f64)], (s, w, n, e): (f64, f64, f64, f64)) -> bool {
    if ring.iter().any(|&(x, y)| x >= w && x <= e && y >= s && y <= n) {
        return true;
    }
    (0..=4).any(|i| (0..=4).any(|j| point_in_ring(w + (e - w) * i as f64 / 4.0, s + (n - s) * j as f64 / 4.0, ring)))
}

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

#[derive(Clone, Debug, PartialEq)]
pub struct EptInfo {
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

pub fn parse_hierarchy(text: &str) -> Result<Vec<(Key, i64)>, String> {
    match json::parse(text)? {
        Json::Obj(v) => Ok(v.iter().filter_map(|(k, n)| Some((Key::parse(k)?, n.as_f64()? as i64))).collect()),
        _ => Err("hierarchy is not an object".into()),
    }
}

fn touches_xy(b: &[f64; 6], q: (f64, f64, f64, f64)) -> bool {
    b[0] < q.2 && b[3] > q.0 && b[1] < q.3 && b[4] > q.1
}

pub fn nodes_touching(
    root: &[f64; 6],
    q: (f64, f64, f64, f64),
    get: &dyn Fn(&str) -> Result<Vec<u8>, String>,
) -> Result<Vec<(Key, i64)>, String> {
    let mut hier: std::collections::BTreeMap<Key, i64> = Default::default();
    let load = |k: &Key, hier: &mut std::collections::BTreeMap<Key, i64>| -> Result<(), String> {
        let b = get(&format!("ept-hierarchy/{}.json", k.name()))?;
        for (kk, n) in parse_hierarchy(&String::from_utf8_lossy(&b))? {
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

pub fn decode_las(bytes: &[u8]) -> Result<Vec<RawPoint>, String> {
    let mut out = Vec::new();
    decode_las_each(bytes, &mut |p| out.push(p))?;
    Ok(out)
}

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

pub fn gps_date(t: f64) -> String {
    let unix = t + 1e9 + 315_964_800.0;
    let days = (unix / 86400.0).floor() as i64;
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


pub fn raw_dir(cache_dir: &Path) -> PathBuf {
    cache_dir.join("lidar_raw")
}

pub fn fixture_paths(dir: &Path, (s, w, n, e): (f64, f64, f64, f64)) -> (PathBuf, PathBuf) {
    let stem = format!("lidar2_{s:.5}_{w:.5}_{n:.5}_{e:.5}");
    (dir.join(format!("{stem}.bin")), dir.join(format!("{stem}.txt")))
}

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

type ResourceRead = (Vec<Point>, (f64, f64), u64, usize);

fn utm_zone(epsg: Option<u32>) -> Option<u32> {
    match epsg {
        None | Some(3857) => Some(0),
        Some(e @ 26901..=26923) => Some(e - 26900),
        Some(e @ 6330..=6348) => Some(e - 6329),
        Some(e @ 3708..=3726) => Some(e - 3707),
        Some(e @ 3740..=3749) => Some(e - 3730),
        Some(e @ 32601..=32660) => Some(e - 32600),
        _ => None,
    }
}

fn read_resource(res: &Resource, bbox: (f64, f64, f64, f64), proj: &Projection, raw: &Path) -> Result<ResourceRead, String> {
    let dir = raw.join(safe(&res.name));
    let base = res.url.trim_end_matches("ept.json").to_string();
    let get = |rel: &str| -> Result<Vec<u8>, String> {
        let p = dir.join(rel.replace('/', std::path::MAIN_SEPARATOR_STR));
        net::cached(&p, || net::get_retry(&format!("{base}{rel}"), 300, 4))
    };
    let info = parse_ept(&String::from_utf8_lossy(&get("ept.json")?))?;
    let Some(zone) = utm_zone(info.srs_epsg) else {
        return Err(format!("{}: SRS EPSG:{:?} is not handled", res.name, info.srs_epsg));
    };
    let plan = |lat: f64, lon: f64| if zone == 0 { latlon_to_merc(lat, lon) } else { crate::de::utm(lat, lon, zone) };
    let affine = crate::ign_lidar::Affine::with(proj, plan);
    if !info.data_type.is_empty() && info.data_type != "laszip" && info.data_type != "laz" {
        return Err(format!("{}: EPT data type {} (only laszip is handled)", res.name, info.data_type));
    }
    let (s, w, n, e) = buffered(bbox, BUFFER_M);
    let corners = [(s, w), (s, e), (n, w), (n, e)].map(|(a, b)| plan(a, b));
    let (x0, y0) = corners.iter().fold((f64::MAX, f64::MAX), |a, c| (a.0.min(c.0), a.1.min(c.1)));
    let (x1, y1) = corners.iter().fold((f64::MIN, f64::MIN), |a, c| (a.0.max(c.0), a.1.max(c.1)));
    let q = (x0, y0, x1, y1);
    if !touches_xy(&info.bounds_conforming, q) {
        return Ok((Vec::new(), (0.0, 0.0), 0, 0));
    }
    let nodes = nodes_touching(&info.bounds, q, &get)?;
    let keys: Vec<Key> = nodes.iter().map(|n| n.0).collect();
    let files: Vec<Result<Vec<u8>, String>> = keys.iter().map(|k| get(&format!("ept-data/{}.laz", k.name()))).collect();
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
            let (mx, my) = if zone == 0 {
                let (lat, lon) = merc_to_latlon(r.x, r.y);
                if lat < bs || lat > bn || lon < bw || lon > be {
                    continue;
                }
                proj.project((lat, lon))
            } else {
                affine.to_map(r.x, r.y)
            };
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

pub fn canonical_pub(points: &mut [Point]) {
    canonical(points)
}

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

pub fn fetch_full(bbox: (f64, f64, f64, f64), proj: &Projection, cache_dir: &Path) -> Result<(Cloud, FetchStats), String> {
    let t0 = std::time::Instant::now();
    let raw = raw_dir(cache_dir);
    let index = net::cached(&raw.join("resources.geojson"), || net::get_retry(INDEX_URL, 300, 3))?;
    let mut cands = parse_index(&String::from_utf8_lossy(&index), bbox)?;
    cands.extend(parse_index(include_str!("../models/noaa_lidar.json"), bbox)?);
    cands.sort_by_key(|c| std::cmp::Reverse(c.year));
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


pub const FIXTURE_MAX_BYTES: usize = 12_000_000;
const MAGIC: &[u8; 8] = b"UL3DEP2\0";
const TILE_CM: i64 = 256;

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

pub fn save_fixture(c: &Cloud, dir: &Path, bbox: (f64, f64, f64, f64), stats: Option<&FetchStats>) -> Result<PathBuf, String> {
    let (bin, txt) = fixture_paths(dir, bbox);
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let bytes = encode(c);
    std::fs::write(&bin, &bytes).map_err(|e| e.to_string())?;
    let mut note = format!(
        "source: {}\nwork unit: {}\ncollection year: {}\nsource acquisition date/range: {}\npoints in file: {} of {} in the square + {BUFFER_M} m buffer\n  kept first: lowest ground and highest return per {CELL} m cell, every return 0.4-3 m up, lowest raised return per cell; then the rest in a fixed pseudo-random order; noise dropped\nclasses kept: {:?}\nfile bytes: {}\n",
        c.attribution(),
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

fn mix(mut v: u64) -> u64 {
    v = (v ^ (v >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    v = (v ^ (v >> 27)).wrapping_mul(0x94d049bb133111eb);
    v ^ (v >> 31)
}

pub fn budget_for(size: f64) -> usize {
    (FIXTURE_MAX_BYTES as f64 * (size / 300.0).powi(2).max(1.0)) as usize
}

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
    let mut k = (((max_bytes as f64 / full_bytes as f64) * n as f64 * 1.15) as usize).min(n);
    loop {
        let t = take(k);
        if encode(&t).len() <= max_bytes || k < 1000 {
            return t;
        }
        k = k * 49 / 50;
    }
}


#[derive(Clone, Debug, PartialEq)]
pub struct Grids {
    pub cell: f32,
    pub ox: f32,
    pub oy: f32,
    pub w: usize,
    pub h: usize,
    pub dtm: Vec<f32>,
    pub dsm: Vec<f32>,
    pub ndsm: Vec<f32>,
    pub ground_seen: Vec<bool>,
    pub returns: Vec<u32>,
    pub building: Vec<bool>,
    pub veg: Vec<bool>,
    pub hag: Vec<f32>,
    pub cell_start: Vec<u32>,
    pub cell_pts: Vec<u32>,
    pub classified: bool,
    pub density: f32,
    pub raster: bool,
    pub veg_classed: bool,
    pub band_n: Vec<u16>,
    pub band_veg: Vec<u16>,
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
    pub fn ndsm_at(&self, x: f32, y: f32) -> Option<f32> {
        self.cell_of(x, y).map(|c| self.ndsm[c])
    }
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
            veg_classed: matches!(cloud.work_unit.as_str(), "swissSURFACE3D" | "IGN_LiDAR_HD" | "EA_National_LIDAR"),
            band_n: vec![0; n],
            band_veg: vec![0; n],
            band_top: vec![f32::NAN; n],
        };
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
        let ground_cells = g.dtm.iter().filter(|v| v.is_finite()).count();
        g.ground_seen = g.dtm.iter().map(|v| v.is_finite()).collect();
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
        g.dtm = fill_holes(&g.dtm, w, h, 40);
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
                if crate::scene::point_in_polygon(Vec2::new(p.x - shift.x, p.y - shift.y), poly) {
                    out.push(c);
                }
            }
        }
        out
    }
}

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

pub fn height_stats(g: &Grids, polygon: &[Vec2]) -> Option<(f32, f32, f32)> {
    let mut v: Vec<f32> = g.cells_in(polygon, Vec2::new(0.0, 0.0)).into_iter().map(|c| g.ndsm[c]).collect();
    if v.is_empty() {
        let n = polygon.len().max(1) as f32;
        let c = Vec2::new(polygon.iter().map(|p| p.x).sum::<f32>() / n, polygon.iter().map(|p| p.y).sum::<f32>() / n);
        return g.ndsm_at(c.x, c.y).map(|z| (z, z, z));
    }
    v.sort_by(|a, b| a.total_cmp(b));
    Some((v[0], v[v.len() / 2], v[v.len() - 1]))
}


#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum RoofShape {
    Flat,
    Gabled,
    Gambrel,
    Hipped,
    Skillion,
    Complex,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RoofPlane {
    pub share: f32,
    pub slope_deg: f32,
    pub azimuth_deg: f32,
    pub coefficients: [f64; 3],
}

#[derive(Clone, Debug, PartialEq)]
pub struct RoofFit {
    pub shape: RoofShape,
    pub wing_eave_m: Option<f32>,
    pub wing_share: f32,
    pub eave_m: f32,
    pub ridge_m: f32,
    pub pitch_deg: f32,
    pub ridge_dir: Option<Vec2>,
    pub ridge_azimuth_deg: Option<f32>,
    pub storeys: u8,
    pub points: usize,
    pub fit_rms_m: f32,
    pub cover: f32,
    pub planes: Vec<RoofPlane>,
    pub shift: Vec2,
    pub ground_z: f32,
    pub ground_observed: bool,
    pub mask_cover: f32,
    pub plane_envelope: bool,
    pub boundary_support: f32,
    pub eave_support: f32,
    pub cloud: Vec<(f64, f64, f64)>,
    pub centre: Vec2,
}

pub fn storeys_from_eave(eave_m: f32) -> u8 {
    ((eave_m - 1.2) / 2.9).round().clamp(1.0, 60.0) as u8
}

pub fn storey_cut(eaves: &[f32], usual: f32) -> f32 {
    let mut s: Vec<f32> = eaves.iter().copied().filter(|e| (2.2..=9.0).contains(e)).collect();
    if s.len() < 8 {
        return usual;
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
    let Some((_, k)) = best else { return usual };
    let (ml, mh) = (s[..k].iter().sum::<f32>() / k as f32, s[k..].iter().sum::<f32>() / (n - k) as f32);
    let cut = (s[k - 1] + s[k]) / 2.0;
    let near = s.iter().filter(|e| (cut - 0.4..cut + 0.4).contains(*e)).count();
    if mh - ml >= 1.8 && (3.6..=6.0).contains(&cut) && near * 10 <= n {
        cut
    } else {
        usual
    }
}

pub fn storeys_from_eave_cut(eave_m: f32, cut: f32) -> u8 {
    if eave_m < cut {
        1
    } else {
        ((eave_m - 1.2) / 2.9).round().clamp(2.0, 60.0) as u8
    }
}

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

pub fn register(g: &Grids, footprint: &[Vec2], max_m: f32) -> (Vec2, f32) {
    let k = (max_m / g.cell).round() as i64;
    let base = g.cells_in(footprint, Vec2::new(0.0, 0.0));
    if base.is_empty() {
        return (Vec2::new(0.0, 0.0), 0.0);
    }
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
    let inside_share = |di: i64, dj: i64| base.iter().filter(|&&c| at(c, di, dj)).count() as f32 / base.len() as f32;
    if inside_share(best.1, best.2) < inside_share(0, 0) {
        return Vec2::new(0.0, 0.0);
    }
    Vec2::new(best.1 as f32 * g.cell, best.2 as f32 * g.cell)
}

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
        let Some(((a, b, c), rms)) = fit_plane(&q) else { break };
        let slope = (a.hypot(b)).atan().to_degrees();
        let az = ((-a).atan2(-b).to_degrees() + 360.0) % 360.0;
        let mut zs: Vec<f32> = q.iter().map(|p| p.2 as f32).collect();
        zs.sort_by(|a, b| a.total_cmp(b));
        out.push((
            RoofPlane { share: inl.len() as f32 / total as f32, slope_deg: slope as f32, azimuth_deg: az as f32, coefficients: [a, b, c] },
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
    if azs.len() == 2 && ang_diff(azs[0], azs[1]) > 145.0 && planes.iter().filter(|p| p.share >= 0.08).map(|p| p.share).sum::<f32>() >= 0.8 && azs.iter().all(|a| {
        let slopes: Vec<_> = planes.iter().filter(|p| p.share >= 0.08 && p.slope_deg >= 6.0 && ang_diff(p.azimuth_deg, *a) <= 35.0).map(|p| p.slope_deg).collect();
        let low = slopes.iter().copied().fold(f32::INFINITY, f32::min);
        let high = slopes.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        slopes.len() >= 2 && low < 45.0 && high > 45.0 && high - low >= 15.0
    }) { return RoofShape::Gambrel; }
    match azs.len() {
        1 if cover > 0.6 => RoofShape::Skillion,
        2 if ang_diff(azs[0], azs[1]) > 145.0 => RoofShape::Gabled,
        3 | 4 => RoofShape::Hipped,
        _ => RoofShape::Complex,
    }
}

fn roof_envelope(planes: &[RoofPlane], shape: RoofShape, footprint: &[Vec2], centre: Vec2, points: &[(f64, f64, f64)]) -> Option<(f32, f32)> {
    if !matches!(shape, RoofShape::Gabled | RoofShape::Gambrel | RoofShape::Hipped | RoofShape::Skillion) { return None; }
    let major: Vec<_> = planes.iter().filter(|p| p.share >= if shape == RoofShape::Gambrel { 0.08 } else { 0.12 }).collect();
    if major.is_empty() || major.iter().map(|p| p.share).sum::<f32>() < 0.8 || major.iter().any(|p| p.slope_deg < 6.0) { return None; }
    let height = |x: f64, y: f64| major.iter().map(|p| { let [a, b, c] = p.coefficients; a * x + b * y + c }).fold(f64::INFINITY, f64::min);
    let mut residuals: Vec<_> = points.iter().map(|p| (height(p.0, p.1) - p.2).abs() as f32).collect();
    residuals.sort_by(f32::total_cmp);
    if pct(&residuals, 0.9) > 0.35 { return None; }
    let poly: Vec<_> = footprint.iter().map(|p| Vec2::new(p.x - centre.x, p.y - centre.y)).collect();
    let mut candidates = poly.clone();
    for i in 0..major.len() {
        for j in i + 1..major.len() {
            let p = major[i].coefficients;
            let q = major[j].coefficients;
            let (a, b, c) = (p[0] - q[0], p[1] - q[1], p[2] - q[2]);
            for k in 0..poly.len() {
                let (u, v) = (poly[k], poly[(k + 1) % poly.len()]);
                let d0 = a * u.x as f64 + b * u.y as f64 + c;
                let d1 = a * v.x as f64 + b * v.y as f64 + c;
                if (d0 >= 0.0) != (d1 >= 0.0) {
                    let t = (d0 / (d0 - d1)) as f32;
                    candidates.push(Vec2::new(u.x + t * (v.x - u.x), u.y + t * (v.y - u.y)));
                }
            }
            for r in major.iter().skip(j + 1) {
                let (d, e, f) = (p[0] - r.coefficients[0], p[1] - r.coefficients[1], p[2] - r.coefficients[2]);
                let det = a * e - b * d;
                if det.abs() < 1e-6 { continue; }
                let v = Vec2::new(((b * f - c * e) / det) as f32, ((c * d - a * f) / det) as f32);
                if crate::scene::point_in_polygon(v, &poly) { candidates.push(v); }
            }
        }
    }
    let eave = poly.iter().map(|p| height(p.x as f64, p.y as f64) as f32).fold(f32::INFINITY, f32::min);
    let ridge = candidates.iter().map(|p| height(p.x as f64, p.y as f64) as f32).fold(f32::NEG_INFINITY, f32::max);
    (eave >= 1.0 && ridge > eave && ridge < 150.0 && ridge - eave <= 25.0).then_some((eave, ridge))
}

fn roof_boundary_support(planes: &[RoofPlane], footprint: &[Vec2], centre: Vec2, points: &[(f64, f64, f64)], eave: f32) -> (f32, f32) {
    let major: Vec<_> = planes.iter().filter(|p| p.share >= 0.08).collect();
    if major.is_empty() { return (0.0, 0.0); }
    let height = |x: f64, y: f64| major.iter().map(|p| p.coefficients[0] * x + p.coefficients[1] * y + p.coefficients[2]).fold(f64::INFINITY, f64::min);
    let supported: Vec<_> = points.iter().filter(|p| (height(p.0, p.1) - p.2).abs() <= 0.35).collect();
    let (mut all, mut hit, mut low, mut low_hit) = (0, 0, 0, 0);
    for i in 0..footprint.len() {
        let (a, b) = (footprint[i], footprint[(i + 1) % footprint.len()]);
        let n = (a.x - b.x).hypot(a.y - b.y).ceil().max(1.0) as usize;
        for j in 0..n {
            let t = (j as f32 + 0.5) / n as f32;
            let (x, y) = ((a.x + (b.x - a.x) * t - centre.x) as f64, (a.y + (b.y - a.y) * t - centre.y) as f64);
            let seen = supported.iter().any(|p| (p.0 - x).hypot(p.1 - y) <= 1.25);
            all += 1;
            hit += seen as usize;
            if height(x, y) <= eave as f64 + 0.5 { low += 1; low_hit += seen as usize; }
        }
    }
    (hit as f32 / all.max(1) as f32, low_hit as f32 / low.max(1) as f32)
}

pub fn roof_of(cloud: &Cloud, g: &Grids, footprint: &[Vec2]) -> Option<RoofFit> {
    if footprint.len() < 3 {
        return None;
    }
    let small = crate::scene::signed_area(footprint).abs() < 40.0;
    let still = register(g, footprint, 0.0);
    let moved = register(g, footprint, 2.5);
    let (shift, mask_cover) = if still.1 >= 0.7 || moved.1 < still.1 + 0.2 { still } else { moved };
    let fp: Vec<Vec2> = footprint.iter().map(|p| Vec2::new(p.x + shift.x, p.y + shift.y)).collect();
    let cells = g.cells_in(footprint, shift);
    if cells.is_empty() {
        return None;
    }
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
            if crate::scene::point_in_polygon(p, &fp) {
                inner_dtm.push(g.dtm[c]);
                continue;
            }
            let d = dist_boundary(p, &fp);
            if (1.0..=3.0).contains(&d) && g.ground_seen[c] && !g.building[c] {
                ring.push(g.dtm[c]);
            }
        }
    }
    let ground_observed = ring.len() >= 4;
    let ground_z = if ground_observed { median(&mut ring)? } else { median(&mut inner_dtm)? };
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
    let mut major: Vec<(RoofPlane, f64, usize, f32)> = planes.iter().copied().filter(|p| p.0.share >= if shape == RoofShape::Gambrel { 0.08 } else { 0.12 }).collect();
    major.sort_by(|a, b| b.0.share.total_cmp(&a.0.share));
    let envelope = roof_envelope(&planes.iter().map(|p| p.0).collect::<Vec<_>>(), shape, &fp, ctr, &pts);
    if shape == RoofShape::Gambrel && envelope.is_none() { shape = RoofShape::Complex; }
    let mut hs: Vec<f32> = pts.iter().map(|p| p.2 as f32).collect();
    hs.sort_by(|a, b| a.total_cmp(b));
    let (p10, p95, p98) = (pct(&hs, 0.10), pct(&hs, 0.95), pct(&hs, 0.98));
    let flat_top = if small && p95 - pct(&hs, 0.5) > 1.5 { pct(&hs, 0.5) } else { p95 };
    let mut eave = envelope.map_or_else(|| match (shape, major.iter().find(|p| p.0.slope_deg >= 6.0)) {
        (RoofShape::Flat, _) => flat_top,
        (_, Some(p)) => p.3.max(p10),
        _ => p10,
    }, |e| e.0);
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
    let mut wing_eave = None;
    let mut wing_share = 0.0f32;
    if shape != RoofShape::Flat && envelope.is_none() {
        let mut inner: Vec<f32> = pts
            .iter()
            .filter(|p| dist_boundary(Vec2::new(ctr.x + p.0 as f32, ctr.y + p.1 as f32), &fp) >= 1.5)
            .map(|p| p.2 as f32)
            .collect();
        inner.sort_by(|a, b| a.total_cmp(b));
        let mut high: Vec<f32> = hs.iter().copied().filter(|h| *h > eave + 2.0).collect();
        high.sort_by(|a, b| a.total_cmp(b));
        let deciles: Vec<f32> = (1..=9).map(|k| pct(&hs, k as f32 / 10.0)).collect();
        let low_flat = deciles.windows(2).enumerate().any(|(k, w)| w[1] - w[0] >= 1.5 && k < 7);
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
    let ridge = if let Some((_, ridge)) = envelope { ridge } else if shape == RoofShape::Flat { if flat_top < p95 { eave } else { p98.max(eave) } } else { {
        let base = wing_eave.unwrap_or(eave).max(eave);
        pct(&hs, 0.90).min(base + 0.7 * half_width.max(1.0)).max(eave)
    } };
    let pitch = major.first().map(|p| if p.0.slope_deg >= 6.0 { p.0.slope_deg } else { 0.0 }).unwrap_or(0.0);
    let main_sloped = major.iter().find(|p| p.0.slope_deg >= 6.0);
    let (ridge_dir, ridge_az) = match (shape, main_sloped) {
        (RoofShape::Flat, _) | (_, None) => (None, None),
        (_, Some(p)) => {
            let a = (p.0.azimuth_deg + 90.0).rem_euclid(180.0);
            let d = Vec2::new(a.to_radians().sin(), a.to_radians().cos());
            (Some(d), Some(a))
        }
    };
    let in_major: usize = major.iter().map(|p| p.2).sum();
    let rms =
        if in_major > 0 { (major.iter().map(|p| p.1 * p.1 * p.2 as f64).sum::<f64>() / in_major as f64).sqrt() as f32 } else { f32::NAN };
    if matches!(shape, RoofShape::Gabled | RoofShape::Gambrel) {
        if let Some(d) = ridge_dir {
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
    let support = roof_boundary_support(&major.iter().map(|p| p.0).collect::<Vec<_>>(), &fp, ctr, &pts, eave);
    Some(RoofFit {
        centre: Vec2::new(ctr.x - shift.x, ctr.y - shift.y),
        plane_envelope: envelope.is_some(),
        boundary_support: support.0,
        eave_support: support.1,
        ground_observed,
        wing_eave_m: wing_eave,
        wing_share,
        shape,
        eave_m: eave,
        ridge_m: ridge,
        pitch_deg: pitch,
        ridge_dir,
        ridge_azimuth_deg: ridge_az,
        storeys: storeys_from_eave(eave),
        fit_rms_m: rms,
        cover: major.iter().map(|p| p.0.share).sum(),
        planes: major.into_iter().map(|p| p.0).collect(),
        shift,
        ground_z,
        points: pts.len(),
        cloud: pts,
        mask_cover,
    })
}


#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TreeTop {
    pub pos: Vec2,
    pub height_m: f32,
    pub crown_radius_m: f32,
}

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
    let canopy: Vec<bool> = (0..n)
        .map(|c| {
            if chm[c] >= 1.5 {
                return true;
            }
            if excl[c] || sm[c] < 1.5 {
                return false;
            }
            let (i, j) = (c % w, c / w);
            let mut hits = 0usize;
            if i > 0 && chm[c - 1] >= 1.5 { hits += 1; }
            if i + 1 < w && chm[c + 1] >= 1.5 { hits += 1; }
            if j > 0 && chm[c - w] >= 1.5 { hits += 1; }
            if j + 1 < h && chm[c + w] >= 1.5 { hits += 1; }
            hits >= 2
        })
        .collect();
    let mut up = vec![usize::MAX; n];
    for c in 0..n {
        if !canopy[c] {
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
            if canopy[d] && sm[d] > sm[best] {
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
                .filter(|&(_, d)| d <= 3.5)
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

#[derive(Clone, Debug, PartialEq)]
pub struct FenceLine {
    pub points: Vec<Vec2>,
    pub height_m: f32,
    pub hedge: bool,
}

impl FenceLine {
    pub fn length(&self) -> f32 {
        self.points.windows(2).map(|w| (w[1].x - w[0].x).hypot(w[1].y - w[0].y)).sum()
    }
}

pub const FENCE_LOW_M: f32 = 0.6;
pub const EAVE_LIKE_M: f32 = 2.2;

fn along_wall(s: &Seg, buildings: &[&[Vec2]]) -> bool {
    let sl = (s.b.x - s.a.x).hypot(s.b.y - s.a.y).max(1e-3);
    let su = Vec2::new((s.b.x - s.a.x) / sl, (s.b.y - s.a.y) / sl);
    let mut spans: Vec<(f32, f32)> = Vec::new();
    for poly in buildings {
        for i in 0..poly.len() {
            let (p, q) = (poly[i], poly[(i + 1) % poly.len()]);
            let el = (q.x - p.x).hypot(q.y - p.y);
            if el < 1.5 {
                continue;
            }
            let eu = Vec2::new((q.x - p.x) / el, (q.y - p.y) / el);
            if (su.x * eu.x + su.y * eu.y).abs() < 0.978 {
                continue;
            }
            let en = Vec2::new(-eu.y, eu.x);
            let off = |v: Vec2| ((v.x - p.x) * en.x + (v.y - p.y) * en.y).abs();
            if off(s.a).max(off(s.b)) > 1.6 {
                continue;
            }
            let r = |v: Vec2| (v.x - s.a.x) * su.x + (v.y - s.a.y) * su.y;
            let (r0, r1) = (r(p).min(r(q)).max(0.0), r(p).max(r(q)).min(sl));
            if r1 > r0 {
                spans.push((r0, r1));
            }
        }
    }
    spans.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (mut covered, mut end) = (0.0f32, 0.0f32);
    for (a, b) in spans {
        let a = a.max(end);
        if b > a {
            covered += b - a;
            end = b;
        }
    }
    covered >= 0.6 * sl
}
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
    let mut core_top = vec![f32::NAN; nb];
    let mut wide_bins = vec![false; nb];
    let (mut core, mut flank, mut outer, mut wide, mut wide_veg) = (0u32, 0u32, 0u32, 0u32, 0u32);
    let mut core_h = Vec::new();
    let mut wide_h = Vec::new();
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
    let alone = core as f32 / wide.max(1) as f32;
    let under = canopy > 0.5;
    let fence = core as f32 >= per_m * l
        && thin >= 0.8
        && alone >= if under { 0.75 } else { 0.6 }
        && cont >= if under { 0.9 } else { 0.75 }
        && top_sd <= if under { 0.2 } else { 0.3 };
    let fence = fence || (g.density >= 6.0 && l >= 8.0 && canopy <= 0.1 && core as f32 >= per_m * l && thin >= 0.6 && cont >= 0.9 && top_sd <= 0.2);
    let wide_cont = wide_bins.iter().filter(|&&v| v).count() as f32 / nb as f32;
    let m = across.len().max(1) as f32;
    let (vt, vs, cts) = (stt / m - (st / m).powi(2), sss / m - (ss / m).powi(2), sts / m - (st / m) * (ss / m));
    let axis_deg = (0.5 * (2.0 * cts).atan2(vt - vs)).to_degrees().abs();
    across.sort_by(|a, b| a.total_cmp(b));
    let width = if across.len() >= 10 { pct(&across, 0.9) - pct(&across, 0.1) } else { 0.0 };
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
        let veg = p.nret > 1;
        pts.push(BandPt { p: Vec2::new(p.x, p.y), hag: h, veg });
    }
    let side = g.w as f32 * g.cell;
    let bk = Buckets::new(&pts, g.ox, side);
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
        .filter(|s| s.hedge || s.height < EAVE_LIKE_M || !along_wall(s, buildings))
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

pub fn retaining_walls(g: &Grids, buildings: &[&[Vec2]]) -> Vec<(Vec<Vec2>, f32)> {
    if g.raster || g.density < 2.0 {
        return Vec::new();
    }
    let mut excl = poly_mask(g, buildings, 2);
    let b = dilate(&g.building, g.w, g.h, 2);
    for c in 0..excl.len() {
        excl[c] |= b[c];
    }
    let (w, h) = (g.w, g.h);
    let sample = |x: f32, y: f32| -> Option<f32> {
        let (i, j) = (x.round() as isize, y.round() as isize);
        if i < 0 || j < 0 || i as usize >= w || j as usize >= h {
            return None;
        }
        let c = j as usize * w + i as usize;
        (!excl[c] && g.ground_seen[c] && g.dtm[c].is_finite()).then_some(g.dtm[c])
    };
    let mut grad = vec![0.0f32; w * h];
    let mut drop_m = vec![0.0f32; w * h];
    let mut step_dir = vec![(0.0f32, 0.0f32); w * h];
    for j in 4..h.saturating_sub(4) {
        for i in 4..w.saturating_sub(4) {
            let c = j * w + i;
            if excl[c] || !g.ground_seen[c] {
                continue;
            }
            let (Some(xm), Some(xp), Some(ym), Some(yp)) = (sample(i as f32 - 1.0, j as f32), sample(i as f32 + 1.0, j as f32), sample(i as f32, j as f32 - 1.0), sample(i as f32, j as f32 + 1.0)) else {
                continue;
            };
            let (gx, gy) = (xp - xm, yp - ym);
            let mag = gx.hypot(gy);
            if !(0.65..=4.5).contains(&mag) {
                continue;
            }
            let (ux, uy) = (gx / mag, gy / mag);
            let (Some(hi1), Some(hi2), Some(lo1), Some(lo2)) = (
                sample(i as f32 + ux * 2.0, j as f32 + uy * 2.0),
                sample(i as f32 + ux * 4.0, j as f32 + uy * 4.0),
                sample(i as f32 - ux * 2.0, j as f32 - uy * 2.0),
                sample(i as f32 - ux * 4.0, j as f32 - uy * 4.0),
            ) else {
                continue;
            };
            let d = hi1 - lo1;
            if (0.75..=4.5).contains(&d) && (hi2 - hi1).abs() < 0.25 * d && (lo1 - lo2).abs() < 0.25 * d {
                grad[c] = mag;
                drop_m[c] = d;
                step_dir[c] = (ux, uy);
            }
        }
    }
    let mut ridge = vec![false; w * h];
    for j in 4..h.saturating_sub(4) {
        for i in 4..w.saturating_sub(4) {
            let c = j * w + i;
            if grad[c] <= 0.0 {
                continue;
            }
            let (ux, uy) = step_dir[c];
            let (di, dj) = (ux.round() as isize, uy.round() as isize);
            let a = (j as isize + dj) as usize * w + (i as isize + di) as usize;
            let b = (j as isize - dj) as usize * w + (i as isize - di) as usize;
            if grad[c] >= grad[a] && grad[c] > grad[b] {
                ridge[c] = true;
            }
        }
    }
    let size = w as f32 * g.cell - 2.0 * BUFFER_M as f32;
    let mut seen = vec![false; w * h];
    let mut out = Vec::new();
    for s in 0..w * h {
        if !ridge[s] || seen[s] {
            continue;
        }
        let mut stack = vec![s];
        let mut comp = Vec::new();
        seen[s] = true;
        let dir0 = step_dir[s];
        while let Some(c) = stack.pop() {
            comp.push(c);
            let (i, j) = (c % w, c / w);
            for dj in -1isize..=1 {
                for di in -1isize..=1 {
                    if di == 0 && dj == 0 {
                        continue;
                    }
                    let nb = (j as isize + dj) as usize * w + (i as isize + di) as usize;
                    let d = step_dir[nb];
                    if ridge[nb] && !seen[nb] && dir0.0 * d.0 + dir0.1 * d.1 > 0.85 {
                        seen[nb] = true;
                        stack.push(nb);
                    }
                }
            }
        }
        if comp.len() < 6 {
            continue;
        }
        let pts: Vec<Vec2> = comp.iter().map(|&c| g.centre(c)).collect();
        let mean = pts.iter().fold(Vec2::new(0.0, 0.0), |a, p| Vec2::new(a.x + p.x, a.y + p.y));
        let mean = Vec2::new(mean.x / pts.len() as f32, mean.y / pts.len() as f32);
        let (sxx, sxy, syy) = pts.iter().fold((0.0f32, 0.0f32, 0.0f32), |a, p| {
            let (dx, dy) = (p.x - mean.x, p.y - mean.y);
            (a.0 + dx * dx, a.1 + dx * dy, a.2 + dy * dy)
        });
        let th = 0.5 * (2.0 * sxy).atan2(sxx - syy);
        let (ux, uy) = (th.cos(), th.sin());
        let mut ordered: Vec<(f32, Vec2)> = pts.iter().map(|&p| ((p.x - mean.x) * ux + (p.y - mean.y) * uy, p)).collect();
        ordered.sort_by(|a, b| a.0.total_cmp(&b.0));
        let len = ordered.last().unwrap().0 - ordered[0].0;
        let perp_rms = (pts.iter().map(|p| (-(p.x - mean.x) * uy + (p.y - mean.y) * ux).powi(2)).sum::<f32>() / pts.len() as f32).sqrt();
        if len < 3.0 || perp_rms > 0.6 {
            continue;
        }
        let a = Vec2::new(mean.x + ux * ordered[0].0, mean.y + uy * ordered[0].0);
        let b = Vec2::new(mean.x + ux * ordered.last().unwrap().0, mean.y + uy * ordered.last().unwrap().0);
        if a.x < 0.0 || a.y < 0.0 || b.x < 0.0 || b.y < 0.0 || a.x > size || a.y > size || b.x > size || b.y > size {
            continue;
        }
        let mut hs: Vec<f32> = comp.iter().map(|&c| drop_m[c]).collect();
        let height = median(&mut hs).unwrap_or(1.0).clamp(0.75, 4.0);
        out.push((vec![a, b], height));
    }
    out
}

#[cfg(test)]
mod roof_tests {
    use super::*;

    fn fitted(kind: usize, slope: f32) -> RoofFit {
        fitted_with_inset(kind, slope, 0.0)
    }

    fn fitted_with_inset(kind: usize, slope: f32, inset: f32) -> RoofFit {
        let footprint = vec![Vec2::new(10.0, 10.0), Vec2::new(26.0, 10.0), Vec2::new(26.0, 30.0), Vec2::new(10.0, 30.0)];
        let mut points = Vec::new();
        for y in 0..80 {
            for x in 0..80 {
                let (x, y) = ((x as f32 + 0.5) * 0.5, (y as f32 + 0.5) * 0.5);
                points.push(Point { x, y, z: 100.0, class: class::GROUND, ret: 1, nret: 1 });
                if crate::scene::point_in_polygon(Vec2::new(x, y), &footprint) && dist_boundary(Vec2::new(x, y), &footprint) >= inset {
                    let height = match kind {
                        0 => 6.0,
                        1 => 3.0 + (8.0 - (x - 18.0).abs()) * slope,
                        2 => 3.0 + (8.0 - (x - 18.0).abs()).min(10.0 - (y - 20.0).abs()) * slope,
                        4 => { let d = 8.0 - (x - 18.0).abs(); 3.0 + d.min(2.0) * 1.8 + (d - 2.0).max(0.0) * 0.45 },
                        _ => 3.0 + (x - 10.0) * slope,
                    };
                    points.push(Point { x, y, z: 100.0 + height, class: class::BUILDING, ret: 1, nret: 1 });
                }
            }
        }
        let cloud = Cloud { raw_points: points.len() as u64, points, size: 40.0, work_unit: String::new(), year: 2022, date: String::new(), raster: false };
        let grid = Grids::new(&cloud);
        roof_of(&cloud, &grid, &footprint).unwrap()
    }

    #[test]
    fn physical_roof_dimensions_preserve_eaves_and_steep_ridges() {
        let mut max_error = 0.0f32;
        for (kind, slope) in [(0, 0.0), (1, 0.35), (1, 0.8), (1, 1.2), (2, 0.8), (3, 0.4)] {
            let fit = fitted(kind, slope);
            let (eave, ridge) = if kind == 0 { (6.0, 6.0) } else { (3.0, 3.0 + if kind == 3 { 16.0 } else { 8.0 } * slope) };
            println!("kind={kind} slope={slope} expected={eave:.2}/{ridge:.2} fit={:.2}/{:.2} shape={:?}", fit.eave_m, fit.ridge_m, fit.shape);
            max_error = max_error.max((fit.eave_m - eave).abs()).max((fit.ridge_m - ridge).abs());
        }
        assert!(max_error < 0.6, "max physical height error {max_error}");
    }

    #[test]
    fn two_pitch_roof_requires_opposed_supported_envelope() {
        let fit = fitted(4, 0.0);
        assert_eq!(fit.shape, RoofShape::Gambrel, "{:?}", fit.planes);
        assert!(fit.plane_envelope);
        assert!((fit.eave_m - 3.0).abs() < 0.6 && (fit.ridge_m - 9.3).abs() < 0.6);
        assert_eq!(fitted(1, 0.8).shape, RoofShape::Gabled);
    }

    #[test]
    fn upper_planes_do_not_establish_observed_eave_support() {
        let complete = fitted(1, 0.8);
        let partial = fitted_with_inset(1, 0.8, 2.0);
        assert!(complete.plane_envelope && partial.plane_envelope);
        assert!((complete.ridge_m - partial.ridge_m).abs() < 0.2);
        assert!(complete.eave_support > 0.8 && complete.boundary_support > 0.8);
        assert!(partial.eave_support < 0.2 && partial.boundary_support < 0.2);
    }

    #[test]
    fn retaining_wall_step_detected_while_smooth_slope_rejected() {
        let mut pts_wall = Vec::new();
        let mut pts_hill = Vec::new();
        for j in 0..80 {
            for i in 0..80 {
                let (x, y) = ((i as f32 + 0.5) * 0.5, (j as f32 + 0.5) * 0.5);
                let zw = if x >= 20.0 && (10.0..=30.0).contains(&y) { 101.4 } else { 100.0 };
                pts_wall.push(Point { x, y, z: zw, class: class::GROUND, ret: 1, nret: 1 });
                pts_hill.push(Point { x, y, z: 100.0 + x * 0.85, class: class::GROUND, ret: 1, nret: 1 });
            }
        }
        let gw = Grids::new(&Cloud { raw_points: pts_wall.len() as u64, points: pts_wall, size: 40.0, work_unit: String::new(), year: 2022, date: String::new(), raster: false });
        let gh = Grids::new(&Cloud { raw_points: pts_hill.len() as u64, points: pts_hill, size: 40.0, work_unit: String::new(), year: 2022, date: String::new(), raster: false });
        let walls = retaining_walls(&gw, &[]);
        assert_eq!(walls.len(), 3, "{walls:?}");
        assert!(walls.iter().all(|w| (w.1 - 1.4).abs() < 0.2), "{walls:?}");
        assert!(retaining_walls(&gh, &[]).is_empty());
    }

}
