use area::{Area, Feature, FeatureKind, Fixture, FixtureKind, GroundKind, Known, Place, Vec2};
use sim::map::{Prop, PropKind, YardKind};

fn empty() -> Area {
    Area { schema: area::SCHEMA.into(), place: Place { lat: 52.0, lon: -1.0, size_m: 80.0, region: "uk_ireland".into(), country: Some("GB".into()), attribution: String::new() }, known: Known::default(), terrain: None, streets: Vec::new(), ground: Vec::new(), properties: Vec::new(), buildings: Vec::new(), barriers: Vec::new(), trees: Vec::new(), fixtures: Vec::new(), features: Vec::new(), businesses: Vec::new(), ..Default::default() }
}

fn square(a: f32, b: f32) -> Vec<Vec2> {
    vec![Vec2::new(a, a), Vec2::new(b, a), Vec2::new(b, b), Vec2::new(a, b)]
}

#[test]
fn empty_descriptor_still_produces_valid_map() {
    let m = crate::gamify_area(&empty(), 7).unwrap();
    assert!(m.buildings.is_empty());
    assert!(m.roads.is_empty());
    assert!(m.things.is_empty());
    assert!(m.props.is_empty());
    assert!(m.validate().is_ok());
}

#[test]
fn known_empty_canopy_is_distinct_from_unknown() {
    let mut a = empty();
    a.ground.push(area::Ground::new(GroundKind::Park, square(5.0, 75.0)));
    let unknown = crate::gamify_area(&a, 7).unwrap();
    assert!(!unknown.trees.is_empty());
    a.known.trees = true;
    let observed = crate::gamify_area(&a, 7).unwrap();
    assert!(observed.trees.is_empty());
}

#[test]
fn only_parks_with_room_get_a_bench() {
    let benches = |side: f32| {
        let mut a = empty();
        a.ground.push(area::Ground::new(GroundKind::Park, square(20.0, 20.0 + side)));
        crate::gamify_area(&a, 7).unwrap().props.iter().filter(|p| p.kind == PropKind::Bench).count()
    };
    assert_eq!((benches(10.0), benches(18.0), benches(50.0)), (0, 1, 2));
}

#[test]
fn standalone_observed_deck_keeps_shape_and_height() {
    let mut a = empty();
    a.features.push(Feature { kind: FeatureKind::Deck, outline: square(20.0, 30.0), height_m: Some(1.4), colour: Some([180, 120, 100]), surface: None });
    let m = crate::gamify_area(&a, 7).unwrap();
    let deck = m.yard_objects.iter().find(|o| o.kind == YardKind::Deck).unwrap();
    assert_eq!(deck.height_m, 1.4);
    assert_eq!(deck.colour, Some([180, 120, 100]));
    assert_eq!(deck.outline.len(), 4);
    assert!((sim::map::signed_area(&deck.outline).abs() - 100.0).abs() < 0.01);
}

#[test]
fn partial_fixture_observations_keep_inference_elsewhere() {
    let mut a = empty();
    a.fixtures.push(Fixture { height_m: Some(7.0), direction_deg: Some(90.0), ..Fixture::at(FixtureKind::StreetLight, Vec2::new(70.0, 70.0)) });
    let mut m = sim::map::test_map();
    m.props = vec![Prop { kind: PropKind::Streetlamp, pos: sim::map::Vec2::new(10.0, 10.0) }];
    m.trees.clear();
    crate::fixtures::add_observed(&mut m, &a);
    crate::fixtures::details(&mut m, &a);
    assert_eq!(m.props.len(), 2);
    assert_eq!(m.fixture_details[0].height_m, Some(7.0));
    a.known.fixtures.push(FixtureKind::StreetLight);
    crate::fixtures::add_observed(&mut m, &a);
    assert_eq!(m.props.len(), 1);
}

#[test]
fn duplicate_barriers_merge_metadata_and_record_conflicts() {
    let mut a = empty();
    let b = area::Barrier { kind: area::BarrierKind::Fence, line: vec![Vec2::new(10.0, 10.0), Vec2::new(20.0, 10.0)], height_m: Some(1.2), material: Some(area::BarrierMaterial::Wood), form: Some(area::BarrierForm::Picket), colour: Some([230, 230, 220]), base: Some(area::BarrierBase { height_m: 0.4, material: area::BarrierMaterial::Brick, colour: Some([120, 60, 30]) }) };
    a.barriers.push(b.clone());
    a.barriers.push(area::Barrier { height_m: Some(2.0), material: None, form: None, colour: None, ..b });
    let imported = crate::import::import(&a, false);
    assert_eq!(imported.firm.len(), 1);
    assert_eq!(imported.firm[0].height, 1.2);
    assert_eq!(imported.firm[0].form, Some(area::BarrierForm::Picket));
    assert_eq!(imported.firm[0].base, a.barriers[0].base);
    assert_eq!(imported.evidence.metadata_conflicts, 1);
}

fn nav_map() -> sim::map::MapData {
    sim::map::MapData { width: 40.0, height: 40.0, ..Default::default() }
}

fn rect(x: f32, y: f32, w: f32, h: f32) -> Vec<sim::map::Vec2> {
    vec![sim::map::Vec2::new(x, y), sim::map::Vec2::new(x + w, y), sim::map::Vec2::new(x + w, y + h), sim::map::Vec2::new(x, y + h)]
}

fn physically_walk(m: &sim::map::MapData, start: sim::map::Vec2, path: &[sim::map::Vec2]) {
    use sim::motion::{step_body, Body, Intent, Traits, World3D};
    let world = World3D::build(m);
    let traits = Traits { length_cm: 40.0, mass_kg: 75.0, girth_mult: 1.0, lean: 1.0, vigor: 1.0, squeeze_cm: 45.0, take_off_ms: 2.5, run_up_ms: 0.0, walk_ms: 1.3, run_ms: 3.0, abilities: vec![] };
    let mut body = Body::new(&world, &traits, start).unwrap();
    for target in path {
        for _ in 0..1000 {
            let p = body.pos.xy();
            let d = (target.x - p.x).hypot(target.y - p.y);
            if d < 0.08 { break; }
            let intent = Intent { vel: sim::map::Vec2::new((target.x - p.x) / d * traits.walk_ms, (target.y - p.y) / d * traits.walk_ms), ..Default::default() };
            step_body(&world, &traits, &mut body, &intent, 0.03).unwrap();
            assert!((body.pos.z - m.walking_height(body.pos.xy())).abs() < 0.025);
        }
        assert!((target.x - body.pos.x).hypot(target.y - body.pos.y) < 0.08, "stopped at {:?}, target {:?}", body.pos, target);
    }
}

#[test]
fn raised_deck_requires_real_steps_and_human_body_traverses_them() {
    use sim::map::{Source, Vec2, YardObject};
    let mut m = nav_map();
    m.yard_objects.push(YardObject { kind: YardKind::Deck, outline: rect(20.0, 20.0, 5.0, 5.0), height_m: 1.4, colour: None, surface: None, source: Source::Observed });
    m.build_index();
    let start = Vec2::new(22.5, 15.0);
    let end = Vec2::new(22.5, 22.5);
    let grid = crate::gamify::grids::base_grid(&m);
    assert!(grid.find_path(start, end, 40.0, 10_000).is_none());
    assert_eq!(crate::steps::add_steps(&mut m), 1);
    m.build_index();
    let grid = crate::gamify::grids::base_grid(&m);
    let path = grid.find_path(start, end, 40.0, 10_000).unwrap();
    let mut p = start;
    for q in &path { assert!(grid.clear_walk(p, *q)); p = *q; }
    physically_walk(&m, start, &path);
}

#[test]
fn bridges_use_absolute_datum_and_reject_impassable_measured_approaches() {
    use sim::map::{Area, AreaKind, Vec2, Way};
    for road in [false, true] {
        let mut m = nav_map();
        m.terrain = Some(area::Terrain { origin: area::Vec2::new(0.0, 0.0), spacing_m: 40.0, width: 2, height: 2, elevations_m: vec![Some(100.0); 4], reference_m: 100.0 });
        m.areas.push(Area::new(AreaKind::Water, rect(0.0, 15.0, 40.0, 10.0)));
        let mut bridge = Way::new(vec![Vec2::new(20.0, 10.0), Vec2::new(20.0, 30.0)], 3.0);
        bridge.bridge = true;
        bridge.deck_elevation_m = Some(100.8);
        bridge.foot_access = Some(area::FootAccess::Public);
        if road { m.roads.push(bridge); } else { m.paths.push(bridge); }
        m.build_index();
        let start = Vec2::new(20.0, 8.0);
        let end = Vec2::new(20.0, 32.0);
        let path = crate::gamify::grids::base_grid(&m).find_path(start, end, 40.0, 10_000).unwrap();
        assert!((m.walking_height(Vec2::new(20.0, 20.0)) - 0.8).abs() < 0.001);
        physically_walk(&m, start, &path);
        let way = if road { &mut m.roads[0] } else { &mut m.paths[0] };
        way.deck_elevation_m = Some(109.0);
        m.build_index();
        assert!(crate::gamify::grids::base_grid(&m).find_path(start, end, 40.0, 10_000).is_none());
    }
}

#[test]
fn closed_observed_gate_remains_closed_and_private_path_is_not_public() {
    use sim::map::{Area, AreaKind, Fence, Opening, OpeningKind, Source, Vec2, Way};
    let mut m = nav_map();
    let outline = rect(10.0, 10.0, 20.0, 20.0);
    m.areas.push(Area::new(AreaKind::Yard, outline.clone()));
    let mut ring = outline;
    ring.push(ring[0]);
    m.fences.push(Fence::new(ring, 1.8));
    m.roads.push(Way::new(vec![Vec2::new(0.0, 5.0), Vec2::new(40.0, 5.0)], 6.0));
    m.openings.push(Opening { source: Source::Observed, fence: 0, s0: 9.4, s1: 10.6, bottom_cm: 0.0, top_cm: 9.0, kind: OpeningKind::Gate });
    m.build_index();
    assert!(!crate::access::Access::build(&m).reachable(Vec2::new(20.0, 20.0)));
    assert_eq!(crate::access::connect_yards(&mut m), 0);
    assert_eq!(m.openings[0].top_cm, 9.0);
    m.openings[0].source = Source::Generated;
    assert_eq!(crate::access::connect_yards(&mut m), 1);
    assert!(crate::access::Access::build(&m).reachable(Vec2::new(20.0, 20.0)));
    m.roads.clear(); m.fences.clear(); m.openings.clear();
    let mut path = Way::new(vec![Vec2::new(20.0, 0.0), Vec2::new(20.0, 40.0)], 2.0);
    path.foot_access = Some(area::FootAccess::Private);
    m.paths.push(path);
    m.build_index();
    assert!(!crate::access::Access::build(&m).reachable(Vec2::new(20.0, 20.0)));
}

#[test]
fn canonical_windows_fit_levels_skip_party_wall_and_survive_narrow_front() {
    use sim::map::{Building, BuildingKind};
    let mut m = nav_map();
    m.country = "GB".into(); m.region = "uk_ireland".into();
    for x in [10.0, 15.5] {
        let mut b = Building::new(BuildingKind::Terrace, rect(x, 10.0, 5.5, 10.0), 7.0);
        b.entrance = Some(0);
        m.buildings.push(b);
    }
    crate::interior::add_interiors(&mut m, 7);
    assert_eq!(m.interiors.len(), 2);
    for it in &m.interiors {
        let ground = it.levels.iter().position(|l| l.kind == sim::map::LevelKind::Storey).unwrap();
        assert!(it.windows.iter().any(|w| w.level as usize == ground && (w.a.y - 10.0).abs() < 0.01 && (w.b.y - 10.0).abs() < 0.01));
        for w in &it.windows {
            assert!(!((w.a.x - 15.5).abs() < 0.01 && (w.b.x - 15.5).abs() < 0.01));
            let level = it.levels[w.level as usize];
            assert!(w.sill_z >= level.floor_z && w.top_z <= level.ceiling_z + 0.001);
        }
    }
}

#[test]
fn elevated_house_keeps_doors_and_furnishings_preserve_section_routes() {
    use sim::map::{Area, AreaKind, Building, BuildingKind, Lot, Source, Vec2, Way, YardObject};
    let mut m = nav_map();
    m.region = "uk_ireland".into(); m.country = "GB".into();
    m.terrain = Some(area::Terrain { origin: area::Vec2::new(0.0, 0.0), spacing_m: 40.0, width: 2, height: 2, elevations_m: vec![Some(110.0); 4], reference_m: 100.0 });
    let mut b = Building::new(BuildingKind::House, rect(12.0, 12.0, 9.0, 9.0), 7.0);
    b.entrance = Some(0);
    m.buildings.push(b);
    let outline = rect(6.0, 8.0, 27.0, 30.0);
    m.lots.push(Lot { outline: outline.clone(), residential: true, storeys: 2.0, year_built: 1930 });
    m.areas.push(Area::new(AreaKind::Yard, outline));
    m.roads.push(Way::new(vec![Vec2::new(0.0, 5.0), Vec2::new(40.0, 5.0)], 6.0));
    for (kind, outline) in [(YardKind::Patio, rect(12.0, 23.0, 10.0, 7.0)), (YardKind::RaisedBed, rect(27.0, 25.0, 2.0, 8.0))] {
        m.yard_objects.push(YardObject { kind, outline, height_m: kind.default_height_m(), colour: None, surface: None, source: Source::Observed });
    }
    crate::interior::add_interiors(&mut m, 7);
    m.place_on_terrain(); m.build_index();
    let homes = crate::gamify::homes::homes(&m, &crate::gamify::grids::base_grid(&m), 1);
    assert_eq!(homes.len(), 1);
    assert!((m.buildings[0].base_m - 10.0).abs() < 0.05);
    crate::furnishing::furnish(&mut m, 7, 1);
    assert!(m.things.len() >= 2);
    let usage = crate::furnishing::usage(&m, 1);
    assert!(usage.iter().any(|u| u.kind.starts_with("Patio") && u.baseline));
    assert!(usage.iter().any(|u| u.kind.starts_with("RaisedBed") && u.baseline));
    assert!(usage.iter().all(|u| !u.baseline || u.reachable));
}

#[test]
fn cached_walking_surfaces_follow_terrain_deck_and_entry_changes() {
    use sim::map::{Building, BuildingKind, Source, Vec2, YardObject};
    let mut m = nav_map();
    let p = Vec2::new(22.5, 22.5);
    m.yard_objects.push(YardObject { kind: YardKind::Deck, outline: rect(20.0, 20.0, 5.0, 5.0), height_m: 0.1, colour: None, surface: None, source: Source::Observed });
    assert!((crate::gamify::grids::base_grid(&m).height_at(p) - 0.1).abs() < 0.001);
    m.yard_objects[0].height_m = 1.4;
    assert!((crate::gamify::grids::base_grid(&m).height_at(p) - 1.4).abs() < 0.001);
    m.terrain = Some(area::Terrain { origin: area::Vec2::new(0.0, 0.0), spacing_m: 40.0, width: 2, height: 2, elevations_m: vec![Some(103.0); 4], reference_m: 100.0 });
    assert!((crate::gamify::grids::base_grid(&m).height_at(p) - 4.4).abs() < 0.001);
    let mut b = Building::new(BuildingKind::House, rect(10.0, 10.0, 6.0, 6.0), 7.0);
    b.base_m = 3.0; b.entrance = Some(0);
    let at = sim::map::door_of(&b, &[]).unwrap().step_centre();
    m.buildings.push(b);
    assert!((crate::gamify::grids::base_grid(&m).height_at(at) - 3.14).abs() < 0.001);
    m.buildings[0].base_m = 3.2;
    assert!((crate::gamify::grids::base_grid(&m).height_at(at) - 3.34).abs() < 0.001);
}

#[test]
fn unknown_residential_building_function_is_inferred_without_changing_observations() {
    let mut a = empty();
    let make = |id: &str, kind, x, y, w, h| area::Building {
        id: id.into(), kind, footprint: rect(x, y, w, h).into_iter().map(|p| area::Vec2::new(p.x, p.y)).collect(), ground_elevation_m: None,
        eaves_m: Some(6.0), ridge_m: Some(8.0), storeys: Some(2.0), roof: area::Roof { shape: Some(area::RoofShape::Gable), ..Default::default() },
        wall: None, wall_colour: None, roof_faces: Vec::new(), year_built: None, ..Default::default()
    };
    a.buildings = vec![make("unknown", area::BuildingKind::Other, 15.0, 30.0, 30.0, 8.0), make("h1", area::BuildingKind::House, 5.0, 10.0, 8.0, 10.0), make("h2", area::BuildingKind::House, 25.0, 10.0, 8.0, 10.0), make("h3", area::BuildingKind::House, 45.0, 10.0, 8.0, 10.0), make("shop", area::BuildingKind::Shop, 55.0, 30.0, 10.0, 10.0)];
    let m = crate::import::import(&a, false).map;
    assert_eq!(a.buildings[0].kind, area::BuildingKind::Other);
    assert_eq!(m.buildings[0].kind, sim::map::BuildingKind::Other);
    a.buildings.pop();
    let m = crate::import::import(&a, false).map;
    assert_eq!(m.buildings[0].kind, sim::map::BuildingKind::Terrace);
    assert_eq!(m.buildings[0].kind_source, sim::map::Source::Generated);
    assert_eq!(m.buildings[1].kind_source, sim::map::Source::Observed);
    assert_eq!(m.buildings[0].footprint, rect(15.0, 30.0, 30.0, 8.0));
    a.buildings[1].eaves_m = None;
    a.buildings[1].ridge_m = Some(7.4);
    let m = crate::import::import(&a, false).map;
    assert!((sim::map::pitched_roof(&m.buildings[1]).unwrap().ridge - 7.4).abs() < 0.001);
    a.buildings[1].eaves_m = Some(6.0);
    a.buildings[1].ridge_m = Some(8.0);
    a.buildings[1].storeys = Some(2.5);
    let mut m = crate::import::import(&a, false).map;
    crate::interior::add_interiors(&mut m, 7);
    let it = m.interiors.iter().find(|i| i.building == 1).unwrap();
    assert_eq!(m.buildings[1].storeys, 2.5);
    assert_eq!(m.buildings[1].storey_count(), 2);
    assert_eq!(it.levels.iter().filter(|l| l.kind == sim::map::LevelKind::Storey).count(), 2);
    assert_eq!(it.levels.iter().filter(|l| l.kind == sim::map::LevelKind::Attic).count(), 1);
    for w in &it.windows { assert!(w.top_z <= it.levels[w.level as usize].ceiling_z + 0.001); }
}

#[test]
fn houses_get_whole_reachable_fitted_homes() {
    let mut a = empty();
    let make = |id: &str, storeys: f32, x, y, w, h| area::Building {
        id: id.into(), kind: area::BuildingKind::House, footprint: rect(x, y, w, h).into_iter().map(|p| area::Vec2::new(p.x, p.y)).collect(), ground_elevation_m: None,
        eaves_m: Some(storeys * 3.0), ridge_m: Some(storeys * 3.0 + 2.0), storeys: Some(storeys), roof: area::Roof { shape: Some(area::RoofShape::Gable), ..Default::default() },
        wall: None, wall_colour: None, roof_faces: Vec::new(), year_built: None, ..Default::default()
    };
    a.buildings = vec![make("two", 2.0, 5.0, 10.0, 9.0, 11.0), make("one", 1.0, 25.0, 10.0, 13.0, 9.0), make("narrow", 2.0, 45.0, 10.0, 5.0, 12.0), make("wide", 2.0, 55.0, 10.0, 16.0, 10.0)];
    let mut m = crate::import::import(&a, false).map;
    crate::interior::add_interiors(&mut m, 7);
    let mut checks = Vec::new();
    crate::audit::interiors::interiors(&m, &mut checks);
    for c in &checks {
        assert!(c.pass, "{}: {}", c.name, c.value);
    }
    assert!(checks.iter().any(|c| c.value.contains("(4/4)")), "the four houses were not all audited: {:?}", checks.iter().map(|c| &c.value).collect::<Vec<_>>());
}

#[test]
fn unknown_width_uses_local_public_peers_without_widening_private_paths() {
    let mut a = empty();
    let path = area::Street { kind: area::StreetKind::Path, line: vec![Vec2::new(5.0, 5.0), Vec2::new(5.0, 75.0)], width_m: None, verge_m: None, sidewalk_m: None, sidewalk_sides: area::Sides::Both, lit: None, paved: true, bridge: false, deck_elevation_m: None, foot_access: Some(area::FootAccess::Public), name: None, surface: None, oneway: None, lanes: None, center_marking: None, cycle_lane_sides: None, parking_left: None, parking_right: None, ..Default::default() };
    a.streets.push(path.clone());
    a.streets.push(area::Street { foot_access: Some(area::FootAccess::Private), ..path.clone() });
    for (i, width) in [3.0, 3.2, 3.4].into_iter().enumerate() { a.streets.push(area::Street { width_m: Some(width), line: vec![Vec2::new(15.0 + i as f32 * 10.0, 5.0), Vec2::new(15.0 + i as f32 * 10.0, 75.0)], ..path.clone() }); }
    let m = crate::import::import(&a, false).map;
    assert_eq!(m.paths[0].width, 3.2);
    assert_eq!(m.paths[1].width, 1.5);
    assert_eq!(m.paths[2].width, 3.0);
    assert_eq!(a.streets[0].width_m, None);
}

#[test]
fn exact_tree_duplicates_fuse_complementary_observations() {
    let mut a = empty();
    a.known.trees = true;
    let t = area::Tree { crown_radius_m: Some(3.0), leaf_type: Some(area::LeafType::Broadleaved), ..area::Tree::at(Vec2::new(20.0, 20.0)) };
    a.trees = vec![t.clone(), area::Tree { height_m: Some(9.0), crown_radius_m: None, leaf_type: None, leaf_cycle: Some(area::LeafCycle::Deciduous), genus: Some(area::TreeGenus::Acer), ..t }];
    let m = crate::gamify_area(&a, 7).unwrap();
    assert_eq!(m.trees.len(), 1);
    assert_eq!(m.trees[0].height_m, 9.0);
    assert_eq!(m.trees[0].crown_radius_m, 3.0);
    assert_eq!(m.trees[0].leaf_cycle, Some(area::LeafCycle::Deciduous));
    assert_eq!(m.trees[0].leaf_type, Some(area::LeafType::Broadleaved));
}

#[test]
fn mapped_bridge_connects_walk_grid_without_erasing_water() {
    let mut m = sim::map::test_map();
    m.buildings.clear();
    m.props.clear();
    m.fences.clear();
    m.openings.clear();
    m.yard_objects.clear();
    m.areas = vec![sim::map::Area::new(sim::map::AreaKind::Water, vec![sim::map::Vec2::new(5.0, 35.0), sim::map::Vec2::new(60.0, 35.0), sim::map::Vec2::new(60.0, 45.0), sim::map::Vec2::new(5.0, 45.0)])];
    let mut bridge = sim::map::Way::new(vec![sim::map::Vec2::new(20.0, 30.0), sim::map::Vec2::new(20.0, 50.0)], 2.0);
    bridge.deck_elevation_m = Some(0.8);
    m.paths = vec![bridge];
    m.build_index();
    let grid = crate::gamify::grids::base_grid(&m);
    assert!(grid.walkable(sim::map::Vec2::new(20.0, 40.0)));
    assert!(!grid.walkable(sim::map::Vec2::new(10.0, 40.0)));
    assert!(crate::access::Access::build(&m).walkable(sim::map::Vec2::new(20.0, 40.0)));
    assert_eq!(m.areas.len(), 1);
}

#[test]
fn park_fence_defaults_open_metal_and_driveway_opens_crossing_hedge() {
    let mut a = empty();
    a.ground.push(area::Ground::new(area::GroundKind::Park, vec![Vec2::new(5.0, 5.0), Vec2::new(55.0, 5.0), Vec2::new(55.0, 55.0), Vec2::new(5.0, 55.0)]));
    a.barriers.push(area::Barrier { kind: area::BarrierKind::Fence, line: vec![Vec2::new(50.0, 10.0), Vec2::new(50.0, 45.0)], height_m: None, material: None, form: None, colour: None, base: None });
    let fence = crate::import::import(&a, false).firm.remove(0);
    assert_eq!(fence.material, sim::map::FenceMaterial::Metal);
    assert!((fence.height - 1.1).abs() < 0.01);
    let mut m2 = sim::map::test_map();
    m2.fences = vec![sim::map::Fence::of(vec![sim::map::Vec2::new(10.0, 20.0), sim::map::Vec2::new(30.0, 20.0)], 1.4, sim::map::FenceMaterial::Hedge)];
    m2.yard_objects = vec![sim::map::YardObject { colour: None, surface: None, kind: sim::map::YardKind::Driveway, outline: vec![sim::map::Vec2::new(18.0, 15.0), sim::map::Vec2::new(22.0, 15.0), sim::map::Vec2::new(22.0, 25.0), sim::map::Vec2::new(18.0, 25.0)], height_m: 0.0, source: sim::map::Source::Observed }];
    assert!(crate::fill::open_driveways(&mut m2) > 0);
    assert!(m2.fences.iter().all(|f| f.points.windows(2).all(|w| sim::map::dist_seg(sim::map::Vec2::new(20.0, 20.0), w[0], w[1]) > 1.0)));
}

#[test]
fn short_street_tree_branches_below_its_top() {
    let mut a = empty();
    a.streets.push(area::Street { kind: area::StreetKind::Road, line: vec![Vec2::new(5.0, 40.0), Vec2::new(75.0, 40.0)], width_m: Some(8.0), verge_m: None, sidewalk_m: None, sidewalk_sides: area::Sides::Both, lit: None, paved: true, bridge: false, deck_elevation_m: None, foot_access: None, name: None, surface: None, oneway: None, lanes: None, center_marking: None, cycle_lane_sides: None, parking_left: None, parking_right: None, ..Default::default() });
    a.trees.push(area::Tree { crown_radius_m: Some(1.0), height_m: Some(2.0), ..area::Tree::at(Vec2::new(30.0, 46.0)) });
    let m = crate::gamify_area(&a, 7).unwrap();
    assert!(m.trees.iter().all(|t| t.lowest_branch_m < t.height_m));
}

#[test]
fn attached_row_shares_wall_colour_and_roof() {
    let mut a = empty();
    let house = |i: usize| area::Building {
        id: format!("h{i}"), kind: area::BuildingKind::House, footprint: rect(10.0 + i as f32 * 6.0, 20.0, 6.0, 9.0).into_iter().map(|p| Vec2::new(p.x, p.y)).collect(), ground_elevation_m: None,
        eaves_m: Some(6.0), ridge_m: Some(8.5), storeys: Some(2.0), roof: area::Roof { shape: Some(area::RoofShape::Gable), ..Default::default() },
        wall: None, wall_colour: None, roof_faces: Vec::new(), year_built: None, ..Default::default()
    };
    a.buildings = (0..6).map(house).collect();
    let m = crate::import::import(&a, false).map;
    let first = &m.buildings[0];
    assert!(m.buildings.iter().all(|b| b.wall == first.wall && b.wall_colour == first.wall_colour && b.roof.material == first.roof.material && b.wall_source == sim::map::Source::Generated));
}

#[test]
fn area_describer_fields_carry_through_import_and_gamify() {
    let mut a = empty();
    a.buildings.push(area::Building {
        id: "b1".into(), kind: area::BuildingKind::House, footprint: rect(10.0, 10.0, 10.0, 8.0).into_iter().map(|p| Vec2::new(p.x, p.y)).collect(),
        eaves_m: Some(6.0), ridge_m: Some(8.5), storeys: Some(2.0), style: Some(area::HouseStyle::Cape), basement: Some(true),
        roof: area::Roof { shape: Some(area::RoofShape::Gable), ..Default::default() }, ..Default::default()
    });
    a.buildings.push(area::Building {
        id: "b2".into(), kind: area::BuildingKind::House, footprint: rect(28.0, 10.0, 10.0, 8.0).into_iter().map(|p| Vec2::new(p.x, p.y)).collect(),
        eaves_m: Some(6.0), ridge_m: Some(8.5), storeys: Some(2.0), style: Some(area::HouseStyle::Ranch), basement: Some(false),
        roof: area::Roof { shape: Some(area::RoofShape::Gable), ..Default::default() }, ..Default::default()
    });
    a.ground.push(area::Ground::new(area::GroundKind::Wetland, vec![Vec2::new(50.0, 50.0), Vec2::new(66.0, 50.0), Vec2::new(66.0, 66.0), Vec2::new(50.0, 66.0)]));
    a.features.push(area::Feature { kind: area::FeatureKind::Driveway, outline: vec![Vec2::new(10.0, 18.0), Vec2::new(14.0, 18.0), Vec2::new(14.0, 31.5), Vec2::new(10.0, 31.5)], height_m: None, colour: None, surface: Some(area::StreetSurface::Gravel) });
    a.streets.push(area::Street { kind: area::StreetKind::Road, line: vec![Vec2::new(5.0, 35.0), Vec2::new(75.0, 35.0)], width_m: Some(8.0), sidewalk_m: Some(0.0), sidewalk_modelled: true, sidewalk_surface: Some(area::StreetSurface::PavingStones), paved: true, ..Default::default() });
    a.barriers.push(area::Barrier { kind: area::BarrierKind::Wall, line: vec![Vec2::new(10.0, 48.0), Vec2::new(30.0, 48.0)], height_m: Some(1.6), material: None, form: None, colour: None, base: None });
    let m = crate::gamify_area(&a, 7).unwrap();
    let b1 = m.buildings.iter().position(|b| b.style == Some(area::HouseStyle::Cape)).unwrap();
    let b2 = m.buildings.iter().position(|b| b.style == Some(area::HouseStyle::Ranch)).unwrap();
    assert_eq!(m.buildings[b1].basement, Some(true));
    assert_eq!(m.buildings[b2].basement, Some(false));
    let i1 = m.interiors.iter().find(|i| i.building == b1 as u32).unwrap();
    let i2 = m.interiors.iter().find(|i| i.building == b2 as u32).unwrap();
    assert!(i1.levels.iter().any(|l| l.kind == sim::map::LevelKind::Basement));
    assert!(i2.levels.iter().all(|l| l.kind != sim::map::LevelKind::Basement));
    assert!(m.areas.iter().any(|ar| ar.kind == sim::map::AreaKind::Wetland));
    assert!(crate::gamify::grids::base_grid(&m).cover_at(sim::map::Vec2::new(58.0, 58.0)) > 0.5);
    assert!(m.yard_objects.iter().any(|y| y.kind == sim::map::YardKind::Driveway && y.surface == Some(area::StreetSurface::Gravel)));
    assert!(m.roads.iter().any(|r| r.sidewalk_modelled && !r.walked() && r.sidewalk_surface == Some(area::StreetSurface::PavingStones)));
    assert!(m.fences.iter().any(|f| matches!(f.material, sim::map::FenceMaterial::Stone | sim::map::FenceMaterial::Brick)));
}

#[test]
fn boundary_features_and_ragged_shapes_stay_valid() {
    let mut a = empty();
    a.features.push(area::Feature {
        kind: area::FeatureKind::Pool,
        outline: vec![Vec2::new(0.0, 0.0), Vec2::new(4.0, 0.0), Vec2::new(4.0, 2.0), Vec2::new(2.0, 2.0), Vec2::new(2.0, 4.0), Vec2::new(0.0, 4.0)],
        height_m: Some(-1.0),
        colour: None,
        surface: None,
    });
    a.features.push(area::Feature {
        kind: area::FeatureKind::Deck,
        outline: vec![Vec2::new(1.0, 1.0), Vec2::new(2.0, 1.0)],
        height_m: None,
        colour: None,
        surface: None,
    });
    a.ground.push(area::Ground::new(area::GroundKind::Paved, vec![Vec2::new(0.0, 0.0), Vec2::new(20.0, 0.0), Vec2::new(20.0, 20.0), Vec2::new(0.0, 20.0)]));
    let m = crate::gamify_area(&a, 1).unwrap();
    assert!(m.validate().is_ok());
}

#[test]
fn sanitize_yard_objects_drops_out_of_bounds_generated_and_clamps_observed() {
    let mut m = sim::map::test_map();
    let before = m.yard_objects.len();
    m.yard_objects.push(sim::map::YardObject {
        kind: sim::map::YardKind::Patio,
        outline: vec![
            sim::map::Vec2::new(-0.5, 10.0),
            sim::map::Vec2::new(2.0, 10.0),
            sim::map::Vec2::new(2.0, 12.0),
            sim::map::Vec2::new(-0.5, 12.0),
        ],
        height_m: 0.05,
        colour: None,
        surface: None,
        source: sim::map::Source::Generated,
    });
    m.yard_objects.push(sim::map::YardObject {
        kind: sim::map::YardKind::Deck,
        outline: vec![
            sim::map::Vec2::new(-0.2, 20.0),
            sim::map::Vec2::new(3.0, 20.0),
            sim::map::Vec2::new(3.0, 23.0),
            sim::map::Vec2::new(-0.2, 23.0),
        ],
        height_m: 0.5,
        colour: None,
        surface: None,
        source: sim::map::Source::Observed,
    });
    crate::placing::sanitize_yard_objects(&mut m);
    assert_eq!(m.yard_objects.len(), before + 1);
    assert!(m.validate().is_ok());
}

#[test]
fn modelled_building_priors_preserve_material_coherence_and_generated_source() {
    let mut a = empty();
    let walls = [area::Wall::Brick, area::Wall::Wood, area::Wall::Plaster, area::Wall::Stone, area::Wall::Brick, area::Wall::Wood];
    for i in 0..6 {
        a.buildings.push(area::Building {
            id: format!("h{i}"),
            kind: area::BuildingKind::House,
            footprint: rect(10.0 + i as f32 * 6.0, 20.0, 6.0, 9.0).into_iter().map(|p| Vec2::new(p.x, p.y)).collect(),
            modelled: area::BuildingModelled {
                eaves_m: Some(6.0),
                ridge_m: Some(8.5),
                storeys: Some(2.0),
                roof_shape: Some(area::RoofShape::Gable),
                roof_material: Some(area::RoofMaterial::Shingle),
                wall: Some(walls[i]),
                style: None,
            },
            ..Default::default()
        });
    }
    let m = crate::import::import(&a, false).map;
    let first = &m.buildings[0];
    assert!(m.buildings.iter().all(|b| b.wall == first.wall && b.roof.material == first.roof.material && b.wall_source == sim::map::Source::Generated && b.roof.source == sim::map::Source::Generated));
    assert!((first.height - 6.0).abs() < 0.01 && (first.roof.rise_m - 2.5).abs() < 0.01);
}

#[test]
fn modelled_yard_ground_does_not_collide_with_parametric_streets() {
    let mut a = empty();
    a.streets.push(area::Street { kind: area::StreetKind::Road, line: vec![Vec2::new(5.0, 40.0), Vec2::new(75.0, 40.0)], width_m: Some(8.0), paved: true, ..Default::default() });
    let mut road_ml = area::Ground::new(area::GroundKind::Carriageway, vec![Vec2::new(5.0, 35.0), Vec2::new(75.0, 35.0), Vec2::new(75.0, 45.0), Vec2::new(5.0, 45.0)]);
    road_ml.modelled = true;
    let mut walk_ml = area::Ground::new(area::GroundKind::Footway, vec![Vec2::new(5.0, 45.0), Vec2::new(75.0, 45.0), Vec2::new(75.0, 47.0), Vec2::new(5.0, 47.0)]);
    walk_ml.modelled = true;
    a.ground.push(road_ml);
    a.ground.push(walk_ml);
    let m = crate::import::import(&a, false).map;
    assert!(m.roads[0].drawn);
    assert!(!m.areas.iter().any(|ar| ar.kind.street()));
}

#[test]
fn bare_earth_raster_elevation_does_not_suppress_wood_trees() {
    let mut a = empty();
    a.known.elevation = Some(area::Elevation::Raster);
    a.ground.push(area::Ground::new(area::GroundKind::Wood, vec![Vec2::new(10.0, 10.0), Vec2::new(60.0, 10.0), Vec2::new(60.0, 60.0), Vec2::new(10.0, 60.0)]));
    let m_raster = crate::gamify_area(&a, 7).unwrap();
    assert!(m_raster.props.iter().any(|p| p.kind == sim::map::PropKind::Tree));
    a.known.elevation = Some(area::Elevation::Cloud);
    let m_cloud = crate::gamify_area(&a, 7).unwrap();
    assert!(!m_cloud.props.iter().any(|p| p.kind == sim::map::PropKind::Tree));
}

#[test]
fn modelled_street_width_yields_to_observed_named_peer() {
    let mut a = empty();
    a.streets.push(area::Street { kind: area::StreetKind::Road, line: vec![Vec2::new(5.0, 40.0), Vec2::new(40.0, 40.0)], width_m: Some(6.0), width_modelled: false, name: Some("Oak St".into()), paved: true, ..Default::default() });
    a.streets.push(area::Street { kind: area::StreetKind::Road, line: vec![Vec2::new(45.0, 40.0), Vec2::new(75.0, 40.0)], width_m: Some(11.0), width_modelled: true, name: Some("Oak St".into()), paved: true, ..Default::default() });
    let m = crate::import::import(&a, false).map;
    assert!(m.roads.iter().all(|w| (w.width - 6.0).abs() < 0.01), "{:?}", m.roads.iter().map(|w| w.width).collect::<Vec<_>>());
}

#[test]
fn joining_unmeasured_and_modelled_street_keeps_width_modelled() {
    let mut a = empty();
    a.streets.push(area::Street { kind: area::StreetKind::Road, line: vec![Vec2::new(5.0, 20.0), Vec2::new(35.0, 20.0)], width_m: Some(6.0), width_modelled: false, name: Some("Elm St".into()), paved: true, ..Default::default() });
    a.streets.push(area::Street { kind: area::StreetKind::Road, line: vec![Vec2::new(5.0, 60.0), Vec2::new(40.0, 60.0)], width_m: None, width_modelled: false, name: Some("Elm St".into()), paved: true, ..Default::default() });
    a.streets.push(area::Street { kind: area::StreetKind::Road, line: vec![Vec2::new(40.0, 60.0), Vec2::new(75.0, 60.0)], width_m: Some(11.0), width_modelled: true, name: Some("Elm St".into()), paved: true, ..Default::default() });
    let m = crate::import::import(&a, false).map;
    assert_eq!(m.roads.len(), 2);
    let joined = m.roads.iter().find(|w| w.points.len() >= 3).unwrap();
    assert!(joined.width_modelled);
    assert!((joined.width - 6.0).abs() < 0.01, "got {}", joined.width);
}

#[test]
fn open_datasets_drive_demographics_climate_ecology_traffic_and_civic() {
    let mut a = empty();
    a.place.size_m = 120.0;
    a.streets.push(area::Street {
        kind: area::StreetKind::Road,
        class: Some(area::StreetClass::Arterial),
        line: vec![Vec2::new(2.0, 60.0), Vec2::new(118.0, 60.0)],
        width_m: Some(9.0),
        paved: true,
        aadt: Some(14_000),
        ..Default::default()
    });
    a.buildings.push(area::Building {
        id: "b0".into(),
        kind: area::BuildingKind::House,
        footprint: vec![Vec2::new(28.0, 26.0), Vec2::new(40.0, 26.0), Vec2::new(40.0, 38.0), Vec2::new(28.0, 38.0)],
        eaves_m: Some(6.0),
        storeys: Some(2.0),
        ..Default::default()
    });
    a.demographics = Some(area::Demographics {
        source: "Test Local Census".into(),
        size: Some([0.60, 0.25, 0.08, 0.05, 0.02]),
        mean_size: 1.64,
        children: Some(0.12),
        senior: Some(0.22),
        no_car: Some(0.72),
        second_car: Some(0.08),
        owner_share: Some(0.45),
        median_year_built: Some(1978),
        single_family_share: Some(0.30),
        modelled: false,
    });
    a.climate = Some(area::Climate {
        source: "NASA POWER".into(),
        mean_temp_c: 21.0,
        min_temp_c: 2.0,
        max_temp_c: 41.0,
        precip_mm_yr: 220.0,
        humidity_pct: 32.0,
        frost_months: 1,
        arid: true,
    });
    a.ecology = Some(area::Ecology {
        source: "GBIF".into(),
        palm_share: 0.35,
        evergreen_share: Some(0.65),
        tree_genera: vec![(area::TreeGenus::Pinus, 1.0)],
        wildlife: vec![("european_hedgehog".into(), 50)],
        modelled: false,
    });
    a.transit.push(area::TransitLine {
        name: "6".into(),
        mode: area::TransitMode::Bus,
        headway_min: Some(10.0),
        stops: vec![Vec2::new(40.0, 55.0), Vec2::new(80.0, 55.0)],
    });
    a.civic = Some(area::Civic { source: "Open Waste".into(), waste_day: Some(3) });
    let mut m = crate::gamify_area(&a, 11).unwrap();
    assert!(m.is_arid());
    assert_eq!(m.roads[0].aadt, Some(14_000));
    assert_eq!(m.civic.as_ref().and_then(|c| c.waste_day), Some(3));
    let c = crate::gamify::census::from_demographics(a.place.lat, a.place.lon, m.demographics.as_ref());
    assert_eq!(c.source, "Test Local Census");
    assert!((c.no_car - 0.72).abs() < 1e-4);
    let g = crate::gamify::gamify(
        &mut m,
        1,
        &crate::gamify::Options {
            lat: a.place.lat,
            lon: a.place.lon,
            when: crate::gamify::When { year: 2025, month: 6, day: 10, hour: 9, minute: 0 },
            residents: 1,
            seed: 11,
            stage: crate::gamify::Stage::Life,
            days: 1,
        },
    )
    .unwrap();
    assert!(g.plan.traffic.iter().any(|f| f.vehicle == sim::humans::VehicleKind::Car));
    assert!(g.plan.traffic.iter().any(|f| f.vehicle == sim::humans::VehicleKind::Bus && (f.headway_s - 600.0).abs() < 1.0));
    let mut world = sim::World::new(11, sim::species::Species::Raccoon, &m, sim::clock::Clock::starting_at_hour(9)).unwrap();
    let mut state = sim::humans::HumansState::populate(&m, g.plan, &mut world.shared);
    assert!(!state.traffic.is_empty());
    let mut moved = false;
    for _ in 0..1200 {
        world.shared.clock.advance();
        sim::humans::step_humans(&mut state, &mut world.shared, &m);
        if state.traffic.iter().any(|c| !c.away && c.speed > 0.5) {
            moved = true;
            break;
        }
    }
    assert!(moved, "expected AADT/GTFS traffic vehicle to spawn and advance along road");
}

#[test]
fn unified_templates_garages_and_complex_footprints_pass_full_interior_audit() {
    let mut a = empty();
    a.place.size_m = 180.0;
    a.place.region = "na_east".into();
    a.place.country = Some("US".into());
    a.streets.push(area::Street {
        kind: area::StreetKind::Road,
        line: vec![Vec2::new(5.0, 20.0), Vec2::new(175.0, 20.0)],
        width_m: Some(8.0),
        paved: true,
        ..Default::default()
    });
    a.streets.push(area::Street {
        kind: area::StreetKind::Road,
        line: vec![Vec2::new(5.0, 100.0), Vec2::new(175.0, 100.0)],
        width_m: Some(8.0),
        paved: true,
        ..Default::default()
    });
    let mk_house = |id: &str, fp: Vec<Vec2>, storeys: f32, basement: Option<bool>| area::Building {
        id: id.into(),
        kind: area::BuildingKind::House,
        footprint: fp,
        eaves_m: Some(storeys * 3.0),
        ridge_m: Some(storeys * 3.0 + 2.2),
        storeys: Some(storeys),
        basement,
        roof: area::Roof { shape: Some(area::RoofShape::Gable), ..Default::default() },
        ..Default::default()
    };
    let mut attached = mk_house("attached", rect(12.0, 32.0, 14.0, 10.0), 2.0, Some(true));
    attached.garage = Some(area::GarageRecord { attached: Some(true), cars: 2 });
    a.buildings.push(attached);
    a.features.push(area::Feature { kind: area::FeatureKind::Driveway, outline: rect(20.0, 24.0, 5.5, 8.2), height_m: None, colour: None, surface: None });

    let l_shape = vec![
        Vec2::new(36.0, 32.0), Vec2::new(50.0, 32.0), Vec2::new(50.0, 40.0),
        Vec2::new(44.0, 40.0), Vec2::new(44.0, 46.0), Vec2::new(36.0, 46.0),
    ];
    let mut l_house = mk_house("l_shape", l_shape, 2.0, Some(true));
    l_house.garage = Some(area::GarageRecord { attached: Some(true), cars: 1 });
    a.buildings.push(l_house);
    a.features.push(area::Feature { kind: area::FeatureKind::Driveway, outline: rect(45.5, 24.0, 3.8, 8.2), height_m: None, colour: None, surface: None });

    let mut courtyard = mk_house("courtyard", rect(62.0, 32.0, 16.0, 16.0), 2.0, Some(true));
    courtyard.holes = vec![rect(68.0, 38.0, 4.0, 4.0)];
    a.buildings.push(courtyard);

    for i in 0..3 {
        let mut t = mk_house(&format!("terrace{i}"), rect(90.0 + i as f32 * 5.6, 32.0, 5.6, 11.0), 2.0, Some(true));
        t.kind = area::BuildingKind::Terrace;
        a.buildings.push(t);
    }

    let mut stepped = mk_house("stepped", rect(116.0, 32.0, 14.0, 10.0), 1.0, Some(false));
    stepped.eaves_m = Some(3.2);
    stepped.ridge_m = Some(3.2);
    stepped.roof.shape = Some(area::RoofShape::Flat);
    stepped.parts.push(area::BuildingPart { outline: rect(116.0, 32.0, 8.0, 10.0), storeys: Some(2.0), base_m: Some(0.0), top_m: Some(6.4), roof: Default::default() });
    a.buildings.push(stepped);

    a.properties.push(area::Property {
        id: "p_det".into(),
        lot: area::Lot { boundary: rect(10.0, 104.0, 26.0, 36.0), area_m2: 936.0, residential: true, surveyed: true, sides: Vec::new() },
        buildings: vec![
            mk_house("det_house", rect(14.0, 110.0, 10.0, 9.0), 2.0, Some(true)),
            area::Building {
                id: "det_gar".into(),
                kind: area::BuildingKind::Garage,
                footprint: rect(24.0, 126.0, 6.0, 6.0),
                eaves_m: Some(3.0),
                ridge_m: Some(4.2),
                storeys: Some(1.0),
                roof: area::Roof { shape: Some(area::RoofShape::Gable), ..Default::default() },
                ..Default::default()
            },
        ],
        yard: area::Yard {
            features: vec![area::Feature { kind: area::FeatureKind::Driveway, outline: rect(24.2, 104.0, 2.8, 22.2), height_m: None, colour: None, surface: None }],
            barriers: Vec::new(),
            trees: Vec::new(),
        },
    });

    let mut side_gar = mk_house("side_gar", rect(50.0, 112.0, 14.0, 11.0), 2.0, Some(true));
    side_gar.garage = Some(area::GarageRecord { attached: Some(true), cars: 2 });
    side_gar.entrances.push(area::Entrance { position: Vec2::new(57.0, 112.0), main: true });
    a.buildings.push(side_gar);
    a.features.push(area::Feature { kind: area::FeatureKind::Driveway, outline: rect(64.0, 104.0, 6.0, 16.0), height_m: None, colour: None, surface: None });

    let m = crate::gamify_area(&a, 17).unwrap();
    let mut checks = Vec::new();
    crate::audit::interiors::interiors(&m, &mut checks);
    for c in &checks {
        assert!(c.pass, "{}: {}", c.name, c.value);
    }
    let att_i = m.buildings.iter().position(|b| (sim::map::centroid(&b.footprint).x - 19.0).abs() < 2.0 && (sim::map::centroid(&b.footprint).y - 37.0).abs() < 2.0).unwrap();
    let att_it = m.interior_of(att_i).unwrap();
    assert!(att_it.rooms.iter().any(|r| r.kind == sim::map::RoomKind::GarageBay));
    assert!(att_it.passages.iter().any(|p| p.kind == sim::map::PassageKind::GarageDoorGap));

    let sg_i = m.buildings.iter().position(|b| (sim::map::centroid(&b.footprint).x - 57.0).abs() < 2.0 && (sim::map::centroid(&b.footprint).y - 117.5).abs() < 2.0).unwrap();
    let sg_it = m.interior_of(sg_i).unwrap();
    let sg_door = sg_it.passages.iter().find(|p| p.kind == sim::map::PassageKind::GarageDoorGap).expect("side_gar door");
    let sg_fp = &m.buildings[sg_i].footprint;
    let (sg_in, sg_out) = if sim::map::point_in_polygon(sg_door.a, sg_fp) { (sg_door.a, sg_door.b) } else { (sg_door.b, sg_door.a) };
    let sg_dir = (sg_out - sg_in) / sg_out.dist(sg_in).max(1e-4);
    assert!(sg_dir.x > 0.7, "side_gar GarageDoorGap should face east driveway, got {:?}", sg_dir);
    let sg_bay = sg_it.rooms.iter().find(|r| r.kind == sim::map::RoomKind::GarageBay).expect("side_gar bay");
    let sg_z = sg_it.levels[sg_bay.level as usize].floor_z;
    assert!(
        sg_it.passages.iter().filter(|p| {
            matches!(p.kind, sim::map::PassageKind::Doorway | sim::map::PassageKind::InnerDoorGap)
                && (p.bottom_z - sg_z).abs() < 0.3
                && (sim::map::point_in_polygon(p.a, &sg_bay.outline) != sim::map::point_in_polygon(p.b, &sg_bay.outline))
        }).all(|p| p.kind == sim::map::PassageKind::InnerDoorGap),
        "garage interior doors must be InnerDoorGap"
    );

    let st_i = m.buildings.iter().position(|b| (sim::map::centroid(&b.footprint).x - 123.0).abs() < 2.0 && (sim::map::centroid(&b.footprint).y - 37.0).abs() < 2.0).unwrap();
    let st_it = m.interior_of(st_i).unwrap();
    let st_u = st_it.levels.iter().enumerate().filter(|(_, l)| l.kind == sim::map::LevelKind::Storey).nth(1).expect("stepped upper storey").0 as u8;
    assert!(st_it.windows.iter().any(|w| w.level == st_u && (w.a.x - 124.0).abs() < 0.15 && (w.b.x - 124.0).abs() < 0.15), "stepped upper setback edge needs windows");
    assert!(st_it.walls.iter().any(|w| w.level == st_u && (w.a.x - 124.0).abs() < 0.15 && (w.b.x - 124.0).abs() < 0.15), "stepped upper setback edge needs bounding wall");

    for (bi, b) in m.buildings.iter().enumerate() {
        if !matches!(b.kind, sim::map::BuildingKind::House | sim::map::BuildingKind::Terrace) {
            continue;
        }
        let it = m.interior_of(bi).unwrap();
        let liv_n = it.rooms.iter().filter(|r| r.kind == sim::map::RoomKind::Living).count();
        assert!(liv_n <= 1, "house {bi} has {liv_n} living rooms");
        for li in 0..it.levels.len() {
            let off_n = it.rooms.iter().filter(|r| r.level as usize == li && r.kind == sim::map::RoomKind::Office).count();
            assert!(off_n <= 2, "house {bi} level {li} has {off_n} offices");
        }
        if b.kind == sim::map::BuildingKind::Terrace {
            let liv = it.rooms.iter().find(|r| r.kind == sim::map::RoomKind::Living).expect("terrace living");
            assert!(sim::map::signed_area(&liv.outline).abs() >= 5.2, "terrace living room too small");
        }
    }

    let det_h = m.buildings.iter().position(|b| (sim::map::centroid(&b.footprint).x - 19.0).abs() < 2.0 && (sim::map::centroid(&b.footprint).y - 114.5).abs() < 2.0).unwrap();
    assert!(m.interior_of(det_h).unwrap().rooms.iter().all(|r| r.kind != sim::map::RoomKind::GarageBay));
    assert!(sim::map::front_of(&m, det_h).iter().all(|f| f.garage.is_none()));

    let det_g = m.buildings.iter().position(|b| b.kind == sim::map::BuildingKind::Garage).unwrap();
    let det_git = m.interior_of(det_g).unwrap();
    assert_eq!(det_git.passages.iter().filter(|p| p.kind == sim::map::PassageKind::GarageDoorGap).count(), 1);
    assert_eq!(det_git.passages.iter().filter(|p| matches!(p.kind, sim::map::PassageKind::DoorGap | sim::map::PassageKind::OpenDoor)).count(), 0);
}

#[test]
fn attached_house_garage_is_drivable_and_parks_resident_car() {
    let mut a = empty();
    a.place.size_m = 100.0;
    a.place.region = "na_east".into();
    a.place.country = Some("US".into());
    a.streets.push(area::Street {
        kind: area::StreetKind::Road,
        line: vec![Vec2::new(2.0, 20.0), Vec2::new(98.0, 20.0)],
        width_m: Some(8.0),
        paved: true,
        ..Default::default()
    });
    a.demographics = Some(area::Demographics {
        source: "Test".into(),
        size: Some([0.0, 1.0, 0.0, 0.0, 0.0]),
        mean_size: 2.0,
        no_car: Some(0.0),
        second_car: Some(0.0),
        ..Default::default()
    });
    let mut house = area::Building {
        id: "h0".into(),
        kind: area::BuildingKind::House,
        footprint: rect(36.0, 32.0, 14.0, 10.0),
        eaves_m: Some(6.0),
        ridge_m: Some(8.2),
        storeys: Some(2.0),
        basement: Some(false),
        garage: Some(area::GarageRecord { attached: Some(true), cars: 2 }),
        roof: area::Roof { shape: Some(area::RoofShape::Gable), ..Default::default() },
        ..Default::default()
    };
    house.entrances.push(area::Entrance { position: Vec2::new(39.0, 32.0), main: true });
    a.properties.push(area::Property {
        id: "p_att".into(),
        lot: area::Lot { boundary: rect(30.0, 24.0, 26.0, 32.0), area_m2: 832.0, residential: true, surveyed: true, sides: Vec::new() },
        buildings: vec![house],
        yard: area::Yard {
            features: vec![area::Feature { kind: area::FeatureKind::Driveway, outline: rect(44.0, 23.5, 5.6, 8.7), height_m: None, colour: None, surface: None }],
            barriers: Vec::new(),
            trees: Vec::new(),
        },
    });
    let mut m = crate::gamify_area(&a, 23).unwrap();
    let g = crate::gamify::gamify(
        &mut m,
        1,
        &crate::gamify::Options {
            lat: a.place.lat,
            lon: a.place.lon,
            when: crate::gamify::When { year: 2025, month: 6, day: 10, hour: 9, minute: 0 },
            residents: 0,
            seed: 23,
            stage: crate::gamify::Stage::Life,
            days: 1,
        },
    )
    .unwrap();
    assert!(
        g.plan.cars.iter().any(|c| matches!(c.parking, sim::humans::Parking::Garage { .. })),
        "expected a car parked in the attached house garage, got {:?}",
        g.plan.cars.iter().map(|c| c.parking).collect::<Vec<_>>()
    );
    let ground = crate::gamify::drivable::Ground::build(&m);
    let fences = crate::gamify::drivable::Fences::new(&m);
    for r in &g.plan.residents {
        for act in &r.plan {
            if let sim::humans::ActKind::Drive { route, .. } = &act.kind {
                let pts: Vec<Vec2> = route.iter().map(|q| q.p).collect();
                let (l, i, c) = crate::gamify::drivable::measure(&m, &ground, &fences, &pts);
                assert_eq!((l, i, c), (0.0, 0.0, 0));
            }
        }
    }
}

#[test]
fn non_house_interiors_have_reachable_basements_and_zero_overlaps() {
    let mut a = empty();
    a.place.size_m = 180.0;
    a.place.region = "na_east".into();
    a.place.country = Some("US".into());
    a.streets.push(area::Street {
        kind: area::StreetKind::Road,
        line: vec![Vec2::new(5.0, 20.0), Vec2::new(175.0, 20.0)],
        width_m: Some(8.0),
        paved: true,
        ..Default::default()
    });
    a.streets.push(area::Street {
        kind: area::StreetKind::Road,
        line: vec![Vec2::new(5.0, 95.0), Vec2::new(175.0, 95.0)],
        width_m: Some(8.0),
        paved: true,
        ..Default::default()
    });
    let mk = |id: &str, kind: area::BuildingKind, x: f32, y: f32, w: f32, d: f32, storeys: f32| area::Building {
        id: id.into(),
        kind,
        footprint: rect(x, y, w, d),
        eaves_m: Some(storeys * 3.8),
        ridge_m: Some(storeys * 3.8 + 2.0),
        storeys: Some(storeys),
        basement: Some(true),
        roof: area::Roof { shape: Some(area::RoofShape::Gable), ..Default::default() },
        ..Default::default()
    };
    a.buildings = vec![
        mk("shop1", area::BuildingKind::Shop, 10.0, 30.0, 12.0, 10.0, 1.0),
        mk("shop2", area::BuildingKind::Shop, 28.0, 30.0, 14.0, 12.0, 2.0),
        mk("strip", area::BuildingKind::Shop, 48.0, 30.0, 26.0, 12.0, 2.0),
        mk("rest1", area::BuildingKind::Restaurant, 80.0, 30.0, 12.0, 10.0, 1.0),
        mk("rest2", area::BuildingKind::Restaurant, 98.0, 30.0, 14.0, 12.0, 2.0),
        mk("apt", area::BuildingKind::Apartments, 118.0, 30.0, 18.0, 16.0, 3.0),
        mk("school1", area::BuildingKind::School, 10.0, 105.0, 22.0, 14.0, 1.0),
        mk("school2", area::BuildingKind::School, 40.0, 105.0, 22.0, 14.0, 2.0),
        mk("other1", area::BuildingKind::Other, 70.0, 105.0, 14.0, 12.0, 1.0),
        mk("other2", area::BuildingKind::Other, 90.0, 105.0, 14.0, 12.0, 2.0),
        area::Building {
            id: "shed".into(),
            kind: area::BuildingKind::Shed,
            footprint: rect(114.0, 105.0, 4.0, 3.5),
            eaves_m: Some(2.6),
            ridge_m: Some(3.8),
            storeys: Some(1.0),
            roof: area::Roof { shape: Some(area::RoofShape::Gable), ..Default::default() },
            ..Default::default()
        },
        area::Building {
            id: "gar".into(),
            kind: area::BuildingKind::Garage,
            footprint: rect(126.0, 105.0, 6.0, 6.0),
            eaves_m: Some(3.0),
            ridge_m: Some(4.2),
            storeys: Some(1.0),
            roof: area::Roof { shape: Some(area::RoofShape::Gable), ..Default::default() },
            ..Default::default()
        },
    ];
    let mut tight_shop = mk("tight_shop2", area::BuildingKind::Shop, 144.0, 30.0, 12.0, 10.0, 2.0);
    tight_shop.eaves_m = Some(6.8);
    tight_shop.ridge_m = Some(8.6);
    a.buildings.push(tight_shop);
    let mut narrow_shop = mk("narrow_shop2", area::BuildingKind::Shop, 160.0, 30.0, 4.2, 10.0, 2.0);
    narrow_shop.eaves_m = Some(6.8);
    narrow_shop.ridge_m = Some(8.6);
    a.buildings.push(narrow_shop);
    let mut l_school = area::Building {
        id: "l_school".into(),
        kind: area::BuildingKind::School,
        footprint: vec![
            Vec2::new(10.0, 132.0), Vec2::new(28.0, 132.0), Vec2::new(28.0, 140.0),
            Vec2::new(18.0, 140.0), Vec2::new(18.0, 150.0), Vec2::new(10.0, 150.0),
        ],
        eaves_m: Some(7.0),
        ridge_m: Some(9.0),
        storeys: Some(2.0),
        basement: Some(true),
        roof: area::Roof { shape: Some(area::RoofShape::Gable), ..Default::default() },
        ..Default::default()
    };
    l_school.entrances.push(area::Entrance { position: Vec2::new(19.0, 132.0), main: true });
    a.buildings.push(l_school);
    let mut hole_apt = mk("hole_apt", area::BuildingKind::Apartments, 40.0, 132.0, 20.0, 18.0, 3.0);
    hole_apt.holes = vec![rect(48.0, 139.0, 4.0, 4.0)];
    a.buildings.push(hole_apt);
    let mut hole_shop = mk("hole_shop", area::BuildingKind::Shop, 140.0, 105.0, 18.0, 16.0, 2.0);
    hole_shop.holes = vec![rect(147.0, 111.0, 4.0, 4.0)];
    hole_shop.parts.push(area::BuildingPart { outline: rect(140.0, 105.0, 8.0, 6.0), storeys: Some(3.0), base_m: Some(0.0), top_m: Some(11.6), roof: Default::default() });
    a.buildings.push(hole_shop);
    for (i, cat) in [area::Category::Bakery, area::Category::Books, area::Category::Pharmacy].into_iter().enumerate() {
        a.businesses.push(area::Business {
            building: "strip".into(),
            name: format!("Unit {i}"),
            brand: String::new(),
            brand_wikidata: String::new(),
            category: cat,
            hours: None,
            brand_colour: None,
            secondary_colour: None,
            cuisine: None,
            entrance: None,
            outdoor_seating: false,
            drive_through: false,
            takeaway: false,
        });
    }
    a.features.push(area::Feature { kind: area::FeatureKind::Driveway, outline: rect(126.5, 99.0, 5.0, 6.2), height_m: None, colour: None, surface: None });
    let m = crate::gamify_area(&a, 31).unwrap();
    let mut checks = Vec::new();
    crate::audit::interiors::interiors(&m, &mut checks);
    for c in &checks {
        assert!(c.pass, "{}: {}", c.name, c.value);
    }
    let basements = m.interiors.iter().filter(|it| it.levels.iter().any(|l| l.kind == sim::map::LevelKind::Basement)).count();
    assert!(basements >= 12, "expected >= 12 basements, got {basements}");
    let find_at = |x: f32, y: f32| {
        m.buildings.iter().position(|b| (sim::map::centroid(&b.footprint).x - x).abs() < 3.0 && (sim::map::centroid(&b.footprint).y - y).abs() < 3.0).unwrap()
    };
    let ts_it = m.interior_of(find_at(150.0, 35.0)).unwrap();
    assert_eq!(ts_it.levels.iter().filter(|l| l.kind == sim::map::LevelKind::Storey).count(), 2);
    let ns_it = m.interior_of(find_at(162.1, 35.0)).unwrap();
    assert_eq!(ns_it.levels.iter().filter(|l| l.kind == sim::map::LevelKind::Storey).count(), 2);
    let ls_it = m.interior_of(find_at(17.0, 139.0)).unwrap();
    assert_eq!(ls_it.levels.iter().filter(|l| l.kind == sim::map::LevelKind::Storey).count(), 2);
    assert!(!ls_it.walls.is_empty() && !ls_it.furniture.is_empty());
    let hs_it = m.interior_of(find_at(149.0, 113.0)).unwrap();
    assert_eq!(hs_it.levels.iter().filter(|l| l.kind == sim::map::LevelKind::Storey).count(), 3);
    assert!(!hs_it.walls.is_empty() && !hs_it.furniture.is_empty());
    let ha_it = m.interior_of(find_at(50.0, 141.0)).unwrap();
    assert_eq!(ha_it.levels.iter().filter(|l| l.kind == sim::map::LevelKind::Storey).count(), 3);
    assert!(ha_it.levels.iter().any(|l| l.kind == sim::map::LevelKind::Basement));
    assert!(ha_it.passages.iter().filter(|p| p.kind == sim::map::PassageKind::Stair).count() >= 3);
}

#[test]
fn terrain_porch_and_steps_survive_open_doors() {
    use sim::map::{Building, BuildingKind, Lot, Source, Vec2, Way, YardKind, YardObject};
    let mut m = nav_map();
    m.width = 60.0;
    m.height = 60.0;
    m.region = "na_east".into();
    m.country = "US".into();
    let side = 61u32;
    let elevations_m = (0..side * side).map(|i| Some(100.0 + (i / side) as f32 * 0.08)).collect();
    m.terrain = Some(area::Terrain { origin: Vec2::ZERO, spacing_m: 1.0, width: side, height: side, elevations_m, reference_m: 100.0 });
    m.roads.push(Way::new(vec![Vec2::new(2.0, 10.0), Vec2::new(58.0, 10.0)], 6.0));
    let mut b = Building::new(BuildingKind::House, rect(20.0, 22.0, 10.0, 8.0), 6.0);
    b.entrance = Some(0);
    m.buildings.push(b);
    m.lots.push(Lot { outline: rect(12.0, 14.0, 26.0, 32.0), residential: true, storeys: 2.0, year_built: 1930 });
    m.yard_objects.push(YardObject { kind: YardKind::Porch, outline: rect(22.0, 19.6, 6.0, 2.38), height_m: 0.45, colour: None, surface: None, source: Source::Generated });
    m.place_on_terrain();
    crate::grading::grade(&mut m);
    m.build_index();
    assert_eq!(crate::steps::add_steps(&mut m), 0);
    crate::access::open_doors(&mut m);
    assert!(m.yard_objects.iter().any(|y| y.kind == YardKind::Porch));
    let base = m.buildings[0].base_m + 0.45;
    m.seat_building(0, base);
    m.build_index();
    assert_eq!(crate::steps::add_steps(&mut m), 1);
    crate::access::open_doors(&mut m);
    assert!(m.yard_objects.iter().any(|y| y.kind == YardKind::Porch));
    assert!(m.yard_objects.iter().any(|y| y.kind == YardKind::Steps));
    assert!(m.validate().is_ok());
}

#[test]
fn grading_breach_remaps_wall_styles_and_seat_protects_downhill_building() {
    use sim::map::{Area, AreaKind, Building, BuildingKind, FenceMaterial, Vec2, WallStyle};
    let mut m = nav_map();
    m.width = 60.0;
    m.height = 60.0;
    m.walls = vec![
        vec![Vec2::new(10.0, 10.0), Vec2::new(10.0, 12.0)],
        vec![Vec2::new(20.0, 10.0), Vec2::new(20.0, 30.0)],
        vec![Vec2::new(40.0, 10.0), Vec2::new(40.0, 30.0)],
    ];
    m.wall_styles = vec![
        WallStyle { wall: 0, height_m: Some(1.0), material: Some(FenceMaterial::Stone), colour: None },
        WallStyle { wall: 1, height_m: Some(1.5), material: Some(FenceMaterial::Brick), colour: None },
        WallStyle { wall: 2, height_m: Some(2.0), material: Some(FenceMaterial::Stone), colour: None },
    ];
    crate::grading::breach(&mut m, &[Vec2::new(8.0, 11.0), Vec2::new(12.0, 11.0)]);
    crate::grading::breach(&mut m, &[Vec2::new(18.0, 20.0), Vec2::new(22.0, 20.0)]);
    assert!(m.validate().is_ok());
    assert_eq!(m.walls.len(), 3);
    assert_eq!(m.wall_styles.len(), 3);
    assert!(m.wall_styles.iter().filter(|s| s.material == Some(FenceMaterial::Brick)).count() == 2);
    assert!(m.wall_styles.iter().filter(|s| s.material == Some(FenceMaterial::Stone) && s.height_m == Some(2.0)).count() == 1);

    let mut g = nav_map();
    g.width = 60.0;
    g.height = 60.0;
    let side = 61u32;
    let elevations_m = (0..side * side).map(|i| Some(100.0 + (i % side) as f32 * 0.25)).collect();
    g.terrain = Some(area::Terrain { origin: Vec2::ZERO, spacing_m: 1.0, width: side, height: side, elevations_m, reference_m: 100.0 });
    g.buildings.push(Building::new(BuildingKind::House, rect(14.0, 20.0, 8.0, 8.0), 6.0));
    g.buildings.push(Building::new(BuildingKind::House, rect(22.0, 20.0, 8.0, 8.0), 6.0));
    g.areas.push(Area::new(AreaKind::Pitch, vec![Vec2::new(36.0, 20.0), Vec2::new(48.0, 32.0), Vec2::new(44.0, 36.0), Vec2::new(32.0, 24.0)]));
    g.place_on_terrain();
    crate::grading::grade(&mut g);
    let downhill = &g.buildings[0];
    let c = sim::map::centroid(&downhill.footprint);
    assert!(g.terrain_height(c) <= downhill.base_m - crate::grading::PLINTH_M + 0.05, "terrain={} base={}", g.terrain_height(c), downhill.base_m);
}

#[test]
fn enclosure_path_gates_and_passages_cut_keep_map_valid() {
    use sim::map::{Building, BuildingKind, Fence, Source, Vec2, Way};
    let mut m = nav_map();
    m.width = 60.0;
    m.height = 60.0;
    let mut f = Fence::new(vec![Vec2::new(10.0, 20.0), Vec2::new(40.0, 20.0)], 1.8);
    f.source = Source::Generated;
    m.fences = vec![f];
    m.paths = vec![
        Way::new(vec![Vec2::new(20.0, 10.0), Vec2::new(20.0, 30.0)], 2.0),
        Way::new(vec![Vec2::new(21.2, 10.0), Vec2::new(21.2, 30.0)], 2.0),
    ];
    crate::enclosure::path_gates(&mut m);
    assert!(m.validate().is_ok());

    let mut p = nav_map();
    p.width = 60.0;
    p.height = 60.0;
    let mut wall_b = Building::new(BuildingKind::Other, rect(25.0, 2.0, 6.0, 56.0), 6.0);
    wall_b.entrance = Some(3);
    wall_b.roof_faces = vec![area::RoofFace { vertices: vec![[25.0, 2.0, 6.0], [31.0, 2.0, 6.0], [31.0, 58.0, 6.0]] }];
    p.buildings = vec![
        Building::new(BuildingKind::Other, rect(2.0, 2.0, 23.0, 4.0), 6.0),
        Building::new(BuildingKind::Other, rect(2.0, 54.0, 23.0, 4.0), 6.0),
        Building::new(BuildingKind::Other, rect(2.0, 6.0, 4.0, 48.0), 6.0),
        wall_b,
    ];
    crate::passages::open_passages(&mut p, &[]);
    assert!(p.validate().is_ok());
    assert!(p.buildings.iter().all(|b| b.entrance.is_none_or(|e| (e as usize) < b.footprint.len())));
}

#[test]
fn import_validates_malformed_inputs_and_preserves_barrier_kinds_and_country() {
    let mut a = empty();
    a.place.lat = 51.5;
    a.place.lon = -0.12;
    a.place.region = "uk_ireland".into();
    a.place.country = None;
    a.streets.push(area::Street { kind: area::StreetKind::Road, line: vec![Vec2::new(5.0, 40.0), Vec2::new(115.0, 40.0)], width_m: Some(7.0), paved: true, ..Default::default() });
    a.ground.push(area::Ground { kind: area::GroundKind::Grass, outline: Vec::new(), ..Default::default() });
    a.kerbs.push(area::Kerb { line: vec![Vec2::new(10.0, 10.0)], kind: None });
    a.kerbs.push(area::Kerb { line: vec![Vec2::new(-5.0, 36.0), Vec2::new(130.0, 36.0)], kind: None });
    a.wires.push(area::Wire { line: vec![Vec2::new(-5.0, 35.0), Vec2::new(130.0, 35.0)], kind: area::WireKind::Power });
    a.barriers.push(area::Barrier { kind: area::BarrierKind::Fence, line: Vec::new(), material: None, form: None, height_m: None, colour: None, base: None });
    a.barriers.push(area::Barrier { kind: area::BarrierKind::RetainingWall, line: vec![Vec2::new(20.0, 50.0), Vec2::new(40.0, 50.0)], material: Some(area::BarrierMaterial::Stone), form: None, height_m: Some(-1.0), colour: None, base: None });
    a.barriers.push(area::Barrier { kind: area::BarrierKind::Hedge, line: vec![Vec2::new(20.0, 50.2), Vec2::new(40.0, 50.2)], material: None, form: None, height_m: Some(1.6), colour: None, base: None });
    a.barriers.push(area::Barrier { kind: area::BarrierKind::Fence, line: vec![Vec2::new(60.0, 50.0), Vec2::new(70.0, 50.0), Vec2::new(70.0, 60.0), Vec2::new(60.0, 60.0), Vec2::new(60.0, 50.0)], material: Some(area::BarrierMaterial::Wood), form: None, height_m: Some(1.8), colour: None, base: None });
    a.barriers.push(area::Barrier { kind: area::BarrierKind::Fence, line: vec![Vec2::new(65.0, 48.0), Vec2::new(65.0, 52.0)], material: Some(area::BarrierMaterial::Wood), form: None, height_m: Some(1.8), colour: None, base: None });
    let mut bad_fix = area::Fixture::at(area::FixtureKind::UtilityPole, Vec2::new(30.0, 35.0));
    bad_fix.height_m = Some(-2.0);
    a.fixtures.push(bad_fix);
    let mut b = area::Building {
        id: "b1".into(),
        kind: area::BuildingKind::House,
        footprint: rect(20.0, 15.0, 12.0, 10.0),
        eaves_m: Some(-3.0),
        parts: vec![area::BuildingPart { outline: rect(21.0, 16.0, 4.0, 4.0), storeys: Some(1.0), base_m: Some(5.0), top_m: Some(3.0), roof: Default::default() }],
        entrances: vec![area::Entrance { position: Vec2::new(26.0, 25.0), main: false }],
        ..Default::default()
    };
    b.roof.shape = Some(area::RoofShape::Gable);
    a.buildings.push(b);

    let m = crate::gamify_area(&a, 7).expect("sanitized map builds and validates");
    assert_eq!(m.country, "GB");
    assert_eq!(m.kerbs.len(), 1);
    assert!(!m.walls.is_empty());
    assert!(m.fences.iter().any(|f| f.material == sim::map::FenceMaterial::Hedge));
    assert!(m.buildings[0].parts.is_empty());
    assert_eq!(m.buildings[0].entrance, Some(2));
}

#[test]
fn roof_completion_porches_parking_grids_and_hottub_preserve_invariants() {
    use sim::map::{Area, AreaKind, Building, BuildingKind, Source, Vec2, YardKind, YardObject};
    let mut m = nav_map();
    m.width = 80.0;
    m.height = 80.0;
    let mut b = Building::new(BuildingKind::House, rect(10.0, 10.0, 20.0, 20.0), 6.0);
    b.holes = vec![rect(16.0, 16.0, 8.0, 8.0)];
    b.roof_faces = vec![area::RoofFace { vertices: vec![[10.0, 10.0, 6.0], [30.0, 10.0, 6.0], [30.0, 16.0, 6.0], [10.0, 16.0, 6.0]] }];
    m.buildings = vec![b];
    crate::roof_completion::complete(&mut m);
    assert!(m.buildings[0].roof_completion.iter().all(|f| {
        let c = Vec2::new(f.vertices.iter().map(|v| v[0]).sum::<f32>() / f.vertices.len() as f32, f.vertices.iter().map(|v| v[1]).sum::<f32>() / f.vertices.len() as f32);
        !sim::map::point_in_polygon(c, &m.buildings[0].holes[0])
    }));
    let grid = crate::gamify::grids::base_grid(&m);
    let hole_cell = grid.cell_of(Vec2::new(20.0, 20.0)).unwrap();
    assert!(!grid.is_blocked_cell(hole_cell));
    assert_eq!(grid.cover_dm[(hole_cell.1 * grid.w + hole_cell.0) as usize], 0);

    let mut pm = nav_map();
    pm.width = 60.0;
    pm.height = 60.0;
    pm.region = "na_east".into();
    pm.country = "US".into();
    let mut hb = Building::new(BuildingKind::House, rect(20.0, 20.0, 10.0, 8.0), 6.0);
    hb.entrance = Some(0);
    hb.entrance_t = Some(0.2);
    hb.style = Some(area::HouseStyle::Bungalow);
    pm.buildings = vec![hb];
    for seed in 0..16 {
        let mut trial = pm.clone();
        crate::porches::add_porches(&mut trial, seed);
        if let Some(porch) = trial.yard_objects.iter().find(|y| y.kind == YardKind::Porch) {
            assert!(porch.outline.iter().all(|p| p.x >= 19.99 && p.x <= 30.01), "porch={:?}", porch.outline);
            break;
        }
    }

    let mut sm = nav_map();
    sm.width = 60.0;
    sm.height = 60.0;
    sm.roads.push(sim::map::Way::new(vec![Vec2::new(2.0, 20.0), Vec2::new(58.0, 20.0)], 8.0));
    let tub = rect(20.0, 19.0, 2.0, 2.0);
    sm.areas.push(Area::new(AreaKind::Water, tub.clone()));
    sm.yard_objects.push(YardObject { kind: YardKind::HotTub, outline: tub, height_m: 0.9, colour: None, surface: None, source: Source::Generated });
    crate::placing::settle(&mut sm);
    let tub_exists = sm.yard_objects.iter().any(|y| y.kind == YardKind::HotTub);
    assert_eq!(sm.areas.iter().any(|a| a.kind == AreaKind::Water), tub_exists);

    let mut km = nav_map();
    km.width = 60.0;
    km.height = 60.0;
    km.areas.push(Area::new(AreaKind::CarPark, rect(10.0, 10.0, 20.0, 14.0)));
    let obs_car = rect(14.0, 12.0, 4.5, 2.0);
    km.yard_objects.push(YardObject { kind: YardKind::Car, outline: obs_car.clone(), height_m: 1.5, colour: None, surface: None, source: Source::Observed });
    crate::parking::park(&mut km, 5);
    assert!(km.yard_objects.iter().skip(1).filter(|y| y.kind == YardKind::Car).all(|y| !y.outline.iter().any(|p| sim::map::point_in_polygon(*p, &obs_car))));
}

#[test]
fn week_schedules_keep_bins_before_bedtime_and_student_walks_ordered() {
    use crate::gamify::week::{week, Ctx, Duties, Paths, Stream};
    use sim::humans::{ActKind, Daylight, Role, Season, Tendencies};
    let mut m = nav_map();
    m.width = 60.0;
    m.height = 60.0;
    m.region = "uk_ireland".into();
    m.country = "GB".into();
    m.roads.push(sim::map::Way::new(vec![Vec2::new(2.0, 8.0), Vec2::new(58.0, 8.0)], 6.0));
    let mut b = sim::map::Building::new(sim::map::BuildingKind::House, rect(20.0, 18.0, 10.0, 8.0), 6.0);
    b.entrance = Some(0);
    m.buildings.push(b);
    m.lots.push(sim::map::Lot { outline: rect(15.0, 12.0, 20.0, 26.0), residential: true, storeys: 2.0, year_built: 1960 });
    crate::interior::add_interiors(&mut m, 3);
    m.build_index();
    let grid = crate::gamify::grids::base_grid(&m);
    let hs = crate::gamify::homes::homes(&m, &grid, 1);
    let h = &hs[0];
    let paths = Paths::default();
    let base_cx = |role_walks: Vec<f32>| Ctx {
        grid: &grid,
        paths: &paths,
        home: h,
        home_index: 0,
        car: None,
        chair: None,
        tend: Vec::new(),
        front_pots: Vec::new(),
        bins: vec![h.prop.front_door + Vec2::new(2.0, -1.0)],
        play: Vec::new(),
        season: Season::Summer,
        daylight: vec![Daylight { sunrise_s: 6 * 3600, sunset_s: 21 * 3600 }; 7],
        weekday: 1,
        days: 7,
        force_sit: None,
        age: 24,
        tend_of: Tendencies { chronotype_min: 0, gardener: 0.3, tidy: 0.4, watchful: 0.5, territorial: 0.5, curious: 0.5 },
        duties: Duties { dog_walks: role_walks, bins: true, school_run: false },
        walk_off: vec![Vec2::new(2.0, 8.0)],
        stroll: vec![Vec2::new(10.0, 8.0), Vec2::new(40.0, 8.0)],
        school_bus: false,
        taken_until: 10,
        cared_for: false,
        bin_day: 3,
        flat_room: None,
    };
    for role in [Role::Commuter, Role::Retiree, Role::HomeWorker, Role::ShiftWorker, Role::Student] {
        let cx = base_cx(vec![7.5, 17.5]);
        let mut stream = Stream::new(99);
        let (acts, _, _) = week(&cx, role, &mut stream);
        for d in 0..7u32 {
            let day_end = (d + 1) * 86_400;
            let day_acts: Vec<_> = acts.iter().filter(|(t, _)| *t >= d * 86_400 && *t < day_end + 7200).collect();
            if let Some(last_bin) = day_acts.iter().rposition(|(t, a)| *t < day_end && (a.why == "bins out" || a.why == "bins in")) {
                if role == Role::ShiftWorker && d < 5 {
                    assert!(day_acts[last_bin].0 < d * 86_400 + (17.2 * 3600.0) as u32);
                } else {
                    assert!(day_acts.iter().skip(last_bin + 1).any(|(_, a)| a.asleep), "role={role:?} day={d} stayed awake after bins");
                }
            }
        }
        if role == Role::Student {
            let mut classes_t = None;
            let mut walk_times = Vec::new();
            for (t, a) in acts.iter().filter(|(t, _)| *t < 86_400) {
                if matches!(a.kind, ActKind::Away { .. }) && a.why == "off to classes" { classes_t = Some(*t); }
                if a.why == "walking the dog" { walk_times.push(*t); }
            }
            if let Some(ct) = classes_t {
                assert!(walk_times.iter().any(|&wt| wt < ct), "student morning walk must happen before classes");
                assert!(walk_times.iter().any(|&wt| wt > ct), "student evening walk must happen after classes");
            }
        }
    }
}

#[test]
fn coherence_audit_validates_gamified_map_and_checks_garage_usage() {
    let mut a = empty();
    a.place.region = "na_west".into();
    a.place.country = Some("US".into());
    a.streets.push(area::Street { kind: area::StreetKind::Road, line: vec![Vec2::new(5.0, 20.0), Vec2::new(95.0, 20.0)], width_m: Some(9.0), paved: true, ..Default::default() });
    let mut b = area::Building {
        id: "h1".into(),
        kind: area::BuildingKind::House,
        footprint: rect(40.0, 34.0, 14.0, 10.0),
        eaves_m: Some(5.5),
        storeys: Some(2.0),
        garage: Some(area::GarageRecord { cars: 2, attached: Some(true) }),
        ..Default::default()
    };
    b.roof.shape = Some(area::RoofShape::Gable);
    a.properties.push(area::Property {
        id: "p1".into(),
        lot: area::Lot { boundary: rect(34.0, 24.5, 26.0, 32.0), area_m2: 832.0, residential: true, surveyed: true, sides: Vec::new() },
        buildings: vec![b],
        yard: area::Yard {
            features: vec![area::Feature { kind: area::FeatureKind::Driveway, outline: rect(47.0, 24.0, 5.2, 10.2), height_m: None, colour: None, surface: None }],
            barriers: Vec::new(),
            trees: Vec::new(),
        },
    });
    let m = crate::gamify_area(&a, 11).unwrap();
    let mut checks = Vec::new();
    crate::audit::coherence::coherence(&a, &m, 11, &mut checks);
    let val = checks.iter().find(|c| c.name == "gamified map validates").unwrap();
    assert!(val.pass, "{}", val.value);
    let gar = checks.iter().find(|c| c.name == "cars at homes with a garage parked in a garage").unwrap();
    assert!(gar.pass, "{}", gar.value);
}

#[test]
fn add_interiors_and_audit_are_invariant_at_positive_and_negative_base_m() {
    use sim::map::{Building, BuildingKind, BuildingPart, Roof, RoofShape, Vec2, Way};
    let make_map = |base: f32| {
        let mut m = nav_map();
        m.width = 80.0;
        m.height = 80.0;
        m.region = "na_east".into();
        m.country = "US".into();
        m.roads.push(Way::new(vec![Vec2::new(2.0, 12.0), Vec2::new(78.0, 12.0)], 6.0));
        let mut b1 = Building::new(BuildingKind::House, rect(14.0, 22.0, 14.0, 10.0), 6.2);
        b1.base_m = base;
        b1.storeys = 2.0;
        b1.entrance = Some(0);
        b1.roof = Roof { shape: RoofShape::Gabled, rise_m: 2.8, ridge_dir: Vec2::new(1.0, 0.0), ..Default::default() };
        let mut b2 = Building::new(BuildingKind::House, rect(40.0, 22.0, 16.0, 12.0), 3.6);
        b2.base_m = base;
        b2.storeys = 1.0;
        b2.entrance = Some(0);
        b2.roof = Roof { shape: RoofShape::Flat, ..Default::default() };
        b2.parts.push(BuildingPart { outline: rect(40.0, 22.0, 8.0, 12.0), storeys: 2.0, base_m: 0.0, top_m: 6.8, roof: Roof::default() });
        m.buildings = vec![b1, b2];
        m
    };
    let mut saw_attic_boxes = false;
    let mut saw_roof_opening = false;
    for seed in 1u64..=40 {
        let mut m0 = make_map(0.0);
        crate::interior::add_interiors(&mut m0, seed);
        assert!(m0.interiors[0].levels.iter().any(|l| l.kind == sim::map::LevelKind::Attic));
        saw_attic_boxes |= m0.interiors[0].furniture.iter().any(|f| f.kind == sim::map::FurnitureKind::Boxes);
        saw_roof_opening |= m0.interiors[0].passages.iter().any(|p| matches!(p.kind, sim::map::PassageKind::SoffitGap | sim::map::PassageKind::RoofVent));
        if seed <= 5 || (saw_attic_boxes && saw_roof_opening && seed <= 40) {
            for base in [10.0f32, -10.0] {
                let mut mb = make_map(base);
                crate::interior::add_interiors(&mut mb, seed);
                for (itb, it0) in mb.interiors.iter().zip(&m0.interiors) {
                    assert_eq!(itb.levels.len(), it0.levels.len());
                    assert_eq!(itb.rooms.len(), it0.rooms.len());
                    assert_eq!(itb.walls.len(), it0.walls.len());
                    assert_eq!(itb.furniture.len(), it0.furniture.len());
                    assert_eq!(itb.windows.len(), it0.windows.len());
                    assert_eq!(itb.passages.len(), it0.passages.len());
                    for (lb, l0) in itb.levels.iter().zip(&it0.levels) {
                        assert!((lb.floor_z - (l0.floor_z + base)).abs() < 1e-4);
                        assert!((lb.ceiling_z - (l0.ceiling_z + base)).abs() < 1e-4);
                    }
                    for (pb, p0) in itb.passages.iter().zip(&it0.passages) {
                        assert_eq!(pb.kind, p0.kind);
                        assert!((pb.bottom_z - (p0.bottom_z + base)).abs() < 1e-4);
                        assert!((pb.headroom_m - p0.headroom_m).abs() < 1e-4);
                    }
                    for (wb, w0) in itb.windows.iter().zip(&it0.windows) {
                        assert!((wb.sill_z - (w0.sill_z + base)).abs() < 1e-4);
                        assert!((wb.top_z - (w0.top_z + base)).abs() < 1e-4);
                    }
                }
                assert!(mb.validate().is_ok());
                let mut checks = Vec::new();
                crate::audit::interiors::interiors(&mb, &mut checks);
                for c in &checks {
                    assert!(c.pass, "base={base} seed={seed} {}: {}", c.name, c.value);
                }
            }
            if saw_attic_boxes && saw_roof_opening { break }
        }
    }
    assert!(saw_attic_boxes);
    assert!(saw_roof_opening);
}

#[test]
fn import_rejects_non_finite_feature_and_store_entrance() {
    let mut a = empty();
    a.streets.push(area::Street { kind: area::StreetKind::Road, line: vec![Vec2::new(5.0, 20.0), Vec2::new(95.0, 20.0)], width_m: Some(7.0), paved: true, ..Default::default() });
    a.buildings.push(area::Building { id: "s1".into(), kind: area::BuildingKind::Shop, footprint: rect(30.0, 30.0, 12.0, 10.0), eaves_m: Some(5.0), storeys: Some(1.0), ..Default::default() });
    a.features.push(area::Feature { kind: area::FeatureKind::Patio, outline: vec![Vec2::new(10.0, 10.0), Vec2::new(f32::INFINITY, 10.0), Vec2::new(15.0, 15.0)], height_m: None, colour: None, surface: None });
    a.businesses.push(area::Business {
        building: "s1".into(),
        name: "Shop".into(),
        brand: String::new(),
        brand_wikidata: String::new(),
        category: area::Category::Bakery,
        hours: None,
        brand_colour: None,
        secondary_colour: None,
        cuisine: None,
        entrance: Some(Vec2::new(f32::NAN, 30.0)),
        outdoor_seating: false,
        drive_through: false,
        takeaway: false,
    });
    let imported = crate::import::import(&a, false);
    assert!(imported.map.yard_objects.is_empty());
    assert!(imported.map.stores[0].entrance.is_none());
}
