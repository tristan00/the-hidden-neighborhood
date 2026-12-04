
use crate::atp::{self, BrandPoint, FetchInfo, Run};
use crate::net::HttpClient;
use serde_json::Value;
use std::time::Instant;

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

pub fn pmtiles_url(release: &str) -> String {
    format!("https://tiles.overturemaps.org/{release}/places.pmtiles")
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

pub fn place_point(props: &[(String, atp::Value)], lat: f64, lon: f64) -> Option<BrandPoint> {
    let get = |k: &str| props.iter().find(|(pk, _)| pk == k).map(|(_, v)| v.text()).unwrap_or_default();
    let status = get("operating_status");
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
    let mut name = get("@name");
    if name.is_empty() {
        name = nested(props, "names").as_ref().and_then(|n| n.get("primary")).and_then(Value::as_str).unwrap_or("").to_string();
    }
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
        name,
        category: osm_category(
            nested(props, "taxonomy").as_ref().and_then(|t| t.get("primary")).and_then(Value::as_str).unwrap_or(""),
            &get("basic_category"),
        ),
        opening_hours: String::new(),
        source: format!("overture:{}", if datasets.is_empty() { "unknown".to_string() } else { datasets.join("+") }),
    })
}

pub fn fetch(http: &HttpClient, bbox: (f64, f64, f64, f64)) -> Result<Vec<BrandPoint>, String> {
    let t = Instant::now();
    let release = latest_release(http)?;
    let url = pmtiles_url(&release);
    let mut info = FetchInfo {
        run: Some(Run { run_id: release.clone(), pmtiles_url: url.clone(), start_time: String::new(), end_time: String::new() }),
        ..Default::default()
    };
    let tiles = atp::read_tiles(http, &url, bbox, &mut info)?;
    atp::note_keys(&tiles, bbox, &mut info);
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
    info.secs = t.elapsed().as_secs_f64();
    Ok(points)
}


pub fn buildings_url(release: &str) -> String {
    format!("https://tiles.overturemaps.org/{release}/buildings.pmtiles")
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Footprint {
    pub ring: Vec<crate::osm::LatLon>,
    pub holes: Vec<Vec<crate::osm::LatLon>>,
    pub height_m: Option<f64>,
    pub floors: Option<f64>,
    pub class: String,
    pub source: String,
    pub subtype: String,
    pub roof_shape: String,
    pub roof_height_m: Option<f64>,
    pub roof_material: String,
    pub facade_material: String,
    pub height_source: String,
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
    let release = latest_release(http)?;
    let url = buildings_url(&release);
    let mut info = FetchInfo::default();
    let tiles = atp::read_tiles(http, &url, bbox, &mut info)?;
    let (s, w, n, e) = bbox;
    struct Entry {
        z: u8,
        pieces: Vec<(u64, u64, Vec<Vec<(f64, f64)>>)>,
        fp: Footprint,
    }
    let mut by_id: std::collections::BTreeMap<String, Entry> = std::collections::BTreeMap::new();
    for ((x, y, z), layers) in &tiles {
        for l in layers.iter().filter(|l| l.name == "building") {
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
                let id = prop("id").unwrap_or_else(|| format!("{x}/{y}/{}", f.id));
                let entry = by_id.entry(id).or_insert_with(|| Entry {
                    z: *z,
                    pieces: Vec::new(),
                    fp: Footprint {
                        ring: Vec::new(),
                        holes: Vec::new(),
                        height_m: num("height"),
                        floors: num("num_floors"),
                        class: prop("class").unwrap_or_default(),
                        source: prop("@geometry_source").unwrap_or_default(),
                        subtype: prop("subtype").unwrap_or_default(),
                        roof_shape: prop("roof_shape").unwrap_or_default(),
                        roof_height_m: num("roof_height"),
                        roof_material: prop("roof_material").unwrap_or_default(),
                        facade_material: prop("facade_material").unwrap_or_default(),
                        height_source: prop("@height_source").unwrap_or_default(),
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

pub fn add_missing_buildings(osm: &mut crate::osm::Osm, fps: &[Footprint]) -> usize {
    use crate::osm::{LatLon, OsmRelation, OsmWay};
    let mut existing: Vec<(Vec<LatLon>, (f64, f64, f64, f64), LatLon)> = Vec::new();
    let is_building = |t: &crate::osm::Tags| t.get("building").is_some_and(|v| v != "no");
    for w in osm.ways.iter().filter(|w| is_building(&w.tags) && w.geom.len() >= 3) {
        existing.push((w.geom.clone(), ll_bbox(&w.geom), ll_centroid(&w.geom)));
    }
    for r in osm.relations.iter().filter(|r| is_building(&r.tags)) {
        for o in crate::osm::assemble_rings(&r.outers).into_iter().filter(|o| o.len() >= 3) {
            let bb = ll_bbox(&o);
            let c = ll_centroid(&o);
            existing.push((o, bb, c));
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
    let mut next_id = -1i64;
    let mut added = 0;
    for fp in fps {
        let c = ll_centroid(&fp.ring);
        let fb = ll_bbox(&fp.ring);
        let covered = existing.iter().any(|(r, b, ec)| {
            let overlap = b.0 <= fb.2 && fb.0 <= b.2 && b.1 <= fb.3 && fb.1 <= b.3;
            overlap && (ll_inside(c.0, c.1, r) || ll_inside(ec.0, ec.1, &fp.ring))
        });
        let on_road = || roads.iter().filter(|p| ll_inside(p.0, p.1, &fp.ring)).count() >= 4;
        if covered || on_road() {
            continue;
        }
        let mut tags = crate::osm::Tags::new();
        tags.insert("building".into(), if fp.class.is_empty() { "yes".into() } else { fp.class.clone() });
        if let Some(h) = fp.height_m {
            tags.insert("height".into(), format!("{h:.1}"));
        }
        if let Some(f) = fp.floors {
            tags.insert("building:levels".into(), format!("{f}"));
        }
        for (k, v) in [("roof:shape", &fp.roof_shape), ("roof:material", &fp.roof_material), ("building:material", &fp.facade_material), ("overture:subtype", &fp.subtype), ("overture:height_source", &fp.height_source)] {
            if !v.is_empty() {
                tags.insert(k.into(), v.clone());
            }
        }
        if let Some(h) = fp.roof_height_m {
            tags.insert("roof:height".into(), format!("{h:.1}"));
        }
        tags.insert("source".into(), format!("Overture ({})", fp.source));
        let close = |r: &[LatLon]| {
            let mut g = r.to_vec();
            if g.first() != g.last() {
                g.push(g[0]);
            }
            g
        };
        if fp.holes.is_empty() {
            osm.ways.push(OsmWay { id: next_id, tags, geom: close(&fp.ring) });
        } else {
            osm.relations.push(OsmRelation {
                id: next_id,
                tags,
                outers: vec![close(&fp.ring)],
                inners: fp.holes.iter().filter(|h| h.len() >= 3).map(|h| close(h)).collect(),
            });
        }
        existing.push((fp.ring.clone(), fb, c));
        next_id -= 1;
        added += 1;
    }
    added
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
    fn add_missing_buildings_dedups_assembled_multipolygons_and_keeps_holes() {
        let mut osm = crate::osm::Osm::default();
        let mut tags = crate::osm::Tags::new();
        tags.insert("building".into(), "yes".into());
        osm.relations.push(crate::osm::OsmRelation {
            id: 1,
            tags,
            outers: vec![
                vec![(42.0, -71.0), (42.0, -70.9998)],
                vec![(42.0, -70.9998), (42.0002, -70.9998)],
                vec![(42.0002, -70.9998), (42.0002, -71.0)],
                vec![(42.0002, -71.0), (42.0, -71.0)],
            ],
            inners: Vec::new(),
        });
        let dup = Footprint {
            ring: vec![(42.0, -71.0), (42.0, -70.9998), (42.0002, -70.9998), (42.0002, -71.0)],
            ..Default::default()
        };
        let holed = Footprint {
            ring: vec![(42.001, -71.0), (42.001, -70.9995), (42.0015, -70.9995), (42.0015, -71.0)],
            holes: vec![vec![(42.0011, -70.9999), (42.0011, -70.9996), (42.0014, -70.9996), (42.0014, -70.9999)]],
            ..Default::default()
        };
        assert_eq!(add_missing_buildings(&mut osm, &[dup, holed]), 1);
        assert!(osm.ways.is_empty());
        assert_eq!(osm.relations.len(), 2);
        assert_eq!(osm.relations[1].inners.len(), 1);
    }
}
