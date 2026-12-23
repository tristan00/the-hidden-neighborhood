use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Awareness {
    Unknown,
    Discovered,
    InSight,
}

impl Sim {
    pub fn sight_range_for(&self, viewer: usize) -> f64 {
        let Some(a) = self.agents.get(viewer) else { return 0.0 };
        let base = (a.body.t.acuity * 4.5).clamp(14.0, 48.0);
        let day_lux = crate::senses::daylight(self.clock.sun());
        let lux = self.senses.light_grid(a.body.p, a.body.z + a.body.t.height * 0.65, day_lux, None);
        let eff_lux = (lux * a.body.t.night_gain.max(1.0)).max(0.05);
        let light_k = (eff_lux.log10() + 1.5).clamp(0.45, 1.0);
        (base * light_k).max(10.0)
    }

    pub fn awareness_of_agent(&self, viewer: Option<usize>, target: usize) -> Awareness {
        let Some(t) = self.agents.get(target) else { return Awareness::Unknown };
        if !t.present || t.sheltered || t.vitals.health <= 0.0 {
            return Awareness::Unknown;
        }
        let Some(vi) = viewer else {
            return Awareness::InSight;
        };
        if vi == target {
            return Awareness::InSight;
        }
        let Some(va) = self.agents.get(vi) else { return Awareness::Unknown };
        let d = (t.body.p[0] - va.body.p[0]).hypot(t.body.p[1] - va.body.p[1]);
        if d > self.sight_range_for(vi) {
            return Awareness::Unknown;
        }
        let tz = t.body.z + t.body.t.height * 0.65;
        if self.can_interact_point(vi, t.body.p, tz, t.body.indoor, false) {
            Awareness::InSight
        } else {
            Awareness::Unknown
        }
    }

    pub fn awareness_of_den(&self, viewer: Option<usize>, den_idx: usize) -> Awareness {
        if den_idx >= self.layer.dens.len() {
            return Awareness::Unknown;
        }
        let Some(vi) = viewer else {
            return Awareness::InSight;
        };
        let discovered = self.is_den_discovered(den_idx) || self.player_home_den == Some(den_idx);
        if !discovered {
            return Awareness::Unknown;
        }
        if let (Some(va), Some(spot)) = (self.agents.get(vi), self.den_spot(den_idx)) {
            let d = (spot[0] - va.body.p[0]).hypot(spot[1] - va.body.p[1]);
            let dz = self.layer.dens[den_idx].z + 0.25;
            if d <= self.sight_range_for(vi).min(12.0) && self.can_interact_point(vi, spot, dz, None, false) {
                return Awareness::InSight;
            }
        }
        Awareness::Discovered
    }

    pub fn awareness_of_kingdom(&self, viewer: Option<usize>, kingdom_idx: usize) -> Awareness {
        if kingdom_idx >= self.kingdoms.len() {
            return Awareness::Unknown;
        }
        let Some(vi) = viewer else {
            return Awareness::Discovered;
        };
        if self.agents.get(vi).and_then(|a| a.kingdom) == Some(kingdom_idx) || self.is_kingdom_discovered(kingdom_idx) {
            Awareness::Discovered
        } else {
            Awareness::Unknown
        }
    }

    pub fn awareness_of_party(&self, viewer: Option<usize>, campaign_idx: usize) -> Awareness {
        let Some(c) = self.campaigns.get(campaign_idx) else { return Awareness::Unknown };
        let Some(vi) = viewer else {
            return Awareness::InSight;
        };
        if c.player_joined {
            return Awareness::InSight;
        }
        for &mid in &c.members {
            if let Some(ai) = self.agents.iter().position(|a| a.id == mid) {
                if self.awareness_of_agent(Some(vi), ai) == Awareness::InSight {
                    return Awareness::InSight;
                }
            }
        }
        Awareness::Unknown
    }

    pub fn knows_any_kingdom(&self, viewer: Option<usize>) -> bool {
        (0..self.kingdoms.len()).any(|k| self.awareness_of_kingdom(viewer, k) != Awareness::Unknown)
    }

    pub fn knows_any_den(&self, viewer: Option<usize>) -> bool {
        (0..self.layer.dens.len()).any(|d| self.awareness_of_den(viewer, d) != Awareness::Unknown)
    }

    pub fn now(&self) -> f64 {
        self.clock.secs()
    }

    pub fn note(&mut self, s: String) {
        if self.watch {
            self.journal.push(format!("{} {s}", self.clock.utc()));
        }
    }

    pub fn drain_journal(&mut self) -> std::vec::Drain<'_, String> {
        self.journal.drain(..)
    }

    pub fn push_combat_event(&mut self, ev: CombatEvent) {
        self.combat_events.push(ev);
    }

    pub fn drain_combat_events(&mut self) -> std::vec::Drain<'_, CombatEvent> {
        self.combat_events.drain(..)
    }

    pub fn push_interaction_event(&mut self, ev: InteractionEvent) {
        self.interaction_events.push(ev);
    }

    pub fn drain_interaction_events(&mut self) -> std::vec::Drain<'_, InteractionEvent> {
        self.interaction_events.drain(..)
    }

    pub fn discover_den(&mut self, den_idx: usize) -> bool {
        if den_idx >= self.layer.dens.len() {
            return false;
        }
        let inserted = self.discovered_dens.insert(den_idx);
        if inserted {
            if let Some(p) = self.player {
                let pid = self.agents[p].id;
                let kind = self.layer.dens[den_idx].kind.as_str();
                let article = if matches!(kind.bytes().next().map(|b| b.to_ascii_lowercase()), Some(b'a' | b'e' | b'i' | b'o' | b'u')) { "an" } else { "a" };
                self.push_interaction_event(InteractionEvent {
                    tick: self.clock.tick,
                    kind: InteractionKind::DenDiscovered,
                    actor_id: pid,
                    target_id: None,
                    den_idx: Some(den_idx),
                    kingdom: None,
                    trust_before: 0.0,
                    trust_after: 0.0,
                    posture: String::new(),
                    cue: String::new(),
                    subtitle: format!("You spot {article} {kind}."),
                });
            }
        }
        inserted
    }

    pub fn discover_kingdom(&mut self, kingdom_idx: usize) -> bool {
        if kingdom_idx >= self.kingdoms.len() {
            return false;
        }
        self.discovered_kingdoms.insert(kingdom_idx)
    }

    pub fn is_den_discovered(&self, den_idx: usize) -> bool {
        self.discovered_dens.contains(&den_idx)
    }

    pub fn is_kingdom_discovered(&self, kingdom_idx: usize) -> bool {
        self.discovered_kingdoms.contains(&kingdom_idx)
    }

    pub fn mark_quest_offered(&mut self, giver_id: u32) {
        if let Err(idx) = self.offered_quests.binary_search(&giver_id) {
            self.offered_quests.insert(idx, giver_id);
        }
    }

    pub fn has_offered_quest(&self, giver_id: u32) -> bool {
        self.offered_quests.binary_search(&giver_id).is_ok()
    }

    pub fn clear_offered_quest(&mut self, giver_id: u32) {
        self.offered_quests.retain(|&id| id != giver_id);
    }

    pub fn can_interact_point(&self, i: usize, target_p: Pt, target_z: f64, target_indoor: Option<usize>, require_access: bool) -> bool {
        let Some(a) = self.agents.get(i) else { return false };
        let b = &a.body;
        let za = b.z + b.t.height * 0.65;
        match (b.indoor, target_indoor) {
            (Some(b1), Some(b2)) => b1 == b2 && (b.z - target_z).abs() <= 2.4 && self.indoor_clear(b1, b.z, b.p, target_p),
            (None, None) => self.solids.opaque_clear(b.p, za, target_p, target_z),
            (None, Some(bk)) => self
                .solids
                .opening_allows_line(bk, b.p, za, target_p, target_z, &b.t, require_access)
                .is_some_and(|ep| (b.z - target_z).abs() <= 2.6 && self.indoor_clear(bk, target_z, ep, target_p)),
            (Some(bk), None) => self
                .solids
                .opening_allows_line(bk, target_p, target_z, b.p, za, &b.t, require_access)
                .is_some_and(|ep| (b.z - target_z).abs() <= 2.6 && self.indoor_clear(bk, b.z, ep, b.p)),
        }
    }

    pub fn can_interact_agent(&self, i: usize, j: usize, require_access: bool) -> bool {
        self.can_reach_agent(i, j, require_access, 1.8)
    }

    pub fn can_reach_agent(&self, i: usize, j: usize, require_access: bool, up_m: f64) -> bool {
        let Some(a) = self.agents.get(i) else { return false };
        let Some(o) = self.agents.get(j) else { return false };
        if !o.present || o.sheltered || o.vitals.health <= 0.0 {
            return false;
        }
        if a.body.indoor.is_none() && o.body.indoor.is_none() {
            let a_burrow = self.solids.in_burrow(a.body.p, a.body.z);
            let o_burrow = self.solids.in_burrow(o.body.p, o.body.z);
            if a_burrow != o_burrow || o.body.z - a.body.z < -1.8 || o.body.z - a.body.z > up_m {
                return false;
            }
            if !a_burrow && o.body.z < self.solids.ground(o.body.p) - 0.25 {
                return false;
            }
        }
        self.can_interact_point(i, o.body.p, o.body.z + o.body.t.height * 0.6, o.body.indoor, require_access)
    }

    pub fn gaze_score(&self, i: usize, target_p: Pt, target_z: f64, gaze_dir: Option<[f64; 3]>) -> Option<f64> {
        let a = self.agents.get(i)?;
        let dist_2d = geom::dist(a.body.p, target_p);
        let Some(g) = gaze_dir else {
            return Some(dist_2d);
        };
        let gl = (g[0] * g[0] + g[1] * g[1] + g[2] * g[2]).sqrt();
        if gl <= 1e-6 {
            return Some(dist_2d);
        }
        let gh = [g[0] / gl, g[1] / gl, g[2] / gl];
        let eye_z = a.body.z + a.body.t.height * 0.65;
        let d = [target_p[0] - a.body.p[0], target_p[1] - a.body.p[1], target_z - eye_z];
        let dl = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        let dot = if dl > 1e-6 {
            ((d[0] * gh[0] + d[1] * gh[1] + d[2] * gh[2]) / dl).clamp(-1.0, 1.0)
        } else {
            1.0
        };
        let cos_55 = 55.0_f64.to_radians().cos();
        let cos_35 = 35.0_f64.to_radians().cos();
        let ok = if dist_2d <= 0.65 {
            dot >= 0.0
        } else if dist_2d <= 1.2 {
            dot >= cos_55
        } else {
            dot >= cos_35
        };
        if !ok {
            return None;
        }
        Some(dot.acos() * 2.5 + dist_2d)
    }

    pub fn visible_den_near_gaze(&self, i: usize, max_dist: f64, gaze_dir: Option<[f64; 3]>) -> Option<usize> {
        let a = self.agents.get(i)?;
        if a.body.t.person {
            return None;
        }
        let p = a.body.p;
        let eye_z = a.body.z + a.body.t.height * 0.65;
        let gh = match gaze_dir {
            Some(g) => {
                let gl = (g[0] * g[0] + g[1] * g[1] + g[2] * g[2]).sqrt();
                if gl > 1e-6 {
                    [g[0] / gl, g[1] / gl, g[2] / gl]
                } else {
                    [a.body.yaw.cos(), a.body.yaw.sin(), 0.0]
                }
            }
            None => [a.body.yaw.cos(), a.body.yaw.sin(), 0.0],
        };
        let cos_30 = 30.0_f64.to_radians().cos();
        let max2 = max_dist * max_dist;
        (0..self.layer.dens.len())
            .filter_map(|di| {
                let spot = self.den_spot(di)?;
                let dx = spot[0] - p[0];
                let dy = spot[1] - p[1];
                let d2 = dx * dx + dy * dy;
                if d2 > max2 {
                    return None;
                }
                let dist = d2.sqrt();
                let gz = self.solids.ground(spot);
                let den_z = self.layer.dens[di].z;
                let elevated = den_z.is_finite() && den_z > gz + 1.0;
                let sz = if elevated { den_z } else { gz + 0.35 };
                let dz = sz - eye_z;
                let dl = (d2 + dz * dz).sqrt();
                let dot = if dl > 1e-6 {
                    ((dx * gh[0] + dy * gh[1] + dz * gh[2]) / dl).clamp(-1.0, 1.0)
                } else {
                    1.0
                };
                let in_cone = dot >= cos_30 || (!elevated && dist <= 1.4 && dot >= 0.0);
                if !in_cone {
                    return None;
                }
                if !self.can_interact_point(i, spot, sz, None, true) {
                    return None;
                }
                let score = if gaze_dir.is_some() { dot.acos() * 2.5 + dist } else { dist };
                Some((di, score))
            })
            .min_by(|x, y| x.1.total_cmp(&y.1).then(x.0.cmp(&y.0)))
            .map(|(di, _)| di)
    }

    pub fn visible_den_near(&self, i: usize, max_dist: f64) -> Option<usize> {
        self.visible_den_near_gaze(i, max_dist, None)
    }

    pub fn sync_store_doors(&mut self) {
        self.last_store_sync_min = (self.clock.secs() / 60.0).floor() as i64;
        let weekday = self.clock.weekday();
        let hour = self.clock.hour();
        for st in &self.open_stores {
            self.solids.set_store_open(st.building, st.is_open(weekday, hour));
        }
    }

    pub(crate) fn interior_level(&self, building: usize, z: f64) -> Option<&map::layers::Level> {
        let ii = (*self.building_interior.get(building)?)?;
        let levels = &self.map.interiors[ii].levels;
        let b_base = self.solids.building(building).map_or(0.0, |idx| self.solids.list[idx].base);
        let rel = z - b_base;
        levels
            .iter()
            .filter(|l| l.z <= rel + 0.5)
            .max_by(|p, q| p.z.total_cmp(&q.z))
            .or_else(|| levels.iter().min_by(|p, q| (p.z - rel).abs().total_cmp(&(q.z - rel).abs())))
    }

    pub(crate) fn indoor_clear(&self, building: usize, z: f64, a: Pt, b: Pt) -> bool {
        let Some(level) = self.interior_level(building, z) else { return true };
        crate::senses::indoor_clear(level, a, b)
    }

    pub fn lights(&self) -> Vec<Light> {
        let mut v = vec![];
        if !self.clock.dark() {
            return v;
        }
        let now = self.now();
        let mut awake = vec![false; self.layer.homes.len()];
        for a in &self.agents {
            if let Some(h) = a.home {
                if a.present && a.body.indoor.is_some() && a.mind.activity().is_none_or(|x| x.pose != "sleep") {
                    if let Some(slot) = awake.get_mut(h) {
                        *slot = true;
                    }
                }
            }
        }
        let l = &crate::senses::def().light;
        for (h, home) in self.layer.homes.iter().enumerate() {
            if awake[h] {
                if let Some(wins) = self.building_windows.get(home.building) {
                    v.extend(wins.iter().map(|&(p, z)| Light::Window { p, z }));
                }
            }
            if self.homes[h].light.is_some_and(|t| t > now) {
                v.push(Light::Point { p: home.door, z: self.solids.ground(home.door) + l.motion_height_m, cd: l.motion_cd });
            }
        }
        v
    }

    pub(super) fn extra_lights_key(&self, now: f64) -> Vec<u64> {
        let nh = self.layer.homes.len();
        let mut bits = vec![0u64; (nh * 2).div_ceil(64)];
        for a in &self.agents {
            if let Some(h) = a.home {
                if h < nh && a.present && a.body.indoor.is_some() && a.mind.activity().is_none_or(|x| x.pose != "sleep") {
                    bits[h >> 6] |= 1u64 << (h & 63);
                }
            }
        }
        for &h in &self.motion_light_homes {
            if h < nh && self.homes[h].light.is_some_and(|t| t > now) {
                let b = nh + h;
                bits[b >> 6] |= 1u64 << (b & 63);
            }
        }
        bits
    }


    pub fn views(&self) -> Vec<View> {
        let now = self.now();
        self.agents
            .iter()
            .filter(|a| a.present && !a.sheltered)
            .map(|a| {
                let b = &a.body;
                let (pose, prop) = a.pose(now);
                View {
                    id: a.id,
                    kind: b.t.kind.clone(),
                    role: a.role.clone(),
                    name: a.name.clone(),
                    seed: a.seed,
                    age_years: b.t.age,
                    height_m: b.t.height,
                    mass_kg: b.t.mass,
                    p: [b.p[0], b.p[1], b.z],
                    yaw: b.yaw,
                    speed: b.speed,
                    gait: b.gait.name().into(),
                    mode: b.mode.name().into(),
                    pose: pose.into(),
                    prop: prop.into(),
                    indoor: b.indoor,
                    stage: b.t.stage().into(),
                    condition: b.t.condition,
                    activity: a.mind.activity().map_or_else(String::new, |x| x.name.clone()),
                    react: a.mind.react.as_ref().map(|r| (r.does.clone(), r.at)),
                    threat: a.mind.threat,
                }
            })
            .collect()
    }


    pub fn by_name(&self, name: &str) -> Option<usize> {
        self.agents.iter().position(|a| a.name == name)
    }

    pub fn activity_named(&self, i: usize) -> &str {
        self.agents[i].mind.activity().map_or("", |a| a.name.as_str())
    }

    #[inline]
    pub fn kingdom_den(&self, k: usize) -> Option<Pt> {
        self.kingdom_dens.get(k).copied().flatten()
    }

    #[inline]
    pub fn den_spot(&self, d: usize) -> Option<Pt> {
        self.den_spots.get(d).copied().or_else(|| self.layer.dens.get(d).map(|dn| dn.p))
    }

    #[inline]
    pub fn food_things(&self) -> &[usize] {
        &self.food_things
    }

    #[inline]
    pub fn thing_def(&self, i: usize) -> &'static act::ThingDef {
        self.thing_defs[i]
    }
}
