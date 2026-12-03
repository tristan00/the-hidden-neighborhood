use crate::{build::Projection, crs::{init_osgb36, osgb36}, layers::arcgis_attributes, lidar::{self, asprs_standard, Cloud, CloudBuilder}, net::HttpClient, zip};
use serde_json::Value;
use std::collections::BTreeMap;

const CATALOG: &str = "https://environment.data.gov.uk/KB6uNVj5ZcJr7jUP/ArcGIS/rest/services/National_LIDAR_Programme_Catalogues/FeatureServer/0/query";

pub fn covers(lat: f64, lon: f64) -> bool {
    (49.9..=55.9).contains(&lat) && (-6.0..=2.0).contains(&lon)
}

struct Tile {
    name: String,
    member: String,
    date: String,
    year: u32,
}

fn collect_tiles(rows: &[Value]) -> Result<Vec<Tile>, String> {
    let mut tiles: BTreeMap<String, Tile> = BTreeMap::new();
    for a in rows {
        let field = |key| a.get(key).and_then(Value::as_str);
        let (Some(name), Some(member)) = (field("tilename"), field("pnt_fn")) else { continue };
        if name.len() != 6 || !name.is_ascii() || !name[..2].bytes().all(|c| c.is_ascii_uppercase()) || !name[2..].bytes().all(|c| c.is_ascii_digit()) || !member.ends_with(".laz") || !member.bytes().all(|c| c.is_ascii_alphanumeric() || b"_.-".contains(&c)) { continue; }
        let dates: Vec<_> = member.split('_').filter(|s| s.len() == 8 && s.bytes().all(|c| c.is_ascii_digit())).collect();
        let Some(start) = dates.first() else { continue };
        let year = start[..4].parse().map_err(|_| "EA point-cloud survey year invalid")?;
        let date = if let Some(end) = member.strip_suffix(".laz").and_then(|s| s.rsplit('_').next()) { format!("{start}/{end}") } else { start.to_string() };
        if tiles.get(name).is_none_or(|old| old.date < date) { tiles.insert(name.into(), Tile { name: name.into(), member: member.into(), date, year }); }
    }
    Ok(tiles.into_values().collect())
}

pub fn fetch(http: &HttpClient, bbox: (f64, f64, f64, f64), proj: &Projection) -> Result<Cloud, String> {
    let rows = arcgis_attributes(http, CATALOG, lidar::buffered(bbox, lidar::BUFFER_M), "1=1", "tilename,pnt_fn,sd_flown,ed_flown", 500)?;
    let tiles = collect_tiles(&rows)?;
    if tiles.is_empty() { return Err("no EA National LIDAR point-cloud coverage".into()); }
    init_osgb36(http)?;
    let mut cb = CloudBuilder::new(proj, osgb36)?;
    let mut dates = Vec::new();
    let mut years = Vec::new();
    for tile in tiles {
        let url = format!("https://environment.data.gov.uk/tiles/collections/survey/national_lidar_programme_point_cloud/{}/1/{}", tile.year, tile.name);
        let files = match zip::fetch_stream(http, &url, std::slice::from_ref(&tile.member)) {
            Ok(files) => files,
            Err(e) => { eprintln!("area_describer: EA point-cloud {}: {e}", tile.name); continue }
        };
        let mut added = 0;
        for (_, bytes) in files {
            match cb.push_las(&bytes, asprs_standard) {
                Ok(n) => added += n,
                Err(e) => eprintln!("area_describer: EA point-cloud {} decoding: {e}", tile.name),
            }
        }
        if added > 0 { dates.push(tile.date); years.push(tile.year); }
    }
    dates.sort();
    dates.dedup();
    cb.finish("EA_National_LIDAR", years.into_iter().min().unwrap_or(0), Some(dates.join(";")), "EA National LIDAR: no valid points returned over square")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layers::parse_arcgis_attributes;

    #[test]
    fn catalogue_retains_latest_survey_per_spatial_tile() {
        let text = r#"{"features":[{"attributes":{"tilename":"SO4095","pnt_fn":"SO4095_P_1_20190101_20190102.laz"}},{"attributes":{"tilename":"SO4095","pnt_fn":"SO4095_P_2_20200120_20200205.laz"}},{"attributes":{"tilename":"SO3595","pnt_fn":"SO3595_P_2_20200120_20200205.laz"}}]}"#;
        let tiles = collect_tiles(&parse_arcgis_attributes(text).unwrap()).unwrap();
        assert_eq!(tiles.len(), 2);
        assert!(tiles.iter().all(|t| t.year == 2020));
        assert_eq!(tiles[1].date, "20200120/20200205");
        assert!(parse_arcgis_attributes(r#"{"features":[],"exceededTransferLimit":true}"#).is_err());
    }
}
