//! GTFS transit feeds found through a feed catalogue (a CSV listing each feed's download URL and
//! bounding box, as the Mobility Database publishes): the keyless or mirrored feeds whose box holds
//! the place, local feeds (spanning at most `max_span_deg`) first and wider national/aggregate
//! feeds only when local feeds yield no service here, smallest box first, each with its needed
//! tables under the manifest's size cap. Remote archives are read by byte ranges (`zip::remote`)
//! when the server supports them, checking `stops.txt` first and skipping `shapes.txt` and any feed
//! with no stops near the place. Each stop becomes a claim through the manifest's rules (fields
//! stop_id, stop_name, routes, route_type, departures, headway_s, service_date, feed, provider).

pub mod csv;
pub mod service;

use anyhow::{Context, Result};
use csv::{at, Table};
use map::claims::{Claim, Geom};
use map::proj::Proj;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sources_core::manifest::Manifest;
use sources_core::{net, zip, Got};
use std::collections::HashSet;
use std::io::{BufRead, BufReader};
use std::path::Path;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Columns {
    id: String,
    data_type: String,
    auth: String,
    status: String,
    provider: String,
    /// keyless mirror URL column (used even when the agency's own URL needs authentication)
    #[serde(default)]
    mirror: Option<String>,
    /// ISO 3166-1 alpha-2 country code column (used to rank same-country national feeds first)
    #[serde(default)]
    country: Option<String>,
    /// download URLs in order of preference (used when `auth` is keyless)
    urls: Vec<String>,
    min_lat: String,
    max_lat: String,
    min_lon: String,
    max_lon: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    catalogue: String,
    columns: Columns,
    /// the data_type of a schedule feed
    data_type: String,
    /// authentication types of a keyless feed
    keyless: Vec<String>,
    /// statuses of feeds no longer published
    skip_status: Vec<String>,
    /// a feed whose box spans more than this (degrees, either side) is national or wider
    max_span_deg: f64,
    /// feeds read at most (smallest boxes first)
    max_feeds: usize,
    /// a feed whose needed tables pack larger than this is not read (noted)
    max_feed_bytes: u64,
    /// the largest table read from a feed (bytes, inflated)
    max_table_bytes: u64,
    /// stops this far outside the square still count (m)
    pad_m: f64,
}

/// one catalogue entry
struct Feed {
    id: String,
    provider: String,
    url: String,
    area: f64,
    wide: bool,
    same_country: bool,
}

/// the catalogue's feeds whose box holds the point: local (within `max_span_deg`) first, then wider
/// national/aggregate feeds (same-country first), each ordered smallest box first
fn candidates(p: &Params, text: &str, lat: f64, lon: f64, iso2: Option<&str>) -> Result<Vec<Feed>> {
    let t = Table::new(text)?;
    let c = &p.columns;
    let (id, ty, auth, st, prov) = (t.need(&c.id)?, t.need(&c.data_type)?, t.need(&c.auth)?, t.need(&c.status)?, t.need(&c.provider)?);
    let mirror = c.mirror.as_deref().map(|u| t.need(u)).transpose()?;
    let country_col = c.country.as_deref().and_then(|u| t.col(u));
    let urls: Vec<usize> = c.urls.iter().map(|u| t.need(u)).collect::<Result<_>>()?;
    let bx: Vec<usize> = [&c.min_lat, &c.max_lat, &c.min_lon, &c.max_lon].iter().map(|k| t.need(k)).collect::<Result<_>>()?;
    let mut out: Vec<Feed> = vec![];
    for r in t {
        if at(&r, ty) != p.data_type || p.skip_status.iter().any(|s| s == at(&r, st)) {
            continue;
        }
        let keyless = p.keyless.iter().any(|k| k == at(&r, auth));
        let url = mirror
            .map(|i| at(&r, i))
            .filter(|u| u.starts_with("http"))
            .or_else(|| keyless.then(|| urls.iter().map(|&i| at(&r, i)).find(|u| u.starts_with("http"))).flatten());
        let Some(url) = url else { continue };
        let v: Vec<f64> = bx.iter().filter_map(|&i| at(&r, i).parse().ok()).collect();
        let [s, n, w, e] = v[..] else { continue };
        if !(s <= lat && lat <= n && w <= lon && lon <= e) {
            continue;
        }
        let wide = n - s > p.max_span_deg || e - w > p.max_span_deg;
        let same_country = iso2.is_some_and(|cc| country_col.is_some_and(|i| at(&r, i).eq_ignore_ascii_case(cc)));
        if !out.iter().any(|f| f.url == url) {
            out.push(Feed { id: at(&r, id).to_string(), provider: at(&r, prov).to_string(), url: url.to_string(), area: (n - s) * (e - w), wide, same_country });
        }
    }
    out.sort_by(|a, b| a.wide.cmp(&b.wide).then_with(|| b.same_country.cmp(&a.same_country)).then_with(|| a.area.total_cmp(&b.area)));
    Ok(out)
}

/// the tables of a feed archive that `service` reads (never `shapes.txt`)
const TABLES: &[&str] = &["stops.txt", "routes.txt", "trips.txt", "stop_times.txt", "calendar.txt", "calendar_dates.txt"];

#[derive(Serialize, Deserialize)]
struct CachedDir {
    len: u64,
    members: Vec<zip::Member>,
}

fn table_name(member: &str) -> Option<&'static str> {
    let base = member.rsplit('/').next().unwrap_or(member);
    TABLES.iter().copied().find(|t| t.eq_ignore_ascii_case(base))
}

fn trim_ascii_bytes(mut s: &[u8]) -> &[u8] {
    while let Some(&b) = s.first() {
        if b.is_ascii_whitespace() {
            s = &s[1..];
        } else {
            break;
        }
    }
    while let Some(&b) = s.last() {
        if b.is_ascii_whitespace() {
            s = &s[..s.len() - 1];
        } else {
            break;
        }
    }
    s
}

/// find the `col`-th comma-separated field of an unquoted CSV line in raw bytes (zero allocations)
#[inline]
fn nth_csv_field(line: &[u8], col: usize) -> Option<&[u8]> {
    let mut start = 0usize;
    let mut c = 0usize;
    for (i, &b) in line.iter().enumerate() {
        if b == b',' {
            if c == col {
                return Some(trim_ascii_bytes(&line[start..i]));
            }
            c += 1;
            start = i + 1;
        }
    }
    (c == col).then(|| trim_ascii_bytes(&line[start..]))
}

/// stream-filter a CSV reader to only the header and rows whose `col_name` column is in `wanted`,
/// scanning raw bytes with a single reusable line buffer (avoids inflating gigabyte tables or
/// allocating millions of per-line Strings)
fn filter_csv_col(mut reader: impl BufRead, col_name: &str, wanted: &HashSet<&[u8]>) -> Result<Vec<u8>> {
    let mut line = Vec::with_capacity(512);
    let n = reader.read_until(b'\n', &mut line)?;
    if n == 0 {
        anyhow::bail!("empty CSV table (missing {col_name})");
    }
    let head_bytes = line.strip_suffix(b"\n").unwrap_or(&line);
    let head_bytes = head_bytes.strip_suffix(b"\r").unwrap_or(head_bytes);
    let head_str = String::from_utf8_lossy(head_bytes);
    let col = csv::split(head_str.trim_start_matches('\u{feff}'))
        .iter()
        .position(|c| c.trim() == col_name)
        .with_context(|| format!("no column {col_name}"))?;
    let mut out = Vec::with_capacity(head_bytes.len() + 4096);
    out.extend_from_slice(head_bytes);
    out.push(b'\n');
    loop {
        line.clear();
        if reader.read_until(b'\n', &mut line)? == 0 {
            break;
        }
        let mut s = line.as_slice();
        if let Some(rest) = s.strip_suffix(b"\n") {
            s = rest;
        }
        if let Some(rest) = s.strip_suffix(b"\r") {
            s = rest;
        }
        if trim_ascii_bytes(s).is_empty() {
            continue;
        }
        let matched = if !s.contains(&b'"') {
            nth_csv_field(s, col).is_some_and(|v| wanted.contains(v))
        } else {
            let row = csv::split(&String::from_utf8_lossy(s));
            wanted.contains(at(&row, col).as_bytes())
        };
        if matched {
            out.extend_from_slice(s);
            out.push(b'\n');
        }
    }
    Ok(out)
}

/// stable short hash of the sorted stop IDs near this place (keys derived filtered GTFS tables)
fn stops_hash(stops: &[service::Stop]) -> String {
    let mut ids: Vec<&str> = stops.iter().map(|s| s.id.as_str()).collect();
    ids.sort_unstable();
    let mut buf = Vec::with_capacity(ids.len() * 16);
    for id in ids {
        buf.extend_from_slice(id.as_bytes());
        buf.push(0);
    }
    net::hash_bytes(&buf)[..16].to_string()
}

/// extract distinct `trip_id` values present in a filtered `stop_times.txt`
fn filter_trips_for_stop_times(trips_bytes: &[u8], stop_times: Option<&str>) -> Result<Vec<u8>> {
    let Some(st) = stop_times else { return Ok(trips_bytes.to_vec()) };
    let t = Table::new(st)?;
    let tid = t.need("trip_id")?;
    let wanted_owned: HashSet<String> = t.map(|r| at(&r, tid).to_string()).filter(|s| !s.is_empty()).collect();
    let wanted: HashSet<&[u8]> = wanted_owned.iter().map(|s| s.as_bytes()).collect();
    filter_csv_col(std::io::Cursor::new(trips_bytes), "trip_id", &wanted)
}

/// read needed tables of one feed, checking `stops.txt` first; returns `Ok((None, hit, note))` when
/// the feed is skipped (too large or no stops near the place)
fn load_feed(
    p: &Params,
    f: &Feed,
    dir: &Path,
    near: &dyn Fn(f64, f64) -> bool,
) -> Result<(Option<(service::Files, Vec<service::Stop>)>, bool, Option<String>)> {
    let prefix = format!("{}_{}", f.id, net::hash8(&f.url));
    let feeds_dir = dir.join("feeds");
    let cdir_path = feeds_dir.join(format!("{prefix}_dir.json"));
    let zip_path = feeds_dir.join(format!("{prefix}.zip"));

    // Prefer remote ZIP range reads (skips shapes.txt and stops early when no stop is near) unless a
    // full local zip is already cached or the server rejects range requests.
    let remote_dir = if !zip_path.exists() {
        net::cached_json_index(&cdir_path, || {
            let src = zip::remote(&f.url)?;
            let len = match &src {
                zip::Source::Url { len, .. } => *len,
                zip::Source::Bytes(b) => b.len() as u64,
            };
            let members = zip::members(&src)?;
            Ok(serde_json::to_value(CachedDir { len, members })?)
        })
        .ok()
        .and_then(|(v, h)| serde_json::from_value::<CachedDir>(v).ok().map(|d| (d, h)))
    } else {
        None
    };

    if let Some((cdir, dir_hit)) = remote_dir {
        let needed: Vec<(&'static str, &zip::Member)> = cdir
            .members
            .iter()
            .filter_map(|m| Some((table_name(&m.name)?, m)))
            .collect();
        let Some((_, stops_m)) = needed.iter().find(|(t, _)| *t == "stops.txt") else {
            return Ok((None, dir_hit, Some(format!("{} ({}): no stops.txt", f.id, f.provider))));
        };
        if stops_m.packed > p.max_feed_bytes {
            return Ok((None, dir_hit, Some(format!("{} ({}): {} packed stops.txt bytes, over the {} cap", f.id, f.provider, stops_m.packed, p.max_feed_bytes))));
        }
        let src = zip::Source::Url { url: f.url.clone(), len: cdir.len };
        let (sb, mut hit) = net::cached_bytes(&feeds_dir.join(format!("{prefix}_stops.txt")), || zip::read_member(&src, stops_m, p.max_table_bytes))
            .with_context(|| format!("feed {} ({}) stops.txt", f.id, f.provider))?;
        let mut files = service::Files::new();
        files.insert("stops.txt".into(), String::from_utf8_lossy(&sb).into_owned());
        let stops = service::stops(&files, near)?;
        if stops.is_empty() {
            return Ok((None, hit, Some(format!("{} ({}): 0 stops near", f.id, f.provider))));
        }
        let needed_packed: u64 = needed.iter().map(|(_, m)| m.packed).sum();
        if needed_packed > p.max_feed_bytes {
            return Ok((None, hit, Some(format!("{} ({}): {needed_packed} packed table bytes, over the {} cap", f.id, f.provider, p.max_feed_bytes))));
        }
        let sh = stops_hash(&stops);
        if let Some((_, m)) = needed.iter().find(|(t, _)| *t == "stop_times.txt") {
            let mut src_hit = true;
            let (filtered, _) = net::cached_derived(&feeds_dir.join(format!("{prefix}_stop_times_{sh}.txt")), || {
                let (packed, h) = net::cached_bytes(&feeds_dir.join(format!("{prefix}_stop_times.packed")), || zip::read_packed(&src, m))
                    .with_context(|| format!("feed {} ({}) stop_times.txt", f.id, f.provider))?;
                src_hit = h;
                let wanted: HashSet<&[u8]> = stops.iter().map(|s| s.id.as_bytes()).collect();
                let reader = BufReader::with_capacity(256 * 1024, zip::inflate_reader(&packed, m).with_context(|| format!("feed {} ({}) stop_times.txt", f.id, f.provider))?);
                filter_csv_col(reader, "stop_id", &wanted).with_context(|| format!("feed {} ({}) stop_times.txt", f.id, f.provider))
            })?;
            hit &= src_hit;
            files.insert("stop_times.txt".into(), String::from_utf8_lossy(&filtered).into_owned());
        }
        if let Some((_, m)) = needed.iter().find(|(t, _)| *t == "trips.txt") {
            let mut src_hit = true;
            let st_ref = files.get("stop_times.txt").map(String::as_str);
            let (filtered, _) = net::cached_derived(&feeds_dir.join(format!("{prefix}_trips_{sh}.txt")), || {
                let (b, h) = net::cached_bytes(&feeds_dir.join(format!("{prefix}_trips.txt")), || zip::read_member(&src, m, p.max_table_bytes))
                    .with_context(|| format!("feed {} ({}) trips.txt", f.id, f.provider))?;
                src_hit = h;
                filter_trips_for_stop_times(&b, st_ref).with_context(|| format!("feed {} ({}) trips.txt", f.id, f.provider))
            })?;
            hit &= src_hit;
            files.insert("trips.txt".into(), String::from_utf8_lossy(&filtered).into_owned());
        }
        for (tname, m) in &needed {
            if matches!(*tname, "stops.txt" | "stop_times.txt" | "trips.txt") {
                continue;
            }
            let (b, h) = net::cached_bytes(&feeds_dir.join(format!("{prefix}_{tname}")), || zip::read_member(&src, m, p.max_table_bytes))
                .with_context(|| format!("feed {} ({}) {tname}", f.id, f.provider))?;
            hit &= h;
            files.insert((*tname).to_string(), String::from_utf8_lossy(&b).into_owned());
        }
        return Ok((Some((files, stops)), hit, None));
    }

    // Fallback for servers that do not support HTTP range requests (or an already-cached whole zip)
    if !zip_path.exists() {
        let (size, _) = net::cached_json_index(&zip_path.with_extension("size.json"), || Ok(json!(net::size_of(&f.url)?)))
            .with_context(|| format!("feed {} ({})", f.id, f.provider))?;
        let size = size.as_u64().unwrap_or(u64::MAX);
        if size > p.max_feed_bytes {
            return Ok((None, true, Some(format!("{} ({}): {size} bytes, over the {} cap", f.id, f.provider, p.max_feed_bytes))));
        }
    }
    let (ar, hit) = net::cached_bytes(&zip_path, || net::get(&f.url)).with_context(|| format!("feed {} ({})", f.id, f.provider))?;
    let src = zip::Source::Bytes(&ar);
    let members = zip::members(&src)?;
    let mut files = service::Files::new();
    let Some(stops_m) = members.iter().find(|m| table_name(&m.name) == Some("stops.txt")) else {
        return Ok((None, hit, Some(format!("{} ({}): no stops.txt", f.id, f.provider))));
    };
    let sb = zip::read_member(&src, stops_m, p.max_table_bytes)?;
    files.insert("stops.txt".into(), String::from_utf8_lossy(&sb).into_owned());
    let stops = service::stops(&files, near)?;
    if stops.is_empty() {
        return Ok((None, hit, Some(format!("{} ({}): 0 stops near", f.id, f.provider))));
    }
    let sh = stops_hash(&stops);
    if let Some(m) = members.iter().find(|m| table_name(&m.name) == Some("stop_times.txt")) {
        let (filtered, _) = net::cached_derived(&feeds_dir.join(format!("{prefix}_stop_times_{sh}.txt")), || {
            let wanted: HashSet<&[u8]> = stops.iter().map(|s| s.id.as_bytes()).collect();
            let reader = BufReader::with_capacity(256 * 1024, zip::member_reader(&ar, m)?);
            filter_csv_col(reader, "stop_id", &wanted)
        })?;
        files.insert("stop_times.txt".into(), String::from_utf8_lossy(&filtered).into_owned());
    }
    if let Some(m) = members.iter().find(|m| table_name(&m.name) == Some("trips.txt")) {
        let st_ref = files.get("stop_times.txt").map(String::as_str);
        let (filtered, _) = net::cached_derived(&feeds_dir.join(format!("{prefix}_trips_{sh}.txt")), || {
            let b = zip::read_member(&src, m, p.max_table_bytes)?;
            filter_trips_for_stop_times(&b, st_ref)
        })?;
        files.insert("trips.txt".into(), String::from_utf8_lossy(&filtered).into_owned());
    }
    for m in &members {
        if let Some(t) = table_name(&m.name) {
            if matches!(t, "stops.txt" | "stop_times.txt" | "trips.txt") {
                continue;
            }
            let b = zip::read_member(&src, m, p.max_table_bytes)?;
            files.insert(t.to_string(), String::from_utf8_lossy(&b).into_owned());
        }
    }
    Ok((Some((files, stops)), hit, None))
}

pub fn fetch(m: &Manifest, proj: &Proj, half: f64) -> Result<Got> {
    let p: Params = serde_json::from_value(m.params.clone()).with_context(|| format!("{} params", m.id))?;
    let d: service::TransitDef = map::defs::load("transit")?;
    let (lat, lon) = proj.inv(geo::Coord { x: 0.0, y: 0.0 });
    let dir = net::cache_root().join(&m.id);
    let (cat, _) = net::cached_index(&dir.join(format!("catalogue_{}.csv", net::hash8(&p.catalogue))), || net::get(&p.catalogue))?;
    let iso2 = sources_core::countries::iso2_at(lat, lon).ok().flatten();
    let all = candidates(&p, &String::from_utf8_lossy(&cat), lat, lon, iso2.as_deref())?;
    let (local, wide): (Vec<&Feed>, Vec<&Feed>) = all.iter().partition(|f| !f.wide);
    let reach = half + p.pad_m;
    let near = |la: f64, lo: f64| {
        let c = proj.fwd(la, lo);
        c.x.abs() <= reach && c.y.abs() <= reach
    };
    let mut claims = vec![];
    let mut notes = vec![];
    let mut hit = true;
    for group in [&local[..], &wide[..]] {
        if !claims.is_empty() || group.is_empty() {
            continue;
        }
        let mut used = 0usize;
        for f in group.iter().take(p.max_feeds.saturating_mul(5)) {
            if used >= p.max_feeds {
                break;
            }
            let (loaded, h, skip_note) = load_feed(&p, f, &dir, &near)?;
            hit &= h;
            let Some((files, stops)) = loaded else {
                if let Some(n) = skip_note {
                    notes.push(n);
                }
                continue;
            };
            used += 1;
            let n0 = claims.len();
            for (i, mut fields) in service::headways(&files, &stops, &d).with_context(|| format!("feed {} ({})", f.id, f.provider))? {
                fields.insert("feed".into(), json!(f.id));
                fields.insert("provider".into(), json!(f.provider));
                let s = &stops[i];
                for (kind, attrs) in m.apply(&fields, "point") {
                    claims.push(Claim { source: m.id.clone(), unit: m.id.clone(), fid: format!("{}/{}", f.id, s.id), kind, geom: Geom::Point(proj.fwd(s.lat, s.lon)), attrs, priority: m.priority, attrs_only: false });
                }
            }
            notes.push(format!("{} ({}): {} stops near, {} with service", f.id, f.provider, stops.len(), claims.len() - n0));
        }
    }
    let note = format!("{} local / {} wide feeds hold the place; {}", local.len(), wide.len(), notes.join("; "));
    if claims.is_empty() {
        return Ok(Got::Nothing(note));
    }
    Ok(Got::Claims(claims, hit, note))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mirror_url_used_even_when_direct_url_requires_auth() {
        let p: Params = serde_json::from_value(json!({
            "catalogue": "",
            "data_type": "gtfs",
            "keyless": ["", "0"],
            "skip_status": ["inactive"],
            "max_span_deg": 5.0,
            "max_feed_bytes": 1000000,
            "max_table_bytes": 1000000,
            "max_feeds": 4,
            "pad_m": 100.0,
            "columns": {
                "id": "id", "data_type": "dt", "auth": "auth", "status": "st", "provider": "prov",
                "mirror": "latest", "country": "cc", "urls": ["direct"],
                "min_lat": "s", "max_lat": "n", "min_lon": "w", "max_lon": "e"
            }
        }))
        .unwrap();
        let csv = "id,dt,auth,st,prov,latest,cc,direct,s,n,w,e\n\
                   1,gtfs,1,active,AuthWithMirror,https://mirror.example/1.zip,ES,https://auth.example/1.zip,41.0,42.0,-5.0,-4.0\n\
                   2,gtfs,1,active,AuthNoMirror,,ES,https://auth.example/2.zip,41.0,42.0,-5.0,-4.0\n\
                   3,gtfs,0,active,KeylessDirect,,ES,https://open.example/3.zip,41.0,42.0,-5.0,-4.0\n\
                   4,gtfs,0,active,WideOther,https://mirror.example/4.zip,FR,,35.0,50.0,-10.0,10.0\n\
                   5,gtfs,0,active,WideSameCountry,https://mirror.example/5.zip,ES,,30.0,65.0,-50.0,20.0\n";
        let feeds = candidates(&p, csv, 41.5, -4.5, Some("ES")).unwrap();
        let ids: Vec<&str> = feeds.iter().map(|f| f.id.as_str()).collect();
        assert_eq!(ids, vec!["1", "3", "5", "4"]);
        assert!(!feeds[0].wide && !feeds[1].wide && feeds[2].wide && feeds[3].wide);
        assert!(feeds[2].same_country && !feeds[3].same_country);
        assert_eq!(feeds[0].url, "https://mirror.example/1.zip");
        assert_eq!(feeds[1].url, "https://open.example/3.zip");
    }

    #[test]
    fn filter_stop_times_keeps_only_local_stops() {
        let raw = "\u{feff}trip_id,arrival_time,departure_time,stop_id,stop_sequence\r\n\
                   t1,08:00:00,08:00:00,S1,1\r\n\
                   t1,08:05:00,08:05:00,S2,2\r\n\
                   \"t2,a\",09:00:00,09:00:00,\"S1\",1\r\n\
                   t3,10:00:00,10:00:00,S3,1\r\n";
        let stops = vec![service::Stop { id: "S1".into(), name: "Here".into(), lat: 0.0, lon: 0.0 }];
        let wanted: HashSet<&[u8]> = stops.iter().map(|s| s.id.as_bytes()).collect();
        let got = String::from_utf8(filter_csv_col(std::io::Cursor::new(raw.as_bytes()), "stop_id", &wanted).unwrap()).unwrap();
        let lines: Vec<&str> = got.lines().collect();
        assert_eq!(lines.len(), 3);
        assert!(lines[1].contains(",S1,"));
        assert!(lines[2].contains("\"S1\""));
    }
}
