use crate::core::command::{Command, Gait, AXIS_MAX};
use crate::core::{Event, EventKind, SimError};
use crate::humans::{step_humans, TownPlan};
use crate::map::MapData;
use crate::motion::Input;
use crate::species::Species;
use crate::world::{Shared, World};

#[derive(Clone, Debug)]
pub struct SimConfig {
    pub seed: u64,
    pub species: Species,
}

#[derive(Clone)]
pub struct Sim {
    world: World,
    map: MapData,
    map_hash: u64,
    plan_hash: u64,
    seed: u64,
}

impl Sim {
    pub fn new(config: SimConfig, mut map: MapData, plan: TownPlan) -> Result<Sim, SimError> {
        map.validate()?;
        map.build_index();
        let map_hash = map.content_hash();
        let plan_hash = crate::humans::plan_hash(&plan);
        let clock = crate::clock::Clock::at_seconds(plan.calendar.start_s);
        let mut world = World::new(config.seed, config.species, &map, clock).map_err(SimError::InvalidMap)?;
        world.modules.humans = crate::humans::HumansState::populate(&map, plan, &mut world.shared);
        Ok(Sim { world, map, map_hash, plan_hash, seed: config.seed })
    }

    pub fn world(&self) -> &World {
        &self.world
    }
    pub fn world_mut(&mut self) -> &mut World {
        &mut self.world
    }
    pub fn map(&self) -> &MapData {
        &self.map
    }
    pub fn parts(&mut self) -> (&mut World, &MapData) {
        (&mut self.world, &self.map)
    }
    pub fn map_hash(&self) -> u64 {
        self.map_hash
    }
    pub fn plan_hash(&self) -> u64 {
        self.plan_hash
    }
    pub fn seed(&self) -> u64 {
        self.seed
    }
    pub fn tick(&self) -> u64 {
        self.world.shared.tick
    }
    pub fn state_hash(&self) -> u64 {
        self.world.state_hash()
    }

    pub fn step(&mut self, commands: &[Command]) -> Result<u64, SimError> {
        let (mv, skip, acts) = self.validate_commands(commands)?;
        let Sim { world, map, .. } = self;
        let World { shared, modules } = world;
        if skip {
            let from_day = shared.clock.day;
            let n = shared.clock.skip_to_active(shared.species.active_hours());
            let elapsed = modules.humans.plan_s() as u32 + n / crate::TICKS_PER_SECOND;
            modules.humans.settle(shared, elapsed);
            shared.journal.push(Event { tick: shared.tick, kind: EventKind::DaySkipped { from_day, to_day: shared.clock.day, ticks: n } });
        }
        let jump = acts.iter().any(|c| matches!(c, Command::Jump));
        if let Some((x, y, g)) = mv {
            steer_player(shared, x, y, g, jump);
        } else if jump {
            steer_player(shared, 0, 0, Gait::Walk, true);
        }
        let player = shared.player;
        for c in &acts {
            match *c {
                Command::Eat { thing } => {
                    if modules.humans.eat(shared, player, thing) {
                        shared.journal.push(Event { tick: shared.tick, kind: EventKind::EatStarted { who: player, thing } });
                    }
                }
                Command::StopEating => modules.humans.stop_eating(player),
                Command::Job { thing, kind } => {
                    modules.humans.start_job(shared, player, thing, kind);
                }
                Command::Knock { thing } => {
                    modules.humans.knock(shared, player, thing);
                }
                Command::Chatter => {
                    let at = shared.bodies[&player].pos;
                    let _ = modules.humans.emit_noise_by(at, crate::humans::CHATTER_NOISE_M, crate::humans::NoiseSource::Player, Some(player));
                }
                _ => {}
            }
        }
        step_humans(&mut modules.humans, shared, map);
        let Shared { movers, bodies, .. } = &mut *shared;
        movers.step(bodies);
        shared.clock.advance();
        shared.tick += 1;
        Ok(self.world.state_hash())
    }

    #[allow(clippy::type_complexity)]
    fn validate_commands(&self, commands: &[Command]) -> Result<(Option<(i16, i16, Gait)>, bool, Vec<Command>), SimError> {
        let mut mv = None;
        let mut skip = false;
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
                        return Err(SimError::InvalidCommand("more than one SkipToActive in a tick".into()));
                    }
                    let sh = &self.world.shared;
                    if sh.clock.is_active(sh.species.active_hours()) {
                        return Err(SimError::NotInactive);
                    }
                    skip = true;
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
        Ok((mv, skip, acts))
    }
}

fn steer_player(shared: &mut Shared, x: i16, y: i16, gait: Gait, jump: bool) {
    let (fx, fy) = (x as f32 / AXIS_MAX as f32, y as f32 / AXIS_MAX as f32);
    let len = (fx * fx + fy * fy).sqrt();
    let k = if len > 1.0 { 1.0 / len } else { 1.0 };
    let input = Input { dir: crate::map::Vec2::new(fx * k, fy * k), run: gait == Gait::Run, sneak: gait == Gait::Sneak, jump };
    shared.movers.steer(shared.player, input);
}
