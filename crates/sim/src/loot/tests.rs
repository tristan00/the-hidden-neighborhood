use super::*;
use crate::clock::{Clock, TICKS_PER_HOUR};
use crate::core::command::Command;
use crate::crew::CrewCause;
use crate::map::test_map;
use crate::species::{DietItem, Species};
use crate::step::{Sim, SimConfig};

const SPOT: Vec2 = Vec2 { x: 156.0, y: 60.0 };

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
    s
}

fn scheme_events(s: &Sim) -> Vec<SchemeEvent> {
    s.world().shared.journal.iter().filter_map(|e| if let EventKind::Scheme(x) = &e.kind { Some(x.clone()) } else { None }).collect()
}

/// Awake animals at night that eat scraps.
fn scrap_eaters(s: &Sim) -> Vec<usize> {
    s.world()
        .modules
        .crew
        .animals
        .iter()
        .enumerate()
        .filter(|(_, a)| a.is_awake(23) && a.def().diet.contains(&DietItem::Scraps))
        .map(|(i, _)| i)
        .collect()
}

/// A cache of `kg` of scraps at SPOT, shared by the first `n` scrap eaters (trust `trust`, greed `greed`).
fn cache_with_crew(s: &mut Sim, n: usize, trust: f32, greed: f32) -> Vec<EntityId> {
    let idx = scrap_eaters(s);
    assert!(idx.len() >= n, "need {n} scrap eaters awake at night");
    let w = s.world_mut();
    let mut ids = Vec::new();
    for &i in idx.iter().take(n) {
        let a = &mut w.modules.crew.animals[i];
        a.met = true;
        a.trust = trust;
        a.personality.greed = greed;
        ids.push(a.id);
        let id = a.id;
        w.shared.bodies.get_mut(&id).unwrap().pos = Vec2::new(152.0, 62.0);
    }
    w.modules.loot.add_cache(SPOT, 2.0, Some(DietItem::Scraps), 0, ids.iter().map(|id| (*id, 2.0)).collect());
    ids
}

fn trusts(s: &Sim, ids: &[EntityId]) -> Vec<f32> {
    ids.iter().map(|id| s.world().modules.crew.animal(*id).unwrap().trust).collect()
}

// ----- splits move trust ----------------------------------------------------------------------------

#[test]
fn a_greedy_split_lowers_trust_and_cred() {
    let mut s = sim(1);
    let ids = cache_with_crew(&mut s, 2, 0.6, 0.5);
    s.world_mut().modules.crew.cred = 40.0;
    let before = trusts(&s, &ids);
    s.step(&[Command::SplitLoot { mode: SplitMode::Greedy }]).unwrap();
    let after = trusts(&s, &ids);
    for (b, a) in before.iter().zip(&after) {
        assert!(a < b, "trust fell: {b} -> {a}");
    }
    assert!(s.world().modules.crew.cred < 40.0);
    assert!(s.world().modules.loot.caches.is_empty(), "the cache is shared out");
    assert!(s.world().modules.loot.kept_kg > 1.0, "the greedy player kept most of it");
    assert!(scheme_events(&s).iter().any(|e| matches!(e, SchemeEvent::Split { mode: SplitMode::Greedy, .. })));
    assert!(s
        .world()
        .shared
        .journal
        .iter()
        .any(|e| matches!(e.kind, EventKind::TrustChanged { cause: CrewCause::BadSplit, .. })));
}

#[test]
fn a_generous_split_builds_trust_and_a_fair_one_is_neutral_or_better() {
    let mut s = sim(1);
    let ids = cache_with_crew(&mut s, 2, 0.6, 0.5);
    let before = trusts(&s, &ids);
    s.step(&[Command::SplitLoot { mode: SplitMode::Generous }]).unwrap();
    for (b, a) in before.iter().zip(trusts(&s, &ids)) {
        assert!(a > *b, "trust rose: {b} -> {a}");
    }
    assert_eq!(s.world().modules.loot.kept_kg, 0.0);

    let mut s = sim(1);
    let ids = cache_with_crew(&mut s, 2, 0.6, 0.5);
    let before = trusts(&s, &ids);
    s.step(&[Command::SplitLoot { mode: SplitMode::Fair }]).unwrap();
    for (b, a) in before.iter().zip(trusts(&s, &ids)) {
        assert!(a >= *b - 1e-6, "a fair split does not cost trust: {b} -> {a}");
    }
    assert!(s.world().modules.loot.kept_kg > 0.0);
}

#[test]
fn greedier_animals_mind_a_bad_split_more() {
    let drop = |greed: f32| {
        let mut s = sim(1);
        let ids = cache_with_crew(&mut s, 1, 0.6, greed);
        s.step(&[Command::SplitLoot { mode: SplitMode::Greedy }]).unwrap();
        0.6 - trusts(&s, &ids)[0]
    };
    assert!(drop(0.9) > drop(0.1));
}

#[test]
fn splitting_with_no_cache_in_reach_is_journaled() {
    let mut s = sim(1);
    s.step(&[Command::SplitLoot { mode: SplitMode::Fair }]).unwrap();
    assert!(scheme_events(&s).iter().any(|e| matches!(e, SchemeEvent::SplitFailed { why: SplitFailure::NoCache })));
    // A cache across the map is out of reach.
    let ids = cache_with_crew(&mut s, 1, 0.6, 0.5);
    s.world_mut().modules.loot.caches[0].pos = Vec2::new(20.0, 20.0);
    s.step(&[Command::SplitLoot { mode: SplitMode::Fair }]).unwrap();
    assert_eq!(s.world().modules.loot.caches.len(), 1);
    let _ = ids;
}

// ----- caches are raided when unguarded ----------------------------------------------------------------

/// Park `n` greedy, unmet-trust scrap eaters near a cache with the player (not) minding it; run, return raids.
fn raids(guarded: bool, seed: u64) -> (u32, Sim) {
    let mut s = sim(seed);
    let ids = cache_with_crew(&mut s, 3, 0.1, 1.0);
    let w = s.world_mut();
    for id in &ids {
        let a = w.modules.crew.animals.iter_mut().find(|a| a.id == *id).unwrap();
        a.activity = crate::crew::Activity::Idle;
        a.set_timer(1_000_000);
        a.hunger = 0.7;
        w.shared.bodies.get_mut(id).unwrap().pos = Vec2::new(SPOT.x - 20.0, SPOT.y);
    }
    let p = w.shared.player;
    w.shared.bodies.get_mut(&p).unwrap().pos = if guarded { Vec2::new(SPOT.x + 3.0, SPOT.y) } else { Vec2::new(100.0, 20.0) };
    for _ in 0..3000 {
        s.step(&[]).unwrap();
    }
    let n = scheme_events(&s).iter().filter(|e| matches!(e, SchemeEvent::CacheRaided { .. })).count() as u32;
    (n, s)
}

#[test]
fn an_npc_raids_an_unguarded_cache() {
    let (n, s) = raids(false, 4);
    assert!(n >= 1, "{:?}", scheme_events(&s));
    let loot = &s.world().modules.loot;
    let left: f32 = loot.caches.iter().map(|c| c.kg).sum();
    assert!(left < 2.0, "weight left the cache: {left}");
    // The raider was a real walker: it was sent by an order and finished it.
    assert!(s.world().shared.journal.iter().any(|e| matches!(e.kind, EventKind::CallDone { kind: CallKind::Send(Errand::Scheme), .. })));
}

#[test]
fn a_cache_the_player_is_minding_is_left_alone() {
    let (n, s) = raids(true, 4);
    assert_eq!(n, 0, "{:?}", scheme_events(&s));
    assert_eq!(s.world().modules.loot.caches[0].kg, 2.0);
}

#[test]
fn animals_that_do_not_eat_the_loot_leave_it_alone() {
    let mut s = sim(4);
    let ids = cache_with_crew(&mut s, 1, 0.1, 1.0);
    // Make the loot something nobody in the test crew eats at night: carrion-only items are not scraps.
    s.world_mut().modules.loot.caches[0].item = Some(DietItem::Fish);
    let eaters_of_fish =
        s.world().modules.crew.animals.iter().filter(|a| a.is_awake(23) && a.def().diet.contains(&DietItem::Fish)).count();
    let w = s.world_mut();
    for a in w.modules.crew.animals.iter_mut() {
        if a.def().diet.contains(&DietItem::Fish) {
            a.met = false;
            let id = a.id;
            w.shared.bodies.get_mut(&id).unwrap().pos = Vec2::new(3.0, 195.0);
        }
    }
    let p = w.shared.player;
    w.shared.bodies.get_mut(&p).unwrap().pos = Vec2::new(100.0, 20.0);
    let _ = (ids, eaters_of_fish);
    for _ in 0..1500 {
        s.step(&[]).unwrap();
    }
    // Fish eaters were parked far away (out of notice range), and the scrap-eating crew does not want fish.
    assert!(!scheme_events(&s).iter().any(|e| matches!(e, SchemeEvent::CacheRaided { .. })));
}

#[test]
fn loot_state_is_part_of_the_hash() {
    let mut a = sim(1);
    let mut b = sim(1);
    assert_eq!(a.state_hash(), b.state_hash());
    a.world_mut().modules.loot.add_cache(SPOT, 1.0, None, 0, vec![]);
    assert_ne!(a.state_hash(), b.state_hash());
    b.world_mut().modules.loot.add_cache(SPOT, 1.0, None, 0, vec![]);
    assert_eq!(a.state_hash(), b.state_hash());
}
