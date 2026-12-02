use crate::{build::Projection, found::Found, ign_lidar::Affine, json::{self, Json}, net, overture::Footprint};
use area::{Ground, GroundKind, StreetSurface, Vec2};
use proj4rs::{Proj, transform::transform};
use std::{path::Path, sync::{Mutex, OnceLock}};

static CRS: OnceLock<(Proj, Proj)> = OnceLock::new();
static INIT: Mutex<()> = Mutex::new(());

pub fn covers(lat: f64, lon: f64) -> bool {
    (49.7..=61.0).contains(&lat) && (-8.7..=2.0).contains(&lon)
}

pub(crate) fn initialize(cache: &Path) -> Result<(), String> {
    let _guard = INIT.lock().unwrap();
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

pub(crate) fn tile(e: i32, n: i32) -> Option<String> {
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

fn members(row: &Json, product: &str, wanted: &[&str], cache: &Path) -> Result<Vec<(String, Vec<u8>)>, String> {
    let url = row.get("url").and_then(Json::as_str).ok_or("OS download URL missing")?;
    let size = row.get("size").and_then(Json::as_f64).ok_or("OS download size missing")? as u64;
    let version = row.get("md5").and_then(Json::as_str).ok_or("OS download identity missing")?;
    let name = row.get("area").and_then(Json::as_str).unwrap_or("unknown");
    if version.len() != 32 || !version.bytes().all(|v| v.is_ascii_hexdigit()) || name.len() != 2 || !name.bytes().all(|v| v.is_ascii_uppercase()) { return Err("OS catalog identity malformed".into()); }
    let folder = cache.join("os_openmap").join(format!("{}{name}_{version}", if product == "OpenMapLocal" { "" } else { product }));
    if wanted.iter().all(|w| folder.join(w).exists()) {
        return wanted.iter().map(|w| std::fs::read(folder.join(w)).map(|b| (w.to_string(), b)).map_err(|e| e.to_string())).collect();
    }
    let tail = net::get_range(url, size.saturating_sub(65536), size.min(65536))?;
    let end = tail.windows(4).rposition(|v| v == b"PK\x05\x06").ok_or("OS ZIP directory missing")?;
    let directory = net::get_range(url, u32le(&tail, end + 16)? as u64, u32le(&tail, end + 12)? as u64)?;
    let mut i = 0;
    let mut files = Vec::new();
    while directory.get(i..i + 4) == Some(b"PK\x01\x02") {
        let (length, extra, note) = (u16le(&directory, i + 28)?, u16le(&directory, i + 30)?, u16le(&directory, i + 32)?);
        let member = std::str::from_utf8(directory.get(i + 46..i + 46 + length).ok_or("OS ZIP filename truncated")?).map_err(|e| e.to_string())?;
        if let Some(target) = wanted.iter().find(|w| member.ends_with(&format!("_{w}"))) {
            let method = u16le(&directory, i + 10)?;
            let compressed = u32le(&directory, i + 20)?;
            let uncompressed = u32le(&directory, i + 24)?;
            let offset = u32le(&directory, i + 42)? as u64;
            let bytes = net::cached(&folder.join(target), || {
                let header = net::get_range(url, offset, 30)?;
                let start = offset + 30 + u16le(&header, 26)? as u64 + u16le(&header, 28)? as u64;
                let compressed = net::get_range(url, start, compressed as u64)?;
                let data = match method { 0 => compressed, 8 => miniz_oxide::inflate::decompress_to_vec(&compressed).map_err(|e| format!("OS ZIP inflate: {e:?}"))?, _ => return Err("OS ZIP unsupported compression".into()) };
                if data.len() != uncompressed { return Err("OS ZIP expanded length mismatch".into()); }
                Ok(data)
            })?;
            files.push((target.to_string(), bytes));
        }
        i += 46 + length + extra + note;
    }
    if files.is_empty() { Err(format!("OS {product} ZIP holds none of the wanted files")) } else { Ok(files) }
}

struct Outline {
    record: usize,
    planar: Vec<(f64, f64)>,
}

fn outlines(bytes: &[u8], proj: &Projection, affine: &Affine) -> Result<Vec<Outline>, String> {
    if bytes.len() < 100 || bytes[..4] != [0, 0, 0x27, 0x0a] { return Err("OS file is not a shapefile".into()); }
    let mut out = Vec::new();
    let (mut offset, mut record) = (100, 0);
    while offset + 8 <= bytes.len() {
        let len = u32::from_be_bytes(bytes[offset + 4..offset + 8].try_into().unwrap()) as usize * 2;
        let b = bytes.get(offset + 8..offset + 8 + len).ok_or("OS shapefile truncated record")?;
        offset += 8 + len;
        record += 1;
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
            let mut planar = Vec::new();
            for k in start..end {
                let i = 44 + parts * 4 + k * 16;
                planar.push(affine.to_map(f64le(b, i)?, f64le(b, i + 8)?));
            }
            let ring: Vec<Vec2> = planar.iter().map(|p| crate::build::v2(*p)).collect();
            if ring.len() >= 4 && area::geom::signed_area(&ring) < -4.0 { out.push(Outline { record: record - 1, planar }); }
        }
    }
    Ok(out)
}

fn column(dbf: &[u8], name: &str) -> Result<Vec<String>, String> {
    let (rows, header, width) = (u32le(dbf, 4)?, u16le(dbf, 8)?, u16le(dbf, 10)?);
    let (mut at, mut field) = (1, 32);
    while field + 32 <= header {
        let f = dbf.get(field..field + 32).ok_or("truncated dBase file")?;
        if f[..11].split(|b| *b == 0).next() == Some(name.as_bytes()) {
            return (0..rows).map(|r| {
                let i = header + r * width + at;
                dbf.get(i..i + f[16] as usize).map(|b| String::from_utf8_lossy(b).trim().to_string()).ok_or_else(|| "truncated dBase file".into())
            }).collect();
        }
        at += f[16] as usize;
        field += 32;
    }
    Err(format!("dBase file has no {name}"))
}

fn product(product: &str, wanted: &[&str], proj: &Projection, affine: &Affine, cache: &Path) -> Result<Vec<Vec<(String, Vec<u8>)>>, String> {
    let corners = [(0.0, 0.0), (0.0, proj.size), (proj.size, 0.0), (proj.size, proj.size)].map(|p| affine.to_l93(p.0, p.1));
    if corners.iter().any(|p| !p.0.is_finite() || !p.1.is_finite()) { return Err("OS coordinate transform failed".into()); }
    let period = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_err(|e| e.to_string())?.as_secs() / (86400 * 30);
    let stem = if product == "OpenMapLocal" { "catalog".to_string() } else { format!("catalog_{product}") };
    let bytes = net::cached(&cache.join(format!("os_openmap/{stem}_{period}.json")), || net::get_retry(&format!("https://api.os.uk/downloads/v1/products/{product}/downloads"), 45, 2))?;
    let catalog = json::parse(&String::from_utf8_lossy(&bytes))?;
    let rows = catalog.as_arr().ok_or("OS download catalog is not an array")?;
    let mut tiles: Vec<_> = corners.iter().filter_map(|p| tile((p.0 / 100000.0).floor() as i32, (p.1 / 100000.0).floor() as i32)).collect();
    tiles.sort(); tiles.dedup();
    let mut out = Vec::new();
    for tile in tiles {
        let row = rows.iter().find(|r| r.get("area").and_then(Json::as_str) == Some(&tile) && r.get("format").and_then(Json::as_str).is_some_and(|v| v.starts_with("ESRI"))).ok_or_else(|| format!("OS {product} tile {tile} not in catalog"))?;
        match members(row, product, wanted, cache) {
            Ok(files) => out.push(files),
            Err(e) => eprintln!("area_describer: OS {product} {tile}: {e}"),
        }
    }
    Ok(out)
}

pub fn fetch(proj: &Projection, cache: &Path) -> Result<Vec<Footprint>, String> {
    initialize(cache)?;
    let affine = Affine::with(proj, national_grid);
    let mut out = Vec::new();
    for (_, file) in product("OpenMapLocal", &["Building.shp", "ImportantBuilding.shp"], proj, &affine, cache)?.into_iter().flatten() {
        out.extend(outlines(&file, proj, &affine)?.into_iter().map(|o| Footprint {
            ring: o.planar.iter().map(|p| proj.unproject(p.0, p.1)).collect(),
            source: "OS OpenMap Local (OGL v3; generalised buildings)".into(),
            ..Footprint::default()
        }));
    }
    if out.is_empty() { Err("OS OpenMap: no building polygons returned".into()) } else { Ok(out) }
}

fn greenspace(function: &str) -> Option<Ground> {
    let (kind, sport, surface) = match function {
        "Bowling Green" => (GroundKind::Pitch, Some("bowls"), Some(StreetSurface::Grass)),
        "Tennis Court" => (GroundKind::Pitch, Some("tennis"), None),
        "Other Sports Facility" | "Playing Field" | "Golf Course" => (GroundKind::Park, None, None),
        "Play Space" => (GroundKind::Playground, None, None),
        "Public Park Or Garden" | "Allotments Or Community Growing Spaces" | "Cemetery" | "Religious Grounds" => (GroundKind::Park, None, None),
        _ => return None,
    };
    Some(Ground { sport: sport.map(str::to_string), surface, ..Ground::new(kind, Vec::new()) })
}

pub fn ground(proj: &Projection, cache: &Path) -> Result<Found, String> {
    initialize(cache)?;
    let affine = Affine::with(proj, national_grid);
    let mut out = Found { title: "OS OpenMap Local and OS Open Greenspace, Crown copyright and database right, Ordnance Survey (Open Government Licence v3)".into(), source: crate::authority::SourceKind::Register, ..Default::default() };
    let mut add = |g: Ground, planar: &[(f64, f64)]| {
        if let Some(outline) = crate::found::clip_ring(planar, proj.size) {
            out.ground.push(Ground { outline, ..g });
        }
    };
    for (name, file) in product("OpenMapLocal", &["Woodland.shp", "SurfaceWater_Area.shp"], proj, &affine, cache)?.into_iter().flatten() {
        let kind = if name.starts_with("Woodland") { GroundKind::Wood } else { GroundKind::Water };
        for o in outlines(&file, proj, &affine)? {
            add(Ground::new(kind, Vec::new()), &o.planar);
        }
    }
    for files in product("OpenGreenspace", &["GreenspaceSite.shp", "GreenspaceSite.dbf"], proj, &affine, cache)? {
        let get = |end: &str| files.iter().find(|f| f.0.ends_with(end)).map(|f| f.1.as_slice()).ok_or("OS Open Greenspace: file missing");
        let functions = column(get("dbf")?, "function")?;
        for o in outlines(get("shp")?, proj, &affine)? {
            if let Some(g) = functions.get(o.record).and_then(|f| greenspace(f)) {
                add(g, &o.planar);
            }
        }
    }
    Ok(out)
}

