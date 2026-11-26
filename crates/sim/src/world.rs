//! `World`: all mutable sim state, split into `Shared` (core state every module may use)
//! and `Modules` (one state struct per module).

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::calls::CallsState;
use crate::clock::Clock;
use crate::core::hash::{Hasher, StateHash};
use crate::core::ids::{EntityId, IdGen};
use crate::core::rng::Rng;
use crate::core::Event;
use crate::crew::CrewState;
use crate::dens::DensState;
use crate::humans::HumansState;
use crate::loot::LootState;
use crate::map::{MapData, Vec2};
use crate::motion::{Driver, Input, Mode, World3D, TICK};
use crate::sabotage::SabotageState;
use crate::schemes::SchemesState;
use crate::species::{Species, SpeciesState};
use crate::survival::SurvivalState;
use crate::tricks::TricksState;

/// Where an entity is on the map, as every rule reads it. For anything that moves, this follows its physical body
/// ([`Movers`]) after every tick; nothing writes it directly except to place an entity that is not moving under its
/// own power (indoors, away, in a car, flying).
#[derive(Clone, Debug, PartialEq)]
pub struct Body {
    pub pos: Vec2,
    /// Unit heading vector (last movement direction).
    pub heading: Vec2,
    /// Feet above the ground, metres (up a fence, a tree, on a roof).
    pub z: f32,
}

impl Body {
    pub fn at(pos: Vec2, heading: Vec2) -> Body {
        Body { pos, heading, z: 0.0 }
    }
}

/// Controller ticks (1/60 s) per sim tick (1/20 s).
pub const MOTION_SUBSTEPS: u32 = 3;

/// Every moving agent's physical body and controller: the player, the crew, the squad, people and pets all move by
/// the same rules ([`crate::motion`]). During a tick each module sets the input of the agents it steers
/// ([`Movers::steer`]); at the end of the tick [`Movers::step`] moves them all and `Shared::bodies` follows.
/// An agent without an input this tick stands still.
#[derive(Clone)]
pub struct Movers {
    pub world: Arc<World3D>,
    pub drivers: BTreeMap<EntityId, Driver>,
    inputs: BTreeMap<EntityId, Input>,
    /// Agents not moving under their own power (indoors, away, in a car, flying): their bodies wait.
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

    /// What `id` asks of its body this tick (replaces an earlier ask this tick).
    pub fn steer(&mut self, id: EntityId, input: Input) {
        self.inputs.insert(id, input);
    }

    /// The input `id` was given this tick so far.
    pub fn input(&self, id: EntityId) -> Option<Input> {
        self.inputs.get(&id).copied()
    }

    /// Take `id`'s body out of the world until it is put back with [`Movers::place`] (indoors, away, in a car).
    pub fn park(&mut self, id: EntityId) {
        self.parked.insert(id, true);
    }

    pub fn is_parked(&self, id: EntityId) -> bool {
        self.parked.get(&id).copied().unwrap_or(false)
    }

    /// Stand `id`'s body at `at` (out of a door, out of a car, landed) and let it move again. Falls back to the
    /// nearest place within 3 m it can stand on; errors if there is none.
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

    /// Move every unparked body by its input (three controller ticks), then copy where each ended up to `bodies`.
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
                b.z = d.body.pos.z.max(0.0);
                b.heading = Vec2::new(d.body.heading.cos(), d.body.heading.sin());
            }
        }
    }

    /// An input that walks (or runs, or sneaks) `d` toward `to`, slowing so it does not overshoot in one sim tick.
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

/// Core state any module step may read and write.
#[derive(Clone, Debug)]
pub struct Shared {
    /// Ticks stepped so far.
    pub tick: u64,
    pub rng: Rng,
    pub ids: IdGen,
    pub clock: Clock,
    pub species: Species,
    /// The player animal.
    pub player: EntityId,
    /// All entities with a position, iterated in id order.
    pub bodies: BTreeMap<EntityId, Body>,
    /// The physical bodies of everything that moves.
    pub movers: Movers,
    /// Sim-internal event journal, append-only.
    pub journal: Vec<Event>,
}

/// One state struct per module. Add yours here (see `crates/sim/README.md`).
#[derive(Clone, Debug)]
pub struct Modules {
    pub species: SpeciesState,
    pub survival: SurvivalState,
    pub humans: HumansState,
    pub dens: DensState,
    pub crew: CrewState,
    pub calls: CallsState,
    pub schemes: SchemesState,
    pub loot: LootState,
    pub sabotage: SabotageState,
    pub tricks: TricksState,
}

#[derive(Clone, Debug)]
pub struct World {
    pub shared: Shared,
    pub modules: Modules,
}

impl World {
    /// A world on `map` with the player (a `species` adult) at the spawn, the clock at `clock`. Errors when the player
    /// cannot stand at the spawn.
    pub fn new(seed: u64, species: Species, map: &MapData, clock: Clock) -> Result<World, String> {
        let mut ids = IdGen::new();
        let player = ids.alloc();
        let spawn = map.spawn;
        let mut bodies = BTreeMap::new();
        bodies.insert(player, Body::at(spawn, Vec2::new(0.0, 1.0)));
        let mut movers = Movers::new(map);
        let mut driver = Driver::one(movers.world.clone(), species.data_id(), "you", 1, spawn)?;
        driver.quiet = true;
        movers.drivers.insert(player, driver);
        Ok(World {
            shared: Shared { tick: 0, rng: Rng::new(seed), ids, clock, species, player, bodies, movers, journal: Vec::new() },
            modules: Modules {
                species: SpeciesState { player_species: species },
                survival: SurvivalState::new(),
                humans: Default::default(),
                dens: Default::default(),
                crew: Default::default(),
                calls: Default::default(),
                schemes: Default::default(),
                loot: Default::default(),
                sabotage: Default::default(),
                tricks: Default::default(),
            },
        })
    }

    /// Hash of the complete sim state. Every module state must be included here.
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
        m.survival.hash_into(&mut h);
        m.humans.hash_into(&mut h);
        m.dens.hash_into(&mut h);
        m.crew.hash_into(&mut h);
        m.calls.hash_into(&mut h);
        m.schemes.hash_into(&mut h);
        m.loot.hash_into(&mut h);
        m.sabotage.hash_into(&mut h);
        m.tricks.hash_into(&mut h);
        h.finish()
    }
}
