//! Images over a Web Mercator box from a fixed request template: OGC WMS GetMap (EPSG:3857), or
//! a WCS or image service that takes a 3857 box. Orthophotos (RGB, PNG/JPEG) and elevation or
//! height models (one band, TIFF). Large squares are asked for in pieces of at most `max_px`.

use super::Got;
use map::gx::P;
use crate::manifest::Manifest;
use crate::net;
use map::proj::{merc, Proj};
use map::raster::{Band, Raster};
use anyhow::{bail, Context, Result};
use serde::Deserialize;

/// how answers are read (`defs/wms.toml`)
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    /// an rgb pixel at or above this in all three 8-bit bands is the blank white a service paints
    /// where it has no image
    blank_white_from: f64,
}

static D: std::sync::OnceLock<Def> = std::sync::OnceLock::new();

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    /// one image: {minx} {miny} {maxx} {maxy} (EPSG:3857 metres), {width} {height} (px)
    #[serde(default)]
    url: String,
    /// or one single-band TIFF request per band, in the order of `bands` (elevation services
    /// publish the surface and the terrain as separate coverages)
    #[serde(default)]
    urls: Vec<String>,
    /// a band computed as the difference of two others: [name, a, b] gives name = a - b
    /// (height above ground = surface - terrain)
    #[serde(default)]
    difference: Option<[String; 3]>,
    /// "rgb" (PNG/JPEG, three 8-bit bands) or "tiff" (as many float bands as `bands` names)
    format: String,
    bands: Vec<String>,
    /// ground metres per pixel asked for (the source's own resolution)
    pixel_m: f64,
    /// largest piece (px a side) asked for at once (the service's limit)
    max_px: usize,
    /// a pixel equal to this is no data (tiff)
    #[serde(default)]
    nodata: Option<f64>,
    /// more no-data (tiff) or pure white/black (rgb) than this share: no coverage here
    max_nodata_share: f64,
    /// bands whose no-data pixels take the value of the nearest pixel with data (tiff): a terrain
    /// model has no ground under buildings and water, which the lidar rasters fill from the nearest
    /// ground cell too (tools/ept_raster.py); an input band is filled before `difference`, the
    /// difference's own band after it. The count filled is in the ledger note.
    #[serde(default)]
    fill_nearest: Vec<String>,
    /// ... only within this distance (m) of a pixel with data: holes under buildings and water
    /// are filled, a service's edge inside the square is not extended
    #[serde(default)]
    fill_max_m: f64,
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

pub fn fetch(m: &Manifest, proj: &Proj, half: f64) -> Result<Got> {
    let p: Params = serde_json::from_value(m.params.clone()).with_context(|| format!("{} params", m.id))?;
    let (s, w, n, e) = proj.bbox(half);
    let (mw, ms) = merc(s, w);
    let (me, mn) = merc(n, e);
    // Mercator metres per ground metre here
    let k = 1.0 / proj.lat0.to_radians().cos();
    let res = p.pixel_m * k;
    let (pw, ph) = (((me - mw) / res).ceil() as usize, ((mn - ms) / res).ceil() as usize);
    let (cols, rows) = (pw.div_ceil(p.max_px), ph.div_ceil(p.max_px));
    let nb = if p.format == "rgb" { 3 } else { p.bands.len() };
    // (template, first band it fills, bands it holds)
    let requests: Vec<(String, usize, usize)> = if p.urls.is_empty() { vec![(p.url.clone(), 0, nb)] } else { p.urls.iter().enumerate().map(|(i, u)| (u.clone(), i, 1)).collect() };
    if !p.urls.is_empty() && p.urls.len() != p.bands.len() {
        bail!("{}: {} urls for {} bands", m.id, p.urls.len(), p.bands.len());
    }
    if p.format != "rgb" && p.format != "tiff" {
        bail!("{}: format must be rgb or tiff, not {}", m.id, p.format);
    }
    let mut data = vec![vec![f32::NAN; pw * ph]; nb];
    let cache = net::cache_root().join(&m.id);
    let mut hit = true;
    for (tpl, b0, bn) in &requests {
    for r in 0..rows {
        for c in 0..cols {
            let (x0, y0) = (c * p.max_px, r * p.max_px);
            let (cw, chh) = (p.max_px.min(pw - x0), p.max_px.min(ph - y0));
            // piece box: rows run from the north
            let (bx0, bx1) = (mw + x0 as f64 * res, mw + (x0 + cw) as f64 * res);
            let (by1, by0) = (mn - y0 as f64 * res, mn - (y0 + chh) as f64 * res);
            let url = tpl.replace("{minx}", &format!("{bx0:.2}")).replace("{miny}", &format!("{by0:.2}")).replace("{maxx}", &format!("{bx1:.2}")).replace("{maxy}", &format!("{by1:.2}")).replace("{width}", &cw.to_string()).replace("{height}", &chh.to_string());
            let (b, h) = net::cached_bytes(&cache.join(net::hash8(&url)), || {
                let b = net::get_opt_named(&url)?.with_context(|| format!("404 from {url}"))?;
                if b.starts_with(b"<") || b.starts_with(b"{") {
                    bail!("{}: service answered {}", m.id, net::excerpt(&b));
                }
                Ok(b)
            })?;
            hit &= h;
            let bands: Vec<Vec<f32>> = if p.format == "rgb" {
                let img = image::load_from_memory(&b).with_context(|| format!("{url} is not an image"))?.to_rgb8();
                if img.width() as usize != cw || img.height() as usize != chh {
                    bail!("{}: asked {cw}x{chh} px, got {}x{}", m.id, img.width(), img.height());
                }
                (0..3).map(|i| img.pixels().map(|px| px[i] as f32).collect()).collect()
            } else {
                let (iw, ih, d) = super::image::decode(&b, *bn)?;
                if iw != cw || ih != chh {
                    bail!("{}: asked {cw}x{chh} px, got {iw}x{ih}", m.id);
                }
                d
            };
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
    if let Some(nd) = p.nodata {
        for band in data.iter_mut() {
            for x in band.iter_mut() {
                if (*x as f64 - nd).abs() < 1e-6 {
                    *x = f32::NAN;
                }
            }
        }
    }
    let mut names = if p.format == "rgb" { vec!["red".to_string(), "green".into(), "blue".into()] } else { p.bands.clone() };
    // no-data share as the service answered it, before any fill
    let white = map::defs::once(&D, "wms").blank_white_from;
    let empty = (0..pw * ph)
        .filter(|&i| match p.format.as_str() {
            "rgb" => (0..3).all(|b| data[b][i] as f64 >= white) || (0..3).all(|b| data[b][i] <= 1.0),
            _ => !data[0][i].is_finite(),
        })
        .count();
    if !p.fill_nearest.is_empty() && p.fill_max_m <= 0.0 {
        bail!("{}: fill_nearest needs fill_max_m", m.id);
    }
    let mut filled: Vec<String> = vec![];
    for f in &p.fill_nearest {
        if let Some(i) = names.iter().position(|x| x == f) {
            let n = fill_nearest(&mut data[i], pw, ph, (p.fill_max_m / p.pixel_m) as usize);
            filled.push(format!("{f}: {n} px"));
        } else if p.difference.as_ref().is_none_or(|d| &d[0] != f) {
            bail!("{}: fill_nearest names band {f}, which it does not have", m.id);
        }
    }
    if let Some([name, a, b]) = &p.difference {
        let ia = names.iter().position(|x| x == a).with_context(|| format!("{}: no band {a}", m.id))?;
        let ib = names.iter().position(|x| x == b).with_context(|| format!("{}: no band {b}", m.id))?;
        let d: Vec<f32> = data[ia].iter().zip(&data[ib]).map(|(x, y)| x - y).collect();
        data.push(d);
        names.push(name.clone());
        if p.fill_nearest.contains(name) {
            let n = fill_nearest(data.last_mut().expect("pushed above"), pw, ph, (p.fill_max_m / p.pixel_m) as usize);
            filled.push(format!("{name}: {n} px"));
        }
    }
    if empty as f64 > p.max_nodata_share * (pw * ph) as f64 {
        return Ok(Got::Nothing(format!("{empty} of {} pixels have no data", pw * ph)));
    }
    let band_data: Vec<Band> = if p.format == "rgb" { data.into_iter().map(|v| Band::U8(v.into_iter().map(|x| x as u8).collect())).collect() } else { data.into_iter().map(Band::F32).collect() };
    let (rw, rh) = (pw, ph);
    Ok(Got::Raster(Raster { source: m.raster_name(), bands: names, w: rw, h: rh, data: band_data, merc: [mw, mn - ph as f64 * res, mw + pw as f64 * res, mn], proj: *proj, shift: P { x: 0.0, y: 0.0 } }, hit, format!("{cols}x{rows} piece(s){}", if filled.is_empty() { String::new() } else { format!("; no-data filled from the nearest pixel with data: {}", filled.join(", ")) })))
}

#[cfg(test)]
mod tests {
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
