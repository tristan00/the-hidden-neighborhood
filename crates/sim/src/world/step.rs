use super::*;

impl Sim {
    pub fn step(&mut self, cmds: &[Command]) {
        self.combat_events.clear();
        self.interaction_events.clear();
        let dt = self.clock.dt;
        let now = self.now();
        let cur_min = (now / 60.0).floor() as i64;
        if cur_min != self.last_store_sync_min {
            self.sync_store_doors();
        }
        for c in cmds {
            act::command(self, c);
        }
        kingdom::release_sprays(self);
        let think_s = crate::senses::def().sight.think_s;
        while self.noises.front().is_some_and(|n| now - n.t > think_s) {
            self.noises.pop_front();
            self.noise_base = self.noise_base.wrapping_add(1);
        }
        let dark = self.clock.dark();
        let mut extra_cache = if dark { self.extra_lights_cache.take() } else { self.extra_lights_cache = None; None };
        let mut extra_checked = false;
        let mut target_lux = std::mem::take(&mut self.target_lux_scratch);
        let mut target_lux_ready = false;
        let mut noise_idx = self.noise_index.take().unwrap_or_else(|| perceive::NoiseIndex::new(self.map.meta.half_size, self.map.buildings.len()));
        let mut agent_index = self.agent_index.take().unwrap_or_else(|| perceive::AgentIndex::build(&self.agents, 8.0, self.map.meta.half_size, self.map.buildings.len()));
        let mut nav = self.nav.take();
        let blow_regain = act::def().blow.regain;
        let has_mess = self.mess_count > 0;
        for i in 0..self.agents.len() {
            {
                let a = &mut self.agents[i];
                let home_clean = !has_mess || a.home.is_none_or(|h| self.homes[h].mess_count == 0);
                if a.present
                    && !a.sheltered
                    && (a.body.t.person || !a.role.is_empty())
                    && a.body.indoor.is_some()
                    && Some(i) != self.player
                    && a.has_mind
                    && now < a.mind.next_think
                    && a.mind.walker.is_none()
                    && a.mind.react.is_none()
                    && a.mind.investigate.is_none()
                    && a.body.speed == 0.0
                    && a.body.vz == 0.0
                    && a.body.mode == body::Mode::Ground
                    && a.vitals.health > 0.0
                    && home_clean
                {
                    a.vitals.step_with(dt, a.body.gait, false, true, VitalsMods::default());
                    a.mind.nerve = (a.mind.nerve + blow_regain * dt).min(1.0);
                    continue;
                }
            }
            let (was_visible, was_p, was_indoor) = (self.agents[i].present && !self.agents[i].sheltered, self.agents[i].body.p, self.agents[i].body.indoor);
            if !self.agents[i].present {
                if self.agents[i].has_mind {
                    choose::away(self, i);
                }
                agent_index.sync(i, was_visible, was_p, was_indoor, &self.agents[i]);
                continue;
            }
            if self.agents[i].sheltered {
                if self.agents[i].vitals.health > 0.0 && self.agents[i].has_mind && now >= self.agents[i].mind.next_think {
                    if self.agents[i].mind.threat.is_some() && now >= self.agents[i].mind.hide_until {
                        self.agents[i].mind.threat = None;
                    }
                    self.nav = nav.take();
                    choose::think(self, i, &agent_index);
                    nav = self.nav.take();
                    self.agents[i].mind.next_think = now + crate::senses::def().sight.think_s;
                }
                self.after_step(i, &[], &agent_index, false);
                agent_index.sync(i, was_visible, was_p, was_indoor, &self.agents[i]);
                continue;
            }
            let intent = if self.agents[i].vitals.health <= 0.0 {
                if self.agents[i].rank == Rank::Ruler {
                    if let Some(k) = self.agents[i].kingdom {
                        kingdom::check_succession(self, k);
                    }
                }
                self.agents[i].mind.react = None;
                self.agents[i].mind.walker = None;
                Intent::default()
            } else if Some(i) == self.player {
                act::player_intent(self, i)
            } else if let Some(mut w) = self.agents[i].script.take() {
                let mut r = self.rng.fork(self.clock.tick ^ i as u64);
                let it = w.intent(&self.agents[i].body, nav.as_mut().expect("nav"), dt, &mut r).unwrap_or_default();
                self.agents[i].script = Some(w);
                it
            } else if self.agents[i].has_mind {
                if now >= self.agents[i].mind.next_think {
                    if dark && !extra_checked {
                        extra_checked = true;
                        let key = self.extra_lights_key(now);
                        if extra_cache.as_ref().is_none_or(|(k, _)| *k != key) {
                            let ld = &crate::senses::def().light;
                            let list = self.lights();
                            extra_cache = Some((key, LightGrid::new(&list, ld.window_reach_m)));
                        }
                    }
                    let extra: Option<&LightGrid> = if dark { extra_cache.as_ref().map(|(_, g)| g) } else { None };
                    if !target_lux_ready {
                        target_lux.resize(self.agents.len(), f64::NAN);
                        target_lux.fill(f64::NAN);
                        target_lux_ready = true;
                    }
                    noise_idx.sync(&self.noises, self.noise_base);
                    perceive::think(self, i, extra, &agent_index, &noise_idx, &mut target_lux);
                    self.nav = nav.take();
                    choose::think(self, i, &agent_index);
                    nav = self.nav.take();
                    let quiet_sleep = (self.agents[i].body.t.person || !self.agents[i].role.is_empty())
                        && self.agents[i].body.indoor.is_some()
                        && kingdom::is_asleep(self, i)
                        && self.agents[i].mind.until.is_some_and(|u| u > now + 5.0);
                    self.agents[i].mind.next_think = now + if quiet_sleep { 5.0 } else { crate::senses::def().sight.think_s };
                }
                choose::intent(self, i, nav.as_mut().expect("nav"), &agent_index, dt)
            } else {
                Intent::default()
            };
            let intent = if !self.agents[i].vitals.can_run() && intent.gait == Some(Gait::Run) { Intent { gait: Some(Gait::Walk), ..intent } } else { intent };
            let was_ground = self.agents[i].body.mode == body::Mode::Ground;
            let b = &self.agents[i].body;
            let on_steep_roof = b.on.is_some_and(|si| self.solids.get(si).roof_pitch_deg > 42.0) && !b.t.can_fly;
            let still = geom::len(intent.dir) == 0.0
                && !intent.jump
                && !intent.drop
                && b.mode == body::Mode::Ground
                && b.speed == 0.0
                && b.vz == 0.0
                && geom::len(b.vel) <= 0.01
                && intent.gait.is_none_or(|g| g == b.gait)
                && !on_steep_roof;
            let quiet = b.indoor.is_some() || self.solids.dynamic.is_empty() || {
                let rest2 = body::def().rest_m * body::def().rest_m;
                self.solids.dynamic.iter().all(|s| match s.form {
                    body::solids::Form::Line { a, b: e, .. } => {
                        let dx = (a[0] + e[0]) * 0.5 - b.p[0];
                        let dy = (a[1] + e[1]) * 0.5 - b.p[1];
                        dx * dx + dy * dy > rest2
                    }
                    _ => false,
                })
            };
            let ev = if still && quiet {
                vec![]
            } else {
                let mods = MotionMods {
                    run_mult: self.agents[i].skills.run_speed_mult(),
                    jump_mult: self.agents[i].skills.jump_mult(),
                    climb_mult: self.agents[i].skills.climb_speed_mult(),
                };
                body::step_with_mods(&mut self.agents[i].body, &intent, &self.solids, dt, mods)
            };
            if self.player == Some(i) || !self.agents[i].body.t.person || !(still && quiet) {
                self.separate_agents(i, &agent_index);
            }
            let jumped = was_ground && self.agents[i].body.mode == body::Mode::Air && self.agents[i].body.vz > 0.0;
            self.after_step(i, &ev, &agent_index, jumped);
            agent_index.sync(i, was_visible, was_p, was_indoor, &self.agents[i]);
        }
        self.extra_lights_cache = extra_cache;
        self.target_lux_scratch = target_lux;
        self.noise_index = Some(noise_idx);
        self.nav = nav;
        let traffic_events = self.traffic.step(&mut self.solids, &self.agents, &agent_index, self.clock.hour(), self.clock.weekday() >= 5, dt, now);
        let solid_count = self.solids.list.len() + self.solids.dynamic.len();
        for a in &mut self.agents {
            if a.body.on.is_some_and(|si| si >= solid_count) {
                a.body.on = None;
            }
        }
        self.agent_index = Some(agent_index);
        for te in traffic_events {
            let i = te.agent;
            if i >= self.agents.len() || !self.agents[i].present || self.agents[i].sheltered || self.agents[i].vitals.health <= 0.0 {
                continue;
            }
            if te.struck {
                if now >= self.agents[i].next_contact {
                    self.agents[i].next_contact = now + 3.0;
                    self.agents[i].vitals.hurt(0.35);
                    self.agents[i].hit_until = now + 0.35;
                    let push = geom::mul(te.push, 1.4);
                    body::push_clear(&mut self.agents[i].body, push, &self.solids);
                    self.agents[i].body.vel = geom::add(self.agents[i].body.vel, geom::mul(te.push, 2.5));
                    self.agents[i].mind.nerve = 0.0;
                    if let Some(k) = self.agents[i].kingdom {
                        let p = self.agents[i].body.p;
                        kingdom::record_danger(self, k, p, now + crate::mind::def().threat.shun_h * crate::clock::Clock::hour_secs(), 1.8);
                    }
                    let name = self.agents[i].name.clone();
                    if self.agents[i].has_mind {
                        self.agents[i].mind.hide_until = now + crate::mind::def().threat.hide_s;
                        self.agents[i].mind.threat = Some(self.agents[i].id);
                        if self.agents[i].kingdom.is_some() {
                            kingdom::chronicle(self, "traffic", format!("{name} is clipped by passing traffic"));
                        }
                    } else {
                        self.note(format!("{name} is struck by a passing vehicle"));
                    }
                }
            } else if self.agents[i].has_mind && self.agents[i].mind.threat.is_none() && now >= self.agents[i].mind.hide_until {
                let dart = geom::add(self.agents[i].body.p, geom::mul(te.push, 6.0));
                let snapped = self.nav.as_ref().and_then(|n| n.snap(&self.agents[i].body, dart)).unwrap_or(dart);
                self.agents[i].mind.hide_until = now + 18.0;
                self.agents[i].mind.threat = Some(self.agents[i].id);
                self.agents[i].mind.react = None;
                self.agents[i].mind.walker = Some(Walker::new(snapped, Gait::Run));
                self.agents[i].mind.next_think = now + 2.5;
                if now >= self.traffic.next_horn {
                    self.traffic.next_horn = now + 4.0;
                    let p = self.agents[i].body.p;
                    self.noises.push_back(Noise::new(p, None, 78.0, now, u32::MAX, NoiseKind::Action, None, None, ""));
                }
            }
        }
        if self.clock.tick % 1200 == 0 {
            kingdom::prune(self);
        }
        kingdom::step_diplomacy(self);
        kingdom::step_campaigns(self);
        kingdom::step_quest(self);
        kingdom::step_work(self);
        kingdom::step_gifts(self);
        if self.clock.tick > 0 && !self.gaze_driven {
            if let Some(p) = self.player {
                if let Some(di) = self.visible_den_near(p, DEN_SIGHT_M) {
                    self.discover_den(di);
                }
            }
        }
        act::restock(self);
        self.clock.advance();
    }

    fn after_step(&mut self, i: usize, ev: &[Event], agent_index: &perceive::AgentIndex, jumped: bool) {
        let dt = self.clock.dt;
        if self.agents[i].body.t.person
            && self.agents[i].body.indoor.is_some()
            && ev.is_empty()
            && !jumped
            && self.agents[i].body.speed == 0.0
            && self.mess_count == 0
            && Some(i) != self.player
        {
            let a = &mut self.agents[i];
            a.vitals.step_with(dt, a.body.gait, false, true, VitalsMods::default());
            a.mind.nerve = (a.mind.nerve + act::def().blow.regain * dt).min(1.0);
            return;
        }
        let at_den = self.agents[i].sheltered || (!self.agents[i].body.t.person && self.agents[i].body.speed == 0.0 && kingdom::at_friendly_den(self, i));
        let den_fort = if at_den { kingdom::den_fortify_bonus(self, i) } else { 1.0 };
        let mut nerve_mult = if self.agents[i].mind.nerve >= 1.0 {
            1.0
        } else if at_den {
            crate::mind::def().needs.den_nerve_mult * self.agents[i].skills.den_heal_mult() * den_fort
        } else if !self.agents[i].body.t.person && kingdom::on_friendly_turf(self, i) {
            kingdom::def().turf_nerve_mult
        } else {
            1.0
        };
        if !self.agents[i].body.t.person && self.agents[i].mind.nerve < 1.0 && kingdom::ruler_nearby(self, i) {
            nerve_mult *= kingdom::def().ruler_nerve_mult;
        }
        if !self.campaigns.is_empty() && !self.agents[i].body.t.person && kingdom::campaign_order_for(self, i).is_some_and(|o| o.move_order == kingdom::MoveOrder::Fallback) {
            nerve_mult *= 1.8;
        }
        let climbing = matches!(self.agents[i].body.mode, body::Mode::Climb { .. });
        let vmods = {
            let a = &self.agents[i];
            VitalsMods {
                stamina_drain_mult: a.skills.stamina_drain_mult(),
                den_heal_mult: a.skills.den_heal_mult() * den_fort,
                climb_drain_mult: if climbing { 1.0 / a.skills.climb_speed_mult() } else { 0.0 },
                haul_exert: if a.cargo > 0 { 1.0 + (a.cargo as f64) * 0.2 * (1.0 - a.skills.carry_bonus() * 0.5) } else { 1.0 },
            }
        };
        let a = &mut self.agents[i];
        a.vitals.step_with(dt, a.body.gait, at_den, true, vmods);
        a.mind.nerve = (a.mind.nerve + act::def().blow.regain * nerve_mult * dt).min(1.0);
        let speed = a.body.speed;
        let gait = a.body.gait;
        let cargo = a.cargo;
        let my_p = a.body.p;
        let my_indoor = a.body.indoor;
        let my_k = a.kingdom;
        if speed > 0.1 {
            if gait == Gait::Run {
                self.train_skill(i, Skill::Athletics, 0.25 * dt);
            } else if gait == Gait::Walk {
                self.train_skill(i, Skill::Athletics, 0.06 * dt);
            }
            if cargo > 0 {
                self.train_skill(i, Skill::Strength, 0.22 * dt * cargo as f64);
            }
        }
        if jumped {
            self.train_skill(i, Skill::Athletics, 0.35);
        }
        if climbing {
            self.train_skill(i, Skill::Climbing, 0.9 * dt);
        }
        if gait == Gait::Sneak && speed > 0.05 {
            let mut near_observer = false;
            agent_index.for_each_within(my_p, 18.0, my_indoor, |j| {
                if near_observer || j == i {
                    return;
                }
                let o = &self.agents[j];
                if o.present && !o.sheltered && o.vitals.health > 0.0 && !(my_k.is_some() && o.kingdom == my_k) {
                    let dx = o.body.p[0] - my_p[0];
                    let dy = o.body.p[1] - my_p[1];
                    if dx * dx + dy * dy <= 18.0 * 18.0 {
                        near_observer = true;
                    }
                }
            });
            self.train_skill(i, Skill::Stealth, if near_observer { 0.65 * dt } else { 0.08 * dt });
        }
        if !ev.is_empty() {
            let mut notes = vec![];
            let mut topped = false;
            for e in ev {
                match e {
                    Event::Landed { hurt, drop } => {
                        if *hurt > 0.0 {
                            self.agents[i].vitals.hurt(*hurt);
                            if self.watch {
                                notes.push(format!("{} landed from {drop:.1} m, hurt {hurt:.2}", self.agents[i].name));
                            }
                        }
                    }
                    Event::Topped { .. } => {
                        topped = true;
                    }
                    _ => {}
                }
            }
            if topped {
                self.train_skill(i, Skill::Climbing, 1.2);
                self.train_skill(i, Skill::Athletics, 0.35);
            }
            for n in notes {
                self.note(n);
            }
        }
        if Some(i) == self.player {
            let blocked = ev.iter().find_map(|e| if let Event::Blocked { solid } = e { Some(*solid) } else { None });
            match blocked {
                Some(k) => {
                    let now = self.now();
                    self.controls.blocked_at.get_or_insert(now);
                    let (s, b) = (self.solids.get(k), &self.agents[i].body);
                    let rise = s.top - b.z;
                    if self.controls.blocked_at.is_some_and(|t| now - t >= act::def().controls.mount_s) && rise > b.t.reach_top && rise <= b.t.reach_top * 2.5 && !b.t.can_grip(&s.grip) {
                        let msg = format!("{} cannot get onto that: {:.1} m up, out of reach", self.agents[i].name, rise);
                        self.note(msg);
                        self.controls.blocked_at = None;
                    }
                }
                None => self.controls.blocked_at = None,
            }
        }
        act::find_mess(self, i);
        self.cameras_see(i);
        if self.agents[i].body.speed > 0.0 {
            kingdom::record_track(self, i);
            if (self.clock.tick + i as u64) % 4 != 0 {
                return;
            }
            let surf_db = if self.agents[i].body.on.is_some() {
                self.senses.roof_step_db_val()
            } else {
                let p = self.agents[i].body.p;
                let cp = self.agents[i].surf_cache_p;
                let dx = p[0] - cp[0];
                let dy = p[1] - cp[1];
                if dx * dx + dy * dy <= 0.35 * 0.35 {
                    self.agents[i].surf_cache_db
                } else {
                    let sdb = self.senses.surfaces.step_db_at(p);
                    self.agents[i].surf_cache_p = p;
                    self.agents[i].surf_cache_db = sdb;
                    sdb
                }
            };
            let a = &self.agents[i];
            let stealth_db_red = (1.0 - a.skills.stealth_detect_mult()) * 14.0;
            let db = (self.senses.steps_with_surf(a.mass_step_db, a.body.gait, surf_db) - stealth_db_red).max(0.0);
            if a.body.indoor.is_some_and(|b| a.body.t.person && db < 55.0 && !agent_index.indoor_has_wild(b)) {
                return;
            }
            let under = a.body.indoor.is_none()
                && !(a.body.mode == body::Mode::Ground && a.body.on.is_none())
                && a.body.z < self.solids.ground(a.body.p) - a.body.t.height;
            let at = if under { self.things.iter().filter(|t| t.kind == DRAIN_PORTAL).map(|t| t.p).min_by(|x, y| geom::dist(*x, a.body.p).total_cmp(&geom::dist(*y, a.body.p))).unwrap_or(a.body.p) } else { a.body.p };
            let n = Noise::new(at, a.body.indoor, db, self.now(), a.id, NoiseKind::Step, a.kingdom, None, "step");
            if !self.motion_light_homes.is_empty() {
                let l = &crate::senses::def().light;
                let lim2 = l.motion_detect_m * l.motion_detect_m;
                if let Some(&h) = self.motion_light_homes.iter().find(|&&h| {
                    let d = self.layer.homes[h].door;
                    let dx = d[0] - n.p[0];
                    let dy = d[1] - n.p[1];
                    dx * dx + dy * dy <= lim2
                }) {
                    self.homes[h].light = Some(self.now() + l.motion_on_s);
                }
            }
            self.noises.push_back(n);
        }
    }

    fn cameras_see(&mut self, i: usize) {
        if self.camera_grid.is_empty() {
            return;
        }
        let a = &self.agents[i];
        if !a.role.is_empty() || a.body.t.person || a.body.indoor.is_some() || a.sheltered {
            return;
        }
        let (p, z) = (a.body.p, a.body.z + a.body.t.height * 0.5);
        let key = ((p[0] * self.camera_grid_inv).floor() as i64, (p[1] * self.camera_grid_inv).floor() as i64);
        let Some(indices) = self.camera_grid.get(&key) else { return };
        let id = a.id;
        for &ci in indices {
            let c = &self.cameras[ci];
            let Some(h) = c.home else { continue };
            if self.homes[h].seen.contains(&id) {
                continue;
            }
            let to = geom::sub(p, c.p);
            if to[0] * to[0] + to[1] * to[1] > c.range * c.range || geom::angle_gap(geom::yaw_of(to), geom::yaw_of(c.facing)).abs() > c.cone || self.solids.clear(c.p, c.z, p, z, None) <= 0.0 {
                continue;
            }
            self.homes[h].seen.push(id);
        }
    }


    pub fn hash(&self) -> u64 {
        let mut h = Hasher::default();
        h.u64(self.clock.tick);
        h.u64(self.rng.state());
        if !self.legacy_households {
            for &at in self.departures.values() {
                h.f64(at);
            }
        }
        for a in &self.agents {
            if !self.legacy_households {
                if let Some(at) = a.mind.departure {
                    h.u64(a.id as u64);
                    h.f64(at);
                }
            }
            let b = &a.body;
            for v in [b.p[0], b.p[1], b.z, b.yaw, a.vitals.hunger, a.vitals.thirst, a.vitals.stamina, a.vitals.health] {
                h.f64(v);
            }
            h.str(b.mode.name());
            h.u64(a.mind.act.map_or(u64::MAX, |x| x as u64));
            h.u64(u64::from(a.present));
            h.u64(u64::from(a.sheltered));
            h.u64(a.prestige as u64);
            h.u64(a.cargo as u64);
            h.u64(a.cargo_kind as u64);
            h.str(&a.cargo_material);
            if let Some((w, di, left)) = a.work {
                h.u64(w as u64);
                h.u64(di as u64);
                h.u64(left as u64);
            }
            h.str(&a.gender);
            a.skills.hash_into(&mut h);
        }
        for t in &self.things {
            h.u64(t.food as u64);
            h.u64(t.lid as u64);
            h.u64(u64::from(t.tipped));
        }
        for x in &self.homes {
            h.u64(x.raids as u64);
        }
        for k in &self.kingdoms {
            h.u64(k.stash as u64);
            h.u64(k.fortified as u64);
            h.u64(k.skirmishes as u64);
            h.u64(k.rallies as u64);
            h.u64(k.raids as u64);
            h.u64(k.gatherings as u64);
        }
        for (&(a, b), &dip) in &self.diplomacy {
            h.u64(a as u64);
            h.u64(b as u64);
            h.u64(dip as u64);
        }
        for c in &self.campaigns {
            h.u64(c.id as u64);
            h.u64(c.kind as u64);
            h.u64(c.attacker as u64);
            h.u64(c.target_kingdom as u64);
            h.f64(c.progress);
            h.u64(c.loot as u64);
            for ord in [c.heavy_order, c.agile_order] {
                h.u64(ord.move_order.code());
                h.u64(ord.formation as u64);
                h.u64(ord.stance as u64);
                h.f64(ord.order_point[0]);
                h.f64(ord.order_point[1]);
            }
        }
        h.u64(self.dens_captured as u64);
        h.u64(self.territory_rev);
        h.u64(self.player_home_den.map_or(u64::MAX, |d| d as u64));
        for &ow in &self.den_owners {
            h.u64(ow.map_or(u64::MAX, |k| k as u64));
        }
        for b in &self.den_build {
            h.u64(b.spill as u64);
            h.u64(u64::from(b.entrance_repaired));
            h.u64(b.lined as u64);
            h.u64(u64::from(b.cover));
            for hl in &b.holes {
                h.f64(hl.p[0]);
                h.f64(hl.p[1]);
            }
        }
        for &c in &self.cred {
            h.u64(c as u64);
        }
        h.u64(self.quests_completed as u64);
        h.u64(self.completed_kingdom_quests.len() as u64);
        for &qk in &self.completed_kingdom_quests {
            h.u64(qk as u64);
        }
        h.u64(self.discovered_dens.len() as u64);
        for &di in &self.discovered_dens {
            h.u64(di as u64);
        }
        h.u64(self.discovered_kingdoms.len() as u64);
        for &ki in &self.discovered_kingdoms {
            h.u64(ki as u64);
        }
        h.u64(self.offered_quests.len() as u64);
        for &qid in &self.offered_quests {
            h.u64(qid as u64);
        }
        match &self.active_quest {
            Some(q) => {
                h.u64(1);
                h.u64(q.giver_id as u64);
                h.u64(q.kind as u64);
                h.u64(q.progress as u64);
            }
            None => h.u64(0),
        }
        for d in &self.drops {
            h.f64(d.p[0]);
            h.f64(d.p[1]);
            h.f64(d.kcal);
            h.u64(d.kind as u64);
            h.str(&d.item);
            h.f64(d.at);
            h.u64(d.owner.map_or(u64::MAX, |k| k as u64));
        }
        for tr in &self.tracks {
            h.f64(tr.p[0]);
            h.f64(tr.p[1]);
            h.f64(tr.at);
        }
        self.traffic.hash(&mut h);
        h.finish()
    }

    pub fn skip(&mut self, max_s: f64, until: impl Fn(&Sim) -> bool) {
        let step = (crate::clock::def().skip_step_s / self.clock.dt).max(1.0) as u64;
        let end = self.now() + max_s;
        let at_dens: Vec<(bool, f64)> = (0..self.agents.len())
            .map(|i| {
                let at = !self.agents[i].body.t.person && kingdom::at_friendly_den(self, i);
                let bonus = if at {
                    self.agents[i].skills.den_heal_mult() * kingdom::den_fortify_bonus(self, i)
                } else {
                    1.0
                };
                (at, bonus)
            })
            .collect();
        while self.now() < end && !until(self) {
            self.clock.jump(step);
            let now = self.now();
            for (a, &(at_den, heal_mult)) in self.agents.iter_mut().zip(&at_dens) {
                a.vitals.step_with(
                    step as f64 * self.clock.dt,
                    Gait::Still,
                    at_den,
                    false,
                    VitalsMods { den_heal_mult: heal_mult, ..VitalsMods::default() },
                );
                if at_den {
                    a.mind.nerve = 1.0;
                }
                if !a.present {
                    if a.mind.until.is_none_or(|u| now >= u) {
                        a.present = true;
                        a.mind.act = None;
                        a.mind.until = None;
                    }
                } else {
                    a.mind.until = None;
                }
                a.mind.walker = None;
                a.mind.next_think = 0.0;
            }
            act::restock(self);
        }
        kingdom::prune(self);
        let sun = self.clock.sun();
        let den_spots = self.den_spots.clone();
        for i in 0..self.agents.len() {
            if Some(i) == self.player || !self.agents[i].has_mind || self.agents[i].vitals.health <= 0.0 {
                continue;
            }
            let Some(di) = self.agents[i].den else { continue };
            let active = choose::active_for_agent(sun, &self.agents[i].body.t, self.agents[i].seed);
            if !active {
                if let Some(&dp) = den_spots.get(di) {
                    let z = self.solids.ground(dp);
                    self.agents[i].body.p = dp;
                    self.agents[i].body.z = z;
                    self.agents[i].body.indoor = None;
                    self.agents[i].body.on = None;
                }
                let underground = self.solids.in_burrow(self.agents[i].body.p, self.agents[i].body.z)
                    || self.agents[i].body.z < self.solids.ground(self.agents[i].body.p) - 0.25;
                self.agents[i].sheltered = underground || (kingdom::at_concealed_den(self, i) && (self.agents[i].seed % 100) < 55);
                self.agents[i].mind.react = None;
                self.agents[i].mind.threat = None;
            } else if self.agents[i].sheltered {
                self.agents[i].sheltered = false;
            }
        }
        self.sync_store_doors();
        self.traffic.warm_start(self.now(), self.clock.hour(), self.clock.weekday() >= 5);
        self.agent_index = Some(perceive::AgentIndex::build(&self.agents, 8.0, self.map.meta.half_size, self.map.buildings.len()));
    }

    fn separate_agents(&mut self, i: usize, agent_index: &perceive::AgentIndex) {
        if matches!(self.agents[i].body.mode, body::Mode::Climb { .. } | body::Mode::Fly)
            || !self.agents[i].present
            || self.agents[i].sheltered
        {
            return;
        }
        let me_p = self.agents[i].body.p;
        let me_z = self.agents[i].body.z;
        let me_r = self.agents[i].body.t.radius;
        let me_m = self.agents[i].body.t.mass.max(0.05);
        let me_id = self.agents[i].id;
        let me_in = self.agents[i].body.indoor;
        let me_person = self.agents[i].body.t.person;
        let me_dog = self.agents[i].role == "dog";
        let mut push = [0.0, 0.0];
        agent_index.for_each_within(me_p, me_r + 1.4, me_in, |j| {
            if j == i {
                return;
            }
            let o = &self.agents[j];
            if !o.present
                || o.sheltered
                || o.vitals.health <= 0.0
                || o.body.indoor != me_in
                || matches!(o.body.mode, body::Mode::Climb { .. } | body::Mode::Fly)
            {
                return;
            }
            if (me_z - o.body.z).abs() >= 0.85 {
                return;
            }
            if me_in.is_some_and(|b| self.separate_units(b, &self.agents[i], o)) {
                return;
            }
            let o_person = o.body.t.person;
            if me_person && !o_person {
                return;
            }
            let extra = if me_person != o_person {
                0.14
            } else if me_person && o_person {
                0.28
            } else if me_dog || o.role == "dog" {
                0.36
            } else {
                0.08
            };
            let min_sep = me_r + o.body.t.radius + extra;
            let dx = me_p[0] - o.body.p[0];
            let dy = me_p[1] - o.body.p[1];
            if dx.abs() >= min_sep || dy.abs() >= min_sep {
                return;
            }
            let d = dx.hypot(dy);
            if d >= min_sep {
                return;
            }
            let dir = if d > 1e-4 {
                [dx / d, dy / d]
            } else {
                let ang = ((me_id.wrapping_mul(2654435761) ^ o.id.wrapping_mul(2246822519)) as f64) * 1e-6;
                [ang.cos(), ang.sin()]
            };
            let pen = min_sep - d;
            let o_m = o.body.t.mass.max(0.05);
            let o_blocked = !me_person && !o_person && {
                let oz = o.body.z + o.body.t.height * 0.5;
                let probe = geom::add(o.body.p, geom::mul(dir, -(o.body.t.radius + 0.25)));
                self.solids.clear(o.body.p, oz, probe, oz, me_in) <= 0.0
            };
            let w_me = if !me_person && o_person {
                1.0
            } else if o_blocked {
                1.0
            } else if me_dog && self.player == Some(j) {
                0.95
            } else if self.player == Some(i) && o.role == "dog" {
                0.05
            } else {
                (o_m / (me_m + o_m)).clamp(0.15, 0.95)
            };
            push[0] += dir[0] * pen * w_me;
            push[1] += dir[1] * pen * w_me;
        });
        let mag = geom::len(push);
        if mag > 1e-4 {
            let cap = 0.25;
            let capped = if mag > cap { geom::mul(push, cap / mag) } else { push };
            let z = me_z + self.agents[i].body.t.height * 0.5;
            let probe_to = geom::add(me_p, geom::mul(geom::norm(capped), geom::len(capped) + self.agents[i].body.t.radius + 0.18));
            let final_push = if self.solids.clear(me_p, z, probe_to, z, me_in) <= 0.0 {
                let perp = geom::perp(geom::norm(capped));
                let s = if ((me_id as u64) & 1) == 0 { 1.0 } else { -1.0 };
                let slide_a = geom::mul(perp, s * mag.min(cap));
                let slide_b = geom::mul(perp, -s * mag.min(cap));
                if self.solids.clear(me_p, z, geom::add(me_p, slide_a), z, me_in) > 0.0 {
                    slide_a
                } else if self.solids.clear(me_p, z, geom::add(me_p, slide_b), z, me_in) > 0.0 {
                    slide_b
                } else {
                    [0.0, 0.0]
                }
            } else {
                capped
            };
            body::push_clear(&mut self.agents[i].body, final_push, &self.solids);
        }
    }
}
