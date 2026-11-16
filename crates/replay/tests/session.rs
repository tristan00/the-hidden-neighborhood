use replay::{replay, ReplayError};
use sim::map::test_map;
use sim::species::Species;
use sim::{ActionLog, Command, Gait, Recorder, Sim, SimConfig};

/// Deterministic scripted input (own LCG, independent of the sim RNG).
fn scripted(t: u64) -> Vec<Command> {
    let r = t.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407) >> 33;
    match r % 6 {
        0 => vec![],
        1 => vec![Command::Move { x: 1000, y: 0, gait: Gait::Run }],
        2 => vec![Command::Move { x: -700, y: 700, gait: Gait::Walk }],
        3 => vec![Command::Move { x: 0, y: -1000, gait: Gait::Sneak }],
        4 => vec![Command::Move { x: 1000, y: 1000, gait: Gait::Run }], // normalised
        _ => vec![Command::Move { x: -1000, y: 0, gait: Gait::Run }],
    }
}

/// Keeps the scripted bot in the open park (away from the houses) so it does not get itself killed:
/// a run that ends stops accepting commands, and these tests want ~1.2 full game days.
fn confined(t: u64, pos: sim::map::Vec2) -> Vec<Command> {
    let (tx, ty) = (80.0, 28.0);
    if pos.x < 62.0 || pos.x > 128.0 || pos.y > 42.0 || pos.y < 6.0 {
        let (dx, dy) = (tx - pos.x, ty - pos.y);
        let n = (dx * dx + dy * dy).sqrt().max(1e-3);
        return vec![Command::Move { x: (dx / n * 1000.0) as i16, y: (dy / n * 1000.0) as i16, gait: Gait::Walk }];
    }
    scripted(t)
}

/// Records ~1.2 game days: crosses the active window end, skips, plays on.
fn record_session(seed: u64) -> ActionLog {
    let sim = Sim::new(SimConfig { seed, species: Species::Raccoon }, test_map()).unwrap();
    let mut rec = Recorder::new(sim).unwrap();
    let mut skipped = false;
    for t in 0..6000u64 {
        let w = rec.sim().world().shared.clone();
        let inactive = !w.clock.is_active(w.species.active_hours());
        let mut cmds = confined(t, w.bodies[&w.player].pos);
        if inactive && !skipped {
            cmds.push(Command::SkipToActive);
            skipped = true;
        }
        rec.step(&cmds).unwrap();
    }
    assert!(skipped, "session must exercise the active-hours skip");
    rec.finish().1
}

#[test]
fn replay_reproduces_every_per_tick_hash() {
    let log = record_session(42);
    assert_eq!(log.ticks(), 6000);
    let report = replay(&log, test_map()).unwrap();
    assert_eq!(report.ticks, 6000);
    assert_eq!(report.final_hash, log.hashes.last().copied());
}

#[test]
fn replay_survives_text_round_trip() {
    let log = record_session(7);
    let parsed = ActionLog::parse(&log.to_text()).unwrap();
    assert_eq!(parsed, log);
    replay(&parsed, test_map()).unwrap();
}

#[test]
fn different_seeds_diverge() {
    assert_ne!(record_session(1).hashes, record_session(2).hashes);
}

#[test]
fn tampered_command_is_detected_at_its_tick() {
    let mut log = record_session(42);
    let (tick, cmd) = log.commands.iter_mut().find(|(_, c)| matches!(c, Command::Move { .. })).unwrap();
    let tick = *tick;
    *cmd = Command::Move { x: 5, y: 5, gait: Gait::Sneak };
    match replay(&log, test_map()) {
        Err(ReplayError::HashMismatch { tick: t, .. }) => assert!(t >= tick),
        other => panic!("expected hash mismatch, got {other:?}"),
    }
}

#[test]
fn wrong_map_is_rejected() {
    let log = record_session(42);
    let mut other = test_map();
    other.props[0].pos.x += 1.0;
    assert!(matches!(replay(&log, other), Err(ReplayError::MapMismatch { .. })));
}

#[test]
fn malformed_logs_are_errors() {
    assert!(ActionLog::parse("").is_err());
    assert!(ActionLog::parse("garbage").is_err());
    let log = record_session(3);
    let text = log.to_text();
    // Truncated hashes.
    let cut: String = text.lines().take(text.lines().count() - 1).collect::<Vec<_>>().join("\n");
    assert!(ActionLog::parse(&cut).is_err());
    // Bad gait.
    let bad = text.replacen("run", "fly", 1);
    assert!(ActionLog::parse(&bad).is_err());
}

#[test]
fn sim_errors_are_explicit_and_leave_state_untouched() {
    let mut sim = Sim::new(SimConfig { seed: 1, species: Species::Raccoon }, test_map()).unwrap();
    let before = sim.state_hash();
    // Raccoon starts in its active hours, so skip is refused.
    assert_eq!(sim.step(&[Command::SkipToActive]), Err(sim::SimError::NotInactive));
    assert!(sim.step(&[Command::Move { x: 2000, y: 0, gait: Gait::Walk }]).is_err());
    let m = Command::Move { x: 1, y: 0, gait: Gait::Walk };
    assert!(sim.step(&[m, m]).is_err());
    assert_eq!(sim.state_hash(), before);
    assert_eq!(sim.tick(), 0);
}

#[test]
fn player_cannot_walk_through_a_house_or_off_the_map() {
    let mut sim = Sim::new(SimConfig { seed: 1, species: Species::Raccoon }, test_map()).unwrap();
    // Spawn (100,60); walk west along y=60 toward x=0 then north into the shed/yards.
    for _ in 0..4000 {
        sim.step(&[Command::Move { x: -1000, y: 0, gait: Gait::Run }]).unwrap();
    }
    let p = sim.world().shared.bodies[&sim.world().shared.player].pos;
    assert!(!sim.map().is_blocked(p));
    assert!(p.x >= 0.0);
}

/// A long run that eats, drinks, sleeps and keeps going until the run ends (starvation, capture or the
/// step limit): the `Interact` command round-trips through the log text and replays hash for hash.
#[test]
fn survival_commands_and_the_end_of_a_run_replay_identically() {
    let sim = Sim::new(SimConfig { seed: 5, species: Species::Fox }, test_map()).unwrap();
    let mut rec = Recorder::new(sim).unwrap();
    let mut used = 0;
    for t in 0..40_000u64 {
        if rec.sim().is_over() {
            break;
        }
        let w = rec.sim().world().shared.clone();
        let mut cmds = scripted(t);
        if t % 97 == 0 {
            cmds.push(Command::Interact);
            used += 1;
        }
        if !w.clock.is_active(w.species.active_hours()) {
            cmds.push(Command::SkipToActive);
        }
        rec.step(&cmds).unwrap();
    }
    assert!(used >= 5, "only {used} interacts before the run ended at tick {}", rec.sim().tick());
    assert!(rec.sim().is_over(), "this reckless bot is expected to end its run (second capture)");
    let log = rec.finish().1;
    assert!(log.commands.iter().any(|(_, c)| *c == Command::Interact));
    let text = log.to_text();
    assert!(text.contains(" use\n"));
    let parsed = ActionLog::parse(&text).unwrap();
    assert_eq!(parsed, log);
    let report = replay(&parsed, test_map()).unwrap();
    assert_eq!(report.ticks, log.ticks());
}
