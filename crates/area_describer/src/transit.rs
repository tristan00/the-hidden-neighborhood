use crate::build::{v2, Projection};
use crate::found::Found;
use crate::net::HttpClient;
use area::{Fixture, FixtureKind, TransitLine, TransitMode, Vec2};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};

pub struct Output {
    pub lines: Vec<TransitLine>,
    pub layer: Found,
}

pub fn fetch(http: &HttpClient, lat: f64, lon: f64, proj: &Projection) -> Result<Output, String> {
    if let Ok(o) = mobilitydb_gtfs(http, lat, lon, proj) {
        return Ok(o);
    }
    if crate::swiss::covers(lat, lon) {
        if let Ok(o) = swiss_transit(http, lat, lon, proj) {
            return Ok(o);
        }
    }
    if crate::export::in_us(lat, lon) {
        if let Ok(o) = us_ntad_stops(http, proj) {
            return Ok(o);
        }
    }
    Err("no open transit feed covers this square".into())
}

fn split_csv(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_q = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if in_q {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    cur.push('"');
                } else {
                    in_q = false;
                }
            } else {
                cur.push(c);
            }
        } else if c == '"' {
            in_q = true;
        } else if c == ',' {
            out.push(std::mem::take(&mut cur));
        } else if c != '\r' {
            cur.push(c);
        }
    }
    out.push(cur);
    out
}

fn parse_gtfs_time(s: &str) -> Option<u32> {
    let mut parts = s.trim().split(':');
    let h: u32 = parts.next()?.parse().ok()?;
    let m: u32 = parts.next()?.parse().ok()?;
    let sec: u32 = parts.next()?.parse().ok()?;
    Some(h * 3600 + m * 60 + sec)
}

fn gtfs_mode(v: &str) -> TransitMode {
    match v.trim() {
        "0" | "900" => TransitMode::Tram,
        "1" | "400" => TransitMode::Subway,
        "2" | "100" => TransitMode::Rail,
        _ => TransitMode::Bus,
    }
}

fn mobilitydb_gtfs(http: &HttpClient, lat: f64, lon: f64, proj: &Projection) -> Result<Output, String> {
    let csv_bytes = http.get_retry("https://files.mobilitydatabase.org/feeds_v2.csv", 45, 2)?;
    let text = String::from_utf8_lossy(&csv_bytes);
    let mut lines = text.lines();
    let header = split_csv(lines.next().ok_or("MobilityDB: empty catalog")?);
    let col = |name: &str| header.iter().position(|h| h == name);
    let (i_type, i_auth, i_stat, i_url1, i_url2, i_prov, i_min_lat, i_max_lat, i_min_lon, i_max_lon) = (
        col("data_type").ok_or("MobilityDB: missing data_type")?,
        col("urls.authentication_type").ok_or("MobilityDB: missing auth")?,
        col("status"),
        col("urls.direct_download").ok_or("MobilityDB: missing direct_download")?,
        col("urls.latest"),
        col("provider"),
        col("location.bounding_box.minimum_latitude").ok_or("MobilityDB: missing bbox")?,
        col("location.bounding_box.maximum_latitude").ok_or("MobilityDB: missing bbox")?,
        col("location.bounding_box.minimum_longitude").ok_or("MobilityDB: missing bbox")?,
        col("location.bounding_box.maximum_longitude").ok_or("MobilityDB: missing bbox")?,
    );
    let mut cands: Vec<(f64, String, String)> = Vec::new();
    for line in lines {
        let row = split_csv(line);
        let get = |i: usize| row.get(i).map(String::as_str).unwrap_or("");
        if get(i_type) != "gtfs" || !matches!(get(i_auth), "" | "0") {
            continue;
        }
        if i_stat.is_some_and(|i| get(i) == "deprecated" || get(i) == "inactive") {
            continue;
        }
        let (Ok(s), Ok(n), Ok(w), Ok(e)) = (get(i_min_lat).parse::<f64>(), get(i_max_lat).parse::<f64>(), get(i_min_lon).parse::<f64>(), get(i_max_lon).parse::<f64>()) else {
            continue;
        };
        if !(s <= lat && lat <= n && w <= lon && lon <= e) || (n - s) > 8.0 || (e - w) > 8.0 {
            continue;
        }
        let area = (n - s) * (e - w);
        let prov = i_prov.map_or("GTFS", |i| get(i)).to_string();
        let url = [i_url2.map(get).unwrap_or(""), get(i_url1)].into_iter().find(|u| u.starts_with("http")).unwrap_or("");
        if !url.is_empty() && !cands.iter().any(|c| c.2 == url) {
            cands.push((area, prov, url.to_string()));
        }
    }
    cands.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (_, provider, url) in cands.into_iter().take(3) {
        let Ok(archive) = http.get_limited(&url, 25, 32 * 1024 * 1024) else { continue };
        let pick = |want: &str| {
            crate::zip::unzip_matching(&archive, |n| {
                n.rsplit(['/', '\\']).next().unwrap_or(n).eq_ignore_ascii_case(want)
            })
        };
        let Ok(stops) = pick("stops.txt") else { continue };
        let mut files = vec![("stops.txt".into(), stops)];
        for name in ["routes.txt", "trips.txt", "stop_times.txt"] {
            if let Ok(b) = pick(name) {
                files.push((name.into(), b));
            }
        }
        if let Ok(out) = parse_gtfs_files(&files, &provider, proj) {
            return Ok(out);
        }
    }
    Err("MobilityDB GTFS: no stops in square".into())
}

fn csv_col(header: &[String], key: &str) -> Option<usize> {
    header.iter().position(|h| h.trim().trim_start_matches('\u{feff}') == key)
}

fn parse_gtfs_files(files: &[(String, Vec<u8>)], provider: &str, proj: &Projection) -> Result<Output, String> {
    let find_file = |name: &str| files.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, b)| String::from_utf8_lossy(b));
    let stops_txt = find_file("stops.txt").ok_or("GTFS: missing stops.txt")?;
    let size = proj.size as f32;
    let pad = 60.0f32;
    let mut local_stops: HashMap<String, (Vec2, String)> = HashMap::new();
    let mut stop_lines = stops_txt.lines();
    let sh = split_csv(stop_lines.next().unwrap_or(""));
    let (Some(i_sid), Some(i_sla), Some(i_slo)) = (csv_col(&sh, "stop_id"), csv_col(&sh, "stop_lat"), csv_col(&sh, "stop_lon")) else {
        return Err("GTFS: malformed stops.txt".into());
    };
    let i_sname = csv_col(&sh, "stop_name");
    for line in stop_lines {
        let r = split_csv(line);
        let (Some(id), Some(la), Some(lo)) = (
            r.get(i_sid).map(|s| s.trim()).filter(|s| !s.is_empty()),
            r.get(i_sla).and_then(|s| s.trim().parse::<f64>().ok()),
            r.get(i_slo).and_then(|s| s.trim().parse::<f64>().ok()),
        ) else { continue };
        let p = v2(proj.project((la, lo)));
        if p.x >= -pad && p.y >= -pad && p.x <= size + pad && p.y <= size + pad {
            let name = i_sname.and_then(|i| r.get(i)).map(|s| s.trim().to_string()).unwrap_or_default();
            local_stops.insert(id.to_string(), (p, name));
        }
    }
    if local_stops.is_empty() {
        return Err("GTFS: no stops inside square".into());
    }
    let mut routes: HashMap<String, (String, TransitMode)> = HashMap::new();
    if let Some(rt) = find_file("routes.txt") {
        let mut ls = rt.lines();
        let h = split_csv(ls.next().unwrap_or(""));
        if let Some(i_rid) = csv_col(&h, "route_id") {
            let (i_short, i_long, i_type) = (csv_col(&h, "route_short_name"), csv_col(&h, "route_long_name"), csv_col(&h, "route_type"));
            for line in ls {
                let r = split_csv(line);
                let Some(rid) = r.get(i_rid).map(|s| s.trim()).filter(|s| !s.is_empty()) else { continue };
                let sname = i_short.and_then(|i| r.get(i)).map(|s| s.trim()).filter(|s| !s.is_empty());
                let lname = i_long.and_then(|i| r.get(i)).map(|s| s.trim()).filter(|s| !s.is_empty());
                let name = sname.or(lname).unwrap_or(rid).to_string();
                let mode = i_type.and_then(|i| r.get(i)).map_or(TransitMode::Bus, |v| gtfs_mode(v));
                routes.insert(rid.to_string(), (name, mode));
            }
        }
    }
    let mut trip_route: HashMap<String, String> = HashMap::new();
    if let Some(tt) = find_file("trips.txt") {
        let mut ls = tt.lines();
        let h = split_csv(ls.next().unwrap_or(""));
        if let (Some(i_tid), Some(i_rid)) = (csv_col(&h, "trip_id"), csv_col(&h, "route_id")) {
            for line in ls {
                let r = split_csv(line);
                if let (Some(tid), Some(rid)) = (
                    r.get(i_tid).map(|s| s.trim()).filter(|s| !s.is_empty()),
                    r.get(i_rid).map(|s| s.trim()).filter(|s| !s.is_empty()),
                ) {
                    trip_route.insert(tid.to_string(), rid.to_string());
                }
            }
        }
    }
    let mut route_stops: BTreeMap<String, Vec<Vec2>> = BTreeMap::new();
    let mut route_times: HashMap<(String, String), Vec<u32>> = HashMap::new();
    if let Some(st) = find_file("stop_times.txt") {
        let mut ls = st.lines();
        let h = split_csv(ls.next().unwrap_or(""));
        if let (Some(i_tid), Some(i_sid), Some(i_dep)) = (csv_col(&h, "trip_id"), csv_col(&h, "stop_id"), csv_col(&h, "departure_time").or_else(|| csv_col(&h, "arrival_time"))) {
            for line in ls {
                let r = split_csv(line);
                let Some(sid) = r.get(i_sid).map(|s| s.trim()) else { continue };
                let Some(&(pos, _)) = local_stops.get(sid) else { continue };
                let Some(rid) = r.get(i_tid).and_then(|tid| trip_route.get(tid.trim())) else { continue };
                let pts = route_stops.entry(rid.clone()).or_default();
                if pts.iter().all(|q| (q.x - pos.x).hypot(q.y - pos.y) > 2.0) {
                    pts.push(pos);
                }
                if let Some(sec) = r.get(i_dep).and_then(|s| parse_gtfs_time(s)).filter(|&t| (7 * 3600..=19 * 3600).contains(&t)) {
                    route_times.entry((rid.clone(), sid.to_string())).or_default().push(sec);
                }
            }
        }
    }
    let mut out_lines = Vec::new();
    for (rid, stops) in route_stops {
        let (name, mode) = routes.get(&rid).cloned().unwrap_or_else(|| (rid.clone(), TransitMode::Bus));
        let mut gaps: Vec<u32> = Vec::new();
        for ((r, _), ts) in route_times.iter_mut() {
            if r != &rid {
                continue;
            }
            ts.sort_unstable();
            ts.dedup();
            gaps.extend(ts.windows(2).map(|w| w[1] - w[0]).filter(|&d| (180..=7200).contains(&d)));
        }
        let headway_min = (gaps.len() >= 2).then(|| {
            gaps.sort_unstable();
            ((gaps[gaps.len() / 2] as f32 / 60.0).clamp(3.0, 120.0) * 10.0).round() / 10.0
        });
        out_lines.push(TransitLine { name, mode, headway_min, stops });
    }
    if out_lines.is_empty() {
        out_lines.push(TransitLine {
            name: provider.to_string(),
            mode: TransitMode::Bus,
            headway_min: None,
            stops: local_stops.values().map(|v| v.0).collect(),
        });
    }
    let mut layer = Found { title: format!("GTFS transit ({provider}) via Mobility Database"), source: crate::authority::SourceKind::Register, ..Default::default() };
    for (pos, name) in local_stops.values() {
        if pos.x >= 0.0 && pos.y >= 0.0 && pos.x <= size && pos.y <= size {
            let mut f = Fixture::at(FixtureKind::BusStop, *pos);
            if !name.is_empty() { f.text = Some(name.clone()); }
            layer.fixtures.push(f);
        }
    }
    Ok(Output { lines: out_lines, layer })
}

fn us_ntad_stops(http: &HttpClient, proj: &Projection) -> Result<Output, String> {
    let ep = crate::layers::Endpoint::arcgis(
        "https://services.arcgis.com/xOi1kZaI0eWDREZv/ArcGIS/rest/services/NTAD_National_Transit_Map_Stops/FeatureServer/0",
        "1=1",
        "stop_name,feed_id",
    );
    let v = crate::layers::fetch(http, "NTAD", &ep, proj.bbox())?;
    let mut layer = Found { title: "US BTS National Transit Map Stops (public domain)".into(), source: crate::authority::SourceKind::Register, ..Default::default() };
    let mut by_feed: BTreeMap<String, Vec<Vec2>> = BTreeMap::new();
    for item in crate::layers::items(&v, proj) {
        let feed = match item.str("feed_id") { "" => "NTAD", s => s }.to_string();
        let name = (!item.str("stop_name").is_empty()).then(|| item.str("stop_name").to_string());
        for p in item.points() {
            by_feed.entry(feed.clone()).or_default().push(p);
            let mut fix = Fixture::at(FixtureKind::BusStop, p);
            fix.text = name.clone();
            layer.fixtures.push(fix);
        }
    }
    if by_feed.is_empty() {
        return Err("NTAD: no transit stops in square".into());
    }
    let lines = by_feed.into_iter().map(|(feed, stops)| TransitLine {
        name: format!("NTAD {feed}"),
        mode: TransitMode::Bus,
        headway_min: None,
        stops,
    }).collect();
    Ok(Output { lines, layer })
}

fn swiss_transit(http: &HttpClient, lat: f64, lon: f64, proj: &Projection) -> Result<Output, String> {
    let url = format!("https://transport.opendata.ch/v1/locations?x={lat:.6}&y={lon:.6}&type=station");
    let v = http.get_json(&url, 20, 2)?;
    let stations = v.get("stations").and_then(Value::as_array).ok_or("CH transit: no stations")?;
    let size = proj.size as f32;
    let mut layer = Found { title: "Swiss Open Transport Data (transport.opendata.ch)".into(), source: crate::authority::SourceKind::Register, ..Default::default() };
    let mut stops = Vec::new();
    for st in stations {
        let Some(coord) = st.get("coordinate") else { continue };
        let (Some(la), Some(lo)) = (coord.get("x").and_then(Value::as_f64), coord.get("y").and_then(Value::as_f64)) else { continue };
        let p = v2(proj.project((la, lo)));
        if p.x >= 0.0 && p.y >= 0.0 && p.x <= size && p.y <= size {
            let mut fix = Fixture::at(FixtureKind::BusStop, p);
            fix.text = st.get("name").and_then(Value::as_str).map(str::to_string);
            layer.fixtures.push(fix);
            stops.push(p);
        }
    }
    if stops.is_empty() {
        return Err("CH transit: no stations inside square".into());
    }
    Ok(Output { lines: vec![TransitLine { name: "CH local transit".into(), mode: TransitMode::Bus, headway_min: None, stops }], layer })
}
