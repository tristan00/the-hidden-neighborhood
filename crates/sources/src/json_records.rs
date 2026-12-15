use anyhow::{Context, Result};
use map::claims::{Claim, Geom};
use map::proj::Proj;
use serde::Deserialize;
use serde_json::Value;
use sources_core::manifest::Manifest;
use sources_core::{net, Got};
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Lookup {
    name: String,
    url: String,
    pointer: String,
    #[serde(default)]
    trim_leading_zero: bool,
    #[serde(default)]
    pad_zero_width: Option<usize>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    #[serde(default)]
    lookups: Vec<Lookup>,
    #[serde(default)]
    in_box: bool,
    url: String,
    records: String,
    per_page: usize,
    max_pages: usize,
    #[serde(default)]
    lat_field: Option<String>,
    #[serde(default)]
    lon_field: Option<String>,
    #[serde(default = "one")]
    radius_unit_m: f64,
}

fn one() -> f64 {
    1.0
}

pub(crate) fn resolve(lookups: &[Lookup], lat: f64, lon: f64, dir: &std::path::Path) -> Result<std::result::Result<Vec<(String, String)>, String>> {
    let f = |x: f64| format!("{x:.5}");
    let mut found: Vec<(String, String)> = vec![];
    for l in lookups {
        let url = fill(&l.url.replace("{lat}", &f(lat)).replace("{lon}", &f(lon)), &found);
        let (v, _) = net::cached_json(&dir.join(format!("lookup_{}.json", net::hash8(&url))), || net::get_json_named(&url))?;
        match v.pointer(&l.pointer).and_then(|x| x.as_str().map(String::from).or_else(|| x.as_i64().map(|i| i.to_string()))) {
            Some(mut x) => {
                if l.trim_leading_zero {
                    let trimmed = x.trim_start_matches('0');
                    if !trimmed.is_empty() {
                        x = trimmed.to_string();
                    }
                }
                if let Some(w) = l.pad_zero_width {
                    if x.len() < w && x.bytes().all(|b| b.is_ascii_digit()) {
                        x = format!("{:0>width$}", x, width = w);
                    }
                }
                found.push((l.name.clone(), x));
            }
            None => return Ok(Err(format!("no {} here ({} at {})", l.name, l.pointer, url))),
        }
    }
    Ok(Ok(found))
}

pub(crate) fn fill(url: &str, found: &[(String, String)]) -> String {
    let mut u = url.to_string();
    for (k, v) in found {
        u = u.replace(&format!("{{{k}}}"), &net::urlenc(v));
    }
    u
}

fn fields(r: &Value) -> BTreeMap<String, Value> {
    let mut f = BTreeMap::new();
    crate::features::flatten("", r, &mut f);
    f
}

fn pages(p: &Params, first: &str, dir: &std::path::Path) -> Result<(Vec<Value>, bool)> {
    let mut all = vec![];
    let mut hit = true;
    for page in 1..=p.max_pages + 1 {
        if page > p.max_pages {
            eprintln!("{first}: more than {} pages of records; the first {} are kept", p.max_pages, p.max_pages);
            break;
        }
        let url = first.replace("{page}", &page.to_string());
        let (v, h) = net::cached_json(&dir.join(format!("{}.json", net::hash8(&url))), || net::get_json_named(&url))?;
        hit &= h;
        let rs = v.pointer(&p.records).and_then(|r| r.as_array()).with_context(|| format!("no records at {} in the answer to {url}: {}", p.records, net::excerpt(v.to_string().as_bytes())))?;
        all.extend(rs.iter().cloned());
        if rs.len() < p.per_page {
            break;
        }
    }
    Ok((all, hit))
}

pub fn fetch(m: &Manifest, proj: &Proj, half: f64) -> Result<Got> {
    let p: Params = serde_json::from_value(m.params.clone()).with_context(|| format!("{} params", m.id))?;
    let (s, w, n, e) = proj.bbox(half);
    let (lat, lon) = proj.inv(geo::Coord { x: 0.0, y: 0.0 });
    let f = |x: f64| format!("{x:.5}");
    let dir = net::cache_root().join(&m.id);
    let found = match resolve(&p.lookups, lat, lon, &dir)? {
        Ok(f) => f,
        Err(why) => return Ok(Got::Nothing(why)),
    };
    let first = fill(&p.url, &found).replace("{lat}", &f(lat)).replace("{lon}", &f(lon)).replace("{s}", &f(s)).replace("{w}", &f(w)).replace("{n}", &f(n)).replace("{e}", &f(e)).replace("{radius}", &format!("{:.3}", half / p.radius_unit_m));
    let (recs, hit) = pages(&p, &first, &dir)?;
    let mut claims = vec![];
    for (i, r) in recs.iter().enumerate() {
        let fs = fields(r);
        let num = |k: &Option<String>| k.as_ref().and_then(|k| fs.get(k)).and_then(|v| v.as_f64().or_else(|| v.as_str()?.trim().parse().ok()));
        let at = match (num(&p.lat_field), num(&p.lon_field), p.lat_field.is_some()) {
            (Some(la), Some(lo), _) if !p.in_box || (s..=n).contains(&la) && (w..=e).contains(&lo) => proj.fwd(la, lo),
            (Some(_), Some(_), _) => continue,
            (_, _, true) => continue,
            _ => geo::Coord { x: 0.0, y: 0.0 },
        };
        for (kind, attrs) in m.apply(&fs, "point") {
            claims.push(Claim { source: m.id.clone(), unit: m.id.clone(), fid: format!("{i}"), kind, geom: Geom::Point(at), attrs, priority: m.priority, attrs_only: false });
        }
    }
    let note = format!("{} records{}", recs.len(), if p.in_box { format!(", {} in the square", claims.len()) } else { String::new() });
    if claims.is_empty() {
        return Ok(Got::Nothing(note));
    }
    Ok(Got::Claims(claims, hit, note))
}
