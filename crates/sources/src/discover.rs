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
    geometry: String,
    words: Vec<String>,
    #[serde(default)]
    not_words: Vec<String>,
    #[serde(default)]
    socrata: Option<Socrata>,
    #[serde(default)]
    services: Vec<Service>,
    max_candidates: usize,
    page: usize,
    max_pages: usize,
    #[serde(default)]
    min_features: Option<usize>,
    #[serde(default)]
    size: Option<[f64; 2]>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Socrata {
    url: String,
    terms: Vec<String>,
    limit: usize,
    types: std::collections::BTreeMap<String, Vec<String>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Service {
    protocol: String,
    url: String,
    #[serde(default)]
    version: String,
    #[serde(default)]
    format: String,
}

struct Candidate {
    title: String,
    protocol: &'static str,
    url: String,
}

fn score(p: &Params, title: &str) -> usize {
    if net::blocked_layer(&[title], &p.not_words).is_some() {
        return 0;
    }
    p.words.iter().filter(|w| net::matching_word(&[title], std::slice::from_ref(w)).is_some()).count()
}

fn sane_claims(p: &Params, cs: &mut Vec<map::claims::Claim>) -> bool {
    use geo::Area;
    cs.retain(|c| match &c.geom {
        map::claims::Geom::Area(mp) => mp.0.iter().any(|poly| poly.unsigned_area() > 0.01),
        map::claims::Geom::Line(pts) => pts.len() >= 2 && map::gx::length(pts) > 0.01,
        map::claims::Geom::Point(pt) => pt.x.is_finite() && pt.y.is_finite(),
    });
    if cs.len() < p.min_features.unwrap_or(1) {
        return false;
    }
    let Some([lo, hi]) = p.size else { return true };
    let mut vals: Vec<f64> = match p.geometry.as_str() {
        "polygon" => cs.iter().filter_map(|c| c.area().map(|a| a.unsigned_area())).collect(),
        "line" => cs.iter().filter_map(|c| c.line().map(|pts| map::gx::length(pts))).collect(),
        _ => return true,
    };
    vals.sort_by(f64::total_cmp);
    !vals.is_empty() && (lo..=hi).contains(&vals[vals.len() / 2])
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
    let mut tried = vec![];
    if let Some(s) = &p.socrata {
        let names = sources_core::geocode::place_names(lat, lon).unwrap_or_default();
        if !names.is_empty() {
            match socrata(&p, s, &names, &dir) {
                Ok(v) => found.extend(v),
                Err(e) => tried.push(format!("socrata: {e:#}")),
            }
        }
    }
    for sv in &p.services {
        let got = match sv.protocol.as_str() {
            "ogc_api" => ogc_api(sv, lat, lon, &dir),
            "wfs" => wfs(sv, lat, lon, &dir),
            x => anyhow::bail!("{}: service protocol must be ogc_api or wfs, not {x}", m.id),
        };
        match got {
            Ok(v) => found.extend(v),
            Err(e) => tried.push(format!("{}: {e:#}", sv.url)),
        }
    }
    let mut ranked: Vec<(usize, Candidate)> = found.into_iter().map(|c| (score(&p, &c.title), c)).filter(|(s, _)| *s > 0).collect();
    ranked.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.title.cmp(&b.1.title)));
    ranked.dedup_by(|a, b| a.1.url == b.1.url);
    for (_, c) in ranked.into_iter().take(p.max_candidates) {
        let mut fm = m.clone();
        fm.adapter = "features".into();
        fm.params = json!({"protocol": c.protocol, "url": c.url, "page": p.page, "max_pages": p.max_pages, "axis": "lonlat"});
        match crate::features::fetch(&fm, proj, half) {
            Ok(Got::Claims(mut cs, hit, note)) => {
                if sane_claims(&p, &mut cs) {
                    return Ok(Got::Claims(cs, hit, format!("discovered {:?} ({}); {note}", c.title, c.url)));
                }
                tried.push(format!("{}: implausible geometry or too few features", c.title));
            }
            Ok(_) => tried.push(format!("{}: nothing here", c.title)),
            Err(e) => tried.push(format!("{}: {e:#}", c.title)),
        }
    }
    Ok(Got::Nothing(if tried.is_empty() { "no candidate layer's title holds the words".into() } else { format!("no candidate had features here: {}", tried.join("; ")) }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discovery_scores_with_word_boundaries_and_rejects_deprecated_names() {
        let p = Params {
            geometry: "line".into(),
            words: vec!["fence".into()],
            not_words: vec!["permit".into(), "fencing".into()],
            socrata: None,
            services: vec![],
            max_candidates: 5,
            page: 100,
            max_pages: 1,
            min_features: Some(2),
            size: Some([1.0, 200.0]),
        };
        assert_eq!(score(&p, "City Fences"), 1);
        assert_eq!(score(&p, "Fence Permits"), 0);
        assert_eq!(score(&p, "[Superseded] City Fences"), 0);
        assert_eq!(score(&p, "Dispensary Fence"), 0);
        assert_eq!(score(&p, "Fencing Venues"), 0);
    }

    #[test]
    fn all_discover_manifests_parse_params() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let ms = sources_core::manifest::load_all(&root.join("sources")).unwrap();
        for m in ms.into_iter().filter(|m| m.adapter == "discover") {
            let p: Params = serde_json::from_value(m.params.clone()).unwrap_or_else(|e| panic!("{} params: {e}", m.id));
            assert!(!p.words.is_empty(), "{}: empty words", m.id);
        }
    }
}
