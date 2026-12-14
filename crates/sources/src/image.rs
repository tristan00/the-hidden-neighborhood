//! ArcGIS ImageServer exportImage (NAIP imagery, elevation): one request in Web Mercator over the
//! fetch square, read as TIFF.

use super::Got;
use map::gx::P;
use crate::manifest::Manifest;
use crate::net;
use map::proj::{merc, Proj};
use map::raster::Raster;
use anyhow::{bail, Context, Result};
use serde::Deserialize;
use std::io::Cursor;
use tiff::decoder::{Decoder, DecodingResult};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    url: String,
    bands: Vec<String>,
    /// bandIds to request ("" = all, in order)
    band_ids: String,
    pixel_type: String,
    /// resampling the server applies
    interpolation: String,
    pixel_m: f64,
    max_px: usize,
    /// a pixel equal to this is no data
    nodata: Option<f64>,
    /// more no-data than this share means the service has no coverage here
    max_nodata_share: f64,
}

pub fn decode(bytes: &[u8], nb: usize) -> Result<(usize, usize, Vec<Vec<f32>>)> {
    let mut d = Decoder::new(Cursor::new(bytes)).context("not a TIFF")?;
    let (w, h) = d.dimensions()?;
    let (w, h) = (w as usize, h as usize);
    let img = d.read_image()?;
    let flat: Vec<f32> = match img {
        DecodingResult::U8(v) => v.into_iter().map(|x| x as f32).collect(),
        DecodingResult::U16(v) => v.into_iter().map(|x| x as f32).collect(),
        DecodingResult::I16(v) => v.into_iter().map(|x| x as f32).collect(),
        DecodingResult::F32(v) => v,
        DecodingResult::F64(v) => v.into_iter().map(|x| x as f32).collect(),
        _ => bail!("unsupported TIFF sample type"),
    };
    if flat.len() != w * h * nb {
        bail!("TIFF holds {} samples, expected {}x{}x{nb}", flat.len(), w, h);
    }
    let mut bands = vec![Vec::with_capacity(w * h); nb];
    for (i, x) in flat.into_iter().enumerate() {
        bands[i % nb].push(x);
    }
    Ok((w, h, bands))
}

pub fn fetch(m: &Manifest, proj: &Proj, half: f64) -> Result<Got> {
    let p: Params = serde_json::from_value(m.params.clone()).with_context(|| format!("{} params", m.id))?;
    let (s, w, n, e) = proj.bbox(half);
    let (mw, ms) = merc(s, w);
    let (me, mn) = merc(n, e);
    let k = proj.lat0.to_radians().cos();
    let px = ((me - mw) * k / p.pixel_m).ceil() as usize;
    let py = ((mn - ms) * k / p.pixel_m).ceil() as usize;
    if px > p.max_px || py > p.max_px {
        bail!("{}: {px}x{py} px exceeds the service's {} px limit; the square is too large for one request", m.id, p.max_px);
    }
    let url = format!(
        "{}/exportImage?bbox={mw},{ms},{me},{mn}&bboxSR=3857&imageSR=3857&size={px},{py}&format=tiff&pixelType={}&bandIds={}&interpolation={}&f=image",
        p.url, p.pixel_type, p.band_ids, p.interpolation
    );
    let path = net::cache_root().join(&m.id).join(format!("{}.tif", net::hash8(&url)));
    let (bytes, hit) = net::cached_bytes(&path, || {
        let b = net::get(&url)?;
        if b.starts_with(b"{") {
            bail!("{}: service answered {}", m.id, net::excerpt(&b));
        }
        Ok(b)
    })?;
    let (w_, h_, data) = decode(&bytes, p.bands.len())?;
    if let Some(nd) = p.nodata {
        let empty = data[0].iter().filter(|x| (**x as f64 - nd).abs() < f64::EPSILON).count();
        if empty as f64 > p.max_nodata_share * data[0].len() as f64 {
            return Ok(Got::Nothing(format!("{} of {} pixels have no data", empty, data[0].len())));
        }
    }
    Ok(Got::Raster(Raster { source: m.id.clone(), bands: p.bands.clone(), w: w_, h: h_, data: data.into_iter().map(map::raster::Band::F32).collect(), merc: [mw, ms, me, mn], proj: *proj, shift: P { x: 0.0, y: 0.0 } }, hit, String::new()))
}
