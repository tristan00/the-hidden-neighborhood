
use std::fmt;
use std::sync::OnceLock;

use sim::ron::{self, RonError, Value};

const PACING_DATA: &str = include_str!("../../../assets/data/pacing.ron");

#[derive(Clone, Debug, PartialEq)]
pub struct Pacing {
    pub start_hunger: f32,
    pub start_thirst: f32,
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
    pub fn bundled() -> &'static Pacing {
        static P: OnceLock<Pacing> = OnceLock::new();
        P.get_or_init(|| Pacing::load(PACING_DATA).expect("assets/data/pacing.ron is valid"))
    }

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
