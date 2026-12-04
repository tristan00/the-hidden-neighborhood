use mechanics::{Command, EventKind, Gait, Play, SimConfig};
use sim::humans::{PeopleEvent, Role, Thing, ThingKind, TownPlan, VehicleKind};
use sim::map::{
    is_fruit_tree, Building, BuildingKind, FixtureKind, MapData, Prop, PropKind, RoofShape, Source, Tree, TreeGenus, Vec2, Wire, WireKind, YardKind, YardObject, SHED_VOID_M,
};
use sim::motion::body::{step_body, Body, Intent};
use sim::motion::traits::Traits;
use sim::motion::world::World3D;
use sim::species::{species_db, Species};

fn rect_poly(c: Vec2, hl: f32, hw: f32) -> Vec<Vec2> {
    vec![
        Vec2::new(c.x - hl, c.y - hw),
        Vec2::new(c.x + hl, c.y - hw),
        Vec2::new(c.x + hl, c.y + hw),
        Vec2::new(c.x - hl, c.y + hw),
    ]
}

fn bare_map() -> MapData {
    let mut m = sim::map::test_map();
    m.terrain = None;
    m.buildings.clear();
    m.roads.clear();
    m.paths.clear();
    m.alleys.clear();
    m.areas.clear();
    m.props.clear();
    m.fences.clear();
    m.openings.clear();
    m.drainpipes.clear();
    m.trees.clear();
    m.roof_links.clear();
    m.yard_objects.clear();
    m.interiors.clear();
    m.things.clear();
    m.wires.clear();
    m.stores.clear();
    m.spawn = Vec2::new(5.0, 5.0);
    m
}

fn adult_traits(id: &str) -> Traits {
    let def = species_db().get(id).expect("species");
    let ind = sim::motion::Individual { name: id.into(), species: id.into(), age: sim::motion::AgeStage::Adult, bcs: 5, seed: 1, size: Some(1.0) };
    Traits::derive(def, &ind).expect("traits")
}

#[test]
fn crawlable_under_deck_porch_shed_and_car_voids() {
    let mut m = bare_map();
    m.yard_objects.push(YardObject { kind: YardKind::Deck, outline: rect_poly(Vec2::new(14.0, 10.0), 2.0, 2.0), height_m: 0.55, source: Source::Generated, colour: None, surface: None });
    m.yard_objects.push(YardObject { kind: YardKind::Porch, outline: rect_poly(Vec2::new(24.0, 10.0), 2.0, 1.5), height_m: 0.52, source: Source::Generated, colour: None, surface: None });
    let mut shed = Building::new(BuildingKind::Shed, rect_poly(Vec2::new(34.0, 10.0), 1.5, 1.5), 2.4);
    shed.roof.shape = RoofShape::Flat;
    m.buildings.push(shed);
    m.yard_objects.push(YardObject { kind: YardKind::Car, outline: rect_poly(Vec2::new(44.0, 10.0), 2.2, 0.9), height_m: 1.45, source: Source::Generated, colour: None, surface: None });
    let w = World3D::build(&m);
    let rat = adult_traits("brown_rat");
    const { assert!(SHED_VOID_M >= 0.24) };

    for (label, start_x, target_x, max_z) in [
        ("deck", 10.5, 14.0, 0.40),
        ("porch", 20.5, 24.0, 0.38),
        ("shed", 30.8, 34.0, 0.24),
        ("car", 40.5, 44.0, 0.30),
    ] {
        let mut body = Body::new(&w, &rat, Vec2::new(start_x, 10.0)).unwrap();
        let mut under = false;
        for _ in 0..320 {
            step_body(&w, &rat, &mut body, &Intent { vel: Vec2::new(rat.walk_ms, 0.0), dir: Vec2::new(1.0, 0.0), ..Intent::default() }, 1.0 / 60.0).unwrap();
            if (body.pos.x - target_x).abs() < 0.6 && body.pos.z < max_z {
                under = true;
                assert!(m.concealment_at(body.pos.xy(), body.pos.z) >= 0.88, "{label} should conceal");
                break;
            }
        }
        assert!(under, "rat failed to crawl under {label}: ended at {:?}", body.pos);
    }
}

#[test]
fn water_sources_interactive_drinking_and_expanded_food_sources() {
    let mut m = bare_map();
    m.yard_objects.push(YardObject { kind: YardKind::Pond, outline: rect_poly(Vec2::new(15.0, 15.0), 1.4, 1.1), height_m: 0.08, source: Source::Generated, colour: None, surface: None });
    m.yard_objects.push(YardObject { kind: YardKind::Puddle, outline: rect_poly(Vec2::new(22.0, 15.0), 0.7, 0.5), height_m: 0.02, source: Source::Generated, colour: None, surface: None });
    m.yard_objects.push(YardObject { kind: YardKind::Bramble, outline: rect_poly(Vec2::new(28.0, 15.0), 1.0, 1.0), height_m: 1.0, source: Source::Generated, colour: None, surface: None });
    m.props.push(Prop { kind: PropKind::Fixture(FixtureKind::DrinkingFountain), pos: Vec2::new(34.0, 15.0) });

    let mut plan = TownPlan { grid: sim::humans::WalkGrid::open(m.width, m.height), ..Default::default() };
    let make_thing = |kind, pos| Thing { kind, pos, facing: Vec2::new(1.0, 0.0), radius_m: 0.35, height_m: 1.0, property: None, seeds: 8, growing: sim::humans::Growing::Plant, from_prop: None, from_yard: None, look: 1 };
    plan.things.push(make_thing(ThingKind::BirdBath, Vec2::new(10.0, 10.0)));
    plan.things.push(make_thing(ThingKind::BirdFeeder, Vec2::new(12.0, 10.0)));
    plan.things.push(make_thing(ThingKind::StreetBin, Vec2::new(18.0, 10.0)));
    plan.things.push(make_thing(ThingKind::GreaseTrap, Vec2::new(22.0, 10.0)));
    plan.things.push(make_thing(ThingKind::GardenBed, Vec2::new(26.0, 10.0)));
    plan.things.push(make_thing(ThingKind::ChickenCoop, Vec2::new(30.0, 10.0)));

    let mut play = Play::new(SimConfig { seed: 7, species: Species::Squirrel }, m, plan).unwrap();
    assert!(play.modules.survival.water.len() >= 4);
    assert!(play.modules.survival.food.len() >= 6);

    let pid = play.world().shared.player;
    let at = Vec2::new(10.0, 10.6);
    play.world_mut_unlogged().shared.movers.place(pid, at).unwrap();
    play.world_mut_unlogged().shared.bodies.get_mut(&pid).unwrap().pos = at;
    play.modules.survival.thirst = 0.72;
    let before_t = play.modules.survival.thirst;
    play.step(&[Command::Drink]).unwrap();
    assert!(play.modules.survival.thirst < before_t - 0.3);
    assert!(play.journal().iter().any(|e| e.kind == EventKind::Drank));

    let feeder_at = Vec2::new(12.0, 10.5);
    play.world_mut_unlogged().shared.movers.place(pid, feeder_at).unwrap();
    play.world_mut_unlogged().shared.bodies.get_mut(&pid).unwrap().pos = feeder_at;
    play.modules.survival.hunger = 0.75;
    play.step(&[Command::Eat]).unwrap();
    assert!(play.modules.survival.hunger < 0.5);
    assert!(play.journal().iter().any(|e| e.kind == EventKind::Ate));
}

#[test]
fn verticality_trees_hollows_canopy_links_service_wires_and_fruit_genera() {
    let mut m = bare_map();
    let mut b = Building::new(BuildingKind::Apartments, rect_poly(Vec2::new(20.0, 20.0), 4.0, 3.0), 6.5);
    b.roof.shape = RoofShape::Flat;
    b.storeys = 2.0;
    m.buildings.push(b);
    m.yard_objects.push(YardObject { kind: YardKind::FireEscape, outline: rect_poly(Vec2::new(20.0, 23.6), 1.4, 0.55), height_m: 6.0, source: Source::Generated, colour: None, surface: None });
    m.yard_objects.push(YardObject { kind: YardKind::Trellis, outline: rect_poly(Vec2::new(15.85, 20.0), 0.12, 0.9), height_m: 2.2, source: Source::Generated, colour: None, surface: None });
    m.yard_objects.push(YardObject { kind: YardKind::Pergola, outline: rect_poly(Vec2::new(30.0, 20.0), 1.6, 1.4), height_m: 2.5, source: Source::Generated, colour: None, surface: None });

    m.props.push(Prop { kind: PropKind::Tree, pos: Vec2::new(26.5, 20.0) });
    m.trees.push(Tree { prop: 0, height_m: 9.0, trunk_radius_m: 0.22, crown_radius_m: 2.8, lowest_branch_m: 2.1, palm: false, source: Source::Generated, height_measured: false, leaf_type: None, leaf_cycle: None, genus: Some(TreeGenus::Quercus), species: None, hollow_m: Some(2.0), nest: true });
    m.props.push(Prop { kind: PropKind::Tree, pos: Vec2::new(32.5, 20.0) });
    m.trees.push(Tree { prop: 1, height_m: 8.5, trunk_radius_m: 0.2, crown_radius_m: 2.6, lowest_branch_m: 2.0, palm: false, source: Source::Generated, height_measured: false, leaf_type: None, leaf_cycle: None, genus: Some(TreeGenus::Malus), species: None, hollow_m: None, nest: false });
    m.props.push(Prop { kind: PropKind::Tree, pos: Vec2::new(40.0, 20.0) });
    m.trees.push(Tree { prop: 2, height_m: 8.0, trunk_radius_m: 0.2, crown_radius_m: 2.4, lowest_branch_m: 2.0, palm: false, source: Source::Generated, height_measured: false, leaf_type: None, leaf_cycle: None, genus: Some(TreeGenus::Pinus), species: None, hollow_m: None, nest: false });

    assert!(is_fruit_tree(&m, 0));
    assert!(is_fruit_tree(&m, 1));
    assert!(!is_fruit_tree(&m, 2));
    for g in [TreeGenus::Prunus, TreeGenus::Sorbus, TreeGenus::Malus, TreeGenus::Pyrus, TreeGenus::Ficus, TreeGenus::Juglans, TreeGenus::Quercus, TreeGenus::Corylus, TreeGenus::Olea, TreeGenus::Fagus, TreeGenus::Aesculus, TreeGenus::Crataegus, TreeGenus::Cornus, TreeGenus::Celtis, TreeGenus::Ilex, TreeGenus::Phoenix] {
        m.trees[2].genus = Some(g);
        assert!(is_fruit_tree(&m, 2), "{g:?} should be a fruiting/mast genus");
    }

    m.props.push(Prop { kind: PropKind::UtilityPole, pos: Vec2::new(20.0, 10.0) });
    m.wires.push(Wire { kind: WireKind::Telephone, points: vec![Vec2::new(20.0, 10.0), Vec2::new(20.0, 17.2)], height_m: 6.7, heights_m: vec![6.9, 6.6], service_drop: true });

    let w = World3D::build(&m);
    assert!(w.links().iter().any(|l| l.a == u32::MAX && l.b == 0), "expected tree-to-roof link");
    assert!(w.links().iter().any(|l| l.a == u32::MAX && l.b == u32::MAX), "expected tree-to-tree link");
    assert!(m.concealment_at(Vec2::new(26.5, 20.0), 2.0) >= 0.90, "tree hollow should conceal");

    let squirrel = adult_traits("grey_squirrel");
    let mut b_tree = Body::new(&w, &squirrel, Vec2::new(25.9, 20.0)).unwrap();
    for k in 0..240 {
        step_body(&w, &squirrel, &mut b_tree, &Intent { vel: Vec2::new(squirrel.walk_ms, 0.0), dir: Vec2::new(1.0, 0.0), climb: k == 0 || k == 120, ..Intent::default() }, 1.0 / 60.0).unwrap();
    }
    assert!(b_tree.pos.z >= 1.8, "squirrel should climb tree bough/canopy: {:?}", b_tree.pos);

    let mut b_wire = Body::new(&w, &squirrel, Vec2::new(20.0, 9.55)).unwrap();
    assert!(b_wire.pos.z < 0.2, "pole climb must start on the ground");
    let mut reached_wire = false;
    for k in 0..720 {
        let intent = if b_wire.pos.z < 6.4 && b_wire.pos.y < 10.5 {
            Intent { vel: Vec2::new(0.0, squirrel.walk_ms), dir: Vec2::new(0.0, 1.0), climb: k % 60 == 0, ..Intent::default() }
        } else {
            let hop = b_wire.pos.y >= 16.5 && b_wire.pos.y < 17.3 && k % 30 == 0;
            Intent { vel: Vec2::new(0.0, squirrel.walk_ms), dir: Vec2::new(0.0, 1.0), jump: hop, ..Intent::default() }
        };
        step_body(&w, &squirrel, &mut b_wire, &intent, 1.0 / 60.0).unwrap();
        if (11.5..16.5).contains(&b_wire.pos.y) && b_wire.pos.z >= 5.5 {
            reached_wire = true;
        }
        if b_wire.pos.y >= 17.5 && b_wire.pos.z >= 6.2 {
            break;
        }
    }
    assert!(reached_wire, "squirrel should traverse elevated service-drop wire from pole: {:?}", b_wire.pos);
    assert!(b_wire.pos.y >= 17.2 && b_wire.pos.z >= 6.2, "squirrel should reach roof from pole via service-drop wire: {:?}", b_wire.pos);
}

#[test]
fn enterable_greenhouse_concealment_and_camera_detection() {
    let mut m = bare_map();
    m.yard_objects.push(YardObject { kind: YardKind::Greenhouse, outline: rect_poly(Vec2::new(20.0, 20.0), 2.0, 1.5), height_m: 2.3, source: Source::Generated, colour: None, surface: None });
    m.props.push(Prop { kind: PropKind::FallenLog, pos: Vec2::new(10.0, 30.0) });
    m.props.push(Prop { kind: PropKind::RockPile, pos: Vec2::new(15.0, 30.0) });
    m.props.push(Prop { kind: PropKind::Burrow, pos: Vec2::new(20.0, 30.0) });
    m.yard_objects.push(YardObject { kind: YardKind::Bramble, outline: rect_poly(Vec2::new(25.0, 30.0), 1.5, 1.5), height_m: 1.0, source: Source::Generated, colour: None, surface: None });
    m.props.push(Prop { kind: PropKind::Fixture(FixtureKind::Camera), pos: Vec2::new(35.0, 20.0) });
    m.fixture_details.push(sim::map::FixtureDetail { prop: (m.props.len() - 1) as u32, facing: Some(Vec2::new(0.0, 1.0)), ..Default::default() });

    let (gh_cen, gh_u, gh_len, _) = sim::map::yard_axes(&m.yard_objects[0].outline);
    let w = World3D::build(&m);
    let raccoon = adult_traits("raccoon");
    let start = gh_cen + gh_u * (gh_len * 0.5 + 1.1);
    let mut body = Body::new(&w, &raccoon, start).unwrap();
    for _ in 0..240 {
        step_body(&w, &raccoon, &mut body, &Intent { vel: -gh_u * raccoon.walk_ms, dir: -gh_u, ..Intent::default() }, 1.0 / 60.0).unwrap();
    }
    assert!(body.pos.xy().dist(gh_cen) < gh_len * 0.45, "raccoon should walk through open greenhouse door into interior: {:?} (cen={gh_cen:?}, u={gh_u:?})", body.pos);

    assert!(m.concealment_at(Vec2::new(10.0, 30.0), 0.2) >= 0.80);
    assert!(m.concealment_at(Vec2::new(15.0, 30.0), 0.2) >= 0.75);
    assert!(m.concealment_at(Vec2::new(20.0, 30.0), 0.2) >= 0.90);
    assert!(m.concealment_at(Vec2::new(25.0, 30.0), 0.3) >= 0.85);

    let plan = TownPlan { grid: sim::humans::WalkGrid::open(m.width, m.height), ..Default::default() };
    let mut play = Play::new(SimConfig { seed: 3, species: Species::Raccoon }, m, plan).unwrap();
    let pid = play.world().shared.player;
    let behind = Vec2::new(35.0, 13.0);
    play.world_mut_unlogged().shared.movers.place(pid, behind).unwrap();
    play.world_mut_unlogged().shared.bodies.get_mut(&pid).unwrap().pos = behind;
    play.step(&[Command::Move { x: 1000, y: 0, gait: Gait::Walk }]).unwrap();
    assert!(
        !play.world().modules.humans.events.iter().any(|(_, e)| matches!(e, PeopleEvent::CameraSpotted { animal, .. } if *animal == pid)),
        "camera should respect explicit FixtureDetail.facing and not spot behind it"
    );
    let in_view = Vec2::new(35.0, 27.0);
    play.world_mut_unlogged().shared.movers.place(pid, in_view).unwrap();
    play.world_mut_unlogged().shared.bodies.get_mut(&pid).unwrap().pos = in_view;
    play.step(&[Command::Move { x: 1000, y: 0, gait: Gait::Walk }]).unwrap();
    assert!(
        play.world().modules.humans.events.iter().any(|(_, e)| matches!(e, PeopleEvent::CameraSpotted { animal, .. } if *animal == pid)),
        "camera should spot unconcealed animal in front of its explicit facing"
    );
    assert!(play.world().modules.humans.vigilance > 0.0);
}

#[test]
fn living_streets_and_24h_sim_with_active_hunger_thirst_and_vehicles() {
    let mut a = area::Area::default();
    a.place.lat = 43.67;
    a.place.lon = -79.40;
    a.place.size_m = 120.0;
    a.streets.push(area::Street {
        name: Some("Main St".into()),
        kind: area::StreetKind::Road,
        class: Some(area::StreetClass::Collector),
        surface: Some(area::StreetSurface::Asphalt),
        width_m: Some(7.5),
        lanes: Some(2),
        oneway: Some(false),
        lit: Some(true),
        paved: true,
        line: vec![area::Vec2::new(0.0, 60.0), area::Vec2::new(120.0, 60.0)],
        aadt: Some(2400),
        ..Default::default()
    });
    a.transit.push(area::TransitLine {
        name: "Route 7".into(),
        mode: area::TransitMode::Bus,
        headway_min: Some(10.0),
        stops: vec![area::Vec2::new(25.0, 56.0), area::Vec2::new(95.0, 56.0)],
    });
    for (idx, (x, y, kind, storeys)) in [
        (20.0, 38.0, area::BuildingKind::House, 2.0),
        (45.0, 38.0, area::BuildingKind::House, 2.0),
        (72.0, 38.0, area::BuildingKind::Apartments, 3.0),
        (30.0, 78.0, area::BuildingKind::Shop, 2.0),
        (65.0, 78.0, area::BuildingKind::Restaurant, 2.0),
    ].into_iter().enumerate() {
        a.buildings.push(area::Building {
            id: format!("b{idx}"),
            kind,
            footprint: vec![
                area::Vec2::new(x - 6.0, y - 5.0),
                area::Vec2::new(x + 6.0, y - 5.0),
                area::Vec2::new(x + 6.0, y + 5.0),
                area::Vec2::new(x - 6.0, y + 5.0),
            ],
            storeys: Some(storeys),
            eaves_m: Some(storeys * 3.0),
            ..Default::default()
        });
    }
    a.ground.push(area::Ground {
        kind: area::GroundKind::Park,
        outline: vec![
            area::Vec2::new(88.0, 72.0),
            area::Vec2::new(114.0, 72.0),
            area::Vec2::new(114.0, 110.0),
            area::Vec2::new(88.0, 110.0),
        ],
        ..Default::default()
    });
    let mut map = mapgen::gamify_area(&a, 42).expect("gamify");
    let g = place::plan(&mut map, 43.67, -79.40, 0, &place::PlanSpec::life_at(7), 42).expect("plan");

    assert!(g.plan.residents.iter().any(|r| r.role == Role::Pedestrian), "expected pedestrians");
    assert!(g.plan.residents.iter().any(|r| r.role == Role::Staff), "expected shop staff");
    assert!(g.plan.residents.iter().any(|r| r.role == Role::Shopper), "expected shoppers");
    assert!(g.plan.traffic.iter().any(|f| f.vehicle == VehicleKind::Car), "expected passing cars");
    assert!(g.plan.traffic.iter().any(|f| f.vehicle == VehicleKind::Bus), "expected bus");
    assert!(g.plan.traffic.iter().any(|f| f.vehicle == VehicleKind::DeliveryVan), "expected delivery van");

    const { assert!(sim::DT <= 0.1) };
    let mut play = Play::new(SimConfig { seed: 42, species: Species::Raccoon }, map, g.plan).expect("play");
    let (mut saw_ped, mut saw_shopper, mut saw_staff) = (false, false, false);
    let (mut saw_car, mut saw_bus, mut saw_van) = (false, false, false);
    let (mut seeded_car, mut seeded_bus, mut seeded_van) = (false, false, false);
    let start_hunger = play.modules.survival.hunger;
    let start_thirst = play.modules.survival.thirst;

    for hour in 0..24u32 {
        let elapsed_s = hour * 3600;
        {
            let w = play.world_mut_unlogged();
            w.shared.clock = sim::clock::Clock::starting_at_hour((7 + hour) % 24);
            w.modules.humans.settle(&mut w.shared, elapsed_s);
        }
        if hour == 4 {
            let h = &play.world().modules.humans;
            for (c, f) in h.traffic.iter().zip(&h.plan.traffic) {
                if !c.away && c.speed > 0.1 {
                    match f.vehicle {
                        VehicleKind::Car => seeded_car = true,
                        VehicleKind::Bus => seeded_bus = true,
                        VehicleKind::DeliveryVan => seeded_van = true,
                        VehicleKind::Tram => {}
                    }
                }
            }
        }
        for _ in 0..300 {
            play.step(&[]).unwrap();
            let h = &play.world().modules.humans;
            for (c, f) in h.traffic.iter().zip(&h.plan.traffic) {
                if !c.away && c.speed > 0.1 {
                    match f.vehicle {
                        VehicleKind::Car => saw_car = true,
                        VehicleKind::Bus => saw_bus = true,
                        VehicleKind::DeliveryVan => saw_van = true,
                        VehicleKind::Tram => {}
                    }
                }
            }
            for hu in &h.humans {
                if hu.presence == sim::humans::Presence::Outside {
                    match h.plan.residents[hu.resident as usize].role {
                        Role::Pedestrian => saw_ped = true,
                        Role::Shopper => saw_shopper = true,
                        Role::Staff => saw_staff = true,
                        _ => {}
                    }
                }
            }
            if play.modules.survival.hunger > 0.8 {
                play.modules.survival.hunger = 0.3;
            }
            if play.modules.survival.thirst > 0.8 {
                play.modules.survival.thirst = 0.3;
            }
        }
    }
    assert!(play.modules.survival.hunger > start_hunger && play.modules.survival.thirst > start_thirst);
    assert!(seeded_car && seeded_bus && seeded_van, "expected mid-route seeded car/bus/van immediately on settle");
    assert!(saw_car && saw_bus && saw_van, "expected passing car/bus/van active over 24h");
    assert!(saw_ped, "expected Role::Pedestrian active outside over 24h");
    assert!(saw_shopper, "expected Role::Shopper active outside over 24h");
    assert!(saw_staff, "expected Role::Staff active outside over 24h");
}
