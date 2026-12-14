//! Discovery beyond ArcGIS (SRC76): the layer holding a kind of object found in the Socrata
//! Discovery API (open-data portals of many cities), or among the collections of OGC API Features
//! services and the feature types of WFS services the manifest names (one manifest per service,
//! not per layer). A candidate qualifies by the words of its title (as the ArcGIS search's) and,
//! where the catalogue states one, by an extent holding the place; candidates are tried in order of
//! their words until one has features over the place, which are read as a `features` manifest with
//! this manifest's rules. Nothing here names a city or a country.

use anyhow::{Context, Result};
use map::proj::Proj;
use serde::Deserialize;
use serde_json::{json, Value};
use sources_core::manifest::Manifest;
use sources_core::net::{self, urlenc};
use sources_core::Got;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    /// polygon, line or point
    geometry: String,
    /// a title must hold one of these words, and none of `not_words` (lower case)
    words: Vec<String>,
    #[serde(default)]
    not_words: Vec<String>,
    #[serde(default)]
    socrata: Option<Socrata>,
    /// OGC API Features landing pages and WFS endpoints whose layers are searched
    #[serde(default)]
    services: Vec<Service>,
    /// candidates tried at most, best first
    max_candidates: usize,
    /// features per page and pages at most, as the `features` adapter reads them
    page: usize,
    max_pages: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Socrata {
    /// the Discovery API's catalogue endpoint
    url: String,
    /// search terms, each asked with the place's names (the reverse geocoder's, smallest first)
    terms: Vec<String>,
    /// results asked per search
    limit: usize,
    /// Socrata column types holding each geometry
    types: std::collections::BTreeMap<String, Vec<String>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Service {
    /// "ogc_api" or "wfs"
    protocol: String,
    url: String,
    /// for WFS: the version asked and the output format of GetFeature
    #[serde(default)]
    version: String,
    #[serde(default)]
    format: String,
}

/// a layer found: its title, the protocol the `features` adapter reads it by, its box query
struct Candidate {
    title: String,
    protocol: &'static str,
    url: String,
}

/// how many of the words a title holds (none of the not-words)
fn score(p: &Params, title: &str) -> usize {
    let t = title.to_lowercase();
    if p.not_words.iter().any(|w| t.contains(w.as_str())) {
        return 0;
    }
    p.words.iter().filter(|w| t.contains(w.as_str())).count()
}

fn socrata(p: &Params, s: &Socrata, names: &[String], dir: &std::path::Path) -> Result<Vec<Candidate>> {
    let Some(types) = s.types.get(&p.geometry) else { return Ok(vec![]) };
    let mut out = vec![];
    for term in &s.terms {
        for place in names.iter().take(1) {
            let url = format!("{}?only=dataset&limit={}&q={}", s.url, s.limit, urlenc(&format!("{term} {place}")));
            let (v, _) = net::cached_json(&dir.join(format!("socrata_{}.json", net::hash8(&url))), || net::get_json(&url))?;
            for r in v["results"].as_array().into_iter().flatten() {
                let res = &r["resource"];
                let (Some(id), Some(domain), Some(name)) = (res["id"].as_str(), r["metadata"]["domain"].as_str(), res["name"].as_str()) else { continue };
                let cols: Vec<(&str, &str)> = res["columns_field_name"].as_array().into_iter().flatten().zip(res["columns_datatype"].as_array().into_iter().flatten()).filter_map(|(f, t)| Some((f.as_str()?, t.as_str()?))).collect();
                let Some((col, _)) = cols.iter().find(|(_, t)| types.iter().any(|x| x == t)) else { continue };
                let poly = "POLYGON(({w}%20{s},{e}%20{s},{e}%20{n},{w}%20{n},{w}%20{s}))";
                out.push(Candidate { title: name.to_string(), protocol: "wfs", url: format!("https://{domain}/resource/{id}.geojson?$where=intersects({col},%27{poly}%27)&$order=:id&$limit={{count}}&$offset={{start}}") });
            }
        }
    }
    Ok(out)
}

fn ogc_api(sv: &Service, lat: f64, lon: f64, dir: &std::path::Path) -> Result<Vec<Candidate>> {
    let url = format!("{}/collections?f=json", sv.url.trim_end_matches('/'));
    let (v, _) = net::cached_json(&dir.join(format!("ogc_{}.json", net::hash8(&url))), || net::get_json(&url))?;
    let mut out = vec![];
    for c in v["collections"].as_array().into_iter().flatten() {
        let Some(id) = c["id"].as_str() else { continue };
        let holds = c["extent"]["spatial"]["bbox"].as_array().and_then(|b| b.first()).and_then(|b| b.as_array()).map(|b| b.iter().filter_map(Value::as_f64).collect::<Vec<_>>()).is_none_or(|b| b.len() < 4 || (b[0] <= lon && lon <= b[2] && b[1] <= lat && lat <= b[3]));
        if holds {
            let title = c["title"].as_str().unwrap_or(id).to_string();
            out.push(Candidate { title, protocol: "ogc_api", url: format!("{}/collections/{id}/items?bbox={{w}},{{s}},{{e}},{{n}}&limit={{count}}&f=json", sv.url.trim_end_matches('/')) });
        }
    }
    Ok(out)
}

/// the text of the first element named `name` (any namespace prefix) in `s`
fn element<'a>(s: &'a str, name: &str) -> Option<&'a str> {
    let mut rest = s;
    while let Some(i) = rest.find('<') {
        rest = &rest[i + 1..];
        let end = rest.find('>')?;
        let tag = rest[..end].split_whitespace().next().unwrap_or("");
        if tag.rsplit(':').next() == Some(name) && !tag.starts_with('/') {
            let body = &rest[end + 1..];
            return body.find("</").map(|j| body[..j].trim());
        }
    }
    None
}

fn wfs(sv: &Service, lat: f64, lon: f64, dir: &std::path::Path) -> Result<Vec<Candidate>> {
    let url = format!("{}?SERVICE=WFS&REQUEST=GetCapabilities&VERSION={}", sv.url, sv.version);
    let (b, _) = net::cached_bytes(&dir.join(format!("wfs_{}.xml", net::hash8(&url))), || net::get_opt_named(&url)?.with_context(|| format!("404 from {url}")))?;
    let text = String::from_utf8_lossy(&b);
    let mut out = vec![];
    for block in text.split("FeatureType>").filter(|b| element(b, "Name").is_some()) {
        let Some(name) = element(block, "Name") else { continue };
        let corner = |n: &str| element(block, n).map(|c| c.split_whitespace().filter_map(|x| x.parse::<f64>().ok()).collect::<Vec<_>>());
        let holds = match (corner("LowerCorner"), corner("UpperCorner")) {
            (Some(lo), Some(hi)) if lo.len() == 2 && hi.len() == 2 => lo[0] <= lon && lon <= hi[0] && lo[1] <= lat && lat <= hi[1],
            _ => true,
        };
        if holds {
            let title = element(block, "Title").unwrap_or(name).to_string();
            out.push(Candidate {
                title: format!("{title} {name}"),
                protocol: "wfs",
                url: format!("{}?SERVICE=WFS&VERSION={}&REQUEST=GetFeature&typeNames={}&outputFormat={}&srsName=urn:ogc:def:crs:EPSG::4326&bbox={{s}},{{w}},{{n}},{{e}},urn:ogc:def:crs:EPSG::4326&count={{count}}&startIndex={{start}}", sv.url, sv.version, urlenc(name), urlenc(&sv.format)),
            });
        }
    }
    Ok(out)
}

pub fn fetch(m: &Manifest, proj: &Proj, half: f64) -> Result<Got> {
    let p: Params = serde_json::from_value(m.params.clone()).with_context(|| format!("{} params", m.id))?;
    let (lat, lon) = proj.inv(geo::Coord { x: 0.0, y: 0.0 });
    let dir = net::cache_root().join(&m.id);
    let mut found: Vec<Candidate> = vec![];
    if let Some(s) = &p.socrata {
        let names = sources_core::geocode::place_names(lat, lon)?;
        found.extend(socrata(&p, s, &names, &dir)?);
    }
    for sv in &p.services {
        found.extend(match sv.protocol.as_str() {
            "ogc_api" => ogc_api(sv, lat, lon, &dir)?,
            "wfs" => wfs(sv, lat, lon, &dir)?,
            x => anyhow::bail!("{}: service protocol must be ogc_api or wfs, not {x}", m.id),
        });
    }
    let mut ranked: Vec<(usize, Candidate)> = found.into_iter().map(|c| (score(&p, &c.title), c)).filter(|(s, _)| *s > 0).collect();
    ranked.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.title.cmp(&b.1.title)));
    ranked.dedup_by(|a, b| a.1.url == b.1.url);
    let mut tried = vec![];
    for (_, c) in ranked.into_iter().take(p.max_candidates) {
        // the candidate read as a `features` manifest with this manifest's rules
        let mut fm = m.clone();
        fm.adapter = "features".into();
        fm.params = json!({"protocol": c.protocol, "url": c.url, "page": p.page, "max_pages": p.max_pages, "axis": "lonlat"});
        match crate::features::fetch(&fm, proj, half) {
            Ok(Got::Claims(cs, hit, note)) if !cs.is_empty() => return Ok(Got::Claims(cs, hit, format!("discovered {:?} ({}); {note}", c.title, c.url))),
            Ok(_) => tried.push(format!("{}: nothing here", c.title)),
            Err(e) => tried.push(format!("{}: {e:#}", c.title)),
        }
    }
    Ok(Got::Nothing(if tried.is_empty() { "no candidate layer's title holds the words".into() } else { format!("no candidate had features here: {}", tried.join("; ")) }))
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_wfs_feature_type_is_read_from_its_capabilities() {
        let b = "<wfs:FeatureType><wfs:Name>ns:fences</wfs:Name><wfs:Title>Fences</wfs:Title><ows:WGS84BoundingBox><ows:LowerCorner>4.0 50.0</ows:LowerCorner><ows:UpperCorner>6.0 52.0</ows:UpperCorner></ows:WGS84BoundingBox></wfs:FeatureType>";
        assert_eq!(super::element(b, "Name"), Some("ns:fences"));
        assert_eq!(super::element(b, "UpperCorner"), Some("6.0 52.0"));
    }
}
