use mechanics::game::{Game, GameSpec, Nav};
use mechanics::ops::templates;
use mechanics::profile::{Domain, Profile};
use mechanics::tuning::tuning;
use mechanics::Command;

fn spec(seed: u64) -> GameSpec {
    GameSpec { place: place::PlaceSpec::Preset(mapgen::TEST_MAP_NAME.into()), size_m: 600.0, seed, species: sim::species::Species::Raccoon, residents: None }
}

#[test]
fn every_command_round_trips_through_its_words() {
    let all = [
        "move 10 -20 run", "steer 10 -20 run h 0 0 walk jh -5 5 sneak -", "jump", "skip", "use", "collect", "deposit", "join", "leave", "task 3", "drop", "join_op 1", "lead_op 1", "role 7 lookout", "role 7 -", "start_op",
        "sabotage lawn 4", "lead_initiative food", "relinquish", "lead_squad", "post intel 120 340", "assign 2 9", "cancel 2", "post_op bin_run 120 340", "delegate 9", "invite 1",
        "cancel_op 0", "allocate 9 territory", "appoint diplomacy 9", "quota sabotage 3", "feed 9", "recruit 9", "bite 9", "claw 9", "gift", "propose alliance 1", "propose merge 1",
        "call follow 9 10 20", "call warn - 0 0", "call attack 9 10 20",
    ];
    for words in all {
        let parts: Vec<&str> = words.split_whitespace().collect();
        let c = Command::parse(&parts).unwrap_or_else(|| panic!("'{words}' does not parse"));
        assert_eq!(c.words(), words);
    }
    assert!(Command::parse(&["post_op", "no_such_operation", "0", "0"]).is_none());
}

#[test]
fn operation_templates_are_playable() {
    let all = templates();
    assert!(all.iter().any(|t| t.slots.iter().map(|s| s.1 as u32).sum::<u32>() >= 6 && t.steps.len() >= 2), "no six-animal sequenced operation");
    for target in ["Deck", "Compost", "Bench"] {
        assert!(all.iter().any(|t| t.target.name() == target), "no operation targets a {target}");
    }
    for t in all {
        assert!(t.steps.iter().all(|(role, ticks)| t.slots_for(*role) > 0 && *ticks > 0), "{}: a step no role can do", t.id);
        assert!(matches!(t.domain, Domain::Food | Domain::Sabotage | Domain::Territory));
    }
}

#[test]
fn standing_unlocks_leadership_in_order() {
    let p_t = &tuning().profile;
    let mut p = Profile::default();
    assert!(!p.can_lead(Domain::Food));
    for _ in 0..p_t.lead_xp as u32 {
        p.credit(Domain::Food, p_t.lead_cred / p_t.lead_xp);
    }
    assert!(p.can_lead(Domain::Food) && !p.can_lead(Domain::Intel) && !p.can_run(Domain::Food));
    while p.cred < p_t.initiative_cred || p.xp[Domain::Food as usize] < p_t.initiative_xp {
        p.credit(Domain::Food, 3.0);
    }
    assert!(p.can_run(Domain::Food));
    assert!(p.skills.iter().any(|s| *s > 0.0), "finished jobs taught no skill");
}

#[test]
fn a_game_is_deterministic_and_validates_actions() {
    let run = |seed| {
        let mut g = Game::start(spec(seed)).expect("the test map builds");
        assert!(!g.play().modules.squads.squads.is_empty(), "no squads on the map");
        assert!(g.act("deposit").is_err() && g.act("lead_squad").is_err() && g.act("bite 999999").is_err());
        g.act("go 1 0 walk").expect("steering is always allowed");
        for _ in 0..150 {
            g.tick().expect("a tick");
        }
        g.play().state_hash()
    };
    assert_eq!(run(5), run(5));
    assert_ne!(run(5), run(6));
}

#[test]
fn stopping_a_walk_ends_it() {
    let mut g = Game::start(spec(5)).expect("the test map builds");
    let hq = g.play().modules.squads.squads[0].hq;
    g.act(&format!("goto {} {} walk", hq.x, hq.y)).expect("a headquarters stands on open ground");
    g.tick().expect("a tick");
    assert_eq!(g.nav(), Nav::Moving);
    g.act("stop").expect("stopping is always allowed");
    assert_eq!(g.nav(), Nav::Idle, "a stopped walk still reports that it is moving");
}

#[test]
fn people_indoors_see_through_doorways_not_walls() {
    use sim::map::{InnerWall, Interior, Level, LevelKind, Passage, PassageKind, Vec2};
    let v = Vec2::new;
    let doorway = Passage { kind: PassageKind::Doorway, a: v(2.0, -0.2), b: v(2.0, 0.2), half_width_m: 0.42, bottom_z: 0.1, rise_m: 0.0, headroom_m: 2.0, gap_w_cm: 84.0, gap_h_cm: 200.0 };
    let closed = Passage { kind: PassageKind::InnerDoorGap, a: v(6.0, -0.2), b: v(6.0, 0.2), half_width_m: 0.42, headroom_m: 0.015, gap_h_cm: 1.5, ..doorway };
    let it = Interior {
        building: 0, levels: vec![Level { kind: LevelKind::Storey, floor_z: 0.1, ceiling_z: 2.6 }], rooms: vec![], walls: vec![InnerWall { level: 0, a: v(0.0, 0.0), b: v(8.0, 0.0) }],
        passages: vec![doorway, closed], furniture: vec![], stashes: vec![], windows: vec![],
    };
    let sees = |a: Vec2, b: Vec2| mechanics::indoors::sees(&it, 0, a, b);
    assert!(sees(v(2.0, -3.0), v(2.0, 3.0)), "an open doorway six metres off hides the animal");
    assert!(!sees(v(4.0, -0.5), v(4.0, 0.5)), "seen through a wall from the next room");
    assert!(!sees(v(6.0, -0.5), v(6.0, 0.5)), "seen through a closed door");
    assert!(sees(v(1.0, 1.0), v(7.0, 2.0)) && !sees(v(1.0, 1.0), v(1.0, 10.0)), "sight in one room reaches eight metres");
}

#[test]
fn snapshots_restore_exactly() {
    let mut g = Game::start(spec(2)).expect("the test map builds");
    g.stage("cred 12").expect("staging");
    g.save("snapshot").expect("a staged game saves to memory");
    let before = g.play().state_hash();
    for _ in 0..40 {
        g.tick().expect("a tick");
    }
    assert_ne!(g.play().state_hash(), before);
    g.restore("snapshot").expect("restore");
    assert_eq!(g.play().state_hash(), before);
}

#[test]
fn wetland_compost_and_yard_features_provide_food_water_and_dens() {
    use mechanics::dens::{site_at, SiteKind};
    use mechanics::survival::{FoodKind, Rules, SurvivalState, WaterKind};
    use sim::core::rng::Rng;
    use sim::humans::HumansState;
    use sim::map::{Area, AreaKind, Building, BuildingKind, Prop, PropKind, Source, Vec2, YardKind, YardObject};
    use sim::species::{Shelter, Species};

    let mut m = sim::map::test_map();
    m.buildings.clear();
    m.props.clear();
    m.areas.clear();
    m.yard_objects.clear();
    let sq = |x: f32, y: f32, s: f32| vec![Vec2::new(x, y), Vec2::new(x + s, y), Vec2::new(x + s, y + s), Vec2::new(x, y + s)];
    m.buildings.push(Building::new(BuildingKind::Terrace, sq(5.0, 5.0, 6.0), 6.0));
    m.areas.push(Area::new(AreaKind::Wetland, sq(25.0, 5.0, 10.0)));
    m.props.push(Prop { kind: PropKind::Compost, pos: Vec2::new(45.0, 10.0) });
    m.yard_objects.push(YardObject { kind: YardKind::GardenBed, outline: sq(55.0, 5.0, 4.0), height_m: 0.3, source: Source::Observed, colour: None, surface: None });
    m.yard_objects.push(YardObject { kind: YardKind::Deck, outline: sq(65.0, 5.0, 4.0), height_m: 0.5, source: Source::Observed, colour: None, surface: None });
    m.yard_objects.push(YardObject { kind: YardKind::Woodpile, outline: sq(75.0, 5.0, 3.0), height_m: 1.0, source: Source::Observed, colour: None, surface: None });
    m.yard_objects.push(YardObject { kind: YardKind::Car, outline: sq(85.0, 5.0, 4.0), height_m: 1.5, source: Source::Observed, colour: None, surface: None });
    m.build_index();

    let mut rng = Rng::new(7);
    let humans = HumansState::default();
    let tuning = mechanics::tuning::Tuning::bundled();
    let raccoon = Rules::new(tuning.clone(), Species::Raccoon).unwrap();
    let fox = Rules::new(tuning.clone(), Species::Fox).unwrap();
    let rat = Rules::new(tuning.clone(), Species::Rat).unwrap();
    let marten = Rules::new(tuning, Species::Marten).unwrap();
    let surv = SurvivalState::with_sources(&m, &humans, &raccoon, &mut rng, 1);
    assert!(surv.water.iter().any(|w| w.kind == WaterKind::Pond));
    assert!(surv.food.iter().filter(|f| f.kind == FoodKind::Garden).count() >= 3);

    let terrace = site_at(&m, Vec2::new(8.0, 4.8), &raccoon).unwrap();
    assert_eq!(terrace.key.kind, SiteKind::Building);
    let wetland = site_at(&m, Vec2::new(25.2, 10.0), &fox).unwrap();
    assert_eq!(wetland.key.kind, SiteKind::Area);
    let compost = site_at(&m, Vec2::new(45.0, 10.0), &rat).unwrap();
    assert_eq!(compost.key.kind, SiteKind::Prop);
    let deck = site_at(&m, Vec2::new(67.0, 4.8), &raccoon).unwrap();
    assert_eq!(deck.key.kind, SiteKind::Yard);
    assert_eq!(deck.shelter, Shelter::UnderDeck);
    let woodpile = site_at(&m, Vec2::new(76.5, 4.8), &fox).unwrap();
    assert_eq!(woodpile.key.kind, SiteKind::Yard);
    let car = site_at(&m, Vec2::new(87.0, 4.8), &marten).unwrap();
    assert_eq!(car.key.kind, SiteKind::Yard);
    assert_eq!(car.shelter, Shelter::Vehicle);
}

#[test]
fn new_fixtures_canopies_shrubs_bridges_and_adopted_things_work_in_mechanics() {
    use mechanics::dens::{site_at, SiteKind};
    use mechanics::survival::{FoodKind, Rules, SurvivalState, WaterKind};
    use sim::core::rng::Rng;
    use sim::humans::{Growing, HumansState, Thing, ThingKind};
    use sim::map::{Area, AreaKind, Building, BuildingKind, FixtureKind, Prop, PropKind, Source, Vec2, Way, YardKind, YardObject};
    use sim::species::{Shelter, Species};

    let mut m = sim::map::test_map();
    m.buildings.clear();
    m.props.clear();
    m.areas.clear();
    m.yard_objects.clear();
    m.roads.clear();
    let sq = |x: f32, y: f32, s: f32| vec![Vec2::new(x, y), Vec2::new(x + s, y), Vec2::new(x + s, y + s), Vec2::new(x, y + s)];
    m.buildings.push(Building::new(BuildingKind::Apartments, sq(5.0, 5.0, 10.0), 12.0));
    m.props.push(Prop { kind: PropKind::Fixture(FixtureKind::WasteBin), pos: Vec2::new(22.0, 10.0) });
    m.props.push(Prop { kind: PropKind::Fixture(FixtureKind::PicnicTable), pos: Vec2::new(28.0, 10.0) });
    m.props.push(Prop { kind: PropKind::Fixture(FixtureKind::DrinkingFountain), pos: Vec2::new(34.0, 10.0) });
    m.props.push(Prop { kind: PropKind::Fixture(FixtureKind::Shelter), pos: Vec2::new(40.0, 10.0) });
    m.yard_objects.push(YardObject { kind: YardKind::Canopy, outline: sq(48.0, 8.0, 4.0), height_m: 2.8, source: Source::Observed, colour: None, surface: None });
    m.yard_objects.push(YardObject { kind: YardKind::HotTub, outline: sq(56.0, 8.0, 2.2), height_m: 0.9, source: Source::Observed, colour: None, surface: None });
    m.areas.push(Area::new(AreaKind::Shrubs, sq(64.0, 8.0, 5.0)));
    let mut br = Way::new(vec![Vec2::new(75.0, 5.0), Vec2::new(75.0, 20.0)], 4.0);
    br.bridge = true;
    m.roads.push(br);
    m.build_index();

    let mut humans = HumansState::default();
    humans.plan.things.push(Thing {
        kind: ThingKind::TrashCan,
        pos: Vec2::new(88.0, 10.0),
        facing: Vec2::new(1.0, 0.0),
        radius_m: 0.32,
        height_m: 1.05,
        property: None,
        seeds: 0,
        growing: Growing::Nothing,
        from_prop: None,
        from_yard: None,
        look: 0,
    });
    let mut rng = Rng::new(11);
    let tuning = mechanics::tuning::Tuning::bundled();
    let raccoon = Rules::new(tuning.clone(), Species::Raccoon).unwrap();
    let fox = Rules::new(tuning.clone(), Species::Fox).unwrap();
    let mut marten = Rules::new(tuning, Species::Marten).unwrap();
    marten.shelters.push(Shelter::Bridge);
    let surv = SurvivalState::with_sources(&m, &humans, &raccoon, &mut rng, 1);
    assert!(surv.food.iter().filter(|f| f.kind == FoodKind::Bin).count() >= 2);
    assert!(surv.food.iter().any(|f| f.kind == FoodKind::Takeaway));
    assert!(surv.food.iter().any(|f| f.kind == FoodKind::Garden));
    assert!(surv.water.iter().filter(|w| w.kind == WaterKind::Pond).count() >= 2);

    assert_eq!(site_at(&m, Vec2::new(10.0, 4.8), &marten).unwrap().key.kind, SiteKind::Building);
    assert_eq!(site_at(&m, Vec2::new(40.0, 10.0), &fox).unwrap().key.kind, SiteKind::Prop);
    let canopy = site_at(&m, Vec2::new(50.0, 7.8), &raccoon).unwrap();
    assert_eq!(canopy.key.kind, SiteKind::Yard);
    assert_eq!(canopy.shelter, Shelter::UnderDeck);
    assert_eq!(site_at(&m, Vec2::new(66.0, 7.8), &fox).unwrap().key.kind, SiteKind::Area);
    let bridge = site_at(&m, Vec2::new(75.0, 12.0), &marten).unwrap();
    assert_eq!(bridge.key.kind, SiteKind::Way);
    assert_eq!(bridge.shelter, Shelter::Bridge);
}

#[test]
fn asphalt_road_beside_yard_never_offers_garden_food_or_carry_bedding() {
    use mechanics::survival::{FoodKind, Rules, SurvivalState};
    use sim::core::rng::Rng;
    use sim::humans::HumansState;
    use sim::map::{Area, AreaKind, Vec2, Way};
    use sim::species::Species;

    let mut m = sim::map::test_map();
    m.buildings.clear();
    m.props.clear();
    m.areas.clear();
    m.yard_objects.clear();
    m.roads.clear();
    m.roads.push(Way::new(vec![Vec2::new(0.0, 20.0), Vec2::new(100.0, 20.0)], 8.0));
    m.areas.push(Area::new(
        AreaKind::Yard,
        vec![Vec2::new(20.0, 25.0), Vec2::new(40.0, 25.0), Vec2::new(40.0, 45.0), Vec2::new(20.0, 45.0)],
    ));
    m.build_index();
    let humans = HumansState::default();
    let mut rng = Rng::new(7);
    let rules = Rules::new(mechanics::tuning::Tuning::bundled(), Species::Raccoon).unwrap();
    let surv = SurvivalState::with_sources(&m, &humans, &rules, &mut rng, 1);
    let garden = surv.food.iter().find(|f| f.kind == FoodKind::Garden).unwrap();
    assert!(garden.reach_distance(&m, Vec2::new(30.0, 20.0)).is_infinite());
    assert_eq!(garden.reach_distance(&m, Vec2::new(30.0, 35.0)), 0.0);
}

#[test]
fn actions_no_double_dip_nearest_shelter_and_audio_events() {
    use mechanics::actions::{resolve, ActionSlot};
    use mechanics::dens::{DenState, DensState, SiteKey, SiteKind};
    use mechanics::survival::{FoodKind, Rules};
    use mechanics::{EventKind, Play, SimConfig};
    use sim::humans::{Growing, JobKind, Thing, ThingKind, TownPlan, WalkGrid};
    use sim::map::{Building, BuildingKind, Vec2};
    use sim::species::Species;

    let mut m = sim::map::test_map();
    m.buildings.clear();
    m.props.clear();
    m.areas.clear();
    m.yard_objects.clear();
    m.roads.clear();
    let sq = |x: f32, y: f32, s: f32| vec![Vec2::new(x, y), Vec2::new(x + s, y), Vec2::new(x + s, y + s), Vec2::new(x, y + s)];
    m.buildings.push(Building::new(BuildingKind::House, sq(20.0, 20.0, 10.0), 6.0));
    m.buildings.push(Building::new(BuildingKind::House, sq(50.0, 20.0, 10.0), 6.0));
    m.spawn = Vec2::new(10.0, 10.0);
    m.build_index();

    let mut plan = TownPlan { grid: WalkGrid::open(m.width, m.height), ..Default::default() };
    plan.things.push(Thing {
        kind: ThingKind::TrashCan,
        pos: Vec2::new(10.5, 10.0),
        facing: Vec2::new(1.0, 0.0),
        radius_m: 0.32,
        height_m: 1.0,
        property: None,
        seeds: 0,
        growing: Growing::Nothing,
        from_prop: None,
        from_yard: None,
        look: 0,
    });

    let mut play = Play::new(SimConfig { seed: 3, species: Species::Raccoon }, m.clone(), plan).unwrap();
    play.modules.survival.hunger = 0.8;

    assert!(play.modules.survival.preview_use(play.map(), play.rules(), &play.world().modules.humans, Vec2::new(10.0, 10.0)).is_err());
    let primary = resolve(&play, ActionSlot::Primary).unwrap();
    assert_eq!(primary.command, Command::Job { thing: 0, kind: JobKind::Lift });
    let disrupt = resolve(&play, ActionSlot::Disrupt).unwrap();
    assert_eq!(disrupt.command, Command::Knock { thing: 0 });
    let vocal = resolve(&play, ActionSlot::Vocal).unwrap();
    assert_eq!(vocal.command, Command::Chatter);

    play.step(&[Command::Chatter, Command::Job { thing: 0, kind: JobKind::Lift }]).unwrap();
    assert!(play.journal().iter().any(|e| matches!(e.kind, EventKind::Chattered)));
    assert!(play.journal().iter().any(|e| matches!(e.kind, EventKind::JobStarted { kind: JobKind::Lift })));

    play.step(&[Command::Knock { thing: 0 }]).unwrap();
    assert!(play.journal().iter().any(|e| matches!(e.kind, EventKind::Knocked { thing: 0 })));
    assert!(play.modules.survival.preview_use(play.map(), play.rules(), &play.world().modules.humans, Vec2::new(10.0, 10.0)).is_ok());

    let fi = play.modules.survival.food.iter().position(|f| f.thing == Some(0)).unwrap();
    play.modules.survival.food[fi].stock = 1;
    play.step(&[Command::Interact]).unwrap();
    assert_eq!(play.modules.survival.food[fi].stock, 0);
    assert_eq!(play.world().modules.humans.things[0].food, 0.0);
    assert_eq!(play.modules.survival.food[fi].kind, FoodKind::Bin);

    let rules = Rules::new(mechanics::tuning::Tuning::bundled(), Species::Raccoon).unwrap();
    let mut dens = DensState::default();
    let p0 = dens.nearest_shelter(&m, Vec2::new(10.0, 25.0), &rules).unwrap();
    assert!((p0.x - 20.0).abs() < 1e-3 && (p0.y - 25.0).abs() < 1e-3);
    let mut j = Vec::new();
    let site = mechanics::dens::Site { key: SiteKey { kind: SiteKind::Building, index: 0 }, shelter: sim::species::Shelter::UnderDeck };
    dens.claim(&mut j, 0, 1, &m, &play.world().modules.humans, &rules, site, p0).unwrap();
    dens.dens[0].state = DenState::Cleared;
    let p1 = dens.nearest_shelter(&m, Vec2::new(10.0, 25.0), &rules).unwrap();
    assert!((p1.x - 50.0).abs() < 1e-3 && (p1.y - 25.0).abs() < 1e-3);
}
