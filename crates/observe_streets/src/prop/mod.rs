mod lidar;
mod place;
mod sign;
mod signal;

use anyhow::Result;
use map::gx::{self, P};
use map::schema::Prop;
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
    #[serde(default)]
    pub in_road: bool,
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
    pub signals: signal::Def,
}

pub fn at(o: &Prop) -> P {
    P { x: o.p[0], y: o.p[1] }
}

pub fn bearing(a: P, b: P) -> f64 {
    let v = gx::sub(b, a);
    v.x.atan2(v.y)
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("prop")?;
    let signs: sign::Def = map::defs::load("signs")?;
    let mut props: Vec<Prop> = std::mem::take(&mut w.map.props);
    place::mapped(w, &d, &mut props);
    sign::run(w, &signs, &d, &mut props);
    let mut wires = std::mem::take(&mut w.map.wires);
    lidar::run(w, &d, &mut props, &mut wires);
    signal::run(w, &d, &mut props);
    if props.is_empty() {
        w.ledger.gap("street furniture", "no source maps any here");
    }
    w.map.props = props;
    w.map.wires = wires;
    Ok(())
}
