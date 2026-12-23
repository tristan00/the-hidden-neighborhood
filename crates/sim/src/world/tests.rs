use super::*;
    use map::game::{GameLayer, Home, Resident, Roads, Walkway};
    use map::schema::{Building, Door, Map, Meta, Tree};
    use std::path::PathBuf;

    fn init_defs() {
        map::defs::init(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
    }

    fn neighborhood_world() -> (Map, GameLayer) {
        init_defs();
        let b0 = Building {
            rings: vec![vec![[-20.0, -10.0], [-10.0, -10.0], [-10.0, 0.0], [-20.0, 0.0], [-20.0, -10.0]]],
            eave: 4.0,
            ridge: 5.5,
            doors: vec![Door { p: [-10.0, -5.0], dir: [1.0, 0.0], width: 1.0, height: 2.1, kind: "front".into(), inferred: false, filled_by: String::new() }],
            ..Building::default()
        };
        let b1 = Building {
            rings: vec![vec![[10.0, -10.0], [20.0, -10.0], [20.0, 0.0], [10.0, 0.0], [10.0, -10.0]]],
            eave: 4.0,
            ridge: 5.5,
            doors: vec![Door { p: [10.0, -5.0], dir: [-1.0, 0.0], width: 1.0, height: 2.1, kind: "front".into(), inferred: false, filled_by: String::new() }],
            ..Building::default()
        };
        let map = Map {
            meta: Meta { lat: 28.34, lon: 0.0, half_size: 80.0, label: "test".into(), ..Meta::default() },
            buildings: vec![b0, b1],
            trees: vec![Tree {
                p: [2.0, 8.0],
                height: 9.0,
                crown: 5.0,
                crown_base: 3.5,
                leaf: "broadleaf".into(),
                species: String::new(),
                genus: String::new(),
                leaf_cycle: String::new(),
                trunk: 0.4,
                form: String::new(),
                form_from: String::new(),
                profile: vec![],
                source: String::new(),
                inferred: false,
                filled_by: String::new(),
            }],
            ..Map::default()
        };
        let layer = GameLayer {
            homes: vec![
                Home {
                    building: 0,
                    door: [-10.0, -5.0],
                    kerb: [-4.0, -5.0],
                    residents: vec![
                        Resident { role: "commuter".into(), age: 34, ..Resident::default() },
                        Resident { role: "at_home".into(), age: 32, ..Resident::default() },
                        Resident { role: "dog".into(), name: "Rex".into(), age: 0, ..Resident::default() },
                        Resident { role: "cat".into(), name: "Milo".into(), age: 0, ..Resident::default() },
                    ],
                    ..Home::default()
                },
                Home {
                    building: 1,
                    door: [10.0, -5.0],
                    kerb: [4.0, -5.0],
                    residents: vec![
                        Resident { role: "senior".into(), age: 72, ..Resident::default() },
                        Resident { role: "shift".into(), age: 29, ..Resident::default() },
                    ],
                    ..Home::default()
                },
            ],
            roads: Roads {
                walkways: vec![
                    Walkway { line: vec![[-30.0, -5.0], [30.0, -5.0]], ..Walkway::default() },
                    Walkway { line: vec![[-30.0, 12.0], [30.0, 12.0]], ..Walkway::default() },
                ],
                ..Roads::default()
            },
            ..GameLayer::default()
        };
        (map, layer)
    }

    #[test]
    fn apartment_noise_stays_in_the_home_but_intruders_are_heard() {
        let (map, mut layer) = neighborhood_world();
        layer.homes[1].building = 0;
        layer.homes[1].unit = 1;
        layer.homes[1].door = layer.homes[0].door;
        let spec = Spec { start: "2026-06-15 14:00:00".into(), seed: 7, ..Spec::default() };
        let mut sim = Sim::new(map, layer, spec).unwrap();
        let listener = sim.agents.iter().position(|a| a.home == Some(1)).unwrap();
        let dog = sim.agents.iter().position(|a| a.role == "dog").unwrap();
        let p = sim.agents[listener].body.p;
        assert!(sim.separate_units(0, &sim.agents[listener], &sim.agents[dog]));
        assert!(!sim.separate_units(1, &sim.agents[listener], &sim.agents[dog]));
        sim.noises.push_back(Noise::new(p, Some(0), 85.0, 0.0, dog as u32, NoiseKind::Action, None, None, "bark"));
        let index = sim.agent_index.take().unwrap();
        let mut noises = sim.noise_index.take().unwrap();
        noises.sync(&sim.noises, sim.noise_base);
        let mut lux = vec![f64::NAN; sim.agents.len()];
        perceive::think(&mut sim, listener, None, &index, &noises, &mut lux);
        assert!(sim.agents[listener].mind.investigate.is_none());
        assert!(!sim.agents[listener].mind.aware.contains_key(&(dog as u32)));
        sim.agents[dog].home = None;
        perceive::think(&mut sim, listener, None, &index, &noises, &mut lux);
        assert!(sim.agents[listener].mind.investigate.is_some());
        assert!(sim.agents[listener].mind.aware.contains_key(&(dog as u32)));
    }

    #[test]
    fn shared_entrance_replays_keep_their_original_rules() {
        use crate::replay::log::{resume, Recorder};
        let (map, mut layer) = neighborhood_world();
        layer.homes[1].building = 0;
        layer.homes[1].unit = 1;
        layer.homes[1].door = layer.homes[0].door;
        let spec = Spec { start: "2026-06-15 07:30:00".into(), seed: 11, ..Spec::default() };
        let fresh = Recorder::of(map.clone(), layer.clone(), "test".into(), spec).unwrap();
        assert_eq!(fresh.sim.departures.len(), 1);
        for legacy in [false, true] {
            let text = if legacy { fresh.text().replacen("# sim log v2", "# sim log v1", 1) } else { fresh.text() };
            let mut rec = resume(map.clone(), layer.clone(), "test", &text).unwrap();
            assert_eq!(rec.sim.legacy_households, legacy);
            for _ in 0..80 {
                rec.step(&[]);
            }
            let restored = resume(map.clone(), layer.clone(), "test", &rec.text()).unwrap();
            assert_eq!(restored.sim.hash(), rec.sim.hash());
            assert_eq!(restored.text(), rec.text());
            assert_eq!(rec.sim.departures.values().any(|&at| at > 0.0), !legacy);
        }
    }

    #[test]
    fn adult_roles_match_and_pets_get_adult_ages_and_night_cat_prowls() {
        let (map, layer) = neighborhood_world();
        assert!(mind::names(&["adult".into()], "person", "commuter"));
        assert!(mind::names(&["adult".into()], "person", "at_home"));
        assert!(mind::names(&["adult".into()], "person", "shift"));
        assert!(mind::names(&["adult".into()], "person", "home_worker"));
        assert!(mind::names(&["adult".into()], "person", "student"));
        assert!(!mind::names(&["adult".into()], "person", "child"));
        assert!(!mind::names(&["adult".into()], "person", "dog"));

        let spec = Spec { start: "2026-06-15 00:30:00".into(), seed: 5, bare: false, ..Spec::default() };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        let dog = sim.agents.iter().find(|a| a.role == "dog").expect("dog");
        let cat = sim.agents.iter().find(|a| a.role == "cat").expect("cat");
        assert!(dog.body.t.age >= 1.5, "dog should not spawn at age 0");
        assert!(cat.body.t.age >= 1.5, "cat should not spawn at age 0");
        let cat_idx = cat.id as usize;
        for _ in 0..40 {
            sim.step(&[]);
        }
        assert_eq!(sim.activity_named(cat_idx), "roam", "cat should prowl at night instead of sleeping indoors");
        assert!(sim.agents[cat_idx].body.indoor.is_none());
    }

    #[test]
    fn neighbor_street_chat_and_dog_bark_encounters_trigger_cleanly() {
        let (map, layer) = neighborhood_world();
        let spec = Spec { start: "2026-06-15 14:00:00".into(), seed: 11, bare: false, ..Spec::default() };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        let p0 = sim.agents.iter().position(|a| a.role == "at_home").expect("p0");
        let p1 = sim.agents.iter().position(|a| a.role == "senior").expect("p1");
        sim.agents[p0].body.indoor = None;
        sim.agents[p0].body.p = [0.0, -5.0];
        sim.agents[p0].body.yaw = 0.0;
        sim.agents[p1].body.indoor = None;
        sim.agents[p1].body.p = [2.2, -5.0];
        sim.agents[p1].body.yaw = std::f64::consts::PI;
        sim.agents[p0].mind.next_think = 0.0;
        sim.agents[p1].mind.next_think = 0.0;
        sim.agent_index = Some(perceive::AgentIndex::build(&sim.agents, 8.0, sim.map.meta.half_size, sim.map.buildings.len()));
        let mut chatted = false;
        for _ in 0..60 {
            sim.step(&[]);
            if sim.agents[p0].mind.react.as_ref().is_some_and(|r| r.does == "chat") {
                chatted = true;
                break;
            }
        }
        assert!(chatted, "two outdoor neighbors facing each other should pause to chat");

        let dog = sim.agents.iter().position(|a| a.role == "dog").expect("dog");
        sim.agents[dog].body.indoor = None;
        sim.agents[dog].body.p = [-8.0, -5.0];
        sim.agents[dog].body.yaw = 0.0;
        sim.agents[p1].body.p = [-4.0, -5.0];
        sim.agents[p1].mind.react = None;
        sim.agents[dog].mind.react = None;
        sim.agents[dog].mind.next_think = 0.0;
        sim.agent_index = Some(perceive::AgentIndex::build(&sim.agents, 8.0, sim.map.meta.half_size, sim.map.buildings.len()));
        let mut barked = false;
        for _ in 0..60 {
            sim.step(&[]);
            if sim.noises.iter().any(|n| n.cue == "bark" && n.by == sim.agents[dog].id) {
                barked = true;
                break;
            }
        }
        assert!(barked, "yard dog should bark at unfamiliar passerby near its home: act={:?} react={:?} aware={:?} p={:?} p1={:?} p1_in={:?} p0={:?} next_call={}", sim.activity_named(dog), sim.agents[dog].mind.react, sim.agents[dog].mind.aware, sim.agents[dog].body.p, sim.agents[p1].body.p, sim.agents[p1].body.indoor, sim.agents[p0].body.p, sim.agents[dog].next_call);
    }

    #[test]
    fn squirrel_flees_ground_threat_toward_nearby_tree() {
        let (map, layer) = neighborhood_world();
        let spec = Spec {
            start: "2026-06-15 12:00:00".into(),
            seed: 19,
            bare: true,
            spawns: vec![
                Spawn { kind: "grey_squirrel".into(), at: [0.0, 2.0], age: 2.0, name: "Pip".into(), goal: None, gait: None },
                Spawn { kind: "dog".into(), at: [0.0, -1.0], age: 4.0, name: "Rex".into(), goal: None, gait: None },
            ],
            ..Spec::default()
        };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        sim.agents[0].base = [-45.0, -45.0];
        sim.agents[1].role = "dog".into();
        sim.agents[0].mind.threat = Some(sim.agents[1].id);
        sim.agents[0].mind.hide_until = 120.0;
        sim.agents[0].mind.next_think = 0.0;
        sim.step(&[]);
        let goal = sim.agents[0].mind.walker.as_ref().map(|w| w.goal).expect("squirrel fleeing");
        assert!(geom::dist(goal, [2.0, 8.0]) < 3.0, "squirrel should flee to nearby tree trunk instead of distant den, got {goal:?}");
        for _ in 0..240 {
            sim.step(&[]);
            if sim.agents[0].body.z > 1.5 {
                break;
            }
        }
        assert!(sim.agents[0].body.z > 1.5, "fleeing squirrel should physically climb up the tree trunk, z={}", sim.agents[0].body.z);
    }

    #[test]
    fn cat_escapes_dog_up_tree_and_hedgehog_curls_near_person() {
        let (map, layer) = neighborhood_world();
        let spec = Spec {
            start: "2026-06-15 12:00:00".into(),
            seed: 23,
            bare: true,
            spawns: vec![
                Spawn { kind: "cat".into(), at: [2.0, 4.0], age: 3.0, name: "Milo".into(), goal: None, gait: None },
                Spawn { kind: "dog".into(), at: [2.0, 0.0], age: 4.0, name: "Rex".into(), goal: None, gait: None },
            ],
            ..Spec::default()
        };
        let mut sim = Sim::new(map.clone(), layer.clone(), spec).expect("sim");
        sim.agents[0].role = "cat".into();
        sim.agents[0].base = [-40.0, -40.0];
        sim.agents[1].role = "dog".into();
        sim.agents[0].body.yaw = -std::f64::consts::FRAC_PI_2;
        sim.agents[1].body.yaw = std::f64::consts::FRAC_PI_2;
        sim.agents[0].mind.next_think = 0.0;
        sim.agents[1].mind.next_think = 0.0;
        let mut cat_climbed = false;
        for _ in 0..260 {
            sim.step(&[]);
            if sim.agents[0].body.z > 1.5 {
                cat_climbed = true;
                break;
            }
        }
        assert!(cat_climbed, "cat fleeing a dog should scramble up a nearby tree, z={}", sim.agents[0].body.z);

        let hspec = Spec {
            start: "2026-06-15 00:30:00".into(),
            seed: 29,
            bare: true,
            spawns: vec![
                Spawn { kind: "european_hedgehog".into(), at: [0.0, 0.0], age: 2.0, name: "Briar".into(), goal: None, gait: None },
                Spawn { kind: "person".into(), at: [2.0, 0.0], age: 35.0, name: "a passerby".into(), goal: None, gait: None },
            ],
            ..Spec::default()
        };
        let mut hsim = Sim::new(map, layer, hspec).expect("hsim");
        hsim.agents[0].body.yaw = 0.0;
        hsim.agents[0].mind.next_think = 0.0;
        let mut curled = false;
        for _ in 0..60 {
            hsim.step(&[]);
            if hsim.agents[0].pose(hsim.now()).0 == "curl" {
                curled = true;
                break;
            }
        }
        assert!(curled, "hedgehog should curl into spines when a person approaches closely");
    }

    #[test]
    fn store_hours_and_dog_walk_heel_work_cleanly() {
        let (days, hours) = parse_store_hours("Mo-Fr 09:00-18:00");
        let st = OpenStore { building: 1, door: [0.0, 0.0], days, hours, food: false };
        assert!(st.is_open(0, 10.0));
        assert!(!st.is_open(0, 20.0));
        assert!(!st.is_open(6, 12.0));

        let (map, mut layer) = neighborhood_world();
        layer.stores.push(map::game::Store {
            building: 1,
            name: "Corner Shop".into(),
            category: "shop".into(),
            hours: "Mo-Sa 08:00-20:00".into(),
            hours_from: "test".into(),
            door: [10.0, -5.0],
        });
        let spec = Spec { start: "2026-06-15 10:00:00".into(), seed: 31, bare: false, ..Spec::default() };
        let sim = Sim::new(map, layer, spec).expect("sim");
        assert!(!sim.open_stores.is_empty());
        assert!(sim.agents.iter().any(|a| a.role == "shopper"), "neighborhood with stores should spawn daytime shoppers");
    }

    #[test]
    fn dog_walk_coupling_dog_greet_tree_scold_cat_rain_and_twilight_stagger() {
        let (map, mut layer) = neighborhood_world();
        layer.things.push(map::game::Thing {
            kind: "bench".into(),
            p: [0.0, 4.0],
            from: "test".into(),
            ..map::game::Thing::default()
        });
        let rain_spec = Spec {
            start: "2026-06-15 00:30:00".into(),
            seed: 41,
            bare: false,
            weather: Some(Weather { air_c: 12.0, rain: true }),
            ..Spec::default()
        };
        let mut rsim = Sim::new(map.clone(), layer.clone(), rain_spec).expect("rsim");
        let cat_idx = rsim.agents.iter().position(|a| a.role == "cat").expect("cat");
        for _ in 0..40 {
            rsim.step(&[]);
        }
        assert_eq!(rsim.activity_named(cat_idx), "home", "household cat should shelter indoors in rain");
        assert!(!rsim.seat_spots.is_empty(), "outdoor benches should be indexed for sitting");

        let sq_t = Traits::of("grey_squirrel", 2.0, 1.0).unwrap();
        let active_near_dawn: Vec<bool> = (1u64..40).map(|s| choose::active_for_agent(0.0, &sq_t, s)).collect();
        assert!(
            active_near_dawn.iter().any(|&a| a) && active_near_dawn.iter().any(|&a| !a),
            "twilight emergence should stagger individuals near sunrise/sunset"
        );

        let dspec = Spec {
            start: "2026-06-15 12:00:00".into(),
            seed: 47,
            bare: true,
            spawns: vec![
                Spawn { kind: "dog".into(), at: [0.0, 0.0], age: 4.0, name: "Rex".into(), goal: None, gait: None },
                Spawn { kind: "dog".into(), at: [2.5, 0.0], age: 3.0, name: "Luna".into(), goal: None, gait: None },
            ],
            ..Spec::default()
        };
        let mut dsim = Sim::new(map.clone(), layer.clone(), dspec).expect("dsim");
        dsim.agents[0].role = "dog".into();
        dsim.agents[1].role = "dog".into();
        dsim.agents[0].body.yaw = 0.0;
        dsim.agents[1].body.yaw = std::f64::consts::PI;
        dsim.agents[0].mind.next_think = 0.0;
        dsim.agents[1].mind.next_think = 0.0;
        let mut greeted = false;
        for _ in 0..60 {
            dsim.step(&[]);
            if dsim.agents[0].mind.react.as_ref().is_some_and(|r| r.does == "greet")
                || dsim.agents[0].mind.greet_until > 0.0
            {
                greeted = true;
                break;
            }
        }
        assert!(greeted, "passing dogs should greet each other");

        let tspec = Spec {
            start: "2026-06-15 12:00:00".into(),
            seed: 53,
            bare: true,
            spawns: vec![
                Spawn { kind: "grey_squirrel".into(), at: [2.0, 5.5], age: 2.0, name: "Pip".into(), goal: None, gait: None },
                Spawn { kind: "dog".into(), at: [2.0, 2.5], age: 4.0, name: "Rex".into(), goal: None, gait: None },
            ],
            ..Spec::default()
        };
        let mut tsim = Sim::new(map, layer, tspec).expect("tsim");
        tsim.agents[0].base = [-45.0, -45.0];
        tsim.agents[1].role = "dog".into();
        tsim.agents[0].body.yaw = -std::f64::consts::FRAC_PI_2;
        tsim.agents[1].body.yaw = std::f64::consts::FRAC_PI_2;
        tsim.agents[0].mind.next_think = 0.0;
        tsim.agents[1].mind.next_think = 0.0;
        let mut scolded = false;
        let mut dog_barked = false;
        for _ in 0..460 {
            tsim.step(&[]);
            if tsim.agents[0].body.z > 1.5
                && tsim.noises.iter().any(|n| n.by == tsim.agents[0].id && n.kind == NoiseKind::Alarm)
            {
                scolded = true;
            }
            if tsim.agents[0].body.z > 1.5
                && tsim.agents[1].mind.react.as_ref().is_some_and(|r| r.does == "bark")
            {
                dog_barked = true;
            }
            if scolded && dog_barked {
                break;
            }
        }
        assert!(scolded, "treed squirrel should emit alarm scold from canopy");
        assert!(dog_barked, "dog should switch to barking up at treed squirrel");
    }

    #[test]
    fn animal_building_entry_via_cat_flap_open_store_and_door_gap() {
        init_defs();
        let house_ring = vec![[-10.0, -5.0], [0.0, -5.0], [0.0, 5.0], [-10.0, 5.0], [-10.0, -5.0]];
        let shop_ring = vec![[10.0, -5.0], [20.0, -5.0], [20.0, 5.0], [10.0, 5.0], [10.0, -5.0]];
        let mut map = Map {
            meta: Meta { lat: 51.5, lon: -0.1, half_size: 40.0, label: "entry_test".into(), ..Meta::default() },
            ..Map::default()
        };
        map.buildings.push(map::schema::Building {
            rings: vec![house_ring],
            eave: 4.0,
            ridge: 4.0,
            roof: "flat".into(),
            doors: vec![map::schema::Door { p: [0.0, 0.0], dir: [1.0, 0.0], width: 0.9, height: 2.0, kind: "front".into(), inferred: false, filled_by: String::new() }],
            openings: vec![map::layers::Opening {
                kind: "cat_flap".into(),
                edge: 1,
                along: 8.0,
                sill: 0.05,
                width: 0.18,
                height: 0.18,
                ..map::layers::Opening::default()
            }],
            ..map::schema::Building::default()
        });
        map.buildings.push(map::schema::Building {
            rings: vec![shop_ring],
            eave: 4.0,
            ridge: 4.0,
            roof: "flat".into(),
            shop: true,
            doors: vec![map::schema::Door { p: [10.0, 0.0], dir: [-1.0, 0.0], width: 1.2, height: 2.2, kind: "shop".into(), inferred: false, filled_by: String::new() }],
            ..map::schema::Building::default()
        });
        let mut layer = GameLayer::default();
        layer.stores.push(map::game::Store {
            building: 1,
            name: "Bakery".into(),
            category: "food_shop".into(),
            hours: "Mo-Su 09:00-18:00".into(),
            hours_from: "test".into(),
            door: [10.0, 0.0],
        });
        let spec = Spec { start: "2026-06-15 12:00:00".into(), seed: 71, bare: true, ..Spec::default() };
        let mut sim = Sim::new(map.clone(), layer.clone(), spec).expect("sim");

        let cat_t = Traits::of("cat", 3.0, 1.0).unwrap();
        let mut cat = Body::new(cat_t, [0.45, 3.0], 0.0);
        for _ in 0..40 {
            let _ = body::step(&mut cat, &Intent { dir: [-1.0, 0.0], gait: Some(Gait::Walk), jump: false, drop: false, enter: true }, &sim.solids, 0.05);
        }
        assert_eq!(cat.indoor, Some(0), "cat should enter building through cat_flap");

        let rat_t = Traits::of("brown_rat", 1.5, 1.0).unwrap();
        let mut rat = Body::new(rat_t, [0.35, 0.0], 0.0);
        for _ in 0..40 {
            let _ = body::step(&mut rat, &Intent { dir: [-1.0, 0.0], gait: Some(Gait::Walk), jump: false, drop: false, enter: true }, &sim.solids, 0.05);
        }
        assert_eq!(rat.indoor, Some(0), "brown rat should squeeze under closed door gap");

        let dog_t = Traits::of("dog", 4.0, 1.0).unwrap();
        let mut dog_closed = Body::new(dog_t.clone(), [0.6, 0.0], 0.0);
        for _ in 0..30 {
            let _ = body::step(&mut dog_closed, &Intent { dir: [-1.0, 0.0], gait: Some(Gait::Walk), jump: false, drop: false, enter: true }, &sim.solids, 0.05);
        }
        assert_eq!(dog_closed.indoor, None, "dog should be blocked by closed house door");

        assert!(sim.solids.is_store_open(1), "store should be open at 12:00");
        let mut dog_open = Body::new(dog_t.clone(), [9.4, 0.0], 0.0);
        for _ in 0..40 {
            let _ = body::step(&mut dog_open, &Intent { dir: [1.0, 0.0], gait: Some(Gait::Walk), jump: false, drop: false, enter: true }, &sim.solids, 0.05);
        }
        assert_eq!(dog_open.indoor, Some(1), "animal should enter store during open hours");

        sim.solids.set_store_open(1, false);
        let mut dog_after = Body::new(dog_t, [9.4, 0.0], 0.0);
        for _ in 0..30 {
            let _ = body::step(&mut dog_after, &Intent { dir: [1.0, 0.0], gait: Some(Gait::Walk), jump: false, drop: false, enter: true }, &sim.solids, 0.05);
        }
        assert_eq!(dog_after.indoor, None, "animal should be blocked from closed store after hours");
    }

    #[test]
    fn multi_storey_interior_stairs_stairwell_and_furniture_obbs() {
        init_defs();
        let ring = vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0], [0.0, 0.0]];
        let mut map = Map {
            meta: Meta { lat: 51.5, lon: -0.1, half_size: 30.0, label: "interior_test".into(), ..Meta::default() },
            ..Map::default()
        };
        map.buildings.push(map::schema::Building {
            rings: vec![ring.clone()],
            eave: 6.5,
            ridge: 6.5,
            roof: "flat".into(),
            doors: vec![map::schema::Door { p: [0.0, 5.0], dir: [-1.0, 0.0], width: 1.0, height: 2.0, kind: "front".into(), inferred: false, filled_by: String::new() }],
            ..map::schema::Building::default()
        });
        let mut table_attrs = BTreeMap::new();
        table_attrs.insert("w".into(), "1.6".into());
        table_attrs.insert("d".into(), "1.0".into());
        map.interiors.push(map::layers::Interior {
            building: 0,
            levels: vec![
                map::layers::Level {
                    z: 0.0,
                    height: 3.0,
                    outline: vec![ring.clone()],
                    walls: vec![map::layers::InnerWall { line: vec![[5.0, 0.0], [5.0, 10.0]], thickness: 0.15, ..map::layers::InnerWall::default() }],
                    stairs: vec![map::layers::Stair { from: [2.0, 2.0], to: [2.0, 7.0], width: 1.2, to_level: 1, rise: 3.0, ..map::layers::Stair::default() }],
                    furniture: vec![map::schema::Prop { kind: "table".into(), p: [7.5, 5.0], yaw: 0.0, height: 0.75, text: String::new(), source: String::new(), inferred: false, attrs: table_attrs, filled_by: String::new() }],
                    ..map::layers::Level::default()
                },
                map::layers::Level {
                    z: 3.0,
                    height: 3.0,
                    outline: vec![ring],
                    ..map::layers::Level::default()
                },
            ],
            ..map::layers::Interior::default()
        });
        let spec = Spec { start: "2026-06-15 12:00:00".into(), seed: 73, bare: true, ..Spec::default() };
        let sim = Sim::new(map, GameLayer::default(), spec).expect("sim");

        assert!((sim.interior_level(0, 0.1).unwrap().z - 0.0).abs() < 0.05);
        assert!((sim.interior_level(0, 3.1).unwrap().z - 3.0).abs() < 0.05);

        let cat_t = Traits::of("cat", 3.0, 1.0).unwrap();
        let mut wall_cat = Body::new(cat_t.clone(), [4.3, 5.0], 0.0);
        wall_cat.indoor = Some(0);
        for _ in 0..30 {
            let _ = body::step(&mut wall_cat, &Intent { dir: [1.0, 0.0], gait: Some(Gait::Walk), jump: false, drop: false, enter: false }, &sim.solids, 0.05);
        }
        assert!(wall_cat.p[0] < 5.0, "interior dividing wall should block walking through it");

        let mut stair_cat = Body::new(cat_t.clone(), [2.0, 2.1], 0.0);
        stair_cat.indoor = Some(0);
        for _ in 0..160 {
            let _ = body::step(&mut stair_cat, &Intent { dir: [0.0, 1.0], gait: Some(Gait::Walk), jump: false, drop: false, enter: false }, &sim.solids, 0.05);
        }
        assert!(stair_cat.z >= 2.7, "walking up interior stairs should climb to upper storey, got z={}", stair_cat.z);

        let rat_t = Traits::of("brown_rat", 1.5, 1.0).unwrap();
        let mut under_rat = Body::new(rat_t, [6.2, 5.0], 0.0);
        under_rat.indoor = Some(0);
        for _ in 0..160 {
            let _ = body::step(&mut under_rat, &Intent { dir: [1.0, 0.0], gait: Some(Gait::Walk), jump: false, drop: false, enter: false }, &sim.solids, 0.05);
        }
        assert!(under_rat.p[0] > 8.3, "brown rat should crawl underneath open_under table OBB, got x={}", under_rat.p[0]);

        let person_t = Traits::of(PERSON, 30.0, 1.0).unwrap();
        let mut blocked_person = Body::new(person_t, [6.0, 5.0], 0.0);
        blocked_person.indoor = Some(0);
        for _ in 0..40 {
            let _ = body::step(&mut blocked_person, &Intent { dir: [1.0, 0.0], gait: Some(Gait::Walk), jump: false, drop: false, enter: false }, &sim.solids, 0.05);
        }
        assert!(blocked_person.p[0] < 6.8, "person taller than table clearance should collide with table OBB, got x={}", blocked_person.p[0]);

        let mut jump_cat = Body::new(cat_t, [6.5, 5.0], 0.0);
        jump_cat.indoor = Some(0);
        let mut landed_on_table = false;
        for _ in 0..50 {
            let _ = body::step(&mut jump_cat, &Intent { dir: [1.0, 0.0], gait: Some(Gait::Walk), jump: true, drop: false, enter: false }, &sim.solids, 0.05);
            if jump_cat.mode == body::Mode::Ground && jump_cat.z >= 0.70 {
                landed_on_table = true;
                break;
            }
        }
        assert!(landed_on_table, "indoor cat should jump and land onto table top, got z={}", jump_cat.z);
    }

    #[test]
    fn underground_storm_drain_entry_traversal_sump_exit_and_underpass() {
        init_defs();
        let mut map = Map {
            meta: Meta { lat: 51.5, lon: -0.1, half_size: 35.0, label: "drain_test".into(), ..Meta::default() },
            ..Map::default()
        };
        map.barriers.push(map::schema::Barrier {
            line: vec![[0.0, -25.0], [0.0, 25.0]],
            height: 3.0,
            form: "wall".into(),
            ..map::schema::Barrier::default()
        });
        map.networks.push(map::layers::Network {
            kind: "storm_drain".into(),
            nodes: vec![
                map::layers::Node {
                    p: [-5.0, 0.0],
                    kind: "curb_inlet".into(),
                    z: -1.2,
                    radius: 0.45,
                    aperture_w: 0.50,
                    aperture_h: 0.20,
                    sump: 0.35,
                    barred: false,
                    facing: [-1.0, 0.0],
                },
                map::layers::Node {
                    p: [5.0, 0.0],
                    kind: "outfall".into(),
                    z: -1.4,
                    radius: 0.45,
                    aperture_w: 0.90,
                    aperture_h: 0.90,
                    sump: 0.0,
                    barred: false,
                    facing: [1.0, 0.0],
                },
            ],
            links: vec![map::layers::Link {
                a: 0,
                b: 1,
                kind: "trunk".into(),
                size: 0.65,
                from_z: -1.2,
                to_z: -1.4,
            }],
            ..map::layers::Network::default()
        });
        map.surfaces.push(map::schema::Surface {
            kind: "water".into(),
            rings: vec![vec![[-20.0, 12.0], [20.0, 12.0], [20.0, 18.0], [-20.0, 18.0], [-20.0, 12.0]]],
            ..map::schema::Surface::default()
        });
        map.underpasses.push(map::schema::Underpass {
            a: [0.0, 11.0],
            b: [0.0, 19.0],
            half_width: 1.5,
            floor_a_z: 0.0,
            floor_b_z: 0.0,
            clear_h: 2.4,
        });

        let spec = Spec { start: "2026-06-15 12:00:00".into(), seed: 79, bare: true, ..Spec::default() };
        let mut sim = Sim::new(map, GameLayer::default(), spec).expect("sim");

        let rat_t = Traits::of("brown_rat", 1.5, 1.0).unwrap();
        let mut rat = Body::new(rat_t.clone(), [-4.7, 0.0], 0.0);
        let mut swam_in_sump = false;
        let mut went_under = false;
        for _ in 0..80 {
            let _ = body::step(&mut rat, &Intent { dir: [1.0, 0.0], gait: Some(Gait::Walk), jump: false, drop: true, enter: false }, &sim.solids, 0.05);
            if sim.solids.in_drain(rat.p, rat.z) {
                went_under = true;
            }
            if rat.mode == body::Mode::Swim {
                swam_in_sump = true;
            }
        }
        assert!(went_under && rat.z < -0.5, "rat should descend into open storm drain, got z={}", rat.z);
        assert!(swam_in_sump, "rat should float/swim in deep storm drain sump");

        let mut shaft_rat = Body::new(rat_t.clone(), [-4.43, 0.0], -1.2);
        for _ in 0..160 {
            let _ = body::step(&mut shaft_rat, &Intent { dir: [0.0, 0.0], gait: Some(Gait::Still), jump: true, drop: false, enter: false }, &sim.solids, 0.05);
        }
        assert!(shaft_rat.z >= -0.05, "rat should climb vertical inlet shaft back to surface, got z={}", shaft_rat.z);

        let nav = sim.nav.as_mut().expect("nav");
        let rat_body = Body::new(rat_t, [-6.0, 0.0], 0.0);
        assert!(nav.can_reach(&rat_body, [-6.0, 0.0], [6.5, 0.0]), "nav should connect across wall via storm drain portal shortcut");

        assert!(!sim.solids.in_water_at([0.0, 15.0], 0.0), "underpass under water should stay dry");
        assert!(sim.solids.in_water_at([8.0, 15.0], 0.0), "surface river outside underpass should be wet");
    }

    #[test]
    fn overhead_wires_do_not_block_ground_nav_and_support_pole_snap() {
        init_defs();
        let mut map = Map {
            meta: Meta { lat: 51.5, lon: -0.1, half_size: 30.0, label: "wire_test".into(), ..Meta::default() },
            ..Map::default()
        };
        map.props.push(map::schema::Prop { kind: "utility_pole".into(), p: [-8.0, 0.0], yaw: 0.0, height: 9.5, text: String::new(), source: String::new(), inferred: false, attrs: BTreeMap::new(), filled_by: String::new() });
        map.props.push(map::schema::Prop { kind: "utility_pole".into(), p: [8.0, 0.0], yaw: 0.0, height: 9.5, text: String::new(), source: String::new(), inferred: false, attrs: BTreeMap::new(), filled_by: String::new() });
        map.wires.push(map::schema::Wire {
            line: vec![[-8.0, 0.0], [8.0, 0.0]],
            height: 9.5,
            heights: vec![9.5, 9.5],
            kind: "power".into(),
            ..map::schema::Wire::default()
        });
        let spec = Spec { start: "2026-06-15 12:00:00".into(), seed: 83, bare: true, ..Spec::default() };
        let mut sim = Sim::new(map, GameLayer::default(), spec).expect("sim");

        let person_t = Traits::of(PERSON, 30.0, 1.0).unwrap();
        let person = Body::new(person_t, [0.0, -5.0], 0.0);
        let nav = sim.nav.as_mut().expect("nav");
        let path = nav.path(&person, [0.0, -5.0], [0.0, 5.0]);
        assert!(path.is_some(), "overhead power wire at 9.5 m must NEVER block ground navigation");

        let (mid_z, mid_on) = sim.solids.floor([0.0, 0.0], 0.1, 9.8, None);
        assert!(mid_on.is_some() && mid_z < 9.45 && mid_z > 8.4, "catenary sag should dip wire midpoint below 9.5 m, got z={mid_z}");

        let sq_t = Traits::of("grey_squirrel", 2.0, 1.0).unwrap();
        let mut sq = Body::new(sq_t, [-8.4, 0.0], 0.0);
        for _ in 0..900 {
            let _ = body::step(&mut sq, &Intent { dir: [1.0, 0.0], gait: Some(Gait::Walk), jump: true, drop: false, enter: false }, &sim.solids, 0.05);
            if sq.on.is_some_and(|si| matches!(sim.solids.get(si).owner, crate::body::solids::Owner::Wire(_))) {
                break;
            }
        }
        assert!(
            sq.on.is_some_and(|si| matches!(sim.solids.get(si).owner, crate::body::solids::Owner::Wire(_))) && sq.z > 8.5,
            "squirrel climbing utility pole should snap onto attached overhead wire, got z={} mode={:?}",
            sq.z,
            sq.mode
        );
    }

    #[test]
    fn fence_holes_hedgehog_highway_and_passages_work() {
        init_defs();
        let mut map = Map {
            meta: Meta { lat: 51.5, lon: -0.1, half_size: 30.0, label: "hole_test".into(), ..Meta::default() },
            ..Map::default()
        };
        map.barriers.push(map::schema::Barrier {
            line: vec![[0.0, -25.0], [0.0, 25.0]],
            height: 1.8,
            form: "panel".into(),
            holes: vec![map::schema::FenceHole { at: 25.0, width: 0.13, bottom: 0.0, top: 0.13, kind: "hedgehog".into() }],
            ..map::schema::Barrier::default()
        });
        map.buildings.push(map::schema::Building {
            rings: vec![vec![[8.0, -10.0], [16.0, -10.0], [16.0, 10.0], [8.0, 10.0], [8.0, -10.0]]],
            eave: 6.0,
            ridge: 6.0,
            roof: "flat".into(),
            ..map::schema::Building::default()
        });
        map.passages.push(map::schema::Passage {
            a: [7.5, 0.0],
            b: [16.5, 0.0],
            width: 2.4,
            height: 2.6,
            building: Some(0),
        });
        let spec = Spec { start: "2026-06-15 12:00:00".into(), seed: 89, bare: true, ..Spec::default() };
        let mut sim = Sim::new(map, GameLayer::default(), spec).expect("sim");

        let hog_t = Traits::of("european_hedgehog", 2.0, 1.0).unwrap();
        let mut hog = Body::new(hog_t.clone(), [-0.6, 0.0], 0.0);
        for _ in 0..80 {
            let _ = body::step(&mut hog, &Intent { dir: [1.0, 0.0], gait: Some(Gait::Walk), jump: false, drop: false, enter: false }, &sim.solids, 0.05);
        }
        assert!(hog.p[0] > 0.3, "hedgehog should pass through 13 cm hedgehog hole in solid fence");

        let dog_t = Traits::of("dog", 4.0, 1.0).unwrap();
        let mut dog = Body::new(dog_t.clone(), [-0.6, 0.0], 0.0);
        for _ in 0..40 {
            let _ = body::step(&mut dog, &Intent { dir: [1.0, 0.0], gait: Some(Gait::Walk), jump: false, drop: false, enter: false }, &sim.solids, 0.05);
        }
        assert!(dog.p[0] < 0.0, "dog should be blocked by 13 cm hedgehog hole");

        let nav = sim.nav.as_mut().expect("nav");
        assert!(nav.can_reach(&Body::new(hog_t, [-2.0, 0.0], 0.0), [-2.0, 0.0], [2.0, 0.0]), "nav should route hedgehog through fence hole");
        assert!(nav.can_reach(&Body::new(dog_t, [6.0, 0.0], 0.0), [6.0, 0.0], [18.0, 0.0]), "nav should route through building passage");
    }

    fn hedge_world(spawns: Vec<Spawn>, player: Option<Spawn>) -> Sim {
        init_defs();
        let mut map = Map { meta: Meta { lat: 51.2, lon: -0.8, half_size: 40.0, label: "hedge_test".into(), ..Meta::default() }, ..Map::default() };
        map.barriers.push(map::schema::Barrier {
            line: vec![[-20.0, 0.0], [20.0, 0.0]],
            height: 2.1,
            form: "hedge".into(),
            thickness: Some(1.5),
            holes: vec![map::schema::FenceHole { at: 20.0, width: 0.3, bottom: 0.0, top: 0.25, kind: "hedgehog".into() }],
            ..map::schema::Barrier::default()
        });
        let spec = Spec { start: "2026-09-20 20:30:00".into(), seed: 5, spawns, player, ..Spec::default() };
        Sim::new(map, GameLayer::default(), spec).expect("sim")
    }

    fn wild(kind: &str, at: Pt) -> Spawn {
        Spawn { kind: kind.into(), at, age: 2.0, name: kind.into(), goal: None, gait: None }
    }

    #[test]
    fn thick_hedge_holes_are_open_and_a_hedge_foot_hedgehog_keeps_moving() {
        let mut sim = hedge_world(vec![wild("european_hedgehog", [4.0, -0.8])], None);
        let hog = sim.by_name("european_hedgehog").expect("hedgehog");
        let mut probe = sim.agents[hog].body.clone();
        probe.p = [0.0, -1.2];
        for _ in 0..120 {
            let _ = body::step(&mut probe, &Intent { dir: [0.0, 1.0], gait: Some(Gait::Walk), jump: false, drop: false, enter: false }, &sim.solids, 0.05);
        }
        assert!(probe.p[1] > 0.9, "a hedgehog must squeeze through the hedge's hedgehog hole, got {:?}", probe.p);
        let nav = sim.nav.as_mut().expect("nav");
        assert!(nav.can_reach(&probe, [0.0, -2.0], [0.0, 2.0]), "nav must route a hedgehog through the hole");
        let start = sim.agents[hog].body.p;
        let (mut moving_by, mut far) = (None, 0.0_f64);
        let t0 = sim.now();
        while sim.now() - t0 < 60.0 {
            sim.step(&[]);
            let a = &sim.agents[hog];
            if moving_by.is_none() && a.mind.act.is_some() && a.mind.walker.is_some() {
                moving_by = Some(sim.now() - t0);
            }
            far = far.max(geom::dist(a.body.p, start));
        }
        assert!(moving_by.is_some_and(|t| t <= 10.0), "the hedgehog must set off within 10 s: {moving_by:?}");
        assert!(far >= 5.0, "the hedgehog must cover at least 5 m in a minute: {far:.2} m");
    }

    #[test]
    fn awake_wild_animals_forage_and_never_stand_blank() {
        let mut sim = hedge_world(
            [("european_hedgehog", [6.0, -2.0]), ("brown_rat", [-6.0, -3.0]), ("red_fox", [-10.0, 5.0]), ("eurasian_badger", [10.0, 6.0])]
                .into_iter()
                .flat_map(|(kind, at)| [0.0, 1.0, 2.0].map(|k| Spawn { name: format!("{kind}{k}"), ..wild(kind, [at[0] + k * 3.0, at[1] - k * 1.5]) }))
                .collect(),
            None,
        );
        let wild_ids: Vec<usize> = (0..sim.agents.len()).filter(|&j| sim.agents[j].role.is_empty() && !sim.agents[j].body.t.person).collect();
        let forage = mind::def().activity.iter().position(|a| a.name == "nightly_forage").expect("nightly_forage row");
        let mut blank = vec![0.0; sim.agents.len()];
        let mut worst = 0.0_f64;
        let mut foraged = false;
        let t0 = sim.now();
        while sim.now() - t0 < 300.0 {
            sim.step(&[]);
            let now = sim.now();
            for &j in &wild_ids {
                let a = &sim.agents[j];
                if !a.present || a.sheltered || !choose::active_for_agent(sim.clock.sun(), &a.body.t, a.seed) {
                    blank[j] = 0.0;
                    continue;
                }
                foraged |= a.mind.act == Some(forage);
                let (pose, _) = a.mind.pose(now);
                if a.mind.act.is_none() && pose.is_empty() && a.body.speed < 0.05 {
                    blank[j] += sim.clock.dt;
                    worst = worst.max(blank[j]);
                } else {
                    blank[j] = 0.0;
                }
            }
        }
        assert!(foraged, "some awake animal must take up the nightly forage");
        assert!(worst <= 15.0, "an awake wild animal stood blank for {worst:.1} s");
    }

    #[test]
    fn a_wild_neighbour_gives_the_newcomer_one_short_look() {
        for (kind, want) in [("red_fox", "look"), ("european_hedgehog", "wary")] {
            let mut sim = hedge_world(vec![wild(kind, [-6.0, -6.0])], Some(wild("eurasian_badger", [-2.0, -6.0])));
            let n = sim.by_name(kind).expect("neighbour");
            let p = sim.player.expect("player");
            let pid = sim.agents[p].id;
            let at = sim.agents[n].body.p;
            sim.agents[n].body.yaw = 0.0;
            sim.agents[n].mind.aware.insert(pid, 1.5);
            sim.agents[n].mind.next_think = 0.0;
            let (mut episodes, mut longest, mut run, mut was, mut huffed) = (0, 0.0_f64, 0.0, false, false);
            let t0 = sim.now();
            while sim.now() - t0 < 80.0 {
                sim.agents[n].body.p = at;
                sim.agents[p].body.vel = [0.0, 0.0];
                sim.step(&[]);
                let on = sim.agents[n].mind.react.as_ref().is_some_and(|r| r.at == pid && r.does == want);
                if on {
                    run += sim.clock.dt;
                    longest = longest.max(run);
                    if !was {
                        episodes += 1;
                        huffed |= sim.noises.iter().any(|x| x.cue == "huff" && x.by == sim.agents[n].id);
                    }
                } else {
                    run = 0.0;
                }
                was = on;
            }
            assert_eq!(episodes, 1, "{kind} must {want} at the newcomer exactly once in 80 s");
            assert!(longest <= 4.6, "{kind}'s {want} lasts at most 4.6 s, got {longest:.1}");
            assert!(huffed, "{kind} huffs at the newcomer");
        }
    }

    #[test]
    fn a_neighbour_notices_a_badger_walking_past_five_metres_away() {
        let mut sim = hedge_world(vec![wild("european_hedgehog", [-6.0, -6.0])], Some(wild("eurasian_badger", [-16.0, -11.0])));
        let n = sim.by_name("european_hedgehog").expect("hedgehog");
        let p = sim.player.expect("player");
        let pid = sim.agents[p].id;
        let at = sim.agents[n].body.p;
        sim.agents[n].body.yaw = -std::f64::consts::FRAC_PI_2;
        let mut noticed = None;
        let t0 = sim.now();
        while sim.now() - t0 < 25.0 && sim.agents[p].body.p[0] < 6.0 {
            sim.agents[n].body.p = at;
            sim.step(&[Command::Steer { dir: [1.0, 0.0], gait: Gait::Walk }]);
            if noticed.is_none() && sim.agents[n].mind.react.as_ref().is_some_and(|r| r.at == pid && r.does == "wary") {
                noticed = Some(geom::dist(sim.agents[p].body.p, at));
            }
        }
        let d = noticed.expect("the hedgehog never noticed the badger walking past");
        assert!(d <= 7.5, "the hedgehog noticed the badger from {d:.1} m");
    }

    #[test]
    fn a_cat_warning_the_badger_gives_up_and_backs_off() {
        let mut sim = hedge_world(vec![wild("cat", [-7.0, -6.0])], Some(wild("eurasian_badger", [-2.2, -6.0])));
        let c = sim.by_name("cat").expect("cat");
        sim.agents[c].role = "cat".into();
        let p = sim.player.expect("player");
        let pid = sim.agents[p].id;
        sim.agents[c].body.yaw = 0.0;
        sim.agents[c].mind.aware.insert(pid, 1.5);
        sim.agents[c].mind.next_think = 0.0;
        let (mut warned, mut longest, mut run, mut closest, mut struck) = (false, 0.0_f64, 0.0, f64::MAX, false);
        let t0 = sim.now();
        while sim.now() - t0 < 40.0 {
            sim.agents[p].body.vel = [0.0, 0.0];
            sim.step(&[]);
            let r = sim.agents[c].mind.react.as_ref().filter(|r| r.at == pid);
            struck |= r.is_some_and(|r| matches!(r.does.as_str(), "chase" | "attack"));
            if r.is_some_and(|r| r.does == "warn") {
                warned = true;
                run += sim.clock.dt;
                longest = longest.max(run);
            } else {
                run = 0.0;
            }
            closest = closest.min(geom::dist(sim.agents[c].body.p, sim.agents[p].body.p));
        }
        assert!(warned, "the cat never warned the badger");
        assert!(!struck, "a cat must not go for a badger three times its weight");
        assert!(longest <= 10.0, "the cat warned for {longest:.1} s without letting go");
        assert!(sim.agents[p].vitals.health >= 1.0, "the badger was hurt by the cat");
        let gap = geom::dist(sim.agents[c].body.p, sim.agents[p].body.p);
        assert!(gap >= closest + 1.5, "the cat must back off after warning: closest {closest:.1} m, now {gap:.1} m");
    }

    #[test]
    fn a_dog_only_walks_out_with_its_owner() {
        let (map, layer) = neighborhood_world();
        let spec = Spec { start: "2026-06-15 19:40:00".into(), seed: 5, bare: false, ..Spec::default() };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        let dog = sim.agents.iter().position(|a| a.role == "dog").expect("dog");
        let walk = mind::def().activity.iter().position(|a| a.name == "walk_dog_pm").expect("walk_dog_pm");
        let kerb = sim.layer.homes[0].kerb;
        for o in 0..sim.agents.len() {
            if sim.agents[o].body.t.person && sim.agents[o].home == Some(0) {
                sim.agents[o].body.indoor = Some(0);
            }
        }
        sim.agents[dog].body.indoor = None;
        sim.agents[dog].body.p = kerb;
        sim.agents[dog].mind.act = Some(walk);
        sim.agents[dog].mind.next_think = 0.0;
        let door = sim.layer.homes[0].door;
        let mut far = 0.0_f64;
        let t0 = sim.now();
        for _ in 0..(120.0 / sim.clock.dt) as usize {
            for o in 0..sim.agents.len() {
                if sim.agents[o].body.t.person && sim.agents[o].home == Some(0) {
                    sim.agents[o].body.indoor = Some(0);
                }
            }
            sim.step(&[]);
            let a = &sim.agents[dog];
            assert!(sim.now() - t0 < 2.0 || !sim.activity_named(dog).starts_with("walk_dog"), "the dog went for a walk on its own");
            if a.body.indoor.is_none() {
                far = far.max(geom::dist(a.body.p, door));
            }
        }
        assert!(far < 20.0, "the dog went {far:.1} m from home without its owner");
    }

    #[test]
    fn focus_follows_the_aim_to_the_animal_not_the_nearest_one() {
        let side = 25.0_f64.to_radians();
        let mut sim = hedge_world(
            vec![wild("european_hedgehog", [4.5, -6.0]), wild("brown_rat", [2.5 * side.cos(), -6.0 + 2.5 * side.sin()])],
            Some(wild("eurasian_badger", [0.0, -6.0])),
        );
        let p = sim.player.expect("player");
        let hog = sim.by_name("european_hedgehog").expect("hedgehog");
        let rat = sim.by_name("brown_rat").expect("rat");
        for k in [hog, rat] {
            sim.agents[k].body.z = sim.solids.ground(sim.agents[k].body.p);
        }
        let eye_z = sim.agents[p].body.z + sim.agents[p].body.t.height * 0.65;
        let at = |sim: &Sim, k: usize| {
            let o = &sim.agents[k];
            [o.body.p[0], o.body.p[1] + 6.0, o.body.z + o.body.t.height * 0.6 - eye_z]
        };
        let on_hog = crate::act::resolve_focus(&sim, p, Some(at(&sim, hog))).expect("focus");
        assert_eq!(on_hog.target, crate::act::FocusTarget::Animal(hog), "aiming at the hedgehog focused {}", on_hog.title);
        let on_rat = crate::act::resolve_focus(&sim, p, Some(at(&sim, rat))).expect("focus");
        assert_eq!(on_rat.target, crate::act::FocusTarget::Animal(rat), "aiming at the rat focused {}", on_rat.title);
    }

    #[test]
    fn a_dog_on_its_walk_only_scares_wildlife_up_close() {
        let (map, layer) = neighborhood_world();
        let spec = Spec { start: "2026-06-15 21:40:00".into(), seed: 5, bare: false, spawns: vec![wild("brown_rat", [-4.0, 4.0])], ..Spec::default() };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        let dog = sim.agents.iter().position(|a| a.role == "dog" && a.home == Some(0)).expect("dog");
        let owner = sim.agents.iter().position(|a| a.body.t.person && a.home == Some(0)).expect("owner");
        let rat = sim.by_name("brown_rat").expect("rat");
        let walk = mind::def().activity.iter().position(|a| a.name == "walk_dog_pm").expect("walk_dog_pm");
        let roam = mind::def().activity.iter().position(|a| a.name == "dog_out").expect("dog_out");
        let dog_id = sim.agents[dog].id;
        let scared_at = |sim: &mut Sim, gap: f64, act: usize| {
            sim.agents[rat].mind.threat = None;
            sim.agents[rat].mind.hide_until = 0.0;
            sim.agents[rat].mind.aware.insert(dog_id, 2.0);
            let mut scared = false;
            for _ in 0..(3.0 / sim.clock.dt) as usize {
                sim.agents[owner].body.indoor = None;
                sim.agents[owner].body.p = [-4.0, -6.0];
                sim.agents[owner].mind.act = Some(walk);
                sim.agents[owner].mind.next_think = sim.now() + 60.0;
                sim.agents[dog].body.indoor = None;
                sim.agents[dog].body.p = [-4.0, 4.0 - gap];
                sim.agents[dog].body.vel = [0.0, 0.0];
                sim.agents[dog].mind.act = Some(act);
                sim.agents[dog].mind.react = None;
                sim.agents[dog].mind.next_think = sim.now() + 60.0;
                sim.agents[rat].body.p = [-4.0, 4.0];
                sim.agents[rat].body.vel = [0.0, 0.0];
                sim.agents[rat].sheltered = false;
                sim.step(&[]);
                scared |= sim.agents[rat].mind.threat == Some(dog_id);
            }
            scared
        };
        assert!(scared_at(&mut sim, 4.5, walk), "a rat ignored a dog on its walk 4.5 m away");
        assert!(!scared_at(&mut sim, 9.0, walk), "a rat bolted from a dog walking at heel 9 m away");
        assert!(scared_at(&mut sim, 9.0, roam), "a rat ignored a loose dog 9 m away");
    }

    #[test]
    fn a_hedgehog_freezes_facing_the_badger_then_backs_off() {
        let mut sim = hedge_world(vec![wild("european_hedgehog", [-6.0, -6.0])], Some(wild("eurasian_badger", [-3.0, -6.0])));
        let n = sim.by_name("european_hedgehog").expect("hedgehog");
        let p = sim.player.expect("player");
        let pid = sim.agents[p].id;
        sim.agents[n].body.yaw = 0.0;
        sim.agents[n].mind.aware.insert(pid, 1.5);
        sim.agents[n].mind.next_think = 0.0;
        let (mut froze, mut backed, mut start) = (0.0_f64, 0.0_f64, None);
        let t0 = sim.now();
        while sim.now() - t0 < 30.0 {
            sim.agents[p].body.vel = [0.0, 0.0];
            sim.step(&[]);
            let a = &sim.agents[n];
            if !a.mind.react.as_ref().is_some_and(|r| r.at == pid && r.does == "wary") {
                if start.is_some() {
                    break;
                }
                continue;
            }
            let here = a.body.p;
            let from = *start.get_or_insert(here);
            let to_badger = crate::geom::sub(sim.agents[p].body.p, here);
            let facing = [a.body.yaw.cos(), a.body.yaw.sin()];
            match a.mind.pose(sim.now()).0 {
                "look" => {
                    froze += sim.clock.dt;
                    assert!(crate::geom::dist(here, from) < 0.15, "the hedgehog must hold still while it looks");
                    assert!(facing[0] * to_badger[0] + facing[1] * to_badger[1] > 0.0, "the hedgehog must face the badger while it looks");
                }
                "recoil" => backed = backed.max(crate::geom::dist(here, sim.agents[p].body.p) - crate::geom::dist(from, sim.agents[p].body.p)),
                other => panic!("unexpected pose {other} during wary"),
            }
        }
        assert!(start.is_some(), "the hedgehog never noticed the badger");
        assert!(froze >= 1.5, "the hedgehog must freeze for a readable beat, got {froze:.1} s");
        assert!(backed >= 0.2, "the hedgehog must step back from the badger, got {backed:.2} m");
    }

    #[test]
    fn birds_take_off_fly_land_and_flee_into_flight() {
        init_defs();
        for sp in ["feral_pigeon", "house_sparrow", "carrion_crow"] {
            let t = Traits::of(sp, 2.0, 1.0).expect(sp);
            assert!(t.can_fly && t.fly_speed > 5.0, "{sp} should be flight-capable");
        }
        let mut map = Map {
            meta: Meta { lat: 51.5, lon: -0.1, half_size: 35.0, label: "bird_test".into(), ..Meta::default() },
            ..Map::default()
        };
        map.barriers.push(map::schema::Barrier {
            line: vec![[3.0, -10.0], [3.0, 10.0]],
            height: 2.0,
            form: "wall".into(),
            ..map::schema::Barrier::default()
        });
        let spec = Spec {
            start: "2026-06-15 12:00:00".into(),
            seed: 97,
            bare: true,
            spawns: vec![
                Spawn { kind: "feral_pigeon".into(), at: [0.0, 0.0], age: 2.0, name: "Pip".into(), goal: None, gait: None },
                Spawn { kind: "dog".into(), at: [1.5, 0.0], age: 4.0, name: "Rex".into(), goal: None, gait: None },
            ],
            ..Spec::default()
        };
        let mut sim = Sim::new(map, GameLayer::default(), spec).expect("sim");

        let pt = Traits::of("feral_pigeon", 2.0, 1.0).unwrap();
        let mut bird = Body::new(pt, [0.0, 0.0], 0.0);
        for _ in 0..30 {
            let _ = body::step(&mut bird, &Intent { dir: [1.0, 0.0], gait: Some(Gait::Run), jump: true, drop: false, enter: false }, &sim.solids, 0.05);
        }
        assert_eq!(bird.mode, body::Mode::Fly);
        assert!(bird.z > 2.5 && bird.p[0] > 4.0, "flying bird should climb and fly cleanly over 2 m wall");

        let mut landed = false;
        for _ in 0..100 {
            let ev = body::step(&mut bird, &Intent { dir: [0.0, 0.0], gait: Some(Gait::Walk), jump: false, drop: true, enter: false }, &sim.solids, 0.05);
            if ev.iter().any(|e| matches!(e, Event::Landed { hurt, .. } if *hurt == 0.0)) {
                landed = true;
                break;
            }
        }
        assert!(landed && bird.mode == body::Mode::Ground, "bird should land smoothly without injury");

        sim.agents[1].role = "dog".into();
        sim.agents[0].mind.next_think = 0.0;
        let mut took_flight = false;
        for _ in 0..60 {
            sim.step(&[]);
            if sim.agents[0].body.mode == body::Mode::Fly {
                took_flight = true;
                break;
            }
        }
        assert!(took_flight, "threatened pigeon should take off into Mode::Fly");
    }

    #[test]
    fn skunk_stomp_indoor_human_bedding_bin_unhook_climbing_roof_slide_and_vault() {
        init_defs();
        let mut map = Map {
            meta: Meta { lat: 51.5, lon: -0.1, half_size: 40.0, label: "mechanics_test".into(), ..Meta::default() },
            ..Map::default()
        };
        let house_ring = vec![[-12.0, -12.0], [-4.0, -12.0], [-4.0, -4.0], [-12.0, -4.0], [-12.0, -12.0]];
        let mut pvc_attrs = BTreeMap::new();
        pvc_attrs.insert("material".into(), "pvc".into());
        let mut iron_attrs = BTreeMap::new();
        iron_attrs.insert("material".into(), "cast_iron".into());
        map.buildings.push(map::schema::Building {
            rings: vec![house_ring],
            eave: 4.0,
            ridge: 10.5,
            roof: "gabled".into(),
            doors: vec![map::schema::Door { p: [-4.0, -8.0], dir: [1.0, 0.0], width: 1.0, height: 2.0, kind: "front".into(), inferred: false, filled_by: String::new() }],
            elements: vec![
                map::layers::Element { kind: "downpipe".into(), p: [-4.0, -11.0], dir: [1.0, 0.0], z: 0.0, size: [0.12, 0.12, 4.0], attrs: pvc_attrs, ..map::layers::Element::default() },
                map::layers::Element { kind: "downpipe".into(), p: [-4.0, -5.0], dir: [1.0, 0.0], z: 0.0, size: [0.12, 0.12, 4.0], attrs: iron_attrs, ..map::layers::Element::default() },
            ],
            ..map::schema::Building::default()
        });
        map.barriers.push(map::schema::Barrier {
            line: vec![[12.0, -6.0], [12.0, 6.0]],
            height: 0.56,
            form: "panel".into(),
            ..map::schema::Barrier::default()
        });
        let mut layer = GameLayer::default();
        layer.homes.push(map::game::Home {
            building: 0,
            door: [-4.0, -8.0],
            kerb: [-1.0, -8.0],
            ..map::game::Home::default()
        });
        layer.dens.push(map::game::Den {
            species: "raccoon".into(),
            kind: "hollow".into(),
            p: [20.0, 20.0],
            z: 0.0,
            facing: [1.0, 0.0],
            entrance: [0.3, 0.3],
            sleeps: 2,
            nursery: false,
            latrine: None,
            holes: vec![],
            from: String::new(),
        });
        layer.things.push(map::game::Thing { kind: "pot".into(), p: [20.5, 20.0], from: "test".into(), ..map::game::Thing::default() });
        layer.things.push(map::game::Thing { kind: "garden_bed".into(), p: [20.6, 22.0], from: "test".into(), ..map::game::Thing::default() });
        layer.things.push(map::game::Thing { kind: "home_bin".into(), p: [24.0, 20.0], from: "test".into(), ..map::game::Thing::default() });

        let spec = Spec {
            start: "2026-06-15 12:00:00".into(),
            seed: 101,
            bare: true,
            player: Some(Spawn { kind: "raccoon".into(), at: [0.0, 0.0], age: 3.0, name: "you".into(), goal: None, gait: None }),
            spawns: vec![
                Spawn { kind: "striped_skunk".into(), at: [0.0, 10.0], age: 2.0, name: "Stripe".into(), goal: None, gait: None },
                Spawn { kind: "person".into(), at: [-8.0, -8.0], age: 35.0, name: "Sam".into(), goal: None, gait: None },
            ],
            ..Spec::default()
        };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        let p = sim.player.unwrap();
        let skunk = 0;
        let human = 1;

        sim.agents[skunk].body.p = [0.0, 4.0];
        assert!(!kingdom::skunk_should_spray(&sim, skunk, None), "skunk with no threat within 2.8 m should stomp first");
        assert!(kingdom::trigger_defence(&mut sim, skunk, None));
        assert!(sim.agents[skunk].mind.stomp_until > sim.now(), "first defence should trigger stomp warning");
        sim.clock.tick += 30;
        assert!(kingdom::skunk_should_spray(&sim, skunk, None), "second trigger within stomp window should escalate to spray");
        assert!(kingdom::trigger_defence(&mut sim, skunk, None));
        assert_eq!(sim.agents[skunk].mind.stomp_until, 0.0);

        sim.agents[human].home = Some(0);
        choose::go_inside(&mut sim, human, 0);
        sim.agents[human].mind.next_think = 0.0;
        sim.noises.push_back(Noise::new([-3.0, -8.0], None, 82.0, sim.now(), sim.agents[p].id, NoiseKind::Action, None, None, "bin_crash"));
        for _ in 0..10 {
            sim.step(&[]);
        }
        assert!(sim.agents[human].mind.investigate.is_some(), "indoor awake human should investigate loud outdoor noise");

        sim.agents[p].body.p = [20.2, 20.0];
        sim.agents[p].den = Some(0);
        sim.agents[p].dens = vec![0];
        sim.agents[p].cargo = 0;
        sim.step(&[Command::Carry]);
        assert_eq!(sim.agents[p].cargo, 0, "a plant pot is never a bedding source");
        sim.agents[p].body.p = [20.6, 20.9];
        let bed = sim.things.iter().position(|t| t.kind == "garden_bed").unwrap();
        sim.things[bed].food = 0;
        sim.step(&[Command::Carry]);
        assert_eq!(sim.agents[p].cargo, 1);
        assert_eq!(sim.agents[p].cargo_kind, CargoKind::Bedding);
        assert_eq!(sim.agents[p].cargo_material, "leaf_litter");
        let drops_before = sim.drops.len();
        sim.step(&[Command::Drop]);
        assert_eq!(sim.agents[p].cargo, 0);
        assert_eq!(sim.drops.len(), drops_before + 1, "dropped bedding stays in the world");
        assert!(sim.drops.last().is_some_and(|d| d.kind == CargoKind::Bedding && d.item == "leaf_litter"));

        let bin_idx = sim.things.iter().position(|t| t.kind == "home_bin").unwrap();
        sim.things[bin_idx].lid = 3;
        sim.agents[p].skills.set(Skill::Foraging, 75.0);
        sim.agents[p].body.p = [23.8, 20.0];
        sim.step(&[Command::Knock]);
        assert_eq!(sim.things[bin_idx].lid, 2, "skilled raccoon should unhook strapped/bricked bin lid");

        let pvc_s = sim.solids.list.iter().find(|s| s.smooth_pipe).expect("pvc downpipe");
        let iron_s = sim.solids.list.iter().find(|s| matches!(s.owner, crate::body::solids::Owner::Element(0)) && !s.smooth_pipe && s.grip == "pipe").expect("iron downpipe");
        let mut heavy = Body::new(Traits::of("raccoon", 3.0, 1.0).unwrap(), [0.0, 0.0], 0.0);
        heavy.t.mass = 12.0;
        assert!(!body::can_climb_solid(&heavy, pvc_s), "12 kg climber should exceed 8 kg PVC pipe limit");
        assert!(body::can_climb_solid(&heavy, iron_s), "12 kg climber should be supported by 40 kg cast iron pipe");

        let b_idx = sim.solids.building(0).expect("building 0");
        assert!(sim.solids.get(b_idx).roof_pitch_deg > 42.0);
        let mut roof_cat = Body::new(Traits::of("cat", 3.0, 1.0).unwrap(), [-8.0, -8.0], 10.5);
        roof_cat.on = Some(b_idx);
        let r0 = roof_cat.p;
        for _ in 0..20 {
            let _ = body::step(&mut roof_cat, &Intent::default(), &sim.solids, 0.05);
        }
        assert!(geom::dist(r0, roof_cat.p) > 0.25, "steep >42 deg roof should cause downhill sliding");

        let mut vault_person = Body::new(Traits::of(PERSON, 30.0, 1.0).unwrap(), [11.5, 0.0], 0.0);
        let mut saw_vault = false;
        for _ in 0..40 {
            let _ = body::step(&mut vault_person, &Intent { dir: [1.0, 0.0], gait: Some(Gait::Run), jump: false, drop: false, enter: false }, &sim.solids, 0.05);
            if matches!(vault_person.mode, body::Mode::Vault { .. }) {
                saw_vault = true;
            }
        }
        assert!(saw_vault, "running into low barrier should enter timed Mode::Vault");
        assert_eq!(vault_person.mode, body::Mode::Ground);
        assert!(vault_person.p[0] > 12.2, "timed Mode::Vault should finish cleanly on far side");
    }

    #[test]
    fn quick_save_load_determinism_preserves_player_identity_and_discovery() {
        let (mut map, mut layer) = neighborhood_world();
        map.meta.half_size = 80.0;
        for d in 0..4 {
            let x = -18.0 + d as f64 * 12.0;
            layer.dens.push(map::game::Den {
                species: "raccoon".into(),
                kind: "hollow".into(),
                p: [x, 18.0],
                z: 0.0,
                facing: [0.0, -1.0],
                entrance: [0.25, 0.25],
                sleeps: 2,
                nursery: d == 0,
                latrine: None,
                holes: vec![],
                from: String::new(),
            });
        }
        for d in 0..3 {
            layer.animals.push(map::game::Animal {
                species: "raccoon".into(),
                sex: if d % 2 == 0 { "female" } else { "male" }.into(),
                core: d,
                dens: vec![d],
                kingdom: None,
            });
        }
        let spec = Spec {
            start: "2026-06-15 23:45:00".into(),
            seed: 4242,
            player: Some(Spawn {
                kind: "raccoon".into(),
                at: [-18.0, 16.5],
                age: 2.0,
                name: "you".into(),
                goal: None,
                gait: None,
            }),
            ..Spec::default()
        };
        let files = "1111111111111111 2222222222222222".to_string();
        let mut rec = crate::replay::log::Recorder::of(map.clone(), layer.clone(), files.clone(), spec).expect("rec");
        rec.sim.set_player_identity(Some("Bramble"), Some("male"));
        rec.step(&[Command::Steer { dir: [1.0, 0.0], gait: Gait::Walk }]);
        for k in 0..45 {
            let cmd = match k {
                3 => Some(Command::Jump),
                8 => Some(Command::DiscoverDen(0)),
                15 => Some(Command::Greet),
                25 => Some(Command::DiscoverDen(3)),
                _ => None,
            };
            if let Some(c) = cmd {
                rec.step(&[c]);
            } else {
                rec.step(&[]);
            }
        }
        let saved = rec.text();
        let mut resumed = crate::replay::log::resume(map.clone(), layer.clone(), &files, &saved).expect("quick-load resume must not diverge");
        assert_eq!(resumed.sim.hash(), rec.sim.hash());
        let p = resumed.sim.player.unwrap();
        assert_eq!(resumed.sim.agents[p].gender, "male");
        assert_eq!(resumed.sim.agents[p].name, "Bramble");
        assert!(resumed.sim.is_den_discovered(0));
        assert!(resumed.sim.is_den_discovered(3));

        for t in 0..25 {
            let cmd = if t == 10 {
                vec![Command::Steer { dir: [0.0, 1.0], gait: Gait::Run }]
            } else {
                vec![]
            };
            rec.step(&cmd);
            resumed.step(&cmd);
            assert_eq!(resumed.sim.hash(), rec.sim.hash());
        }
        let saved2 = resumed.text();
        let resumed2 = crate::replay::log::resume(map.clone(), layer.clone(), &files, &saved2).expect("second save/load cycle must match");
        assert_eq!(resumed2.sim.hash(), rec.sim.hash());

        let preset_spec = Spec {
            start: "2026-06-15 23:45:00".into(),
            seed: 4243,
            player: Some(Spawn {
                kind: "raccoon".into(),
                at: [0.0, 2.0],
                age: 2.0,
                name: "you".into(),
                goal: None,
                gait: None,
            }),
            preset: Some(crate::preset::StartPreset::Homestead.name().into()),
            ..Spec::default()
        };
        let mut p_rec = crate::replay::log::Recorder::of(map.clone(), layer.clone(), files.clone(), preset_spec).expect("preset rec");
        p_rec.sim.set_player_identity(Some("Misty"), Some("male"));
        for _ in 0..25 {
            p_rec.step(&[Command::Skip]);
        }
        let p_saved = p_rec.text();
        let p_resumed = crate::replay::log::resume(map, layer, &files, &p_saved).expect("preset resume must not diverge");
        assert_eq!(p_resumed.sim.hash(), p_rec.sim.hash());
        let pp = p_resumed.sim.player.unwrap();
        assert_eq!(p_resumed.sim.agents[pp].gender, "male");
        assert_eq!(p_resumed.sim.agents[pp].name, "Misty");
    }

    #[test]
    fn quiet_spawn_pocket_vacant_dens_diurnal_sleep_and_human_wall_facing() {
        let (map, mut layer) = neighborhood_world();
        for idx in 0..16 {
            let angle = std::f64::consts::TAU * (idx as f64) / 16.0;
            let p = if idx < 12 {
                [35.0 + angle.cos() * 14.0, 28.0 + angle.sin() * 14.0]
            } else {
                [-5.0 + (idx as f64 - 12.0) * 8.0, 14.0]
            };
            let species = if idx % 2 == 0 { "raccoon" } else { "grey_squirrel" };
            layer.dens.push(map::game::Den {
                species: species.into(),
                kind: if species == "grey_squirrel" { "drey" } else { "hollow" }.into(),
                p,
                z: 0.0,
                facing: [1.0, 0.0],
                entrance: [0.25, 0.25],
                sleeps: 2,
                nursery: idx < 2,
                latrine: None,
                holes: vec![],
                from: String::new(),
            });
            if idx < 12 {
                layer.animals.push(map::game::Animal {
                    species: species.into(),
                    sex: if idx % 2 == 0 { "female" } else { "male" }.into(),
                    core: idx,
                    dens: vec![idx],
                    kingdom: None,
                });
            }
        }
        let spec = Spec {
            start: "2026-06-15 21:55:00".into(),
            seed: 91,
            player: Some(Spawn {
                kind: "raccoon".into(),
                at: [-10.0, -5.0],
                age: 2.0,
                name: "you".into(),
                goal: None,
                gait: None,
            }),
            ..Spec::default()
        };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        assert!(sim.clock.hour() >= 23.4, "nocturnal player should spawn past evening rush, got {}", sim.clock.hour());

        let p = sim.player.unwrap();
        let pa = &sim.agents[p];
        assert!(pa.vitals.hunger >= 0.30 && pa.vitals.hunger <= 0.50, "mild initial hunger expected, got {}", pa.vitals.hunger);

        let compatible_vacant = (0..sim.layer.dens.len())
            .filter(|&d| sim.den_owners[d].is_none() && crate::mind::traits::kind_for(&sim.layer.dens[d].species).as_deref() == Some("raccoon"))
            .count();
        assert!(compatible_vacant >= 2, "must have multiple vacant raccoon dens, got {compatible_vacant}");

        let close_humans_pets = sim
            .agents
            .iter()
            .enumerate()
            .filter(|&(j, o)| j != p && o.present && !o.sheltered && (o.body.t.person || o.role == "dog" || o.role == "cat") && geom::dist(o.body.p, pa.body.p) < 6.0)
            .count();
        assert_eq!(close_humans_pets, 0, "calm spawn pocket must avoid immediate human/pet crowding");

        let sun = sim.clock.sun();
        for ag in &sim.agents {
            if ag.body.t.kind == "grey_squirrel" {
                assert!(!choose::active_for_agent(sun, &ag.body.t, ag.seed), "diurnal grey_squirrel must sleep at night");
            }
        }
        for _ in 0..10 {
            sim.step(&[]);
        }
        assert!(
            sim.campaigns.iter().all(|c| {
                sim.agents.iter().find(|a| a.id == c.leader).is_none_or(|l| !l.body.t.is_diurnal())
            }),
            "diurnal animals must not run campaigns in the middle of the night"
        );

        let hi = sim.agents.iter().position(|a| a.body.t.person && a.has_mind).expect("human");
        sim.agents[hi].present = true;
        sim.agents[hi].sheltered = false;
        sim.agents[hi].body.indoor = None;
        sim.agents[hi].body.p = [-20.45, -5.0];
        sim.agents[hi].body.yaw = 0.0;
        choose::face_away_from_wall(&mut sim, hi);
        assert!(sim.agents[hi].body.yaw.cos() < -0.25, "person facing into west wall should turn away from wall, yaw={}", sim.agents[hi].body.yaw);
    }

    #[test]
    fn wall_piercing_interactions_blocked_across_solid_wall_allowed_through_open_door() {
        let (mut map, mut layer) = neighborhood_world();
        map.buildings[0].open = true;
        map.buildings.push(Building {
            rings: vec![vec![[-32.0, -8.0], [-30.8, -8.0], [-30.8, -2.0], [-32.0, -2.0], [-32.0, -8.0]]],
            eave: 3.5,
            ridge: 4.5,
            ..Building::default()
        });
        layer.dens.push(map::game::Den {
            species: "raccoon".into(),
            kind: "hollow".into(),
            p: [-30.2, -5.0],
            z: 0.0,
            facing: [1.0, 0.0],
            entrance: [0.3, 0.3],
            sleeps: 2,
            nursery: true,
            latrine: None,
            holes: vec![],
            from: String::new(),
        });
        layer.dens.push(map::game::Den {
            species: "raccoon".into(),
            kind: "hollow".into(),
            p: [-11.0, -5.0],
            z: 0.0,
            facing: [1.0, 0.0],
            entrance: [0.3, 0.3],
            sleeps: 2,
            nursery: false,
            latrine: None,
            holes: vec![],
            from: String::new(),
        });
        layer.animals.push(map::game::Animal {
            species: "raccoon".into(),
            sex: "female".into(),
            core: 0,
            dens: vec![0, 1],
            kingdom: Some(0),
        });
        layer.kingdoms.push(map::game::Kingdom {
            name: "Oakridge Hollow".into(),
            rings: vec![vec![[-36.0, -15.0], [-5.0, -15.0], [-5.0, 5.0], [-36.0, 5.0], [-36.0, -15.0]]],
            members: 1,
            makeup: std::collections::BTreeMap::from([("raccoon".into(), 1)]),
            seat: Some(0),
        });
        let spec = Spec {
            start: "2026-06-15 23:45:00".into(),
            seed: 109,
            player: Some(Spawn {
                kind: "raccoon".into(),
                at: [-20.5, -5.0],
                age: 2.0,
                name: "you".into(),
                goal: None,
                gait: None,
            }),
            ..Spec::default()
        };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        let p = sim.player.unwrap();
        let neighbor = sim.agents.iter().position(|a| !a.body.t.person && a.role.is_empty() && Some(a.id as usize) != Some(p)).expect("raccoon neighbor");
        sim.agents[neighbor].present = true;
        sim.agents[neighbor].sheltered = false;
        sim.agents[neighbor].body.indoor = Some(0);
        sim.agents[neighbor].body.p = [-19.2, -5.0];
        sim.agents[neighbor].body.z = sim.solids.floor([-19.2, -5.0], sim.agents[neighbor].body.t.radius, 3.0, Some(0)).0;
        sim.kingdoms[0].stash = 2;
        sim.discover_kingdom(0);

        sim.agents[p].body.p = [-20.4, -5.0];
        assert!(!sim.can_interact_agent(p, neighbor, false));
        let blocked_acts = crate::act::actions(&sim, p);
        assert!(!blocked_acts.iter().any(|(_, c, _)| matches!(c, Command::Greet | Command::AcceptQuest(_) | Command::JoinKingdom(_))));
        let pid = sim.agents[p].id;
        sim.step(&[Command::Greet]);
        assert_eq!(kingdom::trust_of(&sim.agents[neighbor], pid), 0.0, "greeting across solid wall must have no effect");

        sim.agents[p].body.p = [-32.6, -5.0];
        let larder_acts = crate::act::actions(&sim, p);
        assert!(!larder_acts.iter().any(|(_, c, lbl)| matches!(c, Command::Carry) && lbl.contains("larder")), "larder raid must not pierce solid building wall");

        sim.agents[p].body.p = [-9.3, -5.0];
        sim.agents[p].body.indoor = None;
        sim.agents[neighbor].body.indoor = Some(0);
        sim.agents[neighbor].body.p = [-10.6, -5.0];
        sim.agents[neighbor].body.z = sim.solids.floor([-10.6, -5.0], sim.agents[neighbor].body.t.radius, 3.0, Some(0)).0;
        assert!(sim.can_interact_agent(p, neighbor, false), "open door must permit line of sight");
        let open_acts = crate::act::actions(&sim, p);
        assert!(open_acts.iter().any(|(_, c, _)| matches!(c, Command::Greet)), "open door must offer Greet, got {:?}", open_acts);
    }

    #[test]
    fn discover_den_uses_an_for_vowel_kind() {
        let map = map::schema::Map::default();
        let mut layer = map::game::GameLayer::default();
        layer.dens.push(map::game::Den {
            species: "red_fox".into(),
            kind: "earth".into(),
            p: [2.0, 2.0],
            z: 0.0,
            facing: [1.0, 0.0],
            entrance: [0.3, 0.3],
            holes: vec![],
            sleeps: 1,
            nursery: false,
            latrine: None,
            from: String::new(),
        });
        let spec = Spec {
            start: "2026-06-15 23:00:00".into(),
            seed: 7,
            player: Some(Spawn { kind: "red_fox".into(), at: [1.0, 1.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
            ..Spec::default()
        };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        assert!(sim.discover_den(0));
        let evs: Vec<_> = sim.drain_interaction_events().collect();
        assert_eq!(evs.last().unwrap().subtitle, "You spot an earth.");
    }

    #[test]
    fn pedestrian_steers_around_skunk() {
        let (map, layer) = neighborhood_world();
        let spec = Spec {
            start: "2026-06-15 18:00:00".into(),
            seed: 19,
            player: Some(Spawn { kind: "striped_skunk".into(), at: [0.0, -5.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
            ..Spec::default()
        };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        let p_idx = sim.player.expect("player");
        let human = sim.agents.iter().position(|a| a.body.t.person).expect("human");
        sim.agents[p_idx].body.indoor = None;
        sim.agents[p_idx].body.p = [0.0, -5.0];
        sim.agents[human].body.indoor = None;
        sim.agents[human].body.p = [-2.5, -5.0];
        sim.agents[human].body.yaw = 0.0;
        let dest = [6.0, -5.0];
        let b = sim.agents[human].body.clone();
        let path = sim.nav.as_mut().unwrap().path(&b, b.p, dest);
        assert!(path.is_some(), "expected pedestrian nav path");
        sim.agents[human].mind.walker = Some(body::nav::Walker::new(dest, body::Gait::Walk));
        sim.agent_index = Some(perceive::AgentIndex::build(&sim.agents, 8.0, sim.map.meta.half_size, sim.map.buildings.len()));
        let mut min_dist = f64::INFINITY;
        for _ in 0..40 {
            sim.step(&[]);
            min_dist = min_dist.min(geom::dist(sim.agents[human].body.p, sim.agents[p_idx].body.p));
        }
        assert!(min_dist >= 1.2, "pedestrian should avoid or recoil from skunk, got min_dist {:.2}", min_dist);
    }

    #[test]
    fn player_safe_start_clears_nearby_threats() {
        let (map, layer) = neighborhood_world();
        let spec = Spec {
            start: "2026-06-15 19:45:00".into(),
            seed: 42,
            player: Some(Spawn { kind: "striped_skunk".into(), at: [0.0, 0.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
            ..Spec::default()
        };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        let p_idx = sim.player.expect("player");
        for a in sim.agents.iter_mut() {
            if a.body.t.person || a.role == "dog" || a.role == "cat" {
                a.body.indoor = None;
                a.body.p = [2.0, 2.0];
            }
        }
        sim.place_player_calm_pocket(p_idx);
        let pp = sim.agents[p_idx].body.p;
        for (j, o) in sim.agents.iter().enumerate() {
            if j != p_idx && o.present && !o.sheltered && o.body.indoor.is_none() && (o.body.t.person || o.role == "dog" || o.role == "cat") {
                let d = geom::dist(pp, o.body.p);
                assert!(d >= 26.0, "threat {} ({}) spawned too close: {:.2} m", o.name, o.role, d);
            }
        }
    }

    #[test]
    fn calm_spawn_lands_near_an_active_neighbour_and_a_visible_empty_den() {
        let (map, mut layer) = neighborhood_world();
        layer.dens.push(map::game::Den {
            species: "striped_skunk".into(),
            kind: "burrow".into(),
            p: [45.0, 40.0],
            z: 0.0,
            facing: [0.0, -1.0],
            entrance: [0.0, -0.4],
            sleeps: 2,
            nursery: false,
            latrine: None,
            holes: vec![],
            from: String::new(),
        });
        let wild = |kind: &str, at: Pt, name: &str| Spawn { kind: kind.into(), at, age: 2.0, name: name.into(), goal: None, gait: None };
        let spec = Spec {
            start: "2026-06-15 19:05:00".into(),
            seed: 23,
            player: Some(Spawn { kind: "striped_skunk".into(), at: [0.0, 0.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
            spawns: vec![
                wild("raccoon", [50.0, 58.0], "Bandit"),
                wild("virginia_opossum", [-50.0, -50.0], "Possum"),
                wild("grey_squirrel", [-45.0, 45.0], "Nutkin"),
            ],
            ..Spec::default()
        };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        assert!((-5.0..=1.0).contains(&sim.clock.sun()));
        let p_idx = sim.player.expect("player");
        for a in sim.agents.iter_mut() {
            if a.den == Some(0) {
                a.den = None;
                a.dens.clear();
            }
        }
        if let Some(o) = sim.den_owners.get_mut(0) {
            *o = None;
        }
        assert!(kingdom::is_vacant_den(&sim, 0));
        let staged = sim.place_player_calm_pocket(p_idx);
        let pp = sim.agents[p_idx].body.p;
        let sun = sim.clock.sun();
        let neighbour = sim.agents.iter().enumerate().any(|(j, o)| {
            j != p_idx
                && o.present
                && !o.sheltered
                && o.role.is_empty()
                && !o.body.t.person
                && choose::active_for_agent(sun, &o.body.t, o.seed)
                && (o.body.z - sim.solids.ground(o.body.p)).abs() <= 1.5
                && geom::dist(pp, o.body.p) <= 35.0
        });
        assert!(neighbour, "spawn {pp:?} must have an active ground neighbour within 35 m");
        let den = (0..sim.layer.dens.len()).any(|di| {
            kingdom::is_vacant_den(&sim, di)
                && sim.den_spot(di).is_some_and(|sp| {
                    geom::dist(pp, sp) <= 20.0
                        && sim.solids.opaque_clear(pp, sim.agents[p_idx].body.z + 0.3, sp, sim.solids.ground(sp) + 0.35)
                })
        });
        assert!(den, "spawn {pp:?} must see a vacant den within 20 m");
        for (j, o) in sim.agents.iter().enumerate() {
            if j != p_idx && o.present && !o.sheltered && o.body.indoor.is_none() && (o.body.t.person || o.role == "dog" || o.role == "cat") {
                assert!(geom::dist(pp, o.body.p) >= 26.0, "calm pocket must keep {} away", o.name);
            }
        }
        let fwd = geom::heading(sim.agents[p_idx].body.yaw);
        let eye_z = sim.agents[p_idx].body.z + 0.3;
        let in_view = |sim: &Sim, j: usize| {
            let o = &sim.agents[j];
            let to = geom::sub(o.body.p, pp);
            let d = geom::len(to);
            (10.0..=35.0).contains(&d) && geom::dot(to, fwd) / d >= 0.5 && sim.solids.opaque_clear(pp, eye_z, o.body.p, o.body.z + o.body.t.height * 0.5)
        };
        let crosser = staged.unwrap_or_else(|| panic!("spawn {pp:?} must stage a wild neighbour crossing the arrival yard"));
        assert!(sim.agents[crosser].body.t.mass >= 1.0 && in_view(&sim, crosser), "{} must start large and in view ahead", sim.agents[crosser].name);
        let Some(mind::Target::Point(goal)) = sim.agents[crosser].mind.target else { panic!("{} must roam to a staged goal", sim.agents[crosser].name) };
        let screened = (0..8).any(|k| sim.senses.in_shrub(geom::add(goal, geom::mul(geom::heading(k as f64 * std::f64::consts::FRAC_PI_4), 1.4))));
        assert!(!screened && !sim.senses.in_shrub(goal), "{} must finish its crossing clear of shrubs at {goal:?}", sim.agents[crosser].name);
        let start = sim.agents[crosser].body.p;
        let t0 = sim.now();
        let (mut seen, mut looks, mut next) = (0, 0, t0);
        while sim.now() < t0 + 30.0 {
            sim.step(&[]);
            if sim.now() >= next {
                next += 1.0;
                looks += 1;
                seen += usize::from(in_view(&sim, crosser));
            }
        }
        let moved = geom::dist(start, sim.agents[crosser].body.p);
        assert!(moved >= 4.0, "{} must walk across the arrival yard, moved {moved:.1} m", sim.agents[crosser].name);
        assert!(seen * 2 >= looks, "{} must stay in view for most of the first 30 s, seen {seen}/{looks}", sim.agents[crosser].name);
    }

    #[test]
    fn spray_respects_rear_cone_and_ignores_sheltered_targets() {
        let (map, layer) = neighborhood_world();
        let spec = Spec {
            start: "2026-06-15 21:00:00".into(),
            seed: 77,
            player: Some(Spawn { kind: "striped_skunk".into(), at: [0.0, 12.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
            ..Spec::default()
        };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        let p_idx = sim.player.expect("player");
        let dog_idx = sim.agents.iter().position(|a| a.role == "dog").expect("dog");
        let cat_idx = sim.agents.iter().position(|a| a.role == "cat").expect("cat");
        sim.agents[p_idx].body.indoor = None;
        sim.agents[p_idx].body.p = [0.0, 12.0];
        sim.agents[p_idx].body.yaw = 0.0;
        sim.agents[p_idx].mind.stomp_until = sim.now() + 10.0;
        sim.agents[p_idx].next_defence = 0.0;

        sim.agents[dog_idx].body.indoor = None;
        sim.agents[dog_idx].sheltered = false;
        sim.agents[dog_idx].body.p = [2.5, 12.0];
        sim.agents[dog_idx].sprayed_until = 0.0;

        sim.agents[cat_idx].body.indoor = None;
        sim.agents[cat_idx].sheltered = true;
        sim.agents[cat_idx].body.p = [-2.2, 12.0];
        sim.agents[cat_idx].sprayed_until = 0.0;

        assert!(!kingdom::spray_can_hit(&sim, p_idx, dog_idx, 5.5, true), "front dog sits outside the unturned rear cone");
        sim.agents[dog_idx].mind.nerve = 1.0;
        assert!(kingdom::trigger_defence(&mut sim, p_idx, None));
        assert!(sim.agents[dog_idx].sprayed_until <= sim.now(), "spray must wait for the stamp and tail-raise wind-up");
        let to_dog = geom::norm(geom::sub(sim.agents[dog_idx].body.p, sim.agents[p_idx].body.p));
        assert!(geom::dot(to_dog, geom::heading(sim.agents[p_idx].body.yaw)) > 0.8, "wind-up must face the dog head-on");
        finish_spray_windup(&mut sim);
        assert!(sim.agents[cat_idx].sprayed_until <= sim.now(), "sheltered cat must never be hit");
        assert!(!sim.can_interact_agent(p_idx, cat_idx, false), "sheltered cat must not be interactable");
        assert!(kingdom::spray_can_hit(&sim, p_idx, dog_idx, 5.5, true), "skunk must U-turn so its rear faces the dog");
        assert!(sim.agents[dog_idx].sprayed_until > sim.now(), "aimed spray must hit the dog it turned toward");
        assert!(sim.agents[dog_idx].mind.react.is_none() && sim.agents[dog_idx].mind.walker.is_some(), "sprayed dog must flee");
        let spray_noise = sim.noises.iter().find(|n| n.cue == "spray").expect("spray noise");
        assert!(spray_noise.yaw.is_some(), "spray noise must stamp exact yaw");
    }

    fn dusk_sighting(skunk_at: Pt, human_at: Pt, human_yaw: f64) -> (Sim, usize, usize) {
        dusk_sighting_of("striped_skunk", skunk_at, human_at, human_yaw)
    }

    fn give_garden(sim: &mut Sim, h_idx: usize, ring: Vec<Pt>) {
        let home = sim.agents[h_idx].home.expect("resident has a home");
        std::sync::Arc::make_mut(&mut sim.layer).homes[home].garden = vec![ring];
    }

    fn dusk_sighting_of(kind: &str, skunk_at: Pt, human_at: Pt, human_yaw: f64) -> (Sim, usize, usize) {
        dusk_sighting_with(kind, skunk_at, human_at, human_yaw, vec![])
    }

    fn dusk_sighting_with(kind: &str, skunk_at: Pt, human_at: Pt, human_yaw: f64, dens: Vec<map::game::Den>) -> (Sim, usize, usize) {
        let (map, mut layer) = neighborhood_world();
        layer.dens.extend(dens);
        let spec = Spec {
            start: "2026-06-15 19:05:00".into(),
            seed: 61,
            player: Some(Spawn { kind: kind.into(), at: skunk_at, age: 2.0, name: "you".into(), goal: None, gait: None }),
            ..Spec::default()
        };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        let sun = sim.clock.sun();
        assert!((-5.0..=1.0).contains(&sun), "dusk scenario expects the sun near -2 deg, got {sun:.2}");
        let p_idx = sim.player.expect("player");
        let h_idx = sim.agents.iter().position(|a| a.role == "at_home").expect("human");
        for j in 0..sim.agents.len() {
            if j != p_idx && j != h_idx {
                sim.agents[j].sheltered = true;
            }
        }
        sim.agents[p_idx].body.indoor = None;
        sim.agents[p_idx].body.p = skunk_at;
        sim.agents[p_idx].body.z = sim.solids.ground(skunk_at);
        let h = &mut sim.agents[h_idx];
        h.present = true;
        h.sheltered = false;
        h.body.indoor = None;
        h.body.p = human_at;
        h.body.yaw = human_yaw;
        h.mind.react = None;
        h.mind.aware.clear();
        h.mind.next_think = 0.0;
        sim.agents[h_idx].body.z = sim.solids.ground(human_at);
        (sim, p_idx, h_idx)
    }

    fn human_reacts_to(sim: &mut Sim, p_idx: usize, h_idx: usize, secs: f64, mut each: impl FnMut(&mut Sim)) -> Option<String> {
        let pid = sim.agents[p_idx].id;
        let start = sim.now();
        while sim.now() - start < secs {
            each(sim);
            sim.step(&[]);
            let h = &sim.agents[h_idx];
            if let Some(r) = h.mind.react.as_ref().filter(|r| r.at == pid && matches!(r.does.as_str(), "look" | "recoil" | "shoo")) {
                if h.mind.aware.get(&pid).copied().unwrap_or(0.0) >= 0.5 {
                    return Some(r.does.clone());
                }
            }
        }
        None
    }

    #[test]
    fn standing_pedestrian_notices_a_skunk_in_plain_view_at_dusk() {
        let (mut sim, p_idx, h_idx) = dusk_sighting([0.0, 6.5], [0.0, 12.0], -std::f64::consts::FRAC_PI_2);
        let got = human_reacts_to(&mut sim, p_idx, h_idx, 2.5, |_| {});
        assert!(got.is_some(), "standing human 5.5 m away must react within 2.5 s: aware={:?} react={:?}", sim.agents[h_idx].mind.aware.get(&sim.agents[p_idx].id), sim.agents[h_idx].mind.react);
    }

    #[test]
    fn walking_pedestrian_notices_a_skunk_beside_the_path() {
        for lateral in [3.0, 5.0] {
            let (mut sim, p_idx, h_idx) = dusk_sighting([0.0, 12.0 - lateral], [-9.0, 12.0], 0.0);
            sim.agents[h_idx].mind.walker = Some(Walker::new([20.0, 12.0], Gait::Walk));
            sim.agents[h_idx].mind.target = Some(mind::Target::Point([20.0, 12.0]));
            let got = human_reacts_to(&mut sim, p_idx, h_idx, 9.0, |_| {});
            assert!(got.is_some(), "pedestrian passing at {lateral} m must react: aware={:?} react={:?} at {:?}", sim.agents[h_idx].mind.aware.get(&sim.agents[p_idx].id), sim.agents[h_idx].mind.react, sim.agents[h_idx].body.p);
        }
    }

    fn finish_spray_windup(sim: &mut Sim) {
        sim.clock.tick += (kingdom::def().spray_windup_s / sim.clock.dt).ceil() as u64;
        kingdom::release_sprays(sim);
        assert!(sim.pending_sprays.is_empty(), "wind-up must release");
    }

    fn spray_duel() -> (Sim, usize, usize) {
        let (map, layer) = neighborhood_world();
        let spec = Spec {
            start: "2026-06-15 21:00:00".into(),
            seed: 77,
            player: Some(Spawn { kind: "striped_skunk".into(), at: [0.0, 12.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
            ..Spec::default()
        };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        let p_idx = sim.player.expect("player");
        let dog_idx = sim.agents.iter().position(|a| a.role == "dog").expect("dog");
        sim.agents[p_idx].body.indoor = None;
        sim.agents[p_idx].body.p = [0.0, 12.0];
        sim.agents[p_idx].body.yaw = 0.0;
        sim.agents[p_idx].next_defence = 0.0;
        sim.agents[dog_idx].body.indoor = None;
        sim.agents[dog_idx].sheltered = false;
        sim.agents[dog_idx].present = true;
        sim.agents[dog_idx].body.p = [1.5, 12.0];
        sim.agents[dog_idx].body.z = sim.solids.ground([1.5, 12.0]);
        sim.agents[dog_idx].sprayed_until = 0.0;
        sim.agents[dog_idx].mind.nerve = 1.0;
        (sim, p_idx, dog_idx)
    }

    #[test]
    fn threaten_turns_rear_onto_a_dog_in_front_and_drives_it_off() {
        let (mut sim, p_idx, dog_idx) = spray_duel();
        sim.step(&[Command::Threaten]);
        assert!(!sim.pending_sprays.is_empty(), "a dog within reach makes the skunk wind up a spray");
        assert!(sim.agents[dog_idx].sprayed_until <= sim.now(), "no musk before the telegraph has played");
        let start = sim.now();
        while !sim.pending_sprays.is_empty() && sim.now() - start < 1.0 {
            sim.step(&[]);
        }
        assert!(sim.agents[dog_idx].sprayed_until > sim.now(), "dog in front must be sprayed after the U-turn");
        let to_dog = geom::sub(sim.agents[dog_idx].body.p, sim.agents[p_idx].body.p);
        let rear = geom::heading(sim.agents[p_idx].body.yaw + std::f64::consts::PI);
        assert!(geom::dot(geom::norm(to_dog), rear) > 0.8, "skunk rear must point at the dog");
        assert!(sim.agents[dog_idx].hit_until > sim.now(), "sprayed dog must recoil");
        assert!(sim.agents[p_idx].mind.defence_until > sim.now(), "spray posture must show");
        let start = sim.now();
        let mut far = false;
        while sim.now() - start < 4.0 {
            sim.step(&[]);
            if geom::dist(sim.agents[dog_idx].body.p, sim.agents[p_idx].body.p) > 8.0 || sim.agents[dog_idx].body.indoor.is_some() {
                far = true;
                break;
            }
        }
        assert!(far, "sprayed dog must be more than 8 m away within 4 s: {:.2} m", geom::dist(sim.agents[dog_idx].body.p, sim.agents[p_idx].body.p));
    }

    #[test]
    fn biting_dog_lands_its_first_bite_then_gets_sprayed_after_the_windup() {
        let (mut sim, p_idx, dog_idx) = spray_duel();
        sim.agents[dog_idx].body.p = [0.9, 12.0];
        let (dmg, _) = kingdom::resolve_defence_on_hit(&mut sim, dog_idx, p_idx);
        assert!(dmg > 0.0, "the first bite must land");
        assert!(!sim.pending_sprays.is_empty(), "a bite with musk ready starts the spray wind-up");
        assert!(sim.agents[p_idx].mind.defence_until > sim.now(), "the stamp and tail-raise must show");
        assert!(sim.agents[dog_idx].sprayed_until <= sim.now(), "the dog is not sprayed during the wind-up");
        finish_spray_windup(&mut sim);
        assert!(sim.agents[dog_idx].sprayed_until > sim.now(), "the biter is sprayed once the wind-up ends");
        assert!(sim.agents[dog_idx].hit_until > sim.now(), "the sprayed dog recoils");
    }

    #[test]
    fn second_stomp_with_only_a_person_in_range_stamps_again() {
        let (mut sim, p_idx, _) = spray_duel();
        let person = sim.agents.iter().position(|a| a.body.t.person).expect("person");
        for j in 0..sim.agents.len() {
            if j != p_idx && j != person {
                sim.agents[j].sheltered = true;
            }
        }
        sim.agents[person].body.indoor = None;
        sim.agents[person].present = true;
        sim.agents[person].sheltered = false;
        sim.agents[person].body.p = [0.0, 15.5];
        sim.agents[person].body.z = sim.solids.ground([0.0, 15.5]);
        sim.agents[p_idx].mind.stomp_until = sim.now() + 5.0;
        assert!(!kingdom::skunk_should_spray(&sim, p_idx, None), "a person alone is not a spray target");
        assert!(kingdom::trigger_defence(&mut sim, p_idx, None));
        assert!(sim.pending_sprays.is_empty(), "no spray is wound up at a person");
        assert!(sim.agents[p_idx].mind.stomp_until > sim.now(), "the second R stamps again");
    }

    #[test]
    fn spray_with_nothing_in_range_keeps_a_short_cooldown() {
        let (mut sim, p_idx, _) = spray_duel();
        for j in 0..sim.agents.len() {
            if j != p_idx {
                sim.agents[j].sheltered = true;
            }
        }
        sim.agents[p_idx].mind.stomp_until = sim.now() + 5.0;
        let now = sim.now();
        assert!(!kingdom::skunk_should_spray(&sim, p_idx, None), "no target means stomp, not a blind spray");
        assert!(kingdom::trigger_defence(&mut sim, p_idx, None));
        assert!(sim.agents[p_idx].next_defence - now < kingdom::def().defence_cooldown_s * 0.5, "a miss must not burn the full cooldown");
    }

    #[test]
    fn stationary_human_blocks_animal_overlap_and_reacts_to_spray_noise() {
        let (map, layer) = neighborhood_world();
        let spec = Spec {
            start: "2026-06-15 20:00:00".into(),
            seed: 91,
            player: Some(Spawn { kind: "striped_skunk".into(), at: [0.0, -5.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
            ..Spec::default()
        };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        let p_idx = sim.player.expect("player");
        let human = sim.agents.iter().position(|a| a.body.t.person).expect("human");
        sim.agents[p_idx].body.indoor = None;
        sim.agents[p_idx].body.p = [0.1, -5.0];
        sim.agents[human].body.indoor = None;
        sim.agents[human].sheltered = false;
        sim.agents[human].body.p = [0.0, -5.0];
        sim.agents[human].body.yaw = std::f64::consts::FRAC_PI_2;
        sim.agents[human].mind.walker = None;
        sim.agents[human].mind.react = None;
        sim.agents[human].mind.next_think = 0.0;
        let min_sep = sim.agents[p_idx].body.t.radius + sim.agents[human].body.t.radius + 0.12;
        sim.agent_index = Some(perceive::AgentIndex::build(&sim.agents, 8.0, sim.map.meta.half_size, sim.map.buildings.len()));
        for _ in 0..8 {
            sim.step(&[]);
        }
        let d = geom::dist(sim.agents[p_idx].body.p, sim.agents[human].body.p);
        assert!(d >= min_sep, "animal must separate cleanly outside human capsule: {d:.3} < {min_sep:.3}");

        sim.agents[p_idx].body.p = [10.0, -5.0];
        sim.agents[human].body.p = [0.0, -5.0];
        sim.agents[human].body.yaw = std::f64::consts::PI;
        sim.agents[human].mind.react = None;
        sim.agents[human].mind.aware.clear();
        sim.agents[human].mind.next_think = 0.0;
        let pid = sim.agents[p_idx].id;
        let now = sim.now();
        sim.noises.push_back(Noise::new([10.0, -5.0], None, 74.0, now, pid, NoiseKind::Action, None, None, "spray").with_yaw(0.0));
        for _ in 0..10 {
            sim.step(&[]);
        }
        let r = sim.agents[human].mind.react.clone().expect("human 10 m from a 74 dB spray must react");
        assert_eq!(r.at, pid, "the reaction must target the skunk, not the noise's victim");
        assert_eq!(r.does, "recoil");
    }

    #[test]
    fn handler_recoils_at_the_skunk_when_their_dog_yelps() {
        let (mut sim, p_idx, h_idx) = dusk_sighting([10.0, -5.0], [0.0, -5.0], std::f64::consts::PI);
        let dog = sim.agents.iter().position(|a| a.role == "dog").expect("dog");
        let pid = sim.agents[p_idx].id;
        let now = sim.now();
        let dog_id = sim.agents[dog].id;
        sim.noises.push_back(Noise::new([8.5, -5.0], None, 78.0, now, dog_id, NoiseKind::Alarm, None, Some(pid), "yelp"));
        for _ in 0..10 {
            sim.step(&[]);
        }
        let r = sim.agents[h_idx].mind.react.clone().expect("handler must react to the yelp");
        assert_eq!(r.at, pid, "handler must turn on the skunk, not the yelping dog");
        assert!(sim.noises.iter().any(|n| n.cue == "shout" && n.by == sim.agents[h_idx].id), "handler must shout");
    }

    #[test]
    fn yard_dog_greeting_its_owner_breaks_off_to_go_for_a_skunk() {
        let (mut sim, p_idx, h_idx) = dusk_sighting([0.0, 4.0], [3.0, 11.0], 0.0);
        let dog = sim.agents.iter().position(|a| a.role == "dog").expect("dog");
        let pid = sim.agents[p_idx].id;
        let owner_id = sim.agents[h_idx].id;
        sim.agents[dog].home = sim.agents[h_idx].home;
        let now = sim.now();
        let d = &mut sim.agents[dog];
        d.present = true;
        d.sheltered = false;
        d.body.indoor = None;
        d.body.p = [0.0, 10.5];
        d.body.yaw = -std::f64::consts::FRAC_PI_2;
        d.sprayed_until = 0.0;
        d.mind.nerve = 1.0;
        d.mind.next_think = 0.0;
        d.mind.aware.insert(owner_id, 2.0);
        d.mind.react = Some(mind::Reaction { does: "greet".into(), at: owner_id, until: now + 30.0 });
        sim.agents[dog].body.z = sim.solids.ground([0.0, 10.5]);
        let start = sim.now();
        let mut got = None;
        while sim.now() - start < 4.0 {
            sim.step(&[]);
            if let Some(r) = sim.agents[dog].mind.react.as_ref().filter(|r| r.at == pid && matches!(r.does.as_str(), "chase" | "bark" | "warn")) {
                got = Some(r.does.clone());
                break;
            }
        }
        assert!(got.is_some(), "a greeting dog must notice a skunk 6.5 m away: aware={:?} react={:?}", sim.agents[dog].mind.aware.get(&pid), sim.agents[dog].mind.react);
    }

    #[test]
    fn shooing_resident_winds_up_lunges_and_backs_off_a_closing_skunk_without_striking() {
        let (mut sim, p_idx, h_idx) = dusk_sighting([0.0, 9.0], [0.0, 12.0], -std::f64::consts::FRAC_PI_2);
        give_garden(&mut sim, h_idx, vec![[-8.0, 2.0], [8.0, 2.0], [8.0, 16.0], [-8.0, 16.0], [-8.0, 2.0]]);
        let pid = sim.agents[p_idx].id;
        let now = sim.now();
        sim.agents[h_idx].mind.aware.insert(pid, 2.0);
        sim.agents[h_idx].mind.react = Some(mind::Reaction { does: "shoo".into(), at: pid, until: now + 8.0 });
        let mut warned = false;
        let mut lunged = false;
        let mut recoiled = false;
        let start = sim.now();
        while sim.now() - start < 7.0 {
            let to_h = geom::sub(sim.agents[h_idx].body.p, sim.agents[p_idx].body.p);
            let dir = if geom::len(to_h) > 1.0 { geom::norm(to_h) } else { [0.0, 0.0] };
            sim.agents[p_idx].body.p = geom::add(sim.agents[p_idx].body.p, geom::mul(dir, 0.25 * sim.clock.dt));
            let before = sim.agents[h_idx].body.p;
            sim.step(&[]);
            warned |= sim.combat_events.iter().any(|e| e.attacker == h_idx && e.kind == CombatEventKind::Warn);
            lunged |= geom::dist(sim.agents[h_idx].body.p, sim.agents[p_idx].body.p) < geom::dist(before, sim.agents[p_idx].body.p) - 0.03;
            recoiled |= sim.agents[h_idx].mind.react.as_ref().is_some_and(|r| r.at == pid && r.does == "recoil");
        }
        assert!(warned, "the shoo must start with a visible wind-up");
        assert!(lunged, "the resident must step at the skunk");
        assert!(recoiled, "a skunk that keeps closing must make the resident back off");
        assert_eq!(sim.agents[p_idx].vitals.health, 1.0, "no strike without a wind-up and never at a skunk out of reach");
    }

    #[test]
    fn resident_looks_briefly_at_a_badger_then_walks_on_and_stays_habituated() {
        let (mut sim, p_idx, h_idx) = dusk_sighting_of("eurasian_badger", [0.0, 4.0], [0.0, 12.0], -std::f64::consts::FRAC_PI_2);
        sim.agents[h_idx].mind.walker = Some(Walker::new([-24.0, 12.0], Gait::Walk));
        sim.agents[h_idx].mind.target = Some(mind::Target::Point([-24.0, 12.0]));
        let pid = sim.agents[p_idx].id;
        let th = &mind::def().threat;
        let cap = crate::senses::def().sight.aware_max;
        let (mut look_s, mut first, mut ended, mut walked, mut relooked) = (0.0, None, None, false, false);
        let start = sim.now();
        while sim.now() - start < 40.0 {
            sim.agents[p_idx].body.vel = [0.0, 0.0];
            sim.step(&[]);
            let h = &sim.agents[h_idx];
            assert!(h.mind.aware.values().all(|a| *a <= cap + 1e-9), "awareness must stay capped: {:?}", h.mind.aware);
            let looking = h.mind.react.as_ref().is_some_and(|r| r.at == pid && r.does == "look");
            if looking {
                first.get_or_insert(sim.now());
                if ended.is_some() {
                    relooked = true;
                }
                look_s += sim.clock.dt;
            } else if first.is_some() && ended.is_none() {
                ended = Some(sim.now());
            }
            if ended.is_some_and(|e| sim.now() - e < 15.0) && h.body.speed > 0.3 {
                walked = true;
            }
        }
        assert!(first.is_some(), "the resident must notice a badger 8 m away in plain view");
        assert!(look_s <= th.look_s + 1.0, "a look lasts at most look_s: {look_s:.1} s");
        assert!(!relooked, "the resident must not look at the same badger again for habituate_s");
        assert!(walked, "the resident must walk on after the look");
        assert!(sim.agents[h_idx].mind.is_bored_of(pid, sim.now()), "the badger is marked as seen");
    }

    #[test]
    fn a_badger_down_in_its_earth_is_never_stared_at() {
        let earth = map::game::Den { species: "badger".into(), kind: "earth".into(), p: [0.0, 4.0], facing: [0.0, 1.0], entrance: [0.3, 0.3], sleeps: 1, ..map::game::Den::default() };
        let (mut sim, p_idx, h_idx) = dusk_sighting_with("eurasian_badger", [0.0, 4.5], [0.0, 9.0], -std::f64::consts::FRAC_PI_2, vec![earth]);
        let d = sim.layer.dens.len() - 1;
        let db = sim.solids.den_burrow(d).expect("earth burrow").clone();
        let pid = sim.agents[p_idx].id;
        sim.agents[p_idx].body.p = db.chamber;
        sim.agents[p_idx].body.z = db.floor_z;
        assert_eq!(sim.solids.burrow_den_at(db.chamber, db.floor_z), Some(d));
        let start = sim.now();
        while sim.now() - start < 40.0 {
            sim.agents[p_idx].body.vel = [0.0, 0.0];
            sim.step(&[]);
            let h = &sim.agents[h_idx];
            assert!(!h.mind.react.as_ref().is_some_and(|r| r.at == pid && matches!(r.does.as_str(), "look" | "shoo")), "a person stares at a badger inside its earth at +{:.1} s", sim.now() - start);
        }
        assert!(sim.solids.in_burrow(sim.agents[p_idx].body.p, sim.agents[p_idx].body.z));
    }

    #[test]
    fn shoo_stays_inside_the_residents_garden_and_ends_when_the_animal_leaves_it() {
        let (mut sim, p_idx, h_idx) = dusk_sighting_of("eurasian_badger", [0.0, 4.0], [0.0, 8.5], -std::f64::consts::FRAC_PI_2);
        give_garden(&mut sim, h_idx, vec![[-8.0, 2.0], [8.0, 2.0], [8.0, 10.0], [-8.0, 10.0], [-8.0, 2.0]]);
        let pid = sim.agents[p_idx].id;
        let now = sim.now();
        let from = sim.agents[h_idx].body.p;
        sim.agents[h_idx].mind.aware.insert(pid, 2.0);
        sim.agents[h_idx].mind.react = Some(mind::Reaction { does: "shoo".into(), at: pid, until: now + 8.0 });
        sim.agents[h_idx].mind.engaged = Some(mind::Engaged { at: pid, since: now, last: now, from });
        for _ in 0..(1.0 / sim.clock.dt) as usize {
            sim.step(&[]);
        }
        assert!(geom::dist(sim.agents[h_idx].body.p, from) > 0.3, "the resident steps toward a badger in the garden");
        let out = [0.0, -2.5];
        sim.agents[p_idx].body.p = out;
        sim.agents[p_idx].body.z = sim.solids.ground(out);
        let mut max_from: f64 = 0.0;
        for _ in 0..(20.0 / sim.clock.dt) as usize {
            sim.agents[p_idx].body.vel = [0.0, 0.0];
            sim.step(&[]);
            if sim.agents[h_idx].mind.react.as_ref().is_some_and(|r| r.at == pid) {
                max_from = max_from.max(geom::dist(sim.agents[h_idx].body.p, from));
            }
        }
        let h = &sim.agents[h_idx];
        assert!(h.mind.react.as_ref().is_none_or(|r| r.at != pid || r.does != "shoo"), "the shoo ends once the badger leaves the garden: {:?}", h.mind.react);
        assert!(h.mind.is_bored_of(pid, sim.now()), "the resident gives up on the badger");
        assert!(max_from <= mind::def().threat.shoo_follow_m + 0.5, "the resident never follows out of the garden: {max_from:.2} m");
        assert_eq!(sim.agents[p_idx].vitals.health, 1.0, "no strike outside the garden");
    }

    #[test]
    fn chatting_pedestrian_breaks_off_to_notice_a_skunk() {
        let (mut sim, p_idx, h_idx) = dusk_sighting([0.0, 7.0], [0.0, 12.0], -std::f64::consts::FRAC_PI_2);
        let other = sim.agents.iter().position(|a| a.role == "senior").expect("senior");
        let other_id = sim.agents[other].id;
        let now = sim.now();
        sim.agents[h_idx].mind.react = Some(mind::Reaction { does: "chat".into(), at: other_id, until: now + 14.0 });
        sim.agents[h_idx].mind.aware.insert(other_id, 2.0);
        let got = human_reacts_to(&mut sim, p_idx, h_idx, 2.5, |_| {});
        assert!(got.is_some(), "a chat must not hide a skunk in plain view: react={:?}", sim.agents[h_idx].mind.react);
    }

    #[test]
    fn dog_and_player_maintain_standoff_separation() {
        let (map, layer) = neighborhood_world();
        let spec = Spec {
            start: "2026-06-15 20:00:00".into(),
            seed: 55,
            player: Some(Spawn { kind: "striped_skunk".into(), at: [0.0, 12.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
            ..Spec::default()
        };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        let p_idx = sim.player.expect("player");
        let dog_idx = sim.agents.iter().position(|a| a.role == "dog").expect("dog");
        sim.agents[p_idx].body.indoor = None;
        sim.agents[p_idx].body.p = [0.0, 12.0];
        sim.agents[dog_idx].body.indoor = None;
        sim.agents[dog_idx].sheltered = false;
        sim.agents[dog_idx].body.p = [0.1, 12.0];
        let min_sep = sim.agents[p_idx].body.t.radius + sim.agents[dog_idx].body.t.radius + 0.16;
        for _ in 0..8 {
            sim.step(&[]);
        }
        let d = geom::dist(sim.agents[p_idx].body.p, sim.agents[dog_idx].body.p);
        assert!(d >= min_sep, "dog and skunk must maintain standoff separation: {d:.3} < {min_sep:.3}");
    }

    #[test]
    fn raised_bed_solid_matches_the_model_and_digging_turns_soil_at_the_wall_foot() {
        init_defs();
        let yaw = 0.5_f64;
        let mut map = Map { meta: Meta { lat: 37.28, lon: -121.98, half_size: 40.0, label: "raised_bed".into(), ..Meta::default() }, ..Map::default() };
        map.props.push(map::schema::Prop { kind: "raised_bed".into(), p: [0.0, 0.0], yaw, height: 0.44, text: String::new(), source: "test".into(), inferred: false, attrs: Default::default(), filled_by: String::new() });
        let mut layer = GameLayer::default();
        layer.things.push(map::game::Thing { kind: "garden_bed".into(), p: [0.0, 0.0], from: "prop:0".into(), stock: 0.4, ..map::game::Thing::default() });
        let long = [yaw.cos(), -yaw.sin()];
        let side = geom::perp(long);
        let [hw, hd, _] = crate::body::def().raised_bed;
        let spot = geom::mul(side, hd + 0.3);
        let spec = Spec {
            start: "2026-06-15 21:00:00".into(),
            seed: 7,
            bare: true,
            player: Some(Spawn { kind: "striped_skunk".into(), at: spot, age: 2.0, name: "you".into(), goal: None, gait: None }),
            ..Spec::default()
        };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        let probe = crate::body::solids::Probe { r: 0.01, z0: 0.05, z1: 0.3, squeeze: 0.0, opens: false, enter: false, indoor: None };
        let along = geom::mul(long, hw - 0.1);
        let across = geom::mul(side, hd - 0.1);
        assert!(sim.solids.hit(along, &probe).is_some(), "the bed reaches along the model's long axis");
        assert!(sim.solids.hit(across, &probe).is_some(), "the bed reaches across its depth");
        assert!(sim.solids.hit(geom::mul(side, hw - 0.1), &probe).is_none(), "the bed is not turned a quarter");
        let p = sim.player.unwrap();
        sim.agents[p].body.yaw = geom::yaw_of(geom::mul(side, -1.0));
        sim.agents[p].vitals.hunger = 0.6;
        sim.step(&[Command::Eat]);
        let dug = sim.things[0].dug.expect("digging marks the bed as turned");
        let out = geom::dot(dug, side);
        assert!(out > hd && out < hd + 0.4, "the turned soil sits just outside the wall she dug at: {out:.2}");
        assert!(geom::dot(dug, long).abs() < hw, "the turned soil stays along that wall");
    }

    #[test]
    fn holding_still_in_a_sneak_keeps_the_body_crouched() {
        init_defs();
        let map = Map { meta: Meta { lat: 37.28, lon: -121.98, half_size: 40.0, label: "crouch".into(), ..Meta::default() }, ..Map::default() };
        let spec = Spec {
            start: "2026-06-15 21:00:00".into(),
            seed: 7,
            bare: true,
            player: Some(Spawn { kind: "striped_skunk".into(), at: [0.0, 0.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
            ..Spec::default()
        };
        let mut sim = Sim::new(map, GameLayer::default(), spec).expect("sim");
        let p = sim.player.unwrap();
        for _ in 0..3 {
            sim.step(&[Command::Steer { dir: [0.0, 0.0], gait: Gait::Still }]);
        }
        assert!(!sim.agents[p].body.crouched);
        for _ in 0..3 {
            sim.step(&[Command::Steer { dir: [0.0, 0.0], gait: Gait::Sneak }]);
        }
        assert!(sim.agents[p].body.crouched && sim.agents[p].body.gait == Gait::Sneak, "a still sneak crouches");
        assert!(geom::dist(sim.agents[p].body.p, [0.0, 0.0]) < 1e-6, "and does not move");
        for _ in 0..3 {
            sim.step(&[Command::Steer { dir: [0.0, 0.0], gait: Gait::Still }]);
        }
        assert!(!sim.agents[p].body.crouched, "standing back up while still");
    }

    #[test]
    fn eating_from_a_dig_spot_digs_then_chews_and_stops_when_steered() {
        init_defs();
        let map = Map { meta: Meta { lat: 37.28, lon: -121.98, half_size: 40.0, label: "eat_action".into(), ..Meta::default() }, ..Map::default() };
        let mut layer = GameLayer::default();
        layer.things.push(map::game::Thing { kind: "garden_bed".into(), p: [1.2, 0.0], from: "test".into(), stock: 0.4, ..map::game::Thing::default() });
        let spec = Spec {
            start: "2026-06-15 21:00:00".into(),
            seed: 7,
            bare: true,
            player: Some(Spawn { kind: "striped_skunk".into(), at: [0.0, 0.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
            ..Spec::default()
        };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        let p = sim.player.unwrap();
        sim.agents[p].vitals.hunger = 0.6;
        let ad = &act::def().action["dig"];
        let t0 = sim.now();
        sim.step(&[Command::Eat]);
        assert_eq!(sim.things[0].food, 2, "a stocked garden bed gives up one portion");
        assert!(sim.things[0].dug.is_some(), "digging marks the bed as turned");
        assert!(sim.agents[p].vitals.hunger < 0.6);
        assert_eq!(sim.agents[p].pose(sim.now()).0, "dig");
        let tick_s = sim.clock.dt;
        let ticks_to = |s: f64, now: f64| ((t0 + s - now) / tick_s).ceil().max(0.0) as u64 + 1;
        sim.clock.tick += ticks_to(ad.lead_s, sim.now());
        assert_eq!(sim.agents[p].pose(sim.now()).0, "eat");
        sim.clock.tick += ticks_to(ad.s, sim.now());
        assert_eq!(sim.agents[p].pose(sim.now()).0, "");
        sim.clock.tick += ticks_to(ad.s + act::def().eat_cooldown_s, sim.now());
        sim.step(&[Command::Eat]);
        assert_eq!(sim.agents[p].pose(sim.now()).0, "dig");
        sim.step(&[Command::Steer { dir: [1.0, 0.0], gait: Gait::Walk }]);
        assert!(sim.agents[p].doing.is_none(), "moving off cancels the eating action at once");
        assert_eq!(sim.agents[p].pose(sim.now()).0, "");
        sim.step(&[Command::Steer { dir: [0.0, 0.0], gait: Gait::Still }, Command::Sniff]);
        assert_eq!(sim.agents[p].pose(sim.now()).0, "air");
        assert!(sim.noises.iter().any(|n| n.cue == "sniff"));
        assert_eq!(Command::parse(&Command::Sniff.text()).unwrap(), Command::Sniff);
    }

    #[test]
    fn garden_beds_stay_stocked_in_season_while_shrub_forage_is_thinned() {
        init_defs();
        let map = Map { meta: Meta { lat: 37.28, lon: -121.98, half_size: 120.0, label: "beds".into(), ..Meta::default() }, ..Map::default() };
        let mut layer = GameLayer::default();
        for i in 0..20 {
            layer.things.push(map::game::Thing { kind: "shrub_forage".into(), p: [-60.0 + 6.0 * i as f64, 30.0], from: "test".into(), ..map::game::Thing::default() });
        }
        layer.things.push(map::game::Thing { kind: "garden_bed".into(), p: [10.0, -20.0], from: "test".into(), stock: 0.16, ..map::game::Thing::default() });
        layer.things.push(map::game::Thing { kind: "garden_bed".into(), p: [20.0, -20.0], from: "test".into(), stock: 0.16, ..map::game::Thing::default() });
        layer.things.push(map::game::Thing { kind: "garden_bed".into(), p: [30.0, -20.0], from: "test".into(), stock: 0.0, ..map::game::Thing::default() });
        let spec = Spec { start: "2026-06-15 20:45:00".into(), seed: 3, ..Spec::default() };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        let bed = act::def().thing["garden_bed"].portions;
        assert_eq!(bed, 3);
        assert_eq!(sim.things[20].food, bed);
        assert_eq!(sim.things[21].food, bed);
        assert_eq!(sim.things[22].food, 0, "an out-of-season bed starts empty");
        let shrubs = sim.things[..20].iter().filter(|t| t.food > 0).count();
        assert!(shrubs < 20, "shrub forage is still thinned");
        sim.things[22].food = 0;
        sim.things[20].food = 0;
        sim.last_restock_day = i64::MIN;
        sim.clock.jump((24.0 * 3600.0 / sim.clock.dt) as u64);
        sim.clock.shift_to_hour(act::def().restock_hour + 1.0);
        act::restock(&mut sim);
        assert!(sim.things[20].food > 0, "in-season beds refill");
        assert_eq!(sim.things[22].food, 0, "out-of-season beds stay empty");
    }

    #[test]
    fn food_in_reach_wins_the_use_prompt_over_a_farther_vacant_den() {
        init_defs();
        let map = Map { meta: Meta { lat: 37.28, lon: -121.98, half_size: 40.0, label: "eat_over_den".into(), ..Meta::default() }, ..Map::default() };
        let mut layer = GameLayer::default();
        layer.things.push(map::game::Thing { kind: "garden_bed".into(), p: [1.1, 0.0], from: "test".into(), stock: 0.4, ..map::game::Thing::default() });
        layer.dens.push(map::game::Den { species: "striped_skunk".into(), kind: "earth".into(), p: [3.2, 0.6], facing: [-1.0, 0.0], entrance: [0.25, 0.25], sleeps: 1, ..map::game::Den::default() });
        let spec = Spec {
            start: "2026-06-15 21:00:00".into(),
            seed: 7,
            bare: true,
            player: Some(Spawn { kind: "striped_skunk".into(), at: [0.0, 0.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
            ..Spec::default()
        };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        let p = sim.player.unwrap();
        sim.agents[p].body.yaw = 0.0;
        sim.agents[p].vitals.hunger = 0.6;
        assert!(crate::kingdom::vacant_den_near(&sim, p, 4.5).is_some(), "the den is in claim range");
        let use_slot = |sim: &Sim| act::actions_with_gaze(sim, p, Some([1.0, 0.0, -0.2])).into_iter().find(|(s, ..)| *s == "use").map(|(_, c, ..)| c);
        assert_eq!(use_slot(&sim), Some(Command::Eat));
        sim.agents[p].body.p = [2.6, 1.6];
        sim.agents[p].body.yaw = -std::f64::consts::FRAC_PI_2;
        assert_eq!(act::actions_with_gaze(&sim, p, Some([0.3, -1.0, -0.2])).into_iter().find(|(s, ..)| *s == "use").map(|(_, c, ..)| c), Some(Command::ClaimDen));
    }

    fn cat_bluff_world() -> (Sim, usize, usize, usize) {
        cat_bluff_world_with(map::schema::Barrier {
            kind: "fence".into(),
            line: vec![[-6.0, 25.0], [6.0, 25.0]],
            height: 1.4,
            form: "panel".into(),
            thickness: Some(0.05),
            ..map::schema::Barrier::default()
        })
    }

    fn cat_bluff_world_with(edge: map::schema::Barrier) -> (Sim, usize, usize, usize) {
        let (mut map, mut layer) = neighborhood_world();
        map.barriers.push(edge);
        let ring = vec![vec![[-70.0, -70.0], [70.0, -70.0], [70.0, 70.0], [-70.0, 70.0], [-70.0, -70.0]]];
        let den = |p: Pt| map::game::Den { species: "eurasian_badger".into(), kind: "earth".into(), p, z: 0.0, facing: [0.0, 1.0], entrance: [0.3, 0.3], sleeps: 2, nursery: false, latrine: None, holes: vec![], from: String::new() };
        layer.dens = vec![den([0.0, 30.0]), den([-30.0, 30.0])];
        layer.animals = vec![
            map::game::Animal { species: "eurasian_badger".into(), sex: "female".into(), core: 0, dens: vec![0, 1], kingdom: Some(0) },
            map::game::Animal { species: "eurasian_badger".into(), sex: "male".into(), core: 1, dens: vec![1, 0], kingdom: Some(0) },
        ];
        layer.kingdoms = vec![map::game::Kingdom { name: "Sett Ward".into(), rings: ring, members: 2, makeup: std::collections::BTreeMap::from([("eurasian_badger".into(), 2)]), seat: Some(0) }];
        let spec = Spec {
            start: "2026-06-15 21:00:00".into(),
            seed: 77,
            player: Some(Spawn { kind: "eurasian_badger".into(), at: [0.0, 20.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
            ..Spec::default()
        };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        let p = sim.player.expect("player");
        let cat = sim.agents.iter().position(|a| a.role == "cat").expect("cat");
        let dog = sim.agents.iter().position(|a| a.role == "dog").expect("dog");
        for j in 0..sim.agents.len() {
            if j != p && j != cat {
                sim.agents[j].sheltered = true;
            }
        }
        sim.agents[p].body.indoor = None;
        sim.agents[p].body.p = [0.0, 20.0];
        sim.agents[p].body.z = sim.solids.ground([0.0, 20.0]);
        sim.agents[p].body.yaw = std::f64::consts::FRAC_PI_2;
        let c = &mut sim.agents[cat];
        c.present = true;
        c.sheltered = false;
        c.body.indoor = None;
        c.body.p = [0.0, 23.0];
        c.body.yaw = -std::f64::consts::FRAC_PI_2;
        c.mind.nerve = 1.0;
        c.mind.react = None;
        c.mind.walker = None;
        c.mind.target = None;
        c.mind.next_think = 0.0;
        sim.agents[cat].body.z = sim.solids.ground([0.0, 23.0]);
        (sim, p, cat, dog)
    }

    #[test]
    fn badger_bluffs_break_a_cat_that_escapes_over_the_fence_behind_it() {
        let (mut sim, p, cat, _) = cat_bluff_world();
        let pid = sim.agents[p].id;
        let mut broke = None;
        for n in 0..3 {
            sim.step(&[Command::Threaten]);
            if sim.agents[cat].mind.walker.as_ref().is_some_and(|w| w.goal[1] > 25.0) {
                broke = Some(n);
                break;
            }
            if n == 0 {
                let c = &sim.agents[cat];
                assert!(c.mind.react.as_ref().is_some_and(|r| r.at == pid && r.does == "warn"), "the cat answers the first bluff: {:?}", c.mind.react);
                let to = geom::sub(sim.agents[p].body.p, c.body.p);
                assert!(geom::angle_gap(geom::yaw_of(to), c.body.yaw).abs() < 0.3, "the cat turns to face the badger");
                assert_eq!(c.pose(sim.now()).0, "hiss");
                let gap0 = geom::dist(sim.agents[p].body.p, c.body.p);
                let t_in = sim.now();
                while sim.now() - t_in < 0.6 {
                    sim.step(&[]);
                }
                let gap = geom::dist(sim.agents[p].body.p, sim.agents[cat].body.p);
                assert!(gap0 - gap > 0.3, "the badger visibly steps in: {gap0:.2} -> {gap:.2}");
                assert!(gap > 2.2, "the step-in stops short of contact: {gap:.2}");
            }
            let t0 = sim.now();
            while sim.now() - t0 < 1.7 {
                sim.step(&[]);
            }
        }
        assert!(matches!(broke, Some(1 | 2)), "two or three bluffs break the cat: {broke:?} nerve {:.2}", sim.agents[cat].mind.nerve);
        let start = sim.now();
        let mut over = false;
        while sim.now() - start < 10.0 {
            sim.step(&[]);
            let b = &sim.agents[cat].body;
            if (b.p[1] - 25.0).abs() < 1.0 && matches!(b.mode, body::Mode::Air | body::Mode::Climb { .. } | body::Mode::Vault { .. }) {
                over = true;
            }
            if over && b.p[1] > 25.6 && b.mode == body::Mode::Ground {
                break;
            }
        }
        let b = &sim.agents[cat].body;
        assert!(over, "the cat goes up and over the fence");
        assert!(b.p[1] > 25.6 && b.mode == body::Mode::Ground, "the cat lands on the far side: {:?} {:?}", b.p, b.mode);
    }

    fn bluff_until_broken(sim: &mut Sim, p: usize, cat: usize, beyond: f64) -> Option<usize> {
        for n in 0..3 {
            sim.step(&[Command::Threaten]);
            if sim.agents[cat].mind.walker.as_ref().is_some_and(|w| w.goal[1] > beyond) {
                return Some(n);
            }
            let t0 = sim.now();
            while sim.now() - t0 < 1.7 {
                sim.step(&[]);
            }
        }
        let _ = p;
        None
    }

    #[test]
    fn a_broken_cat_leaps_over_a_garden_hedge() {
        let (mut sim, p, cat, _) = cat_bluff_world_with(map::schema::Barrier {
            kind: "hedge".into(),
            line: vec![[-6.0, 25.0], [6.0, 25.0]],
            height: 2.1,
            form: "hedge".into(),
            thickness: Some(1.5),
            ..map::schema::Barrier::default()
        });
        let broke = bluff_until_broken(&mut sim, p, cat, 25.0);
        assert!(matches!(broke, Some(1 | 2)), "two or three bluffs break the cat: {broke:?}");
        let start = sim.now();
        let (mut peak, mut over, mut low) = (f64::MIN, false, f64::MAX);
        while sim.now() - start < 10.0 {
            sim.step(&[]);
            let b = &sim.agents[cat].body;
            if (b.p[1] - 25.0).abs() < 0.9 {
                peak = peak.max(b.z - sim.solids.ground(b.p));
            }
            if (b.p[1] - 25.0).abs() < 0.5 {
                low = low.min(b.z - sim.solids.ground(b.p));
            }
            if b.p[1] > 26.5 && b.mode == body::Mode::Ground {
                over = true;
                break;
            }
        }
        assert!(over, "the cat ends up beyond the hedge: {:?}", sim.agents[cat].body.p);
        assert!(peak > 1.9, "the cat crosses the hedge line high, over its top, not through its base: {peak:.2}");
        assert!(low >= 2.05, "the cat stays on or above the hedge top across its middle, never inside the foliage: {low:.2}");
    }

    #[test]
    fn a_single_badger_bluff_does_not_break_a_dog() {
        let (mut sim, p, cat, dog) = cat_bluff_world();
        sim.agents[cat].sheltered = true;
        let d = &mut sim.agents[dog];
        d.sheltered = false;
        d.present = true;
        d.body.indoor = None;
        d.body.p = [0.0, 23.0];
        d.mind.nerve = 1.0;
        sim.agents[dog].body.z = sim.solids.ground([0.0, 23.0]);
        sim.step(&[Command::Threaten]);
        assert!(sim.agents[dog].mind.nerve > 0.6, "a dog barely notices one bluff: {:.2}", sim.agents[dog].mind.nerve);
        assert_eq!(sim.agents[p].action_pose(sim.now()), Some("warn"));
    }

    #[test]
    fn an_off_leash_dog_close_behind_a_badger_barks_at_it() {
        let (mut sim, p, cat, dog) = cat_bluff_world();
        sim.agents[cat].sheltered = true;
        let pid = sim.agents[p].id;
        sim.agents[p].den = Some(0);
        let spot = sim.den_spot(0).expect("den spot");
        sim.agents[p].body.p = spot;
        sim.agents[p].body.z = sim.solids.ground(spot);
        sim.agents[p].body.yaw = -std::f64::consts::FRAC_PI_2;
        assert!(kingdom::at_friendly_den(&sim, p));
        let at = geom::add(spot, [0.0, 1.6]);
        let d = &mut sim.agents[dog];
        d.sheltered = false;
        d.present = true;
        d.body.indoor = None;
        d.body.p = at;
        d.body.yaw = std::f64::consts::FRAC_PI_2;
        d.mind.nerve = 1.0;
        d.mind.react = None;
        d.mind.walker = None;
        d.mind.next_think = 0.0;
        sim.agents[dog].body.z = sim.solids.ground(at);
        let t0 = sim.now();
        let mut barks: Vec<f64> = Vec::new();
        let mut reacted = None;
        while sim.now() - t0 < 6.0 {
            sim.step(&[]);
            let me = &sim.agents[dog];
            if reacted.is_none() && me.mind.react.as_ref().is_some_and(|r| r.at == pid && matches!(r.does.as_str(), "bark" | "chase")) {
                reacted = Some(sim.now() - t0);
            }
            for n in sim.noises.iter().filter(|n| n.by == me.id && n.cue == "bark") {
                if !barks.iter().any(|t| (t - n.t).abs() < 1e-6) {
                    barks.push(n.t);
                }
            }
        }
        let at = reacted.expect("a dog 1.6 m behind a badger at its den turns on it");
        assert!(at < 2.0, "the dog reacts within two seconds, not {at:.2} s");
        assert!(barks.len() >= 2, "the dog keeps barking while the badger stays close: {barks:?}");
    }

    #[test]
    fn a_far_giver_walks_out_and_hands_the_gift_over_in_view() {
        let (mut sim, p, cat, _) = cat_bluff_world();
        sim.agents[cat].sheltered = true;
        sim.agents[p].kingdom = Some(0);
        sim.agents[p].rank = kingdom::Rank::Member;
        let g = (0..sim.agents.len()).find(|&j| j != p && sim.agents[j].kingdom == Some(0)).expect("a kingdom member");
        let at = [6.0, 26.0];
        let o = &mut sim.agents[g];
        o.sheltered = false;
        o.present = true;
        o.body.indoor = None;
        o.body.p = at;
        o.mind.react = None;
        o.mind.walker = None;
        o.mind.act = crate::mind::def().activity.iter().position(|a| a.pose == "sleep");
        o.mind.until = Some(600.0);
        assert!(o.mind.act.is_some());
        sim.agents[g].body.z = sim.solids.ground(at);
        assert!(kingdom::is_asleep(&sim, g), "the giver starts out dozing");
        let d0 = geom::dist(sim.agents[g].body.p, sim.agents[p].body.p);
        assert!(kingdom::gift_material(&mut sim, Some(g), Some(0), "brushwood", "Sett Ward"));
        assert!(sim.drops.is_empty(), "a giver {d0:.1} m off does not drop the gift where it stands");
        assert!(sim.agents[g].mind.react.as_ref().is_some_and(|r| r.does == "bring"));
        assert!(!kingdom::is_asleep(&sim, g), "a giver setting off with a gift is awake, so its senses do not drop the errand");
        let t0 = sim.now();
        while sim.drops.is_empty() && sim.now() - t0 < 20.0 {
            sim.step(&[]);
        }
        let dr = sim.drops.first().expect("the gift is handed over");
        assert_eq!(dr.item, "brushwood");
        let gap = geom::dist(sim.agents[g].body.p, sim.agents[p].body.p);
        assert!(gap < 2.2, "the giver comes up to the badger before letting go: {gap:.2} m");
        assert!(geom::dist(dr.p, sim.agents[p].body.p) < 1.6, "the bundle lands at the badger's feet");
    }

    #[test]
    fn a_giver_curled_in_fright_does_not_sit_on_the_gift() {
        let (mut sim, p, cat, _) = cat_bluff_world();
        sim.agents[cat].sheltered = true;
        sim.agents[p].kingdom = Some(0);
        let g = (0..sim.agents.len()).find(|&j| j != p && sim.agents[j].kingdom == Some(0)).expect("a kingdom member");
        let at = [6.0, 26.0];
        let cat_id = sim.agents[cat].id;
        let o = &mut sim.agents[g];
        o.sheltered = false;
        o.present = true;
        o.body.indoor = None;
        o.body.p = at;
        o.mind.threat = Some(cat_id);
        o.mind.hide_until = 60.0;
        sim.agents[g].body.z = sim.solids.ground(at);
        assert!(kingdom::gift_material(&mut sim, Some(g), Some(0), "brushwood", "Sett Ward"));
        assert!(sim.gifts.iter().all(|gf| gf.by != g), "a frightened giver is not sent on the errand");
        let t0 = sim.now();
        while sim.drops.is_empty() && sim.now() - t0 < 30.0 {
            sim.step(&[]);
        }
        assert!(sim.drops.iter().any(|d| d.item == "brushwood" && geom::dist(d.p, sim.agents[p].body.p) < 1.6), "the gift still reaches the badger");
    }

    #[test]
    fn threaten_holds_the_warn_pose_for_its_duration() {
        let (mut sim, p, cat, _) = cat_bluff_world();
        sim.agents[cat].sheltered = true;
        let t0 = sim.now();
        sim.step(&[Command::Threaten]);
        let s = act::def().action["threaten"].s;
        while sim.now() < t0 + s - 0.05 {
            assert_eq!(sim.agents[p].pose(sim.now()).0, "warn", "at {:.2} s", sim.now() - t0);
            sim.step(&[]);
        }
        while sim.now() < t0 + s + 0.1 {
            sim.step(&[]);
        }
        assert_ne!(sim.agents[p].pose(sim.now()).0, "warn");
    }

    #[test]
    fn cat_jumping_at_a_sheer_brick_wall_stays_on_the_ground() {
        init_defs();
        let map = Map {
            meta: Meta { lat: 51.2, lon: -0.8, half_size: 40.0, label: "test".into(), ..Meta::default() },
            barriers: vec![map::schema::Barrier {
                kind: "wall".into(),
                material: "brick".into(),
                line: vec![[3.0, -6.0], [3.0, 6.0]],
                height: 2.8,
                thickness: Some(0.3),
                see_through: Some(0.0),
                ..map::schema::Barrier::default()
            }],
            ..Map::default()
        };
        let spec = Spec {
            start: "2026-06-15 21:00:00".into(),
            seed: 5,
            bare: true,
            player: Some(Spawn { kind: "cat".into(), at: [2.2, 0.0], age: 3.0, name: "you".into(), goal: None, gait: None }),
            ..Spec::default()
        };
        let mut sim = Sim::new(map, GameLayer::default(), spec).expect("sim");
        let p = sim.player.expect("player");
        let step_up = sim.agents[p].body.t.step_up;
        let mut touched = false;
        for _ in 0..80 {
            sim.step(&[Command::Steer { dir: [1.0, 0.0], gait: Gait::Run }, Command::Jump]);
            let b = &sim.agents[p].body;
            touched |= b.p[0] > 2.5;
            assert_eq!(b.mode, body::Mode::Ground, "no hop against the sheer wall at {:?}", b.p);
            assert!(b.z - sim.solids.ground(b.p) <= step_up + 1e-6, "the cat never rises up the wall face: {:.2}", b.z);
        }
        assert!(touched, "the cat reached the wall");
    }

    #[test]
    fn a_bluff_turns_the_badger_to_face_a_cat_behind_it() {
        let (mut sim, p, cat, _) = cat_bluff_world();
        sim.agents[p].body.yaw = -std::f64::consts::FRAC_PI_2;
        sim.step(&[Command::Threaten]);
        let to = geom::sub(sim.agents[cat].body.p, sim.agents[p].body.p);
        let off = geom::angle_gap(geom::yaw_of(to), sim.agents[p].body.yaw).abs();
        assert!(off < 0.2, "the badger wheels round to face the cat before it bristles: {off:.2} rad off");
        assert!(sim.agents[cat].mind.react.as_ref().is_some_and(|r| r.does == "warn"), "the cat answers the bluff");
    }

    #[test]
    fn clearing_a_yard_threat_counts_only_the_named_cat() {
        let (mut sim, p, cat, dog) = cat_bluff_world();
        sim.agents[p].kingdom = Some(0);
        sim.agents[p].rank = kingdom::Rank::Member;
        sim.agents[cat].body.p = [3.0, 27.0];
        sim.agents[cat].body.z = sim.solids.ground([3.0, 27.0]);
        let q = kingdom::quest::offered_for(&sim, 0).expect("an offer");
        assert_eq!(q.kind, kingdom::quest::QuestKind::ClearYardThreat);
        sim.active_quest = Some(q);
        let dog_p = sim.agents[dog].body.p;
        kingdom::quest::on_trespasser_driven_off(&mut sim, p, dog, dog_p);
        assert!(sim.active_quest.as_ref().is_some_and(|q| q.progress == 0), "driving off a dog does not clear the cat from the yard");
        let cat_p = sim.agents[cat].body.p;
        kingdom::quest::on_trespasser_driven_off(&mut sim, p, cat, cat_p);
        assert!(sim.active_quest.is_none(), "driving off the named cat completes the quest");
    }

    #[test]
    fn a_dog_nearer_the_seat_than_the_cat_is_never_the_yard_threat() {
        let (mut sim, p, cat, dog) = cat_bluff_world();
        sim.agents[p].kingdom = Some(0);
        sim.agents[p].rank = kingdom::Rank::Member;
        sim.agents[cat].body.p = [12.0, 24.0];
        sim.agents[cat].body.z = sim.solids.ground([12.0, 24.0]);
        let d = &mut sim.agents[dog];
        d.sheltered = false;
        d.present = true;
        d.body.indoor = None;
        d.body.p = [1.0, 21.0];
        sim.agents[dog].body.z = sim.solids.ground([1.0, 21.0]);
        let offers = kingdom::quest::offered_quests_for(&sim, 0);
        let yard: Vec<_> = offers.iter().filter(|q| q.kind == kingdom::quest::QuestKind::ClearYardThreat).collect();
        assert!(!yard.is_empty(), "the prowling cat is still a yard threat");
        assert!(yard.iter().all(|q| q.target_agent == Some(sim.agents[cat].id)), "only the cat is named: {:?}", yard.iter().map(|q| q.target_agent).collect::<Vec<_>>());
        sim.agents[cat].sheltered = true;
        let offers = kingdom::quest::offered_quests_for(&sim, 0);
        assert!(!offers.iter().any(|q| q.kind == kingdom::quest::QuestKind::ClearYardThreat), "with the cat indoors a dog is not offered as the yard threat");
    }

    #[test]
    fn a_member_with_a_cat_prowling_near_the_seat_is_asked_to_clear_it_first() {
        let (mut sim, p, cat, _) = cat_bluff_world();
        sim.agents[p].kingdom = Some(0);
        sim.agents[p].rank = kingdom::Rank::Member;
        sim.agents[cat].body.p = [3.0, 27.0];
        sim.agents[cat].body.z = sim.solids.ground([3.0, 27.0]);
        let q = kingdom::quest::offered_for(&sim, 0).expect("an offer");
        assert_eq!(q.kind, kingdom::quest::QuestKind::ClearYardThreat);
        assert_eq!(q.target_agent, Some(sim.agents[cat].id));
    }

    #[test]
    fn elevated_tree_hollow_requires_vertical_proximity_to_claim_and_stash() {
        init_defs();
        let map = Map { meta: Meta { lat: 43.666, lon: -79.417, half_size: 40.0, label: "hollow_test".into(), ..Meta::default() }, ..Map::default() };
        let mut layer = GameLayer::default();
        layer.dens.push(map::game::Den {
            species: "raccoon".into(),
            kind: "hollow".into(),
            p: [0.0, 0.0],
            z: 6.35,
            facing: [1.0, 0.0],
            entrance: [0.3, 0.3],
            sleeps: 1,
            nursery: false,
            latrine: None,
            holes: vec![],
            from: String::new(),
        });
        let spec = Spec {
            start: "2026-09-12 20:15:00".into(),
            seed: 42,
            bare: true,
            player: Some(Spawn { kind: "raccoon".into(), at: [1.2, 0.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
            ..Spec::default()
        };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        let p = sim.player.unwrap();
        sim.agents[p].body.yaw = geom::yaw_of([-1.0, 0.0]);
        sim.agents[p].cargo = 1;
        sim.agents[p].cargo_kind = CargoKind::Food;
        assert!(kingdom::vacant_den_near_gaze(&sim, p, 4.5, None).is_none());
        assert!(!kingdom::claim_den(&mut sim, p));
        sim.player_home_den = Some(0);
        assert!(kingdom::den_stash_here(&sim, p).is_none());
        sim.player_home_den = None;
        sim.agents[p].body.z = 5.5;
        assert_eq!(kingdom::vacant_den_near_gaze(&sim, p, 4.5, None).map(|x| x.0), Some(0));
        assert!(kingdom::claim_den(&mut sim, p));
        assert_eq!(sim.player_home_den, Some(0));
        assert_eq!(kingdom::den_stash_here(&sim, p), Some(0));
    }

    #[test]
    fn humans_do_not_jump_stand_on_or_route_over_fences_and_hedges() {
        init_defs();
        let mut map = Map { meta: Meta { lat: 43.666, lon: -79.417, half_size: 30.0, label: "fence_test".into(), ..Meta::default() }, ..Map::default() };
        map.barriers.push(map::schema::Barrier {
            line: vec![[2.0, -4.0], [2.0, 4.0]],
            height: 1.75,
            form: "panel".into(),
            material: "wood".into(),
            ..Default::default()
        });
        map.barriers.push(map::schema::Barrier {
            line: vec![[-4.0, -4.0], [-4.0, 4.0]],
            height: 1.2,
            form: "hedge".into(),
            ..Default::default()
        });
        let sim = Sim::new(map, GameLayer::default(), Spec { start: "2026-09-12 20:15:00".into(), seed: 7, bare: true, ..Spec::default() }).expect("sim");
        let (fz_panel, on_panel) = sim.solids.floor_for_body([2.0, 0.0], 0.25, 3.0, None, None, true);
        let (fz_hedge, on_hedge) = sim.solids.floor_for_body([-4.0, 0.0], 0.25, 3.0, None, None, true);
        assert_eq!(fz_panel, 0.0);
        assert!(on_panel.is_none());
        assert_eq!(fz_hedge, 0.0);
        assert!(on_hedge.is_none());
        let mut person = Body::new(Traits::of(PERSON, 30.0, 1.0).unwrap(), [1.3, 0.0], 0.0);
        for _ in 0..20 {
            let _ = body::step(&mut person, &Intent { dir: [1.0, 0.0], gait: Some(Gait::Run), jump: true, drop: false, enter: false }, &sim.solids, 0.05);
            assert!(person.z <= 0.1, "person must not jump onto cedar fence: z={}", person.z);
        }
        let mut hedger = Body::new(Traits::of(PERSON, 30.0, 1.0).unwrap(), [-3.3, 0.0], 0.0);
        for _ in 0..20 {
            let _ = body::step(&mut hedger, &Intent { dir: [-1.0, 0.0], gait: Some(Gait::Run), jump: true, drop: false, enter: false }, &sim.solids, 0.05);
            assert!(!matches!(hedger.mode, body::Mode::Vault { .. }), "person must not vault hedge");
            assert!(hedger.z <= 0.1, "person must not jump onto hedge: z={}", hedger.z);
        }
        let mut nav = crate::body::nav::Nav::new(&sim.solids, 30.0);
        let p_body = Body::new(Traits::of(PERSON, 30.0, 1.0).unwrap(), [0.0, 0.0], 0.0);
        let route = nav.path(&p_body, [0.0, 0.0], [5.0, 0.0]).expect("route around fence");
        assert!(route.iter().any(|pt| pt[1].abs() > 3.5), "person nav should route around fence, not over it: {route:?}");
    }

    #[test]
    fn pedestrian_steers_around_ground_den_mound() {
        init_defs();
        let map = Map {
            meta: Meta { lat: 51.215, lon: -0.799, half_size: 20.0, label: "mound_test".into(), ..Meta::default() },
            ..Map::default()
        };
        let mut layer = GameLayer::default();
        layer.dens.push(map::game::Den {
            species: "badger".into(),
            kind: "earth".into(),
            p: [0.0, 0.0],
            z: 0.0,
            facing: [-1.0, 0.0],
            entrance: [0.28, 0.2],
            holes: vec![],
            sleeps: 1,
            nursery: false,
            latrine: None,
            from: String::new(),
        });
        let spec = Spec {
            start: "2026-09-20 19:30:00".into(),
            seed: 9,
            bare: true,
            spawns: vec![Spawn {
                kind: PERSON.into(),
                at: [-4.5, 0.15],
                age: 34.0,
                name: "Walker".into(),
                goal: Some([4.5, 0.15]),
                gait: Some("walk".into()),
            }],
            ..Spec::default()
        };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        sim.agents[0].script = None;
        sim.agents[0].has_mind = true;
        sim.agents[0].mind.walker = Some(crate::body::nav::Walker::new([4.5, 0.15], Gait::Walk));
        sim.agents[0].mind.target = Some(crate::mind::Target::Point([4.5, 0.15]));
        let mut min_dist = f64::INFINITY;
        for _ in 0..220 {
            sim.step(&[]);
            min_dist = min_dist.min(geom::dist(sim.agents[0].body.p, [0.0, 0.0]));
        }
        assert!(min_dist >= 1.1, "pedestrian should deflect around the den mouth/mound instead of walking over it: min_dist={min_dist:.2}");
    }

    #[test]
    fn cat_los_blocks_bush_hits_and_standing_badger_keeps_food() {
        init_defs();
        let map = Map {
            meta: Meta { lat: 51.215, lon: -0.799, half_size: 20.0, label: "combat_test".into(), ..Meta::default() },
            barriers: vec![map::schema::Barrier {
                kind: "fence".into(),
                form: "panel".into(),
                height: 2.0,
                see_through: Some(0.2),
                line: vec![[0.6, -4.0], [0.6, 4.0]],
                ..Default::default()
            }],
            ..Map::default()
        };
        let spec = Spec {
            start: "2026-09-20 20:00:00".into(),
            seed: 5,
            bare: true,
            player: Some(Spawn { kind: "eurasian_badger".into(), at: [0.0, 0.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
            spawns: vec![Spawn { kind: "cat".into(), at: [1.1, 0.0], age: 3.0, name: "Bella".into(), goal: None, gait: None }],
            ..Spec::default()
        };
        let mut sim = Sim::new(map.clone(), GameLayer::default(), spec).expect("sim");
        let p = sim.player.unwrap();
        let cat = sim.agents.iter().position(|a| a.name == "Bella").unwrap();
        sim.agents[cat].role = "cat".into();
        sim.agents[cat].mind.react = Some(crate::mind::Reaction { does: "chase".into(), at: sim.agents[p].id, until: sim.now() + 10.0 });
        let hp0 = sim.agents[p].vitals.health;
        for _ in 0..40 {
            sim.step(&[]);
        }
        assert_eq!(sim.agents[p].vitals.health, hp0, "panel fence with partial see_through must block invisible cat hits");

        let open_map = Map {
            meta: Meta { lat: 51.215, lon: -0.799, half_size: 20.0, label: "combat_open".into(), ..Meta::default() },
            ..Map::default()
        };
        let open_spec = Spec {
            start: "2026-09-20 20:00:00".into(),
            seed: 5,
            bare: true,
            player: Some(Spawn { kind: "eurasian_badger".into(), at: [0.0, 0.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
            spawns: vec![Spawn { kind: "cat".into(), at: [0.55, 0.0], age: 3.0, name: "Bella".into(), goal: None, gait: None }],
            ..Spec::default()
        };
        let mut osim = Sim::new(open_map, GameLayer::default(), open_spec).expect("osim");
        let op = osim.player.unwrap();
        let opid = osim.agents[op].id;
        let ocat = osim.agents.iter().position(|a| a.name == "Bella").unwrap();
        osim.agents[ocat].role = "cat".into();
        osim.agents[op].cargo = 1;
        osim.agents[op].cargo_kind = CargoKind::Food;
        osim.agents[ocat].mind.aware.insert(opid, 2.0);
        osim.agents[ocat].mind.react = Some(crate::mind::Reaction { does: "chase".into(), at: opid, until: osim.now() + 12.0 });
        let mut hit_seen = false;
        for _ in 0..80 {
            osim.step(&[]);
            if osim.combat_events.iter().any(|e| e.attacker == ocat && e.target == Some(op) && e.kind == CombatEventKind::Hit) {
                hit_seen = true;
                break;
            }
        }
        assert!(hit_seen, "cat in open LOS should complete telegraph and hit badger");
        assert_eq!(osim.agents[op].cargo, 1, "single light cat scratch must not force a healthy standing badger to drop carried food");
    }

    #[test]
    fn climbing_cat_descends_instead_of_hovering_when_entering_chase() {
        init_defs();
        let map = Map {
            meta: Meta { lat: 51.215, lon: -0.799, half_size: 20.0, label: "climb_combat".into(), ..Meta::default() },
            trees: vec![Tree {
                p: [0.0, 0.0],
                height: 8.0,
                crown: 4.0,
                crown_base: 2.5,
                leaf: "broadleaf".into(),
                species: String::new(),
                genus: String::new(),
                leaf_cycle: String::new(),
                trunk: 0.4,
                form: String::new(),
                form_from: String::new(),
                profile: vec![],
                source: String::new(),
                inferred: false,
                filled_by: String::new(),
            }],
            ..Map::default()
        };
        let spec = Spec {
            start: "2026-09-20 20:00:00".into(),
            seed: 5,
            bare: true,
            player: Some(Spawn { kind: "eurasian_badger".into(), at: [1.2, 0.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
            spawns: vec![Spawn { kind: "cat".into(), at: [0.3, 0.0], age: 3.0, name: "Bella".into(), goal: None, gait: None }],
            ..Spec::default()
        };
        let mut sim = Sim::new(map, GameLayer::default(), spec).expect("sim");
        let p = sim.player.unwrap();
        let cat = sim.agents.iter().position(|a| a.name == "Bella").unwrap();
        sim.agents[cat].role = "cat".into();
        let tree_solid = sim.solids.list.iter().position(|s| matches!(s.owner, crate::body::solids::Owner::Tree(_))).expect("tree solid");
        sim.agents[cat].body.mode = body::Mode::Climb { solid: tree_solid, normal: [1.0, 0.0], up: true };
        sim.agents[cat].body.z = 2.4;
        sim.agents[cat].mind.react = Some(crate::mind::Reaction { does: "chase".into(), at: sim.agents[p].id, until: sim.now() + 10.0 });
        for _ in 0..220 {
            sim.step(&[]);
        }
        assert!(sim.agents[cat].body.z < 0.8, "climbing cat entering chase must descend rather than hover on the trunk: z={}", sim.agents[cat].body.z);
        assert!(!matches!(sim.agents[cat].body.mode, body::Mode::Climb { .. }));
    }

    #[test]
    fn sleeping_squirrel_shelters_in_elevated_drey_and_startles_near_badger() {
        init_defs();
        let map = Map {
            meta: Meta { lat: 51.215, lon: -0.799, half_size: 20.0, label: "squirrel_wake".into(), ..Meta::default() },
            trees: vec![Tree {
                p: [2.0, 0.0],
                height: 12.0,
                crown: 5.0,
                crown_base: 4.0,
                leaf: "broadleaf".into(),
                species: String::new(),
                genus: String::new(),
                leaf_cycle: String::new(),
                trunk: 0.4,
                form: String::new(),
                form_from: String::new(),
                profile: vec![],
                source: String::new(),
                inferred: false,
                filled_by: String::new(),
            }],
            ..Map::default()
        };
        let mut layer = GameLayer::default();
        layer.dens.push(map::game::Den {
            species: "grey_squirrel".into(),
            kind: "drey".into(),
            p: [2.0, 0.0],
            z: 8.0,
            facing: [1.0, 0.0],
            entrance: [0.1, 0.1],
            holes: vec![],
            sleeps: 1,
            nursery: false,
            latrine: None,
            from: String::new(),
        });
        let spec = Spec {
            start: "2026-09-20 22:00:00".into(),
            seed: 9,
            bare: true,
            player: Some(Spawn { kind: "eurasian_badger".into(), at: [-5.0, 0.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
            spawns: vec![Spawn { kind: "grey_squirrel".into(), at: [2.0, 0.0], age: 2.0, name: "Linden".into(), goal: None, gait: None }],
            ..Spec::default()
        };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        let sq = sim.agents.iter().position(|a| a.name == "Linden").unwrap();
        sim.agents[sq].dens.push(0);
        sim.den_owners[0] = Some(sq);
        for _ in 0..40 {
            sim.step(&[]);
        }
        assert!(sim.agents[sq].sheltered, "sleeping squirrel at elevated drey should shelter in the canopy rather than freeze on bare ground");
        sim.agents[sq].sheltered = false;
        sim.agents[sq].mind.act = None;
        sim.agents[sq].mind.until = None;
        sim.agents[sq].body.p = [0.0, 0.0];
        let p = sim.player.unwrap();
        sim.agents[p].body.p = [0.9, 0.0];
        let start_p = sim.agents[sq].body.p;
        for _ in 0..60 {
            sim.step(&[]);
        }
        let moved = geom::dist(sim.agents[sq].body.p, start_p);
        assert!(sim.agents[sq].mind.threat.is_some() || moved > 0.3 || sim.agents[sq].body.z > 0.2, "squirrel caught on ground inches from badger must startle and react: moved={moved:.2} z={:.2}", sim.agents[sq].body.z);
    }

    #[test]
    fn elevated_drey_is_not_spotted_when_gazing_horizontally() {
        let mut map = map::schema::Map::default();
        map.meta.half_size = 40.0;
        let mut layer = map::game::GameLayer::default();
        layer.dens.push(map::game::Den {
            species: "grey_squirrel".into(),
            kind: "drey".into(),
            p: [4.0, 0.0],
            z: 14.0,
            facing: [1.0, 0.0],
            entrance: [0.2, 0.2],
            holes: vec![],
            sleeps: 1,
            nursery: false,
            latrine: None,
            from: String::new(),
        });
        let spec = Spec {
            start: "2026-09-20 19:15:00".into(),
            seed: 5,
            bare: true,
            player: Some(Spawn { kind: "eurasian_badger".into(), at: [0.0, 0.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
            ..Spec::default()
        };
        let sim = Sim::new(map, layer, spec).expect("sim");
        let p = sim.player.unwrap();
        assert!(sim.visible_den_near_gaze(p, crate::world::DEN_SIGHT_M, Some([1.0, 0.0, 0.0])).is_none());
        let up = crate::geom::norm([4.0, 0.0]);
        assert!(sim.visible_den_near_gaze(p, crate::world::DEN_SIGHT_M, Some([up[0] * 0.3, 0.0, 0.95])).is_some());
    }

    #[test]
    fn opaque_panel_fence_blocks_cat_warn_reaction() {
        let mut map = map::schema::Map::default();
        map.meta.half_size = 20.0;
        map.barriers.push(map::schema::Barrier {
            kind: "fence".into(),
            form: "panel".into(),
            line: vec![[0.0, -5.0], [0.0, 5.0]],
            height: 2.0,
            see_through: Some(0.4),
            ..Default::default()
        });
        let spec = Spec {
            start: "2026-09-20 19:15:00".into(),
            seed: 12,
            bare: true,
            player: Some(Spawn { kind: "eurasian_badger".into(), at: [-2.0, 0.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
            spawns: vec![Spawn { kind: "cat".into(), at: [1.5, 0.0], age: 2.0, name: "Poppy".into(), goal: None, gait: None }],
            ..Spec::default()
        };
        let mut sim = Sim::new(map, map::game::GameLayer::default(), spec).expect("sim");
        let cat = sim.agents.iter().position(|a| a.name == "Poppy").unwrap();
        let pid = sim.agents[sim.player.unwrap()].id;
        sim.agents[cat].mind.react = Some(crate::mind::Reaction { does: "warn".into(), at: pid, until: sim.now() + 5.0 });
        for _ in 0..4 {
            sim.step(&[]);
        }
        assert!(sim.agents[cat].mind.react.as_ref().is_none_or(|r| r.does != "warn"), "opaque panel fence must block cat warn reaction: {:?}", sim.agents[cat].mind.react);
    }

    #[test]
    fn woodpile_and_garden_table_height_zero_have_accurate_solids() {
        init_defs();
        let mut map = Map {
            meta: Meta { lat: 51.215, lon: -0.799, half_size: 20.0, label: "yard_props".into(), ..Meta::default() },
            props: vec![
                map::schema::Prop {
                    kind: "woodpile".into(),
                    p: [0.0, 0.0],
                    yaw: 0.0,
                    height: 0.0,
                    text: String::new(),
                    source: "fill".into(),
                    inferred: true,
                    attrs: Default::default(),
                    filled_by: String::new(),
                },
                map::schema::Prop {
                    kind: "garden_table".into(),
                    p: [6.0, 0.0],
                    yaw: 0.0,
                    height: 0.0,
                    text: String::new(),
                    source: "fill".into(),
                    inferred: true,
                    attrs: Default::default(),
                    filled_by: String::new(),
                },
            ],
            ..Map::default()
        };
        map.meta.label = "yard_props".into();
        let spec = Spec {
            start: "2026-09-20 19:15:00".into(),
            seed: 3,
            bare: true,
            player: Some(Spawn { kind: "eurasian_badger".into(), at: [-5.0, 0.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
            ..Spec::default()
        };
        let sim = Sim::new(map, GameLayer::default(), spec).expect("sim");
        let p = sim.player.unwrap();
        let bt = &sim.agents[p].body.t;
        let low_probe = crate::body::solids::Probe { r: bt.radius, z0: 0.05, z1: bt.height, squeeze: bt.squeeze, opens: false, enter: false, indoor: None };
        let high_probe = crate::body::solids::Probe { r: bt.radius, z0: 0.68, z1: 1.24, squeeze: bt.squeeze, opens: false, enter: false, indoor: None };
        assert!(sim.solids.hit([0.9, 0.0], &low_probe).is_some(), "woodpile side must block badger");
        assert!(sim.solids.hit([-0.9, 0.0], &high_probe).is_some(), "woodpile roof height must block");
        assert!(sim.solids.hit([6.0, 0.0], &low_probe).is_none(), "garden_table center underneath must stay open for badger");
        assert!(sim.solids.hit([6.0, 0.0], &high_probe).is_some(), "garden_table tabletop must block at 0.65..0.74");
    }

    #[test]
    fn climbing_cat_drops_from_tree_when_unthreatened_and_never_freezes_upright_at_base() {
        init_defs();
        let map = Map {
            meta: Meta { lat: 51.215, lon: -0.799, half_size: 20.0, label: "cat_drop".into(), ..Meta::default() },
            trees: vec![Tree {
                p: [0.0, 0.0],
                height: 10.0,
                crown: 4.0,
                crown_base: 4.5,
                leaf: "broadleaf".into(),
                species: String::new(),
                genus: String::new(),
                leaf_cycle: String::new(),
                trunk: 0.5,
                form: String::new(),
                form_from: String::new(),
                profile: vec![],
                source: String::new(),
                inferred: false,
                filled_by: String::new(),
            }],
            ..Map::default()
        };
        let spec = Spec {
            start: "2026-09-20 20:00:00".into(),
            seed: 7,
            bare: true,
            player: Some(Spawn { kind: "eurasian_badger".into(), at: [10.0, 10.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
            spawns: vec![Spawn { kind: "cat".into(), at: [0.3, 0.0], age: 3.0, name: "Milo".into(), goal: None, gait: None }],
            ..Spec::default()
        };
        let mut sim = Sim::new(map, GameLayer::default(), spec).expect("sim");
        let cat = sim.agents.iter().position(|a| a.name == "Milo").unwrap();
        sim.agents[cat].role = "cat".into();
        let tree_solid = sim.solids.list.iter().position(|s| matches!(s.owner, crate::body::solids::Owner::Tree(_))).expect("tree solid");

        let mut b = sim.agents[cat].body.clone();
        b.mode = body::Mode::Climb { solid: tree_solid, normal: [1.0, 0.0], up: true };
        b.p = [0.4, 0.0];
        b.z = 0.2;
        let low_r = geom::dist(b.p, [0.0, 0.0]);
        b.z = 4.0;
        body::step(&mut b, &body::Intent { dir: [0.0, 0.0], gait: Some(body::Gait::Walk), jump: false, drop: false, enter: false }, &sim.solids, 0.05);
        let high_r = geom::dist(b.p, [0.0, 0.0]);
        assert!(high_r < low_r + 0.05 && high_r < 0.35, "tapered tree trunk climb contact should hug trunk higher up: high_r={high_r:.3}");

        let mut base_b = sim.agents[cat].body.clone();
        base_b.mode = body::Mode::Climb { solid: tree_solid, normal: [1.0, 0.0], up: true };
        base_b.p = [0.35, 0.0];
        base_b.z = sim.solids.ground([0.35, 0.0]) + 0.08;
        body::step(&mut base_b, &body::Intent::default(), &sim.solids, 0.05);
        assert_eq!(base_b.mode, body::Mode::Ground, "neutral input near trunk base must detach to ground instead of freezing upright");

        sim.agents[cat].body.mode = body::Mode::Climb { solid: tree_solid, normal: [1.0, 0.0], up: true };
        sim.agents[cat].body.z = 4.4;
        sim.agents[cat].mind.target = Some(crate::mind::Target::Tree([0.0, 0.0]));
        sim.agents[cat].mind.threat = None;
        for _ in 0..160 {
            sim.step(&[]);
        }
        assert_eq!(sim.agents[cat].body.mode, body::Mode::Ground, "unthreatened cat with Tree target must dismount to ground");
        assert!(sim.agents[cat].body.z < 0.5, "unthreatened cat must return to ground level: z={}", sim.agents[cat].body.z);
    }

    #[test]
    fn starter_badger_prefers_hedge_tucked_earth_over_open_meadow() {
        init_defs();
        let mut map = Map {
            meta: Meta { lat: 51.215, lon: -0.799, half_size: 80.0, label: "hedge_earth".into(), ..Meta::default() },
            ..Map::default()
        };
        map.barriers.push(map::schema::Barrier {
            kind: "hedge".into(),
            form: "hedge".into(),
            line: vec![[47.0, -8.0], [47.0, 8.0]],
            height: 1.8,
            ..Default::default()
        });
        let mut layer = GameLayer::default();
        layer.dens.push(map::game::Den {
            species: "eurasian_badger".into(),
            kind: "earth".into(),
            p: [-45.0, 0.0],
            z: 0.0,
            facing: [1.0, 0.0],
            entrance: [0.0, 0.0],
            holes: vec![],
            sleeps: 1,
            nursery: false,
            latrine: None,
            from: String::new(),
        });
        layer.dens.push(map::game::Den {
            species: "eurasian_badger".into(),
            kind: "earth".into(),
            p: [45.0, 0.0],
            z: 0.0,
            facing: [-1.0, 0.0],
            entrance: [0.0, 0.0],
            holes: vec![],
            sleeps: 1,
            nursery: false,
            latrine: None,
            from: String::new(),
        });
        let spec = Spec {
            start: "2026-09-20 19:15:00".into(),
            seed: 11,
            bare: true,
            player: Some(Spawn { kind: "eurasian_badger".into(), at: [0.0, 0.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
            ..Spec::default()
        };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        let p_idx = sim.player.unwrap();
        let _ = sim.place_player_calm_pocket(p_idx);
        let pp = sim.agents[p_idx].body.p;
        let d_open = geom::dist(pp, [-45.0, 0.0]);
        let d_hedge = geom::dist(pp, [45.0, 0.0]);
        assert!(d_hedge < d_open, "starter badger should prefer hedge-tucked earth [45,0] over open meadow [-45,0], got pp={pp:?} d_hedge={d_hedge:.1} d_open={d_open:.1}");
    }
