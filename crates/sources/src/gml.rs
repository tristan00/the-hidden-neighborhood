pub mod xml;

use sources_core::reproject::{self, epsg_of, Runner};
use xml::{Node, XSI};
use sources_core::Got;
use map::claims::{Claim, Geom};
use sources_core::manifest::Manifest;
use sources_core::net;
use map::proj::Proj;
use anyhow::{anyhow, bail, Context, Result};
use geo::{Coord, LineString, MultiPolygon, Polygon};
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    url: String,
    crs: u32,
    axis: String,
    #[serde(default)]
    box_crs: Option<u32>,
    #[serde(default)]
    page: usize,
    max_pages: usize,
    #[serde(default)]
    geometry: Option<String>,
    #[serde(default)]
    headers: BTreeMap<String, String>,
    #[serde(default)]
    parallel: Option<usize>,
    #[serde(default)]
    answer_s: Option<u64>,
    #[serde(default)]
    reproject: Option<Runner>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    page_sniff_bytes: usize,
    declaration_bytes: usize,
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

fn get(url: &str, p: &Params) -> Result<Vec<u8>> {
    let rq = net::Req { headers: p.headers.clone(), answer_s: p.answer_s, parallel: p.parallel, named: true, range: None };
    net::get_req(url, &rq)?.ok_or_else(|| anyhow!("404 from {url}"))
}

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

#[derive(Debug, Default)]
struct Shape {
    points: Vec<[f64; 2]>,
    lines: Vec<Vec<[f64; 2]>>,
    areas: Vec<Vec<Vec<[f64; 2]>>>,
    arcs: usize,
}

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

fn srs_name(n: &Node) -> Option<&str> {
    n.attr("srsName").or_else(|| n.kids.iter().find_map(srs_name))
}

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

fn fetch_box(p: &Params, url0: &str, cache: &std::path::Path) -> Result<(Vec<Node>, bool)> {
    let mut feats: Vec<Node> = vec![];
    let mut hit = true;
    let mut start = 0;
    for page in 0.. {
        if page >= p.max_pages {
            eprintln!("{url0}: more than {} pages of features over the place; the first {} are kept", p.max_pages, p.max_pages);
            break;
        }
        let url = url0.replace("{start}", &start.to_string());
        let (b, h) = match net::cached_bytes(&cache.join(format!("{}.gml", net::hash8(&url))), || {
            let b = get(&url, p)?;
            let head = String::from_utf8_lossy(&b[..b.len().min(def().page_sniff_bytes)]).to_lowercase();
            if head.contains("<html") || head.contains("<!doctype html") {
                bail!("service answered a web page: {}", net::excerpt(&b));
            }
            features(&xml::parse(&b).with_context(|| format!("answer to {url}: {}", net::excerpt(&b)))?, &mut vec![]).with_context(|| url.clone())?;
            Ok(b)
        }) {
            Ok(v) => v,
            Err(_) if !feats.is_empty() => break,
            Err(e) => return Err(e),
        };
        hit &= h;
        let root = xml::parse(&b)?;
        let mut got = vec![];
        features(&root, &mut got)?;
        let k = got.len();
        let matched = root.attr("numberMatched").and_then(|x| x.parse::<usize>().ok());
        feats.extend(got);
        if p.page == 0 {
            if let Some(m) = matched.filter(|m| *m > k) {
                eprintln!("{url0}: the service holds {m} features over the box and answered {k}; the {k} are kept (a page size in the manifest would read the rest)");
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
            let f = |v: f64| format!("{v:.7}");
            let url = p.url.replace("{minx}", &f(x0)).replace("{miny}", &f(y0)).replace("{maxx}", &f(x1)).replace("{maxy}", &f(y1));
            url.replace("{s}", &f(s)).replace("{w}", &f(w)).replace("{n}", &f(n)).replace("{e}", &f(e)).replace("{count}", &p.page.to_string())
        })
        .collect();
    let mut ok_boxes = 0usize;
    let mut first_err = None;
    for chunk in urls.chunks(p.parallel.unwrap_or(net::def().per_host).clamp(1, net::def().per_host.max(1))) {
        let got: Vec<Result<(Vec<Node>, bool)>> = std::thread::scope(|sc| {
            let hs: Vec<_> = chunk.iter().map(|u| sc.spawn(|| fetch_box(&p, u, &cache))).collect();
            hs.into_iter().map(|h| h.join().unwrap_or_else(|_| Err(anyhow!("box fetch panicked")))).collect()
        });
        for g in got {
            match g.with_context(|| m.id.clone()) {
                Ok((feats, h)) => {
                    ok_boxes += 1;
                    hit &= h;
                    all.extend(feats);
                }
                Err(e) => {
                    if first_err.is_none() {
                        first_err = Some(e);
                    }
                }
            }
        }
    }
    if ok_boxes == 0 {
        if let Some(e) = first_err {
            return Err(e);
        }
    }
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
        if shape(g, 2, &mut sh).is_err() {
            no_geom += 1;
            continue;
        }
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
    fn all_gml_wfs_manifests_parse_params() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let ms = sources_core::manifest::load_all(&root.join("sources")).unwrap();
        for m in ms.into_iter().filter(|m| m.adapter == "gml_wfs") {
            let p: Params = serde_json::from_value(m.params.clone()).unwrap_or_else(|e| panic!("{} params: {e}", m.id));
            assert!(matches!(p.axis.as_str(), "xy" | "yx"), "{}: bad axis {}", m.id, p.axis);
        }
    }
}
