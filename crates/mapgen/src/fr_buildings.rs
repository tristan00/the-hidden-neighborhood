//! France's building register (IGN BD TOPO, keyless WFS): per building its use, storeys, wall material and roof
//! material. Applied to the map's footprints by position: walls and roofs as recorded instead of a regional guess,
//! storeys where nothing measured them, and which parcels hold a home (a lot with no residential building is a
//! building site, a yard or a hall, not a garden).

use crate::build::Projection;
use crate::json::{self, Json};
use crate::net;
use crate::osm::LatLon;
use sim::map::{BuildingKind, MapData, Vec2, WallKind};
use std::path::Path;

#[derive(Clone, Debug, PartialEq)]
pub struct FrBuilding {
    pub ring: Vec<LatLon>,
    /// `usage_1`: "Résidentiel", "Industriel", "Commercial et services", "Agricole", "Religieux", "Sportif",
    /// "Annexe", "Indifférencié".
    pub usage: String,
    pub storeys: Option<u8>,
    pub wall: Option<WallKind>,
    /// Some(true) tile, Some(false) slate, metal or a flat roof.
    pub tile_roof: Option<bool>,
    /// Zinc or sheet metal.
    pub metal_roof: bool,
}

pub fn covers(lat: f64, lon: f64) -> bool {
    (41.3..51.1).contains(&lat) && (-5.2..9.6).contains(&lon) && !crate::swiss::covers(lat, lon)
}

/// BD TOPO's material code: two digits, the first the main material (0 unknown).
fn first_digit(code: &str) -> Option<u32> {
    code.chars().filter_map(|c| c.to_digit(10)).find(|d| *d != 0)
}

pub fn fetch_cached((s, w, n, e): (f64, f64, f64, f64), cache_dir: &Path) -> Result<Vec<FrBuilding>, String> {
    let path = cache_dir.join(format!("bdtopo_{s:.5}_{w:.5}_{n:.5}_{e:.5}.json"));
    let url = format!(
        "https://data.geopf.fr/wfs/ows?SERVICE=WFS&VERSION=2.0.0&REQUEST=GetFeature&TYPENAMES=BDTOPO_V3:batiment&BBOX={s:.6},{w:.6},{n:.6},{e:.6},urn:ogc:def:crs:EPSG::4326&outputFormat=application/json&COUNT=5000"
    );
    let bytes = net::cached(&path, || net::get_retry(&url, 90, 2))?;
    let text = String::from_utf8_lossy(&bytes);
    let j = json::parse(&text)?;
    let feats = j.get("features").and_then(Json::as_arr).ok_or("BD TOPO: no features in the answer")?;
    let mut out = Vec::new();
    for f in feats {
        let Some(g) = f.get("geometry") else { continue };
        let coords = g.get("coordinates").and_then(Json::as_arr);
        // MultiPolygon: the first polygon's outer ring; Polygon: its outer ring.
        let ring = match g.get("type").and_then(Json::as_str) {
            Some("MultiPolygon") => coords.and_then(|c| c.first()).and_then(Json::as_arr).and_then(|p| p.first()).and_then(Json::as_arr),
            Some("Polygon") => coords.and_then(|c| c.first()).and_then(Json::as_arr),
            _ => None,
        };
        let Some(ring) = ring else { continue };
        let ring: Vec<LatLon> = ring
            .iter()
            .filter_map(|p| {
                let a = p.as_arr()?;
                Some((a.get(1)?.as_f64()?, a.first()?.as_f64()?))
            })
            .collect();
        if ring.len() < 3 {
            continue;
        }
        let p = f.get("properties");
        let s = |k: &str| p.and_then(|p| p.get(k)).and_then(Json::as_str).unwrap_or("").to_string();
        let wall = first_digit(&s("materiaux_des_murs")).and_then(|d| match d {
            1 | 2 => Some(WallKind::Stone),
            3 | 5 => Some(WallKind::Plaster), // concrete and block houses are rendered
            4 => Some(WallKind::Brick),
            6 => Some(WallKind::Wood),
            _ => None,
        });
        let tile_roof = first_digit(&s("materiaux_de_la_toiture")).and_then(|d| match d {
            1 => Some(true),
            2..=4 => Some(false),
            _ => None,
        });
        let metal_roof = first_digit(&s("materiaux_de_la_toiture")) == Some(3);
        let storeys = p.and_then(|p| p.get("nombre_d_etages")).and_then(Json::as_f64).filter(|v| *v >= 1.0).map(|v| v.min(60.0) as u8);
        out.push(FrBuilding { ring, usage: s("usage_1"), storeys, wall, tile_roof, metal_roof });
    }
    Ok(out)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrReport {
    pub matched: usize,
    pub walls: usize,
    pub roofs: usize,
    pub lots_not_homes: usize,
}

fn inside(p: Vec2, poly: &[Vec2]) -> bool {
    sim::map::point_in_polygon(p, poly)
}

fn centroid(p: &[Vec2]) -> Vec2 {
    let k = p.len().max(1) as f32;
    Vec2::new(p.iter().map(|q| q.x).sum::<f32>() / k, p.iter().map(|q| q.y).sum::<f32>() / k)
}

/// Apply the register to the map's buildings (each takes the register building its centroid falls in) and, where
/// `lots_from` lots are parcels, mark a parcel with no residential register building as not a home's lot.
pub fn apply(m: &mut MapData, fr: &[FrBuilding], proj: &Projection, lots_from: usize) -> FrReport {
    let mut rep = FrReport::default();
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
        let Some(k) = rings.iter().position(|r| inside(c, r)) else { continue };
        rep.matched += 1;
        let f = &fr[k];
        if let Some(w) = f.wall {
            b.wall = w;
            rep.walls += 1;
        }
        if let Some(t) = f.tile_roof {
            b.roof.clay_tile = t;
            b.roof.metal = f.metal_roof;
            rep.roofs += 1;
        }
        if let Some(st) = f.storeys {
            b.storeys = st;
        }
        // A hall or shop the import took for a house.
        if matches!(b.kind, BuildingKind::House | BuildingKind::Terrace) && matches!(f.usage.as_str(), "Industriel" | "Commercial et services" | "Agricole" | "Religieux" | "Sportif") {
            b.kind = BuildingKind::Other;
        }
    }
    let homes: Vec<Vec2> = fr.iter().zip(&rings).filter(|(b, _)| b.usage == "Résidentiel").map(|(_, r)| centroid(r)).collect();
    if homes.is_empty() {
        return rep;
    }
    for l in m.lots.iter_mut().take(lots_from) {
        if l.residential && !homes.iter().any(|c| inside(*c, &l.outline)) {
            l.residential = false;
            rep.lots_not_homes += 1;
        }
    }
    rep
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn material_codes_read_their_main_material() {
        assert_eq!(first_digit("10"), Some(1));
        assert_eq!(first_digit("04"), Some(4));
        assert_eq!(first_digit("00"), None);
        assert_eq!(first_digit(""), None);
    }
}
