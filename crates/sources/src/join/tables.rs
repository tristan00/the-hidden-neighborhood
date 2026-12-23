use super::{delimited, Key, Row};
use anyhow::{bail, Context, Result};
use map::proj::Proj;
use serde::Deserialize;
use serde_json::Value;
use sources_core::net::{self, urlenc};
use std::collections::BTreeSet;

#[derive(Deserialize, Clone, Debug)]
#[serde(tag = "protocol", rename_all = "snake_case", deny_unknown_fields)]
pub enum Table {
    Soda {
        url: String,
        key_field: String,
        batch: usize,
        #[serde(rename = "match")]
        how: String,
        #[serde(default)]
        filter: Option<String>,
        page: usize,
        max_pages: usize,
    },
    Arcgis { url: String, key_field: String, batch: usize, quoted: bool, page: usize, max_pages: usize },
    Box { url: String, page: usize, max_pages: usize, rows: String, fields: String, key_field: String },
    Delimited(delimited::File),
}

pub fn text(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.trim().to_string()),
        Value::Number(n) => Some(match n.as_f64() {
            Some(x) if x.fract() == 0.0 => format!("{x:.0}"),
            _ => n.to_string(),
        }),
        _ => None,
    }
}

fn quote(k: &str) -> String {
    format!("'{}'", k.replace('\'', "''"))
}

fn ptr<'a>(v: &'a Value, p: &str) -> Option<&'a Value> {
    if p.is_empty() {
        Some(v)
    } else {
        v.pointer(p)
    }
}

fn paged(page: usize, max_pages: usize, mut ask: impl FnMut(usize) -> Result<Vec<Value>>) -> Result<Vec<Value>> {
    let mut all = vec![];
    for n in 0..max_pages.max(1) {
        let got = ask(all.len())?;
        let k = got.len();
        all.extend(got);
        if page == 0 || k < page {
            return Ok(all);
        }
        if n + 1 == max_pages {
            eprintln!("more than {max_pages} pages of {page} rows; the first {max_pages} are kept");
        }
    }
    Ok(all)
}

fn to_row(v: &Value) -> Row {
    v.as_object().map(|o| o.iter().map(|(k, x)| (k.clone(), x.clone())).collect()).unwrap_or_default()
}

fn point_of(v: &Value, proj: &Proj) -> Option<geo::Coord> {
    let g = v.get("geometry")?;
    if g.get("type")?.as_str()? != "Point" {
        return None;
    }
    let c = g.get("coordinates")?.as_array()?;
    let (lon, lat) = (c.first()?.as_f64()?, c.get(1)?.as_f64()?);
    if !lon.is_finite() || !lat.is_finite() {
        return None;
    }
    Some(proj.fwd(lat, lon))
}

fn keyed(rows: Vec<Value>, key_field: &str, fields: &str, key: &Key, proj: Option<&Proj>) -> Vec<(Option<String>, Option<geo::Coord>, Row)> {
    rows.iter()
        .filter_map(|r| {
            let row = to_row(ptr(r, fields)?);
            let k = row.get(key_field).and_then(|v| key.norm(v));
            let pt = proj.and_then(|p| point_of(r, p));
            (k.is_some() || pt.is_some()).then_some((k, pt, row))
        })
        .collect()
}

fn soda_where(how: &str, key_field: &str, chunk: &[String]) -> Result<String> {
    Ok(match how {
        "in" => format!("{key_field} in ({})", chunk.iter().map(|k| quote(k)).collect::<Vec<_>>().join(",")),
        "prefix" => chunk.iter().map(|k| format!("starts_with({key_field},{})", quote(k))).collect::<Vec<_>>().join(" OR "),
        x => bail!("soda match must be in or prefix, not {x}"),
    })
}

pub fn rows(id: &str, t: &Table, raw: &[String], wanted: &BTreeSet<String>, key: &Key, read: &[String], proj: &Proj, half: f64) -> Result<(Vec<(Option<String>, Option<geo::Coord>, Row)>, bool)> {
    let cache = net::cache_root().join(id);
    let mut hit = true;
    let mut out = vec![];
    let keep = |rows: Vec<Value>, key_field: &str, fields: &str, proj: Option<&Proj>, out: &mut Vec<(Option<String>, Option<geo::Coord>, Row)>| out.extend(keyed(rows, key_field, fields, key, proj));
    let columns = |key_field: &str| {
        let mut c: Vec<&str> = vec![key_field];
        c.extend(read.iter().map(String::as_str).filter(|x| *x != key_field));
        c.join(",")
    };
    match t {
        Table::Soda { url, key_field, batch, how, filter, page, max_pages } => {
            for chunk in raw.chunks((*batch).max(1)) {
                let any = soda_where(how, key_field, chunk).with_context(|| id.to_string())?;
                let cond = match filter {
                    Some(f) => format!("({f}) AND ({any})"),
                    None => any,
                };
                let path = cache.join(format!("soda_{}.json", net::hash8(&format!("{url}{cond}{}", columns(key_field)))));
                let (v, h) = net::cached_json(&path, || {
                    Ok(Value::Array(paged(*page, *max_pages, |off| {
                        let u = format!("{url}.json?$select={}&$where={}&$order=:id&$limit={page}&$offset={off}", urlenc(&columns(key_field)), urlenc(&cond));
                        let v = net::get_json_named(&u)?;
                        v.as_array().cloned().with_context(|| format!("not a list of rows from {u}: {}", net::excerpt(v.to_string().as_bytes())))
                    })?))
                })?;
                hit &= h;
                keep(v.as_array().cloned().unwrap_or_default(), key_field, "", None, &mut out);
            }
        }
        Table::Arcgis { url, key_field, batch, quoted, page, max_pages } => {
            for chunk in raw.chunks((*batch).max(1)) {
                let list = chunk.iter().map(|k| if *quoted { quote(k) } else { k.clone() }).collect::<Vec<_>>().join(",");
                let cond = format!("{key_field} IN ({list})");
                let path = cache.join(format!("arcgis_{}.json", net::hash8(&format!("{url}{cond}{}", columns(key_field)))));
                let (v, h) = net::cached_json(&path, || {
                    Ok(Value::Array(paged(*page, *max_pages, |off| {
                        let u = format!("{url}/query?where={}&outFields={}&returnGeometry=false&f=json&resultOffset={off}&resultRecordCount={page}", urlenc(&cond), urlenc(&columns(key_field)));
                        let v = net::get_json_named(&u)?;
                        if v.get("error").is_some() {
                            bail!("{u}: {}", v["error"]);
                        }
                        Ok(v["features"].as_array().cloned().unwrap_or_default())
                    })?))
                })?;
                hit &= h;
                keep(v.as_array().cloned().unwrap_or_default(), key_field, "/attributes", None, &mut out);
            }
        }
        Table::Box { url, page, max_pages, rows, fields, key_field } => {
            let (s, w, n, e) = proj.bbox(half);
            let first = url.replace("{s}", &s.to_string()).replace("{w}", &w.to_string()).replace("{n}", &n.to_string()).replace("{e}", &e.to_string()).replace("{limit}", &page.to_string());
            let path = cache.join(format!("box_{}.json", net::hash8(&first)));
            let (v, h) = net::cached_json(&path, || {
                Ok(Value::Array(paged(*page, *max_pages, |off| {
                    let u = first.replace("{offset}", &off.to_string());
                    let v = net::get_json_named(&u)?;
                    Ok(ptr(&v, rows).and_then(|x| x.as_array()).cloned().with_context(|| format!("no rows at {rows} in the answer to {u}: {}", net::excerpt(v.to_string().as_bytes())))?)
                })?))
            })?;
            hit &= h;
            keep(v.as_array().cloned().unwrap_or_default(), key_field, fields, Some(proj), &mut out);
        }
        Table::Delimited(f) => {
            let (rows, h) = delimited::rows(id, f, wanted, key)?;
            hit &= h;
            out = rows.into_iter().map(|(k, r)| (Some(k), None, r)).collect();
        }
    }
    Ok((out, hit))
}
