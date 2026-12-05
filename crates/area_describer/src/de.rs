
use crate::build::Projection;
use crate::crs::{utm32, utm33, Affine};
use crate::lidar::{self, asprs_ground_only, Cloud, CloudBuilder};
use crate::net::HttpClient;
use crate::osm::LatLon;

pub struct State {
    pub covers: fn(f64, f64) -> bool,
    pub alkis_wfs: &'static str,
    pub lidar_tile: Option<fn(u32, u32) -> String>,
    pub utm_zone: u32,
    pub dop_info: Option<(&'static str, &'static str, &'static str)>,
    pub title: &'static str,
}

pub const STATES: &[State] = &[
    State {
        covers: |lat, lon| (50.32..=52.53).contains(&lat) && (5.86..=9.46).contains(&lon),
        alkis_wfs: "https://www.wfs.nrw.de/geobasis/wfs_nw_alkis_vereinfacht",
        lidar_tile: Some(|e, n| format!("https://www.opengeodata.nrw.de/produkte/geobasis/hm/3dm_l_las/3dm_l_las/3dm_32_{e}_{n}_1_nw.laz")),
        utm_zone: 32,
        dop_info: Some(("https://www.wms.nrw.de/geobasis/wms_nw_dop", "nw_dop_utm_info", "Bildflugdatum")),
        title: "ALKIS, Geobasis NRW (dl-de/zero-2-0)",
    },
    State {
        covers: crate::regional::in_saxony,
        alkis_wfs: "https://geodienste.sachsen.de/aaa/public_alkis/vereinf/wfs",
        lidar_tile: None,
        utm_zone: 33,
        dop_info: None,
        title: "ALKIS, Landesamt fuer Geobasisinformation Sachsen (dl-de/by-2-0)",
    },
];

pub fn state_at(lat: f64, lon: f64) -> Option<&'static State> {
    STATES.iter().find(|s| (s.covers)(lat, lon))
}

pub fn fetch_full(http: &HttpClient, state: &State, _bbox: (f64, f64, f64, f64), proj: &Projection) -> Result<Cloud, String> {
    let tile_url = state.lidar_tile.ok_or("no open point cloud in this state yet")?;
    let mut cb = CloudBuilder::new(proj, utm32)?;
    let (e0, n0, e1, n1) = cb.span();
    for ek in (e0 / 1000.0).floor() as u32..=(e1 / 1000.0).floor() as u32 {
        for nk in (n0 / 1000.0).floor() as u32..=(n1 / 1000.0).floor() as u32 {
            let bytes = http.get_retry(&tile_url(ek, nk), 1800, 3)?;
            cb.push_las(&bytes, asprs_ground_only)?;
        }
    }
    cb.finish_full("NRW_3D_Messdaten", 0, None, "the state's point cloud holds no points over the square")
}

pub fn fetch(http: &HttpClient, state: &State, bbox: (f64, f64, f64, f64), proj: &Projection) -> Result<Cloud, String> {
    let full = fetch_full(http, state, bbox, proj)?;
    Ok(lidar::thin_to(&full, lidar::budget_for(proj.size)))
}

pub fn photo_date(http: &HttpClient, state: &State, lat: f64, lon: f64) -> Result<String, String> {
    let (url, layer, field) = state.dop_info.ok_or("no orthophoto info layer")?;
    let q = format!(
        "{url}?SERVICE=WMS&VERSION=1.3.0&REQUEST=GetFeatureInfo&LAYERS={layer}&QUERY_LAYERS={layer}&STYLES=&CRS=EPSG:4326&BBOX={:.6},{:.6},{:.6},{:.6}&WIDTH=101&HEIGHT=101&I=50&J=50&INFO_FORMAT=text/plain",
        lat - 0.0007,
        lon - 0.0007,
        lat + 0.0007,
        lon + 0.0007
    );
    let b = http.get_retry(&q, 60, 3)?;
    let text = String::from_utf8_lossy(&b);
    let d = text.lines().find_map(|l| l.split_once(field).map(|(_, r)| r.trim_matches(|c: char| c == ' ' || c == '=' || c == '\'').to_string())).ok_or("no flight date in the tile info")?;
    let p: Vec<&str> = d.split('.').collect();
    match p.as_slice() {
        [dd, mm, yy] => Ok(format!("{yy}-{mm}-{dd}")),
        _ => Err(format!("unreadable flight date {d}")),
    }
}


#[derive(Clone, Debug, PartialEq)]
pub struct Feature {
    pub fields: Vec<(String, String)>,
    pub ring: Vec<LatLon>,
}

impl Feature {
    pub fn field(&self, k: &str) -> &str {
        self.fields.iter().find(|(n, _)| n == k).map_or("", |(_, v)| v.as_str())
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Registers {
    pub title: &'static str,
    pub parcels: Vec<Feature>,
    pub buildings: Vec<Feature>,
    pub land_use: Vec<Feature>,
}

fn unescape(s: &str) -> String {
    s.replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'")
}

pub fn parse_gml(text: &str) -> Vec<Feature> {
    let mut out = Vec::new();
    for member in text.split("<wfs:member>").skip(1) {
        let body = member.split("</wfs:member>").next().unwrap_or("");
        let mut fields = Vec::new();
        let mut best: Vec<LatLon> = Vec::new();
        let mut best_area = 0.0f64;
        for ext in body.split("<gml:exterior>").skip(1) {
            let Some(pl) = ext.split("<gml:posList").nth(1).and_then(|s| s.split_once('>')).map(|(_, r)| r.split("</gml:posList>").next().unwrap_or("")) else { continue };
            let v: Vec<f64> = pl.split_whitespace().filter_map(|t| t.parse().ok()).collect();
            let mut ring: Vec<LatLon> = v.as_chunks::<2>().0.iter().map(|c| (c[0], c[1])).collect();
            if ring.len() > 1 && ring.first() == ring.last() {
                ring.pop();
            }
            let area = (0..ring.len()).map(|i| ring[i].1 * ring[(i + 1) % ring.len()].0 - ring[(i + 1) % ring.len()].1 * ring[i].0).sum::<f64>().abs();
            if ring.len() >= 3 && area > best_area {
                best_area = area;
                best = ring;
            }
        }
        let attrs = body.split("<geometrie>").next().unwrap_or("").to_string() + body.rsplit("</geometrie>").next().unwrap_or("");
        let mut rest = attrs.as_str();
        while let Some(i) = rest.find('<') {
            rest = &rest[i + 1..];
            let Some(end) = rest.find('>') else { break };
            let tag = &rest[..end];
            if tag.starts_with('/') || tag.starts_with('?') || tag.ends_with('/') || tag.contains(':') {
                rest = &rest[end + 1..];
                continue;
            }
            let name = tag.split_whitespace().next().unwrap_or("").to_string();
            let after = &rest[end + 1..];
            let close = format!("</{name}>");
            if let Some(j) = after.find(&close) {
                let val = &after[..j];
                if !val.contains('<') {
                    fields.push((name, unescape(val.trim())));
                }
            }
            rest = &rest[end + 1..];
        }
        if best.len() >= 3 {
            out.push(Feature { fields, ring: best });
        }
    }
    out
}

fn layer(http: &HttpClient, state: &State, name: &str, proj: &Projection) -> Result<Vec<Feature>, String> {
    let grid: fn(f64, f64) -> (f64, f64) = if state.utm_zone == 32 { utm32 } else { utm33 };
    let affine = Affine::with(proj, grid);
    let (a, z) = (affine.to_grid(0.0, 0.0), affine.to_grid(proj.size, proj.size));
    let crs = format!("urn:ogc:def:crs:EPSG::258{}", state.utm_zone);
    let url = format!(
        "{}?SERVICE=WFS&VERSION=2.0.0&REQUEST=GetFeature&TYPENAMES=ave:{name}&SRSNAME={crs}&BBOX={:.1},{:.1},{:.1},{:.1},{crs}&COUNT=5000",
        state.alkis_wfs, a.0 - 5.0, a.1 - 5.0, z.0 + 5.0, z.1 + 5.0
    );
    let b = http.get_retry(&url, 120, 3)?;
    if !String::from_utf8_lossy(&b[..b.len().min(400)]).contains("FeatureCollection") {
        return Err(format!("ALKIS {name}: {}", String::from_utf8_lossy(&b[..b.len().min(200)])));
    }
    let mut features = parse_gml(&String::from_utf8_lossy(&b));
    for p in features.iter_mut().flat_map(|f| &mut f.ring) {
        let (x, y) = affine.to_map(p.0, p.1);
        *p = proj.unproject(x, y);
    }
    Ok(features)
}

pub fn fetch_registers(http: &HttpClient, state: &State, proj: &Projection) -> Result<Registers, String> {
    Ok(Registers { title: state.title, parcels: layer(http, state, "Flurstueck", proj)?, buildings: layer(http, state, "GebaeudeBauwerk", proj)?, land_use: layer(http, state, "Nutzung", proj)? })
}

pub fn osm_class(funktion: &str, area_m2: f64) -> Option<&'static str> {
    let f = funktion.to_lowercase();
    Some(if f.contains("garage") || f.contains("tiefgarage") {
        "garage"
    } else if f.contains("überdachung") || f.contains("carport") || f.contains("unterstand") {
        "carport"
    } else if f.contains("gartenhaus") || f.contains("gartenlaube") || f.contains("schuppen") || f.contains("gewächshaus") || f.contains("stall") {
        "shed"
    } else if f.contains("wohn") && (f.contains("gewerbe") || f.contains("geschäft") || f.contains("büro")) {
        "residential"
    } else if f.contains("wohn") {
        if area_m2 > 300.0 { "apartments" } else { "house" }
    } else if f.contains("schule") {
        "school"
    } else if f.contains("kirche") {
        "church"
    } else if f.contains("wirtschaft") || f.contains("gewerbe") || f.contains("betrieb") || f.contains("lager") || f.contains("fabrik") || f.contains("werkstatt") || f.contains("industrie") {
        "industrial"
    } else if f.contains("handel") || f.contains("verkauf") || f.contains("einkauf") {
        "retail"
    } else if f.contains("büro") || f.contains("verwaltung") {
        "office"
    } else if f.contains("bauwerk") || f.contains("einrichtung") || f.contains("umformer") || f.contains("versorgung") {
        "service"
    } else {
        return None;
    })
}

fn land_tags(nutzart: &str, bez: &str) -> Option<(&'static str, &'static str)> {
    let (n, b) = (nutzart.to_lowercase(), bez.to_lowercase());
    Some(if n.contains("wald") || n.contains("gehölz") {
        ("landuse", "forest")
    } else if n.contains("wohnbau") {
        ("landuse", "residential")
    } else if n.contains("industrie") || n.contains("gewerbe") {
        ("landuse", "industrial")
    } else if n.contains("bahnverkehr") {
        ("landuse", "railway")
    } else if n.contains("landwirtschaft") && !b.contains("grünland") {
        ("landuse", "farmland")
    } else if b.contains("kleingarten") {
        ("landuse", "allotments")
    } else {
        return None;
    })
}

use area::geom::{ll_area_m2, ll_centroid, ll_inside};

fn alkis_storeys(f: &Feature) -> Option<f64> {
    ["aog", "anzahl_oberirdischer_geschosse", "geschosse", "geschosszahl"]
        .iter()
        .find_map(|k| f.field(k).parse::<f64>().ok())
        .filter(|v| (1.0..=60.0).contains(v))
}

fn alkis_roof(f: &Feature) -> Option<&'static str> {
    let raw = ["dachform", "daf"].iter().map(|k| f.field(k)).find(|v| !v.is_empty())?;
    let low = raw.to_lowercase();
    Some(if low.contains("1000") || low.contains("flach") {
        "flat"
    } else if low.contains("2100") || low.contains("pult") {
        "skillion"
    } else if low.contains("3100") || low.contains("sattel") {
        "gabled"
    } else if low.contains("3200") || low.contains("walm") && !low.contains("krüppel") {
        "hipped"
    } else if low.contains("3300") || low.contains("krüppel") {
        "half-hipped"
    } else if low.contains("3400") || low.contains("mansard") {
        "mansard"
    } else if low.contains("3500") || low.contains("zelt") || low.contains("pyram") {
        "pyramidal"
    } else {
        return None;
    })
}

fn alkis_purpose(funktion: &str) -> Option<&'static str> {
    let f = funktion.to_lowercase();
    Some(if f.contains("wohn") && (f.contains("gewerbe") || f.contains("geschäft") || f.contains("büro") || f.contains("handel")) {
        "mixed_use"
    } else if f.contains("handel") || f.contains("verkauf") || f.contains("einkauf") {
        "retail"
    } else if f.contains("büro") || f.contains("verwaltung") {
        "office"
    } else if f.contains("industrie") || f.contains("fabrik") || f.contains("lager") || f.contains("werkstatt") || f.contains("gewerbe") {
        "industrial"
    } else if f.contains("schule") {
        "school"
    } else if f.contains("kirche") {
        "church"
    } else {
        return None;
    })
}

pub fn apply_to_osm(osm: &mut crate::osm::Osm, r: &Registers) {
    for w in osm.ways.iter_mut().filter(|w| w.geom.len() >= 3) {
        let Some(tag) = w.tags.get("building").cloned() else { continue };
        let c = ll_centroid(&w.geom);
        let Some(b) = r.buildings.iter().find(|b| ll_inside(c.0, c.1, &b.ring)) else { continue };
        if let Some(st) = alkis_storeys(b) {
            w.tags.entry("building:levels".into()).or_insert_with(|| format!("{st}"));
        }
        if let Some(rf) = alkis_roof(b) {
            w.tags.entry("roof:shape".into()).or_insert_with(|| rf.into());
        }
        if let Some(p) = alkis_purpose(b.field("funktion")) {
            w.tags.entry("building:use".into()).or_insert_with(|| p.into());
        }
        if !matches!(tag.as_str(), "yes" | "house" | "residential" | "detached" | "apartments" | "garage" | "shed" | "hut" | "roof" | "commercial" | "industrial") {
            continue;
        }
        let Some(want) = osm_class(b.field("funktion"), ll_area_m2(&b.ring)) else { continue };
        let fits = match want {
            "house" => matches!(tag.as_str(), "house" | "detached" | "semidetached_house" | "terrace" | "apartments" | "residential"),
            "apartments" => matches!(tag.as_str(), "apartments" | "residential"),
            "residential" => matches!(tag.as_str(), "residential" | "apartments" | "house"),
            w2 => tag == w2,
        };
        if !fits {
            w.tags.insert("building".into(), want.into());
        }
    }
    let mut id = osm.ways.iter().map(|w| w.id).min().unwrap_or(0).min(0) - 2_000_000;
    for f in &r.land_use {
        let Some((k, v)) = land_tags(f.field("nutzart"), f.field("bez")) else { continue };
        let c = ll_centroid(&f.ring);
        let same = |t: &crate::osm::Tags| match v {
            "forest" => t.get("landuse").is_some_and(|x| x == "forest") || t.get("natural").is_some_and(|x| x == "wood" || x == "scrub"),
            _ => t.get(k).is_some_and(|x| x == v),
        };
        let covered = osm.ways.iter().any(|w| w.geom.len() >= 4 && same(&w.tags) && ll_inside(c.0, c.1, &w.geom))
            || osm.relations.iter().any(|rel| same(&rel.tags) && crate::osm::assemble_rings(&rel.outers).iter().any(|o| o.len() >= 3 && ll_inside(c.0, c.1, o)));
        if covered {
            continue;
        }
        let mut tags = crate::osm::Tags::new();
        tags.insert(k.into(), v.into());
        tags.insert("source".into(), "ALKIS Nutzung".into());
        let mut geom = f.ring.clone();
        geom.push(geom[0]);
        osm.ways.push(crate::osm::OsmWay { id, tags, geom });
        id -= 1;
    }
}

pub fn footprints(r: &Registers) -> Vec<crate::overture::Footprint> {
    r.buildings
        .iter()
        .map(|b| crate::overture::Footprint {
            ring: b.ring.clone(),
            class: osm_class(b.field("funktion"), ll_area_m2(&b.ring)).unwrap_or("yes").to_string(),
            source: "ALKIS".into(),
            floors: alkis_storeys(b),
            roof_shape: alkis_roof(b).unwrap_or("").into(),
            purpose: alkis_purpose(b.field("funktion")).unwrap_or("").into(),
            ..Default::default()
        })
        .collect()
}

pub fn parcels(r: &Registers) -> Vec<crate::parcels::Parcel> {
    let homes: Vec<LatLon> = r.buildings.iter().filter(|b| matches!(osm_class(b.field("funktion"), ll_area_m2(&b.ring)), Some("house" | "apartments" | "residential"))).map(|b| ll_centroid(&b.ring)).collect();
    r.parcels
        .iter()
        .map(|p| crate::parcels::Parcel { ring: p.ring.clone(), storeys: None, year_built: None, style: None, units: None, residential: homes.iter().any(|h| ll_inside(h.0, h.1, &p.ring)), surveyed: true, source: r.title.into() })
        .collect()
}
