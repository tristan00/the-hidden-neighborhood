//! Germany: the cadastre in the AdV's national "ALKIS vereinfacht" form (parcels, buildings with their function,
//! land use), which the states publish as keyless WFS in the same schema, and the state point clouds and orthophotos
//! where they are open. North Rhine-Westphalia (Geobasis NRW) is the first state read:
//!
//! * ALKIS vereinfacht WFS `wfs_nw_alkis_vereinfacht` (GML 3.2, served in WGS84): `Flurstueck` parcels,
//!   `GebaeudeBauwerk` buildings with `funktion`, `Nutzung` land use (`nutzart`: Wald, Wohnbaufläche, Industrie- und
//!   Gewerbefläche, ...).
//! * 3D-Messdaten: 1 km LAZ tiles in ETRS89 / UTM32 (about 20 returns per square metre; ground classed, the rest not),
//!   read like the IGN and Swiss clouds after an UTM reprojection.
//! * DOP10: 10 cm RGB and colour-infrared WMS, an [`imagery`](crate::imagery) provider; its flight date per tile comes
//!   from the `nw_dop_utm_info` layer, here.
//!
//! Only coordinates and boxes are sent.

use crate::build::Projection;
use crate::ign_lidar::Affine;
use crate::lidar::{self, Cloud, Point};
use crate::net;
use crate::osm::LatLon;
use std::path::Path;

/// One state's open sources.
pub struct State {
    pub name: &'static str,
    /// (south, west, north, east): its box; a request outside the state answers empty.
    pub covers: (f64, f64, f64, f64),
    pub alkis_wfs: &'static str,
    /// LAZ tile URL for the 1 km tile whose south-west corner is (e km, n km) in UTM zone `utm_zone`.
    pub lidar_tile: Option<fn(u32, u32) -> String>,
    pub utm_zone: u32,
    /// The orthophoto WMS and its tile-info layer (GetFeatureInfo with `Bildflugdatum`).
    pub dop_info: Option<(&'static str, &'static str)>,
}

pub const STATES: &[State] = &[State {
    name: "Nordrhein-Westfalen (Geobasis NRW)",
    covers: (50.32, 5.86, 52.53, 9.46),
    alkis_wfs: "https://www.wfs.nrw.de/geobasis/wfs_nw_alkis_vereinfacht",
    lidar_tile: Some(|e, n| format!("https://www.opengeodata.nrw.de/produkte/geobasis/hm/3dm_l_las/3dm_l_las/3dm_32_{e}_{n}_1_nw.laz")),
    utm_zone: 32,
    dop_info: Some(("https://www.wms.nrw.de/geobasis/wms_nw_dop", "nw_dop_utm_info")),
}];

pub fn state_at(lat: f64, lon: f64) -> Option<&'static State> {
    STATES.iter().find(|s| s.covers.0 <= lat && lat <= s.covers.2 && s.covers.1 <= lon && lon <= s.covers.3)
}

/// ETRS89 (as WGS84) to UTM (Krüger's series on GRS80; within a millimetre of PROJ across a zone).
pub fn utm(lat: f64, lon: f64, zone: u32) -> (f64, f64) {
    let (a, f) = (6378137.0f64, 1.0 / 298.257222101);
    let n = f / (2.0 - f);
    let big_a = a / (1.0 + n) * (1.0 + n * n / 4.0 + n.powi(4) / 64.0);
    let al = [n / 2.0 - 2.0 * n * n / 3.0 + 5.0 * n.powi(3) / 16.0, 13.0 * n * n / 48.0 - 3.0 * n.powi(3) / 5.0, 61.0 * n.powi(3) / 240.0];
    let lon0 = (zone as f64 * 6.0 - 183.0).to_radians();
    let (p, dl) = (lat.to_radians(), lon.to_radians() - lon0);
    let c = 2.0 * n.sqrt() / (1.0 + n);
    let t = (p.sin().atanh() - c * (c * p.sin()).atanh()).sinh();
    let xi = (t / dl.cos()).atan();
    let eta = (dl.sin() / (1.0 + t * t).sqrt()).atanh();
    let (mut e, mut nn) = (eta, xi);
    for (j, a) in al.iter().enumerate() {
        let k = 2.0 * (j + 1) as f64;
        e += a * (k * xi).cos() * (k * eta).sinh();
        nn += a * (k * xi).sin() * (k * eta).cosh();
    }
    (500_000.0 + 0.9996 * big_a * e, 0.9996 * big_a * nn)
}

fn utm32(lat: f64, lon: f64) -> (f64, f64) {
    utm(lat, lon, 32)
}

// ------------------------------------------------------------------------------------------------ point cloud

/// NRW classes to ASPRS: 2 and 26 (synthetic ground) ground, 9 water, 17 bridge, 7 and 18 noise dropped, the rest
/// (1: everything above ground) unclassified.
fn asprs(c: u8) -> Option<u8> {
    match c {
        7 | 18 => None,
        2 | 26 => Some(2),
        9 | 17 => Some(c),
        _ => Some(1),
    }
}

pub fn fetch_full(state: &State, bbox: (f64, f64, f64, f64), proj: &Projection, cache_dir: &Path) -> Result<Cloud, String> {
    let tile_url = state.lidar_tile.ok_or("no open point cloud in this state yet")?;
    if state.utm_zone != 32 {
        return Err("only UTM zone 32 is read".into());
    }
    let aff = Affine::with(proj, utm32);
    let b = lidar::BUFFER_M;
    let (x0, y0, x1, y1) = (-b, -b, proj.size + b, proj.size + b);
    let corners = [aff.to_l93(x0, y0), aff.to_l93(x1, y0), aff.to_l93(x0, y1), aff.to_l93(x1, y1)];
    let (e0, e1) = corners.iter().fold((f64::MAX, f64::MIN), |(a, z), c| (a.min(c.0), z.max(c.0)));
    let (n0, n1) = corners.iter().fold((f64::MAX, f64::MIN), |(a, z), c| (a.min(c.1), z.max(c.1)));
    let _ = bbox;
    let mut pts: Vec<Point> = Vec::new();
    let (mut t_lo, mut t_hi, mut adjusted) = (f64::MAX, f64::MIN, true);
    for ek in (e0 / 1000.0).floor() as u32..=(e1 / 1000.0).floor() as u32 {
        for nk in (n0 / 1000.0).floor() as u32..=(n1 / 1000.0).floor() as u32 {
            let url = tile_url(ek, nk);
            let name = url.rsplit('/').next().unwrap_or("tile.laz").to_string();
            let path = lidar::raw_dir(cache_dir).join("de").join(&name);
            let bytes = net::cached(&path, || net::get_retry(&url, 1800, 3))?;
            adjusted &= bytes.get(6).is_some_and(|g| g & 1 == 1);
            lidar::decode_las_each(&bytes, &mut |r| {
                if r.x < e0 || r.x > e1 || r.y < n0 || r.y > n1 {
                    return;
                }
                let Some(class) = asprs(r.class) else { return };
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
        }
    }
    if pts.is_empty() {
        return Err("the state's point cloud holds no points over the square".into());
    }
    let date = if adjusted && t_lo < t_hi {
        let (a, z) = (lidar::gps_date(t_lo), lidar::gps_date(t_hi));
        if a == z { a } else { format!("{a}/{z}") }
    } else {
        String::new()
    };
    let year = date.get(..4).and_then(|y| y.parse().ok()).unwrap_or(0);
    let raw_points = pts.len() as u64;
    let mut c = Cloud { points: pts, size: proj.size, work_unit: "NRW_3D_Messdaten".into(), year, date, raw_points, raster: false };
    lidar::canonical_pub(&mut c.points);
    Ok(c)
}

pub fn fetch_cached(state: &State, bbox: (f64, f64, f64, f64), proj: &Projection, cache_dir: &Path) -> Result<Cloud, String> {
    let dir = cache_dir.join("de_lidar");
    let (bin, _) = lidar::fixture_paths(&dir, bbox);
    if bin.exists() {
        return lidar::load_fixture(&bin);
    }
    let full = fetch_full(state, bbox, proj, cache_dir)?;
    let c = lidar::thin_to(&full, lidar::budget_for(proj.size));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    lidar::save_fixture(&c, &dir, bbox, None)?;
    Ok(c)
}

/// The orthophoto's flight date (`YYYY-MM-DD`) at (lat, lon), from the state's tile-info layer.
pub fn photo_date(state: &State, lat: f64, lon: f64, cache_dir: &Path) -> Result<String, String> {
    let (url, layer) = state.dop_info.ok_or("no orthophoto info layer")?;
    let path = cache_dir.join(format!("de_dop_date_{lat:.3}_{lon:.3}.txt"));
    let q = format!(
        "{url}?SERVICE=WMS&VERSION=1.3.0&REQUEST=GetFeatureInfo&LAYERS={layer}&QUERY_LAYERS={layer}&STYLES=&CRS=EPSG:4326&BBOX={:.6},{:.6},{:.6},{:.6}&WIDTH=101&HEIGHT=101&I=50&J=50&INFO_FORMAT=text/plain",
        lat - 0.0007,
        lon - 0.0007,
        lat + 0.0007,
        lon + 0.0007
    );
    let b = net::cached(&path, || net::get_retry(&q, 60, 3))?;
    let text = String::from_utf8_lossy(&b);
    let d = text.lines().find_map(|l| l.split_once("Bildflugdatum").map(|(_, r)| r.trim_matches(|c: char| c == ' ' || c == '=' || c == '\'').to_string())).ok_or("no flight date in the tile info")?;
    // dd.mm.yyyy -> yyyy-mm-dd
    let p: Vec<&str> = d.split('.').collect();
    match p.as_slice() {
        [dd, mm, yy] => Ok(format!("{yy}-{mm}-{dd}")),
        _ => Err(format!("unreadable flight date {d}")),
    }
}

// ------------------------------------------------------------------------------------------------ cadastre

/// A feature of the ALKIS vereinfacht WFS: its text fields and its outer ring (the largest polygon's).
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

/// What the cadastre holds for a square.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Registers {
    pub parcels: Vec<Feature>,
    pub buildings: Vec<Feature>,
    pub land_use: Vec<Feature>,
}

fn unescape(s: &str) -> String {
    s.replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'")
}

/// Parse a WFS 2.0 GML answer of simple features: per `<wfs:member>`, the text of its leaf elements and its polygon
/// rings (`gml:posList` in lat/lon order, as EPSG:4326 is served), keeping the largest exterior ring.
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
            let mut ring: Vec<LatLon> = v.chunks_exact(2).map(|c| (c[0], c[1])).collect();
            if ring.len() > 1 && ring.first() == ring.last() {
                ring.pop();
            }
            let area = (0..ring.len()).map(|i| ring[i].1 * ring[(i + 1) % ring.len()].0 - ring[(i + 1) % ring.len()].1 * ring[i].0).sum::<f64>().abs();
            if ring.len() >= 3 && area > best_area {
                best_area = area;
                best = ring;
            }
        }
        // Leaf elements outside the geometry: `<name>text</name>` with no child elements.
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

fn layer(state: &State, name: &str, (s, w, n, e): (f64, f64, f64, f64), cache_dir: &Path) -> Result<Vec<Feature>, String> {
    let path = cache_dir.join(format!("de_alkis_{name}_{s:.5}_{w:.5}_{n:.5}_{e:.5}.gml"));
    let url = format!(
        "{}?SERVICE=WFS&VERSION=2.0.0&REQUEST=GetFeature&TYPENAMES=ave:{name}&SRSNAME=urn:ogc:def:crs:EPSG::4326&BBOX={s:.6},{w:.6},{n:.6},{e:.6},urn:ogc:def:crs:EPSG::4326&COUNT=5000",
        state.alkis_wfs
    );
    let b = net::cached(&path, || {
        let b = net::get_retry(&url, 120, 3)?;
        if !String::from_utf8_lossy(&b[..b.len().min(400)]).contains("FeatureCollection") {
            return Err(format!("ALKIS {name}: {}", String::from_utf8_lossy(&b[..b.len().min(200)])));
        }
        Ok(b)
    })?;
    Ok(parse_gml(&String::from_utf8_lossy(&b)))
}

pub fn fetch_registers(state: &State, bbox: (f64, f64, f64, f64), cache_dir: &Path) -> Result<Registers, String> {
    Ok(Registers { parcels: layer(state, "Flurstueck", bbox, cache_dir)?, buildings: layer(state, "GebaeudeBauwerk", bbox, cache_dir)?, land_use: layer(state, "Nutzung", bbox, cache_dir)? })
}

/// The OSM `building` value a building's ALKIS function stands for.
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

/// The OSM tags a land use stands for (the ones the build reads: woods, land a home is or is not on).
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

fn centroid(g: &[LatLon]) -> LatLon {
    let k = g.len() as f64;
    (g.iter().map(|p| p.0).sum::<f64>() / k, g.iter().map(|p| p.1).sum::<f64>() / k)
}

/// What [`apply_to_osm`] changed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DeReport {
    pub retyped: usize,
    pub land_use_added: usize,
}

/// The cadastre on the OSM import, before the map is built: retype OSM buildings whose tag is generic or says
/// otherwise (a home tagged `yes` on industrial land, a utility hut, a garage); add the cadastre's land use as OSM
/// land use where OSM has none of its kind there (woods, and the land a home is or is not on).
pub fn apply_to_osm(osm: &mut crate::osm::Osm, r: &Registers) -> DeReport {
    let mut rep = DeReport::default();
    for w in osm.ways.iter_mut().filter(|w| w.geom.len() >= 3) {
        let Some(tag) = w.tags.get("building").cloned() else { continue };
        if !matches!(tag.as_str(), "yes" | "house" | "residential" | "detached" | "apartments" | "garage" | "shed" | "hut" | "roof" | "commercial" | "industrial") {
            continue;
        }
        let c = centroid(&w.geom);
        let Some(b) = r.buildings.iter().find(|b| inside(c, &b.ring)) else { continue };
        let Some(want) = osm_class(b.field("funktion"), ring_area_m2(&b.ring)) else { continue };
        let fits = match want {
            "house" => matches!(tag.as_str(), "house" | "detached" | "semidetached_house" | "terrace"),
            "apartments" => matches!(tag.as_str(), "apartments" | "residential"),
            "residential" => matches!(tag.as_str(), "residential" | "apartments" | "house"),
            w2 => tag == w2,
        };
        if !fits {
            w.tags.insert("building".into(), want.into());
            rep.retyped += 1;
        }
    }
    let mut id = osm.ways.iter().map(|w| w.id).min().unwrap_or(0).min(0) - 2_000_000;
    for f in &r.land_use {
        let Some((k, v)) = land_tags(f.field("nutzart"), f.field("bez")) else { continue };
        let c = centroid(&f.ring);
        let same = |t: &crate::osm::Tags| match v {
            "forest" => t.get("landuse").is_some_and(|x| x == "forest") || t.get("natural").is_some_and(|x| x == "wood" || x == "scrub"),
            _ => t.get(k).is_some_and(|x| x == v),
        };
        let covered = osm.ways.iter().any(|w| w.geom.len() >= 4 && same(&w.tags) && inside(c, &w.geom))
            || osm.relations.iter().any(|rel| same(&rel.tags) && rel.outers.iter().any(|o| o.len() >= 4 && inside(c, o)));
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
        rep.land_use_added += 1;
    }
    rep
}

/// The cadastre's buildings as footprints for the ones OSM lacks (typed by their function).
pub fn footprints(r: &Registers) -> Vec<crate::overture::Footprint> {
    r.buildings
        .iter()
        .map(|b| crate::overture::Footprint {
            ring: b.ring.clone(),
            class: osm_class(b.field("funktion"), ring_area_m2(&b.ring)).unwrap_or("yes").to_string(),
            source: "ALKIS".into(),
            ..Default::default()
        })
        .collect()
}

/// Parcels for the lots: a parcel is a home's where a residential building of the cadastre stands on it.
pub fn parcels(r: &Registers) -> Vec<crate::parcels::Parcel> {
    let homes: Vec<LatLon> = r.buildings.iter().filter(|b| matches!(osm_class(b.field("funktion"), ring_area_m2(&b.ring)), Some("house" | "apartments" | "residential"))).map(|b| centroid(&b.ring)).collect();
    r.parcels
        .iter()
        .map(|p| crate::parcels::Parcel { ring: p.ring.clone(), storeys: None, year_built: None, residential: homes.iter().any(|h| inside(*h, &p.ring)), source: "ALKIS vereinfacht (Geobasis NRW)" })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utm32_matches_proj_within_a_centimetre() {
        for (lat, lon, e, n) in [(51.200668, 6.861177, 350575.371, 5674314.339), (50.0, 9.0, 500000.0, 5538630.703), (52.3, 7.5, 397716.901, 5795465.382)] {
            let (x, y) = utm(lat, lon, 32);
            assert!((x - e).abs() < 0.01 && (y - n).abs() < 0.01, "({lat},{lon}) -> ({x:.3},{y:.3}), PROJ ({e},{n})");
        }
    }

    #[test]
    fn gml_members_give_fields_and_rings() {
        let g = r#"<wfs:FeatureCollection><wfs:member><GebaeudeBauwerk gml:id="a"><oid>X</oid><geometrie><gml:MultiSurface><gml:surfaceMember><gml:Polygon><gml:exterior><gml:LinearRing><gml:posList>51.0 6.0 51.0 6.001 51.001 6.001 51.0 6.0</gml:posList></gml:LinearRing></gml:exterior></gml:Polygon></gml:surfaceMember></gml:MultiSurface></geometrie><funktion>Gebäude für Wirtschaft oder Gewerbe</funktion></GebaeudeBauwerk></wfs:member></wfs:FeatureCollection>"#;
        let f = parse_gml(g);
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].field("funktion"), "Gebäude für Wirtschaft oder Gewerbe");
        assert_eq!(f[0].ring.len(), 3);
        assert_eq!(osm_class(f[0].field("funktion"), 30.0), Some("industrial"));
        assert_eq!(osm_class("Wohnhaus", 120.0), Some("house"));
        assert_eq!(osm_class("Garage", 18.0), Some("garage"));
    }
}
