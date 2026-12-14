//! Checks of the body against what is drawn (GAM309, GAM311), written as tables for a person to read.
//!
//! - The collision audit walks and runs a test body at solids of each owner kind from eight
//!   directions and records a fault where the drawn solid and the physics disagree: `through` (it
//!   ended on the far side of a solid it should not pass, below its top), `deep` (its centre ended
//!   inside a solid's outline below the top), `stuck` (it moved under `stuck_m` in its last second
//!   short of its goal and is not climbing or on a top).
//! - The locomotion trace records each tick of a body: its feet height against the ground drawn
//!   there (the floor it stands on), the ground's pitch and roll under it along its heading, and a
//!   warning where the feet are below the surface by more than `below_m`.
//!
//! Settings in defs/sim/audit.toml.

use super::solids::{Form, Owner, Solid};
use crate::geom::{self, Pt};
use crate::world::{Sim, Spawn, Spec};
use anyhow::Result;
use map::game::GameLayer;
use map::schema::Map;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::fmt::Write;
use std::sync::OnceLock;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    /// solids audited of each owner kind, at most
    pub per_kind: usize,
    /// the body starts this far (m) outside the solid's edge, its goal as far past the far edge
    pub stand_off: f64,
    pub directions: usize,
    pub gaits: Vec<String>,
    pub kind: String,
    pub age: f64,
    /// seconds a run lasts
    pub run_s: f64,
    pub stuck_m: f64,
    /// the trace's ground probe either side of the feet (m), and the depth (m) under the surface
    /// that is a fault
    pub probe_m: f64,
    pub below_m: f64,
}

static D: OnceLock<Def> = OnceLock::new();
pub fn def() -> &'static Def {
    map::defs::once(&D, "sim/audit")
}

/// an owner's kind as the tables name it
pub fn owner_kind(o: &Owner) -> &'static str {
    match o {
        Owner::Building(_) => "building",
        Owner::Barrier(_) => "barrier",
        Owner::Gate(_) => "gate",
        Owner::Tree(_) => "tree",
        Owner::Prop(_) => "prop",
        Owner::Element(_) => "element",
        Owner::Thing(_) => "thing",
        Owner::Vehicle(_) => "vehicle",
        Owner::Furniture(..) => "furniture",
        Owner::Parked(_) => "parked",
        Owner::Wire(_) => "wire",
    }
}

/// the solid's centre and how far its edge reaches from it
fn extent(s: &Solid) -> (Pt, f64) {
    match &s.form {
        Form::Disc { c, r } => (*c, *r),
        Form::Line { a, b, half } => (geom::lerp(*a, *b, 0.5), (geom::dist(*a, *b) / 2.0).max(*half)),
        Form::Ring { ring, .. } => {
            let n = ring.len().max(1) as f64;
            let c = ring.iter().fold([0.0, 0.0], |a, p| geom::add(a, geom::mul(*p, 1.0 / n)));
            (c, ring.iter().map(|p| geom::dist(*p, c)).fold(0.0, f64::max))
        }
    }
}

fn inside(s: &Solid, p: Pt) -> bool {
    match &s.form {
        Form::Disc { c, r } => geom::dist(p, *c) < *r,
        Form::Ring { ring, .. } => geom::inside(p, ring),
        Form::Line { a, b, half } => geom::dist(p, geom::seg_closest(p, *a, *b).0) < *half,
    }
}

/// whether a body may pass this solid on the ground: a gate, a gap it fits, a wire overhead
fn passable(s: &Solid, r: f64) -> bool {
    matches!(s.owner, Owner::Gate(_) | Owner::Wire(_)) || (s.gap > 0.0 && r * 2.0 < s.gap)
}

/// the collision audit on a map from a start time: a TSV of kind, solid, direction, gait, fault,
/// end position (each run a fresh run with the test body alone)
pub fn collisions(map: &Map, layer: &GameLayer, start: &str) -> Result<String> {
    let d = def();
    let sim0 = Sim::new(map.clone(), layer.clone(), Spec { start: start.into(), seed: 1, bare: true, ..Spec::default() })?;
    let mut out = String::from("kind\tsolid\tdeg\tgait\tfault\tx\ty\tz\n");
    let mut per: BTreeMap<&str, usize> = BTreeMap::new();
    for (si, s) in sim0.solids.list.iter().enumerate() {
        let kind = owner_kind(&s.owner);
        let n = per.entry(kind).or_default();
        if *n >= d.per_kind {
            continue;
        }
        *n += 1;
        let (c, reach) = extent(s);
        for k in 0..d.directions {
            let a = std::f64::consts::TAU * k as f64 / d.directions as f64;
            let u = [a.cos(), a.sin()];
            let from = geom::add(c, geom::mul(u, reach + d.stand_off));
            let to = geom::add(c, geom::mul(u, -(reach + d.stand_off)));
            for g in &d.gaits {
                let fault = one_run(map, layer, start, s, from, to, g)?;
                let (p, z, f) = fault;
                let _ = writeln!(out, "{kind}\t{si}\t{:.0}\t{g}\t{f}\t{:.2}\t{:.2}\t{:.2}", a.to_degrees(), p[0], p[1], z);
            }
        }
    }
    Ok(out)
}

/// one run at a solid: where the body ended and the fault ("ok" for none)
fn one_run(map: &Map, layer: &GameLayer, start: &str, s: &Solid, from: Pt, to: Pt, gait: &str) -> Result<(Pt, f64, &'static str)> {
    let d = def();
    let spawn = Spawn { kind: d.kind.clone(), at: from, age: d.age, name: "audit".into(), goal: Some(to), gait: Some(gait.to_string()) };
    let mut sim = Sim::new(map.clone(), layer.clone(), Spec { start: start.into(), seed: 1, spawns: vec![spawn], bare: true, ..Spec::default() })?;
    let Some(i) = sim.by_name("audit") else { return Ok((from, 0.0, "no body")) };
    let mut last = vec![];
    let ticks_per_s = (1.0 / sim.clock.dt).round() as usize;
    let end = sim.now() + d.run_s;
    while sim.now() < end {
        sim.step(&[]);
        last.push(sim.agents[i].body.p);
        if last.len() > ticks_per_s {
            last.remove(0);
        }
    }
    let b = &sim.agents[i].body;
    let r = b.t.radius;
    let below = b.z < s.top;
    let far = geom::dot(geom::sub(b.p, from), geom::sub(to, from)) > geom::dist(from, to).powi(2) * 0.5;
    let fault = if below && inside(s, b.p) {
        "deep"
    } else if far && below && !passable(s, r) && b.on.is_none() {
        "through"
    } else if geom::dist(b.p, to) > d.stuck_m && last.first().is_some_and(|q| geom::dist(*q, b.p) < d.stuck_m) && matches!(b.mode, crate::body::Mode::Ground) {
        "stuck"
    } else {
        "ok"
    };
    Ok((b.p, b.z, fault))
}

/// the ground's pitch and roll (degrees) under p along heading u, from the floor either side
fn tilt(sim: &Sim, p: Pt, u: Pt, probe: f64) -> (f64, f64) {
    let z = |q: Pt| sim.solids.ground(q);
    let v = geom::perp(u);
    let pitch = ((z(geom::add(p, geom::mul(u, probe))) - z(geom::sub(p, geom::mul(u, probe)))) / (2.0 * probe)).atan().to_degrees();
    let roll = ((z(geom::add(p, geom::mul(v, probe))) - z(geom::sub(p, geom::mul(v, probe)))) / (2.0 * probe)).atan().to_degrees();
    (pitch, roll)
}

/// one line of the locomotion trace per body for this tick (call each tick); the header is
/// `TRACE_HEADER`
pub fn trace(sim: &Sim, out: &mut String) {
    let d = def();
    for a in &sim.agents {
        if !a.present {
            continue;
        }
        let b = &a.body;
        let (floor, _) = sim.solids.floor(b.p, b.t.radius, b.z + d.below_m, b.indoor);
        let (pitch, roll) = tilt(sim, b.p, geom::heading(b.yaw), d.probe_m);
        let warn = if b.z < floor - d.below_m { "feet_below" } else { "" };
        let _ = writeln!(out, "{:.2}\t{}\t{:.2}\t{:.2}\t{:.3}\t{:.3}\t{:.1}\t{:.1}\t{:?}\t{warn}", sim.now(), a.id, b.p[0], b.p[1], b.z, floor, pitch, roll, b.mode);
    }
}

pub const TRACE_HEADER: &str = "t\tid\tx\ty\tfeet_z\tground_z\tpitch_deg\troll_deg\tmode\twarning\n";
