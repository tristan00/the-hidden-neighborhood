use anyhow::{bail, Result};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::sync::OnceLock;

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Kind {
    pub mass_kg: f64,
    pub length_m: f64,
    pub hip_m: f64,
    pub squeeze_m: f64,
    pub run_mps: f64,
    pub jump_m: f64,
    #[serde(default)]
    pub can_fly: bool,
    #[serde(default)]
    pub fly_mps: f64,
    #[serde(flatten)]
    pub common: Common,
}

#[derive(Deserialize, Clone, Debug)]
pub struct Common {
    pub grips: Vec<String>,
    pub swim: bool,
    pub dig: bool,
    pub active: String,
    pub flight_m: f64,
    pub night_gain: f64,
    pub acuity_cpd: f64,
    pub field_deg: f64,
    pub hearing_db: f64,
    pub smell_m: f64,
    pub diet: Vec<String>,
    pub defence: String,
    pub safe_drop_m: f64,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Person {
    pub height_by_age: Vec<[f64; 2]>,
    pub bmi_by_age: Vec<[f64; 2]>,
    pub hip_share: f64,
    pub shoulder_share: f64,
    pub reach_share: f64,
    pub squeeze_share: f64,
    #[serde(flatten)]
    pub common: Common,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Table {
    pub active: BTreeMap<String, [f64; 2]>,
    pub kind: BTreeMap<String, Kind>,
    pub person: Person,
}

#[derive(Deserialize)]
pub struct BodyDef {
    pub gravity: f64,
    pub froude_walk: f64,
    pub froude_run: f64,
    pub froude_sneak: f64,
    pub density: f64,
    pub collide_share: f64,
    pub step_share: f64,
    pub size_spread: f64,
    pub condition_sd: f64,
    pub condition_scale: [f64; 2],
    pub condition_mass: f64,
    pub adult_age: std::collections::BTreeMap<String, f64>,
    pub old_age: std::collections::BTreeMap<String, f64>,
}

static T: OnceLock<Table> = OnceLock::new();
static B: OnceLock<BodyDef> = OnceLock::new();
pub fn table() -> &'static Table {
    map::defs::once(&T, "sim/species")
}
fn body_def() -> &'static BodyDef {
    map::defs::once(&B, "sim/body")
}

pub const PERSON: &str = "person";

pub fn kind_for(name: &str) -> Option<String> {
    let t = table();
    if t.kind.contains_key(name) {
        return Some(name.to_string());
    }
    let tail = format!("_{name}");
    let mut found = t.kind.keys().filter(|k| k.ends_with(&tail));
    match (found.next(), found.next()) {
        (Some(k), None) => Some(k.clone()),
        _ => None,
    }
}

pub fn ideal_condition() -> f64 {
    let [lo, hi] = body_def().condition_scale;
    (lo + hi) / 2.0
}

#[derive(Clone, Debug)]
pub struct Traits {
    pub kind: String,
    pub person: bool,
    pub age: f64,
    pub mass: f64,
    pub height: f64,
    pub length: f64,
    pub hip: f64,
    pub radius: f64,
    pub squeeze: f64,
    pub sneak: f64,
    pub walk: f64,
    pub run: f64,
    pub step_up: f64,
    pub reach_top: f64,
    pub grips: Vec<String>,
    pub swim: bool,
    pub dig: bool,
    pub active: [f64; 2],
    pub flight: f64,
    pub night_gain: f64,
    pub acuity: f64,
    pub field: f64,
    pub hearing_db: f64,
    pub smell: f64,
    pub diet: Vec<String>,
    pub defence: String,
    pub safe_drop: f64,
    pub condition: f64,
    pub can_fly: bool,
    pub fly_speed: f64,
}

pub fn interp(t: &[[f64; 2]], x: f64) -> f64 {
    match t.iter().position(|r| r[0] >= x) {
        None => t.last().map_or(0.0, |r| r[1]),
        Some(0) => t[0][1],
        Some(i) => {
            let (a, b) = (t[i - 1], t[i]);
            a[1] + (b[1] - a[1]) * (x - a[0]) / (b[0] - a[0])
        }
    }
}

fn froude_speed(fr: f64, hip: f64) -> f64 {
    (fr * body_def().gravity * hip).sqrt()
}

pub fn condition_score(normal: f64) -> f64 {
    let [lo, hi] = body_def().condition_scale;
    (ideal_condition() + body_def().condition_sd * normal).round().clamp(lo, hi)
}

pub fn size_factor(draw: f64) -> f64 {
    1.0 + body_def().size_spread * (draw * 2.0 - 1.0)
}

impl Traits {
    pub fn of(kind: &str, age: f64, size: f64) -> Result<Traits> {
        let t = table();
        let b = body_def();
        let resolved = if kind == PERSON { PERSON.to_string() } else { kind_for(kind).unwrap_or_else(|| kind.to_string()) };
        let (common, mass, height, length, hip, radius, squeeze, run, reach_top, can_fly, fly_speed) = if resolved == PERSON {
            let p = &t.person;
            let h = interp(&p.height_by_age, age) * size;
            let mass = interp(&p.bmi_by_age, age) * h * h;
            let hip = p.hip_share * h;
            let run = froude_speed(b.froude_run, hip);
            (&p.common, mass, h, p.shoulder_share * h, hip, p.shoulder_share * h * 0.5, p.squeeze_share * h, run, p.reach_share * h, false, 0.0)
        } else {
            let Some(k) = t.kind.get(&resolved) else { bail!("no kind {kind:?} in defs/sim/species.toml") };
            let mass = k.mass_kg * size.powi(3);
            let (length, hip) = (k.length_m * size, k.hip_m * size);
            let girth = (mass / (b.density * std::f64::consts::PI * length)).sqrt();
            (&k.common, mass, hip + girth, length, hip, girth.max(b.collide_share * length), k.squeeze_m * size, k.run_mps * size.sqrt(), k.jump_m * size, k.can_fly, k.fly_mps)
        };
        let Some(active) = t.active.get(&common.active) else { bail!("{resolved}: no active pattern {:?} in defs/sim/species.toml", common.active) };
        let walk = if resolved == PERSON { froude_speed(b.froude_walk * 0.45, hip) } else { froude_speed(b.froude_walk, hip) };
        let sneak = if resolved == PERSON { froude_speed(b.froude_sneak * 0.45, hip) } else { froude_speed(b.froude_sneak, hip) };
        let step_up = if resolved == PERSON || resolved == "red_fox" {
            (b.step_share * hip).max(0.22)
        } else if hip >= 0.22 {
            (b.step_share * hip).max(0.19)
        } else if hip >= 0.15 {
            (b.step_share * hip).max(0.18)
        } else {
            (b.step_share * hip).max(0.165)
        };
        Ok(Traits {
            kind: resolved.clone(),
            person: resolved == PERSON,
            age,
            mass,
            height,
            length,
            hip,
            radius,
            squeeze,
            sneak,
            walk,
            run: run.max(walk),
            step_up,
            reach_top: reach_top.max(step_up),
            grips: common.grips.clone(),
            swim: common.swim,
            dig: common.dig,
            active: *active,
            flight: common.flight_m,
            night_gain: common.night_gain,
            acuity: common.acuity_cpd,
            field: common.field_deg.to_radians(),
            hearing_db: common.hearing_db,
            smell: common.smell_m,
            diet: common.diet.clone(),
            defence: common.defence.clone(),
            safe_drop: common.safe_drop_m,
            condition: ideal_condition(),
            can_fly,
            fly_speed,
        })
    }
    pub fn with_condition(mut self, score: f64) -> Traits {
        let b = body_def();
        let k = (1.0 + b.condition_mass * (score - ideal_condition())).max(f64::EPSILON);
        self.mass *= k;
        if !self.person {
            self.radius *= k.sqrt();
        }
        self.condition = score;
        self
    }
    pub fn stage(&self) -> &'static str {
        let b = body_def();
        let at = |m: &std::collections::BTreeMap<String, f64>| m.get(&self.kind).or(m.get("default")).copied().unwrap_or(0.0);
        if self.age < at(&b.adult_age) {
            "young"
        } else if self.age >= at(&b.old_age) {
            "old"
        } else {
            "adult"
        }
    }
    pub fn can_grip(&self, grip: &str) -> bool {
        self.grips.iter().any(|g| g == grip)
    }
    pub fn active_at(&self, sun: f64) -> bool {
        sun >= self.active[0] && sun <= self.active[1]
    }
    pub fn is_diurnal(&self) -> bool {
        self.active[0] >= 0.0 && self.active[1] > 0.0
    }
    pub fn take_off(&self, h: f64) -> f64 {
        (2.0 * body_def().gravity * (h - self.hip).max(self.step_up)).sqrt()
    }
}

pub fn kinds() -> Vec<String> {
    std::iter::once(PERSON.to_string()).chain(table().kind.keys().cloned()).collect()
}
