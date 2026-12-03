use crate::{build::Projection, crs::{init_osgb36, osgb36, Affine}, found::Found, net::HttpClient, overture::Footprint, util::{f64_le, u16_le, u32_le}, zip};
use area::{Ground, GroundKind, StreetSurface, Vec2};
use serde_json::Value;

pub fn covers(lat: f64, lon: f64) -> bool {
    (49.7..=61.0).contains(&lat) && (-8.7..=2.0).contains(&lon)
}

pub(crate) fn tile(e: i32, n: i32) -> Option<String> {
    if !(0..=6).contains(&e) || !(0..=12).contains(&n) { return None; }
    let letters = b"ABCDEFGHJKLMNOPQRSTUVWXYZ";
    Some(format!("{}{}", letters[((19 - n) - (19 - n) % 5 + (e + 10) / 5) as usize] as char, letters[(((19 - n) * 5) % 25 + e % 5) as usize] as char))
}

fn members(http: &HttpClient, row: &Value, product: &str, wanted: &[&str]) -> Result<Vec<(String, Vec<u8>)>, String> {
    let url = row.get("url").and_then(Value::as_str).ok_or("OS download URL missing")?;
    let size = row.get("size").and_then(Value::as_f64).ok_or("OS download size missing")? as u64;
    let version = row.get("md5").and_then(Value::as_str).ok_or("OS download identity missing")?;
    let name = row.get("area").and_then(Value::as_str).unwrap_or("unknown");
    if version.len() != 32 || !version.bytes().all(|v| v.is_ascii_hexdigit()) || name.len() != 2 || !name.bytes().all(|v| v.is_ascii_uppercase()) { return Err("OS catalog identity malformed".into()); }
    let files = zip::fetch_range_members(http, url, size, |member| wanted.iter().find(|w| member.ends_with(&format!("_{w}"))).map(|w| w.to_string()))?;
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
        if u32_le(b, 0)? != 5 { continue; }
        let (e0, n0, e1, n1) = (f64_le(b, 4)?, f64_le(b, 12)?, f64_le(b, 20)?, f64_le(b, 28)?);
        let corners = [(e0, n0), (e0, n1), (e1, n0), (e1, n1)].map(|p| affine.to_map(p.0, p.1));
        if corners.iter().all(|p| p.0 < -10.0) || corners.iter().all(|p| p.1 < -10.0) || corners.iter().all(|p| p.0 > proj.size + 10.0) || corners.iter().all(|p| p.1 > proj.size + 10.0) { continue; }
        let (parts, points) = (u32_le(b, 36)? as usize, u32_le(b, 40)? as usize);
        if parts > points || 44 + parts * 4 + points * 16 > b.len() { return Err("OS shapefile invalid polygon counts".into()); }
        for part in 0..parts {
            let start = u32_le(b, 44 + part * 4)? as usize;
            let end = if part + 1 == parts { points } else { u32_le(b, 48 + part * 4)? as usize };
            if start > end || end > points { return Err("OS shapefile invalid polygon parts".into()); }
            let mut planar = Vec::new();
            for k in start..end {
                let i = 44 + parts * 4 + k * 16;
                planar.push(affine.to_map(f64_le(b, i)?, f64_le(b, i + 8)?));
            }
            let ring: Vec<Vec2> = planar.iter().map(|p| crate::build::v2(*p)).collect();
            if ring.len() >= 4 && area::geom::signed_area(&ring) < -4.0 { out.push(Outline { record: record - 1, planar }); }
        }
    }
    Ok(out)
}

fn column(dbf: &[u8], name: &str) -> Result<Vec<String>, String> {
    let (rows, header, width) = (u32_le(dbf, 4)? as usize, u16_le(dbf, 8)? as usize, u16_le(dbf, 10)? as usize);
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

fn product(http: &HttpClient, product: &str, wanted: &[&str], proj: &Projection, affine: &Affine) -> Result<Vec<Vec<(String, Vec<u8>)>>, String> {
    let corners = [(0.0, 0.0), (0.0, proj.size), (proj.size, 0.0), (proj.size, proj.size)].map(|p| affine.to_grid(p.0, p.1));
    if corners.iter().any(|p| !p.0.is_finite() || !p.1.is_finite()) { return Err("OS coordinate transform failed".into()); }
    let bytes = http.get_retry(&format!("https://api.os.uk/downloads/v1/products/{product}/downloads"), 45, 2)?;
    let catalog: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    let rows = catalog.as_array().ok_or("OS download catalog is not an array")?;
    let mut tiles: Vec<_> = corners.iter().filter_map(|p| tile((p.0 / 100000.0).floor() as i32, (p.1 / 100000.0).floor() as i32)).collect();
    tiles.sort(); tiles.dedup();
    let mut out = Vec::new();
    for tile in tiles {
        let row = rows.iter().find(|r| r.get("area").and_then(Value::as_str) == Some(&tile) && r.get("format").and_then(Value::as_str).is_some_and(|v| v.starts_with("ESRI"))).ok_or_else(|| format!("OS {product} tile {tile} not in catalog"))?;
        match members(http, row, product, wanted) {
            Ok(files) => out.push(files),
            Err(e) => eprintln!("area_describer: OS {product} {tile}: {e}"),
        }
    }
    Ok(out)
}

pub fn fetch(http: &HttpClient, proj: &Projection) -> Result<Vec<Footprint>, String> {
    init_osgb36(http)?;
    let affine = Affine::with(proj, osgb36);
    let mut out = Vec::new();
    for (_, file) in product(http, "OpenMapLocal", &["Building.shp", "ImportantBuilding.shp"], proj, &affine)?.into_iter().flatten() {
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

pub fn ground(http: &HttpClient, proj: &Projection) -> Result<Found, String> {
    init_osgb36(http)?;
    let affine = Affine::with(proj, osgb36);
    let mut out = Found { title: "OS OpenMap Local and OS Open Greenspace, Crown copyright and database right, Ordnance Survey (Open Government Licence v3)".into(), source: crate::authority::SourceKind::Register, ..Default::default() };
    let mut add = |g: Ground, planar: &[(f64, f64)]| {
        if let Some(outline) = crate::found::clip_ring(planar, proj.size) {
            out.ground.push(Ground { outline, ..g });
        }
    };
    for (name, file) in product(http, "OpenMapLocal", &["Woodland.shp", "SurfaceWater_Area.shp"], proj, &affine)?.into_iter().flatten() {
        let kind = if name.starts_with("Woodland") { GroundKind::Wood } else { GroundKind::Water };
        for o in outlines(&file, proj, &affine)? {
            add(Ground::new(kind, Vec::new()), &o.planar);
        }
    }
    for files in product(http, "OpenGreenspace", &["GreenspaceSite.shp", "GreenspaceSite.dbf"], proj, &affine)? {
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

