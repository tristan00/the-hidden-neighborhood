//! The first ten days, played headless by a scripted bot through the public `Command` API only
//! (docs/pacing.md). The bot reads the world the way the client's HUD would (needs, sources, where a
//! den could be, where the crew are) and plays the beats: explore, nearly starve, get spotted, find a
//! den, meet the first animal. It must reach a den and first contact by day 10 without dying.

use std::collections::VecDeque;

use sim::dens::site_at;
use sim::map::{test_map, MapData, Vec2};
use sim::species::Species;
use sim::{Command, EventKind, Gait, Sim, SimConfig};

const DAYS: u32 = 10;
/// The bot keeps this far (metres) from any person or pet that is out and about.
const AVOID_M: f32 = 12.0;

fn dist(a: Vec2, b: Vec2) -> f32 {
    ((a.x - b.x).powi(2) + (a.y - b.y).powi(2)).sqrt()
}

/// Breadth-first path on a 1 m grid over `map.is_blocked`, as waypoints (cell centres).
fn path(map: &MapData, from: Vec2, to: Vec2, avoid: &[Vec2]) -> Vec<Vec2> {
    let (w, h) = (map.width as i32, map.height as i32);
    let cell = |p: Vec2| ((p.x as i32).clamp(0, w - 1), (p.y as i32).clamp(0, h - 1));
    let centre = |c: (i32, i32)| Vec2::new(c.0 as f32 + 0.5, c.1 as f32 + 0.5);
    let (start, goal) = (cell(from), cell(to));
    let mut prev = vec![None::<(i32, i32)>; (w * h) as usize];
    let idx = |c: (i32, i32)| (c.1 * w + c.0) as usize;
    let mut seen = vec![false; (w * h) as usize];
    let mut q = VecDeque::new();
    seen[idx(start)] = true;
    q.push_back(start);
    while let Some(c) = q.pop_front() {
        if c == goal {
            break;
        }
        for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (1, -1), (-1, 1), (-1, -1)] {
            let n = (c.0 + dx, c.1 + dy);
            if n.0 < 0 || n.1 < 0 || n.0 >= w || n.1 >= h || seen[idx(n)] {
                continue;
            }
            if map.is_blocked(centre(n)) && n != goal {
                continue;
            }
            // Keep clear of people and pets (except right around where we already are).
            if n != goal && dist(centre(n), from) > 2.5 && avoid.iter().any(|t| dist(centre(n), *t) < AVOID_M) {
                continue;
            }
            // No cutting corners through a building.
            if dx != 0 && dy != 0 && (map.is_blocked(centre((c.0 + dx, c.1))) || map.is_blocked(centre((c.0, c.1 + dy)))) {
                continue;
            }
            seen[idx(n)] = true;
            prev[idx(n)] = Some(c);
            q.push_back(n);
        }
    }
    let mut out = Vec::new();
    let mut cur = goal;
    if !seen[idx(goal)] {
        return out;
    }
    while cur != start {
        out.push(centre(cur));
        cur = prev[idx(cur)].expect("reached cells have a predecessor");
    }
    out.reverse();
    out
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Goal {
    Water(usize),
    Food(usize),
    Den(Vec2),
    Home(sim::dens::SiteKey, Vec2),
    Crew(usize),
    Explore(usize),
}

#[derive(Default, Debug)]
struct Beats {
    peak_hunger: f32,
    peak_hunger_day: u32,
    first_spotted_day: Option<u32>,
    first_meal_day: Option<u32>,
    den_day: Option<u32>,
    contact_day: Option<u32>,
    captures: u32,
    tricks: Vec<(u32, String)>,
    log: Vec<String>,
}

const EXPLORE: [Vec2; 7] = [
    Vec2::new(100.0, 55.0),
    Vec2::new(98.0, 30.0),
    Vec2::new(60.0, 100.0),
    Vec2::new(30.0, 90.0),
    Vec2::new(140.0, 95.0),
    Vec2::new(110.0, 150.0),
    Vec2::new(40.0, 140.0),
];

/// Play `DAYS` days. `hunger_eat_at` is how hungry the bot lets itself get before it eats.
fn play(seed: u64, species: Species, days: u32) -> (Sim, Beats) {
    let mut sim = Sim::new(SimConfig { seed, species }, test_map()).unwrap();
    let map = test_map();
    let mut beats = Beats::default();
    let mut route: Vec<Vec2> = Vec::new();
    let mut goal: Option<Goal> = None;
    let mut explored = 0usize;
    let mut seen_journal = 0usize;
    let mut last_replan = 0u64;

    while !sim.is_over() && sim.world().shared.clock.day < days {
        let w = sim.world();
        let sh = &w.shared;
        let sv = &w.modules.survival;
        let day = sh.clock.day;
        let me = sh.bodies[&sh.player].pos;
        let rules = sim.rules();
        let hours = sh.species.active_hours();
        let active = sh.clock.is_active(hours);
        let hour = sh.clock.hour();

        // Journal: record the beats.
        for e in &w.shared.journal[seen_journal..] {
            match &e.kind {
                EventKind::AlertChanged { .. } if beats.first_spotted_day.is_none() => {
                    beats.first_spotted_day = Some(day);
                    beats.log.push(format!("day {day} h{hour}: spotted by a person"));
                }
                EventKind::Ate { kind } if beats.first_meal_day.is_none() => {
                    beats.first_meal_day = Some(day);
                    beats.log.push(format!("day {day} h{hour}: first meal ({})", kind.name()));
                }
                EventKind::Den(sim::dens::DenEvent::Claimed { .. }) if beats.den_day.is_none() => {
                    beats.den_day = Some(day);
                    beats.log.push(format!("day {day} h{hour}: den claimed"));
                }
                EventKind::CrewMet { .. } if beats.contact_day.is_none() => {
                    beats.contact_day = Some(day);
                    beats.log.push(format!("day {day} h{hour}: first contact"));
                }
                EventKind::TrickLearned { trick } => {
                    beats.tricks.push((day, trick.clone()));
                    beats.log.push(format!("day {day} h{hour}: learned {trick}"));
                }
                EventKind::Captured { days, cause, .. } => {
                    beats.captures += 1;
                    beats.log.push(format!("day {day} h{hour}: captured ({cause:?}), lost {days} days; at ({:.0},{:.0}) tick {} goal {goal:?}", me.x, me.y, e.tick));
                }
                _ => {}
            }
        }
        seen_journal = w.shared.journal.len();
        if sv.hunger > beats.peak_hunger {
            beats.peak_hunger = sv.hunger;
            beats.peak_hunger_day = day;
        }

        let threats: Vec<Vec2> = w
            .modules
            .humans
            .humans
            .iter()
            .filter(|h| h.presence == sim::humans::Presence::Outside)
            .map(|h| h.id)
            .chain(w.modules.humans.pets.iter().filter(|p| p.presence == sim::humans::Presence::Outside).map(|p| p.id))
            .filter_map(|id| sh.bodies.get(&id).map(|b| b.pos))
            .collect();
        // Anyone out there who has noticed us (curious or worse) and is near enough to matter.
        let alerted: Vec<Vec2> = w
            .modules
            .humans
            .humans
            .iter()
            .filter(|h| h.presence == sim::humans::Presence::Outside && h.mind.alert != sim::humans::Alert::Unaware)
            .filter_map(|h| sh.bodies.get(&h.id).map(|b| b.pos))
            .chain(
                w.modules
                    .humans
                    .pets
                    .iter()
                    .filter(|p| p.presence == sim::humans::Presence::Outside && p.mind.alert != sim::humans::Alert::Unaware)
                    .filter_map(|p| sh.bodies.get(&p.id).map(|b| b.pos)),
            )
            .filter(|p| dist(*p, me) < 30.0)
            .collect();
        let nearest_threat = threats.iter().copied().min_by(|a, b| dist(*a, me).total_cmp(&dist(*b, me)));
        let have_den = w.modules.dens.dens.iter().any(|d| d.is_usable());
        let on_den = sv.den.is_some() && have_den;
        let mut cmds: Vec<Command> = Vec::new();

        if !active {
            // Inactive hours: sleep, in the den if we have one.
            if have_den && !on_den {
                let d = w.modules.dens.dens.iter().find(|d| d.is_usable()).unwrap();
                let at = home_point(&map, rules, d.site, d.pos);
                goal = Some(Goal::Home(d.site, at));
                if route.is_empty() {
                    route = path(&map, me, at, &threats);
                    route.reverse();
                }
            } else {
                cmds.push(Command::SkipToActive);
                goal = None;
                route.clear();
            }
        } else {
            // Active hours: choose a goal.
            let hunger_at = if day < 2 { 0.55 } else { 0.45 };
            let new_goal = if sv.thirst >= 0.5 {
                sv.water.iter().enumerate().filter(|(_, s)| s.stock > 0).min_by(|a, b| a.1.reach_distance(&map, me).total_cmp(&b.1.reach_distance(&map, me))).map(|(i, _)| Goal::Water(i))
            } else {
                None
            }
            .or_else(|| {
                if sv.hunger >= hunger_at {
                    sv.food
                        .iter()
                        .enumerate()
                        .filter(|(_, s)| s.stock > 0 && rules.can_eat(s.kind))
                        .min_by(|a, b| dist(a.1.pos, me).total_cmp(&dist(b.1.pos, me)))
                        .map(|(i, _)| Goal::Food(i))
                } else {
                    None
                }
            })
            .or_else(|| {
                // Day 3 onwards, once fed, find somewhere safe to sleep before the night is out.
                let hours_left = (hours.end_hour() + 24 - hour) % 24;
                if !have_den && (day >= 3 || hours_left <= 2) {
                    let cands = den_candidates(&map, rules, me);
                    cands.first().map(|p| Goal::Den(*p))
                } else {
                    None
                }
            })
            .or_else(|| {
                // From day 6 look for company: the nearest crew animal, asleep or awake.
                if beats.contact_day.is_none() && day >= 6 {
                    w.modules
                        .crew
                        .animals
                        .iter()
                        .enumerate()
                        .filter(|(_, a)| !a.met)
                        .min_by(|a, b| dist(sh.bodies[&a.1.id].pos, me).total_cmp(&dist(sh.bodies[&b.1.id].pos, me)))
                        .map(|(i, _)| Goal::Crew(i))
                } else {
                    None
                }
            });
            let new_goal = new_goal.unwrap_or_else(|| match goal {
                Some(Goal::Explore(i)) if dist(me, EXPLORE[i % EXPLORE.len()]) > 3.0 => Goal::Explore(i),
                Some(Goal::Explore(_)) => {
                    explored += 1;
                    Goal::Explore(explored)
                }
                _ => Goal::Explore(explored),
            });
            // Crew goals follow the animal, so replan now and then.
            let replan = goal != Some(new_goal)
                || route.is_empty()
                || sim.tick() - last_replan > 40;
            if replan {
                goal = Some(new_goal);
                last_replan = sim.tick();
                let target = match new_goal {
                    Goal::Water(i) => nearest_walkable(&map, sv.water[i].pos, sv.water[i].area.map(|a| (a, &map))),
                    Goal::Food(i) => sv.food[i].pos,
                    Goal::Den(p) | Goal::Home(_, p) => p,
                    Goal::Crew(i) => sh.bodies[&w.modules.crew.animals[i].id].pos,
                    Goal::Explore(i) => EXPLORE[i % EXPLORE.len()],
                };
                route = path(&map, me, target, &threats);
                route.reverse();
            }
        }

        // Act on the goal.
        if let (true, Some(g)) = (active || (have_den && !on_den), goal) {
            let arrived = match g {
                Goal::Water(i) => sv.water[i].reach_distance(&map, me) <= rules.tuning.sources.reach_m * 0.8,
                Goal::Food(i) => sv.food[i].reach_distance(me) <= rules.tuning.sources.reach_m * 0.8,
                Goal::Den(_) => site_at(&map, me, rules).is_some(),
                Goal::Home(key, _) => site_at(&map, me, rules).is_some_and(|s| s.key == key),
                Goal::Crew(_) => false,
                Goal::Explore(_) => false,
            };
            if arrived {
                route.clear();
                match g {
                    Goal::Water(_) | Goal::Food(_) => cmds.push(Command::Interact),
                    // Standing still at a den site claims it; nothing to press.
                    _ => {}
                }
            } else {
                while let Some(next) = route.last() {
                    if dist(me, *next) < 0.6 {
                        route.pop();
                    } else {
                        break;
                    }
                }
                if let Some(t) = alerted.iter().copied().min_by(|a, b| dist(*a, me).total_cmp(&dist(*b, me))) {
                    // Spotted: run directly away, then carry on once clear of them.
                    let (dx, dy) = (me.x - t.x, me.y - t.y);
                    let len = (dx * dx + dy * dy).sqrt().max(1e-3);
                    cmds.push(Command::Move { x: (dx / len * 1000.0) as i16, y: (dy / len * 1000.0) as i16, gait: Gait::Run });
                    route.clear();
                } else if let Some(t) = nearest_threat.filter(|t| dist(*t, me) < AVOID_M * 0.7 || route.is_empty() && dist(*t, me) < AVOID_M + 3.0) {
                    // Too close to a person or pet: back away from them.
                    let (dx, dy) = (me.x - t.x, me.y - t.y);
                    let len = (dx * dx + dy * dy).sqrt().max(1e-3);
                    cmds.push(Command::Move { x: (dx / len * 1000.0) as i16, y: (dy / len * 1000.0) as i16, gait: Gait::Walk });
                } else if let Some(next) = route.last() {
                    let (dx, dy) = (next.x - me.x, next.y - me.y);
                    let len = (dx * dx + dy * dy).sqrt().max(1e-3);
                    let gait = if nearest_threat.is_some_and(|t| dist(t, me) < 25.0) { Gait::Sneak } else if sv.stamina > 0.3 { Gait::Run } else { Gait::Walk };
                    cmds.push(Command::Move { x: (dx / len * 1000.0) as i16, y: (dy / len * 1000.0) as i16, gait });
                }
            }
        }
        if std::env::var("BOT_TRACE").is_ok() && sim.tick() % 360 == 0 {
            println!("d{day} h{hour} pos({:.0},{:.0}) goal={goal:?} route={} hunger={:.2} thirst={:.2} fat={:.2} hp={:.2} den={}", me.x, me.y, route.len(), sv.hunger, sv.thirst, sv.fatigue, sv.health, have_den);
        }
        sim.step(&cmds).unwrap();
    }
    (sim, beats)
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
    panic!("no walkable point reaches den {site:?}");
}

fn nearest_walkable(map: &MapData, p: Vec2, area: Option<(usize, &MapData)>) -> Vec2 {
    // Ponds are blocked: aim for the nearest walkable point on the shore.
    if area.is_some() || map.is_blocked(p) {
        for r in 1..40 {
            for k in 0..16 {
                let a = k as f32 / 16.0 * std::f32::consts::TAU;
                let q = Vec2::new(p.x + a.cos() * r as f32, p.y + a.sin() * r as f32);
                if !map.is_blocked(q) {
                    return q;
                }
            }
        }
    }
    p
}

/// Positions where this species could den, nearest first.
fn den_candidates(map: &MapData, rules: &sim::Rules, from: Vec2) -> Vec<Vec2> {
    let mut v: Vec<Vec2> = Vec::new();
    for p in &map.props {
        v.push(p.pos);
    }
    for b in &map.buildings {
        let n = b.footprint.len() as f32;
        let c = Vec2::new(b.footprint.iter().map(|p| p.x).sum::<f32>() / n, b.footprint.iter().map(|p| p.y).sum::<f32>() / n);
        // Stand just outside the south wall.
        let ymin = b.footprint.iter().map(|p| p.y).fold(f32::MAX, f32::min);
        v.push(Vec2::new(c.x, ymin - 0.8));
    }
    v.retain(|p| !map.is_blocked(*p) && site_at(map, *p, rules).is_some());
    v.sort_by(|a, b| dist(*a, from).total_cmp(&dist(*b, from)));
    v
}

/// Run the bot for the first ten days and check every beat of docs/pacing.md.
fn check_first_ten_days(seed: u64) {
    let (sim, b) = play(seed, Species::Raccoon, DAYS);
    let why = format!("seed {seed}: {b:#?}
run summary: {:?}", sim.world().modules.survival.ended);
    assert!(!sim.is_over(), "died before day {DAYS}: {why}");
    assert!(sim.world().shared.clock.day >= DAYS, "stopped early: {why}");
    // Lonely, tense survival: nearly starves (well past hungry, short of starving) ...
    let starving_at = sim.rules().tuning.needs.starving_at;
    assert!(b.peak_hunger >= 0.6 && b.peak_hunger < starving_at, "peak hunger {} should be 0.6..{starving_at}: {why}", b.peak_hunger);
    // ... gets spotted, finds a den, and only then meets the first animal, by about day 10.
    let spotted = b.first_spotted_day.unwrap_or_else(|| panic!("never spotted: {why}"));
    let den = b.den_day.unwrap_or_else(|| panic!("never found a den: {why}"));
    let contact = b.contact_day.unwrap_or_else(|| panic!("never met anyone: {why}"));
    let first_contact_day = sim::pacing::Pacing::bundled().first_contact_day;
    assert!(spotted <= 3, "spotted by day 3, was day {spotted}: {why}");
    assert!(den <= 6, "den by day 6, was day {den}: {why}");
    assert!(contact >= first_contact_day, "the first days are lonely: met someone on day {contact}: {why}");
    assert!(contact <= DAYS, "first contact by day {DAYS}, was day {contact}: {why}");
    assert!(den <= contact, "a den before company: {why}");
    // The den really is one: it is usable and was claimed in the run.
    assert!(sim.world().modules.dens.dens.iter().any(|d| d.is_usable()), "{why}");
    // Tricks: learned by doing, and only ever interactions.
    assert!(!sim.world().modules.tricks.known.is_empty(), "learned at least one trick in ten days: {why}");
    println!("seed {seed}: ok
{}", b.log.join("
"));
}

#[test]
fn first_ten_days_reach_a_den_and_first_contact_without_dying_seed_1() {
    check_first_ten_days(1);
}

#[test]
fn first_ten_days_reach_a_den_and_first_contact_without_dying_seed_3() {
    check_first_ten_days(3);
}

#[test]
fn first_ten_days_reach_a_den_and_first_contact_without_dying_seed_11() {
    check_first_ten_days(11);
}

/// The beats are reproducible: the same seed and the same bot give the same state hash.
#[test]
fn the_scripted_run_is_deterministic() {
    let (a, _) = play(1, Species::Raccoon, 3);
    let (b, _) = play(1, Species::Raccoon, 3);
    assert_eq!(a.state_hash(), b.state_hash());
    assert_eq!(a.tick(), b.tick());
}

#[test]
#[ignore = "survey of seeds for docs/pacing.md; run with --ignored --nocapture"]
fn survey() {
    for seed in 1..=12 {
        let (sim, b) = play(seed, Species::Raccoon, DAYS);
        println!(
            "seed {seed:2}: {} day {:2} peak_hunger {:.2} spotted {:?} den {:?} contact {:?} captures {} tricks {}",
            if sim.is_over() { "DIED " } else { "alive" },
            sim.world().shared.clock.day,
            b.peak_hunger, b.first_spotted_day, b.den_day, b.contact_day, b.captures, b.tricks.len()
        );
    }
}
