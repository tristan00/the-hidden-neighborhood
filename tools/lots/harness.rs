use crate::scene::{Scene, Vec2};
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

fn ring_json(p: &[Vec2], dx: f64, dy: f64) -> String {
    format!("[{}]", p.iter().map(|q| format!("[{:.2},{:.2}]", q.x as f64 + dx, q.y as f64 + dy)).collect::<Vec<_>>().join(","))
}

pub fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let dir = Path::new(&a[1]);
    let (lat, lon, whole): (f64, f64, f64) = (a[2].parse().unwrap(), a[3].parse().unwrap(), a[4].parse().unwrap());
    let j = job(dir, lat, lon);
    match a[0].as_str() {
        "vec" => {
            let tile = 500.0f64;
            let k = (whole / tile) as usize;
            let t = (tile / crate::planes::MPP as f64) as usize;
            let n = k * t;
            let pad = 50.0;
            let mut out = vec![0u8; crate::planes::VEC * n * n];
            for r in 0..k {
                for c in 0..k {
                    let (dx, dy) = (c as f64 * tile, whole - (r + 1) as f64 * tile);
                    let m = scene(&j, dx - pad, dy - pad, tile + 2.0 * pad, whole);
                    let (s, p) = crate::planes::vectors(&m);
                    let o = (pad / crate::planes::MPP as f64) as usize;
                    for pl in 0..crate::planes::VEC {
                        for y in 0..t {
                            let src = pl * s * s + (y + o) * s + o;
                            let dst = pl * n * n + (r * t + y) * n + c * t;
                            out[dst..dst + t].copy_from_slice(&p[src..src + t]);
                        }
                    }
                }
            }
            std::fs::write(dir.join("vec.bin"), out).unwrap();
        }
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
        "streets" => {
            let sq = 400.0f64;
            let k = (whole / sq) as usize;
            let n = (sq / crate::planes::MPP as f64) as usize;
            let big = (whole / crate::planes::MPP as f64) as usize;
            let (truth, pred) = (std::fs::read(&a[6]).unwrap(), std::fs::read(&a[7]).unwrap());
            let mut rows = Vec::new();
            for r in 0..k {
                for c in 0..k {
                    let crop = |v: &[u8]| -> Vec<u8> { (0..n).flat_map(|y| v[(r * n + y) * big + c * n..(r * n + y) * big + (c + 1) * n].iter().copied()).collect() };
                    let m = scene(&j, c as f64 * sq, whole - (r + 1) as f64 * sq, sq, whole);
                    let (t, q) = (crop(&truth), crop(&pred));
                    for road in m.roads.iter().filter(|w| !w.service && area::geom::line_length(&w.points) >= 40.0) {
                        let show = |s: Option<crate::cross::Section>| s.map_or("null".into(), |s| format!("[{:.2},{:.2},{:.2},\"{:?}\",{}]", s.width, s.verge, s.walk, s.sides, s.stations));
                        rows.push(format!("{{\"truth\":{},\"pred\":{},\"default\":{:.2}}}", show(crate::cross::section(&m, road, n, &t)), show(crate::cross::section(&m, road, n, &q)), road.width));
                    }
                }
            }
            std::fs::write(&a[5], format!("[{}]", rows.join(",\n"))).unwrap();
        }
        "describe" => {
            let (dx, dy, sq): (f64, f64, f64) = (a[5].parse().unwrap(), a[6].parse().unwrap(), 400.0);
            let (la, lo) = crate::build::Projection::with_size(lat, lon, whole).unproject(dx + sq / 2.0, dy + sq / 2.0);
            let text = std::fs::read_to_string(dir.join("osm.json")).unwrap();
            let rings: Vec<crate::overture::Footprint> = j.osm.ways.iter().filter(|w| w.tags.contains_key("building")).map(|w| crate::overture::Footprint { ring: w.geom[..w.geom.len() - 1].to_vec(), class: w.tags["building"].clone(), source: "x".into(), ..Default::default() }).collect();
            let big = (whole / 0.5) as usize;
            let n = (sq / 0.5) as usize;
            let img = std::fs::read(&a[8]).unwrap();
            let (r0, c0) = (((whole - dy - sq) / 0.5) as usize, (dx / 0.5) as usize);
            let px = |b: usize, i: usize| img[(b * big + r0 + i / n) * big + c0 + i % n];
            let rgb: Vec<u8> = (0..n * n).flat_map(|i| [px(0, i), px(1, i), px(2, i)]).collect();
            let nir: Vec<u8> = (0..n * n).map(|i| px(3, i)).collect();
            let aerial = crate::aerial::Aerial { w: n, h: n, size: sq, rgb, nir, date: String::new(), items: String::new() };
            let photo = aerial.rgb.iter().any(|v| *v > 0);
            let src = crate::Sources { overpass: &text, parcels: None, aerial: photo.then_some(&aerial), lidar: None, fine: None, places: None, buildings: Some(&rings), street_points: None, fr_buildings: None, ch: None, de: None, lod2: None, british_buildings: None, curbs: None, sidewalks: None };
            let t = std::time::Instant::now();
            let area = crate::describe_from(la, lo, sq, &src).unwrap();
            eprintln!("{:.1} s; {} properties, {} with a home, {} surveyed, {} buildings outside lots, known lot lines {}", t.elapsed().as_secs_f32(), area.properties.len(), area.properties.iter().filter(|p| p.lot.residential).count(), area.properties.iter().filter(|p| p.lot.surveyed).count(), area.buildings.len(), area.known.lot_lines);
            std::fs::write(&a[7], area.to_json()).unwrap();
        }
        "lots" | "model" => {
            let sq: f64 = a[5].parse().unwrap();
            let k = (whole / sq) as usize;
            let n = (sq / crate::planes::MPP as f64) as usize;
            let big = (whole / crate::planes::MPP as f64) as usize;
            let bytes = std::fs::read(&a[7]).unwrap();
            let net = (a[0] == "model").then(|| crate::unet::Net::parse(&std::fs::read(&a[8]).unwrap()).unwrap());
            let mut rows = Vec::new();
            for r in 0..k {
                for c in 0..k {
                    let (dx, dy) = (c as f64 * sq, whole - (r + 1) as f64 * sq);
                    let m = scene(&j, dx, dy, sq, whole);
                    let crop = |planes: usize| -> Vec<u8> {
                        let mut v = vec![0u8; planes * n * n];
                        for p in 0..planes {
                            for y in 0..n {
                                let o = (p * big + r * n + y) * big + c * n;
                                v[(p * n + y) * n..(p * n + y + 1) * n].copy_from_slice(&bytes[o..o + n]);
                            }
                        }
                        v
                    };
                    let t = std::time::Instant::now();
                    let prob: Vec<f32> = match &net {
                        Some(net) => {
                            let mut x = crop(crate::planes::IN - crate::planes::VEC);
                            x.extend(crate::planes::vectors(&m).1);
                            crate::lot_net::probabilities(net, n, &x)
                        }
                        None => {
                            let s = n * n;
                            let o = (r * k + c) * 3 * s;
                            bytes[o..o + 3 * s].iter().map(|&v| v as f32 / 255.0).collect()
                        }
                    };
                    let lots: Vec<String> = crate::partition::lots(n, &prob, &m, &vec![1; n * n]).iter().map(|l| ring_json(l, dx, dy)).collect();
                    if r == 0 && c == 0 {
                        eprintln!("{:.1} s a square", t.elapsed().as_secs_f32());
                    }
                    let homes: Vec<String> = m.buildings.iter().filter(|b| matches!(b.kind, crate::scene::BuildingKind::House | crate::scene::BuildingKind::Terrace | crate::scene::BuildingKind::Apartments)).map(|b| ring_json(&b.footprint, dx, dy)).collect();
                    rows.push(format!("{{\"x\":{dx},\"y\":{dy},\"homes\":[{}],\"lots\":[{}]}}", homes.join(","), lots.join(",")));
                }
            }
            std::fs::write(&a[6], format!("[{}]", rows.join(",\n"))).unwrap();
        }
        "classes" => {
            let sq = 400.0f64;
            let k = (whole / sq) as usize;
            let (photo, height) = (std::fs::read(&a[6]).unwrap(), std::fs::read(&a[7]).unwrap());
            let pn = (photo.len() as f64 / 4.0).sqrt().round() as usize;
            let pm = whole / pn as f64;
            let hn = (height.len() as f64).sqrt().round() as usize;
            let hm = whole / hn as f64;
            let n = (sq / 0.5) as usize;
            let big = (whole / 0.5) as usize;
            let mut out = vec![255u8; big * big];
            for r in 0..k {
                for c in 0..k {
                    let (dx, dy) = (c as f64 * sq, whole - (r + 1) as f64 * sq);
                    let m = scene(&j, dx, dy, sq, whole);
                    let w = (sq / pm).round() as usize;
                    let (r0, c0) = ((r as f64 * sq / pm).round() as usize, (c as f64 * sq / pm).round() as usize);
                    let (mut rgb, mut nir) = (vec![0u8; w * w * 3], vec![0u8; w * w]);
                    for y in 0..w.min(pn - r0) {
                        for x in 0..w.min(pn - c0) {
                            let o = ((r0 + y) * pn + c0 + x) * 4;
                            rgb[(y * w + x) * 3..(y * w + x) * 3 + 3].copy_from_slice(&photo[o..o + 3]);
                            nir[y * w + x] = photo[o + 3];
                        }
                    }
                    let aerial = crate::aerial::Aerial { w, h: w, size: sq, rgb, nir, date: String::new(), items: String::new() };
                    let b = crate::lidar::BUFFER_M as f64;
                    let rn = ((sq + 2.0 * b) / hm).round() as usize;
                    let top: Vec<f32> = (0..rn * rn)
                        .map(|i| {
                            let (y, x) = (r as f64 * sq - b + (i / rn) as f64 * hm, c as f64 * sq - b + (i % rn) as f64 * hm);
                            if y < 0.0 || x < 0.0 || y >= whole || x >= whole { 0.0 } else { height[(y / hm) as usize * hn + (x / hm) as usize] as f32 * 0.1 }
                        })
                        .collect();
                    let dtm = crate::elevation::Raster { w: rn, h: rn, v: vec![0.0; rn * rn] };
                    let cloud = crate::elevation::raster_cloud(&crate::elevation::Raster { w: rn, h: rn, v: top }, &dtm, sq, "x", 2020);
                    let ndsm = crate::models::Ndsm::of(&cloud, &m);
                    let registered = crate::detect::register(&aerial, &m).0;
                    let (gn, planes) = crate::planes::input(&m, Some(&registered), Some(&ndsm));
                    let ground = crate::ground::classify(gn, &planes);
                    let d = crate::detect::detect(&aerial, &m, ground.as_ref());
                    for y in 0..n {
                        for x in 0..n {
                            let p = Vec2::new((x as f32 + 0.5) * 0.5, sq as f32 - (y as f32 + 0.5) * 0.5);
                            out[(r * n + y) * big + c * n + x] = d.classes.class_at(p).map_or(255, |v| v as u8);
                        }
                    }
                }
            }
            std::fs::write(&a[5], out).unwrap();
        }
        other => panic!("{other}"),
    }
}
