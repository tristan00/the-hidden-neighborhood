//! Headless soak bot: plays a season through the public `Command` API only (explore, eat, drink, den,
//! meet and feed the crew, pitch raids and mischief, split loot, sabotage, take over), recording every
//! command and per-tick hash so the run can be replayed (`replay::replay`). Used by `tests/soak.rs` and
//! the `soak` binary; the measured pacing goes to docs/balance.md.
//!
//! The bot reads the world the way the client's HUD would. It is deliberately a careful, unremarkable
//! player: it keeps away from people, eats when hungry, sleeps in a den, then does each next thing as soon
//! as the game lets it, so the milestone days it reports are the earliest a steady player gets there.

use std::collections::BTreeMap;
use std::time::Instant;

use sim::calls::VOICE_M;
use sim::dens::{candidates_area, candidates_building, candidates_prop, site_at, DenState, SiteKey, SiteKind};
use sim::humans::nav::find_path;
use sim::humans::{Alert, Presence};
use sim::map::{MapData, Vec2};
use sim::sabotage::{SabotageKind, Takeover, HOLDOUTS, REACH, TAKEOVER_RADIUS};
use sim::schemes::{templates, Signal};
use sim::species::Species;
use sim::{ActionLog, Command, EventKind, Gait, Recorder, Sim, SimConfig};

/// The bot keeps this far (metres) from any person or pet that is out and about.
const AVOID_M: f32 = 12.0;
/// Longest leg planned in one go (metres); longer trips are walked leg by leg.
const LEG_M: f32 = 45.0;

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

/// The species the soak plays in each preset: the region's own animal from docs/VISION.md.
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
    home_cache: BTreeMap<SiteKey, Option<Vec2>>,
    report: SoakReport,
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

/// Breadth-first route over 2 m cells for when the local visibility-graph search finds nothing (the real way
/// round a long block is more than 20 m off the straight line). Returns waypoints for the first stretch of the
/// way (at most `max_m` metres), or `None` when the target cannot be reached at all.
fn grid_path(map: &MapData, from: Vec2, to: Vec2, max_m: f32) -> Option<Vec<Vec2>> {
    const CELL: f32 = 2.0;
    let (w, h) = ((map.width / CELL).ceil() as i32, (map.height / CELL).ceil() as i32);
    let cell = |p: Vec2| (((p.x / CELL) as i32).clamp(0, w - 1), ((p.y / CELL) as i32).clamp(0, h - 1));
    let centre = |c: (i32, i32)| Vec2::new((c.0 as f32 + 0.5) * CELL, (c.1 as f32 + 0.5) * CELL);
    let idx = |c: (i32, i32)| (c.1 * w + c.0) as usize;
    let (start, goal) = (cell(from), cell(to));
    let mut prev = vec![u32::MAX; (w * h) as usize];
    let mut seen = vec![false; (w * h) as usize];
    let mut q = std::collections::VecDeque::new();
    seen[idx(start)] = true;
    q.push_back(start);
    let mut found = false;
    while let Some(c) = q.pop_front() {
        if c == goal {
            found = true;
            break;
        }
        for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            let n = (c.0 + dx, c.1 + dy);
            if n.0 < 0 || n.1 < 0 || n.0 >= w || n.1 >= h || seen[idx(n)] {
                continue;
            }
            // Free if the cell centre and its corners-on-the-axes are open (keeps clear of walls).
            let p = centre(n);
            if map.is_blocked(p) && n != goal {
                continue;
            }
            seen[idx(n)] = true;
            prev[idx(n)] = idx(c) as u32;
            q.push_back(n);
        }
    }
    if !found {
        return None;
    }
    let mut cells = Vec::new();
    let mut cur = idx(goal);
    while cur != idx(start) {
        cells.push(((cur as i32 % w), (cur as i32 / w)));
        cur = prev[cur] as usize;
    }
    cells.reverse();
    let mut out = Vec::new();
    for (i, c) in cells.iter().enumerate() {
        if (i + 1) as f32 * CELL > max_m {
            break;
        }
        if i % 2 == 1 || i + 1 == cells.len() {
            out.push(centre(*c));
        }
    }
    if out.is_empty() {
        out.push(to);
    }
    Some(out)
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

/// A walkable point from which the den at `site` counts as reached.
fn home_point(map: &MapData, rules: &sim::Rules, site: sim::dens::SiteKey, near: Vec2) -> Vec2 {
    for step in 0..120 {
        let r = step as f32 * 0.5;
        for k in 0..24 {
            let a = k as f32 / 24.0 * std::f32::consts::TAU;
            let q = Vec2::new(near.x + a.cos() * r, near.y + a.sin() * r);
            if !map.is_blocked(q) && site_at(map, q, rules).is_some_and(|s| s.key == site) {
                return q;
            }
        }
    }
    near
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
/// from which it counts as reached. `None` when nothing is left.
fn pick_den(bot: &mut Bot, w: &sim::World, map: &MapData, rules: &sim::Rules, me: Vec2, tick: u64) -> Option<(SiteKey, Vec2)> {
    let dens = &w.modules.dens;
    let mut best: Option<(f32, SiteKey, Vec2)> = None;
    for d in dens.dens.iter().filter(|d| d.is_usable()) {
        if bot.is_unreachable(&Goal::Home(d.site, d.pos), tick) {
            continue;
        }
        let score = dist(d.pos, me) + d.evidence as f32 * 10.0 + if d.state == DenState::Discovered { 800.0 } else { 0.0 };
        if best.map_or(true, |b| score < b.0) {
            best = Some((score, d.site, d.pos));
        }
    }
    // Fresh sites: only the few nearest are worth a look.
    for c in &bot.sites {
        if dens.den_at_site(c.key).is_some() || bot.is_unreachable(&Goal::Home(c.key, c.pos), tick) {
            continue;
        }
        let score = dist(c.pos, me) + if c.near_home { 250.0 } else { 0.0 } + 40.0;
        if best.map_or(true, |b| score < b.0) {
            best = Some((score, c.key, c.pos));
        }
    }
    let (_, key, pos) = best?;
    let at = match bot.home_cache.get(&key) {
        Some(p) => *p,
        None => {
            let p = home_point(map, rules, key, pos);
            let ok = !map.is_blocked(p) && site_at(map, p, rules).is_some_and(|s| s.key == key);
            let p = ok.then_some(p);
            bot.home_cache.insert(key, p);
            p
        }
    };
    match at {
        Some(p) => Some((key, p)),
        None => {
            // No standable spot beside it: never pick it again.
            bot.unreachable.push(((3, site_num(key)), u64::MAX));
            None
        }
    }
}

/// Run the bot. Panics only if the sim does (that is what the soak is for); every sim error is recorded.
pub fn play(cfg: &SoakConfig) -> (SoakReport, ActionLog) {
    let started = Instant::now();
    let mut map = mapgen::load_bundled(&cfg.preset).unwrap_or_else(|e| panic!("preset {}: {e}", cfg.preset));
    map.build_index(); // the bot tests thousands of points per plan
    let explore = explore_points(&map);
    let sim = Sim::new(SimConfig { seed: cfg.seed, species: cfg.species }, map.clone()).expect("bundled preset builds a sim");
    let mut rec = Recorder::new(sim).expect("fresh sim records");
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
        let new_goal = if !repick { bot.goal } else { (|| {
            if sv.thirst >= 0.5 || (pre_bed && sv.thirst >= 0.25) {
                let cost = |s: &sim::survival::WaterSource| {
                    s.reach_distance(map, me) + if s.kind == sim::survival::WaterKind::PetBowl { 150.0 } else { 0.0 } + home_risk(w, s.pos)
                };
                if let Some(i) = sv.water.iter().enumerate().filter(|(i, s)| s.stock > 0 && !bot.is_unreachable(&Goal::Water(*i), tick)).min_by(|a, b| cost(a.1).total_cmp(&cost(b.1))).map(|(i, _)| i) {
                    return Some(Goal::Water(i));
                }
            }
            if sv.hunger >= hunger_at || (pre_bed && sv.hunger >= 0.3) {
                let cost = |s: &sim::survival::FoodSource| {
                    dist(s.pos, me) + if matches!(s.kind, sim::survival::FoodKind::PetBowl | sim::survival::FoodKind::Garden) { 150.0 } else { 0.0 } + home_risk(w, s.pos)
                };
                if let Some(i) = sv.food.iter().enumerate().filter(|(i, s)| s.stock > 0 && rules.can_eat(s.kind) && !bot.is_unreachable(&Goal::Food(*i), tick)).min_by(|a, b| cost(a.1).total_cmp(&cost(b.1))).map(|(i, _)| i) {
                    return Some(Goal::Food(i));
                }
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
            None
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
    let brave = tick < bot.brave_until;
    let rep = repulsion(w, map, me);
    let flee = !brave && (rep.0 * rep.0 + rep.1 * rep.1).sqrt() > 0.05;
    let unit = |x: f32, y: f32| {
        let len = (x * x + y * y).sqrt().max(1e-3);
        (x / len, y / len)
    };
    let mv = |(x, y): (f32, f32), gait: Gait| Command::Move { x: (x * 1000.0) as i16, y: (y * 1000.0) as i16, gait };
    let flee_gait = if sv.stamina > 0.3 { Gait::Run } else { Gait::Walk };
    if arrived {
        bot.route.clear();
        if matches!(goal, Goal::Water(_) | Goal::Food(_)) {
            cmds.push(Command::Interact);
        }
        // Waiting at a crew animal, a den or a home: stand still (a den claims itself; schemes run), unless
        // someone who can see us is coming.
        if flee {
            cmds.push(mv(unit(rep.0, rep.1), flee_gait));
        }
        return cmds;
    }

    // Plan a route to the next leg of the goal now and then.
    if bot.route.is_empty() || tick >= bot.last_plan + 60 || bot.stuck_ticks > 40 {
        bot.last_plan = tick;
        let target = goal_pos(&goal, w, map, explore, me);
        let leg = if dist(me, target) > LEG_M {
            let k = LEG_M / dist(me, target);
            walkable_near(map, Vec2::new(me.x + (target.x - me.x) * k, me.y + (target.y - me.y) * k))
        } else {
            target
        };
        let mut route = find_path(map, me, leg).unwrap_or_default();
        if route.is_empty() {
            match grid_path(map, me, target, LEG_M) {
                Some(r) => route = r,
                None => {
                    // Genuinely walled off from here: leave this goal alone for a while and pick another.
                    bot.unreachable.retain(|(_, until)| *until > tick);
                    bot.unreachable.push((goal_key(&goal), tick + 6000));
                    if let Goal::Explore(_) = goal {
                        bot.explored += 1;
                    }
                    bot.goal = None;
                    bot.report.unreachable_goals += 1;
                }
            }
        }
        if route.is_empty() && bot.stuck_ticks > 40 {
            // No route: wriggle off in a direction that changes with the clock.
            let a = (tick / 60) as f32 * 0.9;
            route = vec![Vec2::new(me.x + a.cos() * 6.0, me.y + a.sin() * 6.0)];
        }
        route.reverse();
        bot.route = route;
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
        cmds.push(mv(d, flee_gait));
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

fn goal_pos(goal: &Goal, w: &sim::World, map: &MapData, explore: &[Vec2], me: Vec2) -> Vec2 {
    let sv = &w.modules.survival;
    let target = match *goal {
        Goal::Water(i) => sv.water.get(i).map(|s| walkable_near(map, s.pos)),
        Goal::Food(i) => sv.food.get(i).map(|s| s.pos),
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

/// Replay a recorded run on a freshly built copy of its map and compare every tick hash.
pub fn verify(preset: &str, log: &ActionLog) -> Result<crate::ReplayReport, crate::ReplayError> {
    let map = mapgen::load_bundled(preset).map_err(|e| crate::ReplayError::Io(e.to_string()))?;
    crate::replay(log, map)
}

/// Furthest an observer can still make us out: sight range scaled by how well lit we are (the sim's own rule:
/// light x motion x (1 - d / range) must clear the vision floor), or its sense of smell, whichever is longer.
fn notice_ring(range: f32, light: f32, smell: f32) -> f32 {
    let vis = (light * 1.25).min(1.25);
    let sight = if vis <= sim::humans::perception::VISION_FLOOR { 0.0 } else { range * (1.0 - sim::humans::perception::VISION_FLOOR / vis) };
    sight.max(smell) + 2.0
}

/// Push away from everyone who could see, hear or smell us: a vector whose length grows from 0 (nobody near) past 1
/// (someone close or already alerted). Rings follow the sim's senses (see `notice_ring`): by day or under a lamp
/// people see us from nearly 20 m with a clear line (buildings block it), in the dark only from a few metres; dogs
/// smell 14 m through walls. A pet already chasing us cannot be outrun, so we head out of its territory instead
/// (it gives up at the edge).
fn repulsion(w: &sim::World, map: &MapData, me: Vec2) -> (f32, f32) {
    use sim::humans::perception::{light_at, Senses};
    let sh = &w.shared;
    let light = light_at(map, &sh.clock, &[], me);
    let (mut rx, mut ry) = (0.0f32, 0.0f32);
    let mut add = |p: Vec2, ring: f32, alerted: bool, through_walls: f32, from: Option<Vec2>| {
        let d = dist(p, me);
        let ring = if alerted { ring + 6.0 } else { ring };
        if d >= ring {
            return;
        }
        if d > through_walls && sim::humans::nav::sight_blocked(map, p, me) {
            return;
        }
        let k = (ring - d) / ring + if alerted { 0.6 } else { 0.0 };
        let src = from.unwrap_or(p);
        let (dx, dy) = (me.x - src.x, me.y - src.y);
        let len = dist(src, me).max(0.3);
        rx += dx / len * k;
        ry += dy / len * k;
    };
    let human = notice_ring(Senses::HUMAN.vision_range, light, 0.0);
    let dog = notice_ring(Senses::DOG.vision_range, (light * Senses::DOG.night_gain).min(1.0), Senses::DOG.smell_range - 2.0);
    let cat = notice_ring(Senses::CAT.vision_range, (light * Senses::CAT.night_gain).min(1.0), Senses::CAT.smell_range);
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
                let dog_like = p.kind == sim::humans::PetKind::Dog;
                if p.mind.alert == Alert::Chasing && dist(b.pos, me) < 6.0 {
                    add(b.pos, 6.5, false, 100.0, Some(p.territory_center));
                } else {
                    add(b.pos, if dog_like { dog } else { cat }, p.mind.alert != Alert::Unaware, 14.0, None);
                }
            }
        }
    }
    (rx, ry)
}
