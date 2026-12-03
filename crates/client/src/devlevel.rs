
pub mod script;
pub mod view;

use std::process::ExitCode;

use mechanics::calls::{CallKind, Errand};
use sim::humans::{PeopleEvent, Reaction};
use sim::map::{MapData, Vec2};
use sim::species::Species;
use sim::{EntityId, Gait, SimConfig, Stride, AXIS_MAX, MOTION_SUBSTEPS as SUB};
use mechanics::game::{Game, GameSpec, Nav};
use mechanics::{Command, Play};

use crate::drive::{Driver, Input, TICK};
use crate::Settings;
use script::DevScript;

const SPECIES: &str = "grey_squirrel";

#[derive(Clone, Debug)]
pub struct Stage {
    pub gardener: Option<u32>,
    pub chair: Option<u32>,
    pub pots: Vec<(u32, &'static str)>,
    pub start: Vec2,
}

#[derive(bevy::prelude::Resource)]
pub struct DevWorld {
    pub game: Game,
    pub stage: Option<Stage>,
    pub mate: Option<EntityId>,
    pub script: Option<DevScript>,
    pub pending: Vec<Command>,
    pub playing: bool,
    pub resting: bool,
    sub: u32,
    strides: [Stride; SUB as usize],
    led: Option<Input>,
    pub clock: f32,
    pub log: Vec<String>,
    fresh: usize,
    seen_events: usize,
    seen_journal: usize,
    pub show_sight: bool,
}

fn dist(a: Vec2, b: Vec2) -> f32 {
    (a.x - b.x).hypot(a.y - b.y)
}

pub fn stride_of(i: &Input) -> Stride {
    let m = i.dir.x.hypot(i.dir.y);
    let gait = if i.sneak {
        Gait::Sneak
    } else if i.run {
        Gait::Run
    } else {
        Gait::Walk
    };
    let k = AXIS_MAX as f32 / m.max(1.0);
    Stride { x: (i.dir.x * k).round() as i16, y: (i.dir.y * k).round() as i16, gait, jump: i.jump, hold: !i.cut }
}

pub fn not_playing(w: Option<bevy::prelude::Res<DevWorld>>) -> bool {
    !w.is_some_and(|w| w.playing)
}

impl DevWorld {
    pub fn new(game: Game, stage: Option<Stage>, mate: Option<EntityId>, script: Option<DevScript>) -> DevWorld {
        DevWorld { game, stage, mate, script, pending: Vec::new(), playing: false, resting: false, sub: 0, strides: [Stride::going(0, 0, Gait::Walk); SUB as usize], led: None, clock: 0.0, log: Vec::new(), fresh: 0, seen_events: 0, seen_journal: 0, show_sight: false }
    }

    pub fn sim(&self) -> &Play {
        self.game.play()
    }

    pub fn player(&self) -> EntityId {
        self.sim().world().shared.player
    }

    pub fn player_driver(&self) -> &sim::motion::Driver {
        &self.sim().world().shared.movers.drivers[&self.player()]
    }

    pub fn pos_of(&self, id: EntityId) -> Vec2 {
        self.sim().world().shared.bodies.get(&id).map_or(Vec2::new(0.0, 0.0), |b| b.pos)
    }

    pub fn on_restore(&mut self) {
        self.pending.clear();
        self.sub = 0;
        self.led = None;
        self.seen_events = self.sim().world().modules.humans.events.len();
        self.seen_journal = self.sim().journal().len();
    }

    pub fn tick(&mut self, d: &mut Driver, typed: Input) -> (u32, u32) {
        if self.playing && (self.resting || self.game.frozen()) {
            return (0, 0);
        }
        self.clock += TICK;
        let (k, sub) = (self.sub, self.sub as usize);
        if k == 0 {
            if let (Some(s), Some(stage), Some(mate)) = (self.script.as_mut().filter(|s| !s.finished()), &self.stage, self.mate) {
                let (i, cmds) = s.step(self.game.play(), stage, mate, TICK * SUB as f32);
                self.led = Some(i);
                self.pending.extend(cmds);
            }
        }
        let typed = self.led.map_or(typed, |i| Input { jump: i.jump && k == 0, ..i });
        self.strides[sub] = stride_of(&typed);
        self.sub = (k + 1) % SUB;
        if self.game.is_active() {
            let own = self.game.play().stride(self.strides[sub]);
            let run = d.gait == Gait::Run;
            let k = 1.0 / d.traits().gait_ms(run, d.gait == Gait::Sneak).max(0.1);
            let along = Input { dir: Vec2::new(d.vel.x * k, d.vel.y * k), run, sneak: d.gait == Gait::Sneak, ..Input::default() };
            d.tick(if self.going() && !self.strides[sub].moves() { along } else { own }, TICK);
        }
        if self.sub != 0 {
            return (1, 0);
        }
        self.step_sim();
        d.0 = self.player_driver().clone();
        (1, SUB)
    }

    fn going(&self) -> bool {
        self.game.nav() == Nav::Moving
    }

    pub fn step_sim(&mut self) {
        self.led = None;
        let mut cmds = std::mem::take(&mut self.pending);
        let strides = self.strides;
        let me = self.player_driver();
        let afoot = me.body.on_ground() && me.windup.is_none() || self.going();
        if !afoot || strides.iter().any(|s| s.moves() || s.jump) {
            cmds.push(Command::Steer { strides });
        }
        let mut now = Vec::new();
        for c in cmds {
            if now.iter().any(|x: &Command| std::mem::discriminant(x) == std::mem::discriminant(&c)) {
                self.pending.push(c);
            } else {
                now.push(c);
            }
        }
        if let Err(e) = self.game.tick_with(&now) {
            self.log.push(format!("refused: {e}"));
        }
        script::drain(self);
        self.journal_lines();
    }

    fn journal_lines(&mut self) {
        let label = self.clock_label();
        let all = &self.sim().world().modules.humans.events;
        let events: Vec<(u64, PeopleEvent)> = all[self.seen_events.min(all.len())..].to_vec();
        self.seen_events = all.len();
        for (tick, e) in events {
            if let Some(line) = self.describe(&e) {
                self.log.push(format!("[{:7.2}s {label}] {line}", tick as f32 / 20.0));
            }
        }
        let journal = &self.sim().journal();
        let mut lines = Vec::new();
        for e in &journal[self.seen_journal.min(journal.len())..] {
            match &e.kind {
                mechanics::EventKind::CallReceived { who, kind, outcome, .. } if Some(*who) == self.mate => lines.push(format!("squad mate {} the call to {}", if *outcome == mechanics::calls::CallOutcome::Heeded { "heeded" } else { "slept through" }, kind.name())),
                mechanics::EventKind::CallDone { who, kind, .. } if Some(*who) == self.mate => lines.push(format!("squad mate is done ({}) and comes back", kind.name())),
                mechanics::EventKind::CallDropped { who, kind, why } if Some(*who) == self.mate => lines.push(format!("squad mate gave up '{}': {why:?}", kind.name())),
                mechanics::EventKind::LookoutAlarm { who, distance_m, .. } if Some(*who) == self.mate => lines.push(format!("squad mate on watch: someone {distance_m:.0} m away!")),
                mechanics::EventKind::DefenceAdded { household, defence, .. } => lines.push(format!("household {household} put up {}", defence.label())),
                mechanics::EventKind::CallFailed { why } => lines.push(format!("call failed: {}", why.note())),
                mechanics::EventKind::CallMade { kind, recipients, .. } => lines.push(format!("call made: {} ({recipients} will hear it)", kind.name())),
                mechanics::EventKind::Captured { cause, days, .. } => lines.push(format!("CAPTURED ({cause:?}): woke {days} days later in a bin")),
                _ => {}
            }
        }
        self.seen_journal = journal.len();
        for l in lines {
            self.log.push(format!("[{:7.2}s {label}] {l}", self.clock));
        }
    }

    pub fn take_new_lines(&mut self) -> Vec<String> {
        let out = self.log[self.fresh..].to_vec();
        self.fresh = self.log.len();
        out
    }

    pub fn clock_label(&self) -> String {
        let h = &self.sim().world().modules.humans;
        let s = h.plan.calendar.start_s + h.plan_s() as u32;
        let day = s / 86_400;
        let wd = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"][(h.plan.calendar.weekday_after(day) - 1) as usize];
        let t = s % 86_400;
        format!("{wd} {:02}:{:02}:{:02}, {}", t / 3600, t / 60 % 60, t % 60, h.plan.calendar.season.name())
    }

    fn animal_name(&self, a: EntityId) -> &'static str {
        if a == self.player() {
            "the player"
        } else if Some(a) == self.mate {
            "the squad mate"
        } else {
            "an animal"
        }
    }

    pub fn describe(&self, e: &PeopleEvent) -> Option<String> {
        let h = &self.sim().world().modules.humans;
        let who = |id: &EntityId| h.name_of(*id);
        let thing = |t: u32| h.plan.things.get(t as usize).map_or("thing", |x| x.kind.name());
        Some(match e {
            PeopleEvent::ActStarted { who: w, what, why, .. } if !why.is_empty() => format!("{}: {what} ({why})", who(w)),
            PeopleEvent::ActStarted { .. } => return None,
            PeopleEvent::Heard { who: w, radius_m, .. } => format!("{} heard something ({radius_m:.0} m noise)", who(w)),
            PeopleEvent::Smelled { who: w, animal } => format!("{} smells {}", who(w), self.animal_name(*animal)),
            PeopleEvent::Noticed { who: w, animal } => format!("{} noticed {}", who(w), self.animal_name(*animal)),
            PeopleEvent::Spotted { who: w, animal } => format!("{} SPOTTED {}", who(w), self.animal_name(*animal)),
            PeopleEvent::Investigating { who: w, .. } => format!("{} goes to look", who(w)),
            PeopleEvent::ChaseStarted { who: w, animal } => format!("{} chases {}", who(w), self.animal_name(*animal)),
            PeopleEvent::ChaseEnded { who: w, why, .. } => format!("{} gives up the chase ({why:?})", who(w)),
            PeopleEvent::Caught { who: w, animal } => format!("{} CAUGHT {}", who(w), self.animal_name(*animal)),
            PeopleEvent::Shooing { who: w, .. } => format!("{} shoos it off", who(w)),
            PeopleEvent::Barked { .. } | PeopleEvent::Hissed { .. } => return None,
            PeopleEvent::BackToRoutine { who: w } => format!("{} goes back to what they were doing", who(w)),
            PeopleEvent::AteSeed { .. } => return None,
            PeopleEvent::Nibbled { animal, thing: t } => format!("{} nibbles the plant in the {}", self.animal_name(*animal), thing(*t)),
            PeopleEvent::Emptied { animal, thing: t } => format!("{} ate every seed in {} #{t}", self.animal_name(*animal), thing(*t)),
            PeopleEvent::Knocked { animal, thing: t } => format!("{} knocked over the {}", self.animal_name(*animal), thing(*t)),
            PeopleEvent::Refused { why, .. } => format!("can't: {why}"),
            PeopleEvent::JobDone { animal, thing: t, kind, food } => format!("{} finished: {} the {} (food {food:.2})", self.animal_name(*animal), kind.name(), thing(*t)),
            PeopleEvent::FoundMess { who: w, thing: t } => format!("{} found the mess at the {}", who(w), thing(*t)),
            PeopleEvent::LightTripped { household } => format!("a motion light came on at household {household}"),
            PeopleEvent::TrapSprung { household, animal } => format!("a TRAP in household {household}'s garden caught {}", self.animal_name(*animal)),
            PeopleEvent::GarageOpened { door } => format!("garage door {door} open"),
            PeopleEvent::GarageClosed { door } => format!("garage door {door} shut"),
            PeopleEvent::CarLeft { car } => format!("car {car} drove off"),
            PeopleEvent::CarParked { car } => format!("car {car} parked"),
        })
    }

    pub fn reachable_thing(&self, p: Vec2) -> Option<u32> {
        self.sim().world().modules.humans.things_in_reach(p).first().copied()
    }

    pub fn decoy_call(&self, map: &MapData, player: Vec2) -> Option<Command> {
        let h = &self.sim().world().modules.humans;
        let sh = &self.sim().world().shared;
        let r = (0..h.humans.len()).filter(|&r| h.humans[r].presence == sim::humans::Presence::Outside).min_by(|&a, &b| dist(self.pos_of(h.humans[a].id), player).total_cmp(&dist(self.pos_of(h.humans[b].id), player)))?;
        let (eye, _, look) = h.eye(sh, r);
        let mate = self.mate?;
        let lure = script::lure_point(map, self.sim(), eye, look, player, self.pos_of(mate))?;
        Some(call(CallKind::Send(Errand::Decoy), mate, lure))
    }

    pub fn finished(&self) -> bool {
        self.script.as_ref().is_some_and(|s| s.finished())
    }
}

pub fn call(kind: CallKind, who: EntityId, at: Vec2) -> Command {
    Command::Call { kind, who: Some(who), x_dm: (at.x * 10.0).round() as i32, y_dm: (at.y * 10.0).round() as i32 }
}

pub struct Built {
    pub map: MapData,
    pub world: DevWorld,
    pub player: Driver,
    pub report: Vec<String>,
}

pub fn build(settings: &Settings) -> Result<Built, String> {
    build_with(&place::Pipeline::default(), settings)
}

pub fn build_with(pipe: &place::Pipeline, settings: &Settings) -> Result<Built, String> {
    let (lat, lon) = match &settings.place {
        Some(place::PlaceSpec::LatLon { lat, lon }) => (*lat, *lon),
        Some(other) => return Err(format!("--dev-level needs --place latlon:LAT,LON (got {other:?})")),
        None => match settings.bbox {
            Some(b) => {
                let (la, lo, _, _) = area_describer::bbox_square(b);
                (la, lo)
            }
            None => return Err("--dev-level needs a place: --place latlon:LAT,LON".into()),
        },
    };
    let size = if settings.size_given { settings.size as f64 } else { 300.0 };
    let t0 = std::time::Instant::now();
    let spec = place::PlanSpec { when: settings.when.clone().unwrap_or_else(|| "2026-05-16T14:00".into()), residents: settings.residents_cap, stage: "garden".into(), days: 7 };
    let (mut map, g) = pipe.level(&place::PlaceSpec::LatLon { lat, lon }, size, settings.seed, &spec)?;
    let mut report = vec![format!("level ({:.1} s): {:.0} m square at {lat:.5},{lon:.5}: {} buildings, {} lots, {} yard objects", t0.elapsed().as_secs_f64(), size, map.buildings.len(), map.lots.len(), map.yard_objects.len())];
    report.extend(g.report.iter().map(|l| format!("  {l}")));
    let chair = g.chair.ok_or("phase 2 made no garden chair")?;
    let (c, f) = (g.plan.things[chair as usize].pos, g.plan.things[chair as usize].facing);
    let start = settings.at.map(|(x, y)| Vec2::new(x, y)).unwrap_or_else(|| script::approach_start(&g.plan.grid, c, f));
    let stage = Stage { gardener: g.gardener, chair: g.chair, pots: g.pots.clone(), start };
    map.spawn = start;
    let species = Species::Squirrel;
    let mut sim = Play::new(SimConfig { seed: settings.seed, species }, map.clone(), g.plan.clone()).map_err(|e| e.to_string())?;
    let side = Vec2::new(-f.y, f.x);
    let mate_at = [0.9_f32, -0.9, 1.6, -1.6].iter().map(|k| Vec2::new(start.x + side.x * k, start.y + side.y * k)).find(|p| g.plan.grid.walkable(*p)).unwrap_or(start);
    let mate = sim.recruit_squad_mate(SPECIES, mate_at).map_err(|e| e.to_string())?;
    let script = match settings.script.as_deref() {
        Some(name) => Some(DevScript::build(name, &map, &sim, &stage)?),
        None => None,
    };
    let people = &sim.world().modules.humans;
    report.push(format!("people: {} in {} households, {} pets, {} cars; player starts at {:.1},{:.1}; squad mate at {:.1},{:.1}; gardener's chair at {:.1},{:.1}", people.humans.len(), people.households.len(), people.pets.len(), people.cars.len(), start.x, start.y, mate_at.x, mate_at.y, c.x, c.y));
    let player = Driver(sim.world().shared.movers.drivers[&sim.world().shared.player].clone());
    let spec = GameSpec { place: place::PlaceSpec::LatLon { lat, lon }, size_m: size, seed: settings.seed, species, residents: settings.residents_cap };
    let world = DevWorld::new(Game::of(spec, sim)?, Some(stage), Some(mate), script);
    Ok(Built { map, world, player, report })
}

pub fn run(mut settings: Settings) -> ExitCode {
    if settings.dev_level.as_deref() != Some("garden") {
        eprintln!("urban_life: --dev-level: the only dev level is 'garden'");
        return ExitCode::FAILURE;
    }
    let built = match build(&settings) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("urban_life: dev level: {e}");
            return ExitCode::FAILURE;
        }
    };
    for l in &built.report {
        println!("dev: {l}");
    }
    if settings.headless {
        return run_headless(built, settings.quit_after.unwrap_or(240.0));
    }
    let stage = built.world.stage.clone().expect("the dev level has a stage");
    let s = stage.start;
    settings.at = Some((s.x, s.y));
    let h = &built.world.sim().world().modules.humans;
    let c = stage.chair.map(|c| h.plan.things[c as usize].pos).unwrap_or(s);
    settings.heading = (90.0_f32 - (c.y - s.y).atan2(c.x - s.x).to_degrees()).rem_euclid(360.0);
    settings.hour = Some(built.world.sim().world().shared.clock.hour_f32());
    let Built { mut map, world, player, .. } = built;
    let prepared = crate::sandbox::prepare_map(&mut map, &settings);
    let bw = crate::sandbox::BuiltWorld { settings: settings.clone(), map, prepared, town: None, course: None, driver: Some(player), dev: Some(world), fog: None, api: None };
    crate::sandbox::run_app(settings, Some(bw))
}

pub fn run_headless(mut b: Built, max_s: f32) -> ExitCode {
    let t0 = std::time::Instant::now();
    let mut steps = 0u64;
    let trace = std::env::var_os("DEV_TRACE").is_some();
    while b.world.clock < max_s {
        b.world.tick(&mut b.player, Input::default());
        steps += 1;
        if trace && steps.is_multiple_of(15) {
            let w = &b.world;
            let mate = w.mate.expect("the dev level has a squad mate");
            let h = &w.sim().world().modules.humans;
            let d = w.player_driver();
            let mut line = format!("trace {:6.2}s player {:.1},{:.1} z{:.2}", w.clock, d.pos().x, d.pos().y, d.body.pos.z);
            let m = w.pos_of(mate);
            let order = w.sim().modules.calls.order_of(mate).map(|o| format!("{} ({})", o.kind.name(), o.status()));
            let mz = w.sim().world().shared.bodies.get(&mate).map_or(0.0, |b| b.z);
            line.push_str(&format!(" | mate {:.1},{:.1} z{mz:.2} {order:?}", m.x, m.y));
            for p in &h.humans {
                if p.presence == sim::humans::Presence::Outside {
                    let at = w.pos_of(p.id);
                    let tag = match &p.life.reaction { Reaction::Routine => "routine", Reaction::Look { .. } => "look", Reaction::Investigate { .. } => "investigate", Reaction::Chase { .. } => "chase", Reaction::Shoo { .. } => "shoo", Reaction::Return { .. } => "return" };
                    line.push_str(&format!(" | {} {:.1},{:.1} {tag} aw {:.2}/{:.2}", h.name_of(p.id), at.x, at.y, p.mind.awareness_of(w.player()), p.mind.awareness_of(mate)));
                }
            }
            println!("{line}");
        }
        for l in b.world.take_new_lines() {
            println!("dev: {l}");
        }
        if b.world.finished() {
            break;
        }
    }
    let h = &b.world.sim().world().modules.humans;
    println!("dev: {:.1} s of the neighbourhood in {:.1} s of computing ({steps} ticks); {} people, {} pets; route replans after blocked movement: {}", b.world.clock, t0.elapsed().as_secs_f64(), h.humans.len(), h.pets.len(), h.route_replans);
    verdict(&b.world)
}

pub fn verdict(w: &DevWorld) -> ExitCode {
    match &w.script {
        Some(s) => {
            let v = s.verdict(w);
            for l in &v.lines {
                println!("dev: verdict: {l}");
            }
            println!("dev: RESULT {} {}", s.name, if v.pass { "PASS" } else { "FAIL" });
            if v.pass {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(2)
            }
        }
        None => ExitCode::SUCCESS,
    }
}
