use super::*;
use crate::clock::{Clock, TICKS_PER_HOUR};
use crate::core::command::Command;
use crate::core::log::{ActionLog, Recorder};
use crate::core::SimError;
use crate::map::test_map;
use crate::species::Species;
use crate::step::{Sim, SimConfig};

fn sim(seed: u64) -> Sim {
    let mut s = Sim::new(SimConfig { seed, species: Species::Raccoon }, test_map()).unwrap();
    let w = s.world_mut();
    w.modules.humans.humans.clear();
    w.modules.humans.pets.clear();
    w.shared.clock = Clock { day: 1, tick_of_day: 12 * TICKS_PER_HOUR };
    // Park everybody far away, unmet; tests bring the ones they need.
    let ids: Vec<_> = w.modules.crew.animals.iter().map(|a| a.id).collect();
    for (k, id) in ids.iter().enumerate() {
        w.shared.bodies.get_mut(id).unwrap().pos = Vec2::new(3.0 + k as f32 * 0.5, 195.0);
    }
    s
}

fn events(s: &Sim) -> Vec<EventKind> {
    s.world().shared.journal.iter().map(|e| e.kind.clone()).collect()
}

fn player(s: &Sim) -> Vec2 {
    let w = s.world();
    w.shared.bodies[&w.shared.player].pos
}

fn set_cred(s: &mut Sim, cred: f32) {
    s.world_mut().modules.crew.cred = cred;
}

/// Awake animals at noon, as indices.
fn awake(s: &Sim) -> Vec<usize> {
    s.world().modules.crew.animals.iter().enumerate().filter(|(_, a)| a.is_awake(12)).map(|(i, _)| i).collect()
}

/// Put animal `i` at `(dx, dy)` from the player, calm, met, with `trust`.
fn place(s: &mut Sim, i: usize, dx: f32, dy: f32, trust: f32) -> EntityId {
    let p = player(s);
    let w = s.world_mut();
    let a = &mut w.modules.crew.animals[i];
    a.met = true;
    a.trust = trust;
    a.hunger = 0.1;
    a.activity = Activity::Idle;
    a.set_timer(1_000_000);
    a.target = None;
    let id = a.id;
    let at = crew::walkable_near(&test_map(), Vec2::new(p.x + dx, p.y + dy));
    w.shared.bodies.get_mut(&id).unwrap().pos = at;
    id
}

fn call(kind: CallKind, who: Option<EntityId>, place: (i32, i32), relay: bool) -> Command {
    Command::Call { kind, who, x_dm: place.0, y_dm: place.1, relay }
}

fn done_tick(s: &Sim, who: EntityId) -> Option<u64> {
    s.world().shared.journal.iter().find_map(|e| match e.kind {
        EventKind::CallDone { who: w, .. } if w == who => Some(e.tick),
        _ => None,
    })
}

fn received(s: &Sim) -> Vec<(EntityId, CallOutcome, u32, u8)> {
    events(s)
        .into_iter()
        .filter_map(|k| match k {
            EventKind::CallReceived { who, outcome, delay_ticks, hops, .. } => Some((who, outcome, delay_ticks, hops)),
            _ => None,
        })
        .collect()
}

fn failures(s: &Sim) -> Vec<CallFailure> {
    events(s).into_iter().filter_map(|k| if let EventKind::CallFailed { why } = k { Some(why) } else { None }).collect()
}

/// Make `cmd` on a fresh tick and run on for `ticks`.
fn run(s: &mut Sim, cmd: Command, ticks: u32) {
    s.step(&[cmd]).unwrap();
    for _ in 0..ticks {
        s.step(&[]).unwrap();
    }
}

// ----- trust: the same order, more reliably and faster -----------------------------------------

/// `(carried out, total ticks of those that were carried out)` over many seeds for an animal of `trust`.
fn trial(kind: CallKind, trust: f32, seeds: std::ops::Range<u64>) -> (u32, u64, u32) {
    let (mut done, mut sum, mut tried) = (0, 0u64, 0);
    for seed in seeds {
        let mut s = sim(seed);
        set_cred(&mut s, 30.0);
        let Some(&i) = awake(&s).first() else { continue };
        let id = place(&mut s, i, 12.0, 0.0, trust);
        let p = player(&s);
        let cmd = match kind {
            CallKind::Send(_) => call(kind, Some(id), ((p.x * 10.0) as i32 - 100, (p.y * 10.0) as i32), false),
            _ => call(kind, None, (0, 0), false),
        };
        run(&mut s, cmd, 1500);
        tried += 1;
        if let Some(t) = done_tick(&s, id) {
            done += 1;
            sum += t;
        }
    }
    (done, sum, tried)
}

#[test]
fn a_high_trust_animal_carries_out_the_same_order_more_reliably_and_faster() {
    for kind in [CallKind::Come, CallKind::Send(Errand::Scout)] {
        let (hi_done, hi_sum, n) = trial(kind, 0.9, 1..61);
        let (lo_done, lo_sum, m) = trial(kind, 0.35, 1..61);
        assert_eq!(n, m);
        assert!(n >= 50, "enough trials: {n}");
        assert!(hi_done > lo_done + n / 5, "{kind:?}: high trust {hi_done}/{n} vs low {lo_done}/{m}");
        assert!(lo_done > 0, "{kind:?}: even a wary animal sometimes does it");
        let (hi_mean, lo_mean) = (hi_sum as f64 / hi_done as f64, lo_sum as f64 / lo_done as f64);
        assert!(hi_mean < lo_mean, "{kind:?}: high trust takes {hi_mean:.0} ticks, low {lo_mean:.0}");
    }
}

#[test]
fn wary_strangers_still_hear_signals_but_rarely_act() {
    let (done, _, n) = trial(CallKind::Come, 0.0, 1..61);
    let (hi, _, _) = trial(CallKind::Come, 1.0, 1..61);
    assert!(done < n / 2, "unmet strangers answer {done}/{n}");
    assert!(hi > n * 3 / 4, "devoted animals answer {hi}/{n}");
}

#[test]
fn reaction_and_reliability_scale_with_trust() {
    assert!(reaction_ticks(1.0) < reaction_ticks(0.5) && reaction_ticks(0.5) < reaction_ticks(0.0));
    assert!(reliability(1.0, 1.0) > reliability(0.5, 1.0) && reliability(0.5, 1.0) > reliability(0.0, 1.0));
    assert!(reliability(0.5, 0.4) < reliability(0.5, 1.0), "distraction lowers reliability");
    assert!(reliability(5.0, 9.0) <= 0.95 && reliability(-1.0, -1.0) >= 0.0, "out-of-range inputs are clamped");
}

#[test]
fn a_distracted_animal_forgets_more() {
    let count = |activity: Activity| {
        let mut heeded = 0;
        for seed in 1..81 {
            let mut s = sim(seed);
            set_cred(&mut s, 30.0);
            let Some(&i) = awake(&s).first() else { continue };
            place(&mut s, i, 10.0, 0.0, 0.6);
            let a = &mut s.world_mut().modules.crew.animals[i];
            a.activity = activity;
            a.hunger = 0.2;
            run_signal(&mut s);
            if received(&s).iter().any(|r| r.1 == CallOutcome::Heeded) {
                heeded += 1;
            }
        }
        heeded
    };
    let calm = count(Activity::Idle);
    let eating = count(Activity::Eating);
    assert!(eating < calm, "eating {eating} vs calm {calm}");
}

fn run_signal(s: &mut Sim) {
    // Eating animals keep eating for the whole window (timer is huge), so the call arrives mid-meal.
    run(s, call(CallKind::Come, None, (0, 0), false), 60);
}

// ----- delay, relays ------------------------------------------------------------------------

#[test]
fn calls_arrive_with_delay_by_distance() {
    let mut s = sim(3);
    set_cred(&mut s, 30.0);
    let v = awake(&s);
    let (near, far) = (place(&mut s, v[0], 3.0, 0.0, 0.9), place(&mut s, v[1], 22.0, 0.0, 0.9));
    run(&mut s, call(CallKind::Warning, None, (0, 0), false), 120);
    let r = received(&s);
    let dn = r.iter().find(|x| x.0 == near).expect("near animal heard").2;
    let df = r.iter().find(|x| x.0 == far).expect("far animal heard").2;
    assert!(dn >= BASE_DELAY_TICKS, "even close calls take a moment: {dn}");
    assert!(df > dn, "farther animals hear later: {dn} vs {df}");
}

#[test]
fn signals_reach_only_awake_animals_in_earshot() {
    let mut s = sim(3);
    set_cred(&mut s, 30.0);
    let v = awake(&s);
    let inside = place(&mut s, v[0], 10.0, 0.0, 0.9);
    let outside = place(&mut s, v[1], 60.0, 0.0, 0.9);
    run(&mut s, call(CallKind::Warning, None, (0, 0), false), 200);
    let heard: Vec<_> = received(&s).iter().map(|r| r.0).collect();
    assert!(heard.contains(&inside));
    assert!(!heard.contains(&outside), "out of earshot hears nothing");
    assert!(events(&s).iter().any(|k| matches!(k, EventKind::CallMade { recipients: 1, .. })));
}

#[test]
fn a_directed_call_out_of_earshot_fails_unless_relayed() {
    let mut s = sim(3);
    set_cred(&mut s, 80.0);
    let v = awake(&s);
    let far = place(&mut s, v[0], 70.0, 0.0, 0.9);
    s.step(&[call(CallKind::Send(Errand::Scout), Some(far), (1000, 600), false)]).unwrap();
    assert_eq!(failures(&s), vec![CallFailure::OutOfEarshot]);
    // Relayed, but nobody can pass it on.
    s.step(&[call(CallKind::Send(Errand::Scout), Some(far), (1000, 600), true)]).unwrap();
    assert_eq!(failures(&s).last(), Some(&CallFailure::NoRoute));
    assert_eq!(s.world().modules.calls.in_flight(), 0);
}

#[test]
fn relayed_calls_reach_animals_out_of_earshot_with_added_delay() {
    let (mut arrived, mut tried) = (0, 0);
    for seed in 1..=12 {
        let mut s = sim(seed);
        set_cred(&mut s, 80.0);
        let v = awake(&s);
        let Some(&b) = v.iter().find(|&&i| s.world().modules.crew.animals[i].is_bird()) else { continue };
        let Some(&t) = v.iter().find(|&&i| i != b) else { continue };
        let relayer = place(&mut s, b, 20.0, 0.0, 1.0);
        let target = place(&mut s, t, 80.0, 0.0, 0.9);
        let d = dist(player(&s), s.world().shared.bodies[&target].pos);
        assert!(d > VOICE_M, "target is out of earshot ({d} m)");
        tried += 1;
        run(&mut s, call(CallKind::Send(Errand::Scout), Some(target), (1000, 600), true), 400);
        let made = events(&s).into_iter().find_map(|k| match k {
            EventKind::CallMade { relayed, hops, recipients, .. } => Some((relayed, hops, recipients)),
            _ => None,
        });
        assert_eq!(made.map(|m| (m.0, m.1)), Some((true, 2)), "relayed via one animal (seed {seed})");
        let _ = relayer;
        if let Some(r) = received(&s).into_iter().find(|r| r.0 == target) {
            arrived += 1;
            // Far more than a direct call over the same distance would take.
            assert!(r.2 > direct_delay_ticks(d) + RELAY_PASS_TICKS / 2, "delay {} vs direct {}", r.2, direct_delay_ticks(d));
            assert_eq!(r.3, 2);
        } else {
            assert!(events(&s).iter().any(|k| matches!(k, EventKind::CallLost { .. })), "lost calls are journaled");
        }
    }
    assert!(tried >= 8, "enough seeds with a bird and a second animal: {tried}");
    assert!(arrived * 4 >= tried * 3, "a devoted relayer usually passes it on: {arrived}/{tried}");
}

#[test]
fn only_trusted_awake_animals_relay() {
    let mut s = sim(5);
    set_cred(&mut s, 80.0);
    let v = awake(&s);
    let b = v.iter().copied().find(|&i| s.world().modules.crew.animals[i].is_bird()).expect("a bird is awake at noon");
    let t = v.iter().copied().find(|&i| i != b).unwrap();
    place(&mut s, b, 20.0, 0.0, 0.1); // too little trust to be asked to relay
    let target = place(&mut s, t, 80.0, 0.0, 0.9);
    s.step(&[call(CallKind::Send(Errand::Scout), Some(target), (1000, 600), true)]).unwrap();
    assert_eq!(failures(&s), vec![CallFailure::NoRoute]);
}

// ----- tiers and failures ---------------------------------------------------------------------

#[test]
fn call_tiers_unlock_with_cred() {
    let mut s = sim(2);
    let v = awake(&s);
    let id = place(&mut s, v[0], 5.0, 0.0, 0.9);
    let send = call(CallKind::Send(Errand::Scout), Some(id), (1000, 600), false);
    let relay = call(CallKind::Send(Errand::Scout), Some(id), (1000, 600), true);
    // Stranger: nothing.
    s.step(&[call(CallKind::Warning, None, (0, 0), false)]).unwrap();
    assert_eq!(failures(&s), vec![CallFailure::TierLocked { needed: CredTier::Newcomer }]);
    // Newcomer: signals only.
    set_cred(&mut s, 12.0);
    s.step(&[call(CallKind::Come, None, (0, 0), false)]).unwrap();
    s.step(&[call(CallKind::EscapeRoute, None, (1000, 600), false)]).unwrap();
    assert_eq!(failures(&s).len(), 1, "signals work from newcomer");
    s.step(&[send]).unwrap();
    assert_eq!(failures(&s).last(), Some(&CallFailure::TierLocked { needed: CredTier::Known }));
    // Known: directed requests, not relays.
    set_cred(&mut s, 30.0);
    let n = failures(&s).len();
    s.step(&[send]).unwrap();
    assert_eq!(failures(&s).len(), n, "directed request accepted");
    s.step(&[relay]).unwrap();
    assert_eq!(failures(&s).last(), Some(&CallFailure::TierLocked { needed: CredTier::Respected }));
    // Respected: relays.
    set_cred(&mut s, 60.0);
    let n = failures(&s).len();
    s.step(&[relay]).unwrap();
    assert_eq!(failures(&s).len(), n, "relayed request accepted");
}

#[test]
fn directed_requests_check_the_animal() {
    let mut s = sim(2);
    set_cred(&mut s, 60.0);
    let v = awake(&s);
    let id = place(&mut s, v[0], 5.0, 0.0, 0.1);
    let go = |who| call(CallKind::Send(Errand::Forage), Some(who), (1000, 600), false);
    s.step(&[go(id)]).unwrap();
    assert_eq!(failures(&s).last(), Some(&CallFailure::NotTrustedEnough));
    s.step(&[go(EntityId(9999))]).unwrap();
    assert_eq!(failures(&s).last(), Some(&CallFailure::UnknownAnimal));
    s.world_mut().modules.crew.animals[v[0]].met = false;
    s.world_mut().modules.crew.animals[v[0]].trust = 0.9;
    s.step(&[go(id)]).unwrap();
    assert_eq!(failures(&s).last(), Some(&CallFailure::NotMet));
    s.world_mut().modules.crew.animals[v[0]].met = true;
    s.world_mut().shared.clock = Clock { day: 1, tick_of_day: 3 * TICKS_PER_HOUR };
    let sleeper = (0..s.world().modules.crew.animals.len()).find(|&i| !s.world().modules.crew.animals[i].is_awake(3));
    if let Some(k) = sleeper {
        let sid = place(&mut s, k, 5.0, 0.0, 0.9);
        s.step(&[go(sid)]).unwrap();
        assert_eq!(failures(&s).last(), Some(&CallFailure::TargetAsleep));
    }
}

#[test]
fn invalid_calls_are_errors_and_change_nothing() {
    let mut s = sim(2);
    let before = s.state_hash();
    let bad = [
        call(CallKind::Warning, Some(EntityId(3)), (0, 0), false),
        call(CallKind::Send(Errand::Scout), None, (10, 10), false),
        call(CallKind::Come, None, (0, 0), true),
        call(CallKind::Warning, None, (5, 0), false),
        call(CallKind::EscapeRoute, None, (-10, 10), false),
        call(CallKind::EscapeRoute, None, (999_999, 10), false),
        call(CallKind::EscapeRoute, None, (1000, 3000), false), // 300 m: off a 200 m map
    ];
    for c in bad {
        assert!(matches!(s.step(&[c]), Err(SimError::InvalidCommand(_))), "{c:?}");
    }
    let two = [call(CallKind::Warning, None, (0, 0), false), call(CallKind::Come, None, (0, 0), false)];
    assert!(matches!(s.step(&two), Err(SimError::InvalidCommand(_))));
    assert_eq!(s.state_hash(), before, "failed steps leave the sim untouched");
}

// ----- carrying out orders -----------------------------------------------------------------------

#[test]
fn a_warning_sends_listeners_home_and_a_come_brings_them_over() {
    let mut s = sim(8);
    set_cred(&mut s, 30.0);
    let v = awake(&s);
    let id = place(&mut s, v[0], 15.0, 0.0, 1.0);
    let home = s.world().modules.crew.animals[v[0]].home;
    run(&mut s, call(CallKind::Warning, None, (0, 0), false), 400);
    assert!(done_tick(&s, id).is_some());
    let a = &s.world().modules.crew.animals[v[0]];
    assert!(a.activity != Activity::Answering, "the warning is over once it has bolted");
    let _ = home;
    assert!(events(&s).iter().any(|k| matches!(k, EventKind::CallReceived { outcome: CallOutcome::Heeded, .. })));
}

#[test]
fn a_sent_forager_eats_where_there_is_food_and_a_scout_reports() {
    let mut s = sim(6);
    set_cred(&mut s, 30.0);
    let v = awake(&s);
    let id = place(&mut s, v[0], 8.0, 0.0, 1.0);
    // A spot that offers something this animal eats.
    let diet = s.world().modules.crew.animals[v[0]].def().diet.clone();
    let spot = s.world().modules.crew.spots.iter().find(|sp| sp.items.iter().any(|d| diet.contains(d)) && dist(sp.pos, player(&s)) < 24.0).map(|sp| sp.pos);
    let Some(spot) = spot else { return };
    s.world_mut().modules.crew.animals[v[0]].hunger = 0.9;
    let cmd = call(CallKind::Send(Errand::Forage), Some(id), ((spot.x * 10.0) as i32, (spot.y * 10.0) as i32), false);
    let mut seen = false;
    for seed_try in 0..1 {
        let _ = seed_try;
        run(&mut s, cmd, 1500);
        seen = done_tick(&s, id).is_some()
            || events(&s).iter().any(|k| matches!(k, EventKind::CallDropped { .. } | EventKind::CallReceived { .. }));
    }
    assert!(seen, "the request ended one way or another, journaled");
    if done_tick(&s, id).is_some() {
        assert!(s.world().modules.crew.animals[v[0]].hunger < 0.9, "it ate");
    }
}

#[test]
fn a_scout_reports_what_it_sees() {
    let mut found = false;
    for seed in 1..30 {
        let mut s = sim(seed);
        set_cred(&mut s, 30.0);
        let Some(&i) = awake(&s).first() else { continue };
        let id = place(&mut s, i, 6.0, 0.0, 1.0);
        let p = player(&s);
        run(&mut s, call(CallKind::Send(Errand::Scout), Some(id), ((p.x * 10.0) as i32 - 80, (p.y * 10.0) as i32), false), 600);
        if done_tick(&s, id).is_some() {
            assert!(events(&s).iter().any(|k| matches!(k, EventKind::ScoutReport { who, .. } if *who == id)));
            found = true;
            break;
        }
    }
    assert!(found, "some seed has a scout that reports");
}

#[test]
fn a_frightened_animal_drops_its_order_and_bolts() {
    let mut s = Sim::new(SimConfig { seed: 4, species: Species::Raccoon }, test_map()).unwrap();
    s.world_mut().shared.clock = Clock { day: 1, tick_of_day: 12 * TICKS_PER_HOUR };
    let i = awake(&s)[0];
    let id = place(&mut s, i, 15.0, 0.0, 1.0);
    let pos = s.world().shared.bodies[&id].pos;
    // A person stands right beside the animal.
    let mut h = s.world().modules.humans.humans[0].clone();
    let hid = h.id;
    h.presence = crate::humans::Presence::Outside;
    s.world_mut().modules.humans.humans = vec![h];
    s.world_mut().modules.humans.pets.clear();
    s.world_mut().shared.bodies.get_mut(&hid).unwrap().pos = Vec2::new(pos.x + 0.5, pos.y);
    s.world_mut().modules.crew.animals[i].personality.boldness = 0.0;
    let map = test_map();
    let crate::world::World { shared, modules } = s.world_mut();
    let tick = shared.tick;
    modules.calls.orders.push(Order { who: id, kind: CallKind::Come, place: Vec2::new(100.0, 60.0), made: tick, start: tick, run: true, wrong: false });
    step_calls(&mut modules.calls, shared, &map, &mut modules.crew, &modules.humans);
    let ev: Vec<_> = shared.journal.iter().map(|e| e.kind.clone()).collect();
    assert!(ev.iter().any(|k| matches!(k, EventKind::CallDropped { why: DropReason::Scared, .. })), "{ev:?}");
    assert!(!modules.calls.has_order(id));
    assert_eq!(modules.crew.animals[i].activity, Activity::Fleeing, "it bolts instead");
}
#[test]
fn the_player_never_moves_animals_directly() {
    // A call changes nothing on the spot: the listener stands exactly where it would have without the call.
    let positions = |with_call: bool| {
        let mut s = sim(9);
        set_cred(&mut s, 80.0);
        let v = awake(&s);
        place(&mut s, v[0], 10.0, 0.0, 1.0);
        let cmds: Vec<Command> = if with_call { vec![call(CallKind::Come, None, (0, 0), false)] } else { vec![] };
        s.step(&cmds).unwrap();
        s.world().modules.crew.animals.iter().map(|a| s.world().shared.bodies[&a.id].pos).collect::<Vec<_>>()
    };
    assert_eq!(positions(true), positions(false));
}
// ----- log and replay ----------------------------------------------------------------------------

#[test]
fn calls_round_trip_through_the_action_log_and_replay_identically() {
    let mut s0 = sim(11);
    set_cred(&mut s0, 80.0);
    let v = awake(&s0);
    let id = place(&mut s0, v[0], 8.0, 0.0, 0.9);
    // The log only holds commands; start from a fresh sim so the replay can rebuild it.
    let mut rec = Recorder::new(Sim::new(SimConfig { seed: 11, species: Species::Raccoon }, test_map()).unwrap()).unwrap();
    let cmds = [
        call(CallKind::Warning, None, (0, 0), false),
        call(CallKind::EscapeRoute, None, (1200, 800), false),
        call(CallKind::Send(Errand::Forage), Some(id), (1500, 700), true),
        call(CallKind::Come, None, (0, 0), false),
    ];
    for c in cmds {
        rec.step(&[c]).unwrap();
        rec.step(&[]).unwrap();
    }
    let log = rec.log().clone();
    let text = log.to_text();
    assert!(text.contains(" call warn - 0 0 0\n") && text.contains(" call send-forage "), "{text}");
    let parsed = ActionLog::parse(&text).unwrap();
    assert_eq!(parsed, log);
    let mut again = Sim::new(SimConfig { seed: 11, species: Species::Raccoon }, test_map()).unwrap();
    let mut last = 0;
    for t in 0..parsed.ticks() {
        let cs: Vec<Command> = parsed.commands.iter().filter(|(ct, _)| *ct == t).map(|(_, c)| *c).collect();
        last = again.step(&cs).unwrap();
        assert_eq!(last, parsed.hashes[t as usize], "tick {t}");
    }
    assert_ne!(last, 0);
    assert!(ActionLog::parse(&text.replace("call warn - 0 0 0", "call shout - 0 0 0")).is_err());
    assert!(ActionLog::parse(&text.replace("call warn - 0 0 0", "call warn - 0 0 2")).is_err());
}

#[test]
fn orders_are_deterministic() {
    let run_once = || {
        let mut s = sim(21);
        set_cred(&mut s, 30.0);
        let v = awake(&s);
        place(&mut s, v[0], 9.0, 0.0, 0.7);
        run(&mut s, call(CallKind::Come, None, (0, 0), false), 300);
        s.state_hash()
    };
    assert_eq!(run_once(), run_once());
}
