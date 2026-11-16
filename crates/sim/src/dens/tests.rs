use super::*;
use crate::clock::{Clock, TICKS_PER_HOUR};
use crate::core::command::Command;
use crate::map::test_map;
use crate::species::Species;
use crate::step::{Sim, SimConfig};

/// South face of the first house (a deck for raccoons), next to its household.
const DECK: Vec2 = Vec2::new(27.0, 69.5);
/// Beside the shed at (24..28, 56..60) inside the first yard.
const SHED: Vec2 = Vec2::new(26.0, 55.0);

fn quiet(species: Species) -> Sim {
    let mut sim = Sim::new(SimConfig { seed: 7, species }, test_map()).unwrap();
    sim.world_mut().modules.humans.humans.clear();
    sim.world_mut().modules.humans.pets.clear();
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

fn dens(sim: &Sim) -> &DensState {
    &sim.world().modules.dens
}

/// Stand still long enough to claim.
fn settle_in(sim: &mut Sim) {
    for _ in 0..CLAIM_TICKS + 2 {
        sim.step(&[]).unwrap();
    }
}

/// Sleep through one day at the current spot, then keep the animal fed.
fn sleep_night(sim: &mut Sim) {
    let day = sim.world().shared.clock.day + 1;
    set_clock(sim, day, 10);
    sim.step(&[Command::SkipToActive]).unwrap();
    let s = &mut sim.world_mut().modules.survival;
    s.hunger = 0.0;
    s.thirst = 0.0;
}

fn journal_dens(sim: &Sim) -> Vec<DenEvent> {
    sim.world()
        .shared
        .journal
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::Den(d) => Some(d.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn species_only_claims_shelters_it_really_uses() {
    // Raccoons do not use sheds; foxes do.
    let mut raccoon = quiet(Species::Raccoon);
    teleport(&mut raccoon, SHED);
    settle_in(&mut raccoon);
    assert!(dens(&raccoon).dens.is_empty(), "a raccoon must not claim a shed");
    let mut fox = quiet(Species::Fox);
    teleport(&mut fox, SHED);
    settle_in(&mut fox);
    assert_eq!(dens(&fox).dens.len(), 1);
    assert_eq!(dens(&fox).dens[0].shelter, Shelter::UnderShed);
    // Raccoons do use house decks.
    teleport(&mut raccoon, DECK);
    settle_in(&mut raccoon);
    assert_eq!(dens(&raccoon).dens.len(), 1);
    assert_eq!(dens(&raccoon).dens[0].shelter, Shelter::UnderDeck);
}

#[test]
fn every_claim_for_every_species_is_a_listed_shelter() {
    let map = test_map();
    for sp in Species::ALL {
        let mut sim = quiet(sp);
        let listed = sim.rules().shelters.clone();
        // Walk the animal to every point on a coarse grid and rest briefly there.
        for gx in (4..196).step_by(8) {
            for gy in (4..196).step_by(8) {
                let p = Vec2::new(gx as f32, gy as f32);
                if map.is_blocked(p) {
                    continue;
                }
                teleport(&mut sim, p);
                let sv = &mut sim.world_mut().modules.survival;
                sv.hunger = 0.0;
                sv.thirst = 0.0;
                sv.warmth = 1.0;
                sv.fatigue = 0.0;
                sv.health = 1.0;
                for _ in 0..CLAIM_TICKS + 2 {
                    sim.step(&[]).unwrap();
                }
            }
        }
        for d in &dens(&sim).dens {
            assert!(listed.contains(&d.shelter), "{sp:?} claimed {:?}", d.shelter);
        }
    }
}

#[test]
fn claim_rejects_unused_shelter_types() {
    let sim = quiet(Species::Raccoon);
    let mut st = DensState::default();
    let mut journal = Vec::new();
    // Building 7 is the shed.
    let site = Site { key: SiteKey { kind: SiteKind::Building, index: 7 }, shelter: Shelter::UnderShed };
    let r = st.claim(&mut journal, 0, 0, sim.map(), &sim.world().modules.humans, sim.rules(), site);
    assert!(matches!(r, Err(SimError::InvalidCommand(_))), "{r:?}");
    assert!(st.dens.is_empty() && journal.is_empty());
    // A shelter the feature cannot offer is rejected even if the species uses it.
    let site = Site { key: SiteKey { kind: SiteKind::Building, index: 7 }, shelter: Shelter::Drain };
    assert!(st.claim(&mut journal, 0, 0, sim.map(), &sim.world().modules.humans, sim.rules(), site).is_err());
}

#[test]
fn improvements_come_with_use_and_raise_rest_quality() {
    let mut sim = quiet(Species::Raccoon);
    teleport(&mut sim, DECK);
    settle_in(&mut sim);
    assert_eq!(dens(&sim).dens[0].rest_quality(), 1.0);
    sleep_night(&mut sim);
    sleep_night(&mut sim);
    let d = &dens(&sim).dens[0];
    assert!(d.has(Improvement::Bedding) && d.has(Improvement::HiddenEntrance));
    assert!(d.rest_quality() > 1.0);
    assert!(d.safety_permille() > 400);
}

#[test]
fn humans_discover_and_clear_a_den() {
    let mut sim = quiet(Species::Raccoon);
    teleport(&mut sim, DECK);
    settle_in(&mut sim);
    // Crew move in (smell) and the animal keeps sleeping here.
    for _ in 0..3 {
        let tick = sim.tick();
        let mut j = Vec::new();
        sim.world_mut().modules.dens.settle_crew(&mut j, tick, DECK).unwrap();
    }
    let mut cleared_day = None;
    for day in 1..30 {
        sleep_night(&mut sim);
        if dens(&sim).dens[0].state == DenState::Cleared {
            cleared_day = Some(day);
            break;
        }
    }
    assert!(cleared_day.is_some(), "the den should be cleared eventually");
    let ev = journal_dens(&sim);
    let found = ev.iter().position(|e| matches!(e, DenEvent::Discovered { .. })).expect("discovered first");
    let cleared = ev.iter().position(|e| matches!(e, DenEvent::Cleared { .. })).expect("then cleared");
    assert!(found < cleared);
    let d = &dens(&sim).dens[0];
    assert_eq!(d.cleared, Some(ClearMethod::Blocked));
    assert_eq!(d.crew, 0, "crew leave a cleared den");
    // The humans remember and built defences at the den.
    let h = d.household.unwrap();
    let hs = &sim.world().modules.humans;
    assert!(hs.defences.has(h, crate::humans::defence::Defence::PestControl));
    assert!(hs.memory.total(h, Place::Den) >= 2);
    // The animal is no longer sheltered here, cannot reclaim the site, and has no territory from it.
    teleport(&mut sim, DECK);
    settle_in(&mut sim);
    assert_eq!(sim.world().modules.survival.den, None, "the player must move");
    assert_eq!(dens(&sim).dens.len(), 1, "the cleared site is not claimed again");
    assert!(dens(&sim).territory(sim.map()).is_empty());
}

#[test]
fn a_den_with_no_household_nearby_is_never_found() {
    let mut sim = quiet(Species::Fox);
    // Park burrow far from every home.
    teleport(&mut sim, Vec2::new(70.5, 20.0));
    settle_in(&mut sim);
    let d = &dens(&sim).dens[0];
    assert_eq!(d.shelter, Shelter::Burrow);
    assert_eq!(d.household, None);
    for _ in 1..15 {
        sleep_night(&mut sim);
    }
    assert_eq!(dens(&sim).dens[0].state, DenState::Owned);
}

#[test]
fn territory_grows_as_crew_settle_and_time_passes() {
    let mut sim = quiet(Species::Raccoon);
    teleport(&mut sim, DECK);
    settle_in(&mut sim);
    let base = dens(&sim).territory(sim.map()).len();
    assert!(base > 0);
    let tick = sim.tick();
    let mut j = Vec::new();
    sim.world_mut().modules.dens.settle_crew(&mut j, tick, DECK).unwrap();
    let with_crew = dens(&sim).territory(sim.map()).len();
    assert!(with_crew > base, "{with_crew} > {base}");
    sim.world_mut().modules.dens.settle_crew(&mut j, tick, DECK).unwrap();
    assert!(dens(&sim).territory(sim.map()).len() > with_crew);
    // Time spreads it too.
    let before = dens(&sim).territory(sim.map()).len();
    for _ in 0..4 {
        sleep_night(&mut sim);
    }
    assert!(journal_dens(&sim).iter().any(|e| matches!(e, DenEvent::TerritoryGrew { .. })));
    assert!(dens(&sim).territory(sim.map()).len() > before);
    // Strongest at the den cell.
    let t = dens(&sim).territory(sim.map());
    let (cx, cy) = ((DECK.x / CELL_M) as i32, (69.5 / CELL_M) as i32);
    assert!(t.iter().any(|c| c.cx == cx && c.cy == cy && c.strength == 255 || c.strength > 200));
}

#[test]
fn settling_crew_errors_without_a_den_or_room() {
    let mut st = DensState::default();
    let mut j = Vec::new();
    assert!(st.settle_crew(&mut j, 0, Vec2::new(5.0, 5.0)).is_err());
    assert!(st.settle_crew(&mut j, 0, Vec2::new(f32::NAN, 0.0)).is_err());
    assert!(j.is_empty());
    let mut sim = quiet(Species::Raccoon);
    teleport(&mut sim, DECK);
    settle_in(&mut sim);
    let tick = sim.tick();
    let st = &mut sim.world_mut().modules.dens;
    for _ in 0..CREW_CAP {
        st.settle_crew(&mut j, tick, DECK).unwrap();
    }
    assert!(st.settle_crew(&mut j, tick, DECK).is_err(), "den is full");
    assert!(st.settle_crew(&mut j, tick, Vec2::new(190.0, 190.0)).is_err(), "too far");
}

fn run_scenario() -> (Vec<u64>, u64) {
    let mut sim = quiet(Species::Raccoon);
    let mut hashes = Vec::new();
    teleport(&mut sim, DECK);
    for _ in 0..CLAIM_TICKS + 2 {
        hashes.push(sim.step(&[]).unwrap());
    }
    let tick = sim.tick();
    let mut j = Vec::new();
    sim.world_mut().modules.dens.settle_crew(&mut j, tick, DECK).unwrap();
    for _ in 1..8 {
        sleep_night(&mut sim);
        hashes.push(sim.state_hash());
    }
    (hashes, sim.state_hash())
}

#[test]
fn den_state_is_deterministic_and_in_the_state_hash() {
    assert_eq!(run_scenario(), run_scenario());
    // Any den field changes the hash.
    let mut sim = quiet(Species::Raccoon);
    teleport(&mut sim, DECK);
    settle_in(&mut sim);
    let h0 = sim.state_hash();
    sim.world_mut().modules.dens.dens[0].evidence += 1;
    let h1 = sim.state_hash();
    assert_ne!(h0, h1);
    sim.world_mut().modules.dens.dens[0].evidence -= 1;
    sim.world_mut().modules.dens.dens[0].improvements |= 1;
    assert_ne!(sim.state_hash(), h0);
    sim.world_mut().modules.dens.dens[0].improvements &= !1;
    sim.world_mut().modules.dens.dens[0].state = DenState::Cleared;
    assert_ne!(sim.state_hash(), h0);
    sim.world_mut().modules.dens.dens[0].state = DenState::Owned;
    sim.world_mut().modules.dens.dens[0].crew = 2;
    assert_ne!(sim.state_hash(), h0);
}
