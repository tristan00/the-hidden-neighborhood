use crate::{build::Projection, json::{self, Json}, net, scene::{Scene, Vec2, Way}};
use std::path::Path;

const SOURCE: &str = "https://services6.arcgis.com/yG5s3afENB5iO9fj/ArcGIS/rest/services/Curb_2022/FeatureServer/4/query";
const SIDEWALKS: &str = "https://services6.arcgis.com/yG5s3afENB5iO9fj/ArcGIS/rest/services/Sidewalk_2022/FeatureServer/22/query";

pub struct Curb {
    pub source_id: u64,
    pub points: Vec<Vec2>,
}

pub fn covers(lat: f64, lon: f64) -> bool {
    (40.47..=40.93).contains(&lat) && (-74.27..=-73.68).contains(&lon)
}

fn parse(text: &str, proj: &Projection, sidewalks: bool) -> Result<Vec<Curb>, String> {
    let j = json::parse(text)?;
    if j.get("exceededTransferLimit") == Some(&Json::Bool(true)) { return Err("NYC curb response exceeds feature budget".into()); }
    let features = j.get("features").and_then(Json::as_arr).ok_or("NYC curb response has no features")?;
    if features.is_empty() { return Err("no NYC 2022 curbs over square".into()); }
    if j.get("spatialReference").and_then(|r| r.get("wkid")).and_then(Json::as_f64) != Some(4326.0) { return Err("NYC curb response is not WGS84".into()); }
    let mut lines = Vec::new();
    for f in features {
        let id = f.get("attributes").and_then(|a| a.get("SOURCE_ID")).and_then(Json::as_f64).unwrap_or(0.0) as u64;
        let Some(paths) = f.get("geometry").and_then(|g| g.get(if sidewalks { "rings" } else { "paths" })).and_then(Json::as_arr) else { continue };
        for path in paths {
            let Some(points) = path.as_arr() else { continue };
            let points: Option<Vec<_>> = points.iter().map(|p| {
                let p = p.as_arr()?;
                let (lon, lat) = (p.first()?.as_f64()?, p.get(1)?.as_f64()?);
                if !covers(lat, lon) { return None; }
                let (x, y) = proj.project((lat, lon));
                Some(Vec2::new(x as f32, y as f32))
            }).collect();
            if let Some(points) = points.filter(|p| p.len() >= 2) { lines.push(Curb { source_id: id, points }); }
        }
    }
    if lines.is_empty() { return Err("no NYC 2022 curbs over square".into()); }
    Ok(lines)
}

pub fn fetch_cached(proj: &Projection, cache: &Path, sidewalks: bool) -> Result<Vec<Curb>, String> {
    let (s, w, n, e) = crate::lidar::buffered(proj.bbox(), 35.0);
    let (source, filter, name) = if sidewalks { (SIDEWALKS, "SUB_FEATURE_CODE%3D380000", "nyc_sidewalks_2022") } else { (SOURCE, "1%3D1", "nyc_curbs_2022") };
    let path = cache.join(name).join(format!("{s:.5}_{w:.5}_{n:.5}_{e:.5}.json"));
    let url = format!("{source}?f=json&where={filter}&geometry={w:.7},{s:.7},{e:.7},{n:.7}&geometryType=esriGeometryEnvelope&inSR=4326&outSR=4326&spatialRel=esriSpatialRelIntersects&outFields=SOURCE_ID&returnGeometry=true&resultRecordCount=2000");
    let bytes = net::cached(&path, || net::get_retry(&url, 45, 2))?;
    parse(&String::from_utf8_lossy(&bytes), proj, sidewalks)
}

fn cross(a: Vec2, b: Vec2) -> f32 { a.x * b.y - a.y * b.x }
fn sub(a: Vec2, b: Vec2) -> Vec2 { Vec2::new(a.x - b.x, a.y - b.y) }
fn median(values: &mut [f32]) -> f32 {
    values.sort_by(f32::total_cmp);
    (values[(values.len() - 1) / 2] + values[values.len() / 2]) * 0.5
}

struct Station {
    width: f32,
    offset: f32,
    sources: [u64; 2],
}

fn station(q: Vec2, u: Vec2, curbs: &[Curb], sidewalks: bool) -> Option<Station> {
    let normal = Vec2::new(-u.y, u.x);
    let mut left = (f32::INFINITY, 0);
    let mut right = (f32::NEG_INFINITY, 0);
    for curb in curbs {
        if sidewalks && !crate::detect::inside(q, &curb.points) { continue; }
        for segment in curb.points.windows(2) {
            let v = sub(segment[1], segment[0]);
            if (u.x * v.x + u.y * v.y).abs() < 0.75 * v.x.hypot(v.y) { continue; }
            let denominator = cross(normal, v);
            if denominator.abs() < 1e-6 { continue; }
            let delta = sub(segment[0], q);
            let (distance, along) = (cross(delta, v) / denominator, cross(delta, normal) / denominator);
            if !(0.0..=1.0).contains(&along) || !(if sidewalks { 0.05..=8.0 } else { 0.5..=35.0 }).contains(&distance.abs()) { continue; }
            if distance > 0.0 && distance < left.0 { left = (distance, curb.source_id); }
            if distance < 0.0 && distance > right.0 { right = (distance, curb.source_id); }
        }
    }
    let width = left.0 - right.0;
    let offset = (left.0 + right.0) * 0.5;
    let centered = offset.abs() <= if sidewalks { (width * 0.15).max(0.3) } else { (width * 0.2).max(2.0) };
    ((if sidewalks { 0.5..=8.0 } else { 2.0..=50.0 }).contains(&width) && centered).then_some(Station { width, offset, sources: [left.1, right.1] })
}

fn measure(way: &Way, others: &[Way], curbs: &[Curb], sidewalks: bool) -> Option<(f32, Vec<Station>)> {
    let mut stations = Vec::new();
    for segment in way.points.windows(2) {
        let v = sub(segment[1], segment[0]);
        let length = v.x.hypot(v.y);
        if length < 4.0 { continue; }
        let u = Vec2::new(v.x / length, v.y / length);
        let mut along = 2.0;
        while along <= length - 2.0 {
            let q = Vec2::new(segment[0].x + u.x * along, segment[0].y + u.y * along);
            along += 5.0;
            let junction = others.iter().flat_map(|w| w.points.windows(2)).any(|s| {
                let d = sub(s[1], s[0]);
                cross(u, d).abs() > 0.35 * d.x.hypot(d.y) && crate::scene::dist_seg(q, s[0], s[1]) < 10.0
            });
            if !junction {
                if let Some(station) = station(q, u, curbs, sidewalks) { stations.push(station); }
            }
        }
    }
    if stations.len() < 3 { return None; }
    let width = median(&mut stations.iter().map(|s| s.width).collect::<Vec<_>>());
    let count = stations.len();
    stations.retain(|s| (s.width - width).abs() <= (width * 0.08).max(0.6));
    if stations.len() < 3 || stations.len() * 5 < count * 3 { return None; }
    let width = median(&mut stations.iter().map(|s| s.width).collect::<Vec<_>>());
    Some((width, stations))
}

pub fn apply(scene: &mut Scene, curbs: &[Curb], sidewalks: bool) -> usize {
    let roads = scene.roads.clone();
    let ways = if sidewalks { &mut scene.paths } else { &mut scene.roads };
    let mut measurements = Vec::new();
    for (index, road) in ways.iter_mut().enumerate() {
        if road.bridge { continue; }
        if let Some((width, stations)) = measure(road, &roads, curbs, sidewalks) {
            let previous = road.width;
            road.width = (width * 100.0).round() / 100.0;
            road.width_measured = true;
            let offset = median(&mut stations.iter().map(|s| s.offset).collect::<Vec<_>>());
            let pairs = stations.iter().map(|s| format!("[{},{}]", s.sources[0], s.sources[1])).collect::<Vec<_>>().join(",");
            measurements.push(format!("{{\"road_index\":{index},\"previous_width_m\":{previous},\"width_m\":{},\"median_center_offset_m\":{offset},\"stations\":{},\"source_pairs\":[{pairs}]}}", road.width, stations.len()));
        }
    }
    if let Some(dir) = std::env::var_os("AREA_DESCRIBER_DUMP").filter(|s| !s.is_empty()) {
        let dir = Path::new(&dir);
        let _ = std::fs::create_dir_all(dir);
        let name = if sidewalks { "sidewalk-widths" } else { "curb-widths" };
        let _ = std::fs::write(dir.join(format!("{name}.json")), format!("{{\"source\":\"NYC OTI 2022 {name}\",\"index_kind\":\"{}\",\"measurements\":[{}]}}", if sidewalks { "path" } else { "road" }, measurements.join(",")));
    }
    measurements.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paired_curbs_preserve_full_paved_width_and_exclude_crossing_junctions() {
        let way = Way::new(vec![Vec2::new(0.0, 20.0), Vec2::new(100.0, 20.0)], 8.0);
        let curbs = vec![Curb { source_id: 1, points: vec![Vec2::new(0.0, 13.0), Vec2::new(100.0, 13.0)] }, Curb { source_id: 2, points: vec![Vec2::new(0.0, 27.0), Vec2::new(100.0, 27.0)] }];
        let crossing = Way::new(vec![Vec2::new(50.0, 0.0), Vec2::new(50.0, 40.0)], 10.0);
        let (width, stations) = measure(&way, &[crossing], &curbs, false).unwrap();
        assert!((width - 14.0).abs() < 0.001);
        assert!(stations.len() >= 10 && stations.len() < 20);
        assert!(stations.iter().all(|s| s.offset == 0.0 && s.sources == [2, 1]));
        assert!(measure(&way, &[], &curbs[..1], false).is_none());
    }

    #[test]
    fn skewed_or_partial_curb_evidence_does_not_invent_width() {
        let way = Way::new(vec![Vec2::new(0.0, 20.0), Vec2::new(100.0, 20.0)], 8.0);
        let curbs = vec![Curb { source_id: 1, points: vec![Vec2::new(0.0, 19.0), Vec2::new(100.0, 19.0)] }, Curb { source_id: 2, points: vec![Vec2::new(0.0, 40.0), Vec2::new(100.0, 40.0)] }];
        assert!(measure(&way, &[], &curbs, false).is_none());
        assert!(parse(r#"{"spatialReference":{"wkid":2263},"features":[]}"#, &Projection::with_size(40.7, -73.9, 200.0), false).is_err());
    }

    #[test]
    fn sidewalk_width_requires_contained_centered_repeated_sections() {
        let way = Way::new(vec![Vec2::new(2.0, 20.0), Vec2::new(98.0, 20.0)], 1.5);
        let outline = Curb { source_id: 7, points: vec![Vec2::new(0.0, 18.5), Vec2::new(100.0, 18.5), Vec2::new(100.0, 21.5), Vec2::new(0.0, 21.5), Vec2::new(0.0, 18.5)] };
        let (width, _) = measure(&way, &[], &[outline], true).unwrap();
        assert!((width - 3.0).abs() < 0.001);
        let outside = Curb { source_id: 8, points: vec![Vec2::new(0.0, 22.0), Vec2::new(100.0, 22.0), Vec2::new(100.0, 25.0), Vec2::new(0.0, 25.0), Vec2::new(0.0, 22.0)] };
        assert!(measure(&way, &[], &[outside], true).is_none());
    }
}
