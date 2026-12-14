//! Feature services that answer GeoJSON over a lon/lat box: OGC WFS 2.0 (paged by startIndex) and
//! OGC API Features (paged by the `next` link). Records become claims through the manifest's rules,
//! like OSM's. National registers (cadastres, building registers) publish this way.

use sources_core::Got;
use map::claims::{Claim, Geom};
use sources_core::manifest::Manifest;
use sources_core::net;
use map::proj::Proj;
use anyhow::{bail, Context, Result};
use geo::{Coord, LineString, MultiPolygon, Polygon};
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    /// "wfs" or "ogc_api"
    protocol: String,
    /// request for one page over the box: {s} {w} {n} {e} (degrees); for WFS also {count} {start}
    url: String,
    /// features per page (WFS)
    #[serde(default)]
    page: usize,
    /// pages read at most; more than that is an error, not a silent cut
    max_pages: usize,
    /// coordinate order of the answer's positions: "lonlat" or "latlon"
    axis: String,
    /// JSON pointer to the features in an answer (GeoJSON's /features unless a service nests them)
    #[serde(default = "features_pointer")]
    features: String,
}

fn features_pointer() -> String {
    "/features".into()
}

/// nested properties flattened to dotted names (a.b.c), as the rules name them
pub(crate) fn flatten(prefix: &str, v: &Value, out: &mut BTreeMap<String, Value>) {
    match v {
        Value::Object(o) => {
            for (k, x) in o {
                let key = if prefix.is_empty() { k.clone() } else { format!("{prefix}.{k}") };
                flatten(&key, x, out);
            }
        }
        _ => {
            out.insert(prefix.to_string(), v.clone());
        }
    }
}

/// every feature over one box, page by page, cached as one answer
fn fetch_box(p: &Params, (s, w, n, e): (f64, f64, f64, f64), cache: &std::path::Path) -> Result<(Value, bool)> {
    let first = p.url.replace("{s}", &s.to_string()).replace("{w}", &w.to_string()).replace("{n}", &n.to_string()).replace("{e}", &e.to_string()).replace("{count}", &p.page.to_string());
    net::cached_json(&cache.join(format!("{}.json", net::hash8(&first))), || {
        let mut feats: Vec<Value> = vec![];
        let mut next = Some(first.replace("{start}", "0"));
        let mut pages = 0;
        while let Some(u) = next.take() {
            pages += 1;
            if pages > p.max_pages {
                bail!("more than {} pages of features over the place", p.max_pages);
            }
            let j = net::get_json_named(&u)?;
            let got = j.pointer(&p.features).and_then(|f| f.as_array()).with_context(|| format!("no features in the answer to {u}: {}", net::excerpt(j.to_string().as_bytes())))?;
            let k = got.len();
            feats.extend(got.iter().cloned());
            next = match p.protocol.as_str() {
                "wfs" => (k == p.page && k > 0).then(|| first.replace("{start}", &feats.len().to_string())),
                "ogc_api" => j["links"].as_array().and_then(|ls| ls.iter().find(|l| l["rel"] == "next")).and_then(|l| l["href"].as_str()).map(String::from),
                x => bail!("protocol must be wfs or ogc_api, not {x}"),
            };
        }
        Ok(Value::Array(feats))
    })
}

pub fn fetch(m: &Manifest, proj: &Proj, half: f64) -> Result<Got> {
    let p: Params = serde_json::from_value(m.params.clone()).with_context(|| format!("{} params", m.id))?;
    let lonlat = match p.axis.as_str() {
        "lonlat" => true,
        "latlon" => false,
        a => bail!("{}: axis must be lonlat or latlon, not {a}", m.id),
    };
    // asked tile by tile when the manifest names a tile zoom (small answers, each cached once and
    // shared by neighbouring places; servers answer deep pages slowly), else over the box
    let bbox = proj.bbox(half);
    let boxes: Vec<(f64, f64, f64, f64)> = if m.tile_zoom > 0 {
        map::proj::tiles_covering(bbox, m.tile_zoom).into_iter().map(|(x, y)| map::proj::tile_bbox(x, y, m.tile_zoom)).collect()
    } else {
        vec![bbox]
    };
    let cache = net::cache_root().join(&m.id);
    let mut all: Vec<Value> = vec![];
    let mut seen = std::collections::BTreeSet::new();
    let mut hit = true;
    for b in boxes {
        let (got, h) = fetch_box(&p, b, &cache)?;
        hit &= h;
        for f in got.as_array().cloned().unwrap_or_default() {
            // a feature crossing tiles comes once per tile
            let id = f["id"].to_string();
            if f["id"].is_null() || seen.insert(id) {
                all.push(f);
            }
        }
    }
    let all = Value::Array(all);
    let fwd = |c: &Value| -> Option<Coord> {
        let (a, b) = (c.get(0)?.as_f64()?, c.get(1)?.as_f64()?);
        let (lon, lat) = if lonlat { (a, b) } else { (b, a) };
        Some(proj.fwd(lat, lon))
    };
    let ring = |r: &Value| -> LineString { LineString::new(r.as_array().map(|a| a.iter().filter_map(fwd).collect()).unwrap_or_default()) };
    let poly = |rs: &Value| -> Option<Polygon> {
        let rs = rs.as_array()?;
        Some(Polygon::new(ring(rs.first()?), rs[1..].iter().map(ring).collect()))
    };
    let mut claims = vec![];
    let feats = all.as_array().cloned().unwrap_or_default();
    for (i, f) in feats.iter().enumerate() {
        let g = &f["geometry"];
        let c = &g["coordinates"];
        let (gk, geoms): (&str, Vec<Geom>) = match g["type"].as_str() {
            Some("Point") => ("point", fwd(c).map(Geom::Point).into_iter().collect()),
            Some("MultiPoint") => ("point", c.as_array().map(|a| a.iter().filter_map(fwd).map(Geom::Point).collect()).unwrap_or_default()),
            Some("LineString") => ("line", vec![Geom::Line(c.as_array().map(|a| a.iter().filter_map(fwd).collect()).unwrap_or_default())]),
            Some("MultiLineString") => ("line", c.as_array().map(|ls| ls.iter().map(|l| Geom::Line(l.as_array().map(|a| a.iter().filter_map(fwd).collect()).unwrap_or_default())).collect()).unwrap_or_default()),
            Some("Polygon") => ("area", poly(c).map(|p| Geom::Area(MultiPolygon(vec![p]))).into_iter().collect()),
            Some("MultiPolygon") => ("area", vec![Geom::Area(MultiPolygon(c.as_array().map(|a| a.iter().filter_map(poly).collect()).unwrap_or_default()))]),
            _ => continue,
        };
        let mut fields = BTreeMap::new();
        flatten("", &f["properties"], &mut fields);
        let fid = f["id"].as_str().map(String::from).or_else(|| f["id"].as_i64().map(|x| x.to_string())).unwrap_or_else(|| format!("{i}"));
        for (kind, attrs) in m.apply(&fields, gk) {
            for (k, g) in geoms.iter().enumerate() {
                claims.push(Claim { source: m.id.clone(), unit: m.id.clone(), fid: if k == 0 { fid.clone() } else { format!("{fid}#{k}") }, kind: kind.clone(), geom: g.clone(), attrs: attrs.clone(), priority: m.priority, attrs_only: false });
            }
        }
    }
    let note = format!("{} features over the place", feats.len());
    if feats.is_empty() {
        return Ok(Got::Nothing(note));
    }
    Ok(Got::Claims(claims, hit, note))
}
