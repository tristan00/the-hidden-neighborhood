use mechanics::game::{Game, GameSpec, Nav};
use mechanics::ops::templates;
use mechanics::profile::{Domain, Profile, INITIATIVE_CRED, INITIATIVE_XP, LEAD_CRED, LEAD_XP};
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
    let mut p = Profile::default();
    assert!(!p.can_lead(Domain::Food));
    for _ in 0..LEAD_XP as u32 {
        p.credit(Domain::Food, LEAD_CRED / LEAD_XP);
    }
    assert!(p.can_lead(Domain::Food) && !p.can_lead(Domain::Intel) && !p.can_run(Domain::Food));
    while p.cred < INITIATIVE_CRED || p.xp[Domain::Food as usize] < INITIATIVE_XP {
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
