
use sim::core::hash::{Hasher, StateHash};
use sim::core::ids::EntityId;
use sim::core::rng::Rng;
use crate::core::{Event, EventKind};
use crate::crew::{self, Activity, CrewAnimal, CrewState, Walk};
use sim::humans::{HumansState, PetKind, Presence};
use sim::map::{MapData, Vec2};
use crate::world::Shared;

pub const VOICE_M: f32 = 25.0;
pub const SOUND_MPS: f32 = 20.0;
pub const BASE_DELAY_TICKS: u32 = 10;
const REACTION_TICKS: u64 = 10;
const STAY_TICKS: u32 = 120;
pub const SCOUT_M: f32 = 25.0;
pub const FORAGE_M: f32 = 8.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Errand {
    Scout,
    Forage,
    Scheme,
    Follow,
    Stay,
    Decoy,
    Attack,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallKind {
    Warning,
    Come,
    EscapeRoute,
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
            CallKind::Send(Errand::Attack) => 9,
        }
    }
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
            CallKind::Send(Errand::Attack) => "attack",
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
            "attack" => CallKind::Send(Errand::Attack),
            _ => return None,
        })
    }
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
            CallKind::Send(Errand::Attack) => "attack there",
        }
    }
    pub fn has_place(self) -> bool {
        matches!(self, CallKind::EscapeRoute | CallKind::Send(_))
    }
    pub fn is_directed(self) -> bool {
        matches!(self, CallKind::Send(_))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallFailure {
    NoAuthority,
    UnknownAnimal,
    TargetAsleep,
    OutOfEarshot,
}

impl CallFailure {
    pub fn note(self) -> &'static str {
        match self {
            CallFailure::NoAuthority => "it does not take orders from you; lead an operation it is part of, or outrank it",
            CallFailure::UnknownAnimal => "there is no such animal",
            CallFailure::TargetAsleep => "it is asleep",
            CallFailure::OutOfEarshot => "it is out of earshot",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallOutcome {
    Heeded,
    Asleep,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DropReason {
    Scared,
    Night,
    Unreachable,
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
            DropReason::NothingThere => "found nothing to eat there",
        }
    }
}


#[derive(Clone, Debug, PartialEq)]
struct Pending {
    due: u64,
    who: EntityId,
    kind: CallKind,
    place: Vec2,
    made: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Order {
    pub who: EntityId,
    pub kind: CallKind,
    pub place: Vec2,
    pub made: u64,
    pub start: u64,
    pub run: bool,
    pub caller: EntityId,
    pub phase: DecoyPhase,
    pub flee_to: Vec2,
    since: u64,
    next_call: u64,
}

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
    pub orders: Vec<Order>,
    rng: Rng,
}

impl Default for CallsState {
    fn default() -> Self {
        CallsState { pending: Vec::new(), orders: Vec::new(), rng: Rng::new(0) }
    }
}

impl CallsState {
    pub fn follow(&mut self, who: EntityId, caller: EntityId, tick: u64, at: Vec2) {
        self.orders.retain(|o| o.who != who);
        self.orders.push(Order {
            who,
            kind: CallKind::Send(Errand::Follow),
            place: at,
            made: tick,
            start: tick,
            run: true,
            caller,
            phase: DecoyPhase::ToLure,
            flee_to: at,
            since: tick,
            next_call: tick,
        });
    }

    pub fn order_of(&self, who: EntityId) -> Option<&Order> {
        self.orders.iter().find(|o| o.who == who)
    }

    pub fn new(seed: u64) -> CallsState {
        CallsState { pending: Vec::new(), orders: Vec::new(), rng: Rng::new(seed ^ 0xCA11_5000_0000_0003) }
    }

    pub fn forget(&mut self, who: EntityId) {
        self.orders.retain(|o| o.who != who);
        self.pending.retain(|p| p.who != who);
    }

    pub fn has_order(&self, who: EntityId) -> bool {
        self.orders.iter().any(|o| o.who == who)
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
        }
        h.write_u64(self.orders.len() as u64);
        for o in &self.orders {
            o.who.hash_into(h);
            h.write_u8(o.kind.code());
            hv(h, o.place);
            h.write_u64(o.made);
            h.write_u64(o.start);
            h.write_u8(o.run as u8);
            h.write_u8(o.phase as u8);
            hv(h, o.flee_to);
        }
        self.rng.hash_into(h);
    }
}


fn dist(a: Vec2, b: Vec2) -> f32 {
    crew::dist(a, b)
}

fn travel_ticks(d: f32) -> u32 {
    (d / SOUND_MPS * crate::TICKS_PER_SECOND as f32).ceil() as u32
}

pub fn direct_delay_ticks(d: f32) -> u32 {
    BASE_DELAY_TICKS + travel_ticks(d)
}


fn push(shared: &mut Shared, kind: EventKind) {
    let tick = shared.tick;
    shared.journal.push(Event { tick, kind });
}


impl CallsState {
    pub fn check(&self, shared: &sim::Shared, crew: &CrewState, allowed: bool, who: EntityId) -> Result<f32, CallFailure> {
        let a = crew.animal(who).ok_or(CallFailure::UnknownAnimal)?;
        if !allowed {
            return Err(CallFailure::NoAuthority);
        }
        if !a.is_awake(shared.clock.hour()) {
            return Err(CallFailure::TargetAsleep);
        }
        let me = shared.bodies[&shared.player].pos;
        shared.bodies.get(&who).map(|b| dist(b.pos, me)).filter(|d| *d <= VOICE_M).ok_or(CallFailure::OutOfEarshot)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn call(
        &mut self,
        shared: &mut Shared,
        map: &MapData,
        crew: &CrewState,
        mine: Option<u32>,
        can_order: &dyn Fn(EntityId) -> bool,
        kind: CallKind,
        who: Option<EntityId>,
        place_dm: (i32, i32),
    ) {
        let fail = |shared: &mut Shared, why| push(shared, EventKind::CallFailed { why });
        let Some(me) = shared.bodies.get(&shared.player).map(|b| b.pos) else { return };
        let (hour, tick) = (shared.clock.hour(), shared.tick);
        let place = if kind.has_place() { crew::walkable_near(map, Vec2::new(place_dm.0 as f32 / 10.0, place_dm.1 as f32 / 10.0)) } else { me };
        let hears = |a: &CrewAnimal, shared: &Shared| shared.bodies.get(&a.id).map(|b| dist(b.pos, me)).filter(|d| *d <= VOICE_M && a.is_awake(hour));
        let Some(who) = who else {
            let heard: Vec<(EntityId, f32)> = crew
                .animals
                .iter()
                .filter(|a| mine.is_some() && a.squad == mine && (kind == CallKind::Warning || can_order(a.id)))
                .filter_map(|a| hears(a, shared).map(|d| (a.id, d)))
                .collect();
            for (who, d) in &heard {
                self.pending.push(Pending { due: tick + direct_delay_ticks(*d) as u64, who: *who, kind, place, made: tick });
            }
            return push(shared, EventKind::CallMade { kind, recipients: heard.len() as u32 });
        };
        let d = match self.check(shared, crew, can_order(who), who) {
            Ok(d) => d,
            Err(why) => return fail(shared, why),
        };
        self.pending.push(Pending { due: tick + direct_delay_ticks(d) as u64, who, kind, place, made: tick });
        push(shared, EventKind::CallMade { kind, recipients: 1 });
    }
}


impl CallsState {
    pub fn assign(&mut self, crew: &mut CrewState, shared: &sim::Shared, who: EntityId, place: Vec2, run: bool) {
        let Some(a) = crew.animals.iter_mut().find(|a| a.id == who) else { return };
        let tick = shared.tick;
        self.orders.retain(|o| o.who != who);
        self.orders.push(Order { who, kind: CallKind::Send(Errand::Scheme), place, made: tick, start: tick + 6, run, caller: who, phase: DecoyPhase::ToLure, flee_to: place, since: tick, next_call: tick });
        a.activity = Activity::Answering;
        a.target = None;
        a.eat_item = None;
        a.clear_path();
    }

    pub fn scatter(&mut self, crew: &mut CrewState, who: EntityId) {
        self.orders.retain(|o| o.who != who);
        self.pending.retain(|p| p.who != who);
        if let Some(a) = crew.animals.iter_mut().find(|a| a.id == who) {
            set_fleeing(a);
        }
    }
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

pub fn step_calls(state: &mut CallsState, shared: &mut Shared, map: &MapData, crew: &mut CrewState, humans: &mut HumansState) {
    let tick = shared.tick;
    let hour = shared.clock.hour();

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
        let Some(a) = crew.animal_mut(p.who) else { continue };
        let outcome = if a.is_awake(hour) { CallOutcome::Heeded } else { CallOutcome::Asleep };
        push(shared, EventKind::CallReceived { who: p.who, kind: p.kind, outcome, delay_ticks: (tick - p.made) as u32 });
        if outcome == CallOutcome::Asleep {
            continue;
        }
        a.activity = Activity::Answering;
        a.target = None;
        a.eat_item = None;
        a.clear_path();
        let flee_to = if p.kind == CallKind::Send(Errand::Decoy) { decoy_refuge(map, shared, humans, p.place) } else { p.place };
        state.orders.retain(|o| o.who != p.who);
        state.orders.push(Order {
            who: p.who,
            kind: p.kind,
            place: p.place,
            made: p.made,
            start: tick + REACTION_TICKS,
            run: true,
            caller: shared.player,
            phase: DecoyPhase::ToLure,
            flee_to,
            since: tick,
            next_call: tick,
        });
    }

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
                a.activity = Activity::Answering;
                let (next, ev) = step_decoy(&state.orders[i], a, map, shared, humans, pos, &mut heading);
                state.orders[i] = next;
                ev
            } else if o.kind == CallKind::Send(Errand::Follow) && tick >= o.start {
                a.activity = Activity::Answering;
                let to = shared.bodies.get(&o.caller).map_or(pos, |b| b.pos);
                let d = dist(pos, to);
                if d > FOLLOW_M * 2.0 {
                    let to = if d > FOLLOW_PATH_M { Vec2::new((to.x / 4.0).round() * 4.0, (to.y / 4.0).round() * 4.0) } else { to };
                    if d <= FOLLOW_PATH_M {
                        a.head_straight(to);
                    }
                    let _ = crew::walk(a, map, &humans.plan.grid, &mut shared.movers, to, d > 8.0, &mut pos, &mut heading);
                } else {
                    a.clear_path();
                }
                None
            } else if crew::threatened(a.def(), a.profile.attr(crate::profile::Attr::Nerve), pos, shared, humans) && !matches!(o.kind, CallKind::Send(Errand::Stay | Errand::Follow | Errand::Decoy | Errand::Scout)) {
                set_fleeing(a);
                Some(dropped(DropReason::Scared))
            } else if tick < o.start {
                a.activity = Activity::Answering;
                None
            } else {
                a.activity = Activity::Answering;
                a.target = Some(o.place);
                match crew::walk(a, map, &humans.plan.grid, &mut shared.movers, o.place, o.run, &mut pos, &mut heading) {
                    Walk::Moving => None,
                    Walk::Unreachable => {
                        settle(a, 40);
                        Some(dropped(DropReason::Unreachable))
                    }
                    Walk::Arrived if o.kind == CallKind::Send(Errand::Stay) => {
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
                                let _ = humans.emit_noise_by(pos, LOOKOUT_CHIRP_M, sim::humans::NoiseSource::Crew, Some(o.who));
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

pub const LOOKOUT_M: f32 = 12.0;
const LOOKOUT_REPEAT_S: f32 = 4.0;
const LOOKOUT_CHIRP_M: f32 = 5.0;
pub const FOLLOW_M: f32 = 1.5;
const FOLLOW_PATH_M: f32 = 12.0;
const DECOY_CALL_EVERY_S: f32 = 1.5;
const DECOY_QUIET_S: f32 = 2.0;
const DECOY_EVADE_M: f32 = 7.0;
const DECOY_CLIMB_AT_M: f32 = 7.0;
const DECOY_WATCH_M: f32 = 12.0;

pub fn clear_run(map: &MapData, a: Vec2, b: Vec2, allow: Option<usize>) -> bool {
    let n = (dist(a, b) / 0.4).ceil().max(1.0) as u32;
    let trunks: Vec<(Vec2, f32)> = map.trees.iter().filter_map(|t| map.props.get(t.prop as usize).map(|p| (p.pos, t.trunk_radius_m))).collect();
    for i in 0..=n {
        let t = i as f32 / n as f32;
        let q = Vec2::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t);
        if !map.in_bounds(q) || map.buildings.iter().any(|bd| sim::map::point_in_polygon(q, &bd.footprint)) {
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

pub fn decoy_refuge(map: &MapData, shared: &sim::Shared, humans: &HumansState, lure: Vec2) -> Vec2 {
    use sim::map::FenceMaterial;
    let g = &humans.plan.grid;
    let avoid = shared.bodies.get(&shared.player).map_or(lure, |b| b.pos);
    let eye = humans
        .humans
        .iter()
        .filter(|h| h.presence == Presence::Outside)
        .filter_map(|h| shared.bodies.get(&h.id).map(|b| b.pos))
        .min_by(|a, b| dist(*a, lure).total_cmp(&dist(*b, lure)))
        .unwrap_or(lure);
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
        if !(1.0..=2.2).contains(&f.height) || f.top_width_cm < 5.0 || f.see_through_cm > 0.0 || matches!(f.material, FenceMaterial::Hedge | FenceMaterial::ChainLink) {
            continue;
        }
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
    best.map(|b| b.1).unwrap_or_else(|| {
        [0.0_f32, 30.0, -30.0, 60.0, -60.0].iter().map(|deg| {
            let (s, c) = deg.to_radians().sin_cos();
            add(eye, Vec2::new(dir.x * c - dir.y * s, dir.x * s + dir.y * c), 20.0)
        }).find(|q| clear_of_others(*q)).unwrap_or_else(|| add(eye, dir, 20.0))
    })
}

fn step_decoy(o: &Order, a: &mut CrewAnimal, map: &MapData, shared: &mut Shared, humans: &mut HumansState, pos: Vec2, heading: &mut Vec2) -> (Order, Option<EventKind>) {
    let tick = shared.tick;
    let mut o = o.clone();
    let mut here = pos;
    let chased = humans
        .chasers_of(o.who)
        .into_iter()
        .filter_map(|c| shared.bodies.get(&c).map(|b| (c, dist(b.pos, pos))))
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(c, _)| c);
    let z = shared.bodies.get(&o.who).map_or(0.0, |b| (b.z - map.ground_height(pos)).max(0.0));
    let secs = |t: u64| (tick.saturating_sub(t)) as f32 / crate::TICKS_PER_SECOND as f32;
    match o.phase {
        DecoyPhase::ToLure => {
            if chased.is_some() {
                o.phase = DecoyPhase::Fleeing;
            } else if dist(pos, o.place) <= 0.6 {
                o.phase = DecoyPhase::Luring;
                o.since = tick;
            } else {
                let _ = crew::walk(a, map, &humans.plan.grid, &mut shared.movers, o.place, true, &mut here, heading);
            }
        }
        DecoyPhase::Luring => {
            if chased.is_some() {
                o.phase = DecoyPhase::Fleeing;
            } else {
                if dist(pos, o.place) > 0.6 {
                    let _ = crew::walk(a, map, &humans.plan.grid, &mut shared.movers, o.place, false, &mut here, heading);
                } else {
                    a.clear_path();
                }
                if tick >= o.next_call {
                    o.next_call = tick + (DECOY_CALL_EVERY_S * crate::TICKS_PER_SECOND as f32) as u64;
                    let _ = humans.emit_noise_by(pos, sim::humans::CHATTER_NOISE_M, sim::humans::NoiseSource::Crew, Some(o.who));
                }
            }
        }
        DecoyPhase::Fleeing => {
            let chaser = chased.and_then(|c| shared.bodies.get(&c).map(|b| b.pos));
            let near: Vec<Vec2> = humans
                .chasers_of(o.who)
                .into_iter()
                .filter_map(|c| shared.bodies.get(&c).map(|b| b.pos))
                .filter(|c| z <= sim::humans::REACH_Z_M && dist(*c, pos) <= DECOY_EVADE_M)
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
                if t != o.flee_to {
                    o.since = 0;
                    a.head_straight(t);
                    let _ = crew::walk(a, map, &humans.plan.grid, &mut shared.movers, t, true, &mut here, heading);
                    return (o, None);
                }
            }
            if dist(pos, o.flee_to) <= 2.5 {
                let chaser_d = chaser.map_or(f32::MAX, |c| dist(c, pos));
                if chaser_d <= 4.0 && z <= 0.3 && dist(pos, o.flee_to) <= 1.2 && !near.is_empty() {
                    let c = near[0];
                    let d = dist(pos, c).max(1e-3);
                    o.flee_to = Vec2::new(pos.x + (pos.x - c.x) / d * 12.0, pos.y + (pos.y - c.y) / d * 12.0);
                    o.since = 0;
                    a.head_straight(o.flee_to);
                    let _ = crew::walk(a, map, &humans.plan.grid, &mut shared.movers, o.flee_to, true, &mut here, heading);
                    return (o, None);
                }
                let hold = chased.is_some() && z <= 0.3 && chaser_d > DECOY_CLIMB_AT_M;
                if let Some(d) = shared.movers.drivers.get(&o.who) {
                    let input = if hold { sim::motion::Input::default() } else { crate::world::Movers::toward(d, o.flee_to, true, false) };
                    shared.movers.steer(o.who, input);
                }
                if hold {
                    o.since = tick;
                }
                a.clear_path();
                if o.since == 0 {
                    o.since = tick;
                }
                if z > sim::humans::REACH_Z_M || (dist(pos, o.flee_to) <= 0.6 && secs(o.since) > 3.0) {
                    o.phase = DecoyPhase::LyingLow;
                    o.since = tick;
                }
            } else {
                o.since = 0;
                if target != o.flee_to || dist(pos, o.flee_to) <= 3.5 {
                    a.head_straight(target);
                }
                let _ = crew::walk(a, map, &humans.plan.grid, &mut shared.movers, target, true, &mut here, heading);
            }
        }
        DecoyPhase::LyingLow => {
            let near = humans.humans.iter().any(|h| h.presence == Presence::Outside && shared.bodies.get(&h.id).is_some_and(|b| dist(b.pos, pos) < DECOY_WATCH_M));
            let chaser = chased.and_then(|c| shared.bodies.get(&c).map(|b| b.pos)).filter(|c| z <= sim::humans::REACH_Z_M && dist(*c, pos) <= DECOY_EVADE_M);
            if let Some(c) = chaser {
                let d = dist(pos, c).max(1e-3);
                let away = Vec2::new(pos.x + (pos.x - c.x) / d * 8.0, pos.y + (pos.y - c.y) / d * 8.0);
                a.head_straight(away);
                    let _ = crew::walk(a, map, &humans.plan.grid, &mut shared.movers, away, true, &mut here, heading);
                o.since = tick;
                return (o, None);
            }
            if z > 0.3 {
                if let Some(d) = shared.movers.drivers.get(&o.who) {
                    let input = crate::world::Movers::toward(d, o.flee_to, false, true);
                    shared.movers.steer(o.who, input);
                }
            }
            a.clear_path();
            if chased.is_some() || near {
                o.since = tick;
            } else if secs(o.since) >= DECOY_QUIET_S {
                let ev = EventKind::CallDone { who: o.who, kind: o.kind, ticks: (tick - o.made) as u32 };
                o.kind = CallKind::Send(Errand::Follow);
                return (o, Some(ev));
            }
        }
    }
    (o, None)
}
