//! What both readers (CityGML, CityJSON) give: buildings and building parts with their record
//! fields and their thematic boundary surfaces, in the source's coordinates.

use serde_json::Value;
use std::collections::BTreeMap;

/// the thematic class of a boundary surface (CityGML 2.0, 10.3.3: _BoundarySurface)
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Roof,
    Wall,
    Ground,
    /// closure, outer ceiling and floor surfaces: part of the shell, not read
    Other,
}

impl Kind {
    /// from a CityGML element name or a CityJSON semantic surface type (the same names)
    pub fn of(name: &str) -> Kind {
        match name {
            "RoofSurface" => Kind::Roof,
            "WallSurface" => Kind::Wall,
            "GroundSurface" => Kind::Ground,
            _ => Kind::Other,
        }
    }
}

/// a ring: x, y, z (x and y in the source's coordinate system until reprojected)
pub type Ring = Vec<[f64; 3]>;

#[derive(Clone, Debug)]
pub struct Surface {
    pub kind: Kind,
    pub id: Option<String>,
    /// polygons, each its exterior ring then its holes
    pub polys: Vec<Vec<Ring>>,
}

#[derive(Clone, Debug)]
pub struct Model {
    /// the object's id (gml:id, or the CityJSON object key)
    pub id: String,
    /// "Building" or "BuildingPart"
    pub object: String,
    /// the building a part belongs to
    pub parent: Option<String>,
    /// the record: property values by name (generic attributes by their name)
    pub fields: BTreeMap<String, Value>,
    pub surfaces: Vec<Surface>,
}

impl Model {
    /// every position, in order
    pub fn points(&self) -> impl Iterator<Item = &[f64; 3]> {
        self.surfaces.iter().flat_map(|s| s.polys.iter().flatten().flatten())
    }
    pub fn points_mut(&mut self) -> impl Iterator<Item = &mut [f64; 3]> {
        self.surfaces.iter_mut().flat_map(|s| s.polys.iter_mut().flatten().flatten())
    }
    /// the box (min x, min y, max x, max y) of its positions
    pub fn bbox(&self) -> Option<[f64; 4]> {
        self.points().fold(None, |b: Option<[f64; 4]>, p| {
            let b = b.unwrap_or([p[0], p[1], p[0], p[1]]);
            Some([b[0].min(p[0]), b[1].min(p[1]), b[2].max(p[0]), b[3].max(p[1])])
        })
    }
}

/// whether two boxes (min x, min y, max x, max y) meet
pub fn meets(a: &[f64; 4], b: &[f64; 4]) -> bool {
    !(a[2] < b[0] || b[2] < a[0] || a[3] < b[1] || b[3] < a[1])
}
