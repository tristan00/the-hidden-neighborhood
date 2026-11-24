//! Elevation outside the USGS 3DEP point clouds: national and state surface (DSM) and terrain (DTM) models served as
//! float rasters, turned into the same [`lidar::Cloud`] the 3DEP path makes, so roofs, storeys, tree heights and
//! fences come out of the same code (`real::apply_lidar`).
//!
//! A raster pair has no return numbers or classes, so each cell becomes two points: a ground point (class 2) at the
//! terrain height and a first return (class 1, one of two returns) at the surface height. `lidar::Grids` rebuilds
//! the DTM, DSM and nDSM from them exactly; roof planes are fitted on the surface points; buildings and vegetation
//! are told apart by the planarity test the unclassified 3DEP work units already use. What a raster cannot give:
//! fences thinner than a cell, and anything under tree crowns.
//!
//! Every provider is asked for the map square plus [`lidar::BUFFER_M`] in EPSG:4326 with as many pixels as the
//! square has [`lidar::CELL`] cells, so the server does the reprojection and the raster lands on the map grid.

use crate::lidar::{self, class, Cloud, Point};
use crate::{build::Projection, net};
use std::path::{Path, PathBuf};

/// How a provider is asked for a float raster of a lat/lon box.
#[derive(Clone, Copy, Debug)]
pub enum Request {
    /// ArcGIS ImageServer `exportImage` (bboxSR/imageSR 4326, F32 TIFF); `extra` is appended (a mosaic rule).
    ArcGisExport { url: &'static str, extra: &'static str },
    /// OGC WCS 1.0.0 `GetCoverage` in EPSG:4326, GeoTIFF.
    Wcs10 { url: &'static str, coverage: &'static str },
    /// OGC WCS 1.1.1 `GetCoverage` in EPSG:4326 (lat,lon axis order; the grid step is given, lon first and negative,
    /// as NRCan's datacube wants it), GeoTIFF.
    Wcs11 { url: &'static str, identifier: &'static str },
    /// OGC WMS 1.1.1 `GetMap` returning a float32 GeoTIFF (`format=image/tiff`), EPSG:4326.
    WmsTiff { url: &'static str, layer: &'static str },
    /// OGC WMS 1.3.0 `GetMap` returning a float32 GeoTIFF, EPSG:4326 (lat,lon axis order).
    WmsTiff13 { url: &'static str, layer: &'static str, style: &'static str },
    /// OGC WCS 2.0.1 `GetCoverage` subset in EPSG:4326 on the coverage's own axis labels (`x`/`y`, `e`/`n`,
    /// `Long`/`Lat`), at the service's native resolution; `output` is the EPSG code of the raster asked for (3857 or
    /// 4326: both map linearly onto the square at this size).
    Wcs20 { url: &'static str, coverage: &'static str, x: &'static str, y: &'static str, output: Option<&'static str> },
}

/// A surface model plus a terrain model of the same area.
#[derive(Clone, Copy, Debug)]
pub struct Provider {
    pub name: &'static str,
    /// (south, west, north, east) it can cover; a box outside its real coverage just comes back as no-data.
    pub covers: (f64, f64, f64, f64),
    pub dsm: Request,
    pub dtm: Request,
    /// Native cell size, metres (asked at [`lidar::CELL`] anyway).
    pub cell_m: f32,
    pub year: u32,
    pub attribution: &'static str,
}

/// Raster providers, most specific first (`docs/maps/sources.md`).
pub const PROVIDERS: &[Provider] = &[
    Provider {
        name: "Hessen DOM1 / DGM1 (HVBG)",
        covers: (49.39, 7.77, 51.66, 10.24),
        dsm: Request::Wcs20 { url: "https://inspire-hessen.de/raster/dom1/ows", coverage: "dom1", x: "e", y: "n", output: None },
        dtm: Request::Wcs20 { url: "https://inspire-hessen.de/raster/dgm1/ows", coverage: "he_dgm1", x: "e", y: "n", output: None },
        cell_m: 1.0,
        year: 2023,
        attribution: "DOM1 and DGM1, Hessische Verwaltung fuer Bodenmanagement und Geoinformation (DL-DE Zero 2.0)",
    },
    Provider {
        name: "AHN 0.5 m (PDOK)",
        covers: (50.75, 3.2, 53.7, 7.25),
        dsm: Request::Wcs20 { url: "https://service.pdok.nl/rws/ahn/wcs/v1_0", coverage: "dsm_05m", x: "x", y: "y", output: Some("3857") },
        dtm: Request::Wcs20 { url: "https://service.pdok.nl/rws/ahn/wcs/v1_0", coverage: "dtm_05m", x: "x", y: "y", output: Some("3857") },
        cell_m: 0.5,
        year: 2022,
        attribution: "Actueel Hoogtebestand Nederland (CC0)",
    },
    Provider {
        name: "Environment Agency LiDAR composite 1 m",
        covers: (49.9, -6.4, 55.8, 1.8),
        dsm: Request::Wcs20 {
            url: "https://environment.data.gov.uk/spatialdata/lidar-composite-digital-surface-model-first-return-dsm-1m/wcs",
            coverage: "df4e3ec3-315e-48aa-aaaf-b5ae74d7b2bb__Lidar_Composite_Elevation_FZ_DSM_1m",
            x: "Long",
            y: "Lat",
            output: Some("3857"),
        },
        dtm: Request::Wcs20 {
            url: "https://environment.data.gov.uk/spatialdata/lidar-composite-digital-terrain-model-dtm-1m/wcs",
            coverage: "13787b9a-26a4-4775-8523-806d13af58fc__Lidar_Composite_Elevation_DTM_1m",
            x: "Long",
            y: "Lat",
            output: Some("3857"),
        },
        cell_m: 1.0,
        year: 2022,
        attribution: "LiDAR Composite DSM and DTM, Environment Agency (Open Government Licence)",
    },
    Provider {
        name: "IGN high-resolution surface and terrain (Geoplateforme)",
        covers: (41.3, -5.2, 51.1, 9.6),
        dsm: Request::WmsTiff13 { url: "https://data.geopf.fr/wms-r/wms", layer: "ELEVATION.ELEVATIONGRIDCOVERAGE.HIGHRES.MNS", style: "normal" },
        dtm: Request::WmsTiff13 { url: "https://data.geopf.fr/wms-r/wms", layer: "ELEVATION.ELEVATIONGRIDCOVERAGE.HIGHRES", style: "normal" },
        cell_m: 1.0,
        year: 2022,
        attribution: "RGE ALTI and MNS, IGN (Licence Ouverte 2.0)",
    },
    Provider {
    name: "NRCan HRDEM mosaic",
    covers: (41.6, -141.1, 83.2, -52.6),
    dsm: Request::Wcs11 { url: "https://datacube.services.geo.ca/wrapper/ogc/elevation-hrdem-mosaic", identifier: "dsm" },
    dtm: Request::Wcs11 { url: "https://datacube.services.geo.ca/wrapper/ogc/elevation-hrdem-mosaic", identifier: "dtm" },
    cell_m: 1.0,
    year: 2023,
    attribution: "HRDEM, Natural Resources Canada (Open Government Licence - Canada)",
    },
];

pub fn providers_for(lat: f64, lon: f64) -> Vec<&'static Provider> {
    PROVIDERS
        .iter()
        .filter(|p| p.covers.0 <= lat && lat <= p.covers.2 && p.covers.1 <= lon && lon <= p.covers.3)
        // IGN's box takes in Switzerland, where it has no data (swissSURFACE3D is read there).
        .filter(|p| !(crate::swiss::covers(lat, lon) && p.name.starts_with("IGN")))
        .filter(|p| !p.name.starts_with("AHN") || crate::borders::in_netherlands(lat, lon))
        .collect()
}

/// Width in pixels for a `px`-high image of the box whose pixels are square in degrees: an ArcGIS export widens the
/// box to the image's aspect otherwise, so a square image of a lat/lon box is not that box.
pub fn degree_width((s, w, n, e): (f64, f64, f64, f64), px: usize) -> usize {
    ((px as f64 * (e - w) / (n - s)).round() as usize).max(1)
}

fn url_for(r: &Request, (s, w, n, e): (f64, f64, f64, f64), px: usize) -> String {
    match r {
        Request::ArcGisExport { url, extra } => {
            let wpx = degree_width((s, w, n, e), px);
            format!(
                "{url}/exportImage?bbox={w:.7},{s:.7},{e:.7},{n:.7}&bboxSR=4326&imageSR=4326&size={wpx},{px}&format=tiff&pixelType=F32&interpolation=RSP_BilinearInterpolation&f=image{extra}"
            )
        }
        Request::Wcs11 { url, identifier } => format!(
            "{url}{}service=WCS&version=1.1.1&request=GetCoverage&identifier={identifier}&boundingbox={s:.7},{w:.7},{n:.7},{e:.7},urn:ogc:def:crs:EPSG::4326&GridBaseCRS=urn:ogc:def:crs:EPSG::4326&GridOffsets=-{:.10},{:.10}&format=image/geotiff",
            if url.contains('?') { "&" } else { "?" },
            (e - w) / px as f64,
            (n - s) / px as f64
        ),
        Request::Wcs10 { url, coverage } => format!(
            "{url}{}service=WCS&version=1.0.0&request=GetCoverage&coverage={coverage}&crs=EPSG:4326&bbox={w:.7},{s:.7},{e:.7},{n:.7}&width={px}&height={px}&format=GeoTIFF",
            if url.contains('?') { "&" } else { "?" }
        ),
        Request::WmsTiff13 { url, layer, style } => format!(
            "{url}{}SERVICE=WMS&VERSION=1.3.0&REQUEST=GetMap&LAYERS={layer}&STYLES={style}&CRS=EPSG:4326&BBOX={s:.7},{w:.7},{n:.7},{e:.7}&WIDTH={px}&HEIGHT={px}&FORMAT=image/geotiff",
            if url.contains('?') { "&" } else { "?" }
        ),
        Request::Wcs20 { url, coverage, x, y, output } => {
            let mut u = format!(
                "{url}{}SERVICE=WCS&VERSION=2.0.1&REQUEST=GetCoverage&COVERAGEID={coverage}&FORMAT=image/tiff&SUBSET={x}({w:.7},{e:.7})&SUBSET={y}({s:.7},{n:.7})&SUBSETTINGCRS=http://www.opengis.net/def/crs/EPSG/0/4326",
                if url.contains('?') { "&" } else { "?" }
            );
            if let Some(o) = output {
                u.push_str(&format!("&OUTPUTCRS=http://www.opengis.net/def/crs/EPSG/0/{o}"));
            }
            u
        }
        Request::WmsTiff { url, layer } => format!(
            "{url}{}service=WMS&version=1.1.1&request=GetMap&layers={layer}&styles=&srs=EPSG:4326&bbox={w:.7},{s:.7},{e:.7},{n:.7}&width={px}&height={px}&format=image/tiff",
            if url.contains('?') { "&" } else { "?" }
        ),
    }
}

/// A float raster, row 0 north, `w * h` values; NaN where there is no data.
#[derive(Clone, Debug, PartialEq)]
pub struct Raster {
    pub w: usize,
    pub h: usize,
    pub v: Vec<f32>,
}

impl Raster {
    pub fn valid_share(&self) -> f64 {
        self.v.iter().filter(|z| z.is_finite()).count() as f64 / self.v.len().max(1) as f64
    }
}

/// Decode a single-band GeoTIFF (float or integer samples) into a [`Raster`]. Values at or below -1000 m, above
/// 9000 m, or equal to the file's GDAL no-data value are NaN.
pub fn decode_tiff(bytes: &[u8]) -> Result<Raster, String> {
    use tiff::decoder::{Decoder, DecodingResult};
    use tiff::tags::Tag;
    let mut d = Decoder::new(std::io::Cursor::new(bytes)).map_err(|e| format!("tiff: {e}"))?;
    let (w, h) = d.dimensions().map_err(|e| format!("tiff: {e}"))?;
    // GDAL_NODATA (tag 42113) is an ASCII number.
    let nodata: Option<f64> = d.get_tag_ascii_string(Tag::Unknown(42113)).ok().and_then(|s| s.trim_matches(char::from(0)).trim().parse().ok());
    let img = d.read_image().map_err(|e| format!("tiff: {e}"))?;
    let v: Vec<f64> = match img {
        DecodingResult::F32(v) => v.into_iter().map(f64::from).collect(),
        DecodingResult::F64(v) => v,
        DecodingResult::I16(v) => v.into_iter().map(f64::from).collect(),
        DecodingResult::U16(v) => v.into_iter().map(f64::from).collect(),
        DecodingResult::I32(v) => v.into_iter().map(f64::from).collect(),
        DecodingResult::U32(v) => v.into_iter().map(f64::from).collect(),
        _ => return Err("tiff: unsupported sample type".into()),
    };
    let (w, h) = (w as usize, h as usize);
    if v.len() < w * h {
        return Err(format!("tiff: {} samples for {w}x{h} (several bands or tiles?)", v.len()));
    }
    let v = v[..w * h]
        .iter()
        .map(|&z| if !z.is_finite() || z <= -1000.0 || z > 9000.0 || nodata.is_some_and(|n| (z - n).abs() < 1e-6) { f32::NAN } else { z as f32 })
        .collect();
    Ok(Raster { w, h, v })
}

pub fn cache_path(cache_dir: &Path, p: &Provider, which: &str, (s, w, n, e): (f64, f64, f64, f64)) -> PathBuf {
    let tag: String = p.name.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' }).collect();
    cache_dir.join(format!("elev_{tag}_{which}_{s:.5}_{w:.5}_{n:.5}_{e:.5}.tif"))
}

/// The DSM and DTM of the square (plus the LiDAR buffer) from `p`, cached as the TIFFs the server sent.
pub fn fetch_pair(p: &Provider, proj: &Projection, cache_dir: &Path) -> Result<(Raster, Raster), String> {
    let bb = lidar::buffered(proj.bbox(), lidar::BUFFER_M);
    let px = ((proj.size + 2.0 * lidar::BUFFER_M) / lidar::CELL as f64).round() as usize;
    let get = |which: &str, r: &Request| -> Result<Raster, String> {
        let path = cache_path(cache_dir, p, which, bb);
        let bytes = match std::fs::read(&path) {
            Ok(b) => b,
            Err(_) => {
                let b = net::get_retry(&url_for(r, bb, px), 180, 3)?;
                // A service error comes back as XML or JSON, not a TIFF.
                if !(b.starts_with(b"II*\0") || b.starts_with(b"MM\0*") || b.starts_with(b"II+\0")) {
                    let head = String::from_utf8_lossy(&b[..b.len().min(300)]).into_owned();
                    return Err(format!("{} {which}: not a TIFF: {head}", p.name));
                }
                std::fs::create_dir_all(cache_dir).map_err(|e| e.to_string())?;
                std::fs::write(&path, &b).map_err(|e| e.to_string())?;
                b
            }
        };
        decode_tiff(&bytes)
    };
    let dsm = get("dsm", &p.dsm)?;
    let dtm = get("dtm", &p.dtm)?;
    Ok((dsm, dtm))
}

/// Bilinear sample of `r` (row 0 north) at fractional pixel position (fx, fy); no-data neighbours are left out, and a
/// point with none is no-data.
fn sample(r: &Raster, fx: f32, fy: f32) -> f32 {
    let fx = fx.clamp(0.0, (r.w - 1) as f32);
    let fy = fy.clamp(0.0, (r.h - 1) as f32);
    let (x0, y0) = (fx.floor() as usize, fy.floor() as usize);
    let (x1, y1) = ((x0 + 1).min(r.w - 1), (y0 + 1).min(r.h - 1));
    let (tx, ty) = (fx - x0 as f32, fy - y0 as f32);
    let (mut s, mut wsum) = (0.0f32, 0.0f32);
    for (x, y, wgt) in [(x0, y0, (1.0 - tx) * (1.0 - ty)), (x1, y0, tx * (1.0 - ty)), (x0, y1, (1.0 - tx) * ty), (x1, y1, tx * ty)] {
        let v = r.v[y * r.w + x];
        if v.is_finite() && wgt > 0.0 {
            s += v * wgt;
            wsum += wgt;
        }
    }
    if wsum > 1e-6 {
        s / wsum
    } else {
        r.v[(fy.round() as usize).min(r.h - 1) * r.w + (fx.round() as usize).min(r.w - 1)]
    }
}

/// Points for a raster pair over the square of `size` metres (rasters cover the square plus [`lidar::BUFFER_M`],
/// row 0 north, each at its own resolution): on every [`lidar::CELL`] of the grids, a ground point at the terrain and a
/// single-return point at the surface. A raster surface is one return per place, so the grids' planarity test tells
/// roofs (planar) from crowns (rough), as on the unclassified 3DEP clouds; one point per cell gives that test the
/// nine points a 1.5 m window needs even from a 1 m raster.
pub fn raster_cloud(dsm: &Raster, dtm: &Raster, size: f64, work_unit: &str, year: u32) -> Cloud {
    let b = lidar::BUFFER_M as f32;
    let span = size as f32 + 2.0 * b;
    let n = (span / lidar::CELL).round() as usize;
    let step = span / n as f32;
    let mut points = Vec::with_capacity(n * n * 2);
    for r in 0..n {
        for c in 0..n {
            let (u, v) = ((c as f32 + 0.5) / n as f32, (r as f32 + 0.5) / n as f32);
            let x = -b + (c as f32 + 0.5) * step;
            let y = -b + span - (r as f32 + 0.5) * step;
            let top = sample(dsm, u * dsm.w as f32 - 0.5, v * dsm.h as f32 - 0.5);
            let ground = sample(dtm, u * dtm.w as f32 - 0.5, v * dtm.h as f32 - 0.5);
            if !top.is_finite() {
                continue;
            }
            if ground.is_finite() {
                points.push(Point { x, y, z: ground, class: class::GROUND, ret: 1, nret: 1 });
            }
            // Under a roof the terrain is often missing (AHN): the surface point alone, the grids fill the ground.
            points.push(Point { x, y, z: if ground.is_finite() { top.max(ground) } else { top }, class: class::UNCLASSIFIED, ret: 1, nret: 1 });
        }
    }
    let raw = points.len() as u64;
    Cloud { points, size, work_unit: work_unit.to_string(), year, date: String::new(), raw_points: raw, raster: true }
}

/// The first raster provider covering the place that returns a mostly complete pair, as a cloud.
pub fn fetch_cloud(lat: f64, lon: f64, proj: &Projection, cache_dir: &Path) -> Result<(Cloud, &'static Provider), String> {
    let ps = providers_for(lat, lon);
    if ps.is_empty() {
        return Err("no surface/terrain raster service covers this place".into());
    }
    let mut errs = Vec::new();
    for p in ps {
        match fetch_pair(p, proj, cache_dir) {
            // The terrain may be missing under every roof (a fifth of a Dutch street); the surface must be whole.
            Ok((dsm, dtm)) if dsm.valid_share() > 0.9 && dtm.valid_share() > 0.5 => {
                return Ok((raster_cloud(&dsm, &dtm, proj.size, p.name, p.year), p));
            }
            Ok((dsm, dtm)) => errs.push(format!("{}: only {:.0} % / {:.0} % of the square has data", p.name, dsm.valid_share() * 100.0, dtm.valid_share() * 100.0)),
            Err(e) => errs.push(e),
        }
    }
    Err(errs.join("; "))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A flat 5 m terrain with a 6 m-high block on it: the grids see the block as 6 m above ground, the terrain at 5 m.
    #[test]
    fn raster_pair_becomes_a_cloud_the_lidar_grids_read_back() {
        let size = 40.0;
        let n = ((size + 2.0 * lidar::BUFFER_M) / lidar::CELL as f64) as usize;
        let dtm = Raster { w: n, h: n, v: vec![5.0; n * n] };
        let mut dsm = dtm.clone();
        for r in 40..60 {
            for c in 40..60 {
                dsm.v[r * n + c] = 11.0;
            }
        }
        let cloud = raster_cloud(&dsm, &dtm, size, "test", 2024);
        assert_eq!(cloud.points.len(), 2 * n * n);
        // No terrain under the block (as AHN delivers it): the ground is filled from around, the block still stands.
        let mut holes = dtm.clone();
        for r in 40..60 {
            for c in 40..60 {
                holes.v[r * n + c] = f32::NAN;
            }
        }
        let g2 = lidar::Grids::new(&raster_cloud(&dsm, &holes, size, "test", 2024));
        assert!((g2.ndsm_at(15.1, 25.1).unwrap() - 6.0).abs() < 0.05, "{:?}", g2.ndsm_at(15.1, 25.1));
        let g = lidar::Grids::new(&cloud);
        // Raster cells are 0.5 m and row 0 is north: rows and columns 40..60 are map x 10..20, y 20..30.
        let (x, y) = (15.1, 25.1);
        assert!((g.dtm_at(x, y).unwrap() - 5.0).abs() < 1e-3);
        assert!((g.ndsm_at(x, y).unwrap() - 6.0).abs() < 1e-3, "block 6 m up, got {:?}", g.ndsm_at(x, y));
        assert!(g.ndsm_at(-5.0, -5.0).unwrap().abs() < 1e-3);
        // A flat 10 x 10 m roof is a building to the grids, not a tree crown.
        let c = g.cell_of(15.1, 25.1).unwrap();
        assert!(g.building[c] && !g.veg[c], "building {} veg {}", g.building[c], g.veg[c]);
    }

    #[test]
    fn requests_are_in_4326_with_one_pixel_per_cell() {
        let r = Request::ArcGisExport { url: "https://x/ImageServer", extra: "" };
        let u = url_for(&r, (-33.9, 151.1, -33.89, 151.11), 1640);
        assert!(u.contains("bbox=151.1000000,-33.9000000,151.1100000,-33.8900000") && u.contains("size=1640,1640") && u.contains("pixelType=F32"));
        // Off the equator a lat/lon box is wider in degrees than tall for a square in metres: the export is asked for
        // pixels square in degrees.
        assert_eq!(degree_width((43.0, -79.0, 43.01, -78.98633), 1000), 1367);
        let c = url_for(&Request::Wcs11 { url: "https://d/elev", identifier: "dsm" }, (43.0, -79.02, 43.01, -79.0), 100);
        assert!(c.contains("boundingbox=43.0000000,-79.0200000,43.0100000,-79.0000000,urn:ogc:def:crs:EPSG::4326") && c.contains("GridOffsets=-0.0002000000,0.0001000000"));
        let w = url_for(&Request::Wcs10 { url: "https://y/wcs?map=a", coverage: "dsm" }, (1.0, 2.0, 3.0, 4.0), 10);
        assert!(w.starts_with("https://y/wcs?map=a&service=WCS") && w.contains("crs=EPSG:4326"));
    }
}
