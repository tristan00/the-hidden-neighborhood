//! Dev levels: the sandbox with a town in it, built for one location by both phases of the map generation, for
//! developing a mechanic against a requirement (see `docs/dev_levels.md`).
//!
//! `urban_life --dev-level garden --place latlon:LAT,LON [--when "2026-05-16 14:00"] [--residents 5]
//! [--script sneak-behind|eat-front|decoy] [--cam first|third] [--headless]`
//!
//! * Phase 1 builds the neighbourhood from every source (`mapgen::load_area_report`), phase 2 gamifies it
//!   (`mapgen::gamify`): people in the best-described homes, their things, cars, garages and weeks. The `garden`
//!   level asks phase 2 for its stage: at the start time the gardener sits in the garden chair among seeded pots.
//! * The player's animal moves with the sandbox controller ([`Driver`]); the squad (one more squirrel) with its own
//!   driver on the same traversal world. [`DevWorld`] feeds them to the town (`sim::town::Town`) at 20 Hz of real
//!   time and the town's people react.
//! * Keys on top of the sandbox's: T eat from the pot or bed in reach (again to stop), K knock it over, Z send the
//!   squad mate to draw off the nearest person, X call it back, B show what the people see.
//! * `--script NAME` plays a requirement's run and exits 0 when it is met, 2 when not. With `--headless` it runs
//!   without a window as fast as it can (the town's clock still counts real seconds per tick: nothing is scaled).

pub mod script;
pub mod view;

use std::process::ExitCode;

use sim::map::{MapData, Vec2};
use sim::town::{Critter, Motion, Order, Reaction, Town, TownCommand, TownEvent, MAX_CRITTERS};
use traverse::Mode;

use crate::drive::{Driver, Input, TICK};
use crate::Settings;
use script::DevScript;

/// The squad mate's critter id (the player is 0).
pub const MATE: u8 = 1;
/// Driver ticks per town tick (60 Hz against 20 Hz).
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

/// The town, the squad's bodies and the script, stepped in lockstep with the player's driver.
#[derive(bevy::prelude::Resource)]
pub struct DevWorld {
    pub town: Town,
    pub stage: Stage,
    pub mates: Vec<Driver>,
    pub script: Option<DevScript>,
    /// Commands from the keys, sent with the next town tick.
    pub pending: Vec<TownCommand>,
    sub: u32,
    /// Seconds of real time since the start.
    pub clock: f32,
    pub log: Vec<String>,
    fresh: usize,
    /// Show what people see (B).
    pub show_sight: bool,
}

/// How an animal moves, as the town needs it.
pub fn motion_of(d: &Driver) -> Motion {
    match d.body.mode {
        Mode::Climbing { .. } => Motion::Climb,
        Mode::Airborne { .. } => Motion::Air,
        _ if d.speed < 0.05 => Motion::Still,
        _ => match d.gait {
            sim::Gait::Sneak => Motion::Sneak,
            sim::Gait::Run => Motion::Run,
            _ => Motion::Walk,
        },
    }
}

pub fn critter_of(id: u8, d: &Driver) -> Critter {
    let len = d.traits().length_m();
    Critter { id, pos: d.pos(), z_ground: d.body.pos.z.max(0.0), length_m: len, height_m: len * 0.6, motion: motion_of(d) }
}

fn dist(a: Vec2, b: Vec2) -> f32 {
    (a.x - b.x).hypot(a.y - b.y)
}

impl DevWorld {
    pub fn new(town: Town, stage: Stage, mates: Vec<Driver>, script: Option<DevScript>) -> DevWorld {
        let mut town = town;
        for i in 0..mates.len() {
            town.add_mate(MATE + i as u8);
        }
        DevWorld { town, stage, mates, script, pending: Vec::new(), sub: 0, clock: 0.0, log: Vec::new(), fresh: 0, show_sight: false }
    }

    /// The player's input this tick: the script's when one runs, else what was typed.
    pub fn player_input(&mut self, d: &mut Driver, typed: Input, dt: f32) -> Input {
        match self.script.as_mut() {
            Some(s) if !s.finished() => {
                let (input, cmds) = s.step(&self.town, &self.stage, d, &self.mates, dt);
                self.pending.extend(cmds);
                input
            }
            _ => typed,
        }
    }

    /// After the player's driver ticked: the squad's bodies, then (every third tick) the town.
    pub fn after_tick(&mut self, d: &Driver, dt: f32) {
        self.clock += dt;
        script::drain(self);
        for (i, m) in self.mates.iter_mut().enumerate() {
            let id = MATE + i as u8;
            let input = match self.town.mate_goal(id) {
                Some(g) if !g.still => {
                    let here = m.pos();
                    let (dx, dy) = (g.to.x - here.x, g.to.y - here.y);
                    let l = dx.hypot(dy);
                    let t = m.traits();
                    let v = if g.run { t.run_ms } else { t.walk_ms } * if g.sneak { traverse::body::SNEAK_FACTOR } else { 1.0 };
                    let k = (l / (v * TICK).max(1e-4)).min(1.0);
                    Input { dir: if l > 1e-4 { Vec2::new(dx / l * k, dy / l * k) } else { Vec2::default() }, run: g.run, sneak: g.sneak, jump: false }
                }
                _ => Input::default(),
            };
            m.tick(input, dt);
            m.take_new_lines();
        }
        self.sub += 1;
        if self.sub < SUB {
            return;
        }
        self.sub = 0;
        let mut critters = vec![critter_of(0, d)];
        for (i, m) in self.mates.iter().enumerate() {
            if (MATE as usize + i) < MAX_CRITTERS {
                critters.push(critter_of(MATE + i as u8, m));
            }
        }
        let cmds = std::mem::take(&mut self.pending);
        self.town.step(&critters, &cmds);
        for (tick, e) in self.town.take_events() {
            if let Some(line) = self.describe(&e) {
                self.log.push(format!("[{:7.2}s {}] {line}", tick as f32 / 20.0, self.town.clock_label()));
            }
        }
    }

    /// Log lines written since the last call.
    pub fn take_new_lines(&mut self) -> Vec<String> {
        let out = self.log[self.fresh..].to_vec();
        self.fresh = self.log.len();
        out
    }

    fn who(&self, r: u32) -> String {
        self.town.plan.residents.get(r as usize).map_or(format!("#{r}"), |x| x.name.clone())
    }

    fn critter_name(c: u8) -> &'static str {
        if c == 0 {
            "the player"
        } else {
            "the squad mate"
        }
    }

    /// A line for the log (seeds one by one are left to the summary).
    pub fn describe(&self, e: &TownEvent) -> Option<String> {
        let thing = |t: u32| self.town.plan.things.get(t as usize).map_or("thing", |x| x.kind.name());
        Some(match e {
            TownEvent::ActStarted { resident, what, why, .. } if !why.is_empty() => format!("{}: {what} ({why})", self.who(*resident)),
            TownEvent::ActStarted { .. } => return None,
            TownEvent::Heard { resident, radius_m, .. } => format!("{} heard something ({radius_m:.0} m noise)", self.who(*resident)),
            TownEvent::Noticed { resident, critter } => format!("{} noticed {}", self.who(*resident), Self::critter_name(*critter)),
            TownEvent::Spotted { resident, critter } => format!("{} SPOTTED {}", self.who(*resident), Self::critter_name(*critter)),
            TownEvent::Investigating { resident, .. } => format!("{} goes to look", self.who(*resident)),
            TownEvent::ChaseStarted { resident, critter } => format!("{} chases {}", self.who(*resident), Self::critter_name(*critter)),
            TownEvent::ChaseEnded { resident, why, .. } => format!("{} gives up the chase ({why:?})", self.who(*resident)),
            TownEvent::Caught { resident, critter } => format!("{} CAUGHT {}", self.who(*resident), Self::critter_name(*critter)),
            TownEvent::Shooing { resident } => format!("{} shoos it off", self.who(*resident)),
            TownEvent::BackToRoutine { resident } => format!("{} goes back to what they were doing", self.who(*resident)),
            TownEvent::AteSeed { .. } => return None,
            TownEvent::Nibbled { critter, thing: t } => format!("{} nibbles the plant in the {}", Self::critter_name(*critter), thing(*t)),
            TownEvent::Emptied { critter, thing: t } => format!("{} ate every seed in {} #{t}", Self::critter_name(*critter), thing(*t)),
            TownEvent::Knocked { critter, thing: t } => format!("{} knocked over the {}", Self::critter_name(*critter), thing(*t)),
            TownEvent::Refused { why, .. } => format!("can't: {why}"),
            TownEvent::GarageOpened { door } => format!("garage door {door} open"),
            TownEvent::GarageClosed { door } => format!("garage door {door} shut"),
            TownEvent::CarLeft { car } => format!("car {car} drove off"),
            TownEvent::CarParked { car } => format!("car {car} parked"),
            TownEvent::OrderTaken { order, .. } => match order {
                Order::Decoy { lure_at, flee_to } => format!("squad mate: decoy at {:.0},{:.0}, then away to {:.0},{:.0}", lure_at.x, lure_at.y, flee_to.x, flee_to.y),
                o => format!("squad mate: {o:?}"),
            },
            TownEvent::OrderDone { .. } => "squad mate is done and comes back".into(),
        })
    }

    /// The pot or bed the player can reach, if any (nearest first).
    pub fn reachable_thing(&self, p: Vec2) -> Option<u32> {
        self.town
            .plan
            .things
            .iter()
            .enumerate()
            .filter(|(_, t)| dist(t.pos, p) <= t.radius_m + sim::town::REACH_M)
            .min_by(|a, b| dist(a.1.pos, p).total_cmp(&dist(b.1.pos, p)))
            .map(|(i, _)| i as u32)
    }

    /// The decoy order for the person nearest `player`: run in where they will see it, then away to the nearest fence
    /// top on that side (out of reach), away from the player.
    pub fn decoy_order(&self, map: &MapData, player: Vec2) -> Option<Order> {
        let r = (0..self.town.residents.len()).filter(|&r| self.town.outdoors(r)).min_by(|&a, &b| dist(self.town.residents[a].pos, player).total_cmp(&dist(self.town.residents[b].pos, player)))?;
        let (eye, _, look) = self.town.eye(r);
        let mate = self.mates.first().map_or(player, |m| m.pos());
        script::decoy_points(map, &self.town, eye, look, player, mate).map(|(lure_at, flee_to)| Order::Decoy { lure_at, flee_to })
    }

    /// Whether the run so far is over for the script (it finished, or the player was caught and that ends it).
    pub fn finished(&self) -> bool {
        self.script.as_ref().is_some_and(|s| s.finished())
    }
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
        Some(mapgen::place::PlaceSpec::LatLon { lat, lon }) => (*lat, *lon),
        Some(other) => return Err(format!("--dev-level needs --place latlon:LAT,LON (got {other:?})")),
        None => match settings.bbox {
            Some(b) => {
                let (la, lo, _, _) = mapgen::bbox_square(b);
                (la, lo)
            }
            None => return Err("--dev-level needs a place: --place latlon:LAT,LON".into()),
        },
    };
    let size = if settings.size_given { settings.size as f64 } else { 300.0 };
    let t0 = std::time::Instant::now();
    let (mut map, sr) = mapgen::load_area_report(mapgen::square_bbox(lat, lon, size), mapgen::fill::DEFAULT_SEED, &settings.cache_dir).map_err(|e| format!("phase 1: {e}"))?;
    let mut report = vec![format!("phase 1: {:.0} m square at {lat:.5},{lon:.5}: {} buildings, {} lots ({} from a parcel register), {} yard objects ({:.1} s)", size, map.buildings.len(), map.lots.len(), sr.real.lots, map.yard_objects.len(), t0.elapsed().as_secs_f64())];
    let when = mapgen::gamify::When::parse(settings.when.as_deref().unwrap_or("2026-05-16 14:00"))?;
    let o = mapgen::gamify::Options { lat, lon, when, residents: settings.residents, seed: settings.seed, stage: mapgen::gamify::Stage::GardenSit, days: 7 };
    let t1 = std::time::Instant::now();
    let g = mapgen::gamify::gamify(&mut map, sr.real.lots, &o)?;
    report.push(format!("phase 2 ({:.1} s):", t1.elapsed().as_secs_f64()));
    report.extend(g.report.iter().map(|l| format!("  {l}")));
    map.validate().map_err(|e| format!("map after phase 2: {e:?}"))?;
    let hour = (when.hour as f32) + when.minute as f32 / 60.0;
    mapgen::brands::apply_hours(&mut map, 2, (hour * 60.0) as u16);
    map.build_index();
    let town = Town::new(g.plan);
    let chair = g.chair.ok_or("phase 2 made no garden chair")?;
    let (c, f) = (town.plan.things[chair as usize].pos, town.plan.things[chair as usize].facing);
    let start = settings.at.map(|(x, y)| Vec2::new(x, y)).unwrap_or_else(|| script::approach_start(&town, c, f));
    let stage = Stage { gardener: g.gardener, chair: g.chair, pots: g.pots.clone(), start };
    let player = Driver::new(&map, start, settings.animal.as_deref(), SPECIES)?;
    let side = Vec2::new(-f.y, f.x);
    let mate_at = [0.9_f32, -0.9, 1.6, -1.6].iter().map(|k| Vec2::new(start.x + side.x * k, start.y + side.y * k)).find(|p| town.plan.grid.walkable(*p)).unwrap_or(start);
    let mate = Driver::sharing(&player, mate_at, None, SPECIES)?;
    let script = match settings.script.as_deref() {
        Some(name) => Some(DevScript::build(name, &map, &town, &stage)?),
        None => None,
    };
    report.push(format!("player starts at {:.1},{:.1}; squad mate at {:.1},{:.1}; gardener's chair at {:.1},{:.1}", start.x, start.y, mate_at.x, mate_at.y, c.x, c.y));
    let world = DevWorld::new(town, stage, vec![mate], script);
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
    let c = built.world.stage.chair.map(|c| built.world.town.plan.things[c as usize].pos).unwrap_or(built.world.stage.start);
    // Face the garden chair.
    let s = built.world.stage.start;
    settings.heading = (90.0 - (c.y - s.y).atan2(c.x - s.x).to_degrees()).rem_euclid(360.0);
    settings.hour = Some(built.world.town.clock_s() as f32 / 3600.0 % 24.0);
    view::run_window(built, settings, resolution)
}

/// Run the script with no window, as fast as the machine goes; print the log and the verdict.
pub fn run_headless(mut b: Built, max_s: f32) -> ExitCode {
    let t0 = std::time::Instant::now();
    let mut steps = 0u64;
    let trace = std::env::var_os("DEV_TRACE").is_some();
    while b.world.clock < max_s {
        let typed = Input::default();
        let input = b.world.player_input(&mut b.player, typed, TICK);
        b.player.tick(input, TICK);
        b.world.after_tick(&b.player, TICK);
        steps += 1;
        if trace && steps % 15 == 0 {
            let w = &b.world;
            let mut line = format!("trace {:6.2}s player {:.1},{:.1} z{:.2} {:?}", w.clock, b.player.pos().x, b.player.pos().y, b.player.body.pos.z, motion_of(&b.player));
            for (i, m) in w.mates.iter().enumerate() {
                let g = w.town.mate_goal(MATE + i as u8);
                line.push_str(&format!(" | mate {:.1},{:.1} z{:.2} {:?} {:?} stalled {:.2} goal {:?}", m.pos().x, m.pos().y, m.body.pos.z, m.place, motion_of(m), m.stalled, g.map(|g| (g.to.x, g.to.y, g.doing))));
            }
            for (r, st) in w.town.residents.iter().enumerate() {
                if w.town.outdoors(r) {
                    let tag = match &st.reaction { Reaction::Routine => "routine", Reaction::Look { .. } => "look", Reaction::Investigate { .. } => "investigate", Reaction::Chase { .. } => "chase", Reaction::Shoo { .. } => "shoo", Reaction::Return { .. } => "return" };
                    line.push_str(&format!(" | {} {:.1},{:.1} {tag} aw {:.2}/{:.2}", w.town.plan.residents[r].name, st.pos.x, st.pos.y, st.awareness[0], st.awareness[1]));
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
    println!("dev: {:.1} s of the town in {:.1} s of computing ({steps} ticks)", b.world.clock, t0.elapsed().as_secs_f64());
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
