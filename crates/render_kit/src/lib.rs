//! The geometry every drawn thing is made of, with no engine in it: a builder of flat-shaded
//! triangles (quads, boxes, a ring extruded to a height, polygons with holes, solids of
//! revolution, profiles and lofts along a line, tubes and plates in any direction), set on the
//! ground or lifted whole; things drawn from a part table with text plates (`parts`); and the output
//! every area crate returns: a list of [`Piece`]s, each a mesh and the key of its material in the
//! material table (defs/render/materials.toml). Coordinates are the map's: metres, x east, y north,
//! z up.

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
/// an sRGB colour, 0-255 a channel
pub type Rgb = [u8; 3];

/// what a face is drawn with: a material from the material table and a colour per vertex, and the
/// weathering it shows: `wear` 0-1 (none to the most the material table draws) and `foot`, the
/// height (m) of the foot of the wall it is on, from which rising damp and grime are measured
#[derive(Clone, Debug, PartialEq)]
pub struct Paint {
    pub material: String,
    pub colour: Rgb,
    pub wear: f32,
    pub foot: f32,
    /// the grain of a level face (floorboards, paving courses): the unit direction its texture's
    /// u runs along, carried in the vertices' surface coordinates; None: the world's x axis
    pub grain: Option<[f64; 2]>,
}

impl Paint {
    pub fn new(material: &str, colour: Rgb) -> Paint {
        Paint { material: material.to_string(), colour, wear: 0.0, foot: 0.0, grain: None }
    }

    /// the same paint with its texture's grain along `dir` on level faces (VIS-102)
    pub fn along(&self, dir: [f64; 2]) -> Paint {
        let l = (dir[0] * dir[0] + dir[1] * dir[1]).sqrt();
        Paint { grain: (l > 0.0).then(|| [dir[0] / l, dir[1] / l]), ..self.clone() }
    }

    /// the same paint weathered by `wear` over a wall whose foot stands at `foot`
    pub fn worn(&self, wear: f64, foot: f64) -> Paint {
        Paint { wear: wear as f32, foot: foot as f32, ..self.clone() }
    }
}

/// one mesh drawn with one material
#[derive(Clone, Debug, Default)]
pub struct Piece {
    pub mesh: Mesh,
    /// a key into the material table
    pub material: String,
}

/// a colour scaled channel by channel (in sRGB, as the colours are written), e.g. darkened
pub fn scale(c: Rgb, k: f64) -> Rgb {
    c.map(|v| (v as f64 * k) as u8)
}
