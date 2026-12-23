use super::solids::{Form, Owner, Probe, Solid, Solids};
use super::{def, Body, Event, Gait, Intent, Mode, MotionMods};
use crate::geom::{self, Pt};

pub const VEL_DECAY: f64 = 8.5;

fn probe_with_height(b: &Body, z: f64, enter: bool, h: f64) -> Probe {
    Probe {
        r: b.t.radius,
        z0: z + b.t.step_up,
        z1: z + h,
        squeeze: b.t.squeeze,
        opens: b.t.person,
        enter: enter || b.indoor.is_some() || b.gait == Gait::Sneak,
        indoor: b.indoor,
    }
}

fn probe(b: &Body, z: f64, enter: bool) -> Probe {
    probe_with_height(b, z, enter, b.collider_height())
}

fn hop_blocker(b: &Body, w: &Solids, dir: Pt, hop_h: f64, travel: f64) -> Option<usize> {
    let len = geom::len(dir);
    if len <= 0.05 {
        return None;
    }
    let u = geom::mul(dir, 1.0 / len);
    let mid = geom::add(b.p, geom::mul(u, travel * 0.5));
    let n = (travel / (b.t.radius * 0.75).max(0.05)).ceil().clamp(2.0, 48.0) as usize;
    let mut hit = None;
    w.for_each_near_in(mid, travel * 0.5 + b.t.radius, b.indoor, |si| {
        let s = w.get(si);
        if hit.is_some() || matches!(s.owner, Owner::FloorSlab(..) | Owner::Stair(..) | Owner::InnerWall(..)) || s.top - b.z <= hop_h || s.base > b.z + b.t.height {
            return;
        }
        let crosses = (0..=n).any(|k| {
            let p = geom::add(b.p, geom::mul(u, travel * k as f64 / n as f64));
            let (q, d, _) = w.closest_surface(si, p);
            let to = geom::sub(q, b.p);
            d <= b.t.radius && geom::dot(to, u) > 0.3 * geom::len(to)
        });
        if crosses {
            hit = Some(si);
        }
    });
    hit
}

pub fn can_climb_solid(b: &Body, s: &Solid) -> bool {
    if !b.t.can_grip(s.grip) {
        return false;
    }
    if s.load_kg > 0.0 && b.t.mass > s.load_kg {
        return false;
    }
    match s.grip {
        "pipe" => {
            if s.smooth_pipe {
                b.t.mass <= 8.0
            } else {
                b.t.mass <= 40.0
            }
        }
        "rough" => b.t.mass <= 8.0,
        "trunk" => b.t.mass <= 16.0,
        "mesh" | "rails" => b.t.mass <= 14.0,
        _ => true,
    }
}

fn climb_speed_mult(s: &Solid) -> f64 {
    if s.smooth_pipe {
        0.65
    } else {
        1.0
    }
}

fn standable(w: &Solids, b: &Body, i: usize) -> bool {
    let s = w.get(i);
    match s.owner {
        Owner::Wire(_) => b.t.can_fly || (b.t.mass <= 4.5 && (b.t.can_grip("pipe") || b.t.can_grip("trunk"))),
        Owner::Stair(..) | Owner::Steps(_) | Owner::Bridge(_) | Owner::Porch(_) | Owner::Furniture(..) => true,
        _ => match &s.form {
            Form::Ring { .. } => true,
            _ => s.perch > 0.0 || s.width >= def().fence_top_share * b.t.length,
        },
    }
}

fn clear_spot_near(w: &Solids, b: &Body, cand: Pt, z: f64, enter: bool) -> Option<Pt> {
    let pr = probe(b, z, enter);
    if w.hit(cand, &pr).is_none() {
        return Some(cand);
    }
    if let Some(h) = w.hit(cand, &pr) {
        let nudged = geom::add(cand, geom::mul(h.normal, h.pen + 0.02));
        if w.hit(nudged, &pr).is_none() {
            return Some(nudged);
        }
    }
    for &scale in &[0.75, 1.5, 2.5] {
        let r = b.t.radius * scale + 0.05;
        for k in 0..8 {
            let a = std::f64::consts::TAU * (k as f64) / 8.0;
            let p = [cand[0] + a.cos() * r, cand[1] + a.sin() * r];
            if w.hit(p, &pr).is_none() {
                return Some(p);
            }
        }
    }
    None
}

fn depenetrate(b: &mut Body, w: &Solids, enter: bool) {
    if matches!(b.mode, Mode::Climb { .. }) {
        return;
    }
    if b.indoor.is_none() && (w.in_drain(b.p, b.z) || w.in_burrow(b.p, b.z)) {
        return;
    }
    let outdoor = b.indoor.is_none();
    for _ in 0..4 {
        let pr = probe(b, b.z, enter);
        let Some(h) = w.hit(b.p, &pr) else { break };
        let s = w.get(h.solid);
        if outdoor && matches!(s.owner, Owner::Element(_)) && s.width < 0.25 {
            break;
        }
        let step = h.pen + 0.002;
        let cand = geom::add(b.p, geom::mul(h.normal, step));
        if outdoor && crosses_into_building(b, w, b.p, cand, &pr) {
            break;
        }
        if outdoor && !matches!(s.owner, Owner::Building(_)) && w.hit(cand, &pr).is_some_and(|nh| matches!(w.get(nh.solid).owner, Owner::Building(_))) {
            break;
        }
        b.p = cand;
    }
}

pub fn push_clear(b: &mut Body, delta: Pt, w: &Solids) {
    let dist = geom::len(delta);
    if dist < 1e-6 {
        return;
    }
    let step_lim = (b.t.radius * 0.5).max(def().substep_m);
    let n = (dist / step_lim).ceil().max(1.0) as usize;
    let inc = geom::mul(delta, 1.0 / n as f64);
    for _ in 0..n {
        let next = geom::add(b.p, inc);
        if w.hit(next, &probe(b, b.z, false)).is_none() {
            b.p = next;
        } else {
            break;
        }
    }
    depenetrate(b, w, false);
    let (fz, on) = w.floor_for_body(b.p, b.t.radius, b.z + b.t.step_up, b.indoor, b.on, b.t.person);
    if fz >= b.z - b.t.step_up {
        b.z = fz;
        b.on = on;
    }
}

fn snap_climb_contact(b: &Body, w: &Solids, solid: usize, fallback_n: Pt) -> (Pt, Pt) {
    let s = w.get(solid);
    let offset = match s.owner {
        Owner::Tree(_) => b.t.radius * 0.35 + 0.02,
        _ => b.t.radius * 0.45,
    };
    match &s.form {
        Form::Disc { c, r } => {
            let r_eff = if matches!(s.owner, Owner::Tree(_)) {
                let frac = ((b.z - s.base) / (s.top - s.base).max(1.0)).clamp(0.0, 1.0);
                (r * (1.0 - 0.45 * frac)).max(0.06)
            } else {
                *r
            };
            let diff = geom::sub(b.p, *c);
            let dl = geom::len(diff);
            let n = if dl > 1e-6 {
                [diff[0] / dl, diff[1] / dl]
            } else if geom::len(fallback_n) > 1e-6 {
                geom::norm(fallback_n)
            } else {
                [1.0, 0.0]
            };
            (geom::add(*c, geom::mul(n, r_eff + offset)), n)
        }
        _ => {
            let (q, _, n_out) = w.closest_surface(solid, b.p);
            let n = if geom::len(n_out) > 1e-6 { n_out } else { fallback_n };
            (geom::add(q, geom::mul(n, offset)), n)
        }
    }
}

const BURROW_SLIDE_RAD: [f64; 4] = [0.0, 0.5, 0.9, 1.25];

fn slide(b: &mut Body, d: Pt, w: &Solids, intent: &Intent, mods: MotionMods, ev: &mut Vec<Event>, allow_transitions: bool) -> bool {
    let d_orig = d;
    let d_len = geom::len(d_orig);
    let mut d = d;
    let reach = b.t.step_up + 0.35;
    let was_drain = b.indoor.is_none() && w.in_drain(b.p, b.z);
    let was_burrow = b.indoor.is_none() && !was_drain && w.in_burrow(b.p, b.z);
    if was_drain {
        let to = geom::add(b.p, d);
        let surf = w.ground(to);
        if let Some((df, dc, _)) = w.drain_span(b.t.squeeze, b.t.length, b.t.swim, to, b.z, reach, intent.drop) {
            if df + b.t.squeeze <= dc + 0.08 {
                b.p = to;
                return true;
            }
        }
        if b.z >= surf - reach - 0.15 {
            if let Some(clear_p) = clear_spot_near(w, b, to, surf, intent.enter) {
                b.p = clear_p;
                b.z = w.ground(clear_p);
                b.on = None;
                return true;
            }
        }
        return false;
    }
    if was_burrow {
        let to = geom::add(b.p, d);
        let surf = w.ground(to);
        for ang in BURROW_SLIDE_RAD {
            for side in [1.0, -1.0] {
                let (sa, ca) = (ang * side).sin_cos();
                let dd = geom::mul([d[0] * ca - d[1] * sa, d[0] * sa + d[1] * ca], ca);
                let to = geom::add(b.p, dd);
                if let Some((bf, _bc)) = w.burrow_span(b.t.squeeze, to, b.z, reach + 0.45, true) {
                    b.p = to;
                    b.z = bf;
                    b.on = None;
                    return true;
                }
                if ang == 0.0 {
                    break;
                }
            }
        }
        if b.z >= surf - reach - 0.25 {
            let mut exit_to = to;
            if !b.t.person && b.t.length >= 0.45 {
                if let Some(db) = w.den_burrows.iter().find(|db| !db.is_box && geom::dist(b.p, db.mouth) <= 0.55) {
                    let step_out = (b.t.length * 0.65).clamp(0.35, 0.55);
                    let front = geom::add(db.mouth, geom::mul(db.facing, step_out));
                    if geom::dot(geom::sub(to, db.mouth), db.facing) >= -0.15 {
                        exit_to = front;
                    }
                }
            }
            if let Some(clear_p) = clear_spot_near(w, b, exit_to, w.ground(exit_to), intent.enter) {
                b.p = clear_p;
                b.z = w.ground(clear_p);
                b.on = None;
                return true;
            }
        }
        return false;
    }
    let mut prev_normal: Option<Pt> = None;
    let mut emitted_blocked = false;
    for _ in 0..6 {
        if geom::len(d) < 1e-7 {
            break;
        }
        let to = geom::add(b.p, d);
        let cur_pr = probe(b, b.z, intent.enter);
        match w.hits_top2(to, &cur_pr) {
            (None, _) => {
                if crosses_into_building(b, w, b.p, to, &cur_pr) {
                    if !emitted_blocked {
                        if let Some(bid) = crossed_building_solid(b, w, b.p, to, &cur_pr) {
                            ev.push(Event::Blocked { solid: bid });
                        }
                    }
                    return false;
                }
                door_cross(b, to, w, ev, intent.enter);
                b.p = to;
                return true;
            }
            (Some(h), second) => {
                let s = w.get(h.solid);
                let pressing = geom::dot(intent.dir, h.normal) < -0.1;
                let auto_latch = !intent.jump
                    && b.mode == Mode::Ground
                    && geom::len(intent.dir) > 0.1
                    && geom::dot(geom::norm(intent.dir), h.normal) < -0.65
                    && h.top > b.z + b.t.step_up + 0.6
                    && (matches!(s.owner, Owner::Tree(_))
                        || (matches!(s.owner, Owner::Prop(_) | Owner::Element(_)) && matches!(s.form, Form::Disc { .. })));
                if allow_transitions && matches!(b.mode, Mode::Ground | Mode::Air) && ((pressing && intent.jump) || auto_latch) {
                    if can_climb_solid(b, s) && h.top > b.z + b.t.step_up {
                        let (cp, cn) = snap_climb_contact(b, w, h.solid, h.normal);
                        b.p = cp;
                        b.yaw = geom::yaw_of(geom::mul(cn, -1.0));
                        b.vz = 0.0;
                        b.vel = [0.0, 0.0];
                        b.on = None;
                        b.mode = Mode::Climb { solid: h.solid, normal: cn, up: true };
                        ev.push(Event::Climbing { solid: h.solid });
                        return false;
                    }
                    if intent.jump && b.mode == Mode::Ground && (!b.t.person || !matches!(s.owner, Owner::Prop(_) | Owner::Tree(_) | Owner::Parked(_) | Owner::Vehicle(_) | Owner::Barrier(_))) {
                        let run_bonus = (b.run_up_m / 3.0).clamp(0.0, 1.0);
                        let jump_reach = b.t.reach_top * mods.jump_mult * (1.0 + 0.06 * run_bonus);
                        if h.top - b.z <= jump_reach {
                            let max_vz = (2.0 * def().gravity * jump_reach).sqrt();
                            b.vz = b.t.take_off(h.top - b.z + b.t.hip).min(max_vz);
                            if run_bonus > 0.0 && geom::len(intent.dir) > 0.0 {
                                let boost = 0.25 * run_bonus * b.t.run * mods.run_mult;
                                b.vel = geom::add(b.vel, geom::mul(geom::norm(intent.dir), boost));
                            }
                            b.run_up_m = 0.0;
                            b.mode = Mode::Air;
                            b.peak = b.z;
                            return false;
                        }
                    }
                }
                let vault_lim = (def().vault_share * b.t.height).max(b.t.step_up + 0.18).min(b.t.reach_top);
                let hedge_block = b.t.person && matches!(s.owner, Owner::Barrier(_)) && (s.width >= 0.45 || s.gap > 0.0);
                if allow_transitions && !hedge_block && (!b.t.person || !matches!(s.owner, Owner::Prop(_) | Owner::Tree(_) | Owner::Parked(_) | Owner::Vehicle(_))) && b.mode == Mode::Ground && pressing && b.gait == Gait::Run && h.top - b.z <= vault_lim {
                    let (q, _, _) = w.closest_surface(h.solid, b.p);
                    let over = geom::add(q, geom::mul(h.normal, -(s.width + b.t.radius + def().substep_m)));
                    let (to_z, _) = w.floor_for_body(over, b.t.radius, b.z + b.t.step_up, b.indoor, None, b.t.person);
                    let mid = geom::lerp(b.p, over, 0.5);
                    let land_ok = w.hit(over, &probe(b, b.z, false)).is_none()
                        && w.hit(over, &probe(b, to_z, false)).is_none()
                        && w.hit(mid, &probe(b, h.top + 0.02, false)).is_none();
                    if land_ok {
                        let dist = geom::dist(b.p, over);
                        let dur = (0.18 + 0.35 * dist).clamp(0.18, 0.65);
                        b.mode = Mode::Vault { from: b.p, to: over, from_z: b.z, to_z, t: 0.0, dur, solid: h.solid };
                        return false;
                    }
                }
                if !emitted_blocked {
                    ev.push(Event::Blocked { solid: h.solid });
                    emitted_blocked = true;
                }
                if let Some(cur) = w.hit(b.p, &cur_pr) {
                    let cand = geom::add(b.p, geom::mul(cur.normal, cur.pen + 0.002));
                    if b.indoor.is_some()
                        || (!crosses_into_building(b, w, b.p, cand, &cur_pr)
                            && !w.hit(cand, &cur_pr).is_some_and(|nh| matches!(w.get(nh.solid).owner, Owner::Building(_))))
                    {
                        b.p = cand;
                    }
                }
                let into = geom::dot(d, h.normal);
                if into >= 0.0 {
                    let cand = geom::add(b.p, geom::mul(h.normal, (h.pen + 0.002).min(b.t.radius + 0.05)));
                    if b.indoor.is_some()
                        || (!crosses_into_building(b, w, b.p, cand, &cur_pr)
                            && !w.hit(cand, &cur_pr).is_some_and(|nh| matches!(w.get(nh.solid).owner, Owner::Building(_))))
                    {
                        b.p = cand;
                    }
                    continue;
                }
                d = geom::sub(d, geom::mul(h.normal, into));
                if let Some(h2) = second {
                    if geom::dot(h.normal, h2.normal) < 0.85 {
                        let comb_raw = geom::add(h.normal, h2.normal);
                        let comb_len = geom::len(comb_raw);
                        if comb_len > 1e-4 {
                            let n_comb = geom::mul(comb_raw, 1.0 / comb_len);
                            let into2 = geom::dot(d, h2.normal);
                            if into2 < 0.0 {
                                d = geom::sub(d, geom::mul(h2.normal, into2));
                            }
                            let into_c = geom::dot(d, n_comb);
                            if into_c < 0.0 {
                                d = geom::sub(d, geom::mul(n_comb, into_c));
                            }
                            if geom::len(d) < d_len * 0.12 {
                                let tan = geom::perp(n_comb);
                                let side = if geom::dot(d_orig, tan) >= 0.0 { 1.0 } else { -1.0 };
                                let esc = geom::norm(geom::add(n_comb, geom::mul(tan, side * 0.6)));
                                d = geom::mul(esc, d_len * 0.35);
                            }
                            let dep_cand = geom::add(b.p, geom::mul(n_comb, (h.pen.min(h2.pen) * 0.5 + 0.002).min(0.05)));
                            if b.indoor.is_some()
                                || (!crosses_into_building(b, w, b.p, dep_cand, &cur_pr)
                                    && !w.hit(dep_cand, &cur_pr).is_some_and(|nh| matches!(w.get(nh.solid).owner, Owner::Building(_))))
                            {
                                b.p = dep_cand;
                            }
                        }
                    }
                }
                if let Some(pn) = prev_normal {
                    if geom::dot(d, pn) < -1e-6 {
                        let bis_raw = geom::add(pn, h.normal);
                        let bis_len = geom::len(bis_raw);
                        if bis_len > 1e-4 {
                            let bis = geom::mul(bis_raw, 1.0 / bis_len);
                            let c = geom::dot(bis, h.normal).max(0.0);
                            let s = (1.0 - c * c).max(0.0).sqrt();
                            let tan = geom::perp(bis);
                            let side = if geom::dot(d_orig, tan) >= 0.0 { 1.0 } else { -1.0 };
                            let tan_scale = if s > 1e-4 { (c / s * 0.85).min(0.75) } else { 0.75 };
                            let esc = geom::norm(geom::add(bis, geom::mul(tan, side * tan_scale)));
                            d = geom::mul(esc, d_len * 0.35);
                        } else {
                            let tan = geom::perp(h.normal);
                            let side = if geom::dot(d_orig, tan) >= 0.0 { 1.0 } else { -1.0 };
                            d = geom::mul(tan, side * d_len * 0.5);
                        }
                    }
                }
                prev_normal = Some(h.normal);
            }
        }
    }
    false
}

fn crossed_building_solid(b: &Body, w: &Solids, from: Pt, to: Pt, pr: &Probe) -> Option<usize> {
    if b.indoor.is_some() {
        return None;
    }
    let mut blocked = None;
    w.for_each_building_near(to, b.t.radius.max(0.35), |i| {
        if blocked.is_some() {
            return;
        }
        let s = w.get(i);
        if let (Owner::Building(k), Form::Ring { ring, .. }) = (s.owner, &s.form) {
            let bb = s.bb;
            let in_bb = |p: Pt| p[0] >= bb[0] && p[0] <= bb[2] && p[1] >= bb[1] && p[1] <= bb[3];
            let was = in_bb(from) && geom::inside(from, ring);
            let now = in_bb(to) && geom::inside(to, ring);
            if !was && now && b.on != Some(i) && b.z < s.top - 0.05 && !portal_allows(w, k, from, to, pr) {
                blocked = Some(i);
            }
        }
    });
    blocked
}

fn crosses_into_building(b: &Body, w: &Solids, from: Pt, to: Pt, pr: &Probe) -> bool {
    crossed_building_solid(b, w, from, to, pr).is_some()
}

fn portal_allows(w: &Solids, building: usize, from: Pt, to: Pt, pr: &Probe) -> bool {
    let mid = geom::lerp(from, to, 0.5);
    w.entry_allows(building, to, pr)
        || w.entry_allows(building, from, pr)
        || w.entry_allows(building, mid, pr)
        || w.in_passage(to, pr.z0, pr.z1, pr.squeeze, Some(building))
        || w.in_passage(from, pr.z0, pr.z1, pr.squeeze, Some(building))
        || w.in_passage(mid, pr.z0, pr.z1, pr.squeeze, Some(building))
}

fn door_cross(b: &mut Body, to: Pt, w: &Solids, ev: &mut Vec<Event>, enter: bool) {
    let pr = probe(b, b.z, enter);
    let mut exits: Vec<usize> = Vec::new();
    let mut entries: Vec<usize> = Vec::new();
    w.for_each_building_near(to, b.t.radius.max(0.35), |i| {
        let s = w.get(i);
        if let (Owner::Building(k), Form::Ring { ring, .. }) = (s.owner, &s.form) {
            let bb = s.bb;
            let in_bb = |p: Pt| p[0] >= bb[0] && p[0] <= bb[2] && p[1] >= bb[1] && p[1] <= bb[3];
            let was = in_bb(b.p) && geom::inside(b.p, ring);
            let now = in_bb(to) && geom::inside(to, ring);
            if was != now {
                if !now && b.indoor == Some(k) {
                    if b.z >= s.top - 0.05 || portal_allows(w, k, b.p, to, &pr) {
                        exits.push(k);
                    }
                } else if now && b.on != Some(i) && b.z < s.top - 0.05 && portal_allows(w, k, b.p, to, &pr) {
                    entries.push(k);
                }
            }
        }
    });
    for k in exits {
        if b.indoor == Some(k) {
            b.indoor = None;
            ev.push(Event::Left { building: k });
        }
    }
    for k in entries {
        if b.indoor.is_none() {
            b.indoor = Some(k);
            ev.push(Event::Entered { building: k });
        }
    }
}

fn settle(b: &mut Body, w: &Solids, ev: &mut Vec<Event>, intent: &Intent) {
    if b.indoor.is_none() {
        let reach = b.t.step_up + 0.35;
        let in_b = w.in_burrow(b.p, b.z);
        if !b.t.person && (in_b || intent.drop || intent.enter) {
            if let Some((bf, _bc)) = w.burrow_span(b.t.squeeze, b.p, b.z, reach + 0.45, intent.drop || intent.enter) {
                b.z = bf;
                b.on = None;
                return;
            }
        }
        let under = w.in_drain(b.p, b.z);
        if let Some((df, dc, wet_sump)) = w.drain_span(b.t.squeeze, b.t.length, b.t.swim, b.p, b.z, reach, intent.drop) {
            let surf = w.ground(b.p);
            if under || intent.drop || (df - surf).abs() <= 0.25 {
                let max_z = (dc - b.t.squeeze.min(b.t.height).max(0.04)).max(df);
                b.z = df.min(max_z);
                b.on = None;
                if wet_sump && b.t.swim {
                    if b.mode != Mode::Swim {
                        b.mode = Mode::Swim;
                        ev.push(Event::Splash);
                    }
                    b.out_of_water = 0.0;
                } else if b.mode == Mode::Swim {
                    b.mode = Mode::Ground;
                }
                return;
            }
        }
    }
    let (z, on) = w.floor_for_body(b.p, b.t.radius, b.z + b.t.step_up, b.indoor, b.on, b.t.person);
    if z < b.z - b.t.step_up {
        if let Some(i) = b.on {
            let s = w.get(i);
            let near_edge = w.closest_surface(i, b.p).1 <= b.t.radius + 0.25;
            if near_edge && can_climb_solid(b, s) && !intent.jump && !matches!(s.owner, Owner::Wire(_) | Owner::Tree(_)) {
                let normal = geom::norm(intent.dir);
                let cn = if geom::len(normal) > 0.0 { normal } else { [1.0, 0.0] };
                let (cp, sn) = snap_climb_contact(b, w, i, cn);
                b.p = cp;
                b.yaw = geom::yaw_of(geom::mul(sn, -1.0));
                b.on = None;
                b.mode = Mode::Climb { solid: i, normal: sn, up: false };
                ev.push(Event::Climbing { solid: i });
                return;
            }
        }
        b.mode = Mode::Air;
        b.on = None;
        b.vz = 0.0;
        b.peak = b.z;
    } else {
        b.z = z;
        b.on = on;
    }
}

pub fn step(b: &mut Body, intent: &Intent, w: &Solids, dt: f64) -> Vec<Event> {
    step_with_mods(b, intent, w, dt, MotionMods::default())
}

pub fn step_with_mods(b: &mut Body, intent: &Intent, w: &Solids, dt: f64, mods: MotionMods) -> Vec<Event> {
    let d = def();
    let mut ev = vec![];
    let active_intent = *intent;
    let gait = active_intent.gait.unwrap_or(if geom::len(active_intent.dir) > 0.0 { Gait::Walk } else { Gait::Still });
    if gait == Gait::Sneak {
        b.crouched = true;
    } else if b.crouched {
        let stand_hit = w.hit(b.p, &probe_with_height(b, b.z, active_intent.enter, b.t.height)).is_some();
        let crouch_clear = w.hit(b.p, &probe_with_height(b, b.z, active_intent.enter, b.t.height * 0.72)).is_none();
        b.crouched = stand_hit && crouch_clear;
    }
    let start = b.p;
    if geom::len(active_intent.dir) > 0.0 && !matches!(b.mode, Mode::Climb { .. }) {
        b.yaw = geom::yaw_of(active_intent.dir);
    }
    b.out_of_water += dt;

    if b.vz > 0.0 && matches!(b.mode, Mode::Ground | Mode::Swim) {
        b.mode = Mode::Air;
        b.peak = b.z;
    }

    if b.t.can_fly && active_intent.jump && matches!(b.mode, Mode::Ground | Mode::Air | Mode::Swim) && b.indoor.is_none() {
        b.mode = Mode::Fly;
        b.vz = 2.6;
        b.on = None;
        b.peak = b.z;
    }

    match b.mode {
        Mode::Ground | Mode::Swim => {
            if b.indoor.is_none() && active_intent.jump && b.z < w.ground(b.p) - 0.05 {
                if let Some((exit_pt, exit_z)) = w.drain_exit_shaft(b.t.squeeze, b.p, b.z) {
                    if b.t.can_grip("rails") || b.t.can_grip("rough") || b.t.can_grip("pipe") {
                        let climb_spd = d.climb_share * b.t.walk * mods.climb_mult;
                        b.z += climb_spd * dt;
                        b.gait = Gait::Walk;
                        if b.z >= exit_z - 0.10 {
                            let clear_p = clear_spot_near(w, b, exit_pt, exit_z, active_intent.enter).unwrap_or(exit_pt);
                            b.p = clear_p;
                            b.z = w.ground(clear_p);
                            b.on = None;
                            b.mode = Mode::Ground;
                        }
                        b.speed = geom::dist(start, b.p) / dt;
                        return ev;
                    }
                }
            }
            if let Some(bi) = b.indoor {
                if (active_intent.jump || active_intent.drop) && !b.t.person {
                    if let Some((fz, tz)) = w.cavity_climb(bi, b.p, b.z, b.t.squeeze) {
                        let climb_spd = d.climb_share * b.t.walk * mods.climb_mult;
                        if active_intent.jump {
                            b.z = (b.z + climb_spd * dt).min(tz);
                        } else {
                            b.z = (b.z - climb_spd * dt).max(fz);
                        }
                        b.on = None;
                        b.speed = geom::dist(start, b.p) / dt;
                        return ev;
                    }
                }
            }
            let in_drain_now = b.indoor.is_none() && w.in_drain(b.p, b.z);
            let drain_wet = if in_drain_now {
                w.drain_span(b.t.squeeze, b.t.length, b.t.swim, b.p, b.z, b.t.step_up + 0.35, active_intent.drop).is_some_and(|(_, _, ws)| ws)
            } else {
                false
            };
            let wet = b.indoor.is_none() && (drain_wet || (!in_drain_now && w.in_water_at(b.p, b.z)));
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
            let gait_mult = if gait == Gait::Run { mods.run_mult } else { 1.0 };
            let mut v = geom::add(geom::mul(active_intent.dir, b.gait_speed(gait) * gait_mult * share), b.vel);
            if let Some(si) = b.on {
                let s = w.get(si);
                if matches!(s.owner, Owner::Building(_)) && s.roof_pitch_deg > 42.0 && !b.t.can_fly {
                    let dh = w.roof_downhill(si, b.p);
                    let excess = (s.roof_pitch_deg - 42.0) / 18.0;
                    let slide_spd = (1.2 + 2.8 * excess).min(4.5);
                    v = geom::add(v, geom::mul(dh, slide_spd));
                }
            }
            let dist = geom::len(v) * dt;
            if b.mode == Mode::Ground && gait == Gait::Run && (b.z - b.run_z).abs() <= 0.25 {
                b.run_up_m = (b.run_up_m + dist).min(3.0);
            } else if gait != Gait::Run || (b.z - b.run_z).abs() > 0.25 {
                b.run_up_m = 0.0;
                b.run_z = b.z;
            }
            let step_lim = (b.t.radius * 0.75).max(d.substep_m);
            let n = (dist / step_lim).ceil().max(1.0) as usize;
            let mut swept = false;
            let end = geom::add(b.p, geom::mul(v, dt));
            let burrow_ahead = !b.t.person && active_intent.enter && w.burrow_span(b.t.squeeze, end, b.z, b.t.step_up + 0.8, true).is_some();
            if b.mode == Mode::Ground && b.indoor.is_none() && b.on.is_none() && !in_drain_now && !active_intent.drop && !burrow_ahead && dist > 0.0 {
                let gz_end = w.ground(end);
                if (gz_end - b.z).abs() <= b.t.step_up {
                    let z_lo = b.z.min(gz_end) - 0.15;
                    let z_hi = b.z.max(gz_end) + b.collider_height() + 0.02;
                    if w.sweep_clear(b.p, end, b.t.radius, z_lo, z_hi) {
                        b.p = end;
                        b.z = gz_end;
                        swept = true;
                    }
                }
            }
            let jump_eligible = b.mode == Mode::Ground;
            if !swept {
                for _ in 0..n {
                    let step = geom::mul(v, dt / n as f64);
                    let next_p = geom::add(b.p, step);
                    if !b.t.swim && !in_drain_now && w.in_water_at(next_p, b.z) && b.indoor.is_none() {
                        break;
                    }
                    let moved = slide(b, step, w, &active_intent, mods, &mut ev, true);
                    if b.mode != Mode::Ground && b.mode != Mode::Swim {
                        break;
                    }
                    settle(b, w, &mut ev, &active_intent);
                    if !moved || (b.mode != Mode::Ground && b.mode != Mode::Swim) {
                        break;
                    }
                }
            }
            if (b.mode == Mode::Ground || (jump_eligible && b.mode == Mode::Air && b.vz <= 0.0)) && active_intent.jump && !b.t.can_fly {
                let run_bonus = (b.run_up_m / 3.0).clamp(0.0, 1.0);
                let jump_reach = b.t.reach_top * mods.jump_mult * (1.0 + 0.10 * run_bonus);
                let ahead = geom::add(b.p, geom::mul(active_intent.dir, b.t.radius + 0.45));
                let mut ledge_top: Option<f64> = None;
                w.for_each_near_in(ahead, b.t.radius + 0.45, b.indoor, |si| {
                    let s = w.get(si);
                    if matches!(s.owner, Owner::FloorSlab(..) | Owner::Stair(..) | Owner::InnerWall(..)) {
                        return;
                    }
                    if b.t.person && matches!(s.owner, Owner::Prop(_) | Owner::Tree(_) | Owner::Parked(_) | Owner::Vehicle(_) | Owner::Barrier(_)) {
                        return;
                    }
                    let top = s.top_at(ahead);
                    let can_top = s.base >= b.z + b.t.height * 0.9 || (geom::len(active_intent.dir) > 0.1 && standable(w, b, si));
                    if can_top && top > b.z + b.t.step_up && top - b.z <= jump_reach {
                        if ahead[0] >= s.bb[0] - b.t.radius && ahead[0] <= s.bb[2] + b.t.radius && ahead[1] >= s.bb[1] - b.t.radius && ahead[1] <= s.bb[3] + b.t.radius {
                            ledge_top = Some(ledge_top.map_or(top, |cur| cur.min(top)));
                        }
                    }
                });
                if let Some(top) = ledge_top {
                    let max_vz = (2.0 * d.gravity * jump_reach).sqrt();
                    b.vz = b.t.take_off((top - b.z + b.t.hip + 0.14).min(jump_reach + b.t.hip)).min(max_vz) + 0.5 * d.gravity * dt;
                    if run_bonus > 0.0 && geom::len(active_intent.dir) > 0.0 {
                        let boost = 0.25 * run_bonus * b.t.run * mods.run_mult;
                        b.vel = geom::add(b.vel, geom::mul(geom::norm(active_intent.dir), boost));
                    }
                    b.run_up_m = 0.0;
                    b.mode = Mode::Air;
                    b.on = None;
                    b.peak = b.z;
                } else if !ev.iter().any(|e| matches!(e, Event::Blocked { .. })) {
                    let hop_h = (b.t.reach_top * 0.55).clamp(0.45, 0.95) * mods.jump_mult;
                    let hop = (0.35 * b.t.walk + 0.20 * run_bonus * b.t.run) * mods.run_mult;
                    let travel = ((b.speed + hop) * 2.0 * (2.0 * hop_h / d.gravity).sqrt()).clamp(b.t.radius + 0.45, 3.0);
                    if let Some(solid) = hop_blocker(b, w, active_intent.dir, hop_h, travel) {
                        ev.push(Event::Blocked { solid });
                    } else {
                        b.vz = (2.0 * d.gravity * hop_h).sqrt();
                        if geom::len(active_intent.dir) > 0.05 {
                            b.vel = geom::add(b.vel, geom::mul(geom::norm(active_intent.dir), hop));
                        }
                        b.run_up_m = 0.0;
                        b.mode = Mode::Air;
                        b.on = None;
                        b.peak = b.z;
                    }
                }
            }
            let decay = (-VEL_DECAY * dt).exp();
            b.vel = geom::mul(b.vel, decay);
            if geom::len(b.vel) < 0.01 {
                b.vel = [0.0, 0.0];
            }
            depenetrate(b, w, active_intent.enter);
        }
        Mode::Climb { solid, normal, up } => {
            let s = w.get(solid);
            let (cp, cn) = snap_climb_contact(b, w, solid, normal);
            b.p = cp;
            b.yaw = geom::yaw_of(geom::mul(cn, -1.0));
            let speed = d.climb_share * b.t.walk * mods.climb_mult * climb_speed_mult(s);
            let dir_len = geom::len(active_intent.dir);
            let into = geom::dot(active_intent.dir, geom::mul(cn, -1.0));
            if active_intent.drop {
                let release_p = clear_spot_near(w, b, geom::add(b.p, geom::mul(cn, b.t.radius * 0.6 + 0.08)), b.z, active_intent.enter).unwrap_or(b.p);
                b.p = release_p;
                b.mode = Mode::Air;
                b.on = None;
                b.peak = b.z;
                b.vz = 0.0;
            } else if active_intent.jump && into <= 0.15 {
                let kick_p = clear_spot_near(w, b, geom::add(b.p, geom::mul(cn, b.t.radius * 0.6 + 0.08)), b.z, active_intent.enter).unwrap_or(b.p);
                b.p = kick_p;
                b.yaw = geom::yaw_of(cn);
                b.vz = (2.0 * d.gravity * 0.45).sqrt();
                b.vel = geom::mul(cn, b.t.walk * 1.35);
                b.mode = Mode::Air;
                b.on = None;
                b.peak = b.z;
            } else if into > 0.25 || (up && dir_len > 0.1 && into >= -0.25) {
                b.gait = Gait::Walk;
                b.z += speed * dt;
                b.mode = Mode::Climb { solid, normal: cn, up: true };
                let top = match s.owner {
                    Owner::Building(_) => Solids::roof_z(s, b.p).min(s.top),
                    _ => s.top,
                };
                if matches!(s.owner, Owner::Prop(_) | Owner::Element(_)) && (active_intent.jump || into > 0.25) {
                    if let Some((wp, wz, w_solid)) = w.wire_attach_near(b.p, b.z, 0.45) {
                        if standable(w, b, w_solid) {
                            b.p = wp;
                            b.z = wz;
                            b.peak = wz;
                            b.on = Some(w_solid);
                            b.mode = Mode::Ground;
                            ev.push(Event::Topped { solid: w_solid });
                            b.speed = geom::dist(start, b.p) / dt;
                            return ev;
                        }
                    }
                }
                if b.z >= top {
                    if matches!(s.owner, Owner::Tree(_)) {
                        b.z = top;
                        b.peak = top;
                        b.mode = Mode::Climb { solid, normal: cn, up: active_intent.jump || into > 0.25 };
                        b.speed = geom::dist(start, b.p) / dt;
                        return ev;
                    }
                    let over = if standable(w, b, solid) { b.t.radius * 0.65 + d.substep_m } else { b.t.radius * 1.6 + s.width };
                    let cand = geom::add(b.p, geom::mul(cn, -over));
                    let probe_top = match s.owner {
                        Owner::Building(_) => s.ridge.max(s.top) + 0.85,
                        _ => top + 0.35,
                    };
                    let (roof_z, roof_on) = w.floor_for_body(cand, b.t.radius, probe_top, b.indoor, Some(solid), b.t.person);
                    let land_z = if roof_on.is_some() { roof_z.max(top) } else { top };
                    if let Some(clear_p) = clear_spot_near(w, b, cand, land_z, active_intent.enter) {
                        b.p = clear_p;
                        b.z = land_z;
                        b.peak = land_z;
                        ev.push(Event::Topped { solid });
                        if let Some(ro) = roof_on {
                            if standable(w, b, ro) {
                                b.mode = Mode::Ground;
                                b.on = Some(ro);
                            } else {
                                b.mode = Mode::Air;
                                b.on = None;
                                b.vz = 0.0;
                            }
                        } else if standable(w, b, solid) {
                            b.mode = Mode::Ground;
                            b.on = Some(solid);
                        } else {
                            b.mode = Mode::Air;
                            b.on = None;
                            b.vz = 0.0;
                        }
                    } else {
                        let safe_p = clear_spot_near(w, b, geom::add(b.p, geom::mul(cn, b.t.radius + 0.05)), top, active_intent.enter).unwrap_or(b.p);
                        b.p = safe_p;
                        b.z = top;
                        b.peak = top;
                        b.mode = Mode::Air;
                        b.on = None;
                        b.vz = 0.0;
                    }
                }
            } else if into < -0.25 || (!up && dir_len <= 0.1) {
                b.gait = Gait::Walk;
                b.z -= speed * dt;
                b.mode = Mode::Climb { solid, normal: cn, up: false };
                let floor = w.ground(b.p).max(w.floor_for_body(b.p, b.t.radius, b.z, b.indoor, None, b.t.person).0);
                if b.z <= floor + 0.08 {
                    let cand = geom::add(b.p, geom::mul(cn, b.t.radius + 0.04));
                    let clear_p = clear_spot_near(w, b, cand, floor, active_intent.enter).unwrap_or(b.p);
                    b.p = clear_p;
                    b.z = w.ground(clear_p).max(w.floor_for_body(clear_p, b.t.radius, floor + b.t.step_up, b.indoor, None, b.t.person).0);
                    b.mode = Mode::Ground;
                    b.on = None;
                }
            } else {
                let floor = w.ground(b.p).max(w.floor_for_body(b.p, b.t.radius, b.z, b.indoor, None, b.t.person).0);
                if b.z <= floor + 0.15 {
                    let cand = geom::add(b.p, geom::mul(cn, b.t.radius + 0.04));
                    let clear_p = clear_spot_near(w, b, cand, floor, active_intent.enter).unwrap_or(b.p);
                    b.p = clear_p;
                    b.z = w.ground(clear_p).max(w.floor_for_body(clear_p, b.t.radius, floor + b.t.step_up, b.indoor, None, b.t.person).0);
                    b.mode = Mode::Ground;
                    b.on = None;
                } else {
                    b.gait = Gait::Still;
                    b.mode = Mode::Climb { solid, normal: cn, up: true };
                }
            }
        }
        Mode::Vault { from, to, from_z, to_z, t, dur, solid } => {
            b.gait = Gait::Run;
            let nt = (t + dt / dur.max(0.05)).min(1.0);
            let u = nt * nt * (3.0 - 2.0 * nt);
            let arc = 0.18 * (std::f64::consts::PI * nt).sin();
            b.p = geom::lerp(from, to, u);
            b.z = from_z + (to_z - from_z) * u + arc;
            if nt >= 1.0 {
                let clear_p = clear_spot_near(w, b, to, to_z, active_intent.enter).unwrap_or(from);
                b.p = clear_p;
                b.z = w.floor_for_body(clear_p, b.t.radius, to_z + b.t.step_up, b.indoor, None, b.t.person).0;
                b.mode = Mode::Ground;
                b.on = None;
                ev.push(Event::Topped { solid });
                depenetrate(b, w, active_intent.enter);
            } else {
                b.mode = Mode::Vault { from, to, from_z, to_z, t: nt, dur, solid };
            }
        }
        Mode::Fly => {
            b.gait = Gait::Run;
            let fly_spd = b.t.fly_speed.max(b.t.run) * mods.run_mult;
            let target_z = w.ground(b.p) + b.fly_alt;
            if active_intent.jump {
                b.vz = 2.8;
            } else if active_intent.drop {
                b.vz = -2.4;
            } else {
                b.vz = ((target_z - b.z) * 1.6).clamp(-1.8, 2.2);
            }
            b.z += b.vz * dt;
            b.peak = b.z;
            let v = geom::add(geom::mul(active_intent.dir, fly_spd), b.vel);
            let dist = geom::len(v) * dt;
            let end = geom::add(b.p, geom::mul(v, dt));
            if dist > 0.0 && w.sweep_clear(b.p, end, b.t.radius, b.z - 0.1, b.z + b.t.height + 0.1) {
                b.p = end;
            } else {
                let from = b.p;
                let step_lim = (b.t.radius * 0.75).max(d.substep_m);
                let n = (dist / step_lim).ceil().max(1.0) as usize;
                for _ in 0..n {
                    let step = geom::mul(v, dt / n as f64);
                    let moved = slide(b, step, w, &active_intent, mods, &mut ev, false);
                    if !moved {
                        break;
                    }
                }
                if dist > 0.0 && geom::dist(from, b.p) < dist * 0.25 && !active_intent.drop {
                    b.vz = 2.8;
                    b.z += (2.8 - b.vz.min(0.0)) * dt;
                }
            }
            let (floor, on) = w.floor_for_body(b.p, b.t.radius, b.z + 0.25, b.indoor, None, b.t.person);
            if b.z <= floor + 0.05 && (active_intent.drop || b.vz <= 0.0) {
                b.z = floor;
                b.on = on;
                b.vz = 0.0;
                b.mode = Mode::Ground;
                ev.push(Event::Landed { drop: 0.0, hurt: 0.0 });
            }
            let decay = (-2.0 * dt).exp();
            b.vel = geom::mul(b.vel, decay);
            if geom::len(b.vel) < 0.01 {
                b.vel = [0.0, 0.0];
            }
            depenetrate(b, w, false);
        }
        Mode::Recover { left } => {
            b.gait = Gait::Still;
            b.mode = if left > dt { Mode::Recover { left: left - dt } } else { Mode::Ground };
            depenetrate(b, w, active_intent.enter);
        }
        Mode::Air => {
            b.vz -= d.gravity * dt;
            b.z += b.vz * dt;
            b.peak = b.peak.max(b.z);
            let air_gait = gait.max_moving();
            let air_mult = if air_gait == Gait::Run { mods.run_mult } else { 1.0 };
            let v = geom::add(geom::mul(active_intent.dir, b.gait_speed(air_gait) * air_mult), b.vel);
            let dist = geom::len(v) * dt;
            let step_lim = (b.t.radius * 0.75).max(d.substep_m);
            let n = (dist / step_lim).ceil().max(1.0) as usize;
            for _ in 0..n {
                let step = geom::mul(v, dt / n as f64);
                let moved = slide(b, step, w, &active_intent, mods, &mut ev, true);
                if b.mode != Mode::Air || !moved {
                    break;
                }
            }
            if b.mode == Mode::Air {
                let (floor, on) = w.floor_for_body(b.p, b.t.radius, b.z.max(b.peak), b.indoor, None, b.t.person);
                if b.z <= floor && b.vz <= 0.0 {
                    let drop = b.peak - floor;
                    let hurt = ((drop - b.t.safe_drop) / (b.t.safe_drop * d.fatal_drops)).clamp(0.0, 1.0);
                    b.z = floor;
                    b.on = on;
                    b.vz = 0.0;
                    b.mode = if hurt > 0.0 { Mode::Recover { left: d.recover_s * hurt } } else { Mode::Ground };
                    ev.push(Event::Landed { drop, hurt });
                }
                let decay = (-1.5 * dt).exp();
                b.vel = geom::mul(b.vel, decay);
                if geom::len(b.vel) < 0.01 {
                    b.vel = [0.0, 0.0];
                }
                depenetrate(b, w, active_intent.enter);
            }
        }
    }
    b.speed = geom::dist(start, b.p) / dt;
    ev
}

impl Gait {
    fn max_moving(self) -> Gait {
        if self == Gait::Still {
            Gait::Walk
        } else {
            self
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mind::traits::Traits;
    use map::game::GameLayer;
    use map::layers::{Interior, Level};
    use map::schema::{Barrier, Building, Door, Map, Meta, Prop, Surface};
    use std::path::PathBuf;

    fn init_defs() {
        map::defs::init(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
    }

    #[test]
    fn curb_step_up_without_jump_and_effective_lift_parity() {
        init_defs();
        let mut map = Map {
            meta: Meta { lat: 51.5, lon: -0.1, half_size: 30.0, label: "curb_w3b".into(), ..Meta::default() },
            ..Map::default()
        };
        map.surfaces.push(Surface {
            kind: "road".into(),
            rings: vec![vec![[-10.0, -5.0], [0.0, -5.0], [0.0, 5.0], [-10.0, 5.0], [-10.0, -5.0]]],
            lift: 0.0,
            ..Surface::default()
        });
        map.surfaces.push(Surface {
            kind: "sidewalk".into(),
            rings: vec![vec![[0.0, -5.0], [10.0, -5.0], [10.0, 5.0], [0.0, 5.0], [0.0, -5.0]]],
            lift: 0.15,
            ..Surface::default()
        });
        map.surfaces.push(Surface {
            kind: "driveway".into(),
            rings: vec![vec![[-5.0, 6.0], [5.0, 6.0], [5.0, 10.0], [-5.0, 10.0], [-5.0, 6.0]]],
            lift: 0.15,
            ..Surface::default()
        });
        map.surfaces.push(Surface {
            kind: "concrete".into(),
            rings: vec![vec![[12.0, -5.0], [18.0, -5.0], [18.0, 5.0], [12.0, 5.0], [12.0, -5.0]]],
            lift: 0.50,
            ..Surface::default()
        });
        let solids = Solids::from_map(&map, &GameLayer::default(), &[], def());
        assert!((solids.ground([0.0, 8.0]) - 0.004).abs() < 1e-4, "driveway must stay flush at 0.004m");
        assert!((solids.ground([15.0, 0.0]) - 0.25).abs() < 1e-4, "sidewalk lift must clamp at 0.25m");

        assert!(Traits::of("red_fox", 2.0, 1.0).unwrap().step_up >= 0.22);
        assert!(Traits::of("person", 25.0, 1.0).unwrap().step_up >= 0.22);
        assert!(Traits::of("virginia_opossum", 2.0, 1.0).unwrap().step_up >= 0.18);
        for kind in ["brown_rat", "red_squirrel", "european_hedgehog", "red_fox", "raccoon"] {
            let t = Traits::of(kind, 2.0, 1.0).unwrap();
            assert!(t.step_up >= 0.165, "{kind} step_up too low: {}", t.step_up);
            let mut b = Body::new(t, [-1.0, 0.0], solids.ground([-1.0, 0.0]));
            for _ in 0..80 {
                let _ = step(&mut b, &Intent { dir: [1.0, 0.0], gait: Some(Gait::Walk), jump: false, drop: false, enter: false }, &solids, 0.05);
            }
            assert!(b.p[0] > 0.5, "{kind} snagged on 0.15m curb at x={}", b.p[0]);
            assert!((b.z - 0.15).abs() < 0.01, "{kind} failed to rise to 0.15m curb, z={}", b.z);
        }
    }

    #[test]
    fn acute_corner_slide_non_deadlock_and_depenetrate_non_tunneling() {
        init_defs();
        let mut map = Map {
            meta: Meta { lat: 51.5, lon: -0.1, half_size: 30.0, label: "corner_w3b".into(), ..Meta::default() },
            ..Map::default()
        };
        map.barriers.push(Barrier {
            line: vec![[2.0, -6.0], [2.0, 0.0], [-2.0, 4.0]],
            height: 2.0,
            form: "wall".into(),
            thickness: Some(0.12),
            ..Barrier::default()
        });
        map.barriers.push(Barrier {
            line: vec![[10.0, -5.0], [10.0, 5.0]],
            height: 2.0,
            form: "wall".into(),
            thickness: Some(0.12),
            ..Barrier::default()
        });
        let solids = Solids::from_map(&map, &GameLayer::default(), &[], def());

        let rt = Traits::of("red_fox", 2.0, 1.0).unwrap();
        let mut corner = Body::new(rt.clone(), [1.65, -0.35], 0.0);
        let mut ev = Vec::new();
        let intent = Intent { dir: geom::norm([1.0, 0.9]), gait: Some(Gait::Walk), jump: false, drop: false, enter: false };
        let moved = slide(&mut corner, geom::mul(intent.dir, 0.25), &solids, &intent, MotionMods::default(), &mut ev, false);
        assert!(moved, "acute corner slide must escape along bisector/tangent instead of deadlocking");
        assert!(solids.hit(corner.p, &probe(&corner, corner.z, false)).is_none(), "corner escape must stay non-penetrating");

        let mut thin = Body::new(rt, [9.95, 0.0], 0.0);
        depenetrate(&mut thin, &solids, false);
        assert!(thin.p[0] < 9.94, "depenetrate must push back out entry side (<9.94), not tunnel past thin wall: x={}", thin.p[0]);
        assert!(solids.hit(thin.p, &probe(&thin, thin.z, false)).is_none());
    }

    #[test]
    fn door_cross_requires_portal_on_overlapping_annex() {
        init_defs();
        let mut map = Map {
            meta: Meta { lat: 51.5, lon: -0.1, half_size: 30.0, label: "portal_w3b".into(), ..Meta::default() },
            ..Map::default()
        };
        map.buildings.push(Building {
            rings: vec![vec![[0.0, -4.0], [8.0, -4.0], [8.0, 4.0], [0.0, 4.0], [0.0, -4.0]]],
            eave: 3.5,
            ridge: 3.5,
            roof: "flat".into(),
            open: true,
            doors: vec![Door { p: [0.0, 0.0], dir: [-1.0, 0.0], width: 1.0, height: 2.0, kind: "front".into(), inferred: false, filled_by: String::new() }],
            ..Building::default()
        });
        map.buildings.push(Building {
            rings: vec![vec![[4.0, -4.0], [12.0, -4.0], [12.0, 4.0], [4.0, 4.0], [4.0, -4.0]]],
            eave: 3.5,
            ridge: 3.5,
            roof: "flat".into(),
            open: false,
            ..Building::default()
        });
        let solids = Solids::from_map(&map, &GameLayer::default(), &[], def());
        let rt = Traits::of("cat", 2.0, 1.0).unwrap();

        let mut b = Body::new(rt, [-0.4, 0.0], 0.0);
        for _ in 0..100 {
            let _ = step(&mut b, &Intent { dir: [1.0, 0.0], gait: Some(Gait::Walk), jump: false, drop: false, enter: true }, &solids, 0.05);
        }
        assert!(b.p[0] > 4.2, "cat inside building 0 should walk past x=4 without annex wall blocking, x={}", b.p[0]);
        assert_eq!(b.indoor, Some(0), "overlapping annex without portal must not hijack indoor state");
    }

    #[test]
    fn crouch_sneak_fits_under_open_under_furniture() {
        init_defs();
        let ring = vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0], [0.0, 0.0]];
        let mut map = Map {
            meta: Meta { lat: 51.5, lon: -0.1, half_size: 30.0, label: "crouch_w3b".into(), ..Meta::default() },
            ..Map::default()
        };
        map.buildings.push(Building {
            rings: vec![ring.clone()],
            eave: 3.5,
            ridge: 3.5,
            roof: "flat".into(),
            ..Building::default()
        });
        map.interiors.push(Interior {
            building: 0,
            levels: vec![Level {
                z: 0.0,
                height: 3.0,
                outline: vec![ring],
                furniture: vec![
                    Prop { kind: "coffee_table".into(), p: [4.0, 5.0], yaw: 0.0, height: 0.42, text: String::new(), source: String::new(), inferred: false, attrs: std::collections::BTreeMap::new(), filled_by: String::new() },
                    Prop { kind: "bed".into(), p: [7.5, 5.0], yaw: 0.0, height: 0.60, text: String::new(), source: String::new(), inferred: false, attrs: std::collections::BTreeMap::new(), filled_by: String::new() },
                ],
                ..Level::default()
            }],
            ..Interior::default()
        });
        let solids = Solids::from_map(&map, &GameLayer::default(), &[], def());

        let fox_t = Traits::of("red_fox", 2.0, 1.0).unwrap();
        let mut stand_fox = Body::new(fox_t.clone(), [2.8, 5.0], 0.0);
        stand_fox.indoor = Some(0);
        for _ in 0..40 {
            let _ = step(&mut stand_fox, &Intent { dir: [1.0, 0.0], gait: Some(Gait::Walk), jump: false, drop: false, enter: false }, &solids, 0.05);
        }
        assert!(stand_fox.p[0] < 3.6, "standing fox must be blocked by 0.34m coffee_table, got x={}", stand_fox.p[0]);

        let mut sneak_fox = Body::new(fox_t, [2.8, 5.0], 0.0);
        sneak_fox.indoor = Some(0);
        for _ in 0..60 {
            let _ = step(&mut sneak_fox, &Intent { dir: [1.0, 0.0], gait: Some(Gait::Sneak), jump: false, drop: false, enter: false }, &solids, 0.05);
        }
        assert!(sneak_fox.p[0] > 4.6, "crouched fox should slip under 0.34m coffee_table, got x={}", sneak_fox.p[0]);

        let cat_t = Traits::of("cat", 2.0, 1.0).unwrap();
        let mut sneak_cat = Body::new(cat_t, [6.0, 5.0], 0.0);
        sneak_cat.indoor = Some(0);
        for _ in 0..100 {
            let _ = step(&mut sneak_cat, &Intent { dir: [1.0, 0.0], gait: Some(Gait::Sneak), jump: false, drop: false, enter: false }, &solids, 0.05);
        }
        assert!(sneak_cat.p[0] > 8.6, "crouched cat should slip under 0.22m bed, got x={}", sneak_cat.p[0]);
    }

    #[test]
    fn downhill_grounded_building_blocks_outdoor_sprint_without_under_slab_clip() {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let mut map = Map::default();
        map.meta.half_size = 30.0;
        let ring = vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0], [0.0, 0.0]];
        map.buildings.push(Building {
            rings: vec![ring],
            base: 0.0,
            eave: 4.0,
            ridge: 5.0,
            roof: "flat".into(),
            ..Building::default()
        });
        let mut solids = Solids::from_map(&map, &GameLayer::default(), &[], def());
        solids.list[0].base = 1.2;
        solids.list[0].top = 5.2;
        solids.list[0].ridge = 6.2;

        let fox_t = Traits::of("red_fox", 2.0, 1.0).unwrap();
        let mut fox = Body::new(fox_t, [-1.0, 5.0], 0.0);
        fox.z = 0.0;
        for _ in 0..40 {
            let _ = step(&mut fox, &Intent { dir: [1.0, 0.0], gait: Some(Gait::Run), jump: false, drop: false, enter: false }, &solids, 0.05);
        }
        assert!(fox.p[0] < 0.0, "grounded building on slope must block outdoor fox below s.base, got x={}", fox.p[0]);
        assert!(fox.indoor.is_none(), "fox must not clip indoors through foundation wall");
    }

    #[test]
    fn pool_surface_triggers_swim_mode() {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let mut map = Map::default();
        map.meta.half_size = 30.0;
        let ring = vec![[2.0, -4.0], [10.0, -4.0], [10.0, 4.0], [2.0, 4.0], [2.0, -4.0]];
        map.surfaces.push(map::schema::Surface {
            kind: "pool".into(),
            rings: vec![ring],
            ..map::schema::Surface::default()
        });
        let solids = Solids::from_map(&map, &GameLayer::default(), &[], def());
        let skunk_t = Traits::of("striped_skunk", 2.0, 1.0).unwrap();
        let mut skunk = Body::new(skunk_t, [6.0, 0.0], 0.0);
        skunk.z = 0.0;
        let _ = step(&mut skunk, &Intent { dir: [1.0, 0.0], gait: Some(Gait::Walk), jump: false, drop: false, enter: false }, &solids, 0.05);
        assert_eq!(skunk.mode, Mode::Swim, "striped skunk on pool surface must enter Mode::Swim");
    }
}
