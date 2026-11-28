#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    pub tick: u64,
    pub kind: EventKind,
}

#[derive(Clone, Debug, PartialEq)]
pub enum EventKind {
    EatStarted { who: sim::EntityId, thing: u32 },
    DaySkipped { from_day: u32, to_day: u32, ticks: u32 },
    AlertChanged { who: sim::EntityId, to: sim::humans::Alert },
    PlayerCaught { by: sim::EntityId },
    DefenceAdded {
        household: usize,
        place: sim::humans::defence::Place,
        defence: sim::humans::defence::Defence,
    },
    Den(crate::dens::DenEvent),
    Ate { kind: crate::survival::FoodKind },
    Drank { kind: crate::survival::WaterKind },
    UseFailed { why: crate::survival::UseFailure },
    ExposureWarning { stage: crate::survival::ExposureStage },
    AilmentGained { ailment: crate::survival::Ailment },
    AilmentCleared { ailment: crate::survival::Ailment },
    Rested(crate::survival::RestSummary),
    Captured { cause: crate::survival::CaptureCause, days: u32, woke_at: sim::map::Vec2 },
    CrewMet { who: sim::EntityId },
    TrustChanged { who: sim::EntityId, delta: f32, now: f32, cause: crate::crew::CrewCause },
    CredChanged { delta: f32, now: f32, cause: crate::crew::CrewCause },
    ShareFailed { why: crate::crew::ShareFailure },
    PromiseMade { who: sim::EntityId, due_day: u32 },
    CallMade { kind: crate::calls::CallKind, recipients: u32, relayed: bool, hops: u8 },
    CallFailed { why: crate::calls::CallFailure },
    CallLost { at: sim::EntityId },
    CallReceived { who: sim::EntityId, kind: crate::calls::CallKind, outcome: crate::calls::CallOutcome, delay_ticks: u32, hops: u8 },
    CallDone { who: sim::EntityId, kind: crate::calls::CallKind, ticks: u32 },
    CallDropped { who: sim::EntityId, kind: crate::calls::CallKind, why: crate::calls::DropReason },
    LookoutAlarm { who: sim::EntityId, threat: sim::EntityId, distance_m: f32 },
    ScoutReport { who: sim::EntityId, people: u32, dogs: u32 },
    TrickLearned { trick: String },
    Scheme(crate::schemes::SchemeEvent),
    Sabotage(crate::sabotage::SabotageEvent),
    RunEnded(crate::survival::RunSummary),
}

impl EventKind {
    pub fn from_sim(k: &sim::EventKind) -> EventKind {
        match k.clone() {
            sim::EventKind::DaySkipped { from_day, to_day, ticks } => EventKind::DaySkipped { from_day, to_day, ticks },
            sim::EventKind::AlertChanged { who, to } => EventKind::AlertChanged { who, to },
            sim::EventKind::PlayerCaught { by } => EventKind::PlayerCaught { by },
            sim::EventKind::DefenceAdded { household, place, defence } => EventKind::DefenceAdded { household, place, defence },
            sim::EventKind::EatStarted { who, thing } => EventKind::EatStarted { who, thing },
        }
    }
}
