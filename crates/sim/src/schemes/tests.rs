use super::*;
use crate::clock::{Clock, TICKS_PER_HOUR};
use crate::core::command::Command;
use crate::core::log::{ActionLog, Recorder};
use crate::crew::Activity;
use crate::loot::SplitMode;
use crate::map::test_map;
use crate::species::Species;
use crate::step::{Sim, SimConfig};

const BIN: (f32, f32) = (146.0, 72.0);
const ESCAPE: (f32, f32) = (156.0, 60.0);

fn dm(v: f32) -> i32 {
    (v * 10.0) as i32
}

/// Night, nobody about, every crew animal parked far away; the player stands beside a bin.
fn sim(seed: u64) -> Sim {
    let mut s = Sim::new(SimConfig { seed, species: Species::Raccoon }, test_map()).unwrap();
    let w = s.world_mut();
    w.modules.humans.humans.clear();
    w.modules.humans.pets.clear();
    w.shared.clock = Clock { day: 1, tick_of_day: 23 * TICKS_PER_HOUR };
    let ids: Vec<_> = w.modules.crew.animals.iter().map(|a| a.id).collect();
    for (k, id) in ids.iter().enumerate() {
        w.shared.bodies.get_mut(id).unwrap().pos = Vec2::new(3.0 + k as f32 * 0.5, 195.0);
    }
    let p = w.shared.player;
    w.shared.bodies.get_mut(&p).unwrap().pos = Vec2::new(150.0, 64.0);
    w.modules.crew.cred = 30.0;
    s
}

fn events(s: &Sim) -> Vec<SchemeEvent> {
    s.world().shared.journal.iter().filter_map(|e| if let EventKind::Scheme(x) = &e.kind { Some(x.clone()) } else { None }).collect()
}

/// Bring an awake, met animal that would take `role` in `t` (at trust 0.9) next to the player.
fn bring(s: &mut Sim, t: &SchemeTemplate, role: SchemeRole, taken: &[EntityId], trust: f32) -> EntityId {
    let w = s.world_mut();
    let cred = w.modules.crew.cred;
    let hour = w.shared.clock.hour();
    let p = w.shared.bodies[&w.shared.player].pos;
    let k = w
        .modules
        .crew
        .animals
        .iter()
        .position(|a| {
            let mut a = a.clone();
            a.met = true;
            a.trust = 0.9;
            !taken.contains(&a.id) && consider(t, role, &a, cred, hour).is_ok()
        })
        .unwrap_or_else(|| panic!("no animal would take {role:?}"));
    let a = &mut w.modules.crew.animals[k];
    a.met = true;
    a.trust = trust;
    a.hunger = 0.3;
    a.activity = Activity::Idle;
    a.set_timer(1_000_000);
    a.target = None;
    let id = a.id;
    let at = crew::walkable_near(&test_map(), Vec2::new(p.x + 2.0 + taken.len() as f32, p.y + 1.0));
    w.shared.bodies.get_mut(&id).unwrap().pos = at;
    id
}

fn pitch(template: u8, signal: Signal) -> Command {
    Command::Pitch {
        template,
        target_x_dm: dm(BIN.0),
        target_y_dm: dm(BIN.1),
        escape_x_dm: dm(ESCAPE.0),
        escape_y_dm: dm(ESCAPE.1),
        signal,
    }
}

fn run_until_over(s: &mut Sim, max: u32) {
    for _ in 0..max {
        s.step(&[]).unwrap();
        if s.world().modules.schemes.latest().is_some_and(|r| r.phase.is_over()) {
            return;
        }
    }
}

fn run_until_working(s: &mut Sim) {
    for _ in 0..3000 {
        s.step(&[]).unwrap();
        if s.world().modules.schemes.latest().unwrap().phase == Phase::Working {
            return;
        }
    }
    panic!("never reached the target: {:?}", events(s));
}

/// A crew for `bin_run` at the given trust, pitched; returns (raider, lookout, carrier).
fn pitched_crew(seed: u64, trust: f32) -> (Sim, EntityId, EntityId, EntityId) {
    let mut s = sim(seed);
    let t = &templates()[0];
    let raider = bring(&mut s, t, SchemeRole::Raider, &[], trust);
    let lookout = bring(&mut s, t, SchemeRole::Lookout, &[raider], trust);
    let carrier = bring(&mut s, t, SchemeRole::Carrier, &[raider, lookout], trust);
    s.step(&[
        Command::AssignRole { who: raider, role: Some(SchemeRole::Raider) },
        Command::AssignRole { who: lookout, role: Some(SchemeRole::Lookout) },
        Command::AssignRole { who: carrier, role: Some(SchemeRole::Carrier) },
        pitch(0, Signal::Scatter),
    ])
    .unwrap();
    (s, raider, lookout, carrier)
}

/// A person standing `dx` metres east of the bin, outside, with the given alertness.
fn add_person(s: &mut Sim, dx: f32, alert: crate::humans::Alert) {
    let mut h = Sim::new(SimConfig { seed: 1, species: Species::Raccoon }, test_map()).unwrap().world().modules.humans.humans[0].clone();
    let w = s.world_mut();
    let id = w.shared.ids.alloc();
    h.id = id;
    h.presence = crate::humans::Presence::Outside;
    h.mind.alert = alert;
    h.mind.awareness = 0.5;
    w.shared.bodies.insert(id, crate::world::Body { pos: Vec2::new(BIN.0 + dx, BIN.1), heading: Vec2::new(0.0, 1.0) });
    w.modules.humans.humans.push(h);
}

// ----- acceptance criterion 1: a raid with enough trust is carried out by NPCs in their roles --------

#[test]
fn a_pitched_raid_with_enough_trust_is_carried_out_by_the_npcs_in_their_roles() {
    let (mut s, raider, lookout, carrier) = pitched_crew(7, 0.9);
    let ev = events(&s);
    assert_eq!(ev.iter().filter(|e| matches!(e, SchemeEvent::Accepted { .. })).count(), 3, "{ev:?}");
    assert!(ev.iter().any(|e| matches!(e, SchemeEvent::Pitched { id: 0, template: 0 })));
    run_until_over(&mut s, 4000);
    let run = s.world().modules.schemes.latest().unwrap().clone();
    assert_eq!(run.phase, Phase::Succeeded, "{:?}", events(&s));
    // Each NPC did its own job: all three took their posts before the work began.
    let ev = events(&s);
    let at = |pred: &dyn Fn(&SchemeEvent) -> bool| ev.iter().position(|e| pred(e)).unwrap_or(usize::MAX);
    let posted = |w: EntityId| at(&|e| matches!(e, SchemeEvent::Posted { who, .. } if *who == w));
    let work = at(&|e| matches!(e, SchemeEvent::WorkStarted { .. }));
    let hauling = at(&|e| matches!(e, SchemeEvent::Hauling { .. }));
    let cached = at(&|e| matches!(e, SchemeEvent::Cached { .. }));
    for w in [raider, lookout, carrier] {
        assert!(posted(w) < work, "{w:?} was in place before the work began");
    }
    assert!(work < hauling && hauling < cached, "work, then haul, then cache: {ev:?}");
    // Only the carrier hauled; the raider stayed at the bin.
    assert_eq!(run.part(carrier).unwrap().stage, Stage::Delivered);
    assert!(run.part(carrier).unwrap().haul_kg > 0.0);
    assert_eq!(run.part(raider).unwrap().haul_kg, 0.0);
    let rp = s.world().shared.bodies[&raider].pos;
    assert!(crew::dist(rp, Vec2::new(BIN.0, BIN.1)) < 12.0, "raider worked at the bin, was at {rp:?}");
    // The haul is cached at the escape route, with weight.
    let cache = &s.world().modules.loot.caches[0];
    assert!(cache.kg > 0.0 && cache.kg <= 2.0);
    assert!(crew::dist(cache.pos, Vec2::new(ESCAPE.0, ESCAPE.1)) < 3.5);
    assert_eq!(cache.shares.len(), 3);
    // The household remembers the bin raid.
    assert!(ev.iter().any(|e| matches!(e, SchemeEvent::Incident { household: Some(_), .. })), "{ev:?}");
    // Calls carried it out: the participants were sent by call, not controlled.
    let calls = s
        .world()
        .shared
        .journal
        .iter()
        .filter(|e| matches!(e.kind, EventKind::CallReceived { kind: CallKind::Send(Errand::Scheme), .. }))
        .count();
    assert!(calls >= 4, "stations and the haul went through calls: {calls}");
    // Everyone's trust rose a little.
    for w in [raider, lookout, carrier] {
        assert!(s.world().modules.crew.animal(w).unwrap().trust > 0.9);
    }
}

#[test]
fn heat_rises_during_the_raid_and_stingers_sound() {
    let (mut s, ..) = pitched_crew(7, 0.9);
    let mut peak = 0.0f32;
    for _ in 0..4000 {
        s.step(&[]).unwrap();
        let r = s.world().modules.schemes.latest().unwrap();
        peak = peak.max(r.heat);
        if r.phase.is_over() {
            break;
        }
    }
    assert!(peak > 0.2, "heat showed: {peak}");
    assert!(events(&s).iter().any(|e| matches!(e, SchemeEvent::Stinger { level: 1, .. })), "a first stinger sounded");
}

#[test]
fn the_same_pitch_replays_identically() {
    let run = || {
        let (mut s, ..) = pitched_crew(11, 0.9);
        run_until_over(&mut s, 4000);
        (s.state_hash(), s.world().modules.schemes.latest().unwrap().phase)
    };
    assert_eq!(run(), run());
}

// ----- acceptance criterion 2: low trust refuses or bails ---------------------------------------

#[test]
fn an_animal_with_low_trust_refuses_the_job() {
    let mut s = sim(3);
    let t = &templates()[0];
    let raider = bring(&mut s, t, SchemeRole::Raider, &[], 0.05);
    s.step(&[Command::AssignRole { who: raider, role: Some(SchemeRole::Raider) }, pitch(0, Signal::Scatter)]).unwrap();
    let ev = events(&s);
    assert!(
        ev.iter().any(|e| matches!(e, SchemeEvent::Refused { who, why: Refusal::TooLittleTrust { .. }, .. } if *who == raider)),
        "{ev:?}"
    );
    assert!(ev.iter().any(|e| matches!(e, SchemeEvent::PitchFailed { why: PitchFailure::NoRaider })));
    assert!(s.world().modules.schemes.runs.is_empty(), "no scheme started");
    assert_eq!(s.world().modules.schemes.draft.len(), 1, "the draft stays so the player can fix it");
}

#[test]
fn refusal_depends_on_cred_species_and_loot() {
    let mut s = sim(3);
    let t = &templates()[0];
    let raider = bring(&mut s, t, SchemeRole::Raider, &[], 0.9);
    let mut a = s.world().modules.crew.animal(raider).unwrap().clone();
    // Trust that suffices for a well-known pitcher is not enough for a stranger.
    let needed_known = trust_needed(t, SchemeRole::Raider, &a, 100.0);
    let needed_unknown = trust_needed(t, SchemeRole::Raider, &a, 0.0);
    assert!(needed_known < needed_unknown);
    a.trust = (needed_known + needed_unknown) / 2.0;
    assert!(consider(t, SchemeRole::Raider, &a, 100.0, 23).is_ok());
    assert!(matches!(consider(t, SchemeRole::Raider, &a, 0.0, 23), Err(Refusal::TooLittleTrust { .. })));
    // A species that cannot do the job says so.
    let mut bird = s
        .world()
        .modules
        .crew
        .animals
        .iter()
        .find(|x| x.def().kind == Kind::Bird && !x.def().has_ability(Ability::OpenLids))
        .expect("the crew has a bird")
        .clone();
    bird.met = true;
    bird.trust = 1.0;
    assert_eq!(consider(t, SchemeRole::Raider, &bird, 100.0, 12), Err(Refusal::CantDoIt));
    let mut unmet = a.clone();
    unmet.met = false;
    assert_eq!(consider(t, SchemeRole::Raider, &unmet, 100.0, 23), Err(Refusal::NotMet));
    assert_eq!(consider(t, SchemeRole::Raider, &a, 100.0, 12), Err(Refusal::Asleep));
}

#[test]
fn a_low_trust_animal_bails_when_the_heat_climbs_but_a_trusting_one_stays() {
    // Trust 0.9 stays through a hot moment; trust 0.3 leaves.
    for (trust, bails) in [(0.9, false), (0.3, true)] {
        let (mut s, raider, ..) = pitched_crew(5, trust);
        run_until_working(&mut s);
        s.world_mut().modules.schemes.runs[0].heat = 0.5;
        s.step(&[]).unwrap();
        let st = s.world().modules.schemes.latest().unwrap().part(raider).unwrap().stage;
        assert_eq!(matches!(st, Stage::Bailed(Bail::TooHot)), bails, "trust {trust}: {st:?}");
        if bails {
            s.step(&[]).unwrap();
            assert_eq!(s.world().modules.schemes.latest().unwrap().phase, Phase::Aborted(AbortReason::NoRaider));
            assert_eq!(s.world().modules.crew.animal(raider).unwrap().activity, Activity::Fleeing);
        }
    }
}

#[test]
fn low_trust_crews_lose_members_on_the_way() {
    // Over many seeds a low-trust crew forgets or bolts; the scheme journals every bail.
    let mut bailed = 0;
    for seed in 0..40 {
        let (mut s, ..) = pitched_crew(seed, 0.3);
        run_until_over(&mut s, 3000);
        bailed += events(&s).iter().filter(|e| matches!(e, SchemeEvent::Bailed { .. })).count();
    }
    assert!(bailed > 0, "low trust crews drop out");
}

#[test]
fn blown_heat_scatters_everyone_and_costs_trust() {
    let (mut s, raider, lookout, carrier) = pitched_crew(5, 0.9);
    run_until_working(&mut s);
    s.world_mut().modules.schemes.runs[0].heat = 0.999;
    s.step(&[]).unwrap();
    s.step(&[]).unwrap();
    let r = s.world().modules.schemes.latest().unwrap();
    assert_eq!(r.phase, Phase::Blown, "{:?}", events(&s));
    for w in [raider, lookout, carrier] {
        assert_eq!(s.world().modules.crew.animal(w).unwrap().activity, Activity::Fleeing);
        assert!(s.world().modules.crew.animal(w).unwrap().trust < 0.9);
    }
    assert!(events(&s).iter().any(|e| matches!(e, SchemeEvent::Blown { .. })));
    assert!(events(&s).iter().any(|e| matches!(e, SchemeEvent::Incident { .. })), "a blown raid is remembered");
}

#[test]
fn people_and_dogs_nearby_raise_the_pressure() {
    use crate::humans::Alert;
    let mut s = sim(1);
    let target = Vec2::new(BIN.0, BIN.1);
    assert_eq!(pressure(&s.world().modules.humans, &s.world().shared, target), 1.0);
    add_person(&mut s, 10.0, Alert::Unaware);
    let p = |s: &Sim| pressure(&s.world().modules.humans, &s.world().shared, target);
    let calm = p(&s);
    s.world_mut().modules.humans.humans[0].mind.alert = Alert::Searching;
    let tense = p(&s);
    s.world_mut().modules.humans.humans[0].mind.alert = Alert::Chasing;
    let chase = p(&s);
    assert!(1.0 < calm && calm < tense && tense < chase, "{calm} {tense} {chase}");
    // Out of sight does not count.
    let id = s.world().modules.humans.humans[0].id;
    s.world_mut().shared.bodies.get_mut(&id).unwrap().pos = Vec2::new(BIN.0 + 60.0, BIN.1);
    assert_eq!(p(&s), 1.0);
}

#[test]
fn a_lookout_signals_when_someone_gets_suspicious() {
    use crate::humans::Alert;
    let (mut s, _raider, lookout, _carrier) = pitched_crew(5, 0.9);
    run_until_working(&mut s);
    add_person(&mut s, 12.0, Alert::Curious);
    let mut signalled = false;
    for _ in 0..3 {
        s.step(&[]).unwrap();
        signalled |= events(&s).iter().any(|e| matches!(e, SchemeEvent::Signalled { by, .. } if *by == lookout));
        s.world_mut().modules.humans.humans.last_mut().unwrap().mind.awareness = 0.5;
    }
    assert!(signalled, "{:?}", events(&s));
    assert_eq!(s.world().modules.schemes.latest().unwrap().phase, Phase::Aborted(AbortReason::Signalled));
}

// ----- pitch failures ---------------------------------------------------------------------------

#[test]
fn pitch_failures_are_journaled_not_silent() {
    let mut s = sim(3);
    let t = &templates()[0];
    let raider = bring(&mut s, t, SchemeRole::Raider, &[], 0.9);
    s.step(&[Command::AssignRole { who: raider, role: Some(SchemeRole::Raider) }]).unwrap();
    let place = |x: f32, y: f32| (dm(x), dm(y));
    let pitch_at = |template: u8, target: (i32, i32), escape: (i32, i32)| Command::Pitch {
        template,
        target_x_dm: target.0,
        target_y_dm: target.1,
        escape_x_dm: escape.0,
        escape_y_dm: escape.1,
        signal: Signal::Scatter,
    };
    // No bin where the player drew; escape route on top of the target; a scheme the player is not known
    // well enough for; nobody gathered.
    s.step(&[pitch_at(0, place(100.0, 100.0), place(ESCAPE.0, ESCAPE.1))]).unwrap();
    s.step(&[pitch_at(0, place(BIN.0, BIN.1), place(BIN.0, BIN.1 - 2.0))]).unwrap();
    s.world_mut().modules.crew.cred = 12.0;
    s.step(&[pitch_at(3, place(158.0, 134.0), place(150.0, 150.0))]).unwrap();
    s.world_mut().modules.schemes.draft.clear();
    s.world_mut().modules.crew.cred = 30.0;
    let p = s.world().shared.player;
    s.world_mut().shared.bodies.get_mut(&p).unwrap().pos = Vec2::new(150.0, 150.0);
    s.step(&[pitch(0, Signal::Scatter)]).unwrap();
    let fails: Vec<_> = events(&s).into_iter().filter_map(|e| if let SchemeEvent::PitchFailed { why } = e { Some(why) } else { None }).collect();
    assert!(matches!(fails[0], PitchFailure::NoTarget), "{fails:?}");
    assert!(matches!(fails[1], PitchFailure::BadEscape), "{fails:?}");
    assert!(matches!(fails[2], PitchFailure::NotKnownEnough { .. }), "{fails:?}");
    assert!(matches!(fails[3], PitchFailure::NobodyHere), "{fails:?}");
    assert!(s.world().modules.schemes.runs.is_empty());
}

#[test]
fn only_one_scheme_runs_at_a_time_and_bad_commands_error_cleanly() {
    let (mut s, ..) = pitched_crew(7, 0.9);
    s.step(&[pitch(0, Signal::Scatter)]).unwrap();
    assert!(events(&s).iter().any(|e| matches!(e, SchemeEvent::PitchFailed { why: PitchFailure::Busy })));
    let before = s.state_hash();
    let t = s.tick();
    let bad = Command::Pitch { template: 99, target_x_dm: 0, target_y_dm: 0, escape_x_dm: 0, escape_y_dm: 0, signal: Signal::Scatter };
    assert!(s.step(&[bad]).is_err());
    assert!(s.step(&[Command::AssignRole { who: EntityId(9999), role: None }]).is_err());
    let manual = Command::Call { kind: CallKind::Send(Errand::Scheme), who: Some(EntityId(1)), x_dm: 0, y_dm: 0, relay: false };
    assert!(s.step(&[manual]).is_err());
    assert!(s.step(&[pitch(0, Signal::Scatter), pitch(0, Signal::Scatter)]).is_err());
    assert_eq!((s.state_hash(), s.tick()), (before, t), "errors leave the sim untouched");
}

// ----- templates and the action log ----------------------------------------------------------------

#[test]
fn bundled_templates_cover_food_raids_to_mischief() {
    let t = templates();
    let ids: Vec<&str> = t.iter().map(|x| x.id.as_str()).collect();
    for want in ["bin_run", "bbq_grab", "pet_food_heist", "delivery_van", "garden_dig", "porch_pumpkins", "pool_party"] {
        assert!(ids.contains(&want), "missing {want}");
    }
    assert!(t.iter().any(|x| x.kind == SchemeKind::Food) && t.iter().any(|x| x.kind == SchemeKind::Mischief));
    assert!(t.iter().all(|x| x.slots_for(SchemeRole::Raider) >= 1));
}

#[test]
fn bad_template_data_is_an_error_naming_the_scheme() {
    let good = include_str!("../../../../assets/data/schemes.ron");
    assert!(load_templates(good).is_ok());
    let e = load_templates(&good.replace("target: Bin,", "target: Shed,")).unwrap_err().to_string();
    assert!(e.contains("bin_run") && e.contains("target"), "{e}");
    let e = load_templates(&good.replace("slots: [(Raider, 1), (Lookout, 1), (Carrier, 1)]", "slots: [(Lookout, 1)]")).unwrap_err().to_string();
    assert!(e.contains("raider"), "{e}");
    assert!(load_templates("Data(schemes: [])").is_err());
    assert!(load_templates("Data(").is_err());
}

#[test]
fn scheme_commands_round_trip_through_the_action_log() {
    let mut rec = Recorder::new(Sim::new(SimConfig { seed: 9, species: Species::Raccoon }, test_map()).unwrap()).unwrap();
    // A fresh sim has met nobody: the pitch and the split are refused and journaled, but they are logged.
    rec.step(&[Command::SplitLoot { mode: SplitMode::Greedy }]).unwrap();
    rec.step(&[pitch(1, Signal::Regroup)]).unwrap();
    let text = rec.log().to_text();
    assert!(text.contains("split greedy") && text.contains("pitch 1"));
    let parsed = ActionLog::parse(&text).unwrap();
    assert_eq!(&parsed, rec.log());
    let roles = ActionLog {
        commands: vec![
            (0, Command::AssignRole { who: EntityId(3), role: Some(SchemeRole::Lookout) }),
            (0, Command::AssignRole { who: EntityId(3), role: None }),
        ],
        hashes: vec![0],
        ..parsed.clone()
    };
    assert_eq!(ActionLog::parse(&roles.to_text()).unwrap(), roles);
    assert!(ActionLog::parse(&text.replace("split greedy", "split bogus")).is_err());
}
