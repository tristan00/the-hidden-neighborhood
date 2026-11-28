use crate::{build::Projection, ign_lidar::Affine, json::{self, Json}, net, overture::Footprint};
use proj4rs::{Proj, transform::transform};
use std::{path::Path, sync::OnceLock};

const CATALOG: &str = "https://api.os.uk/downloads/v1/products/OpenMapLocal/downloads";
static CRS: OnceLock<(Proj, Proj)> = OnceLock::new();

pub fn covers(lat: f64, lon: f64) -> bool {
    (49.7..=61.0).contains(&lat) && (-8.7..=2.0).contains(&lon)
}

pub(crate) fn initialize(cache: &Path) -> Result<(), String> {
    if CRS.get().is_some() { return Ok(()); }
    let bytes = net::cached(&cache.join("os_openmap/ostn15.gsb"), || {
        let archive = net::get_retry("https://www.ordnancesurvey.co.uk/documents/resources/OSTN15-NTv2.zip", 120, 2)?;
        unzip_grid(&archive)
    })?;
    std::panic::catch_unwind(|| proj4rs::nadgrids::catalog::with_catalog(|catalog| proj4rs::nadgrids::formats::read(catalog, "uk_ostn15", &mut std::io::Cursor::new(bytes))))
        .map_err(|_| "OSTN15 grid decoder failed".to_string())?.map_err(|e| e.to_string())?;
    let world = Proj::from_proj_string("+proj=longlat +datum=WGS84 +no_defs").map_err(|e| e.to_string())?;
    let grid = Proj::from_proj_string("+proj=tmerc +lat_0=49 +lon_0=-2 +k=0.9996012717 +x_0=400000 +y_0=-100000 +ellps=airy +nadgrids=uk_ostn15 +units=m +no_defs").map_err(|e| e.to_string())?;
    let _ = CRS.set((world, grid));
    Ok(())
}

pub(crate) fn national_grid(lat: f64, lon: f64) -> (f64, f64) {
    let (world, grid) = CRS.get().unwrap();
    let mut p = (lon.to_radians(), lat.to_radians(), 0.0);
    if transform(world, grid, &mut p).is_err() { return (f64::NAN, f64::NAN); }
    (p.0, p.1)
}

fn tile(e: i32, n: i32) -> Option<String> {
    if !(0..=6).contains(&e) || !(0..=12).contains(&n) { return None; }
    let letters = b"ABCDEFGHJKLMNOPQRSTUVWXYZ";
    Some(format!("{}{}", letters[((19 - n) - (19 - n) % 5 + (e + 10) / 5) as usize] as char, letters[(((19 - n) * 5) % 25 + e % 5) as usize] as char))
}

fn u16le(b: &[u8], i: usize) -> Result<usize, String> { Ok(u16::from_le_bytes(b.get(i..i + 2).ok_or("truncated ZIP")?.try_into().unwrap()) as usize) }
fn u32le(b: &[u8], i: usize) -> Result<usize, String> { Ok(u32::from_le_bytes(b.get(i..i + 4).ok_or("truncated binary")?.try_into().unwrap()) as usize) }
fn f64le(b: &[u8], i: usize) -> Result<f64, String> { Ok(f64::from_le_bytes(b.get(i..i + 8).ok_or("truncated shapefile")?.try_into().unwrap())) }

fn unzip_grid(archive: &[u8]) -> Result<Vec<u8>, String> {
    let end = archive.windows(4).rposition(|v| v == b"PK\x05\x06").ok_or("OSTN15 ZIP directory missing")?;
    let mut i = u32le(archive, end + 16)?;
    while archive.get(i..i + 4) == Some(b"PK\x01\x02") {
        let (length, extra, note) = (u16le(archive, i + 28)?, u16le(archive, i + 30)?, u16le(archive, i + 32)?);
        let name = std::str::from_utf8(archive.get(i + 46..i + 46 + length).ok_or("OSTN15 ZIP filename truncated")?).map_err(|e| e.to_string())?;
        if name.contains("OSGBtoETRS") && name.ends_with(".gsb") {
            let offset = u32le(archive, i + 42)?;
            let start = offset + 30 + u16le(archive, offset + 26)? + u16le(archive, offset + 28)?;
            let bytes = archive.get(start..start + u32le(archive, i + 20)?).ok_or("OSTN15 ZIP member truncated")?;
            return match u16le(archive, i + 10)? { 0 => Ok(bytes.to_vec()), 8 => miniz_oxide::inflate::decompress_to_vec(bytes).map_err(|e| format!("OSTN15 inflate: {e:?}")), _ => Err("OSTN15 ZIP unsupported compression".into()) };
        }
        i += 46 + length + extra + note;
    }
    Err("OSTN15 NTv2 grid not in download".into())
}

fn building_files(row: &Json, cache: &Path) -> Result<Vec<Vec<u8>>, String> {
    let url = row.get("url").and_then(Json::as_str).ok_or("OS download URL missing")?;
    let size = row.get("size").and_then(Json::as_f64).ok_or("OS download size missing")? as u64;
    let version = row.get("md5").and_then(Json::as_str).ok_or("OS download identity missing")?;
    let name = row.get("area").and_then(Json::as_str).unwrap_or("unknown");
    if version.len() != 32 || !version.bytes().all(|v| v.is_ascii_hexdigit()) || name.len() != 2 || !name.bytes().all(|v| v.is_ascii_uppercase()) { return Err("OS catalog identity malformed".into()); }
    let folder = cache.join("os_openmap").join(format!("{name}_{version}"));
    let paths = [folder.join("Building.shp"), folder.join("ImportantBuilding.shp")];
    if paths.iter().all(|p| p.exists()) { return paths.iter().map(|p| std::fs::read(p).map_err(|e| e.to_string())).collect(); }
    let tail = net::get_range(url, size.saturating_sub(65536), size.min(65536))?;
    let end = tail.windows(4).rposition(|v| v == b"PK\x05\x06").ok_or("OS ZIP directory missing")?;
    let directory = net::get_range(url, u32le(&tail, end + 16)? as u64, u32le(&tail, end + 12)? as u64)?;
    let mut i = 0;
    let mut files = Vec::new();
    while directory.get(i..i + 4) == Some(b"PK\x01\x02") {
        let (length, extra, note) = (u16le(&directory, i + 28)?, u16le(&directory, i + 30)?, u16le(&directory, i + 32)?);
        let member = std::str::from_utf8(directory.get(i + 46..i + 46 + length).ok_or("OS ZIP filename truncated")?).map_err(|e| e.to_string())?;
        let target = if member.ends_with("_ImportantBuilding.shp") { Some(&paths[1]) } else if member.ends_with("_Building.shp") { Some(&paths[0]) } else { None };
        if let Some(path) = target {
            let method = u16le(&directory, i + 10)?;
            let compressed = u32le(&directory, i + 20)?;
            let uncompressed = u32le(&directory, i + 24)?;
            let offset = u32le(&directory, i + 42)? as u64;
            let bytes = net::cached(path, || {
                let header = net::get_range(url, offset, 30)?;
                let start = offset + 30 + u16le(&header, 26)? as u64 + u16le(&header, 28)? as u64;
                let compressed = net::get_range(url, start, compressed as u64)?;
                let data = match method { 0 => compressed, 8 => miniz_oxide::inflate::decompress_to_vec(&compressed).map_err(|e| format!("OS ZIP inflate: {e:?}"))?, _ => return Err("OS ZIP unsupported compression".into()) };
                if data.len() != uncompressed { return Err("OS ZIP expanded length mismatch".into()); }
                Ok(data)
            })?;
            files.push(bytes);
        }
        i += 46 + length + extra + note;
    }
    if files.is_empty() { Err("OS ZIP contains no building shapefiles".into()) } else { Ok(files) }
}

fn footprints(bytes: &[u8], proj: &Projection, affine: &Affine) -> Result<Vec<Footprint>, String> {
    if bytes.len() < 100 || bytes[..4] != [0, 0, 0x27, 0x0a] { return Err("OS building file is not a shapefile".into()); }
    let mut out = Vec::new();
    let mut offset = 100;
    while offset + 8 <= bytes.len() {
        let len = u32::from_be_bytes(bytes[offset + 4..offset + 8].try_into().unwrap()) as usize * 2;
        let b = bytes.get(offset + 8..offset + 8 + len).ok_or("OS shapefile truncated record")?;
        offset += 8 + len;
        if u32le(b, 0)? != 5 { continue; }
        let (e0, n0, e1, n1) = (f64le(b, 4)?, f64le(b, 12)?, f64le(b, 20)?, f64le(b, 28)?);
        let corners = [(e0, n0), (e0, n1), (e1, n0), (e1, n1)].map(|p| affine.to_map(p.0, p.1));
        if corners.iter().all(|p| p.0 < -10.0) || corners.iter().all(|p| p.1 < -10.0) || corners.iter().all(|p| p.0 > proj.size + 10.0) || corners.iter().all(|p| p.1 > proj.size + 10.0) { continue; }
        let (parts, points) = (u32le(b, 36)?, u32le(b, 40)?);
        if parts > points || 44 + parts * 4 + points * 16 > b.len() { return Err("OS shapefile invalid polygon counts".into()); }
        for part in 0..parts {
            let start = u32le(b, 44 + part * 4)?;
            let end = if part + 1 == parts { points } else { u32le(b, 48 + part * 4)? };
            if start > end || end > points { return Err("OS shapefile invalid polygon parts".into()); }
            let mut ring = Vec::new();
            let mut planar = Vec::new();
            for k in start..end {
                let i = 44 + parts * 4 + k * 16;
                let (x, y) = affine.to_map(f64le(b, i)?, f64le(b, i + 8)?);
                planar.push(area::Vec2::new(x as f32, y as f32));
                ring.push(proj.unproject(x, y));
            }
            if planar.len() < 4 || area::geom::signed_area(&planar) >= -4.0 { continue; }
            out.push(Footprint { ring, source: "OS OpenMap Local (OGL v3; generalised buildings)".into(), ..Footprint::default() });
        }
    }
    Ok(out)
}

pub fn fetch(proj: &Projection, cache: &Path) -> Result<Vec<Footprint>, String> {
    initialize(cache)?;
    let affine = Affine::with(proj, national_grid);
    let corners = [(0.0, 0.0), (0.0, proj.size), (proj.size, 0.0), (proj.size, proj.size)].map(|p| affine.to_l93(p.0, p.1));
    if corners.iter().any(|p| !p.0.is_finite() || !p.1.is_finite()) { return Err("OS coordinate transform failed".into()); }
    let period = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_err(|e| e.to_string())?.as_secs() / (86400 * 30);
    let bytes = net::cached(&cache.join(format!("os_openmap/catalog_{period}.json")), || net::get_retry(CATALOG, 45, 2))?;
    let catalog = json::parse(&String::from_utf8_lossy(&bytes))?;
    let rows = catalog.as_arr().ok_or("OS download catalog is not an array")?;
    let mut tiles: Vec<_> = corners.iter().filter_map(|p| tile((p.0 / 100000.0).floor() as i32, (p.1 / 100000.0).floor() as i32)).collect();
    tiles.sort(); tiles.dedup();
    let mut out = Vec::new();
    for tile in tiles {
        let row = rows.iter().find(|r| r.get("area").and_then(Json::as_str) == Some(&tile) && r.get("format").and_then(Json::as_str).is_some_and(|v| v.starts_with("ESRI"))).ok_or_else(|| format!("OS building tile {tile} not in catalog"))?;
        match building_files(row, cache) {
            Ok(files) => for file in files { out.extend(footprints(&file, proj, &affine)?); },
            Err(e) => eprintln!("area_describer: OS OpenMap {tile}: {e}"),
        }
    }
    if out.is_empty() { Err("OS OpenMap: no building polygons returned".into()) } else { Ok(out) }
}
