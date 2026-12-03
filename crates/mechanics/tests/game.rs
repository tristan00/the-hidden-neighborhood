use mechanics::game::{Game, GameSpec, SCENARIOS};
use mechanics::survival::Cargo;
use mechanics::{Command, EventKind, Play, SimConfig};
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
