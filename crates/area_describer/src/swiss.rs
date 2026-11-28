
use crate::build::Projection;
use crate::ign_lidar::Affine;
use crate::json::{self, Json};
use crate::lidar::{self, Cloud, Point};
use crate::net;
use crate::osm::LatLon;
use std::path::Path;

const BORDER: &[(f64, f64)] = &[
    (47.59, 7.59),
    (47.56, 7.70),
    (47.60, 8.00),
    (47.56, 8.23),
    (47.60, 8.45),
    (47.81, 8.63),
    (47.70, 8.87),
    (47.66, 9.18),
    (47.53, 9.55),
    (47.50, 9.66),
    (47.24, 9.50),
    (47.06, 9.48),
    (47.06, 9.61),
    (46.99, 9.88),
    (46.85, 10.10),
    (46.99, 10.44),
    (46.85, 10.49),
    (46.63, 10.47),
    (46.47, 10.16),
    (46.23, 10.15),
    (46.36, 9.98),
    (46.33, 9.55),
    (46.24, 9.28),
    (45.98, 9.08),
    (45.82, 9.02),
    (45.95, 8.88),
    (46.12, 8.70),
    (46.30, 8.44),
    (46.20, 8.14),
    (45.93, 7.88),
    (45.87, 7.17),
    (45.92, 7.04),
    (46.10, 6.88),
    (46.39, 6.80),
    (46.40, 6.50),
    (46.32, 6.24),
    (46.19, 6.22),
    (46.14, 6.06),
    (46.13, 5.96),
    (46.29, 6.03),
    (46.46, 6.07),
    (46.71, 6.38),
    (46.90, 6.46),
    (47.06, 6.72),
    (47.17, 6.95),
    (47.36, 7.00),
    (47.50, 7.01),
    (47.49, 7.13),
    (47.42, 7.42),
    (47.50, 7.50),
];

pub fn covers(lat: f64, lon: f64) -> bool {
    let mut c = false;
    let mut j = BORDER.len() - 1;
    for i in 0..BORDER.len() {
        let ((yi, xi), (yj, xj)) = (BORDER[i], BORDER[j]);
        if (yi > lat) != (yj > lat) && lon < (xj - xi) * (lat - yi) / (yj - yi) + xi {
            c = !c;
        }
        j = i;
    }
    c
}

pub fn lv95(lat: f64, lon: f64) -> (f64, f64) {
    use std::f64::consts::FRAC_PI_4;
    let (a, f) = (6378137.0f64, 1.0 / 298.257223563);
    let e2 = f * (2.0 - f);
    let (p, l) = (lat.to_radians(), lon.to_radians());
    let n = a / (1.0 - e2 * p.sin().powi(2)).sqrt();
    let x = n * p.cos() * l.cos() - 674.374;
    let y = n * p.cos() * l.sin() - 15.056;
    let z = n * (1.0 - e2) * p.sin() - 405.346;
    let (ab, eb2) = (6377397.155f64, 0.006674372230614f64);
    let lam = y.atan2(x);
    let pp = (x * x + y * y).sqrt();
    let mut phi = (z / (pp * (1.0 - eb2))).atan();
    for _ in 0..8 {
        let nb = ab / (1.0 - eb2 * phi.sin().powi(2)).sqrt();
        let h = pp / phi.cos() - nb;
        phi = (z / pp / (1.0 - eb2 * nb / (nb + h))).atan();
    }
    let e = eb2.sqrt();
    let phi0 = (46.0f64 + 57.0 / 60.0 + 8.66 / 3600.0).to_radians();
    let lam0 = (7.0f64 + 26.0 / 60.0 + 22.5 / 3600.0).to_radians();
    let r = ab * (1.0 - eb2).sqrt() / (1.0 - eb2 * phi0.sin().powi(2));
    let alpha = (1.0 + eb2 / (1.0 - eb2) * phi0.cos().powi(4)).sqrt();
    let b0 = (phi0.sin() / alpha).asin();
    let iso = |q: f64| (FRAC_PI_4 + q / 2.0).tan().ln() - e / 2.0 * ((1.0 + e * q.sin()) / (1.0 - e * q.sin())).ln();
    let k = (FRAC_PI_4 + b0 / 2.0).tan().ln() - alpha * iso(phi0);
    let s = alpha * iso(phi) + k;
    let b = 2.0 * (s.exp().atan() - FRAC_PI_4);
    let ll = alpha * (lam - lam0);
    let lb = (ll.sin() / (b0.sin() * b.tan() + b0.cos() * ll.cos())).atan();
    let bb = (b0.cos() * b.sin() - b0.sin() * b.cos() * ll.cos()).asin();
    (2_600_000.0 + r * lb, 1_200_000.0 + r / 2.0 * ((1.0 + bb.sin()) / (1.0 - bb.sin())).ln())
}


const STAC: &str = "https://data.geo.admin.ch/api/stac/v0.9/collections";

fn stac_newest(collection: &str, suffix: &str, (s, w, n, e): (f64, f64, f64, f64), cache_dir: &Path) -> Result<Vec<(String, u32, String)>, String> {
    let path = lidar::raw_dir(cache_dir).join("ch").join(format!("{collection}_{s:.5}_{w:.5}_{n:.5}_{e:.5}.json"));
    let mut url = format!("{STAC}/{collection}/items?bbox={w:.6},{s:.6},{e:.6},{n:.6}&limit=100");
    let bytes = net::cached(&path, || {
        let mut all: Vec<String> = Vec::new();
        for _ in 0..20 {
            let b = net::get_retry(&url, 60, 3)?;
            let text = String::from_utf8_lossy(&b).into_owned();
            let j = json::parse(&text)?;
            for f in j.get("features").and_then(Json::as_arr).unwrap_or(&[]) {
                let id = f.get("id").and_then(Json::as_str).unwrap_or("");
                let year = f.get("properties").and_then(|p| p.get("datetime")).and_then(Json::as_str).unwrap_or("");
                let href = f
                    .get("assets")
                    .and_then(|a| match a {
                        Json::Obj(kv) => kv.iter().filter_map(|(_, v)| v.get("href").and_then(Json::as_str)).find(|h| h.ends_with(suffix)).map(str::to_string),
                        _ => None,
                    })
                    .unwrap_or_default();
                all.push(format!("{{\"id\":\"{id}\",\"datetime\":\"{year}\",\"href\":\"{href}\"}}"));
            }
            let next = j.get("links").and_then(Json::as_arr).and_then(|ls| ls.iter().find(|l| l.get("rel").and_then(Json::as_str) == Some("next"))).and_then(|l| l.get("href")?.as_str().map(String::from));
            match next {
                Some(nx) => url = nx,
                None => break,
            }
        }
        Ok(format!("[{}]", all.join(",")).into_bytes())
    })?;
    let j = json::parse(&String::from_utf8_lossy(&bytes))?;
    let mut best: Vec<(String, u32, String)> = Vec::new();
    for f in j.as_arr().unwrap_or(&[]) {
        let id = f.get("id").and_then(Json::as_str).unwrap_or("");
        let href = f.get("href").and_then(Json::as_str).unwrap_or("");
        let year: u32 = f.get("datetime").and_then(Json::as_str).and_then(|d| d.get(..4)).and_then(|y| y.parse().ok()).unwrap_or(0);
        let Some(key) = id.rsplit('_').next().filter(|k| k.contains('-')) else { continue };
        if href.is_empty() {
            continue;
        }
        match best.iter_mut().find(|b| b.0 == key) {
            Some(b) if b.1 >= year => {}
            Some(b) => *b = (key.to_string(), year, href.to_string()),
            None => best.push((key.to_string(), year, href.to_string())),
        }
    }
    best.sort();
    Ok(best)
}

fn u16_at(b: &[u8], o: usize) -> Result<usize, String> {
    b.get(o..o + 2).map(|s| u16::from_le_bytes([s[0], s[1]]) as usize).ok_or_else(|| "zip: truncated".to_string())
}
fn u32_at(b: &[u8], o: usize) -> Result<u64, String> {
    b.get(o..o + 4).map(|s| u32::from_le_bytes(s.try_into().unwrap()) as u64).ok_or_else(|| "zip: truncated".to_string())
}
fn u64_at(b: &[u8], o: usize) -> Result<u64, String> {
    b.get(o..o + 8).map(|s| u64::from_le_bytes(s.try_into().unwrap())).ok_or_else(|| "zip: truncated".to_string())
}

pub fn unzip_first(b: &[u8]) -> Result<Vec<u8>, String> {
    let lo = b.len().saturating_sub(22 + 65_535);
    let eocd = (lo..=b.len().saturating_sub(22)).rev().find(|&i| b[i..i + 4] == [0x50, 0x4b, 0x05, 0x06]).ok_or("zip: no end of central directory")?;
    let mut cd = u32_at(b, eocd + 16)?;
    if cd == 0xFFFF_FFFF {
        let loc = eocd.checked_sub(20).filter(|&l| b[l..l + 4] == [0x50, 0x4b, 0x06, 0x07]).ok_or("zip64: no locator")?;
        let z = u64_at(b, loc + 8)? as usize;
        cd = u64_at(b, z + 48)?;
    }
    let c = cd as usize;
    if b.get(c..c + 4) != Some(&[0x50, 0x4b, 0x01, 0x02]) {
        return Err("zip: bad central directory".into());
    }
    let method = u16_at(b, c + 10)?;
    let (mut comp, mut size, mut local) = (u32_at(b, c + 20)?, u32_at(b, c + 24)?, u32_at(b, c + 42)?);
    let (name_len, extra_len) = (u16_at(b, c + 28)?, u16_at(b, c + 30)?);
    if comp == 0xFFFF_FFFF || size == 0xFFFF_FFFF || local == 0xFFFF_FFFF {
        let mut o = c + 46 + name_len;
        let end = o + extra_len;
        while o + 4 <= end {
            let (id, len) = (u16_at(b, o)?, u16_at(b, o + 2)?);
            if id == 1 {
                let mut q = o + 4;
                for v in [&mut size, &mut comp, &mut local] {
                    if *v == 0xFFFF_FFFF {
                        *v = u64_at(b, q)?;
                        q += 8;
                    }
                }
            }
            o += 4 + len;
        }
    }
    let l = local as usize;
    if b.get(l..l + 4) != Some(&[0x50, 0x4b, 0x03, 0x04]) {
        return Err("zip: bad local header".into());
    }
    let data = l + 30 + u16_at(b, l + 26)? + u16_at(b, l + 28)?;
    let input = b.get(data..data + comp as usize).ok_or("zip: truncated data")?;
    match method {
        0 => Ok(input.to_vec()),
        8 => {
            use miniz_oxide::inflate::core::{decompress, inflate_flags::TINFL_FLAG_USING_NON_WRAPPING_OUTPUT_BUF, DecompressorOxide};
            use miniz_oxide::inflate::TINFLStatus;
            let mut out = vec![0u8; size as usize];
            let mut st = Box::<DecompressorOxide>::default();
            let (status, _, n) = decompress(&mut st, input, &mut out, 0, TINFL_FLAG_USING_NON_WRAPPING_OUTPUT_BUF);
            if status != TINFLStatus::Done || n != out.len() {
                return Err(format!("zip: inflate stopped ({status:?}, {n} of {size} bytes)"));
            }
            Ok(out)
        }
        m => Err(format!("zip: method {m} not supported")),
    }
}

pub fn fetch_full(bbox: (f64, f64, f64, f64), proj: &Projection, cache_dir: &Path) -> Result<Cloud, String> {
    let tiles = stac_newest("ch.swisstopo.swisssurface3d", ".las.zip", lidar::buffered(bbox, lidar::BUFFER_M), cache_dir)?;
    if tiles.is_empty() {
        return Err("no swissSURFACE3D tile covers the square".into());
    }
    let aff = Affine::with(proj, lv95);
    let b = lidar::BUFFER_M;
    let (x0, y0, x1, y1) = (-b, -b, proj.size + b, proj.size + b);
    let corners = [aff.to_l93(x0, y0), aff.to_l93(x1, y0), aff.to_l93(x0, y1), aff.to_l93(x1, y1)];
    let (e0, e1) = corners.iter().fold((f64::MAX, f64::MIN), |(a, z), c| (a.min(c.0), z.max(c.0)));
    let (n0, n1) = corners.iter().fold((f64::MAX, f64::MIN), |(a, z), c| (a.min(c.1), z.max(c.1)));
    let mut pts: Vec<Point> = Vec::new();
    let (mut t_lo, mut t_hi) = (f64::MAX, f64::MIN);
    let mut adjusted = true;
    let mut years: Vec<u32> = Vec::new();
    for (_, year, url) in &tiles {
        let name = url.rsplit('/').next().unwrap_or("tile.las.zip");
        let path = lidar::raw_dir(cache_dir).join("ch").join(name);
        let zipped = net::cached(&path, || net::get_retry(url, 1800, 3))?;
        let las = unzip_first(&zipped)?;
        drop(zipped);
        adjusted &= las.get(6).is_some_and(|g| g & 1 == 1);
        lidar::decode_las_each(&las, &mut |r| {
            if r.x < e0 || r.x > e1 || r.y < n0 || r.y > n1 {
                return;
            }
            let Some(class) = crate::ign_lidar::asprs(r.class) else { return };
            let (x, y) = aff.to_map(r.x, r.y);
            if x < x0 || x > x1 || y < y0 || y > y1 {
                return;
            }
            if r.gps > 0.0 {
                t_lo = t_lo.min(r.gps);
                t_hi = t_hi.max(r.gps);
            }
            pts.push(Point { x: x as f32, y: y as f32, z: r.z as f32, class, ret: r.ret.max(1), nret: r.nret.max(r.ret).max(1) });
        })?;
        years.push(*year);
    }
    if pts.is_empty() {
        return Err("swissSURFACE3D tiles hold no points over the square".into());
    }
    let date = if adjusted && t_lo < t_hi {
        let (a, z) = (lidar::gps_date(t_lo), lidar::gps_date(t_hi));
        if a == z { a } else { format!("{a}/{z}") }
    } else {
        String::new()
    };
    let year = date.get(..4).and_then(|y| y.parse().ok()).or_else(|| years.iter().min().copied()).unwrap_or(0);
    let raw_points = pts.len() as u64;
    let mut c = Cloud { points: pts, size: proj.size, work_unit: "swissSURFACE3D".into(), year, date, raw_points, raster: false };
    lidar::canonical_pub(&mut c.points);
    Ok(c)
}

pub fn fetch_cached(bbox: (f64, f64, f64, f64), proj: &Projection, cache_dir: &Path) -> Result<Cloud, String> {
    let dir = cache_dir.join("ch_lidar");
    let (bin, _) = lidar::fixture_paths(&dir, bbox);
    if bin.exists() {
        return lidar::load_fixture(&bin);
    }
    let full = fetch_full(bbox, proj, cache_dir)?;
    let c = lidar::thin_to(&full, lidar::budget_for(proj.size));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    lidar::save_fixture(&c, &dir, bbox, None)?;
    Ok(c)
}

pub fn photo_year(lat: f64, lon: f64, cache_dir: &Path) -> Result<String, String> {
    let (e, n) = lv95(lat, lon);
    let path = cache_dir.join(format!("ch_swissimage_year_{:.0}_{:.0}.json", (e / 1000.0).floor(), (n / 1000.0).floor()));
    let url = format!("https://api3.geo.admin.ch/rest/services/ech/MapServer/identify?geometryType=esriGeometryPoint&geometry={e:.1},{n:.1}&sr=2056&layers=all:ch.swisstopo.images-swissimage-dop10.metadata&tolerance=0&returnGeometry=false");
    let b = net::cached(&path, || net::get_retry(&url, 60, 3))?;
    let j = json::parse(&String::from_utf8_lossy(&b))?;
    j.get("results")
        .and_then(Json::as_arr)
        .and_then(|r| r.first())
        .and_then(|r| r.get("attributes"))
        .and_then(|a| a.get("datenstand"))
        .and_then(|d| d.as_str().map(str::to_string).or_else(|| d.as_f64().map(|v| format!("{v:.0}"))))
        .ok_or_else(|| "SWISSIMAGE: no flight year here".to_string())
}


#[derive(Clone, Debug, PartialEq)]
pub struct AvBuilding {
    pub ring: Vec<LatLon>,
    pub egid: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GwrBuilding {
    pub at: LatLon,
    pub egid: String,
    pub class: u32,
    pub dwellings: Option<u32>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Registers {
    pub buildings: Vec<AvBuilding>,
    pub pools: Vec<Vec<LatLon>>,
    pub shelters: Vec<Vec<LatLon>>,
    pub gwr: Vec<GwrBuilding>,
}

fn ring_of(g: &Json) -> Option<Vec<LatLon>> {
    let coords = g.get("coordinates").and_then(Json::as_arr)?;
    let outer = match g.get("type").and_then(Json::as_str)? {
        "Polygon" => coords.first()?.as_arr()?,
        "MultiPolygon" => coords.first()?.as_arr()?.first()?.as_arr()?,
        _ => return None,
    };
    let mut r: Vec<LatLon> = outer.iter().filter_map(|p| Some((p.as_arr()?.get(1)?.as_f64()?, p.as_arr()?.first()?.as_f64()?))).collect();
    if r.len() > 1 && r.first() == r.last() {
        r.pop();
    }
    (r.len() >= 3).then_some(r)
}

fn av_layer(layer: &str, (s, w, n, e): (f64, f64, f64, f64), cache_dir: &Path) -> Result<Vec<(String, String, Vec<LatLon>)>, String> {
    let path = cache_dir.join(format!("ch_av_{layer}_{s:.5}_{w:.5}_{n:.5}_{e:.5}.json"));
    let url = format!(
        "https://wfs.geodienste.ch/av_0/deu?SERVICE=WFS&VERSION=2.0.0&REQUEST=GetFeature&TYPENAMES={layer}&OUTPUTFORMAT=application/json;%20subtype=geojson&SRSNAME=EPSG:4326&BBOX={s:.6},{w:.6},{n:.6},{e:.6},urn:ogc:def:crs:EPSG::4326&COUNT=5000"
    );
    let b = net::cached(&path, || net::get_retry(&url, 90, 3))?;
    let j = json::parse(&String::from_utf8_lossy(&b))?;
    let feats = j.get("features").and_then(Json::as_arr).ok_or_else(|| format!("AV {layer}: no features in the answer"))?;
    Ok(feats
        .iter()
        .filter_map(|f| {
            let p = f.get("properties")?;
            let art = p.get("Art").and_then(Json::as_str).unwrap_or("").to_string();
            let egid = p.get("GWR_EGID").and_then(|v| v.as_str().map(str::to_string).or_else(|| v.as_f64().map(|x| format!("{x:.0}")))).unwrap_or_default();
            Some((art, egid, ring_of(f.get("geometry")?)?))
        })
        .collect())
}

fn gwr(bbox: (f64, f64, f64, f64), cache_dir: &Path) -> Result<Vec<GwrBuilding>, String> {
    let (s, w, n, e) = bbox;
    let mut out = Vec::new();
    let mut offset = 0;
    for _ in 0..25 {
        let path = cache_dir.join(format!("ch_gwr_{s:.5}_{w:.5}_{n:.5}_{e:.5}_{offset}.json"));
        let url = format!(
            "https://api3.geo.admin.ch/rest/services/ech/MapServer/identify?geometryType=esriGeometryEnvelope&geometry={w:.6},{s:.6},{e:.6},{n:.6}&sr=4326&layers=all:ch.bfs.gebaeude_wohnungs_register&tolerance=0&returnGeometry=true&geometryFormat=geojson&limit=200&offset={offset}"
        );
        let b = net::cached(&path, || net::get_retry(&url, 60, 3))?;
        let j = json::parse(&String::from_utf8_lossy(&b))?;
        let rows = j.get("results").and_then(Json::as_arr).map(|a| a.to_vec()).unwrap_or_default();
        for r in &rows {
            let (Some(p), Some(c)) = (r.get("properties"), r.get("geometry").and_then(|g| g.get("coordinates")).and_then(Json::as_arr)) else { continue };
            let (Some(lon), Some(lat)) = (c.first().and_then(Json::as_f64), c.get(1).and_then(Json::as_f64)) else { continue };
            let num = |k: &str| p.get(k).and_then(|v| v.as_f64().or_else(|| v.as_str().and_then(|s| s.parse().ok())));
            let egid = p.get("egid").and_then(|v| v.as_str().map(str::to_string).or_else(|| v.as_f64().map(|x| format!("{x:.0}")))).unwrap_or_default();
            if out.iter().any(|g: &GwrBuilding| g.egid == egid) {
                continue;
            }
            out.push(GwrBuilding { at: (lat, lon), egid, class: num("gklas").unwrap_or(0.0) as u32, dwellings: num("ganzwhg").map(|d| d as u32) });
        }
        if rows.len() < 200 {
            break;
        }
        offset += rows.len();
    }
    Ok(out)
}

pub fn fetch_registers(bbox: (f64, f64, f64, f64), cache_dir: &Path) -> Result<Registers, String> {
    let mut r = Registers::default();
    for (art, egid, ring) in av_layer("LCSF", bbox, cache_dir)? {
        match art.as_str() {
            "Gebaeude" => r.buildings.push(AvBuilding { ring, egid }),
            "Wasserbecken" => r.pools.push(ring),
            _ => {}
        }
    }
    match av_layer("SOSF", bbox, cache_dir) {
        Ok(v) => r.shelters = v.into_iter().filter(|(a, _, _)| a == "Unterstand").map(|(_, _, ring)| ring).collect(),
        Err(e) => eprintln!("area_describer: AV single objects: {e}"),
    }
    match gwr(bbox, cache_dir) {
        Ok(v) => r.gwr = v,
        Err(e) => eprintln!("area_describer: GWR: {e}"),
    }
    Ok(r)
}

pub fn osm_class(gklas: u32, dwellings: Option<u32>) -> Option<&'static str> {
    Some(match gklas {
        1110 => "house",
        1121 => "house",
        1122 | 1130 => "apartments",
        1211 | 1212 => "hotel",
        1220 => "office",
        1230 => "retail",
        1242 => "garage",
        1251 | 1252 => "industrial",
        1261 | 1262 => "civic",
        1263 => "school",
        1264 => "hospital",
        1265 => "sports_hall",
        1271 => "farm_auxiliary",
        1272 => "church",
        1274 if dwellings.unwrap_or(0) == 0 => "yes",
        _ => return None,
    })
}

pub fn footprints(r: &Registers) -> Vec<crate::overture::Footprint> {
    let fp = |ring: &Vec<LatLon>, class: &str, subtype: &str| crate::overture::Footprint {
        ring: ring.clone(),
        height_m: None,
        floors: None,
        class: class.to_string(),
        source: "AV cadastral survey".into(),
        subtype: subtype.into(),
        roof_shape: String::new(),
        roof_height_m: None,
        roof_material: String::new(),
        facade_material: String::new(),
        height_source: String::new(),
    };
    let mut out = Vec::new();
    for b in &r.buildings {
        let g = r.gwr.iter().find(|g| !b.egid.is_empty() && g.egid == b.egid);
        let class = match g {
            Some(g) => osm_class(g.class, g.dwellings).unwrap_or("yes"),
            None if ring_area_m2(&b.ring) < 30.0 => "shed",
            None => "garage",
        };
        out.push(fp(&b.ring, class, if g.is_none() { "outbuilding" } else { "" }));
    }
    for s in &r.shelters {
        out.push(fp(s, "carport", "outbuilding"));
    }
    out
}

fn ring_area_m2(r: &[LatLon]) -> f64 {
    let lat0 = r.iter().map(|p| p.0).sum::<f64>() / r.len().max(1) as f64;
    let (ky, kx) = (111_320.0, 111_320.0 * lat0.to_radians().cos());
    (0..r.len()).map(|i| {
        let (a, b) = (r[i], r[(i + 1) % r.len()]);
        a.1 * kx * b.0 * ky - b.1 * kx * a.0 * ky
    }).sum::<f64>().abs() / 2.0
}

fn inside((la, lo): LatLon, r: &[LatLon]) -> bool {
    let mut c = false;
    let mut j = r.len() - 1;
    for i in 0..r.len() {
        let ((yi, xi), (yj, xj)) = (r[i], r[j]);
        if (yi > la) != (yj > la) && lo < (xj - xi) * (la - yi) / (yj - yi) + xi {
            c = !c;
        }
        j = i;
    }
    c
}

pub fn retype_osm(osm: &mut crate::osm::Osm, r: &Registers) -> usize {
    let mut changed = 0;
    let homeish = ["yes", "residential", "house", "detached", "apartments", "semidetached_house", "terrace", "garage", "garages", "shed", "hut", "roof", "carport", "commercial", "retail", "office", "school"];
    for w in osm.ways.iter_mut().filter(|w| w.geom.len() >= 3) {
        let Some(tag) = w.tags.get("building").cloned() else { continue };
        if !homeish.contains(&tag.as_str()) {
            continue;
        }
        let c = {
            let k = w.geom.len() as f64;
            (w.geom.iter().map(|p| p.0).sum::<f64>() / k, w.geom.iter().map(|p| p.1).sum::<f64>() / k)
        };
        let by_av = r.buildings.iter().find(|b| !b.egid.is_empty() && inside(c, &b.ring)).and_then(|b| r.gwr.iter().find(|g| g.egid == b.egid));
        let Some(g) = by_av.or_else(|| r.gwr.iter().find(|g| inside(g.at, &w.geom))) else { continue };
        let Some(want) = osm_class(g.class, g.dwellings) else { continue };
        let fits = match want {
            "house" => matches!(tag.as_str(), "house" | "detached" | "semidetached_house" | "terrace"),
            "apartments" => tag == "apartments",
            "garage" => matches!(tag.as_str(), "garage" | "garages" | "carport" | "shed"),
            _ => !matches!(tag.as_str(), "yes" | "residential" | "house" | "detached" | "apartments"),
        };
        if !fits && want != "yes" {
            w.tags.insert("building".into(), want.into());
            changed += 1;
        } else if want == "yes" && matches!(tag.as_str(), "residential" | "house" | "detached" | "apartments") {
            w.tags.insert("building".into(), "yes".into());
            changed += 1;
        }
    }
    changed
}

fn iou(a: &[LatLon], b: &[LatLon]) -> f64 {
    overlap(a, b).0
}

fn share_inside(a: &[LatLon], b: &[LatLon]) -> f64 {
    overlap(a, b).1
}

fn overlap(a: &[LatLon], b: &[LatLon]) -> (f64, f64) {
    let bx = |r: &[LatLon]| r.iter().fold((f64::MAX, f64::MAX, f64::MIN, f64::MIN), |(s, w, n, e), p| (s.min(p.0), w.min(p.1), n.max(p.0), e.max(p.1)));
    let (ba, bb) = (bx(a), bx(b));
    if ba.0 > bb.2 || bb.0 > ba.2 || ba.1 > bb.3 || bb.1 > ba.3 {
        return (0.0, 0.0);
    }
    let lat0 = a[0].0;
    let (ky, kx) = (111_320.0, 111_320.0 * lat0.to_radians().cos());
    let m = |r: &[LatLon]| -> Vec<(f64, f64)> { r.iter().map(|p| ((p.1 - a[0].1) * kx, (p.0 - lat0) * ky)).collect() };
    let (pa, pb) = (m(a), m(b));
    let inside = |r: &[(f64, f64)], x: f64, y: f64| {
        let mut c = false;
        let mut j = r.len() - 1;
        for i in 0..r.len() {
            let ((xi, yi), (xj, yj)) = (r[i], r[j]);
            if (yi > y) != (yj > y) && x < (xj - xi) * (y - yi) / (yj - yi) + xi {
                c = !c;
            }
            j = i;
        }
        c
    };
    let all: Vec<&(f64, f64)> = pa.iter().chain(&pb).collect();
    let (x0, x1) = all.iter().fold((f64::MAX, f64::MIN), |(lo, hi), p| (lo.min(p.0), hi.max(p.0)));
    let (y0, y1) = all.iter().fold((f64::MAX, f64::MIN), |(lo, hi), p| (lo.min(p.1), hi.max(p.1)));
    let (mut both, mut either, mut in_a) = (0usize, 0usize, 0usize);
    let mut y = y0 + 0.125;
    while y < y1 {
        let mut x = x0 + 0.125;
        while x < x1 {
            let (ia, ib) = (inside(&pa, x, y), inside(&pb, x, y));
            both += (ia && ib) as usize;
            either += (ia || ib) as usize;
            in_a += ia as usize;
            x += 0.25;
        }
        y += 0.25;
    }
    if either == 0 {
        return (0.0, 0.0);
    }
    (both as f64 / either as f64, both as f64 / in_a.max(1) as f64)
}

fn replace_outlines(osm: &mut crate::osm::Osm, r: &Registers) -> usize {
    let centroid = |g: &[LatLon]| {
        let k = g.len() as f64;
        (g.iter().map(|p| p.0).sum::<f64>() / k, g.iter().map(|p| p.1).sum::<f64>() / k)
    };
    let mut n = 0;
    for b in &r.buildings {
        let on: Vec<usize> = osm
            .ways
            .iter()
            .enumerate()
            .filter(|(_, w)| w.geom.len() >= 4 && w.tags.get("building").is_some_and(|v| v != "no") && (inside(centroid(&w.geom), &b.ring) || inside(centroid(&b.ring), &w.geom)))
            .map(|(i, _)| i)
            .collect();
        let [i] = on[..] else { continue };
        let mut ring = osm.ways[i].geom.clone();
        if ring.len() > 1 && ring.first() == ring.last() {
            ring.pop();
        }
        if r.buildings.iter().filter(|o| inside(centroid(&o.ring), &ring)).count() > 1 {
            continue;
        }
        if iou(&ring, &b.ring) < 0.8 {
            let mut g = b.ring.clone();
            g.push(g[0]);
            osm.ways[i].geom = g;
            n += 1;
        }
    }
    n
}

pub fn apply_to_osm(osm: &mut crate::osm::Osm, r: &Registers) {
    retype_osm(osm, r);
    let centroid = |g: &[LatLon]| {
        let k = g.len() as f64;
        (g.iter().map(|p| p.0).sum::<f64>() / k, g.iter().map(|p| p.1).sum::<f64>() / k)
    };
    for b in &r.buildings {
        let mut parts: Vec<(usize, f64)> = osm
            .ways
            .iter()
            .enumerate()
            .filter(|(_, w)| w.geom.len() >= 3 && w.tags.get("building").is_some_and(|v| v != "no") && share_inside(&w.geom, &b.ring) >= 0.5)
            .map(|(i, w)| (i, ring_area_m2(&w.geom)))
            .collect();
        if parts.len() < 2 {
            continue;
        }
        parts.sort_by(|a, b| b.1.total_cmp(&a.1));
        let main = parts[0].1;
        let mut dropped = false;
        for &(i, a) in &parts[1..] {
            if a < 40.0 && a < main * 0.25 {
                osm.ways[i].tags.remove("building");
                dropped = true;
            }
        }
        if dropped {
            let mut g = b.ring.clone();
            g.push(g[0]);
            osm.ways[parts[0].0].geom = g;
        }
    }
    replace_outlines(osm, r);
    let pool_tagged = |t: &crate::osm::Tags| t.get("leisure").is_some_and(|v| v == "swimming_pool");
    let pools: Vec<Vec<LatLon>> = osm.ways.iter().filter(|w| pool_tagged(&w.tags)).map(|w| w.geom.clone()).collect();
    let mut id = osm.ways.iter().map(|w| w.id).min().unwrap_or(0).min(0) - 1_000_000;
    for p in &r.pools {
        let c = centroid(p);
        if pools.iter().any(|q| q.len() >= 3 && (inside(c, q) || inside(centroid(q), p))) {
            continue;
        }
        let mut tags = crate::osm::Tags::new();
        tags.insert("leisure".into(), "swimming_pool".into());
        tags.insert("source".into(), "AV cadastral survey".into());
        let mut geom = p.clone();
        geom.push(geom[0]);
        osm.ways.push(crate::osm::OsmWay { id, tags, geom });
        id -= 1;
    }
}

pub fn mark_lots(m: &mut crate::scene::Scene, r: &Registers, proj: &Projection, lots_from: usize) -> usize {
    let homes: Vec<crate::scene::Vec2> = r
        .gwr
        .iter()
        .filter(|g| (1110..1200).contains(&g.class) || g.dwellings.unwrap_or(0) > 0)
        .map(|g| {
            let (x, y) = proj.project(g.at);
            crate::scene::Vec2::new(x as f32, y as f32)
        })
        .collect();
    if homes.is_empty() {
        return 0;
    }
    let mut n = 0;
    for l in m.lots.iter_mut().take(lots_from) {
        if l.residential && !homes.iter().any(|c| crate::scene::point_in_polygon(*c, &l.outline)) {
            l.residential = false;
            n += 1;
        }
    }
    n
}
