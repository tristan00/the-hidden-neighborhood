//! First-hour pacing knobs (`assets/data/pacing.ron`, documented in docs/pacing.md).
//!
//! The first days are lonely, tense survival: the animal starts hungry and thirsty, and the crew keep their
//! distance from a stranger until `first_contact_day`. Everything else about the first hour comes from the
//! survival, human and den tuning, which docs/pacing.md records alongside these values.

use std::fmt;
use std::sync::OnceLock;

use crate::ron::{self, RonError, Value};

const PACING_DATA: &str = include_str!("../../../assets/data/pacing.ron");

#[derive(Clone, Debug, PartialEq)]
pub struct Pacing {
    /// Hunger on the first tick, 0 (full) .. below starving.
    pub start_hunger: f32,
    /// Thirst on the first tick.
    pub start_thirst: f32,
    /// No crew animal can be met before this day.
    pub first_contact_day: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PacingError {
    Parse(RonError),
    Invalid(String),
}

impl fmt::Display for PacingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PacingError::Parse(e) => write!(f, "pacing data parse error: {e}"),
            PacingError::Invalid(m) => write!(f, "invalid pacing data: {m}"),
        }
    }
}

impl std::error::Error for PacingError {}

fn num(v: &Value, name: &str) -> Result<f64, PacingError> {
    v.field(name)
        .ok_or_else(|| PacingError::Invalid(format!("missing field '{name}'")))?
        .as_f64()
        .ok_or_else(|| PacingError::Invalid(format!("{name}: expected a number")))
}

impl Pacing {
    /// The bundled pacing (embedded at build time).
    pub fn bundled() -> &'static Pacing {
        static P: OnceLock<Pacing> = OnceLock::new();
        P.get_or_init(|| Pacing::load(PACING_DATA).expect("assets/data/pacing.ron is valid"))
    }

    /// Parse and validate. `start_*` must be in `0.0..=0.6` (well short of starving); `first_contact_day`
    /// in `1..=15` (the vision has the crew forming from about day 10-15).
    pub fn load(text: &str) -> Result<Pacing, PacingError> {
        let root = ron::parse(text).map_err(PacingError::Parse)?;
        let Some(fields) = root.fields() else { return Err(PacingError::Invalid("expected Pacing(..)".into())) };
        for (k, _) in fields {
            if !["start_hunger", "start_thirst", "first_contact_day"].contains(&k.as_str()) {
                return Err(PacingError::Invalid(format!("unknown field '{k}'")));
            }
        }
        let (h, t, d) = (num(&root, "start_hunger")?, num(&root, "start_thirst")?, num(&root, "first_contact_day")?);
        for (name, v) in [("start_hunger", h), ("start_thirst", t)] {
            if !(0.0..=0.6).contains(&v) {
                return Err(PacingError::Invalid(format!("{name} must be in 0.0..=0.6, got {v}")));
            }
        }
        if d.fract() != 0.0 || !(1.0..=15.0).contains(&d) {
            return Err(PacingError::Invalid(format!("first_contact_day must be a whole number in 1..=15, got {d}")));
        }
        Ok(Pacing { start_hunger: h as f32, start_thirst: t as f32, first_contact_day: d as u32 })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_pacing_loads() {
        let p = Pacing::bundled();
        assert!(p.start_hunger > 0.0 && p.start_thirst > 0.0, "the animal starts hungry");
        assert!((5..=10).contains(&p.first_contact_day), "first contact by about day 10");
    }

    #[test]
    fn bad_pacing_is_rejected_with_a_reason() {
        let ok = "Pacing(start_hunger: 0.2, start_thirst: 0.2, first_contact_day: 5)";
        assert!(Pacing::load(ok).is_ok());
        let e = |t: &str| Pacing::load(t).unwrap_err().to_string();
        assert!(e("Pacing(start_hunger: 0.9, start_thirst: 0.2, first_contact_day: 5)").contains("start_hunger"));
        assert!(e("Pacing(start_hunger: 0.2, start_thirst: -1.0, first_contact_day: 5)").contains("start_thirst"));
        assert!(e("Pacing(start_hunger: 0.2, start_thirst: 0.2, first_contact_day: 0)").contains("first_contact_day"));
        assert!(e("Pacing(start_hunger: 0.2, start_thirst: 0.2, first_contact_day: 2.5)").contains("whole"));
        assert!(e("Pacing(start_hunger: 0.2, start_thirst: 0.2)").contains("missing field 'first_contact_day'"));
        assert!(e("Pacing(start_hunger: 0.2, start_thirst: 0.2, first_contact_day: 5, bonus: 1)").contains("unknown field"));
        assert!(e("Pacing(").contains("parse error"));
    }
}
