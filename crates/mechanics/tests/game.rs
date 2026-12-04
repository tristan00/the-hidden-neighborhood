use mechanics::game::{Game, GameSpec, SCENARIOS};
use mechanics::survival::Cargo;
use mechanics::{Command, EventKind, Gait, Play, SimConfig};
use place::PlaceSpec;
use sim::humans::{PeopleEvent, PetKind, Presence, Reaction, StrikeStage, ThingKind};
use sim::map::Vec2;
use sim::motion::judge::{judge, Grip, LinkKind, Reason, Verdict};
use sim::motion::{AgeStage, Individual, Traits};
use sim::species::{species_db, Species};

fn test_play(seed: u64, species: Species) -> Play {
    let mut map = mapgen::test_map(seed);
    let g = place::plan(&mut map, 43.67, -79.40, 0, &place::PlanSpec::life_at(22), seed).expect("plan");
    Play::new(SimConfig { seed, species }, map, g.plan).expect("play")
}

#[test]
fn closed_bin_blocks_grab_until_opened() {
    let mut play = test_play(11, Species::Raccoon);
    let bin = play
        .world()
        .modules
        .humans
        .plan
        .things
        .iter()
        .enumerate()
        .find(|(_, t)| t.kind == ThingKind::TrashCan)
        .map(|(i, t)| (i as u32, t.pos));
    let Some((ti, pos)) = bin else { return };
    let pid = play.world().shared.player;
    let at = mechanics::crew::walkable_near(play.map(), pos + Vec2::new(0.6, 0.0));
    let placed = play.world_mut_unlogged().shared.movers.place(pid, at).unwrap();
    play.world_mut_unlogged().shared.bodies.get_mut(&pid).unwrap().pos = placed;
    play.world_mut_unlogged().modules.humans.things[ti as usize].open = false;
    play.world_mut_unlogged().modules.humans.things[ti as usize].knocked = false;

    assert!(play.step(&[Command::Grab]).is_err());
    play.step(&[Command::Open { thing: ti }]).unwrap();
    assert!(play.world().modules.humans.things[ti as usize].open);
    play.step(&[Command::Grab]).unwrap();
    assert!(matches!(play.modules.survival.cargo, Some((Cargo::Food, _))));
}

#[test]
fn all_scenarios_boot_and_tick() {
    for sc in SCENARIOS {
        let mut g = Game::start_scenario(sc.id).unwrap_or_else(|e| panic!("scenario {}: {e}", sc.id));
        for _ in 0..10 {
            g.tick().unwrap();
        }
    }
}

fn adult_traits(id: &str) -> Traits {
    let def = species_db().get(id).expect("species");
    let ind = Individual { name: id.into(), species: id.into(), age: AgeStage::Adult, bcs: 5, seed: 1, size: Some(1.0) };
    Traits::derive(def, &ind).expect("traits")
}

#[test]
fn animal_stats_and_climbing_realism() {
    let raccoon = adult_traits("raccoon");
    let fox = adult_traits("red_fox");
    let squirrel = adult_traits("grey_squirrel");
    let rat = adult_traits("brown_rat");
    let badger = adult_traits("eurasian_badger");

    assert_eq!(judge(&fox, &LinkKind::Climb { grip: Grip::Trunk }), Verdict::No(Reason::NoAbility));
    assert_eq!(judge(&fox, &LinkKind::Climb { grip: Grip::Rough }), Verdict::No(Reason::NoAbility));
    assert!(fox.run_ms > raccoon.run_ms);
    assert!(squirrel.run_ms >= 4.0);
    assert!(rat.run_ms >= 3.0);

    assert_eq!(judge(&raccoon, &LinkKind::Climb { grip: Grip::Rough }), Verdict::No(Reason::TooHeavy));
    assert!(judge(&raccoon, &LinkKind::Climb { grip: Grip::Trunk }).allowed());
    assert!(judge(&raccoon, &LinkKind::Climb { grip: Grip::Mesh }).allowed());
    assert_eq!(judge(&raccoon, &LinkKind::Climb { grip: Grip::Smooth }), Verdict::No(Reason::TooSmooth));

    assert!(judge(&squirrel, &LinkKind::Climb { grip: Grip::Rough }).allowed());
    assert!(judge(&rat, &LinkKind::Climb { grip: Grip::Rough }).allowed());

    assert!(judge(&squirrel, &LinkKind::Drop { dz: 6.0 }).allowed());
    assert!(!judge(&badger, &LinkKind::Drop { dz: 6.0 }).allowed());
}

fn place_pair_for_pet_test(g: &mut Game, kind: PetKind, gap: f32) -> sim::EntityId {
    let p = g.play_mut();
    let pid = p.world().shared.player;
    let base = p.world().shared.bodies[&pid].pos;
    let pet_id = p.world().modules.humans.pets.iter().find(|pet| pet.kind == kind).expect("pet").id;
    let pet_at = mechanics::crew::walkable_near(p.map(), base + Vec2::new(gap, 0.0));
    let w = p.world_mut_unlogged();
    if let Some(pet) = w.modules.humans.pets.iter_mut().find(|pet| pet.id == pet_id) {
        pet.presence = Presence::Outside;
        pet.life.inside = None;
        pet.life.facing = Vec2::new(-1.0, 0.0);
        pet.life.reaction = Reaction::Routine;
        pet.life.anchor = pet_at;
        pet.mind = sim::humans::Mind::default();
        pet.mind.awareness.insert(pid, 1.2);
        pet.nerve = if kind == PetKind::Cat { 0.65 } else { 0.85 };
        pet.trust = 0.0;
        pet.stun_until = 0;
    }
    if let Ok(placed) = w.shared.movers.place(pet_id, pet_at) {
        if let Some(b) = w.shared.bodies.get_mut(&pet_id) {
            b.pos = placed;
            b.z = w.shared.movers.drivers[&pet_id].body.pos.z;
            b.heading = Vec2::new(-1.0, 0.0);
        }
    }
    if let Some(b) = w.shared.bodies.get_mut(&pid) {
        b.heading = Vec2::new(1.0, 0.0);
    }
    pet_id
}

#[test]
fn pet_telegraphs_strike_and_can_be_dodged_or_countered() {
    let mut g = Game::start_scenario("yard").expect("yard");
    let cat_id = place_pair_for_pet_test(&mut g, PetKind::Cat, 1.3);

    let mut saw_telegraph = false;
    for _ in 0..20 {
        g.tick().unwrap();
        let h = &g.play().world().modules.humans;
        assert!(!h.events.iter().any(|(_, e)| matches!(e, PeopleEvent::Caught { who, .. } if *who == cat_id)));
        if h.pets.iter().any(|p| p.id == cat_id && matches!(p.life.reaction, Reaction::Strike { stage: StrikeStage::Windup, .. })) {
            saw_telegraph = true;
            break;
        }
    }
    assert!(saw_telegraph, "cat must enter telegraphed windup before striking");

    g.act_cmd(Command::Swipe { x: 0, y: 0 }).unwrap();
    g.tick().unwrap();
    let h = &g.play().world().modules.humans;
    assert!(h.events.iter().any(|(_, e)| matches!(e, PeopleEvent::PetHit { who, counter: true, .. } if *who == cat_id)));
    let cat = h.pets.iter().find(|p| p.id == cat_id).unwrap();
    assert!(matches!(cat.life.reaction, Reaction::Flee { .. }), "counter-swiping a cat breaks its nerve into fleeing");
}

#[test]
fn player_can_threaten_cat_and_befriend_with_food() {
    let mut g = Game::start_scenario("yard").expect("yard");
    let cat_id = place_pair_for_pet_test(&mut g, PetKind::Cat, 2.2);

    g.act_cmd(Command::Chatter).unwrap();
    g.tick().unwrap();
    let cat = g.play().world().modules.humans.pets.iter().find(|p| p.id == cat_id).unwrap();
    assert!(cat.nerve < 0.65, "threatening a cat reduces its nerve");

    let mut g2 = Game::start_scenario("yard").expect("yard");
    let cat2 = place_pair_for_pet_test(&mut g2, PetKind::Cat, 2.6);
    g2.play_mut().modules.survival.cargo = Some((Cargo::Food, 0.35));
    g2.act_cmd(Command::DropCargo).unwrap();
    for _ in 0..140 {
        g2.tick().unwrap();
    }
    let cat = g2.play().world().modules.humans.pets.iter().find(|p| p.id == cat2).unwrap();
    assert!(cat.friendly(), "feeding a cat raises trust to friendly");
    assert!(g2.play().world().modules.humans.events.iter().any(|(_, e)| matches!(e, PeopleEvent::PetFed { who } if *who == cat2)));
}

#[test]
fn sidestepping_cat_windup_causes_whiff_with_zero_damage() {
    let mut g = Game::start_scenario("yard").expect("yard");
    let cat_id = place_pair_for_pet_test(&mut g, PetKind::Cat, 1.4);
    let hp_before = g.play().modules.survival.health;

    for _ in 0..25 {
        g.tick().unwrap();
        if g.play().world().modules.humans.pets.iter().any(|p| p.id == cat_id && matches!(p.life.reaction, Reaction::Strike { stage: StrikeStage::Windup, .. })) {
            break;
        }
    }
    for _ in 0..20 {
        g.act_cmd(Command::Move { x: 0, y: 1000, gait: sim::Gait::Run }).unwrap();
        g.tick().unwrap();
    }
    let h = &g.play().world().modules.humans;
    assert!(h.events.iter().any(|(_, e)| matches!(e, PeopleEvent::PetWhiffed { who, .. } if *who == cat_id)), "sidestepping during windup should make cat whiff");
    assert_eq!(g.play().modules.survival.health, hp_before, "dodged lunge deals zero damage");
}

#[test]
fn yard_scenario_pets_stay_outside_and_face_player() {
    let mut g = Game::start_scenario("yard").expect("yard");
    let before: Vec<_> = g.play().world().modules.humans.pets.iter().filter(|p| p.presence == Presence::Outside).map(|p| p.id).collect();
    assert!(!before.is_empty(), "yard scenario must place pets outdoors");
    for _ in 0..40 {
        g.tick().unwrap();
    }
    let h = &g.play().world().modules.humans;
    for id in before {
        let pet = h.pets.iter().find(|p| p.id == id).unwrap();
        assert_eq!(pet.presence, Presence::Outside, "yard pet must not vanish indoors on tick 1");
    }

    let cat_id = place_pair_for_pet_test(&mut g, PetKind::Cat, 1.4);
    if let Some(d) = g.play_mut().world_mut_unlogged().shared.movers.drivers.get_mut(&cat_id) {
        d.face_to(0.0);
    }
    for _ in 0..12 {
        g.tick().unwrap();
    }
    let w = g.play().world();
    let d = &w.shared.movers.drivers[&cat_id];
    let to_player = (w.shared.bodies[&w.shared.player].pos - d.pos()).norm();
    let head = Vec2::new(d.body.heading.cos(), d.body.heading.sin());
    assert!(head.dot(to_player) > 0.7, "pet driver heading must visually face player during encounter");
}

fn start_species_game(species: Species) -> Game {
    Game::start(GameSpec {
        place: PlaceSpec::Preset(place::TEST_MAP_NAME.into()),
        size_m: 260.0,
        seed: 102,
        species,
        residents: Some(8),
    })
    .expect("species game")
}

#[test]
fn species_specific_defenses_work_against_pets() {
    let mut hg = start_species_game(Species::Hedgehog);
    let cat_id = place_pair_for_pet_test(&mut hg, PetKind::Cat, 1.25);
    let hp0 = hg.play().modules.survival.health;
    hg.act_cmd(Command::Chatter).unwrap();
    for _ in 0..35 {
        hg.tick().unwrap();
    }
    let h = &hg.play().world().modules.humans;
    assert!(h.events.iter().any(|(_, e)| matches!(e, PeopleEvent::PetQuilled { who } if *who == cat_id)), "lunging cat must recoil from curled hedgehog");
    assert_eq!(hg.play().modules.survival.health, hp0, "curled hedgehog takes zero lunge damage");

    let mut op = start_species_game(Species::Opossum);
    let cat2 = place_pair_for_pet_test(&mut op, PetKind::Cat, 1.8);
    let hp1 = op.play().modules.survival.health;
    op.act_cmd(Command::Chatter).unwrap();
    for _ in 0..60 {
        op.tick().unwrap();
    }
    let h2 = &op.play().world().modules.humans;
    let lost_count = h2.events.iter().filter(|(_, e)| matches!(e, PeopleEvent::PetLostInterest { who } if *who == cat2)).count();
    assert_eq!(lost_count, 1, "cat loses interest once without spamming while opossum feigns");
    assert_eq!(op.play().modules.survival.health, hp1);

    let mut sk = start_species_game(Species::Skunk);
    let dog_id = place_pair_for_pet_test(&mut sk, PetKind::Dog, 2.2);
    sk.act_cmd(Command::Chatter).unwrap();
    sk.tick().unwrap();
    let h3 = &sk.play().world().modules.humans;
    assert!(h3.events.iter().any(|(_, e)| matches!(e, PeopleEvent::PetSprayed { who } if *who == dog_id)), "skunk spray hits crowding dog");
    let dog = h3.pets.iter().find(|p| p.id == dog_id).unwrap();
    assert!(matches!(dog.life.reaction, Reaction::Flee { .. }), "sprayed dog flees immediately");
}

#[test]
fn rat_swipe_is_mass_scaled_and_vocal_has_cooldown() {
    let mut g = start_species_game(Species::Rat);
    let dog_id = place_pair_for_pet_test(&mut g, PetKind::Dog, 1.1);
    let nerve0 = g.play().world().modules.humans.pets.iter().find(|p| p.id == dog_id).unwrap().nerve;
    g.act_cmd(Command::Swipe { x: 1000, y: 0 }).unwrap();
    g.tick().unwrap();
    let dog = g.play().world().modules.humans.pets.iter().find(|p| p.id == dog_id).unwrap();
    assert!(dog.nerve > nerve0 - 0.35, "0.4 kg rat cannot break a large dog's nerve in one swipe");
    assert!(!matches!(dog.life.reaction, Reaction::Flee { .. }));

    let ch0 = g.play().journal().iter().filter(|e| matches!(e.kind, EventKind::Chattered)).count();
    g.act_cmd(Command::Chatter).unwrap();
    g.tick().unwrap();
    let ch1 = g.play().journal().iter().filter(|e| matches!(e.kind, EventKind::Chattered)).count();
    assert_eq!(ch1, ch0 + 1, "first vocal command emits Chattered");
    g.act_cmd(Command::Chatter).unwrap();
    g.tick().unwrap();
    let ch2 = g.play().journal().iter().filter(|e| matches!(e.kind, EventKind::Chattered)).count();
    assert_eq!(ch2, ch1, "second vocal command within cooldown must be suppressed");
}

#[test]
fn animal_stats_and_climbing_physics_realism() {
    let db = species_db();
    let traits_of = |id: &str, bcs: u8| {
        let def = db.get(id).unwrap();
        Traits::derive(def, &Individual { name: id.into(), species: id.into(), age: AgeStage::Adult, bcs, seed: 1, size: Some(1.0) }).unwrap()
    };
    let squirrel = traits_of("grey_squirrel", 5);
    let raccoon = traits_of("raccoon", 5);
    let raccoon_starved = traits_of("raccoon", 1);
    let fox = traits_of("red_fox", 5);
    let hedgehog = traits_of("european_hedgehog", 5);
    let badger = traits_of("eurasian_badger", 5);
    let pigeon = traits_of("rock_pigeon", 5);
    let biscuit = sim::motion::roster().into_iter().find(|i| i.name == "Biscuit").unwrap();
    let biscuit_t = Traits::derive(db.get(&biscuit.species).unwrap(), &biscuit).unwrap();

    assert!(judge(&squirrel, &LinkKind::Climb { grip: Grip::Rough }).allowed(), "squirrel climbs rough brick");
    assert!(!judge(&raccoon, &LinkKind::Climb { grip: Grip::Rough }).allowed(), "6 kg raccoon cannot Spider-Man up vertical brick");
    let chain = sim::map::Fence::of(vec![Vec2::ZERO, Vec2::new(4.0, 0.0)], 1.6, sim::map::FenceMaterial::ChainLink);
    let picket = sim::map::Fence::of(vec![Vec2::ZERO, Vec2::new(4.0, 0.0)], 1.2, sim::map::FenceMaterial::Wood);
    assert!(judge(&biscuit_t, &LinkKind::Climb { grip: Grip::Mesh }).worst(judge(&biscuit_t, &LinkKind::FenceTop { width_cm: chain.walkable_top_cm() })).allowed(), "Biscuit climbs default chain-link fence including top");
    assert!(judge(&biscuit_t, &LinkKind::Climb { grip: Grip::Rails }).worst(judge(&biscuit_t, &LinkKind::FenceTop { width_cm: picket.walkable_top_cm() })).allowed(), "Biscuit climbs low wooden picket fence including top");
    assert!(judge(&biscuit_t, &LinkKind::Climb { grip: Grip::Trunk }).allowed(), "Biscuit climbs tree trunks");
    assert!(!judge(&raccoon, &LinkKind::Climb { grip: Grip::Pipe { diameter_cm: 9.0, load_kg: 15.0, smooth: true } }).allowed(), "smooth PVC pipe rejected for raccoon");
    assert!(judge(&raccoon, &LinkKind::Climb { grip: Grip::Pipe { diameter_cm: 9.0, load_kg: 25.0, smooth: false } }).allowed(), "rough cast-iron pipe climbable by raccoon");
    assert!(judge(&hedgehog, &LinkKind::Squeeze { w_cm: 13.0, h_cm: 13.0 }).allowed(), "hedgehog fits 13x13 cm highway hole");
    assert!((sim::motion::Shape::of("european_hedgehog", &hedgehog).crouch - 0.09).abs() < 0.005, "3D squeeze crouch matches 1:1 squeeze_cm");
    assert!(!judge(&badger, &LinkKind::Squeeze { w_cm: 13.0, h_cm: 13.0 }).allowed(), "badger cannot fit 13x13 cm hole");
    assert!(raccoon.take_off_ms > raccoon_starved.take_off_ms, "emaciated BCS=1 must not out-jump healthy BCS=5");
    assert!(judge(&pigeon, &LinkKind::Drop { dz: 12.0 }).allowed(), "flying bird safely drops 12 m");
    assert!(!judge(&fox, &LinkKind::Drop { dz: 6.0 }).allowed(), "terrestrial fox cannot safely drop 6 m");
    assert!(mechanics::survival::SurvivalState::carry_portion(Species::Rat) <= 0.12, "rat carry cap respected");
}

fn place_player(play: &mut Play, at: Vec2) {
    let pid = play.world().shared.player;
    let w = play.world_mut_unlogged();
    let placed = w.shared.movers.place(pid, at).unwrap();
    let z = w.shared.movers.drivers[&pid].body.pos.z;
    if let Some(b) = w.shared.bodies.get_mut(&pid) {
        b.pos = placed;
        b.z = z;
    }
}

fn walk_to(play: &mut Play, target: Vec2, max_ticks: usize) -> (Vec2, f32, bool) {
    let pid = play.world().shared.player;
    for _ in 0..max_ticks {
        let p = play.world().shared.bodies[&pid].pos;
        let d = target - p;
        let dist = d.len();
        if dist < 0.14 {
            let z = play.world().shared.movers.drivers[&pid].body.pos.z;
            return (p, z, true);
        }
        let u = d / dist;
        play.step(&[Command::Move { x: (u.x * 1000.0) as i16, y: (u.y * 1000.0) as i16, gait: Gait::Walk }]).unwrap();
    }
    let p = play.world().shared.bodies[&pid].pos;
    let z = play.world().shared.movers.drivers[&pid].body.pos.z;
    (p, z, false)
}

#[test]
fn storm_drain_entry_to_exit_and_two_sided_size_gating() {
    let mut rat = test_play(11, Species::Rat);
    let ch0 = rat.map().drain_nodes[0].chamber_pos();
    let ch1 = rat.map().drain_nodes[1].chamber_pos();
    let ch2 = rat.map().drain_nodes[2].chamber_pos();
    place_player(&mut rat, Vec2::new(108.0, 96.6));
    let (p, z, ok) = walk_to(&mut rat, ch0, 180);
    assert!(ok && z < rat.map().ground_height(p) - 0.45, "rat enters curb inlet: pos={p:?} z={z}");
    let (p, z, ok) = walk_to(&mut rat, Vec2::new(104.5, 100.0), 260);
    assert!(ok && z < rat.map().ground_height(p) - 0.55, "rat reaches junction 0: pos={p:?} z={z}");
    let (p, z, ok) = walk_to(&mut rat, Vec2::new(78.5, 100.0), 1200);
    assert!(ok && z < rat.map().ground_height(p) - 0.65, "rat traverses trunk to junction 1: pos={p:?} z={z}");
    let (p, z, ok) = walk_to(&mut rat, Vec2::new(78.5, 88.0), 600);
    assert!(ok && z < rat.map().ground_height(p) - 0.65, "rat reaches outfall chamber: pos={p:?} z={z}");
    let (p, z, ok) = walk_to(&mut rat, Vec2::new(78.5, 85.4), 260);
    assert!(ok && z >= rat.map().ground_height(p) - 0.08, "rat exits outfall to surface: pos={p:?} z={z}");

    place_player(&mut rat, Vec2::new(108.0, 103.1));
    let (p, z, ok) = walk_to(&mut rat, ch2, 200);
    assert!(ok && z < rat.map().ground_height(p) - 0.45, "rat enters grate inlet: pos={p:?} z={z}");
    let (p, z, ok) = walk_to(&mut rat, Vec2::new(108.0, 103.0), 220);
    assert!(ok && z >= rat.map().ground_height(p) - 0.08, "rat exits grate inlet: pos={p:?} z={z}");

    let mut raccoon = test_play(11, Species::Raccoon);
    place_player(&mut raccoon, Vec2::new(108.0, 103.1));
    let (p, z, _) = walk_to(&mut raccoon, ch2, 100);
    assert!(z >= raccoon.map().ground_height(p) - 0.12, "raccoon blocked outside grate inlet: pos={p:?} z={z}");

    place_player(&mut raccoon, Vec2::new(108.0, 96.6));
    let (p, z, ok) = walk_to(&mut raccoon, ch0, 180);
    assert!(ok && z < raccoon.map().ground_height(p) - 0.45, "raccoon enters curb inlet: pos={p:?} z={z}");
    let (p, z, ok) = walk_to(&mut raccoon, Vec2::new(104.5, 100.0), 260);
    assert!(ok && z < raccoon.map().ground_height(p) - 0.55, "raccoon reaches junction 0: pos={p:?} z={z}");
    let _ = walk_to(&mut raccoon, ch2, 260);
    let (p, z, _) = walk_to(&mut raccoon, Vec2::new(108.0, 103.0), 160);
    assert!(z < raccoon.map().ground_height(p) - 0.45, "raccoon blocked inside grate inlet from exiting: pos={p:?} z={z}");
    let (_, _, ok) = walk_to(&mut raccoon, Vec2::new(104.5, 100.0), 260);
    assert!(ok, "raccoon returns to junction 0");
    let (_, _, ok) = walk_to(&mut raccoon, Vec2::new(78.5, 100.0), 900);
    assert!(ok, "raccoon traverses trunk to junction 1");
    let (_, _, ok) = walk_to(&mut raccoon, ch1, 260);
    assert!(ok, "raccoon reaches west curb inlet chamber");
    let (p, z, ok) = walk_to(&mut raccoon, Vec2::new(82.0, 96.8), 180);
    assert!(ok && z >= raccoon.map().ground_height(p) - 0.08, "raccoon exits west curb inlet to street: pos={p:?} z={z}");

    let mut badger = test_play(11, Species::Badger);
    place_player(&mut badger, Vec2::new(108.0, 96.6));
    let (p, z, _) = walk_to(&mut badger, ch0, 100);
    assert!(z >= badger.map().ground_height(p) - 0.12, "badger blocked outside curb inlet: pos={p:?} z={z}");

    place_player(&mut badger, Vec2::new(78.5, 85.4));
    let (p, z, ok) = walk_to(&mut badger, Vec2::new(78.5, 88.0), 220);
    assert!(ok && z < badger.map().ground_height(p) - 0.65, "badger enters wide outfall: pos={p:?} z={z}");
    let (p, z, ok) = walk_to(&mut badger, Vec2::new(78.5, 100.0), 450);
    assert!(ok && z < badger.map().ground_height(p) - 0.65, "badger explores wide trunk: pos={p:?} z={z}");
    let (_, _, ok) = walk_to(&mut badger, ch1, 260);
    assert!(ok, "badger reaches west curb inlet chamber from inside");
    let (p, z, _) = walk_to(&mut badger, Vec2::new(82.0, 96.8), 180);
    assert!(z < badger.map().ground_height(p) - 0.45, "badger blocked from exiting narrow curb inlet from inside: pos={p:?} z={z}");
}

#[test]
fn bridge_underpass_traversal_and_clearance_gating() {
    let mut raccoon = test_play(11, Species::Raccoon);
    place_player(&mut raccoon, Vec2::new(87.5, 20.5));
    let (p, z, ok) = walk_to(&mut raccoon, Vec2::new(87.5, 27.5), 240);
    assert!(ok && z < 0.6 && p.y > 27.0, "raccoon crosses dry bank bridge underpass: pos={p:?} z={z}");

    let mut map = mapgen::test_map(11);
    map.underpasses[0].clear_h_m = 0.14;
    let g = place::plan(&mut map, 43.67, -79.40, 0, &place::PlanSpec::life_at(22), 11).expect("plan");
    let mut rat = Play::new(SimConfig { seed: 11, species: Species::Rat }, map.clone(), g.plan.clone()).expect("rat");
    place_player(&mut rat, Vec2::new(87.5, 20.5));
    let (p, _, ok) = walk_to(&mut rat, Vec2::new(87.5, 27.5), 260);
    assert!(ok && p.y > 27.0, "rat fits low underpass north-to-south: pos={p:?}");
    let (p, _, ok) = walk_to(&mut rat, Vec2::new(87.5, 20.5), 260);
    assert!(ok && p.y < 21.0, "rat fits low underpass south-to-north: pos={p:?}");

    let mut badger = Play::new(SimConfig { seed: 11, species: Species::Badger }, map, g.plan).expect("badger");
    place_player(&mut badger, Vec2::new(87.5, 20.5));
    let (p, _, ok) = walk_to(&mut badger, Vec2::new(87.5, 27.5), 140);
    assert!(!ok && p.y < 22.8, "badger blocked at south portal of low underpass: pos={p:?}");
    place_player(&mut badger, Vec2::new(87.5, 27.5));
    let (p, _, ok) = walk_to(&mut badger, Vec2::new(87.5, 20.5), 140);
    assert!(!ok && p.y > 25.2, "badger blocked at north portal of low underpass: pos={p:?}");
}

#[test]
fn underground_drain_conceals_animal_from_surface_pet() {
    let mut play = test_play(11, Species::Raccoon);
    let ch0 = play.map().drain_nodes[0].chamber_pos();
    place_player(&mut play, Vec2::new(108.0, 96.6));
    let (_, _, ok) = walk_to(&mut play, ch0, 180);
    assert!(ok);
    let (p, z, ok) = walk_to(&mut play, Vec2::new(104.5, 100.0), 260);
    assert!(ok && z < play.map().ground_height(p) - 0.55);
    let pid = play.world().shared.player;
    let dog_id = play.world().modules.humans.pets.iter().find(|pet| pet.kind == PetKind::Dog).expect("dog").id;
    let w = play.world_mut_unlogged();
    let dog_at = Vec2::new(104.5, 101.2);
    if let Some(pet) = w.modules.humans.pets.iter_mut().find(|pet| pet.id == dog_id) {
        pet.presence = Presence::Outside;
        pet.life.inside = None;
        pet.life.facing = Vec2::new(0.0, -1.0);
        pet.life.reaction = Reaction::Routine;
        pet.life.anchor = dog_at;
        pet.mind = sim::humans::Mind::default();
    }
    if let Ok(placed) = w.shared.movers.place(dog_id, dog_at) {
        if let Some(b) = w.shared.bodies.get_mut(&dog_id) {
            b.pos = placed;
            b.z = w.shared.movers.drivers[&dog_id].body.pos.z;
            b.heading = Vec2::new(0.0, -1.0);
        }
    }
    for _ in 0..40 {
        play.step(&[]).unwrap();
    }
    let dog = play.world().modules.humans.pets.iter().find(|pet| pet.id == dog_id).unwrap();
    let awareness = dog.mind.awareness.get(&pid).copied().unwrap_or(0.0);
    assert!(awareness < 0.25 && matches!(dog.life.reaction, Reaction::Routine), "underground raccoon stays concealed from surface dog: awareness={awareness} reaction={:?}", dog.life.reaction);
}

#[test]
fn generated_sloped_map_drain_culvert_and_underpass_traversal() {
    let mut a = area::Area::default();
    a.place.size_m = 120.0;
    let (gw, gh, step) = (13u32, 13u32, 10.0f32);
    let elevs = (0..gh)
        .flat_map(|y| (0..gw).map(move |x| Some(12.0 - x as f32 * 0.42 - y as f32 * 0.08)))
        .collect();
    a.terrain = Some(area::Terrain { origin: Vec2::ZERO, spacing_m: step, width: gw, height: gh, elevations_m: elevs, reference_m: 0.0 });
    a.drainage = Some(area::Drainage { drain_spacing_m: Some(26.0), ..Default::default() });
    a.streets.push(area::Street {
        kind: area::StreetKind::Road,
        line: vec![Vec2::new(6.0, 50.0), Vec2::new(114.0, 50.0)],
        width_m: Some(8.0),
        paved: true,
        class: Some(area::StreetClass::Residential),
        ..Default::default()
    });
    a.streets.push(area::Street {
        kind: area::StreetKind::Road,
        line: vec![Vec2::new(60.0, 6.0), Vec2::new(60.0, 114.0)],
        width_m: Some(7.0),
        paved: true,
        class: Some(area::StreetClass::Residential),
        ..Default::default()
    });
    a.streets.push(area::Street {
        kind: area::StreetKind::Path,
        line: vec![Vec2::new(14.0, 92.0), Vec2::new(46.0, 92.0)],
        width_m: Some(2.4),
        paved: true,
        bridge: true,
        ..Default::default()
    });
    a.buildings.push(area::Building {
        id: "h1".into(),
        kind: area::BuildingKind::House,
        footprint: vec![Vec2::new(16.0, 26.0), Vec2::new(28.0, 26.0), Vec2::new(28.0, 38.0), Vec2::new(16.0, 38.0)],
        eaves_m: Some(6.0),
        storeys: Some(2.0),
        entrances: vec![area::Entrance { position: Vec2::new(22.0, 38.0), main: true }],
        ..Default::default()
    });
    a.watercourses.push(area::Watercourse {
        kind: area::WatercourseKind::Stream,
        line: vec![Vec2::new(30.0, 76.0), Vec2::new(30.0, 112.0)],
        width_m: Some(2.4),
        culvert: false,
        name: Some("Brook".into()),
    });
    a.kerbs.push(area::Kerb { line: vec![Vec2::new(6.0, 46.0), Vec2::new(114.0, 46.0)], kind: Some(area::KerbKind::Raised) });
    a.kerbs.push(area::Kerb { line: vec![Vec2::new(6.0, 54.0), Vec2::new(114.0, 54.0)], kind: Some(area::KerbKind::Raised) });
    a.watercourses.push(area::Watercourse {
        kind: area::WatercourseKind::Stream,
        line: vec![Vec2::new(88.0, 20.0), Vec2::new(88.0, 80.0)],
        width_m: Some(2.0),
        culvert: false,
        name: Some("Run".into()),
    });

    let mut map = mapgen::gamify_area(&a, mapgen::DEFAULT_SEED).expect("gamify");
    assert!(map.validate().is_ok());
    for i in 0..map.drain_nodes.len() {
        assert!(map.drain_pipes.iter().any(|p| p.from as usize == i || p.to as usize == i), "orphan drain node {i}");
    }
    assert!(!map.underpasses.is_empty());
    for u in &map.underpasses {
        assert!(map.water_at(u.a).is_none() && map.water_at(u.b).is_none(), "underpass portals must be dry: {u:?}");
    }

    let g = place::plan(&mut map, 43.67, -79.40, 0, &place::PlanSpec::life_at(22), 11).expect("plan");

    let mut rat = Play::new(SimConfig { seed: 11, species: Species::Rat }, map.clone(), g.plan.clone()).expect("rat");
    let (inlet_i, lat_pipe) = map
        .drain_pipes
        .iter()
        .find_map(|p| {
            let n = &map.drain_nodes[p.from as usize];
            (p.kind == sim::map::DrainPipeKind::Lateral && n.kind == sim::map::DrainNodeKind::CurbInlet).then_some((p.from as usize, *p))
        })
        .expect("generated curb inlet with lateral");
    let inlet = map.drain_nodes[inlet_i];
    let u = inlet.facing_unit();
    place_player(&mut rat, inlet.pos + u * 0.45);
    let (p, z, ok) = walk_to(&mut rat, inlet.chamber_pos(), 220);
    assert!(ok && z < rat.map().ground_height(p) - 0.35, "rat enters generated curb inlet: pos={p:?} z={z}");
    let j_pos = map.drain_nodes[lat_pipe.to as usize].chamber_pos();
    let (p, z, ok) = walk_to(&mut rat, j_pos, 500);
    assert!(ok && z < rat.map().ground_height(p) - 0.45, "rat reaches generated junction: pos={p:?} z={z}");
    let (_, _, ok) = walk_to(&mut rat, inlet.chamber_pos(), 500);
    assert!(ok, "rat returns to generated inlet chamber");
    let (p, z, ok) = walk_to(&mut rat, inlet.pos + u * 0.55, 240);
    assert!(ok && z >= rat.map().ground_height(p) - 0.08, "rat exits generated curb inlet: pos={p:?} z={z}");

    let mut badger = Play::new(SimConfig { seed: 11, species: Species::Badger }, map.clone(), g.plan.clone()).expect("badger");
    place_player(&mut badger, inlet.pos + u * 0.45);
    let (p, z, _) = walk_to(&mut badger, inlet.chamber_pos(), 120);
    assert!(z >= badger.map().ground_height(p) - 0.12, "badger blocked outside generated curb inlet: pos={p:?} z={z}");

    let mut raccoon = Play::new(SimConfig { seed: 11, species: Species::Raccoon }, map.clone(), g.plan).expect("raccoon");
    let culv = map.drain_pipes.iter().find(|p| p.kind == sim::map::DrainPipeKind::Culvert).expect("generated culvert");
    let n0 = map.drain_nodes[culv.from as usize];
    let n1 = map.drain_nodes[culv.to as usize];
    let (o0, _, _, _, _) = n0.chute_span(&map).expect("culvert portal 0");
    let (o1, _, _, _, _) = n1.chute_span(&map).expect("culvert portal 1");
    place_player(&mut raccoon, o0 + n0.facing_unit() * 0.6);
    let (p, z, ok) = walk_to(&mut raccoon, n0.pos, 260);
    assert!(ok && z < raccoon.map().ground_height(p) - 0.2, "raccoon enters generated culvert: pos={p:?} z={z}");
    let (p, z, ok) = walk_to(&mut raccoon, n1.pos, 900);
    assert!(ok && z < raccoon.map().ground_height(p) - 0.2, "raccoon traverses generated culvert: pos={p:?} z={z}");
    let (p, z, ok) = walk_to(&mut raccoon, o1 + n1.facing_unit() * 0.8, 280);
    assert!(ok && z >= raccoon.map().ground_height(p) - 0.1, "raccoon exits generated culvert: pos={p:?} z={z}");

    let up = map.underpasses[0];
    let (ud, _) = up.frame();
    place_player(&mut raccoon, up.a - ud * 1.0);
    let (p, _, ok) = walk_to(&mut raccoon, up.b + ud * 1.0, 320);
    assert!(ok && p.dist(up.b + ud * 1.0) < 0.4, "raccoon crosses generated dry-bank underpass: pos={p:?}");
}
