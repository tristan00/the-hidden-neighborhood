use anyhow::{Context, Result};
use map::claims::{Claim, Geom};
use map::proj::Proj;
use serde::Deserialize;
use serde_json::Value;
use sources_core::manifest::Manifest;
use sources_core::reproject::{self, Runner};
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
    #[serde(default)]
    headers: BTreeMap<String, String>,
    #[serde(default)]
    next_pointer: Option<String>,
    #[serde(default)]
    crs: Option<u32>,
    #[serde(default)]
    reproject: Option<Runner>,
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

fn extract_records(v: &Value, ptr: &str) -> Option<Vec<Value>> {
    let target = if ptr.is_empty() { v } else { v.pointer(ptr)? };
    match target {
        Value::Array(a) => Some(a.clone()),
        Value::Object(o) => Some(o.values().cloned().collect()),
        _ => None,
    }
}

fn pages(p: &Params, first: &str, dir: &std::path::Path) -> Result<(Vec<Value>, bool)> {
    let mut all = vec![];
    let mut hit = true;
    let mut next_url = Some(
        first
            .replace("{page}", "1")
            .replace("{offset}", "0")
            .replace("{start}", "0")
            .replace("{cursor}", ""),
    );
    let mut page = 1usize;
    while let Some(url) = next_url.take() {
        if page > p.max_pages {
            eprintln!("{first}: more than {} pages of records; the first {} are kept", p.max_pages, p.max_pages);
            break;
        }
        let (v, h) = net::cached_json(&dir.join(format!("{}.json", net::hash8(&url))), || {
            let rq = net::Req { named: true, headers: p.headers.clone(), ..Default::default() };
            let b = net::get_req(&url, &rq)?.ok_or_else(|| anyhow::anyhow!("404 from {url}"))?;
            serde_json::from_slice(&b).with_context(|| format!("not JSON from {url}: {}", net::excerpt(&b)))
        })?;
        hit &= h;
        let rs = extract_records(&v, &p.records).with_context(|| format!("no records at {} in the answer to {url}: {}", p.records, net::excerpt(v.to_string().as_bytes())))?;
        let count = rs.len();
        all.extend(rs);
        if let Some(np) = &p.next_pointer {
            if let Some(tok) = v.pointer(np).and_then(|x| x.as_str().map(String::from).or_else(|| x.as_i64().map(|i| i.to_string()))).filter(|s| !s.is_empty()) {
                let cand = if tok.starts_with("http://") || tok.starts_with("https://") {
                    tok
                } else if first.contains("{cursor}") {
                    first.replace("{cursor}", &net::urlenc(&tok))
                } else {
                    String::new()
                };
                if !cand.is_empty() && cand != url {
                    next_url = Some(cand);
                }
            }
        } else if count >= p.per_page && p.per_page > 0 {
            let next_page = page + 1;
            let off = page * p.per_page;
            let cand = first
                .replace("{page}", &next_page.to_string())
                .replace("{offset}", &off.to_string())
                .replace("{start}", &off.to_string());
            if cand != url {
                next_url = Some(cand);
            }
        }
        page += 1;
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
    let (bx0, by0, bx1, by1) = match p.crs {
        Some(c) if p.in_box => {
            let r = p.reproject.as_ref().with_context(|| format!("{}: crs EPSG:{c} needs `reproject`", m.id))?;
            reproject::bboxes_to(r, &[(s, w, n, e)], c)?[0]
        }
        _ => (w, s, e, n),
    };
    let mut raw_rows: Vec<(usize, BTreeMap<String, Value>, Option<(f64, f64)>)> = vec![];
    for (i, r) in recs.iter().enumerate() {
        let fs = fields(r);
        let num = |k: &Option<String>| k.as_ref().and_then(|k| fs.get(k)).and_then(|v| v.as_f64().or_else(|| v.as_str()?.trim().parse().ok()));
        let pt = match (num(&p.lat_field), num(&p.lon_field), p.lat_field.is_some()) {
            (Some(yv), Some(xv), _) if !p.in_box || (bx0..=bx1).contains(&xv) && (by0..=by1).contains(&yv) => Some((xv, yv)),
            (Some(_), Some(_), _) => continue,
            (_, _, true) => continue,
            _ => None,
        };
        raw_rows.push((i, fs, pt));
    }
    let ll_pts: Vec<Option<(f64, f64)>> = if let Some(c) = p.crs {
        let r = p.reproject.as_ref().with_context(|| format!("{}: crs EPSG:{c} needs `reproject`", m.id))?;
        let mut xy = vec![];
        let mut idxs = vec![];
        for (idx, (_, _, pt)) in raw_rows.iter().enumerate() {
            if let Some((x, y)) = pt {
                xy.push(*x);
                xy.push(*y);
                idxs.push(idx);
            }
        }
        let mut out = vec![None; raw_rows.len()];
        if !xy.is_empty() {
            let ll = reproject::transform(r, c, reproject::WGS84, &xy)?;
            for (idx, c) in idxs.into_iter().zip(ll.chunks_exact(2)) {
                out[idx] = Some((c[1], c[0]));
            }
        }
        out
    } else {
        raw_rows.iter().map(|(_, _, pt)| pt.map(|(x, y)| (y, x))).collect()
    };
    let mut claims = vec![];
    for ((i, fs, _), ll) in raw_rows.into_iter().zip(ll_pts) {
        let at = match ll {
            Some((la, lo)) if !p.in_box || (s..=n).contains(&la) && (w..=e).contains(&lo) => proj.fwd(la, lo),
            Some(_) => continue,
            None => geo::Coord { x: 0.0, y: 0.0 },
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn extracts_records_from_array_or_object_map() {
        let arr = json!({"results": [{"id": 1}, {"id": 2}]});
        assert_eq!(extract_records(&arr, "/results").unwrap().len(), 2);
        let obj = json!({"query": {"pages": {"10": {"title": "A"}, "20": {"title": "B"}}}});
        assert_eq!(extract_records(&obj, "/query/pages").unwrap().len(), 2);
    }
}
