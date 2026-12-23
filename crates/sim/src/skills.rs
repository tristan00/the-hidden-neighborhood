use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};
use std::sync::OnceLock;

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct GrowthDef {
    pub base_rate: f64,
    pub diminish_power: f64,
    pub min_factor: f64,
    pub milestone_step: f64,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct EffectsDef {
    pub run_speed_max_bonus: f64,
    pub jump_max_bonus: f64,
    pub stamina_drain_max_reduction: f64,
    pub carry_max_bonus: f64,
    pub climb_speed_max_bonus: f64,
    pub stealth_detect_max_reduction: f64,
    pub forage_kcal_max_bonus: f64,
    pub scent_range_max_bonus: f64,
    pub den_heal_max_bonus: f64,
    pub larder_max_bonus: f64,
    pub combat_damage_max_bonus: f64,
    pub combat_nerve_max_bonus: f64,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct SkillRow {
    pub athletics: f64,
    pub strength: f64,
    pub climbing: f64,
    pub stealth: f64,
    pub foraging: f64,
    pub construction: f64,
    pub combat: f64,
}

impl SkillRow {
    fn to_array(&self) -> [f64; 7] {
        [
            self.athletics.clamp(0.0, 100.0),
            self.strength.clamp(0.0, 100.0),
            self.climbing.clamp(0.0, 100.0),
            self.stealth.clamp(0.0, 100.0),
            self.foraging.clamp(0.0, 100.0),
            self.construction.clamp(0.0, 100.0),
            self.combat.clamp(0.0, 100.0),
        ]
    }
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct SpeciesProfile {
    pub start: SkillRow,
    pub cap: SkillRow,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Def {
    pub growth: GrowthDef,
    pub effects: EffectsDef,
    pub aliases: BTreeMap<String, String>,
    pub species: BTreeMap<String, SpeciesProfile>,
}

static D: OnceLock<Def> = OnceLock::new();

pub fn def() -> &'static Def {
    map::defs::once(&D, "sim/skills")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Skill {
    Athletics,
    Strength,
    Climbing,
    Stealth,
    Foraging,
    Construction,
    Combat,
}

impl Skill {
    pub const ALL: [Skill; 7] = [
        Skill::Athletics,
        Skill::Strength,
        Skill::Climbing,
        Skill::Stealth,
        Skill::Foraging,
        Skill::Construction,
        Skill::Combat,
    ];

    pub const fn index(self) -> usize {
        self as usize
    }

    pub const fn label(self) -> &'static str {
        match self {
            Skill::Athletics => "Athletics",
            Skill::Strength => "Strength",
            Skill::Climbing => "Climbing",
            Skill::Stealth => "Stealth",
            Skill::Foraging => "Foraging",
            Skill::Construction => "Construction",
            Skill::Combat => "Combat",
        }
    }

    pub const fn short(self) -> &'static str {
        match self {
            Skill::Athletics => "ATH",
            Skill::Strength => "STR",
            Skill::Climbing => "CLM",
            Skill::Stealth => "STL",
            Skill::Foraging => "FOR",
            Skill::Construction => "CON",
            Skill::Combat => "CMB",
        }
    }

    pub const fn key(self) -> &'static str {
        match self {
            Skill::Athletics => "athletics",
            Skill::Strength => "strength",
            Skill::Climbing => "climbing",
            Skill::Stealth => "stealth",
            Skill::Foraging => "foraging",
            Skill::Construction => "construction",
            Skill::Combat => "combat",
        }
    }

    pub fn parse(s: &str) -> Option<Skill> {
        let k = s.trim().to_ascii_lowercase();
        Skill::ALL.into_iter().find(|sk| sk.key() == k || sk.short().eq_ignore_ascii_case(&k))
    }
}

pub fn canonical_species(species: &str) -> String {
    let norm = species.trim().to_ascii_lowercase().replace([' ', '-'], "_");
    let d = def();
    if d.species.contains_key(&norm) {
        return norm;
    }
    if let Some(target) = d.aliases.get(&norm) {
        if d.species.contains_key(target) {
            return target.clone();
        }
    }
    let tail = format!("_{norm}");
    let mut found = d.species.keys().filter(|k| k.ends_with(&tail));
    if let (Some(k), None) = (found.next(), found.next()) {
        return k.clone();
    }
    "default".to_string()
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SkillSet {
    pub values: [f64; 7],
    pub caps: [f64; 7],
}

impl Default for SkillSet {
    fn default() -> Self {
        Self { values: [20.0; 7], caps: [80.0; 7] }
    }
}

impl SkillSet {
    pub fn for_species(species: &str) -> Self {
        let d = def();
        let key = canonical_species(species);
        let profile = d.species.get(&key).or_else(|| d.species.get("default")).expect("defs/sim/skills.toml missing species.default");
        let caps = profile.cap.to_array();
        let mut values = profile.start.to_array();
        for i in 0..7 {
            values[i] = values[i].clamp(0.0, caps[i]);
        }
        Self { values, caps }
    }

    pub fn get(&self, s: Skill) -> f64 {
        self.values[s.index()]
    }

    pub fn cap(&self, s: Skill) -> f64 {
        self.caps[s.index()]
    }

    pub fn set(&mut self, s: Skill, v: f64) {
        let i = s.index();
        self.values[i] = v.clamp(0.0, self.caps[i]);
    }

    pub fn train(&mut self, s: Skill, amount: f64) -> Option<u32> {
        if !amount.is_finite() || amount <= 0.0 {
            return None;
        }
        let d = def();
        let i = s.index();
        let cur = self.values[i];
        let cap = self.caps[i];
        let headroom = (cap - cur).max(0.0);
        if headroom <= 0.0 {
            return None;
        }
        let frac = (headroom / cap.max(1.0)).clamp(0.0, 1.0);
        let factor = d.growth.min_factor + (1.0 - d.growth.min_factor) * frac.powf(d.growth.diminish_power);
        let gain = (amount * d.growth.base_rate * factor).min(headroom);
        let next = (cur + gain).min(cap);
        self.values[i] = next;
        let step = d.growth.milestone_step.max(1.0);
        let old_band = (cur / step).floor() as u32;
        let new_band = (next / step).floor() as u32;
        if new_band > old_band {
            Some(new_band * step.round() as u32)
        } else {
            None
        }
    }

    fn frac(&self, s: Skill) -> f64 {
        (self.get(s) / 100.0).clamp(0.0, 1.0)
    }

    pub fn run_speed_mult(&self) -> f64 {
        1.0 + self.frac(Skill::Athletics) * def().effects.run_speed_max_bonus
    }

    pub fn jump_mult(&self) -> f64 {
        1.0 + self.frac(Skill::Athletics) * def().effects.jump_max_bonus
    }

    pub fn stamina_drain_mult(&self) -> f64 {
        1.0 - self.frac(Skill::Athletics) * def().effects.stamina_drain_max_reduction
    }

    pub fn carry_bonus(&self) -> f64 {
        self.frac(Skill::Strength) * def().effects.carry_max_bonus
    }

    pub fn climb_speed_mult(&self) -> f64 {
        1.0 + self.frac(Skill::Climbing) * def().effects.climb_speed_max_bonus
    }

    pub fn stealth_detect_mult(&self) -> f64 {
        1.0 - self.frac(Skill::Stealth) * def().effects.stealth_detect_max_reduction
    }

    pub fn forage_kcal_mult(&self) -> f64 {
        1.0 + self.frac(Skill::Foraging) * def().effects.forage_kcal_max_bonus
    }

    pub fn scent_range_mult(&self) -> f64 {
        1.0 + self.frac(Skill::Foraging) * def().effects.scent_range_max_bonus
    }

    pub fn den_heal_mult(&self) -> f64 {
        1.0 + self.frac(Skill::Construction) * def().effects.den_heal_max_bonus
    }

    pub fn larder_bonus(&self) -> f64 {
        self.frac(Skill::Construction) * def().effects.larder_max_bonus
    }

    pub fn combat_damage_mult(&self) -> f64 {
        1.0 + self.frac(Skill::Combat) * def().effects.combat_damage_max_bonus
    }

    pub fn combat_nerve_mult(&self) -> f64 {
        1.0 + self.frac(Skill::Combat) * def().effects.combat_nerve_max_bonus
    }

    pub fn hash_into(&self, h: &mut impl Hasher) {
        for v in self.values {
            let clean = if v == 0.0 { 0.0 } else { v };
            clean.to_bits().hash(h);
        }
        for c in self.caps {
            let clean = if c == 0.0 { 0.0 } else { c };
            clean.to_bits().hash(h);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::hash_map::DefaultHasher;
    use std::path::PathBuf;

    fn init_defs() {
        map::defs::init(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
    }

    #[test]
    fn every_species_in_species_toml_has_profile_and_aliases_resolve() {
        init_defs();
        let d = def();
        let tbl = crate::mind::traits::table();
        for sp in tbl.kind.keys() {
            assert!(d.species.contains_key(sp), "missing skills profile for {sp}");
            let set = SkillSet::for_species(sp);
            for sk in Skill::ALL {
                assert!(set.get(sk) <= set.cap(sk), "{sp} {sk:?} start exceeds cap");
                assert!(set.cap(sk) <= 100.0);
            }
        }
        assert!(d.species.contains_key("person"));
        assert_eq!(SkillSet::for_species("fox"), SkillSet::for_species("red_fox"));
        assert_eq!(SkillSet::for_species("opossum"), SkillSet::for_species("virginia_opossum"));
        assert_eq!(SkillSet::for_species("skunk"), SkillSet::for_species("striped_skunk"));
        assert_eq!(SkillSet::for_species("badger"), SkillSet::for_species("eurasian_badger"));
        assert_eq!(SkillSet::for_species("marten"), SkillSet::for_species("stone_marten"));
        assert_eq!(SkillSet::for_species("hedgehog"), SkillSet::for_species("european_hedgehog"));
        assert_eq!(SkillSet::for_species("unknown_critter"), SkillSet::for_species("default"));
    }

    #[test]
    fn species_differentiation_is_authentic() {
        init_defs();
        let fox = SkillSet::for_species("red_fox");
        let badger = SkillSet::for_species("eurasian_badger");
        let squirrel = SkillSet::for_species("grey_squirrel");
        let raccoon = SkillSet::for_species("raccoon");
        let hedgehog = SkillSet::for_species("european_hedgehog");
        let rat = SkillSet::for_species("brown_rat");
        let marten = SkillSet::for_species("stone_marten");

        assert!(fox.get(Skill::Athletics) > badger.get(Skill::Athletics));
        assert!(fox.cap(Skill::Climbing) < squirrel.cap(Skill::Climbing));
        assert!(badger.get(Skill::Strength) > squirrel.get(Skill::Strength));
        assert!(badger.cap(Skill::Construction) > fox.cap(Skill::Construction));
        assert!(squirrel.get(Skill::Climbing) > badger.get(Skill::Climbing));
        assert!(raccoon.get(Skill::Foraging) > fox.get(Skill::Foraging));
        assert!(hedgehog.get(Skill::Foraging) > hedgehog.get(Skill::Climbing));
        assert!(rat.get(Skill::Stealth) > badger.get(Skill::Stealth));
        assert!(marten.cap(Skill::Climbing) > fox.cap(Skill::Climbing));
    }

    #[test]
    fn train_obeys_diminishing_returns_cap_and_milestones() {
        init_defs();
        let mut s = SkillSet::for_species("red_fox");
        let cap = s.cap(Skill::Climbing);
        let v0 = s.get(Skill::Climbing);
        s.train(Skill::Climbing, 5.0);
        let gain_early = s.get(Skill::Climbing) - v0;
        let v1 = s.get(Skill::Climbing);
        s.train(Skill::Climbing, 5.0);
        let gain_mid = s.get(Skill::Climbing) - v1;
        assert!(gain_early > gain_mid && gain_mid > 0.0);

        let mut milestones = vec![];
        for _ in 0..200 {
            if let Some(m) = s.train(Skill::Climbing, 5.0) {
                milestones.push(m);
            }
        }
        assert_eq!(s.get(Skill::Climbing), cap);
        assert!(milestones.contains(&20));
        assert!(milestones.contains(&30));
        assert!(milestones.contains(&40));
        assert_eq!(s.train(Skill::Climbing, 10.0), None);
        assert_eq!(s.get(Skill::Climbing), cap);
    }

    #[test]
    fn effect_multipliers_scale_monotonically_with_skill() {
        init_defs();
        let low = SkillSet { values: [10.0; 7], caps: [100.0; 7] };
        let mid = SkillSet { values: [50.0; 7], caps: [100.0; 7] };
        let high = SkillSet { values: [95.0; 7], caps: [100.0; 7] };

        assert!(low.run_speed_mult() < mid.run_speed_mult() && mid.run_speed_mult() < high.run_speed_mult());
        assert!(low.jump_mult() < mid.jump_mult() && mid.jump_mult() < high.jump_mult());
        assert!(low.stamina_drain_mult() > mid.stamina_drain_mult() && mid.stamina_drain_mult() > high.stamina_drain_mult());
        assert!(low.carry_bonus() < mid.carry_bonus() && mid.carry_bonus() < high.carry_bonus());
        assert!(low.climb_speed_mult() < mid.climb_speed_mult() && mid.climb_speed_mult() < high.climb_speed_mult());
        assert!(low.stealth_detect_mult() > mid.stealth_detect_mult() && mid.stealth_detect_mult() > high.stealth_detect_mult());
        assert!(low.forage_kcal_mult() < mid.forage_kcal_mult() && mid.forage_kcal_mult() < high.forage_kcal_mult());
        assert!(low.scent_range_mult() < mid.scent_range_mult() && mid.scent_range_mult() < high.scent_range_mult());
        assert!(low.den_heal_mult() < mid.den_heal_mult() && mid.den_heal_mult() < high.den_heal_mult());
        assert!(low.larder_bonus() < mid.larder_bonus() && mid.larder_bonus() < high.larder_bonus());
        assert!(low.combat_damage_mult() < mid.combat_damage_mult() && mid.combat_damage_mult() < high.combat_damage_mult());
        assert!(low.combat_nerve_mult() < mid.combat_nerve_mult() && mid.combat_nerve_mult() < high.combat_nerve_mult());
    }

    #[test]
    fn hash_into_is_deterministic_and_sensitive() {
        init_defs();
        let a = SkillSet::for_species("red_fox");
        let b = SkillSet::for_species("red_fox");
        let mut c = SkillSet::for_species("red_fox");
        c.train(Skill::Athletics, 2.0);
        let hash = |ss: &SkillSet| {
            let mut h = DefaultHasher::new();
            ss.hash_into(&mut h);
            h.finish()
        };
        assert_eq!(hash(&a), hash(&b));
        assert_ne!(hash(&a), hash(&c));
    }
}
