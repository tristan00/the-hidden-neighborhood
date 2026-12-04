use crate::{authority::{Claim, SourceKind}, bavaria::{clip_face, valid_face}, build::{clip_polygon, Projection}, crs::{rd_new, span, Affine}, net::HttpClient, scene::{Building, BuildingKind, RoofShape, Vec2, WallKind}};
use area::geom::{centroid, point_in_polygon, signed_area};
use serde_json::Value;
use std::collections::BTreeSet;

const API: &str = "https://api.3dbag.nl/collections/pand/items";

pub fn covers(lat: f64, lon: f64) -> bool {
    crate::borders::in_netherlands(lat, lon)
}

fn array<'a>(j: &'a Value, key: &str) -> &'a [Value] { j.get(key).and_then(Value::as_array).map_or(&[], Vec::as_slice) }
fn number(j: &Value, key: &str) -> Option<f64> { j.get(key).and_then(Value::as_f64).filter(|v| v.is_finite()) }
fn string<'a>(j: &'a Value, key: &str) -> &'a str { j.get(key).and_then(Value::as_str).unwrap_or("") }
fn yes(j: &Value, key: &str) -> bool { j.get(key) == Some(&Value::Bool(true)) }

fn triple(j: &Value) -> Option<[f64; 3]> {
    let v = j.as_array()?;
    if v.len() != 3 { return None; }
    let out = [v[0].as_f64()?, v[1].as_f64()?, v[2].as_f64()?];
    out.iter().all(|v| v.is_finite()).then_some(out)
}

fn ring(surface: &Value, vertices: &[[f64; 3]], affine: &Affine, base: f32) -> Option<area::RoofFace> {
    let rings = surface.as_array()?;
    if rings.len() != 1 { return None; }
    let mut points = Vec::new();
    for index in rings[0].as_array()? {
        let i = index.as_f64()?;
        if i < 0.0 || i.fract() != 0.0 { return None; }
        let v = vertices.get(i as usize)?;
        let (x, y) = affine.to_map(v[0], v[1]);
        points.push([x as f32, y as f32, v[2] as f32 - base]);
    }
    if points.first() == points.last() { points.pop(); }
    (points.len() >= 3).then_some(area::RoofFace { vertices: points })
}

fn surfaces<'a>(g: &'a Value, kind: &str) -> Vec<&'a Value> {
    let semantics = g.get("semantics").unwrap_or(&Value::Null);
    let types = array(semantics, "surfaces");
    let boundaries = array(g, "boundaries");
    let values = array(semantics, "values");
    let (surfaces, indices) = match string(g, "type") {
        "MultiSurface" | "CompositeSurface" => (boundaries, values),
        "Solid" if boundaries.len() == 1 => (boundaries[0].as_array().map_or(&[][..], Vec::as_slice), values.first().and_then(Value::as_array).map_or(&[][..], Vec::as_slice)),
        _ => return Vec::new(),
    };
    surfaces.iter().enumerate().filter_map(|(i, surface)| {
        if kind.is_empty() { return Some(surface); }
        let index = indices.get(i)?.as_f64()?;
        (index >= 0.0 && index.fract() == 0.0 && types.get(index as usize).is_some_and(|t| string(t, "type") == kind)).then_some(surface)
    }).collect()
}

fn lod(g: &Value) -> f64 {
    number(g, "lod").or_else(|| string(g, "lod").parse().ok()).unwrap_or(-1.0)
}

fn models(feature: &Value, scale: [f64; 3], translate: [f64; 3], proj: &Projection, affine: &Affine, seen: &mut BTreeSet<String>) -> Result<Vec<Building>, String> {
    let vertices: Vec<_> = array(feature, "vertices").iter().map(|v| triple(v).map(|v| std::array::from_fn(|i| v[i] * scale[i] + translate[i])).ok_or("3DBAG invalid vertex")).collect::<Result<_, _>>()?;
    let Some(objects) = feature.get("CityObjects").and_then(Value::as_object) else { return Err("3DBAG missing CityObjects".into()) };
    let mut out = Vec::new();
    for (id, parent) in objects.iter().filter(|(_, o)| string(o, "type") == "Building") {
        if !seen.insert(id.clone()) { continue; }
        let attributes = parent.get("attributes").unwrap_or(&Value::Null);
        let insufficient = yes(attributes, "b3_pw_onvoldoende");
        eprintln!("area_describer: 3DBAG {id}: source={} epoch={:?} selection={} extrusion={} insufficient={insufficient} quality={:?} rmse22={:?} estimated_floors={:?}", string(attributes, "b3_pw_bron"), number(attributes, "b3_pw_datum"), string(attributes, "b3_pw_selectie_reden"), string(attributes, "b3_extrusie"), attributes.get("b3_kwaliteitsindicator"), number(attributes, "b3_rmse_lod22"), number(attributes, "b3_bouwlagen"));
        let Some(base) = number(attributes, "b3_h_maaiveld").map(|v| v as f32) else { continue };
        let parts: Vec<_> = std::iter::once(parent).chain(array(parent, "children").iter().filter_map(|v| feature.get("CityObjects")?.get(v.as_str()?))).collect();
        let mut made = false;
        for part in parts {
            let Some(g) = array(part, "geometry").iter().filter(|g| lod(g) >= 2.0 && lod(g) < 3.0).max_by(|a, b| lod(a).total_cmp(&lod(b))) else { continue };
            if insufficient || string(attributes, "b3_extrusie") != "standard" { continue; }
            let grounds = surfaces(g, "GroundSurface");
            let raw_roofs = surfaces(g, "RoofSurface");
            let roofs: Vec<_> = raw_roofs.iter().filter_map(|s| ring(s, &vertices, affine, base)).filter(|r| valid_face(r, 0.75, 200.0) && r.vertices.iter().all(|v| v[2] > 0.5)).collect();
            if roofs.len() != raw_roofs.len() { eprintln!("area_describer: 3DBAG {id}: rejected {} roof surfaces with holes, invalid indices, implausible height or plane", raw_roofs.len() - roofs.len()); }
            for ground in grounds {
                let Some(ground) = ring(ground, &vertices, affine, base) else { eprintln!("area_describer: 3DBAG {id}: unsupported ground surface with holes or invalid indices"); continue };
                let outline: Vec<_> = ground.vertices.iter().map(|v| Vec2::new(v[0], v[1])).collect();
                let faces: Vec<_> = roofs.iter().filter(|r| {
                    let p: Vec<_> = r.vertices.iter().map(|v| Vec2::new(v[0], v[1])).collect();
                    point_in_polygon(centroid(&p), &outline)
                }).cloned().collect();
                if let Some(b) = building(outline, faces, attributes, base, proj) { out.push(b); made = true; }
            }
        }
        if !made {
            for g in array(parent, "geometry").iter().filter(|g| lod(g) == 0.0) {
                for surface in surfaces(g, "") {
                    if let Some(face) = ring(surface, &vertices, affine, base) {
                        let outline = face.vertices.iter().map(|v| Vec2::new(v[0], v[1])).collect();
                        if let Some(b) = building(outline, Vec::new(), attributes, base, proj) { out.push(b); }
                    } else { eprintln!("area_describer: 3DBAG {id}: unsupported footprint holes or invalid indices"); }
                }
            }
        }
    }
    Ok(out)
}

fn building(outline: Vec<Vec2>, faces: Vec<area::RoofFace>, attributes: &Value, base: f32, proj: &Projection) -> Option<Building> {
    let points: Vec<_> = outline.iter().map(|p| (p.x as f64, p.y as f64)).collect();
    let footprint: Vec<_> = clip_polygon(&points, proj.size).iter().map(|p| Vec2::new(p.0 as f32, p.1 as f32)).collect();
    if footprint.len() < 3 || signed_area(&footprint).abs() < 2.0 { return None; }
    let z: Vec<_> = faces.iter().flat_map(|f| f.vertices.iter().map(|v| v[2])).collect();
    let eave = z.iter().copied().min_by(f32::total_cmp).or_else(|| number(attributes, "b3_h_dak_min").map(|v| v as f32 - base))?;
    let ridge = z.iter().copied().max_by(f32::total_cmp).or_else(|| number(attributes, "b3_h_dak_max").map(|v| v as f32 - base))?;
    if !(0.5..150.0).contains(&eave) || ridge < eave || ridge > 200.0 { return None; }
    let glass = yes(attributes, "b3_kas_warenhuis");
    let mut b = Building::new(if glass { BuildingKind::Greenhouse } else { BuildingKind::Other }, footprint, eave);
    if !faces.is_empty() {
        b.eave = Claim::known(SourceKind::Register, eave);
        b.ridge = Claim::known(SourceKind::Register, ridge);
    }
    b.ground_elevation_m = Some(base);
    b.year_built = Claim::from_opt(SourceKind::Register, number(attributes, "oorspronkelijkbouwjaar").filter(|v| (1000.0..=2100.0).contains(v) && v.fract() == 0.0).map(|v| v as u16));
    b.source = SourceKind::Register;
    b.roof.source = if faces.is_empty() { SourceKind::Default } else { SourceKind::Register };
    b.roof.shape = if faces.is_empty() { RoofShape::Auto } else if ridge - eave < 0.3 { RoofShape::Flat } else { RoofShape::Complex };
    b.roof.rise_m = ridge - eave;
    b.roof_faces = faces.into_iter().filter_map(|f| clip_face(f, proj.size as f32)).collect();
    if glass {
        b.wall = Claim::known(SourceKind::Register, WallKind::Glass);
    }
    Some(b)
}

fn parse(text: &str, proj: &Projection, seen: &mut BTreeSet<String>) -> Result<(Vec<Building>, Option<String>), String> {
    let page: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let header = page.get("metadata").ok_or("3DBAG missing metadata")?;
    let reference = header.get("metadata").map(|j| string(j, "referenceSystem")).unwrap_or("");
    if reference != "https://www.opengis.net/def/crs/EPSG/0/7415" { return Err(format!("3DBAG unsupported CRS {reference}")); }
    let transform = header.get("transform").ok_or("3DBAG missing transform")?;
    let scale = transform.get("scale").and_then(triple).filter(|v| v.iter().all(|v| *v > 0.0)).ok_or("3DBAG invalid scale")?;
    let translate = transform.get("translate").and_then(triple).ok_or("3DBAG invalid translation")?;
    let affine = Affine::with(proj, rd_new);
    let mut result = Vec::new();
    let features: Vec<_> = array(&page, "features").iter().chain(page.get("feature")).collect();
    for feature in features {
        match models(feature, scale, translate, proj, &affine, seen) {
            Ok(v) => result.extend(v),
            Err(e) => eprintln!("area_describer: 3DBAG feature {}: {e}", string(feature, "id")),
        }
    }
    let next = array(&page, "links").iter().find(|l| string(l, "rel") == "next").map(|l| string(l, "href").to_owned());
    if next.as_ref().is_some_and(|url| !url.starts_with(&format!("{API}?"))) { return Err("3DBAG pagination points outside collection".into()); }
    Ok((result, next))
}

pub fn fetch(http: &HttpClient, proj: &Projection) -> Result<Vec<Building>, String> {
    let (e0, n0, e1, n1) = span(proj, rd_new, 0.0);
    if ![e0, n0, e1, n1].iter().all(|v| v.is_finite()) { return Err("3DBAG coordinate transformation failed".into()); }
    let bbox = format!("{},{},{},{}", e0.floor(), n0.floor(), e1.ceil(), n1.ceil());
    let mut url = format!("{API}?bbox={bbox}&limit=100");
    let mut visited = BTreeSet::new();
    let mut seen = BTreeSet::new();
    let mut result = Vec::new();
    for page in 0..100 {
        if !visited.insert(url.clone()) { eprintln!("area_describer: 3DBAG pagination repeated a URL"); break; }
        match http.get_retry(&url, 60, 2).and_then(|v| parse(&String::from_utf8_lossy(&v), proj, &mut seen)) {
            Ok((models, next)) => { result.extend(models); if let Some(next) = next { url = next; } else { break; } }
            Err(e) => { eprintln!("area_describer: 3DBAG page {page}: {e}; retaining {} models", result.len()); break; }
        }
        if page == 99 { eprintln!("area_describer: 3DBAG pagination limit reached; coverage is partial"); }
    }
    if result.is_empty() { Err("3DBAG returned no usable building models".into()) } else { Ok(result) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(proj: &Projection) -> String {
        let affine = Affine::with(proj, rd_new);
        let vertices = [(90.0, 90.0, 2.0), (110.0, 90.0, 2.0), (110.0, 110.0, 2.0), (90.0, 110.0, 2.0), (90.0, 90.0, 6.0), (110.0, 90.0, 6.0), (110.0, 110.0, 10.0), (90.0, 110.0, 10.0)].map(|p| { let q = affine.to_grid(p.0, p.1); format!("[{},{},{}]", q.0 * 1000.0, q.1 * 1000.0, p.2 * 1000.0) }).join(",");
        format!(r#"{{"metadata":{{"metadata":{{"referenceSystem":"https://www.opengis.net/def/crs/EPSG/0/7415"}},"transform":{{"scale":[0.001,0.001,0.001],"translate":[0,0,0]}}}},"features":[{{"CityObjects":{{"b":{{"type":"Building","attributes":{{"b3_h_maaiveld":2,"b3_h_dak_min":6,"b3_h_dak_max":10,"b3_extrusie":"standard","b3_bouwlagen":3,"oorspronkelijkbouwjaar":1993}},"children":["p"]}},"p":{{"type":"BuildingPart","geometry":[{{"type":"Solid","lod":"2.2","boundaries":[[[[0,1,2,3]],[[4,5,6,7]]]],"semantics":{{"surfaces":[{{"type":"GroundSurface"}},{{"type":"RoofSurface"}}],"values":[[0,1]]}}}}]}}}},"vertices":[{vertices}]}}],"links":[]}}"#)
    }

    #[test]
    fn rd_new_registration_and_local_affine() {
        assert!(covers(51.624061, 4.738657));
        assert!(!covers(50.961486, 7.003359));
        let p = rd_new(52.1551744, 5.38720621);
        assert!((p.0 - 155000.0).hypot(p.1 - 463000.0) < 1.0, "{p:?}");
        let proj = Projection::with_size(51.624061, 4.738657, 800.0);
        let affine = Affine::with(&proj, rd_new);
        let p = affine.to_map(rd_new(51.624061, 4.738657).0, rd_new(51.624061, 4.738657).1);
        assert!((p.0 - 400.0).hypot(p.1 - 400.0) < 0.1, "{p:?}");
    }

    #[test]
    fn cityjson_retains_measured_facets_datum_year_without_estimated_floors() {
        let proj = Projection::with_size(51.624061, 4.738657, 200.0);
        let mut seen = BTreeSet::new();
        let (models, next) = parse(&fixture(&proj), &proj, &mut seen).unwrap();
        assert!(next.is_none());
        assert_eq!(models.len(), 1);
        let b = &models[0];
        assert_eq!((b.height, b.roof.rise_m, b.ground_elevation_m, b.year_built.value, b.storeys), (4.0, 4.0, Some(2.0), Some(1993), 0));
        assert!(b.eave.is_known());
        assert_eq!(b.roof_faces.len(), 1);
        assert!((b.footprint[0].x - 90.0).abs() < 0.01);
        assert_eq!(parse(&fixture(&proj), &proj, &mut seen).unwrap().0.len(), 0);
    }

    #[test]
    fn cityjson_rejects_holes_wrong_crs_and_insufficient_lod2() {
        let proj = Projection::with_size(51.624061, 4.738657, 200.0);
        let text = fixture(&proj);
        assert!(parse(&text.replace("EPSG/0/7415", "EPSG/0/3857"), &proj, &mut BTreeSet::new()).is_err());
        assert!(parse(&text.replace("[[0,1,2,3]]", "[[0,1,2,3],[0,1,2]]"), &proj, &mut BTreeSet::new()).unwrap().0.is_empty());
        assert!(parse(&text.replace("\"b3_extrusie\":\"standard\"", "\"b3_extrusie\":\"standard\",\"b3_pw_onvoldoende\":true"), &proj, &mut BTreeSet::new()).unwrap().0.is_empty());
    }
}
