use crate::{authority::{Claim, SourceKind}, build::{clip_polygon, Projection}, crs::{grid_tiles, utm32, utm33, Affine}, net::HttpClient, scene::{Building, BuildingKind, RoofShape, Scene, Vec2, WallKind}, util::xml_element as element};
use area::geom::{centroid, overlap_ratio, point_in_polygon, signed_area};

pub fn covers(lat: f64, lon: f64) -> bool {
    (47.27..=50.57).contains(&lat) && (8.97..=13.84).contains(&lon)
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
    let clipped = clip_polygon(&points, proj.size);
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
    b.eave = Claim::known(SourceKind::Register, eave - base);
    b.ridge = Claim::known(SourceKind::Register, top - base);
    b.ground_elevation_m = Some(base);
    b.source = SourceKind::Register;
    b.roof.source = SourceKind::Register;
    b.roof.rise_m = top - eave;
    b.roof_faces = text.split("<bldg:RoofSurface").skip(1).filter_map(|surface| {
        let points = positions(surface);
        let mut vertices: Vec<_> = points.iter().map(|p| { let (x, y) = affine.to_map(p[0], p[1]); [x as f32, y as f32, p[2] as f32 - base] }).collect();
        if vertices.first() == vertices.last() { vertices.pop(); }
        let face = area::RoofFace { vertices };
        if !valid_face(&face, eave - base, top - base) {
            let id = surface.split_once("gml:id=\"").and_then(|s| s.1.split_once('"')).map_or("unknown", |s| s.0);
            eprintln!("area_describer: LoD2 rejected inconsistent roof facet {id}");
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
    if b.kind == BuildingKind::Greenhouse {
        b.wall = Claim::known(SourceKind::Register, WallKind::Glass);
    }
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

pub(crate) fn parse(text: &str, proj: &Projection, zone: u32) -> Result<Vec<Building>, String> {
    if !text.contains("CityModel") || ![format!("UTM{zone}"), format!("258{zone}")].iter().any(|s| text.contains(s)) { return Err(format!("LoD2: expected UTM {zone} CityGML")); }
    let affine = Affine::with(proj, if zone == 32 { utm32 } else { utm33 });
    let mut models = Vec::new();
    for member in text.split("cityObjectMember>").skip(1).step_by(2) {
        if member.contains("<bldg:BuildingPart") {
            for part in member.split("<bldg:BuildingPart").skip(1) {
                if let Some(m) = model(part, proj, &affine) { models.push(m); }
            }
        } else if let Some(m) = model(member, proj, &affine) { models.push(m); }
    }
    Ok(models)
}

pub fn fetch(http: &HttpClient, proj: &Projection) -> Result<Vec<Building>, String> {
    let mut models = Vec::new();
    for (e, n) in grid_tiles(proj, utm32, 0.0, 2000.0) {
        let name = format!("{}_{}.gml", e * 2, n * 2);
        match http.get_retry(&format!("https://download1.bayernwolke.de/a/lod2/citygml/{name}"), 120, 2)
            .and_then(|b| parse(&String::from_utf8_lossy(&b), proj, 32)) {
            Ok(v) => models.extend(v),
            Err(e) => eprintln!("area_describer: Bavaria LoD2 tile {name}: {e}"),
        }
    }
    if models.is_empty() { Err("Bavaria LoD2: no buildings returned over requested square".into()) } else { Ok(models) }
}

pub fn apply(m: &mut Scene, models: &[Building]) {
    let mut retained = vec![true; m.buildings.len()];
    let mut incoming = Vec::new();
    for model in models {
        let best = m.buildings.iter().enumerate().filter_map(|(i, b)| {
            let c = centroid(&model.footprint);
            if !point_in_polygon(c, &b.footprint) && !point_in_polygon(centroid(&b.footprint), &model.footprint) { return None; }
            let score = overlap_ratio(&model.footprint, &b.footprint, 7).min(overlap_ratio(&b.footprint, &model.footprint, 7));
            (score > 0.4).then_some((i, score))
        }).max_by(|a, b| a.1.total_cmp(&b.1));
        let mut b = model.clone();
        if let Some((i, _)) = best {
            let old = &m.buildings[i];
            retained[i] = false;
            if b.kind == BuildingKind::Other || b.kind == BuildingKind::House && matches!(old.kind, BuildingKind::Terrace | BuildingKind::Apartments) { b.kind = old.kind; }
            if !b.wall.is_known() { b.wall = old.wall; }
            b.wall_colour = old.wall_colour;
            if !b.year_built.is_known() { b.year_built = old.year_built; }
            if b.storeys == 0 { b.storeys = old.storeys; }
            if !b.observed_storeys.is_known() { b.observed_storeys = old.observed_storeys; }
            b.roof.colour = old.roof.colour;
            b.roof.material = old.roof.material;
            b.purpose = old.purpose.clone();
            if b.holes.is_empty() { b.holes = old.holes.clone(); }
        }
        incoming.push(b);
    }
    for (keep, old) in retained.iter_mut().zip(&m.buildings) {
        *keep &= incoming.iter().all(|b: &Building| overlap_ratio(&old.footprint, &b.footprint, 7) <= 0.3);
    }
    let mut index = 0;
    m.buildings.retain(|_| { let keep = retained[index]; index += 1; keep });
    m.buildings.extend(incoming);
}

pub fn elevation(http: &HttpClient, proj: &Projection) -> Result<crate::lidar::Cloud, String> {
    use crate::{elevation::{add_tile, geotiff}, lidar::{Cloud, BUFFER_M}};
    let get = |source: String| http.get_retry(&format!("https://download1.bayernwolke.de/a/{source}"), 180, 2).and_then(|b| geotiff(&b));
    let mut points = Vec::new();
    for (e, n) in grid_tiles(proj, utm32, BUFFER_M, 1000.0) {
        match get(format!("dom20/DOM/32{e}_{n}_20_DOM.tif")).and_then(|dsm| get(format!("dgm/dgm1/{e}_{n}.tif")).map(|dtm| (dsm, dtm))) {
            Ok((dsm, dtm)) => add_tile(&mut points, proj, utm32, &dsm, &dtm),
            Err(error) => eprintln!("area_describer: Bavaria elevation tile {e}_{n}: {error}"),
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
        let affine = Affine::with(&proj, utm32);
        let points = [(90.0, 90.0), (110.0, 90.0), (110.0, 110.0), (90.0, 110.0), (90.0, 90.0)];
        let coords = |z: f64| points.iter().map(|p| { let (x, y) = affine.to_grid(p.0, p.1); format!("{x} {y} {z}") }).collect::<Vec<_>>().join(" ");
        let text = format!("<CityModel srsName=\"UTM32\"><cityObjectMember><bldg:Building><gen:stringAttribute name=\"HoeheGrund\"><gen:value>400</gen:value></gen:stringAttribute><gen:stringAttribute name=\"HoeheDach\"><gen:value>408</gen:value></gen:stringAttribute><gen:stringAttribute name=\"NiedrigsteTraufeDesGebaeudes\"><gen:value>408</gen:value></gen:stringAttribute><bldg:function>31001_1000</bldg:function><bldg:roofType>1000</bldg:roofType><bldg:GroundSurface><gml:posList>{}</gml:posList></bldg:GroundSurface><bldg:RoofSurface><gml:posList>{}</gml:posList></bldg:RoofSurface></bldg:Building></cityObjectMember></CityModel>", coords(400.0), coords(408.0));
        let models = parse(&text, &proj, 32).unwrap();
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
