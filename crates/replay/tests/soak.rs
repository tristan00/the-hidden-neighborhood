//! Full-season soak: the headless bot (`replay::soak`) plays every bundled preset through the real `Command`
//! API, and each run is replayed from its action log on a freshly built map, hash for hash.
//!
//! * `every_preset_soak_runs_and_replays_identically` - all six presets, run to the end of the run (the bot
//!   dies, takes over or finishes the 60 days), in parallel; no panic, no refused command, replay identical.
//! * `full_seasons_on_the_test_map_reach_the_late_game` - 60-day seasons on the small test map, where the
//!   bot lives long enough to meet the crew, pitch raids, sabotage and take over.
//! * `soak_is_deterministic` - the same seed gives the same log twice.
//! * `spawn_is_in_the_big_open_stretch_of_every_preset` - regression for the Berlin courtyard spawn.
//!
//! Long runs: `SOAK_DAYS=60 SOAK_SEEDS=8 cargo test -p replay --release --test soak -- --ignored --nocapture`
//! plays 8 seeds per preset and prints every report (this is how docs/balance.md was measured).

use replay::soak::{play, species_for, verify, SoakConfig, SoakReport};
use sim::map::Vec2;
use sim::ActionLog;

/// Hard stop so a bot that survives for a long time cannot make the suite unbounded (about 11 game days; the bot now survives far longer on every preset, so a full 60-day season no longer fits).
const TICK_CAP: u64 = 100_000;
/// The sim must stay far inside the 50 ms a 20 Hz tick allows: mean microseconds per tick, whole run.
const BUDGET_US_PER_TICK: f64 = 25_000.0;

/// Walkers that cannot reach a goal are journalled once per unreachable region pair, not every few ticks.
const MAX_ROUTE_FAILED: u32 = 100;

fn env_u32(name: &str, default: u32) -> u32 {
    std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(default)
}

fn run(preset: &str, seed: u64, days: u32, cap: Option<u64>) -> (SoakReport, ActionLog) {
    play(&SoakConfig { preset: preset.to_string(), species: species_for(preset), seed, max_days: days, max_ticks: cap })
}

fn check(report: &SoakReport, log: &ActionLog) {
    let why = format!("{report:#?}");
    assert!(report.ticks > 0, "no ticks played: {why}");
    assert_eq!(log.ticks(), report.ticks, "log length: {why}");
    assert!(
        report.route_failed_events <= MAX_ROUTE_FAILED,
        "{} RouteFailed events (route cache should stop the storms): {why}",
        report.route_failed_events
    );
    assert!(report.rejected_commands.is_empty(), "the bot sent commands the sim refused: {why}");
    let rep = verify(&report.preset, log)
        .unwrap_or_else(|e| panic!("replay of {} seed {} diverged: {e}\n{why}", report.preset, report.seed));
    assert_eq!(rep.ticks, report.ticks);
    assert_eq!(rep.final_hash, Some(report.final_hash), "replay ends on the recorded state: {why}");
    assert!(
        report.micros_per_tick() < BUDGET_US_PER_TICK,
        "{:.0} us/tick is over the budget: {why}",
        report.micros_per_tick()
    );
}

#[test]
fn every_preset_soak_runs_and_replays_identically() {
    let seed = env_u32("SOAK_SEED", 1) as u64;
    let days = env_u32("SOAK_DAYS", 60);
    let results: Vec<(SoakReport, ActionLog)> = std::thread::scope(|s| {
        let handles: Vec<_> =
            mapgen::presets::PRESETS.iter().map(|p| s.spawn(move || run(p.name, seed, days, Some(TICK_CAP)))).collect();
        handles.into_iter().map(|h| h.join().expect("soak thread panicked: a preset made the sim panic")).collect()
    });
    assert_eq!(results.len(), 6);
    for (report, log) in &results {
        check(report, log);
        println!(
            "{:<24} {:<8} {:>8} ticks, day {:>2}, {:<28} {:>6.0} us/tick, milestones {:?}",
            report.preset,
            report.species,
            report.ticks,
            report.last_day,
            report.outcome.as_deref().unwrap_or("stopped at the tick cap"),
            report.micros_per_tick(),
            report.milestones
        );
    }
}

#[test]
fn full_seasons_on_the_test_map_reach_the_late_game() {
    let seeds: Vec<u64> = (1..=12).collect();
    let results: Vec<(SoakReport, ActionLog)> = std::thread::scope(|s| {
        let handles: Vec<_> = seeds.iter().map(|seed| s.spawn(move || run("test-map", *seed, 60, None))).collect();
        handles.into_iter().map(|h| h.join().expect("soak thread panicked")).collect()
    });
    let mut late = 0;
    for (report, log) in &results {
        check(report, log);
        // Every run ends: death, takeover or the 60th day, never the bot giving up.
        let end = report.outcome.as_deref().unwrap_or_else(|| panic!("run did not end: {report:#?}"));
        if report.milestones.contains_key("first_sabotage") {
            late += 1;
        }
        println!("seed {:>2}: day {:>2} {end}; milestones {:?}", report.seed, report.last_day, report.milestones);
    }
    // The whole chain is reachable through the Command API: meet, pitch, succeed, sabotage, take over.
    assert!(late >= 3, "only {late} of {} seeds got as far as sabotage", results.len());
    assert!(
        results.iter().any(|(r, _)| r.outcome.as_deref().is_some_and(|o| o.starts_with("Takeover"))),
        "no seed finished with the takeover"
    );
}

#[test]
fn soak_is_deterministic() {
    let (a, la) = run("test-map", 3, 60, None);
    let (b, lb) = run("test-map", 3, 60, None);
    assert_eq!(la, lb, "same seed, same commands and hashes");
    assert_eq!(a.final_hash, b.final_hash);
    // And the text form of a whole season round-trips and replays.
    let parsed = ActionLog::parse(&la.to_text()).expect("a season log parses");
    assert_eq!(parsed, la);
    verify("test-map", &parsed).expect("parsed log replays");
    // A different seed is a different season.
    let (_, lc) = run("test-map", 4, 60, None);
    assert_ne!(la.hashes, lc.hashes);
}

#[test]
fn replaying_a_soak_log_on_the_wrong_map_or_with_a_flipped_command_fails() {
    let (report, log) = run("test-map", 3, 60, None);
    assert!(verify("toronto-annex", &log).is_err(), "a log must not replay on another map");
    let mut bad = log.clone();
    let i = bad.commands.iter().position(|(_, c)| matches!(c, sim::Command::Move { .. })).expect("the bot moved");
    bad.commands[i].1 = sim::Command::Move { x: 3, y: 3, gait: sim::Gait::Sneak };
    assert!(
        matches!(verify("test-map", &bad), Err(replay::ReplayError::HashMismatch { .. })),
        "a changed command must show up as a hash mismatch ({} ticks)",
        report.ticks
    );
}

#[test]
fn spawn_is_in_the_big_open_stretch_of_every_preset() {
    for p in mapgen::presets::PRESETS {
        let map = mapgen::load_bundled(p.name).unwrap();
        assert!(!map.is_blocked(map.spawn), "{}: spawn is blocked", p.name);
        // Flood fill 1 m cells from the spawn: it must reach a real neighbourhood, not a sealed courtyard.
        let (w, h) = (map.width as i32, map.height as i32);
        let mut seen = vec![false; (w * h) as usize];
        let mut stack = vec![(map.spawn.x as i32, map.spawn.y as i32)];
        seen[(stack[0].1 * w + stack[0].0) as usize] = true;
        let mut n = 0;
        while let Some((x, y)) = stack.pop() {
            n += 1;
            for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let (nx, ny) = (x + dx, y + dy);
                if nx < 0
                    || ny < 0
                    || nx >= w
                    || ny >= h
                    || seen[(ny * w + nx) as usize]
                    || map.is_blocked(Vec2::new(nx as f32 + 0.5, ny as f32 + 0.5))
                {
                    continue;
                }
                seen[(ny * w + nx) as usize] = true;
                stack.push((nx, ny));
            }
        }
        assert!(n > 20_000, "{}: the spawn only reaches {n} square metres of open ground", p.name);
    }
}

#[test]
fn obstacle_index_agrees_with_the_plain_scan_on_every_preset() {
    for p in mapgen::presets::PRESETS {
        let mut map = mapgen::load_bundled(p.name).unwrap();
        map.build_index();
        let mut x = 0x2545_f491_4f6c_dd1du64;
        let mut next = || {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 11) as f32 / (1u64 << 53) as f32
        };
        for _ in 0..40_000 {
            // Includes points a little outside the map.
            let q = Vec2::new(next() * (map.width + 20.0) - 10.0, next() * (map.height + 20.0) - 10.0);
            assert_eq!(map.is_blocked(q), map.is_blocked_scan(q), "{}: index and scan disagree at {q:?}", p.name);
        }
    }
}

/// Seeds x presets, reports printed: the measurement behind docs/balance.md.
#[test]
#[ignore = "long: plays SOAK_SEEDS seeds per preset (default 8)"]
fn survey() {
    let seeds = env_u32("SOAK_SEEDS", 8) as u64;
    let days = env_u32("SOAK_DAYS", 60);
    let mut names: Vec<&str> = mapgen::presets::PRESETS.iter().map(|p| p.name).collect();
    names.push("test-map");
    for name in names {
        let results: Vec<(SoakReport, ActionLog)> = std::thread::scope(|s| {
            let handles: Vec<_> = (1..=seeds).map(|seed| s.spawn(move || run(name, seed, days, None))).collect();
            handles.into_iter().map(|h| h.join().expect("soak thread panicked")).collect()
        });
        for (r, l) in &results {
            check(r, l);
            println!(
                "SURVEY {name} seed {} day {} ticks {} outcome {:?} us/tick {:.0} route_failed {} captures {} crew {} cred {:.1} pitched {} won {} sabotages {} left {}/{} milestones {:?}",
                r.seed,
                r.last_day,
                r.ticks,
                r.outcome,
                r.micros_per_tick(),
                r.route_failed_events,
                r.captures,
                r.crew_met,
                r.cred,
                r.pitched,
                r.schemes_succeeded,
                r.sabotages,
                r.households_left,
                r.households,
                r.milestones
            );
        }
    }
}
