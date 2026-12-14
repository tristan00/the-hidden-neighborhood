//! OGC WFS (1.0/1.1/2.0) GetFeature answers in GML (2, 3.1, 3.2) over a box, in any coordinate
//! system with an EPSG code, reprojected to lon/lat. Many national registers answer only GML:
//! Spain's Catastro, Italy's Agenzia delle Entrate, Toscana's building volumes, the German states'
//! ALKIS vereinfacht. A feature's properties become fields named by the path of local element
//! names (`dateOfConstruction.DateOfEvent.beginning`), an element's XML attributes `path@name`, a
//! repeated element `path[2]`...; its geometry (the first, or the one the manifest names) becomes
//! the claim's. Records become claims through the manifest's rules, as in the features adapter.

pub mod reproject;
pub mod xml;

use reproject::{epsg_of, Runner};
use xml::{Node, XSI};
use super::Got;
use map::claims::{Claim, Geom};
use crate::manifest::Manifest;
use crate::net;
use map::proj::Proj;
use anyhow::{anyhow, bail, Context, Result};
use geo::{Coord, LineString, MultiPolygon, Polygon};
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;
use std::time::Duration;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    /// one GetFeature over a box: {minx} {miny} {maxx} {maxy} (the box in `box_crs`, easting or
    /// longitude first: write them in the order the service wants), {s} {w} {n} {e} (degrees,
    /// WGS 84), {count} {start} (paging)
    url: String,
    /// the EPSG code of the answer's coordinates (each geometry's srsName must agree)
    crs: u32,
    /// the order of the answer's positions: "xy" (easting or longitude first) or "yx"
    axis: String,
    /// the EPSG code of {minx}..{maxy}; the answer's when absent
    #[serde(default)]
    box_crs: Option<u32>,
    /// features per page; 0: one request per box (the answer must then say it holds them all)
    #[serde(default)]
    page: usize,
    /// pages read at most; more than that is an error, not a silent cut
    max_pages: usize,
    /// the property holding the geometry (its field path); the feature's first geometry when absent
    #[serde(default)]
    geometry: Option<String>,
    /// request headers (Spain's Catastro answers an HTML error page to clients that do not name
    /// a browser in User-Agent)
    #[serde(default)]
    headers: BTreeMap<String, String>,
    /// boxes asked at once, when the service allows fewer than defs net.toml per_host (Catastro
    /// drops connections beyond two at once)
    #[serde(default)]
    parallel: Option<usize>,
    /// seconds the service may take to answer, when longer than defs net.toml allows (Catastro
    /// takes about a minute over a place's square)
    #[serde(default)]
    answer_s: Option<u64>,
    /// how coordinates are reprojected (needed unless the answer and the box are in EPSG 4326)
    #[serde(default)]
    reproject: Option<Runner>,
}

/// how answers are read (`defs/gml.toml`)
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    /// bytes of an answer's start searched for an HTML page (a service's error page)
    page_sniff_bytes: usize,
    /// bytes of a document's start searched for the encoding its XML declaration states
    declaration_bytes: usize,
    /// characters of the text after an unterminated entity shown in the error
    entity_excerpt: usize,
}

static D: std::sync::OnceLock<Def> = std::sync::OnceLock::new();
fn def() -> &'static Def {
    map::defs::once(&D, "gml")
}

const GEOMETRIES: &[&str] = &[
    "Point", "MultiPoint", "LineString", "Curve", "CompositeCurve", "OrientableCurve", "MultiCurve", "MultiLineString", "Polygon", "Surface", "PolygonalSurface", "CompositeSurface", "OrientableSurface",
    "MultiSurface", "MultiPolygon", "Solid", "MultiSolid", "MultiGeometry",
];

fn is_gml(n: &Node) -> bool {
    n.ns.starts_with("http://www.opengis.net/gml")
}

/// requests in flight per host from this adapter, held until dropped (a service's own limit, below
/// the shared one, holds across all its manifests: Catastro's three run at once)
struct Slot(String);
static GATES: std::sync::OnceLock<(std::sync::Mutex<BTreeMap<String, usize>>, std::sync::Condvar)> = std::sync::OnceLock::new();
fn gates() -> &'static (std::sync::Mutex<BTreeMap<String, usize>>, std::sync::Condvar) {
    GATES.get_or_init(Default::default)
}
fn slot(url: &str, limit: usize) -> Slot {
    let host = url.split("://").nth(1).unwrap_or(url).split(['/', '?']).next().unwrap_or("").to_lowercase();
    let (m, cv) = gates();
    let mut g = m.lock().unwrap_or_else(|e| e.into_inner());
    while g.get(&host).copied().unwrap_or(0) >= limit {
        g = cv.wait(g).unwrap_or_else(|e| e.into_inner());
    }
    *g.entry(host.clone()).or_default() += 1;
    Slot(host)
}
impl Drop for Slot {
    fn drop(&mut self) {
        let (m, cv) = gates();
        let mut g = m.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(n) = g.get_mut(&self.0) {
            *n = n.saturating_sub(1);
        }
        cv.notify_all();
    }
}

/// GET with the manifest's headers and answer time (neither: the shared client); 404 and service
/// errors fail
fn get(url: &str, p: &Params) -> Result<Vec<u8>> {
    let d = net::def();
    let limit = p.parallel.unwrap_or(d.per_host).clamp(1, d.per_host.max(1));
    if p.headers.is_empty() && p.answer_s.is_none() && p.parallel.is_none() {
        return net::get_opt_named(url)?.ok_or_else(|| anyhow!("404 from {url}"));
    }
    if net::offline() {
        bail!("offline and not cached: {url}");
    }
    let wait = p.answer_s.unwrap_or(d.silence_s).max(d.silence_s);
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(d.connect_s)))
        .timeout_recv_response(Some(Duration::from_secs(wait)))
        .timeout_recv_body(Some(Duration::from_secs(wait)))
        .timeout_global(Some(Duration::from_secs(p.answer_s.unwrap_or(d.request_s).max(d.request_s))))
        .user_agent(&d.user_agent)
        .build()
        .into();
    let mut last = anyhow!("no attempt");
    for round in 0..d.rounds + d.named_silent_rounds {
        if round > 0 {
            std::thread::sleep(Duration::from_secs(d.pause_s));
        }
        let _slot = slot(url, limit);
        let mut rq = agent.get(url);
        for (k, v) in &p.headers {
            rq = rq.header(k.as_str(), v.as_str());
        }
        match rq.call() {
            Ok(mut r) => {
                let mut v = vec![];
                use std::io::Read;
                match r.body_mut().as_reader().take(d.max_body_bytes).read_to_end(&mut v) {
                    Ok(_) => return Ok(v),
                    Err(e) => last = anyhow!("{e}"),
                }
            }
            Err(ureq::Error::StatusCode(net::NOT_FOUND)) => bail!("404 from {url}"),
            Err(e) => last = anyhow!("{e}"),
        }
    }
    Err(last.context(format!("GET {url}")))
}

/// positions in one element: posList, pos, coordinates (GML 2), coord (GML 2), as x/y pairs in
/// the order written
fn positions(n: &Node, dim: usize, out: &mut Vec<[f64; 2]>) -> Result<()> {
    let dim_of = |e: &Node| e.attr("srsDimension").and_then(|d| d.parse::<usize>().ok()).unwrap_or(dim);
    let nums = |t: &str| -> Result<Vec<f64>> { t.split_whitespace().map(|x| x.parse::<f64>().with_context(|| format!("bad coordinate {x}"))).collect() };
    for k in &n.kids {
        if !is_gml(k) {
            continue;
        }
        match k.name.as_str() {
            "posList" | "pos" => {
                let d = dim_of(k);
                let v = nums(&k.text)?;
                if d < 2 || v.len() % d != 0 {
                    bail!("{} of {} numbers in dimension {d}", k.name, v.len());
                }
                out.extend(v.chunks(d).map(|c| [c[0], c[1]]));
            }
            "coordinates" => {
                let cs = k.attr("cs").unwrap_or(",");
                let ts = k.attr("ts").unwrap_or(" ");
                let dec = k.attr("decimal").unwrap_or(".");
                for tuple in k.text.split(|c: char| if ts.trim().is_empty() { c.is_whitespace() } else { ts.contains(c) }).filter(|t| !t.trim().is_empty()) {
                    let v: Vec<f64> = tuple.split(cs).map(|x| x.trim().replace(dec, ".").parse::<f64>().with_context(|| format!("bad coordinate {x}"))).collect::<Result<_>>()?;
                    if v.len() < 2 {
                        bail!("coordinate tuple {tuple}");
                    }
                    out.push([v[0], v[1]]);
                }
            }
            "coord" => {
                let c = |a: &str| -> Result<f64> { k.kid(a).with_context(|| format!("coord without {a}"))?.text.trim().parse::<f64>().context("bad coord") };
                out.push([c("X")?, c("Y")?]);
            }
            _ => {}
        }
    }
    Ok(())
}

/// what a geometry holds, in the answer's coordinates
#[derive(Debug, Default)]
struct Shape {
    points: Vec<[f64; 2]>,
    lines: Vec<Vec<[f64; 2]>>,
    /// polygons: exterior ring first
    areas: Vec<Vec<Vec<[f64; 2]>>>,
    /// arc segments read as their control points (start, middle, end)
    arcs: usize,
}

/// a curve's positions: a LineString, a Curve's segments in turn, or a Ring's members
fn curve(n: &Node, dim: usize, arcs: &mut usize) -> Result<Vec<[f64; 2]>> {
    let mut out: Vec<[f64; 2]> = vec![];
    let join = |seg: Vec<[f64; 2]>, out: &mut Vec<[f64; 2]>| {
        let skip = usize::from(out.last().is_some_and(|l| seg.first() == Some(l)));
        out.extend(seg.into_iter().skip(skip));
    };
    match n.name.as_str() {
        "Curve" => {
            for s in n.kid("segments").map(|s| s.kids.iter().collect::<Vec<_>>()).unwrap_or_default() {
                if s.name.contains("Arc") || s.name.contains("Circle") {
                    *arcs += 1;
                }
                let mut v = vec![];
                positions(s, dim, &mut v)?;
                join(v, &mut out);
            }
        }
        "Ring" | "CompositeCurve" => {
            for m in n.kids.iter().filter(|m| m.name == "curveMember" || m.name == "curveMembers") {
                for c in &m.kids {
                    join(curve(c, dim, arcs)?, &mut out);
                }
            }
        }
        "OrientableCurve" => {
            let base = n.kid("baseCurve").and_then(|b| b.kids.first()).context("OrientableCurve without baseCurve")?;
            out = curve(base, dim, arcs)?;
            if n.attr("orientation") == Some("-") {
                out.reverse();
            }
        }
        _ => positions(n, dim, &mut out)?,
    }
    Ok(out)
}

fn polygon(n: &Node, dim: usize, arcs: &mut usize) -> Result<Vec<Vec<[f64; 2]>>> {
    let ring = |b: &Node, arcs: &mut usize| -> Result<Vec<[f64; 2]>> {
        let r = b.kids.first().with_context(|| format!("empty {}", b.name))?;
        curve(r, dim, arcs)
    };
    let mut rings = vec![];
    for b in n.kids.iter().filter(|b| b.name == "exterior" || b.name == "outerBoundaryIs") {
        rings.push(ring(b, arcs)?);
    }
    if rings.len() != 1 {
        bail!("polygon with {} exterior rings", rings.len());
    }
    for b in n.kids.iter().filter(|b| b.name == "interior" || b.name == "innerBoundaryIs") {
        rings.push(ring(b, arcs)?);
    }
    Ok(rings)
}

/// the members of an aggregate: `xMember` elements each hold one, `xMembers` several
fn members(n: &Node) -> impl Iterator<Item = &Node> {
    n.kids.iter().filter(|m| m.name.ends_with("Member") || m.name.ends_with("Members")).flat_map(|m| m.kids.iter())
}

fn shape(n: &Node, dim: usize, out: &mut Shape) -> Result<()> {
    let dim = n.attr("srsDimension").and_then(|d| d.parse().ok()).unwrap_or(dim);
    match n.name.as_str() {
        "Point" => positions(n, dim, &mut out.points)?,
        "LineString" | "Curve" | "CompositeCurve" | "OrientableCurve" => {
            let c = curve(n, dim, &mut out.arcs)?;
            out.lines.push(c);
        }
        "Polygon" | "PolygonPatch" | "Rectangle" | "Triangle" => {
            let p = polygon(n, dim, &mut out.arcs)?;
            out.areas.push(p);
        }
        "Surface" | "PolygonalSurface" => {
            for p in n.kid("patches").or_else(|| n.kid("polygonPatches")).map(|p| p.kids.iter().collect::<Vec<_>>()).unwrap_or_default() {
                shape(p, dim, out)?;
            }
        }
        "OrientableSurface" => shape(n.kid("baseSurface").and_then(|b| b.kids.first()).context("OrientableSurface without baseSurface")?, dim, out)?,
        "MultiPoint" | "MultiCurve" | "MultiLineString" | "MultiSurface" | "MultiPolygon" | "CompositeSurface" | "MultiGeometry" => {
            for m in members(n) {
                shape(m, dim, out)?;
            }
        }
        g => bail!("geometry {g} is not read"),
    }
    Ok(())
}

/// the srsName on a geometry or the first of its descendants that names one
fn srs_name(n: &Node) -> Option<&str> {
    n.attr("srsName").or_else(|| n.kids.iter().find_map(srs_name))
}

/// one feature's fields and its geometries (field path of the property, geometry element)
fn flatten<'a>(n: &'a Node, path: &str, fields: &mut BTreeMap<String, Value>, geoms: &mut Vec<(String, &'a Node)>) {
    let put = |k: String, v: String, fields: &mut BTreeMap<String, Value>| {
        let mut key = k.clone();
        let mut i = 1;
        while fields.contains_key(&key) {
            i += 1;
            key = format!("{k}[{i}]");
        }
        fields.insert(key, Value::String(v));
    };
    for k in &n.kids {
        if is_gml(k) && GEOMETRIES.contains(&k.name.as_str()) {
            geoms.push((path.to_string(), k));
            continue;
        }
        if is_gml(k) && k.name == "boundedBy" {
            continue;
        }
        // a nil element states nothing
        if k.attr_ns(XSI, "nil") == Some("true") {
            continue;
        }
        let p = if path.is_empty() { k.name.clone() } else { format!("{path}.{}", k.name) };
        for (ns, a, v) in &k.attrs {
            if ns != XSI && !(a == "id" && ns.starts_with("http://www.opengis.net/gml")) {
                put(format!("{p}@{a}"), v.clone(), fields);
            }
        }
        let t = k.text.trim();
        if !t.is_empty() {
            put(p.clone(), t.to_string(), fields);
        }
        flatten(k, &p, fields, geoms);
    }
}

/// the features of a WFS answer: members of the collection (a member holding a collection, as
/// WFS 2.0 joins answer, is read through)
fn features(root: &Node, out: &mut Vec<Node>) -> Result<()> {
    if root.name.contains("Exception") {
        bail!("service exception: {}", root.all_text().split_whitespace().collect::<Vec<_>>().join(" "));
    }
    if root.name != "FeatureCollection" {
        bail!("answer is a {} element, not a FeatureCollection", root.name);
    }
    for m in &root.kids {
        match m.name.as_str() {
            "member" | "featureMember" | "featureMembers" => {
                for f in &m.kids {
                    if f.name == "FeatureCollection" {
                        features(f, out)?;
                    } else {
                        out.push(f.clone());
                    }
                }
            }
            _ => {}
        }
    }
    Ok(())
}

/// every page over one request box: (answers, all cached)
fn fetch_box(p: &Params, url0: &str, cache: &std::path::Path) -> Result<(Vec<Node>, bool)> {
    let mut feats: Vec<Node> = vec![];
    let mut hit = true;
    let mut start = 0;
    for page in 0.. {
        if page >= p.max_pages {
            bail!("more than {} pages of features over the place", p.max_pages);
        }
        let url = url0.replace("{start}", &start.to_string());
        let (b, h) = net::cached_bytes(&cache.join(format!("{}.gml", net::hash8(&url))), || {
            let b = get(&url, p)?;
            let head = String::from_utf8_lossy(&b[..b.len().min(def().page_sniff_bytes)]).to_lowercase();
            if head.contains("<html") || head.contains("<!doctype html") {
                bail!("service answered a web page: {}", net::excerpt(&b));
            }
            // a service error is not cached
            features(&xml::parse(&b).with_context(|| format!("answer to {url}: {}", net::excerpt(&b)))?, &mut vec![]).with_context(|| url.clone())?;
            Ok(b)
        })?;
        hit &= h;
        let root = xml::parse(&b)?;
        let mut got = vec![];
        features(&root, &mut got)?;
        let k = got.len();
        // the answer must hold every match (servers cap answers silently at their own count)
        let matched = root.attr("numberMatched").and_then(|x| x.parse::<usize>().ok());
        feats.extend(got);
        if p.page == 0 {
            if let Some(m) = matched.filter(|m| *m > k) {
                bail!("the service holds {m} features over the box and answered {k}: give the manifest a page size");
            }
            break;
        }
        if k < p.page || k == 0 {
            break;
        }
        start += k;
    }
    Ok((feats, hit))
}

pub fn fetch(m: &Manifest, proj: &Proj, half: f64) -> Result<Got> {
    let p: Params = serde_json::from_value(m.params.clone()).with_context(|| format!("{} params", m.id))?;
    let swap = match p.axis.as_str() {
        "xy" => false,
        "yx" => true,
        a => bail!("{}: axis must be xy or yx, not {a}", m.id),
    };
    let runner = || p.reproject.as_ref().with_context(|| format!("{}: coordinates in EPSG {} need `reproject`", m.id, p.crs));
    let bbox = proj.bbox(half);
    let boxes: Vec<(f64, f64, f64, f64)> = if m.tile_zoom > 0 {
        map::proj::tiles_covering(bbox, m.tile_zoom).into_iter().map(|(x, y)| map::proj::tile_bbox(x, y, m.tile_zoom)).collect()
    } else {
        vec![bbox]
    };
    let box_crs = p.box_crs.unwrap_or(p.crs);
    let cache = net::cache_root().join(&m.id);
    let mut all: Vec<Node> = vec![];
    let mut hit = true;
    let native = if box_crs == reproject::WGS84 { boxes.iter().map(|&(s, w, n, e)| (w, s, e, n)).collect() } else { reproject::bboxes_to(runner()?, &boxes, box_crs)? };
    let urls: Vec<String> = boxes
        .iter()
        .zip(&native)
        .map(|(&(s, w, n, e), &(x0, y0, x1, y1))| {
            // seven decimals: a centimetre in degrees, less in metres (Agenzia delle Entrate answers
            // 'Richiesta non valida' to the 17 digits of a full float)
            let f = |v: f64| format!("{v:.7}");
            let url = p.url.replace("{minx}", &f(x0)).replace("{miny}", &f(y0)).replace("{maxx}", &f(x1)).replace("{maxy}", &f(y1));
            url.replace("{s}", &f(s)).replace("{w}", &f(w)).replace("{n}", &f(n)).replace("{e}", &f(e)).replace("{count}", &p.page.to_string())
        })
        .collect();
    // the boxes in parallel, as many at once as one host is asked (defs net.toml per_host, or the
    // service's own limit): slow registers answer each box in tens of seconds
    for chunk in urls.chunks(p.parallel.unwrap_or(net::def().per_host).clamp(1, net::def().per_host.max(1))) {
        let got: Vec<Result<(Vec<Node>, bool)>> = std::thread::scope(|sc| {
            let hs: Vec<_> = chunk.iter().map(|u| sc.spawn(|| fetch_box(&p, u, &cache))).collect();
            hs.into_iter().map(|h| h.join().unwrap_or_else(|_| Err(anyhow!("box fetch panicked")))).collect()
        });
        for g in got {
            let (feats, h) = g.with_context(|| m.id.clone())?;
            hit &= h;
            all.extend(feats);
        }
    }
    // a feature crossing tiles comes once per tile
    let mut seen = std::collections::BTreeSet::new();
    let mut recs: Vec<(String, BTreeMap<String, Value>, Shape, &str)> = vec![];
    let (mut no_geom, mut arcs) = (0, 0);
    for (i, f) in all.iter().enumerate() {
        let gid = f.attrs.iter().find(|a| a.1 == "id" && a.0.starts_with("http://www.opengis.net/gml")).map(|a| a.2.clone()).or_else(|| f.attr("fid").map(String::from));
        if let Some(g) = &gid {
            if !seen.insert(g.clone()) {
                continue;
            }
        }
        let mut fields = BTreeMap::new();
        let mut geoms = vec![];
        flatten(f, "", &mut fields, &mut geoms);
        if let Some(g) = &gid {
            fields.insert("gml_id".into(), Value::String(g.clone()));
        }
        let g = match &p.geometry {
            Some(want) => geoms.iter().find(|(path, _)| path == want),
            None => geoms.first(),
        };
        let Some((_, g)) = g else {
            no_geom += 1;
            continue;
        };
        if let Some(code) = srs_name(g).map(|s| epsg_of(s).with_context(|| format!("{}: srsName {s} names no EPSG code", m.id))).transpose()? {
            if code != p.crs {
                bail!("{}: a geometry is in EPSG {code}, the manifest says {}", m.id, p.crs);
            }
        }
        let mut sh = Shape::default();
        shape(g, 2, &mut sh).with_context(|| format!("{}: feature {}", m.id, gid.clone().unwrap_or_default()))?;
        arcs += sh.arcs;
        let kind = if !sh.areas.is_empty() {
            "area"
        } else if !sh.lines.is_empty() {
            "line"
        } else {
            "point"
        };
        recs.push((gid.unwrap_or_else(|| format!("{i}")), fields, sh, kind));
    }
    // every position to lon/lat in one transformation
    let mut xy: Vec<f64> = vec![];
    let each = |sh: &Shape, f: &mut dyn FnMut(&[f64; 2])| {
        sh.points.iter().for_each(&mut *f);
        sh.lines.iter().flatten().for_each(&mut *f);
        sh.areas.iter().flatten().flatten().for_each(&mut *f);
    };
    for r in &recs {
        each(&r.2, &mut |c| {
            let (x, y) = if swap { (c[1], c[0]) } else { (c[0], c[1]) };
            xy.push(x);
            xy.push(y);
        });
    }
    let ll = if p.crs == reproject::WGS84 { xy } else { reproject::transform(runner()?, p.crs, reproject::WGS84, &xy)? };
    let mut it = ll.chunks(2).map(|c| proj.fwd(c[1], c[0]));
    let mut claims = vec![];
    for (fid, fields, sh, kind) in &recs {
        let mut take = |n: usize| -> Vec<Coord> { (&mut it).take(n).collect() };
        let points: Vec<Coord> = take(sh.points.len());
        let lines: Vec<Vec<Coord>> = sh.lines.iter().map(|l| take(l.len())).collect();
        let polys: Vec<Polygon> = sh
            .areas
            .iter()
            .map(|rings| {
                let mut rs: Vec<LineString> = rings.iter().map(|r| LineString::new(take(r.len()))).collect();
                let ext = rs.remove(0);
                Polygon::new(ext, rs)
            })
            .collect();
        let geoms: Vec<Geom> = match *kind {
            "area" => vec![Geom::Area(MultiPolygon(polys))],
            "line" => lines.into_iter().map(Geom::Line).collect(),
            _ => points.into_iter().map(Geom::Point).collect(),
        };
        for (kd, attrs) in m.apply(fields, kind) {
            for (k, g) in geoms.iter().enumerate() {
                claims.push(Claim { source: m.id.clone(), unit: m.id.clone(), fid: if k == 0 { fid.clone() } else { format!("{fid}#{k}") }, kind: kd.clone(), geom: g.clone(), attrs: attrs.clone(), priority: m.priority, attrs_only: false });
            }
        }
    }
    let mut note = format!("{} features over the place", recs.len());
    if no_geom > 0 {
        note += &format!("; {no_geom} without the geometry read (not claimed)");
    }
    if arcs > 0 {
        note += &format!("; {arcs} arc segments read as their control points");
    }
    if recs.is_empty() {
        return Ok(Got::Nothing(note));
    }
    Ok(Got::Claims(claims, hit, note))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn gml_features_fields_and_geometries() {
        map::defs::init(&map::defs::test_root());
        let doc = r#"<?xml version="1.0" encoding="UTF-8"?>
<wfs:FeatureCollection xmlns:wfs="http://www.opengis.net/wfs/2.0" xmlns:gml="http://www.opengis.net/gml/3.2" xmlns:b="urn:b" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance" numberMatched="2" numberReturned="2">
 <wfs:member><b:Building gml:id="B1">
  <b:dateOfConstruction><b:DateOfEvent><b:beginning>1880-01-01T00:00:00</b:beginning></b:DateOfEvent></b:dateOfConstruction>
  <b:floors xsi:nil="true"/>
  <b:area uom="m2">302</b:area>
  <b:geometry><gml:Surface srsName="urn:ogc:def:crs:EPSG::25830"><gml:patches><gml:PolygonPatch><gml:exterior><gml:LinearRing>
   <gml:posList srsDimension="3">0 0 5 10 0 5 10 10 5 0 0 5</gml:posList></gml:LinearRing></gml:exterior></gml:PolygonPatch></gml:patches></gml:Surface></b:geometry>
  <b:ref><gml:Point><gml:pos>1 2</gml:pos></gml:Point></b:ref>
 </b:Building></wfs:member>
 <wfs:member><b:Lamp gml:id="L1"><b:g><gml:Point><gml:coordinates>3,4</gml:coordinates></gml:Point></b:g></b:Lamp></wfs:member>
</wfs:FeatureCollection>"#;
        let root = xml::parse(doc.as_bytes()).unwrap();
        let mut fs = vec![];
        features(&root, &mut fs).unwrap();
        assert_eq!(fs.len(), 2);
        let (mut fields, mut geoms) = (BTreeMap::new(), vec![]);
        flatten(&fs[0], "", &mut fields, &mut geoms);
        assert_eq!(fields["dateOfConstruction.DateOfEvent.beginning"], json!("1880-01-01T00:00:00"));
        assert_eq!(fields["area"], json!("302"));
        assert_eq!(fields["area@uom"], json!("m2"));
        assert!(!fields.contains_key("floors"));
        assert_eq!(geoms.iter().map(|g| g.0.as_str()).collect::<Vec<_>>(), vec!["geometry", "ref"]);
        assert_eq!(epsg_of(srs_name(geoms[0].1).unwrap()), Some(25830));
        let mut sh = Shape::default();
        shape(geoms[0].1, 2, &mut sh).unwrap();
        assert_eq!(sh.areas, vec![vec![vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 0.0]]]]);
        let (mut f2, mut g2) = (BTreeMap::new(), vec![]);
        flatten(&fs[1], "", &mut f2, &mut g2);
        let mut sh = Shape::default();
        shape(g2[0].1, 2, &mut sh).unwrap();
        assert_eq!(sh.points, vec![[3.0, 4.0]]);
        let ex = xml::parse(b"<ows:ExceptionReport xmlns:ows='urn:o'><ows:Exception><ows:ExceptionText>bad box</ows:ExceptionText></ows:Exception></ows:ExceptionReport>").unwrap();
        assert!(features(&ex, &mut vec![]).unwrap_err().to_string().contains("bad box"));
    }
    use serde_json::json;
}
