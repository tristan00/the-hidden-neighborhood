use crate::build::Projection;
use crate::lidar::{self, class, Cloud, Point};
use crate::net::HttpClient;
use serde::Deserialize;
use std::sync::OnceLock;

#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Request {
    Wcs11 { url: String, identifier: String },
    WmsTiff13 { url: String, layer: String, style: String },
    Wcs20 { url: String, coverage: String, x: String, y: String, #[serde(default)] output: Option<String> },
}

#[derive(Clone, Debug, Deserialize)]
pub struct Provider {
    pub name: String,
    pub covers: (f64, f64, f64, f64),
    pub dsm: Request,
    pub dtm: Request,
    pub cell_m: f32,
    pub year: u32,
    pub attribution: String,
}

pub fn providers() -> &'static [Provider] {
    static P: OnceLock<Vec<Provider>> = OnceLock::new();
    P.get_or_init(|| serde_json::from_str(include_str!("../models/elevation.json")).expect("elevation.json is valid JSON"))
}

pub fn providers_for(lat: f64, lon: f64) -> Vec<&'static Provider> {
    providers()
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
        Request::WmsTiff13 { url, layer, style } => crate::layers::wms_get_map_url(url, layer, style, (s, w, n, e), px, px, "image/geotiff"),
        Request::Wcs20 { url, coverage, x, y, output } => crate::layers::wcs20_url(url, coverage, (x, w, e), (y, s, n), Some("4326"), output.as_deref()),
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

pub fn fetch_pair(http: &HttpClient, p: &Provider, proj: &Projection) -> Result<(Raster, Raster), String> {
    let bb = lidar::buffered(proj.bbox(), lidar::BUFFER_M);
    let px = ((proj.size + 2.0 * lidar::BUFFER_M) / lidar::CELL as f64).round() as usize;
    let get = |which: &str, r: &Request| -> Result<Raster, String> {
        let bytes = http.get_retry(&url_for(r, bb, px), 180, 3)?;
        if !(bytes.starts_with(b"II*\0") || bytes.starts_with(b"MM\0*") || bytes.starts_with(b"II+\0")) {
            let head = String::from_utf8_lossy(&bytes[..bytes.len().min(300)]).into_owned();
            return Err(format!("{} {which}: not a TIFF: {head}", p.name));
        }
        decode_tiff(&bytes)
    };
    let dsm = get("dsm", &p.dsm)?;
    let dtm = get("dtm", &p.dtm)?;
    Ok((dsm, dtm))
}

fn sample(r: &Raster, fx: f32, fy: f32) -> f32 {
    crate::raster::sample_f32(&r.v, r.w, r.h, fx, fy)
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
    let affine = crate::crs::Affine::with(proj, grid);
    let side = ((proj.size + 2.0 * lidar::BUFFER_M) / lidar::CELL as f64).ceil() as usize;
    for k in 0..side * side {
        let (x, y) = (((k % side) as f64 + 0.5) * lidar::CELL as f64 - lidar::BUFFER_M, ((k / side) as f64 + 0.5) * lidar::CELL as f64 - lidar::BUFFER_M);
        let (e, n) = affine.to_grid(x, y);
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

pub fn fetch_cloud(http: &HttpClient, p: &Provider, proj: &Projection) -> Result<Cloud, String> {
    let (dsm, dtm) = fetch_pair(http, p, proj)?;
    if dsm.valid_share() > 0.9 && dtm.valid_share() > 0.5 {
        Ok(raster_cloud(&dsm, &dtm, proj.size, &p.name, p.year))
    } else {
        Err(format!("only {:.0} % / {:.0} % of the square has data", dsm.valid_share() * 100.0, dtm.valid_share() * 100.0))
    }
}
