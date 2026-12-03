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
