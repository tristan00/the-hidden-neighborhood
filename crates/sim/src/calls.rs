//! Calls: communication, never control.
//!
//! The player can only *call*; animals decide what to do with what they hear.
//!
//! * **Tiers** unlock with neighbourhood cred (`crew::CredTier`): *signals* (warning, come here, escape
//!   route) from `Newcomer`, *directed requests* (send one trusted animal somewhere to do a specific
//!   `Errand`) from `Known`, and *relayed* requests (passed on through crew animals, birds relaying far)
//!   from `Respected`.
//! * **Earshot.** A call carries `VOICE_M` metres. Signals reach every awake animal inside it. A directed
//!   request goes to one animal and fails (journaled) if it is out of earshot, unless it is relayed: then
//!   the quickest chain of awake, trusted, met animals, each within the previous one's reach (`BIRD_RELAY_M`
//!   for birds, `MAMMAL_RELAY_M` otherwise), carries it. Each relayer may drop it; each hop adds delay.
//! * **Delay.** Sound takes `distance / SOUND_MPS`, plus `BASE_DELAY_TICKS`, plus `RELAY_PASS_TICKS` for
//!   every animal that passes it on. After hearing, the animal takes a moment to react (shorter the more
//!   it trusts you) before it moves.
//! * **Reliability scales with trust.** On hearing, an animal heeds a call with probability
//!   `0.10 + 0.85 * trust` (at most `0.95`), reduced when it is distracted (eating, hungry and foraging,
//!   fleeing). Otherwise it mishears (goes to the wrong place) or forgets, forgetting more when
//!   distracted. Sleeping animals hear nothing. An animal that gets frightened on its way drops the order.
//!   Trusting animals (`RUN_TRUST`) hurry; wary ones walk.
//! * Every outcome is journaled (`CallMade`, `CallFailed`, `CallLost`, `CallReceived`, `CallDone`,
//!   `CallDropped`, `ScoutReport`); nothing fails silently.
//!
//! Randomness comes from this module's own `Rng`, so calls never shift another module's stream.

use crate::core::hash::{Hasher, StateHash};
use crate::core::ids::EntityId;
use crate::core::rng::Rng;
use crate::core::{Event, EventKind};
use crate::crew::{self, Activity, CrewAnimal, CrewState, CredTier, Walk};
use crate::humans::{HumansState, PetKind, Presence};
use crate::map::{MapData, Vec2};
use crate::world::Shared;

#[cfg(test)]
mod tests;

/// How far the player's voice carries.
pub const VOICE_M: f32 = 25.0;
/// How far a relaying bird / mammal can pass a call on.
pub const BIRD_RELAY_M: f32 = 90.0;
pub const MAMMAL_RELAY_M: f32 = 35.0;
pub const SOUND_MPS: f32 = 20.0;
pub const BASE_DELAY_TICKS: u32 = 10;
/// Time an animal spends hearing, understanding and passing a call on.
pub const RELAY_PASS_TICKS: u32 = 60;
/// An animal needs this much trust to take a directed request or to relay.
pub const SEND_MIN_TRUST: f32 = 0.3;
pub const RELAY_MIN_TRUST: f32 = 0.3;
/// Animals trusting you at least this much hurry; others walk.
pub const RUN_TRUST: f32 = 0.5;
/// How long an animal stays where a call sent it.
const STAY_TICKS: u32 = 120;
/// Scouts report what they see this far from the place.
pub const SCOUT_M: f32 = 25.0;
/// A forager finds food this close to the place.
pub const FORAGE_M: f32 = 8.0;
const MISHEAR_MIN_M: f32 = 8.0;
const MISHEAR_MAX_M: f32 = 20.0;

/// What a sent animal does on arrival.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Errand {
    /// Look around and report the people and dogs it sees.
    Scout,
    /// Eat what the place offers (a place with nothing it eats is reported).
    Forage,
    /// Do your part of a pitched scheme (or raid a cache): go there; the scheme decides what that means.
    /// Only schemes and loot issue it; the player cannot (`Command::validate` rejects it).
    Scheme,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallKind {
    /// Animals in earshot head home.
    Warning,
    /// Animals in earshot come to where you stood when you called.
    Come,
    /// Animals in earshot head for the place you point at.
    EscapeRoute,
    /// Ask one trusted animal to go to a place and do something there.
    Send(Errand),
}

impl CallKind {
    pub fn code(self) -> u8 {
        match self {
            CallKind::Warning => 0,
            CallKind::Come => 1,
            CallKind::EscapeRoute => 2,
            CallKind::Send(Errand::Scout) => 3,
            CallKind::Send(Errand::Forage) => 4,
            CallKind::Send(Errand::Scheme) => 5,
        }
    }
    /// The word used in action logs.
    pub fn word(self) -> &'static str {
        match self {
            CallKind::Warning => "warn",
            CallKind::Come => "come",
            CallKind::EscapeRoute => "escape",
            CallKind::Send(Errand::Scout) => "send-scout",
            CallKind::Send(Errand::Forage) => "send-forage",
            CallKind::Send(Errand::Scheme) => "send-scheme",
        }
    }
    pub fn parse(s: &str) -> Option<CallKind> {
        Some(match s {
            "warn" => CallKind::Warning,
            "come" => CallKind::Come,
            "escape" => CallKind::EscapeRoute,
            "send-scout" => CallKind::Send(Errand::Scout),
            "send-forage" => CallKind::Send(Errand::Forage),
            "send-scheme" => CallKind::Send(Errand::Scheme),
            _ => return None,
        })
    }
    /// A name for the call wheel.
    pub fn name(self) -> &'static str {
        match self {
            CallKind::Warning => "warning",
            CallKind::Come => "come here",
            CallKind::EscapeRoute => "escape route",
            CallKind::Send(Errand::Scout) => "send to scout",
            CallKind::Send(Errand::Forage) => "send to forage",
            CallKind::Send(Errand::Scheme) => "do their part",
        }
    }
    /// Whether the call names a place.
    pub fn has_place(self) -> bool {
        matches!(self, CallKind::EscapeRoute | CallKind::Send(_))
    }
    /// Whether the call is addressed to one animal.
    pub fn is_directed(self) -> bool {
        matches!(self, CallKind::Send(_))
    }
    /// The cred tier needed (relaying needs a higher one).
    pub fn tier(self, relay: bool) -> CredTier {
        match (self, relay) {
            (CallKind::Send(_), true) => CredTier::Respected,
            (CallKind::Send(_), false) => CredTier::Known,
            _ => CredTier::Newcomer,
        }
    }
}

/// Why a call went nowhere. Journaled as `CallFailed`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallFailure {
    /// Not enough neighbourhood cred yet.
    TierLocked { needed: CredTier },
    UnknownAnimal,
    NotMet,
    /// The animal does not trust you enough to take a request.
    NotTrustedEnough,
    TargetAsleep,
    /// Out of earshot and not relayed.
    OutOfEarshot,
    /// Relayed, but no chain of trusted, awake animals reaches it.
    NoRoute,
}

impl CallFailure {
    pub fn note(self) -> String {
        match self {
            CallFailure::TierLocked { needed } => format!("you are not known well enough for that call yet (need: {})", needed.name()),
            CallFailure::UnknownAnimal => "there is no such animal".to_string(),
            CallFailure::NotMet => "you have not met that animal".to_string(),
            CallFailure::NotTrustedEnough => "it does not trust you enough to do that".to_string(),
            CallFailure::TargetAsleep => "it is asleep".to_string(),
            CallFailure::OutOfEarshot => "it is out of earshot; relay the call through the crew".to_string(),
            CallFailure::NoRoute => "no trusted animal can pass the call on to it".to_string(),
        }
    }
}

/// What an animal made of a call it heard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallOutcome {
    /// Understood, and will act on it.
    Heeded,
    /// Understood the wrong place and will go there instead (or, for a warning, did nothing useful).
    Misheard,
    /// Let it slip, usually because something else had its attention.
    Forgot,
    /// Heard nothing: asleep.
    Asleep,
}

impl CallOutcome {
    pub fn name(self) -> &'static str {
        match self {
            CallOutcome::Heeded => "heeded it",
            CallOutcome::Misheard => "misheard it",
            CallOutcome::Forgot => "forgot it",
            CallOutcome::Asleep => "slept through it",
        }
    }
}

/// Why an animal gave up an order it had accepted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DropReason {
    /// Frightened by a person or a dog on the way.
    Scared,
    /// Its active hours ended.
    Night,
    /// No route over the ground.
    Unreachable,
    /// It misheard the place and turned up somewhere else.
    WrongPlace,
    /// Foraging where there was nothing it eats.
    NothingThere,
}

impl DropReason {
    pub fn code(self) -> u8 {
        self as u8
    }
    pub fn name(self) -> &'static str {
        match self {
            DropReason::Scared => "got frightened and bolted",
            DropReason::Night => "went home for the night",
            DropReason::Unreachable => "could not find a way",
            DropReason::WrongPlace => "went to the wrong place",
            DropReason::NothingThere => "found nothing to eat there",
        }
    }
}

// ---------------------------------------------------------------------------------------------
// State
// ---------------------------------------------------------------------------------------------

/// A call in the air: it reaches `who` at tick `due`.
#[derive(Clone, Debug, PartialEq)]
struct Pending {
    due: u64,
    who: EntityId,
    kind: CallKind,
    place: Vec2,
    made: u64,
    hops: u8,
}

/// An order an animal accepted; it carries it out on its own.
#[derive(Clone, Debug, PartialEq)]
pub struct Order {
    pub who: EntityId,
    pub kind: CallKind,
    pub place: Vec2,
    /// Tick the call was made.
    pub made: u64,
    /// Tick the animal starts acting (after hearing it and reacting).
    pub start: u64,
    pub run: bool,
    /// It misheard the place: arriving is not carrying the order out.
    pub wrong: bool,
}

#[derive(Clone, Debug)]
pub struct CallsState {
    pending: Vec<Pending>,
    /// Orders being carried out, at most one per animal.
    pub orders: Vec<Order>,
    rng: Rng,
}

impl Default for CallsState {
    fn default() -> Self {
        CallsState { pending: Vec::new(), orders: Vec::new(), rng: Rng::new(0) }
    }
}

impl CallsState {
    pub fn new(seed: u64) -> CallsState {
        CallsState { pending: Vec::new(), orders: Vec::new(), rng: Rng::new(seed ^ 0xCA11_5000_0000_0003) }
    }

    /// Whether `who` is busy with an order (the crew's own life pauses meanwhile).
    pub fn has_order(&self, who: EntityId) -> bool {
        self.orders.iter().any(|o| o.who == who)
    }

    /// Calls still travelling.
    pub fn in_flight(&self) -> usize {
        self.pending.len()
    }
}

impl StateHash for CallsState {
    fn hash_into(&self, h: &mut Hasher) {
        let hv = |h: &mut Hasher, v: Vec2| {
            h.write_f32(v.x);
            h.write_f32(v.y);
        };
        h.write_u64(self.pending.len() as u64);
        for p in &self.pending {
            h.write_u64(p.due);
            p.who.hash_into(h);
            h.write_u8(p.kind.code());
            hv(h, p.place);
            h.write_u64(p.made);
            h.write_u8(p.hops);
        }
        h.write_u64(self.orders.len() as u64);
        for o in &self.orders {
            o.who.hash_into(h);
            h.write_u8(o.kind.code());
            hv(h, o.place);
            h.write_u64(o.made);
            h.write_u64(o.start);
            h.write_u8(o.run as u8);
            h.write_u8(o.wrong as u8);
        }
        self.rng.hash_into(h);
    }
}

// ---------------------------------------------------------------------------------------------
// Rules
// ---------------------------------------------------------------------------------------------

fn dist(a: Vec2, b: Vec2) -> f32 {
    crew::dist(a, b)
}

/// Ticks sound takes over `d` metres.
fn travel_ticks(d: f32) -> u32 {
    (d / SOUND_MPS * crate::TICKS_PER_SECOND as f32).ceil() as u32
}

/// Ticks for a call to reach an animal `d` metres away directly.
pub fn direct_delay_ticks(d: f32) -> u32 {
    BASE_DELAY_TICKS + travel_ticks(d)
}

/// Chance a call is understood and acted on: grows with trust, shrinks with distraction (`0..=1`).
pub fn reliability(trust: f32, distraction: f32) -> f32 {
    ((0.10 + 0.85 * trust.clamp(0.0, 1.0)).min(0.95) * distraction.clamp(0.0, 1.0)).clamp(0.0, 1.0)
}

/// Ticks an animal takes to react to a call: far shorter for one that trusts you.
pub fn reaction_ticks(trust: f32) -> u32 {
    6 + ((1.0 - trust.clamp(0.0, 1.0)) * 70.0) as u32
}

/// How much attention an animal has left for a call (`1` undistracted).
fn distraction(a: &CrewAnimal, scared: bool) -> f32 {
    if scared || a.activity == Activity::Fleeing {
        0.4
    } else if a.activity == Activity::Eating {
        0.6
    } else if a.activity == Activity::Foraging && a.hunger >= 0.6 {
        0.75
    } else {
        1.0
    }
}

fn relay_reach(a: &CrewAnimal) -> f32 {
    if a.is_bird() {
        BIRD_RELAY_M
    } else {
        MAMMAL_RELAY_M
    }
}

fn push(shared: &mut Shared, kind: EventKind) {
    let tick = shared.tick;
    shared.journal.push(Event { tick, kind });
}

/// Quickest chain from the player (node 0) to animal `target`: the relaying animals in order and the
/// total ticks. `None` if no chain exists.
fn route(crew: &CrewState, shared: &Shared, player: Vec2, target: usize) -> Option<(Vec<usize>, u32)> {
    let hour = shared.clock.hour();
    let n = crew.animals.len() + 1;
    let mut pos = vec![player];
    let mut ok = vec![true];
    for a in &crew.animals {
        pos.push(shared.bodies.get(&a.id).map_or(Vec2::new(f32::MAX, f32::MAX), |b| b.pos));
        ok.push(a.met && a.trust >= RELAY_MIN_TRUST && a.is_awake(hour) && a.activity != Activity::Fleeing);
    }
    let reach = |u: usize| if u == 0 { VOICE_M } else { relay_reach(&crew.animals[u - 1]) };
    let pass = |u: usize| if u == 0 { BASE_DELAY_TICKS } else { RELAY_PASS_TICKS };
    let goal = target + 1;
    let mut best = vec![u32::MAX; n];
    let mut prev = vec![usize::MAX; n];
    let mut done = vec![false; n];
    best[0] = 0;
    loop {
        let Some(u) = (0..n).filter(|i| !done[*i] && best[*i] != u32::MAX).min_by_key(|i| (best[*i], *i)) else {
            return None;
        };
        if u == goal {
            break;
        }
        done[u] = true;
        if !ok[u] {
            continue; // heard it but will not pass it on
        }
        for v in 1..n {
            let d = dist(pos[u], pos[v]);
            if done[v] || v == u || d > reach(u) {
                continue;
            }
            let w = best[u].saturating_add(pass(u) + travel_ticks(d));
            if w < best[v] {
                best[v] = w;
                prev[v] = u;
            }
        }
    }
    let mut chain = Vec::new();
    let mut at = prev[goal];
    while at != 0 {
        chain.push(at - 1);
        at = prev[at];
    }
    chain.reverse();
    Some((chain, best[goal]))
}

impl CallsState {
    /// `Command::Call`: make a call. Everything that can go wrong is journaled as `CallFailed` and
    /// changes nothing else. `place_dm` is a place in decimetres (used by calls that name one).
    pub fn call(
        &mut self,
        shared: &mut Shared,
        map: &MapData,
        crew: &CrewState,
        kind: CallKind,
        who: Option<EntityId>,
        place_dm: (i32, i32),
        relay: bool,
    ) {
        let fail = |shared: &mut Shared, why| push(shared, EventKind::CallFailed { why });
        let needed = kind.tier(relay);
        if crew.tier() < needed {
            return fail(shared, CallFailure::TierLocked { needed });
        }
        let Some(me) = shared.bodies.get(&shared.player).map(|b| b.pos) else { return };
        let hour = shared.clock.hour();
        let tick = shared.tick;
        let named = Vec2::new(place_dm.0 as f32 / 10.0, place_dm.1 as f32 / 10.0);
        let place = match kind {
            CallKind::Warning | CallKind::Come => me,
            CallKind::EscapeRoute | CallKind::Send(_) => crew::walkable_near(map, named),
        };
        if !kind.is_directed() {
            // Signals: every awake animal in earshot.
            let mut n = 0;
            for a in &crew.animals {
                let Some(b) = shared.bodies.get(&a.id) else { continue };
                let d = dist(b.pos, me);
                if !a.is_awake(hour) || d > VOICE_M {
                    continue;
                }
                self.pending.push(Pending { due: tick + direct_delay_ticks(d) as u64, who: a.id, kind, place, made: tick, hops: 0 });
                n += 1;
            }
            return push(shared, EventKind::CallMade { kind, recipients: n, relayed: false, hops: 0 });
        }
        // Directed request.
        let Some(who) = who else { return fail(shared, CallFailure::UnknownAnimal) };
        let Some(ti) = crew.animals.iter().position(|a| a.id == who) else { return fail(shared, CallFailure::UnknownAnimal) };
        let a = &crew.animals[ti];
        if !a.met {
            return fail(shared, CallFailure::NotMet);
        }
        if a.trust < SEND_MIN_TRUST {
            return fail(shared, CallFailure::NotTrustedEnough);
        }
        if !a.is_awake(hour) {
            return fail(shared, CallFailure::TargetAsleep);
        }
        let Some(tp) = shared.bodies.get(&who).map(|b| b.pos) else { return fail(shared, CallFailure::UnknownAnimal) };
        let d = dist(tp, me);
        if d <= VOICE_M {
            self.pending.push(Pending { due: tick + direct_delay_ticks(d) as u64, who, kind, place, made: tick, hops: 1 });
            return push(shared, EventKind::CallMade { kind, recipients: 1, relayed: false, hops: 1 });
        }
        if !relay {
            return fail(shared, CallFailure::OutOfEarshot);
        }
        let Some((chain, ticks)) = route(crew, shared, me, ti) else { return fail(shared, CallFailure::NoRoute) };
        let hops = chain.len() as u8 + 1;
        // Each relayer may drop it.
        for &ri in &chain {
            let r = &crew.animals[ri];
            if self.rng.unit_f32() >= reliability(r.trust, distraction(r, false)) {
                push(shared, EventKind::CallMade { kind, recipients: 0, relayed: true, hops });
                return push(shared, EventKind::CallLost { at: r.id });
            }
        }
        self.pending.push(Pending { due: tick + ticks as u64, who, kind, place, made: tick, hops });
        push(shared, EventKind::CallMade { kind, recipients: 1, relayed: true, hops });
    }
}

impl CallsState {
    /// Schemes: send an accepted participant to its post (`place` already walkable). The player briefed the
    /// plan at the pitch, so a participant out of earshot still knows its job, but it hears the cue
    /// late (`RELAY_PASS_TICKS`). The usual reliability, distraction, scare and mishearing rules apply:
    /// it can forget, go to the wrong place, or bolt. Errors (journaling nothing) if it is unknown or asleep.
    pub fn dispatch(&mut self, shared: &mut Shared, crew: &CrewState, who: EntityId, place: Vec2) -> Result<(), CallFailure> {
        let a = crew.animal(who).ok_or(CallFailure::UnknownAnimal)?;
        if !a.is_awake(shared.clock.hour()) {
            return Err(CallFailure::TargetAsleep);
        }
        let me = shared.bodies.get(&shared.player).map(|b| b.pos).ok_or(CallFailure::UnknownAnimal)?;
        let tp = shared.bodies.get(&who).map(|b| b.pos).ok_or(CallFailure::UnknownAnimal)?;
        let d = dist(tp, me);
        let (delay, hops) = if d <= VOICE_M { (direct_delay_ticks(d), 1) } else { (BASE_DELAY_TICKS + RELAY_PASS_TICKS, 2) };
        let kind = CallKind::Send(Errand::Scheme);
        let tick = shared.tick;
        self.pending.push(Pending { due: tick + delay as u64, who, kind, place, made: tick, hops });
        push(shared, EventKind::CallMade { kind, recipients: 1, relayed: hops > 1, hops });
        Ok(())
    }

    /// An animal acts on its own initiative (no call, no reliability roll): it walks to `place`.
    /// Finishing or giving up is journaled as `CallDone` / `CallDropped` like any order.
    pub fn assign(&mut self, crew: &mut CrewState, shared: &Shared, who: EntityId, place: Vec2, run: bool) {
        let Some(a) = crew.animals.iter_mut().find(|a| a.id == who) else { return };
        let tick = shared.tick;
        self.orders.retain(|o| o.who != who);
        self.orders.push(Order { who, kind: CallKind::Send(Errand::Scheme), place, made: tick, start: tick + 6, run, wrong: false });
        a.activity = Activity::Answering;
        a.target = None;
        a.eat_item = None;
        a.clear_path();
    }

    /// Drop whatever `who` was doing for a call and send it running home.
    pub fn scatter(&mut self, crew: &mut CrewState, who: EntityId) {
        self.orders.retain(|o| o.who != who);
        self.pending.retain(|p| p.who != who);
        if let Some(a) = crew.animals.iter_mut().find(|a| a.id == who) {
            set_fleeing(a);
        }
    }
}

/// A place near `p`, 8..20 m off, that an animal could plausibly go to by mistake.
fn mishear(map: &MapData, rng: &mut Rng, p: Vec2) -> Option<Vec2> {
    for _ in 0..8 {
        let ang = rng.unit_f32() * std::f32::consts::TAU;
        let r = MISHEAR_MIN_M + rng.unit_f32() * (MISHEAR_MAX_M - MISHEAR_MIN_M);
        let q = Vec2::new(p.x + ang.cos() * r, p.y + ang.sin() * r);
        if q.x >= 0.0 && q.y >= 0.0 && q.x <= map.width && q.y <= map.height && !map.is_blocked(q) {
            return Some(q);
        }
    }
    None
}

fn set_fleeing(a: &mut CrewAnimal) {
    a.activity = Activity::Fleeing;
    a.timer_reset();
    a.target = Some(a.home);
}

fn settle(a: &mut CrewAnimal, ticks: u32) {
    a.activity = Activity::Idle;
    a.set_timer(ticks);
    a.target = None;
    a.clear_path();
    a.airborne = false;
}

/// Called once per tick from `Sim::step`, in the fixed order listed in `step.rs`.
pub fn step_calls(state: &mut CallsState, shared: &mut Shared, map: &MapData, crew: &mut CrewState, humans: &HumansState) {
    let tick = shared.tick;
    let hour = shared.clock.hour();

    // Deliveries.
    let mut arrived = Vec::new();
    state.pending.retain(|p| {
        if p.due <= tick {
            arrived.push(p.clone());
            false
        } else {
            true
        }
    });
    for p in arrived {
        let Some(ai) = crew.animals.iter().position(|a| a.id == p.who) else { continue };
        let Some(pos) = shared.bodies.get(&p.who).map(|b| b.pos) else { continue };
        let a = &crew.animals[ai];
        let delay_ticks = (tick - p.made) as u32;
        let mut order_place = Some(p.place);
        let mut wrong = false;
        let outcome = if !a.is_awake(hour) {
            CallOutcome::Asleep
        } else {
            let scared = crew::threatened(a.def(), a.personality.boldness, pos, shared, humans);
            let factor = distraction(a, scared);
            if state.rng.unit_f32() < reliability(a.trust, factor) {
                CallOutcome::Heeded
            } else {
                let p_forget = (0.3 + 0.7 * (1.0 - factor)).clamp(0.0, 1.0);
                if state.rng.unit_f32() < p_forget {
                    CallOutcome::Forgot
                } else if p.kind.has_place() {
                    match mishear(map, &mut state.rng, p.place) {
                        Some(q) => {
                            order_place = Some(q);
                            wrong = true;
                            CallOutcome::Misheard
                        }
                        None => CallOutcome::Forgot,
                    }
                } else {
                    // A warning or a come-here that was misheard: it looks about and does nothing.
                    order_place = None;
                    CallOutcome::Misheard
                }
            }
        };
        push(shared, EventKind::CallReceived { who: p.who, kind: p.kind, outcome, delay_ticks, hops: p.hops });
        let place = match (outcome, order_place) {
            (CallOutcome::Heeded | CallOutcome::Misheard, Some(q)) => q,
            _ => continue,
        };
        let a = &mut crew.animals[ai];
        let start = tick + reaction_ticks(a.trust) as u64 + state.rng.below(10) as u64;
        let run = a.trust >= RUN_TRUST;
        state.orders.retain(|o| o.who != p.who);
        state.orders.push(Order { who: p.who, kind: p.kind, place, made: p.made, start, run, wrong });
        a.activity = Activity::Answering;
        a.target = None;
        a.eat_item = None;
        a.clear_path();
    }

    // Orders being carried out.
    let mut i = 0;
    while i < state.orders.len() {
        let o = state.orders[i].clone();
        let Some(ai) = crew.animals.iter().position(|a| a.id == o.who) else {
            state.orders.remove(i);
            continue;
        };
        let Some(body) = shared.bodies.get(&o.who).cloned() else {
            state.orders.remove(i);
            continue;
        };
        let (mut pos, mut heading) = (body.pos, body.heading);
        let finished: Option<EventKind> = {
            let a = &mut crew.animals[ai];
            let done = |ticks_from: u64| EventKind::CallDone { who: o.who, kind: o.kind, ticks: (tick - ticks_from) as u32 };
            let dropped = |why| EventKind::CallDropped { who: o.who, kind: o.kind, why };
            if !a.is_awake(hour) {
                a.activity = Activity::Idle;
                a.clear_path();
                Some(dropped(DropReason::Night))
            } else if o.kind == CallKind::Warning && tick >= o.start {
                set_fleeing(a);
                Some(done(o.made))
            } else if crew::threatened(a.def(), a.personality.boldness, pos, shared, humans) {
                set_fleeing(a);
                Some(dropped(DropReason::Scared))
            } else if tick < o.start {
                a.activity = Activity::Answering;
                None
            } else {
                a.activity = Activity::Answering;
                a.target = Some(o.place);
                match crew::walk(a, map, o.place, o.run, &mut pos, &mut heading) {
                    Walk::Moving => None,
                    Walk::Unreachable => {
                        settle(a, 40);
                        Some(dropped(DropReason::Unreachable))
                    }
                    Walk::Arrived if o.wrong => {
                        settle(a, STAY_TICKS);
                        Some(dropped(DropReason::WrongPlace))
                    }
                    Walk::Arrived => match o.kind {
                        CallKind::Send(Errand::Forage) => {
                            let diet = &a.def().diet;
                            let found = crew
                                .spots
                                .iter()
                                .filter(|s| dist(s.pos, pos) <= FORAGE_M)
                                .find_map(|s| s.items.iter().copied().find(|d| diet.contains(d)));
                            match found {
                                Some(item) => {
                                    a.hunger = (a.hunger - 0.5).max(0.0);
                                    *a.meals.entry(item).or_insert(0) += 1;
                                    settle(a, STAY_TICKS);
                                    Some(done(o.made))
                                }
                                None => {
                                    settle(a, STAY_TICKS);
                                    Some(dropped(DropReason::NothingThere))
                                }
                            }
                        }
                        CallKind::Send(Errand::Scout) => {
                            settle(a, STAY_TICKS);
                            let near = |id: &EntityId| shared.bodies.get(id).is_some_and(|b| dist(b.pos, pos) <= SCOUT_M);
                            let people =
                                humans.humans.iter().filter(|h| h.presence == Presence::Outside && near(&h.id)).count() as u32;
                            let dogs = humans
                                .pets
                                .iter()
                                .filter(|p| p.presence == Presence::Outside && p.kind == PetKind::Dog && near(&p.id))
                                .count() as u32;
                            push(shared, EventKind::ScoutReport { who: o.who, people, dogs });
                            Some(done(o.made))
                        }
                        _ => {
                            settle(a, STAY_TICKS);
                            Some(done(o.made))
                        }
                    },
                }
            }
        };
        if let Some(b) = shared.bodies.get_mut(&o.who) {
            b.pos = pos;
            b.heading = heading;
        }
        match finished {
            Some(ev) => {
                push(shared, ev);
                state.orders.remove(i);
            }
            None => i += 1,
        }
    }
}
