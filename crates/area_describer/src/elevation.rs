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
        .filter(|p| crate::layers::within(lat, lon, p.covers))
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
            (n - s) / px as f64,
            (e - w) / px as f64
        ),
        Request::WmsTiff13 { url, layer, style } => crate::layers::wms_get_map_url(url, layer, style, (s, w, n, e), px, px, "image/geotiff"),
        Request::Wcs20 { url, coverage, x, y, output } => crate::layers::wcs20_url(url, coverage, (x, w, e), (y, s, n), Some("4326"), output.as_deref()),
    }
}

fn request_epsg(r: &Request) -> Option<u16> {
    match r {
        Request::Wcs11 { .. } | Request::WmsTiff13 { .. } => Some(4326),
        Request::Wcs20 { output, .. } => output.as_deref().and_then(|s| s.parse().ok()),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Raster {
    pub w: usize,
    pub h: usize,
    pub v: Vec<f32>,
}

fn parse_geo_epsg(keys: &[u16]) -> Option<u16> {
    if keys.len() < 4 {
        return None;
    }
    let count = keys[3] as usize;
    let mut geographic = None;
    for chunk in keys[4..].chunks_exact(4).take(count) {
        let [id, loc, _, val] = [chunk[0], chunk[1], chunk[2], chunk[3]];
        if loc != 0 || val == 0 || val == 32767 {
            continue;
        }
        if id == 3072 {
            return Some(val);
        }
        if id == 2048 {
            geographic = Some(val);
        }
    }
    geographic
}

fn decode_image(d: &mut tiff::decoder::Decoder<std::io::Cursor<&[u8]>>) -> Result<Raster, String> {
    use tiff::{decoder::DecodingResult, tags::Tag};
    let (w, h) = d.dimensions().map_err(|e| format!("tiff: {e}"))?;
    let spp = d.get_tag_u32(Tag::SamplesPerPixel).unwrap_or(1).max(1) as usize;
    let planar = d.get_tag_u32(Tag::PlanarConfiguration).unwrap_or(1);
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
    let n = w * h;
    let clean = |z: f64| if !z.is_finite() || z <= -1000.0 || z > 9000.0 || nodata.is_some_and(|nd| (z - nd).abs() < 1e-6) { f32::NAN } else { z as f32 };
    let v = if v.len() == n {
        v.into_iter().map(clean).collect()
    } else if spp > 1 && v.len() == n * spp {
        if planar == 2 {
            v[..n].iter().copied().map(clean).collect()
        } else {
            v.iter().step_by(spp).copied().map(clean).collect()
        }
    } else {
        return Err(format!("tiff: {} samples for {w}x{h} (spp={spp})", v.len()));
    };
    Ok(Raster { w, h, v })
}

pub fn decode_tiff(bytes: &[u8]) -> Result<Raster, String> {
    let mut d = tiff::decoder::Decoder::new(std::io::Cursor::new(bytes)).map_err(|e| format!("tiff: {e}"))?;
    decode_image(&mut d)
}

fn sample(r: &Raster, fx: f32, fy: f32) -> f32 {
    crate::raster::sample_f32(&r.v, r.w, r.h, fx, fy)
}

pub struct Georaster {
    raster: Raster,
    transform: [f64; 4],
    epsg: Option<u16>,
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
    let epsg = d.get_tag_u32_vec(Tag::GeoKeyDirectoryTag).ok().map(|v| v.into_iter().map(|x| x as u16).collect::<Vec<_>>()).and_then(|v| parse_geo_epsg(&v));
    Ok(Georaster { raster: decode_image(&mut d)?, transform, epsg })
}

impl Georaster {
    pub fn new(w: usize, h: usize, v: Vec<f32>, transform: [f64; 4]) -> Georaster {
        Georaster { raster: Raster { w, h, v }, transform, epsg: None }
    }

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

fn sample_georasters(points: &mut Vec<Point>, proj: &Projection, dsm_grid: &crate::crs::Affine, dtm_grid: &crate::crs::Affine, dsm: &Georaster, dtm: &Georaster) -> (usize, usize, usize) {
    let side = ((proj.size + 2.0 * lidar::BUFFER_M) / lidar::CELL as f64).ceil() as usize;
    let total = side * side;
    let (mut top_ok, mut ground_ok) = (0usize, 0usize);
    for k in 0..total {
        let (x, y) = (((k % side) as f64 + 0.5) * lidar::CELL as f64 - lidar::BUFFER_M, ((k / side) as f64 + 0.5) * lidar::CELL as f64 - lidar::BUFFER_M);
        let (de, dn) = dsm_grid.to_grid(x, y);
        let (te, tn) = dtm_grid.to_grid(x, y);
        let top = if dsm.holds(de, dn) { dsm.at(de, dn) } else { f32::NAN };
        let ground = if dtm.holds(te, tn) { dtm.at(te, tn) } else { f32::NAN };
        if ground.is_finite() {
            ground_ok += 1;
            points.push(Point { x: x as f32, y: y as f32, z: ground, class: class::GROUND, ret: 1, nret: 1 });
        }
        if top.is_finite() {
            top_ok += 1;
            points.push(Point { x: x as f32, y: y as f32, z: if ground.is_finite() { top.max(ground) } else { top }, class: class::UNCLASSIFIED, ret: 1, nret: 1 });
        }
    }
    (top_ok, ground_ok, total)
}

pub fn add_tile(points: &mut Vec<Point>, proj: &Projection, grid: fn(f64, f64) -> (f64, f64), dsm: &Georaster, dtm: &Georaster) {
    let affine = crate::crs::Affine::with(proj, grid);
    sample_georasters(points, proj, &affine, &affine, dsm, dtm);
}

pub fn georaster_cloud(dsm: &Georaster, dtm: &Georaster, dsm_epsg: u16, dtm_epsg: u16, proj: &Projection, work_unit: &str, year: u32) -> Result<Cloud, String> {
    let dsm_grid = crate::crs::Affine::with(proj, |lat, lon| crate::crs::project_epsg(dsm_epsg, lat, lon).unwrap());
    let dtm_grid = crate::crs::Affine::with(proj, |lat, lon| crate::crs::project_epsg(dtm_epsg, lat, lon).unwrap());
    let mut points = Vec::new();
    let (top_ok, ground_ok, total) = sample_georasters(&mut points, proj, &dsm_grid, &dtm_grid, dsm, dtm);
    let (ds, ts) = (top_ok as f64 / total.max(1) as f64, ground_ok as f64 / total.max(1) as f64);
    if ds > 0.9 && ts > 0.5 {
        let raw = points.len() as u64;
        Ok(Cloud { points, size: proj.size, work_unit: work_unit.to_string(), year, date: String::new(), raw_points: raw, raster: true })
    } else {
        Err(format!("only {:.0} % / {:.0} % of the square has data", ds * 100.0, ts * 100.0))
    }
}

pub fn fetch_cloud(http: &HttpClient, p: &Provider, proj: &Projection) -> Result<Cloud, String> {
    let bb = lidar::buffered(proj.bbox(), lidar::BUFFER_M);
    let px = ((proj.size + 2.0 * lidar::BUFFER_M) / lidar::CELL as f64).round() as usize;
    let get = |which: &str, r: &Request| -> Result<Vec<u8>, String> {
        let bytes = http.get_retry(&url_for(r, bb, px), 180, 3)?;
        if !(bytes.starts_with(b"II*\0") || bytes.starts_with(b"MM\0*") || bytes.starts_with(b"II+\0")) {
            let head = String::from_utf8_lossy(&bytes[..bytes.len().min(300)]).into_owned();
            return Err(format!("{} {which}: not a TIFF: {head}", p.name));
        }
        Ok(bytes)
    };
    let (dsm, dtm) = (geotiff(&get("dsm", &p.dsm)?)?, geotiff(&get("dtm", &p.dtm)?)?);
    let de = dsm.epsg.or_else(|| request_epsg(&p.dsm)).ok_or_else(|| format!("{} dsm: unknown EPSG", p.name))?;
    let te = dtm.epsg.or_else(|| request_epsg(&p.dtm)).ok_or_else(|| format!("{} dtm: unknown EPSG", p.name))?;
    let (lat, lon) = proj.unproject(proj.size * 0.5, proj.size * 0.5);
    if crate::crs::project_epsg(de, lat, lon).is_none() || crate::crs::project_epsg(te, lat, lon).is_none() {
        return Err(format!("{}: unsupported EPSG {de}/{te}", p.name));
    }
    georaster_cloud(&dsm, &dtm, de, te, proj, &p.name, p.year)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wcs11_grid_offsets_match_epsg4326_lat_lon_axis_order() {
        let req = Request::Wcs11 { url: "https://example.invalid/wcs".into(), identifier: "dsm".into() };
        let url = url_for(&req, (45.0, -76.0, 45.01, -75.98), 100);
        let offs = url.split("GridOffsets=").nth(1).unwrap().split('&').next().unwrap();
        let (a1, a2) = offs.split_once(',').unwrap();
        let (dlat, dlon): (f64, f64) = (a1.parse().unwrap(), a2.parse().unwrap());
        assert!((dlat + 0.0001).abs() < 1e-9, "{offs}");
        assert!((dlon - 0.0002).abs() < 1e-9, "{offs}");
    }

    #[test]
    fn decode_tiff_extracts_first_band_for_multiband_interleaved() {
        let mut buf = std::io::Cursor::new(Vec::new());
        let mut enc = tiff::encoder::TiffEncoder::new(&mut buf).unwrap();
        enc.write_image::<tiff::encoder::colortype::RGB32Float>(2, 2, &[10.0, 99.0, 88.0, 20.0, 99.0, 88.0, 30.0, 99.0, 88.0, 40.0, 99.0, 88.0]).unwrap();
        let r = decode_tiff(buf.get_ref()).unwrap();
        assert_eq!(r.v, vec![10.0, 20.0, 30.0, 40.0]);
        assert_eq!(parse_geo_epsg(&[1, 1, 0, 2, 1024, 0, 1, 1, 3072, 0, 1, 25832]), Some(25832));
    }

    #[test]
    fn georaster_cloud_samples_utm_transform_directly() {
        let proj = Projection::with_size(50.1109, 8.6821, 20.0);
        let affine = crate::crs::Affine::with(&proj, crate::crs::utm32);
        let (e0, n0, e1, n1) = affine.span(proj.size, lidar::BUFFER_M + 10.0);
        let (w, h) = (((e1 - e0).ceil() as usize).max(1), ((n1 - n0).ceil() as usize).max(1));
        let mut dsm_v = Vec::with_capacity(w * h);
        let mut dtm_v = Vec::with_capacity(w * h);
        for r in 0..h {
            for c in 0..w {
                let e = e0 + c as f64 + 0.5;
                let n = n1 - r as f64 - 0.5;
                let (x, _y) = affine.to_map(e, n);
                dtm_v.push(100.0 + x as f32 * 0.5);
                dsm_v.push(100.0 + x as f32 * 0.5 + 3.0);
            }
        }
        let dsm = Georaster { raster: Raster { w, h, v: dsm_v }, transform: [e0, n1, 1.0, 1.0], epsg: Some(25832) };
        let dtm = Georaster { raster: Raster { w, h, v: dtm_v }, transform: [e0, n1, 1.0, 1.0], epsg: Some(25832) };
        let cloud = georaster_cloud(&dsm, &dtm, 25832, 25832, &proj, "test", 2023).unwrap();
        let sample = cloud.points.iter().find(|p| p.class == class::GROUND && (p.x - 10.0).abs() < 0.6 && (p.y - 10.0).abs() < 0.6).unwrap();
        assert!((sample.z - (100.0 + sample.x * 0.5)).abs() < 0.2, "{sample:?}");
    }

    #[test]
    fn geotiff_reads_transform_and_epsg_from_geokey_directory_tag() {
        use tiff::{encoder::{colortype::Gray32Float, TiffEncoder}, tags::Tag};
        let mut buf = std::io::Cursor::new(Vec::new());
        let mut enc = TiffEncoder::new(&mut buf).unwrap();
        let mut img = enc.new_image::<Gray32Float>(2, 2).unwrap();
        img.encoder().write_tag(Tag::ModelPixelScaleTag, &[1.0f64, 1.0, 0.0][..]).unwrap();
        img.encoder().write_tag(Tag::ModelTiepointTag, &[0.0f64, 0.0, 0.0, 477000.0, 5551000.0, 0.0][..]).unwrap();
        img.encoder().write_tag(Tag::GeoKeyDirectoryTag, &[1u16, 1, 0, 2, 1024, 0, 1, 1, 3072, 0, 1, 25832][..]).unwrap();
        img.write_data(&[100.0f32, 101.0, 102.0, 103.0]).unwrap();
        let g = geotiff(buf.get_ref()).unwrap();
        assert_eq!(g.epsg, Some(25832));
        assert_eq!(g.transform, [477000.0, 5551000.0, 1.0, 1.0]);
        assert_eq!(g.raster.v, vec![100.0, 101.0, 102.0, 103.0]);
    }
}
