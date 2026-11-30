
use crate::aerial::Aerial;
use crate::net;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug)]
pub enum Request {
    Wms13 { url: &'static str, layer: &'static str },
    ArcGis { url: &'static str, image_server: bool, extra: &'static str },
}

#[derive(Clone, Copy, Debug)]
pub struct Provider {
    pub name: &'static str,
    pub covers: (f64, f64, f64, f64),
    pub rgb: Request,
    pub cir: Option<Request>,
    pub m_per_px: f64,
    pub max_px: usize,
    pub date: &'static str,
    pub attribution: &'static str,
}

pub const PROVIDERS: &[Provider] = &[
    Provider {
        name: "Bavaria DOP20 (LDBV)",
        covers: (47.27, 8.97, 50.57, 13.84),
        rgb: Request::Wms13 { url: "https://geoservices.bayern.de/od/wms/dop/v1/dop20", layer: "by_dop20c" },
        cir: Some(Request::Wms13 { url: "https://geoservices.bayern.de/od/wms/dop/v1/dop20", layer: "by_dop20cir" }),
        m_per_px: 0.2,
        max_px: 6000,
        date: "latest",
        attribution: "DOP20, Bayerische Vermessungsverwaltung (CC BY 4.0)",
    },
    Provider {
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
        name: "Saxony DOP20 (GeoSN)",
        covers: (50.4, 11.87, 51.69, 15.04),
        rgb: Request::Wms13 { url: "https://geodienste.sachsen.de/wms_geosn_dop-rgb/guest", layer: "sn_dop_020" },
        cir: Some(Request::Wms13 { url: "https://geodienste.sachsen.de/wms_geosn_dop-cir/guest", layer: "sn_dop_020_cir" }),
        m_per_px: 0.2,
        max_px: 2000,
        date: "latest",
        attribution: "DOP20, Landesamt fuer Geobasisinformation Sachsen (dl-de/by-2-0)",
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
        max_px: 2048,
        date: "2022",
        attribution: "Includes material (c) State of Queensland (CC BY 4.0)",
    },
];

pub fn providers_for(lat: f64, lon: f64) -> Vec<&'static Provider> {
    PROVIDERS
        .iter()
        .filter(|p| p.covers.0 <= lat && lat <= p.covers.2 && p.covers.1 <= lon && lon <= p.covers.3)
        .filter(|p| !(crate::swiss::covers(lat, lon) && request_url(&p.rgb).contains("geopf.fr")))
        .filter(|p| !p.name.starts_with("PDOK") || crate::borders::in_netherlands(lat, lon))
        .collect()
}

fn request_url(r: &Request) -> &'static str {
    match r {
        Request::Wms13 { url, .. } | Request::ArcGis { url, .. } => url,
    }
}

fn url_for(r: &Request, (s, w, n, e): (f64, f64, f64, f64), px: usize) -> String {
    match r {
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

pub const MAX_SIDE_PX: usize = 4000;

pub fn fetch(p: &Provider, bbox: (f64, f64, f64, f64), size: f64, cache_dir: &Path) -> Result<Aerial, String> {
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
    let mut have_nir = p.cir.is_some();
    for tr in 0..n {
        for tc in 0..n {
            let tb = (
                nn - (nn - s) * (tr + 1) as f64 / n as f64,
                w + (e - w) * tc as f64 / n as f64,
                nn - (nn - s) * tr as f64 / n as f64,
                w + (e - w) * (tc + 1) as f64 / n as f64,
            );
            let bytes = get_jpeg(p, "rgb", &p.rgb, tb, t, cache_dir)?;
            let (iw, ih, px) = crate::aerial::decode(&bytes, 3)?;
            let sq = resample(&px, iw, ih, 3, t);
            let ir = if have_nir {
                match p.cir.as_ref().map(|r| get_jpeg(p, "cir", r, tb, t, cache_dir)) {
                    Some(Ok(b)) => {
                        let (cw, chh, c) = crate::aerial::decode(&b, 3)?;
                        let red: Vec<u8> = c.as_chunks::<3>().0.iter().map(|q| q[0]).collect();
                        Some(resample(&red, cw, chh, 1, t))
                    }
                    Some(Err(err)) => {
                        eprintln!("area_describer: {err}; colour only");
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
    let lum: Vec<u8> = a.rgb.as_chunks::<3>().0.iter().map(|c| ((c[0] as u16 + c[1] as u16 + c[2] as u16) / 3) as u8).collect();
    let mean = lum.iter().map(|&v| v as f64).sum::<f64>() / lum.len().max(1) as f64;
    let var = lum.iter().map(|&v| (v as f64 - mean).powi(2)).sum::<f64>() / lum.len().max(1) as f64;
    if var < 4.0 {
        return Err(format!("{}: blank image (no coverage here)", p.name));
    }
    Ok(a)
}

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
