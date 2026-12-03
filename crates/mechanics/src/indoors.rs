use std::collections::BTreeMap;

use area::geom::point_in_polygon;
use sim::core::hash::{Hasher, StateHash};
use sim::humans::{HumansState, NoiseSource};
use sim::map::{MapData, Stash, StashKind, Vec2};
use sim::Gait;

use crate::survival::{Cargo, SurvivalState};
use crate::tuning::{EAT_NOISE_M, PORTION_KG, REACH_M};
use crate::{bad, emit, hash_fields, EventKind, Shared, SimError};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Inside {
    pub building: u32,
    pub level: u8,
    pub room: Option<u16>,
    pub household: Option<u32>,
}

#[derive(Clone, Debug, Default)]
pub struct IndoorsState {
    pub inside: Option<Inside>,
    pub taken: BTreeMap<(u32, u16), f32>,
    day: u32,
}

impl StateHash for IndoorsState {
    fn hash_into(&self, h: &mut Hasher) {
        hash_fields!(h, self.inside.map(|i| (i.building, i.level, i.room)), self.taken, self.day);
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
        Some(Inside {
            building: it.building,
            level: level as u8,
            room: room.map(|r| r as u16),
            household: household.map(|h| h as u32),
        })
    })
}

impl IndoorsState {
    pub fn stashes<'a>(&'a self, map: &'a MapData) -> impl Iterator<Item = (u16, &'a Stash, f32)> + 'a {
        let here = self.inside;
        here.and_then(|i| map.interior_of(i.building as usize))
            .into_iter()
            .flat_map(|it| it.stashes.iter().enumerate())
            .filter(move |(_, s)| here.is_some_and(|i| s.level == i.level))
            .map(move |(k, s)| {
                let left = holds(s.kind) - self.taken.get(&(here.map_or(0, |i| i.building), k as u16)).copied().unwrap_or(0.0);
                (k as u16, s, left.max(0.0))
            })
    }

    pub fn nearest_stash(&self, map: &MapData, pos: Vec2, z: f32) -> Option<(u16, Vec2, f32)> {
        self.stashes(map)
            .filter(|(_, st, left)| *left > 1e-3 && st.pos.dist(pos) <= REACH_M && (st.z - z).abs() <= 1.2)
            .min_by(|a, b| a.1.pos.dist(pos).total_cmp(&b.1.pos.dist(pos)))
            .map(|(k, st, left)| (k, st.pos, left))
    }

    pub fn take(&mut self, shared: &mut Shared, map: &MapData, survival: &mut SurvivalState, humans: &mut HumansState, as_cargo: bool) -> Result<(), SimError> {
        let Some(here) = self.inside else { return bad("not indoors") };
        let (bpos, bz) = {
            let b = &shared.bodies[&shared.player];
            (b.pos, b.z)
        };
        let Some((k, pos, left)) = self.nearest_stash(map, bpos, bz) else { return bad("nothing to raid") };
        if as_cargo && survival.cargo.is_some() {
            return bad("already carrying");
        }
        let max_take = if as_cargo { SurvivalState::carry_portion(shared.species) } else { PORTION_KG };
        let kg = left.min(max_take);
        *self.taken.entry((here.building, k)).or_insert(0.0) += kg;
        if as_cargo {
            survival.cargo = Some((Cargo::Food, kg));
            survival.cargo_origin = Some(pos);
            emit(shared, EventKind::Grabbed { is_mat: false });
        } else {
            survival.hunger = (survival.hunger - 0.35).max(0.0);
            survival.health = (survival.health + 0.08).min(1.0);
            emit(shared, EventKind::Ate);
        }
        let _ = humans.emit_noise_by(pos, EAT_NOISE_M * 1.15, NoiseSource::Player, Some(shared.player));
        emit(shared, EventKind::TakenIndoor { kg });
        Ok(())
    }

    pub fn step(&mut self, shared: &mut Shared, map: &MapData, humans: &mut HumansState, gait: Option<Gait>) {
        if shared.clock.day != self.day {
            self.day = shared.clock.day;
            self.taken.clear();
        }
        let (bpos, bz) = {
            let b = &shared.bodies[&shared.player];
            (b.pos, b.z)
        };
        self.inside = locate(map, humans, bpos, bz);
        if self.inside.is_some() && shared.tick % 10 == 0 {
            let radius = match gait {
                Some(Gait::Run) => 11.0,
                Some(Gait::Walk) => 5.5,
                Some(Gait::Sneak) => 1.5,
                None => 0.0,
            };
            if radius > 0.0 {
                let _ = humans.emit_noise_by(bpos, radius, NoiseSource::Player, Some(shared.player));
            }
        }
    }
}
