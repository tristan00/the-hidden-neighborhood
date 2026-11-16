//! `World`: all mutable sim state, split into `Shared` (core state every module may use)
//! and `Modules` (one state struct per module).

use std::collections::BTreeMap;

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
use crate::map::Vec2;
use crate::sabotage::SabotageState;
use crate::schemes::SchemesState;
use crate::species::{Species, SpeciesState};
use crate::survival::SurvivalState;
use crate::tricks::TricksState;

/// Physical presence of an entity on the map.
#[derive(Clone, Debug, PartialEq)]
pub struct Body {
    pub pos: Vec2,
    /// Unit heading vector (last movement direction).
    pub heading: Vec2,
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
    /// Sim-internal event journal, append-only.
    pub journal: Vec<Event>,
}

/// One state struct per module. Add yours here (see ARCHITECTURE.md).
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
    pub fn new(seed: u64, species: Species, spawn: Vec2) -> World {
        let mut ids = IdGen::new();
        let player = ids.alloc();
        let mut bodies = BTreeMap::new();
        bodies.insert(player, Body { pos: spawn, heading: Vec2::new(0.0, 1.0) });
        World {
            shared: Shared {
                tick: 0,
                rng: Rng::new(seed),
                ids,
                clock: Clock::starting_at_hour(species.active_hours().start_hour()),
                species,
                player,
                bodies,
                journal: Vec::new(),
            },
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
        }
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
