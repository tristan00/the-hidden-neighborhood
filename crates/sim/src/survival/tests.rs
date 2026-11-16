use super::*;
use crate::clock::{TICKS_PER_DAY, TICKS_PER_HOUR};
use crate::core::command::Command;
use crate::map::test_map;
use crate::step::{Sim, SimConfig};

/// A sim with the humans and pets removed, so only survival acts on the player.
fn quiet(species: Species, seed: u64) -> Sim {
    let mut sim = Sim::new(SimConfig { seed, species }, test_map()).unwrap();
    let w = sim.world_mut();
    w.modules.humans.humans.clear();
    w.modules.humans.pets.clear();
    // Start from full needs: these tests measure drain, not the hungry start (docs/pacing.md).
    w.modules.survival.hunger = 0.0;
    w.modules.survival.thirst = 0.0;
    sim
}

fn teleport(sim: &mut Sim, p: Vec2) {
    let w = sim.world_mut();
    let id = w.shared.player;
    w.shared.bodies.get_mut(&id).unwrap().pos = p;
    w.modules.humans.prev_player = Some(p);
}

fn set_clock(sim: &mut Sim, day: u32, hour: u32) {
    sim.world_mut().shared.clock = Clock { day, tick_of_day: hour * TICKS_PER_HOUR };
}

fn st(sim: &Sim) -> &SurvivalState {
    &sim.world().modules.survival
}

fn events(sim: &Sim) -> Vec<EventKind> {
    sim.world().shared.journal.iter().map(|e| e.kind.clone()).collect()
}

fn count(sim: &Sim, f: impl Fn(&EventKind) -> bool) -> usize {
    events(sim).iter().filter(|k| f(k)).count()
}

fn player_pos(sim: &Sim) -> Vec2 {
    let w = sim.world();
    w.shared.bodies[&w.shared.player].pos
}

fn use_once(sim: &mut Sim) {
    sim.step(&[Command::Interact]).unwrap();
}

/// Inject a human catching the player, as the humans module would, and step.
fn catch(sim: &mut Sim) {
    let tick = sim.tick();
    let by = crate::core::ids::EntityId(9999);
    sim.world_mut().shared.journal.push(Event { tick, kind: EventKind::PlayerCaught { by } });
    sim.step(&[]).unwrap();
}

const BIN: Vec2 = Vec2::new(36.0, 72.0);
const POND_SHORE: Vec2 = Vec2::new(95.0, 32.0);
const DRAIN: Vec2 = Vec2::new(104.0, 95.5);
const SPAWN: Vec2 = Vec2::new(100.0, 60.0);

// ---------------------------------------------------------------------------------------------
// Starvation, thirst and the other ways to die
// ---------------------------------------------------------------------------------------------

#[test]
fn starving_slows_you_hurts_you_and_eventually_kills() {
    let mut sim = quiet(Species::Raccoon, 1);
    teleport(&mut sim, SPAWN);
    let tuning = sim.rules().tuning.clone();
    let mut gained_at = None;
    let mut last_health = 1.0;
    let mut ticks = 0u64;
    while !sim.is_over() {
        sim.world_mut().modules.survival.thirst = 0.0; // isolate hunger
        sim.world_mut().modules.survival.fatigue = 0.0;
        sim.world_mut().modules.survival.warmth = 1.0;
        sim.step(&[]).unwrap();
        ticks += 1;
        assert!(st(&sim).health <= last_health + 1e-6, "health only falls while starving");
        last_health = st(&sim).health;
        if gained_at.is_none() && st(&sim).has(Ailment::Starvation) {
            gained_at = Some(ticks);
            assert!(st(&sim).hunger >= tuning.needs.starving_at);
            assert!(st(&sim).speed_factor(sim.rules()) < 1.0, "starvation slows the animal");
        }
        assert!(ticks < 60_000, "a starving animal must die");
    }
    let gained = gained_at.expect("starvation ailment appears before death");
    // Hunger rises 0.035/h (raccoon x1.0): 0 -> 0.9 in ~25.7 hours.
    let expect = (tuning.needs.starving_at / tuning.needs.hunger_per_hour * TICKS_PER_HOUR as f32) as u64;
    assert!(gained.abs_diff(expect) < 40, "starvation after {gained} ticks, expected ~{expect}");
    let summary = st(&sim).ended.clone().unwrap();
    assert_eq!(summary.outcome, RunOutcome::Died(DeathCause::Starved));
    assert!(summary.ailments.contains(&Ailment::Starvation));
    assert!(count(&sim, |k| matches!(k, EventKind::RunEnded(_))) == 1);
    // Dying took about health / damage-rate hours after starvation began.
    let dying_hours = (ticks - gained) as f32 / TICKS_PER_HOUR as f32;
    assert!((dying_hours - 1.0 / tuning.health.starve_damage_per_hour).abs() < 1.0, "died after {dying_hours} h");
    assert_eq!(sim.step(&[]), Err(SimError::RunOver));
}

#[test]
fn thirst_kills_faster_than_hunger() {
    let mut sim = quiet(Species::Raccoon, 2);
    teleport(&mut sim, SPAWN);
    let mut ticks = 0;
    while !sim.is_over() {
        sim.world_mut().modules.survival.hunger = 0.0;
        sim.world_mut().modules.survival.fatigue = 0.0;
        sim.world_mut().modules.survival.warmth = 1.0;
        sim.step(&[]).unwrap();
        ticks += 1;
        assert!(ticks < 60_000);
    }
    assert_eq!(st(&sim).ended.as_ref().unwrap().outcome, RunOutcome::Died(DeathCause::Thirst));
    assert!(ticks < 18_000, "thirst death took {ticks} ticks");
}

#[test]
fn freezing_and_exhaustion_are_death_causes_too() {
    for (field, cause) in [("warmth", DeathCause::Exposure), ("fatigue", DeathCause::Exhaustion)] {
        let mut sim = quiet(Species::Raccoon, 3);
        teleport(&mut sim, SPAWN);
        {
            let s = &mut sim.world_mut().modules.survival;
            match field {
                "warmth" => s.warmth = 0.0,
                _ => s.fatigue = 1.0,
            }
        }
        let mut ticks = 0;
        while !sim.is_over() {
            let s = &mut sim.world_mut().modules.survival;
            s.hunger = 0.0;
            s.thirst = 0.0;
            if field == "warmth" {
                s.warmth = 0.0;
                s.fatigue = 0.0;
            } else {
                s.fatigue = 1.0;
                s.warmth = 1.0;
            }
            // Walking in place keeps fatigue climbing (standing still would rest it).
            sim.step(&[Command::Move { x: 0, y: 0, gait: Gait::Walk }]).unwrap();
            ticks += 1;
            assert!(ticks < 60_000);
        }
        assert_eq!(st(&sim).ended.as_ref().unwrap().outcome, RunOutcome::Died(cause), "{field}");
    }
}

#[test]
fn needs_drain_at_the_tuned_rate_and_per_species() {
    // One game hour awake (standing still, no den).
    let hunger_after_hour = |species: Species| {
        let mut sim = quiet(species, 4);
        teleport(&mut sim, SPAWN);
        for _ in 0..TICKS_PER_HOUR {
            sim.step(&[]).unwrap();
        }
        let s = st(&sim);
        (s.hunger, s.thirst, s.warmth)
    };
    let t = Tuning::bundled();
    let (h, th, w) = hunger_after_hour(Species::Raccoon);
    assert!((h - t.needs.hunger_per_hour).abs() < 1e-3);
    assert!((th - t.needs.thirst_per_hour).abs() < 1e-3);
    assert!((1.0 - w - t.needs.warmth_per_hour).abs() < 1e-3);
    let (rat_h, _, rat_w) = hunger_after_hour(Species::Rat);
    assert!(rat_h > h * 1.3, "rats burn faster than raccoons");
    assert!(rat_w < w, "small bodies lose heat faster");
}

#[test]
fn drain_rates_come_from_tuning_not_code() {
    let text = include_str!("../../../../assets/data/tuning.ron")
        .replacen("hunger_per_hour: 0.035", "hunger_per_hour: 0.07", 1);
    let doubled = Tuning::load(&text).unwrap();
    let mut sim = Sim::with_tuning(SimConfig { seed: 1, species: Species::Raccoon }, test_map(), doubled).unwrap();
    sim.world_mut().modules.humans.humans.clear();
    sim.world_mut().modules.humans.pets.clear();
    let start = st(&sim).hunger; // the first hour starts hungry (docs/pacing.md)
    for _ in 0..TICKS_PER_HOUR {
        sim.step(&[]).unwrap();
    }
    assert!((st(&sim).hunger - start - 0.07).abs() < 1e-3, "hunger {}", st(&sim).hunger);
}

// ---------------------------------------------------------------------------------------------
// Food and water
// ---------------------------------------------------------------------------------------------

#[test]
fn eating_at_a_bin_feeds_depletes_and_is_loud() {
    let mut sim = quiet(Species::Raccoon, 5);
    teleport(&mut sim, BIN);
    sim.world_mut().modules.survival.hunger = 0.8;
    let stock = |s: &Sim| s.world().modules.survival.food.iter().find(|f| f.kind == FoodKind::Bin && f.pos == BIN).unwrap().stock;
    assert_eq!(stock(&sim), 2);
    assert_eq!(st(&sim).preview_use(sim.map(), sim.rules(), BIN), Ok(UseTarget::Food(FoodKind::Bin)));
    use_once(&mut sim);
    assert!(events(&sim).contains(&EventKind::Ate { kind: FoodKind::Bin }));
    assert!(st(&sim).hunger < 0.8 - 0.3, "a meal restores {} hunger", Tuning::bundled().sources.meal);
    assert_eq!(stock(&sim), 1);
    // The raid makes noise for the humans' next step (checked directly: the quiet sim has no listeners).
    {
        let (map, rules) = (sim.map().clone(), sim.rules().clone());
        let w = sim.world_mut();
        w.modules.humans.noises.clear();
        w.modules.survival.hunger = 0.8;
        w.modules.survival.interact(&mut w.shared, &map, &rules, &mut w.modules.humans);
        let heard = w.modules.humans.noises.iter().any(|n| n.pos == BIN && n.radius >= 5.0);
        assert!(heard, "{:?}", w.modules.humans.noises);
    }
    assert_eq!(stock(&sim), 0);
    sim.world_mut().modules.survival.hunger = 0.8;
    use_once(&mut sim);
    assert!(events(&sim).contains(&EventKind::UseFailed { why: UseFailure::Empty }), "{:?}", events(&sim));
    // It grows back with the days.
    sim.world_mut().shared.clock = Clock { day: 3, tick_of_day: 0 };
    sim.step(&[]).unwrap();
    assert_eq!(stock(&sim), 2);
}

#[test]
fn every_failed_interact_says_why() {
    let mut sim = quiet(Species::Raccoon, 6);
    teleport(&mut sim, SPAWN);
    use_once(&mut sim);
    assert_eq!(events(&sim).last(), Some(&EventKind::UseFailed { why: UseFailure::NothingNearby }));
    teleport(&mut sim, BIN);
    use_once(&mut sim); // full: not hungry or thirsty
    assert_eq!(events(&sim).last(), Some(&EventKind::UseFailed { why: UseFailure::NotNeeded }));
    assert!(!UseFailure::NotNeeded.note().is_empty());
}

#[test]
fn only_diet_appropriate_food_counts() {
    let db = SpeciesDb::load(SPECIES_DATA).unwrap();
    let kinds = [FoodKind::Bin, FoodKind::Dumpster, FoodKind::Tree, FoodKind::Garden, FoodKind::PetBowl, FoodKind::Takeaway];
    let mut mismatches = 0;
    for sp in Species::ALL {
        let rules = Rules::new(Tuning::bundled(), sp).unwrap();
        let def = db.get(sp.data_id()).unwrap();
        // Every playable species can find something to eat in a city...
        assert!(kinds.iter().any(|k| rules.can_eat(*k)), "{} has nothing to eat", sp.name());
        // ...and can_eat is exactly "the diet contains an item the source offers".
        for k in kinds {
            assert_eq!(rules.can_eat(k), k.items().iter().any(|i| def.diet.contains(i)));
            if !rules.can_eat(k) {
                mismatches += 1;
            }
        }
    }
    assert!(mismatches > 0, "the test data should include at least one species/food mismatch");
    // A mismatch is refused with WrongFood and nothing is consumed.
    for sp in Species::ALL {
        let rules = Rules::new(Tuning::bundled(), sp).unwrap();
        let Some(bad) = kinds.iter().copied().find(|k| !rules.can_eat(*k)) else { continue };
        let mut sim = quiet(sp, 7);
        let (pos, stock) = {
            let f = st(&sim).food.iter().find(|f| f.kind == bad).copied();
            match f {
                Some(f) => (f.pos, f.stock),
                None => continue, // this map has no source of that kind
            }
        };
        // Stand clear of water and other sources: pick a spot where only `bad` is in reach.
        teleport(&mut sim, pos);
        sim.world_mut().modules.survival.hunger = 0.9;
        sim.world_mut().modules.survival.thirst = 0.0;
        use_once(&mut sim);
        let last = events(&sim).into_iter().filter(|k| matches!(k, EventKind::UseFailed { .. } | EventKind::Ate { .. })).last();
        match last {
            Some(EventKind::UseFailed { why: UseFailure::WrongFood(k) }) => assert_eq!(k, bad),
            // Another source overlapping this one may have fed it legitimately; it must not be the bad one.
            Some(EventKind::Ate { kind }) => assert_ne!(kind, bad),
            // A pet bowl also holds water, which is a legitimate use of that spot.
            Some(EventKind::UseFailed { why: UseFailure::NotNeeded }) => assert_eq!(bad, FoodKind::PetBowl),
            other => panic!("{}: unexpected result {other:?}", sp.name()),
        }
        let after = st(&sim).food.iter().find(|f| f.kind == bad && f.pos == pos).unwrap().stock;
        assert_eq!(after, stock, "refused food is not consumed");
    }
}

#[test]
fn drinking_at_the_pond_and_the_drain() {
    let mut sim = quiet(Species::Raccoon, 8);
    teleport(&mut sim, POND_SHORE);
    sim.world_mut().modules.survival.thirst = 0.6;
    use_once(&mut sim);
    assert!(events(&sim).contains(&EventKind::Drank { kind: WaterKind::Pond }));
    assert!(st(&sim).thirst < 0.2);
    teleport(&mut sim, DRAIN);
    sim.world_mut().modules.survival.thirst = 0.6;
    use_once(&mut sim);
    assert!(events(&sim).contains(&EventKind::Drank { kind: WaterKind::Drain }));
    // Hungry and thirsty at the same source mix: the greater need wins.
    let s = &mut sim.world_mut().modules.survival;
    s.thirst = 0.5;
    s.hunger = 0.2;
    assert_eq!(
        sim.world().modules.survival.preview_use(sim.map(), sim.rules(), DRAIN),
        Ok(UseTarget::Water(WaterKind::Drain))
    );
}

#[test]
fn dirty_sources_can_poison() {
    let mut poisoned = 0;
    for seed in 0..120 {
        let mut sim = quiet(Species::Raccoon, seed);
        teleport(&mut sim, BIN);
        sim.world_mut().modules.survival.hunger = 0.8;
        use_once(&mut sim);
        if st(&sim).has(Ailment::Poisoning) {
            poisoned += 1;
        }
    }
    assert!(poisoned > 0 && poisoned < 40, "poisoned {poisoned}/120 at 6% chance");
}

// ---------------------------------------------------------------------------------------------
// Dens and rest
// ---------------------------------------------------------------------------------------------

#[test]
fn dens_match_the_species_shelters() {
    let t = Tuning::bundled();
    let map = test_map();
    let raccoon = Rules::new(t.clone(), Species::Raccoon).unwrap();
    assert_eq!(den_at(&map, DRAIN, &raccoon), Some(Shelter::Drain));
    assert_eq!(den_at(&map, SPAWN, &raccoon), None);
    // A fox does not use drains or trees; a raccoon does not use the shed.
    let fox = Rules::new(t, Species::Fox).unwrap();
    assert_ne!(den_at(&map, DRAIN, &fox), Some(Shelter::Drain));
    assert_eq!(den_at(&map, Vec2::new(26.0, 61.2), &fox), Some(Shelter::UnderShed));
    assert_ne!(den_at(&map, Vec2::new(26.0, 61.2), &raccoon), Some(Shelter::UnderShed));
}

fn hurt_sleeper(seed: u64, at: Vec2) -> Sim {
    let mut sim = quiet(Species::Raccoon, seed);
    teleport(&mut sim, at);
    set_clock(&mut sim, 2, 8); // 08:00, outside the 19-05 active hours
    let s = &mut sim.world_mut().modules.survival;
    s.health = 0.5;
    s.fatigue = 0.8;
    s.warmth = 0.4;
    s.hunger = 0.3;
    s.thirst = 0.3;
    s.ailments.push(AilmentState { kind: Ailment::Limp, hours_left: 40.0 });
    sim
}

#[test]
fn sleeping_in_a_den_heals_and_gives_a_summary_card() {
    let mut sim = hurt_sleeper(1, DRAIN);
    sim.step(&[Command::SkipToActive]).unwrap();
    let card = st(&sim).last_rest.clone().expect("a rest card");
    assert!(card.safe && card.den == Some(Shelter::Drain));
    assert_eq!((card.from_day, card.to_day), (2, 2));
    assert!((card.hours - 11.0).abs() < 1e-3);
    assert!(card.health_after > card.health_before);
    // One limp: heals at rest_heal / (1 + 1) per hour.
    let expect = 0.5 + 11.0 * Tuning::bundled().health.rest_heal_per_hour / 2.0;
    assert!((card.health_after - expect).abs() < 0.01, "{} vs {expect}", card.health_after);
    assert!(card.fatigue < 0.2 && card.warmth > 0.9);
    assert!(events(&sim).iter().any(|k| matches!(k, EventKind::Rested(r) if r.safe)));
    assert!(events(&sim).iter().any(|k| matches!(k, EventKind::DaySkipped { .. })));
}

#[test]
fn ailments_slow_recovery_and_den_rest_cures_them() {
    let heal = |extra: usize| {
        let mut sim = hurt_sleeper(1, DRAIN);
        for a in [Ailment::Mange, Ailment::Infection].into_iter().take(extra) {
            sim.world_mut().modules.survival.ailments.push(AilmentState { kind: a, hours_left: 500.0 });
        }
        sim.step(&[Command::SkipToActive]).unwrap();
        st(&sim).last_rest.clone().unwrap().health_after
    };
    let (one, three) = (heal(0), heal(2));
    assert!(three < one, "more ailments, slower recovery ({three} vs {one})");
    // A limp has 40 hours of den rest to run: four nights of rest cure it.
    let mut sim = hurt_sleeper(1, DRAIN);
    for night in 0..4 {
        set_clock(&mut sim, 2 + night, 8);
        let s = &mut sim.world_mut().modules.survival;
        s.hunger = 0.1;
        s.thirst = 0.1;
        sim.step(&[Command::SkipToActive]).unwrap();
    }
    assert!(!st(&sim).has(Ailment::Limp), "four den sleeps cure a limp");
    assert!(events(&sim).contains(&EventKind::AilmentCleared { ailment: Ailment::Limp }));
}

#[test]
fn a_starving_sleeper_does_not_heal() {
    let mut sim = hurt_sleeper(1, DRAIN);
    sim.world_mut().modules.survival.hunger = 0.95;
    sim.step(&[Command::SkipToActive]).unwrap();
    let card = st(&sim).last_rest.clone().unwrap();
    assert!(card.health_after <= card.health_before, "{card:?}");
}

#[test]
fn sleeping_outside_a_den_is_poor_and_risky() {
    let (mut found, mut rested) = (0, 0);
    for seed in 0..60 {
        let mut sim = hurt_sleeper(seed, SPAWN);
        sim.step(&[Command::SkipToActive]).unwrap();
        if let Some(c) = events(&sim).iter().find_map(|k| match k {
            EventKind::Captured { cause, .. } => Some(*cause),
            _ => None,
        }) {
            assert_eq!(c, CaptureCause::FoundSleeping);
            found += 1;
        } else {
            let card = st(&sim).last_rest.clone().expect("rested");
            assert!(!card.safe && card.den.is_none());
            assert!(card.health_after <= card.health_before, "no healing in the open");
            assert!(card.fatigue > 0.1, "poor rest: fatigue {} (a den would leave 0)", card.fatigue);
            assert!(card.warmth < 0.4, "no warmth in the open");
            rested += 1;
        }
    }
    assert!(found > 5 && rested > 5, "found {found}, rested {rested} of 60");
}

#[test]
fn standing_still_in_a_den_rests_without_skipping() {
    let mut sim = quiet(Species::Raccoon, 9);
    teleport(&mut sim, DRAIN);
    let s = &mut sim.world_mut().modules.survival;
    s.fatigue = 0.8;
    s.warmth = 0.3;
    for _ in 0..TICKS_PER_HOUR {
        sim.step(&[]).unwrap();
    }
    assert_eq!(st(&sim).den, Some(Shelter::Drain));
    assert!(st(&sim).fatigue < 0.6 && st(&sim).warmth > 0.5);
    // Running burns fatigue and stamina; an exhausted or limping animal cannot run.
    let mut s = SurvivalState::new();
    let rules = sim.rules().clone();
    assert_eq!(s.effective_gait(Gait::Run, &rules), Gait::Run);
    s.fatigue = 0.9;
    assert_eq!(s.effective_gait(Gait::Run, &rules), Gait::Walk);
    s.fatigue = 0.0;
    s.ailments.push(AilmentState { kind: Ailment::Limp, hours_left: 10.0 });
    assert_eq!(s.effective_gait(Gait::Run, &rules), Gait::Walk);
    assert_eq!(s.effective_gait(Gait::Sneak, &rules), Gait::Sneak);
    assert!(s.speed_factor(&rules) < 1.0);
}

#[test]
fn a_starving_sleeper_can_die_in_the_den() {
    let mut sim = hurt_sleeper(1, DRAIN);
    {
        let s = &mut sim.world_mut().modules.survival;
        s.hunger = 1.0;
        s.thirst = 1.0;
        s.health = 0.1;
    }
    sim.step(&[Command::SkipToActive]).unwrap();
    assert!(sim.is_over());
    assert!(matches!(st(&sim).ended.as_ref().unwrap().outcome, RunOutcome::Died(_)));
    assert_eq!(sim.step(&[]), Err(SimError::RunOver));
}

// ---------------------------------------------------------------------------------------------
// Capture
// ---------------------------------------------------------------------------------------------

#[test]
fn capture_wakes_you_days_later_in_a_bin_hurt_with_ailments() {
    let mut sim = quiet(Species::Raccoon, 11);
    teleport(&mut sim, Vec2::new(40.0, 75.0));
    let day_before = sim.world().shared.clock.day;
    {
        let s = &mut sim.world_mut().modules.survival;
        s.hunger = 0.2;
        s.thirst = 0.2;
    }
    catch(&mut sim);
    assert!(!sim.is_over());
    let s = st(&sim);
    assert_eq!(s.captures, 1);
    assert!(s.is_badly_hurt(sim.rules()), "health {}", s.health);
    assert!((1..=2).contains(&s.ailments.len()), "{:?}", s.ailments);
    assert!(s.hunger <= 0.65 + 1e-4 && s.thirst <= 0.65 + 1e-4);
    // Days later, at the start of the next active hours.
    let clock = &sim.world().shared.clock;
    let lost = clock.day - day_before;
    assert!((2..=4).contains(&lost), "{lost} days");
    // Woke in a bin: the nearest to where it was caught (36,72), not the dumpster.
    let (px, py) = (player_pos(&sim).x, player_pos(&sim).y);
    assert!((px, py) == (36.0, 72.0) || (px, py) == (36.0, 118.0), "woke at {px},{py}");
    let cap = events(&sim).into_iter().find_map(|k| match k {
        EventKind::Captured { cause, days, woke_at } => Some((cause, days, woke_at)),
        _ => None,
    });
    let (cause, days, woke_at) = cap.expect("Captured event");
    assert_eq!((cause, days), (CaptureCause::Human, lost));
    assert_eq!(woke_at, player_pos(&sim));
    // The crew drifts and the humans tighten up.
    assert!(s.crew_trust < 1.0);
    assert!((sim.world().modules.survival.crew_trust - (1.0 - 0.04 * lost as f32)).abs() < 1e-4);
    assert!(sim.world().modules.humans.vigilance > 0.0);
}

#[test]
fn a_second_capture_while_badly_hurt_ends_the_run() {
    let mut sim = quiet(Species::Raccoon, 12);
    teleport(&mut sim, Vec2::new(40.0, 75.0));
    catch(&mut sim);
    assert!(!sim.is_over() && st(&sim).is_badly_hurt(sim.rules()));
    catch(&mut sim);
    assert!(sim.is_over());
    let end = st(&sim).ended.clone().unwrap();
    assert_eq!(end.outcome, RunOutcome::Died(DeathCause::Captured));
    assert_eq!(end.captures, 2);
    assert!(events(&sim).iter().any(|k| matches!(k, EventKind::RunEnded(s) if s.outcome == RunOutcome::Died(DeathCause::Captured))));
    assert_eq!(sim.step(&[Command::Interact]), Err(SimError::RunOver));
    assert_eq!(sim.step(&[Command::SkipToActive]), Err(SimError::RunOver));
}

#[test]
fn capture_while_recovered_is_survivable_again_and_vigilance_accumulates() {
    let mut sim = quiet(Species::Raccoon, 13);
    teleport(&mut sim, Vec2::new(40.0, 75.0));
    catch(&mut sim);
    // Recover to just above "badly hurt".
    sim.world_mut().modules.survival.health = 0.4;
    catch(&mut sim);
    assert!(!sim.is_over(), "at exactly the threshold the animal is not badly hurt");
    assert_eq!(st(&sim).captures, 2);
    assert!((sim.world().modules.humans.vigilance - 0.5).abs() < 1e-4);
    // Just below it, capture kills.
    sim.world_mut().modules.survival.health = 0.39;
    catch(&mut sim);
    assert!(sim.is_over());
}

#[test]
fn capture_after_a_long_starve_caps_needs_and_marks_starvation() {
    let mut sim = quiet(Species::Raccoon, 14);
    teleport(&mut sim, Vec2::new(40.0, 75.0));
    {
        let s = &mut sim.world_mut().modules.survival;
        s.hunger = 0.99;
        s.thirst = 0.99;
        s.health = 0.9;
    }
    catch(&mut sim);
    let s = st(&sim);
    assert!(!sim.is_over());
    assert!(s.hunger <= 0.65 + 1e-4 && s.thirst <= 0.65 + 1e-4, "fed just enough to live: {} {}", s.hunger, s.thirst);
    assert!(s.has(Ailment::Starvation), "{:?}", s.ailments);
}

#[test]
fn pest_control_and_chasing_pets_capture_through_the_same_path() {
    // Public API for other modules.
    let mut sim = quiet(Species::Raccoon, 15);
    let (map, rules) = (sim.map().clone(), sim.rules().clone());
    {
        let w = sim.world_mut();
        let r = capture_player(&mut w.modules.survival, &mut w.shared, &map, &rules, &mut w.modules.humans, CaptureCause::PestControl);
        assert_eq!(r, CaptureResult::WokeInBin);
        let r = capture_player(&mut w.modules.survival, &mut w.shared, &map, &rules, &mut w.modules.humans, CaptureCause::PestControl);
        assert_eq!(r, CaptureResult::Killed);
        let r = capture_player(&mut w.modules.survival, &mut w.shared, &map, &rules, &mut w.modules.humans, CaptureCause::PestControl);
        assert_eq!(r, CaptureResult::AlreadyOver);
    }
    assert!(sim.is_over());

    // A dog that is chasing and within reach catches the player.
    let mut caught = false;
    for seed in 0..40 {
        let mut sim = Sim::new(SimConfig { seed, species: Species::Raccoon }, test_map()).unwrap();
        if sim.world().modules.humans.pets.is_empty() {
            continue;
        }
        // Chases are leashed to the pet's territory, so catch the player inside it.
        let home = sim.world().modules.humans.pets[0].territory_center;
        teleport(&mut sim, home);
        let (pet_id, ppos) = {
            let w = sim.world_mut();
            w.modules.humans.humans.clear();
            let p = &mut w.modules.humans.pets[0];
            p.presence = Presence::Outside;
            p.mind.alert = Alert::Chasing;
            p.mind.awareness = 1.5;
            (p.id, Vec2::new(home.x + 0.5, home.y))
        };
        sim.world_mut().shared.bodies.get_mut(&pet_id).unwrap().pos = ppos;
        sim.step(&[]).unwrap();
        assert_eq!(st(&sim).captures, 1, "seed {seed}");
        assert!(events(&sim).iter().any(|k| matches!(k, EventKind::Captured { cause: CaptureCause::Pet, .. })));
        caught = true;
        break;
    }
    assert!(caught, "no seed produced a household with a pet");
}

#[test]
fn a_real_human_chase_ends_in_capture_through_the_whole_sim() {
    // Walk the player into the open at night near houses until a human actually catches them; the
    // resulting capture must go through resolve_captures. Searches seeds for one that does.
    let mut any = false;
    'seeds: for seed in 0..12u64 {
        let mut sim = Sim::new(SimConfig { seed, species: Species::Raccoon }, test_map()).unwrap();
        teleport(&mut sim, Vec2::new(30.0, 90.0));
        set_clock(&mut sim, 1, 21);
        // Make a racket outside a house to draw people out, then stand still in the road.
        for t in 0..4000 {
            if t % 20 == 0 {
                let _ = sim.world_mut().modules.humans.emit_noise(Vec2::new(30.0, 90.0), 30.0, NoiseSource::Player);
            }
            sim.step(&[]).unwrap();
            if st(&sim).captures > 0 {
                assert!(events(&sim).iter().any(|k| matches!(k, EventKind::PlayerCaught { .. })));
                assert!(events(&sim).iter().any(|k| matches!(k, EventKind::Captured { .. })));
                any = true;
                break 'seeds;
            }
        }
    }
    assert!(any, "no human managed to catch a noisy animal standing in the road");
}

// ---------------------------------------------------------------------------------------------
// The season
// ---------------------------------------------------------------------------------------------

#[test]
fn the_season_ends_after_day_sixty_with_an_outcome() {
    let mut sim = quiet(Species::Raccoon, 16);
    set_clock(&mut sim, 60, 12);
    for _ in 0..(12 * TICKS_PER_HOUR) - 1 {
        sim.step(&[]).unwrap();
        assert!(!sim.is_over());
    }
    sim.step(&[]).unwrap(); // the last tick of day 60
    assert!(sim.is_over());
    let end = st(&sim).ended.clone().unwrap();
    assert_eq!(end.outcome, RunOutcome::SeasonComplete);
    assert_eq!(end.day, 60);
    assert_eq!(sim.world().shared.clock.day, 61);
    assert_eq!(sim.step(&[]), Err(SimError::RunOver));
}

#[test]
fn season_length_is_tuning_data() {
    let text = include_str!("../../../../assets/data/tuning.ron").replacen("season_days: 60", "season_days: 3", 1);
    let mut sim = Sim::with_tuning(SimConfig { seed: 1, species: Species::Raccoon }, test_map(), Tuning::load(&text).unwrap()).unwrap();
    sim.world_mut().modules.humans.humans.clear();
    sim.world_mut().modules.humans.pets.clear();
    set_clock(&mut sim, 3, 23);
    for _ in 0..TICKS_PER_HOUR {
        sim.step(&[]).unwrap();
    }
    assert_eq!(st(&sim).ended.as_ref().map(|s| (s.outcome, s.day)), Some((RunOutcome::SeasonComplete, 3)));
}

#[test]
fn a_capture_that_jumps_past_the_last_day_ends_the_season() {
    let mut sim = quiet(Species::Raccoon, 17);
    teleport(&mut sim, Vec2::new(40.0, 75.0));
    set_clock(&mut sim, 59, 22);
    catch(&mut sim);
    let end = st(&sim).ended.clone().expect("the lost days ran out the season");
    assert_eq!(end.outcome, RunOutcome::SeasonComplete);
    assert_eq!(end.day, 60);
}

// ---------------------------------------------------------------------------------------------
// Contracts
// ---------------------------------------------------------------------------------------------

#[test]
fn interact_validation_leaves_the_sim_untouched() {
    let mut sim = quiet(Species::Raccoon, 18);
    let h = sim.state_hash();
    let e = sim.step(&[Command::Interact, Command::Interact]).unwrap_err();
    assert!(matches!(e, SimError::InvalidCommand(_)));
    assert_eq!(sim.state_hash(), h);
    assert_eq!(sim.tick(), 0);
}

#[test]
fn survival_state_is_in_the_hash_and_runs_are_deterministic() {
    let run = |hunger: f32| {
        let mut sim = quiet(Species::Raccoon, 19);
        sim.world_mut().modules.survival.hunger = hunger;
        sim.step(&[]).unwrap()
    };
    assert_eq!(run(0.1), run(0.1));
    assert_ne!(run(0.1), run(0.2));
    let mut a = quiet(Species::Fox, 20);
    let mut b = quiet(Species::Fox, 20);
    teleport(&mut a, BIN);
    teleport(&mut b, BIN);
    for sim in [&mut a, &mut b] {
        sim.world_mut().modules.survival.hunger = 0.7;
        for t in 0..200 {
            sim.step(if t % 50 == 0 { &[Command::Interact] } else { &[] }).unwrap();
        }
    }
    assert_eq!(a.state_hash(), b.state_hash());
}

#[test]
fn eating_and_sleeping_by_hunger_pace_is_survivable_for_every_species() {
    // A player who eats every night and sleeps in a den lives: needs never reach the damage thresholds
    // for a standing-still day at the bin. Guards the drain/meal tuning against being impossible.
    for sp in Species::ALL {
        let rules = Rules::new(Tuning::bundled(), sp).unwrap();
        let n = &rules.tuning.needs;
        let active_hours = (sp.active_hours().end_hour() + 24 - sp.active_hours().start_hour()) % 24;
        let hungry = n.hunger_per_hour * rules.rates.hunger * active_hours as f32;
        let thirsty = n.thirst_per_hour * rules.rates.thirst * active_hours as f32;
        assert!(hungry < 1.0 && thirsty < 1.0, "{}: a whole night's needs ({hungry}, {thirsty}) must be below 1", sp.name());
        assert!(rules.tuning.sources.meal * 3.0 > hungry, "{}: three meals cover a night's hunger", sp.name());
    }
}

#[test]
fn the_player_is_warned_at_each_step_as_warmth_falls_before_the_cold_hurts() {
    let mut sim = quiet(Species::Raccoon, 5);
    teleport(&mut sim, SPAWN);
    let stages = |sim: &Sim| -> Vec<ExposureStage> {
        events(sim).into_iter().filter_map(|k| if let EventKind::ExposureWarning { stage } = k { Some(stage) } else { None }).collect()
    };
    // Warm: no warning however long they stand out.
    for _ in 0..200 {
        sim.step(&[]).unwrap();
    }
    assert!(stages(&sim).is_empty());
    // Each level is announced once, in order, while health is still untouched until the last.
    for (start, expect) in [
        (0.352, vec![ExposureStage::Chilled]),
        (0.152, vec![ExposureStage::Chilled, ExposureStage::Freezing]),
    ] {
        sim.world_mut().modules.survival.warmth = start;
        for _ in 0..400 {
            let s = &mut sim.world_mut().modules.survival;
            s.hunger = 0.0;
            s.thirst = 0.0;
            sim.step(&[]).unwrap();
        }
        assert_eq!(stages(&sim), expect);
        assert!(st(&sim).health > 0.99, "no damage before the cold is total");
    }
    sim.world_mut().modules.survival.warmth = 0.002;
    for _ in 0..400 {
        let s = &mut sim.world_mut().modules.survival;
        s.hunger = 0.0;
        s.thirst = 0.0;
        sim.step(&[]).unwrap();
    }
    assert_eq!(stages(&sim), vec![ExposureStage::Chilled, ExposureStage::Freezing, ExposureStage::Exposed]);
    assert!(ExposureStage::ALL.iter().all(|s| !s.note().is_empty()));
}
