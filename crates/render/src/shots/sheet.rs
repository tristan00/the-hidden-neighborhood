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

fn columns(n: usize) -> usize {
    (n as f64).sqrt().ceil().max(1.0) as usize
}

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
