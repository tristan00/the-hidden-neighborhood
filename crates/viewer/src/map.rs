//! The parts of a mapmaker `map.json` the viewer draws. Fields it does not draw are ignored.

use serde::Deserialize;

pub type Pt = [f64; 2];
/// rings of a multipolygon: outlines counter-clockwise, each followed by its holes (clockwise)
pub type Rings = Vec<Vec<Pt>>;

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Map {
    pub meta: Meta,
    pub streets: Vec<Street>,
    pub surfaces: Vec<Surface>,
    pub curbs: Vec<Curb>,
    pub lots: Vec<Lot>,
    pub buildings: Vec<Building>,
    pub barriers: Vec<Barrier>,
    pub trees: Vec<Tree>,
    pub shrubs: Vec<Shrub>,
    pub props: Vec<Prop>,
    pub markings: Vec<Marking>,
    pub bridges: Vec<Bridge>,
    pub wires: Vec<Wire>,
    pub rails: Vec<Rail>,
    /// the ground's height; none where the map is flat
    pub terrain: Option<Terrain>,
}

/// ground heights at the nodes of a square grid (see the builder's map.rs): flat on the two
/// triangles of each cell, split from its south-west to its north-east corner
#[derive(Deserialize, Default, Clone)]
#[serde(default)]
pub struct Terrain {
    pub cell: f64,
    pub x0: f64,
    pub y0: f64,
    pub nx: usize,
    pub ny: usize,
    pub z: Vec<f32>,
}

impl Terrain {
    /// the ground's height at a point (the nearest edge's beyond the grid)
    pub fn at(&self, p: Pt) -> f64 {
        let fx = ((p[0] - self.x0) / self.cell).clamp(0.0, (self.nx - 1) as f64);
        let fy = ((p[1] - self.y0) / self.cell).clamp(0.0, (self.ny - 1) as f64);
        let (i, j) = ((fx as usize).min(self.nx - 2), (fy as usize).min(self.ny - 2));
        let (u, v) = (fx - i as f64, fy - j as f64);
        let z = |a: usize, b: usize| self.z[b * self.nx + a] as f64;
        if u >= v {
            z(i, j) + u * (z(i + 1, j) - z(i, j)) + v * (z(i + 1, j + 1) - z(i + 1, j))
        } else {
            z(i, j) + v * (z(i, j + 1) - z(i, j)) + u * (z(i + 1, j + 1) - z(i, j + 1))
        }
    }
    pub fn lowest(&self) -> f64 {
        self.z.iter().fold(f64::INFINITY, |a, b| a.min(*b as f64))
    }
}

/// the ground's height at a point on a map that may have none
pub fn ground(t: &Option<Terrain>, p: Pt) -> f64 {
    t.as_ref().map_or(0.0, |t| t.at(p))
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Meta {
    pub half_size: f64,
    pub label: String,
    pub curb_height: f64,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Street {
    pub name: String,
    pub class: String,
    pub line: Vec<Pt>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Surface {
    pub kind: String,
    pub rings: Rings,
    /// height above the ground (a sidewalk behind a raised curb)
    pub lift: f64,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Rail {
    pub line: Vec<Pt>,
    pub gauge: f64,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Curb {
    pub line: Vec<Pt>,
    pub height: f64,
    pub lowered: bool,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Lot {
    pub id: usize,
    pub rings: Rings,
    #[serde(rename = "use")]
    pub land_use: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Door {
    pub p: Pt,
    /// outward normal of the wall
    pub dir: Pt,
    pub width: f64,
    pub height: f64,
    #[serde(default)]
    pub kind: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Building {
    pub rings: Rings,
    pub base: f64,
    pub eave: f64,
    pub ridge: f64,
    pub levels: f64,
    pub roof: String,
    pub roof_dir: Pt,
    pub roof_material: String,
    /// the roof's stated colour, else its colour in the imagery; empty when neither
    pub roof_colour: Vec<u8>,
    pub wall_material: String,
    /// the walls' stated colour; empty when no source states one
    pub wall_colour: Vec<u8>,
    pub doors: Vec<Door>,
    /// a shop occupies the building (its front is where its shop doors are)
    pub shop: bool,
    /// mapped parts (towers, wings, spires): when present they are the building's volume
    pub parts: Vec<Part>,
}

/// a part of a building, with its own heights and roof (see the builder's map.rs)
#[derive(Deserialize, Default, Clone)]
#[serde(default)]
pub struct Part {
    pub rings: Rings,
    pub base: f64,
    pub eave: f64,
    pub ridge: f64,
    pub levels: f64,
    pub roof: String,
    pub roof_dir: Pt,
    pub roof_material: String,
    pub roof_colour: Vec<u8>,
    pub wall_material: String,
    pub wall_colour: Vec<u8>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Gate {
    pub from: f64,
    pub to: f64,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Barrier {
    pub kind: String,
    pub line: Vec<Pt>,
    pub height: f64,
    pub gates: Vec<Gate>,
    /// how it is built (picket, panel, chain_link, railing, rail, wall, hedge, solid, open, ...)
    pub form: String,
    pub material: String,
    /// a solid plinth under it
    pub base: Option<BarrierBase>,
    /// measured across the line (m)
    pub thickness: Option<f64>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct BarrierBase {
    pub height: f64,
    pub material: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Tree {
    pub p: Pt,
    pub height: f64,
    pub crown: f64,
    pub crown_base: f64,
    pub leaf: String,
    /// crown form class (empty: unknown)
    pub form: String,
    /// stated trunk diameter (m), 0 when not stated
    pub trunk: f64,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Shrub {
    pub rings: Rings,
    pub height: f64,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Prop {
    pub kind: String,
    pub p: Pt,
    pub yaw: f64,
    pub height: f64,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Marking {
    pub line: Vec<Pt>,
    pub width: f64,
    pub dash: [f64; 2],
    pub color: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Bridge {
    pub kind: String,
    pub rings: Rings,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Wire {
    pub line: Vec<Pt>,
    pub height: f64,
}

/// rings grouped into polygons: each outline (counter-clockwise) with the holes that follow it
pub fn polygons(r: &Rings) -> Vec<Vec<&Vec<Pt>>> {
    let mut out: Vec<Vec<&Vec<Pt>>> = vec![];
    for ring in r {
        if ring.len() < 3 {
            continue;
        }
        if signed_area(ring) > 0.0 || out.is_empty() {
            out.push(vec![ring]);
        } else {
            out.last_mut().unwrap().push(ring);
        }
    }
    out
}

pub fn signed_area(r: &[Pt]) -> f64 {
    let n = r.len();
    (0..n).map(|i| r[i][0] * r[(i + 1) % n][1] - r[(i + 1) % n][0] * r[i][1]).sum::<f64>() / 2.0
}

/// even-odd point in rings
pub fn inside(r: &Rings, p: Pt) -> bool {
    let mut c = false;
    for ring in r {
        let n = ring.len();
        for i in 0..n {
            let (a, b) = (ring[i], ring[(i + 1) % n]);
            if (a[1] > p[1]) != (b[1] > p[1]) && p[0] < a[0] + (p[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0]) {
                c = !c;
            }
        }
    }
    c
}

/// distance from a point to a polyline, and the unit direction of the nearest segment
pub fn line_near(l: &[Pt], p: Pt) -> Option<(f64, Pt, Pt)> {
    let mut best: Option<(f64, Pt, Pt)> = None;
    for s in l.windows(2) {
        let (a, b) = (s[0], s[1]);
        let d = [b[0] - a[0], b[1] - a[1]];
        let len2 = d[0] * d[0] + d[1] * d[1];
        if len2 <= 0.0 {
            continue;
        }
        let t = (((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1]) / len2).clamp(0.0, 1.0);
        let q = [a[0] + d[0] * t, a[1] + d[1] * t];
        let dist = ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2)).sqrt();
        let len = len2.sqrt();
        if best.is_none_or(|(bd, _, _)| dist < bd) {
            best = Some((dist, q, [d[0] / len, d[1] / len]));
        }
    }
    best
}
