//! ArcGIS image and map services over the place: an ImageServer's `exportImage` (bands chosen by
//! `bandIds`, e.g. 3,0,1 for near infrared, red, green from a four-band flight) or a dynamic
//! MapServer's `export` (a rendered picture), asked for in Web Mercator pieces by `window`. An image
//! service's raster catalogue, where the manifest names its fields, gives the flight: the rasters
//! of the newest year over the place are locked in the mosaic (an older flight never fills in
//! silently), their pixel size is asked for, and their acquisition dates go into the note.

use crate::classes::Legend;
use crate::flown::{self, Day, Flown};
use crate::window::{self, Ask};
use anyhow::{bail, Context, Result};
use map::proj::{merc, Proj};
use serde::Deserialize;
use serde_json::{json, Value};
use sources_core::manifest::Manifest;
use sources_core::net;
use sources_core::Got;
use std::io::Cursor;
use tiff::decoder::{Decoder, DecodingResult};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    /// the service: `.../ImageServer` (exportImage) or `.../MapServer` (export)
    url: String,
    /// names of the bands answered, in order (red, green, blue; nir, red, green; a value)
    bands: Vec<String>,
    /// "tiff" (the bands as numbers) or "jpg"/"png" (a colour image, three 8-bit bands)
    format: String,
    /// ImageServer: bandIds to request ("" = all, in order)
    #[serde(default)]
    band_ids: String,
    /// ImageServer: the pixel type asked for (U8, F32)
    #[serde(default)]
    pixel_type: String,
    /// ImageServer: the resampling the server applies
    #[serde(default)]
    interpolation: String,
    /// ImageServer: the raster function applied (JSON), e.g. {"rasterFunction":"None"} for the
    /// raw pixel values of a service that draws its classes in colours by default
    #[serde(default)]
    rendering_rule: Option<Value>,
    /// MapServer: the layers drawn ("show:0"); all when empty
    #[serde(default)]
    layers: String,
    /// ground metres per pixel asked for (the source's own resolution, unless the catalogue says)
    pixel_m: f64,
    /// largest piece (px a side) asked at once (the service's maxImageWidth/Height)
    max_px: usize,
    /// a pixel equal to this is no data
    #[serde(default)]
    nodata: Option<f64>,
    /// more no-data than this share means the service has no coverage here
    max_nodata_share: f64,
    /// an ImageServer's raster catalogue, read for the flight over the place
    #[serde(default)]
    catalogue: Option<Catalogue>,
    /// a land-cover service: its published legend, decoded to one band "class"
    #[serde(default)]
    legend: Option<Legend>,
    /// where the flight date is read, for a service without a catalogue
    #[serde(default)]
    flown: Option<Flown>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Catalogue {
    /// selects the rasters themselves among the catalogue's rows (not overviews): "Category = 1"
    #[serde(rename = "where")]
    filter: String,
    /// a date field (ArcGIS dates, epoch milliseconds): when each raster was flown
    #[serde(default)]
    date_field: Option<String>,
    /// the flight's year, where the catalogue has one (a state's NAIP year)
    #[serde(default)]
    year_field: Option<String>,
    /// the raster's ground resolution, metres
    #[serde(default)]
    pixel_field: Option<String>,
    /// or the resolution written in a name field: [field, '_'-separated part, metres per unit]
    /// (NAIP tile names m_<quad>_<q>_<zone>_<cm>_<date>: part 4 in cm, 0.01)
    #[serde(default)]
    pixel_in_name: Option<(String, usize, f64)>,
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

/// the newest flight in a catalogue's rows: its raster ids, its dates, its coarsest pixel size
fn newest(rows: &[Value], oid: &str, c: &Catalogue) -> Option<(Vec<i64>, Vec<Day>, Option<f64>)> {
    let year = |a: &Value| -> Option<i64> {
        c.year_field.as_ref().and_then(|f| a[f].as_i64()).or_else(|| c.date_field.as_ref().and_then(|f| flown::parse(&a[f], "epoch_ms")).map(|d| d.y))
    };
    let top = rows.iter().filter_map(year).max()?;
    let chosen: Vec<&Value> = rows.iter().filter(|a| year(a) == Some(top)).collect();
    let ids = chosen.iter().filter_map(|a| a[oid].as_i64()).collect();
    let mut days: Vec<Day> = chosen.iter().filter_map(|a| c.date_field.as_ref().and_then(|f| flown::parse(&a[f], "epoch_ms"))).collect();
    if days.is_empty() {
        days.push(Day { y: top, m: None, d: None });
    }
    let named = |a: &Value| -> Option<f64> {
        let (f, part, unit) = c.pixel_in_name.as_ref()?;
        Some(a[f.as_str()].as_str()?.split('_').nth(*part)?.parse::<f64>().ok()? * unit)
    };
    let px = c.pixel_field.as_ref().and_then(|f| chosen.iter().filter_map(|a| a[f].as_f64()).reduce(f64::max)).or_else(|| chosen.iter().filter_map(|a| named(a)).reduce(f64::max));
    Some((ids, days, px))
}

pub fn fetch(m: &Manifest, proj: &Proj, half: f64) -> Result<Got> {
    let p: Params = serde_json::from_value(m.params.clone()).with_context(|| format!("{} params", m.id))?;
    let rgb = match p.format.as_str() {
        "tiff" => false,
        "jpg" | "png" => true,
        f => bail!("{}: format must be tiff, jpg or png, not {f}", m.id),
    };
    let image = p.url.ends_with("/ImageServer");
    if !image && !p.url.ends_with("/MapServer") {
        bail!("{}: {} is not an ImageServer or a MapServer", m.id, p.url);
    }
    let mut pixel_m = p.pixel_m;
    let mut mosaic = String::new();
    let mut dated: Option<String> = None;
    if let Some(c) = &p.catalogue {
        let (s, w, n, e) = proj.bbox(half);
        let (mw, ms) = merc(s, w);
        let (me, mn) = merc(n, e);
        let q = format!(
            "{}/query?where={}&geometry={mw:.2},{ms:.2},{me:.2},{mn:.2}&geometryType=esriGeometryEnvelope&inSR=3857&spatialRel=esriSpatialRelIntersects&outFields=*&returnGeometry=false&f=json",
            p.url,
            net::urlenc(&c.filter)
        );
        let path = net::cache_root().join(&m.id).join("catalogue").join(format!("{}.json", net::hash8(&q)));
        let (v, _) = net::cached_json_index(&path, || {
            let v = net::get_json(&q).with_context(|| format!("{}: raster catalogue", m.id))?;
            if v.get("error").is_some() {
                bail!("{}: catalogue answered {}", m.id, v["error"]);
            }
            Ok(v)
        })?;
        let oid = v["objectIdFieldName"].as_str().unwrap_or("OBJECTID").to_string();
        let rows: Vec<Value> = v["features"].as_array().map(|f| f.iter().map(|x| x["attributes"].clone()).collect()).unwrap_or_default();
        let Some((ids, days, px)) = newest(&rows, &oid, c) else {
            return Ok(Got::Nothing(format!("no dated raster in the catalogue over the place ({} rows)", rows.len())));
        };
        if let Some(px) = px {
            pixel_m = px;
        }
        let rule = json!({"mosaicMethod": "esriMosaicLockRaster", "lockRasterIds": ids});
        mosaic = format!("&mosaicRule={}", net::urlenc(&rule.to_string()));
        dated = Some(format!("{}; {} raster(s) of the newest flight", flown::note(&days).unwrap_or_default(), ids.len()));
    }
    let box_ = "bbox={minx},{miny},{maxx},{maxy}&bboxSR=3857&imageSR=3857&size={width},{height}";
    let tpl = if image {
        let fmt = if rgb { p.format.as_str() } else { "tiff" };
        let rule = p.rendering_rule.as_ref().map(|r| format!("&renderingRule={}", net::urlenc(&r.to_string()))).unwrap_or_default();
        format!("{}/exportImage?{box_}&format={fmt}&pixelType={}&bandIds={}&interpolation={}{mosaic}{rule}&f=image", p.url, p.pixel_type, p.band_ids, p.interpolation)
    } else {
        format!("{}/export?{box_}&format={}&transparent=false&layers={}&f=image", p.url, p.format, p.layers)
    };
    let nb = if rgb { 3 } else { p.bands.len() };
    let ask = Ask { requests: vec![(tpl, 0, nb)], rgb, bands: p.bands, pixel_m, max_px: p.max_px, nodata: p.nodata, max_nodata_share: p.max_nodata_share, fill_nearest: vec![], fill_max_m: 0.0, difference: None, legend: p.legend };
    let got = window::fetch(m, proj, half, &ask)?;
    match dated {
        Some(d) => Ok(match got {
            Got::Raster(r, hit, note) => Got::Raster(r, hit, format!("{d}; {note}")),
            g => g,
        }),
        None => super::wms::with_flown(m, proj, got, p.flown.as_ref()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// the USGS NAIP raster catalogue over Clintonville (recorded, trimmed): the 2023 tiles are
    /// the newest flight, at their own 0.3 m, with their acquisition dates
    #[test]
    fn newest_flight_from_a_catalogue() {
        let v: Value = serde_json::from_slice(&std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/naip_catalogue.json")).unwrap()).unwrap();
        let mut rows: Vec<Value> = v["features"].as_array().unwrap().iter().map(|x| x["attributes"].clone()).collect();
        // an older flight of the same quarter-quad at its coarser pixel size is not taken
        rows.push(json!({"OBJECTID": 1, "Year": 2021, "acquisition_date": 1_625_097_600_000i64, "resolution_value": 0.6}));
        let c = Catalogue { filter: String::new(), date_field: Some("acquisition_date".into()), year_field: Some("Year".into()), pixel_field: Some("resolution_value".into()), pixel_in_name: None };
        let (ids, days, px) = newest(&rows, "OBJECTID", &c).unwrap();
        assert_eq!(ids, vec![147_801]);
        assert_eq!(flown::note(&days).unwrap(), "flown=2023-05-21");
        assert_eq!(px, Some(0.3));
    }
}
