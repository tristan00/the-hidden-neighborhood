//! Props: street furniture where a source puts it (street lamps, signals, signs, poles, hydrants,
//! benches, manholes, inlets, playground equipment, ...), wires along mapped power and telecom
//! lines, and what the lidar adds (poles, lamp and signal arms over the road, wires between poles,
//! service drops to houses). Height is stated, else the kind's default. Each prop keeps the
//! attributes its source states (`keep`) in `attrs`, and its form (`[[form]]`: a lamp's post-top,
//! column with arm, wall or span mounting) when a tag says it.
//!
//! A prop mapped on the carriageway (a node of the road line, as signs and signals often are)
//! stands just off it: it is moved to the nearest point beyond the carriageway's edge, and that
//! move is marked. A prop faces its stated direction, else by its rule: toward the road, toward
//! the nearest walk, or along the nearest way. Two props of one kind from different sources are
//! one where closer than the reach measured between this place's sources for that kind (signs only
//! when their code or text agrees); the one kept takes the attributes only the other states.

mod marked;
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
    /// claim kind and attribute patterns
    pub kind: String,
    #[serde(default)]
    pub when: BTreeMap<String, String>,
    /// the prop's kind in the map ("" for things that are not props or not seen)
    pub prop: String,
    pub height: f64,
    /// how it faces where no direction is stated: road, walk, along
    #[serde(default)]
    pub face: String,
    /// it lies in the carriageway (a pothole, a speed hump): not moved to the kerb
    #[serde(default)]
    pub in_road: bool,
}

/// a form for props of a kind whose claim attributes match (first match wins)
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
    /// reach (m) where too few cross-source pairs measure one
    pub default: f64,
    /// cross-source nearest neighbours within this (m) are read as pairs
    pub max: f64,
    /// the reach is this quantile of the pairs' distances
    pub q: f64,
    pub min_pairs: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    /// a mapped prop this close (m) inside a footprint's wall is on the wall; deeper, indoors
    pub wall_reach: f64,
    pub rule: Vec<Rule>,
    pub form: Vec<Form>,
    /// claim attributes kept on the prop, and those giving its text (first stated)
    pub keep: Vec<String>,
    pub text: Vec<String>,
    pub setback: f64,
    pub face_reach: f64,
    /// a prop this close (m) to a walk faces the road; farther, it faces the walk
    pub on_walk: f64,
    pub merge: Merge,
    pub height_valid: [f64; 2],
    pub lines: lidar::Lines,
    pub poles: lidar::Poles,
    pub wires: lidar::Wires,
    pub drops: lidar::Drops,
    pub signals: signal::Def,
    pub marked: marked::Marked,
}

/// a prop's point
pub fn at(o: &Prop) -> P {
    P { x: o.p[0], y: o.p[1] }
}

/// bearing (radians from north, clockwise) from a to b
pub fn bearing(a: P, b: P) -> f64 {
    let v = gx::sub(b, a);
    v.x.atan2(v.y)
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("prop")?;
    let signs: sign::Def = map::defs::load("signs")?;
    // props concepts before this one stood (catenary masts) are kept
    let mut props: Vec<Prop> = std::mem::take(&mut w.map.props);
    place::mapped(w, &d, &mut props);
    sign::run(w, &signs, &d, &mut props);
    let mut wires = std::mem::take(&mut w.map.wires);
    lidar::run(w, &d, &mut props, &mut wires);
    signal::run(w, &d, &mut props);
    marked::run(w, &d.marked, &mut props);
    if props.is_empty() {
        w.ledger.gap("street furniture", "no source maps any here");
    }
    w.map.props = props;
    w.map.wires = wires;
    Ok(())
}
