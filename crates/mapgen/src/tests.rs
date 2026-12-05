use area::{Area, Known, Place, Vec2};

fn empty() -> Area {
    Area { schema: area::SCHEMA.into(), place: Place { lat: 52.0, lon: -1.0, size_m: 80.0, region: "uk_ireland".into(), country: Some("GB".into()), attribution: String::new(), ..Default::default() }, known: Known::default(), terrain: None, streets: Vec::new(), ground: Vec::new(), properties: Vec::new(), buildings: Vec::new(), barriers: Vec::new(), trees: Vec::new(), fixtures: Vec::new(), features: Vec::new(), businesses: Vec::new(), ..Default::default() }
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
fn empty_descriptor_still_produces_valid_map() {
    let m = crate::gamify_area(&empty(), 7).unwrap();
    assert!(m.buildings.is_empty());
    assert!(m.roads.is_empty());
    assert!(m.things.is_empty());
    assert!(m.props.is_empty());
    assert!(m.validate().is_ok());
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
    stepped.parts.push(area::BuildingPart { outline: rect(116.0, 32.0, 8.0, 10.0), storeys: Some(2.0), base_m: Some(0.0), top_m: Some(6.4), roof: Default::default(), wall: None, wall_colour: None });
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
    hole_shop.parts.push(area::BuildingPart { outline: rect(140.0, 105.0, 8.0, 6.0), storeys: Some(3.0), base_m: Some(0.0), top_m: Some(11.6), roof: Default::default(), wall: None, wall_colour: None });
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
fn import_validates_malformed_inputs_and_preserves_barrier_kinds_and_country() {
    let mut a = empty();
    a.place.lat = 51.5;
    a.place.lon = -0.12;
    a.place.region = "uk_ireland".into();
    a.place.country = Some("GB".into());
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
        parts: vec![area::BuildingPart { outline: rect(21.0, 16.0, 4.0, 4.0), storeys: Some(1.0), base_m: Some(5.0), top_m: Some(3.0), roof: Default::default(), wall: None, wall_colour: None }],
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
        b2.parts.push(BuildingPart { outline: rect(40.0, 22.0, 8.0, 12.0), storeys: 2.0, base_m: 0.0, top_m: 6.8, roof: Roof::default(), wall: None, wall_colour: None });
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

#[test]
fn level_plan_roof_storeys_reconciliation_and_mixed_use_apartments_pass_audit() {
    let mut a = empty();
    a.place.size_m = 180.0;
    a.streets.push(area::Street {
        kind: area::StreetKind::Road,
        line: vec![Vec2::new(5.0, 20.0), Vec2::new(175.0, 20.0)],
        width_m: Some(8.0),
        paved: true,
        ..Default::default()
    });
    a.buildings.push(area::Building {
        id: "roof_house".into(),
        kind: area::BuildingKind::House,
        footprint: rect(12.0, 30.0, 12.0, 9.0),
        eaves_m: Some(3.6),
        ridge_m: Some(6.2),
        storeys: Some(2.0),
        basement: Some(false),
        roof: area::Roof { shape: Some(area::RoofShape::Gable), ..Default::default() },
        ..Default::default()
    });
    a.buildings.push(area::Building {
        id: "roof_lvl".into(),
        kind: area::BuildingKind::House,
        footprint: rect(30.0, 30.0, 12.0, 9.0),
        eaves_m: Some(6.0),
        ridge_m: Some(8.8),
        storeys: Some(2.0),
        basement: Some(false),
        roof: area::Roof { shape: Some(area::RoofShape::Gable), levels: Some(1.0), ..Default::default() },
        ..Default::default()
    });
    a.buildings.push(area::Building {
        id: "tight_base".into(),
        kind: area::BuildingKind::House,
        footprint: rect(48.0, 30.0, 11.0, 9.0),
        eaves_m: Some(5.0),
        ridge_m: Some(7.0),
        storeys: Some(2.0),
        basement: Some(true),
        roof: area::Roof { shape: Some(area::RoofShape::Gable), ..Default::default() },
        ..Default::default()
    });
    a.buildings.push(area::Building {
        id: "over_osm".into(),
        kind: area::BuildingKind::House,
        footprint: rect(66.0, 30.0, 10.0, 8.0),
        eaves_m: Some(3.2),
        ridge_m: Some(4.0),
        storeys: Some(4.0),
        basement: Some(false),
        roof: area::Roof { shape: Some(area::RoofShape::Gable), ..Default::default() },
        ..Default::default()
    });
    a.buildings.push(area::Building {
        id: "under_apt".into(),
        kind: area::BuildingKind::Apartments,
        footprint: rect(82.0, 30.0, 18.0, 14.0),
        eaves_m: Some(12.0),
        ridge_m: Some(12.0),
        storeys: Some(1.0),
        basement: Some(false),
        roof: area::Roof { shape: Some(area::RoofShape::Flat), ..Default::default() },
        ..Default::default()
    });
    a.buildings.push(area::Building {
        id: "mixed_apt".into(),
        kind: area::BuildingKind::Apartments,
        footprint: rect(108.0, 30.0, 20.0, 16.0),
        eaves_m: Some(18.0),
        ridge_m: Some(18.0),
        storeys: Some(6.0),
        basement: Some(true),
        roof: area::Roof { shape: Some(area::RoofShape::Flat), ..Default::default() },
        ..Default::default()
    });
    a.businesses.push(area::Business {
        building: "mixed_apt".into(),
        name: "Corner Cafe".into(),
        brand: String::new(),
        brand_wikidata: String::new(),
        category: area::Category::Cafe,
        hours: None,
        brand_colour: None,
        secondary_colour: None,
        cuisine: None,
        entrance: None,
        outdoor_seating: false,
        drive_through: false,
        takeaway: false,
    });
    a.buildings.push(area::Building {
        id: "tall_gar".into(),
        kind: area::BuildingKind::Garage,
        footprint: rect(136.0, 30.0, 6.0, 6.0),
        eaves_m: Some(5.5),
        ridge_m: Some(6.5),
        storeys: Some(2.0),
        roof: area::Roof { shape: Some(area::RoofShape::Gable), ..Default::default() },
        ..Default::default()
    });
    a.features.push(area::Feature { kind: area::FeatureKind::Driveway, outline: rect(136.5, 24.0, 5.0, 6.2), height_m: None, colour: None, surface: None });

    let m = crate::gamify_area(&a, 23).unwrap();
    let mut checks = Vec::new();
    crate::audit::interiors::interiors(&m, &mut checks);
    for c in &checks {
        assert!(c.pass, "{}: {}", c.name, c.value);
    }
    for it in &m.interiors {
        let b = &m.buildings[it.building as usize];
        let int_storeys = it.levels.iter().filter(|l| l.kind == sim::map::LevelKind::Storey).count();
        assert_eq!(b.storey_count() as usize, int_storeys, "storey mismatch on {:?}", b.kind);
    }
    let find_at = |x: f32, y: f32| {
        m.buildings.iter().position(|b| (sim::map::centroid(&b.footprint).x - x).abs() < 3.0 && (sim::map::centroid(&b.footprint).y - y).abs() < 3.0).unwrap()
    };
    assert_eq!(m.buildings[find_at(18.0, 34.5)].storey_count(), 2);
    assert_eq!(m.buildings[find_at(36.0, 34.5)].storey_count(), 3);
    assert_eq!(m.buildings[find_at(53.5, 34.5)].storey_count(), 2);
    assert_eq!(m.buildings[find_at(71.0, 34.0)].storey_count(), 1);
    assert_eq!(m.buildings[find_at(91.0, 37.0)].storey_count(), 4);
    assert_eq!(m.buildings[find_at(139.0, 33.0)].storey_count(), 1);

    let mix_bi = find_at(118.0, 38.0);
    let mix_it = m.interior_of(mix_bi).unwrap();
    assert_eq!(m.buildings[mix_bi].storey_count(), 6);
    let g_li = mix_it.levels.iter().position(|l| l.kind == sim::map::LevelKind::Storey).unwrap();
    let g_floor = mix_it.levels[g_li].floor_z;
    assert!(mix_it.rooms.iter().any(|r| r.level as usize == g_li && r.kind == sim::map::RoomKind::Public));
    assert!(mix_it.windows.iter().any(|w| w.level as usize == g_li && w.is_storefront(g_floor)));
    let u_li = g_li + 1;
    let upper_rooms: Vec<sim::map::RoomKind> = mix_it.rooms.iter().filter(|r| r.level as usize == u_li).map(|r| r.kind).collect();
    assert!(upper_rooms.contains(&sim::map::RoomKind::Hall));
    assert!(upper_rooms.contains(&sim::map::RoomKind::Living));
    assert!(upper_rooms.contains(&sim::map::RoomKind::Kitchen));
    assert!(upper_rooms.contains(&sim::map::RoomKind::Bedroom));
    assert!(upper_rooms.contains(&sim::map::RoomKind::Bathroom));

    let png = crate::floorplan::sheet_png(&m, &[mix_bi]);
    let w = u32::from_be_bytes(png[16..20].try_into().unwrap());
    let h = u32::from_be_bytes(png[20..24].try_into().unwrap());
    assert!(w < h * 3, "6-storey floorplan should be a compact grid, got {w}x{h}");
}
