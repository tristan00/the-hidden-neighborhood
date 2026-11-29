use std::collections::BTreeMap;

use crate::awareness::AwarenessState;
use crate::core::{EventKind, SimError};
use crate::crew::{dist, CrewState};
use crate::profile::Cargo;
use crate::squad::{def_of, SquadsState, PORTION_KG};
use crate::world::Shared;
use sim::core::hash::{Hasher, StateHash};
use sim::core::ids::EntityId;
use sim::humans::{HumansState, NoiseSource, Presence};
use sim::map::{point_in_polygon, Interior, LevelKind, MapData, PassageKind, Stash, StashKind, Vec2};
use sim::Gait;

pub const REACH_M: f32 = 1.3;
pub const REACH_UP_M: f32 = 0.7;
pub const SIGHT_M: f32 = 8.0;
const AT_ROOM_M: f32 = 0.5;
pub const ESCAPE_TICKS: u64 = 400;
pub const SURVEY_ROOMS: usize = 3;
const ENTRY_M: f32 = 1.5;
pub const RANSACK_STIR: f32 = 0.6;
const CALM_PER_TICK: f32 = 0.0005;
const SEEN_AWARENESS: f32 = 0.4;
const SEEN_NOTORIETY: f32 = 0.1;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Inside {
    pub building: u32,
    pub level: u8,
    pub room: Option<u16>,
    pub household: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum IndoorEvent {
    Entered { building: u32, by: Option<PassageKind> },
    Left { building: u32 },
    Stirred { household: u32 },
    Seen { household: u32, by: EntityId },
    Escaped { household: u32 },
    Took { from: StashKind, kg: f32 },
    Mapped { squad: u32, household: u32 },
}

#[derive(Clone, Debug, Default)]
pub struct IndoorsState {
    pub inside: Option<Inside>,
    pub taken: BTreeMap<(u32, u16), f32>,
    pub stir: BTreeMap<u32, f32>,
    pub chase: Option<(u32, u64)>,
    pub rooms_seen: Vec<u16>,
    day: u32,
}

impl StateHash for IndoorsState {
    fn hash_into(&self, h: &mut Hasher) {
        let i = self.inside.map_or((u32::MAX, 0, 0), |i| (i.building, i.level, i.room.unwrap_or(u16::MAX)));
        h.write_u32(i.0);
        h.write_u8(i.1);
        h.write_u32(i.2 as u32);
        for ((b, s), kg) in &self.taken {
            h.write_u32(*b);
            h.write_u32(*s as u32);
            h.write_f32(*kg);
        }
        for (hh, v) in &self.stir {
            h.write_u32(*hh);
            h.write_f32(*v);
        }
        h.write_u64(self.chase.map_or(u64::MAX, |c| c.1));
        h.write_u64(self.rooms_seen.len() as u64);
        h.write_u32(self.day);
    }
}

pub fn holds(kind: StashKind) -> f32 {
    match kind {
        StashKind::Fridge => 0.0,
        StashKind::Worktop | StashKind::PetFood => 0.5,
        StashKind::KitchenBin => 0.75,
        StashKind::StoredFeed | StashKind::Restaurant => 2.0,
        StashKind::Pantry | StashKind::ShopStock => 3.0,
    }
}

pub fn locate(map: &MapData, humans: &HumansState, p: Vec2, z: f32) -> Option<Inside> {
    map.interiors.iter().find_map(|it| {
        let b = &map.buildings[it.building as usize];
        let level = point_in_polygon(p, &b.footprint).then(|| it.level_at(b, p, z)).flatten()?;
        let room = it.rooms.iter().position(|r| r.level as usize == level && point_in_polygon(p, &r.outline));
        let household = humans.households.iter().position(|h| h.building == it.building as usize);
        Some(Inside { building: it.building, level: level as u8, room: room.map(|r| r as u16), household: household.map(|h| h as u32) })
    })
}

fn push(shared: &mut Shared, e: IndoorEvent) {
    let tick = shared.tick;
    shared.journal.push(crate::Event { tick, kind: EventKind::Indoor(e) });
}

impl IndoorsState {
    pub fn stashes<'a>(&'a self, map: &'a MapData) -> impl Iterator<Item = (u16, &'a Stash, f32)> + 'a {
        let here = self.inside;
        let it = here.and_then(|i| map.interior_of(i.building as usize));
        it.into_iter().flat_map(|it| it.stashes.iter().enumerate()).filter(move |(_, s)| here.is_some_and(|i| s.level == i.level)).map(move |(k, s)| {
            let left = holds(s.kind) - self.taken.get(&(here.map_or(0, |i| i.building), k as u16)).copied().unwrap_or(0.0);
            (k as u16, s, left.max(0.0))
        })
    }

    pub fn in_kitchen(&self, map: &MapData, household: u32) -> bool {
        let room = self.inside.filter(|i| i.household == Some(household)).and_then(|i| Some((map.interior_of(i.building as usize)?, i.room?)));
        room.is_some_and(|(it, r)| it.rooms[r as usize].kind == sim::map::RoomKind::Kitchen)
    }

    pub fn disturb(&mut self, household: u32, by: f32) {
        let stir = self.stir.entry(household).or_insert(0.0);
        *stir = (*stir + by).min(1.0);
    }

    fn within_reach(&self, shared: &sim::Shared, map: &MapData) -> Option<(u16, StashKind, f32)> {
        let me = &shared.bodies[&shared.player];
        self.stashes(map)
            .filter(|(_, s, left)| *left > 1e-3 && dist(s.pos, me.pos) <= REACH_M && s.z - me.z <= REACH_UP_M)
            .min_by(|a, b| dist(a.1.pos, me.pos).total_cmp(&dist(b.1.pos, me.pos)))
            .map(|(k, s, left)| (k, s.kind, left))
    }

    pub fn check_take(&self, shared: &sim::Shared, map: &MapData, squads: &SquadsState) -> Result<(u16, StashKind, f32), SimError> {
        let found = self.within_reach(shared, map).ok_or_else(|| SimError::InvalidCommand("there is no food within reach in here".into()))?;
        match squads.me.cargo {
            Some((c, _)) if c != Cargo::Food => Err(SimError::InvalidCommand(format!("you are already carrying {}", c.word()))),
            Some((_, kg)) if kg + 1e-3 >= squads.me.capacity_kg(def_of(shared.species).carry_kg) => Err(SimError::InvalidCommand("you cannot carry any more".into())),
            _ => Ok(found),
        }
    }

    pub fn take(&mut self, shared: &mut Shared, map: &MapData, squads: &mut SquadsState, humans: &mut HumansState) -> Result<(), SimError> {
        let (k, from, left) = self.check_take(shared, map, squads)?;
        let here = self.inside.expect("checked");
        let room = squads.me.capacity_kg(def_of(shared.species).carry_kg) - squads.me.cargo_kg();
        let kg = PORTION_KG.max(left.min(room)).min(left).min(room);
        *self.taken.entry((here.building, k)).or_insert(0.0) += kg;
        squads.me.cargo = Some((Cargo::Food, squads.me.cargo_kg() + kg));
        squads.loot(here.household);
        let pos = shared.bodies[&shared.player].pos;
        let _ = humans.emit_noise(pos, 2.0 * squads.me.noise_factor(), NoiseSource::Player);
        push(shared, IndoorEvent::Took { from, kg });
        Ok(())
    }
}

fn crossing(a: Vec2, b: Vec2, c: Vec2, d: Vec2) -> Option<Vec2> {
    let (r, s) = (Vec2::new(b.x - a.x, b.y - a.y), Vec2::new(d.x - c.x, d.y - c.y));
    let den = r.x * s.y - r.y * s.x;
    let (t, u) = (((c.x - a.x) * s.y - (c.y - a.y) * s.x) / den, ((c.x - a.x) * r.y - (c.y - a.y) * r.x) / den);
    (den.abs() > 1e-6 && (0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u)).then(|| Vec2::new(a.x + r.x * t, a.y + r.y * t))
}

pub fn sees(it: &Interior, level: u8, a: Vec2, b: Vec2) -> bool {
    let floor = it.levels[level as usize].floor_z;
    let open = |p: Vec2| it.passages.iter().any(|ps| ps.kind == PassageKind::Doorway && (ps.bottom_z - floor).abs() < 0.3 && ps.along(p).is_some());
    dist(a, b) <= SIGHT_M && !it.walls.iter().filter(|w| w.level == level).any(|w| crossing(a, b, w.a, w.b).is_some_and(|p| !open(p)))
}

pub fn step_indoors(state: &mut IndoorsState, shared: &mut Shared, map: &MapData, humans: &HumansState, squads: &mut SquadsState, crew: &mut CrewState, awareness: &mut AwarenessState, gait: Option<Gait>) -> bool {
    let tick = shared.tick;
    let me = shared.bodies[&shared.player].clone();
    let under_roof = |i: &Inside| {
        let b = &map.buildings[i.building as usize];
        point_in_polygon(me.pos, &b.footprint) && me.z < sim::map::roof_height(b, me.pos) - sim::map::ROOF_THICK_M
    };
    let now = locate(map, humans, me.pos, me.z).filter(|i| i.room.is_some() || state.inside.is_some()).or(state.inside.filter(under_roof));
    if now.map(|i| i.building) != state.inside.map(|i| i.building) {
        if let Some(old) = state.inside {
            push(shared, IndoorEvent::Left { building: old.building });
            let unseen = state.chase.take().is_none();
            if let (false, Some(household)) = (unseen, old.household) {
                push(shared, IndoorEvent::Escaped { household });
            }
            if let Some(household) = old.household {
                if let Some(squad) = squads.left_house(shared, crew, household, unseen && state.rooms_seen.len() >= SURVEY_ROOMS) {
                    push(shared, IndoorEvent::Mapped { squad, household });
                }
            }
        }
        if let Some(new) = now {
            let ways = map.interior_of(new.building as usize).into_iter().flat_map(|it| it.entries()).map(|(_, p)| (dist(p.centre(), me.pos), p.gap_h_cm, p.kind));
            push(shared, IndoorEvent::Entered { building: new.building, by: ways.filter(|w| w.0 <= ENTRY_M).min_by(|a, b| a.0.total_cmp(&b.0).then(b.1.total_cmp(&a.1))).map(|w| w.2) });
        }
        state.rooms_seen.clear();
    }
    state.inside = now;
    if shared.clock.day != state.day {
        state.day = shared.clock.day;
        state.taken.clear();
    }
    state.stir.retain(|_, v| {
        *v -= CALM_PER_TICK;
        *v > 0.0
    });
    let Some(here) = now else { return false };
    if let Some(room) = here.room.filter(|r| !state.rooms_seen.contains(r)) {
        state.rooms_seen.push(room);
    }
    let storey = map.interior_of(here.building as usize).is_some_and(|it| it.levels[here.level as usize].kind == LevelKind::Storey);
    let Some(household) = here.household.filter(|_| storey) else { return state.chase.is_some_and(|(_, until)| tick >= until) };
    let it = map.interior_of(here.building as usize).expect("the player is in it");
    let storeys = |r: &&sim::map::Room| it.levels[r.level as usize].kind == LevelKind::Storey;
    let floor_of = |q: Vec2| it.rooms.iter().filter(storeys).filter(|r| dist(sim::humans::nav::centroid(&r.outline), q) < AT_ROOM_M).map(|r| r.level).min();
    let home: Vec<(EntityId, bool, bool)> = humans
        .humans
        .iter()
        .filter(|p| p.household == household as usize && p.presence == Presence::Indoors)
        .map(|p| {
            let at = shared.bodies.get(&p.id).map(|b| b.pos).filter(|q| floor_of(*q).is_none_or(|l| l == here.level));
            (p.id, humans.plan.residents[p.resident as usize].plan.get(p.life.act).is_some_and(|a| a.asleep), at.is_some_and(|q| sees(it, here.level, q, me.pos)))
        })
        .collect();
    if home.is_empty() {
        return false;
    }
    let noise = match gait {
        Some(Gait::Run) => 0.02,
        Some(Gait::Walk) => 0.004,
        _ => 0.0,
    } * squads.me.noise_factor();
    let stir = state.stir.entry(household).or_insert(0.0);
    let was = *stir;
    *stir = (*stir + noise * if home.iter().all(|p| p.1) { 1.0 } else { 3.0 }).min(1.0);
    let by = home.iter().find(|p| !p.1 && p.2).or_else(|| home.first().filter(|_| *stir >= 1.0)).map(|p| p.0);
    if was < 0.5 && *stir >= 0.5 {
        push(shared, IndoorEvent::Stirred { household });
    }
    if let (Some(by), None) = (by, state.chase) {
        state.chase = Some((household, tick + ESCAPE_TICKS));
        awareness.raise(me.pos, SEEN_AWARENESS);
        squads.me.notoriety = (squads.me.notoriety + SEEN_NOTORIETY).min(1.0);
        squads.seen_indoors(shared, household);
        push(shared, IndoorEvent::Seen { household, by });
    }
    state.chase.is_some_and(|(_, until)| tick >= until)
}
