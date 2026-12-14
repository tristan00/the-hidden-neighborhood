//! Ground elevation: the bare-earth band of the first raster present of an ordered list (finest
//! first: lidar ground returns, then a global coarse DEM), sampled at the nodes of a grid over the map
//! square and kept relative to its median. A raster as fine as the grid is averaged over each node's
//! cell; a coarser one is smooth and is read bilinearly. Where no listed raster is present, the map
//! has no terrain (flat) and the ledger says so; the ledger records which raster was used. Nodes the
//! raster does not cover (a missing tile) take the mean of their measured neighbours, ring by ring
//! inwards, and are listed in the terrain's `filled`; a raster covering no node fails the build.

use map::gx::P;
use map::schema::Terrain;
use map::raster::Raster;
use observe::world::World;
use anyhow::{bail, Result};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Src {
    raster: String,
    band: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    /// rasters to take the terrain from, finest first; the first present is used
    sources: Vec<Src>,
    /// node spacing (m)
    cell: f64,
}

/// the band's mean over the pixels within half a cell of a point, each way
pub fn boxed(r: &Raster, b: usize, p: P, cell: f64) -> Option<f64> {
    let px = r.pixel_m();
    let k = ((cell / 2.0) / px).floor().max(0.0) as i64;
    let vals: Vec<f64> = (-k..=k)
        .flat_map(|a| (-k..=k).map(move |c| (a, c)))
        .filter_map(|(a, c)| r.at(b, P { x: p.x + a as f64 * px, y: p.y + c as f64 * px }).filter(|v| v.is_finite()).map(|v| v as f64))
        .collect();
    (!vals.is_empty()).then(|| vals.iter().sum::<f64>() / vals.len() as f64)
}

/// the band interpolated bilinearly between the four pixel centres around a point
pub fn bilinear(r: &Raster, b: usize, p: P) -> Option<f64> {
    let (fx, fy) = r.px(p);
    // pixel centres sit at half-integer positions
    let (gx, gy) = (fx - 0.5, fy - 0.5);
    let (x0, y0) = (gx.floor(), gy.floor());
    if x0 < 0.0 || y0 < 0.0 || x0 as usize + 1 >= r.w || y0 as usize + 1 >= r.h {
        return None;
    }
    let (u, v) = (gx - x0, gy - y0);
    let (i, j) = (x0 as usize, y0 as usize);
    let g = |x: usize, y: usize| r.get(b, x, y) as f64;
    let z = g(i, j) * (1.0 - u) * (1.0 - v) + g(i + 1, j) * u * (1.0 - v) + g(i, j + 1) * (1.0 - u) * v + g(i + 1, j + 1) * u * v;
    z.is_finite().then_some(z)
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("terrain")?;
    let Some((src, r)) = d.sources.iter().find_map(|s| w.raster(&s.raster).map(|r| (s, r))) else {
        let names: Vec<&str> = d.sources.iter().map(|s| s.raster.as_str()).collect();
        w.ledger.gap("terrain", format!("none of the rasters {names:?} here: the map is flat"));
        return Ok(());
    };
    let Some(b) = r.band(&src.band) else { bail!("terrain: raster {} has no band {}", src.raster, src.band) };
    let n = (2.0 * w.half / d.cell).round() as usize + 1;
    let x0 = -w.half;
    let px = r.pixel_m();
    // pixels larger than the cell: the raster is coarser than the grid and is interpolated
    let smooth = px > d.cell;
    let mut z = Vec::with_capacity(n * n);
    let mut missing = 0;
    for j in 0..n {
        for i in 0..n {
            let p = P { x: x0 + i as f64 * d.cell, y: x0 + j as f64 * d.cell };
            let v = if smooth { bilinear(r, b, p) } else { boxed(r, b, p, d.cell) };
            missing += v.is_none() as usize;
            z.push(v.map_or(f32::NAN, |v| v as f32));
        }
    }
    if missing == n * n {
        bail!("terrain: the {} raster covers no node of the map", src.raster);
    }
    let filled = fill(&mut z, n, n);
    if !filled.is_empty() {
        w.ledger.infer(&format!("terrain nodes the {} raster does not cover, filled from their measured neighbours", src.raster), filled.len());
    }
    let mut sorted: Vec<f32> = z.iter().enumerate().filter(|(k, _)| filled.binary_search(&(*k as u32)).is_err()).map(|(_, v)| *v).collect();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let datum = sorted[sorted.len() / 2] as f64;
    let z: Vec<f32> = z.iter().map(|v| (*v as f64 - datum) as f32).collect();
    w.ledger.param("terrain.raster", serde_json::json!(format!("{}/{}", src.raster, src.band)), true, n * n);
    w.ledger.param("terrain.pixel_m", serde_json::json!(px), true, n * n);
    w.ledger.param("terrain.sampling", serde_json::json!(if smooth { "bilinear" } else { "cell mean" }), true, n * n);
    w.ledger.param("terrain.datum", serde_json::json!(datum), true, n * n);
    w.ledger.param("terrain.relief", serde_json::json!([sorted[0], sorted[sorted.len() - 1]]), true, n * n);
    w.map.terrain = Some(Terrain { cell: d.cell, x0, y0: x0, nx: n, ny: n, datum, z, filled });
    Ok(())
}

/// fill NaN nodes of a grid with the mean of their finite 8-neighbours, repeatedly (the measured
/// edge moves inwards a ring at a time); returns the filled indices, sorted
pub fn fill(z: &mut [f32], nx: usize, ny: usize) -> Vec<u32> {
    let mut filled = vec![];
    loop {
        let todo: Vec<(usize, f32)> = (0..nx * ny)
            .filter(|k| z[*k].is_nan())
            .filter_map(|k| {
                let (i, j) = ((k % nx) as i64, (k / nx) as i64);
                let mut v = vec![];
                for dj in -1..=1i64 {
                    for di in -1..=1i64 {
                        let (a, b) = (i + di, j + dj);
                        if a >= 0 && b >= 0 && (a as usize) < nx && (b as usize) < ny {
                            let x = z[b as usize * nx + a as usize];
                            if x.is_finite() {
                                v.push(x);
                            }
                        }
                    }
                }
                (!v.is_empty()).then(|| (k, v.iter().sum::<f32>() / v.len() as f32))
            })
            .collect();
        if todo.is_empty() {
            break;
        }
        for (k, v) in todo {
            z[k] = v;
            filled.push(k as u32);
        }
    }
    filled.sort();
    filled
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::proj::{merc, Proj};
    use map::raster::Band;

    #[test]
    fn holes_fill_from_neighbours() {
        let mut z = vec![1.0, 1.0, 1.0, 1.0, f32::NAN, 1.0, 3.0, 3.0, f32::NAN];
        let f = fill(&mut z, 3, 3);
        assert_eq!(f, vec![4, 8]);
        assert!(z.iter().all(|v| v.is_finite()));
        assert!((z[8] - 2.0).abs() < 1e-6, "the mean of its measured neighbours");
    }

    #[test]
    fn bilinear_follows_a_plane() {
        map::defs::init(&map::defs::test_root());
        let proj = Proj::new(47.0, 8.0);
        let (s, w, n, e) = proj.bbox(100.0);
        let (mw, ms) = merc(s, w);
        let (me, mn) = merc(n, e);
        // a ramp rising one unit per pixel eastward
        let (nw, nh) = (8usize, 8usize);
        let d: Vec<f32> = (0..nw * nh).map(|i| (i % nw) as f32).collect();
        let r = Raster { source: "t".into(), bands: vec!["dtm".into()], w: nw, h: nh, data: vec![Band::F32(d)], merc: [mw, ms, me, mn], proj, shift: P { x: 0.0, y: 0.0 } };
        let p = P { x: 3.0, y: -7.0 };
        let (fx, _) = r.px(p);
        let z = bilinear(&r, 0, p).unwrap();
        assert!((z - (fx - 0.5)).abs() < 1e-4, "between pixel centres the ramp is linear: {z} vs {}", fx - 0.5);
        assert!(bilinear(&r, 0, P { x: -99.9, y: 0.0 }).is_none(), "no pixel centre west of the first one");
    }
}
