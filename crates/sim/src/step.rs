//! `Sim`: the fixed 20 Hz schedule.

use crate::calls::step_calls;
use crate::core::command::{Command, Gait, AXIS_MAX};
use crate::core::{Event, EventKind, SimError};
use crate::crew::step_crew;
use crate::dens::step_dens;
use crate::humans::step_humans;
use crate::loot::step_loot;
use crate::schemes::{step_schemes, Ctx};
use crate::humans::TownPlan;
use crate::map::MapData;
use crate::motion::Input;
use crate::sabotage::step_sabotage;
use crate::species::Species;
use crate::survival::{resolve_captures, step_survival, Rules, SurvivalState};
use crate::tuning::Tuning;
use crate::tricks::step_tricks;
use crate::world::{Shared, World};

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
    plan_hash: u64,
    seed: u64,
    rules: Rules,
}

impl Sim {
    /// Build a sim of `map` and its people (`plan`, phase 2 of the map generation) with the bundled tuning
    /// (`assets/data/tuning.ron`). The clock starts at the plan's start time. Errors with `InvalidMap` if the map
    /// does not validate or the player cannot stand at its spawn.
    pub fn new(config: SimConfig, map: MapData, plan: TownPlan) -> Result<Sim, SimError> {
        Sim::with_tuning(config, map, plan, Tuning::bundled())
    }

    /// Like `new` with explicit tuning (tests, balance experiments). Logs do not record tuning: replay uses
    /// the bundled one, so only use this for runs you do not need to replay.
    pub fn with_tuning(config: SimConfig, mut map: MapData, plan: TownPlan, tuning: Tuning) -> Result<Sim, SimError> {
        map.validate()?;
        // The sim owns its map from here on and never edits it: index it so point tests stay cheap.
        map.build_index();
        let rules = Rules::new(tuning, config.species)?;
        let map_hash = map.content_hash();
        let plan_hash = crate::humans::plan_hash(&plan);
        let clock = crate::clock::Clock::at_seconds(plan.calendar.start_s);
        let mut world = World::new(config.seed, config.species, &map, clock).map_err(SimError::InvalidMap)?;
        world.modules.humans = crate::humans::HumansState::populate(&map, plan, &mut world.shared);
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
        // The first hour starts hungry and thirsty (`crates/sim/README.md`).
        let pacing = crate::pacing::Pacing::bundled();
        world.modules.survival.hunger = pacing.start_hunger;
        world.modules.survival.thirst = pacing.start_thirst;
        Ok(Sim { world, map, map_hash, plan_hash, seed: config.seed, rules })
    }

    /// Stage a squad mate (a dev level's stage, set up before the run; not a command, so not in the action log):
    /// a `species` adult at `at`, met, trusting you completely, following you.
    pub fn recruit_squad_mate(&mut self, species: &str, name: &str, at: crate::map::Vec2) -> Result<crate::EntityId, SimError> {
        let World { shared, modules } = &mut self.world;
        let id = modules.crew.recruit(shared, species, name, at).map_err(SimError::InvalidCommand)?;
        modules.calls.follow(id, shared.player, shared.tick, at);
        Ok(id)
    }

    /// Survival rules and tuning in force (read-only, for the client's UI).
    pub fn rules(&self) -> &Rules {
        &self.rules
    }

    /// Whether the run has ended (death or end of season).
    pub fn is_over(&self) -> bool {
        self.world.modules.survival.ended.is_some()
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
    /// Hash of the people's plan the sim was built with (a replay must be given the same plan).
    pub fn plan_hash(&self) -> u64 {
        self.plan_hash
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
        let (mv, skip, interact, share, promise, call, scheme_cmds, acts) = self.validate_commands(commands)?;
        let Sim { world, map, rules, .. } = self;
        let World { shared, modules } = world;

        // Fixed schedule. Order is part of the determinism contract.
        if skip {
            let before = shared.clock.clone();
            let from_day = shared.clock.day;
            let n = shared.clock.skip_to_active(shared.species.active_hours());
            let _ = before;
            let elapsed = modules.humans.plan_s() as u32 + n / crate::TICKS_PER_SECOND;
            modules.humans.settle(shared, elapsed);
            shared.journal.push(Event {
                tick: shared.tick,
                kind: EventKind::DaySkipped { from_day, to_day: shared.clock.day, ticks: n },
            });
            // Sleep: heals in a den, risky outside one; may end in capture or death (journaled).
            modules.survival.sleep(shared, map, rules, &mut modules.humans, &modules.dens, n, from_day);
        }
        let jump = acts.iter().any(|c| matches!(c, Command::Jump));
        let gait_used = mv.map(|(x, y, g)| {
            let g = modules.survival.effective_gait(g, rules);
            let factor = modules.survival.speed_factor(rules);
            steer_player(shared, x, y, g, factor, jump);
            g
        });
        if mv.is_none() && jump {
            steer_player(shared, 0, 0, Gait::Walk, 1.0, true);
        }
        let player = shared.player;
        for c in &acts {
            match *c {
                Command::Eat { thing } => {
                    if modules.humans.eat(shared, player, thing) {
                        modules.survival.eat_seeds(rules);
                    }
                }
                Command::StopEating => modules.humans.stop_eating(player),
                Command::Job { thing, kind } => {
                    let tricks = &modules.tricks;
                    modules.humans.start_job_knowing(shared, player, thing, kind, &|i| tricks.can(i));
                }
                Command::Knock { thing } => {
                    let tricks = &modules.tricks;
                    modules.humans.knock_knowing(shared, player, thing, &|i| tricks.can(i));
                }
                Command::Chatter => {
                    let at = shared.bodies[&player].pos;
                    let _ = modules.humans.emit_noise_by(at, crate::humans::CHATTER_NOISE_M, crate::humans::NoiseSource::Player, Some(player));
                }
                _ => {}
            }
        }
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
                    let at = shared.bodies[&shared.player].pos;
                    let player = shared.player;
                    let _ = modules.humans.emit_noise_by(at, crate::sabotage::SabotageState::noise_m(kind), crate::humans::NoiseSource::Player, Some(player));
                }
                Command::Takeover => modules.sabotage.start_takeover(shared).expect("validated before the tick"),
                _ => {}
            }
        }
        step_survival(&mut modules.survival, shared, map, rules, &modules.dens, gait_used);
        let seen = modules.humans.events.len();
        modules.humans.player_freezes = modules.tricks.can(crate::tricks::Interaction::FreezeStill);
        step_humans(&mut modules.humans, shared, map);
        let player = shared.player;
        for (_, e) in &modules.humans.events[seen..] {
            if let crate::humans::PeopleEvent::JobDone { animal, food, .. } = e {
                if *animal == player && *food > 0.0 {
                    modules.survival.hunger = (modules.survival.hunger - food).max(0.0);
                }
            }
        }
        resolve_captures(&mut modules.survival, shared, map, rules, &mut modules.humans);
        step_dens(&mut modules.dens, shared, map, rules, &mut modules.humans);
        step_crew(&mut modules.crew, shared, map, &modules.humans, &modules.calls);
        step_calls(&mut modules.calls, shared, map, &mut modules.crew, &mut modules.humans);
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
        // Everything that moves under its own power moves now, by the same rules.
        let Shared { movers, bodies, .. } = &mut *shared;
        movers.step(bodies);
        shared.clock.advance();
        shared.tick += 1;
        modules.survival.check_season(shared, rules);
        Ok(self.world.state_hash())
    }

    #[allow(clippy::type_complexity)]
    fn validate_commands(
        &self,
        commands: &[Command],
    ) -> Result<(Option<(i16, i16, Gait)>, bool, bool, bool, bool, Option<CallArgs>, Vec<Command>, Vec<Command>), SimError> {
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
        let mut acts: Vec<Command> = Vec::new();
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
                Command::Jump | Command::Eat { .. } | Command::StopEating | Command::Knock { .. } | Command::Chatter | Command::Job { .. } => {
                    if acts.iter().any(|a| std::mem::discriminant(a) == std::mem::discriminant(c)) {
                        return Err(SimError::InvalidCommand(format!("more than one {c:?} in a tick")));
                    }
                    if let Command::Eat { thing } | Command::Knock { thing } | Command::Job { thing, .. } = *c {
                        if thing as usize >= self.world.modules.humans.plan.things.len() {
                            return Err(SimError::InvalidCommand(format!("no thing {thing}")));
                        }
                    }
                    acts.push(*c);
                }
            }
        }
        Ok((mv, skip, interact, share, promise, call, scheme_cmds, acts))
    }
}

/// The player's keys, as the body's controller takes them: the move axes (permille), the gait, the ailments' speed
/// factor and a jump.
fn steer_player(shared: &mut Shared, x: i16, y: i16, gait: Gait, factor: f32, jump: bool) {
    let (fx, fy) = (x as f32 / AXIS_MAX as f32, y as f32 / AXIS_MAX as f32);
    let len = (fx * fx + fy * fy).sqrt();
    let k = if len > 1.0 { factor / len } else { factor };
    let input = Input { dir: crate::map::Vec2::new(fx * k, fy * k), run: gait == Gait::Run, sneak: gait == Gait::Sneak, jump };
    shared.movers.steer(shared.player, input);
}
