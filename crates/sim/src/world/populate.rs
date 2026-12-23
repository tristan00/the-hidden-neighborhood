use super::*;

impl Sim {
    pub(super) fn populate(&mut self) -> Result<()> {
        if !self.spec.bare {
            for h in 0..self.layer.homes.len() {
                let home = self.layer.homes[h].clone();
                for (k, r) in home.residents.iter().enumerate() {
                    let is_pet = r.role == "dog" || r.role == "cat";
                    let kind = if is_pet { r.role.clone() } else { PERSON.to_string() };
                    let label = if is_pet {
                        if !r.name.is_empty() {
                            r.name.clone()
                        } else {
                            kingdom::pet_name(&kind, h * 4 + k, self.spec.seed)
                        }
                    } else {
                        kingdom::human_descriptor(&r.role, h * 4 + k, self.spec.seed)
                    };
                    let age = if is_pet && r.age == 0 {
                        self.rng.range(1.5, 9.0)
                    } else {
                        r.age as f64
                    };
                    let i = self.add_indoor(&kind, &r.role, age, home.door, label)?;
                    self.agents[i].home = Some(h);
                    choose::go_inside(self, i, home.building);
                }
            }
            let has_residents = self.agents.iter().any(|a| a.home.is_some());
            if !has_residents {
                if !self.layer.homes.is_empty() {
                    let lim = self.map.meta.half_size - 12.0;
                    let target_homes = self.layer.homes.len().min(16);
                    let mut picked: Vec<(usize, Pt)> = vec![];
                    for &min_gap in &[38.0, 24.0] {
                        for (h, home) in self.layer.homes.iter().enumerate() {
                            if picked.len() >= target_homes {
                                break;
                            }
                            if home.door[0].abs() >= lim || home.door[1].abs() >= lim {
                                continue;
                            }
                            if picked.iter().any(|&(ph, q)| ph == h || geom::dist(q, home.door) < min_gap) {
                                continue;
                            }
                            picked.push((h, home.door));
                        }
                    }
                    let mut dogs = 0usize;
                    let mut cats = 0usize;
                    for (idx, (h, door)) in picked.into_iter().enumerate() {
                        let building = self.layer.homes[h].building;
                        let members: &[(&str, f64, f64)] = match idx % 5 {
                            0 => &[("commuter", 30.0, 48.0), ("child", 7.0, 12.0)],
                            1 => &[("senior", 66.0, 79.0)],
                            2 => &[("at_home", 28.0, 52.0), ("child", 6.0, 11.0)],
                            3 => &[("shift", 24.0, 44.0)],
                            _ => &[("student", 19.0, 25.0), ("commuter", 28.0, 54.0)],
                        };
                        for (m_idx, &(role, lo, hi)) in members.iter().enumerate() {
                            let age = self.rng.range(lo, hi);
                            let person_name = kingdom::human_descriptor(role, h * 4 + m_idx, self.spec.seed);
                            let i = self.add_indoor(PERSON, role, age, door, person_name)?;
                            self.agents[i].home = Some(h);
                            choose::go_inside(self, i, building);
                        }
                        if matches!(idx % 5, 0 | 2) && dogs < 5 {
                            let dog_age = self.rng.range(2.0, 8.0);
                            let dname = kingdom::pet_name("dog", h + idx, self.spec.seed);
                            let di = self.add_indoor("dog", "dog", dog_age, door, dname)?;
                            self.agents[di].home = Some(h);
                            choose::go_inside(self, di, building);
                            dogs += 1;
                        } else if matches!(idx % 5, 1 | 3) && cats < 5 {
                            let cat_age = self.rng.range(2.0, 8.0);
                            let cname = kingdom::pet_name("cat", h + idx, self.spec.seed);
                            let ci = self.add("cat", "cat", cat_age, door, cname)?;
                            self.agents[ci].home = Some(h);
                            self.agents[ci].base = door;
                            cats += 1;
                        }
                    }
                }
            }
            let store_boost = (self.open_stores.len() / 4).min(6);
            let want_passers = if !has_residents && self.layer.homes.is_empty() {
                (10 + store_boost).min(14)
            } else {
                ((self.walkway_spots.len() / 8) + store_boost).clamp(3, 10)
            };
            if want_passers > 0 && (!self.walkway_spots.is_empty() || !self.open_stores.is_empty()) {
                let mut spots: Vec<Pt> = self.open_stores.iter().map(|s| s.door).collect();
                spots.extend(self.walkway_spots.iter().copied());
                let mut picked: Vec<Pt> = vec![];
                for &min_gap in &[35.0, 18.0] {
                    for &p in &spots {
                        if picked.len() >= want_passers {
                            break;
                        }
                        if picked.iter().all(|&q| geom::dist(q, p) >= min_gap) {
                            picked.push(p);
                        }
                    }
                }
                let hour = self.clock.hour();
                let no_homes = !has_residents && self.layer.homes.is_empty();
                let has_stores = !self.open_stores.is_empty();
                for (k, at) in picked.into_iter().enumerate() {
                    let role = if has_stores && k % 3 == 0 {
                        "shopper"
                    } else if k % 3 == 1 {
                        "jogger"
                    } else {
                        "visitor"
                    };
                    let age = if role == "jogger" { self.rng.range(22.0, 46.0) } else { self.rng.range(20.0, 68.0) };
                    let pname = kingdom::human_descriptor(role, k, self.spec.seed);
                    let i = self.add(PERSON, role, age, at, pname)?;
                    let active_window = match role {
                        "shopper" => [8.5, 19.5],
                        "jogger" => [6.0, 20.5],
                        _ => [7.0, 21.0],
                    };
                    let shifted_h = (hour + choose::human_chronotype_h(self.agents[i].seed, role)).rem_euclid(24.0);
                    if !choose::in_hours(shifted_h, active_window) {
                        self.agents[i].present = false;
                        let wake = (active_window[0] - shifted_h).rem_euclid(24.0) * crate::clock::Clock::hour_secs();
                        self.agents[i].mind.until = Some(self.now() + wake);
                    }
                    if no_homes && k < 2 {
                        let cat_age = self.rng.range(2.0, 7.0);
                        let cname = kingdom::pet_name("cat", k, self.spec.seed);
                        let _ = self.add("cat", "cat", cat_age, at, cname)?;
                    }
                }
                for (sk, st) in self.open_stores.clone().into_iter().take(6).enumerate() {
                    if self.building_interior.get(st.building).copied().flatten().is_none() {
                        continue;
                    }
                    let age = self.rng.range(24.0, 56.0);
                    let sname = kingdom::human_descriptor("shopkeeper", sk, self.spec.seed);
                    let i = self.add_indoor(PERSON, "shopkeeper", age, st.door, sname)?;
                    choose::go_inside(self, i, st.building);
                    let weekday = self.clock.weekday();
                    if !st.is_open(weekday, hour) {
                        self.agents[i].present = false;
                        self.agents[i].mind.until = Some(self.now() + 1800.0);
                    }
                }
            }
            let mut missing = std::collections::BTreeSet::new();
            let wild_list: Vec<(String, String, usize, Vec<usize>, Option<usize>)> = if !self.layer.animals.is_empty() {
                self.layer.animals.iter().map(|a| (a.species.clone(), a.sex.clone(), a.core, if a.dens.is_empty() { vec![a.core] } else { a.dens.clone() }, a.kingdom)).collect()
            } else {
                self.layer.dens.iter().enumerate().map(|(d, den)| (den.species.clone(), String::new(), d, vec![d], None)).collect()
            };
            for (idx, (species, sex, core, dens, kingdom)) in wild_list.into_iter().enumerate() {
                let Some(den) = self.layer.dens.get(core).cloned() else { continue };
                let Some(kind) = crate::mind::traits::kind_for(&species) else {
                    if missing.insert(species.clone()) {
                        eprintln!("{species}: no kind in defs/sim/species.toml; its dens stay empty");
                    }
                    continue;
                };
                let age = self.rng.range(0.6, 5.4);
                let name = kingdom::wild_name(&species, idx, self.spec.seed);
                let spawn_p = self.den_spot(core).unwrap_or(den.p);
                let i = self.add(&kind, "", age, spawn_p, name)?;
                self.settle_on_main(i);
                if !sex.is_empty() {
                    self.agents[i].gender = sex;
                }
                self.agents[i].den = Some(core);
                self.agents[i].dens = dens;
                self.agents[i].kingdom = kingdom.or_else(|| kingdom::controller_at(self, den.p));
            }
        }
        for s in self.spec.spawns.clone() {
            let i = self.add(&s.kind, "", s.age, s.at, s.name.clone())?;
            if !self.agents[i].body.t.person && s.kind != "dog" && s.kind != "cat" {
                self.agents[i].kingdom = kingdom::controller_at(self, self.agents[i].body.p);
            }
            if let Some(g) = s.goal {
                let gait = s.gait.as_deref().and_then(Gait::parse).unwrap_or(Gait::Walk);
                self.agents[i].script = Some(Walker::new(g, gait));
                self.agents[i].has_mind = false;
            }
        }
        if let Some(p) = self.spec.player.clone() {
            let i = self.add(&p.kind, "", p.age, p.at, if p.name.is_empty() { "player".into() } else { p.name.clone() })?;
            let gender = match self.spec.player_gender.as_deref().map(|g| g.trim().to_ascii_lowercase()).as_deref() {
                Some("male" | "m") => "male",
                _ => "female",
            };
            self.agents[i].gender = gender.into();
            self.agents[i].has_mind = false;
            self.agents[i].vitals = Vitals::start(0.38, 0.25);
            self.agents[i].kingdom = None;
            self.agents[i].rank = Rank::Independent;
            self.player = Some(i);
        }
        kingdom::init_societies(self);
        if !self.spec.bare {
            let sun = self.clock.sun();
            for i in 0..self.agents.len() {
                if Some(i) == self.player || !self.agents[i].has_mind || self.agents[i].den.is_none() {
                    continue;
                }
                if !choose::active_for_agent(sun, &self.agents[i].body.t, self.agents[i].seed) {
                    let underground = self.solids.in_burrow(self.agents[i].body.p, self.agents[i].body.z)
                        || self.agents[i].body.z < self.solids.ground(self.agents[i].body.p) - 0.25;
                    self.agents[i].sheltered = underground || (kingdom::at_concealed_den(self, i) && (self.agents[i].seed % 100) < 55);
                }
            }
            if self.spec.preset.as_deref().is_none_or(|p| p == "start") && self.layer.animals.len() >= 12 {
                if let Some(p_idx) = self.player {
                    if !self.agents[p_idx].body.t.person {
                        self.ensure_player_vacant_dens(p_idx);
                        self.place_player_calm_pocket(p_idx);
                    }
                }
            }
        }
        Ok(())
    }

    fn settle_on_main(&mut self, i: usize) {
        let b = self.agents[i].body.clone();
        let Some(nav) = self.nav.as_mut() else { return };
        if nav.in_main_component(&b, b.p) {
            return;
        }
        if let Some(q) = nav.snap_main(&b, b.p, SETTLE_MAIN_M) {
            let gz = self.solids.ground(q);
            let a = &mut self.agents[i];
            a.body.p = q;
            a.body.z = self.solids.floor(q, b.t.radius, gz + b.t.step_up, None).0.max(gz);
            a.base = q;
        }
    }

    fn ensure_player_vacant_dens(&mut self, p_idx: usize) {
        let kind = self.agents[p_idx].body.t.kind.clone();
        let has_tier0 = (0..self.layer.dens.len())
            .any(|di| kingdom::den_species_tier(&self.layer.dens[di].species, &kind) == 0);
        let max_tier = if has_tier0 { 0 } else { 1 };
        let compatible_vacant = (0..self.layer.dens.len())
            .filter(|&di| kingdom::is_vacant_den(self, di) && kingdom::den_species_tier(&self.layer.dens[di].species, &kind) <= max_tier)
            .count();
        if compatible_vacant >= 2 || self.layer.dens.len() < 3 {
            return;
        }
        let mut needed = 2 - compatible_vacant;
        let seats: Vec<Option<usize>> = self.layer.kingdoms.iter().map(|kg| kg.seat).collect();
        let mut candidates: Vec<usize> = (0..self.layer.dens.len())
            .filter(|&di| {
                !kingdom::is_vacant_den(self, di)
                    && kingdom::den_species_tier(&self.layer.dens[di].species, &kind) <= max_tier
                    && !seats.contains(&Some(di))
            })
            .collect();
        candidates.sort_by_key(|&di| {
            let tier = kingdom::den_species_tier(&self.layer.dens[di].species, &kind);
            let single = usize::from(!self.layer.dens[di].holes.is_empty());
            let occ_count = self.agents.iter().filter(|a| a.den == Some(di)).count();
            (tier, single, occ_count, di)
        });
        for di in candidates {
            if needed == 0 {
                break;
            }
            let sole_ruler_den = self.agents.iter().any(|a| a.den == Some(di) && a.rank == Rank::Ruler);
            if sole_ruler_den {
                continue;
            }
            let mut freed = false;
            for j in 0..self.agents.len() {
                if Some(j) == self.player {
                    continue;
                }
                if self.agents[j].den == Some(di) {
                    if let Some(&alt) = self.agents[j].dens.iter().find(|&&od| od != di) {
                        self.agents[j].den = Some(alt);
                        self.agents[j].dens.retain(|&x| x != di);
                        freed = true;
                    }
                } else if self.agents[j].dens.contains(&di) {
                    self.agents[j].dens.retain(|&x| x != di);
                    freed = true;
                }
            }
            if freed {
                if di < self.den_owners.len() {
                    self.den_owners[di] = None;
                }
                needed -= 1;
            }
        }
        self.rebuild_territory(false);
    }

    pub(super) fn place_player_calm_pocket(&mut self, p_idx: usize) -> Option<usize> {
        let sd = &kingdom::def().spawn;
        let t = self.agents[p_idx].body.t.clone();
        let start_p = self.agents[p_idx].body.p;
        let half = self.map.meta.half_size;
        let lim = (half - 10.0).max(8.0);
        let safe_inner = if half >= 130.0 { (half - 45.0).max(60.0) } else { lim };
        let all_vacant: Vec<(usize, Pt, u8, bool)> = (0..self.layer.dens.len())
            .filter(|&di| kingdom::is_vacant_den(self, di))
            .filter_map(|di| {
                let tier = kingdom::den_species_tier(&self.layer.dens[di].species, &t.kind);
                if tier > 1 {
                    return None;
                }
                let spot = self.den_spot(di)?;
                let single_hole = self.layer.dens[di].holes.is_empty();
                (spot[0].abs() < lim && spot[1].abs() < lim).then_some((di, spot, tier, single_hole))
            })
            .collect();
        let has_tier0 = all_vacant.iter().any(|&(_, _, tier, _)| tier == 0);
        let tier_pool: Vec<(usize, Pt, u8, bool)> = if has_tier0 {
            all_vacant.into_iter().filter(|&(_, _, tier, _)| tier == 0).collect()
        } else {
            all_vacant
        };
        let quiet_pool: Vec<(usize, Pt, u8, bool)> = tier_pool
            .iter()
            .copied()
            .filter(|&(_, spot, _, _)| {
                !self.traffic.near_lane(spot, 3.0)
                    && self.layer.homes.iter().all(|h| geom::dist(spot, h.door) >= 12.0)
            })
            .collect();
        let mut vacant_dens = if !quiet_pool.is_empty() { quiet_pool } else { tier_pool };
        vacant_dens.sort_by(|a, b| {
            a.2.cmp(&b.2)
                .then_with(|| usize::from(!a.3).cmp(&usize::from(!b.3)))
                .then_with(|| a.1[0].hypot(a.1[1]).total_cmp(&b.1[0].hypot(b.1[1])))
        });
        let sun = self.clock.sun();
        let neighbours: Vec<(Pt, f64, f64)> = self
            .agents
            .iter()
            .enumerate()
            .filter(|&(j, o)| {
                j != p_idx
                    && o.present
                    && !o.sheltered
                    && o.body.indoor.is_none()
                    && o.vitals.health > 0.0
                    && o.role.is_empty()
                    && !o.body.t.person
                    && choose::active_for_agent(sun, &o.body.t, o.seed)
                    && (o.body.z - self.solids.ground(o.body.p)).abs() <= sd.neighbour_ground_m
                    && !perceive::hunts(o, &self.agents[p_idx])
            })
            .map(|(_, o)| (o.body.p, o.body.z + o.body.t.height * 0.5, if o.body.t.mass >= sd.neighbour_big_kg { 1.0 } else { sd.neighbour_small_weight }))
            .collect();
        let mut cands: Vec<Pt> = Vec::new();
        for &(np, _, _) in &neighbours {
            for s in 0..6 {
                let ang = std::f64::consts::TAU * (s as f64) / 6.0;
                let rad = (sd.neighbour_min_m + sd.neighbour_max_m) * 0.5;
                let q = [np[0] + ang.cos() * rad, np[1] + ang.sin() * rad];
                if q[0].abs() < lim && q[1].abs() < lim {
                    cands.push(q);
                }
            }
        }
        for &(_, dp, _, _) in vacant_dens.iter().take(18) {
            for &rad in &[10.0, 16.0, 24.0, 32.0] {
                for s in 0..6 {
                    let ang = std::f64::consts::TAU * (s as f64) / 6.0;
                    let q = [dp[0] + ang.cos() * rad, dp[1] + ang.sin() * rad];
                    if q[0].abs() < lim && q[1].abs() < lim {
                        cands.push(q);
                    }
                }
            }
        }
        for &wp in self.walkway_spots.iter().step_by((self.walkway_spots.len() / 32).max(1)) {
            if wp[0].abs() < lim && wp[1].abs() < lim && !self.traffic.near_lane(wp, 5.0) {
                cands.push(wp);
            }
        }
        for tr in self.map.trees.iter().step_by((self.map.trees.len() / 24).max(1)) {
            let r = tr.p[0].hypot(tr.p[1]);
            if (25.0..=100.0).contains(&r) && tr.p[0].abs() < lim && tr.p[1].abs() < lim {
                for s in 0..4 {
                    let ang = std::f64::consts::FRAC_PI_2 * (s as f64);
                    let q = [tr.p[0] + ang.cos() * 4.5, tr.p[1] + ang.sin() * 4.5];
                    if q[0].abs() < lim && q[1].abs() < lim {
                        cands.push(q);
                    }
                }
            }
        }
        cands.push(start_p);
        let is_clear = |solids: &Solids, p: Pt| {
            let pz = solids.ground(p);
            let probe = crate::body::solids::Probe {
                r: t.radius,
                z0: pz + t.step_up,
                z1: pz + t.height,
                squeeze: t.squeeze,
                opens: t.person,
                enter: false,
                indoor: None,
            };
            solids.hit(p, &probe).is_none() && !solids.in_water(p)
        };
        let building_centers: Vec<Pt> = self
            .map
            .buildings
            .iter()
            .filter_map(|b| {
                let r = b.rings.first()?;
                if r.is_empty() {
                    return None;
                }
                let n = r.len() as f64;
                let s = r.iter().fold([0.0, 0.0], |acc, p| [acc[0] + p[0], acc[1] + p[1]]);
                Some([s[0] / n, s[1] / n])
            })
            .collect();
        let mut best_strict: Option<(f64, Pt)> = None;
        let mut best_fallback: Option<(f64, Pt)> = None;
        for raw in cands {
            if !is_clear(&self.solids, raw) || self.traffic.near_lane(raw, 4.5) {
                continue;
            }
            let nav_ok = self.nav.as_mut().is_none_or(|n| {
                let b = Body::new(t.clone(), raw, self.solids.ground(raw));
                n.in_main_component(&b, raw)
            });
            if !nav_ok {
                continue;
            }
            let raw_z = self.solids.ground(raw);
            let mut strict_ok = !self.traffic.near_lane(raw, 8.0);
            let mut crowd_pen = 0.0;
            for (j, o) in self.agents.iter().enumerate() {
                if j == p_idx || !o.present || o.sheltered || o.body.indoor.is_some() || o.vitals.health <= 0.0 {
                    continue;
                }
                let d = geom::dist(raw, o.body.p);
                let threat_actor = o.body.t.person || o.role == "dog" || o.role == "cat";
                let active_soon = threat_actor && (o.role == "cat" || choose::active_for_agent(sun, &o.body.t, o.seed));
                if threat_actor && d < 28.0 {
                    strict_ok = false;
                }
                if strict_ok
                    && o.body.t.person
                    && d < 36.0
                    && self.solids.walls_clear(o.body.p, o.body.z + o.body.t.height * 0.85, raw, raw_z + t.height * 0.85)
                {
                    strict_ok = false;
                }
                if active_soon {
                    if d < 18.0 {
                        crowd_pen += (18.0 - d) * 4.0;
                    } else if d < 32.0 {
                        crowd_pen += (32.0 - d) * 0.9;
                    }
                } else if d < 10.0 {
                    crowd_pen += (10.0 - d) * 1.2;
                }
            }
            for h in &self.layer.homes {
                let d = geom::dist(raw, h.door);
                if d < 18.0 {
                    strict_ok = false;
                }
                if d < 12.0 {
                    crowd_pen += (12.0 - d) * 1.4;
                }
            }
            for di in 0..self.layer.dens.len() {
                if kingdom::is_vacant_den(self, di) {
                    continue;
                }
                if let Some(dp) = self.den_spot(di) {
                    let d = geom::dist(raw, dp);
                    if d < sd.den_crowd_m {
                        crowd_pen += (sd.den_crowd_m - d) * sd.den_crowd_pen;
                    }
                }
            }
            let mut seen_neighbours = 0.0;
            for &(np, nz, w) in &neighbours {
                let d = geom::dist(raw, np);
                if (sd.neighbour_min_m..=sd.neighbour_max_m).contains(&d) && self.solids.opaque_clear(raw, raw_z + t.height * 0.65, np, nz) {
                    seen_neighbours += w;
                }
            }
            let neighbour_bonus = seen_neighbours.min(sd.neighbour_cap as f64) * sd.neighbour_bonus;
            let mut tier0_near = 0usize;
            let mut single_near = 0usize;
            let mut vac_near = 0usize;
            let mut nearest_tier0: Option<(f64, f64)> = None;
            let mut seen_vac = false;
            for &(di, dp, tier, single_hole) in &vacant_dens {
                let d = geom::dist(raw, dp);
                if d <= sd.vacant_radius_m {
                    vac_near += 1;
                    if tier == 0 {
                        tier0_near += 1;
                        if single_hole {
                            single_near += 1;
                        }
                        if matches!(self.layer.dens[di].kind.as_str(), "earth" | "sett") {
                            let hedge_d = self
                                .map
                                .barriers
                                .iter()
                                .filter(|b| b.kind == "hedge" && b.line.len() >= 2)
                                .map(|b| geom::line_closest(dp, &b.line).1)
                                .fold(f64::INFINITY, f64::min);
                            let tree_d = self
                                .map
                                .trees
                                .iter()
                                .map(|tr| geom::dist(dp, tr.p))
                                .fold(f64::INFINITY, f64::min);
                            let tuck = if single_hole && (hedge_d <= 4.5 || tree_d <= 6.5) {
                                30.0
                            } else if hedge_d > 7.0 && tree_d > 8.0 {
                                -18.0
                            } else {
                                0.0
                            };
                            if nearest_tier0.is_none_or(|(best_d, _)| d < best_d) {
                                nearest_tier0 = Some((d, tuck));
                            }
                        }
                    }
                }
                if !seen_vac && d <= sd.vacant_den_near_m {
                    let dz = self.solids.ground(dp) + 0.35;
                    seen_vac = self.solids.opaque_clear(raw, raw_z + t.height * 0.65, dp, dz);
                }
            }
            let cover_tuck_bonus = nearest_tier0.map_or(0.0, |(_, tuck)| tuck);
            let vac_bonus = vac_near.min(3) as f64 * 28.0
                + tier0_near.min(3) as f64 * 24.0
                + single_near.min(2) as f64 * 32.0
                + cover_tuck_bonus
                + if seen_vac { sd.vacant_den_bonus } else { 0.0 };
            let r_origin = raw[0].hypot(raw[1]);
            let band_bonus = if r_origin <= 55.0 {
                36.0
            } else if r_origin <= 120.0 {
                22.0 - (r_origin - 55.0) * 0.25
            } else {
                -((r_origin - 105.0) * 0.3).min(24.0)
            };
            let rim_pen = if raw[0].abs() > safe_inner || raw[1].abs() > safe_inner { 35.0 } else { 0.0 };
            let lane_bonus = if !self.traffic.near_lane(raw, 10.0) { 10.0 } else { 0.0 };
            let near_veg = self.map.trees.iter().any(|tr| geom::dist(raw, tr.p) <= 9.0)
                || self.map.shrubs.iter().any(|sh| sh.rings.first().and_then(|r| r.first()).is_some_and(|&q| geom::dist(raw, q) <= 9.0));
            let near_bld = building_centers.iter().any(|&bc| geom::dist(raw, bc) <= 22.0);
            let cover_bonus = if near_veg && near_bld {
                22.0
            } else if near_veg || near_bld {
                12.0
            } else {
                -22.0
            };
            let shrubbed = [[0.0, 0.0], [1.0, 0.0], [-1.0, 0.0], [0.0, 1.0], [0.0, -1.0]].iter().filter(|o| self.senses.in_shrub([raw[0] + o[0], raw[1] + o[1]])).count();
            let shrub_pen = shrubbed as f64 * sd.shrub_pen;
            let score = band_bonus + vac_bonus + neighbour_bonus + lane_bonus + cover_bonus - crowd_pen - rim_pen - shrub_pen;
            if strict_ok && best_strict.is_none_or(|(bs, _)| score > bs) {
                best_strict = Some((score, raw));
            }
            if best_fallback.is_none_or(|(bs, _)| score > bs) {
                best_fallback = Some((score, raw));
            }
        }
        let best = best_strict.or(best_fallback);
        if let Some((_, best_p)) = best {
            let gz = self.solids.ground(best_p);
            let z = self.solids.floor(best_p, t.radius, gz + t.step_up, None).0.max(gz);
            self.agents[p_idx].body.p = best_p;
            self.agents[p_idx].body.z = z;
            self.agents[p_idx].base = best_p;

            let starter_den_p = vacant_dens
                .iter()
                .map(|&(_, dp, _, _)| dp)
                .min_by(|a, b| geom::dist(best_p, *a).total_cmp(&geom::dist(best_p, *b)));
            let safe_clear_m = 35.0;
            let half = self.map.meta.half_size - 6.0;
            for j in 0..self.agents.len() {
                if j == p_idx {
                    continue;
                }
                let (is_threat, op, o_indoor, o_sheltered, o_hp, o_person) = {
                    let o = &self.agents[j];
                    (
                        o.body.t.person
                            || o.role == "dog"
                            || o.role == "cat"
                            || o.body.t.kind.contains("dog")
                            || o.body.t.kind.contains("cat"),
                        o.body.p,
                        o.body.indoor.is_some(),
                        o.sheltered,
                        o.vitals.health,
                        o.body.t.person,
                    )
                };
                if !is_threat || o_sheltered || o_indoor || o_hp <= 0.0 {
                    continue;
                }
                let d_player = geom::dist(best_p, op);
                let d_den = starter_den_p.map_or(f64::INFINITY, |dp| geom::dist(dp, op));
                if d_player >= safe_clear_m && d_den >= safe_clear_m {
                    continue;
                }
                let anchor = if d_den < d_player { starter_den_p.unwrap_or(best_p) } else { best_p };
                let d_anchor = geom::dist(anchor, op);
                let ang0 = if d_anchor > 0.05 { (op[1] - anchor[1]).atan2(op[0] - anchor[0]) } else { j as f64 * 1.1 };
                let mut moved = false;
                for &rad in &[38.0, 48.0, 62.0] {
                    if moved {
                        break;
                    }
                    for k in 0..16 {
                        let a = ang0 + (k as f64) * (std::f64::consts::TAU / 16.0);
                        let np = [anchor[0] + a.cos() * rad, anchor[1] + a.sin() * rad];
                        let far_den = starter_den_p.is_none_or(|dp| geom::dist(dp, np) >= safe_clear_m);
                        if geom::dist(best_p, np) >= safe_clear_m
                            && far_den
                            && np[0].abs() <= half
                            && np[1].abs() <= half
                            && is_clear(&self.solids, np)
                            && !self.traffic.near_lane(np, 3.0)
                        {
                            let nz = self.solids.floor_for_body(np, self.agents[j].body.t.radius, self.solids.ground(np) + self.agents[j].body.t.step_up, None, None, o_person).0;
                            self.agents[j].body.p = np;
                            self.agents[j].body.z = nz;
                            self.agents[j].base = np;
                            moved = true;
                            break;
                        }
                    }
                }
            }

            let mut pull = [0.0, 0.0];
            for &bc in &building_centers {
                let d = geom::dist(best_p, bc);
                if d > 1.0 && d <= 60.0 {
                    let w = 1.0 / (d + 8.0);
                    pull[0] += (bc[0] - best_p[0]) / d * w;
                    pull[1] += (bc[1] - best_p[1]) / d * w;
                }
            }
            for &(_, dp, _, _) in &vacant_dens {
                let d = geom::dist(best_p, dp);
                if d > 1.0 && d <= 65.0 {
                    let w = 1.5 / (d + 6.0);
                    pull[0] += (dp[0] - best_p[0]) / d * w;
                    pull[1] += (dp[1] - best_p[1]) / d * w;
                }
            }
            let eye_z = z + t.height * 0.65;
            let sight = neighbours
                .iter()
                .filter(|&&(np, nz, _)| (sd.neighbour_min_m..=sd.neighbour_max_m).contains(&geom::dist(best_p, np)) && self.solids.opaque_clear(best_p, eye_z, np, nz))
                .max_by(|a, b| (a.2 / (geom::dist(best_p, a.0) + 10.0)).total_cmp(&(b.2 / (geom::dist(best_p, b.0) + 10.0))))
                .map(|&(np, _, _)| np)
                .or_else(|| {
                    vacant_dens
                        .iter()
                        .map(|&(_, dp, _, _)| dp)
                        .filter(|&dp| geom::dist(best_p, dp) <= sd.vacant_den_near_m && self.solids.opaque_clear(best_p, eye_z, dp, self.solids.ground(dp) + 0.35))
                        .min_by(|a, b| geom::dist(best_p, *a).total_cmp(&geom::dist(best_p, *b)))
                });
            if let Some(sp) = sight {
                let d = geom::dist(best_p, sp).max(1e-3);
                pull = [(sp[0] - best_p[0]) / d, (sp[1] - best_p[1]) / d];
            }
            if pull[0].hypot(pull[1]) < 1e-4 {
                pull = [-best_p[0], -best_p[1]];
            }
            let plen = pull[0].hypot(pull[1]);
            if plen > 1e-4 {
                let pref = [pull[0] / plen, pull[1] / plen];
                let mut best_yaw = geom::yaw_of(pref);
                let mut best_dir_sc = f64::NEG_INFINITY;
                for s in 0..16 {
                    let ang = std::f64::consts::TAU * (s as f64) / 16.0;
                    let dir = [ang.cos(), ang.sin()];
                    let ahead = [best_p[0] + dir[0] * 5.0, best_p[1] + dir[1] * 5.0];
                    let clear = self.solids.walls_clear(best_p, z + t.height * 0.65, ahead, self.solids.ground(ahead) + 0.5);
                    let dot = dir[0] * pref[0] + dir[1] * pref[1];
                    let leafy = (1..=3).filter(|&k| self.senses.in_shrub(geom::add(best_p, geom::mul(dir, sd.view_m * k as f64 / 3.0)))).count();
                    let sc = if clear { 10.0 } else { 0.0 } + dot * 4.0 - leafy as f64 * 3.0;
                    if sc > best_dir_sc {
                        best_dir_sc = sc;
                        best_yaw = geom::yaw_of(dir);
                    }
                }
                self.agents[p_idx].body.yaw = best_yaw;
            }
            return self.stage_arrival_neighbour(p_idx);
        }
        None
    }

    fn on_tall_cover(&self, q: Pt) -> bool {
        let sd = &kingdom::def().spawn;
        self.map.surfaces.iter().any(|sf| {
            sd.arrival_hiding_surfaces.iter().any(|k| *k == sf.kind)
                && sf.rings.first().is_some_and(|r| {
                    let (lo, hi) = geom::bbox(r.iter());
                    q[0] >= lo[0] && q[0] <= hi[0] && q[1] >= lo[1] && q[1] <= hi[1] && geom::inside(q, r)
                })
        })
    }

    fn terrain_clear(&self, a: Pt, za: f64, b: Pt, zb: f64) -> bool {
        let n = (geom::dist(a, b) / 0.5).ceil().max(1.0) as usize;
        (1..n).all(|k| {
            let t = k as f64 / n as f64;
            za + (zb - za) * t > self.solids.ground(geom::lerp(a, b, t)) + 0.05
        })
    }

    fn stage_arrival_neighbour(&mut self, p_idx: usize) -> Option<usize> {
        const ARRIVAL_SHRUB_CLEAR_M: f64 = 1.4;
        const ARRIVAL_GOAL_WEIGHT: usize = 6;
        let sd = &kingdom::def().spawn;
        let me = self.agents[p_idx].body.clone();
        let sun = self.clock.sun();
        let eye_z = me.z + me.t.height * 0.65;
        let pick = self
            .agents
            .iter()
            .enumerate()
            .filter(|&(j, o)| {
                j != p_idx
                    && o.present
                    && !o.sheltered
                    && o.body.indoor.is_none()
                    && o.vitals.health > 0.0
                    && o.role.is_empty()
                    && !o.body.t.person
                    && !o.body.t.can_fly
                    && o.body.t.mass >= sd.neighbour_big_kg
                    && o.body.t.kind != me.t.kind
                    && choose::active_for_agent(sun, &o.body.t, o.seed)
                    && (o.body.z - self.solids.ground(o.body.p)).abs() <= sd.neighbour_ground_m
                    && !perceive::hunts(o, &self.agents[p_idx])
                    && geom::dist(o.body.p, me.p) <= sd.arrival_reach_m
            })
            .min_by(|a, b| (geom::dist(a.1.body.p, me.p) / a.1.body.t.height).total_cmp(&(geom::dist(b.1.body.p, me.p) / b.1.body.t.height)))
            .map(|(j, _)| j)?;
        let t = self.agents[pick].body.t.clone();
        let fwd = geom::heading(me.yaw);
        let side = geom::perp(fwd);
        let [near, far] = sd.arrival_ahead_m;
        let lane = sd.arrival_side_m;
        let laterals = [lane, lane * 0.75, lane * 0.5, lane * 0.25, 0.0, -lane * 0.25, -lane * 0.5, -lane * 0.75, -lane];
        let mut spots = Vec::new();
        for k in 0..8 {
            let ahead = near + (far - near) * k as f64 / 7.0;
            let at = |l: f64| geom::add(geom::add(me.p, geom::mul(fwd, ahead)), geom::mul(side, l));
            for &la in &laterals {
                for &lb in &laterals {
                    if la * lb <= 0.0 && (la - lb).abs() >= lane {
                        spots.push(((la - lb).abs(), at(la), at(lb)));
                    }
                }
            }
        }
        spots.sort_by(|a, b| b.0.total_cmp(&a.0));
        let fits = |sim: &mut Self, p: Pt| {
            let gz = sim.solids.ground(p);
            let probe = crate::body::solids::Probe { r: t.radius, z0: gz + t.step_up, z1: gz + t.height, squeeze: t.squeeze, opens: false, enter: false, indoor: None };
            sim.solids.hit(p, &probe).is_none()
                && !sim.solids.in_water(p)
                && !sim.traffic.near_lane(p, 3.5)
                && sim.solids.opaque_clear(me.p, eye_z, p, gz + t.height * 0.5)
                && sim.nav.as_mut().is_none_or(|n| n.in_main_component(&Body::new(t.clone(), p, gz), p))
        };
        let open = |sim: &Self, a: Pt, b: Pt| {
            (0..=4).all(|k| {
                let q = geom::lerp(a, b, k as f64 / 4.0);
                let qz = sim.solids.ground(q) + t.height * 0.5;
                let view_z = me.z + sd.arrival_view_z_m;
                !sim.senses.in_shrub(q) && sim.solids.opaque_clear(me.p, eye_z, q, qz) && sim.solids.opaque_clear(me.p, view_z, q, qz) && sim.terrain_clear(me.p, view_z, q, qz)
            })
        };
        let screened = |sim: &Self, q: Pt| {
            sim.on_tall_cover(q) || (0..8).any(|k| sim.senses.in_shrub(geom::add(q, geom::mul(geom::heading(k as f64 * std::f64::consts::FRAC_PI_4), ARRIVAL_SHRUB_CLEAR_M))))
        };
        let covered = |sim: &Self, a: Pt, b: Pt| (0..=4).filter(|&k| sim.on_tall_cover(geom::lerp(a, b, k as f64 / 4.0))).count() + ARRIVAL_GOAL_WEIGHT * usize::from(screened(sim, b));
        let ok: Vec<(Pt, Pt)> = spots.into_iter().filter(|&(_, a, b)| fits(self, a) && fits(self, b) && open(self, a, b)).map(|(_, a, b)| (a, b)).collect();
        let (from, to) = ok.into_iter().min_by_key(|&(a, b)| covered(self, a, b))?;
        let gz = self.solids.ground(from);
        let a = &mut self.agents[pick];
        a.body.p = from;
        a.body.z = gz;
        a.body.yaw = geom::yaw_of(geom::sub(to, from));
        a.base = from;
        choose::start_roam_to(self, pick, to).then_some(pick)
    }

}

const SETTLE_MAIN_M: f64 = 3.0;
