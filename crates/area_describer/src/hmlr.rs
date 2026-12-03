use crate::{build::Projection, crs::{init_osgb36, osgb36, Affine}, layers::arcgis_attributes, net::HttpClient, parcels::Parcel, util::xml_element, zip};
use std::collections::BTreeSet;

const SITE: &str = "https://use-land-property-data.service.gov.uk";
const AUTHORITIES: &str = "https://services1.arcgis.com/ESMARspQHYMw9BZ9/arcgis/rest/services/Local_Authority_Districts_May_2026_Boundaries_UK_BGC/FeatureServer/0/query";
const MEMBER: &str = "Land_Registry_Cadastral_Parcels.gml";

fn normal_name(s: &str) -> String {
    s.to_ascii_lowercase().split(|c: char| !c.is_ascii_alphanumeric()).filter(|s| !matches!(*s, "borough" | "council" | "county" | "district" | "city" | "royal" | "of" | "the" | "and" | "zip")).collect()
}

fn download_name(catalog: &str, authority: &str) -> Option<String> {
    let wanted = normal_name(authority);
    catalog.split("href=\"").skip(1).filter_map(|v| v.split_once('"').map(|p| p.0))
        .filter_map(|s| s.strip_prefix("/datasets/inspire/download/"))
        .find(|s| s.ends_with(".zip") && normal_name(s) == wanted).map(str::to_owned)
}

fn public_session(http: &HttpClient) -> Result<(String, String), String> {
    let (body, cookies) = http.get_with_cookies(&format!("{SITE}/datasets/inspire/download?back=true"), 45)
        .map_err(|_| "HMLR public download catalogue unavailable".to_string())?;
    let text = String::from_utf8(body).map_err(|e| e.to_string())?;
    if !text.contains("Index polygons") && !text.contains("Shropshire_Council.zip") {
        return Err("HMLR download catalogue has no polygon links".into());
    }
    Ok((text, cookies))
}

fn authorities(http: &HttpClient, bbox: (f64, f64, f64, f64)) -> Result<Vec<(String, String)>, String> {
    let rows = arcgis_attributes(http, AUTHORITIES, crate::lidar::buffered(bbox, 25.0), "1=1", "LAD26CD,LAD26NM", 50)?;
    Ok(rows.iter().filter_map(|a| {
        let code = a.get("LAD26CD")?.as_str()?;
        let name = a.get("LAD26NM")?.as_str()?;
        (code.len() == 9 && code.starts_with(['E', 'W']) && code[1..].bytes().all(|c| c.is_ascii_digit())).then(|| (code.into(), name.into()))
    }).collect())
}

fn parse(text: &str, proj: &Projection, affine: &Affine) -> Result<Vec<Parcel>, String> {
    if !text.contains("EPSG::27700") { return Err("HMLR polygons are not OSGB36 National Grid".into()); }
    let edition = text.split_once("timeStamp=\"").and_then(|s| s.1.get(..10)).filter(|s| s.bytes().enumerate().all(|(i, b)| if i == 4 || i == 7 { b == b'-' } else { b.is_ascii_digit() })).unwrap_or("unknown edition");
    let source = format!("HM Land Registry INSPIRE indicative freehold index ({edition}); not a physical boundary survey. Crown copyright and database rights {}, reproduced with permission of HM Land Registry; polygon geometry Crown copyright and database rights {} Ordnance Survey AC0000851063. Open Government Licence v3; https://use-land-property-data.service.gov.uk/datasets/inspire/#conditions", &edition[..4.min(edition.len())], &edition[..4.min(edition.len())]);
    let (e0, n0, e1, n1) = affine.span(proj.size, 0.0);
    let (lo, hi) = ([e0, n0], [e1, n1]);
    let mut out = Vec::new();
    let mut holes = 0;
    for polygon in text.split("<gml:Polygon").skip(1).filter_map(|s| s.split_once("</gml:Polygon>").map(|p| p.0)) {
        let Some(pos) = xml_element(polygon, "gml:posList") else { continue };
        let values: Vec<f64> = pos.split_whitespace().filter_map(|v| v.parse::<f64>().ok()).collect();
        if values.len() < 8 || !values.len().is_multiple_of(2) || values.iter().any(|v| !v.is_finite()) { continue; }
        let xy: Vec<_> = values.as_chunks::<2>().0.iter().map(|v| (v[0], v[1])).collect();
        if xy.iter().all(|p| p.0 < lo[0]) || xy.iter().all(|p| p.0 > hi[0]) || xy.iter().all(|p| p.1 < lo[1]) || xy.iter().all(|p| p.1 > hi[1]) { continue; }
        if polygon.contains("<gml:interior") { holes += 1; continue; }
        let local: Vec<_> = xy.iter().map(|p| affine.to_map(p.0, p.1)).collect();
        let clipped = crate::build::clip_polygon_pub(&local, proj.size);
        let planar: Vec<_> = clipped.iter().map(|p| area::Vec2::new(p.0 as f32, p.1 as f32)).collect();
        if planar.len() < 3 || area::geom::signed_area(&planar).abs() < 20.0 { continue; }
        out.push(Parcel { ring: xy.iter().map(|p| { let (x, y) = affine.to_map(p.0, p.1); proj.unproject(x, y) }).collect(), storeys: None, year_built: None, residential: false, surveyed: false, source: source.clone() });
    }
    if holes > 0 { eprintln!("area_describer: HMLR index omitted {holes} intersecting polygons with unsupported interior holes"); }
    Ok(out)
}

pub fn fetch(http: &HttpClient, proj: &Projection) -> Result<Vec<Parcel>, String> {
    let regions = authorities(http, proj.bbox())?;
    if regions.is_empty() { return Err("no England/Wales authority covers square".into()); }
    let (catalog, cookies) = public_session(http)?;
    init_osgb36(http)?;
    let affine = Affine::with(proj, osgb36);
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for (_, authority) in regions {
        let Some(name) = download_name(&catalog, &authority) else { eprintln!("area_describer: HMLR catalogue has no download for {authority}"); continue };
        let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_err(|e| e.to_string())?.as_secs();
        let url = format!("{SITE}/datasets/inspire/download/{name}?download={secs}");
        let files = match zip::fetch_stream_with_cookies(http, &url, &[MEMBER.into()], (!cookies.is_empty()).then_some(cookies.as_str())) {
            Ok(files) => files,
            Err(e) => { eprintln!("area_describer: HMLR {authority}: {e}"); continue; }
        };
        for (_, bytes) in files {
            for parcel in parse(&String::from_utf8_lossy(&bytes), proj, &affine)? {
                let key: Vec<_> = parcel.ring.iter().map(|p| ((p.0 * 1e7).round() as i64, (p.1 * 1e7).round() as i64)).collect();
                if seen.insert(key) { out.push(parcel); }
            }
        }
    }
    if out.is_empty() { Err("HMLR index returned no usable polygons in square".into()) } else { Ok(out) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn authority_names_match_generic_council_downloads() {
        let catalog = r#"<a href="/datasets/inspire/download/Kings_Lynn_and_West_Norfolk_Borough_Council.zip">Download</a><a href="/datasets/inspire/download/Herefordshire_Council.zip">Download</a>"#;
        assert!(download_name(catalog, "King's Lynn and West Norfolk").unwrap().starts_with("Kings_Lynn"));
        assert_eq!(download_name(catalog, "Herefordshire, County of").unwrap(), "Herefordshire_Council.zip");
        assert!(download_name(catalog, "Missing Authority").is_none());
    }

    #[test]
    fn indicative_index_keeps_extent_without_survey_or_use_claims() {
        let proj = Projection::with_size(52.0, -2.0, 200.0);
        let affine = Affine::with(&proj, |lat, lon| (lon, lat));
        let points = [(90.0, 90.0), (110.0, 90.0), (110.0, 110.0), (90.0, 110.0), (90.0, 90.0)];
        let positions = points.map(|p| { let (x, y) = affine.to_grid(p.0, p.1); format!("{x} {y}") }).join(" ");
        let text = format!("<Collection timeStamp=\"2026-11-01\"><gml:Polygon srsName=\"EPSG::27700\"><gml:posList>{positions}</gml:posList></gml:Polygon></Collection>");
        let parcels = parse(&text, &proj, &affine).unwrap();
        assert_eq!(parcels.len(), 1);
        assert!(!parcels[0].surveyed && !parcels[0].residential && parcels[0].storeys.is_none());
        assert!(parse(&text.replace("</gml:Polygon>", "<gml:interior/></gml:Polygon>"), &proj, &affine).unwrap().is_empty());
    }
}
