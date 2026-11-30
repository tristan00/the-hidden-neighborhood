use crate::scene::Scene;
use std::path::Path;

struct Job {
    lat: f64,
    lon: f64,
    osm: crate::osm::Osm,
}

fn job(dir: &Path, lat: f64, lon: f64) -> Job {
    let text = std::fs::read_to_string(dir.join("osm.json")).unwrap();
    let mut osm = crate::osm::parse(&text).unwrap();
    let j = crate::json::parse(&std::fs::read_to_string(dir.join("overture.json")).unwrap()).unwrap();
    let s = |o: &crate::json::Json, k: &str| o.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
    let fps: Vec<crate::overture::Footprint> = j
        .as_arr()
        .unwrap()
        .iter()
        .map(|o| crate::overture::Footprint {
            ring: o.get("ring").unwrap().as_arr().unwrap().iter().map(|p| {
                let p = p.as_arr().unwrap();
                (p[0].as_f64().unwrap(), p[1].as_f64().unwrap())
            }).collect(),
            floors: o.get("floors").and_then(|v| v.as_f64()).filter(|v| *v > 0.0),
            class: s(o, "class"),
            source: s(o, "source"),
            subtype: s(o, "subtype"),
            ..Default::default()
        })
        .collect();
    let mut keep = Vec::new();
    for f in fps {
        let mut tags = crate::osm::Tags::new();
        let class = if f.class.is_empty() || f.class == "None" { if f.subtype == "residential" { "residential".into() } else { "yes".to_string() } } else { f.class.clone() };
        tags.insert("building".into(), class);
        if let Some(l) = f.floors {
            tags.insert("building:levels".into(), format!("{l}"));
        }
        let mut geom = f.ring.clone();
        geom.push(geom[0]);
        keep.push(crate::osm::OsmWay { id: 0, tags, geom });
    }
    osm.ways.extend(keep);
    Job { lat, lon, osm }
}

fn near(osm: &crate::osm::Osm, (s, w, n, e): (f64, f64, f64, f64)) -> crate::osm::Osm {
    let hit = |g: &[crate::osm::LatLon]| {
        let b = g.iter().fold((f64::MAX, f64::MAX, f64::MIN, f64::MIN), |b, p| (b.0.min(p.0), b.1.min(p.1), b.2.max(p.0), b.3.max(p.1)));
        b.0 <= n && b.2 >= s && b.1 <= e && b.3 >= w
    };
    crate::osm::Osm { nodes: Vec::new(), ways: osm.ways.iter().filter(|w| hit(&w.geom)).cloned().collect(), relations: Vec::new() }
}

fn scene(j: &Job, dx: f64, dy: f64, size: f64, whole: f64) -> Scene {
    let outer = crate::build::Projection::with_size(j.lat, j.lon, whole);
    let (lat, lon) = outer.unproject(dx + size / 2.0, dy + size / 2.0);
    let proj = crate::build::Projection::with_size(lat, lon, size);
    let region = crate::region::region_code(lat, lon);
    let mut m = crate::build::build_scene(&near(&j.osm, proj.bbox()), &proj, region, "");
    crate::real::drop_duplicate_buildings(&mut m);
    m
}

pub fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let dir = Path::new(&a[1]);
    let (lat, lon, whole): (f64, f64, f64) = (a[2].parse().unwrap(), a[3].parse().unwrap(), a[4].parse().unwrap());
    let j = job(dir, lat, lon);
    match a[0].as_str() {
        "roles" => {
            let hide = |osm: &crate::osm::Osm| {
                let mut osm = osm.clone();
                for w in osm.ways.iter_mut().filter(|w| w.tags.contains_key("building")) {
                    w.tags.insert("truth".into(), w.tags["building"].clone());
                    w.tags.insert("building".into(), "yes".into());
                    w.tags.remove("building:levels");
                }
                osm
            };
            let hidden = Job { lat, lon, osm: hide(&j.osm) };
            let sq = 400.0;
            let k = (whole / sq) as usize;
            let mut rows = Vec::new();
            for r in 0..k {
                for c in 0..k {
                    let (dx, dy) = (c as f64 * sq, whole - (r + 1) as f64 * sq);
                    let m = scene(&hidden, dx, dy, sq, whole);
                    let t = scene(&j, dx, dy, sq, whole);
                    let feats = crate::roles::features(&m);
                    for (b, f) in m.buildings.iter().zip(feats) {
                        let c = area::geom::centroid(&b.footprint);
                        if c.x < 2.0 || c.y < 2.0 || c.x > sq as f32 - 2.0 || c.y > sq as f32 - 2.0 {
                            continue;
                        }
                        let Some(o) = t.buildings.iter().find(|o| o.footprint == b.footprint) else { continue };
                        rows.push(format!("[{:.1},{:.1},\"{:?}\",\"{:?}\",{:?}]", c.x as f64 + dx, c.y as f64 + dy, b.kind, o.kind, f));
                    }
                }
            }
            std::fs::write(&a[5], format!("[{}]", rows.join(",\n"))).unwrap();
        }
        "storeys" => {
            let raw = std::fs::read(&a[5]).unwrap();
            let f = |i: usize, k: usize| f32::from_le_bytes(raw[i * 16 + k * 4..i * 16 + k * 4 + 4].try_into().unwrap());
            let tile = 400.0f64;
            let mut bins: std::collections::HashMap<(usize, usize), Vec<crate::lidar::Point>> = Default::default();
            for i in 0..raw.len() / 16 {
                let (x, y) = (f(i, 0) as f64, f(i, 1) as f64);
                if x < 0.0 || y < 0.0 || x >= whole || y >= whole {
                    continue;
                }
                let (c, r) = ((x / tile) as usize, (y / tile) as usize);
                let at = crate::lidar::Point { x: (x - c as f64 * tile) as f32, y: (y - r as f64 * tile) as f32, z: f(i, 2), class: raw[i * 16 + 12], ret: raw[i * 16 + 13], nret: raw[i * 16 + 14] };
                bins.entry((c, r)).or_default().push(at);
            }
            for ((c, r), points) in bins {
                let (dx, dy) = (c as f64 * tile, r as f64 * tile);
                let mut m = scene(&j, dx, dy, tile, whole);
                let cloud = crate::lidar::Cloud { raw_points: points.len() as u64, points, size: tile, work_unit: "x".into(), year: 2020, date: String::new(), raster: false };
                std::env::set_var("AREA_DESCRIBER_DUMP", Path::new(&a[6]).join(format!("{dx}_{dy}")));
                crate::real::apply_lidar(&mut m, &cloud, &mut Vec::new(), None, crate::models::Country::Other);
            }
        }
        other => panic!("{other}"),
    }
}
