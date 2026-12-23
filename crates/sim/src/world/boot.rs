use super::*;

impl Sim {
    pub fn new(map: impl Into<Arc<Map>>, layer: impl Into<Arc<GameLayer>>, spec: Spec) -> Result<Sim> {
        let map = map.into();
        let mut layer = layer.into();
        if !spec.bare {
            map::wildlife::ensure_populated(&map, Arc::make_mut(&mut layer));
            kingdom::ensure_organic_kingdoms(&map, Arc::make_mut(&mut layer));
        }
        let mut clock = Clock::new(&spec.start, map.meta.lat, map.meta.lon)?;
        if !spec.bare && spec.preset.is_none() && layer.animals.len() >= 12 {
            if let Some(ref p) = spec.player {
                if p.kind != PERSON {
                    if let Ok(tr) = Traits::of(&p.kind, p.age.max(1.0), 1.0) {
                        let h = clock.hour();
                        if !tr.is_diurnal() && (21.5..23.35).contains(&h) {
                            clock.shift_to_hour(23.6);
                        }
                    }
                }
            }
        }
        let mut things = Vec::with_capacity(layer.things.len());
        let mut thing_defs = Vec::with_capacity(layer.things.len());
        let mut sizes = Vec::with_capacity(layer.things.len());
        let mut home_things = vec![vec![]; layer.homes.len()];
        let mut water_things = vec![];
        let mut food_things = vec![];
        let mut kept_bins: Vec<Pt> = vec![];
        for (idx, t) in layer.things.iter().enumerate() {
            let Some(k) = act::def().thing.get(&t.kind) else { bail!("game layer thing kind {:?} is not in defs/sim/act.toml", t.kind) };
            let indoor = if let Some(rest) = t.from.strip_prefix("interior:") {
                rest.split('/').next().and_then(|s| s.parse::<usize>().ok()).and_then(|ii| map.interiors.get(ii)).map(|it| it.building)
            } else if t.kind == "shop_stock" {
                t.from.strip_prefix("building:").and_then(|s| s.parse::<usize>().ok())
            } else {
                None
            };
            let duplicate_bin = !spec.bare && indoor.is_none() && t.kind == "home_bin" && kept_bins.iter().any(|&q| geom::dist(q, t.p) < 2.5);
            if duplicate_bin {
                sizes.push((t.p, 0.0, 0.0));
                thing_defs.push(k);
                things.push(ThingState { kind: t.kind.clone(), p: t.p, z: t.z, home: t.home, indoor, food: 0, lid: k.lid, tipped: false, dug: None, mess: false, last_restock: i64::MIN, active: false });
                continue;
            }
            if !spec.bare && indoor.is_none() && t.kind == "home_bin" {
                kept_bins.push(t.p);
            }
            sizes.push((t.p, k.radius, k.height));
            if let Some(h) = t.home.filter(|&h| h < home_things.len()) {
                home_things[h].push(idx);
            }
            if k.water {
                water_things.push(idx);
            }
            if (!k.food.is_empty() && k.portions > 0) || k.tips {
                food_things.push(idx);
            }
            let food = if k.seasonal && t.stock <= 0.0 { 0 } else { k.portions };
            thing_defs.push(k);
            things.push(ThingState { kind: t.kind.clone(), p: t.p, z: t.z, home: t.home, indoor, food, lid: k.lid, tipped: false, dug: None, mess: false, last_restock: i64::MIN, active: true });
        }
        if !spec.bare {
            let terrain_g = map::ground::Ground::new(&map);
            let ground_at = |p: Pt| terrain_g.as_ref().map_or(0.0, |g| g.at(p));
            let lim = map.meta.half_size - 8.0;
            let in_water = |p: Pt| {
                map.water.iter().any(|w| {
                    w.rings.first().is_some_and(|r| geom::inside(p, geom::open_ring_slice(r)))
                        && !w.rings.iter().skip(1).any(|h| geom::inside(p, geom::open_ring_slice(h)))
                })
            };
            let thin = |things: &mut [ThingState], share: f64, pred: fn(&ThingState) -> bool| {
                if things.iter().filter(|t| t.active && pred(t)).count() <= 16 {
                    return;
                }
                for (idx, t) in things.iter_mut().enumerate() {
                    if t.active && pred(t) {
                        let h = ((idx as u64).wrapping_mul(2654435761) ^ spec.seed) % 100;
                        if (h as f64) >= share * 100.0 {
                            t.food = 0;
                        }
                    }
                }
            };
            thin(&mut things, act::def().ground_forage_share, |t| t.kind == "shrub_forage");
            thin(&mut things, act::def().home_bin_share, |t| t.indoor.is_none() && t.kind == "home_bin");
            thin(&mut things, act::def().home_bin_share, |t| t.indoor.is_none() && t.kind == "pet_bowl");
            let kingdom_dens: Vec<Pt> = (0..layer.kingdoms.len())
                .filter(|&k| layer.kingdoms[k].members > 0)
                .filter_map(|k| kingdom::seat_of(&layer, k))
                .collect();
            let near_any_seat = |p: Pt, max_d: f64| kingdom_dens.iter().any(|&s| geom::dist(p, s) <= max_d);
            let existing_seeds = things.iter().filter(|t| t.active && t.indoor.is_none() && matches!(t.kind.as_str(), "fruit_tree" | "bird_feeder" | "tree_mast")).count();
            let mut invert_pts: Vec<Pt> = things
                .iter()
                .filter(|t| t.active && t.indoor.is_none() && matches!(t.kind.as_str(), "shrub_forage" | "garden_bed" | "fruit_tree" | "compost"))
                .map(|t| t.p)
                .collect();
            let mut bin_pts: Vec<Pt> = things
                .iter()
                .filter(|t| t.active && t.indoor.is_none() && matches!(t.kind.as_str(), "street_bin" | "dumpster" | "home_bin"))
                .map(|t| t.p)
                .collect();
            let mut push_food = |kind: &str, p: Pt| {
                let Some(td) = act::def().thing.get(kind) else { return };
                let z = ground_at(p);
                let idx = things.len();
                sizes.push((p, td.radius, td.height));
                food_things.push(idx);
                thing_defs.push(td);
                things.push(ThingState { kind: kind.into(), p, z, home: None, indoor: None, food: td.portions, lid: td.lid, tipped: false, dug: None, mess: false, last_restock: i64::MIN, active: true });
            };
            if existing_seeds < 28 {
                let mut placed: Vec<Pt> = vec![];
                for tr in map.trees.iter().filter(|t| t.height >= 8.0 && t.p[0].abs() < lim && t.p[1].abs() < lim) {
                    if placed.len() + existing_seeds >= 28 {
                        break;
                    }
                    if placed.iter().any(|&q| geom::dist(q, tr.p) < 28.0) {
                        continue;
                    }
                    let off = (tr.trunk * 0.5).max(0.3) + 0.9;
                    let p = [tr.p[0] + off, tr.p[1]];
                    if !in_water(p) {
                        push_food("tree_mast", p);
                        placed.push(p);
                    }
                }
            }
            let mut seed_scarce = |kind: &str, existing: &mut Vec<Pt>, cands: &[Pt], target: usize, spacing: f64, near_m: f64| {
                for &near_only in &[true, false] {
                    for &p in cands {
                        if existing.len() >= target {
                            return;
                        }
                        if (near_only && !near_any_seat(p, near_m)) || in_water(p) || existing.iter().any(|&q| geom::dist(q, p) < spacing) {
                            continue;
                        }
                        push_food(kind, p);
                        existing.push(p);
                    }
                }
            };
            if invert_pts.len() < 18 {
                let mut cands: Vec<Pt> = map
                    .trees
                    .iter()
                    .filter(|t| t.height >= 5.0 && t.p[0].abs() < lim && t.p[1].abs() < lim)
                    .map(|tr| [tr.p[0] - ((tr.trunk * 0.5).max(0.3) + 1.1), tr.p[1]])
                    .collect();
                cands.extend(
                    map.props
                        .iter()
                        .filter(|pr| matches!(pr.kind.as_str(), "fern" | "clover" | "daisy" | "kerb_weed") && pr.p[0].abs() < lim && pr.p[1].abs() < lim)
                        .map(|pr| pr.p),
                );
                cands.extend(
                    map.surfaces
                        .iter()
                        .filter(|s| matches!(s.kind.as_str(), "grass" | "forest_floor"))
                        .filter_map(|s| s.rings.first().and_then(|r| r.first()).copied())
                        .filter(|p| p[0].abs() < lim && p[1].abs() < lim),
                );
                seed_scarce("shrub_forage", &mut invert_pts, &cands, 18, 34.0, 55.0);
            }
            let ha = (2.0 * map.meta.half_size).powi(2) / 10_000.0;
            let bin_target = (ha * 0.48).round().clamp(6.0, 14.0) as usize;
            if bin_pts.len() < bin_target {
                let mut cands: Vec<Pt> = vec![];
                for st in &layer.stores {
                    if st.door[0].abs() >= lim || st.door[1].abs() >= lim {
                        continue;
                    }
                    let out_dir = map
                        .buildings
                        .get(st.building)
                        .and_then(|b| b.doors.iter().min_by(|a, c| geom::dist(a.p, st.door).total_cmp(&geom::dist(c.p, st.door))))
                        .map_or([1.0, 0.0], |d| d.dir);
                    let side = geom::perp(out_dir);
                    cands.push(geom::add(geom::add(st.door, geom::mul(out_dir, 1.4)), geom::mul(side, 1.3)));
                }
                for b in &map.buildings {
                    if let Some(dr) = b.doors.first() {
                        let side = geom::perp(dr.dir);
                        let p = geom::add(geom::add(dr.p, geom::mul(dr.dir, 1.4)), geom::mul(side, 1.2));
                        if p[0].abs() < lim && p[1].abs() < lim {
                            cands.push(p);
                        }
                    }
                }
                seed_scarce("street_bin", &mut bin_pts, &cands, bin_target, 42.0, 58.0);
            }
            if water_things.is_empty() && map.water.is_empty() {
                let mut water_pts: Vec<Pt> = vec![];
                let mut added = false;
                let mut add_water = |kind: &str, p: Pt| {
                    if !water_pts.iter().all(|&w| geom::dist(w, p) >= 80.0) {
                        return false;
                    }
                    let Some(td) = act::def().thing.get(kind) else { return false };
                    let idx = things.len();
                    sizes.push((p, td.radius, td.height));
                    water_things.push(idx);
                    thing_defs.push(td);
                    things.push(ThingState { kind: kind.into(), p, z: ground_at(p), home: None, indoor: None, food: 0, lid: td.lid, tipped: false, dug: None, mess: false, last_restock: i64::MIN, active: true });
                    water_pts.push(p);
                    true
                };
                for h in &layer.homes {
                    let cand = h.garden.first().and_then(|r| r.first()).copied().unwrap_or(h.door);
                    if cand[0].abs() < lim && cand[1].abs() < lim {
                        added |= add_water("bird_bath", cand);
                    }
                }
                for &seat in &kingdom_dens {
                    added |= add_water("drain_inlet", [seat[0].clamp(-lim, lim), seat[1].clamp(-lim, lim)]);
                }
                if !added {
                    add_water("drain_inlet", [0.0, 0.0]);
                }
            }
        }
        let solids = Solids::from_map(&map, &layer, &sizes, body::def());
        let building_windows: Vec<Vec<(Pt, f64)>> = map
            .buildings
            .iter()
            .map(|bl| {
                let ground = solids.ground(bl.doors.first().map_or([0.0, 0.0], |d| d.p));
                let ring = bl.rings.first().map(|r| geom::open_ring(r)).unwrap_or_default();
                let v: Vec<(Pt, f64)> = bl
                    .openings
                    .iter()
                    .filter(|o| o.kind == "window" && o.edge < ring.len())
                    .map(|o| {
                        let (a, c) = (ring[o.edge], ring[(o.edge + 1) % ring.len()]);
                        (geom::add(a, geom::mul(geom::norm(geom::sub(c, a)), o.along)), ground + bl.base + o.sill + o.height * 0.5)
                    })
                    .collect();
                if v.is_empty() {
                    bl.doors.iter().map(|d| (d.p, ground + d.height * 0.5)).collect()
                } else {
                    v
                }
            })
            .collect();
        let cameras: Vec<Camera> = layer
            .things
            .iter()
            .enumerate()
            .filter_map(|(idx, t)| {
                if t.range <= 0.0 {
                    return None;
                }
                let facing = t.facing?;
                Some(Camera {
                    p: t.p,
                    z: t.z + thing_defs[idx].height,
                    facing,
                    range: t.range,
                    cone: t.cone.to_radians(),
                    home: t.home.or_else(|| layer.homes.iter().position(|h| h.share.iter().any(|r| geom::inside(t.p, &geom::open_ring(r))))),
                })
            })
            .collect();
        let camera_grid_inv = 1.0 / 16.0;
        let mut camera_grid: map::gx::GridMap<(i64, i64), Vec<usize>> = map::gx::GridMap::default();
        for (ci, c) in cameras.iter().enumerate() {
            let x0 = ((c.p[0] - c.range) * camera_grid_inv).floor() as i64;
            let x1 = ((c.p[0] + c.range) * camera_grid_inv).floor() as i64;
            let y0 = ((c.p[1] - c.range) * camera_grid_inv).floor() as i64;
            let y1 = ((c.p[1] + c.range) * camera_grid_inv).floor() as i64;
            for cy in y0..=y1 {
                for cx in x0..=x1 {
                    camera_grid.entry((cx, cy)).or_default().push(ci);
                }
            }
        }
        let senses = Senses::new(&map, &solids);
        let nav = Some(Nav::new(&solids, map.meta.half_size));
        let rng = Rng::new(spec.seed);
        let homes = vec![HomeState::default(); layer.homes.len()];
        let kingdoms = vec![KingdomState::default(); layer.kingdoms.len()];
        let stop_hints: Vec<Pt> = layer
            .stores
            .iter()
            .map(|s| s.door)
            .chain(map.props.iter().filter(|p| p.kind == "bus_stop").map(|p| p.p))
            .collect();
        let traffic = Traffic::from_layer(map.meta.half_size, &layer, &spec.routes, spec.bare, spec.seed, clock.hour(), clock.weekday() >= 5, &stop_hints);
        let mut building_interior = vec![None; map.buildings.len()];
        for (ii, it) in map.interiors.iter().enumerate() {
            if let Some(slot) = building_interior.get_mut(it.building) {
                if slot.is_none() {
                    *slot = Some(ii);
                }
            }
        }
        let raw_seats: Vec<Option<Pt>> = (0..layer.kingdoms.len()).map(|k| kingdom::seat_of(&layer, k)).collect();
        let kingdom_bb: Vec<[f64; 4]> = layer
            .kingdoms
            .iter()
            .map(|kg| {
                kg.rings.first().map_or([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |r| {
                    let (lo, hi) = geom::bbox(r.iter());
                    [lo[0], lo[1], hi[0], hi[1]]
                })
            })
            .collect();
        let kingdom_borders: Vec<Vec<Pt>> = {
            let step = kingdom::def().border_step_m.max(8.0);
            let lim = map.meta.half_size - 6.0;
            layer
                .kingdoms
                .iter()
                .map(|kg| {
                    let Some(ring) = kg.rings.first().map(|r| geom::open_ring_slice(r)) else { return vec![] };
                    let mut pts = Vec::new();
                    for idx in 0..ring.len() {
                        let a = ring[idx];
                        let b = ring[(idx + 1) % ring.len()];
                        let steps = (geom::dist(a, b) / step).ceil().max(1.0) as usize;
                        for s in 0..steps {
                            let v = geom::lerp(a, b, (s as f64 + 0.5) / steps as f64);
                            if v[0].abs() < lim && v[1].abs() < lim && !solids.in_water(v) {
                                pts.push(v);
                            }
                        }
                    }
                    pts
                })
                .collect()
        };
        let walkway_spots: Vec<Pt> = {
            let raw = choose::walkway_spots(&map, &layer, map.meta.half_size, 10.0);
            let off_road: Vec<Pt> = raw.iter().copied().filter(|&p| !traffic.near_lane(p, 2.5)).collect();
            let open_walk: Vec<Pt> = off_road
                .iter()
                .copied()
                .filter(|&p| {
                    let z = solids.ground(p) + 1.2;
                    let clear_n = (0..8)
                        .filter(|&k| {
                            let a = k as f64 * std::f64::consts::FRAC_PI_4;
                            let q = [p[0] + a.cos() * 3.2, p[1] + a.sin() * 3.2];
                            solids.clear(p, z, q, z, None) > 0.0
                        })
                        .count();
                    clear_n >= 5
                })
                .collect();
            if open_walk.len() >= 6 {
                open_walk
            } else if off_road.len() >= 8 {
                off_road
            } else {
                raw
            }
        };
        let mut seat_spots: Vec<Pt> = Vec::new();
        {
            let lim = map.meta.half_size - 8.0;
            for t in &things {
                if t.active && t.indoor.is_none() && t.kind == "bench" && t.p[0].abs() < lim && t.p[1].abs() < lim && !solids.in_water(t.p) && !traffic.near_lane(t.p, 2.5) {
                    seat_spots.push(t.p);
                }
            }
            for pr in &map.props {
                if (matches!(pr.kind.as_str(), "bench" | "park_bench") || pr.bus_shelter())
                    && pr.p[0].abs() < lim
                    && pr.p[1].abs() < lim
                    && !solids.in_water(pr.p)
                    && !traffic.near_lane(pr.p, 2.5)
                    && seat_spots.iter().all(|&q| geom::dist(q, pr.p) >= 2.0)
                {
                    seat_spots.push(pr.p);
                }
            }
        }
        let mut open_stores: Vec<OpenStore> = Vec::new();
        {
            let lim = map.meta.half_size - 8.0;
            for st in &layer.stores {
                if st.door[0].abs() >= lim || st.door[1].abs() >= lim {
                    continue;
                }
                let out_dir = map
                    .buildings
                    .get(st.building)
                    .and_then(|b| b.doors.iter().min_by(|a, c| geom::dist(a.p, st.door).total_cmp(&geom::dist(c.p, st.door))))
                    .map_or([0.0, 0.0], |d| d.dir);
                let door = geom::add(st.door, geom::mul(out_dir, 1.4));
                if door[0].abs() >= lim || door[1].abs() >= lim || solids.in_water(door) {
                    continue;
                }
                let (days, hours) = parse_store_hours(&st.hours);
                let food = matches!(st.category.as_str(), "eatery" | "food_shop");
                if let Some(prev) = open_stores.iter_mut().find(|o| o.building == st.building || geom::dist(o.door, door) < 1.5) {
                    prev.days |= days;
                    prev.hours = [prev.hours[0].min(hours[0]), prev.hours[1].max(hours[1])];
                    prev.food |= food;
                } else {
                    open_stores.push(OpenStore { building: st.building, door, days, hours, food });
                }
            }
        }
        let food_grid_inv = 1.0 / 32.0;
        let mut food_grid: map::gx::GridMap<(i64, i64), Vec<usize>> = map::gx::GridMap::default();
        let mut indoor_food_things: map::gx::GridMap<usize, Vec<usize>> = map::gx::GridMap::default();
        for &idx in &food_things {
            let t = &things[idx];
            if !t.active {
                continue;
            }
            if let Some(b) = t.indoor {
                indoor_food_things.entry(b).or_default().push(idx);
            } else {
                let key = ((t.p[0] * food_grid_inv).floor() as i64, (t.p[1] * food_grid_inv).floor() as i64);
                food_grid.entry(key).or_default().push(idx);
            }
        }
        let last_restock_day = if clock.hour() >= act::def().restock_hour { clock.day() } else { clock.day() - 1 };
        let den_owners = map::kingdoms::den_owner_map(&layer);
        let den_build = vec![kingdom::DenBuild::default(); layer.dens.len()];
        let den_stash = vec![0u32; layer.dens.len()];
        let territory = map::kingdoms::TerritoryField::build(map.meta.half_size, 0, &[]);
        let n_kingdoms = layer.kingdoms.len();
        let n_homes = layer.homes.len();
        let n_buildings = map.buildings.len();
        let half_size = map.meta.half_size;
        let mut building_home = vec![None; n_buildings];
        let mut entrances = BTreeSet::new();
        let mut departures = BTreeMap::new();
        for (h, home) in layer.homes.iter().enumerate() {
            let door = (home.building, home.door.map(f64::to_bits));
            if !entrances.insert(door) {
                departures.insert(door, 0.0);
            }
            if home.building < n_buildings && building_home[home.building].is_none() {
                building_home[home.building] = Some(h);
            }
        }
        let mut sim = Sim {
            map,
            layer,
            spec,
            clock,
            solids,
            senses,
            nav,
            agents: vec![],
            things,
            cameras,
            camera_grid_inv,
            camera_grid,
            combat_events: vec![],
            pending_sprays: vec![],
            homes,
            kingdoms,
            diplomacy: BTreeMap::new(),
            diplomacy_changed_at: BTreeMap::new(),
            pair_clashes: BTreeMap::new(),
            campaigns: vec![],
            territory,
            dens_captured: 0,
            den_owners,
            den_build,
            den_stash,
            player_home_den: None,
            cred: vec![0; n_kingdoms],
            exiled_until: vec![0.0; n_kingdoms],
            active_quest: None,
            quests_completed: 0,
        completed_kingdom_quests: BTreeSet::new(),
            discovered_dens: BTreeSet::new(),
            gaze_driven: false,
            discovered_kingdoms: BTreeSet::new(),
            offered_quests: Vec::new(),
            interaction_events: Vec::new(),
            territory_rev: 0,
            next_campaign_id: 1,
            next_diplomacy: kingdom::def().diplomacy_tick_s,
            next_campaign_tick: kingdom::def().campaign_tick_s,
            next_ai_campaign: 90.0,
            drops: vec![],
            gifts: vec![],
            tracks: vec![],
            noises: VecDeque::new(),
            noise_base: 0,
            traffic,
            rng,
            controls: Controls::default(),
            player: None,
            journal: vec![],
            chronicle: vec![],
            watch: false,
            building_windows,
            home_things,
            home_agents: vec![vec![]; n_homes],
            water_things,
            food_things,
            food_grid_inv,
            food_grid,
            indoor_food_things,
            motion_light_homes: vec![],
            mess_count: 0,
            last_restock_day,
            agent_index: None,
            legacy_households: false,
            departures,
            building_interior,
            building_home,
            floor_cache: std::collections::HashMap::new(),
            thing_defs,
            kingdom_dens: raw_seats,
            den_spots: vec![],
            kingdom_bb,
            kingdom_borders,
            walkway_spots,
            open_stores,
            last_store_sync_min: i64::MIN,
            seat_spots,
            extra_lights_cache: None,
            target_lux_scratch: Vec::new(),
            noise_index: Some(perceive::NoiseIndex::new(half_size, n_buildings)),
        };
        let den_raw: Vec<(String, Pt)> = sim.layer.dens.iter().map(|d| (d.species.clone(), d.p)).collect();
        let mut den_spots = Vec::with_capacity(den_raw.len());
        let fallback_t = Traits::of("eurasian_badger", 2.0, 1.0).ok();
        for (species, p) in den_raw {
            let t = crate::mind::traits::kind_for(&species)
                .and_then(|k| Traits::of(&k, 2.0, 1.0).ok())
                .or_else(|| fallback_t.clone());
            let resolved = match t {
                Some(tr) => {
                    let z = sim.solids.ground(p);
                    sim.free_spot(p, &tr, z, true)
                }
                None => p,
            };
            den_spots.push(resolved);
        }
        sim.den_spots = den_spots;
        if let Some(ground_t) = fallback_t {
            let seats = sim.kingdom_dens.clone();
            let resolved: Vec<Option<Pt>> = seats
                .into_iter()
                .map(|opt| {
                    opt.map(|p| {
                        let z = sim.solids.ground(p);
                        sim.free_spot(p, &ground_t, z, true)
                    })
                })
                .collect();
            sim.kingdom_dens = resolved;
        }
        sim.sync_store_doors();
        sim.rebuild_territory(false);
        sim.populate()?;
        for (idx, a) in sim.agents.iter().enumerate() {
            if let Some(h) = a.home {
                if let Some(slot) = sim.home_agents.get_mut(h) {
                    slot.push(idx);
                }
            }
        }
        if let Some(pname) = sim.spec.preset.clone() {
            let p = crate::preset::StartPreset::parse(&pname)
                .ok_or_else(|| anyhow::anyhow!("unknown preset {pname:?}"))?;
            crate::preset::apply(&mut sim, p)?;
            if let Some(p_idx) = sim.player {
                if let Some(ref name) = sim.spec.player_name {
                    sim.agents[p_idx].name = name.clone();
                }
                if let Some(ref g) = sim.spec.player_gender {
                    let norm = match g.trim().to_ascii_lowercase().as_str() {
                        "male" | "m" => "male",
                        _ => "female",
                    };
                    sim.agents[p_idx].gender = norm.to_string();
                }
            }
        }
        if !sim.spec.bare {
            kingdom::seed_estimated_tracks(&mut sim);
        }
        sim.agent_index = Some(perceive::AgentIndex::build(&sim.agents, 8.0, sim.map.meta.half_size, sim.map.buildings.len()));
        Ok(sim)
    }

    pub(super) fn rebuild_territory(&mut self, bump_rev: bool) {
        let n_k = self.layer.kingdoms.len();
        let seats: Vec<Option<usize>> = self.layer.kingdoms.iter().map(|kg| kg.seat).collect();
        let occ: Vec<map::kingdoms::OccupiedDen> = self
            .den_owners
            .iter()
            .enumerate()
            .filter_map(|(di, &owner)| {
                let k = owner?;
                if k >= n_k || di >= self.layer.dens.len() {
                    return None;
                }
                let weight = if seats.get(k).copied().flatten() == Some(di) {
                    map::kingdoms::SEAT_WEIGHT
                } else {
                    map::kingdoms::REGULAR_WEIGHT
                };
                Some(map::kingdoms::OccupiedDen {
                    p: self.layer.dens[di].p,
                    kingdom: k,
                    weight,
                })
            })
            .collect();
        self.territory = map::kingdoms::TerritoryField::build(self.map.meta.half_size, n_k, &occ);
        if n_k > 0 {
            let layer_mut = Arc::make_mut(&mut self.layer);
            for k in 0..n_k {
                layer_mut.kingdoms[k].rings = self.territory.border_loops(k);
            }
            self.kingdom_bb = self
                .layer
                .kingdoms
                .iter()
                .map(|kg| {
                    kg.rings.first().map_or([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |r| {
                        let (lo, hi) = geom::bbox(r.iter());
                        [lo[0], lo[1], hi[0], hi[1]]
                    })
                })
                .collect();
            let step = kingdom::def().border_step_m.max(8.0);
            let lim = self.map.meta.half_size - 6.0;
            self.kingdom_borders = self
                .layer
                .kingdoms
                .iter()
                .map(|kg| {
                    let Some(ring) = kg.rings.first().map(|r| geom::open_ring_slice(r)) else { return vec![] };
                    let mut pts = Vec::new();
                    for idx in 0..ring.len() {
                        let a = ring[idx];
                        let b = ring[(idx + 1) % ring.len()];
                        let steps = (geom::dist(a, b) / step).ceil().max(1.0) as usize;
                        for s in 0..steps {
                            let v = geom::lerp(a, b, (s as f64 + 0.5) / steps as f64);
                            if v[0].abs() < lim && v[1].abs() < lim && !self.solids.in_water(v) {
                                pts.push(v);
                            }
                        }
                    }
                    pts
                })
                .collect();
        }
        if bump_rev {
            self.territory_rev = self.territory_rev.wrapping_add(1);
        }
    }

    pub fn recompute_territory(&mut self) {
        self.rebuild_territory(true);
    }

    pub fn set_player_identity(&mut self, name: Option<&str>, gender: Option<&str>) {
        let Some(p) = self.player else { return };
        if let Some(n) = name {
            let trimmed = n.trim();
            if !trimmed.is_empty() {
                self.agents[p].name = trimmed.to_string();
                if let Some(sp) = self.spec.player.as_mut() {
                    sp.name = trimmed.to_string();
                } else {
                    self.spec.player_name = Some(trimmed.to_string());
                }
            }
        }
        if let Some(g) = gender {
            let norm = match g.trim().to_ascii_lowercase().as_str() {
                "male" | "m" => "male",
                _ => "female",
            };
            self.agents[p].gender = norm.to_string();
            self.spec.player_gender = Some(norm.to_string());
        }
    }

    pub fn train_skill(&mut self, i: usize, skill: Skill, amount: f64) -> Option<u32> {
        if i >= self.agents.len() || self.agents[i].vitals.health <= 0.0 {
            return None;
        }
        self.agents[i].skills.train(skill, amount)
    }

    pub(super) fn add(&mut self, kind: &str, role: &str, age: f64, at: Pt, name: String) -> Result<usize> {
        self.add_inner(kind, role, age, at, name, true)
    }

    pub(super) fn add_indoor(&mut self, kind: &str, role: &str, age: f64, at: Pt, name: String) -> Result<usize> {
        self.add_inner(kind, role, age, at, name, false)
    }

    fn add_inner(&mut self, kind: &str, role: &str, age: f64, at: Pt, name: String, place_outside: bool) -> Result<usize> {
        let id = self.agents.len() as u32;
        let mut r = self.rng.fork(id as u64);
        let normal = (-2.0 * r.f().max(f64::MIN_POSITIVE).ln()).sqrt() * (std::f64::consts::TAU * r.f()).cos();
        let t = Traits::of(kind, age, size_factor(r.f()))?.with_condition(crate::mind::traits::condition_score(normal));
        let (at, z) = if place_outside {
            let prefer_main = matches!(role, "visitor" | "jogger" | "shopper");
            let p = self.free_spot(at, &t, self.solids.ground(at), prefer_main);
            let gz = self.solids.ground(p);
            let z = self.solids.floor(p, t.radius, gz + t.step_up, None).0.max(gz);
            (p, z)
        } else {
            (at, 0.0)
        };
        let mut b = Body::new(t, at, z);
        b.yaw = r.range(-std::f64::consts::PI, std::f64::consts::PI);
        let vit = Vitals::start(r.range(0.10, 0.45), r.range(0.10, 0.42));
        let mass_step_db = 10.0 * (b.t.mass / crate::senses::def().sound.person_kg).log10();
        let mut activity_mask = 0u64;
        for (k, act) in mind::def().activity.iter().enumerate() {
            if k < 64 && mind::names(&act.who, &b.t.kind, role) {
                activity_mask |= 1u64 << k;
            }
        }
        let skills = SkillSet::for_species(&b.t.kind);
        let gender = if r.chance(0.5) { "female".to_string() } else { "male".to_string() };
        let think_phase = (id % 20) as f64 * (crate::senses::def().sight.think_s / 20.0);
        self.agents.push(Agent { id, name, gender, role: role.to_string(), body: b, mind: Mind { nerve: 1.0, next_think: think_phase, ..Mind::default() }, vitals: vit, skills, home: None, den: None, dens: vec![], kingdom: None, present: true, seed: r.next_u64(), script: None, has_mind: true, base: at, cargo: 0, cargo_kind: CargoKind::Food, cargo_material: String::new(), cargo_kcal: 0.0, cargo_from: None, next_eat: 0.0, next_call: 0.0, next_contact: 0.0, next_defence: 0.0, sprayed_until: 0.0, next_gather: 0.0, next_fortify: 0.0, attack_until: 0.0, hit_until: 0.0, rank: Rank::Independent, prestige: 0, sheltered: false, last_track: None, doing: None, work: None, mass_step_db, activity_mask, surf_cache_p: [f64::NAN, f64::NAN], surf_cache_db: 0.0 });
        Ok(id as usize)
    }

    pub(crate) fn free_spot(&mut self, at: Pt, t: &Traits, z: f64, prefer_main: bool) -> Pt {
        let nav_body = Body::new(t.clone(), at, z);
        let clear = |solids: &Solids, p: Pt| {
            let pz = solids.ground(p);
            let probe = crate::body::solids::Probe { r: t.radius, z0: pz + t.step_up, z1: pz + t.height, squeeze: t.squeeze, opens: t.person, enter: false, indoor: None };
            solids.hit(p, &probe).is_none() && !solids.in_water(p)
        };
        let mut fallback: Option<Pt> = None;
        let check = |nav: &mut Option<Nav>, solids: &Solids, p: Pt, fallback: &mut Option<Pt>| -> bool {
            if !clear(solids, p) {
                return false;
            }
            let Some(n) = nav.as_mut() else { return true };
            if prefer_main {
                if n.in_main_component(&nav_body, p) {
                    return true;
                }
                if fallback.is_none() && n.cell_at(p).is_some_and(|c| n.cost(&nav_body, c).is_some()) {
                    *fallback = Some(p);
                }
                false
            } else {
                n.cell_at(p).is_some_and(|c| n.cost(&nav_body, c).is_some())
            }
        };
        if check(&mut self.nav, &self.solids, at, &mut fallback) {
            return at;
        }
        let step = (t.radius * 2.0).max(if prefer_main { 0.5 } else { 0.25 });
        let max_r = if prefer_main { self.map.meta.half_size.min(48.0) } else { self.map.meta.half_size };
        let rings = (max_r / step).ceil().max(1.0) as usize;
        for ring in 1..=rings {
            let r = step * ring as f64;
            let arc = if prefer_main && r > 6.0 { 1.5 } else { step };
            let n = (std::f64::consts::TAU * r / arc).ceil().max(8.0) as usize;
            for k in 0..n {
                let a = std::f64::consts::TAU * k as f64 / n as f64;
                let p = geom::add(at, geom::mul(geom::heading(a), r));
                if check(&mut self.nav, &self.solids, p, &mut fallback) {
                    return p;
                }
            }
        }
        fallback.unwrap_or(at)
    }

}
