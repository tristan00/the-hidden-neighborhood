pub mod calls;
pub mod command;
pub mod crew;
pub mod dens;
pub mod event;
pub mod log;
pub mod loot;
pub mod pacing;
pub mod replay;
pub mod sabotage;
pub mod schemes;
pub mod soak;
pub mod survival;
pub mod tasks;
pub mod tricks;
pub mod tuning;

pub mod core {
    pub use crate::command;
    pub use crate::event::{Event, EventKind};
    pub use crate::log;
    pub use sim::core::*;
}

pub mod world {
    pub use crate::Shared;
    pub use sim::{Body, Movers, World, MOTION_SUBSTEPS};
}

use std::ops::{Deref, DerefMut};

pub use crate::command::Command;
pub use crate::event::{Event, EventKind};
pub use crate::log::{ActionLog, LogError, Recorder};
pub use crate::survival::Rules;
pub use sim::{Body, EntityId, Gait, Hasher, Knack, Movers, Rng, SimConfig, SimError, StateHash, World, DT, MOTION_SUBSTEPS, TICKS_PER_SECOND};

use crate::calls::step_calls;
use crate::crew::step_crew;
use crate::dens::step_dens;
use crate::loot::step_loot;
use crate::sabotage::step_sabotage;
use crate::schemes::{step_schemes, Ctx};
use crate::survival::{resolve_captures, step_survival};
use crate::tricks::{step_tricks, Interaction};
use crate::tuning::Tuning;
use sim::humans::{PeopleEvent, TownPlan};
use sim::map::MapData;
use sim::Sim;

pub struct Shared<'a> {
    pub sim: &'a mut sim::Shared,
    pub journal: &'a mut Vec<Event>,
}

impl Deref for Shared<'_> {
    type Target = sim::Shared;
    fn deref(&self) -> &sim::Shared {
        self.sim
    }
}

impl DerefMut for Shared<'_> {
    fn deref_mut(&mut self) -> &mut sim::Shared {
        self.sim
    }
}

#[derive(Clone, Debug, Default)]
pub struct Modules {
    pub survival: survival::SurvivalState,
    pub dens: dens::DensState,
    pub crew: crew::CrewState,
    pub calls: calls::CallsState,
    pub schemes: schemes::SchemesState,
    pub loot: loot::LootState,
    pub sabotage: sabotage::SabotageState,
    pub tricks: tricks::TricksState,
}

pub struct Play {
    sim: Sim,
    pub modules: Modules,
    journal: Vec<Event>,
    merged: usize,
    rules: Rules,
}

type CallArgs = (calls::CallKind, Option<EntityId>, i32, i32, bool);

struct Orders {
    low: Vec<sim::Command>,
    gait: Option<Gait>,
    interact: bool,
    share: bool,
    promise: bool,
    call: Option<CallArgs>,
    schemes: Vec<Command>,
}

const KNACKS: [(Interaction, Knack); 6] = [
    (Interaction::LiftLid, Knack::LiftLid),
    (Interaction::UnhookStrap, Knack::UnhookStrap),
    (Interaction::TipBin, Knack::TipBin),
    (Interaction::DigUnder, Knack::DigUnder),
    (Interaction::DigGrubs, Knack::DigUnder),
    (Interaction::FreezeStill, Knack::FreezeStill),
];

impl Play {
    pub fn new(config: SimConfig, map: MapData, plan: TownPlan) -> Result<Play, SimError> {
        Play::with_tuning(config, map, plan, Tuning::bundled())
    }

    pub fn with_tuning(config: SimConfig, map: MapData, plan: TownPlan, tuning: Tuning) -> Result<Play, SimError> {
        let rules = Rules::new(tuning, config.species)?;
        let seed = config.seed;
        let mut sim = Sim::new(config, map, plan)?;
        let mut journal = Vec::new();
        let mut modules = Modules::default();
        {
            let (world, map) = sim.parts();
            let World { shared: sh, modules: sm } = world;
            let mut shared = Shared { sim: sh, journal: &mut journal };
            modules.crew = crew::CrewState::populate(map, seed, &mut shared);
            modules.calls = calls::CallsState::new(seed);
            modules.loot = loot::LootState::new(seed);
            modules.sabotage = sabotage::SabotageState::populate(&sm.humans);
            let day = shared.clock.day;
            modules.survival = survival::SurvivalState::with_sources(map, &sm.humans, &rules, &mut shared.rng, day);
            let pacing = pacing::Pacing::bundled();
            modules.survival.hunger = pacing.start_hunger;
            modules.survival.thirst = pacing.start_thirst;
        }
        let merged = sim.world().shared.journal.len();
        Ok(Play { sim, modules, journal, merged, rules })
    }

    pub fn recruit_squad_mate(&mut self, species: &str, name: &str, at: sim::map::Vec2) -> Result<EntityId, SimError> {
        let Play { sim, modules, journal, .. } = self;
        let World { shared: sh, .. } = sim.world_mut();
        let mut shared = Shared { sim: sh, journal };
        let id = modules.crew.recruit(&mut shared, species, name, at).map_err(SimError::InvalidCommand)?;
        modules.calls.follow(id, shared.player, shared.tick, at);
        Ok(id)
    }

    pub fn rules(&self) -> &Rules {
        &self.rules
    }
    pub fn is_over(&self) -> bool {
        self.modules.survival.ended.is_some()
    }
    pub fn sim(&self) -> &Sim {
        &self.sim
    }
    pub fn world(&self) -> &World {
        self.sim.world()
    }
    pub fn world_mut_unlogged(&mut self) -> &mut World {
        self.sim.world_mut()
    }
    pub fn journal(&self) -> &[Event] {
        &self.journal
    }
    pub fn map(&self) -> &MapData {
        self.sim.map()
    }
    pub fn map_hash(&self) -> u64 {
        self.sim.map_hash()
    }
    pub fn plan_hash(&self) -> u64 {
        self.sim.plan_hash()
    }
    pub fn seed(&self) -> u64 {
        self.sim.seed()
    }
    pub fn tick(&self) -> u64 {
        self.sim.tick()
    }

    pub fn state_hash(&self) -> u64 {
        let mut h = Hasher::new();
        h.write_u64(self.sim.state_hash());
        h.write_u64(self.journal.len() as u64);
        let m = &self.modules;
        m.survival.hash_into(&mut h);
        m.dens.hash_into(&mut h);
        m.crew.hash_into(&mut h);
        m.calls.hash_into(&mut h);
        m.schemes.hash_into(&mut h);
        m.loot.hash_into(&mut h);
        m.sabotage.hash_into(&mut h);
        m.tricks.hash_into(&mut h);
        h.finish()
    }

    pub fn step(&mut self, commands: &[Command]) -> Result<u64, SimError> {
        if self.is_over() {
            return Err(SimError::RunOver);
        }
        let mut o = self.orders(commands)?;
        let Play { sim, modules: m, journal, rules, merged } = self;
        let seen_people;
        {
            let (world, map) = sim.parts();
            let World { shared: sh, modules: sm } = world;
            let humans = &mut sm.humans;
            let mut shared = Shared { sim: sh, journal: &mut *journal };
            if let Some(g) = o.gait {
                let g = m.survival.effective_gait(g, rules);
                let factor = m.survival.speed_factor(rules);
                for c in o.low.iter_mut() {
                    if let sim::Command::Move { x, y, gait } = c {
                        let (fx, fy) = (*x as f32, *y as f32);
                        let len = fx.hypot(fy).max(1.0);
                        let k = factor * (AXIS_F / len).min(1.0);
                        *x = (fx * k).round() as i16;
                        *y = (fy * k).round() as i16;
                        *gait = g;
                    }
                }
                o.gait = Some(g);
            }
            if o.interact {
                m.survival.interact(&mut shared, map, rules, humans);
            }
            if o.share {
                m.crew.share(&mut shared);
            }
            if o.promise {
                m.crew.promise(&mut shared);
            }
            if let Some((kind, who, x_dm, y_dm, relay)) = o.call {
                m.calls.call(&mut shared, map, &m.crew, kind, who, (x_dm, y_dm), relay);
            }
            for c in &o.schemes {
                match *c {
                    Command::AssignRole { who, role } => {
                        m.schemes.assign_role(&m.crew, who, role).expect("validated before the tick");
                    }
                    Command::Pitch { template, target_x_dm, target_y_dm, escape_x_dm, escape_y_dm, signal } => {
                        let mut cx = Ctx { shared: &mut shared, map, crew: &mut m.crew, calls: &mut m.calls, humans, loot: &mut m.loot };
                        m.schemes.pitch(&mut cx, template, (target_x_dm, target_y_dm), (escape_x_dm, escape_y_dm), signal).expect("validated before the tick");
                    }
                    Command::SplitLoot { mode } => m.loot.split(&mut shared, &mut m.crew, mode),
                    Command::Sabotage { kind, household } => {
                        m.sabotage.sabotage(&mut shared, humans, &mut m.dens, kind, household).expect("validated before the tick");
                        let player = shared.player;
                        let at = shared.bodies[&player].pos;
                        let _ = humans.emit_noise_by(at, sabotage::SabotageState::noise_m(kind), sim::humans::NoiseSource::Player, Some(player));
                    }
                    Command::Takeover => m.sabotage.start_takeover(&mut shared).expect("validated before the tick"),
                    _ => {}
                }
            }
            step_survival(&mut m.survival, &mut shared, map, rules, &m.dens, o.gait);
            let player = shared.player;
            let knacks: std::collections::BTreeSet<Knack> = KNACKS.iter().filter(|(i, _)| m.tricks.can(*i)).map(|(_, k)| *k).collect();
            humans.knacks.insert(player, knacks);
            step_crew(&mut m.crew, &mut shared, map, humans, &m.calls);
            step_calls(&mut m.calls, &mut shared, map, &mut m.crew, humans);
            {
                let mut cx = Ctx { shared: &mut shared, map, crew: &mut m.crew, calls: &mut m.calls, humans, loot: &mut m.loot };
                step_schemes(&mut m.schemes, &mut cx);
            }
            step_loot(&mut m.loot, &mut shared, &mut m.crew, &mut m.calls, &m.schemes);
            if step_sabotage(&mut m.sabotage, &mut shared, map, humans, &mut m.dens, &m.crew) {
                m.survival.end_takeover(&mut shared);
            }
            step_tricks(&mut m.tricks, &mut shared, map, &m.crew);
            seen_people = humans.events.len();
        }
        sim.step(&o.low)?;
        let (world, map) = sim.parts();
        let World { shared: sh, modules: sm } = world;
        let humans = &mut sm.humans;
        let fresh: Vec<sim::Event> = sh.journal[*merged..].to_vec();
        *merged = sh.journal.len();
        let mut shared = Shared { sim: sh, journal: &mut *journal };
        let player = shared.player;
        for e in &fresh {
            shared.journal.push(Event { tick: e.tick, kind: EventKind::from_sim(&e.kind) });
        }
        for e in &fresh {
            match e.kind {
                sim::EventKind::EatStarted { who, .. } if who == player => m.survival.eat_seeds(rules),
                sim::EventKind::DaySkipped { from_day, ticks, .. } => {
                    m.survival.sleep(&mut shared, map, rules, humans, &m.dens, ticks, from_day);
                }
                _ => {}
            }
        }
        for (_, e) in &humans.events[seen_people..] {
            if let PeopleEvent::JobDone { animal, food, .. } = e {
                if *animal == player && *food > 0.0 {
                    m.survival.hunger = (m.survival.hunger - food).max(0.0);
                }
            }
        }
        resolve_captures(&mut m.survival, &mut shared, map, rules, humans);
        step_dens(&mut m.dens, &mut shared, map, rules, humans);
        m.survival.check_season(&mut shared, rules);
        Ok(self.state_hash())
    }

    fn orders(&self, commands: &[Command]) -> Result<Orders, SimError> {
        let mut o = Orders { low: Vec::new(), gait: None, interact: false, share: false, promise: false, call: None, schemes: Vec::new() };
        let (mut pitched, mut split, mut sabotaged, mut takeover) = (false, false, false, false);
        let map = self.sim.map();
        let w = self.sim.world();
        for c in commands {
            c.validate()?;
            if let Some(low) = c.to_sim() {
                if let sim::Command::Move { gait, .. } = low {
                    o.gait = Some(gait);
                }
                o.low.push(low);
                continue;
            }
            let once = |flag: &mut bool, what: &str| {
                if std::mem::replace(flag, true) {
                    Err(SimError::InvalidCommand(format!("more than one {what} in a tick")))
                } else {
                    Ok(())
                }
            };
            match *c {
                Command::Interact => once(&mut o.interact, "Interact")?,
                Command::Share => once(&mut o.share, "Share")?,
                Command::Promise => once(&mut o.promise, "Promise")?,
                Command::Call { kind, who, x_dm, y_dm, relay } => {
                    if kind.has_place() {
                        let (x, y) = (x_dm as f32 / 10.0, y_dm as f32 / 10.0);
                        if x < 0.0 || y < 0.0 || x > map.width || y > map.height {
                            return Err(SimError::InvalidCommand(format!("call {}: place ({x:.1}, {y:.1}) is outside the map", kind.word())));
                        }
                    }
                    if o.call.replace((kind, who, x_dm, y_dm, relay)).is_some() {
                        return Err(SimError::InvalidCommand("more than one Call in a tick".into()));
                    }
                }
                Command::AssignRole { who, .. } => match self.modules.crew.animal(who) {
                    Some(a) if a.met => o.schemes.push(*c),
                    Some(a) => return Err(SimError::InvalidCommand(format!("role: {} has not been met", a.name))),
                    None => return Err(SimError::InvalidCommand(format!("role: no crew animal {}", who.0))),
                },
                Command::Pitch { template, target_x_dm, target_y_dm, escape_x_dm, escape_y_dm, .. } => {
                    once(&mut pitched, "Pitch")?;
                    if template as usize >= schemes::templates().len() {
                        return Err(SimError::InvalidCommand(format!("pitch: no scheme template {template}")));
                    }
                    for (x, y) in [(target_x_dm, target_y_dm), (escape_x_dm, escape_y_dm)] {
                        if x as f32 / 10.0 > map.width || y as f32 / 10.0 > map.height {
                            return Err(SimError::InvalidCommand("pitch: place is outside the map".into()));
                        }
                    }
                    o.schemes.push(*c);
                }
                Command::SplitLoot { .. } => {
                    once(&mut split, "SplitLoot")?;
                    o.schemes.push(*c);
                }
                Command::Sabotage { kind, household } => {
                    once(&mut sabotaged, "Sabotage")?;
                    self.modules.sabotage.check(&w.shared, &w.modules.humans, kind, household)?;
                    o.schemes.push(*c);
                }
                Command::Takeover => {
                    once(&mut takeover, "Takeover")?;
                    self.modules.sabotage.check_takeover()?;
                    o.schemes.push(*c);
                }
                _ => {}
            }
        }
        Ok(o)
    }
}

const AXIS_F: f32 = sim::AXIS_MAX as f32;
