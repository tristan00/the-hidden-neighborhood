//! Headless soak bot: plays a season through the public `Command` API only (explore, eat, drink, den,
//! meet and feed the crew, pitch raids and mischief, split loot, sabotage, take over), recording every
//! command and per-tick hash so the run can be replayed (`replay::replay`). Used by `tests/soak.rs` and
//! the `soak` binary, which prints the measured pacing.
//!
//! The bot reads the world the way the client's HUD would. It is deliberately a careful, unremarkable
//! player: it keeps away from people, eats when hungry, sleeps in a den, then does each next thing as soon
//! as the game lets it, so the milestone days it reports are the earliest a steady player gets there.

use std::collections::BTreeMap;
use std::time::Instant;

use sim::calls::VOICE_M;
use sim::dens::{candidates_area, candidates_building, candidates_prop, site_at, DenState, SiteKey, SiteKind};
use sim::humans::{Alert, Presence};
use sim::map::{MapData, Vec2};
use sim::sabotage::{SabotageKind, Takeover, HOLDOUTS, REACH, TAKEOVER_RADIUS};
use sim::schemes::{templates, Signal};
use sim::species::Species;
use sim::{ActionLog, Command, EventKind, Gait, Recorder, Sim, SimConfig};

/// The bot keeps this far (metres) from any person or pet that is out and about.
const AVOID_M: f32 = 12.0;

fn dist(a: Vec2, b: Vec2) -> f32 {
    ((a.x - b.x).powi(2) + (a.y - b.y).powi(2)).sqrt()
}

/// What to play.
#[derive(Clone, Debug)]
pub struct SoakConfig {
    pub preset: String,
    pub species: Species,
    pub seed: u64,
    /// Stop after this many in-game days have been played (the season is 60).
    pub max_days: u32,
    /// Hard stop on simulated ticks, whichever comes first (`None` = no limit).
    pub max_ticks: Option<u64>,
}

/// The species the soak plays in each preset: the region's own animal.
pub fn species_for(preset: &str) -> Species {
    match preset {
        "london-hackney" => Species::Fox,
        "melbourne-fitzroy" => Species::Possum,
        "berlin-prenzlauerberg" => Species::Marten,
        "newyork-parkslope" => Species::Rat,
        "amsterdam-jordaan" => Species::Marten,
        _ => Species::Raccoon,
    }
}

/// Everything measured in one run. Days are in-game day numbers (the run starts on day 1).
#[derive(Clone, Debug, Default)]
pub struct SoakReport {
    pub preset: String,
    pub species: String,
    pub seed: u64,
    pub ticks: u64,
    /// Day the run stopped on.
    pub last_day: u32,
    /// How it ended: `None` if the bot stopped it at its day or tick limit.
    pub outcome: Option<String>,
    pub milestones: BTreeMap<&'static str, u32>,
    pub peak_hunger: f32,
    pub peak_hunger_day: u32,
    pub captures: u32,
    pub tricks: u32,
    pub crew_met: u32,
    pub cred: f32,
    pub pitched: u32,
    pub schemes_succeeded: u32,
    pub schemes_blown: u32,
    pub sabotages: u32,
    pub households: usize,
    pub households_left: u32,
    pub route_failed_events: u32,
    /// Goals the bot found walled off (food, water, crew or exploration points it could not reach).
    pub unreachable_goals: u32,
    pub journal_events: usize,
    /// Commands the sim refused (the bot should never send one it could have checked).
    pub rejected_commands: Vec<String>,
    pub seconds: f64,
    pub final_hash: u64,
}

impl SoakReport {
    pub fn micros_per_tick(&self) -> f64 {
        self.seconds * 1e6 / self.ticks.max(1) as f64
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Goal {
    Water(usize),
    Food(usize),
    Home(sim::dens::SiteKey, Vec2),
    Crew(usize),
    Cache(Vec2),
    Household(usize),
    Explore(usize),
}

struct Bot {
    route: Vec<Vec2>,
    goal: Option<Goal>,
    last_plan: u64,
    explored: usize,
    seen_journal: usize,
    /// Tick of the last pitch.
    last_pitch: u64,
    attempt: usize,
    last_share: u64,
    last_promise: u64,
    last_pos: Vec2,
    stuck_ticks: u32,
    /// Until this tick, stop backing away from people (backing away had pinned the bot against a wall).
    brave_until: u64,
    inactive_ticks: u32,
    split_cache: Option<u32>,
    takeover_tried: bool,
    /// Goals nobody could find a way to, and the tick until which they are left alone.
    unreachable: Vec<((u8, i64), u64)>,
    sites: Vec<SiteCand>,
    home_cache: BTreeMap<SiteKey, Vec<(u32, Vec2)>>,
    terrain: Terrain,
    water_spots: BTreeMap<usize, Vec<(u32, Vec2)>>,
    food_spots: BTreeMap<usize, Vec<(u32, Vec2)>>,
    report: SoakReport,
    trace_ring: std::collections::VecDeque<String>,
}

impl Bot {
    fn mark(&mut self, key: &'static str, day: u32) {
        self.report.milestones.entry(key).or_insert(day);
    }

    fn is_unreachable(&self, goal: &Goal, tick: u64) -> bool {
        let k = goal_key(goal);
        self.unreachable.iter().any(|(g, until)| *g == k && tick < *until)
    }
}

fn site_num(k: SiteKey) -> i64 {
    k.kind as i64 * 1_000_000 + k.index as i64
}

fn goal_key(g: &Goal) -> (u8, i64) {
    match *g {
        Goal::Water(i) => (0, i as i64),
        Goal::Food(i) => (1, i as i64),
        Goal::Home(k, _) => (3, site_num(k)),
        Goal::Crew(i) => (4, i as i64),
        Goal::Cache(p) => (5, p.x as i64 * 10_000 + p.y as i64),
        Goal::Household(i) => (6, i as i64),
        Goal::Explore(i) => (7, i as i64),
    }
}

fn explore_points(map: &MapData) -> Vec<Vec2> {
    let (w, h) = (map.width, map.height);
    let mut pts = Vec::new();
    for (fx, fy) in [(0.5, 0.5), (0.2, 0.25), (0.8, 0.25), (0.8, 0.75), (0.2, 0.75), (0.5, 0.15), (0.5, 0.85), (0.15, 0.5), (0.85, 0.5)] {
        pts.push(walkable_near(map, Vec2::new(w * fx, h * fy)));
    }
    pts
}

/// The nearest walkable point to `p` (spiral search).
fn walkable_near(map: &MapData, p: Vec2) -> Vec2 {
    if !map.is_blocked(p) {
        return p;
    }
    for r in 1..80 {
        for k in 0..16 {
            let a = k as f32 / 16.0 * std::f32::consts::TAU;
            let q = Vec2::new(p.x + a.cos() * r as f32, p.y + a.sin() * r as f32);
            if !map.is_blocked(q) {
                return q;
            }
        }
    }
    p
}

/// A map feature this species could den in, found once per run.
struct SiteCand {
    key: SiteKey,
    /// A point on or beside the feature (not necessarily walkable).
    pos: Vec2,
    /// A household lives close enough to find a den here.
    near_home: bool,
}

/// Every feature the species' shelter types fit (see `sim::dens`), with whether a household is near it.
fn site_candidates(map: &MapData, rules: &sim::Rules, households: &[Vec2]) -> Vec<SiteCand> {
    let fits = |c: &[sim::species::Shelter]| c.iter().any(|s| rules.shelters.contains(s));
    let near = |p: Vec2| households.iter().any(|h| dist(*h, p) <= sim::dens::HOUSEHOLD_REACH + 3.0);
    let mut out = Vec::new();
    let mut push = |kind: SiteKind, index: usize, pos: Vec2| out.push(SiteCand { key: SiteKey { kind, index: index as u32 }, pos, near_home: near(pos) });
    for (i, b) in map.buildings.iter().enumerate() {
        if fits(candidates_building(b.kind)) && !b.footprint.is_empty() {
            let n = b.footprint.len() as f32;
            push(SiteKind::Building, i, Vec2::new(b.footprint.iter().map(|p| p.x).sum::<f32>() / n, b.footprint.iter().map(|p| p.y).sum::<f32>() / n));
        }
    }
    for (i, p) in map.props.iter().enumerate() {
        if fits(candidates_prop(p.kind)) {
            push(SiteKind::Prop, i, p.pos);
        }
    }
    for (i, a) in map.areas.iter().enumerate() {
        if fits(candidates_area(a.kind)) && !a.polygon.is_empty() {
            push(SiteKind::Area, i, a.polygon[0]);
        }
    }
    out
}

/// Where to sleep: a den we hold (cheaper the fewer traces humans have found, never one about to be cleared),
/// or a fresh site far from any household (nobody can find a den there). Returns the site and a walkable spot
/// from which it counts as reached, on ground we can walk to. `None` when nothing is left.
fn pick_den(bot: &mut Bot, w: &sim::World, map: &MapData, rules: &sim::Rules, me: Vec2, tick: u64) -> Option<(SiteKey, Vec2)> {
    let dens = &w.modules.dens;
    let mine = bot.terrain.near(me);
    let mut skip: Vec<SiteKey> = Vec::new();
    for _ in 0..10 {
        let mut best: Option<(f32, SiteKey, Vec2)> = None;
        for d in dens.dens.iter().filter(|d| d.is_usable()) {
            if skip.contains(&d.site) || bot.is_unreachable(&Goal::Home(d.site, d.pos), tick) {
                continue;
            }
            let score = dist(d.pos, me) + d.evidence as f32 * 10.0 + if d.state == DenState::Discovered { 800.0 } else { 0.0 };
            if best.map_or(true, |b| score < b.0) {
                best = Some((score, d.site, d.pos));
            }
        }
        // Fresh sites: only the few nearest are worth a look.
        for c in &bot.sites {
            if dens.den_at_site(c.key).is_some() || skip.contains(&c.key) || bot.is_unreachable(&Goal::Home(c.key, c.pos), tick) {
                continue;
            }
            let score = dist(c.pos, me) + if c.near_home { 250.0 } else { 0.0 } + 40.0;
            if best.map_or(true, |b| score < b.0) {
                best = Some((score, c.key, c.pos));
            }
        }
        let (_, key, pos) = best?;
        if !bot.home_cache.contains_key(&key) {
            let v = site_spots(map, &bot.terrain, rules, key, pos);
            bot.home_cache.insert(key, v);
        }
        match nearest_spot(&bot.home_cache[&key], mine, me) {
            Some(p) => return Some((key, p)),
            None => skip.push(key),
        }
    }
    None
}

/// Run the bot. Panics only if the sim does (that is what the soak is for); every sim error is recorded.
pub fn play(cfg: &SoakConfig) -> (SoakReport, ActionLog) {
    let started = Instant::now();
    let spec = plan_spec(cfg);
    let (mut map, g) = place::level(&place::PlaceSpec::Preset(cfg.preset.clone()), place::DEFAULT_SEED, &spec, &area_describer::cache_dir()).unwrap_or_else(|e| panic!("preset {}: {e}", cfg.preset));
    map.build_index(); // the bot tests thousands of points per plan
    let terrain = Terrain::build(&map);
    let home_patch = terrain.near(map.spawn);
    let explore: Vec<Vec2> = {
        let pts: Vec<Vec2> = explore_points(&map)
            .into_iter()
            .filter_map(|p| spots_by_patch(&map, &terrain, p, 60.0, &|_| true).into_iter().find(|(c, _)| *c == home_patch).map(|(_, q)| q))
            .collect();
        if pts.is_empty() { vec![map.spawn] } else { pts }
    };
    let sim = Sim::new(SimConfig { seed: cfg.seed, species: cfg.species }, map.clone(), g.plan).expect("bundled preset builds a sim");
    let mut rec = Recorder::new(sim).expect("fresh sim records");
    rec.set_plan_note(&spec.to_note());
    let hh_centres: Vec<Vec2> = rec.sim().world().modules.humans.households.iter().map(|h| h.center).collect();
    let sim_rules = rec.sim().rules().clone();

    let mut bot = Bot {
        route: Vec::new(),
        goal: None,
        last_plan: 0,
        explored: 0,
        seen_journal: 0,
        last_pitch: 0,
        attempt: 0,
        last_share: 0,
        last_promise: 0,
        last_pos: map.spawn,
        stuck_ticks: 0,
        brave_until: 0,
        inactive_ticks: 0,
        split_cache: None,
        takeover_tried: false,
        unreachable: Vec::new(),
        sites: site_candidates(&map, &sim_rules, &hh_centres),
        home_cache: BTreeMap::new(),
        terrain,
        water_spots: BTreeMap::new(),
        food_spots: BTreeMap::new(),
        trace_ring: Default::default(),
        report: SoakReport {
            preset: cfg.preset.clone(),
            species: cfg.species.name().to_string(),
            seed: cfg.seed,
            households: rec.sim().world().modules.humans.households.len(),
            ..Default::default()
        },
    };

    loop {
        let sim = rec.sim();
        if sim.is_over() {
            break;
        }
        let day = sim.world().shared.clock.day;
        if day > cfg.max_days || cfg.max_ticks.is_some_and(|m| sim.tick() >= m) {
            break;
        }
        let cmds = decide(&mut bot, sim, &map, &explore);
        if let Ok(r) = std::env::var("SOAK_DBG") {
            let (a, b) = r.split_once('-').map(|(a, b)| (a.parse::<u64>().unwrap_or(0), b.parse::<u64>().unwrap_or(0))).unwrap_or((0, 0));
            if sim.tick() >= a && sim.tick() <= b {
                let me = sim.world().shared.bodies[&sim.world().shared.player].pos;
                let d = &sim.world().shared.movers.drivers[&sim.world().shared.player];
                eprintln!("D t{} me({:.2},{:.2}) goal {:?} route {:?} rep {:?} cmds {:?} mode {:?} parked {} active {}", sim.tick(), me.x, me.y, bot.goal, bot.route.iter().rev().take(2).collect::<Vec<_>>(), repulsion(sim.world(), &map, me), cmds, d.body.mode, sim.world().shared.movers.is_parked(sim.world().shared.player), sim.world().shared.clock.is_active(sim.world().shared.species.active_hours()));
            }
        }
        if let Err(e) = rec.step(&cmds) {
            // The sim refused something: record it, and carry on with the move alone.
            bot.report.rejected_commands.push(format!("tick {}: {:?} -> {e}", rec.sim().tick(), cmds));
            let only_move: Vec<Command> = cmds.iter().copied().filter(|c| matches!(c, Command::Move { .. })).collect();
            if rec.step(&only_move).is_err() {
                rec.step(&[]).expect("an empty tick always steps while the run is on");
            }
        }
    }

    let (sim, log) = rec.finish();
    let w = sim.world();
    let r = &mut bot.report;
    r.ticks = sim.tick();
    r.last_day = w.shared.clock.day;
    r.outcome = w.modules.survival.ended.as_ref().map(|s| format!("{:?} on day {}", s.outcome, s.day));
    r.captures = w.modules.survival.captures;
    r.tricks = w.modules.tricks.known.len() as u32;
    r.crew_met = w.modules.crew.animals.iter().filter(|a| a.met).count() as u32;
    r.cred = w.modules.crew.cred;
    r.journal_events = w.shared.journal.len();
    r.households_left = w.modules.sabotage.homes.iter().filter(|h| !h.is_resident()).count() as u32;
    r.final_hash = sim.state_hash();
    r.seconds = started.elapsed().as_secs_f64();
    (bot.report, log)
}

/// One tick of the bot's thinking.
fn decide(bot: &mut Bot, sim: &Sim, map: &MapData, explore: &[Vec2]) -> Vec<Command> {
    let w = sim.world();
    let sh = &w.shared;
    let sv = &w.modules.survival;
    let day = sh.clock.day;
    let tick = sim.tick();
    let me = sh.bodies[&sh.player].pos;
    let rules = sim.rules();
    let hours = sh.species.active_hours();
    let active = sh.clock.is_active(hours);
    let hour = sh.clock.hour();

    // Journal: record the milestones.
    for e in &sh.journal[bot.seen_journal..] {
        use sim::schemes::SchemeEvent as S;
        match &e.kind {
            EventKind::AlertChanged { who, to } if *to != Alert::Unaware && is_human(w, *who) => bot.mark("spotted", day),
            EventKind::Ate { .. } => bot.mark("first_meal", day),
            EventKind::Drank { .. } => bot.mark("first_drink", day),
            EventKind::Den(sim::dens::DenEvent::Claimed { .. }) => bot.mark("den", day),
            EventKind::CrewMet { .. } => {
                bot.mark("first_contact", day);
                let met = w.modules.crew.animals.iter().filter(|a| a.met).count();
                if met >= 3 {
                    bot.mark("crew_of_3", day);
                }
            }
            EventKind::TrickLearned { .. } => bot.mark("first_trick", day),
            EventKind::Captured { cause, .. } => {
                bot.mark("first_capture", day);
                if std::env::var("SOAK_TRACE").is_ok() {
                    let near: Vec<String> = w.modules.humans.humans.iter().map(|h| (h.id, h.presence, format!("{:?}", h.mind.alert))).filter(|(id, p, _)| *p == Presence::Outside && sh.bodies.get(id).is_some_and(|b| dist(b.pos, sh.bodies[&sh.player].pos) < 40.0)).map(|(id, _, a)| format!("human {} {a} at {:.0}m", id.0, dist(sh.bodies[&id].pos, sh.bodies[&sh.player].pos))).collect();
                    eprintln!("[{}] tick {} day {day} h{} captured ({cause:?}) goal {:?} near {near:?}", bot.report.preset, e.tick, sh.clock.hour(), bot.goal);
                    for l in bot.trace_ring.iter().step_by(6) { eprintln!("   {l}"); }
                }
            }
            EventKind::RouteFailed { .. } => bot.report.route_failed_events += 1,
            EventKind::Scheme(S::Accepted { .. }) => bot.mark("scheme_crew_accepted", day),
            EventKind::Scheme(S::Succeeded { id }) => {
                bot.report.schemes_succeeded += 1;
                let mischief = w.modules.schemes.runs.iter().find(|r| r.id == *id).is_some_and(|r| r.template().loot.is_none());
                bot.mark(if mischief { "first_mischief_success" } else { "first_raid_success" }, day);
                bot.mark("first_scheme_success", day);
            }
            EventKind::Scheme(S::Blown { .. }) => {
                bot.report.schemes_blown += 1;
                bot.mark("first_scheme_blown", day);
            }
            EventKind::Scheme(S::Pitched { .. }) => bot.mark("first_pitch", day),
            EventKind::Sabotage(sim::sabotage::SabotageEvent::Done { .. }) => {
                bot.report.sabotages += 1;
                bot.mark("first_sabotage", day);
            }
            EventKind::Sabotage(sim::sabotage::SabotageEvent::MovedOut { .. }) => bot.mark("first_household_left", day),
            EventKind::Sabotage(sim::sabotage::SabotageEvent::TakeoverStarted) => bot.mark("takeover_started", day),
            EventKind::Sabotage(sim::sabotage::SabotageEvent::TakeoverWon) => bot.mark("takeover_won", day),
            _ => {}
        }
    }
    bot.seen_journal = sh.journal.len();
    if sv.hunger > bot.report.peak_hunger {
        bot.report.peak_hunger = sv.hunger;
        bot.report.peak_hunger_day = day;
    }
    bot.report.pitched = w.modules.schemes.runs.len() as u32;

    // People and pets that are out, and the ones who have noticed us.
    let mut threats: Vec<Vec2> = Vec::new();
    // Dogs smell us from 14 m, so give pets a wider berth than people (who need light and a line of sight).
    let mut wide: Vec<Vec2> = Vec::new();
    let mut alerted: Vec<Vec2> = Vec::new();
    for h in &w.modules.humans.humans {
        if h.presence == Presence::Outside {
            if let Some(b) = sh.bodies.get(&h.id) {
                threats.push(b.pos);
                if h.mind.alert != Alert::Unaware && dist(b.pos, me) < 30.0 {
                    alerted.push(b.pos);
                }
            }
        }
    }
    for p in &w.modules.humans.pets {
        if p.presence == Presence::Outside {
            if let Some(b) = sh.bodies.get(&p.id) {
                wide.push(b.pos);
                threats.push(b.pos);
                if p.mind.alert != Alert::Unaware && dist(b.pos, me) < 30.0 {
                    alerted.push(b.pos);
                }
            }
        }
    }
    let nearest = |v: &[Vec2]| v.iter().copied().min_by(|a, b| dist(*a, me).total_cmp(&dist(*b, me)));
    let nearest_threat = nearest(&threats);
    if std::env::var("SOAK_TRACE").is_ok() {
        let mut v: Vec<String> = Vec::new();
        for h in &w.modules.humans.humans {
            if let Some(b) = sh.bodies.get(&h.id) {
                if h.presence == Presence::Outside && dist(b.pos, me) < 30.0 {
                    v.push(format!("H{:.0}m {:?} sight{}", dist(b.pos, me), h.mind.alert, w.modules.humans.plan.grid.sight_clear(b.pos, 1.6, me, 0.3, 0.4)));
                }
            }
        }
        for p in &w.modules.humans.pets {
            if let Some(b) = sh.bodies.get(&p.id) {
                if p.presence == Presence::Outside && dist(b.pos, me) < 25.0 {
                    v.push(format!("P{:?}{:.0}m {:?}", p.kind, dist(b.pos, me), p.mind.alert));
                }
            }
        }
        bot.trace_ring.push_back(format!("t{tick} h{:.1} light {:.2} me({:.0},{:.0}) goal {:?} sta {:.2} {v:?}", sh.clock.hour_f32(), w.modules.humans.light(map, sh.clock.seconds_of_day(), me), me.x, me.y, bot.goal.map(|g| goal_key(&g)), sv.stamina));
        if bot.trace_ring.len() > 60 {
            bot.trace_ring.pop_front();
        }
    }
    if std::env::var("SOAK_TRACE").is_ok() && tick % 10 == 0 {
        let st: Vec<String> = w.modules.humans.humans.iter().filter(|h| h.presence == Presence::Outside).filter_map(|h| sh.bodies.get(&h.id).map(|b| (dist(b.pos, me), format!("{:?}", h.mind.alert)))).filter(|(d, _)| *d < 35.0).map(|(d, a)| format!("{d:.0}m {a}")).collect();
        let sp: Vec<String> = w.modules.humans.pets.iter().filter(|h| h.presence == Presence::Outside).filter_map(|h| sh.bodies.get(&h.id).map(|b| (dist(b.pos, me), format!("{:?}", h.mind.alert)))).filter(|(d, _)| *d < 35.0).map(|(d, a)| format!("pet {d:.0}m {a}")).collect();
        eprintln!("t{tick} d{day} h{hour} me({:.0},{:.0}) goal {:?} hp {:.2} thirst {:.2} hunger {:.2} route {} near {st:?} {sp:?}", me.x, me.y, bot.goal, sv.health, sv.thirst, sv.hunger, bot.route.len());
    }
    let have_den = w.modules.dens.dens.iter().any(|d| d.is_usable());
    let on_den = sv.den.is_some() && have_den;
    let mut cmds: Vec<Command> = Vec::new();

    // Stuck detection: not moved for a long while although a route is wanted.
    if dist(me, bot.last_pos) < 0.02 {
        bot.stuck_ticks += 1;
        if bot.stuck_ticks == 100 {
            bot.brave_until = tick + 300;
        }
    } else {
        bot.stuck_ticks = 0;
        bot.last_pos = me;
    }

    if !active {
        // Inactive hours: sleep, in the den if there is one close enough to reach quickly.
        bot.inactive_ticks += 1;
        // Sleeping in the open costs rest, warmth and a 4%-an-hour chance of being found: only as a last resort.
        let home = if on_den || bot.inactive_ticks >= 2400 { None } else { pick_den(bot, w, map, rules, me, tick) };
        if let Some((site, at)) = home {
            bot.goal = Some(Goal::Home(site, at));
        } else {
            cmds.push(Command::SkipToActive);
            bot.goal = None;
            bot.route.clear();
            bot.inactive_ticks = 0;
            return cmds;
        }
    } else {
        bot.inactive_ticks = 0;
        let hunger_at = if day < 2 { 0.55 } else { 0.45 };
        let crew = &w.modules.crew;
        let met_awake: Vec<usize> = crew
            .animals
            .iter()
            .enumerate()
            .filter(|(i, a)| a.met && a.is_awake(hour) && sh.bodies.contains_key(&a.id) && !bot.is_unreachable(&Goal::Crew(*i), tick))
            .map(|(i, _)| i)
            .collect();
        let scheme_busy = w.modules.schemes.active().is_some();
        let sab = &w.modules.sabotage;
        let residents = sab.residents();
        let repick = bot.goal.is_none() || tick % 30 == 0 || matches!(bot.goal, Some(Goal::Home(..)));
        let hour_f = sh.clock.hour_f32();
        let hours_left = (hours.end_hour() as f32 + 24.0 - hour_f) % 24.0;
        let den_pick = if repick { pick_den(bot, w, map, rules, me, tick) } else { None };
        // Bedtime comes earlier the further the den is (a game hour is about 90 m at a run).
        let bedtime = den_pick.is_some_and(|(_, at)| hours_left <= 0.7 + 1.4 * dist(at, me) / 80.0);
        let pre_bed = hours_left <= 4.5;
        let water_pick = if repick && (sv.thirst >= 0.5 || (pre_bed && sv.thirst >= 0.25)) { pick_water(bot, w, map, rules, me, tick) } else { None };
        let food_pick = if repick && (sv.hunger >= hunger_at || (pre_bed && sv.hunger >= 0.3)) { pick_food(bot, w, map, rules, me, tick) } else { None };
        let new_goal = if !repick { bot.goal } else { (|| {
            if let Some((i, _)) = water_pick {
                return Some(Goal::Water(i));
            }
            if let Some((i, _)) = food_pick {
                return Some(Goal::Food(i));
            }
            // Bedtime, or no den yet: go and sleep somewhere safe (sleeping in the open is how most runs ended).
            if bedtime || !have_den {
                if let Some((site, at)) = den_pick {
                    return Some(Goal::Home(site, at));
                }
            }
            // Badly hurt, or the evening rush (most people and pets are out in the first hours of the night):
            // lie low at the den unless a need is pressing. Resting heals, and a second capture while hurt is fatal.
            let since_dusk = (hour + 24 - hours.start_hour()) % 24;
            let hurt = sv.is_badly_hurt(rules);
            if have_den && (hurt || since_dusk < 3) && sv.thirst < 0.75 && sv.hunger < 0.75 {
                if let Some((site, at)) = den_pick {
                    return Some(Goal::Home(site, at));
                }
            }
            // Take the loot to the cache and split it.
            if let Some(c) = w.modules.loot.caches.iter().min_by(|a, b| dist(a.pos, me).total_cmp(&dist(b.pos, me))) {
                if bot.split_cache != Some(c.id) {
                    return Some(Goal::Cache(c.pos));
                }
            }
            // Company: the first meeting, then keep the crew close.
            if day >= 6 && !crew.animals.iter().any(|a| a.met) {
                return crew.animals.iter().enumerate().filter(|(i, a)| sh.bodies.contains_key(&a.id) && !bot.is_unreachable(&Goal::Crew(*i), tick)).min_by(|a, b| dist(sh.bodies[&a.1.id].pos, me).total_cmp(&dist(sh.bodies[&b.1.id].pos, me))).map(|(i, _)| Goal::Crew(i));
            }
            // Takeover when only the holdouts are left.
            if residents > 0 && residents <= HOLDOUTS {
                return nearest_household(w, me, true).map(Goal::Household);
            }
            // Sabotage once a raid has worked (or the season is well on): go to the nearest home.
            let sabotage_ready = !met_awake.is_empty() && (bot.report.milestones.contains_key("first_scheme_success") || day >= 30);
            if sabotage_ready && !scheme_busy && residents > 0 {
                if let Some(h) = nearest_household(w, me, false) {
                    return Some(Goal::Household(h));
                }
            }
            // Gather the crew for the next scheme.
            if !scheme_busy && !met_awake.is_empty() && crew.cred >= templates().iter().map(|t| t.min_cred).fold(f32::MAX, f32::min) {
                let i = met_awake.iter().copied().min_by(|a, b| dist(sh.bodies[&crew.animals[*a].id].pos, me).total_cmp(&dist(sh.bodies[&crew.animals[*b].id].pos, me)))?;
                return Some(Goal::Crew(i));
            }
            // Befriend: keep visiting whoever has been met.
            if let Some(i) = met_awake.iter().copied().min_by(|a, b| dist(sh.bodies[&crew.animals[*a].id].pos, me).total_cmp(&dist(sh.bodies[&crew.animals[*b].id].pos, me))) {
                return Some(Goal::Crew(i));
            }
            // Nothing to do: wait at the den (the quietest place there is) rather than wander and be seen.
            den_pick.map(|(site, at)| Goal::Home(site, at))
        })() };
        let new_goal = new_goal.unwrap_or_else(|| match bot.goal {
            Some(Goal::Explore(i)) if dist(me, explore[i % explore.len()]) > 4.0 => Goal::Explore(i),
            Some(Goal::Explore(_)) => {
                bot.explored += 1;
                Goal::Explore(bot.explored)
            }
            _ => Goal::Explore(bot.explored),
        });
        if bot.goal != Some(new_goal) {
            bot.route.clear();
            bot.last_plan = 0;
        }
        bot.goal = Some(new_goal);

        // Things done in place, whatever the goal.
        if let Some(c) = w.modules.loot.caches.iter().find(|c| dist(c.pos, me) < 12.0 && bot.split_cache != Some(c.id)) {
            bot.split_cache = Some(c.id);
            cmds.push(Command::SplitLoot { mode: sim::loot::SplitMode::Fair });
        }
        if let Some(a) = crew.animals.iter().find(|a| a.met && sh.bodies.get(&a.id).is_some_and(|b| dist(b.pos, me) < sim::crew::SHARE_REACH_M - 0.3)) {
            if tick >= bot.last_share + 100 && crew.carried.is_some_and(|(_, n)| n > 0) {
                bot.last_share = tick;
                cmds.push(Command::Share);
            } else if tick >= bot.last_promise + 4000 && a.trust < 0.8 {
                bot.last_promise = tick;
                cmds.push(Command::Promise);
            }
        }
        // Pitch: crew within earshot, nobody running a scheme, one try per night, with a pause between.
        if !scheme_busy && tick >= bot.last_pitch + 1500 {
            let near_crew = met_awake.iter().filter(|i| sh.bodies.get(&crew.animals[**i].id).is_some_and(|b| dist(b.pos, me) < VOICE_M * 0.6)).count();
            if near_crew > 0 && nearest_threat.map_or(true, |t| dist(t, me) > AVOID_M) {
                if let Some(cmd) = plan_pitch(bot, w, map, me) {
                    bot.last_pitch = tick;
                    bot.attempt += 1;
                    cmds.push(cmd);
                }
            }
        }
        // Sabotage: at a home, do whichever scheme the sim says is possible now.
        if let Some(Goal::Household(h)) = bot.goal {
            if let Some(hh) = w.modules.humans.households.get(h) {
                if residents <= HOLDOUTS && sab.check_takeover().is_ok() && !bot.takeover_tried && dist(me, hh.center) < TAKEOVER_RADIUS * 0.7 {
                    bot.takeover_tried = true;
                    cmds.push(Command::Takeover);
                } else if sab.takeover == Takeover::NotStarted && dist(me, hh.center) < REACH - 1.0 {
                    for kind in SabotageKind::ALL {
                        if sab.check(sh, &w.modules.humans, kind, h as u32).is_ok() {
                            cmds.push(Command::Sabotage { kind, household: h as u32 });
                            break;
                        }
                    }
                }
            }
        }
    }

    // Act on the goal: arrive and use, or walk.
    let goal = bot.goal.expect("a goal is always set");
    let arrived = match goal {
        Goal::Water(i) => sv.water.get(i).is_some_and(|s| s.reach_distance(map, me) <= rules.tuning.sources.reach_m * 0.8),
        Goal::Food(i) => sv.food.get(i).is_some_and(|s| s.reach_distance(me) <= rules.tuning.sources.reach_m * 0.8),
        Goal::Home(key, _) => site_at(map, me, rules).is_some_and(|s| s.key == key),
        Goal::Crew(i) => w.modules.crew.animals.get(i).and_then(|a| sh.bodies.get(&a.id)).is_some_and(|b| dist(b.pos, me) < sim::crew::SHARE_REACH_M - 0.8),
        Goal::Cache(p) => dist(p, me) < 3.0,
        Goal::Household(h) => w.modules.humans.households.get(h).is_some_and(|hh| dist(hh.center, me) < REACH - 4.0),
        Goal::Explore(_) => false,
    };
    let rep = repulsion(w, map, me);
    // Brave (ignore who is about, to get unpinned) only while nobody is close: brave beside a searcher is caught.
    let brave = tick < bot.brave_until && (rep.0 * rep.0 + rep.1 * rep.1).sqrt() < 0.6;
    let flee = !brave && (rep.0 * rep.0 + rep.1 * rep.1).sqrt() > 0.05;
    let unit = |x: f32, y: f32| {
        let len = (x * x + y * y).sqrt().max(1e-3);
        (x / len, y / len)
    };
    let mv = |(x, y): (f32, f32), gait: Gait| Command::Move { x: (x * 1000.0) as i16, y: (y * 1000.0) as i16, gait };
    // Run from what is close until nearly spent (a raccoon that drops to a walk beside a searcher is caught); a
    // distant threat only while there is plenty left.
    let close = (rep.0 * rep.0 + rep.1 * rep.1).sqrt() > 0.6;
    let flee_gait = if sv.stamina > if close { 0.08 } else { 0.3 } { Gait::Run } else { Gait::Walk };
    if arrived {
        bot.route.clear();
        if matches!(goal, Goal::Water(_) | Goal::Food(_)) {
            cmds.push(Command::Interact);
        }
        // Waiting at a crew animal, a den or a home: stand still (a den claims itself; schemes run), unless
        // someone who can see us is coming.
        if flee {
            cmds.push(mv(open_way(map, me, unit(rep.0, rep.1), None), flee_gait));
        }
        return cmds;
    }

    // Pinned for ten seconds although no one is near: this goal cannot be reached from here; try another for a while.
    if bot.stuck_ticks >= 200 && !flee {
        bot.unreachable.retain(|(_, until)| *until > tick);
        bot.unreachable.push((goal_key(&goal), tick + 1500));
        bot.report.unreachable_goals += 1;
        bot.goal = None;
        bot.route.clear();
        bot.stuck_ticks = 0;
        return cmds;
    }
    // Plan the whole way to the goal (A* over 1 m cells, then straightened); again if we were blown off the route,
    // got pinned, or a long time has passed.
    let off_route = bot.route.last().is_some_and(|n| dist(me, *n) > 8.0);
    if bot.route.is_empty() || tick >= bot.last_plan + 600 || bot.stuck_ticks > 40 || off_route {
        bot.last_plan = tick;
        let target = goal_pos(&goal, bot, w, map, explore, me);
        // Wedged in a blocked cell (in a hedge, against a post): route from the nearest open ground, by way of it.
        let from = walkable_near(map, me);
        match astar_path(map, from, target) {
            Some(mut r) => {
                if dist(from, me) > 0.05 {
                    r.insert(0, from);
                }
                r.reverse();
                bot.route = r;
            }
            None => {
                if std::env::var("SOAK_DBG").is_ok() {
                    eprintln!("NOPATH t{tick} {:?} me {me:?} target {target:?} comps {} {}", goal, bot.terrain.at(me), bot.terrain.at(target));
                }
                // Genuinely walled off from here: leave this goal alone for a while and pick another.
                bot.unreachable.retain(|(_, until)| *until > tick);
                bot.unreachable.push((goal_key(&goal), tick + 6000));
                if let Goal::Explore(_) = goal {
                    bot.explored += 1;
                }
                bot.goal = None;
                bot.report.unreachable_goals += 1;
                bot.route.clear();
            }
        }
    }
    while let Some(next) = bot.route.last() {
        if dist(me, *next) < 0.6 {
            bot.route.pop();
        } else {
            break;
        }
    }
    let route_dir = bot.route.last().map(|n| unit(n.x - me.x, n.y - me.y));
    if flee {
        // Steer away from whoever could see us, bending toward the route when they are far.
        let s = (rep.0 * rep.0 + rep.1 * rep.1).sqrt().min(1.0);
        let (rx, ry) = unit(rep.0, rep.1);
        let d = match route_dir {
            Some((ux, uy)) => unit(rx * s * 2.0 + ux * (1.0 - s), ry * s * 2.0 + uy * (1.0 - s)),
            None => (rx, ry),
        };
        cmds.push(mv(open_way(map, me, d, route_dir), flee_gait));
    } else if let Some(d) = route_dir {
        let gait = if nearest_threat.is_some_and(|t| dist(t, me) < 25.0) {
            Gait::Sneak
        } else if sv.stamina > 0.3 {
            Gait::Run
        } else {
            Gait::Walk
        };
        cmds.push(mv(d, gait));
    }
    cmds
}

/// Extra cost (metres) of a source sitting in someone's yard: doors open and dogs come out there.
fn home_risk(w: &sim::World, p: Vec2) -> f32 {
    if w.modules.humans.households.iter().any(|h| dist(h.center, p) < 12.0) {
        80.0
    } else {
        0.0
    }
}

fn is_human(w: &sim::World, id: sim::EntityId) -> bool {
    w.modules.humans.humans.iter().any(|h| h.id == id)
}

fn goal_pos(goal: &Goal, bot: &Bot, w: &sim::World, map: &MapData, explore: &[Vec2], me: Vec2) -> Vec2 {
    let sv = &w.modules.survival;
    let target = match *goal {
        Goal::Water(i) => sv.water.get(i).and_then(|s| bot.water_spots.get(&i).and_then(|v| nearest_spot(v, bot.terrain.near(me), me)).or_else(|| Some(walkable_near(map, s.pos)))),
        Goal::Food(i) => sv.food.get(i).and_then(|s| bot.food_spots.get(&i).and_then(|v| nearest_spot(v, bot.terrain.near(me), me)).or(Some(s.pos))),
        Goal::Home(_, p) | Goal::Cache(p) => Some(p),
        Goal::Crew(i) => w.modules.crew.animals.get(i).and_then(|a| w.shared.bodies.get(&a.id)).map(|b| b.pos),
        Goal::Household(h) => w.modules.humans.households.get(h).map(|hh| hh.door),
        Goal::Explore(i) => Some(explore[i % explore.len()]),
    };
    walkable_near(map, target.unwrap_or(me))
}

/// Nearest household still lived in (`holdout`: any resident home; otherwise one that is not the last).
fn nearest_household(w: &sim::World, me: Vec2, _holdout: bool) -> Option<usize> {
    let sab = &w.modules.sabotage;
    w.modules
        .humans
        .households
        .iter()
        .enumerate()
        .filter(|(i, _)| sab.homes.get(*i).is_some_and(|h| h.is_resident()))
        .min_by(|a, b| dist(a.1.center, me).total_cmp(&dist(b.1.center, me)))
        .map(|(i, _)| i)
}

/// Pick a scheme the crew can plausibly take on and a target and escape route for it.
fn plan_pitch(bot: &Bot, w: &sim::World, map: &MapData, me: Vec2) -> Option<Command> {
    let cred = w.modules.crew.cred;
    let tpls = templates();
    let eligible: Vec<usize> = (0..tpls.len()).filter(|i| tpls[*i].min_cred <= cred).collect();
    if eligible.is_empty() {
        return None;
    }
    // Rotate through what is allowed so food runs and mischief both get played.
    for k in 0..eligible.len() {
        let ti = eligible[(bot.attempt + k) % eligible.len()];
        let t = &tpls[ti];
        let target = map.props.iter().filter(|p| p.kind == t.target && dist(p.pos, me) < 60.0).min_by(|a, b| dist(a.pos, me).total_cmp(&dist(b.pos, me)));
        let Some(target) = target else { continue };
        // An escape route 9..14 m from the target on open ground.
        for r in [9.0f32, 11.0, 14.0] {
            for j in 0..16 {
                let a = j as f32 / 16.0 * std::f32::consts::TAU;
                let q = Vec2::new(target.pos.x + a.cos() * r, target.pos.y + a.sin() * r);
                if map.in_bounds(q) && !map.is_blocked(q) {
                    let dm = |v: f32| (v * 10.0).round() as i32;
                    return Some(Command::Pitch {
                        template: ti as u8,
                        target_x_dm: dm(target.pos.x),
                        target_y_dm: dm(target.pos.y),
                        escape_x_dm: dm(q.x),
                        escape_y_dm: dm(q.y),
                        signal: if bot.attempt % 2 == 0 { Signal::Scatter } else { Signal::Regroup },
                    });
                }
            }
        }
    }
    None
}

/// How the soak plans its people: everyone, living their week, from the hour the species wakes.
pub fn plan_spec(cfg: &SoakConfig) -> place::PlanSpec {
    place::PlanSpec::life_at(cfg.species.active_hours().start_hour())
}

/// Replay a recorded run on a freshly built copy of its level (map and people) and compare every tick hash.
pub fn verify(preset: &str, log: &ActionLog) -> Result<crate::ReplayReport, crate::ReplayError> {
    let spec = place::PlanSpec::parse(&log.plan_note).map_err(crate::ReplayError::Io)?;
    let (map, g) = place::level(&place::PlaceSpec::Preset(preset.to_string()), place::DEFAULT_SEED, &spec, &area_describer::cache_dir()).map_err(crate::ReplayError::Io)?;
    crate::replay(log, map, g.plan)
}

/// Furthest an observer can still make us out: sight range scaled by the light and our size (the sim's own rule,
/// `sim::humans::senses::sighting`), or its sense of smell, whichever is longer.
/// The way to run: `want` if the next few metres that way are open, else the open direction (of 16) nearest to it,
/// leaning to the route. A threat vector points wherever is away from people, often straight into a wall; pushing at a
/// wall beside a searcher is how the bot got caught.
fn open_way(map: &MapData, me: Vec2, want: (f32, f32), route: Option<(f32, f32)>) -> (f32, f32) {
    let ahead = |d: (f32, f32)| Vec2::new(me.x + d.0 * 3.0, me.y + d.1 * 3.0);
    if edge_free(map, me, ahead(want)) {
        return want;
    }
    (0..16)
        .map(|k| {
            let a = k as f32 * std::f32::consts::TAU / 16.0;
            (a.cos(), a.sin())
        })
        .filter(|d| edge_free(map, me, ahead(*d)))
        .map(|d| (d, d.0 * want.0 + d.1 * want.1 + route.map_or(0.0, |r| 0.25 * (d.0 * r.0 + d.1 * r.1))))
        .filter(|(_, score)| *score > -0.2)
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map_or(want, |(d, _)| d)
}

fn notice_ring(range: f32, light: f32, smell: f32) -> f32 {
    let size = 1.0_f32; // a cat-sized animal
    (range * light.max(0.0).sqrt() * size.sqrt()).max(smell) + 2.0
}

/// Push away from everyone who could see, hear or smell us: a vector whose length grows from 0 (nobody near) past 1
/// (someone close or already alerted). Rings follow the sim's senses (see `notice_ring`): by day or under a lamp
/// people see us from nearly 20 m with a clear line (buildings block it), in the dark only from a few metres; dogs
/// smell 14 m through walls. A pet already chasing us cannot be outrun, so we head out of its territory instead
/// (it gives up at the edge).
fn repulsion(w: &sim::World, map: &MapData, me: Vec2) -> (f32, f32) {
    let sh = &w.shared;
    let people = &w.modules.humans;
    let light = people.light(map, sh.clock.seconds_of_day(), me);
    let (mut rx, mut ry) = (0.0f32, 0.0f32);
    let mut add = |p: Vec2, ring: f32, alerted: bool, through_walls: f32, from: Option<Vec2>| {
        let d = dist(p, me);
        let ring = if alerted { ring + 6.0 } else { ring };
        if d >= ring {
            return;
        }
        if d > through_walls && !people.plan.grid.sight_clear(p, 1.6, me, 0.3, 0.4) {
            return;
        }
        let k = (ring - d) / ring + if alerted { 0.6 } else { 0.0 };
        let src = from.unwrap_or(p);
        let (dx, dy) = (me.x - src.x, me.y - src.y);
        let len = dist(src, me).max(0.3);
        rx += dx / len * k;
        ry += dy / len * k;
    };
    let human = notice_ring(sim::humans::Senses::adult().vision_m, light, 0.0);
    for h in &w.modules.humans.humans {
        if h.presence == Presence::Outside {
            if let Some(b) = sh.bodies.get(&h.id) {
                add(b.pos, human, h.mind.alert != Alert::Unaware, 4.0, None);
            }
        }
    }
    for p in &w.modules.humans.pets {
        if p.presence == Presence::Outside {
            if let Some(b) = sh.bodies.get(&p.id) {
                let pp = &people.plan.pets[p.pet as usize];
                let ring = notice_ring(pp.senses.vision_m, light, pp.smell_m);
                if p.mind.alert == Alert::Chasing && dist(b.pos, me) < 6.0 {
                    add(b.pos, 6.5, false, 100.0, Some(people.households[p.household].yard));
                } else {
                    add(b.pos, ring, p.mind.alert != Alert::Unaware, pp.smell_m, None);
                }
            }
        }
    }
    (rx, ry)
}

/// Which stretches of ground connect (1 m cells, 4-neighbour). Sealed courtyards and canal islands are patches of
/// their own: a bin or a pond in one is decoration, however near it is on the map. Label 0 is blocked ground.
struct Terrain {
    w: i32,
    h: i32,
    comp: Vec<u32>,
}

impl Terrain {
    fn build(map: &MapData) -> Terrain {
        let (w, h) = (map.width.ceil() as i32, map.height.ceil() as i32);
        let mut comp = vec![0u32; (w * h) as usize];
        let free = |x: i32, y: i32| !map.is_blocked(Vec2::new(x as f32 + 0.5, y as f32 + 0.5));
        let mut next = 1u32;
        let mut stack = Vec::new();
        for sy in 0..h {
            for sx in 0..w {
                if comp[(sy * w + sx) as usize] != 0 || !free(sx, sy) {
                    continue;
                }
                comp[(sy * w + sx) as usize] = next;
                stack.push((sx, sy));
                while let Some((x, y)) = stack.pop() {
                    for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                        let (nx, ny) = (x + dx, y + dy);
                        if nx < 0 || ny < 0 || nx >= w || ny >= h || comp[(ny * w + nx) as usize] != 0 || !free(nx, ny) || !edge_free(map, Vec2::new(x as f32 + 0.5, y as f32 + 0.5), Vec2::new(nx as f32 + 0.5, ny as f32 + 0.5)) {
                            continue;
                        }
                        comp[(ny * w + nx) as usize] = next;
                        stack.push((nx, ny));
                    }
                }
                next += 1;
            }
        }
        Terrain { w, h, comp }
    }

    /// Like `at`, but a spot whose own cell centre is walled off (we can stand on slivers) takes the label of the
    /// nearest walkable cell around it.
    fn near(&self, p: Vec2) -> u32 {
        let c = self.at(p);
        if c != 0 {
            return c;
        }
        let mut best = (f32::MAX, 0u32);
        for dy in -2..=2 {
            for dx in -2..=2 {
                let q = Vec2::new(p.x + dx as f32, p.y + dy as f32);
                let l = self.at(q);
                let d = (dx * dx + dy * dy) as f32;
                if l != 0 && d < best.0 {
                    best = (d, l);
                }
            }
        }
        best.1
    }

    /// Patch label of the ground at `p` (0 = blocked or off the map).
    fn at(&self, p: Vec2) -> u32 {
        let (x, y) = (p.x.floor() as i32, p.y.floor() as i32);
        if x < 0 || y < 0 || x >= self.w || y >= self.h {
            0
        } else {
            self.comp[(y * self.w + x) as usize]
        }
    }
}

/// One walkable spot per patch of ground from which `ok` holds, nearest to `centre` first (a spiral out to `max_r`).
fn spots_by_patch(map: &MapData, t: &Terrain, centre: Vec2, max_r: f32, ok: &dyn Fn(Vec2) -> bool) -> Vec<(u32, Vec2)> {
    let mut out: Vec<(u32, Vec2)> = Vec::new();
    let steps = max_r.ceil() as i32 * 2;
    for s in 0..=steps {
        let r = s as f32 * 0.5;
        let n = if s == 0 { 1 } else { 24 };
        for k in 0..n {
            let a = k as f32 / n as f32 * std::f32::consts::TAU;
            let q = Vec2::new(centre.x + a.cos() * r, centre.y + a.sin() * r);
            let c = t.at(q);
            if c == 0 || out.iter().any(|(oc, _)| *oc == c) || map.is_blocked(q) || !ok(q) {
                continue;
            }
            out.push((c, q));
        }
    }
    out
}

/// Spots from which `Interact` reaches this water (one per patch of ground).
fn water_spots(map: &MapData, t: &Terrain, rules: &sim::Rules, s: &sim::survival::WaterSource) -> Vec<(u32, Vec2)> {
    let reach = rules.tuning.sources.reach_m * 0.8;
    match s.area.and_then(|i| map.areas.get(i)) {
        Some(a) => ring_spots(map, t, &a.polygon, &|q| s.reach_distance(map, q) <= reach),
        None => spots_by_patch(map, t, s.pos, 4.0, &|q| s.reach_distance(map, q) <= reach),
    }
}

/// Spots from which `Interact` reaches this food (one per patch of ground).
fn food_spots(map: &MapData, t: &Terrain, rules: &sim::Rules, s: &sim::survival::FoodSource) -> Vec<(u32, Vec2)> {
    let reach = rules.tuning.sources.reach_m * 0.8;
    spots_by_patch(map, t, s.pos, s.radius + reach + 1.0, &|q| s.reach_distance(q) <= reach)
}

/// The nearest usable water source we can walk to, and the spot to stand on.
fn pick_water(bot: &mut Bot, w: &sim::World, map: &MapData, rules: &sim::Rules, me: Vec2, tick: u64) -> Option<(usize, Vec2)> {
    let sv = &w.modules.survival;
    let mine = bot.terrain.near(me);
    let mut skip: Vec<usize> = Vec::new();
    for _ in 0..8 {
        let cost = |s: &sim::survival::WaterSource| dist(s.pos, me) + if s.kind == sim::survival::WaterKind::PetBowl { 150.0 } else { 0.0 } + home_risk(w, s.pos);
        let i = sv
            .water
            .iter()
            .enumerate()
            .filter(|(i, s)| s.stock > 0 && !skip.contains(i) && !bot.is_unreachable(&Goal::Water(*i), tick))
            .min_by(|a, b| cost(a.1).total_cmp(&cost(b.1)))
            .map(|(i, _)| i)?;
        if !bot.water_spots.contains_key(&i) {
            let v = water_spots(map, &bot.terrain, rules, &sv.water[i]);
            bot.water_spots.insert(i, v);
        }
        if let Some(p) = nearest_spot(&bot.water_spots[&i], mine, me) {
            return Some((i, p));
        }
        skip.push(i);
    }
    None
}

/// The nearest edible food we can walk to, and the spot to stand on.
fn pick_food(bot: &mut Bot, w: &sim::World, map: &MapData, rules: &sim::Rules, me: Vec2, tick: u64) -> Option<(usize, Vec2)> {
    let sv = &w.modules.survival;
    let mine = bot.terrain.near(me);
    let mut skip: Vec<usize> = Vec::new();
    for _ in 0..8 {
        let cost = |s: &sim::survival::FoodSource| {
            dist(s.pos, me) + if matches!(s.kind, sim::survival::FoodKind::PetBowl | sim::survival::FoodKind::Garden) { 150.0 } else { 0.0 } + home_risk(w, s.pos)
        };
        let i = sv
            .food
            .iter()
            .enumerate()
            .filter(|(i, s)| s.stock > 0 && rules.can_eat(s.kind) && !skip.contains(i) && !bot.is_unreachable(&Goal::Food(*i), tick))
            .min_by(|a, b| cost(a.1).total_cmp(&cost(b.1)))
            .map(|(i, _)| i)?;
        if !bot.food_spots.contains_key(&i) {
            let v = food_spots(map, &bot.terrain, rules, &sv.food[i]);
            bot.food_spots.insert(i, v);
        }
        if let Some(p) = nearest_spot(&bot.food_spots[&i], mine, me) {
            return Some((i, p));
        }
        skip.push(i);
    }
    None
}

/// Whether the short straight step between two neighbouring cell centres is clear (thin walls between two free
/// centres would otherwise count as a way through).
fn edge_free(map: &MapData, a: Vec2, b: Vec2) -> bool {
    [0.25f32, 0.5, 0.75].iter().all(|t| !map.is_blocked(Vec2::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t)))
}

/// Shortest walkable route from `from` to `to` over 1 m cells (4-neighbour, every step checked for thin walls),
/// straightened wherever the way is clear. Waypoints exclude `from` and end at `to`. `None` when walled off.
fn astar_path(map: &MapData, from: Vec2, to: Vec2) -> Option<Vec<Vec2>> {
    use std::cmp::Reverse;
    use std::collections::BinaryHeap;
    let (w, h) = (map.width.ceil() as i32, map.height.ceil() as i32);
    let cell = |p: Vec2| ((p.x.floor() as i32).clamp(0, w - 1), (p.y.floor() as i32).clamp(0, h - 1));
    let centre = |c: (i32, i32)| Vec2::new(c.0 as f32 + 0.5, c.1 as f32 + 0.5);
    let idx = |c: (i32, i32)| (c.1 * w + c.0) as usize;
    let clear = |a: Vec2, b: Vec2| {
        let len = dist(a, b);
        let steps = (len / 0.4).ceil().max(1.0) as i32;
        (1..steps).all(|i| {
            let t = i as f32 / steps as f32;
            !map.is_blocked(Vec2::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t))
        })
    };
    // We may be standing in a cell whose centre is walled off (a sliver of ground): start from the nearest clear
    // cell centre in sight instead.
    let here_cell = cell(from);
    let start = {
        let mut best: Option<(f32, (i32, i32))> = None;
        for dy in -3..=3 {
            for dx in -3..=3 {
                let c = (here_cell.0 + dx, here_cell.1 + dy);
                if c.0 < 0 || c.1 < 0 || c.0 >= w || c.1 >= h || map.is_blocked(centre(c)) {
                    continue;
                }
                let d = dist(from, centre(c));
                if best.map_or(true, |(bd, _)| d < bd) && clear(from, centre(c)) {
                    best = Some((d, c));
                }
            }
        }
        best.map_or(here_cell, |(_, c)| c)
    };
    let goal = cell(to);
    if start == goal {
        return Some(vec![to]);
    }
    let n = (w * h) as usize;
    let mut g = vec![f32::INFINITY; n];
    let mut prev = vec![u32::MAX; n];
    let mut open = BinaryHeap::new();
    let hcost = |c: (i32, i32)| (((c.0 - goal.0).pow(2) + (c.1 - goal.1).pow(2)) as f32).sqrt();
    g[idx(start)] = 0.0;
    open.push(Reverse(((hcost(start) * 16.0) as u32, start.0, start.1)));
    let mut found = false;
    while let Some(Reverse((_, x, y))) = open.pop() {
        let c = (x, y);
        if c == goal {
            found = true;
            break;
        }
        let gc = g[idx(c)];
        for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            let nb = (x + dx, y + dy);
            if nb.0 < 0 || nb.1 < 0 || nb.0 >= w || nb.1 >= h {
                continue;
            }
            let gn = gc + 1.0;
            if gn >= g[idx(nb)] {
                continue;
            }
            if nb != goal && (map.is_blocked(centre(nb)) || !edge_free(map, centre(c), centre(nb))) {
                continue;
            }
            g[idx(nb)] = gn;
            prev[idx(nb)] = idx(c) as u32;
            open.push(Reverse((((gn + hcost(nb)) * 16.0) as u32, nb.0, nb.1)));
        }
    }
    if !found {
        return None;
    }
    let mut cells = vec![goal];
    let mut cur = idx(goal);
    while cur != idx(start) {
        cur = prev[cur] as usize;
        cells.push(((cur as i32 % w), (cur as i32 / w)));
    }
    cells.reverse(); // start .. goal
    let pts: Vec<Vec2> = cells.iter().map(|c| centre(*c)).collect();
    // Straighten: from each kept point jump to the furthest of the next 40 that is in clear sight.
    let mut out = Vec::new();
    let mut i = 0usize;
    let mut here = from;
    while i + 1 < pts.len() {
        let mut j = (i + 40).min(pts.len() - 1);
        while j > i + 1 && !clear(here, pts[j]) {
            j -= 1;
        }
        out.push(pts[j]);
        here = pts[j];
        i = j;
    }
    // The last cell centre is not quite the goal: step onto the goal itself when it is free.
    if let Some(last) = out.last_mut() {
        if !map.is_blocked(to) {
            *last = to;
        }
    }
    Some(out)
}

/// Walkable spots just outside (or inside) the edges of a polygon, every 1.5 m, where `ok` holds.
fn ring_spots(map: &MapData, t: &Terrain, poly: &[Vec2], ok: &dyn Fn(Vec2) -> bool) -> Vec<(u32, Vec2)> {
    let mut out = Vec::new();
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
        let len = dist(a, b);
        if len < 1e-3 {
            continue;
        }
        let (nx, ny) = (-(b.y - a.y) / len, (b.x - a.x) / len);
        let steps = (len / 1.5).ceil().max(1.0) as i32;
        for s in 0..=steps {
            let f = s as f32 / steps as f32;
            let (px, py) = (a.x + (b.x - a.x) * f, a.y + (b.y - a.y) * f);
            for off in [0.8f32, -0.8, 1.3, -1.3] {
                let q = Vec2::new(px + nx * off, py + ny * off);
                let c = t.at(q);
                if c != 0 && ok(q) && !map.is_blocked(q) {
                    out.push((c, q));
                    break;
                }
            }
        }
    }
    out
}

/// Where to stand to use a den site, per patch of ground.
fn site_spots(map: &MapData, t: &Terrain, rules: &sim::Rules, key: SiteKey, pos: Vec2) -> Vec<(u32, Vec2)> {
    let ok = |q: Vec2| site_at(map, q, rules).is_some_and(|s| s.key == key);
    match key.kind {
        SiteKind::Building => map.buildings.get(key.index as usize).map(|b| ring_spots(map, t, &b.footprint, &ok)).unwrap_or_default(),
        SiteKind::Area => map.areas.get(key.index as usize).map(|a| ring_spots(map, t, &a.polygon, &ok)).unwrap_or_default(),
        SiteKind::Prop => spots_by_patch(map, t, pos, 2.2, &ok),
    }
}

/// The nearest of `spots` to `me` on the patch of ground `mine`.
fn nearest_spot(spots: &[(u32, Vec2)], mine: u32, me: Vec2) -> Option<Vec2> {
    spots.iter().filter(|(c, _)| *c == mine).map(|(_, p)| *p).min_by(|a, b| dist(*a, me).total_cmp(&dist(*b, me)))
}
