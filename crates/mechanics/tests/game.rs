use mechanics::{Command, Gait, Play, SimConfig};
use sim::map::Vec2;
use sim::motion::judge::{judge, Grip, LinkKind};
use sim::motion::{AgeStage, Individual, Traits};
use sim::species::{species_db, Species};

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
