use crate::build::Projection;
use crate::found::Found;
use crate::json::{self, Json};
use crate::layers::Bbox;
use crate::net;
use area::{Crossing, CrossingMarkings, Fixture, FixtureKind};
use std::path::Path;

const VALUES: &str = "object--fire-hydrant,object--street-light,object--manhole,object--catch-basin,object--mailbox,object--bench,object--trash-can,object--bike-rack,object--support--utility-pole,object--junction-box,object--traffic-light--general-single,object--traffic-light--general-upright,object--traffic-light--general-horizontal,marking--discrete--crosswalk-zebra,regulatory--stop--g1,regulatory--yield--g1,regulatory--maximum-speed-limit-*";

pub fn token() -> Option<String> {
    std::env::var("MAPILLARY_TOKEN").ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

fn speed_kph(v: &str) -> Option<u16> {
    let rest = v.strip_prefix("regulatory--maximum-speed-limit-")?;
    let n: f32 = rest.split('-').next()?.parse().ok()?;
    (5.0..=140.0).contains(&n).then_some(n.round() as u16)
}

fn map_kind(v: &str) -> Option<(FixtureKind, Option<u16>, Option<Crossing>)> {
    use FixtureKind::*;
    let (k, s, c) = match v {
        "object--fire-hydrant" => (Hydrant, None, None),
        "object--street-light" => (StreetLight, None, None),
        "object--manhole" => (Manhole, None, None),
        "object--catch-basin" => (Drain, None, None),
        "object--mailbox" => (PostBox, None, None),
        "object--bench" => (Bench, None, None),
        "object--trash-can" => (WasteBin, None, None),
        "object--bike-rack" => (CycleStand, None, None),
        "object--support--utility-pole" => (UtilityPole, None, None),
        "object--junction-box" => (Cabinet, None, None),
        _ if v.starts_with("object--traffic-light--") => (TrafficSignals, None, None),
        _ if v.starts_with("marking--discrete--crosswalk") => (Crossing, None, Some(area::Crossing { markings: Some(CrossingMarkings::Zebra), ..Default::default() })),
        _ if v.starts_with("regulatory--stop--") => (StopSign, None, None),
        _ if v.starts_with("regulatory--yield--") => (GiveWay, None, None),
        _ if v.starts_with("regulatory--maximum-speed-limit-") => (SpeedLimit, speed_kph(v), None),
        _ => return None,
    };
    Some((k, s, c))
}

pub fn parse(text: &str, proj: &Projection) -> Result<Found, String> {
    let j = json::parse(text)?;
    let rows = j.get("data").and_then(Json::as_arr).ok_or("mapillary: missing data array")?;
    let mut out = Found { title: "Mapillary street-level map features".into(), source: crate::authority::SourceKind::Mapillary, ..Default::default() };
    for r in rows {
        let Some(v) = r.get("object_value").and_then(Json::as_str) else { continue };
        let Some((kind, speed, crossing)) = map_kind(v) else { continue };
        let Some(coords) = r.get("geometry").and_then(|g| g.get("coordinates")).and_then(Json::as_arr) else { continue };
        let (Some(lon), Some(lat)) = (coords.first().and_then(Json::as_f64), coords.get(1).and_then(Json::as_f64)) else { continue };
        let (x, y) = proj.project((lat, lon));
        if x < 0.0 || y < 0.0 || x > proj.size || y > proj.size {
            continue;
        }
        out.fixtures.push(Fixture { speed_limit_kph: speed, crossing, ..Fixture::at(kind, crate::build::v2((x, y))) });
    }
    Ok(out)
}

pub fn fetch(bbox: Bbox, proj: &Projection, cache_dir: &Path, tok: &str) -> Result<Found, String> {
    let (s, w, n, e) = bbox;
    let path = cache_dir.join(format!("mapillary_{s:.5}_{w:.5}_{n:.5}_{e:.5}.json"));
    let url = format!(
        "https://graph.mapillary.com/map_features?access_token={}&bbox={w:.6},{s:.6},{e:.6},{n:.6}&fields=id,object_value,geometry&object_values={}",
        net::enc(tok),
        net::enc(VALUES),
    );
    let body = net::cached(&path, || net::get_retry(&url, 60, 2).map_err(|_| "mapillary request failed".into()))?;
    parse(&String::from_utf8_lossy(&body), proj)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_mapillary_street_features() {
        let proj = Projection::with_size(42.0, -71.0, 400.0);
        let raw = r#"{"data":[
            {"id":"1","object_value":"object--fire-hydrant","geometry":{"type":"Point","coordinates":[-71.0,42.0]}},
            {"id":"2","object_value":"object--mailbox","geometry":{"type":"Point","coordinates":[-70.9999,42.0001]}},
            {"id":"3","object_value":"object--catch-basin","geometry":{"type":"Point","coordinates":[-71.0001,42.0]}},
            {"id":"4","object_value":"regulatory--maximum-speed-limit-40--g1","geometry":{"type":"Point","coordinates":[-71.0,42.0002]}},
            {"id":"5","object_value":"object--support--utility-pole","geometry":{"type":"Point","coordinates":[-70.9998,41.9999]}},
            {"id":"6","object_value":"marking--discrete--crosswalk-zebra","geometry":{"type":"Point","coordinates":[-71.0,41.9998]}},
            {"id":"7","object_value":"object--unknown-thing","geometry":{"type":"Point","coordinates":[-71.0,42.0]}}
        ]}"#;
        let f = parse(raw, &proj).unwrap();
        assert_eq!(f.fixtures.len(), 6);
        assert_eq!(f.fixtures[0].kind, FixtureKind::Hydrant);
        assert_eq!(f.fixtures[1].kind, FixtureKind::PostBox);
        assert_eq!(f.fixtures[2].kind, FixtureKind::Drain);
        assert_eq!((f.fixtures[3].kind, f.fixtures[3].speed_limit_kph), (FixtureKind::SpeedLimit, Some(40)));
        assert_eq!(f.fixtures[4].kind, FixtureKind::UtilityPole);
        assert_eq!(f.fixtures[5].kind, FixtureKind::Crossing);
    }
}
