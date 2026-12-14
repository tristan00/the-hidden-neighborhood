//! A JSON API answering a list of records around a point (species counts, count points): the
//! manifest's request, paged by a page number until a short page, the records at a JSON pointer,
//! each flattened to dotted field names and turned into claims by the manifest's rules. A record
//! is placed at its own coordinates when the manifest names their fields, else at the centre.
//! Services that answer by area rather than by box are reached through lookups first: each GETs a
//! URL at the point (or with an earlier lookup's value) and takes one value (an area's code, a
//! service's id for it), and the records are then kept to those inside the square.

use anyhow::{bail, Context, Result};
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
    /// the value's name in later URLs ({name})
    name: String,
    /// {lat} {lon} and earlier lookups' names
    url: String,
    /// JSON pointer to the value in the answer
    pointer: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    #[serde(default)]
    lookups: Vec<Lookup>,
    /// keep only records whose coordinates lie in the square
    #[serde(default)]
    in_box: bool,
    /// one page: {lat} {lon} {s} {w} {n} {e} (degrees), {radius} (the square's half-size in
    /// `radius_unit_m` metres), {page} (from 1)
    url: String,
    /// JSON pointer to the records in an answer
    records: String,
    /// records on a full page: a shorter page is the last
    per_page: usize,
    /// pages read at most; more is an error, not a silent cut
    max_pages: usize,
    /// fields holding a record's latitude and longitude (degrees)
    #[serde(default)]
    lat_field: Option<String>,
    #[serde(default)]
    lon_field: Option<String>,
    /// metres in the unit the service takes {radius} in (1 when it takes metres)
    #[serde(default = "one")]
    radius_unit_m: f64,
}

fn one() -> f64 {
    1.0
}

/// the lookups' values in order (name, value), each URL filled with the point and the values
/// before it; Err(why) when a service has no value for the point (nothing there, not a failure)
pub(crate) fn resolve(lookups: &[Lookup], lat: f64, lon: f64, dir: &std::path::Path) -> Result<std::result::Result<Vec<(String, String)>, String>> {
    let f = |x: f64| format!("{x:.5}");
    let mut found: Vec<(String, String)> = vec![];
    for l in lookups {
        let url = fill(&l.url.replace("{lat}", &f(lat)).replace("{lon}", &f(lon)), &found);
        let (v, _) = net::cached_json(&dir.join(format!("lookup_{}.json", net::hash8(&url))), || net::get_json_named(&url))?;
        match v.pointer(&l.pointer).and_then(|x| x.as_str().map(String::from).or_else(|| x.as_i64().map(|i| i.to_string()))) {
            Some(x) => found.push((l.name.clone(), x)),
            None => return Ok(Err(format!("no {} here ({} at {})", l.name, l.pointer, url))),
        }
    }
    Ok(Ok(found))
}

/// a URL with the lookups' values in place of their {names}
pub(crate) fn fill(url: &str, found: &[(String, String)]) -> String {
    let mut u = url.to_string();
    for (k, v) in found {
        u = u.replace(&format!("{{{k}}}"), &net::urlenc(v));
    }
    u
}

/// a record's fields (nested objects flattened to dotted names)
fn fields(r: &Value) -> BTreeMap<String, Value> {
    let mut f = BTreeMap::new();
    crate::features::flatten("", r, &mut f);
    f
}

/// the records over all pages
fn pages(p: &Params, first: &str, dir: &std::path::Path) -> Result<(Vec<Value>, bool)> {
    let mut all = vec![];
    let mut hit = true;
    for page in 1..=p.max_pages + 1 {
        if page > p.max_pages {
            bail!("more than {} pages of records", p.max_pages);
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
            // a record that should carry its place and does not is left out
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// a recorded iNaturalist species_counts page (mammals around Clintonville) becomes wildlife
    /// claims through the manifest's rules
    #[test]
    fn species_counts_page_becomes_claims() {
        let v: Value = serde_json::from_str(include_str!("../tests/data/inaturalist_species_counts.json")).unwrap();
        let m: Manifest = serde_json::from_value(serde_json::from_str::<Value>(include_str!("../../../sources/wildlife_inaturalist.json")).unwrap()).unwrap();
        let p: Params = serde_json::from_value(m.params.clone()).unwrap();
        let rs = v.pointer(&p.records).unwrap().as_array().unwrap();
        let got = m.apply(&fields(&rs[0]), "point");
        let (kind, a) = &got[0];
        assert_eq!(kind, "wildlife");
        assert_eq!(a["species"], json!("Odocoileus virginianus"));
        assert_eq!(a["common"], json!("White-tailed Deer"));
        assert_eq!(a["class"], json!("Mammalia"));
        assert_eq!(a["count"], json!(476));
    }
}
