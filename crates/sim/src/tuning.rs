//! Survival tuning, loaded from `assets/data/tuning.ron` text (sim does no file IO; the bundled copy is
//! compiled in, tests can pass their own text). Every error names the section and field.

use std::fmt;

use crate::ron::{self, RonError, Value};
use crate::species::Species;

const BUNDLED: &str = include_str!("../../../assets/data/tuning.ron");

#[derive(Clone, Debug, PartialEq)]
pub enum TuningError {
    Parse(RonError),
    Invalid(String),
}

impl fmt::Display for TuningError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TuningError::Parse(e) => write!(f, "tuning parse error: {e}"),
            TuningError::Invalid(m) => write!(f, "invalid tuning: {m}"),
        }
    }
}
impl std::error::Error for TuningError {}

#[derive(Clone, Debug, PartialEq)]
pub struct Needs {
    pub hunger_per_hour: f32,
    pub thirst_per_hour: f32,
    pub fatigue_per_hour: f32,
    pub warmth_per_hour: f32,
    pub run_fatigue_factor: f32,
    pub rest_drain_factor: f32,
    pub starving_at: f32,
    pub starvation_clears_below: f32,
    pub dehydrated_at: f32,
    pub exhausted_at: f32,
    pub den_warmth_per_hour: f32,
    pub den_rest_per_hour: f32,
    pub open_rest_per_hour: f32,
    pub sleep_rest_per_hour: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SpeciesRates {
    pub id: String,
    pub hunger: f32,
    pub thirst: f32,
    pub fatigue: f32,
    pub warmth: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Sources {
    pub meal: f32,
    pub drink: f32,
    pub reach_m: f32,
    pub full_below: f32,
    pub bin_stock: u32,
    pub dumpster_stock: u32,
    pub tree_stock: u32,
    pub garden_stock: u32,
    pub pet_bowl_stock: u32,
    pub takeaway_stock: u32,
    pub puddle_count: u32,
    pub puddle_stock: u32,
    pub regrow_per_day: u32,
    pub eat_noise_m: f32,
    pub dirty_sick_permille: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Health {
    pub starve_damage_per_hour: f32,
    pub thirst_damage_per_hour: f32,
    pub exposure_damage_per_hour: f32,
    pub exhaustion_damage_per_hour: f32,
    pub infection_damage_per_hour: f32,
    pub poison_damage_per_hour: f32,
    pub rest_heal_per_hour: f32,
    pub badly_hurt_below: f32,
    pub limp_speed_factor: f32,
    pub starving_speed_factor: f32,
    pub mange_warmth_factor: f32,
    pub limp_hours: f32,
    pub mange_hours: f32,
    pub infection_hours: f32,
    pub poisoning_hours: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Capture {
    pub days_min: u32,
    pub days_max: u32,
    pub health_after: f32,
    pub need_cap: f32,
    pub ailments_min: u32,
    pub ailments_max: u32,
    pub pet_catch_range_m: f32,
    pub vigilance_per_capture: f32,
    pub vigilance_max: f32,
    pub trust_loss_per_day: f32,
    pub unsafe_found_permille_per_hour: u32,
    pub unsafe_rest_factor: f32,
    pub den_reach_m: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Tuning {
    pub season_days: u32,
    pub needs: Needs,
    pub species: Vec<SpeciesRates>,
    pub sources: Sources,
    pub health: Health,
    pub capture: Capture,
}

fn bad<T>(m: String) -> Result<T, TuningError> {
    Err(TuningError::Invalid(m))
}

/// A struct value being read: tracks its name for error messages and rejects unknown/missing fields.
struct Sect<'a> {
    v: &'a Value,
    ctx: String,
}

impl<'a> Sect<'a> {
    fn new(v: &'a Value, ctx: &str, allowed: &[&str]) -> Result<Sect<'a>, TuningError> {
        let Some(fields) = v.fields() else { return bad(format!("{ctx}: expected a struct")) };
        for (k, _) in fields {
            if !allowed.contains(&k.as_str()) {
                return bad(format!("{ctx}: unknown field '{k}'"));
            }
        }
        for a in allowed {
            if v.field(a).is_none() {
                return bad(format!("{ctx}: missing field '{a}'"));
            }
        }
        Ok(Sect { v, ctx: ctx.to_string() })
    }
    fn sub(&self, name: &str, allowed: &[&str]) -> Result<Sect<'a>, TuningError> {
        let v = self.v.field(name).expect("field presence checked in new");
        Sect::new(v, &format!("{}.{name}", self.ctx), allowed)
    }
    fn f64(&self, name: &str) -> Result<f64, TuningError> {
        match self.v.field(name).and_then(Value::as_f64) {
            Some(n) if n.is_finite() => Ok(n),
            Some(_) => bad(format!("{}.{name}: must be finite", self.ctx)),
            None => bad(format!("{}.{name}: expected a number", self.ctx)),
        }
    }
    /// A number that must be `>= 0`.
    fn nonneg(&self, name: &str) -> Result<f32, TuningError> {
        let n = self.f64(name)?;
        if n < 0.0 {
            return bad(format!("{}.{name}: must be >= 0, got {n}", self.ctx));
        }
        Ok(n as f32)
    }
    /// A number that must be `> 0`.
    fn pos(&self, name: &str) -> Result<f32, TuningError> {
        let n = self.nonneg(name)?;
        if n <= 0.0 {
            return bad(format!("{}.{name}: must be > 0", self.ctx));
        }
        Ok(n)
    }
    /// A number in `0..=1`.
    fn frac(&self, name: &str) -> Result<f32, TuningError> {
        let n = self.nonneg(name)?;
        if n > 1.0 {
            return bad(format!("{}.{name}: must be within 0..=1, got {n}", self.ctx));
        }
        Ok(n)
    }
    fn whole(&self, name: &str) -> Result<u32, TuningError> {
        let n = self.f64(name)?;
        if n.fract() != 0.0 || !(0.0..=1_000_000.0).contains(&n) {
            return bad(format!("{}.{name}: expected a whole number 0..=1000000, got {n}", self.ctx));
        }
        Ok(n as u32)
    }
}

impl Tuning {
    /// The tuning compiled in from `assets/data/tuning.ron`.
    pub fn bundled() -> Tuning {
        Tuning::load(BUNDLED).expect("bundled tuning.ron is valid (guarded by a test)")
    }

    /// Parse and validate `tuning.ron` text.
    pub fn load(text: &str) -> Result<Tuning, TuningError> {
        let root = ron::parse(text).map_err(TuningError::Parse)?;
        let r = Sect::new(&root, "Tuning", &["season_days", "needs", "species", "sources", "health", "capture"])?;
        let season_days = r.whole("season_days")?;
        if season_days == 0 {
            return bad("Tuning.season_days: must be at least 1".into());
        }

        let n = r.sub(
            "needs",
            &[
                "hunger_per_hour", "thirst_per_hour", "fatigue_per_hour", "warmth_per_hour", "run_fatigue_factor",
                "rest_drain_factor", "starving_at", "starvation_clears_below", "dehydrated_at", "exhausted_at",
                "den_warmth_per_hour", "den_rest_per_hour", "open_rest_per_hour", "sleep_rest_per_hour",
            ],
        )?;
        let needs = Needs {
            hunger_per_hour: n.pos("hunger_per_hour")?,
            thirst_per_hour: n.pos("thirst_per_hour")?,
            fatigue_per_hour: n.pos("fatigue_per_hour")?,
            warmth_per_hour: n.pos("warmth_per_hour")?,
            run_fatigue_factor: n.nonneg("run_fatigue_factor")?,
            rest_drain_factor: n.frac("rest_drain_factor")?,
            starving_at: n.frac("starving_at")?,
            starvation_clears_below: n.frac("starvation_clears_below")?,
            dehydrated_at: n.frac("dehydrated_at")?,
            exhausted_at: n.frac("exhausted_at")?,
            den_warmth_per_hour: n.nonneg("den_warmth_per_hour")?,
            den_rest_per_hour: n.nonneg("den_rest_per_hour")?,
            open_rest_per_hour: n.nonneg("open_rest_per_hour")?,
            sleep_rest_per_hour: n.pos("sleep_rest_per_hour")?,
        };
        if needs.starving_at <= 0.0 || needs.starving_at >= 1.0 || needs.dehydrated_at <= 0.0 || needs.dehydrated_at >= 1.0 {
            return bad("needs: starving_at and dehydrated_at must be strictly between 0 and 1".into());
        }
        if needs.starvation_clears_below >= needs.starving_at {
            return bad("needs.starvation_clears_below must be below starving_at".into());
        }

        let mut species = Vec::new();
        let Some(list) = root.field("species").and_then(Value::as_list) else {
            return bad("Tuning.species: expected a list".into());
        };
        for (i, v) in list.iter().enumerate() {
            let s = Sect::new(v, &format!("species[{i}]"), &["id", "hunger", "thirst", "fatigue", "warmth"])?;
            let id = match v.field("id").and_then(Value::as_str) {
                Some(s) => s.to_string(),
                None => return bad(format!("species[{i}].id: expected a string")),
            };
            if species.iter().any(|r: &SpeciesRates| r.id == id) {
                return bad(format!("species '{id}' listed twice"));
            }
            species.push(SpeciesRates {
                id,
                hunger: s.pos("hunger")?,
                thirst: s.pos("thirst")?,
                fatigue: s.pos("fatigue")?,
                warmth: s.pos("warmth")?,
            });
        }
        for sp in Species::ALL {
            if !species.iter().any(|r| r.id == sp.data_id()) {
                return bad(format!("species: no rates for playable species '{}'", sp.data_id()));
            }
        }
        for r in &species {
            if !Species::ALL.iter().any(|sp| sp.data_id() == r.id) {
                return bad(format!("species: '{}' is not a playable species", r.id));
            }
        }

        let s = r.sub(
            "sources",
            &[
                "meal", "drink", "reach_m", "full_below", "bin_stock", "dumpster_stock", "tree_stock", "garden_stock",
                "pet_bowl_stock", "takeaway_stock", "puddle_count", "puddle_stock", "regrow_per_day", "eat_noise_m",
                "dirty_sick_permille",
            ],
        )?;
        let sources = Sources {
            meal: s.pos("meal")?,
            drink: s.pos("drink")?,
            reach_m: s.pos("reach_m")?,
            full_below: s.frac("full_below")?,
            bin_stock: s.whole("bin_stock")?,
            dumpster_stock: s.whole("dumpster_stock")?,
            tree_stock: s.whole("tree_stock")?,
            garden_stock: s.whole("garden_stock")?,
            pet_bowl_stock: s.whole("pet_bowl_stock")?,
            takeaway_stock: s.whole("takeaway_stock")?,
            puddle_count: s.whole("puddle_count")?,
            puddle_stock: s.whole("puddle_stock")?,
            regrow_per_day: s.whole("regrow_per_day")?,
            eat_noise_m: s.pos("eat_noise_m")?,
            dirty_sick_permille: s.whole("dirty_sick_permille")?,
        };
        if sources.dirty_sick_permille > 1000 {
            return bad("sources.dirty_sick_permille: at most 1000".into());
        }

        let h = r.sub(
            "health",
            &[
                "starve_damage_per_hour", "thirst_damage_per_hour", "exposure_damage_per_hour",
                "exhaustion_damage_per_hour", "infection_damage_per_hour", "poison_damage_per_hour",
                "rest_heal_per_hour", "badly_hurt_below", "limp_speed_factor", "starving_speed_factor",
                "mange_warmth_factor", "limp_hours", "mange_hours", "infection_hours", "poisoning_hours",
            ],
        )?;
        let health = Health {
            starve_damage_per_hour: h.pos("starve_damage_per_hour")?,
            thirst_damage_per_hour: h.pos("thirst_damage_per_hour")?,
            exposure_damage_per_hour: h.nonneg("exposure_damage_per_hour")?,
            exhaustion_damage_per_hour: h.nonneg("exhaustion_damage_per_hour")?,
            infection_damage_per_hour: h.nonneg("infection_damage_per_hour")?,
            poison_damage_per_hour: h.nonneg("poison_damage_per_hour")?,
            rest_heal_per_hour: h.pos("rest_heal_per_hour")?,
            badly_hurt_below: h.frac("badly_hurt_below")?,
            limp_speed_factor: h.pos("limp_speed_factor")?,
            starving_speed_factor: h.pos("starving_speed_factor")?,
            mange_warmth_factor: h.pos("mange_warmth_factor")?,
            limp_hours: h.pos("limp_hours")?,
            mange_hours: h.pos("mange_hours")?,
            infection_hours: h.pos("infection_hours")?,
            poisoning_hours: h.pos("poisoning_hours")?,
        };
        if health.badly_hurt_below <= 0.0 {
            return bad("health.badly_hurt_below: must be > 0".into());
        }
        if health.limp_speed_factor > 1.0 || health.starving_speed_factor > 1.0 {
            return bad("health: speed factors must be <= 1".into());
        }

        let c = r.sub(
            "capture",
            &[
                "days_min", "days_max", "health_after", "need_cap", "ailments_min", "ailments_max",
                "pet_catch_range_m", "vigilance_per_capture", "vigilance_max", "trust_loss_per_day",
                "unsafe_found_permille_per_hour", "unsafe_rest_factor", "den_reach_m",
            ],
        )?;
        let capture = Capture {
            days_min: c.whole("days_min")?,
            days_max: c.whole("days_max")?,
            health_after: c.frac("health_after")?,
            need_cap: c.frac("need_cap")?,
            ailments_min: c.whole("ailments_min")?,
            ailments_max: c.whole("ailments_max")?,
            pet_catch_range_m: c.pos("pet_catch_range_m")?,
            vigilance_per_capture: c.nonneg("vigilance_per_capture")?,
            vigilance_max: c.nonneg("vigilance_max")?,
            trust_loss_per_day: c.nonneg("trust_loss_per_day")?,
            unsafe_found_permille_per_hour: c.whole("unsafe_found_permille_per_hour")?,
            unsafe_rest_factor: c.frac("unsafe_rest_factor")?,
            den_reach_m: c.pos("den_reach_m")?,
        };
        if capture.days_min == 0 || capture.days_min > capture.days_max {
            return bad("capture: need 1 <= days_min <= days_max".into());
        }
        if capture.ailments_min > capture.ailments_max || capture.ailments_max > 4 {
            return bad("capture: need ailments_min <= ailments_max <= 4".into());
        }
        if capture.unsafe_found_permille_per_hour > 1000 {
            return bad("capture.unsafe_found_permille_per_hour: at most 1000".into());
        }
        if capture.health_after >= health.badly_hurt_below || capture.health_after <= 0.0 {
            return bad(format!(
                "capture.health_after ({}) must be above 0 and below health.badly_hurt_below ({}): capture leaves you badly hurt",
                capture.health_after, health.badly_hurt_below
            ));
        }
        if capture.need_cap <= 0.0 {
            return bad("capture.need_cap: must be > 0".into());
        }
        Ok(Tuning { season_days, needs, species, sources, health, capture })
    }

    /// Rate multipliers for a playable species.
    pub fn rates(&self, species: Species) -> &SpeciesRates {
        self.species
            .iter()
            .find(|r| r.id == species.data_id())
            .expect("load() guarantees every playable species has rates")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_tuning_loads() {
        let t = Tuning::bundled();
        assert_eq!(t.season_days, 60);
        for sp in Species::ALL {
            assert!(t.rates(sp).hunger > 0.0);
        }
    }

    fn with(from: &str, to: &str) -> Result<Tuning, TuningError> {
        assert!(BUNDLED.contains(from), "test needle '{from}' missing");
        Tuning::load(&BUNDLED.replacen(from, to, 1))
    }

    #[test]
    fn rejects_bad_tuning_explicitly() {
        assert!(matches!(Tuning::load("Tuning("), Err(TuningError::Parse(_))));
        let e = with("season_days: 60", "season_days: 0").unwrap_err().to_string();
        assert!(e.contains("season_days"), "{e}");
        let e = with("hunger_per_hour: 0.035", "hunger_per_hour: -1.0").unwrap_err().to_string();
        assert!(e.contains("needs.hunger_per_hour"), "{e}");
        let e = with("health_after: 0.3", "health_after: 0.5").unwrap_err().to_string();
        assert!(e.contains("badly hurt"), "{e}");
        let e = with("days_min: 2", "days_min: 5").unwrap_err().to_string();
        assert!(e.contains("days_min"), "{e}");
        let e = with("(id: \"brown_rat\", hunger: 1.4, thirst: 1.3, fatigue: 1.0, warmth: 1.4),", "").unwrap_err().to_string();
        assert!(e.contains("brown_rat"), "{e}");
        let e = with("meal: 0.35,", "meal: 0.35, bogus: 1,").unwrap_err().to_string();
        assert!(e.contains("bogus"), "{e}");
        let e = with("exhausted_at: 0.85,", "").unwrap_err().to_string();
        assert!(e.contains("exhausted_at"), "{e}");
    }
}
