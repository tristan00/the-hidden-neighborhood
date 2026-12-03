
use crate::species::{Ability, SpeciesDef};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AgeStage {
    Juvenile,
    Subadult,
    Adult,
    Old,
}

impl AgeStage {
    fn size_range(self) -> (f32, f32) {
        match self {
            AgeStage::Juvenile => (0.75, 0.85),
            AgeStage::Subadult => (0.90, 0.95),
            AgeStage::Adult | AgeStage::Old => (1.0, 1.0),
        }
    }

    fn vigor(self) -> f32 {
        match self {
            AgeStage::Juvenile => 0.92,
            AgeStage::Subadult => 0.98,
            AgeStage::Adult => 1.0,
            AgeStage::Old => 0.85,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Individual {
    pub name: String,
    pub species: String,
    pub age: AgeStage,
    pub bcs: u8,
    pub seed: u64,
    pub size: Option<f32>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum TraitsError {
    SpeciesMismatch { individual: String, wanted: String, given: String },
    BadCondition { name: String, bcs: u8 },
    BadSize { name: String, size: f32 },
}

impl std::fmt::Display for TraitsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TraitsError::SpeciesMismatch { individual, wanted, given } => {
                write!(f, "{individual} is a {wanted}, not a {given}")
            }
            TraitsError::BadCondition { name, bcs } => write!(f, "{name}: body condition {bcs} is not in 1..=9"),
            TraitsError::BadSize { name, size } => write!(f, "{name}: size {size} must be in 0.3..=1.5"),
        }
    }
}

impl std::error::Error for TraitsError {}

#[derive(Clone, Debug, PartialEq)]
pub struct Traits {
    pub length_cm: f32,
    pub mass_kg: f32,
    pub girth_mult: f32,
    pub lean: f32,
    pub vigor: f32,
    pub squeeze_cm: f32,
    pub take_off_ms: f32,
    pub run_up_ms: f32,
    pub walk_ms: f32,
    pub run_ms: f32,
    pub abilities: Vec<Ability>,
}

const UPRIGHT_KG_M3: f32 = 120.0;
const STRIDE_SHARE: f32 = 0.22;

fn roll(seed: u64, salt: u64) -> f32 {
    let mut z = seed.wrapping_add(salt.wrapping_mul(0x9E37_79B9_7F4A_7C15)).wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    ((z >> 40) as f32 / (1u64 << 24) as f32) * 2.0 - 1.0
}

impl Traits {
    pub fn jump_windup_s(&self) -> f32 {
        const G: f32 = 9.81;
        let heavy = (self.girth_mult - 1.0).max(0.0);
        let power = self.lean.max(0.01).sqrt() * self.vigor;
        let leg = 0.28 * self.length_m();
        let accel = 5.0 * G * power.max(0.3);
        let push = self.take_off_ms * self.take_off_ms / (2.0 * accel);
        let room = leg + 0.5 * self.length_m();
        let crouch = (leg * ((0.18 + 0.9 * push / room).clamp(0.18, 0.55) + 0.5 * heavy)).min(0.5 * leg * 1.3);
        0.07 + 0.25 * heavy + 0.5 * crouch / self.take_off_ms.max(0.5)
    }

    pub fn derive(def: &SpeciesDef, who: &Individual) -> Result<Traits, TraitsError> {
        if def.id != who.species {
            return Err(TraitsError::SpeciesMismatch { individual: who.name.clone(), wanted: who.species.clone(), given: def.id.clone() });
        }
        if !(1..=9).contains(&who.bcs) {
            return Err(TraitsError::BadCondition { name: who.name.clone(), bcs: who.bcs });
        }
        let (size, vigor_roll) = match who.size {
            Some(s) if s.is_finite() && (0.3..=1.5).contains(&s) => (s, 0.0),
            Some(s) => return Err(TraitsError::BadSize { name: who.name.clone(), size: s }),
            None => {
                let (lo, hi) = who.age.size_range();
                let age_f = lo + (hi - lo) * (roll(who.seed, 1) * 0.5 + 0.5);
                (age_f * (1.0 + 0.05 * roll(who.seed, 2)), 0.04 * roll(who.seed, 3))
            }
        };
        let cond = who.bcs as f32 - 5.0;
        let mass_mult = 1.0 + 0.12 * cond;
        let girth_mult = 1.0 + 0.08 * cond;
        let lean = (1.0 / mass_mult).clamp(0.6, 1.05);
        let vigor = who.age.vigor() * (1.0 + vigor_roll);
        let fit = if cond < -1.0 { (1.0 + 0.14 * (cond + 1.0)).max(0.55) } else { lean.sqrt() };
        let power = fit * vigor;
        Ok(Traits {
            length_cm: def.length_cm * size,
            mass_kg: def.mass_kg * size.powi(3) * mass_mult,
            girth_mult,
            lean,
            vigor,
            squeeze_cm: def.squeeze_cm * size * girth_mult,
            take_off_ms: def.jump_ms * power,
            run_up_ms: (0.25 * def.speed.run).min(1.5) * power,
            walk_ms: def.speed.walk * power,
            run_ms: def.speed.run * power,
            abilities: def.abilities.clone(),
        })
    }

    pub fn gait_ms(&self, run: bool, sneak: bool) -> f32 {
        (if run { self.run_ms } else { self.walk_ms }) * if sneak { super::body::SNEAK_FACTOR } else { 1.0 }
    }

    pub fn length_m(&self) -> f32 {
        self.length_cm / 100.0
    }

    pub fn can(&self, a: Ability) -> bool {
        self.abilities.contains(&a)
    }

    pub fn hop_up_m(&self) -> f32 {
        let reach = if self.can(Ability::Climb) || self.take_off_ms >= 3.5 { 0.55 } else { 0.30 };
        self.take_off_ms * self.take_off_ms / (2.0 * super::judge::G) + reach * self.length_m()
    }

    pub fn upright(&self) -> bool {
        self.mass_kg > UPRIGHT_KG_M3 * self.length_m().powi(3)
    }

    pub fn stride_up_m(&self) -> f32 {
        if self.upright() { self.step_up_m() } else { STRIDE_SHARE * self.length_m() }
    }

    pub fn step_up_m(&self) -> f32 {
        if self.upright() {
            0.45
        } else {
            (0.55 * self.length_m()).min(0.45 * self.hop_up_m()).max(0.08)
        }
    }
}

pub fn roster() -> Vec<Individual> {
    let who = |name: &str, species: &str, age, bcs, seed, size| Individual {
        name: name.to_string(),
        species: species.to_string(),
        age,
        bcs,
        seed,
        size: Some(size),
    };
    vec![
        who("Biscuit", "raccoon", AgeStage::Adult, 8, 101, 1.07),
        who("Pip", "grey_squirrel", AgeStage::Juvenile, 4, 102, 0.80),
        who("Ember", "red_fox", AgeStage::Adult, 4, 103, 1.00),
        who("Moss", "virginia_opossum", AgeStage::Old, 6, 104, 1.00),
        who("Tuck", "brown_rat", AgeStage::Adult, 5, 105, 1.00),
        who("Bramble", "european_hedgehog", AgeStage::Adult, 6, 106, 1.00),
        who("Sable", "striped_skunk", AgeStage::Adult, 5, 107, 1.00),
        who("Hazel", "stone_marten", AgeStage::Adult, 4, 108, 1.00),
        who("Ash", "eurasian_badger", AgeStage::Adult, 6, 109, 1.00),
        who("Juniper", "brushtail_possum", AgeStage::Adult, 5, 110, 1.00),
        who("Wren", "common_ringtail_possum", AgeStage::Subadult, 4, 111, 1.00),
    ]
}
