//! The material sheet: every row of the material table on a wall panel facing south and a ground
//! patch in front of it, in a grid, lit by the map's sun at the render time; and the camera that
//! frames it. For reviewing the textures (defs/render/materials.toml [sheet]); not a map.

use crate::camera::Cam;
use crate::material::MaterialsDef;
use render_kit::{Builder, Paint, Piece};
use serde::Deserialize;

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct SheetDef {
    pub colour: [u8; 3],
    pub panel: [f64; 2],
    pub patch: f64,
    pub spacing: [f64; 2],
    pub pitch: f64,
}

/// columns of the grid: the square root of the rows, rounded up
fn columns(n: usize) -> usize {
    (n as f64).sqrt().ceil().max(1.0) as usize
}

/// a panel and a patch per material row, row by row northward
pub fn pieces(m: &MaterialsDef, s: &SheetDef) -> Vec<Piece> {
    let mut b = Builder::new(None);
    let cols = columns(m.material.len());
    for (k, key) in m.material.keys().enumerate() {
        let (x, y) = ((k % cols) as f64 * s.spacing[0], (k / cols) as f64 * s.spacing[1]);
        let p = Paint::new(key, s.colour);
        let [w, h] = s.panel;
        b.quad([x, y, 0.0], [x + w, y, 0.0], [x + w, y, h], [x, y, h], &p);
        b.quad([x, y - s.patch, 0.0], [x + w, y - s.patch, 0.0], [x + w, y, 0.0], [x, y, 0.0], &p);
    }
    b.finish()
}

/// a camera south of the grid, looking north and down at the sheet's pitch at its centre, far
/// enough back for a vertical field of view `fov` to hold the grid's larger side
pub fn camera(m: &MaterialsDef, s: &SheetDef, fov: f64, eye: f64) -> Cam {
    let cols = columns(m.material.len());
    let rows = m.material.len().div_ceil(cols);
    let (width, depth) = (cols as f64 * s.spacing[0], rows as f64 * s.spacing[1] + s.patch);
    let reach = depth.max(width) * 0.5 / (fov.to_radians() * 0.5).tan();
    let down = (-s.pitch).to_radians();
    let mut c = Cam::at(width * 0.5, depth * 0.5 - s.patch - reach * down.cos(), 0.0, s.pitch, reach * down.sin());
    c.z = c.z.max(eye);
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_row_gets_a_panel() {
        map::defs::init(&map::defs::test_root());
        let m: MaterialsDef = map::defs::load("render/materials").unwrap();
        let s = m.sheet.clone();
        let p = pieces(&m, &s);
        assert_eq!(p.len(), m.material.len());
        assert!(p.iter().all(|x| x.mesh.triangles() == 4));
        let c = camera(&m, &s, 70.0, 1.6);
        assert!(c.y < 0.0 && c.z > 1.6 && c.pitch < 0.0);
    }
}
