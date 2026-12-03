use crate::aerial::Aerial;
use crate::net::HttpClient;
use rayon::prelude::*;
use serde::Deserialize;
use serde_json::Value;
use std::sync::OnceLock;

#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Request {
    Wms13 { url: String, layer: String },
    ArcGis { url: String, image_server: bool, #[serde(default)] extra: String },
    Tiles { url: String, z: u32 },
}

#[derive(Clone, Debug, Deserialize)]
pub struct Provider {
    pub name: String,
    pub covers: (f64, f64, f64, f64),
    pub rgb: Request,
    #[serde(default)]
    pub cir: Option<Request>,
    pub m_per_px: f64,
    pub max_px: usize,
    pub date: String,
    pub attribution: String,
}

#[derive(Deserialize)]
struct Table {
    sharp: Vec<Provider>,
    providers: Vec<Provider>,
}

fn table() -> &'static Table {
    static T: OnceLock<Table> = OnceLock::new();
    T.get_or_init(|| serde_json::from_str(include_str!("../models/imagery.json")).expect("imagery.json is valid JSON"))
}

pub fn providers() -> &'static [Provider] {
    &table().providers
}

pub fn sharp() -> &'static [Provider] {
    &table().sharp
}

pub fn providers_for(lat: f64, lon: f64) -> Vec<&'static Provider> {
    providers()
        .iter()
        .filter(|p| p.covers.0 <= lat && lat <= p.covers.2 && p.covers.1 <= lon && lon <= p.covers.3)
        .filter(|p| !(crate::swiss::covers(lat, lon) && request_url(&p.rgb).contains("geopf.fr")))
        .filter(|p| !p.name.starts_with("PDOK") || crate::borders::in_netherlands(lat, lon))
        .collect()
}

fn catalogue() -> &'static [Provider] {
    static C: OnceLock<Vec<Provider>> = OnceLock::new();
    C.get_or_init(|| {
        let j: Value = serde_json::from_str(include_str!("../models/photos.json")).expect("the photo catalogue is JSON");
        j.as_array().map_or(&[][..], Vec::as_slice).iter().filter_map(listed).collect()
    })
}

fn listed(j: &Value) -> Option<Provider> {
    let r = j.as_array()?;
    let s = |k: usize| r.get(k).and_then(Value::as_str).map(str::to_string);
    let f = |k: usize| r.get(k).and_then(Value::as_f64);
    let url = s(5)?;
    let image_server = url.ends_with("ImageServer");
    let name = s(0)?;
    Some(Provider {
        attribution: name.clone(),
        name,
        covers: (f(1)?, f(2)?, f(3)?, f(4)?),
        rgb: Request::ArcGis { url, image_server, extra: if image_server { "&bandIds=0,1,2".into() } else { String::new() } },
        cir: None,
        m_per_px: f(6)?,
        max_px: 2000,
        date: s(7)?,
    })
}

pub fn sharp_for(lat: f64, lon: f64) -> impl Iterator<Item = &'static Provider> {
    sharp().iter().chain(catalogue()).filter(move |p| p.covers.0 <= lat && lat <= p.covers.2 && p.covers.1 <= lon && lon <= p.covers.3)
}

fn request_url(r: &Request) -> &str {
    match r {
        Request::Wms13 { url, .. } | Request::ArcGis { url, .. } | Request::Tiles { url, .. } => url,
    }
}

fn url_for(r: &Request, (s, w, n, e): (f64, f64, f64, f64), px: usize) -> String {
    match r {
        Request::Wms13 { url, layer } => crate::layers::wms_get_map_url(url, layer, "", (s, w, n, e), px, px, "image/jpeg"),
        Request::ArcGis { url, image_server, extra } => format!(
            "{url}/{}?bbox={w:.7},{s:.7},{e:.7},{n:.7}&bboxSR=4326&imageSR=4326&size={},{px}&format=jpg&f=image{extra}",
            if *image_server { "exportImage" } else { "export" },
            crate::elevation::degree_width((s, w, n, e), px)
        ),
        Request::Tiles { url, z } => format!("{url}/{z}"),
    }
}

fn get_jpeg(http: &HttpClient, p: &Provider, which: &str, r: &Request, bbox: (f64, f64, f64, f64), px: usize) -> Result<Vec<u8>, String> {
    let b = http.get_retry(&url_for(r, bbox, px), 180, 3)?;
    if !b.starts_with(&[0xFF, 0xD8]) {
        let head = String::from_utf8_lossy(&b[..b.len().min(300)]).into_owned();
        return Err(format!("{} {which}: not a JPEG: {head}", p.name));
    }
    Ok(b)
}

pub const MAX_SIDE_PX: usize = 4000;

pub fn fetch(http: &HttpClient, p: &Provider, bbox: (f64, f64, f64, f64), size: f64) -> Result<Aerial, String> {
    let total = ((size / p.m_per_px).round() as usize).clamp(64, MAX_SIDE_PX);
    let (s0, w0, n0, e0) = bbox;
    let widen = match p.rgb {
        Request::ArcGis { .. } => ((e0 - w0) / (n0 - s0)).max(1.0),
        _ => 1.0,
    };
    let n = ((total as f64 * widen) / p.max_px.max(64) as f64).ceil() as usize;
    let t = total / n;
    let side = t * n;
    let (s, w, nn, e) = bbox;
    let mut rgb = vec![0u8; side * side * 3];
    let mut nir = vec![0u8; side * side];
    let cells: Vec<(usize, usize)> = (0..n).flat_map(|tr| (0..n).map(move |tc| (tr, tc))).collect();
    let tiles: Result<Vec<(usize, usize, Vec<u8>, Option<Vec<u8>>)>, String> = cells
        .par_iter()
        .map(|&(tr, tc)| {
            let tb = (
                nn - (nn - s) * (tr + 1) as f64 / n as f64,
                w + (e - w) * tc as f64 / n as f64,
                nn - (nn - s) * tr as f64 / n as f64,
                w + (e - w) * (tc + 1) as f64 / n as f64,
            );
            let sq = if let Request::Tiles { url, z } = &p.rgb {
                crate::ortho::square(http, url, *z, tb, t)?
            } else {
                let (iw, ih, px) = crate::aerial::decode(&get_jpeg(http, p, "rgb", &p.rgb, tb, t)?, 3)?;
                resample(&px, iw, ih, 3, t)
            };
            let ir = match p.cir.as_ref().map(|r| get_jpeg(http, p, "cir", r, tb, t)) {
                Some(Ok(b)) => {
                    let (cw, chh, c) = crate::aerial::decode(&b, 3)?;
                    let red: Vec<u8> = c.as_chunks::<3>().0.iter().map(|q| q[0]).collect();
                    Some(resample(&red, cw, chh, 1, t))
                }
                Some(Err(err)) => {
                    eprintln!("area_describer: {err}; colour only");
                    None
                }
                None => None,
            };
            Ok((tr, tc, sq, ir))
        })
        .collect();
    let tiles = tiles?;
    let have_nir = p.cir.is_some() && tiles.iter().all(|(_, _, _, ir)| ir.is_some());
    for (tr, tc, sq, ir) in tiles {
        for y in 0..t {
            let row = (tr * t + y) * side + tc * t;
            rgb[row * 3..(row + t) * 3].copy_from_slice(&sq[y * t * 3..(y + 1) * t * 3]);
            if have_nir {
                if let Some(ir) = &ir {
                    nir[row..row + t].copy_from_slice(&ir[y * t..(y + 1) * t]);
                }
            }
        }
    }
    if !have_nir {
        nir.fill(0);
    }
    let a = Aerial { w: side, h: side, size, rgb, nir, date: p.date.clone(), items: p.name.clone() };
    let lum: Vec<u8> = a.rgb.as_chunks::<3>().0.iter().map(|c| ((c[0] as u16 + c[1] as u16 + c[2] as u16) / 3) as u8).collect();
    let mean = lum.iter().map(|&v| v as f64).sum::<f64>() / lum.len().max(1) as f64;
    let var = lum.iter().map(|&v| (v as f64 - mean).powi(2)).sum::<f64>() / lum.len().max(1) as f64;
    if var < 4.0 || crate::aerial::nodata_share(&a) > 0.5 {
        return Err(format!("{}: blank image (no coverage here)", p.name));
    }
    Ok(a)
}

pub fn resample(src: &[u8], w: usize, h: usize, ch: usize, side: usize) -> Vec<u8> {
    crate::raster::resample_u8(src, w, h, ch, side, side)
}
