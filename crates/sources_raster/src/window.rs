//! A Web Mercator window over the place asked of a service that renders any box on request (OGC
//! WMS GetMap in EPSG:3857, ArcGIS image and map service exports, a WCS taking a 3857 box): the
//! map's grid at the source's own pixel size, asked for in pieces no larger than the service
//! renders at once, read as a colour image (three 8-bit bands named by the manifest: red, green,
//! blue for an orthophoto; nir, red, green for a colour-infrared one) or a TIFF of float bands,
//! and a land-cover legend decoded to classes where the manifest gives one.

use crate::classes::{self, Legend};
use anyhow::{bail, Context, Result};
use map::gx::P;
use map::proj::{from_merc, merc, Proj};
use map::raster::{Band, Raster};
use serde::Deserialize;
use sources_core::manifest::Manifest;
use sources_core::net;
use sources_core::Got;

/// how answers are read (`defs/wms.toml`)
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    /// an rgb pixel at or above this in all three 8-bit bands is the blank white a service paints
    /// where it has no image
    blank_white_from: f64,
}

static D: std::sync::OnceLock<Def> = std::sync::OnceLock::new();

/// what to ask and how to read it
pub struct Ask {
    /// (template, first band it fills, bands it holds); a template has {minx} {miny} {maxx}
    /// {maxy} (EPSG:3857 metres) and {width} {height} (px)
    pub requests: Vec<(String, usize, usize)>,
    /// a colour image (PNG/JPEG, three 8-bit bands) or a TIFF of `bands.len()` bands
    pub rgb: bool,
    pub bands: Vec<String>,
    pub pixel_m: f64,
    pub max_px: usize,
    pub nodata: Option<f64>,
    pub max_nodata_share: f64,
    pub fill_nearest: Vec<String>,
    pub fill_max_m: f64,
    pub difference: Option<[String; 3]>,
    /// decode the image's legend to one band "class" (defs/land_cover.toml)
    pub legend: Option<Legend>,
}

/// no-data (NaN) pixels of a w x h band within `max` pixels of a pixel with data take the value of
/// the nearest one (breadth first over the 8 neighbours, so distance in pixels by the chessboard
/// metric); the count filled
fn fill_nearest(v: &mut [f32], w: usize, h: usize, max: usize) -> usize {
    let mut dist = vec![0usize; v.len()];
    let mut q: std::collections::VecDeque<usize> = (0..v.len()).filter(|&i| v[i].is_finite()).collect();
    if q.is_empty() {
        return 0;
    }
    let mut n = 0;
    while let Some(i) = q.pop_front() {
        if dist[i] >= max {
            continue;
        }
        let (x, y) = ((i % w) as i64, (i / w) as i64);
        for (dx, dy) in [(-1, -1), (0, -1), (1, -1), (-1, 0), (1, 0), (-1, 1), (0, 1), (1, 1)] {
            let (nx, ny) = (x + dx, y + dy);
            if nx < 0 || ny < 0 || nx >= w as i64 || ny >= h as i64 {
                continue;
            }
            let j = ny as usize * w + nx as usize;
            if !v[j].is_finite() {
                v[j] = v[i];
                dist[j] = dist[i] + 1;
                n += 1;
                q.push_back(j);
            }
        }
    }
    n
}

/// a colour image's three channels, in the order the image holds them (red, green, blue; or near
/// infrared, red, green in a colour-infrared image), as width, height and bands
pub fn colour(b: &[u8]) -> Result<(usize, usize, Vec<Vec<f32>>)> {
    let img = image::load_from_memory(b)?.to_rgb8();
    Ok((img.width() as usize, img.height() as usize, (0..3).map(|i| img.pixels().map(|px| px[i] as f32).collect()).collect()))
}

/// the raster over the place, or nothing where the service has no image here
pub fn fetch(m: &Manifest, proj: &Proj, half: f64, a: &Ask) -> Result<Got> {
    let (s, w, n, e) = proj.bbox(half);
    let (mw, ms) = merc(s, w);
    let (me, mn) = merc(n, e);
    // Mercator metres per ground metre here
    let k = 1.0 / proj.lat0.to_radians().cos();
    let res = a.pixel_m * k;
    let (pw, ph) = (((me - mw) / res).ceil() as usize, ((mn - ms) / res).ceil() as usize);
    let (cols, rows) = (pw.div_ceil(a.max_px), ph.div_ceil(a.max_px));
    let nb = if a.rgb { 3 } else { a.bands.len() };
    if a.rgb && a.bands.len() != nb {
        bail!("{}: a colour image has three bands, {} named", m.id, a.bands.len());
    }
    let mut data = vec![vec![f32::NAN; pw * ph]; nb];
    let cache = net::cache_root().join(&m.id);
    let mut hit = true;
    for (tpl, b0, bn) in &a.requests {
        for r in 0..rows {
            for c in 0..cols {
                let (x0, y0) = (c * a.max_px, r * a.max_px);
                let (cw, chh) = (a.max_px.min(pw - x0), a.max_px.min(ph - y0));
                // piece box: rows run from the north
                let (bx0, bx1) = (mw + x0 as f64 * res, mw + (x0 + cw) as f64 * res);
                let (by1, by0) = (mn - y0 as f64 * res, mn - (y0 + chh) as f64 * res);
                let ((south, west), (north, east)) = (from_merc(bx0, by0), from_merc(bx1, by1));
                let url = tpl.replace("{west}", &format!("{west:.7}")).replace("{south}", &format!("{south:.7}")).replace("{east}", &format!("{east:.7}")).replace("{north}", &format!("{north:.7}")).replace("{minx}", &format!("{bx0:.2}")).replace("{miny}", &format!("{by0:.2}")).replace("{maxx}", &format!("{bx1:.2}")).replace("{maxy}", &format!("{by1:.2}")).replace("{width}", &cw.to_string()).replace("{height}", &chh.to_string());
                let (b, h) = net::cached_bytes(&cache.join(net::hash8(&url)), || {
                    let b = net::get_opt_named(&url)?.with_context(|| format!("404 from {url}"))?;
                    if b.starts_with(b"<") || b.starts_with(b"{") {
                        bail!("{}: service answered {}", m.id, net::excerpt(&b));
                    }
                    Ok(b)
                })?;
                hit &= h;
                let (iw, ih, bands) = if a.rgb { colour(&b).with_context(|| format!("{url} is not an image"))? } else { super::image::decode(&b, *bn)? };
                if iw != cw || ih != chh {
                    bail!("{}: asked {cw}x{chh} px, got {iw}x{ih}", m.id);
                }
                for (bi, band) in bands.iter().enumerate() {
                    for j in 0..chh {
                        for i in 0..cw {
                            data[b0 + bi][(y0 + j) * pw + x0 + i] = band[j * cw + i];
                        }
                    }
                }
            }
        }
    }
    if let Some(nd) = a.nodata {
        for band in data.iter_mut() {
            for x in band.iter_mut() {
                if (*x as f64 - nd).abs() < 1e-6 {
                    *x = f32::NAN;
                }
            }
        }
    }
    let mut names = a.bands.clone();
    // no-data share as the service answered it, before any fill
    let white = map::defs::once(&D, "wms").blank_white_from;
    let empty = (0..pw * ph)
        .filter(|&i| match a.rgb {
            true => (0..3).all(|b| data[b][i] as f64 >= white) || (0..3).all(|b| data[b][i] <= 1.0),
            false => !data[0][i].is_finite(),
        })
        .count();
    if !a.fill_nearest.is_empty() && a.fill_max_m <= 0.0 {
        bail!("{}: fill_nearest needs fill_max_m", m.id);
    }
    let mut notes: Vec<String> = vec![format!("{cols}x{rows} piece(s)")];
    let mut filled: Vec<String> = vec![];
    for f in &a.fill_nearest {
        if let Some(i) = names.iter().position(|x| x == f) {
            let n = fill_nearest(&mut data[i], pw, ph, (a.fill_max_m / a.pixel_m) as usize);
            filled.push(format!("{f}: {n} px"));
        } else if a.difference.as_ref().is_none_or(|d| &d[0] != f) {
            bail!("{}: fill_nearest names band {f}, which it does not have", m.id);
        }
    }
    if let Some([name, x, y]) = &a.difference {
        let ia = names.iter().position(|b| b == x).with_context(|| format!("{}: no band {x}", m.id))?;
        let ib = names.iter().position(|b| b == y).with_context(|| format!("{}: no band {y}", m.id))?;
        let d: Vec<f32> = data[ia].iter().zip(&data[ib]).map(|(p, q)| p - q).collect();
        data.push(d);
        names.push(name.clone());
        if a.fill_nearest.contains(name) {
            let n = fill_nearest(data.last_mut().expect("pushed above"), pw, ph, (a.fill_max_m / a.pixel_m) as usize);
            filled.push(format!("{name}: {n} px"));
        }
    }
    if !filled.is_empty() {
        notes.push(format!("no-data filled from the nearest pixel with data: {}", filled.join(", ")));
    }
    if empty as f64 > a.max_nodata_share * (pw * ph) as f64 {
        return Ok(Got::Nothing(format!("{empty} of {} pixels have no data", pw * ph)));
    }
    let band_data: Vec<Band> = if let Some(leg) = &a.legend {
        let (cls, unread) = classes::decode(&m.id, leg, &data)?;
        notes.push(format!("{unread} of {} pixels match no legend entry", pw * ph));
        names = vec!["class".into()];
        vec![Band::F32(cls)]
    } else if a.rgb {
        data.into_iter().map(|v| Band::U8(v.into_iter().map(|x| x as u8).collect())).collect()
    } else {
        data.into_iter().map(Band::F32).collect()
    };
    Ok(Got::Raster(Raster { source: m.raster_name(), bands: names, w: pw, h: ph, data: band_data, merc: [mw, mn - ph as f64 * res, mw + pw as f64 * res, mn], proj: *proj, shift: P { x: 0.0, y: 0.0 } }, hit, notes.join("; ")))
}

#[cfg(test)]
mod tests {
    /// a colour-infrared tile recorded from the Bavarian DOP20 CIR WMS over the Englischer Garten
    /// (48 px, JPEG): read as the manifest names its channels (nir, red, green), the park's trees
    /// and lawns have more near infrared than red, as vegetation does, over most of the tile
    #[test]
    fn colour_infrared_tile() {
        let b = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/cir_bavaria_munich.jpg")).unwrap();
        let (w, h, bands) = super::colour(&b).unwrap();
        assert_eq!((w, h, bands.len()), (48, 48, 3));
        let names = ["nir", "red", "green"];
        let (nir, red) = (&bands[names.iter().position(|n| *n == "nir").unwrap()], &bands[names.iter().position(|n| *n == "red").unwrap()]);
        let green = nir.iter().zip(red).filter(|(n, r)| *n > *r).count();
        assert!(green * 2 > w * h, "{green} of {} pixels with more near infrared than red", w * h);
    }

    /// holes take the nearest value; a band with no data at all stays empty
    #[test]
    fn holes_take_the_nearest_value() {
        let n = f32::NAN;
        let mut v = vec![1.0, n, n, n, n, 5.0];
        assert_eq!(super::fill_nearest(&mut v, 3, 2, 9), 4);
        assert_eq!(v, vec![1.0, 1.0, 5.0, 1.0, 1.0, 5.0]);
        let mut e = vec![n; 4];
        assert_eq!(super::fill_nearest(&mut e, 2, 2, 9), 0);
        // only within the distance: one pixel from the data
        let mut r = vec![1.0, n, n, n];
        assert_eq!(super::fill_nearest(&mut r, 4, 1, 1), 1);
        assert!(r[1] == 1.0 && r[2].is_nan());
    }
}
