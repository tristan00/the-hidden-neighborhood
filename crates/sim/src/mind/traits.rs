//! What a body is, for people and animals alike: one table of kinds (`defs/sim/species.toml`) and
//! one derivation of an individual's size, speeds, reach and senses from its kind, age and a size
//! factor. Speeds come from the Froude number and the hip height, so every kind walks and runs by
//! the same rule; shape from mass, length and body density.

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
    #[serde(flatten)]
    pub common: Common,
}

/// what people and animals share in the table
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
    /// the body condition scale's ends (1-9)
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

/// the middle of the body condition scale (defs/sim/body.toml condition_scale)
pub fn ideal_condition() -> f64 {
    let [lo, hi] = body_def().condition_scale;
    (lo + hi) / 2.0
}

/// one individual's body and senses
#[derive(Clone, Debug)]
pub struct Traits {
    pub kind: String,
    pub person: bool,
    pub age: f64,
    pub mass: f64,
    /// standing height of the top of the body (m)
    pub height: f64,
    pub length: f64,
    pub hip: f64,
    /// the disc a body takes on the ground
    pub radius: f64,
    pub squeeze: f64,
    pub sneak: f64,
    pub walk: f64,
    pub run: f64,
    /// highest top it steps onto without jumping
    pub step_up: f64,
    /// highest top it gets onto by jumping and pulling up
    pub reach_top: f64,
    pub grips: Vec<String>,
    pub swim: bool,
    pub dig: bool,
    /// sun elevations (degrees) between which it is out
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
    /// body condition, 1 (emaciated) to 9 (obese), 5 ideal
    pub condition: f64,
}

/// linear interpolation in an (x, y) table sorted by x, held flat beyond its ends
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

/// speed at a Froude number for a leg (hip height) length
fn froude_speed(fr: f64, hip: f64) -> f64 {
    (fr * body_def().gravity * hip).sqrt()
}

/// the size factor of an individual from a draw in 0..1: the kind's mean times 1 +- the spread
/// a body condition score from a standard normal draw: about the ideal, rounded, within 1-9
pub fn condition_score(normal: f64) -> f64 {
    let [lo, hi] = body_def().condition_scale;
    (ideal_condition() + body_def().condition_sd * normal).round().clamp(lo, hi)
}

pub fn size_factor(draw: f64) -> f64 {
    1.0 + body_def().size_spread * (draw * 2.0 - 1.0)
}

impl Traits {
    /// an individual of `kind` at `age` years (people) with linear size `size` times the mean
    pub fn of(kind: &str, age: f64, size: f64) -> Result<Traits> {
        let t = table();
        let b = body_def();
        let (common, mass, height, length, hip, radius, squeeze, run, reach_top) = if kind == PERSON {
            let p = &t.person;
            let h = interp(&p.height_by_age, age) * size;
            let mass = interp(&p.bmi_by_age, age) * h * h;
            let hip = p.hip_share * h;
            let run = froude_speed(b.froude_run, hip);
            (&p.common, mass, h, p.shoulder_share * h, hip, p.shoulder_share * h * 0.5, p.squeeze_share * h, run, p.reach_share * h)
        } else {
            let Some(k) = t.kind.get(kind) else { bail!("no kind {kind:?} in defs/sim/species.toml") };
            let mass = k.mass_kg * size.powi(3);
            let (length, hip) = (k.length_m * size, k.hip_m * size);
            let girth = (mass / (b.density * std::f64::consts::PI * length)).sqrt();
            (&k.common, mass, hip + girth, length, hip, girth.max(b.collide_share * length), k.squeeze_m * size, k.run_mps * size.sqrt(), k.jump_m * size)
        };
        let Some(active) = t.active.get(&common.active) else { bail!("{kind}: no active pattern {:?} in defs/sim/species.toml", common.active) };
        Ok(Traits {
            kind: kind.to_string(),
            person: kind == PERSON,
            age,
            mass,
            height,
            length,
            hip,
            radius,
            squeeze,
            sneak: froude_speed(b.froude_sneak, hip),
            walk: froude_speed(b.froude_walk, hip),
            run: run.max(froude_speed(b.froude_walk, hip)),
            step_up: b.step_share * hip,
            reach_top: reach_top.max(b.step_share * hip),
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
        })
    }
    /// the same body at a body condition score: heavier or lighter by condition_mass a point from
    /// the ideal, its girth (and the disc it takes) with the square root of the mass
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
    /// young, adult or old by age (body.toml adult_age, old_age)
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
    /// whether it is out at this sun elevation
    pub fn active_at(&self, sun: f64) -> bool {
        sun >= self.active[0] && sun <= self.active[1]
    }
    /// take-off speed to lift the body from its hip to a top `h` over its feet
    pub fn take_off(&self, h: f64) -> f64 {
        (2.0 * body_def().gravity * (h - self.hip).max(self.step_up)).sqrt()
    }
}

pub fn kinds() -> Vec<String> {
    std::iter::once(PERSON.to_string()).chain(table().kind.keys().cloned()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn people_and_animals_from_one_table() {
        map::defs::init(&map::defs::test_root());
        for k in kinds() {
            let t = Traits::of(&k, 35.0, 1.0).unwrap();
            assert!(t.walk > 0.0 && t.run >= t.walk && t.sneak < t.walk, "{k}");
            assert!(t.radius > 0.0 && t.height > t.hip && t.reach_top >= t.step_up, "{k}");
        }
        let adult = Traits::of(PERSON, 35.0, 1.0).unwrap();
        // a person walks at about 1.3-1.5 m/s (Bohannon 1997: 1.36 comfortable) and weighs 60-80 kg
        assert!((1.2..1.6).contains(&adult.walk), "{}", adult.walk);
        assert!((60.0..80.0).contains(&adult.mass), "{}", adult.mass);
        let child = Traits::of(PERSON, 6.0, 1.0).unwrap();
        assert!(child.height < 1.3 && child.walk < adult.walk);
        let rat = Traits::of("brown_rat", 1.0, 1.0).unwrap();
        let fox = Traits::of("red_fox", 3.0, 1.0).unwrap();
        assert!(rat.squeeze < fox.squeeze && fox.reach_top > 1.8 && rat.can_grip("pipe") && !fox.can_grip("pipe"));
        assert!(Traits::of("unicorn", 1.0, 1.0).is_err());
        assert!(fox.active_at(-10.0) && !fox.active_at(30.0));
    }
}
