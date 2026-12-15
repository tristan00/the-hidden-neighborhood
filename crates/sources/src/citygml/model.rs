use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Roof,
    Wall,
    Ground,
    Other,
}

impl Kind {
    pub fn of(name: &str) -> Kind {
        match name {
            "RoofSurface" => Kind::Roof,
            "WallSurface" => Kind::Wall,
            "GroundSurface" => Kind::Ground,
            _ => Kind::Other,
        }
    }
}

pub type Ring = Vec<[f64; 3]>;

#[derive(Clone, Debug)]
pub struct Surface {
    pub kind: Kind,
    pub id: Option<String>,
    pub polys: Vec<Vec<Ring>>,
}

#[derive(Clone, Debug)]
pub struct Model {
    pub id: String,
    pub object: String,
    pub parent: Option<String>,
    pub fields: BTreeMap<String, Value>,
    pub surfaces: Vec<Surface>,
}

impl Model {
    pub fn points(&self) -> impl Iterator<Item = &[f64; 3]> {
        self.surfaces.iter().flat_map(|s| s.polys.iter().flatten().flatten())
    }
    pub fn points_mut(&mut self) -> impl Iterator<Item = &mut [f64; 3]> {
        self.surfaces.iter_mut().flat_map(|s| s.polys.iter_mut().flatten().flatten())
    }
    pub fn bbox(&self) -> Option<[f64; 4]> {
        self.points().fold(None, |b: Option<[f64; 4]>, p| {
            let b = b.unwrap_or([p[0], p[1], p[0], p[1]]);
            Some([b[0].min(p[0]), b[1].min(p[1]), b[2].max(p[0]), b[3].max(p[1])])
        })
    }
}

pub fn meets(a: &[f64; 4], b: &[f64; 4]) -> bool {
    !(a[2] < b[0] || b[2] < a[0] || a[3] < b[1] || b[3] < a[1])
}
