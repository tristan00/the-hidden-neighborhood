
use crate::build::Projection;
use crate::crs::lv95;
use crate::layers::{self, geojson_outer_ring, Endpoint};
use crate::lidar::{self, asprs_standard, Cloud, CloudBuilder};
use crate::net::HttpClient;
use crate::osm::LatLon;
use area::geom::{ll_area_m2, ll_bbox, ll_centroid, ll_inside, overlap_ratio, signed_area, Vec2};
use serde_json::Value;

pub fn covers(lat: f64, lon: f64) -> bool {
    crate::borders::in_switzerland(lat, lon)
}

const STAC: &str = "https://data.geo.admin.ch/api/stac/v0.9/collections";

fn stac_newest(http: &HttpClient, collection: &str, suffix: &str, (s, w, n, e): (f64, f64, f64, f64)) -> Result<Vec<(String, u32, String)>, String> {
    let mut url = format!("{STAC}/{collection}/items?bbox={w:.6},{s:.6},{e:.6},{n:.6}&limit=100");
    let mut best: Vec<(String, u32, String)> = Vec::new();
    for _ in 0..20 {
        let b = http.get_retry(&url, 60, 3)?;
        let j: Value = serde_json::from_slice(&b).map_err(|e| e.to_string())?;
        for f in j.get("features").and_then(Value::as_array).map_or(&[][..], Vec::as_slice) {
            let id = f.get("id").and_then(Value::as_str).unwrap_or("");
            let Some(key) = id.rsplit('_').next().filter(|k| k.contains('-')) else { continue };
            let year: u32 = f.get("properties").and_then(|p| p.get("datetime")).and_then(Value::as_str).and_then(|d| d.get(..4)).and_then(|y| y.parse().ok()).unwrap_or(0);
            let Some(href) = f
                .get("assets")
                .and_then(Value::as_object)
                .and_then(|kv| kv.values().filter_map(|v| v.get("href").and_then(Value::as_str)).find(|h| h.ends_with(suffix)))
            else { continue };
            match best.iter_mut().find(|b| b.0 == key) {
                Some(b) if b.1 >= year => {}
                Some(b) => *b = (key.to_string(), year, href.to_string()),
                None => best.push((key.to_string(), year, href.to_string())),
            }
        }
        let next = j.get("links").and_then(Value::as_array).and_then(|ls| ls.iter().find(|l| l.get("rel").and_then(Value::as_str) == Some("next"))).and_then(|l| l.get("href")?.as_str().map(String::from));
        match next {
            Some(nx) => url = nx,
            None => break,
        }
    }
    best.sort();
    Ok(best)
}

pub fn fetch_full(http: &HttpClient, bbox: (f64, f64, f64, f64), proj: &Projection) -> Result<Cloud, String> {
    let tiles = stac_newest(http, "ch.swisstopo.swisssurface3d", ".las.zip", lidar::buffered(bbox, lidar::BUFFER_M))?;
    if tiles.is_empty() {
        return Err("no swissSURFACE3D tile covers the square".into());
    }
    let mut cb = CloudBuilder::new(proj, lv95)?;
    let mut years: Vec<u32> = Vec::new();
    for (_, year, url) in &tiles {
        let zipped = http.get_retry(url, 1800, 3)?;
        let las = crate::zip::unzip_first(&zipped)?;
        drop(zipped);
        cb.push_las(&las, asprs_standard)?;
        years.push(*year);
    }
    cb.finish_full("swissSURFACE3D", years.into_iter().min().unwrap_or(0), None, "swissSURFACE3D tiles hold no points over the square")
}

pub fn fetch(http: &HttpClient, bbox: (f64, f64, f64, f64), proj: &Projection) -> Result<Cloud, String> {
    let full = fetch_full(http, bbox, proj)?;
    Ok(lidar::thin_to(&full, lidar::budget_for(proj.size)))
}

pub fn photo_year(http: &HttpClient, lat: f64, lon: f64) -> Result<String, String> {
    let (e, n) = lv95(lat, lon);
    let url = format!("https://api3.geo.admin.ch/rest/services/ech/MapServer/identify?geometryType=esriGeometryPoint&geometry={e:.1},{n:.1}&sr=2056&layers=all:ch.swisstopo.images-swissimage-dop10.metadata&tolerance=0&returnGeometry=false");
    let b = http.get_retry(&url, 60, 3)?;
    let j: Value = serde_json::from_slice(&b).map_err(|e| e.to_string())?;
    j.get("results")
        .and_then(Value::as_array)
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
    pub year_built: Option<u16>,
    pub storeys: Option<f32>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Registers {
    pub buildings: Vec<AvBuilding>,
    pub pools: Vec<Vec<LatLon>>,
    pub shelters: Vec<Vec<LatLon>>,
    pub gwr: Vec<GwrBuilding>,
}

fn av_layer(http: &HttpClient, layer: &'static str, bbox: (f64, f64, f64, f64)) -> Result<Vec<(String, String, Vec<LatLon>)>, String> {
    let ep = Endpoint::wfs("https://wfs.geodienste.ch/av_0/deu", layer, "application/json;%20subtype=geojson");
    let j = layers::fetch(http, &format!("av_{layer}"), &ep, bbox)?;
    let feats = j.get("features").and_then(Value::as_array).ok_or_else(|| format!("AV {layer}: no features in the answer"))?;
    Ok(feats
        .iter()
        .filter_map(|f| {
            let p = f.get("properties")?;
            let art = p.get("Art").and_then(Value::as_str).unwrap_or("").to_string();
            let egid = p.get("GWR_EGID").and_then(|v| v.as_str().map(str::to_string).or_else(|| v.as_f64().map(|x| format!("{x:.0}")))).unwrap_or_default();
            Some((art, egid, geojson_outer_ring(f.get("geometry")?)?))
        })
        .collect())
}

fn gwr(http: &HttpClient, bbox: (f64, f64, f64, f64)) -> Result<Vec<GwrBuilding>, String> {
    let (s, w, n, e) = bbox;
    let mut out = Vec::new();
    let mut offset = 0;
    for _ in 0..25 {
        let url = format!(
            "https://api3.geo.admin.ch/rest/services/ech/MapServer/identify?geometryType=esriGeometryEnvelope&geometry={w:.6},{s:.6},{e:.6},{n:.6}&sr=4326&layers=all:ch.bfs.gebaeude_wohnungs_register&tolerance=0&returnGeometry=true&geometryFormat=geojson&limit=200&offset={offset}"
        );
        let b = http.get_retry(&url, 60, 3)?;
        let j: Value = serde_json::from_slice(&b).map_err(|e| e.to_string())?;
        let rows = j.get("results").and_then(Value::as_array).cloned().unwrap_or_default();
        for r in &rows {
            let (Some(p), Some(c)) = (r.get("properties"), r.get("geometry").and_then(|g| g.get("coordinates")).and_then(Value::as_array)) else { continue };
            let (Some(lon), Some(lat)) = (c.first().and_then(Value::as_f64), c.get(1).and_then(Value::as_f64)) else { continue };
            let num = |k: &str| p.get(k).and_then(|v| v.as_f64().or_else(|| v.as_str().and_then(|s| s.parse().ok())));
            let egid = p.get("egid").and_then(|v| v.as_str().map(str::to_string).or_else(|| v.as_f64().map(|x| format!("{x:.0}")))).unwrap_or_default();
            if out.iter().any(|g: &GwrBuilding| g.egid == egid) {
                continue;
            }
            out.push(GwrBuilding {
                at: (lat, lon),
                egid,
                class: num("gklas").unwrap_or(0.0) as u32,
                dwellings: num("ganzwhg").filter(|d| *d >= 1.0).map(|d| d as u32),
                year_built: num("gbauj").filter(|y| (1000.0..=2100.0).contains(y)).map(|y| y as u16),
                storeys: num("gastw").filter(|s| (1.0..=60.0).contains(s)).map(|s| s as f32),
            });
        }
        if rows.len() < 200 {
            break;
        }
        offset += rows.len();
    }
    Ok(out)
}

pub fn fetch_registers(http: &HttpClient, bbox: (f64, f64, f64, f64)) -> Result<Registers, String> {
    let mut r = Registers::default();
    for (art, egid, ring) in av_layer(http, "LCSF", bbox)? {
        match art.as_str() {
            "Gebaeude" => r.buildings.push(AvBuilding { ring, egid }),
            "Wasserbecken" => r.pools.push(ring),
            _ => {}
        }
    }
    match av_layer(http, "SOSF", bbox) {
        Ok(v) => r.shelters = v.into_iter().filter(|(a, _, _)| a == "Unterstand").map(|(_, _, ring)| ring).collect(),
        Err(e) => eprintln!("area_describer: AV single objects: {e}"),
    }
    match gwr(http, bbox) {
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
    let mut out = Vec::new();
    for b in &r.buildings {
        let g = r.gwr.iter().find(|g| !b.egid.is_empty() && g.egid == b.egid);
        let class = match g {
            Some(g) => osm_class(g.class, g.dwellings).unwrap_or("yes"),
            None if ll_area_m2(&b.ring) < 30.0 => "shed",
            None => "garage",
        };
        out.push(crate::overture::Footprint {
            ring: b.ring.clone(),
            class: class.to_string(),
            source: "AV cadastral survey".into(),
            subtype: if g.is_none() { "outbuilding" } else { "" }.into(),
            floors: g.and_then(|g| g.storeys).map(|s| s as f64),
            year_built: g.and_then(|g| g.year_built),
            units: g.and_then(|g| g.dwellings).filter(|&d| d >= 1 && d <= 500).map(|d| d as u16),
            ..Default::default()
        });
    }
    for s in &r.shelters {
        out.push(crate::overture::Footprint {
            ring: s.clone(),
            class: "carport".into(),
            source: "AV cadastral survey".into(),
            subtype: "outbuilding".into(),
            ..Default::default()
        });
    }
    out
}

pub fn retype_osm(osm: &mut crate::osm::Osm, r: &Registers) -> usize {
    let mut changed = 0;
    let homeish = ["yes", "residential", "house", "detached", "apartments", "semidetached_house", "terrace", "garage", "garages", "shed", "hut", "roof", "carport", "commercial", "retail", "office", "school"];
    for w in osm.ways.iter_mut().filter(|w| w.geom.len() >= 3) {
        let Some(tag) = w.tags.get("building").cloned() else { continue };
        let c = ll_centroid(&w.geom);
        let by_av = r.buildings.iter().find(|b| !b.egid.is_empty() && ll_inside(c.0, c.1, &b.ring)).and_then(|b| r.gwr.iter().find(|g| g.egid == b.egid));
        let Some(g) = by_av.or_else(|| r.gwr.iter().find(|g| ll_inside(g.at.0, g.at.1, &w.geom))) else { continue };
        if let Some(y) = g.year_built {
            if !w.tags.contains_key("start_date") && !w.tags.contains_key("construction_date") {
                w.tags.insert("start_date".into(), y.to_string());
            }
        }
        if let Some(s) = g.storeys {
            w.tags.entry("building:levels".into()).or_insert_with(|| format!("{s}"));
        }
        if let Some(d) = g.dwellings.filter(|&d| d >= 1 && d <= 500) {
            w.tags.entry("building:flats".into()).or_insert_with(|| d.to_string());
        }
        if !homeish.contains(&tag.as_str()) {
            continue;
        }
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

fn overlap(a: &[LatLon], b: &[LatLon]) -> (f64, f64) {
    let (ba, bb) = (ll_bbox(a), ll_bbox(b));
    if ba.0 > bb.2 || bb.0 > ba.2 || ba.1 > bb.3 || bb.1 > ba.3 {
        return (0.0, 0.0);
    }
    let lat0 = a[0].0;
    let (ky, kx) = (111_320.0, 111_320.0 * lat0.to_radians().cos());
    let to_m = |r: &[LatLon]| -> Vec<Vec2> { r.iter().map(|p| Vec2::new(((p.1 - a[0].1) * kx) as f32, ((p.0 - lat0) * ky) as f32)).collect() };
    let (pa, pb) = (to_m(a), to_m(b));
    let share = overlap_ratio(&pa, &pb, 16) as f64;
    let aa = signed_area(&pa).abs() as f64;
    let ab = signed_area(&pb).abs() as f64;
    let inter = share * aa;
    (inter / (aa + ab - inter).max(1e-9), share)
}

fn replace_outlines(osm: &mut crate::osm::Osm, r: &Registers) -> usize {
    let mut n = 0;
    for b in &r.buildings {
        let on: Vec<usize> = osm
            .ways
            .iter()
            .enumerate()
            .filter(|(_, w)| {
                let (cw, cb) = (ll_centroid(&w.geom), ll_centroid(&b.ring));
                w.geom.len() >= 4 && w.tags.get("building").is_some_and(|v| v != "no") && (ll_inside(cw.0, cw.1, &b.ring) || ll_inside(cb.0, cb.1, &w.geom))
            })
            .map(|(i, _)| i)
            .collect();
        let [i] = on[..] else { continue };
        let mut ring = osm.ways[i].geom.clone();
        if ring.len() > 1 && ring.first() == ring.last() {
            ring.pop();
        }
        if r.buildings.iter().filter(|o| { let c = ll_centroid(&o.ring); ll_inside(c.0, c.1, &ring) }).count() > 1 {
            continue;
        }
        if overlap(&ring, &b.ring).0 < 0.8 {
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
    for b in &r.buildings {
        let mut parts: Vec<(usize, f64)> = osm
            .ways
            .iter()
            .enumerate()
            .filter(|(_, w)| w.geom.len() >= 3 && w.tags.get("building").is_some_and(|v| v != "no") && overlap(&w.geom, &b.ring).1 >= 0.5)
            .map(|(i, w)| (i, ll_area_m2(&w.geom)))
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
        let c = ll_centroid(p);
        if pools.iter().any(|q| { let cq = ll_centroid(q); q.len() >= 3 && (ll_inside(c.0, c.1, q) || ll_inside(cq.0, cq.1, p)) }) {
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
