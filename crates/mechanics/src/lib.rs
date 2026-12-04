pub mod actions;
pub mod command;
pub mod crew;
pub mod event;
pub mod features;
pub mod game;
pub mod indoors;
pub mod log;
pub mod survival;
pub mod tuning;

use std::ops::{Deref, DerefMut};

pub use crate::command::Command;
pub use crate::event::{Event, EventKind};
pub use crate::log::{ActionLog, LogError, Recorder};
pub use sim::{Body, EntityId, Gait, Hasher, Knack, Movers, Rng, SimConfig, SimError, StateHash, Stride, World, DT, MOTION_SUBSTEPS, TICKS_PER_SECOND};

use crate::crew::{pick_species, step_wildlife, CrewState};
use crate::indoors::IndoorsState;
use crate::survival::{Cargo, SurvivalState};
use sim::humans::{DefenseKind, PeopleEvent, TownPlan};
use sim::map::{MapData, Vec2};
use sim::Sim;

macro_rules! hash_fields {
    ($h:expr, $($v:expr),+ $(,)?) => { { $($h.write_hash(&$v);)+ } };
}
pub(crate) use hash_fields;

pub(crate) fn bad<T>(m: impl Into<String>) -> Result<T, SimError> {
    Err(SimError::InvalidCommand(m.into()))
}

pub(crate) fn emit(shared: &mut Shared, kind: EventKind) {
    let tick = shared.tick;
    shared.journal.push(Event { tick, kind });
}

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
    pub survival: SurvivalState,
    pub indoors: IndoorsState,
    pub crew: CrewState,
}

impl StateHash for Modules {
    fn hash_into(&self, h: &mut Hasher) {
        hash_fields!(h, self.survival, self.indoors, self.crew);
    }
}

#[derive(Clone)]
pub struct Play {
    sim: Sim,
    pub modules: Modules,
    journal: Vec<Event>,
    seen_people: usize,
}

impl Play {
    pub fn new(config: SimConfig, map: MapData, plan: TownPlan) -> Result<Play, String> {
        let mut sim = Sim::new(config, map, plan).map_err(|e| e.to_string())?;
        let (world, map_ref) = sim.parts();
        let survival = SurvivalState::seed(map_ref, &world.modules.humans.plan);
        let mut crew = CrewState::default();
        for _ in 0..tuning::WILDLIFE_COUNT {
            let p = Vec2::new(
                10.0 + world.shared.rng.unit_f32() * (map_ref.width - 20.0).max(4.0),
                10.0 + world.shared.rng.unit_f32() * (map_ref.height - 20.0).max(4.0),
            );
            let sp = pick_species(&mut world.shared.rng);
            let _ = crew.spawn(&mut world.shared, map_ref, sp, p);
        }
        let seen_people = world.modules.humans.events.len();
        Ok(Play {
            sim,
            modules: Modules { survival, indoors: IndoorsState::default(), crew },
            journal: Vec::new(),
            seen_people,
        })
    }

    pub fn map(&self) -> &MapData {
        self.sim.map()
    }

    pub fn world(&self) -> &World {
        self.sim.world()
    }

    pub fn world_mut_unlogged(&mut self) -> &mut World {
        self.sim.world_mut()
    }

    pub fn tick(&self) -> u64 {
        self.sim.tick()
    }

    pub fn seed(&self) -> u64 {
        self.sim.seed()
    }

    pub fn map_hash(&self) -> u64 {
        self.sim.map_hash()
    }

    pub fn plan_hash(&self) -> u64 {
        self.sim.plan_hash()
    }

    pub fn journal(&self) -> &[Event] {
        &self.journal
    }

    pub fn is_over(&self) -> bool {
        self.modules.survival.ended
    }

    pub fn spawn_animal(&mut self, species: sim::species::Species, pos: Vec2) -> Option<EntityId> {
        let (world, map) = self.sim.parts();
        self.modules.crew.spawn(&mut world.shared, map, species, pos)
    }

    pub fn stride(&self, s: Stride) -> sim::motion::Input {
        let gait = if s.gait == Gait::Run && self.modules.survival.stamina <= 0.05 { Gait::Walk } else { s.gait };
        Stride { gait, ..s }.input(true)
    }

    pub fn state_hash(&self) -> u64 {
        let mut h = Hasher::new();
        h.write_u64(self.sim.state_hash());
        h.write_hash(&self.modules);
        h.write_usize(self.journal.len());
        h.finish()
    }

    pub fn step(&mut self, commands: &[Command]) -> Result<u64, SimError> {
        let mut sim_cmds: Vec<sim::Command> = Vec::new();
        let mut gait: Option<Gait> = None;
        let mut moved = false;

        for &cmd in commands {
            cmd.validate()?;
            match cmd {
                Command::Move { x, y, gait: g } => {
                    let s = Stride::going(x, y, g);
                    if s.moves() {
                        moved = true;
                        gait = Some(g);
                    }
                    sim_cmds.push(sim::Command::Steer { strides: [s, s, s], manual: false });
                }
                Command::Steer { strides } => {
                    if strides.iter().any(|s| s.moves() || s.jump) {
                        moved = true;
                    }
                    if strides.iter().any(|s| s.moves()) {
                        gait = Some(strides[0].gait);
                    }
                    sim_cmds.push(sim::Command::Steer { strides, manual: true });
                }
                Command::Jump => {
                    moved = true;
                    sim_cmds.push(sim::Command::Jump);
                }
                Command::Knock { thing } => {
                    sim_cmds.push(sim::Command::Knock { thing });
                    let (world, _) = self.sim.parts();
                    let mut sh = Shared { sim: &mut world.shared, journal: &mut self.journal };
                    emit(&mut sh, EventKind::Knocked { thing });
                }
                Command::Chatter => {
                    if self.modules.survival.vocal_cd > 0.0 || self.modules.survival.stamina < 0.06 {
                        continue;
                    }
                    self.modules.survival.stamina = (self.modules.survival.stamina - 0.06).max(0.0);
                    self.modules.survival.vocal_cd = 1.6;
                    let (world, map) = self.sim.parts();
                    let player = world.shared.player;
                    let sp = world.shared.species;
                    match sp {
                        sim::species::Species::Hedgehog => {
                            self.modules.survival.defense = DefenseKind::Curled;
                            self.modules.survival.defense_s = 3.5;
                            let mut sh = Shared { sim: &mut world.shared, journal: &mut self.journal };
                            emit(&mut sh, EventKind::Defended(DefenseKind::Curled));
                        }
                        sim::species::Species::Opossum => {
                            self.modules.survival.defense = DefenseKind::PlayingDead;
                            self.modules.survival.defense_s = 5.0;
                            let mut sh = Shared { sim: &mut world.shared, journal: &mut self.journal };
                            emit(&mut sh, EventKind::Defended(DefenseKind::PlayingDead));
                        }
                        sim::species::Species::Skunk => {
                            sim_cmds.push(sim::Command::Chatter);
                            let me = world.shared.bodies[&player].pos;
                            let mz = world.shared.bodies[&player].z;
                            let tick = world.shared.tick;
                            let should_spray = self.modules.survival.spray_cd <= 0.0
                                && world.modules.humans.pets.iter().any(|pet| {
                                    pet.presence != sim::humans::Presence::Away
                                        && !pet.friendly()
                                        && world.shared.bodies.get(&pet.id).is_some_and(|b| {
                                            let d = b.pos.dist(me);
                                            d <= 4.5
                                                && world.modules.humans.clear_between(map, me, mz, b.pos, b.z, 1.6)
                                                && (d <= 2.8 || (pet.last_threat > 0 && tick < pet.last_threat + 6 * TICKS_PER_SECOND as u64))
                                        })
                                });
                            if should_spray {
                                self.modules.survival.spray_cd = 12.0;
                                self.modules.survival.defense = DefenseKind::Spraying;
                                self.modules.survival.defense_s = 0.7;
                                let _ = world.modules.humans.player_spray(&mut world.shared, map);
                                let mut sh = Shared { sim: &mut world.shared, journal: &mut self.journal };
                                emit(&mut sh, EventKind::Defended(DefenseKind::Spraying));
                            } else {
                                let _ = world.modules.humans.player_threaten(&mut world.shared, map, 1.8);
                                let mut sh = Shared { sim: &mut world.shared, journal: &mut self.journal };
                                emit(&mut sh, EventKind::Chattered);
                            }
                        }
                        _ => {
                            sim_cmds.push(sim::Command::Chatter);
                            let mass = world.shared.movers.drivers.get(&player).map_or(5.0, |d| d.traits().mass_kg);
                            let intimidate = (mass / 6.0).clamp(0.35, 1.45);
                            let _ = world.modules.humans.player_threaten(&mut world.shared, map, intimidate);
                            let mut sh = Shared { sim: &mut world.shared, journal: &mut self.journal };
                            emit(&mut sh, EventKind::Chattered);
                        }
                    }
                }
                Command::Swipe { x, y } => {
                    if self.modules.survival.swipe_cd > 0.0 || self.modules.survival.stamina < 0.10 {
                        continue;
                    }
                    self.modules.survival.defense = DefenseKind::None;
                    self.modules.survival.defense_s = 0.0;
                    self.modules.survival.stamina = (self.modules.survival.stamina - 0.12).max(0.0);
                    self.modules.survival.swipe_cd = 0.45;
                    let (world, map) = self.sim.parts();
                    let player = world.shared.player;
                    let body = world.shared.bodies[&player].clone();
                    let mass = world.shared.movers.drivers.get(&player).map_or(5.0, |d| d.traits().mass_kg);
                    let power = (mass / 5.0).clamp(0.35, 1.35);
                    let dir = if (x, y) != (0, 0) { Vec2::new(x as f32, y as f32).norm() } else { body.heading };
                    world.shared.movers.impulse(player, dir, 3.0, 0.35);
                    let res = world.modules.humans.player_swipe(&mut world.shared, map, dir, power);
                    let (hit, counter) = res.map_or((false, false), |(_, c, _)| (true, c));
                    let mut sh = Shared { sim: &mut world.shared, journal: &mut self.journal };
                    emit(&mut sh, EventKind::Swiped { hit, counter });
                }
                Command::Greet => {
                    let (world, map) = self.sim.parts();
                    if world.modules.humans.player_greet(&mut world.shared, map).is_none() {
                        continue;
                    }
                    let mut sh = Shared { sim: &mut world.shared, journal: &mut self.journal };
                    emit(&mut sh, EventKind::Greeted);
                }
                Command::Open { thing } => {
                    let (world, _) = self.sim.parts();
                    let mut sh = Shared { sim: &mut world.shared, journal: &mut self.journal };
                    self.modules.survival.open_bin(&mut sh, &mut world.modules.humans, thing)?;
                }
                Command::Eat => {
                    let (world, map) = self.sim.parts();
                    let mut sh = Shared { sim: &mut world.shared, journal: &mut self.journal };
                    let b = sh.bodies[&sh.player].clone();
                    if self.modules.indoors.inside.is_some()
                        && self.modules.indoors.take(&mut sh, map, &mut self.modules.survival, &mut world.modules.humans, false).is_ok()
                    {
                    } else if let Some(kg) = world.modules.humans.take_dropped_food(b.pos, b.z, tuning::REACH_M) {
                        self.modules.survival.eat_dropped(&mut sh, kg);
                    } else if let Some(fi) = self.modules.survival.nearest_food(sh.species, &world.modules.humans, b.pos, tuning::REACH_M) {
                        self.modules.survival.eat_at(&mut sh, &mut world.modules.humans, fi)?;
                    } else {
                        return bad("nothing to eat");
                    }
                }
                Command::Drink => {
                    let (world, _) = self.sim.parts();
                    let mut sh = Shared { sim: &mut world.shared, journal: &mut self.journal };
                    let pos = sh.bodies[&sh.player].pos;
                    if let Some(wi) = self.modules.survival.nearest_water(pos, tuning::REACH_M) {
                        self.modules.survival.drink_at(&mut sh, &mut world.modules.humans, wi)?;
                    } else {
                        return bad("no water nearby");
                    }
                }
                Command::Grab => {
                    let (world, map) = self.sim.parts();
                    let mut sh = Shared { sim: &mut world.shared, journal: &mut self.journal };
                    let pos = sh.bodies[&sh.player].pos;
                    if self.modules.indoors.inside.is_some()
                        && self.modules.indoors.take(&mut sh, map, &mut self.modules.survival, &mut world.modules.humans, true).is_ok()
                    {
                    } else {
                        self.modules.survival.grab_at(&mut sh, &mut world.modules.humans, pos)?;
                    }
                }
                Command::DropCargo => {
                    let (world, map) = self.sim.parts();
                    let Some((cargo, kg)) = self.modules.survival.cargo.take() else { return bad("not carrying anything") };
                    self.modules.survival.cargo_origin = None;
                    let player = world.shared.player;
                    let body = world.shared.bodies[&player].clone();
                    let me = body.pos;
                    let mut drop_at = me;
                    if cargo == Cargo::Food {
                        let pet_dir = world
                            .modules
                            .humans
                            .pets
                            .iter()
                            .filter(|pet| pet.presence != sim::humans::Presence::Away)
                            .filter_map(|pet| world.shared.bodies.get(&pet.id))
                            .filter(|b| b.pos.dist(me) <= 6.0 && world.modules.humans.clear_between(map, me, body.z, b.pos, b.z, 1.4))
                            .min_by(|a, b| a.pos.dist(me).total_cmp(&b.pos.dist(me)))
                            .map(|b| (b.pos - me).norm());
                        let aim = pet_dir.unwrap_or(body.heading);
                        let candidate = me + aim * 1.1;
                        let cz = map.walking_height(candidate);
                        let ok = map.in_bounds(candidate) && !map.is_blocked(candidate) && world.modules.humans.clear_between(map, me, body.z, candidate, cz, 1.0);
                        drop_at = if ok { candidate } else { me };
                        let z = if ok { cz } else { body.z };
                        let tick = world.shared.tick;
                        world.modules.humans.drop_food(map, drop_at, z, kg, tick);
                    }
                    let mut sh = Shared { sim: &mut world.shared, journal: &mut self.journal };
                    emit(&mut sh, EventKind::Dropped { is_mat: cargo == Cargo::Bedding, at: drop_at });
                }
            }
        }

        if moved && matches!(self.modules.survival.defense, DefenseKind::Curled | DefenseKind::PlayingDead) {
            self.modules.survival.defense = DefenseKind::None;
            self.modules.survival.defense_s = 0.0;
        }
        {
            let (world, _) = self.sim.parts();
            let pid = world.shared.player;
            if let Some(d) = world.shared.movers.drivers.get_mut(&pid) {
                d.climb_allowed = self.modules.survival.stamina >= 0.08;
            }
            world.modules.humans.player_defense = self.modules.survival.defense;
        }

        self.sim.step(&sim_cmds)?;

        let (world, map) = self.sim.parts();
        let mut sh = Shared { sim: &mut world.shared, journal: &mut self.journal };
        let humans = &mut world.modules.humans;

        self.modules.survival.step(&mut sh, gait);
        self.modules.indoors.step(&mut sh, map, humans, gait);
        step_wildlife(&mut self.modules.crew, &mut sh, map);

        let player = sh.player;
        for (_, ev) in &humans.events[self.seen_people..] {
            match ev {
                PeopleEvent::Caught { animal, .. } if *animal == player => {
                    self.modules.survival.hurt(&mut sh, 0.22);
                    emit(&mut sh, EventKind::Hurt { heavy: true });
                }
                PeopleEvent::PetStruck { target, heavy, .. } if *target == player => {
                    self.modules.survival.hurt(&mut sh, if *heavy { 0.20 } else { 0.12 });
                    emit(&mut sh, EventKind::Hurt { heavy: *heavy });
                }
                _ => {}
            }
        }
        self.seen_people = humans.events.len();

        Ok(self.state_hash())
    }
}
