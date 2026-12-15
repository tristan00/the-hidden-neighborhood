//! Perceiving: a mind looks at the bodies near it and listens to the sounds made since it last
//! thought, and its awareness of each grows or fades. A wild animal aware of a threat (a person
//! inside its flight distance, a larger pet, a predator, or a stronger rival when low on nerve)
//! flees to its nearest den, sounds an alarm call for its kingdom, and its kingdom shuns the
//! place it was frightened at. Unthreatened minds (people, pets, and wild animals alike) react to
//! what they notice by the unified reactions table (look, shoo, chase, stalk, greet).

use super::{def, names, Reaction, Target};
use crate::geom::{self, Pt};
use crate::kingdom;
use crate::mind::traits::PERSON;
use crate::senses::{self, LightGrid, Seen};
use crate::world::{Agent, Noise, NoiseKind, Sim};
use map::gx::GridMap;

/// spatial index of present agents partitioned by indoor building and outdoor grid cells
pub struct AgentIndex {
    inv_cell: f64,
    indoor: GridMap<usize, Vec<usize>>,
    outdoor: GridMap<(i64, i64), Vec<usize>>,
    outdoor_all: Vec<usize>,
}

impl AgentIndex {
    pub fn build(agents: &[Agent], cell: f64) -> AgentIndex {
        let inv_cell = 1.0 / cell.max(1.0);
        let mut idx = AgentIndex { inv_cell, indoor: GridMap::default(), outdoor: GridMap::default(), outdoor_all: Vec::with_capacity(agents.len()) };
        for (i, a) in agents.iter().enumerate() {
            if !a.present || a.sheltered {
                continue;
            }
            idx.insert(i, a.body.p, a.body.indoor);
        }
        idx
    }

    #[inline]
    fn key(&self, p: Pt) -> (i64, i64) {
        ((p[0] * self.inv_cell).floor() as i64, (p[1] * self.inv_cell).floor() as i64)
    }

    fn insert(&mut self, i: usize, p: Pt, indoor: Option<usize>) {
        match indoor {
            Some(b) => self.indoor.entry(b).or_default().push(i),
            None => {
                self.outdoor.entry(self.key(p)).or_default().push(i);
                self.outdoor_all.push(i);
            }
        }
    }

    fn remove(&mut self, i: usize, p: Pt, indoor: Option<usize>) {
        match indoor {
            Some(b) => {
                if let Some(v) = self.indoor.get_mut(&b) {
                    if let Some(pos) = v.iter().position(|&x| x == i) {
                        v.swap_remove(pos);
                    }
                }
            }
            None => {
                if let Some(v) = self.outdoor.get_mut(&self.key(p)) {
                    if let Some(pos) = v.iter().position(|&x| x == i) {
                        v.swap_remove(pos);
                    }
                }
                if let Some(pos) = self.outdoor_all.iter().position(|&x| x == i) {
                    self.outdoor_all.swap_remove(pos);
                }
            }
        }
    }

    /// update agent `i` after its turn if its visibility, building, or outdoor grid cell changed
    pub fn sync(&mut self, i: usize, was_visible: bool, was_p: Pt, was_indoor: Option<usize>, a: &Agent) {
        let visible = a.present && !a.sheltered;
        let same_bucket = was_visible == visible
            && was_indoor == a.body.indoor
            && (was_indoor.is_some() || !visible || self.key(was_p) == self.key(a.body.p));
        if same_bucket {
            return;
        }
        if was_visible {
            self.remove(i, was_p, was_indoor);
        }
        if visible {
            self.insert(i, a.body.p, a.body.indoor);
        }
    }

    #[inline]
    pub(crate) fn has_outdoor(&self) -> bool {
        !self.outdoor_all.is_empty()
    }

    #[inline]
    pub(crate) fn for_each_within(&self, p: Pt, r: f64, indoor: Option<usize>, mut f: impl FnMut(usize)) {
        match indoor {
            Some(b) => {
                if let Some(list) = self.indoor.get(&b) {
                    for &j in list {
                        f(j);
                    }
                }
            }
            None => {
                let x0 = ((p[0] - r) * self.inv_cell).floor() as i64;
                let y0 = ((p[1] - r) * self.inv_cell).floor() as i64;
                let x1 = ((p[0] + r) * self.inv_cell).floor() as i64;
                let y1 = ((p[1] + r) * self.inv_cell).floor() as i64;
                if (x1 - x0 + 1) * (y1 - y0 + 1) <= 16 {
                    for cy in y0..=y1 {
                        for cx in x0..=x1 {
                            if let Some(list) = self.outdoor.get(&(cx, cy)) {
                                for &j in list {
                                    f(j);
                                }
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

pub fn think(sim: &mut Sim, i: usize, extra: Option<&LightGrid>, idx: &AgentIndex, max_out_db: f64, max_in_db: f64, target_lux: &mut [f64]) {
    let sd = &senses::def().sight;
    let kd = kingdom::def();
    let now = sim.now();
    let dark = sim.clock.dark();
    let day_lux = senses::daylight(sim.clock.sun());
    let mut aware = std::mem::take(&mut sim.agents[i].mind.aware);
    let me = &sim.agents[i];
    let (eye, eye_z, yaw, indoor, my_kingdom) = (me.body.p, me.body.z + me.body.eye(), me.body.yaw, me.body.indoor, me.kingdom);
    let wild = me.role.is_empty() && me.body.t.kind != PERSON;
    let asleep = wild && kingdom::is_asleep(sim, i);
    let mut rally = me.mind.rally.filter(|(_, u)| now < *u);
    let mut rallied = false;
    let reach2 = sd.reach_m * sd.reach_m;
    let indoor_m2 = sd.indoor_m * sd.indoor_m;
    let wake_m2 = def().threat.corner_m * def().threat.corner_m;
    let smell_base = if wild && !asleep && me.body.t.smell > 0.0 { me.body.t.smell * kd.animal_smell_scale } else { 0.0 };
    let query_r = if asleep { def().threat.corner_m } else { sd.reach_m.max(smell_base) };
    let mut detected: Vec<(u32, f64)> = Vec::new();
    idx.for_each_within(eye, query_r, indoor, |j| {
        if j == i {
            return;
        }
        let o = &sim.agents[j];
        let dx = eye[0] - o.body.p[0];
        let dy = eye[1] - o.body.p[1];
        let d2 = dx * dx + dy * dy;
        if asleep && d2 > wake_m2 {
            return;
        }
        if d2 > reach2 {
            return;
        }
        let off = geom::angle_gap(geom::yaw_of(geom::sub(o.body.p, eye)), yaw).abs();
        if smell_base <= 0.0 && off > me.body.t.field {
            return;
        }
        if let Some(b) = indoor {
            if d2 > indoor_m2 || !sim.indoor_clear(b, eye, o.body.p) {
                return;
            }
        }
        let (sight_gain, mid_clear) = if off <= me.body.t.field {
            let lux = if target_lux[j].is_nan() {
                let l = sim.senses.light_grid(o.body.p, o.body.z, day_lux, extra);
                target_lux[j] = l;
                l
            } else {
                target_lux[j]
            };
            let s = Seen { p: o.body.p, z: o.body.z, height: o.body.t.height, size: o.body.t.height.min(o.body.t.length), gait: o.body.gait, indoor: o.body.indoor };
            let (st, mc) = sim.senses.sight_with_clear(&sim.solids, eye, eye_z, off, d2, &me.body.t, &s, lux);
            (st * sd.rate, mc)
        } else {
            (0.0, None)
        };
        let mut scent_gain = 0.0;
        if smell_base > 0.0 {
            let reach = smell_base * if o.body.gait == crate::body::Gait::Sneak { 0.6 } else { 1.0 };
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
        let gain = sight_gain.max(scent_gain);
        if gain > 0.0 {
            detected.push((o.id, gain));
        }
    });
    for (&id, val) in &mut aware {
        if detected.iter().any(|&(sid, _)| sid == id) {
            continue;
        }
        let j = id as usize;
        if j != i && sim.agents.get(j).is_some_and(|o| o.present && o.body.indoor == indoor) {
            *val = (*val - sd.forget * sd.think_s).max(0.0);
        }
    }
    for &(id, gain) in &detected {
        *aware.entry(id).or_insert(0.0) += gain * sd.think_s;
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
    let audible = if indoor.is_some() {
        max_in_db > hear_thresh || max_out_db > hear_thresh + snd.facade_db
    } else {
        max_out_db > hear_thresh || max_in_db > hear_thresh + snd.facade_db
    };
    if audible {
        let thresh_same = 10.0_f64.powf(hear_thresh * 0.1);
        let thresh_facade = 10.0_f64.powf((hear_thresh + snd.facade_db) * 0.1);
        for n in &sim.noises {
            if n.by == me.id {
                continue;
            }
            let thresh = if n.indoor != indoor { thresh_facade } else { thresh_same };
            if n.power <= thresh {
                continue;
            }
            let dx = n.p[0] - eye[0];
            let dy = n.p[1] - eye[1];
            let d2 = dx * dx + dy * dy;
            // exact equivalence to `n.db - 20*log10(d) - facade > hear_thresh`: `10^(n.db/10) > d^2 * 10^((hear_thresh+facade)/10)`
            if n.power > d2.max(1.0) * thresh {
                *aware.entry(n.by).or_insert(0.0) += def().threat.heard;
                if wild && my_kingdom.is_some() && n.kingdom == my_kingdom {
                    match n.kind {
                        NoiseKind::Alarm => {
                            if let Some(tid) = n.threat.filter(|&tid| tid != me.id) {
                                let e = aware.entry(tid).or_insert(0.0);
                                *e = e.max(kd.alarm_aware);
                            }
                        }
                        NoiseKind::Call if !asleep && me.mind.threat.is_none() && now >= me.mind.hide_until => {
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
                        _ => {}
                    }
                }
            }
        }
    }
    // what the home's cameras saw since its people last thought
    if let Some(h) = me.home.filter(|_| me.body.t.person) {
        for id in &sim.homes[h].seen {
            *aware.entry(*id).or_insert(0.0) += def().threat.camera;
        }
    }
    aware.retain(|_, v| *v > 0.0);
    sim.agents[i].mind.aware = aware;
    sim.agents[i].mind.rally = rally;
    if rallied {
        if let Some(k) = my_kingdom.filter(|&k| k < sim.kingdoms.len()) {
            sim.kingdoms[k].rallies += 1;
        }
    }
    if let Some(h) = sim.agents[i].home.filter(|_| sim.agents[i].body.t.person) {
        sim.homes[h].seen.clear();
    }
    if wild {
        fear(sim, i, now, idx);
        // peaceful proximity builds familiarity so repeat neighbors shift naturally from warning -> ignoring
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
    } else if wild {
        sim.agents[i].mind.react = None;
    }
}

/// whether body `other` is a natural predator of `me` in the reactions table (never within the same kingdom)
fn is_predator(other: &crate::world::Agent, me: &crate::world::Agent) -> bool {
    if other.kingdom.is_some() && other.kingdom == me.kingdom {
        return false;
    }
    crate::world::reacts()
        .iter()
        .any(|r| r.does == "stalk" && names(&r.who, &other.body.t.kind, &other.role) && names(&r.to, &me.body.t.kind, &me.role))
}

/// the body this one knows of (awareness at 1 or more) that it fears most closely, and how far
fn feared(sim: &Sim, i: usize, idx: &AgentIndex) -> Option<(usize, f64)> {
    let me = &sim.agents[i];
    let th = &def().threat;
    let kd = kingdom::def();
    let mut my_eff: Option<f64> = None;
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
            let d = geom::dist(me.body.p, o.body.p);
            let person = o.body.t.kind == PERSON;
            let pet = o.role == "dog" || o.role == "cat";
            let pet_scary = pet && d <= th.pet_m && eff(&mut my_eff) < o.body.t.mass * kd.bold_mass_ratio;
            let predator = d <= kd.predator_m && is_predator(o, me);
            let friendly = kingdom::attitude(sim, i, o.id) == kingdom::Attitude::Greeting;
            let rival_scary = !friendly
                && d <= kd.predator_m
                && me.kingdom.is_some()
                && o.kingdom.is_some()
                && me.kingdom != o.kingdom
                && me.mind.nerve < kd.flee_nerve
                && kingdom::effective_mass_indexed(sim, j, idx) > eff(&mut my_eff);
            ((person && d <= me.body.t.flight) || pet_scary || predator || rival_scary).then_some((j, d))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
}

fn fear(sim: &mut Sim, i: usize, now: f64, idx: &AgentIndex) {
    let th = &def().threat;
    match feared(sim, i, idx) {
        Some((j, d)) => {
            let was = sim.agents[i].mind.threat;
            let a = &mut sim.agents[i];
            a.mind.threat = Some(j as u32);
            a.mind.hide_until = now + th.hide_s;
            a.mind.rally = None;
            let cornered = d <= th.corner_m && a.body.t.defence != "flee";
            if cornered && now >= a.mind.defence_until {
                if !kingdom::trigger_defence(sim, i) {
                    sim.agents[i].mind.defence_until = now + th.defence_s;
                }
            }
            // the kingdom remembers the dangerous spot where it was frightened
            let (ak, atarget, me_p) = (sim.agents[i].kingdom, sim.agents[i].mind.target.clone(), sim.agents[i].body.p);
            if let Some(k) = ak {
                let spot = match atarget {
                    Some(Target::Thing(t)) => sim.things.get(t).map_or(me_p, |x| x.p),
                    Some(Target::Drop(dr)) => sim.drops.get(dr).map_or(me_p, |x| x.p),
                    _ => me_p,
                };
                kingdom::record_danger(sim, k, spot, now + th.shun_h * crate::clock::Clock::hour_secs(), 1.0);
            }
            if was.is_none() {
                // sound an alarm call so nearby same-kingdom kin learn of the danger
                let s = &senses::def().sound;
                let a = &sim.agents[i];
                let db = s.vocal.get(&a.body.t.kind).copied().unwrap_or(s.vocal["default"]);
                let alarm = Noise::new(a.body.p, a.body.indoor, db, now, a.id, NoiseKind::Alarm, a.kingdom, Some(j as u32), crate::world::vocal_cue(&a.body.t.kind));
                sim.noises.push_back(alarm);
                let (me, them) = (sim.agents[i].name.clone(), sim.agents[j].name.clone());
                let how = if cornered { sim.agents[i].body.t.defence.clone() } else { "flees".into() };
                sim.note(format!("{me} {how} from {them} at {d:.1} m"));
            }
        }
        None => {
            if now >= sim.agents[i].mind.hide_until {
                sim.agents[i].mind.threat = None;
            }
        }
    }
}

fn relation_holds(rel: Option<&str>, sim: &Sim, i: usize, j: usize) -> bool {
    let (me, other) = (sim.agents[i].kingdom, sim.agents[j].kingdom);
    match rel {
        None => true,
        Some("same_kingdom") => me.is_some() && me == other,
        Some("rival_kingdom") => me.is_some() && other.is_some() && me != other,
        Some("not_same_kingdom") => !(me.is_some() && me == other),
        Some("familiar") => !(me.is_some() && me == other) && kingdom::attitude(sim, i, sim.agents[j].id) == kingdom::Attitude::Greeting,
        _ => false,
    }
}

fn reaction(sim: &mut Sim, i: usize, now: f64, idx: &AgentIndex) {
    let th = &def().threat;
    let kd = kingdom::def();
    let me = &sim.agents[i];
    if me.body.indoor.is_some() {
        return;
    }
    if let Some(r) = &me.mind.react {
        if now < r.until && me.mind.aware.get(&r.at).is_some_and(|a| *a >= 1.0) {
            return;
        }
    }
    let home = me.home.map(|h| sim.layer.homes[h].door);
    let my_seat = me.kingdom.and_then(|k| sim.kingdom_seat(k));
    let mut rally_threat: Option<u32> = None;
    let pick = me.mind.aware.iter().filter(|(_, a)| **a >= 1.0).find_map(|(id, _)| {
        let j = *id as usize;
        if j == i {
            return None;
        }
        let o = sim.agents.get(j)?;
        if !o.present || o.sheltered || o.vitals.health <= 0.0 || o.body.indoor != me.body.indoor || kingdom::is_asleep(sim, j) {
            return None;
        }
        let row = crate::world::reacts().iter().find(|r| {
            if !names(&r.who, &me.body.t.kind, &me.role)
                || !names(&r.to, &o.body.t.kind, &o.role)
                || !relation_holds(r.relation.as_deref(), sim, i, j)
                || !r.own_m.is_none_or(|m| home.is_some_and(|h| geom::dist(h, o.body.p) <= m))
            {
                return false;
            }
            if r.does == "look" && geom::dist(me.body.p, o.body.p) > 12.0 {
                return false;
            }
            let in_campaign_clash = me.kingdom.zip(o.kingdom).is_some_and(|(mk, ok)| {
                mk != ok
                    && sim.campaigns.iter().any(|c| {
                        c.members.contains(&me.id)
                            && ((c.attacker == mk && c.target_kingdom == ok) || (c.attacker == ok && c.target_kingdom == mk))
                    })
            });
            if r.own_turf && !in_campaign_clash && !me.kingdom.is_some_and(|k| kingdom::defends_at(sim, k, o.body.p)) {
                return false;
            }
            if r.does == "stalk" || (r.does == "chase" && (me.role == "dog" || me.role == "cat")) {
                // do not farm a wild animal that is already beaten/fleeing or sheltering in its den
                if o.vitals.health <= 0.0 || o.mind.threat.is_some() || now < o.mind.hide_until || kingdom::at_friendly_den(sim, j) {
                    return false;
                }
            }
            if matches!(r.does.as_str(), "warn" | "chase") && r.relation.as_deref() == Some("rival_kingdom") {
                // do not interrupt eating a dropped peace offering/bait with a fresh border warning
                if r.does == "warn" && matches!(me.mind.target, Some(Target::Drop(_))) {
                    return false;
                }
                // do not farm a rival who is already beaten/fleeing, sheltering in its own den, or dead
                if o.vitals.health <= 0.0 || o.mind.threat.is_some() || now < o.mind.hide_until || kingdom::at_friendly_den(sim, j) {
                    return false;
                }
                let at_my_seat = my_seat.is_some_and(|s| geom::dist(s, o.body.p) <= kd.seat_alert_m);
                let att = kingdom::attitude(sim, i, *id);
                // remembered tolerant or friendly neighbors are ignored unless raiding our seat or in a campaign clash
                if matches!(att, kingdom::Attitude::Ignoring | kingdom::Attitude::Greeting) && !at_my_seat && !in_campaign_clash {
                    return false;
                }
                // defensive/non-aggressive species (hedgehogs, opossums) warn or curl rather than
                // initiating offensive chases against rivals; also keep a raw body-mass sanity floor
                // so pack multipliers never send a tiny rodent charging into a large carnivore
                if r.does == "chase"
                    && (matches!(me.body.t.defence.as_str(), "curl" | "play_dead")
                        || me.body.t.mass < o.body.t.mass * kd.min_challenge_raw_ratio)
                {
                    return false;
                }
                let my_eff = kingdom::effective_mass_indexed(sim, i, idx);
                let other_eff = kingdom::effective_mass_indexed(sim, j, idx);
                if my_eff < other_eff
                    && rally_threat.is_none()
                    && me.body.t.mass >= o.body.t.mass * kd.min_challenge_raw_ratio
                    && my_eff >= other_eff * kd.challenge_mass_ratio * 0.5
                {
                    // evenly matched or slightly outmatched defender on home turf: summon nearby kin for pack backup
                    rally_threat = Some(*id);
                }
                if my_eff < other_eff * kd.challenge_mass_ratio || me.mind.nerve < kd.flee_nerve {
                    return false;
                }
                let already_warned = me.mind.warned.is_some_and(|(wid, u)| wid == *id && now < u);
                let escalate = att == kingdom::Attitude::Grudge || already_warned || at_my_seat || o.cargo > 0 || in_campaign_clash;
                if r.does == "warn" && escalate {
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
                let busy = me.mind.activity().is_some_and(|a| matches!(a.name.as_str(), "eat" | "drink" | "stash" | "raid" | "rally" | "border_walk"));
                if busy && geom::dist(me.body.p, o.body.p) > 3.0 {
                    return false;
                }
            }
            true
        })?;
        let dur = match row.does.as_str() {
            "warn" => kd.warn_s,
            "look" => 5.0,
            _ => th.react_s,
        };
        Some(Reaction { does: row.does.clone(), at: *id, until: now + dur })
    });
    if let Some(r) = &pick {
        let changed = me.mind.react.as_ref().is_none_or(|x| x.at != r.at || x.does != r.does);
        if changed {
            if r.does == "warn" {
                sim.agents[i].mind.warned = Some((r.at, now + kd.warn_s * 12.0));
                if let Some(k) = sim.agents[i].kingdom.filter(|&k| k < sim.kingdoms.len()) {
                    sim.kingdoms[k].standoffs += 1;
                }
                let s = &senses::def().sound;
                let db = s.vocal.get(&sim.agents[i].body.t.kind).copied().unwrap_or(s.vocal["default"]);
                sim.noises.push_back(Noise::new(sim.agents[i].body.p, sim.agents[i].body.indoor, db, now, sim.agents[i].id, NoiseKind::Action, sim.agents[i].kingdom, Some(r.at), "hiss"));
                let kname = sim.agents[i].kingdom.map_or("turf", |k| kingdom::name_of(&sim.layer, k)).to_string();
                let (mname, tname) = (sim.agents[i].name.clone(), sim.agents[r.at as usize].name.clone());
                kingdom::chronicle(sim, "standoff", format!("{mname} warns {tname} off {kname}'s border"));
            } else if r.does != "greet" {
                let s = format!("{} {}s {}", sim.agents[i].name, r.does, sim.agents[r.at as usize].name);
                sim.note(s);
            }
        }
    }
    sim.agents[i].mind.react = pick;
    if let Some(tid) = rally_threat {
        kingdom::call_kin(sim, i, Some(tid), false);
    }
}
