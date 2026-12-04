use crate::core::ids::EntityId;
use crate::core::{DT, TICKS_PER_SECOND};
use crate::map::{MapData, Vec2};
use crate::world::{Body, Shared};

use super::super::plan::{ActKind, DriveEnd};
use super::super::{dist, HumansState, Life, Posture, Presence};
use super::ai::{follow, glide};
use super::things::report_mess;
use super::{kind_of, life, life_mut, mind_mut, norm, plan_acts, pos_of, say, set_presence, PeopleEvent, Reaction, Who, ROAD_CREEP_MS, ROAD_LOOK_M, ROAD_STOP_M, ROAD_WAIT_S, WAYPOINT_M};

pub(super) fn walk_path(pos: Vec2, path: &mut Vec<Vec2>, step: f32) -> (Vec2, bool) {
    let (mut p, mut left) = (pos, step);
    while let Some(&q) = path.first() {
        let d = dist(p, q);
        if d <= left {
            p = q;
            left -= d;
            path.remove(0);
        } else {
            return (p + (q - p) * (left / d), false);
        }
    }
    (p, true)
}

pub(crate) fn presence_of(l: &Life) -> Presence {
    match l.posture {
        Posture::Away | Posture::InCar { .. } => Presence::Away,
        _ if l.inside.is_some() => Presence::Indoors,
        _ => Presence::Outside,
    }
}

pub(in crate::humans) fn standing_height(map: &MapData, p: Vec2, inside: Option<u32>) -> f32 {
    inside.and_then(|bi| map.interiors.iter().find(|i| i.building == bi)).and_then(|i| i.levels.iter().filter(|l| l.kind == crate::map::LevelKind::Storey).map(|l| l.floor_z).min_by(f32::total_cmp)).unwrap_or_else(|| map.walking_height(p))
}

pub(super) fn set_pos(shared: &mut Shared, id: EntityId, p: Vec2, facing: Vec2) {
    let z = standing_height(shared.movers.world.map(), p, None);
    let b = shared.bodies.entry(id).or_insert_with(|| Body::at(p, facing));
    b.pos = p;
    b.heading = facing;
    b.z = z;
}

fn horizon_s(st: &HumansState) -> f32 {
    (st.plan.daylight.len().max(1) as f32) * 86_400.0
}

fn now_in_lap(st: &HumansState, l: &Life) -> f32 {
    st.plan_s() - l.lap as f32 * horizon_s(st)
}

pub(super) fn routine(st: &mut HumansState, shared: &mut Shared, w: Who) {
    let tick = shared.tick;
    let k = kind_of(st, w);
    let horizon = horizon_s(st);
    {
        let n = plan_acts(st, w).len();
        let lap_end = (life(st, w).lap + 1) as f32 * horizon;
        if life(st, w).act >= n && st.plan_s() >= lap_end {
            let l = life_mut(st, w);
            l.lap += 1;
            l.act = 0;
            l.act_began = None;
        }
    }
    let now = now_in_lap(st, life(st, w));
    let acts = plan_acts(st, w);
    let n = acts.len();
    let a = life(st, w).act;
    if a >= n {
        life_mut(st, w).speed = 0.0;
        return;
    }
    let next_due = acts.get(a + 1).map(|x| x.at_s as f32 <= now).unwrap_or(false);
    if life(st, w).act_began.is_none() {
        let act = &acts[a];
        if (act.at_s as f32) > now {
            let l = life_mut(st, w);
            l.speed = 0.0;
            l.head_deg *= 0.9;
            return;
        }
        let (what, why) = (act.kind.label(), act.why.clone());
        let same_seat = matches!(act.kind, ActKind::Sit { seat: s, .. } if matches!(life(st, w).posture, Posture::Sitting { seat } if seat == s));
        let l = life_mut(st, w);
        l.act_began = Some(tick);
        l.seg = 0;
        l.act_t = 0.0;
        l.stuck_s = 0.0;
        l.last_d = f32::MAX;
        if let Posture::Sitting { .. } = l.posture {
            if !same_seat {
                l.posture = Posture::Standing;
                l.rise_left = k.rx.rise_s;
            }
        }
        say(st, tick, PeopleEvent::ActStarted { who: k.id, act: a, what, why });
        if life(st, w).rise_left > 0.0 {
            return;
        }
    }
    let kind = plan_acts(st, w)[a].kind.clone();
    let mut done = false;
    match kind {
        ActKind::Walk { path, inside } => {
            let seg = life(st, w).seg.min(path.len());
            let mut rest: Vec<Vec2> = path[seg..].to_vec();
            let before = rest.len();
            life_mut(st, w).posture = Posture::Standing;
            let fin = if inside.is_some() {
                life_mut(st, w).inside = inside;
                glide(st, shared, w, &mut rest, k.walk)
            } else {
                life_mut(st, w).inside = None;
                follow(st, shared, w, &mut rest, false)
            };
            let l = life_mut(st, w);
            l.seg += before - rest.len();
            l.head_deg *= 0.85;
            done = fin;
        }
        ActKind::Stay { pos, facing, inside, .. } => {
            {
                let l = life_mut(st, w);
                l.posture = Posture::Standing;
                l.inside = inside;
            }
            if inside.is_some() {
                let mut rest = vec![pos];
                glide(st, shared, w, &mut rest, k.walk);
            } else {
                let here = pos_of(shared, k.id);
                if dist(here, pos) > WAYPOINT_M {
                    let mut rest = vec![pos];
                    follow(st, shared, w, &mut rest, false);
                } else {
                    let l = life_mut(st, w);
                    l.speed = 0.0;
                    l.facing = norm(facing);
                }
            }
            life_mut(st, w).head_deg *= 0.9;
            done = next_due;
        }
        ActKind::Sit { seat, ref glances } => {
            let t = &st.plan.things[seat as usize];
            let (sp, sf, radius) = (t.pos, norm(t.facing), t.radius_m);
            let began = life(st, w).act_began.unwrap_or(tick);
            life_mut(st, w).inside = None;
            let here = pos_of(shared, k.id);
            if dist(here, sp) > radius + 0.45 && !matches!(life(st, w).posture, Posture::Sitting { .. }) {
                let approach = [sf.perp(), -sf.perp(), sf].into_iter().map(|v| sp + v * (radius + 0.35)).filter(|p| st.plan.grid.walkable(*p)).min_by(|a, b| dist(here, *a).total_cmp(&dist(here, *b)));
                let mut rest = approach.into_iter().collect();
                follow(st, shared, w, &mut rest, false);
            } else {
                shared.movers.park(k.id);
                set_pos(shared, k.id, sp, sf);
                let l = life_mut(st, w);
                l.facing = sf;
                l.posture = Posture::Sitting { seat };
                l.speed = 0.0;
                let cycle = glances.iter().map(|g| g.after_s + g.hold_s).fold(0.0_f32, f32::max) + 4.0;
                let s = ((tick - began) as f32 * DT) % cycle.max(1.0);
                let want = glances.iter().find(|g| s >= g.after_s && s < g.after_s + g.hold_s).map_or(0.0, |g| g.yaw_deg);
                let rate = 90.0 * DT;
                l.head_deg += (want - l.head_deg).clamp(-rate, rate);
            }
            done = next_due;
        }
        ActKind::OpenGarage { door } => {
            life_mut(st, w).speed = 0.0;
            if st.doors[door as usize].1 < 1.0 {
                st.doors[door as usize].1 = 1.0;
            }
            done = st.doors[door as usize].0 >= 1.0;
        }
        ActKind::CloseGarage { door } => {
            life_mut(st, w).speed = 0.0;
            st.doors[door as usize].1 = 0.0;
            done = st.doors[door as usize].0 <= 0.0;
        }
        ActKind::EnterCar { car } => {
            let l = life_mut(st, w);
            l.act_t += DT;
            l.speed = 0.0;
            if l.act_t >= 1.5 {
                l.posture = Posture::InCar { car };
                l.inside = None;
                shared.movers.park(k.id);
                if let Who::Person(i) = w {
                    st.cars[car as usize].driver = Some(st.humans[i].resident);
                }
                done = true;
            }
        }
        ActKind::ExitCar { car } => {
            life_mut(st, w).act_t += DT;
            if life(st, w).act_t >= 1.5 {
                let c = &st.cars[car as usize];
                let side = c.heading.perp();
                let at = c.pos + side * 1.3;
                let p = shared.movers.place(k.id, at).unwrap_or(at);
                set_pos(shared, k.id, p, side);
                let l = life_mut(st, w);
                l.facing = side;
                l.posture = Posture::Standing;
                st.cars[car as usize].driver = None;
                done = true;
            }
        }
        ActKind::Drive { car, ref route, end } => {
            let first = life(st, w).act_t == 0.0;
            life_mut(st, w).act_t += DT;
            let (half, long) = {
                let p = &st.plan.cars[car as usize];
                (p.width_m * 0.5, p.length_m * 0.5)
            };
            let c = &st.cars[car as usize];
            let room = if c.away { None } else { shared.movers.in_road(c.pos, c.heading, half, long + ROAD_LOOK_M).map(|s| (s - long - ROAD_STOP_M).max(0.0)) };
            let waited = life(st, w).stuck_s;
            life_mut(st, w).stuck_s = if room.is_some_and(|r| r < 0.3) { waited + DT } else { 0.0 };
            let c = &mut st.cars[car as usize];
            c.away = false;
            if first {
                c.seg = 0;
            }
            let mut fin = c.seg >= route.len();
            if !fin {
                let tgt = route[c.seg];
                let d = dist(c.pos, tgt.p);
                let v_cap = tgt.v_max.max(1.0);
                let stop_v = (2.0 * 2.5 * d).sqrt().max(1.0);
                let want = if c.seg + 1 == route.len() { v_cap.min(stop_v) } else { v_cap.min(route[c.seg + 1].v_max.max(1.0).max(stop_v.min(v_cap))) };
                let want = room.map_or(want, |r| want.min(if waited > ROAD_WAIT_S { ROAD_CREEP_MS } else { (2.0 * 2.5 * r).sqrt() }));
                c.speed = if c.speed < want { (c.speed + 2.5 * DT).min(want) } else { (c.speed - 4.0 * DT).max(want) };
                let mut step = c.speed * DT;
                while step > 0.0 && c.seg < route.len() {
                    let q = route[c.seg].p;
                    let d = dist(c.pos, q);
                    if d <= step {
                        step -= d;
                        if d > 1e-4 {
                            let dir = norm(q - c.pos);
                            if dir.dot(c.heading) > -0.2 { c.heading = dir; }
                        }
                        c.pos = q;
                        c.seg += 1;
                    } else {
                        let dir = norm(q - c.pos);
                        c.pos = c.pos + dir * step;
                        if dir.dot(c.heading) > -0.2 { c.heading = norm(c.heading.lerp(dir, (DT * 4.0).min(1.0))); }
                        step = 0.0;
                    }
                }
                fin = c.seg >= route.len();
            }
            let (cp, ch, cs) = (c.pos, c.heading, c.speed);
            set_pos(shared, k.id, cp, ch);
            life_mut(st, w).speed = cs;
            if fin {
                let c = &mut st.cars[car as usize];
                c.speed = 0.0;
                match end {
                    DriveEnd::Away => {
                        c.away = true;
                        life_mut(st, w).posture = Posture::Away;
                        say(st, tick, PeopleEvent::CarLeft { car });
                    }
                    DriveEnd::Park(p) => {
                        c.pos = p.pos();
                        c.heading = norm(p.heading());
                        say(st, tick, PeopleEvent::CarParked { car });
                    }
                    DriveEnd::Wait => {}
                }
                done = true;
            }
        }
        ActKind::Away => {
            shared.movers.park(k.id);
            let l = life_mut(st, w);
            l.posture = Posture::Away;
            l.speed = 0.0;
            done = next_due;
        }
    }
    if done {
        let here = pos_of(shared, k.id);
        let l = life_mut(st, w);
        l.act += 1;
        l.act_began = None;
        l.seg = 0;
        l.act_t = 0.0;
        l.anchor = here;
    }
}

pub(crate) fn settle(st: &mut HumansState, shared: &mut Shared, elapsed_s: u32) {
    let (from, to) = (st.plan_s(), elapsed_s as f32);
    if to > from {
        let horizon = horizon_s(st);
        for i in 0..st.humans.len() {
            let r = &st.plan.residents[st.humans[i].resident as usize];
            let out = r.plan.iter().any(|a| {
                let t = a.at_s as f32;
                let in_span = (0..=((to / horizon) as u32 + 1)).any(|lap| {
                    let tt = t + lap as f32 * horizon;
                    tt > from && tt <= to
                });
                in_span && matches!(a.kind, ActKind::Stay { inside: None, .. } | ActKind::Sit { .. } | ActKind::Walk { inside: None, .. })
            });
            if !out {
                continue;
            }
            let hh = st.humans[i].household;
            let Some(prop) = st.households.get(hh).map(|h| h.property) else { continue };
            let messes: Vec<u32> = (0..st.things.len()).filter(|&ti| st.things[ti].mess && !st.things[ti].found && st.plan.things[ti].property.map(|x| x as usize) == Some(prop)).map(|ti| ti as u32).collect();
            for ti in messes {
                report_mess(st, shared, i, ti, false);
            }
        }
    }
    st.plan_tick = elapsed_s as u64 * TICKS_PER_SECOND as u64;
    st.eating.clear();
    st.noises.clear();
    let horizon = horizon_s(st);
    let whos: Vec<Who> = (0..st.humans.len()).map(Who::Person).chain((0..st.pets.len()).map(Who::Pet)).collect();
    for w in whos {
        let id = kind_of(st, w).id;
        let lap = (st.plan_s() / horizon).floor() as u32;
        let now = st.plan_s() - lap as f32 * horizon;
        let acts = plan_acts(st, w);
        let a = acts.iter().rposition(|x| x.at_s as f32 <= now).unwrap_or(0);
        let kind = acts.get(a).map(|x| x.kind.clone());
        let (pos, posture, inside, facing, seg) = match kind {
            Some(ActKind::Stay { pos, facing, inside, .. }) => (pos, Posture::Standing, inside, facing, 0),
            Some(ActKind::Walk { ref path, inside }) if !path.is_empty() => {
                let mut rest = path.clone();
                let dt_walk = (now - acts[a].at_s as f32).max(0.0);
                let (p, _) = walk_path(path[0], &mut rest, dt_walk * kind_of(st, w).walk);
                let f = rest.first().map(|&q| norm(q - p)).unwrap_or(life(st, w).facing);
                (p, Posture::Standing, inside, f, path.len().saturating_sub(rest.len()))
            }
            Some(ActKind::Sit { seat, .. }) => {
                let t = &st.plan.things[seat as usize];
                (t.pos, Posture::Sitting { seat }, None, t.facing, 0)
            }
            Some(ActKind::Away) | Some(ActKind::Drive { end: DriveEnd::Away, .. }) => (pos_of(shared, id), Posture::Away, None, life(st, w).facing, 0),
            _ => (pos_of(shared, id), Posture::Standing, life(st, w).inside, life(st, w).facing, 0),
        };
        {
            let l = life_mut(st, w);
            l.lap = lap;
            l.act = a;
            l.act_began = if seg > 0 { Some(shared.tick) } else { None };
            l.seg = seg;
            l.act_t = 0.0;
            l.reaction = Reaction::Routine;
            l.posture = posture;
            l.inside = inside;
            l.facing = norm(facing);
            l.head_deg = 0.0;
            l.anchor = pos;
            l.rise_left = 0.0;
        }
        let m = mind_mut(st, w);
        m.awareness.clear();
        m.unseen_s.clear();
        set_pos(shared, id, pos, norm(facing));
        if posture == Posture::Standing && inside.is_none() {
            let _ = shared.movers.place(id, pos);
        } else {
            shared.movers.park(id);
        }
        let p = presence_of(life(st, w));
        set_presence(st, w, p);
    }
    for (ci, c) in st.plan.cars.clone().iter().enumerate() {
        let away = st.humans.iter().any(|h| h.life.posture == Posture::Away && st.plan.residents[h.resident as usize].car == Some(ci as u32));
        let cs = &mut st.cars[ci];
        cs.pos = c.parking.pos();
        cs.heading = norm(c.parking.heading());
        cs.speed = 0.0;
        cs.away = away;
        cs.driver = None;
    }
    for d in st.doors.iter_mut() {
        *d = (0.0, 0.0);
    }
    super::seed_traffic(st, shared.clock.seconds_of_day());
}
