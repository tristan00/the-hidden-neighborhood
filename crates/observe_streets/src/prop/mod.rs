mod lidar;
mod place;
mod sign;
pub(crate) mod street_ml;

use anyhow::Result;
use map::area::ObservedProp;
use map::gx::{self, P};
use observe::world::World;
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    pub kind: String,
    #[serde(default)]
    pub when: BTreeMap<String, String>,
    pub prop: String,
    pub height: f64,
    #[serde(default)]
    pub face: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Form {
    pub prop: String,
    pub when: BTreeMap<String, String>,
    pub form: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Merge {
    pub default: f64,
    pub max: f64,
    pub q: f64,
    pub min_pairs: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    pub wall_reach: f64,
    pub rule: Vec<Rule>,
    pub form: Vec<Form>,
    pub keep: Vec<String>,
    pub text: Vec<String>,
    pub setback: f64,
    pub face_reach: f64,
    pub on_walk: f64,
    pub merge: Merge,
    pub height_valid: [f64; 2],
    pub lines: lidar::Lines,
    pub poles: lidar::Poles,
    pub wires: lidar::Wires,
    pub drops: lidar::Drops,
    pub signals: serde::de::IgnoredAny,
}

pub fn at(o: &ObservedProp) -> P {
    P { x: o.p[0], y: o.p[1] }
}

pub fn bearing(a: P, b: P) -> f64 {
    let v = gx::sub(b, a);
    v.x.atan2(v.y)
}

pub(super) fn road_offset(w: &World, edge_idx: &gx::SegIndex, p: P, reach: f64) -> Option<(usize, usize, f64, f64)> {
    let (_, d, ei) = edge_idx.near(p, reach)?;
    let e = &w.net.edges[ei];
    let (foot, s, seg) = gx::line_closest(p, &e.pts);
    let u = gx::norm(gx::sub(e.pts[(seg + 1).min(e.pts.len() - 1)], e.pts[seg]));
    let side = if gx::cross(u, gx::sub(p, foot)) >= 0.0 { 0 } else { 1 };
    let max_lat = e.hw[side].unwrap_or(4.5) + e.verge[side].unwrap_or(0.0) + e.walk[side].unwrap_or(0.0) + 4.5;
    (d <= max_lat).then_some((ei, side, s, d))
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("prop")?;
    let signs: sign::Def = map::defs::load("signs")?;
    let mut props: Vec<ObservedProp> = std::mem::take(&mut w.area.props);
    place::mapped(w, &d, &mut props);
    sign::run(w, &signs, &d, &mut props);
    let mut wires = std::mem::take(&mut w.area.wires);
    lidar::run(w, &d, &mut props, &mut wires);
    street_ml::run(w, &mut props, &mut wires)?;
    if props.is_empty() {
        w.ledger.gap("street furniture", "no source maps any here");
    }
    w.area.props = props;
    w.area.wires = wires;
    Ok(())
}
