use area::geom::{dist_seg, point_in_polygon, seg_intersect};
use crate::crew::{self, Activity, CrewAnimal, CrewState, Walk};
use crate::tuning::tuning;
use crate::{emit, hash_fields, named, EventKind, Movers, Shared, TICKS_PER_SECOND};
use sim::core::hash::{Hasher, StateHash};
use sim::core::ids::EntityId;
use sim::core::rng::Rng;
use sim::humans::{HumansState, NoiseSource, PetKind, Presence};
use sim::map::{FenceMaterial, MapData, Vec2};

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

const CALL_TABLE: [(CallKind, &str, &str); 10] = [
    (CallKind::Warning, "warn", "warning"),
    (CallKind::Come, "come", "come here"),
    (CallKind::EscapeRoute, "escape", "escape route"),
    (CallKind::Send(Errand::Scout), "send-scout", "send to scout"),
    (CallKind::Send(Errand::Forage), "send-forage", "send to forage"),
    (CallKind::Send(Errand::Scheme), "send-scheme", "do their part"),
    (CallKind::Send(Errand::Follow), "follow", "follow me"),
    (CallKind::Send(Errand::Stay), "stay", "stay there"),
    (CallKind::Send(Errand::Decoy), "decoy", "draw them off"),
    (CallKind::Send(Errand::Attack), "attack", "attack there"),
];

impl CallKind {
    pub fn code(self) -> u8 { CALL_TABLE.iter().position(|(k, _, _)| *k == self).expect("all variants") as u8 }
    pub fn word(self) -> &'static str { CALL_TABLE[self.code() as usize].1 }
    pub fn name(self) -> &'static str { CALL_TABLE[self.code() as usize].2 }
    pub fn parse(s: &str) -> Option<CallKind> { CALL_TABLE.iter().find(|(_, w, _)| *w == s).map(|(k, _, _)| *k) }
    pub fn has_place(self) -> bool { matches!(self, CallKind::EscapeRoute | CallKind::Send(_)) }
    pub fn is_directed(self) -> bool { matches!(self, CallKind::Send(_)) }
}

named!(CallFailure {
    NoAuthority => "it does not take orders from you; lead an operation it is part of, or outrank it",
    UnknownAnimal => "there is no such animal",
    TargetAsleep => "it is asleep",
    OutOfEarshot => "it is out of earshot",
});
impl CallFailure {
    pub fn note(self) -> &'static str { self.word() }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallOutcome { Heeded, Asleep }

named!(DropReason {
    Scared => "got frightened and bolted",
    Night => "went home for the night",
    Unreachable => "could not find a way",
    NothingThere => "found nothing to eat there",
});
impl DropReason {
    pub fn code(self) -> u8 { self as u8 }
    pub fn name(self) -> &'static str { self.word() }
}

named!(DecoyPhase {
    ToLure => "running in to draw them off",
    Luring => "calling",
    Fleeing => "leading the chase away",
    LyingLow => "lying low",
});
impl DecoyPhase {
    pub fn name(self) -> &'static str { self.word() }
}

#[derive(Clone, Debug, PartialEq)]
struct Pending {
    due: u64,
    who: EntityId,
    kind: CallKind,
    place: Vec2,
    made: u64,
}

impl StateHash for Pending {
    fn hash_into(&self, h: &mut Hasher) {
        hash_fields!(h, self.due, self.who, self.kind.code(), self.place, self.made);
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum OrderMode {
    Simple,
    Follow { caller: EntityId },
    Stay { next_call: u64 },
    Decoy { phase: DecoyPhase, flee_to: Vec2, since: u64, next_call: u64 },
}

impl StateHash for OrderMode {
    fn hash_into(&self, h: &mut Hasher) {
        match *self {
            OrderMode::Simple => h.write_u8(0),
            OrderMode::Follow { caller } => hash_fields!(h, 1u8, caller),
            OrderMode::Stay { next_call } => hash_fields!(h, 2u8, next_call),
            OrderMode::Decoy { phase, flee_to, since, next_call } => hash_fields!(h, 3u8, phase as u8, flee_to, since, next_call),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Order {
    pub who: EntityId,
    pub kind: CallKind,
    pub place: Vec2,
    pub made: u64,
    pub start: u64,
    pub run: bool,
    pub mode: OrderMode,
}

impl Order {
    pub fn status(&self) -> &'static str {
        match self.mode {
            OrderMode::Decoy { phase, .. } => phase.name(),
            _ => self.kind.name(),
        }
    }
}

impl StateHash for Order {
    fn hash_into(&self, h: &mut Hasher) {
        hash_fields!(h, self.who, self.kind.code(), self.place, self.made, self.start, self.run, self.mode);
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

impl StateHash for CallsState {
    fn hash_into(&self, h: &mut Hasher) {
        hash_fields!(h, self.pending, self.orders, self.rng);
    }
}

pub fn direct_delay_ticks(d: f32) -> u32 {
    let t = &tuning().calls;
    t.base_delay_ticks + (d / t.sound_mps * TICKS_PER_SECOND as f32).ceil() as u32
}

impl CallsState {
    pub fn new(seed: u64) -> CallsState {
        CallsState { pending: Vec::new(), orders: Vec::new(), rng: Rng::new(seed ^ 0xCA11_5000_0000_0003) }
    }

    pub fn follow(&mut self, who: EntityId, caller: EntityId, tick: u64, at: Vec2) {
        self.orders.retain(|o| o.who != who);
        self.orders.push(Order { who, kind: CallKind::Send(Errand::Follow), place: at, made: tick, start: tick, run: true, mode: OrderMode::Follow { caller } });
    }

    pub fn order_of(&self, who: EntityId) -> Option<&Order> { self.orders.iter().find(|o| o.who == who) }
    pub fn forget(&mut self, who: EntityId) {
        self.orders.retain(|o| o.who != who);
        self.pending.retain(|p| p.who != who);
    }
    pub fn has_order(&self, who: EntityId) -> bool { self.orders.iter().any(|o| o.who == who) }

    pub fn check(&self, shared: &sim::Shared, crew: &CrewState, allowed: bool, who: EntityId) -> Result<f32, CallFailure> {
        let a = crew.animal(who).ok_or(CallFailure::UnknownAnimal)?;
        if !allowed { return Err(CallFailure::NoAuthority); }
        if !a.is_awake(shared.clock.hour()) { return Err(CallFailure::TargetAsleep); }
        let me = shared.bodies[&shared.player].pos;
        shared.bodies.get(&who).map(|b| b.pos.dist(me)).filter(|d| *d <= tuning().calls.voice_m).ok_or(CallFailure::OutOfEarshot)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn call(&mut self, shared: &mut Shared, map: &MapData, crew: &CrewState, mine: Option<u32>, can_order: &dyn Fn(EntityId) -> bool, kind: CallKind, who: Option<EntityId>, place_dm: (i32, i32)) {
        let Some(me) = shared.bodies.get(&shared.player).map(|b| b.pos) else { return };
        let (hour, tick) = (shared.clock.hour(), shared.tick);
        let place = if kind.has_place() { crew::walkable_near(map, Vec2::new(place_dm.0 as f32 / 10.0, place_dm.1 as f32 / 10.0)) } else { me };
        let voice = tuning().calls.voice_m;
        let Some(who) = who else {
            let heard: Vec<(EntityId, f32)> = crew
                .animals
                .iter()
                .filter(|a| mine.is_some() && a.squad == mine && (kind == CallKind::Warning || can_order(a.id)) && a.is_awake(hour))
                .filter_map(|a| shared.bodies.get(&a.id).map(|b| (a.id, b.pos.dist(me))).filter(|(_, d)| *d <= voice))
                .collect();
            for (who, d) in &heard {
                self.pending.push(Pending { due: tick + direct_delay_ticks(*d) as u64, who: *who, kind, place, made: tick });
            }
            return emit(shared, EventKind::CallMade { kind, recipients: heard.len() as u32 });
        };
        let d = match self.check(shared, crew, can_order(who), who) {
            Ok(d) => d,
            Err(why) => return emit(shared, EventKind::CallFailed { why }),
        };
        self.pending.push(Pending { due: tick + direct_delay_ticks(d) as u64, who, kind, place, made: tick });
        emit(shared, EventKind::CallMade { kind, recipients: 1 });
    }

    pub fn assign(&mut self, crew: &mut CrewState, shared: &sim::Shared, who: EntityId, place: Vec2, run: bool) {
        let Some(a) = crew.animal_mut(who) else { return };
        let tick = shared.tick;
        self.orders.retain(|o| o.who != who);
        self.orders.push(Order { who, kind: CallKind::Send(Errand::Scheme), place, made: tick, start: tick + 6, run, mode: OrderMode::Simple });
        a.activity = Activity::Answering;
        a.target = None;
        a.eat_item = None;
        a.clear_path();
    }

    pub fn scatter(&mut self, crew: &mut CrewState, who: EntityId) {
        self.forget(who);
        if let Some(a) = crew.animal_mut(who) {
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
    let t = &tuning().calls;
    let (tick, hour) = (shared.tick, shared.clock.hour());

    let mut arrived = Vec::new();
    state.pending.retain(|p| if p.due <= tick { arrived.push(p.clone()); false } else { true });
    for p in arrived {
        let Some(a) = crew.animal_mut(p.who) else { continue };
        let outcome = if a.is_awake(hour) { CallOutcome::Heeded } else { CallOutcome::Asleep };
        emit(shared, EventKind::CallReceived { who: p.who, kind: p.kind, outcome, delay_ticks: (tick - p.made) as u32 });
        if outcome == CallOutcome::Asleep {
            continue;
        }
        a.activity = Activity::Answering;
        a.target = None;
        a.eat_item = None;
        a.clear_path();
        let mode = match p.kind {
            CallKind::Send(Errand::Follow) => OrderMode::Follow { caller: shared.player },
            CallKind::Send(Errand::Stay) => OrderMode::Stay { next_call: tick },
            CallKind::Send(Errand::Decoy) => OrderMode::Decoy { phase: DecoyPhase::ToLure, flee_to: decoy_refuge(map, shared, humans, p.place), since: tick, next_call: tick },
            _ => OrderMode::Simple,
        };
        state.orders.retain(|o| o.who != p.who);
        state.orders.push(Order { who: p.who, kind: p.kind, place: p.place, made: p.made, start: tick + t.reaction_ticks, run: true, mode });
    }

    let mut i = 0;
    while i < state.orders.len() {
        let o = state.orders[i].clone();
        let Some(ai) = crew.animals.iter().position(|a| a.id == o.who) else { state.orders.remove(i); continue; };
        let Some(pos) = shared.bodies.get(&o.who).map(|b| b.pos) else { state.orders.remove(i); continue; };
        let a = &mut crew.animals[ai];
        let done = |ticks_from: u64| EventKind::CallDone { who: o.who, kind: o.kind, ticks: (tick - ticks_from) as u32 };
        let dropped = |why| EventKind::CallDropped { who: o.who, kind: o.kind, why };
        let finished: Option<EventKind> = if !a.is_awake(hour) {
            a.activity = Activity::Idle;
            a.clear_path();
            Some(dropped(DropReason::Night))
        } else if o.kind == CallKind::Warning && tick >= o.start {
            set_fleeing(a);
            Some(done(o.made))
        } else if matches!(o.mode, OrderMode::Decoy { .. }) && tick >= o.start {
            a.activity = Activity::Answering;
            let (next, ev) = step_decoy(&state.orders[i], a, map, shared, humans, pos);
            state.orders[i] = next;
            ev
        } else if let (OrderMode::Follow { caller }, true) = (&o.mode, tick >= o.start) {
            a.activity = Activity::Answering;
            let to = shared.bodies.get(caller).map_or(pos, |b| b.pos);
            let d = pos.dist(to);
            if d > t.follow_m * 2.0 {
                let to = if d > t.follow_path_m { Vec2::new((to.x / 4.0).round() * 4.0, (to.y / 4.0).round() * 4.0) } else { a.head_straight(to); to };
                let _ = crew::step_walk(a, shared, map, &humans.plan.grid, to, d > 8.0);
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
            match crew::step_walk(a, shared, map, &humans.plan.grid, o.place, o.run) {
                Walk::Moving => None,
                Walk::Unreachable => { settle(a, 40); Some(dropped(DropReason::Unreachable)) }
                Walk::Arrived if matches!(o.mode, OrderMode::Stay { .. }) => {
                    a.clear_path();
                    let pos = shared.bodies.get(&o.who).map_or(pos, |b| b.pos);
                    let threat = humans.humans.iter().filter(|h| h.presence == Presence::Outside).map(|h| h.id)
                        .chain(humans.pets.iter().filter(|p| p.presence == Presence::Outside && p.kind == PetKind::Dog).map(|p| p.id))
                        .filter_map(|id| shared.bodies.get(&id).map(|b| (id, b.pos.dist(pos))))
                        .filter(|(_, d)| *d <= t.lookout_m)
                        .min_by(|x, y| x.1.total_cmp(&y.1));
                    if let (Some((threat, d)), OrderMode::Stay { next_call }) = (threat, &mut state.orders[i].mode) {
                        if tick >= *next_call {
                            *next_call = tick + (t.lookout_repeat_s * TICKS_PER_SECOND as f32) as u64;
                            emit(shared, EventKind::LookoutAlarm { who: o.who, threat, distance_m: d });
                            let _ = humans.emit_noise_by(pos, t.lookout_chirp_m, NoiseSource::Crew, Some(o.who));
                        }
                    }
                    None
                }
                Walk::Arrived => {
                    let pos = shared.bodies.get(&o.who).map_or(pos, |b| b.pos);
                    match o.kind {
                        CallKind::Send(Errand::Forage) => {
                            let diet = &a.def().diet;
                            let found = crew.spots.iter().filter(|s| s.pos.dist(pos) <= t.forage_m).find_map(|s| s.items.iter().copied().find(|d| diet.contains(d)));
                            settle(a, t.stay_ticks);
                            match found {
                                Some(item) => {
                                    a.hunger = (a.hunger - 0.5).max(0.0);
                                    *a.meals.entry(item).or_insert(0) += 1;
                                    Some(done(o.made))
                                }
                                None => Some(dropped(DropReason::NothingThere)),
                            }
                        }
                        CallKind::Send(Errand::Scout) => {
                            settle(a, t.stay_ticks);
                            let near = |id: &EntityId| shared.bodies.get(id).is_some_and(|b| b.pos.dist(pos) <= t.scout_m);
                            let people = humans.humans.iter().filter(|h| h.presence == Presence::Outside && near(&h.id)).count() as u32;
                            let dogs = humans.pets.iter().filter(|p| p.presence == Presence::Outside && p.kind == PetKind::Dog && near(&p.id)).count() as u32;
                            emit(shared, EventKind::ScoutReport { who: o.who, people, dogs });
                            Some(done(o.made))
                        }
                        _ => { settle(a, t.stay_ticks); Some(done(o.made)) }
                    }
                }
            }
        };
        match finished {
            Some(ev) => {
                emit(shared, ev);
                if matches!(state.orders[i].mode, OrderMode::Follow { .. }) && matches!(o.mode, OrderMode::Decoy { .. }) {
                    i += 1;
                } else {
                    state.orders.remove(i);
                }
            }
            None => i += 1,
        }
    }
}

pub fn clear_run(map: &MapData, a: Vec2, b: Vec2, allow: Option<usize>) -> bool {
    let n = (a.dist(b) / 0.4).ceil().max(1.0) as u32;
    let trunks: Vec<(Vec2, f32)> = map.trees.iter().filter_map(|t| map.props.get(t.prop as usize).map(|p| (p.pos, t.trunk_radius_m))).collect();
    for i in 0..=n {
        let q = a.lerp(b, i as f32 / n as f32);
        if !map.in_bounds(q) || map.buildings.iter().any(|bd| point_in_polygon(q, &bd.footprint)) || trunks.iter().any(|(c, r)| c.dist(q) < r + 1.0) || map.drainpipes.iter().any(|d| d.pos.dist(q) < 0.7) {
            return false;
        }
    }
    !map.fences.iter().enumerate().any(|(fi, f)| Some(fi) != allow && f.points.windows(2).any(|w| seg_intersect(a, b, w[0], w[1]).is_some()))
}

pub fn decoy_refuge(map: &MapData, shared: &sim::Shared, humans: &HumansState, lure: Vec2) -> Vec2 {
    let g = &humans.plan.grid;
    let avoid = shared.bodies.get(&shared.player).map_or(lure, |b| b.pos);
    let eye = humans.humans.iter().filter(|h| h.presence == Presence::Outside).filter_map(|h| shared.bodies.get(&h.id).map(|b| b.pos)).min_by(|a, b| a.dist(lure).total_cmp(&b.dist(lure))).unwrap_or(lure);
    let others: Vec<Vec2> = humans.humans.iter().filter(|h| h.presence == Presence::Outside).map(|h| h.id)
        .chain(humans.pets.iter().filter(|p| p.presence == Presence::Outside && p.kind == PetKind::Dog).map(|p| p.id))
        .filter_map(|id| shared.bodies.get(&id).map(|b| b.pos))
        .filter(|p| p.dist(eye) > 0.5 && p.dist(lure) < 45.0)
        .collect();
    let clear_of_others = |q: Vec2| others.iter().all(|o| o.dist(q) >= 8.0 && dist_seg(*o, lure, q) >= 4.0);
    let dir = (lure - eye).norm();
    let mut best: Option<(f32, Vec2)> = None;
    for (fi, f) in map.fences.iter().enumerate() {
        if !(1.0..=2.2).contains(&f.height) || f.top_width_cm < 5.0 || f.see_through_cm > 0.0 || matches!(f.material, FenceMaterial::Hedge | FenceMaterial::ChainLink) {
            continue;
        }
        let open: Vec<(f32, f32)> = map.openings.iter().filter(|o| o.fence == fi as u32).map(|o| (o.s0 - 1.0, o.s1 + 1.0)).collect();
        let mut s_at = 0.0;
        for w in f.points.windows(2) {
            let len = w[0].dist(w[1]);
            let s_seg = s_at;
            s_at += len;
            if len < 0.5 { continue; }
            let along = (w[1] - w[0]) / len;
            let n = (len / 0.5).ceil().max(1.0) as u32;
            for i in 1..n {
                let t = i as f32 / n as f32;
                if open.iter().any(|&(a, b)| (a..=b).contains(&(s_seg + len * t))) { continue; }
                let p = w[0].lerp(w[1], t);
                let v = p - eye;
                let d = v.len();
                if !(9.0..=24.0).contains(&d) || v.dot(dir) < 0.55 * d || p.dist(avoid) < 8.0 { continue; }
                let mut nrm = along.perp();
                if nrm.dot(v) < 0.0 { nrm = -nrm; }
                let (top, beyond, near) = (p + nrm * 0.6, p + nrm * 2.0, p - nrm);
                if !map.in_bounds(beyond) || map.is_blocked(beyond) || map.is_blocked(near) || !g.walkable(near) || !clear_run(map, lure, top, Some(fi)) || !clear_of_others(top) { continue; }
                let score = (d - 16.0).abs() + if d < 12.0 { 6.0 } else { 0.0 };
                if best.is_some_and(|b| score >= b.0) { continue; }
                let walk_round = g.find_path(near, beyond, 8.0, 20_000).is_some_and(|pts| std::iter::once(near).chain(pts).collect::<Vec<_>>().windows(2).map(|w| w[0].dist(w[1])).sum::<f32>() <= 12.0);
                if !walk_round { best = Some((score, top)); }
            }
        }
    }
    for t in &map.trees {
        let Some(c) = map.props.get(t.prop as usize).map(|p| p.pos) else { continue };
        let v = c - eye;
        let d = v.len();
        if !(6.0..=24.0).contains(&d) || v.dot(dir) < 0.4 * d || c.dist(avoid) < 6.0 || !clear_run(map, lure, c - dir * (t.trunk_radius_m + 1.05), None) || !clear_of_others(c) {
            continue;
        }
        let score = (d - 16.0).abs() + if d < 12.0 { 6.0 } else { 0.0 } - 1.0;
        if best.is_none_or(|b| score < b.0) { best = Some((score, c)); }
    }
    best.map(|b| b.1).unwrap_or_else(|| {
        [20.0_f32, 14.0, 10.0]
            .into_iter()
            .flat_map(|r| [0.0_f32, 30.0, -30.0, 60.0, -60.0, 90.0, -90.0, 120.0, -120.0, 150.0, -150.0, 180.0].into_iter().map(move |deg| eye + dir.rot(deg.to_radians()) * r))
            .find(|q| map.in_bounds(*q) && !map.is_blocked(*q) && clear_of_others(*q))
            .unwrap_or_else(|| Vec2::new((eye.x + dir.x * 20.0).clamp(1.0, map.width - 1.0), (eye.y + dir.y * 20.0).clamp(1.0, map.height - 1.0)))
    })
}

fn step_decoy(o: &Order, a: &mut CrewAnimal, map: &MapData, shared: &mut Shared, humans: &mut HumansState, pos: Vec2) -> (Order, Option<EventKind>) {
    let t = &tuning().calls;
    let tick = shared.tick;
    let mut o = o.clone();
    let OrderMode::Decoy { ref mut phase, ref mut flee_to, ref mut since, ref mut next_call } = o.mode else { return (o, None) };
    let chased = humans.chasers_of(o.who).into_iter().filter_map(|c| shared.bodies.get(&c).map(|b| (c, b.pos.dist(pos)))).min_by(|a, b| a.1.total_cmp(&b.1)).map(|(c, _)| c);
    let z = shared.bodies.get(&o.who).map_or(0.0, |b| (b.z - map.ground_height(pos)).max(0.0));
    let secs = |s: u64| tick.saturating_sub(s) as f32 / TICKS_PER_SECOND as f32;
    match *phase {
        DecoyPhase::ToLure => {
            if chased.is_some() { *phase = DecoyPhase::Fleeing; }
            else if pos.dist(o.place) <= 0.6 { *phase = DecoyPhase::Luring; *since = tick; }
            else { let _ = crew::step_walk(a, shared, map, &humans.plan.grid, o.place, true); }
        }
        DecoyPhase::Luring => {
            if chased.is_some() {
                *phase = DecoyPhase::Fleeing;
            } else {
                if pos.dist(o.place) > 0.6 { let _ = crew::step_walk(a, shared, map, &humans.plan.grid, o.place, false); } else { a.clear_path(); }
                if tick >= *next_call {
                    *next_call = tick + (t.decoy_call_every_s * TICKS_PER_SECOND as f32) as u64;
                    let _ = humans.emit_noise_by(pos, sim::humans::CHATTER_NOISE_M, NoiseSource::Crew, Some(o.who));
                }
            }
        }
        DecoyPhase::Fleeing => {
            let chaser = chased.and_then(|c| shared.bodies.get(&c).map(|b| b.pos));
            let near: Vec<Vec2> = humans.chasers_of(o.who).into_iter().filter_map(|c| shared.bodies.get(&c).map(|b| b.pos)).filter(|c| z <= sim::humans::REACH_Z_M && c.dist(pos) <= t.decoy_evade_m).collect();
            let to_flee = *flee_to - pos;
            let target = if near.is_empty() {
                *flee_to
            } else {
                let away = near.iter().fold(Vec2::ZERO, |acc, c| { let d = pos.dist(*c).max(0.3); acc + (pos - *c) / (d * d) }).norm();
                if away.dot(to_flee) / to_flee.len().max(1e-6) > -0.2 { *flee_to } else { pos + away * 8.0 }
            };
            if !near.is_empty() && pos.dist(*flee_to) <= 2.5 && z <= 0.3 && target != *flee_to {
                *since = 0;
                a.head_straight(target);
                let _ = crew::step_walk(a, shared, map, &humans.plan.grid, target, true);
                return (o, None);
            }
            if pos.dist(*flee_to) <= 2.5 {
                let chaser_d = chaser.map_or(f32::MAX, |c| c.dist(pos));
                if chaser_d <= 4.0 && z <= 0.3 && pos.dist(*flee_to) <= 1.2 && !near.is_empty() {
                    *flee_to = pos + (pos - near[0]).norm() * 12.0;
                    *since = 0;
                    let goal = *flee_to;
                    a.head_straight(goal);
                    let _ = crew::step_walk(a, shared, map, &humans.plan.grid, goal, true);
                    return (o, None);
                }
                let hold = chased.is_some() && z <= 0.3 && chaser_d > t.decoy_climb_at_m;
                if let Some(d) = shared.movers.drivers.get(&o.who) {
                    let input = if hold { sim::motion::Input::default() } else { Movers::toward(d, *flee_to, true, false) };
                    shared.movers.steer(o.who, input);
                }
                if hold || *since == 0 { *since = tick; }
                a.clear_path();
                if z > sim::humans::REACH_Z_M || (pos.dist(*flee_to) <= 0.6 && secs(*since) > 3.0) {
                    *phase = DecoyPhase::LyingLow;
                    *since = tick;
                }
            } else {
                *since = 0;
                if target != *flee_to || pos.dist(*flee_to) <= 3.5 { a.head_straight(target); }
                let _ = crew::step_walk(a, shared, map, &humans.plan.grid, target, true);
            }
        }
        DecoyPhase::LyingLow => {
            let near = humans.humans.iter().any(|h| h.presence == Presence::Outside && shared.bodies.get(&h.id).is_some_and(|b| b.pos.dist(pos) < t.decoy_watch_m));
            if let Some(c) = chased.and_then(|c| shared.bodies.get(&c).map(|b| b.pos)).filter(|c| z <= sim::humans::REACH_Z_M && c.dist(pos) <= t.decoy_evade_m) {
                let away = pos + (pos - c).norm() * 8.0;
                a.head_straight(away);
                let _ = crew::step_walk(a, shared, map, &humans.plan.grid, away, true);
                *since = tick;
                return (o, None);
            }
            if z > 0.3 {
                if let Some(d) = shared.movers.drivers.get(&o.who) {
                    let input = Movers::toward(d, *flee_to, false, true);
                    shared.movers.steer(o.who, input);
                }
            }
            a.clear_path();
            if chased.is_some() || near {
                *since = tick;
            } else if secs(*since) >= t.decoy_quiet_s {
                let ev = EventKind::CallDone { who: o.who, kind: o.kind, ticks: (tick - o.made) as u32 };
                o.kind = CallKind::Send(Errand::Follow);
                o.mode = OrderMode::Follow { caller: shared.player };
                return (o, Some(ev));
            }
        }
    }
    (o, None)
}
