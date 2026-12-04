use super::grid::Grids;
use super::las::{decode_las_each, gps_date};
use super::{buffered, canonical, class, mix, Cloud, Point, BUFFER_M};
use crate::build::Projection;
use crate::net::HttpClient;
use rayon::prelude::*;
use serde_json::Value;

const BUCKET: &str = "https://s3-us-west-2.amazonaws.com/usgs-lidar-public";
const INDEX_URL: &str = "https://raw.githubusercontent.com/hobu/usgs-lidar/master/boundaries/resources.geojson";
const MIN_COVER: f64 = 0.95;
const MAX_TRIES: usize = 3;
const R_EARTH_3857: f64 = 6378137.0;
const FIXTURE_MAX_BYTES: usize = 12_000_000;

fn merc_to_latlon(x: f64, y: f64) -> (f64, f64) {
    let lon = (x / R_EARTH_3857).to_degrees();
    let lat = (2.0 * (y / R_EARTH_3857).exp().atan() - std::f64::consts::FRAC_PI_2).to_degrees();
    (lat, lon)
}

fn latlon_to_merc(lat: f64, lon: f64) -> (f64, f64) {
    let x = R_EARTH_3857 * lon.to_radians();
    let y = R_EARTH_3857 * (std::f64::consts::FRAC_PI_4 + lat.to_radians() / 2.0).tan().ln();
    (x, y)
}

#[derive(Clone, Debug, PartialEq)]
struct Resource {
    name: String,
    year: u32,
    url: String,
}

fn year_of(name: &str) -> u32 {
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

fn ring_touches(ring: &[(f64, f64)], (s, w, n, e): (f64, f64, f64, f64)) -> bool {
    if ring.iter().any(|&(lat, lon)| lon >= w && lon <= e && lat >= s && lat <= n) {
        return true;
    }
    (0..=4).any(|i| (0..=4).any(|j| area::geom::ll_inside(s + (n - s) * j as f64 / 4.0, w + (e - w) * i as f64 / 4.0, ring)))
}

fn parse_index(text: &str, bbox: (f64, f64, f64, f64)) -> Result<Vec<Resource>, String> {
    let j: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for f in j.get("features").and_then(Value::as_array).map_or(&[][..], Vec::as_slice) {
        let Some(p) = f.get("properties") else { continue };
        let Some(name) = p.get("name").and_then(Value::as_str) else { continue };
        let Some(g) = f.get("geometry") else { continue };
        let coords = g.get("coordinates").and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
        let polys: Vec<&Value> = match g.get("type").and_then(Value::as_str) {
            Some("MultiPolygon") => coords.iter().collect(),
            Some("Polygon") => vec![g.get("coordinates").unwrap()],
            _ => continue,
        };
        let touches = polys.iter().any(|poly| {
            let Some(outer) = poly.as_array().and_then(|r| r.first()).and_then(Value::as_array) else { return false };
            let ring: Vec<(f64, f64)> = outer
                .iter()
                .filter_map(|c| {
                    let c = c.as_array()?;
                    Some((c.get(1)?.as_f64()?, c.first()?.as_f64()?))
                })
                .collect();
            ring.len() >= 3 && ring_touches(&ring, bbox)
        });
        if touches {
            out.push(Resource {
                name: name.to_string(),
                year: year_of(name),
                url: p.get("url").and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| format!("{BUCKET}/{name}/ept.json")),
            });
        }
    }
    out.sort_by(|a, b| b.year.cmp(&a.year).then(a.name.cmp(&b.name)));
    Ok(out)
}

#[derive(Clone, Debug, PartialEq)]
struct EptInfo {
    bounds: [f64; 6],
    bounds_conforming: [f64; 6],
    srs_epsg: Option<u32>,
    z_scale: f64,
    data_type: String,
}

fn vertical_scale(srs: Option<&Value>) -> f64 {
    const US_SURVEY_FT: f64 = 1200.0 / 3937.0;
    const INTL_FT: f64 = 0.3048;
    let Some(srs) = srs else { return 1.0 };
    if let Some(v) = srs.get("vertical").and_then(|v| v.as_str().and_then(|t| t.parse::<u32>().ok()).or(v.as_f64().map(|n| n as u32))) {
        match v {
            6360 | 8228 | 5702 | 6358 | 6643 | 6644 => return US_SURVEY_FT,
            5703 | 5773 | 5100 | 6357 | 6647 | 7661 | 7912 | 4979 | 5714 => return 1.0,
            _ => {}
        }
    }
    if let Some(wkt) = srs.get("wkt").and_then(Value::as_str) {
        let up = wkt.to_ascii_uppercase();
        if let Some(pos) = up.find("VERT_CS").or_else(|| up.find("VERTCRS")) {
            let sub = &up[pos..];
            if let Some(u) = sub.find("LENGTHUNIT[").or_else(|| sub.find("UNIT[")) {
                let tail = &sub[u..];
                let end = tail.find(']').unwrap_or(tail.len());
                let body = &tail[..end];
                if let Some(factor) = body.split(',').nth(1).and_then(|s| s.trim().parse::<f64>().ok()) {
                    if (0.29..=0.32).contains(&factor) {
                        return factor;
                    }
                    if (0.99..=1.01).contains(&factor) {
                        return 1.0;
                    }
                }
                if body.contains("SURVEY") || body.contains("FOOT_US") {
                    return US_SURVEY_FT;
                }
                if body.contains("FOOT") || body.contains("FEET") {
                    return INTL_FT;
                }
            }
        }
    }
    1.0
}

fn parse_ept(text: &str) -> Result<EptInfo, String> {
    let j: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let six = |k: &str| -> Result<[f64; 6], String> {
        let a = j.get(k).and_then(Value::as_array).ok_or(format!("ept.json: no {k}"))?;
        let v: Vec<f64> = a.iter().filter_map(Value::as_f64).collect();
        v.try_into().map_err(|_| format!("ept.json: {k} is not 6 numbers"))
    };
    let srs = j.get("srs");
    let epsg = srs.and_then(|s| s.get("horizontal")).and_then(|h| h.as_str().and_then(|t| t.parse().ok()).or(h.as_f64().map(|v| v as u32)));
    Ok(EptInfo {
        bounds: six("bounds")?,
        bounds_conforming: six("boundsConforming").or_else(|_| six("bounds"))?,
        srs_epsg: epsg,
        z_scale: vertical_scale(srs),
        data_type: j.get("dataType").and_then(Value::as_str).unwrap_or("").to_string(),
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct Key {
    d: u32,
    x: u64,
    y: u64,
    z: u64,
}

impl Key {
    fn parse(s: &str) -> Option<Key> {
        let mut it = s.split('-').map(|t| t.parse::<u64>().ok());
        let k = Key { d: it.next()?? as u32, x: it.next()??, y: it.next()??, z: it.next()?? };
        it.next().is_none().then_some(k)
    }
    fn name(&self) -> String {
        format!("{}-{}-{}-{}", self.d, self.x, self.y, self.z)
    }
    fn bounds(&self, root: &[f64; 6]) -> [f64; 6] {
        let f = (1u64 << self.d) as f64;
        let sp = [(root[3] - root[0]) / f, (root[4] - root[1]) / f, (root[5] - root[2]) / f];
        let mn = [root[0] + self.x as f64 * sp[0], root[1] + self.y as f64 * sp[1], root[2] + self.z as f64 * sp[2]];
        [mn[0], mn[1], mn[2], mn[0] + sp[0], mn[1] + sp[1], mn[2] + sp[2]]
    }
    fn children(&self) -> impl Iterator<Item = Key> + '_ {
        (0..8u64).map(move |i| Key {
            d: self.d + 1,
            x: 2 * self.x + (i & 1),
            y: 2 * self.y + ((i >> 1) & 1),
            z: 2 * self.z + ((i >> 2) & 1),
        })
    }
}

fn parse_hierarchy(text: &str) -> Result<Vec<(Key, i64)>, String> {
    match serde_json::from_str::<Value>(text).map_err(|e| e.to_string())? {
        Value::Object(v) => Ok(v.iter().filter_map(|(k, n)| Some((Key::parse(k)?, n.as_i64().or_else(|| n.as_f64().map(|x| x as i64))?))).collect()),
        _ => Err("hierarchy is not an object".into()),
    }
}

fn touches_xy(b: &[f64; 6], q: (f64, f64, f64, f64)) -> bool {
    b[0] < q.2 && b[3] > q.0 && b[1] < q.3 && b[4] > q.1
}

fn nodes_touching(
    root: &[f64; 6],
    q: (f64, f64, f64, f64),
    get: &dyn Fn(&str) -> Result<Vec<u8>, String>,
) -> Result<Vec<Key>, String> {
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
            out.push(k);
        }
        stack.extend(k.children());
    }
    out.sort();
    Ok(out)
}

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

fn read_resource(http: &HttpClient, res: &Resource, bbox: (f64, f64, f64, f64), proj: &Projection) -> Result<(Vec<Point>, (f64, f64)), String> {
    let base = res.url.trim_end_matches("ept.json").to_string();
    let get = |rel: &str| -> Result<Vec<u8>, String> { http.get_retry(&format!("{base}{rel}"), 300, 4) };
    let info = parse_ept(&String::from_utf8_lossy(&get("ept.json")?))?;
    let Some(zone) = utm_zone(info.srs_epsg) else {
        return Err(format!("{}: SRS EPSG:{:?} is not handled", res.name, info.srs_epsg));
    };
    let plan = |lat: f64, lon: f64| if zone == 0 { latlon_to_merc(lat, lon) } else { crate::crs::utm(lat, lon, zone) };
    let affine = crate::crs::Affine::with(proj, plan);
    if !info.data_type.is_empty() && info.data_type != "laszip" && info.data_type != "laz" {
        return Err(format!("{}: EPT data type {} (only laszip is handled)", res.name, info.data_type));
    }
    let (bs, bw, bn, be) = buffered(bbox, BUFFER_M);
    let corners = [(bs, bw), (bs, be), (bn, bw), (bn, be)].map(|(a, b)| plan(a, b));
    let (x0, y0) = corners.iter().fold((f64::MAX, f64::MAX), |a, c| (a.0.min(c.0), a.1.min(c.1)));
    let (x1, y1) = corners.iter().fold((f64::MIN, f64::MIN), |a, c| (a.0.max(c.0), a.1.max(c.1)));
    let q = (x0, y0, x1, y1);
    if !touches_xy(&info.bounds_conforming, q) {
        return Ok((Vec::new(), (0.0, 0.0)));
    }
    let keys = nodes_touching(&info.bounds, q, &get)?;
    let raw_files: Vec<Vec<u8>> = keys
        .par_iter()
        .map(|k| get(&format!("ept-data/{}.laz", k.name())))
        .collect::<Vec<_>>()
        .into_iter()
        .collect::<Result<Vec<_>, _>>()?;
    let decoded: Result<Vec<(Vec<Point>, Vec<f64>)>, String> = raw_files
        .par_iter()
        .map(|f| {
            let mut lpts = Vec::new();
            let mut lgps = Vec::new();
            decode_las_each(f, &mut |r| {
                if !(r.x >= x0 && r.x <= x1 && r.y >= y0 && r.y <= y1) {
                    return;
                }
                let (mx, my) = if zone == 0 {
                    let (lat, lon) = merc_to_latlon(r.x, r.y);
                    if lat < bs || lat > bn || lon < bw || lon > be {
                        return;
                    }
                    proj.project((lat, lon))
                } else {
                    affine.to_map(r.x, r.y)
                };
                if r.gps > 0.0 {
                    lgps.push(r.gps);
                }
                lpts.push(Point {
                    x: mx as f32,
                    y: my as f32,
                    z: (r.z * info.z_scale) as f32,
                    class: r.class,
                    ret: r.ret.max(1),
                    nret: r.nret.max(r.ret).max(1),
                });
            })?;
            Ok((lpts, lgps))
        })
        .collect();
    let mut pts = Vec::new();
    let mut gps_all = Vec::new();
    for (p, g) in decoded? {
        pts.extend(p);
        gps_all.extend(g);
    }
    let (mut g0, mut g1) = (f64::MAX, f64::MIN);
    if !gps_all.is_empty() {
        gps_all.sort_by(|a, b| a.total_cmp(b));
        g0 = gps_all[gps_all.len() / 100];
        g1 = gps_all[gps_all.len() * 99 / 100];
    }
    Ok((pts, (g0, g1)))
}

fn cover(points: &[Point], size: f64) -> f64 {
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

pub fn fetch(http: &HttpClient, bbox: (f64, f64, f64, f64), proj: &Projection) -> Result<Cloud, String> {
    let index = http.get_retry(INDEX_URL, 300, 3)?;
    let mut cands = parse_index(&String::from_utf8_lossy(&index), bbox)?;
    cands.extend(parse_index(include_str!("../../models/noaa_lidar.json"), bbox)?);
    cands.sort_by_key(|c| std::cmp::Reverse(c.year));
    if cands.is_empty() {
        return Err(format!("no USGS 3DEP LiDAR work unit in the index touches {bbox:?}"));
    }
    let mut tried = Vec::new();
    let mut best: Option<(f64, Cloud)> = None;
    for res in cands.iter().take(MAX_TRIES) {
        tried.push(res.name.clone());
        let (mut pts, (g0, g1)) = match read_resource(http, res, bbox, proj) {
            Ok(v) => v,
            Err(e) => {
                tried.push(format!("({e})"));
                continue;
            }
        };
        let cv = cover(&pts, proj.size);
        canonical(&mut pts);
        let date = if g0 <= g1 {
            let (a, b) = (gps_date(g0), gps_date(g1));
            if a == b { a } else { format!("{a}/{b}") }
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
    match best {
        Some((cv, c)) if cv > 0.0 => Ok(thin_to(&c, budget_for(proj.size))),
        _ => Err(format!("no USGS 3DEP LiDAR points over {bbox:?} (tried {})", tried.join(", "))),
    }
}

pub fn budget_for(size: f64) -> usize {
    (FIXTURE_MAX_BYTES as f64 * (size / 300.0).powi(2).max(1.0)) as usize
}

pub fn thin_to(c: &Cloud, max_bytes: usize) -> Cloud {
    let pts: Vec<Point> = c.points.iter().copied().filter(|p| !class::is_noise(p.class)).collect();
    let base = Cloud { points: pts, ..c.clone() };
    let max_points = (max_bytes / 3).max(1000);
    if base.points.len() <= max_points {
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
    order.par_sort_unstable_by_key(|&i| (prio[i], mix(i as u64 ^ 0x5eed)));
    let mut idx: Vec<usize> = order[..max_points.min(n)].to_vec();
    idx.par_sort_unstable();
    let mut kept: Vec<Point> = idx.into_iter().map(|i| pts[i]).collect();
    canonical(&mut kept);
    Cloud { points: kept, ..c.clone() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_ept_detects_vertical_foot_units_from_epsg_and_wkt() {
        let epsg = r#"{"bounds":[0,0,0,10,10,10],"srs":{"horizontal":"3857","vertical":"6360"}}"#;
        assert!((parse_ept(epsg).unwrap().z_scale - 1200.0 / 3937.0).abs() < 1e-9);
        let wkt = r#"{"bounds":[0,0,0,10,10,10],"srs":{"horizontal":"3857","wkt":"COMPD_CS[\"x\",PROJCS[\"y\"],VERT_CS[\"NAVD88\",UNIT[\"foot\",0.3048]]]"}}"#;
        assert!((parse_ept(wkt).unwrap().z_scale - 0.3048).abs() < 1e-9);
        let metric = r#"{"bounds":[0,0,0,10,10,10],"srs":{"horizontal":"3857","vertical":"5703"}}"#;
        assert!((parse_ept(metric).unwrap().z_scale - 1.0).abs() < 1e-9);
    }
}
