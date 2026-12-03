use crate::{aerial::Aerial, build::Projection, crs::{init_osgb36, osgb36, Affine}, ecw::Reader, layers::arcgis_attributes, net::HttpClient, zip};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

const CATALOG: &str = "https://environment.data.gov.uk/KB6uNVj5ZcJr7jUP/ArcGIS/rest/services/Vertical_Aerial_Photography_Catalogues/FeatureServer/0/query";

struct Tile {
    member: String,
    group: String,
    date: String,
    resolution: f64,
}

fn archive_tile(reference: &str) -> Option<String> {
    let prefix = reference.get(..2)?;
    if !prefix.bytes().all(|c| c.is_ascii_uppercase()) { return None; }
    let digits: String = reference[2..].chars().take_while(char::is_ascii_digit).collect();
    if digits.len() < 4 || digits.len() > 10 || !digits.len().is_multiple_of(2) { return None; }
    let half = digits.len() / 2;
    let e: u32 = digits[..2].parse().ok()?;
    let n: u32 = digits[half..half + 2].parse().ok()?;
    Some(format!("{prefix}{:02}{:02}", e / 5 * 5, n / 5 * 5))
}

fn collect_tiles(rows: &[Value]) -> Vec<Tile> {
    let mut tiles: BTreeMap<String, Tile> = BTreeMap::new();
    for a in rows {
        let string = |key| a.get(key).and_then(Value::as_str);
        let (Some(member), Some(tile), Some(kind)) = (string("filename"), string("os_ref"), string("type")) else { continue };
        let Some(group) = archive_tile(tile) else { continue };
        let (Some(year), Some(resolution)) = (a.get("year").and_then(Value::as_f64), a.get("resolution").and_then(Value::as_f64)) else { continue };
        if !matches!(kind, "RGB" | "RGBN") || !(0.05..=1.0).contains(&resolution) || !member.ends_with(".ecw") || !member.bytes().all(|c| c.is_ascii_alphanumeric() || b"_.-".contains(&c)) { continue; }
        let Some(date) = member.split('_').find(|v| v.len() == 8 && v.bytes().all(|c| c.is_ascii_digit())) else { continue };
        let date = format!("{}-{}-{}", &date[..4], &date[4..6], &date[6..8]);
        let newer = tiles.get(tile).is_none_or(|old| old.date < date || old.date == date && old.resolution > resolution);
        if newer {
            tiles.insert(tile.into(), Tile { member: member.into(), group: format!("vertical_aerial_photography_tiles_{}/{}/{resolution}/{group}", kind.to_lowercase(), year as u32), date, resolution });
        }
    }
    let mut tiles: Vec<_> = tiles.into_values().collect();
    tiles.sort_by(|a, b| b.date.cmp(&a.date).then(a.resolution.total_cmp(&b.resolution)).then(a.member.cmp(&b.member)));
    tiles
}

fn crop(reader: &Reader, affine: &Affine, size: f64, target_resolution: f64) -> Result<Option<Vec<u8>>, String> {
    let corners = [(0.0, 0.0), (size, 0.0), (0.0, size), (size, size)].map(|p| {
        let (e, n) = affine.to_grid(p.0, p.1);
        ((e - reader.origin.0) / reader.cell.0, (n - reader.origin.1) / reader.cell.1)
    });
    if corners.iter().any(|p| !p.0.is_finite() || !p.1.is_finite()) { return Err("EA aerial coordinate transform failed".into()); }
    let xmin = corners.iter().map(|p| p.0).fold(f64::INFINITY, f64::min).floor().max(0.0) as usize;
    let ymin = corners.iter().map(|p| p.1).fold(f64::INFINITY, f64::min).floor().max(0.0) as usize;
    let xmax = corners.iter().map(|p| p.0).fold(f64::NEG_INFINITY, f64::max).ceil().clamp(0.0, reader.width as f64) as usize;
    let ymax = corners.iter().map(|p| p.1).fold(f64::NEG_INFINITY, f64::max).ceil().clamp(0.0, reader.height as f64) as usize;
    if xmax <= xmin || ymax <= ymin { return Ok(None); }
    let scale = (target_resolution / reader.cell.0).max(1.0).log2().floor().exp2() as usize;
    reader.crop([xmin, ymin, xmax - xmin, ymax - ymin], scale).map(Some)
}

fn overlay(image: &mut Aerial, bytes: &[u8], affine: &Affine) -> Result<usize, String> {
    use tiff::{decoder::{Decoder, DecodingResult}, tags::Tag};
    let mut decoder = Decoder::new(std::io::Cursor::new(bytes)).map_err(|e| e.to_string())?;
    let (w, h) = decoder.dimensions().map_err(|e| e.to_string())?;
    if w == 0 || h == 0 || w > 8192 || h > 8192 || decoder.colortype().map_err(|e| e.to_string())? != tiff::ColorType::RGB(8) { return Err("EA aerial decoded crop is not bounded RGB8".into()); }
    let scale = decoder.get_tag_f64_vec(Tag::ModelPixelScaleTag).map_err(|e| e.to_string())?;
    let tie = decoder.get_tag_f64_vec(Tag::ModelTiepointTag).map_err(|e| e.to_string())?;
    if scale.len() < 2 || tie.len() < 6 || scale[0] <= 0.0 || scale[1] <= 0.0 { return Err("EA aerial crop lacks pixel georeferencing".into()); }
    let DecodingResult::U8(rgb) = decoder.read_image().map_err(|e| e.to_string())? else { return Err("EA aerial crop samples are not bytes".into()) };
    if rgb.len() != w as usize * h as usize * 3 { return Err("EA aerial crop sample count mismatch".into()); }
    let mut added = 0;
    for r in 0..image.h {
        for c in 0..image.w {
            let i = (r * image.w + c) * 3;
            if image.rgb[i..i + 3].iter().any(|v| *v >= 3) { continue; }
            let p = image.at(c, r);
            let (e, n) = affine.to_grid(p.x as f64, p.y as f64);
            let (x, y) = ((e - tie[3]) / scale[0] + tie[0], (tie[4] - n) / scale[1] + tie[1]);
            if x < 0.0 || y < 0.0 || x >= w as f64 || y >= h as f64 { continue; }
            let j = (y as usize * w as usize + x as usize) * 3;
            if rgb[j..j + 3].iter().all(|v| *v < 3) { continue; }
            image.rgb[i..i + 3].copy_from_slice(&rgb[j..j + 3]);
            added += 1;
        }
    }
    Ok(added)
}

pub fn fetch(http: &HttpClient, bbox: (f64, f64, f64, f64), proj: &Projection) -> Result<Aerial, String> {
    let tiles = collect_tiles(&arcgis_attributes(http, CATALOG, bbox, "1=1", "filename,os_ref,os_ref_5k,year,resolution,type", 1000)?);
    if tiles.is_empty() { return Err("no Environment Agency aerial imagery over square".into()); }
    init_osgb36(http)?;
    let affine = Affine::with(proj, osgb36);
    let resolution = tiles[0].resolution;
    let pixels = (proj.size / resolution).ceil().clamp(64.0, crate::aerial::MAX_PX as f64) as usize;
    let mut image = Aerial { w: pixels, h: pixels, size: proj.size, rgb: vec![0; pixels * pixels * 3], nir: vec![0; pixels * pixels], date: String::new(), items: String::new() };
    let mut groups = BTreeSet::new();
    let mut files: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut dates = Vec::new();
    let mut items = Vec::new();
    for tile in &tiles {
        if groups.insert(tile.group.clone()) {
            let names: Vec<_> = tiles.iter().filter(|t| t.group == tile.group).map(|t| t.member.clone()).collect();
            let result = zip::fetch_stream(http, &format!("https://environment.data.gov.uk/tiles/collections/survey/{}", tile.group), &names);
            if let Err(e) = &result { eprintln!("area_describer: EA aerial {}: {e}", tile.group); }
            files.extend(result.unwrap_or_default());
        }
        let Some(ecw) = files.remove(&tile.member) else { continue };
        let result = (|| {
            let reader = Reader::open_bytes(http, &ecw)?;
            let Some(bytes) = crop(&reader, &affine, proj.size, image.m_per_px())? else { return Ok(0) };
            overlay(&mut image, &bytes, &affine)
        })();
        match result {
            Ok(count) if count > 0 => { dates.push(tile.date.clone()); items.push(tile.member.clone()); }
            Ok(_) => {}
            Err(e) => eprintln!("area_describer: EA aerial {}: {e}", tile.member),
        }
        if crate::aerial::nodata_share(&image) < 0.001 { break; }
    }
    if items.is_empty() { return Err("EA aerial: no valid RGB pixels decoded over square".into()); }
    dates.sort(); dates.dedup();
    image.date = dates.join(";");
    image.items = format!("EA Vertical Aerial Photography RGB; {}", items.join(","));
    Ok(image)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layers::parse_arcgis_attributes;

    #[test]
    fn latest_exact_spatial_tile_controls_download_not_coarse_year() {
        let text = r#"{"features":[{"attributes":{"filename":"Ortho_RGBN_P1_20190807_20190807_20cm_res.ecw","os_ref":"TF6740","os_ref_5k":"TF6540","type":"RGBN","year":2019,"resolution":0.2}},{"attributes":{"filename":"Ortho_RGBN_P2_20200807_20200807_20cm_res.ecw","os_ref":"TF6740","os_ref_5k":"TF6540","type":"RGBN","year":2020,"resolution":0.2}}]}"#;
        let tiles = collect_tiles(&parse_arcgis_attributes(text).unwrap());
        assert_eq!(tiles.len(), 1);
        assert_eq!(tiles[0].date, "2020-08-07");
        assert_eq!(tiles[0].group, "vertical_aerial_photography_tiles_rgbn/2020/0.2/TF6540");
        assert!(parse_arcgis_attributes(r#"{"features":[],"exceededTransferLimit":true}"#).is_err());
        assert_eq!(archive_tile("TF6740"), Some("TF6540".into()));
        assert_eq!(archive_tile("SE2734nw"), Some("SE2530".into()));
        assert_eq!(archive_tile("TF673402"), Some("TF6540".into()));
    }
}
