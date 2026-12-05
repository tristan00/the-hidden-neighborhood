
use crate::atp::{self, BrandPoint, FetchInfo};
use crate::net::HttpClient;
use serde_json::Value;

pub const CATALOG_URL: &str = "https://stac.overturemaps.org/catalog.json";
pub const MIN_CONFIDENCE: f64 = 0.5;

pub fn latest_release(http: &HttpClient) -> Result<String, String> {
    let b = http.get_retry(CATALOG_URL, 30, 3)?;
    let text = String::from_utf8(b).map_err(|e| e.to_string())?;
    parse_catalog(&text)
}

pub fn parse_catalog(text: &str) -> Result<String, String> {
    let j: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let rel = j.get("latest").and_then(Value::as_str).ok_or("Overture catalog: no `latest`")?;
    if rel.is_empty() || !rel.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.') {
        return Err(format!("Overture catalog: odd release {rel:?}"));
    }
    Ok(rel.to_string())
}

fn read_theme_tiles(http: &HttpClient, theme: &str, bbox: (f64, f64, f64, f64)) -> Result<Vec<atp::Tile>, String> {
    let release = latest_release(http)?;
    let url = format!("https://tiles.overturemaps.org/{release}/{theme}.pmtiles");
    let mut info = FetchInfo::default();
    atp::read_tiles(http, &url, bbox, &mut info)
}

pub fn osm_category(primary: &str, basic: &str) -> String {
    let map = crate::observations::overture_categories();
    for c in [primary, basic].into_iter().filter(|c| !c.is_empty()) {
        if let Some(v) = map.get(c) {
            return v.clone();
        }
        if c.ends_with("_restaurant") {
            return "amenity=restaurant".into();
        }
        if c.ends_with("clothing_store") {
            return "shop=clothes".into();
        }
    }
    match [primary, basic].into_iter().find(|c| !c.is_empty()) {
        Some(c) => format!("overture={c}"),
        None => String::new(),
    }
}

fn nested(props: &[(String, atp::Value)], key: &str) -> Option<Value> {
    props.iter().find(|(k, _)| k == key).and_then(|(_, v)| serde_json::from_str(&v.text()).ok())
}

fn str_prop(props: &[(String, atp::Value)], key: &str) -> Option<String> {
    props.iter().find(|(k, _)| k == key).map(|(_, v)| v.text()).filter(|s| !s.is_empty())
}

fn primary_name(props: &[(String, atp::Value)]) -> Option<String> {
    str_prop(props, "@name")
        .or_else(|| nested(props, "names").and_then(|n| n.get("primary").and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_string)))
}

pub fn place_point(props: &[(String, atp::Value)], lat: f64, lon: f64) -> Option<BrandPoint> {
    let status = str_prop(props, "operating_status").unwrap_or_default();
    if !status.is_empty() && status != "open" {
        return None;
    }
    let conf = props.iter().find(|(k, _)| k == "confidence").map_or(1.0, |(_, v)| match v {
        atp::Value::F64(c) => *c,
        v => v.text().parse().unwrap_or(1.0),
    });
    if conf < MIN_CONFIDENCE {
        return None;
    }
    let brand = nested(props, "brand");
    let brand_name = brand.as_ref().and_then(|b| b.get("names")).and_then(|n| n.get("primary")).and_then(Value::as_str).unwrap_or("").to_string();
    let wikidata = brand.as_ref().and_then(|b| b.get("wikidata")).and_then(Value::as_str).unwrap_or("").to_string();
    let mut datasets: Vec<String> = nested(props, "sources")
        .as_ref()
        .and_then(|s| {
            s.as_array().map(|a| {
                a.iter()
                    .filter(|x| x.get("provider").and_then(Value::as_str) != Some("overture"))
                    .filter_map(|x| x.get("dataset").and_then(Value::as_str).map(str::to_string))
                    .collect()
            })
        })
        .unwrap_or_default();
    datasets.sort();
    datasets.dedup();
    Some(BrandPoint {
        lat,
        lon,
        brand: brand_name,
        brand_wikidata: wikidata,
        name: primary_name(props).unwrap_or_default(),
        category: osm_category(
            nested(props, "taxonomy").as_ref().and_then(|t| t.get("primary")).and_then(Value::as_str).unwrap_or(""),
            &str_prop(props, "basic_category").unwrap_or_default(),
        ),
        opening_hours: String::new(),
        source: format!("overture:{}", if datasets.is_empty() { "unknown".to_string() } else { datasets.join("+") }),
    })
}

pub fn fetch(http: &HttpClient, bbox: (f64, f64, f64, f64)) -> Result<Vec<BrandPoint>, String> {
    let tiles = read_theme_tiles(http, "places", bbox)?;
    let mut points = Vec::new();
    for (xyz, layers) in &tiles {
        for l in layers {
            for f in &l.features {
                for (lat, lon) in atp::owned_points(f, l.extent, *xyz, bbox) {
                    points.extend(place_point(&f.props, lat, lon));
                }
            }
        }
    }
    atp::sort_points(&mut points);
    Ok(points)
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Footprint {
    pub ring: Vec<crate::osm::LatLon>,
    pub holes: Vec<Vec<crate::osm::LatLon>>,
    pub height_m: Option<f64>,
    pub min_height_m: Option<f64>,
    pub floors: Option<f64>,
    pub min_floor: Option<f64>,
    pub floors_underground: Option<f64>,
    pub class: String,
    pub source: String,
    pub subtype: String,
    pub purpose: String,
    pub year_built: Option<u16>,
    pub units: Option<u16>,
    pub roof_shape: String,
    pub roof_height_m: Option<f64>,
    pub roof_material: String,
    pub roof_color: String,
    pub roof_orientation: String,
    pub roof_direction: Option<f64>,
    pub facade_material: String,
    pub facade_color: String,
    pub height_source: String,
    pub is_part: bool,
}

use crate::build::signed_area_pts;
use area::geom::{ll_bbox, ll_centroid, ll_inside};

fn stitch_tile_rings(pieces: &[(u64, u64, Vec<Vec<(f64, f64)>>)]) -> Option<(Vec<(f64, f64)>, Vec<Vec<(f64, f64)>>)> {
    const Q: f64 = 1e7;
    let qpt = |p: (f64, f64)| ((p.0 * Q).round() as i64, (p.1 * Q).round() as i64);
    let ring_box = |r: &[(f64, f64)]| {
        r.iter().fold((f64::MAX, f64::MAX, f64::MIN, f64::MIN), |b, p| (b.0.min(p.0), b.1.min(p.1), b.2.max(p.0), b.3.max(p.1)))
    };
    let split_single = |rings: &[Vec<(f64, f64)>]| -> Option<(Vec<(f64, f64)>, Vec<Vec<(f64, f64)>>)> {
        let mut outers: Vec<Vec<(f64, f64)>> = Vec::new();
        let mut holes: Vec<Vec<(f64, f64)>> = Vec::new();
        for r in rings {
            if r.len() < 3 { continue; }
            let a = signed_area_pts(r);
            if a > 1e-15 { outers.push(r.clone()); } else if a < -1e-15 { holes.push(r.clone()); }
        }
        let outer = outers.into_iter().max_by(|a, b| signed_area_pts(a).total_cmp(&signed_area_pts(b)))?;
        let holes = holes.into_iter().filter(|h| h.first().is_some_and(|p| ll_inside(p.0, p.1, &outer))).collect();
        Some((outer, holes))
    };
    if pieces.len() == 1 {
        return split_single(&pieces[0].2);
    }
    let boxes: Vec<(f64, f64, f64, f64)> = pieces.iter().map(|p| {
        p.2.iter().fold((f64::MAX, f64::MAX, f64::MIN, f64::MIN), |acc, r| {
            let b = ring_box(r);
            (acc.0.min(b.0), acc.1.min(b.1), acc.2.max(b.2), acc.3.max(b.3))
        })
    }).collect();
    if let Some((i, _)) = pieces.iter().enumerate().find(|&(i, _)| {
        let a = boxes[i];
        boxes.iter().enumerate().all(|(j, b)| i == j || (a.0 <= b.0 + 1e-9 && a.1 <= b.1 + 1e-9 && a.2 >= b.2 - 1e-9 && a.3 >= b.3 - 1e-9))
    }) {
        if let Some(res) = split_single(&pieces[i].2) {
            return Some(res);
        }
    }
    let mut clipped: Vec<Vec<(f64, f64)>> = Vec::new();
    for (tx, ty, rings) in pieces {
        let (x0, y0) = (*tx as f64, *ty as f64);
        for r in rings {
            let a = signed_area_pts(r);
            if a.abs() <= 1e-15 { continue; }
            for mut c in crate::build::clip_rect_parts(r, x0, y0, x0 + 1.0, y0 + 1.0) {
                if a < 0.0 { c.reverse(); }
                clipped.push(c);
            }
        }
    }
    let mut xs: std::collections::BTreeMap<i64, Vec<i64>> = std::collections::BTreeMap::new();
    let mut ys: std::collections::BTreeMap<i64, Vec<i64>> = std::collections::BTreeMap::new();
    let is_seam = |v: i64| (v % Q as i64).abs() <= 2;
    let raw_edges: Vec<((i64, i64), (i64, i64))> = clipped.iter().flat_map(|r| {
        let q: Vec<(i64, i64)> = r.iter().map(|&p| qpt(p)).collect();
        (0..q.len()).map(move |i| (q[i], q[(i + 1) % q.len()])).filter(|(a, b)| a != b)
    }).collect();
    for &(a, b) in &raw_edges {
        if a.0 == b.0 && is_seam(a.0) {
            xs.entry(a.0).or_default().extend([a.1, b.1]);
        }
        if a.1 == b.1 && is_seam(a.1) {
            ys.entry(a.1).or_default().extend([a.0, b.0]);
        }
    }
    for v in xs.values_mut().chain(ys.values_mut()) {
        v.sort_unstable();
        v.dedup();
    }
    let mut counts: std::collections::HashMap<((i64, i64), (i64, i64)), i32> = std::collections::HashMap::new();
    let mut add = |u: (i64, i64), v: (i64, i64)| {
        if u == v { return; }
        if let Some(c) = counts.get_mut(&(v, u)) {
            if *c > 0 {
                *c -= 1;
                if *c == 0 { counts.remove(&(v, u)); }
                return;
            }
        }
        *counts.entry((u, v)).or_insert(0) += 1;
    };
    for (a, b) in raw_edges {
        if a.0 == b.0 && is_seam(a.0) {
            let pts = &xs[&a.0];
            let (lo, hi) = (a.1.min(b.1), a.1.max(b.1));
            let mid: Vec<i64> = pts.iter().copied().filter(|&y| y > lo && y < hi).collect();
            let mut chain = vec![a.1];
            if a.1 < b.1 { chain.extend(mid); } else { chain.extend(mid.into_iter().rev()); }
            chain.push(b.1);
            for w in chain.windows(2) { add((a.0, w[0]), (a.0, w[1])); }
        } else if a.1 == b.1 && is_seam(a.1) {
            let pts = &ys[&a.1];
            let (lo, hi) = (a.0.min(b.0), a.0.max(b.0));
            let mid: Vec<i64> = pts.iter().copied().filter(|&x| x > lo && x < hi).collect();
            let mut chain = vec![a.0];
            if a.0 < b.0 { chain.extend(mid); } else { chain.extend(mid.into_iter().rev()); }
            chain.push(b.0);
            for w in chain.windows(2) { add((w[0], a.1), (w[1], a.1)); }
        } else {
            add(a, b);
        }
    }
    let mut adj: std::collections::HashMap<(i64, i64), Vec<(i64, i64)>> = std::collections::HashMap::new();
    for ((u, v), n) in counts {
        for _ in 0..n {
            adj.entry(u).or_default().push(v);
        }
    }
    let mut outers: Vec<Vec<(f64, f64)>> = Vec::new();
    let mut holes: Vec<Vec<(f64, f64)>> = Vec::new();
    while let Some(&start) = adj.keys().next() {
        let mut ring = vec![start];
        let mut cur = start;
        loop {
            let next = match adj.get_mut(&cur).and_then(Vec::pop) {
                Some(n) => {
                    if adj.get(&cur).is_some_and(Vec::is_empty) { adj.remove(&cur); }
                    n
                }
                None => break,
            };
            if next == start { break; }
            ring.push(next);
            cur = next;
        }
        if ring.len() >= 3 {
            let pts: Vec<(f64, f64)> = ring.into_iter().map(|(x, y)| (x as f64 / Q, y as f64 / Q)).collect();
            let a = signed_area_pts(&pts);
            if a > 1e-15 { outers.push(pts); } else if a < -1e-15 { holes.push(pts); }
        }
    }
    let outer = outers.into_iter().max_by(|a, b| signed_area_pts(a).total_cmp(&signed_area_pts(b)))?;
    let holes = holes.into_iter().filter(|h| h.first().is_some_and(|p| ll_inside(p.0, p.1, &outer))).collect();
    Some((outer, holes))
}

pub fn fetch_buildings(http: &HttpClient, bbox: (f64, f64, f64, f64)) -> Result<Vec<Footprint>, String> {
    let tiles = read_theme_tiles(http, "buildings", bbox)?;
    let (s, w, n, e) = bbox;
    struct Entry {
        z: u8,
        pieces: Vec<(u64, u64, Vec<Vec<(f64, f64)>>)>,
        fp: Footprint,
    }
    let mut by_id: std::collections::BTreeMap<String, Entry> = std::collections::BTreeMap::new();
    for ((x, y, z), layers) in &tiles {
        for l in layers.iter().filter(|l| l.name == "building" || l.name == "building_part") {
            let is_part = l.name == "building_part";
            let ext = l.extent.max(1) as f64;
            for f in &l.features {
                if f.rings.is_empty() {
                    continue;
                }
                let prop = |key: &str| f.props.iter().find(|(k, _)| k == key).map(|(_, v)| v.text());
                if prop("is_underground").is_some_and(|v| v == "yes" || v == "true") {
                    continue;
                }
                let rings: Vec<Vec<(f64, f64)>> = f.rings.iter()
                    .filter(|r| r.len() >= 3)
                    .map(|r| r.iter().map(|&(px, py)| (*x as f64 + px as f64 / ext, *y as f64 + py as f64 / ext)).collect())
                    .collect();
                if rings.is_empty() {
                    continue;
                }
                let num = |key: &str| prop(key).and_then(|v| v.parse::<f64>().ok()).filter(|v| v.is_finite() && *v > 0.0);
                let num_any = |key: &str| prop(key).and_then(|v| v.parse::<f64>().ok()).filter(|v| v.is_finite());
                let raw_id = prop("id").unwrap_or_else(|| format!("{x}/{y}/{}", f.id));
                let id = if is_part { format!("p:{raw_id}") } else { raw_id };
                let entry = by_id.entry(id).or_insert_with(|| Entry {
                    z: *z,
                    pieces: Vec::new(),
                    fp: Footprint {
                        ring: Vec::new(),
                        holes: Vec::new(),
                        height_m: num("height"),
                        min_height_m: num("min_height"),
                        floors: num("num_floors"),
                        min_floor: num("min_floor"),
                        floors_underground: num("num_floors_underground"),
                        class: prop("class").unwrap_or_default(),
                        source: prop("@geometry_source").unwrap_or_default(),
                        subtype: prop("subtype").unwrap_or_default(),
                        purpose: String::new(),
                        year_built: None,
                        units: None,
                        roof_shape: prop("roof_shape").unwrap_or_default(),
                        roof_height_m: num("roof_height"),
                        roof_material: prop("roof_material").unwrap_or_default(),
                        roof_color: prop("roof_color").unwrap_or_default(),
                        roof_orientation: prop("roof_orientation").unwrap_or_default(),
                        roof_direction: num_any("roof_direction"),
                        facade_material: prop("facade_material").unwrap_or_default(),
                        facade_color: prop("facade_color").unwrap_or_default(),
                        height_source: prop("@height_source").unwrap_or_default(),
                        is_part,
                    },
                });
                entry.pieces.push((*x, *y, rings));
            }
        }
    }
    let mut out = Vec::new();
    for (_, mut entry) in by_id {
        let Some((outer, holes)) = stitch_tile_rings(&entry.pieces) else { continue };
        let z = entry.z;
        let ring: Vec<crate::osm::LatLon> = outer.into_iter().map(|(gx, gy)| atp::tile_latlon(gx, gy, z)).collect();
        let (clat, clon) = ll_centroid(&ring);
        if !((s..=n).contains(&clat) && (w..=e).contains(&clon)) {
            continue;
        }
        entry.fp.ring = ring;
        entry.fp.holes = holes.into_iter().map(|h| h.into_iter().map(|(gx, gy)| atp::tile_latlon(gx, gy, z)).collect()).collect();
        out.push(entry.fp);
    }
    Ok(out)
}

fn ring_iou(a: &[crate::osm::LatLon], b: &[crate::osm::LatLon]) -> f64 {
    if a.len() < 3 || b.len() < 3 {
        return 0.0;
    }
    let lat0 = a[0].0;
    let lon0 = a[0].1;
    let (ky, kx) = (111_320.0, 111_320.0 * lat0.to_radians().cos());
    let to_m = |r: &[crate::osm::LatLon]| -> Vec<area::Vec2> {
        r.iter().map(|p| area::Vec2::new(((p.1 - lon0) * kx) as f32, ((p.0 - lat0) * ky) as f32)).collect()
    };
    let (pa, pb) = (to_m(a), to_m(b));
    let share = area::geom::overlap_ratio(&pa, &pb, 12) as f64;
    let aa = area::geom::signed_area(&pa).abs() as f64;
    let ab = area::geom::signed_area(&pb).abs() as f64;
    let inter = share * aa;
    inter / (aa + ab - inter).max(1e-9)
}

fn fill_tag(tags: &mut crate::osm::Tags, k: &str, v: String) {
    if !v.is_empty() && tags.get(k).is_none_or(String::is_empty) {
        tags.insert(k.into(), v);
    }
}

fn backfill_tags(tags: &mut crate::osm::Tags, fp: &Footprint) {
    if !fp.class.is_empty() && fp.class != "yes" && tags.get("building").is_none_or(|v| v == "yes" || v.is_empty()) {
        tags.insert("building".into(), fp.class.clone());
    }
    if let Some(h) = fp.height_m {
        if !tags.contains_key("height") {
            tags.insert("height".into(), format!("{h:.1}"));
            if !fp.height_source.is_empty() {
                tags.insert("overture:height_source".into(), fp.height_source.clone());
            }
        }
    }
    if let Some(h) = fp.min_height_m {
        fill_tag(tags, "min_height", format!("{h:.1}"));
    }
    if let Some(f) = fp.floors {
        fill_tag(tags, "building:levels", format!("{f}"));
    }
    if let Some(f) = fp.min_floor {
        fill_tag(tags, "building:min_level", format!("{f}"));
    }
    if let Some(u) = fp.floors_underground {
        fill_tag(tags, "building:levels:underground", format!("{u}"));
    }
    if let Some(h) = fp.roof_height_m {
        fill_tag(tags, "roof:height", format!("{h:.1}"));
    }
    if let Some(d) = fp.roof_direction {
        fill_tag(tags, "roof:direction", format!("{d:.1}"));
    }
    if let Some(y) = fp.year_built {
        if !tags.contains_key("start_date") && !tags.contains_key("construction_date") {
            tags.insert("start_date".into(), y.to_string());
        }
    }
    if let Some(u) = fp.units {
        fill_tag(tags, "building:flats", u.to_string());
    }
    if !fp.facade_material.is_empty() && !tags.contains_key("building:material") && !tags.contains_key("building:facade:material") {
        tags.insert("building:material".into(), fp.facade_material.clone());
    }
    if !fp.facade_color.is_empty() && !tags.contains_key("building:colour") && !tags.contains_key("building:color") {
        tags.insert("building:colour".into(), fp.facade_color.clone());
    }
    if !fp.roof_color.is_empty() && !tags.contains_key("roof:colour") && !tags.contains_key("roof:color") {
        tags.insert("roof:colour".into(), fp.roof_color.clone());
    }
    for (k, v) in [
        ("roof:shape", &fp.roof_shape),
        ("roof:material", &fp.roof_material),
        ("roof:orientation", &fp.roof_orientation),
        ("overture:subtype", &fp.subtype),
        ("building:use", &fp.purpose),
    ] {
        if !v.is_empty() {
            fill_tag(tags, k, v.clone());
        }
    }
}

pub fn add_missing_buildings(osm: &mut crate::osm::Osm, fps: &[Footprint]) -> usize {
    use crate::osm::{LatLon, OsmRelation, OsmWay};
    #[derive(Clone, Copy)]
    enum Target {
        Way(usize),
        Rel(usize),
    }
    let mut existing: Vec<(Vec<LatLon>, (f64, f64, f64, f64), LatLon, Target)> = Vec::new();
    let is_building = |t: &crate::osm::Tags| t.get("building").is_some_and(|v| v != "no");
    for (i, w) in osm.ways.iter().enumerate().filter(|(_, w)| is_building(&w.tags) && w.geom.len() >= 3) {
        existing.push((w.geom.clone(), ll_bbox(&w.geom), ll_centroid(&w.geom), Target::Way(i)));
    }
    for (i, r) in osm.relations.iter().enumerate().filter(|(_, r)| is_building(&r.tags)) {
        for o in crate::osm::assemble_rings(&r.outers).into_iter().filter(|o| o.len() >= 3) {
            let bb = ll_bbox(&o);
            let c = ll_centroid(&o);
            existing.push((o, bb, c, Target::Rel(i)));
        }
    }
    let roads: Vec<LatLon> = osm.ways.iter()
        .filter(|w| w.tags.get("highway").is_some_and(|h| matches!(h.trim_end_matches("_link"), "motorway" | "trunk" | "primary" | "secondary" | "tertiary" | "residential" | "unclassified" | "living_street")) && !w.tags.contains_key("tunnel"))
        .flat_map(|w| w.geom.windows(2).flat_map(|s| {
            let n = ((s[1].0 - s[0].0).hypot(s[1].1 - s[0].1) / 3e-5).ceil().max(1.0) as usize;
            let (a, b) = (s[0], s[1]);
            (0..n).map(move |k| (a.0 + (b.0 - a.0) * k as f64 / n as f64, a.1 + (b.1 - a.1) * k as f64 / n as f64))
        }))
        .collect();
    let close = |r: &[LatLon]| {
        let mut g = r.to_vec();
        if g.first() != g.last() {
            g.push(g[0]);
        }
        g
    };
    let mut next_id = osm.ways.iter().map(|w| w.id).chain(osm.relations.iter().map(|r| r.id)).min().unwrap_or(0).min(0) - 1;
    let mut added = 0;
    for fp in fps.iter().filter(|fp| !fp.is_part && fp.ring.len() >= 3) {
        let c = ll_centroid(&fp.ring);
        let fb = ll_bbox(&fp.ring);
        let mut best: Option<(f64, Target)> = None;
        for (r, b, ec, tgt) in &existing {
            if !(b.0 <= fb.2 && fb.0 <= b.2 && b.1 <= fb.3 && fb.1 <= b.3) {
                continue;
            }
            if ll_inside(c.0, c.1, r) || ll_inside(ec.0, ec.1, &fp.ring) {
                let iou = ring_iou(&fp.ring, r);
                if best.is_none_or(|(bi, _)| iou > bi) {
                    best = Some((iou, *tgt));
                }
            }
        }
        if let Some((iou, tgt)) = best {
            if iou >= 0.45 {
                let tags = match tgt {
                    Target::Way(i) => &mut osm.ways[i].tags,
                    Target::Rel(i) => &mut osm.relations[i].tags,
                };
                backfill_tags(tags, fp);
            }
            continue;
        }
        if roads.iter().filter(|p| ll_inside(p.0, p.1, &fp.ring)).count() >= 4 {
            continue;
        }
        let mut tags = crate::osm::Tags::new();
        tags.insert("building".into(), if fp.class.is_empty() { "yes".into() } else { fp.class.clone() });
        backfill_tags(&mut tags, fp);
        tags.insert("source".into(), format!("Overture ({})", fp.source));
        if fp.holes.is_empty() {
            let idx = osm.ways.len();
            osm.ways.push(OsmWay { id: next_id, tags, geom: close(&fp.ring) });
            existing.push((fp.ring.clone(), fb, c, Target::Way(idx)));
        } else {
            let idx = osm.relations.len();
            osm.relations.push(OsmRelation {
                id: next_id,
                tags,
                outers: vec![close(&fp.ring)],
                inners: fp.holes.iter().filter(|h| h.len() >= 3).map(|h| close(h)).collect(),
            });
            existing.push((fp.ring.clone(), fb, c, Target::Rel(idx)));
        }
        next_id -= 1;
        added += 1;
    }
    let mut existing_parts: Vec<(Vec<LatLon>, (f64, f64, f64, f64), LatLon)> = osm
        .ways
        .iter()
        .filter(|w| w.tags.get("building:part").is_some_and(|v| v != "no") && w.geom.len() >= 3)
        .map(|w| (w.geom.clone(), ll_bbox(&w.geom), ll_centroid(&w.geom)))
        .collect();
    for fp in fps.iter().filter(|fp| fp.is_part && fp.ring.len() >= 3) {
        let c = ll_centroid(&fp.ring);
        let fb = ll_bbox(&fp.ring);
        let has_parent = existing.iter().any(|(r, b, _, _)| {
            b.0 <= fb.2 && fb.0 <= b.2 && b.1 <= fb.3 && fb.1 <= b.3 && ll_inside(c.0, c.1, r)
        });
        if !has_parent {
            continue;
        }
        let dup_part = existing_parts.iter().any(|(r, b, ec)| {
            b.0 <= fb.2 && fb.0 <= b.2 && b.1 <= fb.3 && fb.1 <= b.3 && (ll_inside(c.0, c.1, r) || ll_inside(ec.0, ec.1, &fp.ring)) && ring_iou(&fp.ring, r) >= 0.45
        });
        if dup_part {
            continue;
        }
        let mut tags = crate::osm::Tags::new();
        tags.insert("building:part".into(), if fp.class.is_empty() { "yes".into() } else { fp.class.clone() });
        backfill_tags(&mut tags, fp);
        tags.remove("building");
        tags.insert("source".into(), format!("Overture ({})", fp.source));
        osm.ways.push(OsmWay { id: next_id, tags, geom: close(&fp.ring) });
        existing_parts.push((fp.ring.clone(), fb, c));
        next_id -= 1;
    }
    added
}

fn clip_tile_lines(lines: &[Vec<(i64, i64)>], xyz: (u64, u64, u8), ext: f64, proj: &crate::build::Projection) -> Vec<Vec<area::Vec2>> {
    let (x, y, z) = xyz;
    lines
        .iter()
        .flat_map(|raw| {
            let pts: Vec<(f64, f64)> = raw
                .iter()
                .map(|&(px, py)| proj.project(atp::tile_latlon(x as f64 + px as f64 / ext, y as f64 + py as f64 / ext, z)))
                .collect();
            crate::found::clip_path(&pts, proj.size)
        })
        .collect()
}

fn parse_overture_speed(props: &[(String, atp::Value)]) -> Option<u16> {
    if let Some(arr) = nested(props, "speed_limits").and_then(|v| v.as_array().cloned()) {
        for item in arr {
            let max = item.get("max_speed").unwrap_or(&item);
            let Some(val) = max.get("value").and_then(Value::as_f64) else { continue };
            let unit = max.get("unit").and_then(Value::as_str).unwrap_or("km/h");
            let kph = if unit.contains("mph") { val * 1.609344 } else { val }.round() as u16;
            if (5..=160).contains(&kph) {
                return Some(kph);
            }
        }
    }
    None
}

fn parse_overture_surface(props: &[(String, atp::Value)]) -> Option<area::StreetSurface> {
    if let Some(s) = str_prop(props, "road_surface") {
        if let Some(surf) = crate::observations::surface(&s) {
            return Some(surf);
        }
        if let Ok(Value::Array(arr)) = serde_json::from_str::<Value>(&s) {
            for item in arr {
                if let Some(v) = item.get("value").and_then(Value::as_str).and_then(crate::observations::surface) {
                    return Some(v);
                }
            }
        }
    }
    None
}

fn parse_overture_flags(props: &[(String, atp::Value)]) -> (bool, bool) {
    let mut bridge = false;
    let mut cycle = false;
    if let Some(raw) = str_prop(props, "road_flags") {
        bridge |= raw.contains("is_bridge");
    }
    if let Some(raw) = str_prop(props, "subclass_rules") {
        cycle |= raw.contains("cycleway") || raw.contains("bike");
    }
    if str_prop(props, "subclass").as_deref() == Some("cycleway") {
        cycle = true;
    }
    (bridge, cycle)
}

pub fn fetch_transportation(http: &HttpClient, bbox: (f64, f64, f64, f64), proj: &crate::build::Projection) -> Result<crate::found::Found, String> {
    let tiles = read_theme_tiles(http, "transportation", bbox)?;
    let mut out = crate::found::Found {
        title: "Overture Maps transportation (ODbL)".into(),
        source: crate::authority::SourceKind::Overture,
        ..Default::default()
    };
    for (xyz, layers) in &tiles {
        for l in layers.iter().filter(|l| l.name == "segment") {
            let ext = l.extent.max(1) as f64;
            for f in &l.features {
                if f.lines.is_empty() {
                    continue;
                }
                let subtype = str_prop(&f.props, "subtype").unwrap_or_default();
                let class = str_prop(&f.props, "class").unwrap_or_default();
                let is_rail = subtype == "rail";
                if subtype != "road" && !is_rail {
                    continue;
                }
                let (bridge, cycle) = parse_overture_flags(&f.props);
                let speed_limit_kph = parse_overture_speed(&f.props);
                let surface = parse_overture_surface(&f.props);
                let lanes = str_prop(&f.props, "lanes").and_then(|s| s.parse::<u8>().ok()).filter(|v| *v > 0 && *v <= 20);
                let oneway = str_prop(&f.props, "oneway").and_then(|s| match s.as_str() {
                    "yes" | "true" | "1" => Some(true),
                    "no" | "false" | "0" => Some(false),
                    _ => None,
                });
                let name = primary_name(&f.props);
                let tram = matches!(class.as_str(), "tram" | "light_rail");
                if !is_rail && lanes.is_none() && speed_limit_kph.is_none() && surface.is_none() && !bridge && !cycle && oneway.is_none() && name.is_none() {
                    continue;
                }
                for line in clip_tile_lines(&f.lines, *xyz, ext, proj) {
                    out.streets.push(crate::found::StreetFact {
                        line,
                        width_m: None,
                        lanes,
                        speed_limit_kph,
                        name: name.clone(),
                        aadt: None,
                        surface,
                        bridge: bridge.then_some(true),
                        cycle_lane_sides: cycle.then_some(area::Sides::Both),
                        oneway,
                        rail: is_rail,
                        tram,
                    });
                }
            }
        }
    }
    Ok(out)
}

pub fn fetch_base(http: &HttpClient, bbox: (f64, f64, f64, f64), proj: &crate::build::Projection) -> Result<crate::found::Found, String> {
    let tiles = read_theme_tiles(http, "base", bbox)?;
    let mut out = crate::found::Found {
        title: "Overture Maps base infrastructure (ODbL)".into(),
        source: crate::authority::SourceKind::Overture,
        ..Default::default()
    };
    let size = proj.size as f32;
    let inside = |p: area::Vec2| p.x >= 0.0 && p.y >= 0.0 && p.x <= size && p.y <= size;
    for (xyz, layers) in &tiles {
        for l in layers.iter().filter(|l| l.name == "infrastructure") {
            let ext = l.extent.max(1) as f64;
            for f in &l.features {
                let class = str_prop(&f.props, "class").unwrap_or_default();
                let subtype = str_prop(&f.props, "subtype").unwrap_or_default();
                if f.geom_type == 1 {
                    let kind = match (subtype.as_str(), class.as_str()) {
                        (_, "power_pole" | "utility_pole" | "minor_line_pole") => Some(area::FixtureKind::UtilityPole),
                        (_, "power_tower" | "communication_tower") => Some(area::FixtureKind::Mast),
                        (_, "street_lamp") => Some(area::FixtureKind::StreetLight),
                        (_, "bus_stop") => Some(area::FixtureKind::BusStop),
                        (_, "shelter") => Some(area::FixtureKind::Shelter),
                        (_, "transformer" | "substation") => Some(area::FixtureKind::Transformer),
                        (_, "cabinet" | "utility_box") => Some(area::FixtureKind::Cabinet),
                        _ => None,
                    };
                    if let Some(kind) = kind {
                        for (lat, lon) in atp::owned_points(f, l.extent, *xyz, bbox) {
                            let p = crate::build::v2(proj.project((lat, lon)));
                            if inside(p) {
                                out.fixtures.push(area::Fixture::at(kind, p));
                            }
                        }
                    }
                } else if f.geom_type == 2 {
                    let wire = matches!(class.as_str(), "power_line" | "minor_line" | "cable" | "power_cable");
                    let barrier = match class.as_str() {
                        "guard_rail" | "cable_barrier" => Some((area::BarrierKind::GuardRail, Some(area::BarrierMaterial::Metal))),
                        "jersey_barrier" | "concrete_barrier" | "traffic_barrier" => Some((area::BarrierKind::TrafficBarrier, None)),
                        "retaining_wall" => Some((area::BarrierKind::RetainingWall, None)),
                        "wall" | "city_wall" => Some((area::BarrierKind::Wall, None)),
                        "fence" => Some((area::BarrierKind::Fence, None)),
                        "hedge" => Some((area::BarrierKind::Hedge, None)),
                        _ => None,
                    };
                    if !wire && barrier.is_none() {
                        continue;
                    }
                    for line in clip_tile_lines(&f.lines, *xyz, ext, proj) {
                        if wire {
                            out.wires.push(area::Wire { kind: area::WireKind::Power, line });
                        } else if let Some((kind, material)) = barrier {
                            out.barriers.push(area::Barrier { kind, line, height_m: None, material, form: None, colour: None, base: None });
                        }
                    }
                }
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stitch_tile_rings_reconstructs_seam_crossing_polygon_and_hole() {
        let p0 = (
            0,
            0,
            vec![
                vec![(0.5, 0.1), (1.05, 0.1), (1.05, 0.9), (0.5, 0.9)],
                vec![(0.8, 0.3), (0.8, 0.7), (1.05, 0.7), (1.05, 0.3)],
            ],
        );
        let p1 = (
            1,
            0,
            vec![
                vec![(0.95, 0.1), (1.5, 0.1), (1.5, 0.9), (0.95, 0.9)],
                vec![(0.95, 0.3), (0.95, 0.7), (1.2, 0.7), (1.2, 0.3)],
            ],
        );
        let (stitched_outer, stitched_holes) = stitch_tile_rings(&[p0, p1]).unwrap();
        assert!((signed_area_pts(&stitched_outer) - 0.8).abs() < 1e-5, "{stitched_outer:?}");
        let xs: Vec<f64> = stitched_outer.iter().map(|p| p.0).collect();
        assert!(xs.iter().copied().fold(f64::MAX, f64::min) < 0.51 && xs.iter().copied().fold(f64::MIN, f64::max) > 1.49);
        assert_eq!(stitched_holes.len(), 1);
        assert!((signed_area_pts(&stitched_holes[0]) + 0.16).abs() < 1e-5, "{stitched_holes:?}");
        let hxs: Vec<f64> = stitched_holes[0].iter().map(|p| p.0).collect();
        assert!(hxs.iter().copied().fold(f64::MAX, f64::min) < 0.81 && hxs.iter().copied().fold(f64::MIN, f64::max) > 1.19);
    }

    #[test]
    fn enrich_or_add_backfills_overlapping_osm_and_attaches_parts() {
        let ring = vec![(42.0, -71.0), (42.0, -70.9998), (42.0002, -70.9998), (42.0002, -71.0)];
        let mut closed = ring.clone();
        closed.push(ring[0]);
        let mut tags = crate::osm::Tags::new();
        tags.insert("building".into(), "yes".into());
        tags.insert("roof:shape".into(), "gabled".into());
        let mut osm = crate::osm::Osm {
            ways: vec![crate::osm::OsmWay { id: 1, tags, geom: closed }],
            ..Default::default()
        };
        let parent = Footprint {
            ring: ring.clone(),
            height_m: Some(11.5),
            floors: Some(3.0),
            floors_underground: Some(1.0),
            class: "apartments".into(),
            roof_shape: "flat".into(),
            roof_material: "slate".into(),
            facade_material: "brick".into(),
            facade_color: "terracotta".into(),
            roof_color: "charcoal".into(),
            roof_orientation: "along".into(),
            ..Default::default()
        };
        let part = Footprint {
            ring: vec![(42.00002, -70.99998), (42.00002, -70.99988), (42.00012, -70.99988), (42.00012, -70.99998)],
            height_m: Some(6.0),
            facade_material: "stone".into(),
            facade_color: "cream".into(),
            is_part: true,
            ..Default::default()
        };
        let added = add_missing_buildings(&mut osm, &[parent, part]);
        assert_eq!(added, 0);
        assert_eq!(osm.ways[0].tags.get("building").map(String::as_str), Some("apartments"));
        assert_eq!(osm.ways[0].tags.get("height").map(String::as_str), Some("11.5"));
        assert_eq!(osm.ways[0].tags.get("building:levels").map(String::as_str), Some("3"));
        assert_eq!(osm.ways[0].tags.get("building:levels:underground").map(String::as_str), Some("1"));
        assert_eq!(osm.ways[0].tags.get("roof:shape").map(String::as_str), Some("gabled"));
        assert_eq!(osm.ways[0].tags.get("building:colour").map(String::as_str), Some("terracotta"));
        assert_eq!(osm.ways[0].tags.get("roof:colour").map(String::as_str), Some("charcoal"));
        assert_eq!(osm.ways.len(), 2);
        assert_eq!(osm.ways[1].tags.get("building:part").map(String::as_str), Some("yes"));
        assert_eq!(osm.ways[1].tags.get("building:material").map(String::as_str), Some("stone"));
    }
}
