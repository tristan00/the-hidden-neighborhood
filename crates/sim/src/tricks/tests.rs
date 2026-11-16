use super::*;
use crate::clock::{Clock, TICKS_PER_HOUR};
use crate::core::command::Command;
use crate::core::ids::EntityId;
use crate::map::{test_map, Vec2};
use crate::species::Species;
use crate::step::{Sim, SimConfig};

fn species_db() -> &'static SpeciesDb {
    crate::crew::species_db()
}

/// The test map plus the props it lacks (a hedge and a deck behind the first house).
fn map() -> crate::map::MapData {
    let mut m = test_map();
    m.props.push(crate::map::Prop { kind: PropKind::Hedge, pos: Vec2::new(30.0, 45.0) });
    m.props.push(crate::map::Prop { kind: PropKind::Deck, pos: Vec2::new(27.0, 69.5) });
    m
}

/// A sim with no people or crew, so only the tricks module acts on the player.
fn sim(species: Species) -> Sim {
    let mut tuning = crate::tuning::Tuning::bundled();
    tuning.capture.unsafe_found_permille_per_hour = 0; // sleeping in the open is not what these tests are about
    let mut s = Sim::with_tuning(SimConfig { seed: 3, species }, map(), tuning).unwrap();
    let w = s.world_mut();
    w.modules.humans.humans.clear();
    w.modules.humans.pets.clear();
    w.modules.crew.animals.clear();
    s
}

fn teleport(s: &mut Sim, p: Vec2) {
    let w = s.world_mut();
    let id = w.shared.player;
    w.shared.bodies.get_mut(&id).unwrap().pos = p;
    w.modules.humans.prev_player = Some(p);
}

fn st(s: &Sim) -> &TricksState {
    &s.world().modules.tricks
}

fn keep_alive(s: &mut Sim) {
    let sv = &mut s.world_mut().modules.survival;
    sv.hunger = 0.0;
    sv.thirst = 0.0;
    sv.fatigue = 0.0;
    sv.warmth = 1.0;
}

fn push(s: &mut Sim, kind: EventKind) {
    let tick = s.tick();
    s.world_mut().shared.journal.push(Event { tick, kind });
    s.step(&[]).unwrap();
}

fn doing(t: &TrickDef) -> Learn {
    t.learn.iter().find(|l| matches!(l, Learn::Doing { .. })).expect("every trick has a Doing way").clone()
}

fn stand_at_prop(s: &mut Sim, kind: PropKind) {
    let at = s.map().props.iter().find(|p| p.kind == kind).expect("the test map has this prop").pos;
    teleport(s, at);
}

// ----- the data ----------------------------------------------------------------------------------

#[test]
fn bundled_data_loads_and_validates() {
    assert!(trick_db().tricks.len() >= 35);
}

#[test]
fn every_playable_species_has_tricks_and_each_listed_trick_is_defined() {
    let db = trick_db();
    for sp in species_db().species.iter().filter(|s| s.is_playable()) {
        assert!(db.for_species(&sp.id).count() >= 3, "{} has too few tricks", sp.id);
        for id in &sp.tricks {
            assert!(db.get(id).is_some(), "{}: trick {id} undefined", sp.id);
        }
    }
}

/// Acceptance: every trick in the data is plausible for its species (it needs only abilities and diet
/// the species really has, and species.ron lists it) and unlocks an interaction.
#[test]
fn every_trick_is_plausible_for_its_species_and_unlocks_an_interaction() {
    for t in &trick_db().tricks {
        assert!(!t.note.is_empty() && !t.name.is_empty());
        assert!(Interaction::ALL.contains(&t.unlocks));
        for sid in &t.species {
            let sp = species_db().get(sid).unwrap();
            assert_eq!(sp.kind, Kind::Mammal, "{} must be a playable mammal", t.id);
            assert!(sp.tricks.contains(&t.id), "{} listed in species data for {sid}", t.id);
            for a in &t.abilities {
                assert!(sp.has_ability(*a), "{}: {sid} cannot {a:?}", t.id);
            }
            for d in &t.diet {
                assert!(sp.diet.contains(d), "{}: {sid} does not eat {d:?}", t.id);
            }
        }
        assert!(t.learn.iter().any(|l| matches!(l, Learn::Doing { .. })), "{} learnable by doing", t.id);
    }
}

/// For every (trick, species) pair: the interaction is locked, doing the trick's practice learns it,
/// and then it is unlocked, journaled and complete.
#[test]
fn every_trick_is_learned_by_doing_and_unlocks_its_interaction() {
    let mut pairs = 0;
    for t in &trick_db().tricks {
        for sid in &t.species {
            let mut state = TricksState::default();
            assert!(!state.knows(&t.id) && !state.can(t.unlocks), "{} starts locked", t.id);
            assert_eq!(state.progress_of(&t.id), Some(0.0));
            let Learn::Doing { practice, amount } = doing(t) else { unreachable!() };
            let mut learned = Vec::new();
            // One short of enough does not learn it.
            let need = if practice.is_duration() { amount * TICKS_PER_SECOND } else { amount };
            state.add(sid, practice, need - 1, &mut learned);
            assert!(!learned.contains(&t.id), "{} learned too early", t.id);
            assert!(state.progress_of(&t.id).unwrap() < 1.0);
            state.add(sid, practice, 1, &mut learned);
            assert!(learned.contains(&t.id), "{} not learned as {sid} by {practice:?}", t.id);
            state.known.push(KnownTrick { id: t.id.clone(), day: 0, tick: 0 });
            assert!(state.can(t.unlocks), "{} did not unlock {:?}", t.id, t.unlocks);
            assert_eq!(state.progress_of(&t.id), Some(1.0));
            pairs += 1;
        }
    }
    assert!(pairs >= 40, "checked every (trick, species) pair, got {pairs}");
}

// ----- in a running sim --------------------------------------------------------------------------

#[test]
fn eating_at_bins_teaches_a_raccoon_the_latch_and_unlocks_it_with_a_journal_event() {
    let mut s = sim(Species::Raccoon);
    assert!(!st(&s).can(Interaction::OpenLatch));
    push(&mut s, EventKind::Ate { kind: FoodKind::Bin });
    assert!(!st(&s).knows("open_latch"), "one bin is not enough");
    push(&mut s, EventKind::Ate { kind: FoodKind::Bin });
    assert!(st(&s).knows("open_latch") && st(&s).can(Interaction::OpenLatch));
    let n = s
        .world()
        .shared
        .journal
        .iter()
        .filter(|e| e.kind == EventKind::TrickLearned { trick: "open_latch".into() })
        .count();
    assert_eq!(n, 1);
    // More bins never re-learn it.
    push(&mut s, EventKind::Ate { kind: FoodKind::Bin });
    assert_eq!(st(&s).known.iter().filter(|k| k.id == "open_latch").count(), 1);
}

#[test]
fn lingering_near_a_prop_teaches_and_leaving_does_not() {
    let mut s = sim(Species::Rat);
    // Far from every drain: nothing is learned however long we wait.
    teleport(&mut s, Vec2::new(5.0, 5.0));
    for _ in 0..60 * TICKS_PER_SECOND {
        keep_alive(&mut s);
        s.step(&[]).unwrap();
    }
    assert!(!st(&s).knows("climb_pipe") && !st(&s).knows("swim_through_drain"));
    stand_at_prop(&mut s, PropKind::Drain);
    for _ in 0..46 * TICKS_PER_SECOND {
        keep_alive(&mut s);
        s.step(&[]).unwrap();
    }
    assert!(st(&s).knows("swim_through_drain") && st(&s).knows("climb_pipe"));
    assert!(st(&s).can(Interaction::SwimRoute) && st(&s).can(Interaction::ClimbPipe));
}

#[test]
fn a_trick_belonging_to_another_species_is_never_learned() {
    let mut s = sim(Species::Raccoon);
    stand_at_prop(&mut s, PropKind::Hedge);
    for _ in 0..90 * TICKS_PER_SECOND {
        keep_alive(&mut s);
        s.step(&[]).unwrap();
    }
    // The fox learns to dig under a fence from hedge time; the raccoon spends it and learns nothing.
    assert!(!st(&s).knows("dig_under_fence") && !st(&s).can(Interaction::DigUnder));
    let mut fox = sim(Species::Fox);
    stand_at_prop(&mut fox, PropKind::Hedge);
    for _ in 0..61 * TICKS_PER_SECOND {
        keep_alive(&mut fox);
        fox.step(&[]).unwrap();
    }
    assert!(st(&fox).can(Interaction::DigUnder));
}

#[test]
fn being_spotted_teaches_freezing_and_nearby_alerts_are_debounced() {
    let mut s = sim(Species::Fox);
    let who = EntityId(9999);
    // A burst of alert changes in one moment counts once.
    for to in [Alert::Curious, Alert::Searching, Alert::Chasing] {
        push(&mut s, EventKind::AlertChanged { who, to });
    }
    assert!(!st(&s).knows("freeze_still"), "one fright is not enough");
    for _ in 0..SPOTTED_GAP_TICKS + 5 {
        s.step(&[]).unwrap();
    }
    push(&mut s, EventKind::AlertChanged { who, to: Alert::Curious });
    assert!(st(&s).can(Interaction::FreezeStill));
    // Going back to unaware is not being spotted.
    let mut fresh = sim(Species::Fox);
    for _ in 0..3 {
        for _ in 0..SPOTTED_GAP_TICKS + 5 {
            fresh.step(&[]).unwrap();
        }
        push(&mut fresh, EventKind::AlertChanged { who, to: Alert::Unaware });
    }
    assert!(!st(&fresh).knows("freeze_still"));
}

#[test]
fn sleeping_through_days_counts_and_every_learned_trick_is_journaled_once() {
    let mut s = sim(Species::Marten);
    for _ in 0..2 {
        let day = s.world().shared.clock.day + 1;
        s.world_mut().shared.clock = Clock { day, tick_of_day: 10 * TICKS_PER_HOUR };
        s.step(&[Command::SkipToActive]).unwrap();
        keep_alive(&mut s);
    }
    assert!(st(&s).can(Interaction::MarkTerritory));
    let learned: Vec<_> = s
        .world()
        .shared
        .journal
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::TrickLearned { trick } => Some(trick.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(learned, vec!["mark_territory_on_car".to_string()]);
    assert_eq!(st(&s).known.len(), 1);
}

#[test]
fn tricks_unlock_interactions_never_stats() {
    let mut s = sim(Species::Raccoon);
    let speed = (s.world().shared.species.speed(crate::Gait::Walk), s.world().shared.species.speed(crate::Gait::Run));
    let rates = s.rules().rates.clone();
    let tuning = s.rules().tuning.clone();
    for _ in 0..6 {
        for kind in [FoodKind::Bin, FoodKind::Bin, FoodKind::Tree] {
            push(&mut s, EventKind::Ate { kind });
        }
    }
    for kind in [PropKind::Bin, PropKind::Hedge] {
        stand_at_prop(&mut s, kind);
        for _ in 0..100 * TICKS_PER_SECOND {
            keep_alive(&mut s);
            s.step(&[]).unwrap();
        }
    }
    assert!(st(&s).known.len() >= 4, "learned several: {:?}", st(&s).known);
    assert_eq!(speed, (s.world().shared.species.speed(crate::Gait::Walk), s.world().shared.species.speed(crate::Gait::Run)));
    assert_eq!(s.rules().rates, rates);
    assert_eq!(s.rules().tuning, tuning);
    // The animal is as slow as before: one second of running covers the same ground.
    teleport(&mut s, Vec2::new(5.0, 5.0));
    keep_alive(&mut s);
    let before = s.world().shared.bodies[&s.world().shared.player].pos;
    for _ in 0..20 {
        s.step(&[Command::Move { x: 1000, y: 0, gait: crate::Gait::Run }]).unwrap();
    }
    let after = s.world().shared.bodies[&s.world().shared.player].pos;
    assert!((after.x - before.x - speed.1).abs() < 0.05, "ran {} m", after.x - before.x);
}

#[test]
fn watching_a_scavenging_bird_teaches_bin_day() {
    // Toronto-area crew: put the first crow, gull or pigeon beside the raccoon and keep watching.
    let mut s = Sim::new(SimConfig { seed: 3, species: Species::Raccoon }, test_map()).unwrap();
    s.world_mut().modules.humans.humans.clear();
    s.world_mut().modules.humans.pets.clear();
    let watch = trick_db().get("read_bin_day").unwrap();
    let (bird, seconds) = s
        .world()
        .modules
        .crew
        .animals
        .iter()
        .find_map(|a| {
            watch.learn.iter().find_map(|l| match l {
                Learn::Watching { species, seconds } if *species == a.def().id => Some((a.id, *seconds)),
                _ => None,
            })
        })
        .expect("the local crew has a bird to watch");
    let hour = {
        let a = s.world().modules.crew.animals.iter().find(|a| a.id == bird).unwrap();
        (0..24).find(|h| a.is_awake(*h)).unwrap()
    };
    let map = test_map();
    for i in 0..seconds * TICKS_PER_SECOND + 2 {
        let w = s.world_mut();
        w.shared.clock = Clock { day: 0, tick_of_day: hour * TICKS_PER_HOUR + 10 };
        let p = w.shared.bodies[&bird].pos;
        let me = w.shared.player;
        w.shared.bodies.get_mut(&me).unwrap().pos = Vec2::new(p.x + 1.0, p.y);
        keep_alive(&mut s);
        assert!(!st(&s).knows("read_bin_day") || i + 1 >= seconds * TICKS_PER_SECOND, "learned too early");
        let w = s.world_mut();
        let (shared, modules) = (&mut w.shared, &mut w.modules);
        step_tricks(&mut modules.tricks, shared, &map, &modules.crew);
    }
    assert!(st(&s).can(Interaction::ReadBinDay));
    // Out of sight, nothing is learned.
    let mut far = sim(Species::Raccoon);
    teleport(&mut far, Vec2::new(5.0, 5.0));
    for _ in 0..200 * TICKS_PER_SECOND {
        keep_alive(&mut far);
        far.step(&[]).unwrap();
    }
    assert!(!st(&far).knows("read_bin_day"));
}

#[test]
fn state_hash_depends_on_what_was_learned() {
    let mut a = sim(Species::Raccoon);
    let b = sim(Species::Raccoon);
    push(&mut a, EventKind::Ate { kind: FoodKind::Bin });
    push(&mut a, EventKind::Ate { kind: FoodKind::Bin });
    let mut ha = Hasher::new();
    st(&a).hash_into(&mut ha);
    let mut hb = Hasher::new();
    st(&b).hash_into(&mut hb);
    assert_ne!(ha.finish(), hb.finish());
}

// ----- data validation: bad data is rejected with a named reason ---------------------------------

fn load(text: &str) -> Result<TrickDb, TrickError> {
    TrickDb::load(text, species_db())
}

fn err_of(text: &str) -> String {
    load(text).expect_err("should be rejected").to_string()
}

#[test]
fn a_stat_field_is_rejected() {
    let t = TRICK_DATA.replacen("unlocks: OpenLatch,", "unlocks: OpenLatch, speed_bonus: 2.0,", 1);
    assert!(err_of(&t).contains("unknown field 'speed_bonus'"), "{}", err_of(&t));
}

#[test]
fn an_implausible_or_unlisted_trick_is_rejected() {
    // A skunk cannot climb.
    let t = TRICK_DATA.replacen(r#"species: ["stone_marten"],
              requires: (abilities: [Climb]"#, r#"species: ["striped_skunk"],
              requires: (abilities: [Climb]"#, 1);
    let e = err_of(&t);
    assert!(e.contains("jump_between_roofs") && e.contains("cannot"), "{e}");
    // A trick species.ron does not list for that species.
    let t = TRICK_DATA.replacen(r#"species: ["raccoon"],
              requires: (abilities: [OpenLids], diet: []),
              learn: [Doing(practice: AteBin, amount: 2)]"#, r#"species: ["red_fox"],
              requires: (abilities: [], diet: []),
              learn: [Doing(practice: AteBin, amount: 2)]"#, 1);
    assert!(err_of(&t).contains("species.ron does not list"), "{}", err_of(&t));
}

#[test]
fn birds_cannot_learn_and_other_bad_values_are_named() {
    let t = TRICK_DATA.replacen(r#"species: ["red_fox"],
              requires: (abilities: [], diet: []),
              learn: [Doing(practice: Spotted"#, r#"species: ["rock_pigeon"],
              requires: (abilities: [], diet: []),
              learn: [Doing(practice: Spotted"#, 1);
    assert!(err_of(&t).contains("not a playable mammal"), "{}", err_of(&t));
    assert!(err_of(&TRICK_DATA.replacen("unlocks: OpenLatch", "unlocks: Fly", 1)).contains("open_latch.unlocks"));
    assert!(err_of(&TRICK_DATA.replacen("AteBin, amount: 2)", "Eating, amount: 2)", 1)).contains("unknown practice"));
    assert!(err_of(&TRICK_DATA.replacen("AteBin, amount: 2)", "AteBin, amount: 0)", 1)).contains("amount must be"));
    assert!(err_of(&TRICK_DATA.replacen("AteBin, amount: 2)", "AteBin, amount: 2.5)", 1)).contains("whole number"));
    assert!(err_of(&TRICK_DATA.replacen("Watching(species: \"american_crow\"", "Watching(species: \"dodo\"", 1)).contains("unknown species 'dodo'"));
    assert!(err_of("Tricks(tricks: [").contains("parse error"));
    assert!(err_of("Tricks()").contains("missing field"));
}

#[test]
fn a_trick_must_be_learnable_by_doing() {
    let t = TRICK_DATA.replacen("learn: [Doing(practice: AteBin, amount: 2)],\n              unlocks: OpenLatch", "learn: [Watching(species: \"american_crow\", seconds: 30)],\n              unlocks: OpenLatch", 1);
    assert!(err_of(&t).contains("needs at least one Doing"), "{}", err_of(&t));
}

#[test]
fn a_species_trick_without_a_definition_is_rejected() {
    let start = TRICK_DATA.find("        Trick(id: \"freeze_still\"").unwrap();
    let end = TRICK_DATA[start..].find("\"),\n").unwrap() + start + 4;
    let cut = format!("{}{}", &TRICK_DATA[..start], &TRICK_DATA[end..]);
    assert!(err_of(&cut).contains("freeze_still"), "{}", err_of(&cut));
}
