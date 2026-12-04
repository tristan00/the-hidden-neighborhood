
use crate::build::Projection;
use crate::net::HttpClient;
use crate::osm::LatLon;
use crate::scene::{BuildingKind, Scene, Vec2, WallKind};
use area::geom::{centroid, point_in_polygon, signed_area};
use serde_json::Value;

#[derive(Clone, Debug, PartialEq)]
pub struct FrBuilding {
    pub ring: Vec<LatLon>,
    pub usage: String,
    pub storeys: Option<u8>,
    pub wall: Option<WallKind>,
    pub roof: Option<area::RoofMaterial>,
    pub year: Option<u16>,
    pub light: bool,
    pub dwellings: f64,
}

pub fn covers(lat: f64, lon: f64) -> bool {
    (41.3..51.1).contains(&lat) && (-5.2..9.6).contains(&lon) && !crate::swiss::covers(lat, lon)
}

fn first_digit(code: &str) -> Option<u32> {
    code.chars().filter_map(|c| c.to_digit(10)).find(|d| *d != 0)
}

pub fn fetch(http: &HttpClient, bbox: (f64, f64, f64, f64)) -> Result<Vec<FrBuilding>, String> {
    let ep = crate::layers::Endpoint::wfs("https://data.geopf.fr/wfs/ows", "BDTOPO_V3:batiment", "application/json");
    let j = crate::layers::fetch(http, "bdtopo", &ep, bbox)?;
    let feats = j.get("features").and_then(Value::as_array).ok_or("BD TOPO: no features in the answer")?;
    let mut out = Vec::new();
    for f in feats {
        let Some(ring) = f.get("geometry").and_then(crate::layers::geojson_outer_ring) else { continue };
        let p = f.get("properties");
        let s = |k: &str| p.and_then(|p| p.get(k)).and_then(Value::as_str).unwrap_or("").to_string();
        let wall = first_digit(&s("materiaux_des_murs")).and_then(|d| match d {
            1 | 2 => Some(WallKind::Stone),
            3 | 5 => Some(WallKind::Plaster),
            4 => Some(WallKind::Brick),
            6 => Some(WallKind::Wood),
            _ => None,
        });
        let roof = first_digit(&s("materiaux_de_la_toiture")).and_then(|d| match d {
            1 => Some(area::RoofMaterial::ClayTile),
            2 => Some(area::RoofMaterial::Slate),
            3 => Some(area::RoofMaterial::Metal),
            4 => Some(area::RoofMaterial::Other),
            _ => None,
        });
        let year = s("date_d_apparition").get(..4).and_then(|y| y.parse().ok()).filter(|y| (1000..=2100).contains(y));
        let light = p.and_then(|p| p.get("construction_legere")) == Some(&Value::Bool(true));
        let storeys = p.and_then(|p| p.get("nombre_d_etages")).and_then(Value::as_f64).filter(|v| *v >= 1.0).map(|v| v.min(60.0) as u8);
        out.push(FrBuilding { ring, dwellings: p.and_then(|p| p.get("nombre_de_logements")).and_then(Value::as_f64).unwrap_or(0.0), usage: s("usage_1"), storeys, wall, roof, year, light });
    }
    Ok(out)
}

pub fn apply(m: &mut Scene, fr: &[FrBuilding], proj: &Projection, lots_from: usize) {
    let rings: Vec<Vec<Vec2>> = fr
        .iter()
        .map(|b| {
            b.ring
                .iter()
                .map(|&ll| {
                    let (x, y) = proj.project(ll);
                    Vec2::new(x as f32, y as f32)
                })
                .collect()
        })
        .collect();
    for b in m.buildings.iter_mut() {
        let c = centroid(&b.footprint);
        let Some(k) = rings.iter().position(|r| point_in_polygon(c, r)) else { continue };
        let f = &fr[k];
        if let Some(w) = f.wall {
            b.wall = crate::authority::Claim::known(crate::authority::SourceKind::Register, w);
        }
        if let Some(r) = f.roof {
            b.roof.material = crate::authority::Claim::known(crate::authority::SourceKind::Register, r);
        }
        if !b.year_built.is_known() {
            b.year_built = crate::authority::Claim::from_opt(crate::authority::SourceKind::Register, f.year);
        }
        let m2 = signed_area(&b.footprint).abs();
        if f.light && matches!(b.kind, BuildingKind::House | BuildingKind::Other) && m2 < 40.0 {
            b.retype(BuildingKind::Shed);
        } else if b.untyped && f.usage == "Annexe" {
            b.retype(if m2 < 18.0 { BuildingKind::Shed } else { BuildingKind::Garage });
        } else if b.untyped && f.usage == "Résidentiel" && f.dwellings > 0.0 && (m2 <= 300.0 || f.dwellings >= 4.0) && m2 >= 30.0 && m2 * 2.0 >= signed_area(&rings[k]).abs() {
            b.retype(if f.dwellings >= 4.0 { BuildingKind::Apartments } else { BuildingKind::House });
        }
        if let Some(st) = f.storeys {
            b.storeys = st;
            b.observed_storeys = crate::authority::Claim::known(crate::authority::SourceKind::Register, st as f32);
        }
        if matches!(b.kind, BuildingKind::House | BuildingKind::Terrace) && matches!(f.usage.as_str(), "Industriel" | "Commercial et services" | "Agricole" | "Religieux" | "Sportif") {
            b.retype(BuildingKind::Other);
        }
    }
    let homes: Vec<Vec2> = fr.iter().zip(&rings).filter(|(b, _)| b.usage == "Résidentiel").map(|(_, r)| centroid(r)).collect();
    if homes.is_empty() {
        return;
    }
    for l in m.lots.iter_mut().take(lots_from) {
        if l.residential && !homes.iter().any(|c| point_in_polygon(*c, &l.outline)) {
            l.residential = false;
        }
    }
}
