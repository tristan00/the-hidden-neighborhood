use crate::build::Projection;
use crate::elevation::{add_tile, geotiff};
use crate::ign_lidar::Affine;
use crate::json::{self, Json};
use crate::lidar::{self, Cloud, Point, BUFFER_M};
use crate::{bag3d, net, os_openmap};
use std::path::Path;

type Grid = fn(f64, f64) -> (f64, f64);

fn span(proj: &Projection, grid: Grid, b: f64) -> (f64, f64, f64, f64) {
    let affine = Affine::with(proj, grid);
    let corners = [(-b, -b), (proj.size + b, -b), (-b, proj.size + b), (proj.size + b, proj.size + b)].map(|p| affine.to_l93(p.0, p.1));
    corners.iter().fold((f64::MAX, f64::MAX, f64::MIN, f64::MIN), |r, c| (r.0.min(c.0), r.1.min(c.1), r.2.max(c.0), r.3.max(c.1)))
}

fn tiles(proj: &Projection, grid: Grid, b: f64, step: f64) -> Vec<(i64, i64)> {
    let (e0, n0, e1, n1) = span(proj, grid, b);
    let range = |a: f64, z: f64| (a / step).floor() as i64..=(z / step).floor() as i64;
    range(e0, e1).flat_map(|e| range(n0, n1).map(move |n| (e, n))).collect()
}

fn read_laz(bytes: &[u8], proj: &Projection, grid: Grid, points: &mut Vec<Point>) -> Result<(), String> {
    let affine = Affine::with(proj, grid);
    let (e0, n0, e1, n1) = span(proj, grid, BUFFER_M);
    lidar::decode_las_each(bytes, &mut |r| {
        if r.x < e0 || r.x > e1 || r.y < n0 || r.y > n1 || !r.z.is_finite() {
            return;
        }
        let Some(class) = (match r.class {
            26 => Some(2),
            c => crate::ign_lidar::asprs(c),
        }) else { return };
        let (x, y) = affine.to_map(r.x, r.y);
        points.push(Point { x: x as f32, y: y as f32, z: r.z as f32, class, ret: r.ret.max(1), nret: r.nret.max(r.ret).max(1) });
    })
}

fn cloud(points: Vec<Point>, proj: &Projection, unit: &str, year: u32, raster: bool) -> Result<Cloud, String> {
    if points.is_empty() {
        return Err(format!("{unit}: no elevation over the square"));
    }
    let mut c = Cloud { raw_points: points.len() as u64, points, size: proj.size, work_unit: unit.into(), year, date: String::new(), raster };
    if !raster {
        lidar::canonical_pub(&mut c.points);
        c = lidar::thin_to(&c, lidar::budget_for(proj.size));
    }
    Ok(c)
}

fn kept(proj: &Projection, cache: &Path, folder: &str, make: impl FnOnce() -> Result<Cloud, String>) -> Result<Cloud, String> {
    let dir = cache.join(folder);
    let (bin, _) = lidar::fixture_paths(&dir, proj.bbox());
    if bin.exists() {
        return lidar::load_fixture(&bin);
    }
    let c = make()?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    lidar::save_fixture(&c, &dir, proj.bbox(), None)?;
    Ok(c)
}

pub fn in_scotland(lat: f64, lon: f64) -> bool {
    (54.6..=60.9).contains(&lat) && (-8.7..=-0.7).contains(&lon) && lat > 54.95 + (lon + 3.05).max(0.0) * 0.8
}

pub fn scotland(proj: &Projection, cache: &Path) -> Result<Cloud, String> {
    const BUCKET: &str = "https://srsp-open-data.s3.eu-west-2.amazonaws.com";
    os_openmap::initialize(cache)?;
    kept(proj, cache, "scotland_lidar", || {
        let mut points = Vec::new();
        let mut year = 0;
        let mut phase = None;
        for (e, n) in tiles(proj, os_openmap::national_grid, BUFFER_M, 1000.0) {
            let Some(square) = os_openmap::tile((e / 100) as i32, (n / 100) as i32) else { continue };
            let name = format!("{square}{:02}{:02}", e % 100, n % 100);
            let order: Vec<u32> = phase.into_iter().chain([6, 5, 4, 3, 2, 1].into_iter().filter(|p| Some(*p) != phase)).collect();
            for p in order {
                let prefix = format!("lidar/phase-{p}/laz/27700/gridded/{name}");
                let listing = net::cached(&cache.join("scotland_lidar").join(format!("phase{p}_{name}.xml")), || net::get_retry(&format!("{BUCKET}/?list-type=2&prefix={prefix}"), 45, 2))?;
                let listing = String::from_utf8_lossy(&listing);
                let Some(key) = listing.split("<Key>").skip(1).filter_map(|s| s.split("</Key>").next()).find(|k| k.ends_with(".laz")) else { continue };
                let stamp = listing.split("<LastModified>").nth(1).and_then(|s| s.get(..4)).and_then(|y| y.parse().ok()).unwrap_or(0);
                let file = key.rsplit('/').next().unwrap_or(key);
                let bytes = net::cached(&lidar::raw_dir(cache).join("scotland").join(file), || net::get_retry(&format!("{BUCKET}/{key}"), 900, 2))?;
                read_laz(&bytes, proj, os_openmap::national_grid, &mut points)?;
                (phase, year) = (Some(p), stamp);
                break;
            }
        }
        cloud(points, proj, "Scottish_Public_Sector_LiDAR", year, false)
    })
}

pub fn ahn5(proj: &Projection, cache: &Path) -> Result<Cloud, String> {
    kept(proj, cache, "ahn5_lidar", || {
        let index = net::cached(&cache.join("ahn5_lidar/kaartbladindex.json"), || net::get_retry("https://service.pdok.nl/rws/ahn/atom/downloads/dsm_05m/kaartbladindex.json", 60, 2))?;
        let index = json::parse(&String::from_utf8_lossy(&index))?;
        let (e0, n0, e1, n1) = span(proj, bag3d::national_grid, BUFFER_M);
        let mut points = Vec::new();
        for f in index.get("features").and_then(Json::as_arr).unwrap_or(&[]) {
            let Some(sheet) = f.get("properties").and_then(|p| p.get("kaartbladNr")).and_then(Json::as_str).and_then(|s| s.split('_').nth(1)) else { continue };
            let ring = f.get("geometry").and_then(|g| g.get("coordinates")).and_then(Json::as_arr).and_then(|c| c.first()).and_then(Json::as_arr).unwrap_or(&[]);
            let axis = |k: usize| ring.iter().filter_map(move |p| p.as_arr()?.get(k)?.as_f64());
            let (w, s, n) = (axis(0).fold(f64::MAX, f64::min), axis(1).fold(f64::MAX, f64::min), axis(1).fold(f64::MIN, f64::max));
            let (dx, dy) = (1000.0, (n - s) / 5.0);
            for k in 0..25 {
                let (tw, tn) = (w + dx * (k % 5) as f64, n - dy * (k / 5) as f64);
                if tw > e1 || tw + dx < e0 || tn < n0 || tn - dy > n1 {
                    continue;
                }
                let file = format!("{sheet}_{:02}.LAZ", k + 1);
                let bytes = net::cached(&lidar::raw_dir(cache).join("ahn5").join(&file), || net::get_retry(&format!("https://geotiles.citg.tudelft.nl/AHN5_T/{file}"), 1800, 2))?;
                read_laz(&bytes, proj, bag3d::national_grid, &mut points)?;
            }
        }
        cloud(points, proj, "AHN5", 2023, false)
    })
}

pub fn in_wales(lat: f64, lon: f64) -> bool {
    (51.37..=53.45).contains(&lat) && (-5.35..=-2.65).contains(&lon) && !(lat < 51.6 && lon > -2.95)
}

pub fn wales(proj: &Projection, cache: &Path) -> Result<Cloud, String> {
    os_openmap::initialize(cache)?;
    let (s, w, n, e) = lidar::buffered(proj.bbox(), BUFFER_M);
    let types = "geonode:welsh_government_lidar_tile_catalogue_2020_2023";
    let found = crate::layers::fetch("wales_lidar", &crate::layers::Endpoint::Wfs { url: "https://datamap.gov.wales/geoserver/ows", types, format: "application/json" }, (s, w, n, e), cache)?;
    let mut points = Vec::new();
    let mut year = 0;
    for f in found.get("features").and_then(Json::as_arr).unwrap_or(&[]) {
        let text = |k: &str| f.get("properties").and_then(|p| p.get(k)).and_then(Json::as_str).unwrap_or("");
        let get = |link: &str| {
            let path = cache.join("wales_lidar").join(link.rsplit('/').next().unwrap_or(link));
            net::cached(&path, || net::get_retry(&format!("https://{}", link.trim_start_matches("https://")), 180, 2)).and_then(|b| geotiff(&b))
        };
        let (dsm, dtm) = (get(text("dsm_link"))?, get(text("dtm_link"))?);
        add_tile(&mut points, proj, os_openmap::national_grid, &dsm, &dtm);
        year = text("year").parse().unwrap_or(year);
    }
    cloud(points, proj, "Welsh_Government_LiDAR", year, true)
}

pub struct Canopy {
    raster: crate::elevation::Georaster,
    affine: Affine,
}

impl Canopy {
    pub fn holds_tree(&self, p: area::Vec2) -> bool {
        (0..25).any(|k| {
            let (e, n) = self.affine.to_l93((p.x + (k % 5) as f32 - 2.0) as f64, (p.y + (k / 5) as f32 - 2.0) as f64);
            self.raster.at(e, n) >= 1.5
        })
    }
}

pub fn canopy(proj: &Projection, cache: &Path) -> Result<Canopy, String> {
    os_openmap::initialize(cache)?;
    let (e0, n0, e1, n1) = span(proj, os_openmap::national_grid, 10.0);
    let (s, w, n, e) = proj.bbox();
    let url = format!("https://environment.data.gov.uk/spatialdata/vegetation-object-model/wcs?service=WCS&version=2.0.1&request=GetCoverage&CoverageId=ecae3bef-1e1d-4051-887b-9dc613c928ec__Vegetation_Object_Model_Elevation_2022&format=image/tiff&subset=E({e0:.0},{e1:.0})&subset=N({n0:.0},{n1:.0})");
    let bytes = net::cached(&cache.join(format!("vom_{s:.5}_{w:.5}_{n:.5}_{e:.5}.tif")), || net::get_retry(&url, 90, 2))?;
    let raster = geotiff(&bytes)?;
    Ok(Canopy { raster, affine: Affine::with(proj, os_openmap::national_grid) })
}

fn utm33(lat: f64, lon: f64) -> (f64, f64) {
    crate::de::utm(lat, lon, 33)
}

pub fn in_saxony(lat: f64, lon: f64) -> bool {
    (50.4..=51.69).contains(&lat) && (11.87..=15.04).contains(&lon)
}

const SAXON_SHARE: &str = "https://geocloud.landesvermessung.sachsen.de/public.php/dav/files";

pub fn saxon_models(proj: &Projection, cache: &Path) -> Result<Vec<crate::scene::Building>, String> {
    let mut out = Vec::new();
    for (e, n) in tiles(proj, utm33, 0.0, 2000.0) {
        let name = format!("lod2_33{}_{}_2_sn", e * 2, n * 2);
        let files = crate::zip_stream::fetch(&format!("{SAXON_SHARE}/AyJqXpJAZJXomCb/{name}_citygml.zip"), &[format!("{name}.gml")], &cache.join("saxony"))?;
        for (_, bytes) in files {
            out.extend(crate::bavaria::parse(&String::from_utf8_lossy(&bytes), proj, 33)?);
        }
    }
    if out.is_empty() { Err("Saxony LoD2: no buildings over the square".into()) } else { Ok(out) }
}

pub fn saxony(proj: &Projection, cache: &Path) -> Result<Cloud, String> {
    let mut points = Vec::new();
    for (e, n) in tiles(proj, utm33, BUFFER_M, 2000.0) {
        let get = |kind: &str, share: &str| {
            let name = format!("{kind}_33{}_{}_2_sn", e * 2, n * 2);
            let files = crate::zip_stream::fetch(&format!("{SAXON_SHARE}/{share}/{name}_tiff.zip"), &[format!("{name}.tif")], &cache.join("saxony"))?;
            geotiff(&files[0].1)
        };
        let (dsm, dtm) = (get("dom1", "S6wwnFwX7882sZm")?, get("dgm1", "JCcXyifaNdLDnxZ")?);
        add_tile(&mut points, proj, utm33, &dsm, &dtm);
    }
    cloud(points, proj, "Saxony_DOM1_DGM1", 0, true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_british_nations_are_told_apart() {
        assert!(in_scotland(55.938, -4.3149) && in_scotland(57.1, -2.1) && !in_scotland(54.98, -1.61) && !in_scotland(55.0, -1.5));
        assert!(in_wales(51.6116, -3.0031) && in_wales(53.2, -4.1) && !in_wales(51.45, -2.6) && !in_wales(53.4, -2.5));
        assert!(in_saxony(51.0896, 13.7267));
    }

    #[test]
    fn a_square_over_a_tile_seam_asks_for_both_tiles() {
        let grid: Grid = |lat, lon| (lon * 100_000.0, lat * 100_000.0);
        let proj = Projection::with_size(0.01, 0.01, 200.0);
        assert_eq!(tiles(&proj, grid, 0.0, 1000.0).len(), 4);
    }
}
