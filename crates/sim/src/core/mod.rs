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
    /// A den was claimed, improved, found or cleared, or territory grew.
    Den(crate::dens::DenEvent),
    /// No walkable route to a goal; the walker stands still.
    RouteFailed { who: crate::EntityId },
    /// The player ate at a food source.
    Ate { kind: crate::survival::FoodKind },
    /// The player drank.
    Drank { kind: crate::survival::WaterKind },
    /// `Interact` did nothing, and why.
    UseFailed { why: crate::survival::UseFailure },
    /// Warmth fell through a warning level: the player should look for a den.
    ExposureWarning { stage: crate::survival::ExposureStage },
    AilmentGained { ailment: crate::survival::Ailment },
    AilmentCleared { ailment: crate::survival::Ailment },
    /// The den summary card after sleeping through the inactive hours.
    Rested(crate::survival::RestSummary),
    /// Captured: the animal woke `days` later in a bin or dumpster at `woke_at`, badly hurt.
    Captured { cause: crate::survival::CaptureCause, days: u32, woke_at: crate::map::Vec2 },
    /// The player came within meeting distance of a crew animal for the first time.
    CrewMet { who: crate::EntityId },
    /// A crew animal's trust in the player changed.
    TrustChanged { who: crate::EntityId, delta: f32, now: f32, cause: crate::crew::CrewCause },
    /// Neighbourhood cred changed.
    CredChanged { delta: f32, now: f32, cause: crate::crew::CrewCause },
    /// `Share` or `Promise` did nothing, and why.
    ShareFailed { why: crate::crew::ShareFailure },
    /// The player promised a crew animal to bring food back by `due_day`.
    PromiseMade { who: crate::EntityId, due_day: u32 },
    /// A call was made: `recipients` animals will hear it (`hops` = animals it passes through, the target included).
    CallMade { kind: crate::calls::CallKind, recipients: u32, relayed: bool, hops: u8 },
    /// A call went nowhere, and why.
    CallFailed { why: crate::calls::CallFailure },
    /// A relaying animal dropped a call on its way.
    CallLost { at: crate::EntityId },
    /// A call reached an animal after delay_ticks, and what it made of it.
    CallReceived { who: crate::EntityId, kind: crate::calls::CallKind, outcome: crate::calls::CallOutcome, delay_ticks: u32, hops: u8 },
    /// An animal finished what a call asked, `ticks` after the call was made.
    CallDone { who: crate::EntityId, kind: crate::calls::CallKind, ticks: u32 },
    /// An animal gave up an order it had accepted.
    CallDropped { who: crate::EntityId, kind: crate::calls::CallKind, why: crate::calls::DropReason },
    /// A squad mate keeping watch (a `stay` order) warned of a person or dog coming close.
    LookoutAlarm { who: crate::EntityId, threat: crate::EntityId, distance_m: f32 },
    /// What a sent scout saw.
    ScoutReport { who: crate::EntityId, people: u32, dogs: u32 },
    /// The player learned a trick (an id from `assets/data/tricks.ron`); it unlocked an interaction.
    TrickLearned { trick: String },
    /// Scheme pitching, execution, loot, caches and splits (see `schemes`, `loot`).
    Scheme(crate::schemes::SchemeEvent),
    /// Sabotage, sweeps, meetings, moving out and the takeover (see `sabotage`).
    Sabotage(crate::sabotage::SabotageEvent),
    /// The run is over (death or the end of the season), with its summary.
    RunEnded(crate::survival::RunSummary),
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
    /// The run has ended (death or end of season); nothing more can be stepped.
    RunOver,
    /// A bundled data file (species, tuning) failed to load.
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
