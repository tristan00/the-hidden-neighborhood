use crate::{build::Projection, ign_lidar::Affine, json::{self, Json}, lidar::{self, Cloud, Point}, net};
use std::{collections::BTreeMap, path::Path};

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

fn parse_tiles(text: &str) -> Result<Vec<Tile>, String> {
    let j = json::parse(text)?;
    if j.get("exceededTransferLimit") == Some(&Json::Bool(true)) { return Err("EA point-cloud catalogue response truncated".into()); }
    let features = j.get("features").and_then(Json::as_arr).ok_or("EA point-cloud catalogue: no features")?;
    let mut tiles: BTreeMap<String, Tile> = BTreeMap::new();
    for feature in features {
        let Some(a) = feature.get("attributes") else { continue };
        let field = |key| a.get(key).and_then(Json::as_str);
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

fn tiles_over(bbox: (f64, f64, f64, f64), cache: &Path) -> Result<Vec<Tile>, String> {
    let (s, w, n, e) = lidar::buffered(bbox, lidar::BUFFER_M);
    let path = cache.join("ea_lidar").join(format!("catalog_{s:.5}_{w:.5}_{n:.5}_{e:.5}.json"));
    let geometry = net::enc(&format!("{w:.7},{s:.7},{e:.7},{n:.7}"));
    let url = format!("{CATALOG}?f=json&where=1%3D1&geometry={geometry}&geometryType=esriGeometryEnvelope&inSR=4326&spatialRel=esriSpatialRelIntersects&outFields=tilename,pnt_fn,sd_flown,ed_flown&returnGeometry=false&resultRecordCount=500");
    let bytes = net::cached(&path, || net::get_retry(&url, 45, 2))?;
    parse_tiles(&String::from_utf8_lossy(&bytes))
}

pub fn fetch_cached(bbox: (f64, f64, f64, f64), proj: &Projection, cache: &Path) -> Result<Cloud, String> {
    let dir = cache.join("ea_lidar");
    let (bin, _) = lidar::fixture_paths(&dir, bbox);
    if bin.exists() { return lidar::load_fixture(&bin); }
    let tiles = tiles_over(bbox, cache)?;
    if tiles.is_empty() { return Err("no EA National LIDAR point-cloud coverage".into()); }
    crate::os_openmap::initialize(cache)?;
    let affine = Affine::with(proj, crate::os_openmap::national_grid);
    let b = lidar::BUFFER_M;
    let corners = [(-b, -b), (proj.size + b, -b), (-b, proj.size + b), (proj.size + b, proj.size + b)].map(|p| affine.to_l93(p.0, p.1));
    if corners.iter().any(|p| !p.0.is_finite() || !p.1.is_finite()) { return Err("EA point-cloud coordinate transform failed".into()); }
    let (e0, e1) = corners.iter().fold((f64::MAX, f64::MIN), |(a, z), c| (a.min(c.0), z.max(c.0)));
    let (n0, n1) = corners.iter().fold((f64::MAX, f64::MIN), |(a, z), c| (a.min(c.1), z.max(c.1)));
    let mut points = Vec::new();
    let mut dates = Vec::new();
    let mut years = Vec::new();
    let mut complete = true;
    for tile in tiles {
        let url = format!("https://environment.data.gov.uk/tiles/collections/survey/national_lidar_programme_point_cloud/{}/1/{}", tile.year, tile.name);
        let result = crate::zip_stream::fetch(&url, std::slice::from_ref(&tile.member), &dir.join("members"));
        let files = match result { Ok(files) => files, Err(e) => { complete = false; eprintln!("area_describer: EA point-cloud {}: {e}", tile.name); continue } };
        let mut added = Vec::new();
        for (_, bytes) in files {
            let result = lidar::decode_las_each(&bytes, &mut |r| {
                if r.x < e0 || r.x > e1 || r.y < n0 || r.y > n1 { return; }
                let Some(class) = crate::ign_lidar::asprs(r.class) else { return };
                let (x, y) = affine.to_map(r.x, r.y);
                if x >= -b && y >= -b && x <= proj.size + b && y <= proj.size + b && r.z.is_finite() {
                    added.push(Point { x: x as f32, y: y as f32, z: r.z as f32, class, ret: r.ret.max(1), nret: r.nret.max(r.ret).max(1) });
                }
            });
            if let Err(e) = result { complete = false; eprintln!("area_describer: EA point-cloud {} decoding: {e}", tile.name); }
        }
        if !added.is_empty() { points.extend(added); dates.push(tile.date); years.push(tile.year); }
    }
    if points.is_empty() { return Err("EA National LIDAR: no valid points returned over square".into()); }
    dates.sort(); dates.dedup();
    let mut cloud = Cloud { raw_points: points.len() as u64, points, size: proj.size, work_unit: "EA_National_LIDAR".into(), year: years.into_iter().min().unwrap_or(0), date: dates.join(";"), raster: false };
    lidar::canonical_pub(&mut cloud.points);
    cloud = lidar::thin_to(&cloud, lidar::budget_for(proj.size));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    if complete { lidar::save_fixture(&cloud, &dir, bbox, None)?; }
    Ok(cloud)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalogue_retains_latest_survey_per_spatial_tile() {
        let text = r#"{"features":[{"attributes":{"tilename":"SO4095","pnt_fn":"SO4095_P_1_20190101_20190102.laz"}},{"attributes":{"tilename":"SO4095","pnt_fn":"SO4095_P_2_20200120_20200205.laz"}},{"attributes":{"tilename":"SO3595","pnt_fn":"SO3595_P_2_20200120_20200205.laz"}}]}"#;
        let tiles = parse_tiles(text).unwrap();
        assert_eq!(tiles.len(), 2);
        assert!(tiles.iter().all(|t| t.year == 2020));
        assert_eq!(tiles[1].date, "20200120/20200205");
        assert!(parse_tiles(r#"{"features":[],"exceededTransferLimit":true}"#).is_err());
    }
}
