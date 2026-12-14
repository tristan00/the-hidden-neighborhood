//! Perceiving: a mind looks at the bodies near it and listens to the sounds made since it last
//! thought, and its awareness of each grows or fades. A wild animal aware of a person inside its
//! flight distance, or of a dog or cat near, is frightened: it flees home and hides, or uses its
//! kind's defence when cornered, and its kingdom shuns the place it was frightened at for a while.
//! People and pets react to what they notice by the reactions table (look, shoo, chase, stalk, greet).

use super::{def, names, Reaction, Target};
use crate::geom;
use crate::mind::traits::PERSON;
use crate::senses::{self, Light, Seen, Senses};
use crate::world::Sim;

pub fn think(sim: &mut Sim, i: usize, extra: &[Light]) {
    let sd = &senses::def().sight;
    let now = sim.now();
    let dark = sim.clock.dark();
    let sun = sim.clock.sun();
    let me = &sim.agents[i];
    let (eye, eye_z, yaw, indoor) = (me.body.p, me.body.z + me.body.eye(), me.body.yaw, me.body.indoor);
    let mut aware = me.mind.aware.clone();
    for (j, o) in sim.agents.iter().enumerate() {
        if j == i || !o.present || o.body.indoor != indoor {
            continue;
        }
        let d = geom::dist(eye, o.body.p);
        let entry = aware.entry(o.id).or_insert(0.0);
        let inside_ok = indoor.is_none_or(|b| d <= sd.indoor_m && senses::indoor_clear(&sim.map, b, eye, o.body.p));
        let seen = if d <= sd.reach_m && inside_ok {
            let lux = sim.senses.light(o.body.p, o.body.z, sun, extra);
            let s = Seen { p: o.body.p, z: o.body.z, height: o.body.t.height, size: o.body.t.height.min(o.body.t.length), gait: o.body.gait, indoor: o.body.indoor };
            sim.senses.sight(&sim.solids, eye, eye_z, yaw, &me.body.t, &s, lux)
        } else {
            0.0
        };
        *entry = if seen > 0.0 { *entry + seen * sd.rate * sd.think_s } else { (*entry - sd.forget * sd.think_s).max(0.0) };
    }
    for n in &sim.noises {
        if n.by == me.id {
            continue;
        }
        let level = Senses::level(n.db, n.p, n.indoor, eye, indoor);
        if Senses::heard(level, &me.body.t, indoor.is_some(), dark) > 0.0 {
            *aware.entry(n.by).or_insert(0.0) += def().threat.heard;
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
    if let Some(h) = sim.agents[i].home.filter(|_| sim.agents[i].body.t.person) {
        sim.homes[h].seen.clear();
    }
    let wild = sim.agents[i].role.is_empty() && sim.agents[i].body.t.kind != PERSON;
    if wild {
        fear(sim, i, now);
    } else {
        reaction(sim, i, now);
    }
}

/// the body this one knows of (awareness at 1 or more) that it fears most closely, and how far
fn feared(sim: &Sim, i: usize) -> Option<(usize, f64)> {
    let me = &sim.agents[i];
    let th = &def().threat;
    me.mind
        .aware
        .iter()
        .filter(|(_, a)| **a >= 1.0)
        .filter_map(|(id, _)| {
            let j = *id as usize;
            let o = sim.agents.get(j)?;
            let d = geom::dist(me.body.p, o.body.p);
            let person = o.body.t.kind == PERSON;
            let pet = o.role == "dog" || o.role == "cat";
            ((person && d <= me.body.t.flight) || (pet && d <= th.pet_m)).then_some((j, d))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
}

fn fear(sim: &mut Sim, i: usize, now: f64) {
    let th = &def().threat;
    match feared(sim, i) {
        Some((j, d)) => {
            let was = sim.agents[i].mind.threat;
            let a = &mut sim.agents[i];
            a.mind.threat = Some(j as u32);
            a.mind.hide_until = now + th.hide_s;
            let cornered = d <= th.corner_m && a.body.t.defence != "flee";
            if cornered && now >= a.mind.defence_until {
                a.mind.defence_until = now + th.defence_s;
            }
            // the kingdom remembers where it was frightened
            if let (Some(k), Some(Target::Thing(t))) = (a.kingdom, a.mind.target.clone()) {
                sim.shun[k].insert(t, now + th.shun_h * crate::clock::Clock::hour_secs());
            }
            if was.is_none() {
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

fn reaction(sim: &mut Sim, i: usize, now: f64) {
    let th = &def().threat;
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
    let pick = me.mind.aware.iter().filter(|(_, a)| **a >= 1.0).find_map(|(id, _)| {
        let o = sim.agents.get(*id as usize)?;
        let row = crate::world::reacts().iter().find(|r| {
            names(&r.who, &me.body.t.kind, &me.role)
                && names(&r.to, &o.body.t.kind, &o.role)
                && r.own_m.is_none_or(|m| home.is_some_and(|h| geom::dist(h, o.body.p) <= m))
        })?;
        Some(Reaction { does: row.does.clone(), at: *id, until: now + th.react_s })
    });
    if let Some(r) = &pick {
        if me.mind.react.as_ref().is_none_or(|x| x.at != r.at || x.does != r.does) {
            let s = format!("{} {}s {}", me.name, r.does, sim.agents[r.at as usize].name);
            sim.note(s);
        }
    }
    sim.agents[i].mind.react = pick;
}
