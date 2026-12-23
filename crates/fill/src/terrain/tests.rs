use super::*;
use map::schema::{Barrier, Building, Street};

    fn steep_map() -> Map {
        let cell = 2.0;
        let (nx, ny) = (21, 21);
        let (x0, y0) = (-20.0, -20.0);
        let mut z = Vec::with_capacity(nx * ny);
        for _j in 0..ny {
            for i in 0..nx {
                let x = x0 + i as f64 * cell;
                z.push((0.60 * x) as f32);
            }
        }
        let mut m = Map::default();
        m.meta.half_size = 20.0;
        m.terrain = Some(Terrain { cell, x0, y0, nx, ny, datum: 20.0, z, filled: vec![] });
        let mut s_ns = Street::default();
        s_ns.id = 0;
        s_ns.lanes = 2;
        s_ns.half = [3.5, 3.5];
        s_ns.line = vec![[0.0, -18.0], [0.0, 0.0], [0.0, 18.0]];
        let mut s_ew = Street::default();
        s_ew.id = 1;
        s_ew.lanes = 2;
        s_ew.half = [3.5, 3.5];
        s_ew.line = vec![[0.0, 0.0], [18.0, 0.0]];
        m.streets = vec![s_ns, s_ew];
        let mut b = Building::default();
        b.id = 0;
        b.base = 0.0;
        b.eave = 6.0;
        b.levels = 2.0;
        b.rings = vec![vec![[-16.0, -6.0], [-8.0, -6.0], [-8.0, 6.0], [-16.0, 6.0], [-16.0, -6.0]]];
        m.buildings = vec![b];
        m
    }

    #[test]
    fn rail_deck_tracks_absolute_elevation_across_a_graded_cut() {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let mut map = steep_map();
        let line: Vec<_> = (-8..=8).map(|i| [i as f64 * 2.0, 0.0]).collect();
        let mut deck: Vec<_> = line.iter().map(|&p| 12.0 + 0.02 * p[0] - map.terrain.as_ref().unwrap().at(p)).collect();
        deck[7] += 7.0;
        deck[8] = 0.0;
        map.bridges.push(map::schema::Bridge { kind: "rail".into(), line, deck, deck_from: "lidar".into(), ..Default::default() });
        let mut ledger = map::ledger::Ledger::default();
        run(&mut Ctx { map: &mut map, area: None, ledger: &mut ledger, country: None }).unwrap();
        let span = &map.bridges[0];
        for (&p, &offset) in span.line.iter().zip(&span.deck) {
            assert!((map.terrain.as_ref().unwrap().at(p) + offset - 12.0 - 0.02 * p[0]).abs() < 0.01);
        }
    }

    #[test]
    fn raised_rail_approaches_clear_the_ground_without_a_vertical_step() {
        let mut z = [1.0, 2.0, 1.0, 1.0];
        let line = [[0., 0.], [2., 0.], [3., 0.], [6., 0.]];
        limit_rail_grade(&mut z, &line, 0.08);
        for (actual, expected) in z.into_iter().zip([1.84, 2.0, 1.92, 1.68]) {
            assert!((actual - expected).abs() < 1e-6);
        }
    }

    #[test]
    fn foundation_uses_supported_measurements_and_rejects_outliers() {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        for (measured, expected) in [(0.4, 0.4), (8.0, 0.0)] {
            let mut m = steep_map();
            m.terrain.as_mut().unwrap().z.fill(0.0);
            m.buildings[0].ground = Some(measured);
            grade_map(&mut m, &Def::load().unwrap());
            assert!((m.terrain.as_ref().unwrap().at([-12.0, 0.0]) - expected).abs() < 1e-4);
        }
    }

    #[test]
    fn coarse_dem_grading_levels_buildings_and_bounds_street_slopes() {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let mut m = steep_map();
        let d = Def { max_grade: 0.28, junction_grade: 0.05, max_ground_slope: 0.85, node_snap: 0.5, blend_dist: 24.0, grade_iters: 1000, blend_iters: 200 };
        let graded = grade_map(&mut m, &d);
        assert!(graded > 0);
        let tr = m.terrain.as_ref().unwrap();

        let wall_zs: Vec<f64> = m.buildings[0].rings[0].iter().map(|p| tr.at(*p)).collect();
        let span = wall_zs.iter().cloned().fold(f64::NEG_INFINITY, f64::max) - wall_zs.iter().cloned().fold(f64::INFINITY, f64::min);
        assert!(span < 0.05, "expected flat building pad, got span {span:.3} m");

        for y in (-16..=16).step_by(2) {
            let cf = (tr.at([3.5, y as f64]) - tr.at([-3.5, y as f64])).abs() / 7.0;
            assert!(cf <= 0.12, "cross-fall at y={y} was {cf:.3}");
        }

        for x in (0..16).step_by(2) {
            let g = (tr.at([(x + 2) as f64, 0.0]) - tr.at([x as f64, 0.0])).abs() / 2.0;
            assert!(g <= 0.31, "grade at x={x} was {g:.3}");
        }
    }

    #[test]
    fn retaining_wall_pins_sharp_drop_and_rail_grades_without_cliff_spikes() {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let cell = 2.0;
        let (nx, ny) = (25, 25);
        let (x0, y0) = (-24.0, -24.0);
        let mut z = vec![0.0f32; nx * ny];
        for j in 0..ny {
            let y = y0 + j as f64 * cell;
            for i in 0..nx {
                let x = x0 + i as f64 * cell;
                z[j * nx + i] = if y >= 0.0 { 4.0 } else { 0.0 };
                if (x - 8.0).abs() < 1.0 && (y + 10.0).abs() < 1.0 {
                    z[j * nx + i] = 8.5;
                }
            }
        }
        let mut m = Map::default();
        m.meta.half_size = 24.0;
        m.terrain = Some(Terrain { cell, x0, y0, nx, ny, datum: 0.0, z, filled: vec![] });
        m.barriers.push(map::schema::Barrier {
            kind: "retaining_wall".into(),
            line: vec![[-20.0, 0.0], [20.0, 0.0]],
            ..Default::default()
        });
        m.rails.push(map::schema::Rail {
            kind: "rail".into(),
            gauge: 1.435,
            in_street: false,
            line: vec![[-20.0, -10.0], [20.0, -10.0]],
            inferred: false,
        });
        let mut ledger = map::ledger::Ledger::default();
        let mut ctx = Ctx { map: &mut m, area: None, ledger: &mut ledger, country: Some("FRA".into()) };
        run(&mut ctx).unwrap();
        let tr = m.terrain.as_ref().unwrap();
        assert_eq!(m.barriers[0].attrs.get("high_side").map(String::as_str), Some("left"));
        assert!(tr.at([0.0, 2.0]) - tr.at([0.0, -2.0]) > 2.5, "retaining wall step must stay crisp across wall");
        let rail_dz = (tr.at([10.0, -10.0]) - tr.at([8.0, -10.0])).abs() / 2.0;
        assert!(rail_dz <= 0.12, "rail grade must smooth out 8.5m cliff spike, got slope {rail_dz:.3}");
        assert!(tr.at([8.0, -10.0]) < 2.0, "spike under rail must be filtered, got {}", tr.at([8.0, -10.0]));
    }

    #[test]
    fn steep_unmapped_hillside_synthesizes_masonry_retaining_wall() {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let cell = 2.0;
        let (nx, ny) = (25, 25);
        let (x0, y0) = (-24.0, -24.0);
        let mut z = vec![0.0f32; nx * ny];
        for j in 0..ny {
            let y = y0 + j as f64 * cell;
            for i in 0..nx {
                z[j * nx + i] = if y >= 4.0 { 4.5 } else { 0.0 };
            }
        }
        let mut m = Map::default();
        m.meta.half_size = 24.0;
        m.meta.fabric.era_regime = Some("1980_plus".into());
        m.terrain = Some(Terrain { cell, x0, y0, nx, ny, datum: 0.0, z, filled: vec![] });
        m.streets.push(Street {
            id: 1,
            lanes: 2,
            half: [3.0, 3.0],
            sidewalk: [1.5, 1.5],
            line: vec![[-20.0, -4.0], [20.0, -4.0]],
            ..Street::default()
        });
        let mut ledger = map::ledger::Ledger::default();
        let mut ctx = Ctx { map: &mut m, area: None, ledger: &mut ledger, country: Some("CHE".into()) };
        run(&mut ctx).unwrap();

        let synth: Vec<&Barrier> = m.barriers.iter().filter(|b| b.kind == "retaining_wall" && b.filled_by == "terrain").collect();
        assert!(!synth.is_empty(), "expected synthesized cut-bank retaining wall");
        for w in &synth {
            assert_ne!(w.material, "wood");
            assert!(matches!(w.material.as_str(), "stone" | "concrete" | "brick"));
            assert_eq!(w.form, "wall");
            assert!(w.attrs.contains_key("high_side"));
            let pts: Vec<P> = w.line.iter().map(|q| P { x: q[0], y: q[1] }).collect();
            assert!(gx::length(&pts) >= 3.0);
        }
    }

    #[test]
    fn bridge_abutment_apron_smooths_steep_bank() {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let cell = 2.0;
        let (nx, ny) = (25, 25);
        let (x0, y0) = (-24.0, -24.0);
        let mut z = vec![0.0f32; nx * ny];
        for j in 0..ny {
            for i in 0..nx {
                let x = x0 + i as f64 * cell;
                z[j * nx + i] = if x.abs() < 6.0 { 0.0 } else { 3.0 };
            }
        }
        let mut m = Map::default();
        m.meta.half_size = 24.0;
        m.terrain = Some(Terrain { cell, x0, y0, nx, ny, datum: 0.0, z, filled: vec![] });
        m.streets.push(Street {
            id: 1,
            lanes: 2,
            half: [3.0, 3.0],
            line: vec![[-22.0, 0.0], [-6.0, 0.0]],
            ..Street::default()
        });
        m.streets.push(Street {
            id: 2,
            lanes: 2,
            half: [3.0, 3.0],
            line: vec![[6.0, 0.0], [22.0, 0.0]],
            ..Street::default()
        });
        m.bridges.push(map::schema::Bridge {
            kind: "road".into(),
            rings: vec![vec![[-6.0, -3.5], [6.0, -3.5], [6.0, 3.5], [-6.0, 3.5], [-6.0, -3.5]]],
            line: vec![[-6.0, 0.0], [6.0, 0.0]],
            deck: vec![3.0, 3.0],
            deck_from: "layer".into(),
            ..Default::default()
        });
        let mut ledger = map::ledger::Ledger::default();
        let mut ctx = Ctx { map: &mut m, area: None, ledger: &mut ledger, country: Some("CHE".into()) };
        run(&mut ctx).unwrap();
        let tr = m.terrain.as_ref().unwrap();
        assert!(tr.at([-7.0, 0.0]) > 2.2, "expected bridge abutment apron elevated cleanly, got {}", tr.at([-7.0, 0.0]));
    }

    fn max_non_wall_step(tr: &Terrain, barriers: &[Barrier], lim: f64) -> (f64, usize) {
        let mut worst = 0.0f64;
        let mut fails = 0usize;
        for j in 0..tr.ny {
            for i in 0..tr.nx {
                let p0 = [tr.x0 + i as f64 * tr.cell, tr.y0 + j as f64 * tr.cell];
                let z0 = tr.z[j * tr.nx + i] as f64;
                for (ni, nj) in [(i + 1, j), (i, j + 1)] {
                    if ni >= tr.nx || nj >= tr.ny {
                        continue;
                    }
                    let p1 = [tr.x0 + ni as f64 * tr.cell, tr.y0 + nj as f64 * tr.cell];
                    let dz = (tr.z[nj * tr.nx + ni] as f64 - z0).abs();
                    if dz <= lim {
                        continue;
                    }
                    let near_wall = barriers.iter().any(|b| {
                        matches!(b.kind.as_str(), "retaining_wall" | "wall")
                            && b.line.windows(2).any(|w| {
                                let mid = [(p0[0] + p1[0]) * 0.5, (p0[1] + p1[1]) * 0.5];
                                let dx = w[1][0] - w[0][0];
                                let dy = w[1][1] - w[0][1];
                                let len2 = dx * dx + dy * dy;
                                let t = if len2 > 1e-9 {
                                    (((mid[0] - w[0][0]) * dx + (mid[1] - w[0][1]) * dy) / len2).clamp(0.0, 1.0)
                                } else {
                                    0.0
                                };
                                let qx = w[0][0] + t * dx;
                                let qy = w[0][1] + t * dy;
                                (mid[0] - qx).hypot(mid[1] - qy) <= 3.5
                            })
                    });
                    if !near_wall {
                        worst = worst.max(dz);
                        fails += 1;
                    }
                }
            }
        }
        (worst, fails)
    }

    #[test]
    fn multicell_dem_pit_is_filtered_before_retaining_wall_synthesis() {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let cell = 2.0;
        let (nx, ny) = (25, 25);
        let (x0, y0) = (-24.0, -24.0);
        let mut z = vec![2.0f32; nx * ny];
        for j in 11..=13 {
            for i in 11..=13 {
                z[j * nx + i] = -9.85;
            }
        }
        let mut m = Map::default();
        m.meta.half_size = 24.0;
        m.terrain = Some(Terrain { cell, x0, y0, nx, ny, datum: 0.0, z, filled: vec![] });
        let mut ledger = map::ledger::Ledger::default();
        let mut ctx = Ctx { map: &mut m, area: None, ledger: &mut ledger, country: Some("DNK".into()) };
        run(&mut ctx).unwrap();
        let tr = m.terrain.as_ref().unwrap();
        assert!(tr.at([0.0, 0.0]) > 1.0, "3x3 DEM pit must be filtered, got {}", tr.at([0.0, 0.0]));
        assert!(m.barriers.iter().all(|b| b.filled_by != "terrain"), "pit must not synthesize a retaining wall");
        let (worst, fails) = max_non_wall_step(tr, &m.barriers, 1.50);
        assert_eq!(fails, 0, "expected 0 continuity fails, got {fails} (worst {worst:.2}m)");
    }

    #[test]
    fn steep_mega_building_and_road_edge_meet_continuity_limit() {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let cell = 2.0;
        let (nx, ny) = (31, 31);
        let (x0, y0) = (-30.0, -30.0);
        let mut z = vec![0.0f32; nx * ny];
        for j in 0..ny {
            let y = y0 + j as f64 * cell;
            for i in 0..nx {
                z[j * nx + i] = (0.7 * y) as f32;
            }
        }
        let mut m = Map::default();
        m.meta.half_size = 30.0;
        m.terrain = Some(Terrain { cell, x0, y0, nx, ny, datum: 0.0, z, filled: vec![] });
        m.streets.push(Street {
            id: 1,
            lanes: 2,
            half: [3.0, 3.0],
            line: vec![[-26.0, -14.0], [26.0, -14.0]],
            ..Street::default()
        });
        m.buildings.push(Building {
            rings: vec![vec![[-12.0, -8.0], [12.0, -8.0], [12.0, 22.0], [-12.0, 22.0], [-12.0, -8.0]]],
            ground: Some(10.0),
            ..Building::default()
        });
        let mut ledger = map::ledger::Ledger::default();
        let mut ctx = Ctx { map: &mut m, area: None, ledger: &mut ledger, country: Some("FRA".into()) };
        run(&mut ctx).unwrap();
        let tr = m.terrain.as_ref().unwrap();
        let (worst, fails) = max_non_wall_step(tr, &m.barriers, 1.50);
        assert_eq!(fails, 0, "expected 0 continuity fails on steep terrain + boundary, got {fails} (worst {worst:.2}m)");
    }

    #[test]
    fn high_abutment_above_underpass_clears_continuity_check() {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let cell = 2.0;
        let (nx, ny) = (25, 25);
        let (x0, y0) = (-24.0, -24.0);
        let z = vec![-5.0f32; nx * ny];
        let mut m = Map::default();
        m.meta.half_size = 24.0;
        m.terrain = Some(Terrain { cell, x0, y0, nx, ny, datum: 0.0, z, filled: vec![] });
        m.streets.push(Street {
            id: 1,
            lanes: 2,
            half: [3.0, 3.0],
            line: vec![[0.0, -22.0], [0.0, 22.0]],
            ..Street::default()
        });
        m.streets.push(Street {
            id: 2,
            lanes: 2,
            half: [3.0, 3.0],
            line: vec![[-22.0, 0.0], [-8.0, 0.0]],
            ..Street::default()
        });
        m.bridges.push(map::schema::Bridge {
            kind: "road".into(),
            rings: vec![vec![[-8.0, -3.5], [8.0, -3.5], [8.0, 3.5], [-8.0, 3.5], [-8.0, -3.5]]],
            line: vec![[-8.0, 0.0], [8.0, 0.0]],
            deck: vec![6.1, 6.1],
            deck_from: "layer".into(),
            ..Default::default()
        });
        let mut ledger = map::ledger::Ledger::default();
        let mut ctx = Ctx { map: &mut m, area: None, ledger: &mut ledger, country: Some("USA".into()) };
        run(&mut ctx).unwrap();
        let tr = m.terrain.as_ref().unwrap();
        let (worst, fails) = max_non_wall_step(tr, &m.barriers, 1.50);
        assert_eq!(fails, 0, "expected 0 continuity fails around bridge abutment, got {fails} (worst {worst:.2}m)");
    }
