//! GTFS transit feeds found through a feed catalogue (a CSV listing each feed's download URL and
//! bounding box, as the Mobility Database publishes): the keyless feeds whose box holds the place
//! (padded) and spans at most the manifest's limit (a national or continental feed's box holds
//! every place), smallest box first, each under the manifest's size cap. Each feed is read
//! (`service`) for the stops near the place and their headways by period, and each stop becomes
//! a claim through the manifest's rules (fields stop_id, stop_name, routes, route_type,
//! departures, headway_s, service_date, feed, provider).

pub mod csv;
pub mod service;

use anyhow::{Context, Result};
use csv::{at, Table};
use map::claims::{Claim, Geom};
use map::proj::Proj;
use serde::Deserialize;
use serde_json::json;
use sources_core::manifest::Manifest;
use sources_core::{net, zip, Got};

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
    /// a feed larger than this is not read (noted)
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
}

/// the catalogue's feeds whose box holds the point
fn candidates(p: &Params, text: &str, lat: f64, lon: f64) -> Result<Vec<Feed>> {
    let t = Table::new(text)?;
    let c = &p.columns;
    let (id, ty, auth, st, prov) = (t.need(&c.id)?, t.need(&c.data_type)?, t.need(&c.auth)?, t.need(&c.status)?, t.need(&c.provider)?);
    let mirror = c.mirror.as_deref().map(|u| t.need(u)).transpose()?;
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
        if !(s <= lat && lat <= n && w <= lon && lon <= e) || n - s > p.max_span_deg || e - w > p.max_span_deg {
            continue;
        }
        if !out.iter().any(|f| f.url == url) {
            out.push(Feed { id: at(&r, id).to_string(), provider: at(&r, prov).to_string(), url: url.to_string(), area: (n - s) * (e - w) });
        }
    }
    out.sort_by(|a, b| a.area.total_cmp(&b.area));
    Ok(out)
}

/// the tables of a feed archive that `service` reads
const TABLES: &[&str] = &["stops.txt", "routes.txt", "trips.txt", "stop_times.txt", "calendar.txt", "calendar_dates.txt"];

fn tables(p: &Params, ar: &[u8]) -> Result<service::Files> {
    let src = zip::Source::Bytes(ar);
    let ms = zip::members(&src)?;
    let mut files = service::Files::new();
    for m in &ms {
        let base = m.name.rsplit('/').next().unwrap_or(&m.name);
        if let Some(t) = TABLES.iter().find(|t| t.eq_ignore_ascii_case(base)) {
            let b = zip::read_member(&src, m, p.max_table_bytes)?;
            files.insert(t.to_string(), String::from_utf8_lossy(&b).into_owned());
        }
    }
    Ok(files)
}

pub fn fetch(m: &Manifest, proj: &Proj, half: f64) -> Result<Got> {
    let p: Params = serde_json::from_value(m.params.clone()).with_context(|| format!("{} params", m.id))?;
    let d: service::TransitDef = map::defs::load("transit")?;
    let (lat, lon) = proj.inv(geo::Coord { x: 0.0, y: 0.0 });
    let dir = net::cache_root().join(&m.id);
    let (cat, _) = net::cached_index(&dir.join(format!("catalogue_{}.csv", net::hash8(&p.catalogue))), || net::get(&p.catalogue))?;
    let feeds = candidates(&p, &String::from_utf8_lossy(&cat), lat, lon)?;
    let reach = half + p.pad_m;
    let near = |la: f64, lo: f64| {
        let c = proj.fwd(la, lo);
        c.x.abs() <= reach && c.y.abs() <= reach
    };
    let mut claims = vec![];
    let mut notes = vec![];
    let mut hit = true;
    for f in feeds.iter().take(p.max_feeds) {
        let path = dir.join("feeds").join(format!("{}_{}.zip", f.id, net::hash8(&f.url)));
        if !path.exists() {
            // the feed's length, kept like an index entry so an offline build knows it too
            let (size, _) = net::cached_json_index(&path.with_extension("size.json"), || Ok(json!(net::size_of(&f.url)?))).with_context(|| format!("feed {} ({})", f.id, f.provider))?;
            let size = size.as_u64().unwrap_or(u64::MAX);
            if size > p.max_feed_bytes {
                notes.push(format!("{} ({}): {size} bytes, over the {} cap", f.id, f.provider, p.max_feed_bytes));
                continue;
            }
        }
        let (ar, h) = net::cached_bytes(&path, || net::get(&f.url)).with_context(|| format!("feed {} ({})", f.id, f.provider))?;
        hit &= h;
        let files = tables(&p, &ar).with_context(|| format!("feed {} ({})", f.id, f.provider))?;
        let stops = service::stops(&files, &near)?;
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
    let note = format!("{} feeds hold the place; {}", feeds.len(), notes.join("; "));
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
                "mirror": "latest", "urls": ["direct"],
                "min_lat": "s", "max_lat": "n", "min_lon": "w", "max_lon": "e"
            }
        }))
        .unwrap();
        let csv = "id,dt,auth,st,prov,latest,direct,s,n,w,e\n\
                   1,gtfs,1,active,AuthWithMirror,https://mirror.example/1.zip,https://auth.example/1.zip,41.0,42.0,-5.0,-4.0\n\
                   2,gtfs,1,active,AuthNoMirror,,https://auth.example/2.zip,41.0,42.0,-5.0,-4.0\n\
                   3,gtfs,0,active,KeylessDirect,,https://open.example/3.zip,41.0,42.0,-5.0,-4.0\n";
        let feeds = candidates(&p, csv, 41.5, -4.5).unwrap();
        let ids: Vec<&str> = feeds.iter().map(|f| f.id.as_str()).collect();
        assert_eq!(ids, vec!["1", "3"]);
        assert_eq!(feeds[0].url, "https://mirror.example/1.zip");
        assert_eq!(feeds[1].url, "https://open.example/3.zip");
    }
}
