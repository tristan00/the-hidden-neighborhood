//! ArcGIS discovery: find the layer that holds a kind of object (parcels, fences, trees, buildings)
//! for any place by searching the ArcGIS Online catalogue, then read it by tile. Nothing here names
//! a city or a country: the manifest says what to search for and how to recognise a plausible layer.
//!
//! Failures are never narrowed silently: a candidate whose details or count cannot be read fails the
//! source, and so does a tile that cannot be fetched.

use sources_core::catalogue::{get_json, search_items, Refused, Search};
use sources_core::Got;
use map::claims::{Claim, Geom};
use map::gx::P;
use sources_core::lexicon::{self, Lex};
use sources_core::manifest::{operand, Manifest};
use sources_core::net::{self, urlenc};
use map::proj::{tile_bbox, tiles_covering, Proj};
use anyhow::{bail, Context, Result};
use geo::{Area, Contains, LineString, MultiPolygon, Polygon};
use sources_core::net::NetMap;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};


#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    kind: String,
    /// polygon, line or point
    geometry: String,
    /// the catalogue search; none when only pinned layers are read
    #[serde(default)]
    search: Option<Search>,
    /// layers an earlier harvest found, listed with the box each covers (an index file under
    /// sources/index/): those whose box holds the place are candidates besides the search's
    #[serde(default)]
    pinned: Option<PinnedRef>,
    layer_words: Vec<String>,
    /// a layer whose item title, layer name or URL holds one of these is another thing (planned
    /// sites, priorities, models of the kind): never a candidate
    #[serde(default)]
    layer_not_words: Vec<String>,
    /// exact field names that hold a personal word but are not about a person (a tree's common name)
    #[serde(default)]
    not_personal: Vec<String>,
    /// claim attribute -> candidate field names, in order of preference
    fields: BTreeMap<String, Vec<String>>,
    /// claim attribute -> words its field's values must contain (the field is chosen by its values)
    #[serde(default)]
    field_words: BTreeMap<String, Vec<String>>,
    /// a field is taken only when at least this share of values contain one of its words
    field_share: f64,
    /// claim attribute -> ordered [our value, [words]]; records matching none are dropped (the
    /// attribute says what the object is: a layer of "trees" holding stumps and planting sites)
    #[serde(default)]
    values: BTreeMap<String, Vec<(String, Vec<String>)>>,
    /// claim attribute -> word table (sources_core::lexicon): the publisher's words become the
    /// map's, a value stating nothing is dropped, an unlisted one is kept as `<attr>_unread`; the
    /// record is kept either way (an attribute describing the object, not saying what it is)
    #[serde(default)]
    words: BTreeMap<String, Lex>,
    /// attributes computed from other attributes of the record: attribute -> [operator, operand,
    /// operand] as in a manifest rule's `derive`, the operands naming attributes (or numbers);
    /// attributes whose name starts with `_` are working values, never emitted
    #[serde(default)]
    derive: BTreeMap<String, (String, Value, Value)>,
    /// claim attribute -> words; a record whose value starts with one is dropped ([] = drop when present)
    #[serde(default)]
    exclude: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    set: BTreeMap<String, Value>,
    /// claim attribute -> ordered [value, [words]]: a layer with no field for the attribute whose
    /// name holds a word states that value for each of its records (a layer named "Fences")
    #[serde(default)]
    layer_values: BTreeMap<String, Vec<(String, Vec<String>)>>,
    /// plausible median size: area m² (polygon), length m (line), nearest-neighbour spacing m (point)
    size: [f64; 2],
    min_features: usize,
    page_size: usize,
    max_split_depth: u32,
    /// fields with these words are never requested (owners, mailing addresses)
    personal_words: Vec<String>,
    /// other plausible layers add attributes to this layer's objects
    attrs_from_others: bool,
    /// a field with a coded-value domain gives the code's name from the layer's own definition
    /// (species codes whose names the layer holds)
    #[serde(default)]
    domains: bool,
}

/// an index of pinned layers, and which of its entries this manifest takes
#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
struct PinnedRef {
    /// path from the repository root
    file: String,
    /// only entries of this kind (an index may list several kinds); all when absent
    #[serde(default)]
    kind: Option<String>,
}

/// one pinned layer: its URL, title, the box [south, west, north, east] it covers, and claim
/// attribute -> field for the fields its publisher names (taken over the manifest's candidates)
#[derive(Deserialize, Clone, Debug)]
pub struct Pinned {
    pub url: String,
    pub title: String,
    pub bbox: [f64; 4],
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub fields: BTreeMap<String, String>,
    /// claim attribute -> word table for this layer's own words or codes (taken over the
    /// manifest's): a county's use codes and its residential rule, its wall words
    #[serde(default)]
    pub words: BTreeMap<String, Lex>,
}

fn pinned_list(r: &PinnedRef) -> Result<Vec<Pinned>> {
    let path = map::defs::root().join(&r.file);
    let all: Vec<Pinned> = serde_json::from_str(&std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?).with_context(|| format!("parsing {}", path.display()))?;
    Ok(all.into_iter().filter(|e| r.kind.as_ref().is_none_or(|k| e.kind.as_ref() == Some(k))).collect())
}

fn holds(b: &[f64; 4], lat: f64, lon: f64) -> bool {
    b[0] <= lat && lat <= b[2] && b[1] <= lon && lon <= b[3]
}

type Domains = BTreeMap<String, BTreeMap<String, String>>;

/// the coded-value domains of a layer's fields: field -> code -> name
fn coded_domains(l: &Layer, key: &str) -> Result<Domains> {
    let path = net::cache_root().join("discover").join(key).join("domains").join(format!("{}.json", net::hash8(&l.url)));
    let (v, _) = net::cached_json(&path, || {
        let v = get_json(&format!("{}?f=json", l.url)).with_context(|| format!("reading the domains of {}", l.url))?;
        let mut out = serde_json::Map::new();
        for f in v["fields"].as_array().map(|a| a.as_slice()).unwrap_or(&[]) {
            let Some(codes) = f["domain"]["codedValues"].as_array() else { continue };
            let m: serde_json::Map<String, Value> = codes.iter().filter_map(|c| Some((c["code"].to_string().trim_matches('"').to_string(), Value::String(c["name"].as_str()?.to_string())))).collect();
            if let Some(n) = f["name"].as_str() {
                out.insert(n.to_string(), Value::Object(m));
            }
        }
        Ok(Value::Object(out))
    })?;
    Ok(serde_json::from_value(v)?)
}

#[derive(Clone, Debug, serde::Serialize, Deserialize)]
struct Layer {
    url: String,
    name: String,
    fields: Vec<String>,
    oid: Option<String>,
    /// the fields a pinned entry names for attributes (they take precedence)
    #[serde(default)]
    pinned_fields: BTreeMap<String, String>,
    /// the word tables a pinned entry gives for its own values (they take precedence)
    #[serde(default)]
    pinned_words: BTreeMap<String, Lex>,
}

fn esri_geom(p: &Params) -> &'static str {
    match p.geometry.as_str() {
        "polygon" => "esriGeometryPolygon",
        "line" => "esriGeometryPolyline",
        _ => "esriGeometryPoint",
    }
}




fn is_layer_url(u: &str) -> bool {
    u.rsplit('/').next().is_some_and(|x| x.chars().all(|c| c.is_ascii_digit()))
}

/// candidate layer URLs: item URLs that are layers, or the layers of item services whose names match
fn candidates(p: &Params, items: &[Value], key: &str, dead: &mut Vec<String>) -> Result<Vec<(String, String)>> {
    let words: Vec<String> = p.layer_words.iter().map(|w| w.to_lowercase()).collect();
    let name_ok = |n: &str| {
        let n = n.to_lowercase();
        words.iter().any(|w| n.contains(w))
    };
    let got: Vec<Result<Vec<(String, String)>>> = items
        .net_map(|it| {
            let url = it["url"].as_str().unwrap_or("").to_string();
            let title = it["title"].as_str().unwrap_or("").to_string();
            if is_layer_url(&url) {
                return Ok(if name_ok(&title) { vec![(url, title)] } else { vec![] });
            }
            if !(url.contains("FeatureServer") || url.contains("MapServer")) {
                return Ok(vec![]);
            }
            let path = net::cache_root().join("discover").join(key).join("svc").join(format!("{}.json", net::hash8(&url)));
            let (v, _) = net::cached_json(&path, || get_json(&format!("{url}?f=json")).with_context(|| format!("listing service {url}")))?;
            let mut out = vec![];
            for l in v["layers"].as_array().cloned().unwrap_or_default() {
                let n = l["name"].as_str().unwrap_or("");
                if name_ok(n) || (name_ok(&title) && v["layers"].as_array().map(|a| a.len()) == Some(1)) {
                    out.push((format!("{url}/{}", l["id"]), format!("{title} / {n}")));
                }
            }
            Ok(out)
        });
    let mut all: Vec<(String, String)> = vec![];
    for g in got {
        match g {
            Ok(v) => all.extend(v),
            Err(e) => dead.push(format!("{e:#}")),
        }
    }
    let not: Vec<String> = p.layer_not_words.iter().map(|w| w.to_lowercase()).collect();
    all.retain(|(u, label)| {
        let text = format!("{u} {label}").to_lowercase();
        match not.iter().find(|w| text.contains(w.as_str())) {
            Some(w) => {
                dead.push(format!("{label} ({u}): its name says it is not this kind ('{w}')"));
                false
            }
            None => true,
        }
    });
    // the same layer over http and https is one layer
    let mut seen = BTreeSet::new();
    all.retain(|(u, _)| seen.insert(u.replace("http://", "https://")));
    Ok(all)
}

fn layer_info(p: &Params, url: &str, key: &str) -> Result<Option<Layer>> {
    let path = net::cache_root().join("discover").join(key).join("layer").join(format!("{}.json", net::hash8(url)));
    let (v, _) = net::cached_json(&path, || {
        let v = get_json(&format!("{url}?f=json")).with_context(|| format!("reading candidate layer {url}"))?;
        let fields: Vec<String> = v["fields"].as_array().map(|a| a.iter().filter_map(|f| f["name"].as_str().map(String::from)).collect()).unwrap_or_default();
        let oid = v["objectIdField"].as_str().map(String::from).or_else(|| v["fields"].as_array().and_then(|a| a.iter().find(|f| f["type"] == "esriFieldTypeOID")).and_then(|f| f["name"].as_str().map(String::from)));
        Ok(json!({"geometry": v["geometryType"], "name": v["name"], "fields": fields, "oid": oid}))
    })?;
    if v["geometry"].as_str() != Some(esri_geom(p)) {
        return Ok(None);
    }
    Ok(Some(Layer {
        url: url.to_string(),
        name: v["name"].as_str().unwrap_or("").to_string(),
        fields: v["fields"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default(),
        oid: v["oid"].as_str().map(String::from),
        pinned_fields: BTreeMap::new(),
        pinned_words: BTreeMap::new(),
    }))
}

fn env(b: (f64, f64, f64, f64)) -> String {
    format!("geometry={},{},{},{}&geometryType=esriGeometryEnvelope&inSR=4326&spatialRel=esriSpatialRelIntersects", b.1, b.0, b.3, b.2)
}

fn count(l: &Layer, b: (f64, f64, f64, f64), key: &str) -> Result<u64> {
    let url = format!("{}/query?where=1%3D1&{}&returnCountOnly=true&f=json", l.url, env(b));
    let path = net::cache_root().join("discover").join(key).join("count").join(format!("{}.json", net::hash8(&url)));
    let (v, _) = net::cached_json(&path, || match net::get_opt(&url)? {
        // a tile-only service has no query: it holds nothing we can read
        None => Ok(json!({"count": 0})),
        Some(b) => {
            let v: Value = serde_json::from_slice(&b).with_context(|| format!("count of {}: {}", l.url, net::excerpt(&b)))?;
            if v.get("error").is_some() {
                bail!("count of {}: {}", l.url, v["error"]);
            }
            Ok(v)
        }
    })?;
    Ok(v["count"].as_u64().unwrap_or(0))
}

fn personal(p: &Params, f: &str) -> bool {
    let u = f.to_uppercase();
    !p.not_personal.iter().any(|n| n.eq_ignore_ascii_case(f)) && p.personal_words.iter().any(|w| u.contains(w.as_str()))
}

/// every candidate field of every attribute that the layer has, plus its id
fn out_fields(p: &Params, l: &Layer) -> Vec<String> {
    let mut v: Vec<String> = p.fields.values().flatten().chain(l.pinned_fields.values()).filter_map(|c| l.fields.iter().find(|f| f.eq_ignore_ascii_case(c)).cloned()).filter(|f| !personal(p, f)).collect();
    if let Some(o) = &l.oid {
        v.push(o.clone());
    }
    v.sort();
    v.dedup();
    v
}

fn ring_pts(r: &Value, proj: &Proj) -> Vec<P> {
    r.as_array().map(|a| a.iter().map(|q| proj.fwd(q[1].as_f64().unwrap_or(0.0), q[0].as_f64().unwrap_or(0.0))).collect()).unwrap_or_default()
}

fn signed_area(r: &[P]) -> f64 {
    r.windows(2).map(|w| w[0].x * w[1].y - w[1].x * w[0].y).sum::<f64>() / 2.0
}

/// Esri JSON geometry -> geometries (polylines may give several)
fn esri_to_geoms(g: &Value, proj: &Proj) -> Vec<Geom> {
    if let Some(rings) = g["rings"].as_array() {
        // outer rings are clockwise in Esri JSON
        let mut polys: Vec<Polygon> = vec![];
        let mut holes = vec![];
        for r in rings {
            let pts = ring_pts(r, proj);
            if pts.len() < 4 {
                continue;
            }
            if signed_area(&pts) < 0.0 {
                polys.push(Polygon::new(LineString::new(pts), vec![]));
            } else {
                holes.push(pts);
            }
        }
        for h in holes {
            if let Some(p) = polys.iter_mut().find(|p| p.contains(&h[0])) {
                p.interiors_push(LineString::new(h));
            } else {
                polys.push(Polygon::new(LineString::new(h), vec![]));
            }
        }
        return if polys.is_empty() { vec![] } else { vec![Geom::Area(MultiPolygon(polys))] };
    }
    if let Some(paths) = g["paths"].as_array() {
        return paths.iter().map(|r| ring_pts(r, proj)).filter(|l| l.len() >= 2).map(Geom::Line).collect();
    }
    if let (Some(x), Some(y)) = (g["x"].as_f64(), g["y"].as_f64()) {
        return vec![Geom::Point(proj.fwd(y, x))];
    }
    vec![]
}

/// all features of a layer in a box, splitting the box when the server caps the answer
fn query_box(p: &Params, l: &Layer, b: (f64, f64, f64, f64), depth: u32, flds: &str) -> Result<Vec<Value>> {
    let url = format!("{}/query?where=1%3D1&{}&outFields={}&returnGeometry=true&outSR=4326&f=json&resultRecordCount={}", l.url, env(b), urlenc(flds), p.page_size);
    let v = get_json(&url)?;
    let feats = v["features"].as_array().cloned().unwrap_or_default();
    let capped = v["exceededTransferLimit"].as_bool().unwrap_or(false) || feats.len() >= p.page_size;
    if capped {
        if depth >= p.max_split_depth {
            bail!("{}: more features in a box than the server returns, even after {depth} splits", l.url);
        }
        let (s, w, n, e) = b;
        let (mlat, mlon) = ((s + n) / 2.0, (w + e) / 2.0);
        let mut all = vec![];
        for q in [(s, w, mlat, mlon), (s, mlon, mlat, e), (mlat, w, n, mlon), (mlat, mlon, n, e)] {
            all.extend(query_box(p, l, q, depth + 1, flds)?);
        }
        return Ok(all);
    }
    Ok(feats)
}

/// features of a layer over the place, read by tile and cached; deduplicated by id
fn features(m: &Manifest, p: &Params, l: &Layer, proj: &Proj, half: f64) -> Result<(Vec<(String, Value, Value)>, bool)> {
    let flds = out_fields(p, l);
    let flds_s = if flds.is_empty() { "*".to_string() } else { flds.join(",") };
    let tiles = tiles_covering(proj.bbox(half), m.tile_zoom);
    let dir = net::cache_root().join(&m.id).join(net::hash8(&l.url));
    let got: Vec<Result<(Vec<Value>, bool)>> = tiles
        .net_map(|&(x, y)| {
            let path = dir.join(format!("{}_{}_{}_{}.json", m.tile_zoom, x, y, net::hash8(&flds_s)));
            let (v, hit) = net::cached_json(&path, || Ok(Value::Array(query_box(p, l, tile_bbox(x, y, m.tile_zoom), 0, &flds_s).with_context(|| format!("tile {x},{y} of {}", l.url))?)))?;
            Ok((v.as_array().cloned().unwrap_or_default(), hit))
        });
    let mut out = vec![];
    let mut seen = BTreeSet::new();
    let mut all_hit = true;
    for g in got {
        let (feats, hit) = g?;
        all_hit &= hit;
        for f in feats {
            let attrs = f["attributes"].clone();
            let id = match l.oid.as_ref().and_then(|o| attrs.get(o)) {
                Some(v) if !v.is_null() => v.to_string(),
                _ => format!("g{}", net::hash8(&f["geometry"].to_string())),
            };
            if seen.insert(id.clone()) {
                out.push((id, attrs, f["geometry"].clone()));
            }
        }
    }
    Ok((out, all_hit))
}

/// for each attribute, the layer field that carries it: the first candidate present, or, when the
/// attribute has words, the candidate whose values contain them most often
fn choose_fields(p: &Params, l: &Layer, feats: &[(String, Value, Value)]) -> BTreeMap<String, String> {
    let mut out: BTreeMap<String, String> = l.pinned_fields.iter().filter_map(|(a, f)| Some((a.clone(), l.fields.iter().find(|x| x.eq_ignore_ascii_case(f))?.clone()))).collect();
    for (attr, cands) in &p.fields {
        if out.contains_key(attr) {
            continue;
        }
        let present: Vec<String> = cands.iter().filter_map(|c| l.fields.iter().find(|f| f.eq_ignore_ascii_case(c)).cloned()).filter(|f| !personal(p, f)).collect();
        match p.field_words.get(attr) {
            None => {
                if let Some(f) = present.first() {
                    out.insert(attr.clone(), f.clone());
                }
            }
            Some(words) => {
                let share = |f: &str| {
                    let vals: Vec<String> = feats.iter().filter_map(|x| x.1.get(f)).filter(|v| !v.is_null()).map(|v| v.to_string().to_uppercase()).collect();
                    let k = vals.iter().filter(|v| words.iter().any(|w| v.contains(&w.to_uppercase()))).count();
                    if vals.is_empty() {
                        0.0
                    } else {
                        k as f64 / vals.len() as f64
                    }
                };
                let best = present.iter().map(|f| (share(f), f)).filter(|(s, _)| *s >= p.field_share).max_by(|a, b| a.0.total_cmp(&b.0));
                if let Some((_, f)) = best {
                    out.insert(attr.clone(), f.clone());
                }
            }
        }
    }
    out
}

fn claims_of(m: &Manifest, p: &Params, l: &Layer, feats: &[(String, Value, Value)], proj: &Proj, attrs_only: bool, dom: &Domains) -> Result<Vec<Claim>> {
    let fmap = choose_fields(p, l, feats);
    let mut words = lexicon::tables(&p.words)?;
    words.extend(lexicon::tables(&l.pinned_words)?);
    let mut out = vec![];
    'f: for (id, attrs, geom) in feats {
        let mut a: BTreeMap<String, Value> = p.set.clone();
        for (attr, field) in &fmap {
            if let Some(v) = attrs.get(field).filter(|v| !v.is_null()) {
                let named = dom.get(field).and_then(|d| d.get(v.to_string().trim_matches('"'))).map(|n| Value::String(n.clone()));
                let v = named.as_ref().unwrap_or(v);
                let v = match v {
                    Value::String(s) if s.trim().is_empty() => continue,
                    Value::String(s) => Value::String(s.trim().to_string()),
                    v => v.clone(),
                };
                a.insert(attr.clone(), v);
            }
        }
        for (attr, map) in &p.layer_values {
            let name = l.name.to_uppercase();
            if let Some((ours, _)) = map.iter().find(|(_, ws)| !a.contains_key(attr) && ws.iter().any(|w| name.contains(&w.to_uppercase()))) {
                a.insert(attr.clone(), Value::String(ours.clone()));
            }
        }
        for (attr, map) in &p.values {
            let Some(v) = a.get(attr) else { continue 'f };
            let s = v.to_string().trim_matches('"').to_uppercase();
            match map.iter().find(|(_, ws)| ws.iter().any(|w| s.contains(&w.to_uppercase()))) {
                Some((ours, _)) => {
                    a.insert(attr.clone(), Value::String(ours.clone()));
                }
                None => continue 'f,
            }
        }
        for (attr, (op, x, y)) in &p.derive {
            let v = match (operand(&a, x), operand(&a, y), op.as_str()) {
                (Some(p), Some(q), "-") => Some(p - q),
                (Some(p), Some(q), "*") => Some(p * q),
                _ => None,
            };
            if let Some(v) = v {
                a.insert(attr.clone(), Value::from(v));
            }
        }
        lexicon::translate(&mut a, &words);
        a.retain(|k, _| !k.starts_with('_'));
        for (attr, words) in &p.exclude {
            if let Some(v) = a.get(attr) {
                let s = v.to_string().trim_matches('"').to_uppercase();
                if words.is_empty() || words.iter().any(|w| s.split(|c: char| !c.is_alphanumeric()).any(|t| t.starts_with(&w.to_uppercase()))) {
                    continue 'f;
                }
            }
        }
        for (k, g) in esri_to_geoms(geom, proj).into_iter().enumerate() {
            let fid = if k == 0 { id.clone() } else { format!("{id}#{k}") };
            out.push(Claim { source: m.id.clone(), unit: format!("{}|{}", m.id, l.url), fid, kind: p.kind.clone(), geom: g, attrs: a.clone(), priority: m.priority, attrs_only });
        }
    }
    Ok(out)
}

fn dead_note(dead: &[String]) -> String {
    if dead.is_empty() {
        String::new()
    } else {
        format!("{} candidate(s) passed over or unreachable: {}", dead.len(), dead.iter().map(|d| d.lines().next().unwrap_or("")).collect::<Vec<_>>().join(" | "))
    }
}

fn median_size(p: &Params, cs: &[Claim]) -> f64 {
    let mut v: Vec<f64> = match p.geometry.as_str() {
        "polygon" => cs.iter().filter_map(|c| c.area().map(|a| a.unsigned_area())).collect(),
        "line" => cs.iter().filter_map(|c| c.line().map(|l| map::gx::length(l))).collect(),
        _ => {
            // records at one spot (several signs on one post) are one place: spacing between places
            let mut pts: Vec<P> = cs.iter().filter_map(|c| c.point()).collect();
            pts.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
            pts.dedup_by(|a, b| map::gx::dist(*a, *b) < 1e-6);
            pts.iter().enumerate().map(|(i, a)| pts.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, b)| map::gx::dist(*a, *b)).fold(f64::INFINITY, f64::min)).filter(|d| d.is_finite()).collect()
        }
    };
    v.sort_by(|a, b| a.total_cmp(b));
    if v.is_empty() {
        0.0
    } else {
        v[v.len() / 2]
    }
}

/// whether a layer can ever supply an attribute for every key required by `p.values`
fn can_satisfy_values(p: &Params, l: &Layer) -> bool {
    let name = l.name.to_uppercase();
    p.values.keys().all(|attr| {
        p.set.contains_key(attr)
            || p.layer_values.get(attr).is_some_and(|m| m.iter().any(|(_, ws)| ws.iter().any(|w| name.contains(&w.to_uppercase()))))
            || l.pinned_fields.get(attr).is_some_and(|f| l.fields.iter().any(|x| x.eq_ignore_ascii_case(f)))
            || p.fields.get(attr).is_some_and(|cands| cands.iter().any(|c| l.fields.iter().any(|f| f.eq_ignore_ascii_case(c) && !personal(p, f))))
    })
}

pub fn fetch(m: &Manifest, proj: &Proj, half: f64) -> Result<Got> {
    let p: Params = serde_json::from_value(m.params.clone()).with_context(|| format!("{} params", m.id))?;
    let bbox = proj.bbox(half);
    // discovery (search, candidates, counts) is done once per place and cached with its findings
    // the search's place names are part of what was searched
    let places = sources_core::geocode::place_names(proj.lat0, proj.lon0)?;
    // an edited index (a layer added, a field map corrected) is a new discovery
    let pinned_text = match &p.pinned {
        Some(r) => std::fs::read_to_string(map::defs::root().join(&r.file)).unwrap_or_default(),
        None => String::new(),
    };
    let rank_path = net::cache_root().join("discover").join(&m.id).join(format!("rank_{:.4}_{:.4}_{:.0}_{}.json", proj.lat0, proj.lon0, half, net::hash8(&format!("{}{:?}{pinned_text}", serde_json::to_string(&m.params)?, places))));
    let (rk, _) = net::cached_json_index(&rank_path, || {
        let items = match &p.search {
            Some(s) => search_items(s, proj.lat0, proj.lon0, &m.id)?,
            None => vec![],
        };
        // candidates a publisher has taken down or that do not answer are listed in the ledger, not fatal
        let mut dead = vec![];
        let mut cands = candidates(&p, &items, &m.id, &mut dead)?;
        let pins: Vec<Pinned> = match &p.pinned {
            Some(r) => pinned_list(r)?.into_iter().filter(|e| holds(&e.bbox, proj.lat0, proj.lon0)).collect(),
            None => vec![],
        };
        for e in &pins {
            if !cands.iter().any(|(u, _)| u.replace("http://", "https://") == e.url.replace("http://", "https://")) {
                cands.push((e.url.clone(), e.title.clone()));
            }
        }
        let infos: Vec<Result<Option<Layer>>> = cands.net_map(|(u, _)| layer_info(&p, u, &m.id));
        let mut layers = vec![];
        for i in infos {
            match i {
                Ok(Some(mut l)) => {
                    if let Some(e) = pins.iter().find(|e| e.url == l.url) {
                        l.pinned_fields = e.fields.clone();
                        l.pinned_words = e.words.clone();
                    }
                    layers.push(l)
                }
                Ok(None) => {}
                Err(e) => dead.push(format!("{e:#}")),
            }
        }
        let layers: Vec<Layer> = layers.into_iter().filter(|l| can_satisfy_values(&p, l)).collect();
        let counts: Vec<Result<u64>> = layers.net_map(|l| count(l, bbox, &m.id));
        let mut ranked: Vec<(u64, Layer)> = vec![];
        for (l, c) in layers.into_iter().zip(counts) {
            match c {
                Ok(c) if c > 0 => ranked.push((c, l)),
                Ok(_) => {}
                Err(e) => dead.push(format!("{e:#}")),
            }
        }
        // the fullest layer first
        ranked.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.url.cmp(&b.1.url)));
        Ok(json!({"items": items.len(), "ranked": ranked, "dead": dead}))
    })?;
    let ranked: Vec<(u64, Layer)> = serde_json::from_value(rk["ranked"].clone())?;
    let dead: Vec<String> = serde_json::from_value(rk["dead"].clone())?;
    let n_items = rk["items"].as_u64().unwrap_or(0);
    let mut chosen: Option<(Layer, Vec<(String, Value, Value)>, Vec<Claim>, bool)> = None;
    let mut rejected = vec![];
    for (c, l) in &ranked {
        if !can_satisfy_values(&p, l) {
            rejected.push(format!("{} (no field for required values)", l.name));
            continue;
        }
        // a layer whose server refuses to return its features here is a dead candidate, like one
        // whose details cannot be read; a network failure still fails the source
        let (feats, hit) = match features(m, &p, l, proj, half) {
            Ok(f) => f,
            Err(e) if e.chain().any(|x| x.downcast_ref::<Refused>().is_some()) => {
                rejected.push(format!("{} (its server refuses feature queries here: {e:#})", l.name));
                continue;
            }
            Err(e) => return Err(e),
        };
        let dom = if p.domains { coded_domains(l, &m.id)? } else { Domains::new() };
        let cs = claims_of(m, &p, l, &feats, proj, false, &dom)?;
        let size = median_size(&p, &cs);
        if cs.len() >= p.min_features && size >= p.size[0] && size <= p.size[1] {
            chosen = Some((l.clone(), feats, cs, hit));
            break;
        }
        rejected.push(format!("{} ({} features, {} usable, median size {size:.1})", l.name, c, cs.len()));
    }
    let Some((layer, feats, mut claims, hit)) = chosen else {
        return Ok(Got::Nothing(format!("searched {} catalogue items, {} candidate layers with features here; none plausible: {}. {}", n_items, ranked.len(), rejected.join("; "), dead_note(&dead))));
    };
    if p.attrs_from_others {
        let own = choose_fields(&p, &layer, &feats);
        for (_, l) in ranked.iter().filter(|(_, l)| l.url != layer.url) {
            // only a layer that carries an attribute the chosen one lacks is read
            let adds = p.fields.iter().any(|(a, cands)| !own.contains_key(a) && cands.iter().any(|c| l.fields.iter().any(|f| f.eq_ignore_ascii_case(c))));
            if !adds {
                continue;
            }
            let feats = match features(m, &p, l, proj, half) {
                Ok((f, _)) => f,
                Err(e) if e.chain().any(|x| x.downcast_ref::<Refused>().is_some()) => {
                    rejected.push(format!("{} (attributes not read: its server refuses feature queries here: {e:#})", l.name));
                    continue;
                }
                Err(e) => return Err(e),
            };
            let dom = if p.domains { coded_domains(l, &m.id)? } else { Domains::new() };
            let cs = claims_of(m, &p, l, &feats, proj, true, &dom)?;
            claims.extend(cs.into_iter().filter(|c| c.attrs.keys().any(|k| !p.set.contains_key(k))));
        }
    }
    let refused = if rejected.is_empty() { String::new() } else { format!(" Passed over: {}.", rejected.join("; ")) };
    Ok(Got::Claims(claims, hit, format!("layer {} ({}).{refused} {}", layer.name, layer.url, dead_note(&dead))))
}

/// Each pinned layer of a manifest asked at the centre of its own box: whether it still answers
/// there and how many features it holds within `half` metres (every layer an earlier harvest
/// found is checked inside its own coverage). (url, outcome, count, note) per entry.
pub fn check_pinned(m: &Manifest, half: f64) -> Result<Vec<(String, &'static str, u64, String)>> {
    let p: Params = serde_json::from_value(m.params.clone()).with_context(|| format!("{} params", m.id))?;
    let Some(r) = &p.pinned else { anyhow::bail!("{}: no pinned layers", m.id) };
    let list = pinned_list(r)?;
    Ok(list
        .net_map(|e| {
            let (lat, lon) = ((e.bbox[0] + e.bbox[2]) / 2.0, (e.bbox[1] + e.bbox[3]) / 2.0);
            let bx = Proj::new(lat, lon).bbox(half);
            match layer_info(&p, &e.url, &m.id).and_then(|l| l.map(|l| count(&l, bx, &m.id)).transpose()) {
                Ok(Some(n)) if n > 0 => (e.url.clone(), "answered", n, e.title.clone()),
                Ok(Some(_)) => (e.url.clone(), "nothing", 0, format!("{}: no features within {half} m of its box centre", e.title)),
                Ok(None) => (e.url.clone(), "failed", 0, format!("{}: not a {} layer", e.title, p.geometry)),
                Err(err) => (e.url.clone(), "failed", 0, format!("{}: {}", e.title, format!("{err:#}").replace(['\t', '\n'], " "))),
            }
        }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_layer(name: &str, fields: &[&str]) -> Layer {
        Layer {
            url: "https://example.invalid/0".into(),
            name: name.into(),
            fields: fields.iter().map(|s| (*s).into()).collect(),
            oid: Some("OBJECTID".into()),
            pinned_fields: BTreeMap::new(),
            pinned_words: BTreeMap::new(),
        }
    }

    #[test]
    fn hardscape_rejects_untyped_impervious_layer() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let m: Manifest = serde_json::from_str(&std::fs::read_to_string(root.join("sources/hardscape_arcgis.json")).unwrap()).unwrap();
        let p: Params = serde_json::from_value(m.params.clone()).unwrap();
        // A statewide impervious layer whose only matching candidate field is blocked or absent
        let untyped = test_layer("Impervious Surface (2015)", &["OBJECTID", "ClassName", "IS_yn"]);
        assert!(!can_satisfy_values(&p, &untyped));
        // A true planimetric layer carrying SUBTYPE qualifies
        let typed = test_layer("Planimetric Impervious", &["OBJECTID", "SUBTYPE"]);
        assert!(can_satisfy_values(&p, &typed));
        // claims_of drops features missing a required `values` attribute
        let geom = json!({"rings": [[[-75.02, 39.48], [-75.019, 39.48], [-75.019, 39.481], [-75.02, 39.481], [-75.02, 39.48]]]});
        let feats = vec![("1".into(), json!({"OBJECTID": 1}), geom.clone())];
        let proj = Proj::new(39.48, -75.02);
        let cs = claims_of(&m, &p, &untyped, &feats, &proj, false, &Domains::new()).unwrap();
        assert!(cs.is_empty());
        // and keeps features whose SUBTYPE matches `values`
        let feats_ok = vec![
            ("1".into(), json!({"OBJECTID": 1, "SUBTYPE": "Patio"}), geom.clone()),
            ("2".into(), json!({"OBJECTID": 2, "SUBTYPE": "Building"}), geom),
        ];
        let cs_ok = claims_of(&m, &p, &typed, &feats_ok, &proj, false, &Domains::new()).unwrap();
        assert_eq!(cs_ok.len(), 1);
        assert_eq!(cs_ok[0].s("class"), Some("patio"));
    }

    #[test]
    fn curbs_keeps_normal_curbs_and_maps_ramps() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let m: Manifest = serde_json::from_str(&std::fs::read_to_string(root.join("sources/curbs_arcgis.json")).unwrap()).unwrap();
        let p: Params = serde_json::from_value(m.params.clone()).unwrap();
        let layer = test_layer("Curbs", &["OBJECTID", "SUBTYPE"]);
        assert!(can_satisfy_values(&p, &layer));
        let geom = json!({"paths": [[[-75.02, 39.48], [-75.019, 39.48]]]});
        let feats = vec![
            ("1".into(), json!({"OBJECTID": 1, "SUBTYPE": "CURB"}), geom.clone()),
            ("2".into(), json!({"OBJECTID": 2, "SUBTYPE": "CURB RAMP"}), geom),
        ];
        let proj = Proj::new(39.48, -75.02);
        let cs = claims_of(&m, &p, &layer, &feats, &proj, false, &Domains::new()).unwrap();
        assert_eq!(cs.len(), 2);
        assert_eq!(cs[0].s("type"), Some("kerb"));
        assert_eq!(cs[1].s("kerb"), Some("lowered"));
    }
}
