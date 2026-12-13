//! Ground elevation: the height raster's ground band (lidar's ground returns) averaged over each
//! node's cell of a grid over the map square, kept relative to its median. Where no raster has the band,
//! the map has no terrain (flat) and the ledger says so.

use crate::core::gx::P;
use crate::core::map::Terrain;
use crate::core::world::World;
use anyhow::{bail, Result};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    raster: String,
    band: String,
    /// node spacing (m)
    cell: f64,
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("terrain")?;
    let Some(r) = w.raster(&d.raster) else {
        w.ledger.gap("terrain", format!("no {} raster: the map is flat", d.raster));
        return Ok(());
    };
    let Some(b) = r.band(&d.band) else { bail!("terrain: raster {} has no band {}", d.raster, d.band) };
    let n = (2.0 * w.half / d.cell).round() as usize + 1;
    let x0 = -w.half;
    let mut z = Vec::with_capacity(n * n);
    let mut missing = 0;
    // the raster's pixels within half a cell of a node, each way
    let k = ((d.cell / 2.0) / r.pixel_m()).floor().max(0.0) as i64;
    let px = r.pixel_m();
    for j in 0..n {
        for i in 0..n {
            let (x, y) = (x0 + i as f64 * d.cell, x0 + j as f64 * d.cell);
            let vals: Vec<f64> = (-k..=k)
                .flat_map(|a| (-k..=k).map(move |c| (a, c)))
                .filter_map(|(a, c)| r.at(b, P { x: x + a as f64 * px, y: y + c as f64 * px }).filter(|v| v.is_finite()).map(|v| v as f64))
                .collect();
            missing += vals.is_empty() as usize;
            z.push(if vals.is_empty() { f32::NAN } else { (vals.iter().sum::<f64>() / vals.len() as f64) as f32 });
        }
    }
    if missing > 0 {
        bail!("terrain: {missing} of {} nodes fall outside the {} raster", n * n, d.raster);
    }
    let mut sorted = z.clone();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let datum = sorted[sorted.len() / 2] as f64;
    let z: Vec<f32> = z.iter().map(|v| (*v as f64 - datum) as f32).collect();
    w.ledger.param("terrain.datum", serde_json::json!(datum), true, n * n);
    w.ledger.param("terrain.relief", serde_json::json!([sorted[0], sorted[sorted.len() - 1]]), true, n * n);
    w.map.terrain = Some(Terrain { cell: d.cell, x0, y0: x0, nx: n, ny: n, datum, z });
    Ok(())
}
