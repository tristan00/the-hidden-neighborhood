use sim::map::{self, Building, BuildingKind, MapData, RoofForm, RoofShape, Vec2};
use sim::motion::{body::{step_body, Body, Intent}, traits::Traits, world::{Vec3, World3D}};

fn plane() -> area::Terrain {
    area::Terrain { origin: area::Vec2::new(0.0, 0.0), spacing_m: 10.0, width: 3, height: 3, elevations_m: (0..9).map(|i| Some(100.0 + (i % 3) as f32 + (i / 3) as f32 * 0.5)).collect(), reference_m: 100.0 }
}

fn bare() -> MapData {
    let mut m = map::test_map();
    m.buildings.clear(); m.roads.clear(); m.paths.clear(); m.areas.clear(); m.props.clear(); m.fences.clear(); m.openings.clear(); m.drainpipes.clear(); m.trees.clear(); m.interiors.clear(); m.roof_links.clear();
    m.terrain = Some(plane());
    m
}

#[test]
fn measured_terrain_interpolates_without_inventing_missing_observations() {
    let mut t = plane();
    assert!(t.valid());
    assert!((t.sample(area::Vec2::new(4.0, 7.0)).unwrap() - 0.75).abs() < 0.0001);
    t.elevations_m.fill(None);
    assert_eq!(t.sample(area::Vec2::new(4.0, 7.0)), None);
    t.spacing_m = 0.0;
    assert!(!t.valid());
}

#[test]
fn terrain_completion_preserves_observations_and_absolute_surfaces() {
    let mut m = bare();
    m.terrain.as_mut().unwrap().elevations_m[4] = None;
    let before = m.terrain.clone().unwrap();
    m.place_on_terrain();
    let after = m.terrain.as_ref().unwrap();
    for (i, a) in before.elevations_m.iter().enumerate() {
        let Some(a) = a else { continue };
        let at = area::Vec2::new(before.origin.x + (i as u32 % before.width) as f32 * before.spacing_m, before.origin.y + (i as u32 / before.width) as f32 * before.spacing_m);
        assert!((after.sample(at).unwrap() + after.reference_m - a).abs() < 0.0001);
    }
    assert!((m.ground_height(Vec2::new(10.0, 10.0)) - 1.5).abs() < 0.01);
    assert!((m.surface_height(Vec2::new(4.0, 7.0)) - 0.75 - map::GRASS_TOP).abs() < 0.001);
}

#[test]
fn building_and_interior_keep_level_floors_on_a_slope() {
    let mut m = bare();
    let mut b = Building::new(BuildingKind::House, vec![Vec2::new(5.0, 5.0), Vec2::new(15.0, 5.0), Vec2::new(15.0, 15.0), Vec2::new(5.0, 15.0)], 6.0);
    b.roof.shape = RoofShape::Flat;
    m.buildings.push(b);
    m.interiors.push(map::Interior { building: 0, levels: vec![map::Level { kind: map::LevelKind::Storey, floor_z: 0.1, ceiling_z: 2.8 }], rooms: vec![], walls: vec![], passages: vec![], furniture: vec![], stashes: vec![], windows: vec![] });
    m.place_on_terrain();
    assert!((m.buildings[0].base_m - 1.5).abs() < 0.001);
    assert!((m.interiors[0].levels[0].floor_z - 1.6).abs() < 0.001);
    for p in [Vec2::new(6.0, 6.0), Vec2::new(14.0, 14.0)] { assert!((m.surface_height(p) - 7.5).abs() < 0.001); }
}

#[test]
fn locomotion_and_collision_follow_world_ground_elevation() {
    let mut m = bare();
    m.place_on_terrain();
    let w = World3D::build(&m);
    let t = Traits { length_cm: 50.0, mass_kg: 4.0, girth_mult: 1.0, lean: 1.0, vigor: 1.0, squeeze_cm: 8.0, take_off_ms: 4.0, run_up_ms: 1.0, walk_ms: 1.0, run_ms: 3.0, abilities: vec![] };
    let mut b = Body::new(&w, &t, Vec2::new(2.0, 2.0)).unwrap();
    let start = b.pos;
    for _ in 0..20 { step_body(&w, &t, &mut b, &Intent { vel: Vec2::new(t.walk_ms, 0.0), ..Intent::default() }, 0.05).unwrap(); }
    assert!(b.pos.x > start.x + 0.8);
    assert!(b.pos.z > start.z + 0.08);
    assert!((b.pos.z - w.surface_height(b.pos.xy())).abs() < 0.001);
    assert!(w.inside_wall(Vec3::new(3.0, 2.0, 0.1)));
}

#[test]
fn roof_mesh_faces_match_physics_for_each_retained_shape() {
    let mut b = Building::new(BuildingKind::House, vec![Vec2::new(0.0, 0.0), Vec2::new(20.0, 0.0), Vec2::new(20.0, 10.0), Vec2::new(0.0, 10.0)], 6.0);
    b.base_m = 4.0;
    b.roof.rise_m = 3.0;
    for (shape, form) in [(RoofShape::Gabled, RoofForm::Gable), (RoofShape::Gambrel, RoofForm::Gambrel), (RoofShape::Hipped, RoofForm::Hip), (RoofShape::HalfHip, RoofForm::HalfHip), (RoofShape::Mansard, RoofForm::Mansard), (RoofShape::Pyramid, RoofForm::Pyramid), (RoofShape::Skillion, RoofForm::Skillion)] {
        b.roof.shape = shape;
        let r = map::pitched_roof(&b).unwrap();
        assert_eq!(r.form, form);
        assert!((r.ridge - 13.0).abs() < 0.001);
        for face in r.faces() {
            for i in 1..face.len() - 1 {
                let (a, c, d) = (face[0], face[i], face[i + 1]);
                let p = Vec2::new((a.x + c.x + d.x) / 3.0, (a.y + c.y + d.y) / 3.0);
                let drawn = (r.height_at(a) + r.height_at(c) + r.height_at(d)) / 3.0;
                assert!((drawn - r.height_at(p)).abs() < 0.001, "{shape:?}: mesh={drawn} physics={}", r.height_at(p));
            }
        }
    }
}

#[test]
fn observed_roof_facets_override_generic_shapes_and_preserve_base() {
    let mut b = Building::new(BuildingKind::House, vec![Vec2::new(0.0, 0.0), Vec2::new(4.0, 0.0), Vec2::new(4.0, 4.0), Vec2::new(0.0, 4.0)], 6.0);
    b.base_m = 3.0;
    b.roof.shape = RoofShape::Complex;
    b.roof_faces.push(map::RoofFace { vertices: vec![[0.0, 0.0, 6.0], [4.0, 0.0, 8.0], [4.0, 4.0, 9.0], [0.0, 4.0, 7.0]] });
    assert!(map::pitched_roof(&b).is_none());
    assert!((map::roof_height(&b, Vec2::new(1.0, 2.0)) - 10.0).abs() < 0.001);
    assert!((map::roof_height(&b, Vec2::new(4.0, 4.0)) - 12.0).abs() < 0.001);
    assert_eq!(b.roof_faces[0].height_at(area::Vec2::new(6.0, 2.0)), None);
}

#[test]
fn terrain_offsets_fences_gates_trees_and_observed_fixture_heights() {
    let mut m = bare();
    m.fences.push(map::Fence::new(vec![Vec2::new(5.0, 0.0), Vec2::new(5.0, 15.0)], 1.5));
    m.props.push(map::Prop { kind: map::PropKind::Tree, pos: Vec2::new(2.0, 2.0) });
    m.trees.push(map::Tree { prop: 0, height_m: 6.0, trunk_radius_m: 0.2, crown_radius_m: 2.0, lowest_branch_m: 1.0, palm: false, source: map::Source::Osm, height_measured: true, leaf_type: None, leaf_cycle: None, genus: None, species: None, hollow_m: None, nest: false });
    m.props.push(map::Prop { kind: map::PropKind::Streetlamp, pos: Vec2::new(10.0, 2.0) });
    m.fixture_details.push(map::FixtureDetail { prop: 1, height_m: Some(8.0), ..Default::default() });
    m.place_on_terrain();
    let w = World3D::build(&m);
    assert!((w.surface_height(Vec2::new(5.0, 5.0)) - 2.25).abs() < 0.001);
    assert!((w.surface_height(Vec2::new(10.0, 2.0)) - 9.1).abs() < 0.001);
    assert!((w.trees()[0].canopy_z() - 0.3 - sim::motion::world::CANOPY_FRACTION * 6.0).abs() < 0.001);
    assert!(w.inside_wall(Vec3::new(5.0, 5.0, 2.1)));
    assert!(!w.inside_wall(Vec3::new(5.0, 5.0, 2.3)));
    m.openings.push(map::Opening { source: map::Source::Generated, fence: 0, s0: 4.0, s1: 6.0, bottom_cm: 0.0, top_cm: 150.0, kind: map::OpeningKind::Gap });
    assert!(!World3D::build(&m).inside_wall(Vec3::new(5.0, 5.0, 0.9)));
}

#[test]
fn furniture_support_uses_decks_without_self_stacking() {
    let mut m = bare();
    m.yard_objects.push(map::YardObject { kind: map::YardKind::Deck, outline: vec![Vec2::new(4.0, 4.0), Vec2::new(8.0, 4.0), Vec2::new(8.0, 8.0), Vec2::new(4.0, 8.0)], height_m: 0.5, colour: None, surface: None, source: map::Source::Generated });
    let t = sim::humans::Thing { kind: sim::humans::ThingKind::Pot, pos: Vec2::new(6.0, 6.0), facing: Vec2::new(1.0, 0.0), radius_m: 0.2, height_m: 0.4, property: None, seeds: 0, growing: sim::humans::Growing::Plant, from_prop: None, from_yard: None, look: 0 };
    let support = m.thing_base(&t);
    m.things.push(t.clone());
    m.build_index();
    assert!((support - 1.4).abs() < 0.001);
    assert_eq!(m.thing_base(&t), support);
    assert!((m.surface_height(t.pos) - support - t.height_m).abs() < 0.001);
}

#[test]
fn rounded_collinear_roof_vertices_do_not_create_extreme_planes() {
    let face = map::RoofFace { vertices: vec![[100.0, 100.0, 3.0], [101.0, 100.0001, 3.501], [102.0, 100.0, 4.0], [110.0, 100.0, 8.0], [110.0, 110.0, 8.0], [100.0, 110.0, 3.0]] };
    for p in [area::Vec2::new(102.0, 105.0), area::Vec2::new(108.0, 108.0)] {
        assert!((face.height_at(p).unwrap() - (3.0 + 0.5 * (p.x - 100.0))).abs() < 0.001);
    }
}

#[test]
fn roof_edges_cover_centimeter_rounded_building_outlines() {
    let face = map::RoofFace { vertices: vec![[10.004, 10.004, 3.0], [20.004, 10.004, 8.0], [20.004, 20.004, 8.0], [10.004, 20.004, 3.0]] };
    for p in [area::Vec2::new(10.0, 10.0), area::Vec2::new(10.0, 15.0), area::Vec2::new(15.0, 20.0)] {
        assert!(face.height_at(p).is_some());
    }
    assert!(face.height_at(area::Vec2::new(9.9, 15.0)).is_none());
}

#[test]
fn measured_building_ground_keeps_source_vertical_datum_and_is_idempotent() {
    let mut m = bare();
    let mut b = Building::new(BuildingKind::House, vec![Vec2::new(5.0, 5.0), Vec2::new(15.0, 5.0), Vec2::new(15.0, 15.0), Vec2::new(5.0, 15.0)], 6.0);
    b.ground_elevation_m = Some(102.25);
    b.roof.shape = RoofShape::Flat;
    m.buildings.push(b);
    m.interiors.push(map::Interior { building: 0, levels: vec![map::Level { kind: map::LevelKind::Storey, floor_z: 0.1, ceiling_z: 2.8 }], rooms: vec![], walls: vec![], passages: vec![], furniture: vec![], stashes: vec![], windows: vec![] });
    for _ in 0..2 {
        m.place_on_terrain();
        assert!((m.buildings[0].base_m - 2.25).abs() < 0.001);
        assert!((m.interiors[0].levels[0].floor_z - 2.35).abs() < 0.001);
        assert!((map::roof_height(&m.buildings[0], Vec2::new(10.0, 10.0)) - 8.25).abs() < 0.001);
    }
}

#[test]
fn inferred_roof_completion_never_overrides_observed_faces() {
    let mut b = Building::new(BuildingKind::House, vec![Vec2::new(0.0, 0.0), Vec2::new(4.0, 0.0), Vec2::new(4.0, 4.0), Vec2::new(0.0, 4.0)], 6.0);
    b.base_m = 2.0;
    b.roof_faces.push(map::RoofFace { vertices: vec![[0.0, 0.0, 6.0], [2.0, 0.0, 8.0], [2.0, 4.0, 8.0], [0.0, 4.0, 6.0]] });
    b.roof_completion.push(map::RoofFace { vertices: vec![[0.0, 0.0, 7.0], [4.0, 0.0, 7.0], [4.0, 4.0, 7.0], [0.0, 4.0, 7.0]] });
    assert!((map::roof_height(&b, Vec2::new(0.5, 2.0)) - 8.5).abs() < 0.001);
    assert!((map::roof_height(&b, Vec2::new(3.0, 2.0)) - 9.0).abs() < 0.001);
}

#[test]
fn masonry_base_blocks_lower_gaps_but_preserves_upper_apertures_and_gates() {
    let mut m = bare();
    m.terrain = None;
    let mut fence = map::Fence::of(vec![Vec2::new(5.0, 0.0), Vec2::new(5.0, 15.0)], 1.8, map::FenceMaterial::Metal);
    fence.base = Some(area::BarrierBase { height_m: 0.6, material: area::BarrierMaterial::Stone, colour: None });
    m.fences.push(fence);
    let w = World3D::build(&m);
    let t = Traits { length_cm: 50.0, mass_kg: 4.0, girth_mult: 1.0, lean: 1.0, vigor: 1.0, squeeze_cm: 8.0, take_off_ms: 4.0, run_up_ms: 1.0, walk_ms: 1.0, run_ms: 3.0, abilities: vec![] };
    assert!(w.inside_wall(Vec3::new(5.0, 5.0, 0.3)));
    assert!(!w.inside_wall(Vec3::new(5.0, 5.0, 0.9)));
    assert!(!w.see_through_fits(&t, &m.fences[0]));
    assert!((w.stand_height(&t, Vec2::new(5.0, 5.0), 0.9) - 0.6).abs() < 0.001);
    m.openings.push(map::Opening { source: map::Source::Generated, fence: 0, s0: 4.0, s1: 6.0, bottom_cm: 0.0, top_cm: 180.0, kind: map::OpeningKind::Gap });
    assert!(!World3D::build(&m).inside_wall(Vec3::new(5.0, 5.0, 0.3)));
}

#[test]
fn horizontal_and_vertical_fence_gaps_have_distinct_clearance() {
    let mut m = bare();
    m.terrain = None;
    let mut fence = map::Fence::of(vec![Vec2::new(5.0, 0.0), Vec2::new(5.0, 15.0)], 1.8, map::FenceMaterial::Wood);
    let t = Traits { length_cm: 50.0, mass_kg: 4.0, girth_mult: 1.0, lean: 1.0, vigor: 1.0, squeeze_cm: 8.0, take_off_ms: 4.0, run_up_ms: 1.0, walk_ms: 1.0, run_ms: 3.0, abilities: vec![] };
    for (form, passable) in [(area::BarrierForm::Panel, false), (area::BarrierForm::Slat, false), (area::BarrierForm::Rail, true), (area::BarrierForm::Picket, true), (area::BarrierForm::ChainLink, false)] {
        fence.form = Some(form);
        m.fences = vec![fence.clone()];
        assert_eq!(World3D::build(&m).see_through_fits(&t, &fence), passable, "{form:?}");
    }
}

#[test]
fn asymmetric_road_space_uses_actual_parking_orientation_and_both_cycle_sides() {
    let mut w = map::Way::new(vec![Vec2::new(0.0, 0.0), Vec2::new(20.0, 0.0)], 16.0);
    w.parking_left = Some(map::ParkingKind::Diagonal);
    w.parking_right = Some(map::ParkingKind::Parallel);
    w.cycle_lane_sides = Some(map::Sides::Both);
    let (right, left) = w.travel_bounds();
    assert!((right + 8.0 - map::parking_depth(map::ParkingKind::Parallel) - map::CYCLE_LANE_WIDTH_M).abs() < 0.001);
    assert!((8.0 - left - map::parking_depth(map::ParkingKind::Diagonal) - map::CYCLE_LANE_WIDTH_M).abs() < 0.001);
    assert!(left.abs() < right.abs());
}

#[test]
fn shared_body_spawn_and_motion_preserve_ground_below_the_vertical_reference() {
    let mut m = bare();
    m.terrain.as_mut().unwrap().reference_m = 110.0;
    m.spawn = Vec2::new(2.0, 2.0);
    m.place_on_terrain();
    let mut w = sim::World::new(1, sim::species::Species::Raccoon, &m, sim::clock::Clock::starting_at_hour(12)).unwrap();
    let player = w.shared.player;
    assert!(w.shared.bodies[&player].z < -9.0);
    assert_eq!(w.shared.bodies[&player].z, w.shared.movers.drivers[&player].body.pos.z);
    w.shared.movers.step(&mut w.shared.bodies);
    assert!(w.shared.bodies[&player].z < -9.0);
    assert_eq!(w.shared.bodies[&player].z, w.shared.movers.drivers[&player].body.pos.z);
}

#[test]
fn a_body_under_a_floor_cannot_step_up_through_it() {
    let mut m = bare();
    m.terrain = None;
    let mut b = Building::new(BuildingKind::Shed, vec![Vec2::new(5.0, 5.0), Vec2::new(8.0, 5.0), Vec2::new(8.0, 8.0), Vec2::new(5.0, 8.0)], 2.4);
    b.roof.shape = RoofShape::Flat;
    let outline = b.footprint.clone();
    m.buildings.push(b);
    let vent = map::Passage { kind: map::PassageKind::CrawlVent, a: Vec2::new(4.85, 6.5), b: Vec2::new(5.4, 6.5), half_width_m: 0.3, bottom_z: 0.0, rise_m: 0.0, headroom_m: 0.24, gap_w_cm: 60.0, gap_h_cm: 24.0 };
    let levels = vec![map::Level { kind: map::LevelKind::Crawlspace, floor_z: 0.0, ceiling_z: 0.24 }, map::Level { kind: map::LevelKind::Storey, floor_z: 0.3, ceiling_z: 2.2 }];
    let rooms = vec![map::Room { level: 0, kind: map::RoomKind::Crawlspace, outline: outline.clone() }, map::Room { level: 1, kind: map::RoomKind::Storage, outline }];
    m.interiors.push(map::Interior { building: 0, levels, rooms, walls: vec![], passages: vec![vent], furniture: vec![], stashes: vec![], windows: vec![] });
    let w = World3D::build(&m);
    let t = Traits { length_cm: 80.0, mass_kg: 7.0, girth_mult: 1.0, lean: 1.0, vigor: 1.0, squeeze_cm: 10.0, take_off_ms: 4.0, run_up_ms: 1.0, walk_ms: 1.0, run_ms: 4.0, abilities: vec![] };
    assert!(w.passage_fits(&t, &w.map().interiors[0].passages[0]) && t.step_up_m() >= 0.3, "the test animal must fit the vent and be able to step up 0.3 m");
    let mut body = Body::new(&w, &t, Vec2::new(3.5, 6.5)).unwrap();
    let mut under = false;
    for k in 0..300 {
        step_body(&w, &t, &mut body, &Intent { vel: Vec2::new(t.walk_ms, 0.0), ..Intent::default() }, 1.0 / 60.0).unwrap();
        under |= body.pos.x > 5.6;
        assert!(body.pos.x < 5.2 || body.pos.z < 0.2, "the body came up through the shed floor at {:?} after {k} steps", body.pos);
    }
    assert!(under, "the body never got under the shed: {:?}", body.pos);
}

#[test]
fn a_jumping_body_cannot_get_through_a_house_wall_or_a_closed_door() {
    let mut m = bare();
    m.terrain = None;
    let mut b = Building::new(BuildingKind::House, vec![Vec2::new(5.0, 5.0), Vec2::new(15.0, 5.0), Vec2::new(15.0, 15.0), Vec2::new(5.0, 15.0)], 6.0);
    b.roof.shape = RoofShape::Flat;
    m.buildings.push(b);
    let gap = map::Passage { kind: map::PassageKind::DoorGap, a: Vec2::new(4.85, 10.0), b: Vec2::new(5.37, 10.0), half_width_m: 0.42, bottom_z: 0.5, rise_m: 0.0, headroom_m: 0.02, gap_w_cm: 84.0, gap_h_cm: 2.0 };
    m.interiors.push(map::Interior { building: 0, levels: vec![map::Level { kind: map::LevelKind::Storey, floor_z: 0.5, ceiling_z: 3.0 }], rooms: vec![], walls: vec![], passages: vec![gap], furniture: vec![], stashes: vec![], windows: vec![] });
    let w = World3D::build(&m);
    let t = Traits { length_cm: 80.0, mass_kg: 7.0, girth_mult: 1.0, lean: 1.0, vigor: 1.0, squeeze_cm: 10.0, take_off_ms: 4.0, run_up_ms: 1.0, walk_ms: 1.0, run_ms: 4.0, abilities: vec![] };
    for y in [8.0, 10.0] {
        let mut body = Body::new(&w, &t, Vec2::new(3.0, y)).unwrap();
        for k in 0..240 {
            step_body(&w, &t, &mut body, &Intent { vel: Vec2::new(t.run_ms, 0.0), dir: Vec2::new(1.0, 0.0), run: true, jump: k % 6 == 0, ..Intent::default() }, 1.0 / 60.0).unwrap();
            assert!(body.pos.x < 5.25 || body.pos.z > 5.0, "the body is inside the house at {:?} after {k} steps", body.pos);
        }
    }
}

#[test]
fn wetland_and_yard_surfaces_affect_cover_and_noise() {
    let mut m = bare();
    m.terrain = None;
    m.areas.push(map::Area::new(map::AreaKind::Wetland, vec![Vec2::new(0.0, 0.0), Vec2::new(8.0, 0.0), Vec2::new(8.0, 8.0), Vec2::new(0.0, 8.0)]));
    m.yard_objects.push(map::YardObject { kind: map::YardKind::Driveway, outline: vec![Vec2::new(10.0, 0.0), Vec2::new(16.0, 0.0), Vec2::new(16.0, 6.0), Vec2::new(10.0, 6.0)], height_m: 0.0, source: map::Source::Observed, colour: None, surface: Some(area::StreetSurface::Gravel) });
    m.yard_objects.push(map::YardObject { kind: map::YardKind::Driveway, outline: vec![Vec2::new(20.0, 0.0), Vec2::new(26.0, 0.0), Vec2::new(26.0, 6.0), Vec2::new(20.0, 6.0)], height_m: 0.0, source: map::Source::Observed, colour: None, surface: Some(area::StreetSurface::Concrete) });
    m.build_index();
    let wet = Vec2::new(4.0, 4.0);
    let gravel = Vec2::new(13.0, 3.0);
    let concrete = Vec2::new(23.0, 3.0);
    assert_eq!(m.footing(wet).cover, map::Cover::Wetland);
    assert!(map::Cover::Wetland.soft());
    assert!(sim::humans::senses::surface_noise(&m, wet) > 1.0);
    assert!(sim::humans::senses::surface_noise(&m, gravel) > sim::humans::senses::surface_noise(&m, concrete));
}

#[test]
fn canopy_hottub_fountain_wires_and_holes_have_sim_parity() {
    let mut m = bare();
    m.terrain = None;
    let sq = |x: f32, y: f32, s: f32| vec![Vec2::new(x, y), Vec2::new(x + s, y), Vec2::new(x + s, y + s), Vec2::new(x, y + s)];
    let mut b = Building::new(BuildingKind::House, sq(5.0, 5.0, 12.0), 6.0);
    b.holes.push(sq(9.0, 9.0, 4.0));
    m.buildings.push(b);
    m.yard_objects.push(map::YardObject { kind: map::YardKind::Canopy, outline: sq(25.0, 5.0, 4.0), height_m: 2.8, source: map::Source::Observed, colour: None, surface: None });
    m.yard_objects.push(map::YardObject { kind: map::YardKind::HotTub, outline: sq(35.0, 5.0, 2.5), height_m: 0.9, source: map::Source::Observed, colour: None, surface: None });
    m.props.push(map::Prop { kind: map::PropKind::Fixture(map::FixtureKind::Fountain), pos: Vec2::new(45.0, 6.0) });
    m.wires.push(map::Wire { points: vec![Vec2::new(50.0, 5.0), Vec2::new(60.0, 5.0)], height_m: 6.0, heights_m: Vec::new(), service_drop: false, kind: map::WireKind::Power });
    m.build_index();

    assert!(!m.is_blocked(Vec2::new(11.0, 11.0)));
    assert!(m.is_blocked(Vec2::new(6.0, 6.0)));
    assert!(!m.is_blocked(Vec2::new(27.0, 7.0)));
    let w = World3D::build(&m);
    let t = Traits { length_cm: 50.0, mass_kg: 4.0, girth_mult: 1.0, lean: 1.0, vigor: 1.0, squeeze_cm: 8.0, take_off_ms: 4.0, run_up_ms: 1.0, walk_ms: 1.0, run_ms: 3.0, abilities: vec![] };
    assert!(w.wet(&t, Vec2::new(36.25, 6.25)) > 0.0);
    assert!(w.wet(&t, Vec2::new(45.0, 6.0)) > 0.0);
    let solids = m.solids();
    assert!(solids.iter().any(|s| matches!(s.owner, map::Owner::Wire(0))));
    let canopy_roof = solids.iter().find(|s| matches!(s.owner, map::Owner::Yard(0)) && s.lo > 2.0);
    assert!(canopy_roof.is_some());
}
