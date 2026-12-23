use super::{def, names, Reaction, Target};
use crate::body::Gait;
use crate::geom::{self, Pt};
use crate::kingdom;
use crate::mind::traits::PERSON;
use crate::replay::rng::Rng;
use crate::senses::{self, LightGrid, Seen};
use crate::world::{Agent, CombatEvent, CombatEventKind, Noise, NoiseKind, Sim};
use std::collections::{BTreeMap, VecDeque};

pub struct AgentIndex {
    origin: f64,
    inv_cell: f64,
    side: usize,
    indoor: Vec<Vec<usize>>,
    indoor_wild: Vec<u16>,
    outdoor: Vec<Vec<usize>>,
    outdoor_all: Vec<usize>,
}

impl AgentIndex {
    pub fn build(agents: &[Agent], cell: f64, half_size: f64, n_buildings: usize) -> AgentIndex {
        let cell = cell.max(1.0);
        let inv_cell = 1.0 / cell;
        let hs = half_size.max(cell);
        let side = ((2.0 * hs) * inv_cell).ceil().max(1.0) as usize;
        let mut idx = AgentIndex {
            origin: -hs,
            inv_cell,
            side,
            indoor: vec![Vec::new(); n_buildings],
            indoor_wild: vec![0; n_buildings],
            outdoor: vec![Vec::new(); side * side],
            outdoor_all: Vec::with_capacity(agents.len()),
        };
        for (i, a) in agents.iter().enumerate() {
            if !a.present || a.sheltered {
                continue;
            }
            let wild = a.role.is_empty() && !a.body.t.person;
            idx.insert(i, a.body.p, a.body.indoor, wild);
        }
        idx
    }

    #[inline]
    fn cell(&self, p: Pt) -> usize {
        let cx = ((p[0] - self.origin) * self.inv_cell).floor() as isize;
        let cy = ((p[1] - self.origin) * self.inv_cell).floor() as isize;
        let cx = cx.clamp(0, self.side as isize - 1) as usize;
        let cy = cy.clamp(0, self.side as isize - 1) as usize;
        cy * self.side + cx
    }

    fn insert(&mut self, i: usize, p: Pt, indoor: Option<usize>, wild: bool) {
        match indoor {
            Some(b) => {
                if b >= self.indoor.len() {
                    self.indoor.resize_with(b + 1, Vec::new);
                    self.indoor_wild.resize(b + 1, 0);
                }
                self.indoor[b].push(i);
                if wild {
                    self.indoor_wild[b] = self.indoor_wild[b].saturating_add(1);
                }
            }
            None => {
                let c = self.cell(p);
                self.outdoor[c].push(i);
                self.outdoor_all.push(i);
            }
        }
    }

    fn remove(&mut self, i: usize, p: Pt, indoor: Option<usize>, wild: bool) {
        match indoor {
            Some(b) => {
                if let Some(v) = self.indoor.get_mut(b) {
                    if let Some(pos) = v.iter().position(|&x| x == i) {
                        v.swap_remove(pos);
                        if wild {
                            self.indoor_wild[b] = self.indoor_wild[b].saturating_sub(1);
                        }
                    }
                }
            }
            None => {
                let c = self.cell(p);
                if let Some(pos) = self.outdoor[c].iter().position(|&x| x == i) {
                    self.outdoor[c].swap_remove(pos);
                }
                if let Some(pos) = self.outdoor_all.iter().position(|&x| x == i) {
                    self.outdoor_all.swap_remove(pos);
                }
            }
        }
    }

    pub fn sync(&mut self, i: usize, was_visible: bool, was_p: Pt, was_indoor: Option<usize>, a: &Agent) {
        let visible = a.present && !a.sheltered;
        let same_bucket = was_visible == visible
            && was_indoor == a.body.indoor
            && (was_indoor.is_some() || !visible || self.cell(was_p) == self.cell(a.body.p));
        if same_bucket {
            return;
        }
        let wild = a.role.is_empty() && !a.body.t.person;
        if was_visible {
            self.remove(i, was_p, was_indoor, wild);
        }
        if visible {
            self.insert(i, a.body.p, a.body.indoor, wild);
        }
    }

    #[inline]
    pub(crate) fn has_outdoor(&self) -> bool {
        !self.outdoor_all.is_empty()
    }

    #[inline]
    pub(crate) fn indoor_has_wild(&self, b: usize) -> bool {
        self.indoor_wild.get(b).copied().unwrap_or(0) > 0
    }

    #[inline]
    pub(crate) fn for_each_within(&self, p: Pt, r: f64, indoor: Option<usize>, mut f: impl FnMut(usize)) {
        match indoor {
            Some(b) => {
                if let Some(list) = self.indoor.get(b) {
                    for &j in list {
                        f(j);
                    }
                }
            }
            None => {
                let max_i = self.side as isize - 1;
                let x0 = (((p[0] - r) - self.origin) * self.inv_cell).floor() as isize;
                let y0 = (((p[1] - r) - self.origin) * self.inv_cell).floor() as isize;
                let x1 = (((p[0] + r) - self.origin) * self.inv_cell).floor() as isize;
                let y1 = (((p[1] + r) - self.origin) * self.inv_cell).floor() as isize;
                let x0 = x0.clamp(0, max_i) as usize;
                let y0 = y0.clamp(0, max_i) as usize;
                let x1 = x1.clamp(0, max_i) as usize;
                let y1 = y1.clamp(0, max_i) as usize;
                if (x1 - x0 + 1) * (y1 - y0 + 1) <= 169 {
                    for cy in y0..=y1 {
                        let row = cy * self.side;
                        for cx in x0..=x1 {
                            for &j in &self.outdoor[row + cx] {
                                f(j);
                            }
                        }
                    }
                } else {
                    for &j in &self.outdoor_all {
                        f(j);
                    }
                }
            }
        }
    }
}

pub struct NoiseIndex {
    origin: f64,
    inv_cell: f64,
    side: usize,
    quiet: Vec<VecDeque<u64>>,
    indoor: Vec<VecDeque<u64>>,
    loud: VecDeque<u64>,
    tags: VecDeque<u32>,
    indexed_start: u64,
    indexed_end: u64,
}

impl NoiseIndex {
    pub fn new(half_size: f64, n_buildings: usize) -> NoiseIndex {
        let cell = 24.0;
        let inv_cell = 1.0 / cell;
        let hs = half_size.max(cell);
        let side = ((2.0 * hs) * inv_cell).ceil().max(1.0) as usize;
        NoiseIndex {
            origin: -hs,
            inv_cell,
            side,
            quiet: vec![VecDeque::new(); side * side],
            indoor: vec![VecDeque::new(); n_buildings],
            loud: VecDeque::new(),
            tags: VecDeque::new(),
            indexed_start: 0,
            indexed_end: 0,
        }
    }

    #[inline]
    fn cell_xy(&self, p: Pt) -> (usize, usize) {
        let max_i = self.side as isize - 1;
        let cx = (((p[0] - self.origin) * self.inv_cell).floor() as isize).clamp(0, max_i) as usize;
        let cy = (((p[1] - self.origin) * self.inv_cell).floor() as isize).clamp(0, max_i) as usize;
        (cx, cy)
    }

    pub fn sync(&mut self, noises: &VecDeque<Noise>, noise_base: u64) {
        let n_quiet = self.quiet.len();
        while self.indexed_start < noise_base {
            if let Some(tag) = self.tags.pop_front() {
                let t = tag as usize;
                if t == 0 {
                    self.loud.pop_front();
                } else if t <= n_quiet {
                    self.quiet[t - 1].pop_front();
                } else {
                    let b = t - 1 - n_quiet;
                    if let Some(q) = self.indoor.get_mut(b) {
                        q.pop_front();
                    }
                }
            }
            self.indexed_start += 1;
        }
        let end = noise_base + noises.len() as u64;
        if self.indexed_end < self.indexed_start {
            self.indexed_end = self.indexed_start;
        }
        for seq in self.indexed_end..end {
            let n = &noises[(seq - noise_base) as usize];
            let tag = if let Some(b) = n.indoor {
                if n.db <= 60.0 {
                    if b >= self.indoor.len() {
                        self.indoor.resize_with(b + 1, VecDeque::new);
                    }
                    self.indoor[b].push_back(seq);
                    (1 + n_quiet + b) as u32
                } else {
                    self.loud.push_back(seq);
                    0
                }
            } else if n.db <= 57.0 {
                let (cx, cy) = self.cell_xy(n.p);
                let c = cy * self.side + cx;
                self.quiet[c].push_back(seq);
                (1 + c) as u32
            } else {
                self.loud.push_back(seq);
                0
            };
            self.tags.push_back(tag);
        }
        self.indexed_end = end;
    }

    #[inline]
    pub fn for_each_near(&self, p: Pt, indoor: Option<usize>, person: bool, hear_thresh: f64, noise_base: u64, mut f: impl FnMut(usize)) {
        for &seq in &self.loud {
            f((seq - noise_base) as usize);
        }
        match indoor {
            Some(b) => {
                if let Some(q) = self.indoor.get(b) {
                    for &seq in q {
                        f((seq - noise_base) as usize);
                    }
                }
                if !person && hear_thresh < 57.0 {
                    self.for_each_quiet(p, noise_base, &mut f);
                }
            }
            None => {
                if hear_thresh < 57.0 {
                    self.for_each_quiet(p, noise_base, &mut f);
                }
            }
        }
    }

    #[inline]
    fn for_each_quiet(&self, p: Pt, noise_base: u64, f: &mut impl FnMut(usize)) {
        let (cx, cy) = self.cell_xy(p);
        let x0 = cx.saturating_sub(1);
        let y0 = cy.saturating_sub(1);
        let x1 = (cx + 1).min(self.side - 1);
        let y1 = (cy + 1).min(self.side - 1);
        for yy in y0..=y1 {
            let row = yy * self.side;
            for xx in x0..=x1 {
                for &seq in &self.quiet[row + xx] {
                    f((seq - noise_base) as usize);
                }
            }
        }
    }
}

pub fn think(sim: &mut Sim, i: usize, extra: Option<&LightGrid>, idx: &AgentIndex, noise_idx: &NoiseIndex, target_lux: &mut [f64]) {
    let sd = &senses::def().sight;
    let kd = kingdom::def();
    let now = sim.now();
    let dark = sim.clock.dark();
    let day_lux = senses::daylight(sim.clock.sun());
    let mut aware = std::mem::take(&mut sim.agents[i].mind.aware);
    let me = &sim.agents[i];
    let (eye, eye_z, yaw, indoor, my_kingdom) = (me.body.p, me.body.z + me.body.eye(), me.body.yaw, me.body.indoor, me.kingdom);
    let wild = me.role.is_empty() && me.body.t.kind != PERSON;
    if indoor.is_some() && !wild && kingdom::is_asleep(sim, i) {
        return;
    }
    let asleep = wild && kingdom::is_asleep(sim, i);
    let mut rally = me.mind.rally.filter(|(_, u)| now < *u);
    let mut rallied = false;
    let indoor_m2 = sd.indoor_m * sd.indoor_m;
    let wake_m2 = def().threat.corner_m * def().threat.corner_m;
    let smell_base = if wild && !asleep && me.body.t.smell > 0.0 { me.body.t.smell * kd.animal_smell_scale } else { 0.0 };
    let nose_m = if me.role == "dog" && me.body.t.smell > 0.0 { DOG_NOSE_M } else { 0.0 };
    let role_reach = if me.body.t.person {
        28.0_f64.min(sd.reach_m)
    } else if !wild {
        32.0_f64.min(sd.reach_m)
    } else {
        smell_base.max(36.0).min(sd.reach_m)
    };
    let reach2 = role_reach * role_reach;
    let query_r = if asleep { def().threat.corner_m } else { role_reach };
    let fwd = [yaw.cos(), yaw.sin()];
    let cos_field = me.body.t.field.cos();
    let cos_field2 = cos_field * cos_field;
    let who_log_gain = me.body.t.night_gain.log10();
    let acuity_const = me.body.t.acuity * (180.0 / std::f64::consts::PI) / sd.detect_cycles;
    let smell2 = smell_base * smell_base * kd.scent_size[1] * kd.scent_size[1];
    let mut detected: Vec<(u32, f64)> = Vec::new();
    let skip_indoor_scan = indoor.is_some_and(|b| me.body.t.person && !idx.indoor_has_wild(b));
    let me_under = indoor.is_none() && (sim.solids.in_burrow(eye, me.body.z) || sim.solids.in_drain(eye, me.body.z));
    if !skip_indoor_scan {
    idx.for_each_within(eye, query_r, indoor, |j| {
        if j == i {
            return;
        }
        let o = &sim.agents[j];
        if indoor.is_some_and(|b| (me.body.t.person && (o.body.t.person || !o.role.is_empty())) || sim.separate_units(b, me, o)) {
            return;
        }
        let dx_o = o.body.p[0] - eye[0];
        let dy_o = o.body.p[1] - eye[1];
        let d2 = dx_o * dx_o + dy_o * dy_o;
        if asleep && d2 > wake_m2 {
            return;
        }
        if d2 > reach2 {
            return;
        }
        if me.body.t.person && o.body.t.person && d2 > 36.0 {
            return;
        }
        let dot = dx_o * fwd[0] + dy_o * fwd[1];
        let in_fov = if cos_field >= 0.0 {
            dot >= 0.0 && dot * dot >= d2 * cos_field2
        } else {
            dot >= 0.0 || dot * dot <= d2 * cos_field2
        };
        let at_nose = !o.body.t.person && d2 <= nose_m * nose_m;
        if !in_fov && !at_nose && (smell_base <= 0.0 || d2 > smell2) {
            return;
        }
        if indoor.is_none() && o.body.indoor.is_none() {
            let o_under = sim.solids.in_burrow(o.body.p, o.body.z) || sim.solids.in_drain(o.body.p, o.body.z);
            if me_under != o_under {
                return;
            }
        }
        if let Some(b) = indoor {
            if d2 > indoor_m2 || !sim.indoor_clear(b, eye_z, eye, o.body.p) {
                return;
            }
        }
        let (sight_gain, mid_clear) = if in_fov {
            let log_lux = if target_lux[j].is_nan() {
                let mut l = sim.senses.light_grid(o.body.p, o.body.z, day_lux, extra);
                if dark && o.body.indoor.is_none() {
                    l += sim.traffic.headlight_lux(o.body.p);
                }
                let ll = l.max(f64::MIN_POSITIVE).log10();
                target_lux[j] = ll;
                ll
            } else {
                target_lux[j]
            };
            let eff_h = o.body.collider_height();
            let t_size = eff_h.min(o.body.t.length);
            let rel = crate::mind::traits::interp(&sd.acuity_by_lux, log_lux + who_log_gain);
            let max_d = t_size * sim.senses.gait_motion_of(o.body.gait) * acuity_const * rel;
            if d2 >= max_d * max_d && d2 > me.body.t.radius * me.body.t.radius {
                (0.0, None)
            } else {
                let off = if d2 > 1e-12 { (dot / d2.sqrt()).clamp(-1.0, 1.0).acos() } else { 0.0 };
                let s = Seen { p: o.body.p, z: o.body.z, height: eff_h, size: t_size, gait: o.body.gait, indoor: o.body.indoor };
                let (st, mc) = sim.senses.sight_with_clear_log(&sim.solids, eye, eye_z, off, d2, &me.body.t, who_log_gain, &s, log_lux);
                let stealth_mult = if o.body.gait == crate::body::Gait::Sneak {
                    o.skills.stealth_detect_mult()
                } else {
                    0.5 + 0.5 * o.skills.stealth_detect_mult()
                };
                (st * sd.rate * stealth_mult, mc)
            }
        } else {
            (0.0, None)
        };
        let mut scent_gain = 0.0;
        if smell_base > 0.0 {
            let stealth_scent = if o.body.gait == crate::body::Gait::Sneak {
                0.6 * o.skills.stealth_detect_mult().max(0.55)
            } else {
                1.0
            };
            let reach = smell_base * stealth_scent * (o.body.t.mass / kd.scent_ref_kg).sqrt().clamp(kd.scent_size[0], kd.scent_size[1]);
            if d2 <= reach * reach {
                let clear = match mid_clear {
                    Some(mc) if indoor.is_none() => mc,
                    _ => sim.solids.clear(eye, eye_z, o.body.p, o.body.z + o.body.t.height * 0.5, indoor),
                };
                if clear > 0.0 {
                    scent_gain = (1.0 - d2.sqrt() / reach).clamp(0.0, 1.0) * kd.animal_smell_rate;
                }
            }
        }
        if at_nose && sim.solids.clear(eye, eye_z, o.body.p, o.body.z + o.body.t.height * 0.5, indoor) > 0.0 {
            scent_gain = scent_gain.max(DOG_NOSE_RATE);
        }
        let gain = sight_gain.max(scent_gain);
        if gain > 0.0 {
            detected.push((o.id, gain));
        }
    });
    }
    for (&id, val) in &mut aware {
        if detected.iter().any(|&(sid, _)| sid == id) {
            continue;
        }
        let j = id as usize;
        if j != i && sim.agents.get(j).is_some_and(|o| o.present && o.body.indoor == indoor) {
            *val = (*val - sd.forget * sd.think_s).max(0.0);
        }
    }
    let cap = sd.aware_max;
    let raise = |aware: &mut BTreeMap<u32, f64>, id: u32, by: f64| {
        let e = aware.entry(id).or_insert(0.0);
        *e = (*e + by).min(cap.max(*e));
    };
    for &(id, gain) in &detected {
        raise(&mut aware, id, gain * sd.think_s);
    }
    let snd = &senses::def().sound;
    let ambient = if indoor.is_some() {
        snd.ambient_indoor
    } else if dark {
        snd.ambient_night
    } else {
        snd.ambient_day
    };
    let hear_thresh = ambient + me.body.t.hearing_db;
    let rally_m2 = kd.rally_m * kd.rally_m;
    let mut dog_echo: Option<u32> = None;
    let mut hear_alert: Option<(u32, &'static str, f64)> = None;
    let mut investigate: Option<(Pt, Option<usize>, f64)> = me.mind.investigate.filter(|(_, _, u)| now < *u);
    let person_awake_indoor = me.body.t.person && indoor.is_some() && !kingdom::is_asleep(sim, i);
    if !sim.noises.is_empty() {
        let thresh_same = (hear_thresh * 0.1 * std::f64::consts::LN_10).exp();
        let thresh_facade = ((hear_thresh + snd.facade_db) * 0.1 * std::f64::consts::LN_10).exp();
        noise_idx.for_each_near(eye, indoor, me.body.t.person, hear_thresh, sim.noise_base, |ni| {
            let n = &sim.noises[ni];
            if n.by == me.id {
                return;
            }
            if n.indoor == indoor && indoor.is_some_and(|b| sim.agents.get(n.by as usize).is_some_and(|o| sim.separate_units(b, me, o))) {
                return;
            }
            let thresh = if n.indoor != indoor { thresh_facade } else { thresh_same };
            if n.power <= thresh {
                return;
            }
            let dx = n.p[0] - eye[0];
            let dy = n.p[1] - eye[1];
            let d2 = dx * dx + dy * dy;
            if n.power > d2.max(1.0) * thresh {
                raise(&mut aware, n.by, def().threat.heard);
                if person_awake_indoor && investigate.is_none() {
                    let caller = sim.agents.get(n.by as usize);
                    let same_home = caller.is_some_and(|o| me.home.is_some() && o.home == me.home);
                    let from_human = n.cue == "chatter" || caller.is_some_and(|o| o.body.t.person);
                    if !same_home && !from_human {
                        let loud_in = n.indoor == indoor && n.db >= 55.0;
                        let ground_z = sim.map.terrain.as_ref().map_or(0.0, |t| t.at(me.body.p));
                        let ground_floor = me.body.z - ground_z < 2.2;
                        let small_home = indoor.is_some_and(|b| {
                            sim.map.buildings.get(b).is_some_and(|bl| bl.levels <= 2.0 && bl.units.unwrap_or(1) <= 2)
                        });
                        let curious = Rng::new(me.seed ^ 0x51C0_3A11).f() < 0.25;
                        let loud_out = ground_floor
                            && n.indoor.is_none()
                            && d2 <= 10.0 * 10.0
                            && ((small_home && n.db >= 78.0) || (curious && n.db >= 70.0));
                        if loud_in || loud_out {
                            investigate = Some((n.p, n.indoor, now + 25.0));
                        }
                    }
                }
                if me.role == "dog" && !asleep && indoor.is_none() && n.cue == "bark" && now >= me.next_call && d2 <= 55.0 * 55.0 && dog_echo.is_none() {
                    dog_echo = Some(n.by);
                }
                if me.role == "dog" && !asleep && n.indoor == indoor && n.kind == NoiseKind::Alarm && d2 <= 28.0 * 28.0 {
                    if let Some(tid) = n.threat.filter(|&tid| tid != me.id) {
                        let valid_target = sim.agents.get(tid as usize).is_some_and(|o| {
                            !o.body.t.person
                                && (o.role.is_empty()
                                    || ((o.role == "cat" || o.role == "dog") && (me.home.is_none() || o.home != me.home)))
                        });
                        if valid_target {
                            let e = aware.entry(tid).or_insert(0.0);
                            *e = e.max(kd.alarm_aware);
                        }
                    }
                }
                if me.body.t.person && !asleep && n.indoor == indoor && matches!(n.cue, "spray" | "yelp" | "bark" | "shout") && d2 <= 18.0 * 18.0 {
                    let act = if (n.cue == "spray" && d2 <= 16.0 * 16.0)
                        || (n.cue == "yelp" && d2 <= 12.0 * 12.0)
                        || (n.cue == "bark" && d2 <= 10.0 * 10.0)
                    {
                        "recoil"
                    } else {
                        "look"
                    };
                    let source = if n.cue == "yelp" { n.threat.unwrap_or(n.by) } else { n.by };
                    if source != me.id && hear_alert.as_ref().is_none_or(|(_, prev, pd2)| (*prev != "recoil" && act == "recoil") || d2 < *pd2) {
                        hear_alert = Some((source, act, d2));
                    }
                }
                if wild && !asleep && n.kind == NoiseKind::Alarm {
                    if my_kingdom.is_some() && n.kingdom == my_kingdom {
                        if let Some(tid) = n.threat.filter(|&tid| tid != me.id) {
                            let e = aware.entry(tid).or_insert(0.0);
                            *e = e.max(kd.alarm_aware);
                        }
                    } else if d2 <= 18.0 * 18.0 {
                        let alert_id = if n.cue == "bark" { Some(n.by) } else { n.threat };
                        if let Some(tid) = alert_id.filter(|&tid| tid != me.id) {
                            let bump = if me.body.t.mass <= 2.0 && d2 <= 14.0 * 14.0 { kd.alarm_aware } else { 0.65 };
                            let e = aware.entry(tid).or_insert(0.0);
                            *e = e.max(bump);
                        }
                    }
                }
                if wild && my_kingdom.is_some() && n.kingdom == my_kingdom {
                    if let NoiseKind::Call = n.kind {
                        if !asleep && me.mind.threat.is_none() && now >= me.mind.hide_until {
                            let caller_ruler = sim.agents.get(n.by as usize).is_some_and(|c| c.rank == kingdom::Rank::Ruler);
                            let mult = if caller_ruler { kd.ruler_rally_mult } else { 1.0 };
                            if d2 <= rally_m2 * mult * mult {
                                if rally.is_none() {
                                    rallied = true;
                                }
                                rally = Some((n.p, now + kd.rally_s * mult));
                                if let Some(tid) = n.threat.filter(|&tid| tid != me.id) {
                                    let e = aware.entry(tid).or_insert(0.0);
                                    *e = e.max(kd.alarm_aware);
                                }
                            }
                        }
                    }
                }
            }
        });
    }
    if let Some(h) = me.home.filter(|_| me.body.t.person) {
        for id in &sim.homes[h].seen {
            raise(&mut aware, *id, def().threat.camera);
        }
    }
    if let Some(caller_id) = dog_echo {
        let db = snd.vocal.get("dog").copied().unwrap_or(85.0);
        let a = &sim.agents[i];
        sim.noises.push_back(Noise::new(a.body.p, a.body.indoor, db, now, a.id, NoiseKind::Action, None, Some(caller_id), "bark"));
        sim.agents[i].next_call = now + 35.0;
    }
    if let Some((src_id, act, _)) = hear_alert {
        if sim.agents[i].mind.react.as_ref().is_none_or(|r| now >= r.until || (act == "recoil" && r.does != "recoil")) {
            let cur = aware.get(&src_id).copied().unwrap_or(0.0);
            if cur < 1.0 {
                aware.insert(src_id, 1.0);
            }
            sim.agents[i].mind.react = Some(Reaction { does: act.into(), at: src_id, until: now + if act == "recoil" { super::RECOIL_S } else { 3.5 } });
            if act == "recoil" {
                shout_at(sim, i, src_id, now);
            }
        }
    }
    aware.retain(|_, v| *v > 0.0);
    sim.agents[i].mind.aware = aware;
    sim.agents[i].mind.rally = rally;
    sim.agents[i].mind.investigate = investigate;
    if rallied {
        if let Some(k) = my_kingdom.filter(|&k| k < sim.kingdoms.len()) {
            sim.kingdoms[k].rallies += 1;
        }
    }
    if let Some(h) = sim.agents[i].home.filter(|_| sim.agents[i].body.t.person) {
        sim.homes[h].seen.clear();
    }
    if wild || sim.agents[i].role == "cat" {
        fear(sim, i, now, idx);
    }
    if wild {
        if !asleep && sim.agents[i].mind.threat.is_none() && now >= sim.agents[i].mind.hide_until && !sim.agents[i].mind.react.as_ref().is_some_and(|r| matches!(r.does.as_str(), "chase" | "stalk")) {
            let p = sim.agents[i].body.p;
            let pack2 = kd.pack_m * kd.pack_m;
            let cap = kd.ignore_trust + 0.05;
            let step_gain = kd.familiar_per_s * sd.think_s;
            let nearby_peaceful: Vec<u32> = detected
                .iter()
                .filter_map(|&(oid, _)| {
                    let o = sim.agents.get(oid as usize)?;
                    if !o.present || o.sheltered || o.body.t.person || !o.role.is_empty() {
                        return None;
                    }
                    if o.mind.react.as_ref().is_some_and(|r| r.at == sim.agents[i].id && matches!(r.does.as_str(), "chase" | "stalk" | "warn")) {
                        return None;
                    }
                    let dx = p[0] - o.body.p[0];
                    let dy = p[1] - o.body.p[1];
                    let t = kingdom::trust_of(&sim.agents[i], oid);
                    (dx * dx + dy * dy <= pack2 && t > kd.grudge_trust && t < cap).then_some(oid)
                })
                .collect();
            for oid in nearby_peaceful {
                let t = kingdom::trust_of(&sim.agents[i], oid);
                let delta = (cap - t).min(step_gain);
                if delta > 0.0 {
                    kingdom::adjust_trust(sim, i, oid, delta);
                }
            }
        }
    }
    if !asleep && sim.agents[i].mind.threat.is_none() && now >= sim.agents[i].mind.hide_until {
        reaction(sim, i, now, idx);
    } else if wild || sim.agents[i].role == "cat" {
        sim.agents[i].mind.react = None;
        sim.agents[i].mind.chase = None;
    }
}

pub(crate) fn shout_at(sim: &mut Sim, i: usize, at: u32, now: f64) {
    let a = &sim.agents[i];
    if !a.body.t.person || now < a.next_call || sim.agents.get(at as usize).is_none_or(|o| o.body.t.person) {
        return;
    }
    let db = senses::def().sound.vocal["shout"];
    let n = Noise::new(a.body.p, a.body.indoor, db, now, a.id, NoiseKind::Alarm, a.kingdom, Some(at), "shout");
    sim.noises.push_back(n);
    sim.agents[i].next_call = now + 6.0;
}

pub fn hunts(hunter: &Agent, prey: &Agent) -> bool {
    crate::world::reacts().iter().any(|r| {
        matches!(r.does.as_str(), "chase" | "strike" | "stalk")
            && matches!(r.relation.as_deref(), None | Some("not_same_kingdom"))
            && names(&r.who, &hunter.body.t.kind, &hunter.role)
            && names(&r.to, &prey.body.t.kind, &prey.role)
    })
}

fn is_predator(other: &crate::world::Agent, me: &crate::world::Agent) -> bool {
    if other.kingdom.is_some() && other.kingdom == me.kingdom {
        return false;
    }
    crate::world::reacts()
        .iter()
        .any(|r| r.does == "stalk" && names(&r.who, &other.body.t.kind, &other.role) && names(&r.to, &me.body.t.kind, &me.role))
}

fn feared(sim: &Sim, i: usize, idx: &AgentIndex) -> Option<(usize, f64)> {
    let me = &sim.agents[i];
    let th = &def().threat;
    let kd = kingdom::def();
    let mut my_eff: Option<f64> = None;
    let me_under = me.body.indoor.is_none() && (sim.solids.in_burrow(me.body.p, me.body.z) || sim.solids.in_drain(me.body.p, me.body.z));
    let eff = |slot: &mut Option<f64>| *slot.get_or_insert_with(|| kingdom::effective_mass_indexed(sim, i, idx));
    me.mind
        .aware
        .iter()
        .filter(|(_, a)| **a >= 1.0)
        .filter_map(|(id, _)| {
            let j = *id as usize;
            if j == i {
                return None;
            }
            let o = sim.agents.get(j)?;
            if !o.present || o.sheltered || o.vitals.health <= 0.0 || o.body.indoor != me.body.indoor {
                return None;
            }
            if me.body.indoor.is_none() {
                let o_under = sim.solids.in_burrow(o.body.p, o.body.z) || sim.solids.in_drain(o.body.p, o.body.z);
                if me_under != o_under {
                    return None;
                }
            }
            let d = geom::dist(me.body.p, o.body.p);
            let barking = o.role == "dog" && o.mind.react.as_ref().is_some_and(|r| matches!(r.does.as_str(), "bark" | "chase"));
            let on_lead = o.role == "dog"
                && o.mind.activity().is_some_and(|a| a.target == "walk_dog")
                && !o.mind.react.as_ref().is_some_and(|r| r.at == me.id && matches!(r.does.as_str(), "bark" | "chase" | "warn" | "strike"));
            if me.role == "cat" {
                let dog_lim = if on_lead { th.leashed_m } else if barking { th.pet_m * 1.15 } else { th.pet_m * 0.75 };
                let dog_scary = o.role == "dog" && d <= dog_lim && !(me.home.is_some() && me.home == o.home);
                let hostile_big = o.body.t.mass > me.body.t.mass * 1.4
                    && d <= kd.predator_m
                    && o.mind.react.as_ref().is_some_and(|r| r.at == me.id && r.does == "chase");
                return (dog_scary || hostile_big).then_some((j, d));
            }
            let person = o.body.t.kind == PERSON;
            let approach_mult = if me.body.t.can_fly {
                if o.body.gait == Gait::Sneak || o.body.speed < 0.8 {
                    0.38
                } else if o.body.gait == Gait::Run || o.body.speed > 1.8 {
                    1.45
                } else {
                    1.0
                }
            } else {
                1.0
            };
            let person_lim = if me.body.t.flight <= 0.0 && me.body.t.defence != "flee" {
                th.corner_m * 1.5
            } else {
                me.body.t.flight * approach_mult
            };
            let pet = o.role == "dog" || o.role == "cat";
            let pet_lim = if on_lead {
                th.leashed_m * if barking { 1.25 } else { 1.0 }
            } else if me.body.t.flight <= 0.0 && me.body.t.defence == "curl" {
                if barking { th.pet_m * 0.65 } else { th.corner_m * 2.5 }
            } else if barking {
                th.pet_m * 1.25 * approach_mult
            } else {
                th.pet_m * approach_mult
            };
            let pet_scary = pet && d <= pet_lim && eff(&mut my_eff) < o.body.t.mass * kd.bold_mass_ratio;
            let predator = d <= kd.predator_m * approach_mult && is_predator(o, me);
            let friendly = kingdom::attitude(sim, i, o.id) == kingdom::Attitude::Greeting;
            let helping = sim.active_quest.as_ref().is_some_and(|q| q.giver_id == me.id)
                || me.mind.react.as_ref().is_some_and(|r| r.at == o.id && matches!(r.does.as_str(), "wait" | "settle"));
            let close_giant = !friendly && !helping && !o.body.t.person && o.role.is_empty() && o.body.t.mass > me.body.t.mass * 3.0 && d <= th.corner_m;
            let rival_scary = !friendly
                && d <= kd.predator_m
                && me.kingdom.is_some()
                && o.kingdom.is_some()
                && me.kingdom != o.kingdom
                && me.mind.nerve < kd.flee_nerve
                && kingdom::effective_mass_indexed(sim, j, idx) > eff(&mut my_eff);
            ((person && d <= person_lim) || pet_scary || predator || close_giant || rival_scary).then_some((j, d))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
}

fn fear(sim: &mut Sim, i: usize, now: f64, idx: &AgentIndex) {
    let th = &def().threat;
    match feared(sim, i, idx) {
        Some((j, d)) => {
            let was = sim.agents[i].mind.threat;
            let hide_s = if sim.agents[j].body.t.person { th.hide_person_s } else { th.hide_s };
            let a = &mut sim.agents[i];
            a.mind.threat = Some(j as u32);
            a.mind.hide_until = now + hide_s;
            a.mind.rally = None;
            let cornered = (d <= th.corner_m || (a.body.t.flight <= 0.0 && d <= th.corner_m * 1.5)) && a.body.t.defence != "flee";
            if cornered && now >= a.mind.defence_until && now >= a.next_defence {
                if !kingdom::trigger_defence(sim, i, Some(j)) {
                    sim.agents[i].mind.defence_until = now + th.defence_s;
                    sim.agents[i].next_defence = now + kingdom::def().defence_cooldown_s;
                }
            }
            let (ak, atarget, me_p) = (sim.agents[i].kingdom, sim.agents[i].mind.target.clone(), sim.agents[i].body.p);
            if let Some(k) = ak {
                let spot = match atarget {
                    Some(Target::Thing(t)) => sim.things.get(t).map_or(me_p, |x| x.p),
                    Some(Target::Drop(dr)) => sim.drops.get(dr).map_or(me_p, |x| x.p),
                    _ => me_p,
                };
                let mult = if sim.agents[j].role.is_empty() && !sim.agents[j].body.t.person { 0.25 } else { 1.0 };
                kingdom::record_danger(sim, k, spot, now + th.shun_h * mult * crate::clock::Clock::hour_secs(), 1.0);
            }
            if was.is_none() {
                kingdom::on_trespasser_driven_off(sim, j, i, me_p);
                let s = &senses::def().sound;
                let a = &sim.agents[i];
                let is_bird = a.body.t.can_fly;
                let my_kind = a.body.t.kind.clone();
                let my_in = a.body.indoor;
                let db = s.vocal.get(&a.body.t.kind).copied().unwrap_or(s.vocal["default"]);
                let alarm = Noise::new(a.body.p, a.body.indoor, db, now, a.id, NoiseKind::Alarm, a.kingdom, Some(j as u32), crate::world::vocal_cue(&a.body.t.kind));
                sim.noises.push_back(alarm);
                if is_bird {
                    let mut flush: Vec<usize> = Vec::new();
                    idx.for_each_within(me_p, 10.0, my_in, |k| {
                        if k == i {
                            return;
                        }
                        let b = &sim.agents[k];
                        if b.present
                            && !b.sheltered
                            && b.has_mind
                            && b.body.t.can_fly
                            && b.body.t.kind == my_kind
                            && b.mind.threat.is_none()
                            && geom::dist(b.body.p, me_p) <= 10.0
                        {
                            flush.push(k);
                        }
                    });
                    for k in flush {
                        sim.agents[k].mind.threat = Some(j as u32);
                        sim.agents[k].mind.hide_until = now + 20.0;
                        sim.agents[k].mind.next_think = now;
                    }
                }
                let (me, them) = (sim.agents[i].name.clone(), sim.agents[j].name.clone());
                let how = if cornered {
                    match sim.agents[i].body.t.defence.as_str() {
                        "spray" => "sprays musk at",
                        "play_dead" => "plays dead before",
                        "curl" => "curls into spines against",
                        _ => "defends itself against",
                    }
                } else {
                    "flees from"
                };
                sim.note(format!("{me} {how} {them} at {d:.1} m"));
            }
        }
        None => {
            if now >= sim.agents[i].mind.hide_until {
                sim.agents[i].mind.threat = None;
            }
        }
    }
}

fn recoils_at(me: &Agent, o: &Agent, now: f64) -> bool {
    let dist = geom::dist(me.body.p, o.body.p);
    me.body.t.person
        && ((o.body.t.defence == "spray" && dist <= 6.5)
            || (o.role == "dog"
                && (o.mind.react.as_ref().is_some_and(|dr| matches!(dr.does.as_str(), "chase" | "warn" | "bark")) || now < o.hit_until)
                && dist <= 12.0))
}

fn engage_limit(me: &Agent, does: &str) -> Option<f64> {
    let th = &def().threat;
    match (me.body.t.person, does) {
        (_, "look") => Some(th.look_s),
        (true, "shoo") => Some(th.shoo_s),
        (false, "greet") => Some(th.look_s),
        (false, "warn") if me.role == "cat" => Some(th.cat_warn_s),
        _ => None,
    }
}

pub(crate) fn underground(sim: &Sim, a: &Agent) -> bool {
    a.body.indoor.is_none() && (sim.solids.in_burrow(a.body.p, a.body.z) || sim.solids.in_drain(a.body.p, a.body.z))
}

pub(crate) fn in_view(sim: &Sim, me: &Agent, o: &Agent) -> bool {
    underground(sim, me) == underground(sim, o)
        && sim.solids.clear(me.body.p, me.body.z + me.body.t.height * 0.65, o.body.p, o.body.z + o.body.t.height * 0.5, me.body.indoor) > 0.0
}

pub(crate) fn in_own_garden(sim: &Sim, i: usize, p: Pt) -> bool {
    sim.agents[i].home.and_then(|h| sim.layer.homes.get(h)).is_some_and(|h| h.garden.iter().filter(|ring| geom::inside(p, ring)).count() % 2 == 1)
}

fn wild_notice(me: &Agent, does: &str) -> bool {
    me.role.is_empty() && !me.body.t.person && matches!(does, "look" | "wary")
}

fn relation_holds(rel: Option<&str>, sim: &Sim, i: usize, j: usize) -> bool {
    let (me, other) = (kingdom::effective_kingdom(sim, &sim.agents[i]), kingdom::effective_kingdom(sim, &sim.agents[j]));
    match rel {
        None => true,
        Some("same_kingdom") => me.is_some() && me == other,
        Some("rival_kingdom") => me.is_some() && other.is_some() && me != other,
        Some("not_same_kingdom") => !(me.is_some() && me == other),
        Some("familiar") => !(me.is_some() && me == other) && kingdom::attitude(sim, i, sim.agents[j].id) == kingdom::Attitude::Greeting,
        Some("stranger") => {
            (Some(j) == sim.player || other.is_none() || other != me) && kingdom::attitude(sim, i, sim.agents[j].id) != kingdom::Attitude::Greeting
        }
        _ => false,
    }
}

const ALARM_CLOSE_M: f64 = 6.5;
const DOG_NOSE_M: f64 = 3.0;
const DOG_NOSE_RATE: f64 = 2.5;
pub(crate) const DOG_CLOSE_M: f64 = 4.0;
const STRANGER_LOOK_M: f64 = 8.0;
const STRANGER_LOOK_S: f64 = 3.5;
const STRANGER_COOLDOWN_S: f64 = 90.0;
const STRANGER_SMALL_KG: f64 = 2.0;
const STRANGER_MASS_RATIO: f64 = 4.0;

fn alarming_to(me: &Agent, o: &Agent, now: f64) -> bool {
    if me.body.t.person {
        o.body.t.defence == "spray"
            || (o.role == "dog" && (o.mind.react.as_ref().is_some_and(|dr| matches!(dr.does.as_str(), "chase" | "warn" | "bark")) || now < o.hit_until))
    } else if matches!(me.role.as_str(), "dog" | "cat") {
        let wild = o.role.is_empty() && !o.body.t.person;
        let rival_pet = me.role == "dog" && o.role == "cat";
        (wild || rival_pet) && !(me.home.is_some() && me.home == o.home) && geom::dist(me.body.p, o.body.p) <= 16.0
    } else {
        false
    }
}

fn reaction(sim: &mut Sim, i: usize, now: f64, idx: &AgentIndex) {
    let th = &def().threat;
    let kd = kingdom::def();
    let me = &sim.agents[i];
    if let Some(r) = &me.mind.react {
        let tending = matches!(r.does.as_str(), "wait" | "settle" | "bring");
        let low = tending || matches!(r.does.as_str(), "chat" | "greet" | "look");
        let alarm_seen = low
            && me.mind.aware.iter().any(|(id, a)| {
                *a >= 1.0
                    && sim.agents.get(*id as usize).is_some_and(|o| {
                        o.present
                            && !o.sheltered
                            && o.body.indoor == me.body.indoor
                            && o.vitals.health > 0.0
                            && alarming_to(me, o, now)
                            && (r.does != "look" || r.at != o.id || geom::dist(me.body.p, o.body.p) <= ALARM_CLOSE_M)
                    })
            });
        if tending && !alarm_seen && now < r.until {
            return;
        }
        let hold_at = if wild_notice(me, &r.does) { def().threat.notice } else { 1.0 };
        if !alarm_seen && now < r.until && me.mind.aware.get(&r.at).is_some_and(|a| *a >= hold_at) {
            let los_ok = if matches!(r.does.as_str(), "shoo" | "warn" | "look" | "greet") {
                sim.agents.get(r.at as usize).is_some_and(|o| o.present && !o.sheltered && in_view(sim, me, o))
            } else {
                true
            };
            if los_ok {
                let at = r.at;
                if let Some(e) = sim.agents[i].mind.engaged.as_mut().filter(|e| e.at == at) {
                    e.last = now;
                }
                return;
            }
        }
    }
    let home = me.home.map(|h| sim.layer.homes[h].door);
    let my_seat = me.kingdom.and_then(|k| sim.kingdom_den(k));
    let my_camp_ord = kingdom::campaign_order_for(sim, i);
    let my_camp_leader_p = kingdom::active_for_agent(sim, me.id)
        .and_then(|c| sim.agents.get(c.leader as usize))
        .map(|l| l.body.p);
    let mut rally_threat: Option<u32> = None;
    let mut my_den_spots: Option<Vec<Pt>> = None;
    let react_prio = |does: &str| -> u8 {
        match does {
            "chase" | "stalk" => 0,
            "warn" | "bark" | "shoo" | "recoil" | "wary" => 1,
            "chat" | "greet" => 2,
            _ => 3,
        }
    };
    let mut best_pick: Option<(u8, f64, Reaction)> = None;
    let mut tired: Vec<(u32, bool)> = Vec::new();
    let mut stranger_pick = false;
    let notice = def().threat.notice;
    let notices = me.body.t.person || wild_notice(me, "look");
    for (id, level) in me.mind.aware.iter().filter(|(_, a)| **a >= 1.0 || (notices && **a >= notice)) {
        let full = *level >= 1.0;
        let j = *id as usize;
        if j == i {
            continue;
        }
        let Some(o) = sim.agents.get(j) else { continue };
        if !o.present || o.sheltered || o.vitals.health <= 0.0 || o.body.indoor != me.body.indoor || kingdom::is_asleep(sim, j) {
            continue;
        }
        if me.body.indoor.is_some() && !(me.body.t.person && o.role.is_empty() && !o.body.t.person) {
            continue;
        }
        let Some(row) = crate::world::reacts().iter().find(|r| {
            if !full && r.does != "look" {
                return false;
            }
            if !names(&r.who, &me.body.t.kind, &me.role)
                || !names(&r.to, &o.body.t.kind, &o.role)
                || !relation_holds(r.relation.as_deref(), sim, i, j)
                || !r.own_m.is_none_or(|m| home.is_some_and(|h| geom::dist(h, o.body.p) <= m))
                || (r.own_garden && !in_own_garden(sim, i, o.body.p) && !(r.does == "shoo" && me.body.t.person && geom::dist(me.body.p, o.body.p) <= 5.5))
            {
                return false;
            }
            let alarming_witness = me.body.t.person
                && (o.body.t.defence == "spray"
                    || (o.role == "dog"
                        && (o.mind.react.as_ref().is_some_and(|dr| matches!(dr.does.as_str(), "chase" | "warn" | "bark"))
                            || now < o.hit_until)));
            let close_spot = me.body.t.person && !o.body.t.person && geom::dist(me.body.p, o.body.p) <= 5.5;
            if matches!(r.does.as_str(), "look" | "shoo" | "greet") && !close_spot && !recoils_at(me, o, now) && (me.mind.is_bored_of(*id, now) || now < me.mind.rest_until) {
                return false;
            }
            if r.does == "look" && !in_view(sim, me, o) {
                return false;
            }
            if r.relation.as_deref() == Some("stranger")
                && (my_camp_ord.is_some() || geom::dist(me.body.p, o.body.p) > STRANGER_LOOK_M || me.mind.react.is_some())
            {
                return false;
            }
            if matches!(r.does.as_str(), "chat" | "greet") && sim.traffic.near_lane(me.body.p, 2.2) {
                return false;
            }
            if r.does == "look" && !alarming_witness && sim.traffic.near_lane(me.body.p, 2.2) {
                return false;
            }
            if r.does == "look" {
                let lim = if o.body.t.mass <= 1.0 { 6.0 } else { 12.0 };
                if geom::dist(me.body.p, o.body.p) > lim {
                    return false;
                }
            }
            if matches!(r.does.as_str(), "chase" | "stalk") && me.mind.chase_blocked.is_some_and(|(bid, u)| bid == *id && now < u) {
                return false;
            }
            if now < me.sprayed_until && matches!(r.does.as_str(), "chase" | "stalk" | "warn" | "bark") {
                return false;
            }
            if r.does == "chase" && me.role == "dog" {
                if me.mind.activity().is_some_and(|act| matches!(act.name.as_str(), "walk_dog_am" | "walk_dog_pm")) {
                    if let Some(h) = me.home {
                        let on_leash = sim.home_agents.get(h).is_some_and(|members| {
                            members.iter().any(|&oi| {
                                let ow = &sim.agents[oi];
                                ow.body.t.person
                                    && ow.present
                                    && ow.body.indoor.is_none()
                                    && geom::dist(ow.body.p, me.body.p) <= 14.0
                                    && !(geom::dist(me.body.p, o.body.p) <= 4.5 && geom::dist(ow.body.p, o.body.p) <= 4.5)
                            })
                        });
                        if on_leash {
                            return false;
                        }
                    }
                }
            }
            if r.does == "shoo" {
                if o.body.t.defence == "spray" && geom::dist(me.body.p, o.body.p) <= 6.0 {
                    return false;
                }
                let boldness = Rng::new(me.seed ^ 0xB01D_7123).f();
                if boldness < 0.40 && geom::dist(me.body.p, o.body.p) > 5.5 {
                    return false;
                }
                let mut already_shooed = false;
                idx.for_each_within(o.body.p, 12.0, me.body.indoor, |k| {
                    if already_shooed || k == i {
                        return;
                    }
                    let other = &sim.agents[k];
                    if other.body.t.person
                        && other.present
                        && other.body.indoor == me.body.indoor
                        && geom::dist(other.body.p, o.body.p) <= 12.0
                        && other.mind.react.as_ref().is_some_and(|or| or.does == "shoo" && or.at == *id && now < or.until)
                    {
                        already_shooed = true;
                    }
                });
                if already_shooed {
                    return false;
                }
            }
            if r.does == "chat" {
                if now < me.mind.greet_until || now < o.mind.greet_until || geom::dist(me.body.p, o.body.p) > 5.5 {
                    return false;
                }
                let rushing = |a: &Agent| {
                    a.mind.activity().is_some_and(|act| {
                        act.away || matches!(act.name.as_str(), "jog_am" | "jog_pm" | "sleep" | "sleep_shift" | "sleep_senior" | "sleep_child")
                    })
                };
                if rushing(me) || rushing(o) || o.mind.react.is_some() {
                    return false;
                }
            }
            if r.does == "greet" && me.role == "dog" && o.body.t.person {
                if !(me.home.is_some() && me.home == o.home) || now < me.mind.greet_until || geom::dist(me.body.p, o.body.p) > 6.0 {
                    return false;
                }
            }
            if r.does == "greet" && me.role == "dog" && o.role == "dog" {
                if now < me.mind.greet_until || now < o.mind.greet_until || geom::dist(me.body.p, o.body.p) > 4.5 {
                    return false;
                }
            }
            if r.does == "greet" && me.role == "cat" && o.body.t.person {
                if !(me.home.is_some() && me.home == o.home) || now < me.mind.greet_until || geom::dist(me.body.p, o.body.p) > 6.0 {
                    return false;
                }
            }
            if r.does == "bark" && me.role == "dog" {
                let close = geom::dist(me.body.p, o.body.p) <= DOG_CLOSE_M;
                if (me.home.is_some() && me.home == o.home) || (now < me.next_call && !close) || geom::dist(me.body.p, o.body.p) > 16.0 {
                    return false;
                }
            }
            if r.does == "warn" && me.role == "cat" {
                if geom::dist(me.body.p, o.body.p) > 5.5
                    || (me.home.is_some() && me.home == o.home)
                    || sim.solids.clear(me.body.p, me.body.z + me.body.t.height, o.body.p, o.body.z + o.body.t.height * 0.5, None) <= 0.0
                {
                    return false;
                }
            }
            if r.does == "stalk" && me.role == "cat" && o.body.z > me.body.z + 1.5 {
                return false;
            }
            let in_campaign_clash = kingdom::effective_kingdom(sim, me).zip(kingdom::effective_kingdom(sim, o)).is_some_and(|(mk, ok)| {
                mk != ok
                    && sim.campaigns.iter().any(|c| {
                        (c.members.contains(&me.id) || c.members.contains(&o.id))
                            && ((c.attacker == mk && c.target_kingdom == ok) || (c.attacker == ok && c.target_kingdom == mk))
                    })
            });
            if r.own_turf && !in_campaign_clash && !me.kingdom.is_some_and(|k| kingdom::defends_at(sim, k, o.body.p)) {
                return false;
            }
            if r.does == "stalk" || (r.does == "chase" && (me.role == "dog" || me.role == "cat")) {
                if o.vitals.health <= 0.0 || (o.has_mind && (o.mind.threat.is_some() || now < o.mind.hide_until)) || kingdom::at_friendly_den(sim, j) {
                    return false;
                }
            }
            if matches!(r.does.as_str(), "warn" | "chase") && r.relation.as_deref() == Some("rival_kingdom") {
                if o.vitals.health <= 0.0 || (o.has_mind && (o.mind.threat.is_some() || now < o.mind.hide_until)) || kingdom::at_friendly_den(sim, j) {
                    return false;
                }
                if let Some(ord) = my_camp_ord {
                    match ord.move_order {
                        kingdom::MoveOrder::Fallback => return false,
                        kingdom::MoveOrder::Hold | kingdom::MoveOrder::MoveTo(_) => {
                            if geom::dist(o.body.p, ord.order_point) > 8.0 {
                                return false;
                            }
                        }
                        kingdom::MoveOrder::Follow => {
                            if my_camp_leader_p.is_some_and(|lp| geom::dist(o.body.p, lp) > 9.0) {
                                return false;
                            }
                        }
                        kingdom::MoveOrder::Loot => {
                            if me.cargo > 0 || geom::dist(me.body.p, o.body.p) > 4.5 {
                                return false;
                            }
                        }
                        _ => {}
                    }
                    if ord.stance == kingdom::Stance::Stealth && ord.move_order != kingdom::MoveOrder::Charge {
                        if r.does == "warn" || geom::dist(me.body.p, o.body.p) > 4.0 {
                            return false;
                        }
                    }
                }
                let at_my_seat = my_seat.is_some_and(|s| geom::dist(s, o.body.p) <= kd.den_alert_m);
                let stolen_here = o.cargo_from.is_some() && o.cargo_from == me.kingdom;
                let at_my_den = at_my_seat
                    || my_den_spots
                        .get_or_insert_with(|| {
                            (0..sim.layer.dens.len())
                                .filter(|&d| kingdom::den_owner(sim, d) == me.kingdom)
                                .filter_map(|d| sim.den_spot(d))
                                .collect()
                        })
                        .iter()
                        .any(|&s| geom::dist(s, o.body.p) <= kd.den_alert_m);
                if !(in_campaign_clash || stolen_here || at_my_den) {
                    return false;
                }
                let att = kingdom::attitude(sim, i, *id);
                if r.does == "chase"
                    && (matches!(me.body.t.defence.as_str(), "curl" | "play_dead")
                        || me.body.t.mass < o.body.t.mass * kd.min_challenge_raw_ratio)
                {
                    return false;
                }
                let my_eff = kingdom::effective_mass_indexed(sim, i, idx);
                let other_eff = kingdom::effective_mass_indexed(sim, j, idx);
                if my_eff < other_eff && rally_threat.is_none() && (at_my_seat || in_campaign_clash || my_eff >= other_eff * kd.challenge_mass_ratio * 0.4) {
                    rally_threat = Some(*id);
                }
                if my_eff < other_eff * kd.challenge_mass_ratio || me.mind.nerve < kd.flee_nerve {
                    return false;
                }
                let already_warned = me.mind.warned.get(id).is_some_and(|u| now < *u);
                let hostile_dip = me.kingdom.zip(o.kingdom).is_some_and(|(mk, ok)| kingdom::diplomacy_of(sim, mk, ok) != kingdom::Diplomacy::Peace);
                let escalate = att == kingdom::Attitude::Grudge
                    || at_my_seat
                    || stolen_here
                    || in_campaign_clash
                    || (hostile_dip && already_warned);
                if r.does == "warn" && (escalate || already_warned || geom::dist(me.body.p, o.body.p) <= kd.warn_close_m) {
                    return false;
                }
                if r.does == "chase" && !escalate {
                    return false;
                }
            }
            if r.does == "greet" {
                if now < me.mind.greet_until || now < o.mind.greet_until {
                    return false;
                }
                let busy = me.mind.activity().is_some_and(|a| matches!(a.name.as_str(), "eat" | "drink" | "stash" | "forage" | "campaign" | "rally" | "border_walk"));
                if busy && geom::dist(me.body.p, o.body.p) > 3.0 {
                    return false;
                }
            }
            true
        }) else {
            continue;
        };
        let dist = geom::len(geom::sub(o.body.p, me.body.p));
        let chosen_does = if full && row.does == "look" && recoils_at(me, o, now) {
            "recoil"
        } else if me.role == "dog" && row.does == "chase" && o.body.z > me.body.z + 1.5 && dist <= 16.0 {
            "bark"
        } else if row.relation.as_deref() == Some("stranger") && me.body.t.mass < STRANGER_SMALL_KG && o.body.t.mass > me.body.t.mass * STRANGER_MASS_RATIO {
            "wary"
        } else {
            row.does.as_str()
        };
        let stranger = row.relation.as_deref() == Some("stranger");
        let dur = match chosen_does {
            "warn" => kd.warn_s,
            "look" if stranger => STRANGER_LOOK_S,
            "wary" => super::WARY_S,
            "look" => 5.0,
            "recoil" => super::RECOIL_S,
            "shoo" => 8.0,
            "chat" => 14.0,
            "bark" => 6.0,
            _ => th.react_s,
        };
        let mut until = now + dur;
        if let Some(limit) = engage_limit(me, chosen_does) {
            let since = me.mind.engaged.filter(|e| now - e.last <= th.engage_gap_s).map_or(now, |e| e.since);
            if now - since >= limit {
                tired.push((*id, chosen_does == "warn"));
                continue;
            }
            until = until.min(since + limit);
        }
        let prio = react_prio(chosen_does);
        if best_pick.as_ref().is_none_or(|(bp, bd, _)| prio < *bp || (prio == *bp && dist < *bd)) {
            best_pick = Some((prio, dist, Reaction { does: chosen_does.into(), at: *id, until }));
            stranger_pick = stranger;
        }
    }
    if !tired.is_empty() {
        sim.agents[i].mind.rest_until = now + th.rest_s;
    }
    for (id, backs_off) in tired {
        let m = &mut sim.agents[i].mind;
        m.tire_of(id, now, th.habituate_s);
        if backs_off {
            m.threat = Some(id);
            m.hide_until = now + th.retreat_s;
        }
    }
    let me = &sim.agents[i];
    let pick = best_pick.map(|(_, _, r)| r);
    if let Some(r) = pick.as_ref().filter(|r| stranger_pick && me.mind.react.as_ref().is_none_or(|x| x.at != r.at)) {
        let (at, p, indoor, id, k) = (r.at, me.body.p, me.body.indoor, me.id, me.kingdom);
        sim.agents[i].mind.tire_of(at, now, STRANGER_COOLDOWN_S);
        let db = senses::def().sound.vocal.get("huff").copied().unwrap_or(42.0);
        sim.noises.push_back(Noise::new(p, indoor, db, now, id, NoiseKind::Action, k, Some(at), "huff"));
    }
    let me = &sim.agents[i];
    if let Some(r) = pick.as_ref().filter(|r| engage_limit(me, &r.does).is_some()) {
        let fresh = me.mind.engaged.filter(|e| now - e.last <= th.engage_gap_s).is_none();
        let from = me.body.p;
        let m = &mut sim.agents[i].mind;
        if fresh {
            m.engaged = Some(super::Engaged { at: r.at, since: now, last: now, from });
        } else if let Some(e) = m.engaged.as_mut() {
            if e.at != r.at {
                e.from = from;
            }
            e.at = r.at;
            e.last = now;
        }
    }
    let me = &sim.agents[i];
    if let Some(r) = &pick {
        let changed = me.mind.react.as_ref().is_none_or(|x| x.at != r.at || x.does != r.does);
        if changed {
            if r.does == "warn" {
                let warned = &mut sim.agents[i].mind.warned;
                warned.retain(|_, u| now < *u);
                warned.insert(r.at, now + kd.warn_s * 18.0);
                if let Some(k) = sim.agents[i].kingdom.filter(|&k| k < sim.kingdoms.len()) {
                    sim.kingdoms[k].standoffs += 1;
                }
                let s = &senses::def().sound;
                let db = s.vocal.get(&sim.agents[i].body.t.kind).copied().unwrap_or(s.vocal["default"]);
                sim.noises.push_back(Noise::new(sim.agents[i].body.p, sim.agents[i].body.indoor, db, now, sim.agents[i].id, NoiseKind::Action, sim.agents[i].kingdom, Some(r.at), "hiss"));
                sim.push_combat_event(CombatEvent {
                    tick: sim.clock.tick,
                    attacker: i,
                    target: Some(r.at as usize),
                    pos: sim.agents[i].body.p,
                    z: sim.agents[i].body.z + sim.agents[i].body.t.height * 0.5,
                    kind: CombatEventKind::Warn,
                });
                let (mname, tname) = (sim.agents[i].name.clone(), sim.agents[r.at as usize].name.clone());
                if let Some(k) = sim.agents[i].kingdom {
                    let kname = kingdom::name_of(&sim.layer, k).to_string();
                    kingdom::chronicle(sim, "standoff", format!("{mname} warns {tname} off {kname}'s border"));
                } else {
                    sim.note(format!("{mname} hisses at {tname}"));
                }
            } else if r.does == "chat" {
                let partner = r.at as usize;
                let me_id = sim.agents[i].id;
                if partner < sim.agents.len() && sim.agents[partner].has_mind && sim.agents[partner].mind.react.is_none() {
                    sim.agents[partner].mind.react = Some(Reaction { does: "chat".into(), at: me_id, until: r.until });
                }
                let (mname, tname) = (sim.agents[i].name.clone(), sim.agents[partner].name.clone());
                sim.note(format!("{mname} stops to chat with {tname}"));
            } else if r.does == "bark" {
                let (mname, tname) = (sim.agents[i].name.clone(), sim.agents[r.at as usize].name.clone());
                sim.note(format!("{mname} barks at {tname}"));
            } else if r.does == "recoil" || r.does == "shoo" {
                shout_at(sim, i, r.at, now);
                let verb = if r.does == "recoil" { "recoils from" } else { "shoos" };
                let s = format!("{} {verb} {}", sim.agents[i].name, sim.agents[r.at as usize].name);
                sim.note(s);
            } else if r.does != "greet" {
                let s = format!("{} {}s {}", sim.agents[i].name, r.does, sim.agents[r.at as usize].name);
                sim.note(s);
            }
        }
    }
    sim.agents[i].mind.react = pick;
    if sim.agents[i].mind.react.is_none() && matches!(sim.agents[i].role.as_str(), "dog" | "cat") && now >= sim.agents[i].sprayed_until {
        let me_p = sim.agents[i].body.p;
        let me_in = sim.agents[i].body.indoor;
        let my_k = sim.agents[i].kingdom;
        let curious = sim.agents[i]
            .mind
            .aware
            .iter()
            .filter(|(_, a)| **a >= 0.55 && **a < 1.0)
            .filter_map(|(&id, _)| {
                let j = id as usize;
                if j == i {
                    return None;
                }
                let o = sim.agents.get(j)?;
                if !o.present || o.sheltered || o.vitals.health <= 0.0 || o.body.indoor != me_in || o.body.t.person {
                    return None;
                }
                if my_k.is_some() && o.kingdom == my_k {
                    return None;
                }
                let d = geom::dist(me_p, o.body.p);
                (d <= 16.0).then_some((d, o.body.p, o.body.indoor))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((_, tp, tin)) = curious {
            sim.agents[i].mind.investigate = Some((tp, tin, now + 3.5));
        }
    }
    if let Some(tid) = rally_threat {
        kingdom::call_kin(sim, i, Some(tid), false);
    }
}
