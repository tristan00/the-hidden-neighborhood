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
    geometry: String,
    #[serde(default)]
    search: Option<Search>,
    #[serde(default)]
    pinned: Option<PinnedRef>,
    layer_words: Vec<String>,
    #[serde(default)]
    layer_not_words: Vec<String>,
    #[serde(default)]
    field_not_words: Vec<String>,
    #[serde(default)]
    not_personal: Vec<String>,
    fields: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    field_words: BTreeMap<String, Vec<String>>,
    field_share: f64,
    #[serde(default)]
    values: BTreeMap<String, Vec<(String, Vec<String>)>>,
    #[serde(default)]
    words: BTreeMap<String, Lex>,
    #[serde(default)]
    derive: BTreeMap<String, (String, Value, Value)>,
    #[serde(default)]
    exclude: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    set: BTreeMap<String, Value>,
    #[serde(default)]
    layer_values: BTreeMap<String, Vec<(String, Vec<String>)>>,
    size: [f64; 2],
    min_features: usize,
    page_size: usize,
    max_split_depth: u32,
    personal_words: Vec<String>,
    attrs_from_others: bool,
    #[serde(default)]
    domains: bool,
}

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
struct PinnedRef {
    file: String,
    #[serde(default)]
    kind: Option<String>,
}

#[derive(Deserialize, Clone, Debug)]
pub struct Pinned {
    pub url: String,
    pub title: String,
    pub bbox: [f64; 4],
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub fields: BTreeMap<String, String>,
    #[serde(default)]
    pub words: BTreeMap<String, Lex>,
}

fn pinned_raw(r: &PinnedRef) -> Result<String> {
    let path = map::defs::root().join(&r.file);
    std::fs::read_to_string(&path).with_context(|| format!("reading the pinned layer list {}", path.display()))
}

fn pinned_list(r: &PinnedRef) -> Result<Vec<Pinned>> {
    let path = map::defs::root().join(&r.file);
    let all: Vec<Pinned> = serde_json::from_str(&pinned_raw(r)?).with_context(|| format!("parsing {}", path.display()))?;
    Ok(all.into_iter().filter(|e| r.kind.as_ref().is_none_or(|k| e.kind.as_ref() == Some(k))).collect())
}

fn holds(b: &[f64; 4], lat: f64, lon: f64) -> bool {
    b[0] <= lat && lat <= b[2] && b[1] <= lon && lon <= b[3]
}

type Domains = BTreeMap<String, BTreeMap<String, String>>;

fn shared_path(kind: &str, url: &str) -> std::path::PathBuf {
    net::cache_root().join("discover").join("arcgis").join(kind).join(format!("{}.json", net::hash8(url)))
}

fn shared_json(path: &std::path::Path, make: impl FnOnce() -> Result<Value>) -> Result<(Value, bool)> {
    static FAILED: std::sync::Mutex<BTreeMap<std::path::PathBuf, String>> = std::sync::Mutex::new(BTreeMap::new());
    net::cached_json(path, || {
        let known = FAILED.lock().unwrap_or_else(|e| e.into_inner()).get(path).cloned();
        if let Some(why) = known {
            bail!("{why}");
        }
        make().inspect_err(|e| {
            FAILED.lock().unwrap_or_else(|x| x.into_inner()).insert(path.to_path_buf(), format!("{e:#}"));
        })
    })
}

fn coded_domains(l: &Layer) -> Result<Domains> {
    let (v, _) = shared_json(&shared_path("domains", &l.url), || {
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
    #[serde(default)]
    pinned_fields: BTreeMap<String, String>,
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

fn candidates(p: &Params, items: &[Value], dead: &mut Vec<String>) -> Result<Vec<(String, String)>> {
    let name_ok = |n: &str| !p.layer_words.is_empty() && net::matching_word(&[n], &p.layer_words).is_some();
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
            let (v, _) = shared_json(&shared_path("svc", &url), || get_json(&format!("{url}?f=json")).with_context(|| format!("listing service {url}")))?;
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
    all.retain(|(u, label)| match net::blocked_layer(&[u, label], &p.layer_not_words) {
        Some(w) => {
            dead.push(format!("{label} ({u}): its name says it is not this kind ('{w}')"));
            false
        }
        None => true,
    });
    let mut seen = BTreeSet::new();
    all.retain(|(u, _)| seen.insert(u.replace("http://", "https://")));
    Ok(all)
}

fn layer_blocked_reason(p: &Params, l: &Layer) -> Option<String> {
    if let Some(w) = net::blocked_layer(&[&l.url, &l.name], &p.layer_not_words) {
        return Some(format!("blocked layer word '{w}'"));
    }
    if !p.field_not_words.is_empty() {
        let field_refs: Vec<&str> = l.fields.iter().map(String::as_str).collect();
        if let Some(w) = net::matching_word(&field_refs, &p.field_not_words) {
            return Some(format!("blocked field word '{w}'"));
        }
    }
    None
}

fn layer_info(p: &Params, url: &str) -> Result<Option<Layer>> {
    let (v, _) = shared_json(&shared_path("layer", url), || {
        let v = get_json(&format!("{url}?f=json")).with_context(|| format!("reading candidate layer {url}"))?;
        let fields: Vec<String> = v["fields"].as_array().map(|a| a.iter().filter_map(|f| f["name"].as_str().map(String::from)).collect()).unwrap_or_default();
        let oid = v["objectIdField"].as_str().map(String::from).or_else(|| v["fields"].as_array().and_then(|a| a.iter().find(|f| f["type"] == "esriFieldTypeOID")).and_then(|f| f["name"].as_str().map(String::from)));
        Ok(json!({"geometry": v["geometryType"], "name": v["name"], "fields": fields, "oid": oid}))
    })?;
    if v["geometry"].as_str() != Some(esri_geom(p)) {
        return Ok(None);
    }
    let layer = Layer {
        url: url.to_string(),
        name: v["name"].as_str().unwrap_or("").to_string(),
        fields: v["fields"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default(),
        oid: v["oid"].as_str().map(String::from),
        pinned_fields: BTreeMap::new(),
        pinned_words: BTreeMap::new(),
    };
    if layer_blocked_reason(p, &layer).is_some() {
        return Ok(None);
    }
    Ok(Some(layer))
}

fn env(b: (f64, f64, f64, f64)) -> String {
    format!("geometry={},{},{},{}&geometryType=esriGeometryEnvelope&inSR=4326&spatialRel=esriSpatialRelIntersects", b.1, b.0, b.3, b.2)
}

fn count(l: &Layer, b: (f64, f64, f64, f64)) -> Result<u64> {
    let url = format!("{}/query?where=1%3D1&{}&returnCountOnly=true&f=json", l.url, env(b));
    let (v, _) = shared_json(&shared_path("count", &url), || match net::get_opt(&url)? {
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
    r.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|q| {
                    let (lon, lat) = (q[0].as_f64()?, q[1].as_f64()?);
                    (lon.is_finite() && lat.is_finite() && (-180.0..=180.0).contains(&lon) && (-90.0..=90.0).contains(&lat)).then(|| proj.fwd(lat, lon))
                })
                .filter(|p| p.x.is_finite() && p.y.is_finite())
                .collect()
        })
        .unwrap_or_default()
}

fn signed_area(r: &[P]) -> f64 {
    r.windows(2).map(|w| w[0].x * w[1].y - w[1].x * w[0].y).sum::<f64>() / 2.0
}

fn esri_to_geoms(g: &Value, proj: &Proj) -> Vec<Geom> {
    if let Some(rings) = g["rings"].as_array() {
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
        polys.retain(|p| p.unsigned_area() > 0.01);
        return if polys.is_empty() { vec![] } else { vec![Geom::Area(MultiPolygon(polys))] };
    }
    if let Some(paths) = g["paths"].as_array() {
        return paths.iter().map(|r| ring_pts(r, proj)).filter(|l| l.len() >= 2 && map::gx::length(l) > 0.01).map(Geom::Line).collect();
    }
    if let (Some(x), Some(y)) = (g["x"].as_f64(), g["y"].as_f64()) {
        if x.is_finite() && y.is_finite() && (-180.0..=180.0).contains(&x) && (-90.0..=90.0).contains(&y) {
            let p = proj.fwd(y, x);
            if p.x.is_finite() && p.y.is_finite() {
                return vec![Geom::Point(p)];
            }
        }
    }
    vec![]
}

fn is_auth_or_refused(e: &anyhow::Error) -> bool {
    if e.chain().any(|x| x.downcast_ref::<Refused>().is_some()) {
        return true;
    }
    let s = format!("{e:#}");
    s.contains("status 401") || s.contains("status 403") || s.contains("status 499") || s.contains("left alone")
}

fn query_box(p: &Params, l: &Layer, b: (f64, f64, f64, f64), depth: u32, flds: &str) -> Result<Vec<Value>> {
    let url = format!("{}/query?where=1%3D1&{}&outFields={}&returnGeometry=true&outSR=4326&f=json&resultRecordCount={}", l.url, env(b), urlenc(flds), p.page_size);
    let v = match get_json(&url) {
        Ok(v) => v,
        Err(e) if depth < p.max_split_depth && !is_auth_or_refused(&e) => {
            let (s, w, n, e) = b;
            let (mlat, mlon) = ((s + n) / 2.0, (w + e) / 2.0);
            let mut all = vec![];
            for q in [(s, w, mlat, mlon), (s, mlon, mlat, e), (mlat, w, n, mlon), (mlat, mlon, n, e)] {
                all.extend(query_box(p, l, q, depth + 1, flds)?);
            }
            return Ok(all);
        }
        Err(e) => return Err(e),
    };
    let feats = v["features"].as_array().cloned().unwrap_or_default();
    let capped = v["exceededTransferLimit"].as_bool().unwrap_or(false) || feats.len() >= p.page_size;
    if capped && depth < p.max_split_depth {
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
    let mut ok_tiles = 0usize;
    let mut first_err = None;
    for g in got {
        let (feats, hit) = match g {
            Ok(v) => v,
            Err(e) => {
                if first_err.is_none() {
                    first_err = Some(e);
                }
                continue;
            }
        };
        ok_tiles += 1;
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
    if ok_tiles == 0 {
        return Err(first_err.unwrap_or_else(|| anyhow::anyhow!("{}: all tiles failed for {}", m.id, l.url)));
    }
    Ok((out, all_hit))
}

fn populated(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::String(s) => !s.trim().is_empty(),
        Value::Number(n) => n.as_f64().is_some_and(|x| x != 0.0 && x.is_finite()),
        _ => true,
    }
}

fn choose_fields(p: &Params, l: &Layer, feats: &[(String, Value, Value)]) -> BTreeMap<String, String> {
    let mut out: BTreeMap<String, String> = l.pinned_fields.iter().filter_map(|(a, f)| Some((a.clone(), l.fields.iter().find(|x| x.eq_ignore_ascii_case(f))?.clone()))).collect();
    for (attr, cands) in &p.fields {
        if out.contains_key(attr) {
            continue;
        }
        let present: Vec<String> = cands.iter().filter_map(|c| l.fields.iter().find(|f| f.eq_ignore_ascii_case(c)).cloned()).filter(|f| !personal(p, f)).collect();
        match p.field_words.get(attr) {
            None => {
                let picked = present
                    .iter()
                    .find(|f| feats.iter().any(|(_, attrs, _)| attrs.get(f.as_str()).is_some_and(populated)))
                    .or_else(|| present.first());
                if let Some(f) = picked {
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

fn can_satisfy_values(p: &Params, l: &Layer) -> bool {
    let name = l.name.to_uppercase();
    p.values.keys().all(|attr| {
        p.set.contains_key(attr)
            || p.layer_values.get(attr).is_some_and(|m| m.iter().any(|(_, ws)| ws.iter().any(|w| name.contains(&w.to_uppercase()))))
            || l.pinned_fields.get(attr).is_some_and(|f| l.fields.iter().any(|x| x.eq_ignore_ascii_case(f)))
            || p.fields.get(attr).is_some_and(|cands| cands.iter().any(|c| l.fields.iter().any(|f| f.eq_ignore_ascii_case(c) && !personal(p, f))))
    })
}

fn rank(m: &Manifest, p: &Params, proj: &Proj, bbox: (f64, f64, f64, f64), search_off: Option<&str>) -> Result<Value> {
    let mut dead = vec![];
    let items = match (&p.search, search_off) {
        (Some(_), Some(why)) => {
            dead.push(format!("catalogue search skipped: {why}"));
            vec![]
        }
        (Some(s), None) => match search_items(s, proj.lat0, proj.lon0, &m.id) {
            Ok(v) => v,
            Err(e) if p.pinned.is_some() => {
                dead.push(format!("catalogue search failed: {e:#}"));
                vec![]
            }
            Err(e) => return Err(e),
        },
        (None, _) => vec![],
    };
    let mut cands = candidates(p, &items, &mut dead)?;
    let pins: Vec<Pinned> = match &p.pinned {
        Some(r) => pinned_list(r)?.into_iter().filter(|e| holds(&e.bbox, proj.lat0, proj.lon0)).collect(),
        None => vec![],
    };
    for e in &pins {
        if !cands.iter().any(|(u, _)| u.replace("http://", "https://") == e.url.replace("http://", "https://")) {
            cands.push((e.url.clone(), e.title.clone()));
        }
    }
    let infos: Vec<Result<Option<Layer>>> = cands.net_map(|(u, _)| layer_info(p, u));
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
    let layers: Vec<Layer> = layers.into_iter().filter(|l| can_satisfy_values(p, l)).collect();
    let counts: Vec<Result<u64>> = layers.net_map(|l| count(l, bbox));
    let mut ranked: Vec<(u64, Layer)> = vec![];
    for (l, c) in layers.into_iter().zip(counts) {
        match c {
            Ok(c) if c > 0 => ranked.push((c, l)),
            Ok(_) => {}
            Err(e) => dead.push(format!("{e:#}")),
        }
    }
    ranked.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.url.cmp(&b.1.url)));
    Ok(json!({"items": items.len(), "ranked": ranked, "dead": dead}))
}

pub fn fetch(m: &Manifest, proj: &Proj, half: f64) -> Result<Got> {
    let p: Params = serde_json::from_value(m.params.clone()).with_context(|| format!("{} params", m.id))?;
    let bbox = proj.bbox(half);
    let pinned_text = match &p.pinned {
        Some(r) => pinned_raw(r)?,
        None => String::new(),
    };
    let rk = match sources_core::geocode::place_names(proj.lat0, proj.lon0) {
        Ok(places) => {
            let rank_path = net::cache_root().join("discover").join(&m.id).join(format!("rank_{:.4}_{:.4}_{:.0}_{}.json", proj.lat0, proj.lon0, half, net::hash8(&format!("{}{:?}{pinned_text}", serde_json::to_string(&m.params)?, places))));
            net::cached_json_index(&rank_path, || rank(m, &p, proj, bbox, None))?.0
        }
        Err(e) if p.search.is_some() && p.pinned.is_none() => return Err(e.context(format!("{}: the catalogue search was not run or cached because the place could not be named", m.id))),
        Err(e) => rank(m, &p, proj, bbox, Some(&format!("the place could not be named ({e:#}); this ranking is not cached")))?,
    };
    let ranked: Vec<(u64, Layer)> = serde_json::from_value(rk["ranked"].clone())?;
    let dead: Vec<String> = serde_json::from_value(rk["dead"].clone())?;
    let n_items = rk["items"].as_u64().unwrap_or(0);
    let mut chosen: Option<(Layer, Vec<(String, Value, Value)>, Vec<Claim>, bool)> = None;
    let mut rejected = vec![];
    for (c, l) in &ranked {
        if let Some(why) = layer_blocked_reason(&p, l) {
            rejected.push(format!("{} ({why})", l.name));
            continue;
        }
        if !can_satisfy_values(&p, l) {
            rejected.push(format!("{} (no field for required values)", l.name));
            continue;
        }
        let (feats, hit) = match features(m, &p, l, proj, half) {
            Ok(f) => f,
            Err(e) => {
                rejected.push(format!("{} ({e:#})", l.name));
                continue;
            }
        };
        let dom = if p.domains { coded_domains(l).unwrap_or_default() } else { Domains::new() };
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
            let adds = p.fields.iter().any(|(a, cands)| !own.contains_key(a) && cands.iter().any(|c| l.fields.iter().any(|f| f.eq_ignore_ascii_case(c))));
            if !adds {
                continue;
            }
            let feats = match features(m, &p, l, proj, half) {
                Ok((f, _)) => f,
                Err(e) => {
                    rejected.push(format!("{} (attributes not read: {e:#})", l.name));
                    continue;
                }
            };
            let dom = if p.domains { coded_domains(l).unwrap_or_default() } else { Domains::new() };
            let cs = claims_of(m, &p, l, &feats, proj, true, &dom)?;
            claims.extend(cs.into_iter().filter(|c| c.attrs.keys().any(|k| !p.set.contains_key(k))));
        }
    }
    let refused = if rejected.is_empty() { String::new() } else { format!(" Passed over: {}.", rejected.join("; ")) };
    Ok(Got::Claims(claims, hit, format!("layer {} ({}).{refused} {}", layer.name, layer.url, dead_note(&dead))))
}

pub fn check_pinned(m: &Manifest, half: f64) -> Result<Vec<(String, &'static str, u64, String)>> {
    let p: Params = serde_json::from_value(m.params.clone()).with_context(|| format!("{} params", m.id))?;
    let Some(r) = &p.pinned else { anyhow::bail!("{}: no pinned layers", m.id) };
    let list = pinned_list(r)?;
    Ok(list
        .net_map(|e| {
            let (lat, lon) = ((e.bbox[0] + e.bbox[2]) / 2.0, (e.bbox[1] + e.bbox[3]) / 2.0);
            let bx = Proj::new(lat, lon).bbox(half);
            match layer_info(&p, &e.url).and_then(|l| l.map(|l| count(&l, bx)).transpose()) {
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
        let untyped = test_layer("Impervious Surface (2015)", &["OBJECTID", "ClassName", "IS_yn"]);
        assert!(!can_satisfy_values(&p, &untyped));
        let typed = test_layer("Planimetric Impervious", &["OBJECTID", "SUBTYPE"]);
        assert!(can_satisfy_values(&p, &typed));
        let geom = json!({"rings": [[[-75.02, 39.48], [-75.019, 39.48], [-75.019, 39.481], [-75.02, 39.481], [-75.02, 39.48]]]});
        let feats = vec![("1".into(), json!({"OBJECTID": 1}), geom.clone())];
        let proj = Proj::new(39.48, -75.02);
        let cs = claims_of(&m, &p, &untyped, &feats, &proj, false, &Domains::new()).unwrap();
        assert!(cs.is_empty());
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

    #[test]
    fn choose_fields_skips_all_zero_candidate_for_populated_fallback() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let m: Manifest = serde_json::from_str(&std::fs::read_to_string(root.join("sources/trees_arcgis.json")).unwrap()).unwrap();
        let p: Params = serde_json::from_value(m.params.clone()).unwrap();
        let layer = test_layer("Dublin_Trees", &["FID", "Species_La", "Species_Co", "Tree_Heigh", "Tree_DEM"]);
        let geom = json!({"x": -6.36, "y": 53.33});
        let feats = vec![("1".into(), json!({"FID": 1, "Species_La": "Salix", "Species_Co": "willow", "Tree_Heigh": 0, "Tree_DEM": 7.2}), geom)];
        let fmap = choose_fields(&p, &layer, &feats);
        assert_eq!(fmap.get("species").map(String::as_str), Some("Species_La"));
        assert_eq!(fmap.get("common").map(String::as_str), Some("Species_Co"));
        assert_eq!(fmap.get("height").map(String::as_str), Some("Tree_DEM"));
    }

    #[test]
    fn discovery_caches_are_shared_across_manifests() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let a = shared_path("svc", "https://example.invalid/Roads/FeatureServer");
        assert_eq!(a, shared_path("svc", "https://example.invalid/Roads/FeatureServer"));
        assert_ne!(a, shared_path("layer", "https://example.invalid/Roads/FeatureServer"));
        assert!(!a.to_string_lossy().contains("benches_arcgis"));
    }

    #[test]
    fn a_failing_service_is_asked_once_per_run() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let path = std::env::temp_dir().join(format!("hk_arcgis_failed_{}.json", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let calls = std::cell::Cell::new(0);
        let first = shared_json(&path, || {
            calls.set(calls.get() + 1);
            bail!("service timed out")
        });
        assert!(first.is_err());
        let second = shared_json(&path, || {
            calls.set(calls.get() + 1);
            Ok(json!({"layers": []}))
        });
        assert_eq!(calls.get(), 1);
        assert!(format!("{:#}", second.unwrap_err()).contains("service timed out"));
        assert!(!path.exists());
    }

    #[test]
    fn missing_pinned_file_is_an_error_not_an_empty_list() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let r = PinnedRef { file: "defs/no_such_pinned_list.json".into(), kind: None };
        let e = pinned_raw(&r).unwrap_err();
        assert!(format!("{e:#}").contains("no_such_pinned_list.json"));
        assert!(pinned_list(&r).is_err());
    }

    #[test]
    fn semantic_and_sanity_guards_reject_benchmarks_superseded_dispensary_wetlands_and_solar_potential() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);

        let benches: Manifest = serde_json::from_str(&std::fs::read_to_string(root.join("sources/benches_arcgis.json")).unwrap()).unwrap();
        let bp: Params = serde_json::from_value(benches.params).unwrap();
        assert!(net::matching_word(&["Survey Benchmarks"], &bp.layer_words).is_none());
        assert!(net::matching_word(&["Park Benches"], &bp.layer_words).is_some());
        assert!(layer_blocked_reason(&bp, &test_layer("[Superseded] Park Benches", &["OBJECTID"])).is_some());
        assert!(layer_blocked_reason(&bp, &test_layer("Deprecated Bench Points", &["OBJECTID"])).is_some());
        assert!(layer_blocked_reason(&bp, &test_layer("Cannabis Dispensary", &["OBJECTID"])).is_some());

        let solar: Manifest = serde_json::from_str(&std::fs::read_to_string(root.join("sources/solar_arcgis.json")).unwrap()).unwrap();
        let sp: Params = serde_json::from_value(solar.params).unwrap();
        let roof_potential = test_layer("solarto_map___4326_polygons", &["objectid", "roofsize", "rooftop_sqft", "payback_period", "first_year_bill_savings"]);
        assert!(layer_blocked_reason(&sp, &roof_potential).is_some());
        let real_solar = test_layer("Solar Panels", &["OBJECTID", "STATUS"]);
        assert!(layer_blocked_reason(&sp, &real_solar).is_none());

        let water: Manifest = serde_json::from_str(&std::fs::read_to_string(root.join("sources/water_planimetric_arcgis.json")).unwrap()).unwrap();
        let wp: Params = serde_json::from_value(water.params).unwrap();
        assert!(net::matching_word(&["Wetlands"], &wp.layer_words).is_none());
        assert!(layer_blocked_reason(&wp, &test_layer("Wetlands", &["OBJECTID"])).is_some());
        assert!(layer_blocked_reason(&wp, &test_layer("Green_stormwater_infrastructure", &["OBJECTID", "Status"])).is_some());
        assert!(layer_blocked_reason(&wp, &test_layer("Planimetric Waterbodies", &["OBJECTID"])).is_none());

        let proj = Proj::new(39.48, -75.02);
        let degen = json!({"rings": [[[-75.02, 39.48], [-75.02, 39.48], [-75.02, 39.48], [-75.02, 39.48]]]});
        assert!(esri_to_geoms(&degen, &proj).is_empty());
        let nan_pt = json!({"x": f64::NAN, "y": 39.48});
        assert!(esri_to_geoms(&nan_pt, &proj).is_empty());
    }
}