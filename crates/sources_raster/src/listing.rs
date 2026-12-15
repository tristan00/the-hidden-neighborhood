use anyhow::{bail, Context, Result};
use map::claims::matches;
use map::units::DEG_HALF_TURN;
use serde::Deserialize;
use sources_core::net;
use sources_core::reproject::{self, Runner};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Listing {
    bucket: String,
    prefix: String,
    zone_digits: usize,
    hemi: [String; 2],
    epsg: [u32; 2],
    zone_deg: f64,
    bin: f64,
    size: f64,
    region: String,
    date: String,
    max_pages: usize,
}

fn keys(l: &Listing, prefix: &str) -> Result<Vec<String>> {
    let cache = net::cache_root().join("s3_listing").join(format!("{}.json", net::hash8(&format!("{}|{prefix}", l.bucket))));
    let (v, _) = net::cached_json_index(&cache, || {
        let (mut out, mut token, mut pages) = (vec![], None::<String>, 0);
        loop {
            pages += 1;
            if pages > l.max_pages {
                bail!("more than {} pages listing {prefix}", l.max_pages);
            }
            let mut u = format!("{}?list-type=2&prefix={}", l.bucket, net::urlenc(prefix));
            if let Some(t) = &token {
                u.push_str(&format!("&continuation-token={}", net::urlenc(t)));
            }
            let raw = net::get_opt_named(&u)?.with_context(|| format!("404 from {u}"))?;
            let body = String::from_utf8(raw).context("listing is not text")?;
            let tag = |t: &str| -> Vec<String> { body.split(&format!("<{t}>")).skip(1).filter_map(|s| s.split(&format!("</{t}>")).next()).map(String::from).collect() };
            out.extend(tag("Key"));
            token = tag("NextContinuationToken").into_iter().next();
            if token.is_none() {
                return Ok(serde_json::Value::Array(out.into_iter().map(serde_json::Value::String).collect()));
            }
        }
    })?;
    Ok(v.as_array().into_iter().flatten().filter_map(|x| x.as_str().map(String::from)).collect())
}

pub(crate) fn files(l: &Listing, r: &Runner, asset: &str, bbox: (f64, f64, f64, f64)) -> Result<(Vec<String>, String)> {
    let (s, w, n, e) = bbox;
    let (lat, lon) = ((s + n) / 2.0, (w + e) / 2.0);
    let zone = ((lon + DEG_HALF_TURN) / l.zone_deg).floor() as u32 + 1;
    let south = (lat < 0.0) as usize;
    let (x0, y0, x1, y1) = reproject::bboxes_to(r, &[bbox], l.epsg[south] + zone)?[0];
    let (x0, y0, x1, y1) = (x0 - l.size, y0 - l.size, x1 + l.size, y1 + l.size);
    let mut found = vec![];
    let mut b = (x0 / l.bin).floor();
    while b * l.bin <= x1 {
        let prefix = l.prefix.replace("{zone}", &format!("{zone:0width$}", width = l.zone_digits)).replace("{hemi}", &l.hemi[south]).replace("{e}", &format!("{b:.0}"));
        for k in keys(l, &prefix)? {
            let Some(cell) = k.split(&l.region).nth(1).and_then(|t| t.split('/').next()) else { continue };
            let mut xy = cell.split('_').filter_map(|v| v.parse::<f64>().ok());
            let (Some(x), Some(y)) = (xy.next(), xy.next()) else { continue };
            let name = k.rsplit('/').next().unwrap_or(&k);
            if x + l.size >= x0 && x <= x1 && y + l.size >= y0 && y <= y1 && matches(Some(name), asset) {
                let day = k.split(&l.date).nth(1).and_then(|t| t.split('/').next()).unwrap_or("").to_string();
                found.push((day, format!("{}/{k}", l.bucket.trim_end_matches('/'))));
            }
        }
        b += 1.0;
    }
    found.sort_by(|a, b| b.0.cmp(&a.0));
    let note = format!("{} file(s) listed in UTM zone {zone}{}{}", found.len(), l.hemi[south], found.first().map(|f| format!("; newest {}", f.0)).unwrap_or_default());
    Ok((found.into_iter().map(|f| f.1).collect(), note))
}
