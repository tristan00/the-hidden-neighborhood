pub mod actions;
pub mod api;
pub mod awareness;
pub mod calls;
pub mod combat;
pub mod command;
pub mod crew;
pub mod dens;
pub mod diplomacy;
pub mod event;
pub mod features;
pub mod game;
pub mod indoors;
pub mod lead;
pub mod log;
pub mod ops;
pub mod pacing;
pub mod profile;
pub mod sabotage;
pub mod squad;
pub mod survival;
pub mod territory;
pub mod tricks;
pub mod tuning;

use std::ops::{Deref, DerefMut};

pub use crate::command::Command;
pub use crate::event::{Event, EventKind};
pub use crate::log::{ActionLog, LogError, Recorder};
pub use crate::survival::Rules;
pub use sim::{Body, EntityId, Gait, Hasher, Knack, Movers, Rng, SimConfig, SimError, StateHash, Stride, World, DT, MOTION_SUBSTEPS, TICKS_PER_SECOND};

use crate::awareness::step_awareness;
use crate::calls::{step_calls, CallKind};
use crate::crew::step_crew;
use crate::dens::step_dens;
use crate::ops::step_ops;
use crate::profile::Skill;
use crate::sabotage::step_sabotage;
use crate::squad::step_squads;
use crate::survival::{resolve_captures, step_survival};
use crate::tricks::{step_tricks, Interaction};
use crate::tuning::{tuning, Tuning};
use sim::humans::{NoiseSource, PeopleEvent, TownPlan};
use sim::map::MapData;
use sim::Sim;

macro_rules! named {
    ($name:ident { $($var:ident => $word:literal),+ $(,)? }) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
        pub enum $name { $($var),+ }
        impl $name {
            pub const ALL: &'static [$name] = &[$($name::$var),+];
            pub fn word(self) -> &'static str { match self { $($name::$var => $word),+ } }
            pub fn parse(s: &str) -> Option<$name> { $name::ALL.iter().copied().find(|v| v.word() == s) }
        }
    };
}
pub(crate) use named;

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

pub(crate) fn remove_animal(shared: &mut sim::Shared, crew: &mut crew::CrewState, squads: &mut squad::SquadsState, calls: &mut calls::CallsState, ops: &mut ops::OpsState, combat: &mut combat::CombatState, who: EntityId) {
    crew.animals.retain(|x| x.id != who);
    shared.bodies.remove(&who);
    shared.movers.drivers.remove(&who);
    squads.remove(who);
    calls.forget(who);
    ops.drop_part(who);
    combat.fights.retain(|f| f.who != who && f.foe != who);
}

pub struct Shared<'a> {
    pub sim: &'a mut sim::Shared,
    pub journal: &'a mut Vec<Event>,
}

impl Deref for Shared<'_> {
    type Target = sim::Shared;
    fn deref(&self) -> &sim::Shared { self.sim }
}

impl DerefMut for Shared<'_> {
    fn deref_mut(&mut self) -> &mut sim::Shared { self.sim }
}

#[derive(Clone, Debug, Default)]
pub struct Modules {
    pub survival: survival::SurvivalState,
    pub dens: dens::DensState,
    pub crew: crew::CrewState,
    pub calls: calls::CallsState,
    pub squads: squad::SquadsState,
    pub ops: ops::OpsState,
    pub sabotage: sabotage::SabotageState,
    pub tricks: tricks::TricksState,
    pub awareness: awareness::AwarenessState,
    pub combat: combat::CombatState,
    pub indoors: indoors::IndoorsState,
}

impl Modules {
    fn paced(&self, s: Stride, rules: &Rules) -> Stride {
        let load = self.squads.me.load_speed(squad::def_of(rules.species).carry_kg);
        Stride { gait: self.survival.effective_gait(s.gait, rules), ..s.scaled(self.survival.speed_factor(rules) * load) }
    }
}

#[derive(Clone)]
pub struct Play {
    sim: Sim,
    pub modules: Modules,
    journal: Vec<Event>,
    merged: usize,
    rules: Rules,
}

struct Orders {
    low: Vec<sim::Command>,
    gait: Option<Gait>,
    interact: bool,
    call: Option<Command>,
    action: Option<Command>,
}

const KNACKS: [(Interaction, Knack); 6] = [
    (Interaction::LiftLid, Knack::LiftLid),
    (Interaction::UnhookStrap, Knack::UnhookStrap),
    (Interaction::TipBin, Knack::TipBin),
    (Interaction::DigUnder, Knack::DigUnder),
    (Interaction::DigGrubs, Knack::DigUnder),
    (Interaction::FreezeStill, Knack::FreezeStill),
];
const LOAD_NOISE_EVERY: u64 = 20;

impl Play {
    pub fn new(config: SimConfig, map: MapData, plan: TownPlan) -> Result<Play, SimError> {
        let rules = Rules::new(Tuning::bundled(), config.species)?;
        let seed = config.seed;
        let mut sim = Sim::new(config, map, plan)?;
        let mut journal = Vec::new();
        let mut modules = Modules::default();
        {
            let (world, map) = sim.parts();
            let World { shared: sh, modules: sm } = world;
            let mut shared = Shared { sim: sh, journal: &mut journal };
            modules.crew = crew::CrewState::new(map, &sm.humans, seed, shared.species);
            modules.squads = squad::SquadsState::populate(map, seed, &mut shared, &mut modules.crew, &sm.humans.plan.grid);
            modules.calls = calls::CallsState::new(seed);
            modules.combat = combat::CombatState::new(seed);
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

    pub fn recruit_squad_mate(&mut self, species: &str, at: sim::map::Vec2) -> Result<EntityId, SimError> {
        let Play { sim, modules, journal, .. } = self;
        let (world, map) = sim.parts();
        let mut shared = Shared { sim: &mut world.shared, journal };
        let si = sim::species::species_db().species.iter().position(|d| d.id == species).ok_or_else(|| SimError::InvalidCommand(format!("unknown species '{species}'")))?;
        let squad = modules.squads.mine.unwrap_or_else(|| modules.squads.found(&shared, at, si));
        let id = modules.crew.spawn(&mut shared, map, si, at, Some(squad));
        modules.squads.squads[squad as usize].members.push(id);
        modules.calls.follow(id, shared.player, shared.tick, at);
        Ok(id)
    }

    pub fn stage_op(&mut self, template: usize, target: sim::map::Vec2) -> Result<u32, SimError> {
        let Play { sim, modules, journal, .. } = self;
        let mut shared = Shared { sim: &mut sim.world_mut().shared, journal };
        let squad = modules.squads.my_squad().ok_or_else(|| SimError::InvalidCommand("stage_op: the player has no squad".into()))?;
        let leader = shared.player;
        Ok(modules.ops.post(&mut shared, squad.id, template, target, squad.hq, leader, None))
    }

    pub fn evict(&mut self, household: usize) -> Result<(), String> {
        let Play { sim, modules: m, journal, .. } = self;
        let World { shared: sh, modules: sm } = sim.world_mut();
        let mut shared = Shared { sim: sh, journal };
        let Some(home) = m.sabotage.homes.get(household).filter(|h| h.is_resident()) else { return Err(format!("household {household} is not resident")) };
        for _ in 0..=home.tolerance / 6 {
            m.sabotage.apply(&mut shared, &mut sm.humans, &mut m.dens, sabotage::SabotageKind::AtticNest, household);
        }
        Ok(())
    }

    pub fn skip_hours(&mut self, hours: f32) {
        let World { shared: sh, modules: sm } = self.sim.world_mut();
        let ticks = (hours * sim::clock::TICKS_PER_HOUR as f32) as u32;
        let total = sh.clock.tick_of_day + ticks;
        sh.clock = sim::clock::Clock { day: sh.clock.day + total / sim::clock::TICKS_PER_DAY, tick_of_day: total % sim::clock::TICKS_PER_DAY };
        let elapsed_s = sm.humans.plan_s() as u32 + ticks / TICKS_PER_SECOND;
        sm.humans.settle(sh, elapsed_s);
        sm.humans.prev_player = sh.bodies.get(&sh.player).map(|b| b.pos);
    }

    pub fn rules(&self) -> &Rules { &self.rules }
    pub fn is_over(&self) -> bool { self.modules.survival.ended.is_some() }
    pub fn sim(&self) -> &Sim { &self.sim }
    pub fn world(&self) -> &World { self.sim.world() }
    pub fn world_mut_unlogged(&mut self) -> &mut World { self.sim.world_mut() }
    pub fn journal(&self) -> &[Event] { &self.journal }
    pub fn map(&self) -> &MapData { self.sim.map() }
    pub fn map_hash(&self) -> u64 { self.sim.map_hash() }
    pub fn plan_hash(&self) -> u64 { self.sim.plan_hash() }
    pub fn seed(&self) -> u64 { self.sim.seed() }
    pub fn tick(&self) -> u64 { self.sim.tick() }

    pub fn can_order(&self, who: EntityId) -> bool {
        let m = &self.modules;
        m.squads.can_order(&self.world().shared, &m.crew, &m.ops, who)
    }

    pub fn state_hash(&self) -> u64 {
        let mut h = Hasher::new();
        let m = &self.modules;
        hash_fields!(
            h, self.sim.state_hash(), self.journal.len(),
            m.survival, m.dens, m.crew, m.calls, m.squads, m.ops, m.sabotage, m.tricks, m.awareness, m.combat, m.indoors
        );
        h.finish()
    }

    pub fn check(&self, c: &Command) -> Result<(), SimError> {
        c.validate()?;
        let (m, w) = (&self.modules, self.sim.world());
        let sh = &w.shared;
        match *c {
            Command::Call { kind, who, x_dm, y_dm } => {
                let at = place(x_dm, y_dm);
                if kind.has_place() && !self.sim.map().in_bounds(at) {
                    return bad(format!("call {}: place ({:.1}, {:.1}) is outside the map", kind.word(), at.x, at.y));
                }
                match who.map(|w| m.calls.check(sh, &m.crew, self.can_order(w), w)) {
                    Some(Err(why)) => bad(why.note()),
                    _ => Ok(()),
                }
            }
            Command::Collect => m.indoors.check_take(sh, self.sim.map(), &m.squads).map(|_| ()).or_else(|_| m.squads.check_collect(sh, self.sim.map(), &m.survival, &self.rules)),
            Command::Deposit => m.squads.check_deposit(sh),
            Command::Join => m.squads.check_join(sh).map(|_| ()),
            Command::Leave => m.squads.check_leave().map(|_| ()),
            Command::TakeTask { id } => m.squads.check_take(sh, id),
            Command::DropTask => m.squads.check_drop().map(|_| ()),
            Command::JoinOp { id } => m.ops.check_join(sh, &m.squads, id).map(|_| ()),
            Command::LeadOp { id } => m.ops.check_lead(sh, &m.squads, id),
            Command::AssignRole { who, role } => m.ops.check_assign(sh, &m.crew, who, role),
            Command::StartOp => m.ops.check_start(sh),
            Command::Sabotage { kind, household } => m.sabotage.check(sh, &w.modules.humans, kind, household, m.indoors.in_kitchen(self.sim.map(), household)),
            Command::LeadInitiative { domain } => m.squads.check_lead_initiative(sh, &m.crew, domain),
            Command::Relinquish => m.squads.check_relinquish(sh).map(|_| ()),
            Command::LeadSquad => m.squads.check_lead_squad(sh, &m.crew),
            Command::PostTask { domain, x_dm, y_dm } => self.post_target(domain, x_dm, y_dm).map(|_| ()),
            Command::AssignTask { id, who } => m.squads.check_assign_task(sh, &m.crew, id, who),
            Command::CancelTask { id } => m.squads.check_cancel(sh, id),
            Command::PostOp { template, x_dm, y_dm } => m.ops.check_post(sh, &m.squads, self.map(), &w.modules.humans, &m.survival, template as usize, place(x_dm, y_dm)).map(|_| ()),
            Command::Delegate { who } => m.ops.check_delegate(sh, &m.crew, who),
            Command::Invite { squad } => m.ops.check_invite(sh, &m.squads, squad),
            Command::CancelOp { id } => m.ops.check_cancel(sh, &m.squads, id),
            Command::Allocate { who, domain } => m.squads.check_allocate(sh, &m.crew, who, domain),
            Command::Appoint { domain, who } => m.squads.check_appoint(sh, &m.crew, domain, who),
            Command::Quota { n, .. } => m.squads.check_quota(sh, n),
            Command::Feed { who } => m.squads.check_feed(sh, &m.crew, who),
            Command::Recruit { who } => m.squads.check_recruit(sh, &m.crew, who),
            Command::Attack { who, .. } => m.combat.check_attack(sh, &m.crew, who),
            Command::Gift => m.squads.check_gift(sh).map(|_| ()),
            Command::Propose { deal, squad } => m.squads.check_propose(sh, &m.crew, deal, squad),
            _ => Ok(()),
        }
    }

    fn post_target(&self, domain: profile::Domain, x_dm: i32, y_dm: i32) -> Result<(squad::TaskKind, sim::map::Vec2), SimError> {
        let (m, w) = (&self.modules, self.sim.world());
        let squad = m.squads.running(&w.shared, domain)?.id;
        let options = m.squads.options(self.sim.map(), &m.survival, &w.modules.humans, &m.sabotage, &m.crew, &w.shared, squad as usize, domain);
        m.squads.check_post(&w.shared, domain, place(x_dm, y_dm), &options)
    }

    pub fn stride(&self, s: Stride) -> sim::motion::Input {
        self.modules.paced(s, &self.rules).scaled(1.0).input(true)
    }

    pub fn step(&mut self, commands: &[Command]) -> Result<u64, SimError> {
        if self.is_over() {
            return Err(SimError::RunOver);
        }
        let mut o = self.orders(commands)?;
        let posted = match o.action {
            Some(Command::PostTask { domain, x_dm, y_dm }) => Some(self.post_target(domain, x_dm, y_dm)?),
            _ => None,
        };
        let Play { sim, modules: m, journal, rules, merged } = self;
        let carry_kg = squad::def_of(rules.species).carry_kg;
        let captures = m.survival.captures;
        let tick_before = sim.tick();
        let seen_people;
        let started_job;
        let chattered = o.low.iter().any(|c| matches!(c, sim::Command::Chatter));
        {
            let (world, map) = sim.parts();
            let World { shared: sh, modules: sm } = world;
            let humans = &mut sm.humans;
            let mut shared = Shared { sim: sh, journal: &mut *journal };
            let player = shared.player;
            let at = shared.bodies[&player].pos;
            if let Some(g) = o.gait {
                let g = m.survival.effective_gait(g, rules);
                for c in &mut o.low {
                    if let sim::Command::Steer { strides, .. } = c {
                        *strides = strides.map(|s| m.paced(s, rules));
                    }
                }
                o.gait = Some(g);
                let load = m.squads.me.load(carry_kg);
                if load > 0.0 && shared.tick.is_multiple_of(LOAD_NOISE_EVERY) {
                    let _ = humans.emit_noise(at, (1.0 + 3.0 * load) * m.squads.me.noise_factor(), NoiseSource::Player);
                }
            }
            let done = "validated before the tick";
            match o.action {
                Some(Command::Collect) if m.indoors.check_take(&shared, map, &m.squads).is_ok() => m.indoors.take(&mut shared, map, &mut m.squads, humans).expect(done),
                Some(Command::Collect) => m.squads.collect(&mut shared, map, &mut m.survival, rules, humans).expect(done),
                Some(Command::Deposit) => m.squads.deposit(&mut shared, &mut m.crew).expect(done),
                Some(Command::Join) => m.squads.join(&mut shared).expect(done),
                Some(Command::Leave) => m.squads.leave(&mut shared).expect(done),
                Some(Command::TakeTask { id }) => m.squads.take(&mut shared, id).expect(done),
                Some(Command::DropTask) => m.squads.drop_task(&mut shared).expect(done),
                Some(Command::JoinOp { id }) => m.ops.join(&mut shared, &m.squads, id).expect(done),
                Some(Command::LeadOp { id }) => m.ops.lead(&mut shared, &m.squads, id).expect(done),
                Some(Command::AssignRole { who, role }) => m.ops.assign(&mut shared, &m.crew, who, role).expect(done),
                Some(Command::Sabotage { kind, household }) => {
                    let in_kitchen = m.indoors.in_kitchen(map, household);
                    m.sabotage.sabotage(&mut shared, humans, &mut m.dens, kind, household, in_kitchen).expect(done);
                    let radius = sabotage::SabotageState::noise_m(kind) * (1.0 - 0.5 * m.squads.me.skill(Skill::Sabotage));
                    let _ = humans.emit_noise_by(at, radius, NoiseSource::Player, Some(player));
                    m.squads.sabotaged(&mut shared, &mut m.crew, kind, household);
                    if kind.indoor() {
                        m.indoors.disturb(household, tuning().indoors.ransack_stir);
                    }
                }
                Some(Command::LeadInitiative { domain }) => m.squads.lead_initiative(&mut shared, &m.crew, domain).expect(done),
                Some(Command::Relinquish) => m.squads.relinquish(&mut shared, &m.crew).expect(done),
                Some(Command::LeadSquad) => m.squads.lead_squad(&mut shared, &m.crew).expect(done),
                Some(Command::PostTask { .. }) => {
                    let ((kind, at), squad) = (posted.expect(done), m.squads.mine.expect(done));
                    m.squads.add_task(&mut shared, squad, kind, at, player);
                }
                Some(Command::AssignTask { id, who }) => m.squads.start_job(&mut shared, map, &mut m.crew, id, who),
                Some(Command::CancelTask { id }) => m.squads.cancel(&mut shared, id).expect(done),
                Some(Command::PostOp { template, x_dm, y_dm }) => m.ops.post_led(&mut shared, &m.squads, map, humans, &m.survival, template as usize, place(x_dm, y_dm)).expect(done),
                Some(Command::Delegate { who }) => m.ops.delegate(&mut shared, &m.crew, who).expect(done),
                Some(Command::Invite { squad }) => m.ops.invite(&mut shared, &m.squads, squad).expect(done),
                Some(Command::Allocate { who, domain }) => m.squads.allocate(&mut shared, &m.crew, who, domain).expect(done),
                Some(Command::Appoint { domain, who }) => m.squads.appoint(&mut shared, &m.crew, domain, who).expect(done),
                Some(Command::Quota { domain, n }) => m.squads.quota(&mut shared, domain, n).expect(done),
                Some(Command::Feed { who }) => m.squads.feed(&mut shared, &mut m.crew, who).expect(done),
                Some(Command::Recruit { who }) => m.squads.recruit(&mut shared, &mut m.crew, who).expect(done),
                Some(Command::Gift) => m.squads.give(&mut shared, &mut m.crew).expect(done),
                Some(Command::Propose { deal, squad }) => m.squads.propose(&mut shared, &mut m.crew, &mut m.ops, deal, squad).expect(done),
                _ => {}
            }
            if o.interact {
                match actions::interact_plan(map, rules, humans, &shared, &m.survival, &m.squads) {
                    Some(actions::InteractPlan::Squad) => { m.squads.eat(&mut shared, &mut m.survival, rules); }
                    _ => m.survival.interact(&mut shared, map, rules, humans),
                }
            }
            if let Some(Command::Call { kind, who, x_dm, y_dm }) = o.call {
                let mates: Vec<EntityId> = m.crew.animals.iter().map(|a| a.id).filter(|id| m.squads.can_order(&shared, &m.crew, &m.ops, *id)).collect();
                m.calls.call(&mut shared, map, &m.crew, m.squads.mine, &|who| mates.contains(&who), kind, who, (x_dm, y_dm));
            }
            let hq = m.squads.den_quality(&shared);
            step_survival(&mut m.survival, &mut shared, map, rules, humans, &m.dens, hq, o.gait);
            let knacks: std::collections::BTreeSet<Knack> = KNACKS.iter().filter(|(i, _)| m.tricks.can(*i)).map(|(_, k)| *k).collect();
            humans.knacks.insert(player, knacks);
            step_crew(&mut m.crew, &mut shared, map, humans, &|who| m.calls.has_order(who) || m.squads.has_job(who) || m.combat.fighting(who) || m.ops.at_post(who));
            step_calls(&mut m.calls, &mut shared, map, &mut m.crew, humans);
            {
                let busy: Vec<EntityId> = m.crew.animals.iter().map(|a| a.id).filter(|id| m.calls.has_order(*id) || m.ops.is_busy(*id) || m.combat.fighting(*id)).collect();
                let mut cx = squad::Cx { shared: &mut shared, map, crew: &mut m.crew, humans, survival: &mut m.survival, sabotage: &mut m.sabotage, dens: &mut m.dens, ops: &mut m.ops, rules };
                step_squads(&mut m.squads, &mut cx, &|who| busy.contains(&who));
            }
            {
                let mut cx = ops::Ctx { shared: &mut shared, map, crew: &mut m.crew, calls: &mut m.calls, humans, squads: &mut m.squads, sabotage: &mut m.sabotage, dens: &mut m.dens };
                match o.action {
                    Some(Command::StartOp) => m.ops.start(&mut cx).expect(done),
                    Some(Command::CancelOp { id }) => m.ops.cancel(&mut cx, id).expect(done),
                    _ => {}
                }
                if matches!(o.call, Some(Command::Call { kind: CallKind::EscapeRoute, .. })) {
                    m.ops.call_off(&mut cx);
                }
                step_ops(&mut m.ops, &mut cx);
            }
            {
                let mut cx = combat::Cx { shared: &mut shared, map, crew: &mut m.crew, calls: &mut m.calls, humans, squads: &mut m.squads, survival: &mut m.survival, ops: &mut m.ops, rules, sneaking: o.gait == Some(Gait::Sneak) };
                if let Some(Command::Attack { strike, who }) = o.action {
                    m.combat.attack(&mut cx, strike, who).expect(done);
                }
                combat::step_combat(&mut m.combat, &mut cx);
            }
            for (household, stage) in step_sabotage(&mut m.sabotage, &mut shared) {
                sabotage::rewild(&humans.households[household], stage, &mut m.survival, &mut m.squads, &mut m.awareness);
            }
            step_tricks(&mut m.tricks, &mut shared, map, &m.crew, humans);
            if step_awareness(&mut m.awareness, &mut shared, humans, &mut m.crew, &mut m.squads.me, m.survival.sheltered()) {
                survival::capture_player(&mut m.survival, &mut shared, map, rules, humans, survival::CaptureCause::PestControl);
            }
            if m.squads.mine.is_some() && m.squads.ways.is_none() {
                let rooms = |h: &sim::humans::Household| shared.movers.drivers.get(&player).map_or(Vec::new(), |d| sim::motion::indoors::rooms_within(&shared.movers.world, d.traits(), h.building));
                m.squads.ways = Some(humans.households.iter().map(|h| rooms(h).into_iter().map(|r| r as u16).collect()).collect());
            }
            if indoors::step_indoors(&mut m.indoors, &mut shared, map, humans, &mut m.squads, &mut m.crew, &mut m.awareness, o.gait) {
                m.indoors.chase = None;
                m.squads.caught_indoors(&mut shared);
                survival::capture_player(&mut m.survival, &mut shared, map, rules, humans, survival::CaptureCause::Human);
            }
            seen_people = humans.events.len();
            started_job = o.low.iter().find_map(|c| match *c {
                sim::Command::Job { thing, kind } if humans.check_job(&shared, player, thing, kind).is_ok() => Some(kind),
                _ => None,
            });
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
        if let Some(kind) = started_job {
            shared.journal.push(Event { tick: tick_before, kind: EventKind::JobStarted { kind } });
        }
        if chattered {
            shared.journal.push(Event { tick: tick_before, kind: EventKind::Chattered });
        }
        let hq = m.squads.den_quality(&shared);
        for e in &fresh {
            if let sim::EventKind::DaySkipped { from_day, ticks, .. } = e.kind {
                m.survival.sleep(&mut shared, map, rules, humans, &m.dens, hq, ticks, from_day);
            }
        }
        for &(t, ref e) in &humans.events[seen_people..] {
            match *e {
                PeopleEvent::JobDone { animal, thing, food, .. } if animal == player => m.survival.on_thing_eaten(&mut shared, rules, humans, thing, food),
                PeopleEvent::AteSeed { animal, thing, .. } if animal == player => m.survival.on_thing_eaten(&mut shared, rules, humans, thing, 0.02),
                PeopleEvent::Nibbled { animal, thing, .. } if animal == player => m.survival.on_thing_eaten(&mut shared, rules, humans, thing, 0.04),
                PeopleEvent::Knocked { animal, thing } if animal == player => shared.journal.push(Event { tick: t, kind: EventKind::Knocked { thing } }),
                _ => {}
            }
        }
        resolve_captures(&mut m.survival, &mut shared, map, rules, humans);
        if m.survival.captures > captures {
            m.squads.me.cargo = None;
        }
        step_dens(&mut m.dens, &mut shared, map, rules, humans);
        Ok(self.state_hash())
    }

    fn orders(&self, commands: &[Command]) -> Result<Orders, SimError> {
        let mut o = Orders { low: Vec::new(), gait: None, interact: false, call: None, action: None };
        let twice = |what: &str| bad(format!("more than one {what} in a tick"));
        for c in commands {
            self.check(c)?;
            if let Some(low) = c.to_sim() {
                if let sim::Command::Steer { strides, manual } = low {
                    o.gait = strides.iter().find(|s| s.moves() || !manual).map(|s| s.gait);
                }
                o.low.push(low);
            } else if *c == Command::Interact {
                if std::mem::replace(&mut o.interact, true) { return twice("Interact"); }
            } else if matches!(c, Command::Call { .. }) {
                if o.call.replace(*c).is_some() { return twice("Call"); }
            } else if o.action.replace(*c).is_some() {
                return twice("squad action");
            }
        }
        Ok(o)
    }
}

fn place(x_dm: i32, y_dm: i32) -> sim::map::Vec2 {
    sim::map::Vec2::new(x_dm as f32 / 10.0, y_dm as f32 / 10.0)
}
