//! Shared helpers for the traverse integration tests.
#![allow(dead_code)]

use sim::map::Vec2;
use sim::species::SpeciesDb;
use traverse::{roster, step_body, Body, Intent, StepReport, Traits, World3D};

pub fn traits_of(name: &str) -> Traits {
    let db = SpeciesDb::load(include_str!("../../../assets/data/species.ron")).expect("species data loads");
    let who = roster().into_iter().find(|i| i.name == name).expect("roster name");
    Traits::derive(db.get(&who.species).expect("species row"), &who).expect("derive")
}

pub fn run(dir: (f32, f32)) -> Intent {
    Intent { dir: Vec2::new(dir.0, dir.1), run: true, ..Intent::default() }
}

pub fn walk(dir: (f32, f32)) -> Intent {
    Intent { dir: Vec2::new(dir.0, dir.1), ..Intent::default() }
}

/// Step `n` times of `dt` with `intent`; returns the reports.
pub fn steps(w: &World3D, t: &Traits, b: &mut Body, intent: Intent, dt: f32, n: usize) -> Vec<StepReport> {
    (0..n).map(|_| step_body(w, t, b, &intent, dt).expect("step")).collect()
}

/// Settle: stand still until the body is on the ground again (or 10 s pass).
pub fn settle(w: &World3D, t: &Traits, b: &mut Body) {
    for _ in 0..500 {
        if b.on_ground() {
            return;
        }
        step_body(w, t, b, &Intent::default(), 0.02).expect("step");
    }
    panic!("never settled: {:?}", b.mode);
}
