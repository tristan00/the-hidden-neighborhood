use map::area::ObservedTerrain;
use map::gx::P;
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
    sources: Vec<Src>,
    cell: f64,
}

pub fn boxed(r: &Raster, b: usize, p: P, cell: f64) -> Option<f64> {
    let px = r.pixel_m();
    let k = ((cell / 2.0) / px).floor().max(0.0) as i64;
    let vals: Vec<f64> = (-k..=k)
        .flat_map(|a| (-k..=k).map(move |c| (a, c)))
        .filter_map(|(a, c)| r.at(b, P { x: p.x + a as f64 * px, y: p.y + c as f64 * px }).filter(|v| v.is_finite()).map(|v| v as f64))
        .collect();
    (!vals.is_empty()).then(|| vals.iter().sum::<f64>() / vals.len() as f64)
}

pub fn bilinear(r: &Raster, b: usize, p: P) -> Option<f64> {
    let (fx, fy) = r.px(p);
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
    let smooth = px > d.cell;
    let mut raw = Vec::with_capacity(n * n);
    let mut sorted = Vec::with_capacity(n * n);
    for j in 0..n {
        for i in 0..n {
            let p = P { x: x0 + i as f64 * d.cell, y: x0 + j as f64 * d.cell };
            let v = if smooth { bilinear(r, b, p) } else { boxed(r, b, p, d.cell) }.filter(|x| x.is_finite());
            if let Some(x) = v {
                sorted.push(x as f32);
            }
            raw.push(v);
        }
    }
    if sorted.is_empty() {
        bail!("terrain: the {} raster covers no node of the map", src.raster);
    }
    sorted.sort_by(|a, b| a.total_cmp(b));
    let datum = sorted[sorted.len() / 2] as f64;
    let missing = n * n - sorted.len();
    let z: Vec<Option<f32>> = raw.into_iter().map(|v| v.map(|x| (x - datum) as f32)).collect();
    let source = format!("{}/{}", src.raster, src.band);
    w.ledger.observe(&format!("terrain nodes measured from {}", src.raster), sorted.len());
    if missing > 0 {
        w.ledger.gap("terrain nodes", format!("{missing} of {} nodes outside {} (left None)", n * n, src.raster));
    }
    w.ledger.param("terrain.raster", serde_json::json!(source), true, n * n);
    w.ledger.param("terrain.pixel_m", serde_json::json!(px), true, n * n);
    w.ledger.param("terrain.sampling", serde_json::json!(if smooth { "bilinear" } else { "cell mean" }), true, n * n);
    w.ledger.param("terrain.datum", serde_json::json!(datum), true, n * n);
    w.ledger.param("terrain.relief", serde_json::json!([sorted[0], sorted[sorted.len() - 1]]), true, n * n);
    w.area.terrain = Some(ObservedTerrain { cell: d.cell, x0, y0: x0, nx: n, ny: n, datum, z, source });
    Ok(())
}
