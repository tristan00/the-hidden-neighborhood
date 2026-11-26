//! Dev levels: the sandbox with a neighbourhood's people in it, built for one location by both phases of the map
//! generation, for developing a mechanic against a requirement (see `crates/mapgen/README.md`).
//!
//! `urban_life --dev-level garden --place latlon:LAT,LON [--when "2026-05-16 14:00"] [--residents N]
//! [--script sneak-behind|eat-front|decoy] [--cam first|third] [--headless]`
//!
//! * Phase 1 describes the neighbourhood and makes its map (`place::at`), phase 2 plans its people (`mapgen::gamify`):
//!   a household in every home, their things, cars, garages, pets and weeks. The `garden` level asks phase 2 for its
//!   stage: at the start time the gardener sits in the garden chair among seeded pots.
//! * Everything runs in the one simulation (`sim::Sim`): the player's animal, the squad mate (a crew animal recruited
//!   for the stage, trusting the player completely), every person and pet, all on the same bodies and rules. The
//!   client only feeds it the keys (or the script) at 20 Hz of real time and draws what it says.
//! * Keys on top of the sandbox's: T eat from the pot or bed in reach (again to stop), K knock it over, Z send the
//!   squad mate to draw off the nearest person, X call it back, B show what the people see.
//! * `--script NAME` plays a requirement's run and exits 0 when it is met, 2 when not. With `--headless` it runs
//!   without a window as fast as it can (the clock still counts real seconds per tick: nothing is scaled).

pub mod script;
pub mod view;

use std::process::ExitCode;

use sim::calls::{CallKind, Errand};
use sim::humans::{PeopleEvent, Reaction};
use sim::map::{MapData, Vec2};
use sim::species::Species;
use sim::{Command, EntityId, Gait, Sim, SimConfig};

use crate::drive::{Driver, Input, TICK};
use crate::Settings;
use script::DevScript;

/// Controller ticks (60 Hz) per sim tick (20 Hz).
const SUB: u32 = 3;
const SPECIES: &str = "grey_squirrel";

/// What the level knows about its stage (from phase 2).
#[derive(Clone, Debug)]
pub struct Stage {
    pub gardener: Option<u32>,
    pub chair: Option<u32>,
    pub pots: Vec<(u32, &'static str)>,
    /// Where the player starts: out of sight behind the gardener.
    pub start: Vec2,
}

/// The sim, the stage and the script, stepped at 20 Hz from the client's 60 Hz ticks.
#[derive(bevy::prelude::Resource)]
pub struct DevWorld {
    pub sim: Sim,
    pub stage: Stage,
    /// The squad mate (a crew animal).
    pub mate: EntityId,
    pub script: Option<DevScript>,
    /// Commands from the keys, sent with the next sim tick.
    pub pending: Vec<Command>,
    sub: u32,
    /// The input the last controller tick asked for, and whether a jump was asked for since the last sim tick.
    held: Input,
    jumped: bool,
    /// Seconds of real time since the start.
    pub clock: f32,
    pub log: Vec<String>,
    fresh: usize,
    seen_events: usize,
    seen_journal: usize,
    /// Show what people see (B).
    pub show_sight: bool,
}

fn dist(a: Vec2, b: Vec2) -> f32 {
    (a.x - b.x).hypot(a.y - b.y)
}

/// A controller input as the sim's `Move` command (permille axes and a gait).
pub fn move_of(i: &Input) -> Option<Command> {
    let m = i.dir.x.hypot(i.dir.y);
    if m < 1e-3 {
        return None;
    }
    let gait = if i.sneak {
        Gait::Sneak
    } else if i.run {
        Gait::Run
    } else {
        Gait::Walk
    };
    let k = 1000.0 / m.max(1.0);
    Some(Command::Move { x: (i.dir.x * k).round().clamp(-1000.0, 1000.0) as i16, y: (i.dir.y * k).round().clamp(-1000.0, 1000.0) as i16, gait })
}

impl DevWorld {
    pub fn new(sim: Sim, stage: Stage, mate: EntityId, script: Option<DevScript>) -> DevWorld {
        DevWorld { sim, stage, mate, script, pending: Vec::new(), sub: 0, held: Input::default(), jumped: false, clock: 0.0, log: Vec::new(), fresh: 0, seen_events: 0, seen_journal: 0, show_sight: false }
    }

    pub fn player(&self) -> EntityId {
        self.sim.world().shared.player
    }

    /// The player's body (the sim's).
    pub fn player_driver(&self) -> &sim::motion::Driver {
        &self.sim.world().shared.movers.drivers[&self.player()]
    }

    pub fn pos_of(&self, id: EntityId) -> Vec2 {
        self.sim.world().shared.bodies.get(&id).map_or(Vec2::new(0.0, 0.0), |b| b.pos)
    }

    /// One controller tick (1/60 s): remember what was asked; every third, step the sim (the script, when one runs,
    /// decides the input then) and show the player's body as the sim moved it.
    pub fn tick(&mut self, d: &mut Driver, typed: Input) {
        self.clock += TICK;
        self.held = typed;
        self.jumped |= typed.jump;
        self.sub += 1;
        if self.sub < SUB {
            return;
        }
        self.sub = 0;
        self.step_sim();
        d.0 = self.player_driver().clone();
    }

    /// One sim tick (1/20 s).
    pub fn step_sim(&mut self) {
        let mut input = Input { jump: std::mem::take(&mut self.jumped), ..self.held };
        if let Some(s) = self.script.as_mut() {
            if !s.finished() {
                let (i, cmds) = s.step(&self.sim, &self.stage, self.mate, TICK * SUB as f32);
                input = i;
                self.pending.extend(cmds);
            }
        }
        let mut cmds = std::mem::take(&mut self.pending);
        if let Some(m) = move_of(&input) {
            cmds.push(m);
        }
        if input.jump {
            cmds.push(Command::Jump);
        }
        // One of each kind per tick: the first asked wins, the rest wait a tick.
        let mut now = Vec::new();
        for c in cmds {
            if now.iter().any(|x: &Command| std::mem::discriminant(x) == std::mem::discriminant(&c)) {
                self.pending.push(c);
            } else {
                now.push(c);
            }
        }
        if let Err(e) = self.sim.step(&now) {
            self.log.push(format!("refused: {e}"));
        }
        script::drain(self);
        self.journal_lines();
    }

    fn journal_lines(&mut self) {
        let label = self.clock_label();
        let events: Vec<(u64, PeopleEvent)> = self.sim.world().modules.humans.events[self.seen_events..].to_vec();
        self.seen_events += events.len();
        for (tick, e) in events {
            if let Some(line) = self.describe(&e) {
                self.log.push(format!("[{:7.2}s {label}] {line}", tick as f32 / 20.0));
            }
        }
        let journal = &self.sim.world().shared.journal;
        let mut lines = Vec::new();
        for e in &journal[self.seen_journal..] {
            match &e.kind {
                sim::EventKind::CallReceived { who, kind, outcome, .. } if *who == self.mate => lines.push(format!("squad mate {} the call to {}", outcome.name(), kind.name())),
                sim::EventKind::CallDone { who, kind, .. } if *who == self.mate => lines.push(format!("squad mate is done ({}) and comes back", kind.name())),
                sim::EventKind::CallDropped { who, kind, why } if *who == self.mate => lines.push(format!("squad mate gave up '{}': {why:?}", kind.name())),
                sim::EventKind::LookoutAlarm { who, distance_m, .. } if *who == self.mate => lines.push(format!("squad mate on watch: someone {distance_m:.0} m away!")),
                sim::EventKind::DefenceAdded { household, defence, .. } => lines.push(format!("household {household} put up {}", defence.label())),
                sim::EventKind::CallFailed { why } => lines.push(format!("call failed: {}", why.note())),
                sim::EventKind::CallMade { kind, recipients, .. } => lines.push(format!("call made: {} ({recipients} will hear it)", kind.name())),
                sim::EventKind::Captured { cause, days, .. } => lines.push(format!("CAPTURED ({cause:?}): woke {days} days later in a bin")),
                _ => {}
            }
        }
        self.seen_journal = journal.len();
        for l in lines {
            self.log.push(format!("[{:7.2}s {label}] {l}", self.clock));
        }
    }

    /// Log lines written since the last call.
    pub fn take_new_lines(&mut self) -> Vec<String> {
        let out = self.log[self.fresh..].to_vec();
        self.fresh = self.log.len();
        out
    }

    /// "Sat 14:05:30, spring".
    pub fn clock_label(&self) -> String {
        let h = &self.sim.world().modules.humans;
        let s = h.plan.calendar.start_s + h.plan_s() as u32;
        let day = s / 86_400;
        let wd = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"][(h.plan.calendar.weekday_after(day) - 1) as usize];
        let t = s % 86_400;
        format!("{wd} {:02}:{:02}:{:02}, {}", t / 3600, t / 60 % 60, t % 60, h.plan.calendar.season.name())
    }

    fn animal_name(&self, a: EntityId) -> &'static str {
        if a == self.player() {
            "the player"
        } else if a == self.mate {
            "the squad mate"
        } else {
            "an animal"
        }
    }

    /// A line for the log (seeds one by one are left to the summary).
    pub fn describe(&self, e: &PeopleEvent) -> Option<String> {
        let h = &self.sim.world().modules.humans;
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

    /// The pot or bed the player can reach, if any (nearest first).
    pub fn reachable_thing(&self, p: Vec2) -> Option<u32> {
        self.sim.world().modules.humans.things_in_reach(p).first().copied()
    }

    /// The decoy call for the person nearest `player`: the mate runs in where they will see it (the sim picks where it
    /// then runs to).
    pub fn decoy_call(&self, map: &MapData, player: Vec2) -> Option<Command> {
        let h = &self.sim.world().modules.humans;
        let sh = &self.sim.world().shared;
        let r = (0..h.humans.len()).filter(|&r| h.humans[r].presence == sim::humans::Presence::Outside).min_by(|&a, &b| dist(self.pos_of(h.humans[a].id), player).total_cmp(&dist(self.pos_of(h.humans[b].id), player)))?;
        let (eye, _, look) = h.eye(sh, r);
        let mate = self.pos_of(self.mate);
        let lure = script::lure_point(map, &self.sim, eye, look, player, mate)?;
        Some(call(CallKind::Send(Errand::Decoy), self.mate, lure))
    }

    /// Whether the run so far is over for the script (it finished, or the player was caught and that ends it).
    pub fn finished(&self) -> bool {
        self.script.as_ref().is_some_and(|s| s.finished())
    }
}

/// A directed call (a squad order) to `who` about `at`.
pub fn call(kind: CallKind, who: EntityId, at: Vec2) -> Command {
    Command::Call { kind, who: Some(who), x_dm: (at.x * 10.0).round() as i32, y_dm: (at.y * 10.0).round() as i32, relay: false }
}

/// Everything a dev level is built from.
pub struct Built {
    pub map: MapData,
    pub world: DevWorld,
    pub player: Driver,
    pub report: Vec<String>,
}

/// Build the `garden` level for the settings' place: both phases, the stage, the player behind the gardener and one
/// squad mate beside them.
pub fn build(settings: &Settings) -> Result<Built, String> {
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
    let (mut map, area) = place::at(lat, lon, size, mapgen::DEFAULT_SEED, &settings.cache_dir).map_err(|e| format!("phase 1: {e}"))?;
    let mut report = vec![format!("phase 1: {:.0} m square at {lat:.5},{lon:.5}: {} buildings, {} lots ({} from a parcel register), {} yard objects ({:.1} s)", size, map.buildings.len(), map.lots.len(), mapgen::surveyed_lots(&area), map.yard_objects.len(), t0.elapsed().as_secs_f64())];
    let spec = place::PlanSpec { when: settings.when.clone().unwrap_or_else(|| "2026-05-16T14:00".into()), residents: settings.residents_cap, stage: "garden".into(), days: 7 };
    let t1 = std::time::Instant::now();
    let g = place::plan(&mut map, lat, lon, mapgen::surveyed_lots(&area), &spec, settings.seed)?;
    report.push(format!("phase 2 ({:.1} s):", t1.elapsed().as_secs_f64()));
    report.extend(g.report.iter().map(|l| format!("  {l}")));
    map.build_index();
    let chair = g.chair.ok_or("phase 2 made no garden chair")?;
    let (c, f) = (g.plan.things[chair as usize].pos, g.plan.things[chair as usize].facing);
    let start = settings.at.map(|(x, y)| Vec2::new(x, y)).unwrap_or_else(|| script::approach_start(&g.plan.grid, c, f));
    let stage = Stage { gardener: g.gardener, chair: g.chair, pots: g.pots.clone(), start };
    map.spawn = start;
    let species = Species::Squirrel;
    let mut sim = Sim::new(SimConfig { seed: settings.seed, species }, map.clone(), g.plan.clone()).map_err(|e| e.to_string())?;
    let side = Vec2::new(-f.y, f.x);
    let mate_at = [0.9_f32, -0.9, 1.6, -1.6].iter().map(|k| Vec2::new(start.x + side.x * k, start.y + side.y * k)).find(|p| g.plan.grid.walkable(*p)).unwrap_or(start);
    let mate = sim.recruit_squad_mate(SPECIES, "squad mate", mate_at).map_err(|e| e.to_string())?;
    let script = match settings.script.as_deref() {
        Some(name) => Some(DevScript::build(name, &map, &sim, &stage)?),
        None => None,
    };
    let people = &sim.world().modules.humans;
    report.push(format!("people: {} in {} households, {} pets, {} cars; player starts at {:.1},{:.1}; squad mate at {:.1},{:.1}; gardener's chair at {:.1},{:.1}", people.humans.len(), people.households.len(), people.pets.len(), people.cars.len(), start.x, start.y, mate_at.x, mate_at.y, c.x, c.y));
    let player = Driver(sim.world().shared.movers.drivers[&sim.world().shared.player].clone());
    let world = DevWorld::new(sim, stage, mate, script);
    Ok(Built { map, world, player, report })
}

/// `--dev-level`: build the level and run it in a window (or headless).
pub fn run(mut settings: Settings, resolution: bevy::window::WindowResolution) -> ExitCode {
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
    settings.at = Some((built.world.stage.start.x, built.world.stage.start.y));
    let h = &built.world.sim.world().modules.humans;
    let c = built.world.stage.chair.map(|c| h.plan.things[c as usize].pos).unwrap_or(built.world.stage.start);
    // Face the garden chair.
    let s = built.world.stage.start;
    settings.heading = (90.0_f32 - (c.y - s.y).atan2(c.x - s.x).to_degrees()).rem_euclid(360.0);
    settings.hour = Some(built.world.sim.world().shared.clock.hour_f32());
    view::run_window(built, settings, resolution)
}

/// Run the script with no window, as fast as the machine goes; print the log and the verdict.
pub fn run_headless(mut b: Built, max_s: f32) -> ExitCode {
    let t0 = std::time::Instant::now();
    let mut steps = 0u64;
    let trace = std::env::var_os("DEV_TRACE").is_some();
    while b.world.clock < max_s {
        b.world.tick(&mut b.player, Input::default());
        steps += 1;
        if trace && steps % 15 == 0 {
            let w = &b.world;
            let h = &w.sim.world().modules.humans;
            let d = w.player_driver();
            let mut line = format!("trace {:6.2}s player {:.1},{:.1} z{:.2}", w.clock, d.pos().x, d.pos().y, d.body.pos.z);
            let m = w.pos_of(w.mate);
            let order = w.sim.world().modules.calls.order_of(w.mate).map(|o| format!("{} {:?} to {:.1},{:.1}", o.kind.name(), o.phase, o.flee_to.x, o.flee_to.y));
            let mz = w.sim.world().shared.bodies.get(&w.mate).map_or(0.0, |b| b.z);
            line.push_str(&format!(" | mate {:.1},{:.1} z{mz:.2} {order:?}", m.x, m.y));
            for p in &h.humans {
                if p.presence == sim::humans::Presence::Outside {
                    let at = w.pos_of(p.id);
                    let tag = match &p.life.reaction { Reaction::Routine => "routine", Reaction::Look { .. } => "look", Reaction::Investigate { .. } => "investigate", Reaction::Chase { .. } => "chase", Reaction::Shoo { .. } => "shoo", Reaction::Return { .. } => "return" };
                    line.push_str(&format!(" | {} {:.1},{:.1} {tag} aw {:.2}/{:.2}", h.name_of(p.id), at.x, at.y, p.mind.awareness_of(w.player()), p.mind.awareness_of(w.mate)));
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
    let h = &b.world.sim.world().modules.humans;
    println!("dev: {:.1} s of the neighbourhood in {:.1} s of computing ({steps} ticks); {} people, {} pets; walkers set down after being stuck: {}", b.world.clock, t0.elapsed().as_secs_f64(), h.humans.len(), h.pets.len(), h.stuck_fallbacks);
    verdict(&b.world)
}

/// Print the script's verdict; exit 0 when the requirement is met, 2 when not.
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
