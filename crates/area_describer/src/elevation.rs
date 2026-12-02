
use crate::lidar::{self, class, Cloud, Point};
use crate::{build::Projection, net};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug)]
pub enum Request {
    Wcs11 { url: &'static str, identifier: &'static str },
    WmsTiff13 { url: &'static str, layer: &'static str, style: &'static str },
    Wcs20 { url: &'static str, coverage: &'static str, x: &'static str, y: &'static str, output: Option<&'static str> },
}

#[derive(Clone, Copy, Debug)]
pub struct Provider {
    pub name: &'static str,
    pub covers: (f64, f64, f64, f64),
    pub dsm: Request,
    pub dtm: Request,
    pub cell_m: f32,
    pub year: u32,
    pub attribution: &'static str,
}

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
        .filter(|p| !(crate::swiss::covers(lat, lon) && p.name.starts_with("IGN")))
        .filter(|p| !p.name.starts_with("AHN") || crate::borders::in_netherlands(lat, lon))
        .collect()
}

pub fn degree_width((s, w, n, e): (f64, f64, f64, f64), px: usize) -> usize {
    ((px as f64 * (e - w) / (n - s)).round() as usize).max(1)
}

fn url_for(r: &Request, (s, w, n, e): (f64, f64, f64, f64), px: usize) -> String {
    match r {
        Request::Wcs11 { url, identifier } => format!(
            "{url}{}service=WCS&version=1.1.1&request=GetCoverage&identifier={identifier}&boundingbox={s:.7},{w:.7},{n:.7},{e:.7},urn:ogc:def:crs:EPSG::4326&GridBaseCRS=urn:ogc:def:crs:EPSG::4326&GridOffsets=-{:.10},{:.10}&format=image/geotiff",
            if url.contains('?') { "&" } else { "?" },
            (e - w) / px as f64,
            (n - s) / px as f64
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
    }
}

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

pub fn decode_tiff(bytes: &[u8]) -> Result<Raster, String> {
    use tiff::decoder::{Decoder, DecodingResult};
    use tiff::tags::Tag;
    let mut d = Decoder::new(std::io::Cursor::new(bytes)).map_err(|e| format!("tiff: {e}"))?;
    let (w, h) = d.dimensions().map_err(|e| format!("tiff: {e}"))?;
    let nodata: Option<f64> = d.get_tag_ascii_string(Tag::GdalNodata).ok().and_then(|s| s.trim_matches(char::from(0)).trim().parse().ok());
    let img = d.read_image().map_err(|e| format!("tiff: {e}"))?;
    let v: Vec<f64> = match img {
        DecodingResult::F32(v) => v.into_iter().map(f64::from).collect(),
        DecodingResult::F64(v) => v,
        DecodingResult::U8(v) => v.into_iter().map(f64::from).collect(),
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

pub fn fetch_pair(p: &Provider, proj: &Projection, cache_dir: &Path) -> Result<(Raster, Raster), String> {
    let bb = lidar::buffered(proj.bbox(), lidar::BUFFER_M);
    let px = ((proj.size + 2.0 * lidar::BUFFER_M) / lidar::CELL as f64).round() as usize;
    let get = |which: &str, r: &Request| -> Result<Raster, String> {
        let path = cache_path(cache_dir, p, which, bb);
        let bytes = match std::fs::read(&path) {
            Ok(b) => b,
            Err(_) => {
                let b = net::get_retry(&url_for(r, bb, px), 180, 3)?;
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

pub struct Georaster {
    raster: Raster,
    transform: [f64; 4],
}

pub fn geotiff(bytes: &[u8]) -> Result<Georaster, String> {
    use tiff::{decoder::Decoder, tags::Tag};
    let mut d = Decoder::new(std::io::Cursor::new(bytes)).map_err(|e| e.to_string())?;
    let mut tag = |t| d.get_tag_f64_vec(t).unwrap_or_default();
    let (scale, tie, matrix) = (tag(Tag::ModelPixelScaleTag), tag(Tag::ModelTiepointTag), tag(Tag::ModelTransformationTag));
    let transform = if scale.len() >= 2 && tie.len() >= 6 {
        [tie[3] - tie[0] * scale[0], tie[4] + tie[1] * scale[1], scale[0], scale[1]]
    } else if matrix.len() >= 8 {
        [matrix[3], matrix[7], matrix[0], -matrix[5]]
    } else {
        return Err("elevation tile: no GeoTIFF georeferencing".into());
    };
    if transform[2] <= 0.0 || transform[3] <= 0.0 {
        return Err("elevation tile: invalid GeoTIFF georeferencing".into());
    }
    Ok(Georaster { raster: decode_tiff(bytes)?, transform })
}

impl Georaster {
    pub fn at(&self, e: f64, n: f64) -> f32 {
        let t = self.transform;
        sample(&self.raster, ((e - t[0]) / t[2] - 0.5) as f32, ((t[1] - n) / t[3] - 0.5) as f32)
    }

    fn holds(&self, e: f64, n: f64) -> bool {
        let t = self.transform;
        let (c, r) = ((e - t[0]) / t[2], (t[1] - n) / t[3]);
        c >= 0.0 && r > 0.0 && c < self.raster.w as f64 && r <= self.raster.h as f64
    }
}

pub fn add_tile(points: &mut Vec<Point>, proj: &Projection, grid: fn(f64, f64) -> (f64, f64), dsm: &Georaster, dtm: &Georaster) {
    let affine = crate::ign_lidar::Affine::with(proj, grid);
    let side = ((proj.size + 2.0 * lidar::BUFFER_M) / lidar::CELL as f64).ceil() as usize;
    for k in 0..side * side {
        let (x, y) = (((k % side) as f64 + 0.5) * lidar::CELL as f64 - lidar::BUFFER_M, ((k / side) as f64 + 0.5) * lidar::CELL as f64 - lidar::BUFFER_M);
        let (e, n) = affine.to_l93(x, y);
        if !dsm.holds(e, n) {
            continue;
        }
        let (top, ground) = (dsm.at(e, n), dtm.at(e, n));
        if ground.is_finite() {
            points.push(Point { x: x as f32, y: y as f32, z: ground, class: class::GROUND, ret: 1, nret: 1 });
        }
        if top.is_finite() {
            points.push(Point { x: x as f32, y: y as f32, z: top.max(ground), class: class::UNCLASSIFIED, ret: 1, nret: 1 });
        }
    }
}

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
            points.push(Point { x, y, z: if ground.is_finite() { top.max(ground) } else { top }, class: class::UNCLASSIFIED, ret: 1, nret: 1 });
        }
    }
    let raw = points.len() as u64;
    Cloud { points, size, work_unit: work_unit.to_string(), year, date: String::new(), raw_points: raw, raster: true }
}

pub fn fetch_cloud(p: &Provider, proj: &Projection, cache_dir: &Path) -> Result<Cloud, String> {
    let (dsm, dtm) = fetch_pair(p, proj, cache_dir)?;
    if dsm.valid_share() > 0.9 && dtm.valid_share() > 0.5 {
        Ok(raster_cloud(&dsm, &dtm, proj.size, p.name, p.year))
    } else {
        Err(format!("only {:.0} % / {:.0} % of the square has data", dsm.valid_share() * 100.0, dtm.valid_share() * 100.0))
    }
}
