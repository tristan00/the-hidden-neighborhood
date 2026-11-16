use super::*;
use crate::clock::Clock;
use crate::core::command::Command;
use crate::core::log::{ActionLog, Recorder};
use crate::humans::{Alert, Human, HumansState};
use crate::map::test_map;
use crate::species::Species;
use crate::step::{Sim, SimConfig};
use crate::world::World;

fn sim(seed: u64) -> Sim {
    let mut s = Sim::new(SimConfig { seed, species: Species::Raccoon }, test_map()).unwrap();
    let w = s.world_mut();
    w.modules.humans.humans.clear();
    w.modules.humans.pets.clear();
    w.modules.crew.first_contact_day = 0; // these tests are about trust, not the lonely first days
    s
}

fn crew(s: &Sim) -> &CrewState {
    &s.world().modules.crew
}

fn events(s: &Sim) -> Vec<EventKind> {
    s.world().shared.journal.iter().map(|e| e.kind.clone()).collect()
}

fn set_hour(s: &mut Sim, day: u32, hour: u32) {
    s.world_mut().shared.clock = Clock { day, tick_of_day: hour * TICKS_PER_HOUR };
}

const KINDS: [FoodKind; 4] = [FoodKind::Bin, FoodKind::Tree, FoodKind::Garden, FoodKind::PetBowl];

/// A food kind the animal's species eats.
fn food_for(a: &CrewAnimal) -> FoodKind {
    KINDS
        .into_iter()
        .find(|k| a.def().diet.iter().any(|d| k.items().contains(d)))
        .expect("every species eats something one of these offers")
}

/// Index of an animal that is awake at `hour`.
fn pick(s: &Sim, hour: u32) -> usize {
    crew(s).animals.iter().position(|a| a.is_awake(hour)).expect("someone is awake")
}

/// Put animal `i` next to the player, frozen mid-meal, with the given hunger.
fn stage(s: &mut Sim, i: usize, hunger: f32) {
    let w = s.world_mut();
    let p = w.shared.bodies[&w.shared.player].pos;
    let a = &mut w.modules.crew.animals[i];
    a.hunger = hunger;
    a.activity = Activity::Eating;
    a.timer = 100_000;
    a.eat_item = None;
    let id = a.id;
    w.shared.bodies.get_mut(&id).unwrap().pos = Vec2::new(p.x + 1.0, p.y);
}

fn give_food(s: &mut Sim, kind: FoodKind) {
    s.world_mut().modules.crew.carried = Some((kind, 3));
}

fn trust_events(s: &Sim) -> Vec<(CrewCause, f32)> {
    events(s)
        .into_iter()
        .filter_map(|k| match k {
            EventKind::TrustChanged { cause, delta, .. } => Some((cause, delta)),
            _ => None,
        })
        .collect()
}

fn cred_events(s: &Sim) -> Vec<(CrewCause, f32)> {
    events(s)
        .into_iter()
        .filter_map(|k| match k {
            EventKind::CredChanged { cause, delta, .. } => Some((cause, delta)),
            _ => None,
        })
        .collect()
}

fn failures(s: &Sim) -> Vec<ShareFailure> {
    events(s).into_iter().filter_map(|k| if let EventKind::ShareFailed { why } = k { Some(why) } else { None }).collect()
}

/// A sim at midday with animal `i` (awake) staged beside the player and met.
fn met_animal(seed: u64, hunger: f32) -> (Sim, usize) {
    let mut s = sim(seed);
    set_hour(&mut s, 1, 12);
    let i = pick(&s, 12);
    stage(&mut s, i, hunger);
    s.step(&[]).unwrap();
    assert!(crew(&s).animals[i].met, "staged animal is met");
    (s, i)
}

// ----- population ----------------------------------------------------------------------------

#[test]
fn crew_are_local_species_mammals_and_birds() {
    let s = sim(1);
    let c = crew(&s);
    assert!(!c.animals.is_empty());
    for a in &c.animals {
        assert!(a.def().lives_in(&c.region), "{} does not live in {}", a.def().id, c.region);
    }
    assert!(c.animals.iter().any(|a| a.is_bird()), "birds are crew");
    assert!(c.animals.iter().any(|a| !a.is_bird()), "mammals are crew");
    let e = species_db().eligible(&c.region).unwrap();
    for sp in e.crew.iter().chain(e.playable.iter()) {
        assert_eq!(c.animals.iter().filter(|a| a.def().id == sp.id).count(), PER_SPECIES);
    }
    for a in &c.animals {
        let b = &s.world().shared.bodies[&a.id];
        assert!(!s.map().is_blocked(b.pos), "{} starts in a wall", a.name);
    }
}

#[test]
fn same_seed_same_crew_different_seed_differs() {
    let (a, b, c) = (sim(5), sim(5), sim(6));
    assert_eq!(a.state_hash(), b.state_hash());
    assert_ne!(a.state_hash(), c.state_hash());
}

// ----- species-true lives --------------------------------------------------------------------

/// Run the crew alone (no player, no people) for `days`, calling `each` after every tick.
fn run_crew(days: u32, mut each: impl FnMut(&World, &CrewState)) -> CrewState {
    let map = test_map();
    let mut w = World::new(9, Species::Raccoon, map.spawn);
    let mut c = CrewState::populate(&map, 9, &mut w.shared);
    let humans = HumansState::default();
    for _ in 0..days * TICKS_PER_DAY {
        step_crew(&mut c, &mut w.shared, &map, &humans, &Default::default());
        w.shared.clock.advance();
        w.shared.tick += 1;
        each(&w, &c);
    }
    c
}

#[test]
fn animals_only_go_about_in_their_species_active_hours() {
    // A few hours after the window closes are allowed for getting home.
    let grace = 4;
    let mut prev: BTreeMap<EntityId, Vec2> = BTreeMap::new();
    let mut out_of_hours = 0;
    let mut in_hours = 0;
    run_crew(2, |w, c| {
        let hour = w.shared.clock.hour();
        for a in &c.animals {
            let pos = w.shared.bodies[&a.id].pos;
            let moved = prev.get(&a.id).is_some_and(|p| dist(*p, pos) > 1e-4);
            prev.insert(a.id, pos);
            let since_end = (hour + 24 - a.def().active.end_hour()) % 24;
            if a.is_awake(hour) && moved {
                in_hours += 1;
            }
            if !a.is_awake(hour) && since_end >= grace && (moved || a.activity != Activity::Resting) {
                out_of_hours += 1;
            }
        }
    });
    assert!(in_hours > 1000, "animals do go about their day ({in_hours})");
    assert_eq!(out_of_hours, 0, "nobody is up long after their active hours end");
}

#[test]
fn nocturnal_and_diurnal_species_are_busy_at_opposite_times() {
    let (mut night_birds, mut night_mammals, mut day_birds, mut day_nocturnal) = (0u32, 0u32, 0u32, 0u32);
    run_crew(2, |w, c| {
        let hour = w.shared.clock.hour();
        let busy = |a: &CrewAnimal| a.activity != Activity::Resting;
        for a in &c.animals {
            if hour == 2 || hour == 3 {
                if a.is_bird() && busy(a) {
                    night_birds += 1;
                }
                if !a.is_bird() && a.def().active.start_hour() >= 19 && busy(a) {
                    night_mammals += 1;
                }
            }
            if hour == 13 {
                if a.is_bird() && busy(a) {
                    day_birds += 1;
                }
                if a.def().active.start_hour() >= 19 && busy(a) {
                    day_nocturnal += 1;
                }
            }
        }
    });
    assert_eq!(night_birds, 0, "birds sleep at night");
    assert!(night_mammals > 0, "nocturnal mammals are out at night");
    assert!(day_birds > 0, "birds are out by day");
    assert_eq!(day_nocturnal, 0, "nocturnal mammals sleep at midday");
}

#[test]
fn animals_eat_only_what_their_species_eats() {
    let c = run_crew(3, |_, _| {});
    let mut total = 0;
    for a in &c.animals {
        for (item, n) in &a.meals {
            assert!(a.def().diet.contains(item), "{} ate {:?}", a.def().id, item);
            total += n;
        }
    }
    assert!(total >= 10, "the crew actually eats ({total} meals)");
    let kinds: std::collections::BTreeSet<_> = c.animals.iter().flat_map(|a| a.meals.keys().copied()).collect();
    assert!(kinds.len() >= 3, "varied diets get eaten: {kinds:?}");
}

#[test]
fn small_animals_get_hungry_faster_than_big_ones() {
    let map = test_map();
    let mut w = World::new(1, Species::Raccoon, map.spawn);
    let mut c = CrewState::populate(&map, 1, &mut w.shared);
    let humans = HumansState::default();
    c.spots.clear(); // nothing to eat anywhere
    for a in &mut c.animals {
        a.hunger = 0.0;
    }
    set_clock(&mut w, 12);
    for _ in 0..TICKS_PER_HOUR * 3 {
        step_crew(&mut c, &mut w.shared, &map, &humans, &Default::default());
        w.shared.clock.advance();
    }
    let hunger = |id: &str| c.animals.iter().find(|a| a.def().id == id).map(|a| a.hunger);
    let (small, big) = (hunger("house_sparrow").unwrap(), hunger("eurasian_badger").or(hunger("red_fox")).unwrap());
    assert!(small > big, "sparrow {small} vs larger animal {big}");
}

fn set_clock(w: &mut World, hour: u32) {
    w.shared.clock = Clock { day: 1, tick_of_day: hour * TICKS_PER_HOUR };
}

#[test]
fn a_person_next_to_an_animal_sends_it_running_home() {
    let map = test_map();
    let mut s = Sim::new(SimConfig { seed: 3, species: Species::Raccoon }, map).unwrap();
    set_hour(&mut s, 1, 12);
    let i = pick(&s, 12);
    let id = crew(&s).animals[i].id;
    let pos = s.world().shared.bodies[&id].pos;
    // Turn an existing resident into a bystander right beside the animal.
    let mut h: Human = s.world().modules.humans.humans[0].clone();
    let hid = h.id;
    h.presence = Presence::Outside;
    h.mind.alert = Alert::Unaware;
    s.world_mut().modules.humans.humans = vec![h];
    s.world_mut().modules.humans.pets.clear();
    s.world_mut().shared.bodies.get_mut(&hid).unwrap().pos = Vec2::new(pos.x + 0.5, pos.y);
    s.world_mut().modules.crew.animals[i].activity = Activity::Idle;
    s.world_mut().modules.crew.animals[i].timer = 1000;
    // Step the crew alone so the person does not wander off first.
    let World { shared, modules } = s.world_mut();
    let map = test_map();
    step_crew(&mut modules.crew, shared, &map, &modules.humans, &modules.calls);
    assert_eq!(modules.crew.animals[i].activity, Activity::Fleeing);
}

// ----- trust and cred: rising ----------------------------------------------------------------

#[test]
fn sharing_food_with_a_hungry_animal_raises_trust_and_cred() {
    let (mut s, i) = met_animal(2, 0.8);
    let kind = food_for(&crew(&s).animals[i]);
    give_food(&mut s, kind);
    let (t0, c0, h0) = (crew(&s).animals[i].trust, crew(&s).cred, crew(&s).animals[i].hunger);
    stage(&mut s, i, h0);
    s.step(&[Command::Share]).unwrap();
    let a = &crew(&s).animals[i];
    assert!(a.trust > t0, "trust {t0} -> {}", a.trust);
    assert!(crew(&s).cred > c0);
    assert!(a.hunger < h0, "the animal was fed");
    assert!(trust_events(&s).iter().any(|(c, d)| *c == CrewCause::Helped && *d > 0.0));
    assert!(cred_events(&s).iter().any(|(c, d)| *c == CrewCause::Helped && *d > 0.0));
    assert_eq!(crew(&s).carried.unwrap().1, 2, "one portion given");
}

#[test]
fn helping_a_hungry_animal_earns_more_than_sharing_with_a_peckish_one() {
    let gain = |hunger: f32, cause: CrewCause| {
        let (mut s, i) = met_animal(2, hunger);
        s.world_mut().modules.crew.animals[i].personality.sociability = 0.5;
        s.world_mut().modules.crew.animals[i].trust = 0.2;
        let k = food_for(&crew(&s).animals[i]);
        give_food(&mut s, k);
        stage(&mut s, i, hunger);
        s.step(&[Command::Share]).unwrap();
        trust_events(&s).iter().find(|(c, _)| *c == cause).unwrap_or_else(|| panic!("{cause:?}")).1
    };
    assert!(gain(0.9, CrewCause::Helped) > gain(0.3, CrewCause::Shared));
}

#[test]
fn keeping_a_promise_raises_trust_and_cred() {
    let (mut s, i) = met_animal(4, 0.8);
    s.step(&[Command::Promise]).unwrap();
    assert_eq!(crew(&s).promises.len(), 1);
    assert!(events(&s).iter().any(|k| matches!(k, EventKind::PromiseMade { .. })));
    let kind = food_for(&crew(&s).animals[i]);
    give_food(&mut s, kind);
    stage(&mut s, i, 0.8);
    s.step(&[Command::Share]).unwrap();
    assert!(crew(&s).promises.is_empty(), "promise closed");
    assert!(trust_events(&s).iter().any(|(c, d)| *c == CrewCause::KeptPromise && *d > 0.0));
    assert!(cred_events(&s).iter().any(|(c, d)| *c == CrewCause::KeptPromise && *d >= KEPT_CRED - 1e-3));
}

#[test]
fn a_fair_split_raises_trust_and_cred() {
    let (mut s, i) = met_animal(4, 0.1);
    let id = crew(&s).animals[i].id;
    let (t0, c0) = (crew(&s).animals[i].trust, crew(&s).cred);
    let World { shared, modules } = s.world_mut();
    modules.crew.split_loot(shared, 10.0, &[(id, 1.0, 10.0)]).unwrap();
    assert!(modules.crew.animals[i].trust > t0);
    assert!(modules.crew.cred > c0);
}

// ----- trust and cred: falling ---------------------------------------------------------------

#[test]
fn a_bad_split_lowers_trust_and_cred_and_greedy_animals_mind_more() {
    let (mut s, i) = met_animal(6, 0.1);
    let j = (0..crew(&s).animals.len()).find(|&j| j != i).unwrap();
    let (a_id, b_id) = (crew(&s).animals[i].id, crew(&s).animals[j].id);
    {
        let m = &mut s.world_mut().modules.crew;
        m.animals[j].met = true;
        m.animals[j].trust = 0.5;
        m.animals[i].trust = 0.5;
        m.animals[i].personality.greed = 1.0;
        m.animals[j].personality.greed = 0.0;
        m.cred = 30.0;
    }
    let before = s.world().shared.journal.len();
    let World { shared, modules } = s.world_mut();
    // Equal contributions; the player keeps nearly all of it.
    modules.crew.split_loot(shared, 10.0, &[(a_id, 1.0, 0.5), (b_id, 1.0, 0.5)]).unwrap();
    let (ta, tb) = (modules.crew.animals[i].trust, modules.crew.animals[j].trust);
    assert!(ta < 0.5 && tb < 0.5);
    assert!(ta < tb, "the greedy one minds more ({ta} vs {tb})");
    assert!(modules.crew.cred < 30.0);
    let causes: Vec<_> = shared.journal[before..]
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::TrustChanged { cause, .. } | EventKind::CredChanged { cause, .. } => Some(*cause),
            _ => None,
        })
        .collect();
    assert!(!causes.is_empty() && causes.iter().all(|c| *c == CrewCause::BadSplit));
}

#[test]
fn bad_loot_split_input_is_rejected_and_changes_nothing() {
    let (mut s, i) = met_animal(6, 0.1);
    let id = crew(&s).animals[i].id;
    let before = s.state_hash();
    let World { shared, modules } = s.world_mut();
    let c = &mut modules.crew;
    let inv = |r: Result<(), CrewError>| matches!(r, Err(CrewError::InvalidSplit(_)));
    assert!(inv(c.split_loot(shared, 0.0, &[(id, 1.0, 0.0)])));
    assert!(inv(c.split_loot(shared, 5.0, &[])));
    assert!(inv(c.split_loot(shared, 5.0, &[(id, -1.0, 1.0)])));
    assert!(inv(c.split_loot(shared, 5.0, &[(id, 1.0, f32::NAN)])));
    assert!(inv(c.split_loot(shared, 5.0, &[(id, 1.0, 9.0)])));
    assert!(inv(c.split_loot(shared, 5.0, &[(id, 0.0, 0.0)])));
    assert!(inv(c.split_loot(shared, 5.0, &[(id, 1.0, 1.0), (id, 1.0, 1.0)])));
    assert!(matches!(c.split_loot(shared, 5.0, &[(EntityId(8888), 1.0, 1.0)]), Err(CrewError::UnknownAnimal(_))));
    let unmet = c.animals.iter().find(|a| !a.met).unwrap().id;
    assert!(matches!(c.split_loot(shared, 5.0, &[(unmet, 1.0, 1.0)]), Err(CrewError::NotMet(_))));
    assert!(matches!(c.help(shared, unmet, 1.0), Err(CrewError::NotMet(_))));
    assert!(matches!(c.help(shared, EntityId(8888), 1.0), Err(CrewError::UnknownAnimal(_))));
    assert!(inv(c.help(shared, id, 0.0)));
    assert_eq!(before, s.state_hash(), "errors leave the state alone");
}

#[test]
fn being_caught_lowers_cred_and_every_met_animals_trust() {
    let (mut s, i) = met_animal(7, 0.1);
    {
        let m = &mut s.world_mut().modules.crew;
        m.cred = 40.0;
        m.animals[i].trust = 0.6;
    }
    let tick = s.tick();
    s.world_mut().shared.journal.push(Event {
        tick,
        kind: EventKind::Captured { cause: crate::survival::CaptureCause::Human, days: 1, woke_at: Vec2::new(1.0, 1.0) },
    });
    s.step(&[]).unwrap();
    assert!(crew(&s).cred < 40.0);
    assert!(crew(&s).animals[i].trust < 0.6);
    assert!(trust_events(&s).iter().any(|(c, d)| *c == CrewCause::Caught && *d < 0.0));
    assert!(cred_events(&s).iter().any(|(c, d)| *c == CrewCause::Caught && *d < 0.0));
}

#[test]
fn breaking_a_promise_lowers_trust_and_cred() {
    let (mut s, i) = met_animal(8, 0.8);
    s.step(&[Command::Promise]).unwrap();
    {
        let m = &mut s.world_mut().modules.crew;
        m.cred = 20.0;
        m.animals[i].trust = 0.5;
    }
    let due = crew(&s).promises[0].due_day;
    set_hour(&mut s, due + 1, 12);
    stage(&mut s, i, 0.5);
    s.step(&[]).unwrap();
    assert!(crew(&s).promises.is_empty());
    assert!(crew(&s).animals[i].trust < 0.5);
    assert!(trust_events(&s).iter().any(|(c, _)| *c == CrewCause::BrokenPromise));
    assert!(cred_events(&s).iter().any(|(c, d)| *c == CrewCause::BrokenPromise && *d < 0.0));
}

#[test]
fn abandoning_a_trusting_animal_costs_trust_and_cred_once_per_lapse() {
    let (mut s, i) = met_animal(9, 0.3);
    {
        let m = &mut s.world_mut().modules.crew;
        m.cred = 20.0;
        m.animals[i].trust = 0.6;
        m.animals[i].personality.patience = 0.0; // tolerates 2 days
    }
    let day = s.world().shared.clock.day;
    // The animal is far from the player and stays put.
    {
        let w = s.world_mut();
        let a = &mut w.modules.crew.animals[i];
        a.activity = Activity::Eating;
        a.timer = 100_000;
        let id = a.id;
        w.shared.bodies.get_mut(&id).unwrap().pos = Vec2::new(10.0, 10.0);
    }
    let abandons = |s: &Sim| trust_events(s).iter().filter(|(c, _)| *c == CrewCause::Abandoned).count();
    set_hour(&mut s, day + 1, 12);
    s.step(&[]).unwrap();
    assert_eq!(abandons(&s), 0, "a day away is not abandonment");
    set_hour(&mut s, day + 3, 12);
    s.step(&[]).unwrap();
    assert_eq!(abandons(&s), 1);
    assert!(crew(&s).animals[i].trust < 0.6);
    assert!(cred_events(&s).iter().any(|(c, d)| *c == CrewCause::Abandoned && *d < 0.0));
    s.step(&[]).unwrap();
    assert_eq!(abandons(&s), 1, "fires once per lapse");
}

#[test]
fn animals_with_little_trust_are_not_abandoned() {
    let (mut s, i) = met_animal(9, 0.3);
    s.world_mut().modules.crew.animals[i].trust = 0.1;
    set_hour(&mut s, 30, 12);
    s.step(&[]).unwrap();
    assert!(trust_events(&s).iter().all(|(c, _)| *c != CrewCause::Abandoned));
}

// ----- explicit failures ---------------------------------------------------------------------

#[test]
fn share_and_promise_failures_are_journaled_and_move_no_trust() {
    let mut s = sim(11);
    set_hour(&mut s, 1, 12);
    s.step(&[Command::Share]).unwrap();
    s.step(&[Command::Promise]).unwrap();
    assert_eq!(failures(&s), vec![ShareFailure::NobodyNear, ShareFailure::NobodyNear]);

    // Carrying nothing.
    let (mut s, i) = met_animal(11, 0.8);
    stage(&mut s, i, 0.8);
    s.step(&[Command::Share]).unwrap();
    assert!(failures(&s).contains(&ShareFailure::NothingToShare));

    // Food the species does not eat.
    let a = &crew(&s).animals[i];
    if let Some(k) = KINDS.into_iter().find(|k| !a.def().diet.iter().any(|d| k.items().contains(d))) {
        give_food(&mut s, k);
        stage(&mut s, i, 0.8);
        s.step(&[Command::Share]).unwrap();
        assert!(failures(&s).contains(&ShareFailure::WrongFood));
    }

    // Not hungry.
    let kind = food_for(&crew(&s).animals[i]);
    give_food(&mut s, kind);
    stage(&mut s, i, 0.05);
    s.step(&[Command::Share]).unwrap();
    assert!(failures(&s).contains(&ShareFailure::NotHungry));

    // Already promised.
    s.step(&[Command::Promise]).unwrap();
    stage(&mut s, i, 0.05);
    s.step(&[Command::Promise]).unwrap();
    assert!(failures(&s).contains(&ShareFailure::AlreadyPromised));

    assert!(trust_events(&s).is_empty(), "failures never move trust: {:?}", trust_events(&s));
}

#[test]
fn sleeping_animals_cannot_be_shared_with() {
    let mut s = sim(12);
    set_hour(&mut s, 1, 12);
    let i = crew(&s).animals.iter().position(|a| !a.is_awake(12)).unwrap();
    let id = crew(&s).animals[i].id;
    let p = s.world().shared.bodies[&s.world().shared.player].pos;
    s.world_mut().shared.bodies.get_mut(&id).unwrap().pos = Vec2::new(p.x + 1.0, p.y);
    s.world_mut().modules.crew.carried = Some((FoodKind::Bin, 2));
    s.step(&[Command::Share]).unwrap();
    assert_eq!(failures(&s), vec![ShareFailure::Asleep]);
}

#[test]
fn more_than_one_share_per_tick_is_rejected() {
    let mut s = sim(12);
    let before = s.state_hash();
    assert!(s.step(&[Command::Share, Command::Share]).is_err());
    assert!(s.step(&[Command::Promise, Command::Promise]).is_err());
    assert_eq!(before, s.state_hash());
}

// ----- meeting and bounds --------------------------------------------------------------------

#[test]
fn meeting_happens_once_and_starts_trust_low() {
    let (mut s, i) = met_animal(13, 0.3);
    s.step(&[]).unwrap();
    let a = &crew(&s).animals[i];
    assert!(a.trust > 0.04 && a.trust < 0.3, "{}", a.trust);
    assert_eq!(events(&s).iter().filter(|k| matches!(k, EventKind::CrewMet { who } if *who == a.id)).count(), 1);
}

#[test]
fn cred_tiers_follow_cred() {
    assert_eq!(CredTier::of(0.0), CredTier::Stranger);
    assert_eq!(CredTier::of(12.0), CredTier::Newcomer);
    assert_eq!(CredTier::of(30.0), CredTier::Known);
    assert_eq!(CredTier::of(60.0), CredTier::Respected);
    assert_eq!(CredTier::of(100.0), CredTier::Pillar);
}

#[test]
fn trust_and_cred_stay_in_range() {
    let (mut s, i) = met_animal(14, 0.9);
    let id = crew(&s).animals[i].id;
    let World { shared, modules } = s.world_mut();
    for _ in 0..200 {
        modules.crew.help(shared, id, 3.0).unwrap();
    }
    assert!(modules.crew.animals[i].trust <= 1.0 && modules.crew.cred <= MAX_CRED);
    for _ in 0..200 {
        modules.crew.split_loot(shared, 10.0, &[(id, 1.0, 0.0)]).unwrap();
    }
    assert!(modules.crew.animals[i].trust >= 0.0 && modules.crew.cred >= 0.0);
}

#[test]
fn share_and_promise_commands_round_trip_through_the_log() {
    let mut rec = Recorder::new(sim(15)).unwrap();
    rec.step(&[Command::Share]).unwrap();
    rec.step(&[Command::Promise]).unwrap();
    rec.step(&[]).unwrap();
    let text = rec.log().to_text();
    assert!(text.contains(" share\n") && text.contains(" promise\n"));
    assert_eq!(&ActionLog::parse(&text).unwrap(), rec.log());
}
