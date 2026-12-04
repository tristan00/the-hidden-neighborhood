use crate::build::Projection;
use crate::crs::{grid_tiles, init_osgb36, osgb36, rd_new, span, utm33, Affine};
use crate::elevation::{add_tile, geotiff};
use crate::lidar::{self, asprs_standard, Cloud, CloudBuilder, Point, BUFFER_M};
use crate::net::HttpClient;
use crate::os_openmap;
use serde_json::Value;

fn raster_cloud(points: Vec<Point>, proj: &Projection, unit: &str, year: u32) -> Result<Cloud, String> {
    if points.is_empty() {
        return Err(format!("{unit}: no elevation over the square"));
    }
    Ok(Cloud { raw_points: points.len() as u64, points, size: proj.size, work_unit: unit.into(), year, date: String::new(), raster: true })
}

pub fn in_scotland(lat: f64, lon: f64) -> bool {
    (54.6..=60.9).contains(&lat) && (-8.7..=-0.7).contains(&lon) && lat > 54.95 + (lon + 3.05).max(0.0) * 0.8
}

pub fn scotland(http: &HttpClient, proj: &Projection) -> Result<Cloud, String> {
    const BUCKET: &str = "https://srsp-open-data.s3.eu-west-2.amazonaws.com";
    init_osgb36(http)?;
    let mut cb = CloudBuilder::new(proj, osgb36)?;
    let mut year = 0;
    let mut phase = None;
    for (e, n) in grid_tiles(proj, osgb36, BUFFER_M, 1000.0) {
        let Some(square) = os_openmap::tile((e / 100) as i32, (n / 100) as i32) else { continue };
        let name = format!("{square}{:02}{:02}", e % 100, n % 100);
        let order: Vec<u32> = phase.into_iter().chain([6, 5, 4, 3, 2, 1].into_iter().filter(|p| Some(*p) != phase)).collect();
        for p in order {
            let prefix = format!("lidar/phase-{p}/laz/27700/gridded/{name}");
            let listing = http.get_retry(&format!("{BUCKET}/?list-type=2&prefix={prefix}"), 45, 2)?;
            let listing = String::from_utf8_lossy(&listing);
            let Some(key) = listing.split("<Key>").skip(1).filter_map(|s| s.split("</Key>").next()).find(|k| k.ends_with(".laz")) else { continue };
            let stamp = listing.split("<LastModified>").nth(1).and_then(|s| s.get(..4)).and_then(|y| y.parse().ok()).unwrap_or(0);
            let bytes = http.get_retry(&format!("{BUCKET}/{key}"), 900, 2)?;
            cb.push_las(&bytes, asprs_standard)?;
            (phase, year) = (Some(p), stamp);
            break;
        }
    }
    cb.finish("Scottish_Public_Sector_LiDAR", year, Some(String::new()), "Scottish_Public_Sector_LiDAR: no elevation over the square")
}

pub fn ahn5(http: &HttpClient, proj: &Projection) -> Result<Cloud, String> {
    let index = http.get_retry("https://service.pdok.nl/rws/ahn/atom/downloads/dsm_05m/kaartbladindex.json", 60, 2)?;
    let index: Value = serde_json::from_slice(&index).map_err(|e| e.to_string())?;
    let mut cb = CloudBuilder::new(proj, rd_new)?;
    let (e0, n0, e1, n1) = cb.span();
    for f in index.get("features").and_then(Value::as_array).map_or(&[][..], Vec::as_slice) {
        let Some(sheet) = f.get("properties").and_then(|p| p.get("kaartbladNr")).and_then(Value::as_str).and_then(|s| s.split('_').nth(1)) else { continue };
        let ring = f.get("geometry").and_then(|g| g.get("coordinates")).and_then(Value::as_array).and_then(|c| c.first()).and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
        let axis = |k: usize| ring.iter().filter_map(move |p| p.as_array()?.get(k)?.as_f64());
        let (w, s, n) = (axis(0).fold(f64::MAX, f64::min), axis(1).fold(f64::MAX, f64::min), axis(1).fold(f64::MIN, f64::max));
        let (dx, dy) = (1000.0, (n - s) / 5.0);
        for k in 0..25 {
            let (tw, tn) = (w + dx * (k % 5) as f64, n - dy * (k / 5) as f64);
            if tw > e1 || tw + dx < e0 || tn < n0 || tn - dy > n1 {
                continue;
            }
            let file = format!("{sheet}_{:02}.LAZ", k + 1);
            let bytes = http.get_retry(&format!("https://geotiles.citg.tudelft.nl/AHN5_T/{file}"), 1800, 2)?;
            cb.push_las(&bytes, asprs_standard)?;
        }
    }
    cb.finish("AHN5", 2023, Some(String::new()), "AHN5: no elevation over the square")
}

pub fn in_wales(lat: f64, lon: f64) -> bool {
    (51.37..=53.45).contains(&lat) && (-5.35..=-2.65).contains(&lon) && !(lat < 51.6 && lon > -2.95)
}

pub fn wales(http: &HttpClient, proj: &Projection) -> Result<Cloud, String> {
    init_osgb36(http)?;
    let (s, w, n, e) = lidar::buffered(proj.bbox(), BUFFER_M);
    let types = "geonode:welsh_government_lidar_tile_catalogue_2020_2023";
    let found = crate::layers::fetch(http, "wales_lidar", &crate::layers::Endpoint::wfs("https://datamap.gov.wales/geoserver/ows", types, "application/json"), (s, w, n, e))?;
    let mut points = Vec::new();
    let mut year = 0;
    for f in found.get("features").and_then(Value::as_array).map_or(&[][..], Vec::as_slice) {
        let text = |k: &str| f.get("properties").and_then(|p| p.get(k)).and_then(Value::as_str).unwrap_or("");
        let get = |link: &str| http.get_retry(&format!("https://{}", link.trim_start_matches("https://")), 180, 2).and_then(|b| geotiff(&b));
        let (dsm, dtm) = (get(text("dsm_link"))?, get(text("dtm_link"))?);
        add_tile(&mut points, proj, osgb36, &dsm, &dtm);
        year = text("year").parse().unwrap_or(year);
    }
    raster_cloud(points, proj, "Welsh_Government_LiDAR", year)
}

pub struct Canopy {
    raster: crate::elevation::Georaster,
    affine: Affine,
    pub title: &'static str,
}

impl Canopy {
    pub fn height_at(&self, p: area::Vec2) -> f32 {
        let mut best = 0.0f32;
        for k in 0..9 {
            let (e, n) = self.affine.to_grid((p.x + (k % 3) as f32 - 1.0) as f64, (p.y + (k / 3) as f32 - 1.0) as f64);
            let h = self.raster.at(e, n);
            if h.is_finite() && h > best {
                best = h;
            }
        }
        best
    }

    pub fn holds_tree(&self, p: area::Vec2) -> bool {
        (0..25).any(|k| {
            let (e, n) = self.affine.to_grid((p.x + (k % 5) as f32 - 2.0) as f64, (p.y + (k / 5) as f32 - 2.0) as f64);
            self.raster.at(e, n) >= 1.5
        })
    }
}

pub fn canopy(http: &HttpClient, proj: &Projection) -> Result<Canopy, String> {
    init_osgb36(http)?;
    let (e0, n0, e1, n1) = span(proj, osgb36, 10.0);
    let url = crate::layers::wcs20_url(
        "https://environment.data.gov.uk/spatialdata/vegetation-object-model/wcs",
        "ecae3bef-1e1d-4051-887b-9dc613c928ec__Vegetation_Object_Model_Elevation_2022",
        ("E", e0.round(), e1.round()),
        ("N", n0.round(), n1.round()),
        None,
        None,
    );
    let bytes = http.get_retry(&url, 90, 2)?;
    let raster = geotiff(&bytes)?;
    Ok(Canopy { raster, affine: Affine::with(proj, osgb36), title: "canopy from the Vegetation Object Model 2022, Environment Agency (Open Government Licence v3)" })
}

pub fn meta_canopy(http: &HttpClient, lat: f64, lon: f64, proj: &Projection) -> Result<Canopy, String> {
    let qk = crate::cog::quadkey(lat, lon, 9);
    let url = format!("https://dataforgood-fb-data.s3.amazonaws.com/forests/v1/alsgedi_global_v6_float/chm/{qk}.tif");
    let cog = crate::cog::Cog::open(http, &url)?;
    let affine = Affine::with(proj, crate::crs::web_mercator);
    let (x0, y0, x1, y1) = affine.span(proj.size, 15.0);
    let (c0, r0, w, h) = cog.window_bounds(x0, y1, x1, y0);
    if w > 2048 || h > 2048 {
        return Err("Meta/WRI CHM: window exceeds tile bounds".into());
    }
    let raw = cog.read_window_u8(http, c0, r0, w, h)?;
    let v: Vec<f32> = raw.into_iter().map(|b| if b == 255 { f32::NAN } else { b as f32 }).collect();
    let t = [cog.transform[0] + c0 as f64 * cog.transform[2], cog.transform[1] - r0 as f64 * cog.transform[3], cog.transform[2], cog.transform[3]];
    let raster = crate::elevation::Georaster::new(w, h, v, t);
    Ok(Canopy { raster, affine, title: "canopy height from Meta/WRI Global Canopy Height Map 1 m (CC BY 4.0)" })
}

pub fn in_saxony(lat: f64, lon: f64) -> bool {
    (50.4..=51.69).contains(&lat) && (11.87..=15.04).contains(&lon)
}

const SAXON_SHARE: &str = "https://geocloud.landesvermessung.sachsen.de/public.php/dav/files";

pub fn saxon_models(http: &HttpClient, proj: &Projection) -> Result<Vec<crate::scene::Building>, String> {
    let mut out = Vec::new();
    for (e, n) in grid_tiles(proj, utm33, 0.0, 2000.0) {
        let name = format!("lod2_33{}_{}_2_sn", e * 2, n * 2);
        let files = crate::zip::fetch_stream(http, &format!("{SAXON_SHARE}/AyJqXpJAZJXomCb/{name}_citygml.zip"), &[format!("{name}.gml")])?;
        for (_, bytes) in files {
            out.extend(crate::bavaria::parse(&String::from_utf8_lossy(&bytes), proj, 33)?);
        }
    }
    if out.is_empty() { Err("Saxony LoD2: no buildings over the square".into()) } else { Ok(out) }
}

pub fn saxony(http: &HttpClient, proj: &Projection) -> Result<Cloud, String> {
    let mut points = Vec::new();
    for (e, n) in grid_tiles(proj, utm33, BUFFER_M, 2000.0) {
        let get = |kind: &str, share: &str| {
            let name = format!("{kind}_33{}_{}_2_sn", e * 2, n * 2);
            let files = crate::zip::fetch_stream(http, &format!("{SAXON_SHARE}/{share}/{name}_tiff.zip"), &[format!("{name}.tif")])?;
            geotiff(&files[0].1)
        };
        let (dsm, dtm) = (get("dom1", "S6wwnFwX7882sZm")?, get("dgm1", "JCcXyifaNdLDnxZ")?);
        add_tile(&mut points, proj, utm33, &dsm, &dtm);
    }
    raster_cloud(points, proj, "Saxony_DOM1_DGM1", 0)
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
        let grid = |lat: f64, lon: f64| (lon * 100_000.0, lat * 100_000.0);
        let proj = Projection::with_size(0.01, 0.01, 200.0);
        assert_eq!(grid_tiles(&proj, grid, 0.0, 1000.0).len(), 4);
    }
}
