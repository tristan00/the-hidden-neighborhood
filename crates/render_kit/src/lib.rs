mod builder;
pub mod expr;
mod ground;
mod mesh;
pub mod parts;
pub mod plane;
pub mod solid;
pub mod text;

pub use builder::Builder;
pub use ground::Grid;
pub use mesh::Mesh;

pub type Pt = [f64; 2];
pub type P3 = [f64; 3];
pub type Rgb = [u8; 3];

#[derive(Clone, Debug, PartialEq)]
pub struct Paint {
    pub material: String,
    pub colour: Rgb,
    pub wear: f32,
    pub foot: f32,
    pub grain: Option<[f64; 2]>,
}

impl Paint {
    pub fn new(material: &str, colour: Rgb) -> Paint {
        Paint { material: material.to_string(), colour, wear: 0.0, foot: 0.0, grain: None }
    }

    pub fn along(&self, dir: [f64; 2]) -> Paint {
        let l = (dir[0] * dir[0] + dir[1] * dir[1]).sqrt();
        Paint { grain: (l > 0.0).then(|| [dir[0] / l, dir[1] / l]), ..self.clone() }
    }

    pub fn worn(&self, wear: f64, foot: f64) -> Paint {
        Paint { wear: wear as f32, foot: foot as f32, ..self.clone() }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Piece {
    pub mesh: Mesh,
    pub material: String,
}

pub fn scale(c: Rgb, k: f64) -> Rgb {
    c.map(|v| (v as f64 * k) as u8)
}
