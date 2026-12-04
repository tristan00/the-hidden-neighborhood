use crate::build::Projection;
use crate::lidar::{self, class, Cloud, Point};
use crate::net::HttpClient;

const TERRARIUM_ZOOM: u32 = 14;

pub fn fetch(http: &HttpClient, proj: &Projection) -> Result<Cloud, String> {
    fetch_terrarium(http, proj).or_else(|e1| {
        fetch_copernicus(http, proj).map_err(|e2| format!("Terrarium: {e1}; Copernicus GLO-30: {e2}"))
    })
}

fn decode_terrarium_png(bytes: &[u8]) -> Result<(usize, usize, Vec<f32>), String> {
    let (w, h, ch, buf) = crate::util::decode_png(bytes).map_err(|e| format!("Terrarium {e}"))?;
    if ch < 3 {
        return Err("Terrarium: expected RGB PNG".into());
    }
    let mut out = Vec::with_capacity(w * h);
    for px in buf.chunks_exact(ch) {
        let z = (px[0] as f32 * 256.0 + px[1] as f32 + px[2] as f32 / 256.0) - 32768.0;
        out.push(if (-500.0..=9000.0).contains(&z) { z } else { f32::NAN });
    }
    Ok((w, h, out))
}

fn sample_grid(proj: &Projection, unit: &str, year: u32, sample: impl Fn(f64, f64) -> f32) -> Result<Cloud, String> {
    let step = 2.0f64;
    let count = (proj.size / step).ceil() as usize + 1;
    let mut points = Vec::with_capacity(count * count);
    for gy in 0..count {
        let y = (gy as f64 * step).min(proj.size);
        for gx in 0..count {
            let x = (gx as f64 * step).min(proj.size);
            let (lat, lon) = proj.unproject(x, y);
            let z = sample(lat, lon);
            if z.is_finite() && (-500.0..=9000.0).contains(&z) {
                points.push(Point { x: x as f32, y: y as f32, z, class: class::GROUND, ret: 1, nret: 1 });
            }
        }
    }
    if points.len() * 2 < count * count {
        return Err(format!("{unit}: sparse elevation samples"));
    }
    let raw = points.len() as u64;
    Ok(Cloud { points, size: proj.size, work_unit: unit.into(), year, date: String::new(), raw_points: raw, raster: true })
}

fn fetch_terrarium(http: &HttpClient, proj: &Projection) -> Result<Cloud, String> {
    let (s, w, n, e) = lidar::buffered(proj.bbox(), lidar::BUFFER_M);
    let (x0, y0) = crate::tiles::world_px(n, w, TERRARIUM_ZOOM);
    let (x1, y1) = crate::tiles::world_px(s, e, TERRARIUM_ZOOM);
    let (tx0, ty0) = (((x0 - 1.0) / 256.0).floor().max(0.0) as u32, ((y0 - 1.0) / 256.0).floor().max(0.0) as u32);
    let (tx1, ty1) = (((x1 + 1.0) / 256.0).floor().max(0.0) as u32, ((y1 + 1.0) / 256.0).floor().max(0.0) as u32);
    let (nx, ny) = ((tx1 - tx0 + 1) as usize, (ty1 - ty0 + 1) as usize);
    if nx > 8 || ny > 8 {
        return Err("Terrarium: too many tiles".into());
    }
    let (mw, mh) = (nx * 256, ny * 256);
    let mut mosaic = vec![f32::NAN; mw * mh];
    let mut ok_tiles = 0usize;
    for j in 0..ny {
        for i in 0..nx {
            let (tx, ty) = (tx0 + i as u32, ty0 + j as u32);
            let url = format!("https://s3.amazonaws.com/elevation-tiles-prod/terrarium/{TERRARIUM_ZOOM}/{tx}/{ty}.png");
            if let Ok((256, 256, vals)) = http.get_retry(&url, 30, 2).and_then(|bytes| decode_terrarium_png(&bytes)) {
                for r in 0..256 {
                    let dst = (j * 256 + r) * mw + i * 256;
                    mosaic[dst..dst + 256].copy_from_slice(&vals[r * 256..(r + 1) * 256]);
                }
                ok_tiles += 1;
            }
        }
    }
    if ok_tiles == 0 {
        return Err("Terrarium: no tiles fetched".into());
    }
    let (ox, oy) = (tx0 as f64 * 256.0, ty0 as f64 * 256.0);
    sample_grid(proj, "AWS_Terrarium_DEM", 2020, |lat, lon| {
        let (wx, wy) = crate::tiles::world_px(lat, lon, TERRARIUM_ZOOM);
        crate::raster::sample_f32(&mosaic, mw, mh, (wx - ox - 0.5) as f32, (wy - oy - 0.5) as f32)
    })
}

fn fetch_copernicus(http: &HttpClient, proj: &Projection) -> Result<Cloud, String> {
    let (lat, lon) = proj.unproject(proj.size * 0.5, proj.size * 0.5);
    let (la, lo) = (lat.floor() as i32, lon.floor() as i32);
    let (ns, ew) = (if la >= 0 { 'N' } else { 'S' }, if lo >= 0 { 'E' } else { 'W' });
    let name = format!("Copernicus_DSM_COG_10_{ns}{:02}_00_{ew}{:03}_00_DEM", la.abs(), lo.abs());
    let url = format!("https://copernicus-dem-30m.s3.amazonaws.com/{name}/{name}.tif");
    let cog = crate::cog::Cog::open(http, &url)?;
    let (s, w, n, e) = lidar::buffered(proj.bbox(), lidar::BUFFER_M);
    let (c0, r0, ww, wh) = cog.window_bounds(w, n, e, s);
    let win = cog.read_window_f32(http, c0, r0, ww, wh)?;
    sample_grid(proj, "Copernicus_GLO30_DEM", 2021, |la_p, lo_p| {
        let (px, py) = cog.pixel_of(lo_p, la_p);
        crate::raster::sample_f32(&win, ww, wh, (px - c0 as f64 - 0.5) as f32, (py - r0 as f64 - 0.5) as f32)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terrarium_rgb_decodes_elevation_metres() {
        let mut buf = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut buf, 1, 1);
            enc.set_color(png::ColorType::Rgb);
            enc.set_depth(png::BitDepth::Eight);
            let mut w = enc.write_header().unwrap();
            w.write_image_data(&[128, 100, 128]).unwrap();
        }
        let (w, h, v) = decode_terrarium_png(&buf).unwrap();
        assert_eq!((w, h), (1, 1));
        assert!((v[0] - 100.5).abs() < 1e-3, "{}", v[0]);
    }
}
