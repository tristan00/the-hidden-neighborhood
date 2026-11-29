use crate::{build::{clip_polygon_pub, Projection}, ign_lidar::Affine, net, scene::{Building, BuildingKind, RoofShape, Scene, Source, Vec2, WallKind}};
use area::geom::{bbox, centroid, point_in_polygon, signed_area};
use std::path::Path;

pub fn covers(lat: f64, lon: f64) -> bool {
    (47.27..=50.57).contains(&lat) && (8.97..=13.84).contains(&lon)
}

fn element<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let start = text.find(&format!("<{name}"))?;
    let tail = &text[start..];
    let content = &tail[tail.find('>')? + 1..];
    Some(&content[..content.find(&format!("</{name}>"))?])
}

fn attribute(text: &str, name: &str) -> Option<f32> {
    let tail = text.split_once(&format!("name=\"{name}\""))?.1;
    element(tail, "gen:value")?.trim().parse().ok()
}

fn positions(text: &str) -> Vec<[f64; 3]> {
    let Some(values) = element(text, "gml:posList") else { return Vec::new() };
    let values: Vec<_> = values.split_whitespace().filter_map(|v| v.parse::<f64>().ok()).collect();
    if values.len() % 3 != 0 { return Vec::new(); }
    values.as_chunks::<3>().0.iter().map(|v| [v[0], v[1], v[2]]).collect()
}

fn model(text: &str, proj: &Projection, affine: &Affine) -> Option<Building> {
    let ground = positions(element(text, "bldg:GroundSurface")?);
    let first = ground.first()?;
    let points: Vec<_> = ground.iter().map(|p| affine.to_map(p[0], p[1])).collect();
    let clipped = clip_polygon_pub(&points, proj.size);
    let footprint: Vec<_> = clipped.into_iter().map(|p| Vec2::new(p.0 as f32, p.1 as f32)).collect();
    if footprint.len() < 3 || signed_area(&footprint).abs() < 4.0 { return None; }
    let base = attribute(text, "HoeheGrund").unwrap_or(first[2] as f32);
    let roof: Vec<_> = text.split("<bldg:RoofSurface").skip(1).flat_map(positions).collect();
    let top = attribute(text, "HoeheDach").or_else(|| roof.iter().map(|v| v[2] as f32).max_by(f32::total_cmp))?;
    let eave = attribute(text, "NiedrigsteTraufeDesGebaeudes").or_else(|| roof.iter().map(|v| v[2] as f32).min_by(f32::total_cmp))?;
    if !(0.5..150.0).contains(&(eave - base)) || top < eave || top - base > 200.0 { return None; }
    let function = element(text, "bldg:function").unwrap_or("").rsplit('_').next().unwrap_or("");
    let kind = match function {
        "1000" | "1010" | "1020" | "1030" => BuildingKind::House,
        "2463" => BuildingKind::Garage,
        "2740" | "2741" | "2742" | "3272" => BuildingKind::Greenhouse,
        "2723" | "2724" | "2726" | "2732" | "3281" => BuildingKind::Shed,
        _ => BuildingKind::Other,
    };
    let mut b = Building::new(kind, footprint, eave - base);
    b.height_measured = true;
    b.ground_elevation_m = Some(base);
    b.source = Source::Parcels;
    b.roof.source = Source::Parcels;
    b.roof.rise_m = top - eave;
    b.roof_faces = text.split("<bldg:RoofSurface").skip(1).filter_map(|surface| {
        let points = positions(surface);
        let mut vertices: Vec<_> = points.iter().map(|p| { let (x, y) = affine.to_map(p[0], p[1]); [x as f32, y as f32, p[2] as f32 - base] }).collect();
        if vertices.first() == vertices.last() { vertices.pop(); }
        let face = area::RoofFace { vertices };
        if !valid_face(&face, eave - base, top - base) {
            let id = surface.split_once("gml:id=\"").and_then(|s| s.1.split_once('"')).map_or("unknown", |s| s.0);
            eprintln!("area_describer: Bavaria LoD2 rejected inconsistent roof facet {id}");
            return None;
        }
        clip_face(face, proj.size as f32)
    }).collect();
    b.roof.shape = match element(text, "bldg:roofType").unwrap_or("").trim() {
        "1000" => RoofShape::Flat,
        "2100" => RoofShape::Skillion,
        "3100" => RoofShape::Gabled,
        "3200" => RoofShape::Hipped,
        "3300" => RoofShape::HalfHip,
        "3400" => RoofShape::Mansard,
        "3500" => RoofShape::Pyramid,
        _ => RoofShape::Complex,
    };
    if b.kind == BuildingKind::Greenhouse { b.wall = Some(WallKind::Glass); }
    let high: Vec<_> = roof.iter().filter(|p| top as f64 - p[2] < 0.2).map(|p| affine.to_map(p[0], p[1])).collect();
    let mut longest = 0.0;
    for a in &high {
        for q in &high {
            let (dx, dy) = (q.0 - a.0, q.1 - a.1);
            let len = dx.hypot(dy);
            if len > longest { longest = len; b.roof.ridge_dir = Vec2::new((dx / len) as f32, (dy / len) as f32); }
        }
    }
    Some(b)
}

pub(crate) fn valid_face(face: &area::RoofFace, eave: f32, ridge: f32) -> bool {
    let Some([a, b, c]) = face.plane() else { return false };
    a.hypot(b) <= 5.7 && face.vertices.iter().all(|v| v.iter().all(|v| v.is_finite()) && v[2] >= eave - 0.75 && v[2] <= ridge + 0.5 && (a * v[0] + b * v[1] + c - v[2]).abs() <= 0.15)
}

pub(crate) fn clip_face(face: area::RoofFace, size: f32) -> Option<area::RoofFace> {
    let mut vertices = face.vertices;
    for (axis, upper) in [(0, false), (0, true), (1, false), (1, true)] {
        let distance = |v: [f32; 3]| if upper { size - v[axis] } else { v[axis] };
        let input = std::mem::take(&mut vertices);
        for i in 0..input.len() {
            let (a, b) = (input[i], input[(i + 1) % input.len()]);
            let (da, db) = (distance(a), distance(b));
            if da >= 0.0 { vertices.push(a); }
            if (da >= 0.0) != (db >= 0.0) {
                let t = da / (da - db);
                vertices.push([a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1]), a[2] + t * (b[2] - a[2])]);
            }
        }
        if vertices.len() < 3 { return None; }
    }
    let footprint: Vec<_> = vertices.iter().map(|p| Vec2::new(p[0], p[1])).collect();
    (signed_area(&footprint).abs() > 0.05).then_some(area::RoofFace { vertices })
}

fn parse(text: &str, proj: &Projection) -> Result<Vec<Building>, String> {
    if !text.contains("CityModel") || !text.contains("UTM32") { return Err("Bavaria LoD2: expected UTM32 CityGML".into()); }
    let affine = Affine::with(proj, |lat, lon| crate::de::utm(lat, lon, 32));
    let mut models = Vec::new();
    for member in text.split("<cityObjectMember>").skip(1) {
        if member.contains("<bldg:BuildingPart") {
            for part in member.split("<bldg:BuildingPart").skip(1) {
                if let Some(m) = model(part, proj, &affine) { models.push(m); }
            }
        } else if let Some(m) = model(member, proj, &affine) { models.push(m); }
    }
    Ok(models)
}

pub fn fetch(proj: &Projection, cache: &Path) -> Result<Vec<Building>, String> {
    let affine = Affine::with(proj, |lat, lon| crate::de::utm(lat, lon, 32));
    let corners = [(0.0, 0.0), (proj.size, 0.0), (0.0, proj.size), (proj.size, proj.size)].map(|p| affine.to_l93(p.0, p.1));
    let range = |axis: usize| {
        let values: Vec<_> = corners.iter().map(|p| if axis == 0 { p.0 } else { p.1 }).collect();
        ((values.iter().copied().fold(f64::INFINITY, f64::min) / 2000.0).floor() as u32, (values.iter().copied().fold(f64::NEG_INFINITY, f64::max) / 2000.0).floor() as u32)
    };
    let ((e0, e1), (n0, n1)) = (range(0), range(1));
    let mut models = Vec::new();
    for e in e0..=e1 {
        for n in n0..=n1 {
            let name = format!("{}_{}.gml", e * 2, n * 2);
            let path = cache.join("bavaria_lod2").join(&name);
            match net::cached(&path, || net::get_retry(&format!("https://download1.bayernwolke.de/a/lod2/citygml/{name}"), 120, 2))
                .and_then(|b| parse(&String::from_utf8_lossy(&b), proj)) {
                Ok(v) => models.extend(v),
                Err(e) => eprintln!("area_describer: Bavaria LoD2 tile {name}: {e}"),
            }
        }
    }
    if models.is_empty() { Err("Bavaria LoD2: no buildings returned over requested square".into()) } else { Ok(models) }
}

fn overlap(a: &[Vec2], b: &[Vec2]) -> f32 {
    let (lo, hi) = bbox(a);
    let mut inside = 0;
    let mut shared = 0;
    for y in 0..7 {
        for x in 0..7 {
            let p = Vec2::new(lo.x + (hi.x - lo.x) * (x as f32 + 0.5) / 7.0, lo.y + (hi.y - lo.y) * (y as f32 + 0.5) / 7.0);
            if point_in_polygon(p, a) { inside += 1; shared += point_in_polygon(p, b) as usize; }
        }
    }
    if inside == 0 { 0.0 } else { shared as f32 / inside as f32 }
}

pub fn apply(m: &mut Scene, models: &[Building]) {
    let mut retained = vec![true; m.buildings.len()];
    let mut incoming = Vec::new();
    for model in models {
        let best = m.buildings.iter().enumerate().filter_map(|(i, b)| {
            let c = centroid(&model.footprint);
            if !point_in_polygon(c, &b.footprint) && !point_in_polygon(centroid(&b.footprint), &model.footprint) { return None; }
            let score = overlap(&model.footprint, &b.footprint).min(overlap(&b.footprint, &model.footprint));
            (score > 0.4).then_some((i, score))
        }).max_by(|a, b| a.1.total_cmp(&b.1));
        let mut b = model.clone();
        if let Some((i, _)) = best {
            let old = &m.buildings[i];
            retained[i] = false;
            if b.kind == BuildingKind::Other || b.kind == BuildingKind::House && matches!(old.kind, BuildingKind::Terrace | BuildingKind::Apartments) { b.kind = old.kind; }
            b.wall = b.wall.or(old.wall);
            b.wall_colour = old.wall_colour;
            b.year_built = b.year_built.or(old.year_built);
            if b.storeys == 0 { b.storeys = old.storeys; }
            b.observed_storeys = b.observed_storeys.or(old.observed_storeys);
            b.roof.colour = old.roof.colour;
            b.roof.clay_tile = old.roof.clay_tile;
            b.roof.metal = old.roof.metal;
            b.roof.seen = old.roof.seen;
        }
        incoming.push(b);
    }
    let mut index = 0;
    m.buildings.retain(|_| { let keep = retained[index]; index += 1; keep });
    m.buildings.extend(incoming);
}

pub fn elevation(proj: &Projection, cache: &Path) -> Result<crate::lidar::Cloud, String> {
    use crate::{elevation::{decode_tiff, sample, Raster}, lidar::{Cloud, Point, BUFFER_M, CELL}};
    use tiff::{decoder::Decoder, tags::Tag};
    let affine = Affine::with(proj, |lat, lon| crate::de::utm(lat, lon, 32));
    let size = proj.size + 2.0 * BUFFER_M;
    let side = (size / CELL as f64).ceil() as usize;
    let mut tiles: std::collections::BTreeMap<(u32, u32), Vec<(f32, f32, f64, f64)>> = std::collections::BTreeMap::new();
    for y in 0..side {
        for x in 0..side {
            let (x, y) = ((x as f64 + 0.5) * CELL as f64 - BUFFER_M, (y as f64 + 0.5) * CELL as f64 - BUFFER_M);
            let (e, n) = affine.to_l93(x, y);
            tiles.entry(((e / 1000.0).floor() as u32, (n / 1000.0).floor() as u32)).or_default().push((x as f32, y as f32, e, n));
        }
    }
    let get = |e: u32, n: u32, dsm: bool| -> Result<(Raster, [f64; 4]), String> {
        let source = if dsm { format!("dom20/DOM/32{e}_{n}_20_DOM.tif") } else { format!("dgm/dgm1/{e}_{n}.tif") };
        let path = cache.join("bavaria_elevation").join(&source);
        let bytes = net::cached(&path, || net::get_retry(&format!("https://download1.bayernwolke.de/a/{source}"), 180, 2))?;
        let mut decoder = Decoder::new(std::io::Cursor::new(&bytes)).map_err(|e| e.to_string())?;
        let scale = decoder.get_tag_f64_vec(Tag::ModelPixelScaleTag).map_err(|e| e.to_string())?;
        let tie = decoder.get_tag_f64_vec(Tag::ModelTiepointTag).map_err(|e| e.to_string())?;
        if scale.len() < 2 || tie.len() < 6 || scale[0] <= 0.0 || scale[1] <= 0.0 { return Err("Bavaria elevation: invalid GeoTIFF georeferencing".into()); }
        let transform = [tie[3] - tie[0] * scale[0], tie[4] + tie[1] * scale[1], scale[0], scale[1]];
        Ok((decode_tiff(&bytes)?, transform))
    };
    let mut points = Vec::new();
    for ((e, n), cells) in tiles {
        let result = get(e, n, true).and_then(|dsm| get(e, n, false).map(|dtm| (dsm, dtm)));
        let ((dsm, ds), (dtm, dt)) = match result { Ok(pair) => pair, Err(error) => { eprintln!("area_describer: Bavaria elevation tile {e}_{n}: {error}"); continue; } };
        for (x, y, e, n) in cells {
            let ground = sample(&dtm, ((e - dt[0]) / dt[2] - 0.5) as f32, ((dt[1] - n) / dt[3] - 0.5) as f32);
            let top = sample(&dsm, ((e - ds[0]) / ds[2] - 0.5) as f32, ((ds[1] - n) / ds[3] - 0.5) as f32);
            if ground.is_finite() { points.push(Point { x, y, z: ground, class: 2, ret: 1, nret: 1 }); }
            if top.is_finite() { points.push(Point { x, y, z: top.max(ground), class: 1, ret: 1, nret: 1 }); }
        }
    }
    if points.is_empty() { return Err("Bavaria DOM20/DGM1: no elevation samples returned".into()); }
    Ok(Cloud { raw_points: points.len() as u64, points, size: proj.size, work_unit: "Bavaria_DOM20_DGM1".into(), year: 0, date: String::new(), raster: true })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn surveyed_roof_facets_keep_relative_heights_and_coordinates() {
        let proj = Projection::with_size(50.3, 11.9, 200.0);
        let affine = Affine::with(&proj, |lat, lon| crate::de::utm(lat, lon, 32));
        let points = [(90.0, 90.0), (110.0, 90.0), (110.0, 110.0), (90.0, 110.0), (90.0, 90.0)];
        let coords = |z: f64| points.iter().map(|p| { let (x, y) = affine.to_l93(p.0, p.1); format!("{x} {y} {z}") }).collect::<Vec<_>>().join(" ");
        let text = format!("<CityModel srsName=\"UTM32\"><cityObjectMember><bldg:Building><gen:stringAttribute name=\"HoeheGrund\"><gen:value>400</gen:value></gen:stringAttribute><gen:stringAttribute name=\"HoeheDach\"><gen:value>408</gen:value></gen:stringAttribute><gen:stringAttribute name=\"NiedrigsteTraufeDesGebaeudes\"><gen:value>408</gen:value></gen:stringAttribute><bldg:function>31001_1000</bldg:function><bldg:roofType>1000</bldg:roofType><bldg:GroundSurface><gml:posList>{}</gml:posList></bldg:GroundSurface><bldg:RoofSurface><gml:posList>{}</gml:posList></bldg:RoofSurface></bldg:Building></cityObjectMember></CityModel>", coords(400.0), coords(408.0));
        let models = parse(&text, &proj).unwrap();
        assert_eq!(models.len(), 1);
        let b = &models[0];
        assert_eq!((b.height, b.roof.shape, b.roof_faces.len()), (8.0, RoofShape::Flat, 1));
        assert_eq!(b.roof_faces[0].vertices.len(), 4);
        assert!(b.roof_faces[0].vertices.iter().all(|v| (v[2] - 8.0).abs() < 0.001));
        assert!((b.roof_faces[0].vertices[0][0] - 90.0).abs() < 0.01);
    }

    #[test]
    fn roof_validation_rejects_vertical_nonplanar_and_ground_surfaces() {
        let vertical = area::RoofFace { vertices: vec![[0.0, 0.0, 0.0], [0.0, 0.0, 8.0], [0.0, 5.0, 8.0]] };
        let warped = area::RoofFace { vertices: vec![[0.0, 0.0, 4.0], [5.0, 0.0, 4.0], [5.0, 5.0, 8.0], [0.0, 5.0, 4.0]] };
        let ground = area::RoofFace { vertices: vec![[0.0, 0.0, 0.0], [5.0, 0.0, 0.0], [5.0, 5.0, 0.0]] };
        for face in [vertical, warped, ground] { assert!(!valid_face(&face, 4.0, 8.0)); }
        let face = area::RoofFace { vertices: vec![[-2.0, 1.0, 4.0], [2.0, 1.0, 8.0], [2.0, 5.0, 8.0], [-2.0, 5.0, 4.0]] };
        let clipped = clip_face(face, 10.0).unwrap();
        assert!(clipped.vertices.iter().all(|v| v[0] >= 0.0));
        assert!(clipped.vertices.iter().filter(|v| v[0] == 0.0).all(|v| (v[2] - 6.0).abs() < 0.001));
    }
}
