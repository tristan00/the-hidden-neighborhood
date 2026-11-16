//! The first ten days, played headless by a scripted bot through the public `Command` API only
//! (docs/pacing.md). The bot reads the world the way the client's HUD would (needs, sources, where a
//! den could be, where the crew are) and plays the beats: explore, nearly starve, get spotted, find a
//! den, meet the first animal. It must reach a den and first contact by day 10 without dying.

use std::collections::VecDeque;

use sim::clock::TICKS_PER_HOUR;
use sim::dens::site_at;
use sim::map::{test_map, MapData, Vec2};
use sim::species::Species;
use sim::survival::{FoodKind, RunOutcome};
use sim::{Command, EventKind, Gait, Sim, SimConfig};

const DAYS: u32 = 10;

fn dist(a: Vec2, b: Vec2) -> f32 {
    ((a.x - b.x).powi(2) + (a.y - b.y).powi(2)).sqrt()
}

/// Breadth-first path on a 1 m grid over `map.is_blocked`, as waypoints (cell centres).
fn path(map: &MapData, from: Vec2, to: Vec2) -> Vec<Vec2> {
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
    let mut still_ticks = 0u32;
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
                EventKind::Captured { days, .. } => {
                    beats.captures += 1;
                    beats.log.push(format!("day {day} h{hour}: captured, lost {days} days"));
                }
                _ => {}
            }
        }
        seen_journal = w.shared.journal.len();
        if sv.hunger > beats.peak_hunger {
            beats.peak_hunger = sv.hunger;
            beats.peak_hunger_day = day;
        }

        let have_den = w.modules.dens.dens.iter().any(|d| d.is_usable());
        let on_den = sv.den.is_some() && have_den;
        let mut cmds: Vec<Command> = Vec::new();

        if !active {
            // Inactive hours: sleep, in the den if we have one.
            if have_den && !on_den {
                goal = Some(Goal::Den(w.modules.dens.dens.iter().find(|d| d.is_usable()).unwrap().pos));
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
                if !have_den && day >= 3 {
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
                || (matches!(new_goal, Goal::Crew(_) | Goal::Food(_) | Goal::Water(_)) && sim.tick() - last_replan > 40);
            if replan {
                goal = Some(new_goal);
                last_replan = sim.tick();
                let target = match new_goal {
                    Goal::Water(i) => nearest_walkable(&map, sv.water[i].pos, sv.water[i].area.map(|a| (a, &map))),
                    Goal::Food(i) => sv.food[i].pos,
                    Goal::Den(p) => p,
                    Goal::Crew(i) => sh.bodies[&w.modules.crew.animals[i].id].pos,
                    Goal::Explore(i) => EXPLORE[i % EXPLORE.len()],
                };
                route = path(&map, me, target);
                route.reverse();
            }
        }

        // Act on the goal.
        if let (true, Some(g)) = (active || (have_den && !on_den), goal) {
            let arrived = match g {
                Goal::Water(i) => sv.water[i].reach_distance(&map, me) <= rules.tuning.sources.reach_m * 0.8,
                Goal::Food(i) => sv.food[i].reach_distance(me) <= rules.tuning.sources.reach_m * 0.8,
                Goal::Den(_) => site_at(&map, me, rules).is_some(),
                Goal::Crew(_) => false,
                Goal::Explore(_) => false,
            };
            if arrived {
                route.clear();
                match g {
                    Goal::Water(_) | Goal::Food(_) => cmds.push(Command::Interact),
                    Goal::Den(_) => {
                        still_ticks += 1;
                    }
                    _ => {}
                }
            } else {
                still_ticks = 0;
                while let Some(next) = route.last() {
                    if dist(me, *next) < 0.6 {
                        route.pop();
                    } else {
                        break;
                    }
                }
                if let Some(next) = route.last() {
                    let (dx, dy) = (next.x - me.x, next.y - me.y);
                    let len = (dx * dx + dy * dy).sqrt().max(1e-3);
                    let gait = if sv.stamina > 0.3 && dist(me, *next) < 40.0 { Gait::Run } else { Gait::Walk };
                    cmds.push(Command::Move { x: (dx / len * 1000.0) as i16, y: (dy / len * 1000.0) as i16, gait });
                }
            }
        }
        if std::env::var("BOT_TRACE").is_ok() && sim.tick() % 360 == 0 {
            println!("d{day} h{hour} pos({:.0},{:.0}) goal={goal:?} route={} hunger={:.2} thirst={:.2} fat={:.2} hp={:.2} den={}", me.x, me.y, route.len(), sv.hunger, sv.thirst, sv.fatigue, sv.health, have_den);
        }
        let _ = (TICKS_PER_HOUR, FoodKind::Bin, RunOutcome::SeasonComplete);
        let _ = still_ticks;
        sim.step(&cmds).unwrap();
    }
    (sim, beats)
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

#[test]
fn bot_probe() {
    for seed in 1..=1 {
        let (sim, b) = play(seed, Species::Raccoon, DAYS);
        println!("{:?}", sim.world().modules.survival.ended);
        println!("seed {seed}: over={} day={} {:?}", sim.is_over(), sim.world().shared.clock.day, b);
    }
}
