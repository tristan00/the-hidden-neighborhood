//! `Sim`: the fixed 20 Hz schedule.

use crate::calls::step_calls;
use crate::core::command::{Command, Gait, AXIS_MAX};
use crate::core::{Event, EventKind, SimError, DT};
use crate::crew::step_crew;
use crate::dens::step_dens;
use crate::humans::step_humans;
use crate::loot::step_loot;
use crate::map::{MapData, Vec2};
use crate::sabotage::step_sabotage;
use crate::schemes::step_schemes;
use crate::species::Species;
use crate::survival::step_survival;
use crate::tricks::step_tricks;
use crate::world::World;

#[derive(Clone, Debug)]
pub struct SimConfig {
    pub seed: u64,
    pub species: Species,
}

pub struct Sim {
    world: World,
    map: MapData,
    map_hash: u64,
    seed: u64,
}

impl Sim {
    /// Build a sim. Errors with `InvalidMap` if the map does not validate.
    pub fn new(config: SimConfig, map: MapData) -> Result<Sim, SimError> {
        map.validate()?;
        let map_hash = map.content_hash();
        let mut world = World::new(config.seed, config.species, map.spawn);
        world.modules.humans = crate::humans::HumansState::populate(&map, &mut world.shared);
        Ok(Sim { world, map, map_hash, seed: config.seed })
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
    /// Rules: at most one `Move` and one `SkipToActive` per tick; all commands are validated
    /// before anything changes, so on `Err` the sim is untouched. `SkipToActive` is applied
    /// first. Returns the state hash after the tick.
    pub fn step(&mut self, commands: &[Command]) -> Result<u64, SimError> {
        let (mv, skip) = self.validate_commands(commands)?;
        let Sim { world, map, .. } = self;
        let World { shared, modules } = world;

        // Fixed schedule. Order is part of the determinism contract.
        if skip {
            let before = shared.clock.clone();
            let from_day = shared.clock.day;
            let n = shared.clock.skip_to_active(shared.species.active_hours());
            modules.survival.on_skip(n);
            let now = shared.clock.clone();
            modules.humans.settle(shared, &now, Some((&before, n)));
            shared.journal.push(Event {
                tick: shared.tick,
                kind: EventKind::DaySkipped { from_day, to_day: shared.clock.day, ticks: n },
            });
        }
        let gait_used = mv.map(|(x, y, g)| {
            let g = modules.survival.effective_gait(g);
            move_player(shared, map, x, y, g);
            g
        });
        step_survival(&mut modules.survival, shared, gait_used);
        step_humans(&mut modules.humans, shared, map);
        step_dens(&mut modules.dens, shared, map);
        step_crew(&mut modules.crew, shared, map);
        step_calls(&mut modules.calls, shared, map);
        step_schemes(&mut modules.schemes, shared, map);
        step_loot(&mut modules.loot, shared, map);
        step_sabotage(&mut modules.sabotage, shared, map);
        step_tricks(&mut modules.tricks, shared, map);
        shared.clock.advance();
        shared.tick += 1;
        Ok(self.world.state_hash())
    }

    #[allow(clippy::type_complexity)]
    fn validate_commands(
        &self,
        commands: &[Command],
    ) -> Result<(Option<(i16, i16, Gait)>, bool), SimError> {
        let mut mv = None;
        let mut skip = false;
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
            }
        }
        Ok((mv, skip))
    }
}

fn move_player(shared: &mut crate::world::Shared, map: &MapData, x: i16, y: i16, gait: Gait) {
    if x == 0 && y == 0 {
        return;
    }
    let (fx, fy) = (x as f32 / AXIS_MAX as f32, y as f32 / AXIS_MAX as f32);
    let len = (fx * fx + fy * fy).sqrt();
    let (dx, dy) = if len > 1.0 { (fx / len, fy / len) } else { (fx, fy) };
    let step = shared.species.speed(gait) * DT;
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
