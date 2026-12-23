use crate::gx::Rings;
use serde::{Deserialize, Serialize};

pub type Pt = [f64; 2];

#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
pub struct Fabric {
    #[serde(default)]
    pub wall_regime: Option<String>,
    #[serde(default)]
    pub roof_regime: Option<String>,
    #[serde(default)]
    pub demographic_regime: Option<String>,
    #[serde(default)]
    pub frontage_enclosure: Option<String>,
    #[serde(default)]
    pub era_regime: Option<String>,
    #[serde(default)]
    pub climate_biome: Option<String>,
    #[serde(default)]
    pub utility_overhead: Option<String>,
    #[serde(default)]
    pub marking_convention: Option<String>,
}

#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
pub struct ObservedWildlife {
    pub species: String,
    pub observations: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub class_name: Option<String>,
}

#[derive(Serialize, Deserialize, Default, Clone, Debug)]
pub struct Meta {
    pub lat: f64,
    pub lon: f64,
    pub half_size: f64,
    pub label: String,
    pub curb_height: f64,
    pub generated_by: String,
    pub attribution: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub driving_side: String,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub rates: std::collections::BTreeMap<String, (f64, String)>,
    #[serde(default)]
    pub known: std::collections::BTreeMap<String, Vec<String>>,
    #[serde(default)]
    pub fabric: Fabric,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Street {
    pub id: usize,
    pub name: String,
    pub class: String,
    pub line: Vec<Pt>,
    pub half: [f64; 2],
    pub lanes: u32,
    pub oneway: bool,
    pub verge: [f64; 2],
    pub sidewalk: [f64; 2],
    pub surface: String,
    pub bridge: bool,
    #[serde(default)]
    pub cycleway: Vec<String>,
    #[serde(default)]
    pub cycleway_width: [f64; 2],
    #[serde(default)]
    pub parking: [SideParking; 2],
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub attrs: std::collections::BTreeMap<String, String>,
    pub inferred: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub filled: Vec<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub context: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parking_regime: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct SideParking {
    pub position: String,
    pub orientation: String,
    pub depth: f64,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Surface {
    pub kind: String,
    pub rings: Rings,
    pub lot: Option<usize>,
    pub inferred: bool,
    pub source: String,
    #[serde(default)]
    pub lift: f64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub area_use: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub filled_by: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub material: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub colour: Vec<u8>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Curb {
    pub line: Vec<Pt>,
    pub height: f64,
    pub lowered: bool,
    #[serde(default)]
    pub inferred: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub filled_by: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Lot {
    pub id: usize,
    pub rings: Rings,
    #[serde(rename = "use")]
    pub land_use: String,
    pub house: Option<usize>,
    pub buildings: Vec<usize>,
    pub street: Option<usize>,
    pub frontage: Vec<Vec<Pt>>,
    pub driveway: bool,
    pub source: String,
    pub flags: Vec<String>,
    pub barriers: Vec<usize>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub attrs: std::collections::BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub filled: Vec<String>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub facts: std::collections::BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dwelling: Option<bool>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub yards: Vec<Yard>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Yard {
    pub role: String,
    pub rings: Rings,
    pub depth: f64,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Door {
    pub p: Pt,
    pub dir: Pt,
    pub width: f64,
    pub height: f64,
    pub kind: String,
    pub inferred: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub filled_by: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Business {
    pub name: String,
    pub category: String,
    pub source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub p: Option<Pt>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub attrs: std::collections::BTreeMap<String, String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Building {
    pub id: usize,
    pub fid: String,
    pub kind: String,
    pub class: String,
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
    #[serde(default)]
    pub wall_colour: Vec<u8>,
    pub doors: Vec<Door>,
    pub shop: bool,
    #[serde(default)]
    pub business: Vec<Business>,
    pub inferred: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub year: Option<i32>,
    #[serde(default, rename = "use", skip_serializing_if = "String::is_empty")]
    pub use_: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub units: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub levels_underground: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roof_levels: Option<f64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<Part>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub filled: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub floor: Option<f64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub openings: Vec<crate::layers::Opening>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub elements: Vec<crate::layers::Element>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub roof_faces: Vec<RoofFace>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parapet: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub typology: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub open: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attached_to: Option<usize>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub record: std::collections::BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ground: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overhang: Option<f64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub wells: Vec<usize>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub attrs: std::collections::BTreeMap<String, String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct RoofFace {
    pub ring: Vec<[f64; 3]>,
    pub source: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub inferred: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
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
    pub source: String,
    pub inferred: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Gate {
    pub from: f64,
    pub to: f64,
    pub vehicle: bool,
    pub inferred: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub filled_by: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct FenceHole {
    pub at: f64,
    pub width: f64,
    pub bottom: f64,
    pub top: f64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub kind: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Barrier {
    pub kind: String,
    pub material: String,
    pub line: Vec<Pt>,
    pub height: f64,
    pub gates: Vec<Gate>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub holes: Vec<FenceHole>,
    pub lot: Option<usize>,
    pub inferred: bool,
    pub source: String,
    #[serde(default)]
    pub form: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<BarrierBase>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thickness: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub see_through: Option<f64>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub attr_src: std::collections::BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub filled_by: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub colour: Vec<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub neighbour: Option<usize>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub attrs: std::collections::BTreeMap<String, String>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct BarrierBase {
    pub height: f64,
    pub material: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Tree {
    pub p: Pt,
    pub height: f64,
    pub crown: f64,
    pub crown_base: f64,
    pub leaf: String,
    pub species: String,
    #[serde(default)]
    pub genus: String,
    #[serde(default)]
    pub leaf_cycle: String,
    #[serde(default)]
    pub trunk: f64,
    #[serde(default)]
    pub form: String,
    #[serde(default)]
    pub form_from: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub profile: Vec<f64>,
    pub source: String,
    pub inferred: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub filled_by: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct TransitStop {
    pub p: Pt,
    pub name: String,
    pub mode: String,
    pub routes: String,
    pub headways: Vec<[f64; 3]>,
    pub source: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct YardObject {
    pub kind: String,
    pub rings: Rings,
    pub height: f64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub surface: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub colour: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lot: Option<usize>,
    pub source: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub inferred: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub filled_by: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub since: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Shrub {
    pub rings: Rings,
    pub height: f64,
    pub source: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub species: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub form: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub inferred: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub filled_by: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Prop {
    pub kind: String,
    pub p: Pt,
    pub yaw: f64,
    pub height: f64,
    pub text: String,
    pub source: String,
    pub inferred: bool,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub attrs: std::collections::BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub filled_by: String,
}

impl Prop {
    pub fn bus_shelter(&self) -> bool {
        match self.kind.as_str() {
            "bus_shelter" => true,
            "shelter" => self.attrs.get("form").is_some_and(|s| s == "bus_shelter"),
            "bus_stop" => self.attrs.get("shelter").is_some_and(|s| matches!(s.as_str(), "yes" | "true" | "1")),
            _ => false,
        }
    }

    pub fn car_size(&self) -> [f64; 2] {
        let dim = |k: &str, default| self.attrs.get(k).and_then(|s| s.parse::<f64>().ok())
            .filter(|v| v.is_finite() && *v > 0.0).unwrap_or(default);
        [dim("length", 4.45), dim("width", 1.82)]
    }

    pub fn car_footprint(&self) -> crate::gx::Footprint {
        let [l, w] = self.car_size();
        crate::gx::Footprint::new(self.p, [self.yaw.sin(), self.yaw.cos()], l, w)
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Marking {
    pub kind: String,
    pub line: Vec<Pt>,
    pub width: f64,
    pub dash: [f64; 2],
    pub color: String,
    pub inferred: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub filled_by: String,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub attrs: std::collections::BTreeMap<String, String>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Rail {
    pub kind: String,
    pub line: Vec<Pt>,
    pub gauge: f64,
    pub in_street: bool,
    pub inferred: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Bridge {
    pub kind: String,
    pub rings: Rings,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub line: Vec<Pt>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub deck: Vec<f64>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub deck_from: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub parapet: String,
    #[serde(default)]
    pub parapet_height: f64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub inferred: Vec<String>,
}

impl Bridge {
    pub fn follows_track(track: Pt, span: Pt) -> bool {
        (track[0] * span[0] + track[1] * span[1]).abs() >= 0.985
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Tunnel {
    pub kind: String,
    pub line: Vec<Pt>,
    pub width: f64,
    pub height: f64,
    pub portal: [bool; 2],
    pub source: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub inferred: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Steps {
    pub line: Vec<Pt>,
    pub width: f64,
    pub count: u32,
    pub riser: f64,
    pub handrail: [bool; 2],
    pub source: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub inferred: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Underpass {
    pub a: Pt,
    pub b: Pt,
    pub half_width: f64,
    pub floor_a_z: f64,
    pub floor_b_z: f64,
    pub clear_h: f64,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Passage {
    pub a: Pt,
    pub b: Pt,
    pub width: f64,
    pub height: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub building: Option<usize>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Wire {
    pub kind: String,
    pub line: Vec<Pt>,
    pub height: f64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub heights: Vec<f64>,
    pub source: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub filled_by: String,
}

#[derive(Serialize, Deserialize, Default, Clone, Debug)]
pub struct Map {
    pub meta: Meta,
    pub streets: Vec<Street>,
    pub surfaces: Vec<Surface>,
    pub curbs: Vec<Curb>,
    pub lots: Vec<Lot>,
    pub buildings: Vec<Building>,
    pub barriers: Vec<Barrier>,
    pub trees: Vec<Tree>,
    #[serde(default)]
    pub shrubs: Vec<Shrub>,
    pub props: Vec<Prop>,
    pub markings: Vec<Marking>,
    pub bridges: Vec<Bridge>,
    pub wires: Vec<Wire>,
    #[serde(default)]
    pub rails: Vec<Rail>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tunnels: Vec<Tunnel>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<Steps>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub yard_objects: Vec<YardObject>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub transit: Vec<TransitStop>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terrain: Option<Terrain>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub woods: Vec<crate::land::Wood>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub water: Vec<crate::land::Water>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub season: Option<crate::land::Season>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backdrop: Option<crate::land::Backdrop>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub interiors: Vec<crate::layers::Interior>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub networks: Vec<crate::layers::Network>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub underpasses: Vec<Underpass>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub passages: Vec<Passage>,
}

#[derive(Serialize, Deserialize, Default, Clone, Debug)]
pub struct Terrain {
    pub cell: f64,
    pub x0: f64,
    pub y0: f64,
    pub nx: usize,
    pub ny: usize,
    pub datum: f64,
    pub z: Vec<f32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub filled: Vec<u32>,
}

impl Terrain {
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

    pub fn sanitize(&mut self) {
        let n = self.nx.saturating_mul(self.ny);
        if n == 0 || self.z.len() != n {
            return;
        }
        const MAX_LOCAL_REL_M: f32 = 1500.0;
        let (nx, ny) = (self.nx, self.ny);
        let nbs4 = |idx: usize| -> [Option<usize>; 4] {
            let (x, y) = (idx % nx, idx / nx);
            [(x > 0).then(|| idx - 1), (x + 1 < nx).then(|| idx + 1), (y > 0).then(|| idx - nx), (y + 1 < ny).then(|| idx + nx)]
        };
        let mut bad = vec![false; n];
        let mut any_bad = false;
        for (i, &z) in self.z.iter().enumerate() {
            if !z.is_finite() || z.abs() > MAX_LOCAL_REL_M {
                bad[i] = true;
                any_bad = true;
            }
        }
        let spike_thresh = (self.cell as f32 * 1.1).clamp(1.8, 6.0);
        for i in 0..n {
            if bad[i] {
                continue;
            }
            let mut vals = [0.0f32; 4];
            let mut cnt = 0usize;
            for nb in nbs4(i).into_iter().flatten() {
                if !bad[nb] && self.z[nb].is_finite() {
                    vals[cnt] = self.z[nb];
                    cnt += 1;
                }
            }
            if cnt >= 3 {
                vals[..cnt].sort_unstable_by(f32::total_cmp);
                let nb_min = vals[0];
                let nb_max = vals[cnt - 1];
                let nb_med = vals[cnt / 2];
                let z = self.z[i];
                if z > nb_max + spike_thresh
                    || z < nb_min - spike_thresh
                    || ((z - nb_med).abs() > spike_thresh * 1.5 && (nb_max - nb_min) < spike_thresh * 1.25)
                {
                    bad[i] = true;
                    any_bad = true;
                }
            }
        }
        if !any_bad {
            return;
        }
        let mut ok: Vec<f32> = self.z.iter().enumerate().filter_map(|(i, &z)| (!bad[i]).then_some(z)).collect();
        if ok.is_empty() {
            self.z.fill(0.0);
            return;
        }
        ok.sort_unstable_by(f32::total_cmp);
        let p2 = ok[(ok.len() - 1) * 2 / 100];
        let p98 = ok[(ok.len() - 1) * 98 / 100];
        let margin = ((p98 - p2) * 1.5).max(80.0);
        let (lo, hi) = (p2 - margin, p98 + margin);
        for (i, &z) in self.z.iter().enumerate() {
            if !bad[i] && (z < lo || z > hi) {
                bad[i] = true;
            }
        }
        let max_step = (self.cell as f32 * 1.6).clamp(3.0, 12.0);
        let mut ring_q: Vec<usize> = (0..n).filter(|&i| bad[i]).collect();
        while let Some(idx) = ring_q.pop() {
            for nb in nbs4(idx).into_iter().flatten() {
                if !bad[nb] && nbs4(nb).into_iter().flatten().any(|m| !bad[m] && (self.z[nb] - self.z[m]).abs() > max_step) {
                    bad[nb] = true;
                    ring_q.push(nb);
                }
            }
        }
        let mut filled: Vec<bool> = bad.iter().map(|&b| !b).collect();
        let mut frontier: Vec<usize> = (0..n).filter(|&i| bad[i] && nbs4(i).into_iter().flatten().any(|nb| filled[nb])).collect();
        let mut next = Vec::new();
        while !frontier.is_empty() {
            next.clear();
            let mut updates = Vec::with_capacity(frontier.len());
            for &idx in &frontier {
                if filled[idx] {
                    continue;
                }
                let (mut sum, mut cnt) = (0.0f64, 0u32);
                for nb in nbs4(idx).into_iter().flatten() {
                    if filled[nb] {
                        sum += self.z[nb] as f64;
                        cnt += 1;
                    }
                }
                if cnt > 0 {
                    updates.push((idx, (sum / cnt as f64) as f32));
                }
            }
            if updates.is_empty() {
                break;
            }
            for (idx, val) in updates {
                self.z[idx] = val;
                filled[idx] = true;
                for nb in nbs4(idx).into_iter().flatten() {
                    if !filled[nb] {
                        next.push(nb);
                    }
                }
            }
            std::mem::swap(&mut frontier, &mut next);
        }
        let median = ok[ok.len() / 2];
        for i in 0..n {
            if !filled[i] {
                self.z[i] = median;
            }
        }
        let bad_indices: Vec<usize> = (0..n).filter(|&i| bad[i]).collect();
        let mut scratch = vec![0.0f32; bad_indices.len()];
        for _ in 0..8 {
            for (slot, &idx) in bad_indices.iter().enumerate() {
                let (mut sum, mut cnt) = (0.0f64, 0u32);
                for nb in nbs4(idx).into_iter().flatten() {
                    sum += self.z[nb] as f64;
                    cnt += 1;
                }
                scratch[slot] = if cnt > 0 { (sum / cnt as f64) as f32 } else { self.z[idx] };
            }
            for (&idx, &val) in bad_indices.iter().zip(&scratch) {
                self.z[idx] = val;
            }
        }
    }
}

#[cfg(test)]
mod terrain_tests {
    use super::*;

    #[test]
    fn sanitize_repairs_exploded_pocket_and_ringing_halo_without_touching_clean_hills() {
        let mut t = Terrain { cell: 2.0, x0: 0.0, y0: 0.0, nx: 9, ny: 9, datum: 0.0, z: vec![0.0; 81], filled: vec![] };
        for y in 0..9 {
            for x in 0..9 {
                t.z[y * 9 + x] = x as f32;
            }
        }
        let clean = t.z.clone();
        t.sanitize();
        assert_eq!(t.z, clean, "clean terrain must stay untouched");
        t.z[4 * 9 + 4] = 1.0e32;
        t.z[4 * 9 + 5] = 95.0;
        t.sanitize();
        assert!(t.z.iter().all(|v| v.is_finite() && *v >= -1.0 && *v <= 10.0), "repaired terrain must have no spikes: {:?}", t.z);
    }

    #[test]
    fn sanitize_repairs_local_sub_1500m_dem_spike() {
        let mut t = Terrain { cell: 2.0, x0: 0.0, y0: 0.0, nx: 9, ny: 9, datum: 0.0, z: vec![2.0; 81], filled: vec![] };
        t.z[4 * 9 + 4] = 12.0;
        t.sanitize();
        assert!((t.z[4 * 9 + 4] - 2.0).abs() < 0.05, "isolated 10m spike should flatten to neighbors, got {}", t.z[4 * 9 + 4]);
    }
}
