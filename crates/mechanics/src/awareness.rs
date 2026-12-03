use std::collections::BTreeMap;

use crate::crew::CrewState;
use crate::ops::OpEvent;
use crate::profile::Profile;
use crate::sabotage::SabotageEvent;
use crate::tuning::tuning;
use crate::{emit, hash_fields, EventKind, Shared};
use sim::core::hash::{Hasher, StateHash};
use sim::humans::{Alert, HumansState, NOTICE};
use sim::map::Vec2;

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
        hash_fields!(h, self.cells, self.cameras, self.patrols, self.search_day, self.written, self.scanned, self.day);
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
    let m = tuning().awareness.cell_m;
    ((p.x / m).floor() as i32, (p.y / m).floor() as i32)
}

pub fn step_awareness(state: &mut AwarenessState, shared: &mut Shared, humans: &mut HumansState, crew: &mut CrewState, me: &mut Profile, sheltered: bool) -> bool {
    let t = &tuning().awareness;
    let player = shared.player;
    let pos = shared.bodies[&player].pos;
    state.raise(pos, (humans.vigilance - state.written).max(0.0));
    let home = |h: usize| humans.households.get(h).map(|x| x.center);
    for e in &shared.journal[state.scanned.min(shared.journal.len())..] {
        let (at, by) = match &e.kind {
            EventKind::AlertChanged { who, to } if *to != Alert::Unaware => {
                if humans.humans.iter().any(|h| h.id == *who && h.mind.awareness_of(player) >= NOTICE) && matches!(to, Alert::Searching | Alert::Chasing) {
                    me.notoriety = (me.notoriety + t.seen_notoriety).min(1.0);
                }
                (shared.bodies.get(who).map(|b| b.pos), t.alert_rise)
            }
            EventKind::Captured { .. } => {
                me.notoriety = (me.notoriety + t.caught_notoriety).min(1.0);
                (None, 0.0)
            }
            EventKind::DefenceAdded { household, .. } => (home(*household), t.incident_rise),
            EventKind::Op(OpEvent::Incident { household: Some(h), .. }) => (home(*h), t.incident_rise),
            EventKind::Sabotage(SabotageEvent::Done { household, .. }) => (home(*household), t.incident_rise * 0.5),
            _ => (None, 0.0),
        };
        if let Some(at) = at {
            state.raise(at, by);
        }
    }
    state.scanned = shared.journal.len();
    if shared.clock.day != state.day {
        state.day = shared.clock.day;
        state.cells.retain(|_, v| { *v *= t.daily_keep; *v >= 0.01 });
        for p in crew.animals.iter_mut().map(|a| &mut a.profile).chain(std::iter::once(&mut *me)) {
            p.notoriety *= t.notoriety_keep;
        }
        let mut news = Vec::new();
        for (i, h) in humans.households.iter().enumerate() {
            if state.at(h.center) >= t.camera_at && !state.cameras.contains(&i) && humans.humans.iter().any(|p| p.household == i) {
                state.cameras.push(i);
                news.push(AttentionEvent::CameraInstalled { household: i });
            }
        }
        if me.notoriety >= t.search_at {
            state.search_day = state.day;
            news.push(AttentionEvent::SearchStarted);
        }
        state.patrols = state.cells.iter().filter(|(_, v)| **v >= t.control_at).map(|(c, _)| *c).collect();
        news.extend(state.patrols.iter().map(|c| AttentionEvent::AnimalControl { cell: *c }));
        news.into_iter().for_each(|e| emit(shared, EventKind::Attention(e)));
    }
    let tick = shared.tick;
    if tick.is_multiple_of(t.record_every) {
        for i in state.cameras.clone() {
            let Some(door) = humans.households.get(i).map(|h| h.door) else { continue };
            let seen = |p: Vec2| p.dist(door) <= t.camera_m;
            if seen(pos) && !sheltered {
                me.notoriety = (me.notoriety + t.record_notoriety).min(1.0);
                state.raise(door, t.record_notoriety);
                emit(shared, EventKind::Attention(AttentionEvent::Recorded { household: i }));
            }
            let strays = crew.animals.iter().filter(|a| shared.bodies.get(&a.id).is_some_and(|b| seen(b.pos))).count();
            state.raise(door, t.record_notoriety * 0.25 * strays as f32);
        }
    }
    let mut caught = false;
    if tick.is_multiple_of(t.control_every) && (8..18).contains(&shared.clock.hour()) && !state.patrols.is_empty() {
        let hour = shared.clock.hour();
        let out: Vec<sim::EntityId> = crew.animals.iter().filter(|a| a.is_awake(hour)).filter(|a| shared.bodies.get(&a.id).is_some_and(|b| state.patrols.contains(&cell(b.pos)))).map(|a| a.id).collect();
        for who in out {
            if shared.rng.below(100) < t.control_chance {
                if let Some(a) = crew.animal_mut(who) {
                    a.health = (a.health - t.control_hurt).max(0.1);
                    a.activity = crate::crew::Activity::Fleeing;
                    a.target = Some(a.home);
                    a.profile.notoriety = (a.profile.notoriety + 0.1).min(1.0);
                }
                emit(shared, EventKind::Attention(AttentionEvent::ControlCaught { who }));
            }
        }
        caught = !sheltered && state.patrols.contains(&cell(pos)) && shared.rng.below(100) < t.control_chance;
    }
    let searched = if state.search_day == state.day { t.search_vigilance } else { 0.0 };
    humans.vigilance = (state.at(pos) + t.notoriety_weight * me.notoriety + searched).min(1.0);
    state.written = humans.vigilance;
    caught
}
