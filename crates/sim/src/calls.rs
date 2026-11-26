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
//! * **Squad orders** are directed requests too: *follow* (keep close to you until told otherwise), *stay* (go to
//!   the place and keep still there), and *decoy* (run to the place, call and show itself until someone gives
//!   chase, lead the chase off to a fence or tree it can get up, lie low there until nobody is after it, then come
//!   back). An animal that trusts you completely always heeds; the rest as above. The animal carries the order out
//!   with its own body: it climbs what it can, and is caught if it is slow.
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
    /// Keep close to the caller until told otherwise (the place is ignored).
    Follow,
    /// Go to the place and keep still there until told otherwise.
    Stay,
    /// Draw people off: run to the place, call and show itself until someone gives chase, lead them away to a
    /// fence or tree it can get up, lie low until nobody is after it, then come back to the caller.
    Decoy,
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
            CallKind::Send(Errand::Follow) => 6,
            CallKind::Send(Errand::Stay) => 7,
            CallKind::Send(Errand::Decoy) => 8,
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
            CallKind::Send(Errand::Follow) => "follow",
            CallKind::Send(Errand::Stay) => "stay",
            CallKind::Send(Errand::Decoy) => "decoy",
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
            "follow" => CallKind::Send(Errand::Follow),
            "stay" => CallKind::Send(Errand::Stay),
            "decoy" => CallKind::Send(Errand::Decoy),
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
            CallKind::Send(Errand::Follow) => "follow me",
            CallKind::Send(Errand::Stay) => "stay there",
            CallKind::Send(Errand::Decoy) => "draw them off",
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
            // Ordering your own squad needs its trust, not the neighbourhood's cred.
            (CallKind::Send(Errand::Follow | Errand::Stay | Errand::Decoy), false) => CredTier::Stranger,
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
    /// Where the caller was (a follower keeps to them; a decoy comes back to them).
    pub caller: EntityId,
    /// A decoy's stage and where it runs to.
    pub phase: DecoyPhase,
    pub flee_to: Vec2,
    since: u64,
    next_call: u64,
}

/// How far a decoy has got.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecoyPhase {
    ToLure,
    Luring,
    Fleeing,
    LyingLow,
}

impl DecoyPhase {
    pub fn name(self) -> &'static str {
        match self {
            DecoyPhase::ToLure => "running in to draw them off",
            DecoyPhase::Luring => "calling",
            DecoyPhase::Fleeing => "leading the chase away",
            DecoyPhase::LyingLow => "lying low",
        }
    }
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
    /// Squad mate `who` follows `caller` from now on (a recruited mate's standing order).
    pub fn follow(&mut self, who: EntityId, caller: EntityId, tick: u64, at: Vec2) {
        self.orders.retain(|o| o.who != who);
        self.orders.push(Order {
            who,
            kind: CallKind::Send(Errand::Follow),
            place: at,
            made: tick,
            start: tick,
            run: true,
            wrong: false,
            caller,
            phase: DecoyPhase::ToLure,
            flee_to: at,
            since: tick,
            next_call: tick,
        });
    }

    /// The order `who` is carrying out, if any.
    pub fn order_of(&self, who: EntityId) -> Option<&Order> {
        self.orders.iter().find(|o| o.who == who)
    }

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
            h.write_u8(o.phase as u8);
            hv(h, o.flee_to);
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

/// Chance a call is understood and acted on: grows with trust, shrinks with distraction (`0..=1`). An animal that
/// trusts you completely always heeds.
pub fn reliability(trust: f32, distraction: f32) -> f32 {
    if trust >= 0.99 {
        // Complete trust: it heeds, whatever else has its attention (a squad mate is perfectly obedient).
        return 1.0;
    }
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
        self.orders.push(Order { who, kind: CallKind::Send(Errand::Scheme), place, made: tick, start: tick + 6, run, wrong: false, caller: who, phase: DecoyPhase::ToLure, flee_to: place, since: tick, next_call: tick });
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
pub fn step_calls(state: &mut CallsState, shared: &mut Shared, map: &MapData, crew: &mut CrewState, humans: &mut HumansState) {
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
        let flee_to = if p.kind == CallKind::Send(Errand::Decoy) { decoy_refuge(map, shared, humans, place) } else { place };
        state.orders.push(Order {
            who: p.who,
            kind: p.kind,
            place,
            made: p.made,
            start,
            run: run || p.kind == CallKind::Send(Errand::Decoy),
            wrong,
            caller: shared.player,
            phase: DecoyPhase::ToLure,
            flee_to,
            since: tick,
            next_call: tick,
        });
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
            } else if o.kind == CallKind::Send(Errand::Decoy) && tick >= o.start {
                // A decoy means to be seen and chased: it is not scared off.
                a.activity = Activity::Answering;
                let (next, ev) = step_decoy(&state.orders[i], a, map, shared, humans, pos, &mut heading);
                state.orders[i] = next;
                ev
            } else if o.kind == CallKind::Send(Errand::Follow) && tick >= o.start {
                a.activity = Activity::Answering;
                let to = shared.bodies.get(&o.caller).map_or(pos, |b| b.pos);
                let d = dist(pos, to);
                if d > FOLLOW_M * 2.0 {
                    let _ = crew::walk(a, map, &mut shared.movers, to, d > 8.0, &mut pos, &mut heading);
                } else {
                    a.clear_path();
                }
                None
            } else if crew::threatened(a.def(), a.personality.boldness, pos, shared, humans) && !matches!(o.kind, CallKind::Send(Errand::Stay | Errand::Follow | Errand::Decoy)) {
                set_fleeing(a);
                Some(dropped(DropReason::Scared))
            } else if tick < o.start {
                a.activity = Activity::Answering;
                None
            } else {
                a.activity = Activity::Answering;
                a.target = Some(o.place);
                match crew::walk(a, map, &mut shared.movers, o.place, o.run, &mut pos, &mut heading) {
                    Walk::Moving => None,
                    Walk::Unreachable => {
                        settle(a, 40);
                        Some(dropped(DropReason::Unreachable))
                    }
                    Walk::Arrived if o.wrong => {
                        settle(a, STAY_TICKS);
                        Some(dropped(DropReason::WrongPlace))
                    }
                    Walk::Arrived if o.kind == CallKind::Send(Errand::Stay) => {
                        // Keeps still where it was told until told otherwise, and keeps watch: a person or a dog out
                        // of doors coming within LOOKOUT_M gets a warning chirp (soft: the people may hear it too).
                        a.clear_path();
                        let threat = humans
                            .humans
                            .iter()
                            .filter(|h| h.presence == Presence::Outside)
                            .map(|h| h.id)
                            .chain(humans.pets.iter().filter(|p| p.presence == Presence::Outside && p.kind == PetKind::Dog).map(|p| p.id))
                            .filter_map(|id| shared.bodies.get(&id).map(|b| (id, dist(b.pos, pos))))
                            .filter(|(_, d)| *d <= LOOKOUT_M)
                            .min_by(|x, y| x.1.total_cmp(&y.1));
                        if let Some((threat, d)) = threat {
                            if tick >= state.orders[i].next_call {
                                state.orders[i].next_call = tick + (LOOKOUT_REPEAT_S * crate::TICKS_PER_SECOND as f32) as u64;
                                push(shared, EventKind::LookoutAlarm { who: o.who, threat, distance_m: d });
                                let _ = humans.emit_noise_by(pos, LOOKOUT_CHIRP_M, crate::humans::NoiseSource::Crew, Some(o.who));
                            }
                        }
                        None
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
                // A decoy that is done goes back to following; anything else is over.
                if state.orders[i].kind == CallKind::Send(Errand::Follow) && o.kind == CallKind::Send(Errand::Decoy) {
                    i += 1;
                } else {
                    state.orders.remove(i);
                }
            }
            None => i += 1,
        }
    }
}

/// A lookout warns of a person or dog out of doors this close, at most every few seconds, with a soft chirp.
pub const LOOKOUT_M: f32 = 12.0;
const LOOKOUT_REPEAT_S: f32 = 4.0;
const LOOKOUT_CHIRP_M: f32 = 5.0;
/// A follower keeps about this far from the caller.
pub const FOLLOW_M: f32 = 1.5;
/// Seconds between a decoy's calls while it shows itself.
const DECOY_CALL_EVERY_S: f32 = 1.5;
/// Seconds nobody must be after it, or near it, before a decoy comes back.
const DECOY_QUIET_S: f32 = 2.0;
/// A chaser this close sends a decoy on the ground running straight away.
const DECOY_EVADE_M: f32 = 7.0;
/// A decoy at its refuge goes up once the chaser is this close (before that it waits at the foot, in sight).
const DECOY_CLIMB_AT_M: f32 = 6.0;
/// A decoy lying low waits until nobody is this close.
const DECOY_WATCH_M: f32 = 12.0;

/// Whether an animal can run straight from `a` to `b` without meeting something it would climb instead: a building,
/// a tree trunk, a drainpipe, or a fence other than `allow` (the one it is meant to climb).
pub fn clear_run(map: &MapData, a: Vec2, b: Vec2, allow: Option<usize>) -> bool {
    let n = (dist(a, b) / 0.4).ceil().max(1.0) as u32;
    let trunks: Vec<(Vec2, f32)> = map.trees.iter().filter_map(|t| map.props.get(t.prop as usize).map(|p| (p.pos, t.trunk_radius_m))).collect();
    for i in 0..=n {
        let t = i as f32 / n as f32;
        let q = Vec2::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t);
        if !map.in_bounds(q) || map.buildings.iter().any(|bd| crate::map::point_in_polygon(q, &bd.footprint)) {
            return false;
        }
        if trunks.iter().any(|(c, r)| dist(*c, q) < r + 1.0) || map.drainpipes.iter().any(|d| dist(d.pos, q) < 0.7) {
            return false;
        }
    }
    let cross = |p: Vec2, q: Vec2, c: Vec2, d: Vec2| {
        let o = |a: Vec2, b: Vec2, c: Vec2| (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
        (o(p, q, c) > 0.0) != (o(p, q, d) > 0.0) && (o(c, d, p) > 0.0) != (o(c, d, q) > 0.0)
    };
    !map.fences.iter().enumerate().any(|(fi, f)| Some(fi) != allow && f.points.windows(2).any(|w| cross(a, b, w[0], w[1])))
}

/// Where a decoy luring at `lure` runs to: the top of a solid fence 9-24 m from the person it is drawing off, on the
/// lure's side of them, that the person cannot simply walk round (out of their reach up there); with no such fence,
/// open ground 20 m on. `avoid` (the caller) is kept 8 m clear of.
pub fn decoy_refuge(map: &MapData, shared: &Shared, humans: &HumansState, lure: Vec2) -> Vec2 {
    use crate::map::FenceMaterial;
    let g = &humans.plan.grid;
    let avoid = shared.bodies.get(&shared.player).map_or(lure, |b| b.pos);
    let eye = humans
        .humans
        .iter()
        .filter(|h| h.presence == Presence::Outside)
        .filter_map(|h| shared.bodies.get(&h.id).map(|b| b.pos))
        .min_by(|a, b| dist(*a, lure).total_cmp(&dist(*b, lure)))
        .unwrap_or(lure);
    // Everyone else out of doors: the refuge, and the run to it, keep clear of them (a second person joining in close
    // by catches a decoy that runs past them).
    let others: Vec<Vec2> = humans
        .humans
        .iter()
        .filter(|h| h.presence == Presence::Outside)
        .map(|h| h.id)
        .chain(humans.pets.iter().filter(|p| p.presence == Presence::Outside && p.kind == PetKind::Dog).map(|p| p.id))
        .filter_map(|id| shared.bodies.get(&id).map(|b| b.pos))
        .filter(|p| dist(*p, eye) > 0.5 && dist(*p, lure) < 45.0)
        .collect();
    let seg_d = |a: Vec2, b: Vec2, p: Vec2| -> f32 {
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let l2 = (dx * dx + dy * dy).max(1e-6);
        let t = (((p.x - a.x) * dx + (p.y - a.y) * dy) / l2).clamp(0.0, 1.0);
        dist(p, Vec2::new(a.x + dx * t, a.y + dy * t))
    };
    let clear_of_others = |q: Vec2| others.iter().all(|o| dist(*o, q) >= 8.0 && seg_d(lure, q, *o) >= 4.0);
    let dir = {
        let v = Vec2::new(lure.x - eye.x, lure.y - eye.y);
        let l = v.x.hypot(v.y).max(1e-3);
        Vec2::new(v.x / l, v.y / l)
    };
    let add = |a: Vec2, v: Vec2, k: f32| Vec2::new(a.x + v.x * k, a.y + v.y * k);
    let mut best: Option<(f32, Vec2)> = None;
    for (fi, f) in map.fences.iter().enumerate() {
        // A solid fence with a top to stand on (railings and mesh are squeezed through, hedges have no top).
        if !(1.0..=2.2).contains(&f.height) || f.top_width_cm < 5.0 || f.see_through_cm > 0.0 || matches!(f.material, FenceMaterial::Hedge | FenceMaterial::ChainLink) {
            continue;
        }
        // Not through a gate, a missing panel or a hole: over the fence itself.
        let open: Vec<(f32, f32)> = map.openings.iter().filter(|o| o.fence == fi as u32).map(|o| (o.s0 - 1.0, o.s1 + 1.0)).collect();
        let mut s_at = 0.0;
        for w in f.points.windows(2) {
            let len = dist(w[0], w[1]);
            let s_seg = s_at;
            s_at += len;
            if len < 0.5 {
                continue;
            }
            let along = Vec2::new((w[1].x - w[0].x) / len, (w[1].y - w[0].y) / len);
            let n = (len / 0.5).ceil().max(1.0) as u32;
            for i in 1..n {
                let t = i as f32 / n as f32;
                if open.iter().any(|&(a, b)| (a..=b).contains(&(s_seg + len * t))) {
                    continue;
                }
                let p = Vec2::new(w[0].x + (w[1].x - w[0].x) * t, w[0].y + (w[1].y - w[0].y) * t);
                let v = Vec2::new(p.x - eye.x, p.y - eye.y);
                let d = v.x.hypot(v.y);
                if !(9.0..=24.0).contains(&d) || (v.x * dir.x + v.y * dir.y) < 0.55 * d || dist(p, avoid) < 8.0 {
                    continue;
                }
                let mut nrm = Vec2::new(-along.y, along.x);
                if nrm.x * v.x + nrm.y * v.y < 0.0 {
                    nrm = Vec2::new(-nrm.x, -nrm.y);
                }
                // Just past the line: the decoy climbs onto the top and stays there, out of reach.
                let top = add(p, nrm, 0.6);
                let beyond = add(p, nrm, 2.0);
                let near = add(p, nrm, -1.0);
                if !map.in_bounds(beyond) || map.is_blocked(beyond) || map.is_blocked(near) || !g.walkable(near) || !clear_run(map, lure, top, Some(fi)) || !clear_of_others(top) {
                    continue;
                }
                let score = (d - 16.0).abs() + if d < 12.0 { 6.0 } else { 0.0 };
                if best.is_some_and(|b| score >= b.0) {
                    continue;
                }
                // The person must not be able to walk round: no way to the far side within 12 m.
                let walk_round = g.find_path(near, beyond, 8.0, 20_000).is_some_and(|p| {
                    let mut at = near;
                    let mut l = 0.0;
                    for q in &p {
                        l += dist(at, *q);
                        at = *q;
                    }
                    l <= 12.0
                });
                if !walk_round {
                    best = Some((score, top));
                }
            }
        }
    }
    // A tree it can go up is as good as a fence top: the trunk's far side, 6-24 m off on the lure's side.
    for t in &map.trees {
        let Some(prop) = map.props.get(t.prop as usize) else { continue };
        let c = prop.pos;
        let v = Vec2::new(c.x - eye.x, c.y - eye.y);
        let d = v.x.hypot(v.y);
        if !(6.0..=24.0).contains(&d) || (v.x * dir.x + v.y * dir.y) < 0.4 * d || dist(c, avoid) < 6.0 {
            continue;
        }
        if !clear_run(map, lure, add(c, dir, -(t.trunk_radius_m + 1.05)), None) || !clear_of_others(c) {
            continue;
        }
        let score = (d - 16.0).abs() + if d < 12.0 { 6.0 } else { 0.0 } - 1.0;
        if best.is_some_and(|b| score >= b.0) {
            continue;
        }
        best = Some((score, c));
    }
    // Nothing to get up: open ground 20 m on, turned away from anyone else if the straight line passes them.
    best.map(|b| b.1).unwrap_or_else(|| {
        [0.0_f32, 30.0, -30.0, 60.0, -60.0].iter().map(|deg| {
            let (s, c) = deg.to_radians().sin_cos();
            add(eye, Vec2::new(dir.x * c - dir.y * s, dir.x * s + dir.y * c), 20.0)
        }).find(|q| clear_of_others(*q)).unwrap_or_else(|| add(eye, dir, 20.0))
    })
}

/// One tick of a decoy run. Returns the order as it now stands and, when it is over, the event that ends it.
fn step_decoy(o: &Order, a: &mut CrewAnimal, map: &MapData, shared: &mut Shared, humans: &mut HumansState, pos: Vec2, heading: &mut Vec2) -> (Order, Option<EventKind>) {
    let tick = shared.tick;
    let mut o = o.clone();
    let mut here = pos;
    // The nearest of everyone after it (a second person joining in is as dangerous as the first).
    let chased = humans
        .chasers_of(o.who)
        .into_iter()
        .filter_map(|c| shared.bodies.get(&c).map(|b| (c, dist(b.pos, pos))))
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(c, _)| c);
    let z = shared.bodies.get(&o.who).map_or(0.0, |b| b.z);
    let secs = |t: u64| (tick.saturating_sub(t)) as f32 / crate::TICKS_PER_SECOND as f32;
    match o.phase {
        DecoyPhase::ToLure => {
            if chased.is_some() {
                o.phase = DecoyPhase::Fleeing;
            } else if dist(pos, o.place) <= 0.6 {
                o.phase = DecoyPhase::Luring;
                o.since = tick;
            } else {
                let _ = crew::walk(a, map, &mut shared.movers, o.place, true, &mut here, heading);
            }
        }
        DecoyPhase::Luring => {
            if chased.is_some() {
                o.phase = DecoyPhase::Fleeing;
            } else {
                if dist(pos, o.place) > 0.6 {
                    let _ = crew::walk(a, map, &mut shared.movers, o.place, false, &mut here, heading);
                } else {
                    a.clear_path();
                }
                if tick >= o.next_call {
                    o.next_call = tick + (DECOY_CALL_EVERY_S * crate::TICKS_PER_SECOND as f32) as u64;
                    let _ = humans.emit_noise_by(pos, crate::humans::CHATTER_NOISE_M, crate::humans::NoiseSource::Crew, Some(o.who));
                }
            }
        }
        DecoyPhase::Fleeing => {
            // On to the refuge, unless that is into the chasers closing in: then away from all of them together
            // (each pushes harder the closer it is), not from one into the arms of another.
            let chaser = chased.and_then(|c| shared.bodies.get(&c).map(|b| b.pos));
            let near: Vec<Vec2> = humans
                .chasers_of(o.who)
                .into_iter()
                .filter_map(|c| shared.bodies.get(&c).map(|b| b.pos))
                .filter(|c| z <= crate::humans::REACH_Z_M && dist(*c, pos) <= DECOY_EVADE_M)
                .collect();
            let evade = (!near.is_empty()).then_some(());
            let to_flee = Vec2::new(o.flee_to.x - pos.x, o.flee_to.y - pos.y);
            let target = if near.is_empty() {
                o.flee_to
            } else {
                let (mut ax, mut ay) = (0.0_f32, 0.0_f32);
                for c in &near {
                    let d = dist(pos, *c).max(0.3);
                    ax += (pos.x - c.x) / (d * d);
                    ay += (pos.y - c.y) / (d * d);
                }
                let l = ax.hypot(ay).max(1e-6);
                let away = Vec2::new(ax / l, ay / l);
                let fl = to_flee.x.hypot(to_flee.y).max(1e-6);
                if (away.x * to_flee.x + away.y * to_flee.y) / fl > -0.2 {
                    o.flee_to
                } else {
                    Vec2::new(pos.x + away.x * 8.0, pos.y + away.y * 8.0)
                }
            };
            if let (Some(t), true) = (evade.map(|_| target), dist(pos, o.flee_to) <= 2.5 && z <= 0.3) {
                // Cornered at the foot of the refuge before it got up: run.
                if t != o.flee_to {
                    o.since = 0;
                    let _ = crew::walk(a, map, &mut shared.movers, t, true, &mut here, heading);
                    return (o, None);
                }
            }
            if dist(pos, o.flee_to) <= 2.5 {
                // At the refuge. Leading the chase means keeping it going: on the ground in sight, it waits at the
                // foot while the chaser is still coming; once they are close (or nobody is after it) it goes up:
                // pushing into the fence or trunk, the body climbs it, out of reach.
                let chaser_d = chaser.map_or(f32::MAX, |c| dist(c, pos));
                let hold = chased.is_some() && z <= 0.3 && chaser_d > DECOY_CLIMB_AT_M;
                if let Some(d) = shared.movers.drivers.get(&o.who) {
                    let input = if hold { crate::motion::Input::default() } else { crate::world::Movers::toward(d, o.flee_to, true, false) };
                    shared.movers.steer(o.who, input);
                }
                if hold {
                    o.since = tick;
                }
                a.clear_path();
                if o.since == 0 {
                    o.since = tick;
                }
                if z > crate::humans::REACH_Z_M || (dist(pos, o.flee_to) <= 0.6 && secs(o.since) > 3.0) {
                    o.phase = DecoyPhase::LyingLow;
                    o.since = tick;
                }
            } else {
                o.since = 0;
                let _ = crew::walk(a, map, &mut shared.movers, target, true, &mut here, heading);
            }
        }
        DecoyPhase::LyingLow => {
            // Down only once nobody is after it or standing near (shooing it at the fence foot).
            let near = humans.humans.iter().any(|h| h.presence == Presence::Outside && shared.bodies.get(&h.id).is_some_and(|b| dist(b.pos, pos) < DECOY_WATCH_M));
            // On the ground with a chaser closing in: run straight away from them.
            let chaser = chased.and_then(|c| shared.bodies.get(&c).map(|b| b.pos)).filter(|c| z <= crate::humans::REACH_Z_M && dist(*c, pos) <= DECOY_EVADE_M);
            if let Some(c) = chaser {
                let d = dist(pos, c).max(1e-3);
                let away = Vec2::new(pos.x + (pos.x - c.x) / d * 8.0, pos.y + (pos.y - c.y) / d * 8.0);
                let _ = crew::walk(a, map, &mut shared.movers, away, true, &mut here, heading);
                o.since = tick;
                return (o, None);
            }
            if z > 0.3 {
                // Up on the fence or in the tree: stay put.
                if let Some(d) = shared.movers.drivers.get(&o.who) {
                    let input = crate::world::Movers::toward(d, o.flee_to, false, true);
                    shared.movers.steer(o.who, input);
                }
            }
            a.clear_path();
            if chased.is_some() || near {
                o.since = tick;
            } else if secs(o.since) >= DECOY_QUIET_S {
                // Done: back to following the caller.
                let ev = EventKind::CallDone { who: o.who, kind: o.kind, ticks: (tick - o.made) as u32 };
                o.kind = CallKind::Send(Errand::Follow);
                return (o, Some(ev));
            }
        }
    }
    (o, None)
}
