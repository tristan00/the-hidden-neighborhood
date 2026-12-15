//! One body step: ground movement in substeps with slide, step-up, gaps and doors; climbing up and
//! down what the body grips and mantling onto the top; jumps and falls with the landing verdict;
//! swimming across water; vaulting low obstacles at a run; getting up after a hurtful landing.

use super::solids::{Form, Owner, Probe, Solids};
use super::{def, Body, Event, Gait, Intent, Mode};
use crate::geom::{self, Pt};

fn probe(b: &Body, z: f64, enter: bool) -> Probe {
    Probe { r: b.t.radius, z0: z + b.t.step_up, z1: z + b.t.height, squeeze: b.t.squeeze, opens: b.t.person, enter: b.t.person && (enter || b.indoor.is_some()), indoor: b.indoor }
}

/// whether the body can stand on top of solid i (a roof, a perch, a top wide enough to walk)
fn standable(w: &Solids, b: &Body, i: usize) -> bool {
    let s = w.get(i);
    match &s.form {
        Form::Ring { .. } => true,
        _ => s.perch > 0.0 || s.width >= def().fence_top_share * b.t.length,
    }
}

/// move the body by d on the ground or in the air; returns events
fn slide(b: &mut Body, d: Pt, w: &Solids, intent: &Intent, ev: &mut Vec<Event>) {
    let mut d = d;
    for _ in 0..2 {
        let to = geom::add(b.p, d);
        match w.hit(to, &probe(b, b.z, intent.enter)) {
            None => {
                door_cross(b, to, w, ev);
                b.p = to;
                return;
            }
            Some(h) => {
                let s = w.get(h.solid);
                // pressing into it with jump/climb intent: climb what the kind grips, or jump onto what it can reach
                let pressing = geom::dot(intent.dir, h.normal) < 0.0;
                if b.mode == Mode::Ground && pressing && intent.jump && b.indoor.is_none() {
                    if b.t.can_grip(&s.grip) && h.top > b.z + b.t.step_up {
                        b.mode = Mode::Climb { solid: h.solid, normal: h.normal, up: true };
                        ev.push(Event::Climbing { solid: h.solid });
                        return;
                    }
                    if h.top - b.z <= b.t.reach_top {
                        b.vz = b.t.take_off(h.top - b.z + b.t.hip);
                        b.mode = Mode::Air;
                        b.peak = b.z;
                        return;
                    }
                }
                // a run at something low: vault over it to the far side if that is clear
                if b.mode == Mode::Ground && pressing && b.gait == Gait::Run && b.indoor.is_none() && h.top - b.z <= def().vault_share * b.t.height {
                    let over = geom::add(b.p, geom::mul(h.normal, -(b.t.radius * 2.0 + s.width + def().substep_m)));
                    if w.hit(over, &probe(b, b.z, false)).is_none() {
                        b.p = over;
                        ev.push(Event::Topped { solid: h.solid });
                        return;
                    }
                }
                ev.push(Event::Blocked { solid: h.solid });
                let into = geom::dot(d, h.normal);
                if into >= 0.0 {
                    // already moving away: a push out of the overlap
                    b.p = geom::add(b.p, geom::mul(h.normal, def().substep_m));
                    return;
                }
                d = geom::sub(d, geom::mul(h.normal, into));
            }
        }
    }
}

/// going in or out of a building through one of its doors
fn door_cross(b: &mut Body, to: Pt, w: &Solids, ev: &mut Vec<Event>) {
    if !b.t.person {
        return;
    }
    w.for_each_near(to, b.t.radius, |i| {
        let s = w.get(i);
        if let (Owner::Building(k), Form::Ring { ring, .. }) = (s.owner, &s.form) {
            let bb = s.bb;
            let in_bb = |p: Pt| p[0] >= bb[0] && p[0] <= bb[2] && p[1] >= bb[1] && p[1] <= bb[3];
            let was = in_bb(b.p) && geom::inside(b.p, ring);
            let now = in_bb(to) && geom::inside(to, ring);
            if was != now {
                if now && b.indoor != Some(k) {
                    b.indoor = Some(k);
                    ev.push(Event::Entered { building: k });
                } else if !now && b.indoor == Some(k) {
                    b.indoor = None;
                    ev.push(Event::Left { building: k });
                }
            }
        }
    });
}

/// put the body on what is under it; start a fall (or a climb down) when the floor drops away
fn settle(b: &mut Body, w: &Solids, ev: &mut Vec<Event>, intent: &Intent) {
    let (z, on) = w.floor(b.p, b.t.radius, b.z + b.t.step_up, b.indoor);
    if z < b.z - b.t.step_up {
        // stepping off a top: a climber goes down the side it grips, others fall
        if let Some(i) = b.on {
            let s = w.get(i);
            if b.t.can_grip(&s.grip) && !intent.jump {
                let normal = geom::norm(intent.dir);
                b.mode = Mode::Climb { solid: i, normal: if geom::len(normal) > 0.0 { normal } else { [1.0, 0.0] }, up: false };
                ev.push(Event::Climbing { solid: i });
                return;
            }
        }
        b.mode = Mode::Air;
        b.vz = 0.0;
        b.peak = b.z;
    } else {
        b.z = z;
        b.on = on;
    }
}

pub fn step(b: &mut Body, intent: &Intent, w: &Solids, dt: f64) -> Vec<Event> {
    let d = def();
    let mut ev = vec![];
    let gait = intent.gait.unwrap_or(if geom::len(intent.dir) > 0.0 { Gait::Walk } else { Gait::Still });
    let start = b.p;
    if geom::len(intent.dir) > 0.0 {
        b.yaw = geom::yaw_of(intent.dir);
    }
    b.out_of_water += dt;
    match b.mode {
        Mode::Ground | Mode::Swim => {
            let wet = w.in_water(b.p) && b.indoor.is_none();
            if wet != (b.mode == Mode::Swim) {
                b.mode = if wet { Mode::Swim } else { Mode::Ground };
                if wet {
                    ev.push(Event::Splash);
                }
            }
            if wet {
                b.out_of_water = 0.0;
            }
            b.gait = gait;
            let share = if wet { d.swim_share } else { 1.0 };
            let v = geom::mul(intent.dir, b.gait_speed(gait) * share);
            let dist = geom::len(v) * dt;
            let n = (dist / d.substep_m).ceil().max(1.0) as usize;
            for _ in 0..n {
                let step = geom::mul(v, dt / n as f64);
                // water a body cannot swim is a wall to it
                if !b.t.swim && w.in_water(geom::add(b.p, step)) && b.indoor.is_none() {
                    break;
                }
                slide(b, step, w, intent, &mut ev);
                if b.mode != Mode::Ground && b.mode != Mode::Swim {
                    break;
                }
                settle(b, w, &mut ev, intent);
                if b.mode != Mode::Ground && b.mode != Mode::Swim {
                    break;
                }
            }
        }
        Mode::Climb { solid, normal, up } => {
            let s = w.get(solid);
            let speed = d.climb_share * b.t.walk;
            b.gait = Gait::Walk;
            if intent.drop || (up && geom::dot(intent.dir, normal) > 0.0) {
                b.mode = Mode::Air;
                b.peak = b.z;
                b.vz = 0.0;
            } else if up {
                b.z += speed * dt;
                let top = match s.owner {
                    Owner::Building(_) => Solids::roof_z(s, b.p).min(s.top),
                    _ => s.top,
                };
                if b.z >= top {
                    // over the top: onto it when it holds the body, else down the far side
                    let over = if standable(w, b, solid) { b.t.radius + d.substep_m } else { b.t.radius * 2.0 + s.width };
                    b.p = geom::add(b.p, geom::mul(normal, -over));
                    b.z = top;
                    b.peak = top;
                    ev.push(Event::Topped { solid });
                    if standable(w, b, solid) {
                        b.mode = Mode::Ground;
                        b.on = Some(solid);
                    } else {
                        b.mode = Mode::Air;
                        b.vz = 0.0;
                    }
                }
            } else {
                b.z -= speed * dt;
                let floor = w.ground(b.p).max(w.floor(b.p, b.t.radius, b.z, b.indoor).0);
                if b.z <= floor {
                    b.z = floor;
                    b.mode = Mode::Ground;
                    b.on = None;
                    // step clear of the wall
                    b.p = geom::add(b.p, geom::mul(normal, b.t.radius));
                }
            }
        }
        Mode::Recover { left } => {
            b.gait = Gait::Still;
            b.mode = if left > dt { Mode::Recover { left: left - dt } } else { Mode::Ground };
        }
        Mode::Air => {
            b.vz -= d.gravity * dt;
            b.z += b.vz * dt;
            b.peak = b.peak.max(b.z);
            let v = geom::mul(intent.dir, b.gait_speed(gait.max_moving()));
            let dist = geom::len(v) * dt;
            let n = (dist / d.substep_m).ceil().max(1.0) as usize;
            for _ in 0..n {
                let step = geom::mul(v, dt / n as f64);
                let to = geom::add(b.p, step);
                match w.hit(to, &probe(b, b.z, intent.enter)) {
                    None => b.p = to,
                    Some(h) => {
                        let into = geom::dot(step, h.normal);
                        if into < 0.0 {
                            b.p = geom::add(b.p, geom::sub(step, geom::mul(h.normal, into)));
                        }
                    }
                }
            }
            let (floor, on) = w.floor(b.p, b.t.radius, b.z.max(b.peak), b.indoor);
            if b.z <= floor && b.vz <= 0.0 {
                let drop = b.peak - floor;
                let hurt = ((drop - b.t.safe_drop) / (b.t.safe_drop * d.fatal_drops)).clamp(0.0, 1.0);
                b.z = floor;
                b.on = on;
                b.vz = 0.0;
                b.mode = if hurt > 0.0 { Mode::Recover { left: d.recover_s * hurt } } else { Mode::Ground };
                ev.push(Event::Landed { drop, hurt });
            }
        }
    }
    b.speed = geom::dist(start, b.p) / dt;
    ev
}

impl Gait {
    /// in the air a body keeps the speed it left the ground with: still counts as walking
    fn max_moving(self) -> Gait {
        if self == Gait::Still {
            Gait::Walk
        } else {
            self
        }
    }
}
