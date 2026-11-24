//! Aerial photos outside NAIP: national, state and city orthophoto services asked for the map square in EPSG:4326
//! (the server reprojects, so the photo lands on the map grid like the NAIP crop does), as JPEG. A provider with a
//! colour-infrared layer also gives the near-infrared band (the red channel of a CIR image), which the detector uses
//! for vegetation; without it the detector falls back to colour.

use crate::aerial::Aerial;
use crate::net;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug)]
pub enum Request {
    /// OGC WMS 1.1.1 `GetMap`, EPSG:4326, JPEG.
    Wms { url: &'static str, layer: &'static str },
    /// OGC WMS 1.3.0 `GetMap`, EPSG:4326 (lat,lon axis order), JPEG.
    Wms13 { url: &'static str, layer: &'static str },
    /// ArcGIS MapServer `export` or ImageServer `exportImage` (bboxSR/imageSR 4326, JPEG), asked for pixels square in
    /// degrees and resampled onto the map square; `extra` is appended (`&bandIds=3,0,1`, `&layers=show:4`).
    ArcGis { url: &'static str, image_server: bool, extra: &'static str },
}

#[derive(Clone, Copy, Debug)]
pub struct Provider {
    pub name: &'static str,
    /// (south, west, north, east) it can cover; outside its real coverage the service returns blank or an error.
    pub covers: (f64, f64, f64, f64),
    pub rgb: Request,
    /// Colour-infrared image (NIR, red, green as RGB), if the service has one.
    pub cir: Option<Request>,
    /// Native ground resolution, metres per pixel.
    pub m_per_px: f64,
    /// Largest image side the service returns, pixels.
    pub max_px: usize,
    /// Acquisition year or range, for the attribution and the report.
    pub date: &'static str,
    pub attribution: &'static str,
}

/// Orthophoto services, most specific first (`docs/maps/sources.md`).
pub const PROVIDERS: &[Provider] = &[
    Provider {
        // The flight year per 1 km tile is read from the metadata layer (`swiss::photo_year`).
        name: "SWISSIMAGE 10 cm (swisstopo)",
        covers: (45.8, 5.9, 47.85, 10.5),
        rgb: Request::Wms13 { url: "https://wms.geo.admin.ch/", layer: "ch.swisstopo.swissimage" },
        cir: None,
        m_per_px: 0.1,
        max_px: 4000,
        date: "latest",
        attribution: "SWISSIMAGE 10 cm, swisstopo (Open Government Data)",
    },
    Provider {
        // The flight date per tile is read from the `nw_dop_utm_info` layer (`de::photo_date`).
        name: "NRW DOP10 (Geobasis NRW)",
        covers: (50.32, 5.86, 52.53, 9.46),
        rgb: Request::Wms13 { url: "https://www.wms.nrw.de/geobasis/wms_nw_dop", layer: "nw_dop_rgb" },
        cir: Some(Request::Wms13 { url: "https://www.wms.nrw.de/geobasis/wms_nw_dop", layer: "nw_dop_cir" }),
        m_per_px: 0.1,
        max_px: 5000,
        date: "latest",
        attribution: "DOP10, Geobasis NRW (dl-de/zero-2-0)",
    },
    Provider {
        name: "Hessen DOP20 (HVBG)",
        covers: (49.39, 7.77, 51.66, 10.24),
        rgb: Request::Wms13 { url: "https://www.gds-srv.hessen.de/cgi-bin/lika-services/ogc-free-images.ows", layer: "he_dop20_rgb" },
        cir: Some(Request::Wms13 { url: "https://www.gds-srv.hessen.de/cgi-bin/lika-services/ogc-free-images.ows", layer: "he_dop20_cir" }),
        m_per_px: 0.2,
        max_px: 2000,
        date: "2024",
        attribution: "DOP20, Hessische Verwaltung fuer Bodenmanagement und Geoinformation (DL-DE Zero 2.0)",
    },
    Provider {
        name: "PDOK Luchtfoto (Beeldmateriaal Nederland)",
        covers: (50.75, 3.2, 53.7, 7.25),
        rgb: Request::Wms13 { url: "https://service.pdok.nl/hwh/luchtfotorgb/wms/v1_0", layer: "Actueel_orthoHR" },
        cir: Some(Request::Wms13 { url: "https://service.pdok.nl/hwh/luchtfotocir/wms/v1_0", layer: "Actueel_orthoHRIR" }),
        m_per_px: 0.08,
        // "image size too large" above about 2000 px.
        max_px: 2000,
        date: "latest",
        attribution: "Luchtfoto, Beeldmateriaal Nederland via PDOK (CC BY 4.0)",
    },
    Provider {
        name: "IGN BD ORTHO (Geoplateforme)",
        covers: (41.3, -5.2, 51.1, 9.6),
        rgb: Request::Wms13 { url: "https://data.geopf.fr/wms-r/wms", layer: "ORTHOIMAGERY.ORTHOPHOTOS" },
        cir: Some(Request::Wms13 { url: "https://data.geopf.fr/wms-r/wms", layer: "ORTHOIMAGERY.ORTHOPHOTOS.IRC" }),
        m_per_px: 0.2,
        max_px: 4000,
        date: "latest",
        attribution: "BD ORTHO, IGN (Licence Ouverte 2.0)",
    },
    Provider {
        name: "Ontario imagery (SCOOP/SWOOP/COOP 2023-2027)",
        covers: (41.6, -95.2, 56.9, -74.3),
        rgb: Request::ArcGis {
            url: "https://ws.geoservices.lrc.gov.on.ca/arcgis5/rest/services/AerialImagery/GEO_Imagery_Data_Service_2023to2027/ImageServer",
            image_server: true,
            extra: "&bandIds=0,1,2",
        },
        // Band 4 is near-infrared: NIR, red, green as a colour-infrared image.
        cir: Some(Request::ArcGis {
            url: "https://ws.geoservices.lrc.gov.on.ca/arcgis5/rest/services/AerialImagery/GEO_Imagery_Data_Service_2023to2027/ImageServer",
            image_server: true,
            extra: "&bandIds=3,0,1",
        }),
        m_per_px: 0.16,
        max_px: 4000,
        date: "2023-2025",
        attribution: "Ontario imagery, Ministry of Natural Resources (Open Government Licence - Ontario)",
    },
    Provider {
        name: "Quebec continuous imagery (MRNF)",
        covers: (44.9, -79.8, 62.6, -57.1),
        rgb: Request::Wms13 { url: "https://servicesmatriciels.mern.gouv.qc.ca/erdas-iws/ogc/wms/Imagerie_Continue", layer: "Imagerie_GQ" },
        cir: None,
        m_per_px: 0.2,
        max_px: 4000,
        date: "recent",
        attribution: "Imagerie continue, Gouvernement du Quebec",
    },
    Provider {
        name: "NSW imagery (NSW Spatial Services)",
        covers: (-37.6, 140.9, -28.1, 153.7),
        rgb: Request::ArcGis { url: "https://maps.six.nsw.gov.au/arcgis/rest/services/public/NSW_Imagery/MapServer", image_server: false, extra: "" },
        cir: None,
        m_per_px: 0.07,
        max_px: 4096,
        date: "2021-2022",
        attribution: "NSW Imagery, Department of Customer Service (CC BY 4.0)",
    },
    Provider {
        name: "Queensland imagery (latest state program)",
        covers: (-29.2, 137.9, -9.0, 153.6),
        rgb: Request::ArcGis {
            url: "https://spatial-img.information.qld.gov.au/arcgis/rest/services/Basemaps/LatestStateProgram_AllUsers/ImageServer",
            image_server: true,
            extra: "",
        },
        cir: None,
        m_per_px: 0.1,
        // The service returns at most 2048 rows.
        max_px: 2048,
        date: "2022",
        attribution: "Includes material (c) State of Queensland (CC BY 4.0)",
    },
];

pub fn providers_for(lat: f64, lon: f64) -> Vec<&'static Provider> {
    PROVIDERS
        .iter()
        .filter(|p| p.covers.0 <= lat && lat <= p.covers.2 && p.covers.1 <= lon && lon <= p.covers.3)
        // IGN's box takes in Switzerland, where it answers blank.
        .filter(|p| !(crate::swiss::covers(lat, lon) && request_url(&p.rgb).contains("geopf.fr")))
        .filter(|p| !p.name.starts_with("PDOK") || crate::borders::in_netherlands(lat, lon))
        .collect()
}

fn request_url(r: &Request) -> &'static str {
    match r {
        Request::Wms { url, .. } | Request::Wms13 { url, .. } | Request::ArcGis { url, .. } => url,
    }
}

fn url_for(r: &Request, (s, w, n, e): (f64, f64, f64, f64), px: usize) -> String {
    match r {
        Request::Wms { url, layer } => format!(
            "{url}{}service=WMS&version=1.1.1&request=GetMap&layers={layer}&styles=&srs=EPSG:4326&bbox={w:.7},{s:.7},{e:.7},{n:.7}&width={px}&height={px}&format=image/jpeg",
            if url.contains('?') { "&" } else { "?" }
        ),
        Request::Wms13 { url, layer } => format!(
            "{url}{}SERVICE=WMS&VERSION=1.3.0&REQUEST=GetMap&LAYERS={layer}&STYLES=&CRS=EPSG:4326&BBOX={s:.7},{w:.7},{n:.7},{e:.7}&WIDTH={px}&HEIGHT={px}&FORMAT=image/jpeg",
            if url.contains('?') { "&" } else { "?" }
        ),
        Request::ArcGis { url, image_server, extra } => format!(
            "{url}/{}?bbox={w:.7},{s:.7},{e:.7},{n:.7}&bboxSR=4326&imageSR=4326&size={},{px}&format=jpg&f=image{extra}",
            if *image_server { "exportImage" } else { "export" },
            crate::elevation::degree_width((s, w, n, e), px)
        ),
    }
}

fn cache_path(cache_dir: &Path, p: &Provider, which: &str, (s, w, n, e): (f64, f64, f64, f64)) -> PathBuf {
    let tag: String = p.name.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' }).collect();
    cache_dir.join(format!("ortho_{tag}_{which}_{s:.5}_{w:.5}_{n:.5}_{e:.5}.jpg"))
}

fn get_jpeg(p: &Provider, which: &str, r: &Request, bbox: (f64, f64, f64, f64), px: usize, cache_dir: &Path) -> Result<Vec<u8>, String> {
    let path = cache_path(cache_dir, p, which, bbox);
    if let Ok(b) = std::fs::read(&path) {
        return Ok(b);
    }
    let b = net::get_retry(&url_for(r, bbox, px), 180, 3)?;
    if !b.starts_with(&[0xFF, 0xD8]) {
        let head = String::from_utf8_lossy(&b[..b.len().min(300)]).into_owned();
        return Err(format!("{} {which}: not a JPEG: {head}", p.name));
    }
    std::fs::create_dir_all(cache_dir).map_err(|e| e.to_string())?;
    std::fs::write(&path, &b).map_err(|e| e.to_string())?;
    Ok(b)
}

/// The photo of the square from `p` (with near-infrared when the provider has a CIR layer).
/// Largest photo side the detector is given, pixels (0.2 m over 800 m).
pub const MAX_SIDE_PX: usize = 4000;

pub fn fetch(p: &Provider, bbox: (f64, f64, f64, f64), size: f64, cache_dir: &Path) -> Result<Aerial, String> {
    // The whole square at the provider's resolution (capped), in n x n tiles no bigger than the service allows.
    let total = ((size / p.m_per_px).round() as usize).clamp(64, MAX_SIDE_PX);
    // An ArcGIS tile is asked for wider than tall (pixels square in degrees): its wider side must fit the cap too, or
    // the server shrinks it and the extent no longer matches (NSW: 4811 px asked, 4096 allowed).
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
    let mut have_nir = p.cir.is_some();
    for tr in 0..n {
        for tc in 0..n {
            // Tile (tr, tc): row 0 is the north edge.
            let tb = (
                nn - (nn - s) * (tr + 1) as f64 / n as f64,
                w + (e - w) * tc as f64 / n as f64,
                nn - (nn - s) * tr as f64 / n as f64,
                w + (e - w) * (tc + 1) as f64 / n as f64,
            );
            let bytes = get_jpeg(p, "rgb", &p.rgb, tb, t, cache_dir)?;
            let (iw, ih, px) = crate::aerial::decode(&bytes, 3)?;
            // Onto the tile's square grid (an ArcGIS answer is wider than tall in pixels; see `degree_width`).
            let sq = resample(&px, iw, ih, 3, t);
            let ir = if have_nir {
                match p.cir.as_ref().map(|r| get_jpeg(p, "cir", r, tb, t, cache_dir)) {
                    Some(Ok(b)) => {
                        let (cw, chh, c) = crate::aerial::decode(&b, 3)?;
                        // A CIR image's red channel is the near-infrared band.
                        let red: Vec<u8> = c.chunks_exact(3).map(|q| q[0]).collect();
                        Some(resample(&red, cw, chh, 1, t))
                    }
                    Some(Err(err)) => {
                        eprintln!("mapgen: {err}; colour only");
                        have_nir = false;
                        None
                    }
                    None => None,
                }
            } else {
                None
            };
            for y in 0..t {
                let row = (tr * t + y) * side + tc * t;
                rgb[row * 3..(row + t) * 3].copy_from_slice(&sq[y * t * 3..(y + 1) * t * 3]);
                if let Some(ir) = &ir {
                    nir[row..row + t].copy_from_slice(&ir[y * t..(y + 1) * t]);
                }
            }
        }
    }
    if !have_nir {
        nir.iter_mut().for_each(|v| *v = 0);
    }
    let a = Aerial { w: side, h: side, size, rgb, nir, date: p.date.into(), items: p.name.into() };
    // A blank answer (outside the service's real coverage) is a uniform image.
    let lum: Vec<u8> = a.rgb.chunks_exact(3).map(|c| ((c[0] as u16 + c[1] as u16 + c[2] as u16) / 3) as u8).collect();
    let mean = lum.iter().map(|&v| v as f64).sum::<f64>() / lum.len().max(1) as f64;
    let var = lum.iter().map(|&v| (v as f64 - mean).powi(2)).sum::<f64>() / lum.len().max(1) as f64;
    if var < 4.0 {
        return Err(format!("{}: blank image (no coverage here)", p.name));
    }
    Ok(a)
}

/// Bilinear resample of a `w x h` image with `ch` channels onto `side x side`.
pub fn resample(src: &[u8], w: usize, h: usize, ch: usize, side: usize) -> Vec<u8> {
    if (w, h) == (side, side) {
        return src.to_vec();
    }
    let mut out = vec![0u8; side * side * ch];
    for r in 0..side {
        let fy = ((r as f64 + 0.5) * h as f64 / side as f64 - 0.5).clamp(0.0, (h - 1) as f64);
        let (y0, ty) = (fy.floor() as usize, fy - fy.floor());
        let y1 = (y0 + 1).min(h - 1);
        for c in 0..side {
            let fx = ((c as f64 + 0.5) * w as f64 / side as f64 - 0.5).clamp(0.0, (w - 1) as f64);
            let (x0, tx) = (fx.floor() as usize, fx - fx.floor());
            let x1 = (x0 + 1).min(w - 1);
            for k in 0..ch {
                let v = |x: usize, y: usize| src[(y * w + x) * ch + k] as f64;
                let top = v(x0, y0) * (1.0 - tx) + v(x1, y0) * tx;
                let bot = v(x0, y1) * (1.0 - tx) + v(x1, y1) * tx;
                out[(r * side + c) * ch + k] = (top * (1.0 - ty) + bot * ty).round() as u8;
            }
        }
    }
    out
}

/// The first provider covering the place that returns a real photo.
pub fn fetch_any(lat: f64, lon: f64, bbox: (f64, f64, f64, f64), size: f64, cache_dir: &Path) -> Result<(Aerial, &'static Provider), String> {
    let ps = providers_for(lat, lon);
    if ps.is_empty() {
        return Err("no orthophoto service covers this place".into());
    }
    let mut errs = Vec::new();
    for p in ps {
        match fetch(p, bbox, size, cache_dir) {
            Ok(a) => return Ok((a, p)),
            Err(e) => errs.push(e),
        }
    }
    Err(errs.join("; "))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn requests_are_in_4326() {
        let u = url_for(&Request::Wms { url: "https://x/wms", layer: "ortho" }, (50.0, 3.0, 50.1, 3.1), 2000);
        assert!(u.contains("srs=EPSG:4326&bbox=3.0000000,50.0000000,3.1000000,50.1000000&width=2000&height=2000&format=image/jpeg"));
        let a = url_for(&Request::ArcGis { url: "https://y/MapServer", image_server: false, extra: "&layers=show:4" }, (1.0, 2.0, 3.0, 4.0), 10);
        assert!(a.starts_with("https://y/MapServer/export?bbox=2.0000000,1.0000000,4.0000000,3.0000000&bboxSR=4326&imageSR=4326&size=10,10") && a.ends_with("&layers=show:4"));
        let q = url_for(&Request::Wms13 { url: "https://q/wms", layer: "L" }, (45.0, -73.7, 45.1, -73.6), 5);
        assert!(q.contains("CRS=EPSG:4326&BBOX=45.0000000,-73.7000000,45.1000000,-73.6000000"));
    }

    #[test]
    fn resample_keeps_a_flat_colour_and_the_size() {
        let src = vec![10u8, 20, 30].repeat(6 * 4);
        let out = resample(&src, 6, 4, 3, 4);
        assert_eq!(out.len(), 4 * 4 * 3);
        assert!(out.chunks(3).all(|p| p == [10, 20, 30]));
    }
}
