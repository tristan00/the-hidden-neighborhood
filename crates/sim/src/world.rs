
use std::collections::BTreeMap;
use std::sync::Arc;

use crate::clock::Clock;
use crate::core::hash::{Hasher, StateHash};
use crate::core::ids::{EntityId, IdGen};
use crate::core::rng::Rng;
use crate::core::Event;
use crate::humans::HumansState;
use crate::map::{MapData, Vec2};
use crate::motion::{Driver, Input, Mode, World3D, TICK};
use crate::species::{Species, SpeciesState};

#[derive(Clone, Debug, PartialEq)]
pub struct Body {
    pub pos: Vec2,
    pub heading: Vec2,
    pub z: f32,
}

impl Body {
    pub fn at(pos: Vec2, heading: Vec2) -> Body {
        Body { pos, heading, z: 0.0 }
    }
}

pub const MOTION_SUBSTEPS: u32 = 3;

#[derive(Clone)]
pub struct Movers {
    pub world: Arc<World3D>,
    pub drivers: BTreeMap<EntityId, Driver>,
    inputs: BTreeMap<EntityId, Input>,
    parked: BTreeMap<EntityId, bool>,
}

impl std::fmt::Debug for Movers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Movers({} drivers)", self.drivers.len())
    }
}

impl Movers {
    pub fn new(map: &MapData) -> Movers {
        Movers { world: Arc::new(World3D::build(map)), drivers: BTreeMap::new(), inputs: BTreeMap::new(), parked: BTreeMap::new() }
    }

    pub fn steer(&mut self, id: EntityId, input: Input) {
        self.inputs.insert(id, input);
    }

    pub fn input(&self, id: EntityId) -> Option<Input> {
        self.inputs.get(&id).copied()
    }

    pub fn park(&mut self, id: EntityId) {
        self.parked.insert(id, true);
    }

    pub fn is_parked(&self, id: EntityId) -> bool {
        self.parked.get(&id).copied().unwrap_or(false)
    }

    pub fn place(&mut self, id: EntityId, at: Vec2) -> Result<Vec2, String> {
        self.parked.remove(&id);
        let d = self.drivers.get_mut(&id).ok_or_else(|| format!("no body for entity {}", id.0))?;
        if d.teleport(at).is_ok() {
            return Ok(at);
        }
        for r in [0.3_f32, 0.6, 1.0, 1.5, 2.0, 3.0] {
            for k in 0..12 {
                let a = k as f32 * std::f32::consts::TAU / 12.0;
                let q = Vec2::new(at.x + r * a.cos(), at.y + r * a.sin());
                if d.teleport(q).is_ok() {
                    return Ok(q);
                }
            }
        }
        self.parked.insert(id, true);
        Err(format!("entity {}: nowhere to stand near ({:.1}, {:.1})", id.0, at.x, at.y))
    }

    pub fn step(&mut self, bodies: &mut BTreeMap<EntityId, Body>) {
        let inputs = std::mem::take(&mut self.inputs);
        for (id, d) in self.drivers.iter_mut() {
            if self.parked.get(id).copied().unwrap_or(false) {
                continue;
            }
            let input = inputs.get(id).copied().unwrap_or_default();
            for _ in 0..MOTION_SUBSTEPS {
                d.tick(input, TICK);
            }
            d.take_new_lines();
            if let Some(b) = bodies.get_mut(id) {
                b.pos = d.pos();
                b.z = d.body.pos.z;
                b.heading = Vec2::new(d.body.heading.cos(), d.body.heading.sin());
            }
        }
    }

    pub fn toward(d: &Driver, to: Vec2, run: bool, sneak: bool) -> Input {
        let here = d.pos();
        let (dx, dy) = (to.x - here.x, to.y - here.y);
        let l = dx.hypot(dy);
        if l < 1e-3 {
            return Input::default();
        }
        let t = d.traits();
        let v = if run { t.run_ms } else { t.walk_ms } * if sneak { crate::motion::body::SNEAK_FACTOR } else { 1.0 };
        let k = (l / (v * TICK * MOTION_SUBSTEPS as f32).max(1e-4)).min(1.0);
        Input { dir: Vec2::new(dx / l * k, dy / l * k), run, sneak, jump: false }
    }
}

#[derive(Clone, Debug)]
pub struct Shared {
    pub tick: u64,
    pub rng: Rng,
    pub ids: IdGen,
    pub clock: Clock,
    pub species: Species,
    pub player: EntityId,
    pub bodies: BTreeMap<EntityId, Body>,
    pub movers: Movers,
    pub journal: Vec<Event>,
}

#[derive(Clone, Debug)]
pub struct Modules {
    pub species: SpeciesState,
    pub humans: HumansState,
}

#[derive(Clone, Debug)]
pub struct World {
    pub shared: Shared,
    pub modules: Modules,
}

impl World {
    pub fn new(seed: u64, species: Species, map: &MapData, clock: Clock) -> Result<World, String> {
        let mut ids = IdGen::new();
        let player = ids.alloc();
        let spawn = map.spawn;
        let mut bodies = BTreeMap::new();
        let mut movers = Movers::new(map);
        let mut driver = Driver::one(movers.world.clone(), species.data_id(), "you", 1, spawn)?;
        driver.quiet = true;
        bodies.insert(player, Body { z: driver.body.pos.z, ..Body::at(spawn, Vec2::new(0.0, 1.0)) });
        movers.drivers.insert(player, driver);
        Ok(World {
            shared: Shared { tick: 0, rng: Rng::new(seed), ids, clock, species, player, bodies, movers, journal: Vec::new() },
            modules: Modules { species: SpeciesState { player_species: species }, humans: Default::default() },
        })
    }

    pub fn state_hash(&self) -> u64 {
        let mut h = Hasher::new();
        let s = &self.shared;
        h.write_u64(s.tick);
        s.rng.hash_into(&mut h);
        s.ids.hash_into(&mut h);
        s.clock.hash_into(&mut h);
        h.write_u8(s.species.code());
        s.player.hash_into(&mut h);
        h.write_u64(s.bodies.len() as u64);
        for (id, b) in &s.bodies {
            id.hash_into(&mut h);
            h.write_f32(b.pos.x);
            h.write_f32(b.pos.y);
            h.write_f32(b.heading.x);
            h.write_f32(b.heading.y);
            h.write_f32(b.z);
        }
        h.write_u64(s.movers.drivers.len() as u64);
        for (id, d) in &s.movers.drivers {
            id.hash_into(&mut h);
            h.write_f32(d.body.pos.x);
            h.write_f32(d.body.pos.y);
            h.write_f32(d.body.pos.z);
            h.write_f32(d.body.heading);
            h.write_u8(match d.body.mode {
                Mode::Ground => 0,
                Mode::Climbing { .. } => 1,
                Mode::Airborne { .. } => 2,
                _ => 3,
            });
            h.write_u8(s.movers.is_parked(*id) as u8);
        }
        h.write_u64(s.journal.len() as u64);
        let m = &self.modules;
        m.species.hash_into(&mut h);
        m.humans.hash_into(&mut h);
        h.finish()
    }
}
