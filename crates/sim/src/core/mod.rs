
pub mod command;
pub mod hash;
pub mod ids;
pub mod rng;

use std::fmt;

pub const TICKS_PER_SECOND: u32 = 20;

pub const DT: f32 = 1.0 / TICKS_PER_SECOND as f32;

#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    pub tick: u64,
    pub kind: EventKind,
}

#[derive(Clone, Debug, PartialEq)]
pub enum EventKind {
    DaySkipped { from_day: u32, to_day: u32, ticks: u32 },
    AlertChanged { who: crate::EntityId, to: crate::humans::Alert },
    PlayerCaught { by: crate::EntityId },
    DefenceAdded {
        household: usize,
        place: crate::humans::defence::Place,
        defence: crate::humans::defence::Defence,
    },
    EatStarted { who: crate::EntityId, thing: u32 },
}

#[derive(Clone, Debug, PartialEq)]
pub enum SimError {
    InvalidMap(String),
    InvalidCommand(String),
    NotInactive,
    RunOver,
    InvalidData(String),
}

impl fmt::Display for SimError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SimError::InvalidMap(m) => write!(f, "invalid map: {m}"),
            SimError::InvalidCommand(m) => write!(f, "invalid command: {m}"),
            SimError::NotInactive => write!(f, "cannot skip: species is in its active hours"),
            SimError::RunOver => write!(f, "the run is over"),
            SimError::InvalidData(m) => write!(f, "invalid data: {m}"),
        }
    }
}
impl std::error::Error for SimError {}
