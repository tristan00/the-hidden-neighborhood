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
