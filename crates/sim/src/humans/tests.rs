use super::perception::Motion;
use super::*;
use crate::clock::Clock;
use crate::core::{EventKind, SimError};
use crate::map::{test_map, MapData, Vec2};
use crate::species::Species;
use crate::world::World;

const FAR_CORNER: Vec2 = Vec2::new(5.0, 5.0);

fn world_with(seed: u64, map: &MapData, hour: u32) -> World {
    let mut w = World::new(seed, Species::Raccoon, map.spawn);
    w.modules.humans = HumansState::populate(map, &mut w.shared);
    w.shared.clock = Clock::starting_at_hour(hour);
    w.shared.bodies.get_mut(&w.shared.player).unwrap().pos = FAR_CORNER;
    w.modules.humans.prev_player = Some(FAR_CORNER);
    w
}

fn tick(w: &mut World, map: &MapData) {
    let World { shared, modules } = w;
    step_humans(&mut modules.humans, shared, map);
    shared.clock.advance();
    shared.tick += 1;
}

fn run_to(w: &mut World, map: &MapData, day: u32, hour: u32, minute: u32) {
    let target = (day, hour * 360 + minute * 6);
    while (w.shared.clock.day, w.shared.clock.tick_of_day) < target {
        tick(w, map);
    }
}

fn pos(w: &World, id: EntityId) -> Vec2 {
    w.shared.bodies[&id].pos
}

/// A single stationary human outside at `at`, facing away from `center`, with no pets.
fn lone_human(w: &mut World, at: Vec2, center: Vec2) -> usize {
    let id = w.shared.ids.alloc();
    w.shared.bodies.insert(id, Body { pos: at, heading: Vec2::new(at.x - center.x, at.y - center.y) });
    let st = &mut w.modules.humans;
    st.households.clear();
    st.humans.clear();
    st.pets.clear();
    st.households.push(Household {
        building: 0,
        center,
        door: at,
        kerb: at,
        bin_home: None,
        bin_kerb: None,
        bin_out: false,
        yard: at,
        walk_far: at,
        lights_on: false,
    });
    st.humans.push(Human {
        id,
        household: 0,
        role: Role::Homebody,
        schedule: vec![Slot { from: 0, to: 1440, activity: Activity::Bbq, days: DayRule::Daily }],
        jitter: 0,
        presence: Presence::Outside,
        mind: Mind::new(),
        activity: Activity::Bbq,
        slot_key: None,
        done: None,
        seq_i: 0,
        walker: Walker::default(),
        walking_dog: false,
        catch_cooldown: 0,
        sweep: 1.0,
    });
    0
}

fn lone_pet(w: &mut World, kind: PetKind, at: Vec2, heading: Vec2) {
    let id = w.shared.ids.alloc();
    w.shared.bodies.insert(id, Body { pos: at, heading });
    w.modules.humans.pets.push(Pet {
        id,
        household: 0,
        kind,
        presence: Presence::Outside,
        mind: Mind::new(),
        territory_center: at,
        territory_radius: 10.0,
        walker: Walker::default(),
        roam_goal: None,
        pause: 1_000_000,
        noise_cooldown: 0,
    });
}

fn set_player(w: &mut World, p: Vec2) {
    w.shared.bodies.get_mut(&w.shared.player).unwrap().pos = p;
    w.modules.humans.prev_player = Some(p);
}

#[test]
fn population_is_deterministic_and_fills_the_houses() {
    let map = test_map();
    let a = world_with(3, &map, 0);
    let b = world_with(3, &map, 0);
    assert_eq!(a.modules.humans.households.len(), 6);
    assert_eq!(a.modules.humans.skipped_homes, 0);
    assert!(a.modules.humans.humans.len() >= 6);
    assert_eq!(a.state_hash(), b.state_hash());
    assert_ne!(a.state_hash(), world_with(4, &map, 0).state_hash());
    for h in &a.modules.humans.humans {
        assert!(a.shared.bodies.contains_key(&h.id));
    }
}

/// First seed whose household 0.. has a commuting adult with a bin and a dog.
fn commuter_with_bin_and_dog(map: &MapData) -> (World, usize) {
    for seed in 1..400 {
        let w = world_with(seed, map, 0);
        let st = &w.modules.humans;
        for (hi, hh) in st.households.iter().enumerate() {
            let adult = st.humans.iter().position(|h| h.household == hi);
            if let Some(ai) = adult {
                if st.humans[ai].role == Role::Commuter
                    && hh.bin_home.is_some()
                    && st.pets.iter().any(|p| p.household == hi && p.kind == PetKind::Dog)
                {
                    return (w, ai);
                }
            }
        }
    }
    panic!("no suitable household in 400 seeds");
}

#[test]
fn household_follows_its_routine_across_days() {
    let map = test_map();
    let (mut w, ai) = commuter_with_bin_and_dog(&map);
    let hi = w.modules.humans.humans[ai].household;
    let id = w.modules.humans.humans[ai].id;
    let jitter = w.modules.humans.humans[ai].jitter;
    assert!(jitter.abs() <= 15);
    let presence = |w: &World| w.modules.humans.humans[ai].presence;
    let bin_out = |w: &World| w.modules.humans.households[hi].bin_out;

    // Day 1 (Monday), day 2, 3 (Wed), 4 (Thu): asleep at 03:00, at work at noon, home in the evening.
    let mut walked_dog_days = 0;
    for day in 1..=4u32 {
        run_to(&mut w, &map, day, 3, 0);
        assert_eq!(presence(&w), Presence::Indoors, "day {day} 03:00");
        // Morning dog walk: outside at some point between 06:45 and 07:45 and the dog is with them.
        let mut outside = false;
        let mut dog_near = false;
        while w.shared.clock.hour() < 8 {
            tick(&mut w, &map);
            if w.modules.humans.humans[ai].activity == Activity::DogWalk && presence(&w) == Presence::Outside {
                outside = true;
                let dog = w.modules.humans.pets.iter().find(|p| p.household == hi && p.kind == PetKind::Dog).unwrap();
                if dist(pos(&w, dog.id), pos(&w, id)) < 3.5 {
                    dog_near = true;
                }
            }
        }
        // Thursday 07:00 is bin day instead of the walk.
        if day != 4 {
            assert!(outside, "day {day} dog walk");
            assert!(dog_near, "day {day} dog follows the walker");
            walked_dog_days += 1;
        }
        run_to(&mut w, &map, day, 12, 0);
        assert_eq!(presence(&w), Presence::Away, "day {day} noon");
        run_to(&mut w, &map, day, 19, 0);
        assert!(matches!(presence(&w), Presence::Indoors | Presence::Outside), "day {day} 19:00");
        if day == 3 {
            assert!(!bin_out(&w), "bin still home at 19:00 Wednesday");
            run_to(&mut w, &map, day, 22, 0);
            assert!(bin_out(&w), "bin at the kerb on collection night");
            assert_eq!(w.modules.humans.households[hi].bin_pos(), w.modules.humans.households[hi].bin_kerb);
        }
        if day == 4 {
            run_to(&mut w, &map, day, 9, 0);
        }
    }
    assert_eq!(walked_dog_days, 3);
    assert!(!bin_out(&w), "bin brought back Thursday morning");
    assert_eq!(w.modules.humans.households[hi].bin_pos(), w.modules.humans.households[hi].bin_home);

    // Saturday evening: barbecue in the yard from 17:30 (the 18:30 dog walk then interrupts it).
    run_to(&mut w, &map, 6, 17, 20);
    let yard = w.modules.humans.households[hi].yard;
    let mut closest = f32::MAX;
    while w.shared.clock.hour() < 18 || w.shared.clock.tick_of_day < 18 * 360 + 25 * 6 {
        tick(&mut w, &map);
        closest = closest.min(dist(pos(&w, id), yard));
    }
    assert!(closest < 1.5, "never reached the yard; closest {closest}");
    run_to(&mut w, &map, 6, 19, 0);
    // Weekend: no commute on Saturday noon.
    run_to(&mut w, &map, 7, 12, 0);
    assert_ne!(presence(&w), Presence::Away);
    // Nobody ever failed to find a route.
    assert!(!w.shared.journal.iter().any(|e| matches!(e.kind, EventKind::RouteFailed { .. })));
}

#[test]
fn night_shift_and_late_smoker_keep_their_odd_hours() {
    let map = test_map();
    for seed in 1..400 {
        let mut w = world_with(seed, &map, 0);
        let st = &w.modules.humans;
        let night = st.humans.iter().position(|h| h.role == Role::NightShift);
        let smoker = st.humans.iter().position(|h| h.role == Role::Smoker);
        let (Some(n), Some(s)) = (night, smoker) else { continue };
        run_to(&mut w, &map, 1, 1, 0);
        assert_eq!(w.modules.humans.humans[n].presence, Presence::Away, "night worker out at 01:00");
        run_to(&mut w, &map, 1, 11, 0);
        assert_eq!(w.modules.humans.humans[n].presence, Presence::Indoors, "night worker asleep at 11:00");
        // Smoker steps out at ~23:10.
        run_to(&mut w, &map, 1, 23, 12);
        let hh = &w.modules.humans.households[w.modules.humans.humans[s].household];
        assert_eq!(w.modules.humans.humans[s].presence, Presence::Outside);
        assert!(dist(pos(&w, w.modules.humans.humans[s].id), hh.door) < 1.0);
        run_to(&mut w, &map, 2, 0, 30);
        assert_eq!(w.modules.humans.humans[s].presence, Presence::Indoors);
        return;
    }
    panic!("no household set with a night worker and a smoker");
}

#[test]
fn dogs_and_cats_keep_to_their_territories() {
    let map = test_map();
    let (mut w, _) = commuter_with_bin_and_dog(&map);
    let hi_dog = w.modules.humans.pets.iter().find(|p| p.kind == PetKind::Dog).map(|p| p.household).unwrap();
    let dogs: Vec<usize> =
        (0..w.modules.humans.pets.len()).filter(|&i| w.modules.humans.pets[i].kind == PetKind::Dog).collect();
    let cats: Vec<usize> =
        (0..w.modules.humans.pets.len()).filter(|&i| w.modules.humans.pets[i].kind == PetKind::Cat).collect();
    let _ = hi_dog;
    run_to(&mut w, &map, 1, 10, 0);
    let mut seen_cat_indoors_by_day = 0;
    let mut moved = vec![false; w.modules.humans.pets.len()];
    let mut last: Vec<Vec2> = w.modules.humans.pets.iter().map(|p| pos(&w, p.id)).collect();
    while w.shared.clock.hour() < 16 {
        tick(&mut w, &map);
        for &i in &dogs {
            let p = &w.modules.humans.pets[i];
            assert_eq!(p.presence, Presence::Outside, "dogs are out in the day");
            let d = dist(pos(&w, p.id), p.territory_center);
            assert!(d <= p.territory_radius + 1.0, "dog strayed {d} m from its yard (radius {})", p.territory_radius);
            if dist(pos(&w, p.id), last[i]) > 2.0 {
                moved[i] = true;
            }
        }
        for &i in &cats {
            if w.modules.humans.pets[i].presence == Presence::Indoors {
                seen_cat_indoors_by_day += 1;
            }
        }
    }
    assert!(dogs.iter().all(|&i| moved[i]), "dogs wander");
    if !cats.is_empty() {
        assert!(seen_cat_indoors_by_day > 0, "cats sleep indoors by day");
        run_to(&mut w, &map, 1, 23, 0);
        for &i in &cats {
            let p = &w.modules.humans.pets[i];
            assert_eq!(p.presence, Presence::Outside, "cats prowl at night");
            assert!(dist(pos(&w, p.id), p.territory_center) <= p.territory_radius + 1.0);
        }
    }
    // The dog is in its kennel-free yard at night? No: dogs come in at 22:00.
    run_to(&mut w, &map, 2, 0, 0);
    for &i in &dogs {
        assert_eq!(w.modules.humans.pets[i].presence, Presence::Indoors, "dogs sleep indoors");
    }
}

#[test]
fn human_notices_player_in_light_but_not_in_shadow_at_same_distance() {
    let map = test_map();
    // Same 12 m gap, same cone, same time (23:00), same player behaviour; only the light differs.
    let run = |human_at: Vec2, player_at: Vec2| {
        let mut w = world_with(1, &map, 23);
        lone_human(&mut w, human_at, Vec2::new(human_at.x + 1.0, human_at.y));
        set_player(&mut w, player_at);
        let light = perception::light_at(&map, &w.shared.clock, &[], player_at);
        let mut peak = 0.0_f32;
        let mut states = Vec::new();
        for _ in 0..200 {
            set_player(&mut w, player_at);
            tick(&mut w, &map);
            let m = &w.modules.humans.humans[0].mind;
            peak = peak.max(m.awareness);
            if states.last() != Some(&m.alert) {
                states.push(m.alert);
            }
        }
        (light, peak, states, w)
    };
    // Under the lamp at (40, 95.5) vs. mid-block far from any lamp.
    let (lit, lit_peak, lit_states, w) = run(Vec2::new(58.0, 100.0), Vec2::new(46.0, 100.0));
    let (dark, dark_peak, dark_states, _) = run(Vec2::new(140.0, 100.0), Vec2::new(128.0, 100.0));
    assert!(lit > 0.5, "lamp pool light {lit}");
    assert!(dark < 0.2, "shadow light {dark}");
    assert!((dist(Vec2::new(58.0, 100.0), Vec2::new(46.0, 100.0)) - dist(Vec2::new(140.0, 100.0), Vec2::new(128.0, 100.0))).abs() < 1e-3);
    assert!(lit_states.contains(&Alert::Curious), "noticed in light: {lit_states:?}");
    assert!(lit_states.contains(&Alert::Chasing), "{lit_states:?}");
    assert_eq!(dark_states, vec![Alert::Unaware], "did not notice in shadow");
    assert_eq!(dark_peak, 0.0);
    assert!(lit_peak >= 1.0);
    // The tell is readable while chasing, and the journal says who noticed.
    assert!(w.shared.journal.iter().any(|e| matches!(e.kind, EventKind::AlertChanged { to: Alert::Chasing, .. })));
}

#[test]
fn vision_cone_and_walls_limit_sight() {
    let map = test_map();
    let w = world_with(1, &map, 12); // noon: everything is lit
    let scene = perception::Scene { map: &map, clock: &w.shared.clock, lights: &[] };
    let eye = Vec2::new(50.0, 100.0);
    let see = |h: Vec2, t: Vec2| perception::vision_strength(&scene, &Senses::HUMAN, eye, h, t, Motion::Walk);
    assert!(see(Vec2::new(1.0, 0.0), Vec2::new(60.0, 100.0)) > 0.0);
    assert_eq!(see(Vec2::new(-1.0, 0.0), Vec2::new(60.0, 100.0)), 0.0, "behind them");
    assert_eq!(see(Vec2::new(1.0, 0.0), Vec2::new(80.0, 100.0)), 0.0, "out of range");
    // The house at (44..58, 116..130) blocks a look north through it.
    assert_eq!(see(Vec2::new(0.0, 1.0), Vec2::new(50.0, 135.0)), 0.0, "behind a wall");
    // Running is more conspicuous than sneaking.
    let at = |m| perception::vision_strength(&scene, &Senses::HUMAN, eye, Vec2::new(1.0, 0.0), Vec2::new(60.0, 100.0), m);
    assert!(at(Motion::Run) > at(Motion::Walk) && at(Motion::Walk) > at(Motion::Sneak));
}

#[test]
fn dogs_smell_what_humans_cannot_see() {
    let map = test_map();
    // 20:00 (dogs and cats both out), the player 8 m directly behind the observer: outside every cone.
    let behind = |kind: Option<PetKind>| {
        let mut w = world_with(1, &map, 20);
        let at = Vec2::new(140.0, 100.0);
        lone_human(&mut w, at, Vec2::new(139.0, 100.0)); // faces east, player to the west
        match kind {
            Some(k) => {
                w.modules.humans.humans.clear();
                lone_pet(&mut w, k, at, Vec2::new(1.0, 0.0));
            }
            None => {}
        }
        set_player(&mut w, Vec2::new(132.0, 100.0));
        let mut alerts = Vec::new();
        for _ in 0..100 {
            set_player(&mut w, Vec2::new(132.0, 100.0));
            tick(&mut w, &map);
            let a = match kind {
                Some(_) => w.modules.humans.pets[0].mind.alert,
                None => w.modules.humans.humans[0].mind.alert,
            };
            alerts.push(a);
        }
        *alerts.last().unwrap()
    };
    assert_eq!(behind(None), Alert::Unaware, "a human cannot smell or see behind");
    assert_ne!(behind(Some(PetKind::Dog)), Alert::Unaware, "dog smells at 8 m");
    assert_eq!(behind(Some(PetKind::Cat)), Alert::Unaware, "cat smell range is 5 m");
}

#[test]
fn noise_makes_a_human_curious_then_searching_then_unaware() {
    let map = test_map();
    let mut w = world_with(1, &map, 12);
    lone_human(&mut w, Vec2::new(140.0, 100.0), Vec2::new(141.0, 100.0)); // facing east
    // A clatter 6 m behind them (west).
    w.modules.humans.emit_noise(Vec2::new(134.0, 100.0), 9.0, NoiseSource::Other).unwrap();
    tick(&mut w, &map);
    assert_eq!(w.modules.humans.humans[0].mind.alert, Alert::Curious);
    assert_eq!(w.modules.humans.humans[0].tell(), Tell::Startled);
    // Quiet again: goes to look.
    let mut states = vec![Alert::Curious];
    for _ in 0..600 {
        tick(&mut w, &map);
        let a = w.modules.humans.humans[0].mind.alert;
        if states.last() != Some(&a) {
            states.push(a);
        }
    }
    assert_eq!(states, vec![Alert::Curious, Alert::Searching, Alert::Unaware]);
    // And never heard from too far away.
    let mut w = world_with(1, &map, 12);
    lone_human(&mut w, Vec2::new(140.0, 100.0), Vec2::new(141.0, 100.0));
    w.modules.humans.emit_noise(Vec2::new(100.0, 100.0), 9.0, NoiseSource::Other).unwrap();
    tick(&mut w, &map);
    assert_eq!(w.modules.humans.humans[0].mind.alert, Alert::Unaware);
}

#[test]
fn bad_noise_is_rejected() {
    let mut st = HumansState::default();
    for (p, r) in [(Vec2::new(1.0, 1.0), 0.0), (Vec2::new(f32::NAN, 1.0), 3.0), (Vec2::new(1.0, 1.0), f32::INFINITY)] {
        assert!(matches!(st.emit_noise(p, r, NoiseSource::Other), Err(SimError::InvalidCommand(_))));
    }
    assert!(st.noises.is_empty());
}

#[test]
fn pets_have_their_own_tells() {
    let mut p = Pet {
        id: EntityId(9),
        household: 0,
        kind: PetKind::Dog,
        presence: Presence::Outside,
        mind: Mind::new(),
        territory_center: Vec2::new(0.0, 0.0),
        territory_radius: 5.0,
        walker: Walker::default(),
        roam_goal: None,
        pause: 0,
        noise_cooldown: 0,
    };
    let mut tells = Vec::new();
    for a in [Alert::Unaware, Alert::Curious, Alert::Searching, Alert::Chasing] {
        p.mind.alert = a;
        tells.push(p.tell());
    }
    assert_eq!(tells, vec![Tell::None, Tell::EarsUp, Tell::Sniffing, Tell::Barking]);
    p.kind = PetKind::Cat;
    assert_eq!(p.tell(), Tell::Hissing);
    p.presence = Presence::Indoors;
    assert_eq!(p.tell(), Tell::None);
    assert!(!Tell::Barking.note().is_empty() && Tell::None.glyph().is_empty());
}

#[test]
fn chasing_dog_barks_and_stays_home() {
    let map = test_map();
    let mut w = world_with(1, &map, 12);
    let at = Vec2::new(140.0, 100.0);
    lone_human(&mut w, at, Vec2::new(141.0, 100.0));
    w.modules.humans.humans.clear();
    lone_pet(&mut w, PetKind::Dog, at, Vec2::new(-1.0, 0.0));
    // A player standing 9 m away in daylight is seen and smelled.
    let mut barked = false;
    for _ in 0..200 {
        set_player(&mut w, Vec2::new(131.0, 100.0));
        tick(&mut w, &map);
        barked |= w.modules.humans.noises.iter().any(|n| n.source == NoiseSource::Pet);
    }
    assert_eq!(w.modules.humans.pets[0].mind.alert, Alert::Chasing);
    assert!(barked, "a chasing dog barks");
    let p = &w.modules.humans.pets[0];
    assert!(dist(pos(&w, p.id), p.territory_center) <= p.territory_radius + 6.5, "leash holds");
}

#[test]
fn state_is_hashed_and_replays_identically() {
    let map = test_map();
    let mut a = world_with(5, &map, 0);
    let mut b = world_with(5, &map, 0);
    for _ in 0..4000 {
        tick(&mut a, &map);
        tick(&mut b, &map);
        assert_eq!(a.state_hash(), b.state_hash());
    }
    let before = a.state_hash();
    a.modules.humans.households[0].bin_out = !a.modules.humans.households[0].bin_out;
    assert_ne!(before, a.state_hash(), "bin state is in the hash");
    let mut c = world_with(5, &map, 0);
    let h = c.state_hash();
    c.modules.humans.humans[0].mind.awareness = 0.25;
    assert_ne!(h, c.state_hash(), "awareness is in the hash");
}

#[test]
fn sim_skip_settles_households_and_bins() {
    use crate::{Command, Sim, SimConfig};
    let map = test_map();
    for seed in 1..60 {
        let mut sim = Sim::new(SimConfig { seed, species: Species::Raccoon }, map.clone()).unwrap();
        // Raccoons wake at dusk; sleep through a few days and make sure nothing errors or desyncs.
        for _ in 0..200 {
            sim.step(&[]).unwrap();
        }
        let before = sim.world().modules.humans.humans.len();
        // Walk until daylight, then skip.
        while sim.world().shared.clock.is_active(sim.world().shared.species.active_hours()) {
            sim.step(&[]).unwrap();
        }
        sim.step(&[Command::SkipToActive]).unwrap();
        assert_eq!(sim.world().modules.humans.humans.len(), before);
        for h in &sim.world().modules.humans.humans {
            let p = sim.world().shared.bodies[&h.id].pos;
            assert!(!sim.map().is_blocked(p), "{p:?} inside a wall");
        }
    }
}

// ---- memory and defences ----

use super::defence::{resolve_for, Defence, Place};

/// Households that own a bin, as (index, bin position).
fn bin_houses(w: &World) -> Vec<(usize, Vec2)> {
    w.modules.humans.households.iter().enumerate().filter_map(|(i, h)| h.bin_pos().map(|p| (i, p))).collect()
}

fn raid(w: &mut World, at: Vec2, sp: Species) -> Result<usize, SimError> {
    let World { shared, modules } = w;
    modules.humans.report_bin_raid(&mut shared.journal, shared.tick, at, sp)
}

#[test]
fn raided_bin_leads_to_a_defence_on_that_bin() {
    let map = test_map();
    let mut w = world_with(3, &map, 0);
    let houses = bin_houses(&w);
    assert!(!houses.is_empty());
    for (hi, bin) in houses {
        let resolve = resolve_for(w.modules.humans.households[hi].building);
        assert!(!w.modules.humans.defences.has(hi, Defence::BinBungee));
        let n_events = w.shared.journal.len();
        assert_eq!(raid(&mut w, bin, Species::Raccoon).unwrap(), hi);
        let d = &w.modules.humans.defences;
        assert!(d.has(hi, Defence::BinBungee), "first raid -> bungee");
        assert!(!d.has(hi, Defence::BinBrick));
        assert!(matches!(
            w.shared.journal[n_events].kind,
            EventKind::DefenceAdded { household, place: Place::Bin, defence: Defence::BinBungee } if household == hi
        ));
        // Keep raiding: the brick arrives after exactly `resolve` more raids, never earlier.
        for k in 1..=resolve {
            assert!(!w.modules.humans.defences.has(hi, Defence::BinBrick), "raid {k} too early");
            raid(&mut w, bin, Species::Fox).unwrap();
        }
        assert!(w.modules.humans.defences.has(hi, Defence::BinBrick));
        assert_eq!(w.modules.humans.memory.count(hi, Place::Bin, Species::Raccoon), 1);
        assert_eq!(w.modules.humans.memory.count(hi, Place::Bin, Species::Fox), resolve);
        // The ladder is exhausted: more raids add no events.
        let n = w.shared.journal.len();
        raid(&mut w, bin, Species::Fox).unwrap();
        assert_eq!(w.shared.journal.len(), n);
    }
}

#[test]
fn each_household_always_reacts_the_same_way() {
    let map = test_map();
    let run = || {
        let mut w = world_with(3, &map, 0);
        let (hi, _) = bin_houses(&w)[0];
        let mut seq = Vec::new();
        for _ in 0..6 {
            let _ = w.modules.humans.report_incident(&mut w.shared.journal, w.shared.tick, hi, Place::Garden, Species::Rat);
            seq.push(w.modules.humans.defences.of(hi).count());
        }
        (seq, w.state_hash())
    };
    assert_eq!(run(), run());
    // Steps arrive on a fixed schedule: 1 incident, then every `resolve` more.
    let (seq, _) = run();
    assert_eq!(seq[0], 1);
    assert!(seq.windows(2).all(|p| p[1] >= p[0] && p[1] - p[0] <= 1));
}

#[test]
fn all_places_have_a_consistent_ladder() {
    let map = test_map();
    let mut w = world_with(3, &map, 0);
    let (hi, _) = bin_houses(&w)[0];
    for place in [Place::Garden, Place::PetDoor, Place::Den, Place::Bin] {
        for _ in 0..10 {
            w.modules.humans.report_incident(&mut w.shared.journal, 0, hi, place, Species::Possum).unwrap();
        }
        for d in place.ladder() {
            assert!(w.modules.humans.defences.has(hi, *d), "{d:?}");
        }
    }
    assert_eq!(w.modules.humans.defences.len(), 8);
}

#[test]
fn memories_and_defences_persist_across_days_and_are_hashed() {
    let map = test_map();
    let mut w = world_with(3, &map, 0);
    let (hi, bin) = bin_houses(&w)[0];
    let h0 = w.state_hash();
    raid(&mut w, bin, Species::Raccoon).unwrap();
    let h1 = w.state_hash();
    assert_ne!(h0, h1, "defence and memory change the hash");
    // Memory alone is hashed: same defences, one more remembered incident (other species).
    let mut a = w.clone();
    let mut b = w.clone();
    raid(&mut a, bin, Species::Fox).unwrap();
    raid(&mut b, bin, Species::Rat).unwrap();
    // Journals differ only if a new defence appeared; compare the module hashes directly.
    let mh = |x: &World| {
        let mut h = crate::Hasher::new();
        crate::StateHash::hash_into(&x.modules.humans, &mut h);
        h.finish()
    };
    assert_ne!(mh(&a), mh(&b), "per-species memory is hashed");
    // Three days on, including a day skip, nothing is forgotten.
    run_to(&mut w, &map, 4, 12, 0);
    let before = w.shared.clock.clone();
    let clock = w.shared.clock.clone();
    let World { shared, modules } = &mut w;
    modules.humans.settle(shared, &clock, Some((&before, 0)));
    assert!(w.modules.humans.defences.has(hi, Defence::BinBungee));
    assert_eq!(w.modules.humans.memory.count(hi, Place::Bin, Species::Raccoon), 1);
}

#[test]
fn bad_incidents_are_rejected_without_side_effects() {
    let map = test_map();
    let mut w = world_with(3, &map, 0);
    let h = w.state_hash();
    assert!(raid(&mut w, Vec2::new(f32::NAN, 0.0), Species::Fox).is_err());
    assert!(raid(&mut w, Vec2::new(-500.0, -500.0), Species::Fox).is_err(), "no bin there");
    let r = w.modules.humans.report_incident(&mut w.shared.journal, 0, 9999, Place::Garden, Species::Fox);
    assert!(matches!(r, Err(SimError::InvalidCommand(_))));
    let nobin = w.modules.humans.households.iter().position(|h| h.bin_home.is_none());
    if let Some(i) = nobin {
        assert!(w.modules.humans.report_incident(&mut w.shared.journal, 0, i, Place::Bin, Species::Fox).is_err());
    }
    assert_eq!(h, w.state_hash());
}
