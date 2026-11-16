//! The per-tick step: perception, suspicion states and movement for humans and pets.

use std::collections::BTreeMap;

use super::nav::{dist, find_path, step_toward};
use super::perception::{
    hearing_strength, smell_strength, vision_strength, LightSource, Motion, Scene, Senses, NIGHT_AMBIENT,
    WINDOW_RADIUS, WINDOW_STRENGTH,
};
use super::*;
use crate::core::rng::Rng;
use crate::core::{Event, EventKind, DT};
use crate::map::MapData;
use crate::world::Body;

const AWARE_RATE: f32 = 1.2;
const AWARE_DECAY: f32 = 0.12;
const CURIOUS_AT: f32 = 0.3;
const CHASE_AT: f32 = 1.0;
const MAX_AWARE: f32 = 1.5;
/// Ticks without sensing before decay starts / before Curious gives way to Searching / Chasing gives up.
const DECAY_AFTER: u32 = 20;
const CURIOUS_LOSE: u32 = 60;
const CHASE_LOSE: u32 = 100;
/// A chase that has not ended in a capture after this many ticks (30 s) is called off, even if the
/// player is still in sight (pinned against a wall, out of reach, ...).
pub const CHASE_MAX: u32 = 600;
/// After giving up, the chaser cannot be provoked into chasing again for this many ticks (30 s).
pub(super) const CHASE_CALM: u32 = 600;
pub(super) const SEARCH_TICKS: u32 = 200;
/// Ticks (5 s) a walker whose search failed waits before searching again for a moved goal.
const RETRY_TICKS: u32 = 100;
const CATCH_COOLDOWN: u32 = 200;
const CATCH_RANGE: f32 = 1.4;

const CREEP_SPEED: f32 = 0.6;
const SEARCH_SPEED: f32 = 1.3;
const HUMAN_CHASE_SPEED: f32 = 4.5;
const DOG_CHASE_SPEED: f32 = 5.0;
const CAT_CHASE_SPEED: f32 = 4.5;
const DOG_ROAM_SPEED: f32 = 1.4;
const CAT_ROAM_SPEED: f32 = 1.0;
const FOLLOW_SPEED: f32 = 2.6;
const FOLLOW_GAP: f32 = 2.0;
const BARK_EVERY: u32 = 20;
const HISS_EVERY: u32 = 30;
const BARK_RADIUS: f32 = 14.0;
const HISS_RADIUS: f32 = 4.0;
const MUFFLE_INDOORS: f32 = 0.4;

struct Ctx<'a> {
    scene: Scene<'a>,
    bodies: &'a mut BTreeMap<EntityId, Body>,
    journal: &'a mut Vec<Event>,
    rng: &'a mut Rng,
    tick: u64,
    player: Vec2,
    motion: Motion,
    noises: &'a [Noise],
    new_noises: Vec<Noise>,
    day: u32,
    dow: u32,
    minute: u32,
    vigilance: f32,
    unreachable: &'a mut Unreachable,
}

#[derive(Default)]
struct Sensed {
    /// Vision or smell stimulus this tick (the player is in sight / scent).
    direct: f32,
    /// Strongest heard noise: (awareness bump, where).
    heard: Option<(f32, Vec2)>,
}

fn perceive(c: &Ctx, id: EntityId, senses: &Senses, pos: Vec2, heading: Vec2, outside: bool) -> Sensed {
    let mut s = Sensed::default();
    if outside {
        let v = vision_strength(&c.scene, senses, pos, heading, c.player, c.motion);
        s.direct = v.max(smell_strength(senses, pos, c.player));
    }
    let muffle = if outside { 1.0 } else { MUFFLE_INDOORS };
    for n in c.noises {
        if n.by == Some(id) {
            continue;
        }
        let h = hearing_strength(senses, muffle, pos, n.pos, n.radius);
        if h > 0.0 {
            let bump = CURIOUS_AT + 0.45 * h;
            if s.heard.map_or(true, |(b, _)| bump > b) {
                s.heard = Some((bump, n.pos));
            }
        }
    }
    s
}

impl Mind {
    /// Fold this tick's senses in and run the state machine. Returns the new alert if it changed.
    fn update(&mut self, s: &Sensed, player: Vec2) -> Option<Alert> {
        let before = self.alert;
        if s.direct > 0.0 {
            self.awareness = (self.awareness + s.direct * AWARE_RATE * DT).min(MAX_AWARE);
            self.lost = 0;
            self.last_known = Some(player);
        } else {
            self.lost = self.lost.saturating_add(1);
            if self.lost > DECAY_AFTER {
                self.awareness = (self.awareness - AWARE_DECAY * DT).max(0.0);
            }
        }
        if let Some((bump, at)) = s.heard {
            if bump > self.awareness {
                self.awareness = bump;
                self.last_known = Some(at);
                self.lost = 0;
            }
        }
        if self.calm > 0 {
            self.calm -= 1;
            self.awareness = self.awareness.min(CHASE_AT - 0.05);
        }
        let fresh = self.lost == 0;
        match self.alert {
            Alert::Unaware => {
                if self.awareness >= CHASE_AT {
                    self.alert = Alert::Chasing;
                } else if self.awareness >= CURIOUS_AT {
                    self.alert = Alert::Curious;
                }
            }
            Alert::Curious => {
                if self.awareness >= CHASE_AT {
                    self.alert = Alert::Chasing;
                } else if self.lost >= CURIOUS_LOSE {
                    self.alert = Alert::Searching;
                    self.timer = SEARCH_TICKS;
                } else if self.awareness < 0.12 {
                    self.alert = Alert::Unaware;
                }
            }
            Alert::Searching => {
                if self.awareness >= CHASE_AT {
                    self.alert = Alert::Chasing;
                } else if fresh && self.awareness >= CURIOUS_AT {
                    self.alert = Alert::Curious;
                } else {
                    self.timer = self.timer.saturating_sub(1);
                    if self.timer == 0 {
                        self.alert = Alert::Unaware;
                        self.awareness = 0.0;
                        self.last_known = None;
                    }
                }
            }
            Alert::Chasing => {
                self.chase = self.chase.saturating_add(1);
                if self.chase >= CHASE_MAX {
                    self.calm = CHASE_CALM;
                    self.awareness = self.awareness.min(0.6);
                    self.alert = Alert::Searching;
                    self.timer = SEARCH_TICKS;
                } else if self.lost >= CHASE_LOSE {
                    self.alert = Alert::Searching;
                    self.timer = SEARCH_TICKS;
                    self.awareness = self.awareness.min(0.6);
                }
            }
        }
        if self.alert != Alert::Chasing {
            self.chase = 0;
        }
        (self.alert != before).then_some(self.alert)
    }
}

/// Outcome of one tick of walking toward a goal.
#[derive(PartialEq, Eq)]
enum Walk {
    Moving,
    Arrived,
    /// First tick on which no route exists (journalled by the caller).
    Failed,
    /// Goal known to be unreachable; standing still.
    Stuck,
}

impl Walker {
    /// Walk `speed` m/s toward `goal`, re-routing when the goal moved more than `tol` metres.
    fn go(&mut self, un: &mut Unreachable, map: &MapData, pos: &mut Vec2, goal: Vec2, speed: f32, tol: f32, arrive: f32) -> Walk {
        if dist(*pos, goal) <= arrive {
            self.path.clear();
            return Walk::Arrived;
        }
        self.retry = self.retry.saturating_sub(1);
        let stale = self.goal.map_or(true, |g| dist(g, goal) > tol);
        if stale && self.failed && self.retry > 0 {
            // The last search failed moments ago: a goal that drifted a little is no likelier to be reachable.
            return Walk::Stuck;
        }
        if stale || (self.path.is_empty() && !self.failed) {
            self.goal = Some(goal);
            self.failed = false;
            if un.contains(map, *pos, goal) {
                self.path.clear();
                self.failed = true;
                return Walk::Stuck;
            }
            match find_path(map, *pos, goal) {
                Some(p) => self.path = p,
                None => {
                    self.path.clear();
                    self.failed = true;
                    self.retry = RETRY_TICKS;
                    if !map.is_blocked(*pos) && !map.is_blocked(goal) {
                        un.insert(map, *pos, goal);
                    }
                    return Walk::Failed;
                }
            }
        }
        if self.failed {
            return Walk::Stuck;
        }
        let mut budget = speed * DT;
        while budget > 0.0 {
            let Some(&wp) = self.path.first() else { break };
            let d = dist(*pos, wp);
            if d <= budget {
                *pos = wp;
                budget -= d;
                self.path.remove(0);
            } else {
                let (np, moved) = step_toward(map, *pos, wp, budget);
                *pos = np;
                if !moved {
                    // Wedged: drop the route so the next tick plans a new one.
                    self.path.clear();
                    self.goal = None;
                }
                break;
            }
        }
        if dist(*pos, goal) <= arrive {
            Walk::Arrived
        } else {
            Walk::Moving
        }
    }
}

fn heading_from(old: Vec2, new: Vec2, keep: Vec2) -> Vec2 {
    let (dx, dy) = (new.x - old.x, new.y - old.y);
    let l = (dx * dx + dy * dy).sqrt();
    if l > 1e-4 {
        Vec2::new(dx / l, dy / l)
    } else {
        keep
    }
}

fn face(from: Vec2, to: Vec2, keep: Vec2) -> Vec2 {
    heading_from(from, to, keep)
}

fn journal_route_failed(c: &mut Ctx, who: EntityId) {
    c.journal.push(Event { tick: c.tick, kind: EventKind::RouteFailed { who } });
}

fn presence_pos(h: &Household, p: Presence, cur: Vec2) -> Vec2 {
    match p {
        Presence::Indoors => h.door,
        Presence::Away => h.kerb,
        Presence::Outside => cur,
    }
}

/// Waypoints of an errand; `act` must be a sequence activity.
fn sequence(h: &Household, act: Activity) -> Vec<Vec2> {
    match act {
        Activity::BinOut => match (h.bin_home, h.bin_kerb) {
            (Some(b), Some(k)) => vec![b, k, h.door],
            _ => vec![],
        },
        Activity::BinIn => match (h.bin_home, h.bin_kerb) {
            (Some(b), Some(k)) => vec![k, b, h.door],
            _ => vec![],
        },
        Activity::DogWalk => vec![h.kerb, h.walk_far, h.kerb, h.door],
        _ => vec![],
    }
}

fn is_sequence(a: Activity) -> bool {
    matches!(a, Activity::BinOut | Activity::BinIn | Activity::DogWalk)
}

fn step_human(h: &mut Human, hh: &mut Household, c: &mut Ctx) {
    let body = c.bodies.get(&h.id).cloned().expect("human body exists");
    let (mut pos, mut heading) = (body.pos, body.heading);
    h.walking_dog = false;
    h.catch_cooldown = h.catch_cooldown.saturating_sub(1);

    if h.presence == Presence::Away {
        h.mind.reset();
    } else {
        let outside = h.presence == Presence::Outside;
        let mut s = perceive(c, h.id, &Senses::HUMAN, pos, heading, outside);
        // A neighbourhood that has lost a pest to the bins keeps a sharper eye out.
        s.direct *= 1.0 + c.vigilance;
        if let Some((bump, at)) = s.heard {
            s.heard = Some(((bump * (1.0 + c.vigilance)).min(CHASE_AT - 0.05), at));
        }
        if let Some(to) = h.mind.update(&s, c.player) {
            c.journal.push(Event { tick: c.tick, kind: EventKind::AlertChanged { who: h.id, to } });
        }
        if !outside && h.mind.alert != Alert::Unaware {
            // Heard something: come out to look.
            h.presence = Presence::Outside;
            pos = hh.door;
            h.walker.reset();
        }
    }

    if h.presence == Presence::Outside && h.mind.alert != Alert::Unaware {
        let old = pos;
        match h.mind.alert {
            Alert::Curious => {
                let at = h.mind.last_known.unwrap_or(c.player);
                heading = face(pos, at, heading);
                if dist(pos, at) > 2.0 {
                    let (np, _) = step_toward(c.scene.map, pos, at, CREEP_SPEED * DT);
                    pos = np;
                }
            }
            Alert::Searching => {
                let at = h.mind.last_known.unwrap_or(pos);
                match h.walker.go(c.unreachable, c.scene.map, &mut pos, at, SEARCH_SPEED, 0.5, 1.0) {
                    Walk::Failed => journal_route_failed(c, h.id),
                    Walk::Arrived => {
                        // Sweep the torch left and right.
                        let a = heading.y.atan2(heading.x) + h.sweep * 1.5 * DT;
                        heading = Vec2::new(a.cos(), a.sin());
                        if h.mind.timer % 40 == 0 {
                            h.sweep = -h.sweep;
                        }
                    }
                    _ => {}
                }
            }
            Alert::Chasing => {
                let target = c.player;
                if dist(pos, target) <= CATCH_RANGE {
                    if h.catch_cooldown == 0 {
                        c.journal.push(Event { tick: c.tick, kind: EventKind::PlayerCaught { by: h.id } });
                        h.catch_cooldown = CATCH_COOLDOWN;
                        h.mind.alert = Alert::Searching;
                        h.mind.timer = SEARCH_TICKS;
                        h.mind.awareness = 0.5;
                        c.journal.push(Event {
                            tick: c.tick,
                            kind: EventKind::AlertChanged { who: h.id, to: Alert::Searching },
                        });
                    }
                    heading = face(pos, target, heading);
                } else if h.walker.go(c.unreachable, c.scene.map, &mut pos, target, HUMAN_CHASE_SPEED, 2.0, CATCH_RANGE * 0.8)
                    == Walk::Failed
                {
                    // No way to the player (walled off, or round a block too long to chase): call it off.
                    journal_route_failed(c, h.id);
                    h.mind.give_up();
                    c.journal.push(Event { tick: c.tick, kind: EventKind::AlertChanged { who: h.id, to: Alert::Searching } });
                }
            }
            Alert::Unaware => {}
        }
        if h.mind.alert != Alert::Curious {
            heading = heading_from(old, pos, heading);
        }
        if h.mind.alert == Alert::Unaware {
            h.walker.reset();
        }
    } else {
        routine(h, hh, c, &mut pos, &mut heading);
    }

    if let Some(b) = c.bodies.get_mut(&h.id) {
        b.pos = presence_pos(hh, h.presence, pos);
        b.heading = heading;
    }
}

fn routine(h: &mut Human, hh: &mut Household, c: &mut Ctx, pos: &mut Vec2, heading: &mut Vec2) {
    let (idx, act) = h.pick(c.dow, c.minute);
    let key = (c.day, idx);
    if h.activity != act || h.slot_key != Some(key) {
        h.activity = act;
        h.slot_key = Some(key);
        h.seq_i = 0;
        h.walker.reset();
    }
    let eff = if is_sequence(act) && h.done == Some(key) { Activity::Home } else { act };
    let at_home = matches!(eff, Activity::Home | Activity::Sleep);

    // Leave the house or the map when the routine needs them outside.
    match h.presence {
        Presence::Indoors if !at_home => {
            h.presence = Presence::Outside;
            *pos = hh.door;
            h.walker.reset();
        }
        Presence::Away if eff != Activity::Away => {
            h.presence = Presence::Outside;
            *pos = hh.kerb;
            h.walker.reset();
        }
        _ => {}
    }
    if h.presence != Presence::Outside {
        return;
    }

    let old = *pos;
    let goal: Option<Vec2> = match eff {
        Activity::Home | Activity::Sleep => Some(hh.door),
        Activity::Away => Some(hh.kerb),
        Activity::Smoke => Some(hh.door),
        Activity::Bbq => Some(hh.yard),
        Activity::BinOut | Activity::BinIn | Activity::DogWalk => {
            let seq = sequence(hh, eff);
            match seq.get(h.seq_i as usize) {
                Some(p) => Some(*p),
                None => {
                    h.done = Some(key);
                    None
                }
            }
        }
    };
    let Some(goal) = goal else { return };
    if eff == Activity::DogWalk {
        h.walking_dog = true;
    }
    match h.walker.go(c.unreachable, c.scene.map, pos, goal, ROUTINE_SPEED, 0.5, 0.5) {
        Walk::Failed => journal_route_failed(c, h.id),
        Walk::Arrived => match eff {
            Activity::Home | Activity::Sleep => h.presence = Presence::Indoors,
            Activity::Away => h.presence = Presence::Away,
            Activity::BinOut | Activity::BinIn | Activity::DogWalk => {
                let seq = sequence(hh, eff);
                let i = h.seq_i as usize;
                // Chore effects happen on reaching the kerb (out) or the home spot (in).
                if eff == Activity::BinOut && i == 1 {
                    hh.bin_out = true;
                }
                if eff == Activity::BinIn && i == 1 {
                    hh.bin_out = false;
                }
                h.seq_i += 1;
                h.walker.reset();
                if h.seq_i as usize >= seq.len() {
                    h.done = Some(key);
                }
            }
            Activity::Smoke | Activity::Bbq => {
                // Linger, looking away from the house.
                *heading = Vec2::new(pos.x - hh.center.x, pos.y - hh.center.y);
                let l = (heading.x * heading.x + heading.y * heading.y).sqrt().max(1e-3);
                *heading = Vec2::new(heading.x / l, heading.y / l);
                return;
            }
        },
        _ => {}
    }
    *heading = heading_from(old, *pos, *heading);
}

fn step_pet(p: &mut Pet, hh: &Household, humans: &[Human], leaders: &[Option<usize>], c: &mut Ctx) {
    let body = c.bodies.get(&p.id).cloned().expect("pet body exists");
    let (mut pos, mut heading) = (body.pos, body.heading);
    let wants_out = p.wants_out(c.minute);
    p.noise_cooldown = p.noise_cooldown.saturating_sub(1);

    if p.presence == Presence::Indoors {
        if !wants_out {
            return; // asleep indoors; body stays at the door
        }
        p.presence = Presence::Outside;
        pos = hh.door;
        p.walker.reset();
    }
    let senses = p.senses();
    let s = perceive(c, p.id, &senses, pos, heading, true);
    if let Some(to) = p.mind.update(&s, c.player) {
        c.journal.push(Event { tick: c.tick, kind: EventKind::AlertChanged { who: p.id, to } });
    }
    let old = pos;
    let leash = p.territory_radius + 6.0;
    match p.mind.alert {
        Alert::Curious => {
            if let Some(at) = p.mind.last_known {
                heading = face(pos, at, heading);
            }
        }
        Alert::Searching => {
            let mut at = p.mind.last_known.unwrap_or(p.territory_center);
            if dist(at, p.territory_center) > p.territory_radius + 4.0 {
                at = p.territory_center;
            }
            let speed = if p.kind == PetKind::Dog { DOG_ROAM_SPEED } else { CAT_ROAM_SPEED } * 1.3;
            if p.walker.go(c.unreachable, c.scene.map, &mut pos, at, speed, 0.5, 1.0) == Walk::Failed {
                journal_route_failed(c, p.id);
            }
        }
        Alert::Chasing => {
            if dist(pos, p.territory_center) > leash {
                p.mind.alert = Alert::Searching;
                p.mind.timer = SEARCH_TICKS;
                p.mind.awareness = 0.5;
                c.journal.push(Event { tick: c.tick, kind: EventKind::AlertChanged { who: p.id, to: Alert::Searching } });
            } else if dist(pos, c.player) > 2.0 {
                let speed = if p.kind == PetKind::Dog { DOG_CHASE_SPEED } else { CAT_CHASE_SPEED };
                if p.walker.go(c.unreachable, c.scene.map, &mut pos, c.player, speed, 1.5, 1.8) == Walk::Failed {
                    journal_route_failed(c, p.id);
                    p.mind.give_up();
                    c.journal.push(Event { tick: c.tick, kind: EventKind::AlertChanged { who: p.id, to: Alert::Searching } });
                }
            } else {
                heading = face(pos, c.player, heading);
            }
            if p.noise_cooldown == 0 && p.mind.alert == Alert::Chasing {
                let (radius, every) =
                    if p.kind == PetKind::Dog { (BARK_RADIUS, BARK_EVERY) } else { (HISS_RADIUS, HISS_EVERY) };
                c.new_noises.push(Noise { pos, radius, source: NoiseSource::Pet, by: Some(p.id) });
                p.noise_cooldown = every;
            }
        }
        Alert::Unaware => {
            let leader = leaders[p.household].filter(|_| wants_out && p.kind == PetKind::Dog).map(|i| &humans[i]);
            if !wants_out {
                if p.walker.go(c.unreachable, c.scene.map, &mut pos, hh.door, FOLLOW_SPEED, 0.5, 0.5) == Walk::Arrived {
                    p.presence = Presence::Indoors;
                }
            } else if let (PetKind::Dog, Some(l)) = (p.kind, leader) {
                let lp = c.bodies.get(&l.id).map_or(pos, |b| b.pos);
                if p.walker.go(c.unreachable, c.scene.map, &mut pos, lp, FOLLOW_SPEED, 2.0, FOLLOW_GAP) == Walk::Failed {
                    journal_route_failed(c, p.id);
                }
                p.roam_goal = None;
            } else {
                roam(p, &mut pos, c);
            }
        }
    }
    if p.mind.alert != Alert::Curious {
        heading = heading_from(old, pos, heading);
    }
    if let Some(b) = c.bodies.get_mut(&p.id) {
        b.pos = if p.presence == Presence::Indoors { hh.door } else { pos };
        b.heading = heading;
    }
}

/// Wander inside the territory: pick a spot, walk there, pause, repeat.
fn roam(p: &mut Pet, pos: &mut Vec2, c: &mut Ctx) {
    if p.roam_goal.is_none() {
        if p.pause > 0 {
            p.pause -= 1;
            return;
        }
        let ang = c.rng.unit_f32() * std::f32::consts::TAU;
        let r = c.rng.unit_f32().sqrt() * p.territory_radius;
        let t = Vec2::new(p.territory_center.x + ang.cos() * r, p.territory_center.y + ang.sin() * r);
        if c.scene.map.is_blocked(t) {
            p.pause = 20;
            return;
        }
        p.roam_goal = Some(t);
        p.walker.reset();
    }
    let goal = p.roam_goal.expect("set above");
    let speed = if p.kind == PetKind::Dog { DOG_ROAM_SPEED } else { CAT_ROAM_SPEED };
    match p.walker.go(c.unreachable, c.scene.map, pos, goal, speed, 0.5, 0.5) {
        Walk::Arrived => {
            p.roam_goal = None;
            p.pause = 40 + c.rng.below(160);
        }
        Walk::Failed | Walk::Stuck => {
            // Unreachable wander spot: not an error for a pet, just pick another later.
            p.roam_goal = None;
            p.pause = 40;
        }
        Walk::Moving => {}
    }
}

fn classify_motion(species: crate::species::Species, speed: f32) -> Motion {
    use crate::core::command::Gait;
    let (sn, wk, rn) = (species.speed(Gait::Sneak), species.speed(Gait::Walk), species.speed(Gait::Run));
    if speed < 0.05 {
        Motion::Still
    } else if speed <= (sn + wk) / 2.0 {
        Motion::Sneak
    } else if speed <= (wk + rn) / 2.0 {
        Motion::Walk
    } else {
        Motion::Run
    }
}

/// Called once per tick from `Sim::step`, after survival and before dens.
pub fn step_humans(state: &mut HumansState, shared: &mut Shared, map: &MapData) {
    let clock = shared.clock.clone();
    let player = match shared.bodies.get(&shared.player) {
        Some(b) => b.pos,
        None => return,
    };
    let speed = state.prev_player.map_or(0.0, |p| dist(p, player) / DT);
    let motion = classify_motion(shared.species, speed);
    state.prev_player = Some(player);

    // Window glow of houses with someone awake at home after dusk.
    let lights: Vec<LightSource> = state
        .households
        .iter()
        .filter(|h| h.lights_on)
        .map(|h| LightSource { pos: h.center, radius: WINDOW_RADIUS + 4.0, strength: WINDOW_STRENGTH })
        .collect();

    let mut noises = std::mem::take(&mut state.noises);
    // Footsteps are noise events too.
    if shared.tick % 4 == 0 && motion.noise_radius() > 0.0 {
        noises.push(Noise { pos: player, radius: motion.noise_radius(), source: NoiseSource::Player, by: None });
    }

    let Shared { bodies, journal, rng, tick, .. } = shared;
    let mut c = Ctx {
        scene: Scene { map, clock: &clock, lights: &lights },
        bodies,
        journal,
        rng,
        tick: *tick,
        player,
        motion,
        noises: &noises,
        new_noises: Vec::new(),
        day: clock.day,
        dow: day_of_week(clock.day),
        minute: clock.tick_of_day / 6,
        vigilance: state.vigilance,
        unreachable: &mut state.unreachable,
    };

    let HumansState { households, humans, pets, .. } = state;
    for h in humans.iter_mut() {
        let hh = &mut households[h.household];
        step_human(h, hh, &mut c);
    }
    // The first person out walking the dog in each household (found once, not once per dog).
    let mut leaders: Vec<Option<usize>> = vec![None; households.len()];
    for (i, h) in humans.iter().enumerate() {
        if h.walking_dog && h.presence == Presence::Outside && leaders[h.household].is_none() {
            leaders[h.household] = Some(i);
        }
    }
    for p in pets.iter_mut() {
        step_pet(p, &households[p.household], humans.as_slice(), &leaders, &mut c);
    }

    let amb = perception::ambient(&clock);
    let dim = amb < NIGHT_AMBIENT + 0.5 * (1.0 - NIGHT_AMBIENT);
    // One pass over the people rather than one per household (that was quadratic on big maps).
    let mut awake_in = vec![false; households.len()];
    if dim {
        for h in humans.iter() {
            if h.presence == Presence::Indoors && h.activity != Activity::Sleep {
                awake_in[h.household] = true;
            }
        }
    }
    for (hh, on) in households.iter_mut().zip(awake_in) {
        hh.lights_on = on;
    }
    state.noises = c.new_noises;
}

#[cfg(test)]
mod chase_tests {
    use super::*;

    fn seen() -> Sensed {
        Sensed { direct: 1.0, heard: None }
    }

    /// A chaser that keeps the player in sight but cannot reach them (pinned against a wall, behind a fence,
    /// a dog at 2 m from a motionless player) is called off after a bounded time, not after thousands of ticks.
    #[test]
    fn a_chase_that_never_catches_ends_after_a_bounded_time_and_does_not_restart_at_once() {
        let player = Vec2::new(10.0, 10.0);
        let mut m = Mind::new();
        let mut chase_started = None;
        let mut ended = None;
        for t in 0..(CHASE_MAX + CHASE_CALM + 200) {
            let changed = m.update(&seen(), player);
            if changed == Some(Alert::Chasing) && chase_started.is_none() {
                chase_started = Some(t);
            }
            if chase_started.is_some() && ended.is_none() && m.alert != Alert::Chasing {
                ended = Some(t);
            }
            if let (Some(s), Some(e)) = (chase_started, ended) {
                // Not before the chase had its full time, not long after it.
                assert!(e - s <= CHASE_MAX + 1, "chase lasted {} ticks", e - s);
                // While calm the player in plain sight does not restart it.
                if t < e + CHASE_CALM - 2 {
                    assert_ne!(m.alert, Alert::Chasing, "restarted at tick {t}, calm until {}", e + CHASE_CALM);
                }
            }
        }
        assert!(chase_started.is_some() && ended.is_some());
    }

    #[test]
    fn a_short_chase_is_not_cut_short() {
        let mut m = Mind::new();
        m.awareness = 1.2;
        m.alert = Alert::Chasing;
        for _ in 0..(CHASE_MAX - 5) {
            m.update(&seen(), Vec2::new(0.0, 0.0));
        }
        assert_eq!(m.alert, Alert::Chasing);
    }
}
