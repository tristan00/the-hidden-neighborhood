//! Core: tick constants, errors, journal events, and the submodules for
//! commands, ids, rng, hashing and the action log.

pub mod command;
pub mod hash;
pub mod ids;
pub mod log;
pub mod rng;

use std::fmt;

/// The sim advances at a fixed 20 Hz.
pub const TICKS_PER_SECOND: u32 = 20;

/// Seconds of sim time per tick.
pub const DT: f32 = 1.0 / TICKS_PER_SECOND as f32;

/// Something the sim itself decided happened (for UI and debugging). Journal
/// events are not in the action log; replay reproduces them.
#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    pub tick: u64,
    pub kind: EventKind,
}

#[derive(Clone, Debug, PartialEq)]
pub enum EventKind {
    /// Inactive hours were skipped (the hook for the client's den summary).
    DaySkipped { from_day: u32, to_day: u32, ticks: u32 },
    /// A human or pet changed suspicion state (the UI shows the matching tell).
    AlertChanged { who: crate::EntityId, to: crate::humans::Alert },
    /// A human reached the player while chasing. Consequences belong to other modules.
    PlayerCaught { by: crate::EntityId },
    /// A household built a defence after remembering incidents (the UI announces it).
    DefenceAdded {
        household: usize,
        place: crate::humans::defence::Place,
        defence: crate::humans::defence::Defence,
    },
    /// No walkable route to a goal; the walker stands still.
    RouteFailed { who: crate::EntityId },
}

/// Errors from building or stepping a sim. A failing `step` changes nothing.
#[derive(Clone, Debug, PartialEq)]
pub enum SimError {
    /// The map failed validation.
    InvalidMap(String),
    /// A command had out-of-range or inconsistent fields.
    InvalidCommand(String),
    /// `SkipToActive` while the species is already in its active hours.
    NotInactive,
}

impl fmt::Display for SimError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SimError::InvalidMap(m) => write!(f, "invalid map: {m}"),
            SimError::InvalidCommand(m) => write!(f, "invalid command: {m}"),
            SimError::NotInactive => write!(f, "cannot skip: species is in its active hours"),
        }
    }
}
impl std::error::Error for SimError {}
