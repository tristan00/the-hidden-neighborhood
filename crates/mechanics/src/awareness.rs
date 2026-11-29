use std::collections::BTreeMap;

use crate::core::EventKind;
use crate::crew::CrewState;
use crate::ops::OpEvent;
use crate::profile::Profile;
use crate::sabotage::SabotageEvent;
use crate::world::Shared;
use sim::core::hash::{Hasher, StateHash};
use sim::humans::{Alert, HumansState, NOTICE};
use sim::map::Vec2;

pub const CELL_M: f32 = 40.0;
pub const DAILY_KEEP: f32 = 0.8;
pub const NOTORIETY_KEEP: f32 = 0.9;
const ALERT_RISE: f32 = 0.02;
const INCIDENT_RISE: f32 = 0.1;
const SEEN_NOTORIETY: f32 = 0.02;
const CAUGHT_NOTORIETY: f32 = 0.2;
const NOTORIETY_WEIGHT: f32 = 0.5;
pub const CAMERA_AT: f32 = 0.5;
pub const CAMERA_M: f32 = 8.0;
pub const SEARCH_AT: f32 = 0.6;
pub const CONTROL_AT: f32 = 0.8;
const SEARCH_VIGILANCE: f32 = 0.3;
const RECORD_EVERY: u64 = 200;
const RECORD_NOTORIETY: f32 = 0.02;
const CONTROL_EVERY: u64 = 600;
const CONTROL_CHANCE: u32 = 10;
const CONTROL_HURT: f32 = 0.3;

#[derive(Clone, Debug, PartialEq)]
pub enum AttentionEvent {
    CameraInstalled { household: usize },
    Recorded { household: usize },
    SearchStarted,
    AnimalControl { cell: (i32, i32) },
    ControlCaught { who: sim::EntityId },
}

#[derive(Clone, Debug, Default)]
pub struct AwarenessState {
    pub cells: BTreeMap<(i32, i32), f32>,
    pub cameras: Vec<usize>,
    pub patrols: Vec<(i32, i32)>,
    pub search_day: u32,
    written: f32,
    scanned: usize,
    day: u32,
}

impl StateHash for AwarenessState {
    fn hash_into(&self, h: &mut Hasher) {
        h.write_u64(self.cells.len() as u64);
        for ((x, y), v) in &self.cells {
            h.write_u32(*x as u32);
            h.write_u32(*y as u32);
            h.write_f32(*v);
        }
        h.write_u64(self.cameras.len() as u64);
        h.write_u64(self.patrols.len() as u64);
        h.write_u32(self.search_day);
        h.write_f32(self.written);
        h.write_u64(self.scanned as u64);
        h.write_u32(self.day);
    }
}

impl AwarenessState {
    pub fn at(&self, p: Vec2) -> f32 {
        self.cells.get(&cell(p)).copied().unwrap_or(0.0)
    }

    pub fn calm(&mut self, p: Vec2) {
        let c = cell(p);
        self.cells.retain(|(x, y), _| (x - c.0).abs() > 1 || (y - c.1).abs() > 1);
    }

    pub fn raise(&mut self, p: Vec2, by: f32) {
        let v = self.cells.entry(cell(p)).or_insert(0.0);
        *v = (*v + by).min(1.0);
    }
}

fn cell(p: Vec2) -> (i32, i32) {
    ((p.x / CELL_M).floor() as i32, (p.y / CELL_M).floor() as i32)
}

pub fn step_awareness(state: &mut AwarenessState, shared: &mut Shared, humans: &mut HumansState, crew: &mut CrewState, me: &mut Profile, sheltered: bool) -> bool {
    let player = shared.player;
    let pos = shared.bodies[&player].pos;
    state.raise(pos, (humans.vigilance - state.written).max(0.0));
    let home = |h: usize| humans.households.get(h).map(|x| x.center);
    for e in &shared.journal[state.scanned.min(shared.journal.len())..] {
        let (at, by) = match &e.kind {
            EventKind::AlertChanged { who, to } if *to != Alert::Unaware => {
                let saw_me = humans.humans.iter().any(|h| h.id == *who && h.mind.awareness_of(player) >= NOTICE);
                if saw_me && matches!(to, Alert::Searching | Alert::Chasing) {
                    me.notoriety = (me.notoriety + SEEN_NOTORIETY).min(1.0);
                }
                (shared.bodies.get(who).map(|b| b.pos), ALERT_RISE)
            }
            EventKind::Captured { .. } => {
                me.notoriety = (me.notoriety + CAUGHT_NOTORIETY).min(1.0);
                (None, 0.0)
            }
            EventKind::DefenceAdded { household, .. } => (home(*household), INCIDENT_RISE),
            EventKind::Op(OpEvent::Incident { household: Some(h), .. }) => (home(*h), INCIDENT_RISE),
            EventKind::Sabotage(SabotageEvent::Done { household, .. }) => (home(*household), INCIDENT_RISE * 0.5),
            _ => (None, 0.0),
        };
        if let Some(at) = at {
            state.raise(at, by);
        }
    }
    state.scanned = shared.journal.len();
    if shared.clock.day != state.day {
        state.day = shared.clock.day;
        state.cells.retain(|_, v| {
            *v *= DAILY_KEEP;
            *v >= 0.01
        });
        for p in crew.animals.iter_mut().map(|a| &mut a.profile).chain(std::iter::once(&mut *me)) {
            p.notoriety *= NOTORIETY_KEEP;
        }
        let mut news = Vec::new();
        for (i, h) in humans.households.iter().enumerate() {
            if state.at(h.center) >= CAMERA_AT && !state.cameras.contains(&i) && humans.humans.iter().any(|p| p.household == i) {
                state.cameras.push(i);
                news.push(AttentionEvent::CameraInstalled { household: i });
            }
        }
        if me.notoriety >= SEARCH_AT {
            state.search_day = state.day;
            news.push(AttentionEvent::SearchStarted);
        }
        state.patrols = state.cells.iter().filter(|(_, v)| **v >= CONTROL_AT).map(|(c, _)| *c).collect();
        news.extend(state.patrols.iter().map(|c| AttentionEvent::AnimalControl { cell: *c }));
        let tick = shared.tick;
        shared.journal.extend(news.into_iter().map(|e| crate::Event { tick, kind: EventKind::Attention(e) }));
    }
    let tick = shared.tick;
    if tick.is_multiple_of(RECORD_EVERY) {
        for i in state.cameras.clone() {
            let Some(door) = humans.households.get(i).map(|h| h.door) else { continue };
            let seen = |p: Vec2| (p.x - door.x).hypot(p.y - door.y) <= CAMERA_M;
            if seen(pos) && !sheltered {
                me.notoriety = (me.notoriety + RECORD_NOTORIETY).min(1.0);
                state.raise(door, RECORD_NOTORIETY);
                shared.journal.push(crate::Event { tick, kind: EventKind::Attention(AttentionEvent::Recorded { household: i }) });
            }
            let strays = crew.animals.iter().filter(|a| shared.bodies.get(&a.id).is_some_and(|b| seen(b.pos))).count();
            state.raise(door, RECORD_NOTORIETY * 0.25 * strays as f32);
        }
    }
    let mut caught = false;
    if tick.is_multiple_of(CONTROL_EVERY) && (8..18).contains(&shared.clock.hour()) && !state.patrols.is_empty() {
        let hour = shared.clock.hour();
        let out: Vec<sim::EntityId> = crew.animals.iter().filter(|a| a.is_awake(hour)).filter(|a| shared.bodies.get(&a.id).is_some_and(|b| state.patrols.contains(&cell(b.pos)))).map(|a| a.id).collect();
        for who in out {
            if shared.rng.below(100) < CONTROL_CHANCE {
                if let Some(a) = crew.animal_mut(who) {
                    a.health = (a.health - CONTROL_HURT).max(0.1);
                    a.activity = crate::crew::Activity::Fleeing;
                    a.target = Some(a.home);
                    a.profile.notoriety = (a.profile.notoriety + 0.1).min(1.0);
                }
                shared.journal.push(crate::Event { tick, kind: EventKind::Attention(AttentionEvent::ControlCaught { who }) });
            }
        }
        caught = !sheltered && state.patrols.contains(&cell(pos)) && shared.rng.below(100) < CONTROL_CHANCE;
    }
    let searched = if state.search_day == state.day { SEARCH_VIGILANCE } else { 0.0 };
    humans.vigilance = (state.at(pos) + NOTORIETY_WEIGHT * me.notoriety + searched).min(1.0);
    state.written = humans.vigilance;
    caught
}
