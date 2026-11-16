//! `Sim`: the fixed 20 Hz schedule.

use crate::calls::step_calls;
use crate::core::command::{Command, Gait, AXIS_MAX};
use crate::core::{Event, EventKind, SimError, DT};
use crate::crew::step_crew;
use crate::dens::step_dens;
use crate::humans::step_humans;
use crate::loot::step_loot;
use crate::schemes::{step_schemes, Ctx};
use crate::map::{MapData, Vec2};
use crate::sabotage::step_sabotage;
use crate::species::Species;
use crate::survival::{resolve_captures, step_survival, Rules, SurvivalState};
use crate::tuning::Tuning;
use crate::tricks::step_tricks;
use crate::world::World;

#[derive(Clone, Debug)]
pub struct SimConfig {
    pub seed: u64,
    pub species: Species,
}

type CallArgs = (crate::calls::CallKind, Option<crate::EntityId>, i32, i32, bool);

pub struct Sim {
    world: World,
    map: MapData,
    map_hash: u64,
    seed: u64,
    rules: Rules,
}

impl Sim {
    /// Build a sim with the bundled tuning (`assets/data/tuning.ron`). Errors with `InvalidMap` if the map
    /// does not validate.
    pub fn new(config: SimConfig, map: MapData) -> Result<Sim, SimError> {
        Sim::with_tuning(config, map, Tuning::bundled())
    }

    /// Like `new` with explicit tuning (tests, balance experiments). Logs do not record tuning: replay uses
    /// the bundled one, so only use this for runs you do not need to replay.
    pub fn with_tuning(config: SimConfig, mut map: MapData, tuning: Tuning) -> Result<Sim, SimError> {
        map.validate()?;
        // The sim owns its map from here on and never edits it: index it so point tests stay cheap.
        map.build_index();
        let rules = Rules::new(tuning, config.species)?;
        let map_hash = map.content_hash();
        let mut world = World::new(config.seed, config.species, map.spawn);
        world.modules.humans = crate::humans::HumansState::populate(&map, &mut world.shared);
        world.modules.crew = crate::crew::CrewState::populate(&map, config.seed, &mut world.shared);
        world.modules.calls = crate::calls::CallsState::new(config.seed);
        world.modules.loot = crate::loot::LootState::new(config.seed);
        world.modules.sabotage = crate::sabotage::SabotageState::populate(&world.modules.humans);
        world.modules.survival = SurvivalState::with_sources(
            &map,
            &world.modules.humans,
            &rules,
            &mut world.shared.rng,
            world.shared.clock.day,
        );
        // The first hour starts hungry and thirsty (docs/pacing.md).
        let pacing = crate::pacing::Pacing::bundled();
        world.modules.survival.hunger = pacing.start_hunger;
        world.modules.survival.thirst = pacing.start_thirst;
        Ok(Sim { world, map, map_hash, seed: config.seed, rules })
    }

    /// Survival rules and tuning in force (read-only, for the client's UI).
    pub fn rules(&self) -> &Rules {
        &self.rules
    }

    /// Whether the run has ended (death or end of season).
    pub fn is_over(&self) -> bool {
        self.world.modules.survival.ended.is_some()
    }

    #[cfg(test)]
    pub(crate) fn world_mut(&mut self) -> &mut World {
        &mut self.world
    }

    /// Mutable access to the world for tests and tooling that stage situations. Changes made through it are 
    /// not commands: a Recorder does not see them and a replay will not reproduce them.
    #[doc(hidden)]
    pub fn world_mut_unlogged(&mut self) -> &mut World {
        &mut self.world
    }

    pub fn world(&self) -> &World {
        &self.world
    }
    pub fn map(&self) -> &MapData {
        &self.map
    }
    pub fn map_hash(&self) -> u64 {
        self.map_hash
    }
    pub fn seed(&self) -> u64 {
        self.seed
    }
    pub fn tick(&self) -> u64 {
        self.world.shared.tick
    }
    /// Hash of the complete current state.
    pub fn state_hash(&self) -> u64 {
        self.world.state_hash()
    }

    /// Advance exactly one tick (1/20 s) applying this tick's commands.
    ///
    /// Rules: at most one each of `Move`, `SkipToActive`, `Interact`, `Share` and `Promise` per tick; all commands are validated
    /// before anything changes, so on `Err` the sim is untouched. `SkipToActive` is applied
    /// first, then movement, then `Interact`. Errors with `RunOver` once the run has ended. Returns the state
    /// hash after the tick.
    pub fn step(&mut self, commands: &[Command]) -> Result<u64, SimError> {
        let (mv, skip, interact, share, promise, call, scheme_cmds) = self.validate_commands(commands)?;
        let Sim { world, map, rules, .. } = self;
        let World { shared, modules } = world;

        // Fixed schedule. Order is part of the determinism contract.
        if skip {
            let before = shared.clock.clone();
            let from_day = shared.clock.day;
            let n = shared.clock.skip_to_active(shared.species.active_hours());
            let now = shared.clock.clone();
            modules.humans.settle(shared, &now, Some((&before, n)));
            shared.journal.push(Event {
                tick: shared.tick,
                kind: EventKind::DaySkipped { from_day, to_day: shared.clock.day, ticks: n },
            });
            // Sleep: heals in a den, risky outside one; may end in capture or death (journaled).
            modules.survival.sleep(shared, map, rules, &mut modules.humans, &modules.dens, n, from_day);
        }
        let gait_used = mv.map(|(x, y, g)| {
            let g = modules.survival.effective_gait(g, rules);
            let factor = modules.survival.speed_factor(rules);
            move_player(shared, map, x, y, g, factor);
            g
        });
        if interact {
            modules.survival.interact(shared, map, rules, &mut modules.humans);
        }
        if share {
            modules.crew.share(shared);
        }
        if promise {
            modules.crew.promise(shared);
        }
        if let Some((kind, who, x_dm, y_dm, relay)) = call {
            modules.calls.call(shared, map, &modules.crew, kind, who, (x_dm, y_dm), relay);
        }
        for c in &scheme_cmds {
            match *c {
                Command::AssignRole { who, role } => {
                    // Validated against the crew: an error here leaves the sim untouched only if it is the
                    // first mutation, so check before applying anything else (see `validate_commands`).
                    modules.schemes.assign_role(&modules.crew, who, role).expect("validated before the tick");
                }
                Command::Pitch { template, target_x_dm, target_y_dm, escape_x_dm, escape_y_dm, signal } => {
                    let mut cx = Ctx {
                        shared: &mut *shared,
                        map,
                        crew: &mut modules.crew,
                        calls: &mut modules.calls,
                        humans: &mut modules.humans,
                        loot: &mut modules.loot,
                    };
                    modules
                        .schemes
                        .pitch(&mut cx, template, (target_x_dm, target_y_dm), (escape_x_dm, escape_y_dm), signal)
                        .expect("validated before the tick");
                }
                Command::SplitLoot { mode } => modules.loot.split(shared, &mut modules.crew, mode),
                Command::Sabotage { kind, household } => {
                    modules
                        .sabotage
                        .sabotage(shared, &mut modules.humans, &mut modules.dens, kind, household)
                        .expect("validated before the tick");
                }
                Command::Takeover => modules.sabotage.start_takeover(shared).expect("validated before the tick"),
                _ => {}
            }
        }
        step_survival(&mut modules.survival, shared, map, rules, &modules.dens, gait_used);
        step_humans(&mut modules.humans, shared, map);
        resolve_captures(&mut modules.survival, shared, map, rules, &mut modules.humans);
        step_dens(&mut modules.dens, shared, map, rules, &mut modules.humans);
        step_crew(&mut modules.crew, shared, map, &modules.humans, &modules.calls);
        step_calls(&mut modules.calls, shared, map, &mut modules.crew, &modules.humans);
        {
            let mut cx = Ctx {
                shared: &mut *shared,
                map,
                crew: &mut modules.crew,
                calls: &mut modules.calls,
                humans: &mut modules.humans,
                loot: &mut modules.loot,
            };
            step_schemes(&mut modules.schemes, &mut cx);
        }
        step_loot(&mut modules.loot, shared, &mut modules.crew, &mut modules.calls, &modules.schemes);
        if step_sabotage(&mut modules.sabotage, shared, map, &mut modules.humans, &mut modules.dens, &modules.crew) {
            modules.survival.end_takeover(shared);
        }
        step_tricks(&mut modules.tricks, shared, map, &modules.crew);
        shared.clock.advance();
        shared.tick += 1;
        modules.survival.check_season(shared, rules);
        Ok(self.world.state_hash())
    }

    #[allow(clippy::type_complexity)]
    fn validate_commands(
        &self,
        commands: &[Command],
    ) -> Result<(Option<(i16, i16, Gait)>, bool, bool, bool, bool, Option<CallArgs>, Vec<Command>), SimError> {
        if self.world.modules.survival.ended.is_some() {
            return Err(SimError::RunOver);
        }
        let mut mv = None;
        let mut skip = false;
        let mut interact = false;
        let mut share = false;
        let mut promise = false;
        let mut call = None;
        let mut scheme_cmds = Vec::new();
        let mut pitched = false;
        let mut split = false;
        let mut sabotaged = false;
        let mut takeover = false;
        for c in commands {
            c.validate()?;
            match *c {
                Command::Move { x, y, gait } => {
                    if mv.replace((x, y, gait)).is_some() {
                        return Err(SimError::InvalidCommand("more than one Move in a tick".into()));
                    }
                }
                Command::SkipToActive => {
                    if skip {
                        return Err(SimError::InvalidCommand(
                            "more than one SkipToActive in a tick".into(),
                        ));
                    }
                    let sh = &self.world.shared;
                    if sh.clock.is_active(sh.species.active_hours()) {
                        return Err(SimError::NotInactive);
                    }
                    skip = true;
                }
                Command::Interact => {
                    if interact {
                        return Err(SimError::InvalidCommand("more than one Interact in a tick".into()));
                    }
                    interact = true;
                }
                Command::Share => {
                    if share {
                        return Err(SimError::InvalidCommand("more than one Share in a tick".into()));
                    }
                    share = true;
                }
                Command::Call { kind, who, x_dm, y_dm, relay } => {
                    if kind.has_place() {
                        let (x, y) = (x_dm as f32 / 10.0, y_dm as f32 / 10.0);
                        if x < 0.0 || y < 0.0 || x > self.map.width || y > self.map.height {
                            return Err(SimError::InvalidCommand(format!(
                                "call {}: place ({x:.1}, {y:.1}) is outside the map",
                                kind.word()
                            )));
                        }
                    }
                    if call.replace((kind, who, x_dm, y_dm, relay)).is_some() {
                        return Err(SimError::InvalidCommand("more than one Call in a tick".into()));
                    }
                }
                Command::AssignRole { who, .. } => {
                    let crew = &self.world.modules.crew;
                    match crew.animal(who) {
                        Some(a) if a.met => scheme_cmds.push(*c),
                        Some(a) => return Err(SimError::InvalidCommand(format!("role: {} has not been met", a.name))),
                        None => return Err(SimError::InvalidCommand(format!("role: no crew animal {}", who.0))),
                    }
                }
                Command::Pitch { template, target_x_dm, target_y_dm, escape_x_dm, escape_y_dm, .. } => {
                    if pitched {
                        return Err(SimError::InvalidCommand("more than one Pitch in a tick".into()));
                    }
                    pitched = true;
                    if template as usize >= crate::schemes::templates().len() {
                        return Err(SimError::InvalidCommand(format!("pitch: no scheme template {template}")));
                    }
                    for (x, y) in [(target_x_dm, target_y_dm), (escape_x_dm, escape_y_dm)] {
                        if x as f32 / 10.0 > self.map.width || y as f32 / 10.0 > self.map.height {
                            return Err(SimError::InvalidCommand("pitch: place is outside the map".into()));
                        }
                    }
                    scheme_cmds.push(*c);
                }
                Command::SplitLoot { .. } => {
                    if split {
                        return Err(SimError::InvalidCommand("more than one SplitLoot in a tick".into()));
                    }
                    split = true;
                    scheme_cmds.push(*c);
                }
                Command::Sabotage { kind, household } => {
                    if sabotaged {
                        return Err(SimError::InvalidCommand("more than one Sabotage in a tick".into()));
                    }
                    sabotaged = true;
                    self.world.modules.sabotage.check(&self.world.shared, &self.world.modules.humans, kind, household)?;
                    scheme_cmds.push(*c);
                }
                Command::Takeover => {
                    if takeover {
                        return Err(SimError::InvalidCommand("more than one Takeover in a tick".into()));
                    }
                    takeover = true;
                    self.world.modules.sabotage.check_takeover()?;
                    scheme_cmds.push(*c);
                }
                Command::Promise => {
                    if promise {
                        return Err(SimError::InvalidCommand("more than one Promise in a tick".into()));
                    }
                    promise = true;
                }
            }
        }
        Ok((mv, skip, interact, share, promise, call, scheme_cmds))
    }
}

fn move_player(shared: &mut crate::world::Shared, map: &MapData, x: i16, y: i16, gait: Gait, factor: f32) {
    if x == 0 && y == 0 {
        return;
    }
    let (fx, fy) = (x as f32 / AXIS_MAX as f32, y as f32 / AXIS_MAX as f32);
    let len = (fx * fx + fy * fy).sqrt();
    let (dx, dy) = if len > 1.0 { (fx / len, fy / len) } else { (fx, fy) };
    let step = shared.species.speed(gait) * factor * DT;
    let body = shared.bodies.get_mut(&shared.player).expect("player body exists");
    let from = body.pos;
    let full = Vec2::new(from.x + dx * step, from.y + dy * step);
    // Slide along obstacles: try the full move, then each axis alone.
    let to = [full, Vec2::new(full.x, from.y), Vec2::new(from.x, full.y)]
        .into_iter()
        .find(|p| !map.is_blocked(*p));
    if let Some(p) = to {
        body.pos = p;
    }
    // Heading follows the input even when blocked, so the animal turns to face a wall.
    if len > 0.0 {
        body.heading = Vec2::new(fx / len, fy / len);
    }
}
