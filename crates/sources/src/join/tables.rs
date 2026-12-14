//! Where a joined table's rows come from: asked by batches of keys (Socrata SODA, an ArcGIS table or
//! layer), asked over the place's box (a register's point service), or read from a published file.
//! Every answer is paged to its end or fails; nothing is cut.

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
    /// Socrata SODA 2.1 (`<url>.json`): rows for a batch of keys, `$where=<key_field> in ('a',...)`
    /// (`match` = "in") or `starts_with(<key_field>,'a') OR ...` (`match` = "prefix": the table's
    /// keys extend the claims' keys), with an optional extra condition; paged by $limit/$offset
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
    /// an ArcGIS table or layer (`<url>/query`): rows for a batch of keys, `<key_field> IN (...)`,
    /// keys quoted when the field is text; paged by resultOffset
    Arcgis { url: String, key_field: String, batch: usize, quoted: bool, page: usize, max_pages: usize },
    /// rows answered over the place's box: `url` with {s} {w} {n} {e} (degrees) and {offset}
    /// {limit}; the rows are the array at the JSON pointer `rows`, each row's fields the object at
    /// the pointer `fields` within it ("" = the row itself); paged by offset while a page is full
    /// (`page` = 0: one answer holds them all)
    Box { url: String, page: usize, max_pages: usize, rows: String, fields: String, key_field: String },
    /// a delimited text file published whole (or one member of a ZIP archive), read and kept for
    /// the place's keys (see `delimited`)
    Delimited(delimited::File),
}

/// the text a key value is written as (numbers as the integers they hold)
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

/// every page of one request: `ask(offset)` gives a page's rows; full pages ask for the next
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
            bail!("more than {max_pages} pages of {page} rows");
        }
    }
    Ok(all)
}

fn to_row(v: &Value) -> Row {
    v.as_object().map(|o| o.iter().map(|(k, x)| (k.clone(), x.clone())).collect()).unwrap_or_default()
}

/// rows as (key in normal form, fields): the fields of each row are the object at the pointer
/// `fields` ("" = the row); a row without the key is no row
pub fn keyed(rows: Vec<Value>, key_field: &str, fields: &str, key: &Key) -> Vec<(String, Row)> {
    rows.iter()
        .filter_map(|r| ptr(r, fields))
        .map(to_row)
        .filter_map(|row| Some((row.get(key_field).and_then(|v| key.norm(v))?, row)))
        .collect()
}

/// a SODA condition for a batch of keys: `in` the list, or `prefix` (the table's keys extend them)
fn soda_where(how: &str, key_field: &str, chunk: &[String]) -> Result<String> {
    Ok(match how {
        "in" => format!("{key_field} in ({})", chunk.iter().map(|k| quote(k)).collect::<Vec<_>>().join(",")),
        "prefix" => chunk.iter().map(|k| format!("starts_with({key_field},{})", quote(k))).collect::<Vec<_>>().join(" OR "),
        x => bail!("soda match must be in or prefix, not {x}"),
    })
}

/// The table's rows for the wanted keys: (key in normal form, row), and whether all came from the
/// cache. `raw` are the keys as the claims write them (sent to services asked by key); `read` the
/// columns asked of them besides the key.
pub fn rows(id: &str, t: &Table, raw: &[String], wanted: &BTreeSet<String>, key: &Key, read: &[String], proj: &Proj, half: f64) -> Result<(Vec<(String, Row)>, bool)> {
    let cache = net::cache_root().join(id);
    let mut hit = true;
    let mut out = vec![];
    let keep = |rows: Vec<Value>, key_field: &str, fields: &str, out: &mut Vec<(String, Row)>| out.extend(keyed(rows, key_field, fields, key));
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
                keep(v.as_array().cloned().unwrap_or_default(), key_field, "", &mut out);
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
                keep(v.as_array().cloned().unwrap_or_default(), key_field, "/attributes", &mut out);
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
            keep(v.as_array().cloned().unwrap_or_default(), key_field, fields, &mut out);
        }
        Table::Delimited(f) => {
            let (rows, h) = delimited::rows(id, f, wanted, key)?;
            hit &= h;
            out = rows;
        }
    }
    Ok((out, hit))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// recorded answers: a geo.admin.ch identify page (GWR, rows under /results, fields under
    /// /attributes) and an NSI FeatureCollection (fields under /properties); the key is read in
    /// normal form and a row without it is dropped
    #[test]
    fn rows_keyed_from_recorded_answers() {
        let k = Key { form: "text".into(), first: None };
        let gwr: Value = serde_json::from_str(r#"{"results":[{"layerBodId":"ch.bfs.gebaeude_wohnungs_register","featureId":"302036340_0","attributes":{"egid":302036340,"gbauj":1931,"gastw":5,"ganzwhg":12,"gklas":1122}},{"layerBodId":"ch.bfs.gebaeude_wohnungs_register","attributes":{"gbauj":1900}}]}"#).unwrap();
        let rows = keyed(gwr["results"].as_array().cloned().unwrap(), "egid", "/attributes", &k);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].0, "302036340");
        assert_eq!(rows[0].1["gklas"], serde_json::json!(1122));
        let nsi: Value = serde_json::from_str(r#"{"type":"FeatureCollection","features":[{"type":"Feature","geometry":{"type":"Point","coordinates":[-83.019,40.049]},"properties":{"fd_id":1,"usastrucid":"9866162","num_story":2,"occtype":"RES3B-2SWB"}}]}"#).unwrap();
        let rows = keyed(nsi["features"].as_array().cloned().unwrap(), "usastrucid", "/properties", &k);
        assert_eq!((rows[0].0.as_str(), &rows[0].1["num_story"]), ("9866162", &serde_json::json!(2)));
    }

    /// SODA conditions quote keys (an apostrophe doubled) and a prefix match ORs starts_with
    #[test]
    fn soda_conditions() {
        let keys = vec!["0101".to_string(), "O'B".to_string()];
        assert_eq!(soda_where("in", "pin", &keys).unwrap(), "pin in ('0101','O''B')");
        assert_eq!(soda_where("prefix", "pin", &keys[..1]).unwrap(), "starts_with(pin,'0101')");
        assert!(soda_where("like", "pin", &keys).is_err());
    }
}
