use super::{
    BuildingKind, FloorMask, GarageOpening, Rect, RoomKind, Seg, Spot, B, DOOR_REACH, DOOR_W, MIN_FITTED_W, MIN_ROOM_W, NARROW_DOOR_W, OUTER_WALL_M, R,
};
use sim::map::Vec2;

fn way_rank(from: &Spot, to: &Spot) -> Option<u8> {
    use RoomKind::*;
    if to.ensuite {
        return (from.kind == Bedroom).then_some(0);
    }
    match (from.kind, to.kind) {
        (Bathroom | GarageBay, _) => None,
        (Hall, GarageBay) | (Utility, GarageBay) => Some(1),
        (Kitchen | Storage, GarageBay) => Some(2),
        (_, GarageBay) => Some(3),
        (Hall, _) => Some(0),
        (Kitchen, Utility) | (Kitchen | Living | Dining, Kitchen | Living | Dining | Office) => Some(1),
        (Living | Dining | Office, Bathroom | Utility | Storage) => Some(2),
        (Living | Dining | Office, Bedroom) => Some(3),
        (Bedroom, Kitchen) | (Kitchen, Bedroom) => Some(6),
        (Bedroom, _) => Some(5),
        (Kitchen, Bathroom) => Some(6),
        _ => Some(3),
    }
}

fn kind_open(kind: RoomKind, r: &mut R) -> bool {
    let p = match kind {
        RoomKind::Hall => return true,
        RoomKind::GarageBay => 0.15,
        RoomKind::Bedroom => 0.55,
        RoomKind::Bathroom => 0.45,
        RoomKind::Utility | RoomKind::Storage => 0.5,
        _ => 0.85,
    };
    r.chance(p)
}

fn habitable(k: RoomKind) -> bool {
    matches!(k, RoomKind::Living | RoomKind::Kitchen | RoomKind::Dining | RoomKind::Bedroom | RoomKind::Office)
}

fn service(k: RoomKind) -> bool {
    matches!(k, RoomKind::Bathroom | RoomKind::Utility | RoomKind::Storage)
}

fn min_area_of(k: RoomKind) -> f32 {
    match k {
        RoomKind::Kitchen => 4.2,
        RoomKind::Bathroom => 2.6,
        RoomKind::Bedroom | RoomKind::Office => 5.2,
        RoomKind::Living | RoomKind::Dining => 6.0,
        RoomKind::Hall => 0.7,
        _ => 1.5,
    }
}

fn snap_grid(v: f32, origin: f32, step: f32) -> f32 {
    origin + ((v - origin) / step).round() * step
}

fn map_template_boxes(
    tpl: &crate::interior_model::Template,
    inn: Rect,
    flip_u: bool,
    upper: bool,
    multi_storey: bool,
    want_ground_bath: bool,
) -> Vec<(RoomKind, Rect)> {
    use RoomKind::*;
    let mut out = Vec::new();
    let mut bed_i = 0usize;
    for &(kind, u0, v0, u1, v1) in &tpl.rooms {
        if kind == GarageBay || kind == Hall {
            continue;
        }
        let (a0, a1) = if flip_u { (1.0 - u1, 1.0 - u0) } else { (u0, u1) };
        let rc = Rect {
            s0: inn.s0 + a0.clamp(0.0, 1.0) * inn.w(),
            s1: inn.s0 + a1.clamp(0.0, 1.0) * inn.w(),
            t0: inn.t0 + v0.clamp(0.0, 1.0) * inn.d(),
            t1: inn.t0 + v1.clamp(0.0, 1.0) * inn.d(),
        };
        if rc.w() < 0.6 || rc.d() < 0.6 {
            continue;
        }
        let mapped = if !multi_storey {
            kind
        } else if !upper {
            match kind {
                Bedroom => {
                    bed_i += 1;
                    match bed_i % 3 {
                        1 => Living,
                        2 => Dining,
                        _ => Office,
                    }
                }
                Bathroom => {
                    if want_ground_bath && rc.area() < 6.0 { Bathroom } else { Utility }
                }
                k => k,
            }
        } else {
            match kind {
                Living | Kitchen | Dining => Bedroom,
                Utility => if rc.area() <= 6.5 { Bathroom } else { Storage },
                k => k,
            }
        };
        out.push((mapped, rc));
    }
    out
}

fn dominant_service(rc: Rect, tpl: &[(RoomKind, Rect)]) -> bool {
    let (mut serv, mut hab) = (0.0f32, 0.0f32);
    for &(k, b) in tpl {
        if let Some(ov) = rc.intersect(&b) {
            if service(k) { serv += ov.area(); } else { hab += ov.area(); }
        }
    }
    serv > hab && serv > rc.area() * 0.35
}

fn split_by_template(rc: Rect, tpl: &[(RoomKind, Rect)], dx: f32, dy: f32, origin: (f32, f32), front_in: Option<(f32, f32)>, max_area: f32, depth: usize, out: &mut Vec<Rect>) {
    let area = rc.area();
    let short = rc.w().min(rc.d());
    let long = rc.w().max(rc.d());
    let elongated = long > short * 2.7 && long >= 5.6;
    if depth >= 5 || (!elongated && area < 12.0) || (short < 2.2 && long < 4.8) {
        out.push(rc);
        return;
    }
    let relevant: Vec<(RoomKind, Rect)> = tpl
        .iter()
        .filter_map(|&(k, b)| {
            let ov = rc.intersect(&b)?;
            (ov.area() >= 1.8 || ov.area() >= b.area() * 0.4).then_some((k, b))
        })
        .collect();
    let too_big = area > max_area + 4.0 || elongated;
    if !too_big && (relevant.len() <= 1 || area <= 19.0) && area <= max_area {
        out.push(rc);
        return;
    }
    let mut cands: Vec<(bool, f32, bool)> = Vec::new();
    for &(_, b) in &relevant {
        for s in [b.s0, b.s1] {
            let s = snap_grid(s, origin.0, dx);
            if s > rc.s0 + 1.4 && s < rc.s1 - 1.4 {
                cands.push((true, s, true));
            }
        }
        for t in [b.t0, b.t1] {
            let t = snap_grid(t, origin.1, dy);
            if t > rc.t0 + 1.4 && t < rc.t1 - 1.4 {
                cands.push((false, t, true));
            }
        }
    }
    if too_big || cands.is_empty() {
        let sm = snap_grid((rc.s0 + rc.s1) * 0.5, origin.0, dx);
        if sm > rc.s0 + 2.1 && sm < rc.s1 - 2.1 {
            cands.push((true, sm, false));
        }
        let tm = snap_grid((rc.t0 + rc.t1) * 0.5, origin.1, dy);
        if tm > rc.t0 + 2.1 && tm < rc.t1 - 2.1 {
            cands.push((false, tm, false));
        }
    }
    let half_ok = |h: Rect| -> bool {
        let s = h.w().min(h.d());
        let l = h.w().max(h.d());
        if s >= 2.15 && h.area() >= 5.2 && (l <= s * 3.1 || h.area() >= 14.0) {
            return true;
        }
        s >= 1.45 && h.area() >= 3.0 && l <= s * 2.6 && dominant_service(h, tpl)
    };
    let mut best: Option<(f32, Rect, Rect)> = None;
    for (vert, coord, from_tpl) in cands {
        if vert && front_in.is_some_and(|fi| (rc.t0 - fi.1).abs() < 0.6 && (coord - fi.0).abs() < 0.55) {
            continue;
        }
        let (a, b) = if vert {
            (Rect { s1: coord, ..rc }, Rect { s0: coord, ..rc })
        } else {
            (Rect { t1: coord, ..rc }, Rect { t0: coord, ..rc })
        };
        if !half_ok(a) || !half_ok(b) {
            continue;
        }
        let (mut cut_pen, mut left_c, mut right_c) = (0.0f32, 0usize, 0usize);
        for &(_, tb) in &relevant {
            let oa = a.intersect(&tb).map_or(0.0, |x| x.area());
            let ob = b.intersect(&tb).map_or(0.0, |x| x.area());
            if oa > 0.2 && ob > 0.2 {
                cut_pen += oa.min(ob);
            }
            let c = tb.centre();
            if a.contains_pt(c.0, c.1) { left_c += 1; }
            if b.contains_pt(c.0, c.1) { right_c += 1; }
        }
        let asp = |x: Rect| x.w().max(x.d()) / x.w().min(x.d()).max(0.5);
        let aspect_pen = (asp(a) - 2.1).max(0.0) * 3.0 + (asp(b) - 2.1).max(0.0) * 3.0;
        let sep_bonus = if left_c > 0 && right_c > 0 { -6.0 } else { 0.0 };
        let tpl_bonus = if from_tpl { -2.5 } else { 0.0 };
        let axis_bonus = if vert == (rc.w() >= rc.d()) { -1.5 } else { 0.5 };
        let score = cut_pen + aspect_pen + sep_bonus + tpl_bonus + axis_bonus;
        if best.is_none_or(|x| score < x.0) {
            best = Some((score, a, b));
        }
    }
    if let Some((_, a, b)) = best {
        split_by_template(a, tpl, dx, dy, origin, front_in, max_area, depth + 1, out);
        split_by_template(b, tpl, dx, dy, origin, front_in, max_area, depth + 1, out);
    } else {
        out.push(rc);
    }
}

fn full_edge_union(a: Rect, b: Rect, max_aspect: f32) -> Option<Rect> {
    let same_s = (a.s0 - b.s0).abs() < 0.03 && (a.s1 - b.s1).abs() < 0.03 && ((a.t1 - b.t0).abs() < 0.03 || (b.t1 - a.t0).abs() < 0.03);
    let same_t = (a.t0 - b.t0).abs() < 0.03 && (a.t1 - b.t1).abs() < 0.03 && ((a.s1 - b.s0).abs() < 0.03 || (b.s1 - a.s0).abs() < 0.03);
    if !same_s && !same_t {
        return None;
    }
    let u = Rect { s0: a.s0.min(b.s0), s1: a.s1.max(b.s1), t0: a.t0.min(b.t0), t1: a.t1.max(b.t1) };
    let (s, l) = (u.w().min(u.d()), u.w().max(u.d()));
    (l <= s * max_aspect).then_some(u)
}

fn merge_excess(rects: &mut Vec<Rect>, cap: usize) {
    while rects.len() > cap {
        let best = (0..rects.len())
            .flat_map(|i| (i + 1..rects.len()).map(move |j| (i, j)))
            .filter_map(|(i, j)| full_edge_union(rects[i], rects[j], 2.7).filter(|u| u.area() <= 44.0).map(|u| (i, j, u)))
            .min_by(|a, b| a.2.area().total_cmp(&b.2.area()));
        let Some((i, j, u)) = best else { break };
        rects[i] = u;
        rects.remove(j);
    }
}

fn merge_slivers(rects: &mut Vec<Rect>) {
    let covers = |mut spans: Vec<(f32, f32)>, lo: f32, hi: f32| -> bool {
        if spans.is_empty() {
            return false;
        }
        spans.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut cur = lo;
        for (a, b) in spans {
            if (a - cur).abs() > 0.04 {
                return false;
            }
            cur = b;
        }
        (cur - hi).abs() <= 0.04
    };
    loop {
        let mut merged = false;
        'outer: for i in 0..rects.len() {
            let r = rects[i];
            let (short, long) = (r.w().min(r.d()), r.w().max(r.d()));
            let thin = r.area() < 2.6 || short < 1.35 || (short < 2.1 && long > short * 2.6);
            if !thin {
                continue;
            }
            for along_s in [true, false] {
                let (size, lo_a, hi_a, lo_b, hi_b) = if along_s { (r.w(), r.s0, r.s1, r.t0, r.t1) } else { (r.d(), r.t0, r.t1, r.s0, r.s1) };
                if size >= 2.1 {
                    continue;
                }
                for low in [true, false] {
                    let hits: Vec<usize> = (0..rects.len())
                        .filter(|&j| {
                            if j == i {
                                return false;
                            }
                            let (ja0, ja1, jb0, jb1) = if along_s { (rects[j].s0, rects[j].s1, rects[j].t0, rects[j].t1) } else { (rects[j].t0, rects[j].t1, rects[j].s0, rects[j].s1) };
                            (if low { ja1 - lo_a } else { ja0 - hi_a }).abs() < 0.03 && jb0 >= lo_b - 0.03 && jb1 <= hi_b + 0.03
                        })
                        .collect();
                    let spans = hits.iter().map(|&j| if along_s { (rects[j].t0, rects[j].t1) } else { (rects[j].s0, rects[j].s1) }).collect();
                    if covers(spans, lo_b, hi_b) {
                        for j in hits {
                            match (along_s, low) {
                                (true, true) => rects[j].s1 = r.s1,
                                (true, false) => rects[j].s0 = r.s0,
                                (false, true) => rects[j].t1 = r.t1,
                                (false, false) => rects[j].t0 = r.t0,
                            }
                        }
                        rects.remove(i);
                        merged = true;
                        break 'outer;
                    }
                }
            }
        }
        if !merged {
            break;
        }
    }
}

fn assign_kinds(rects: &[Rect], tpl: &[(RoomKind, Rect)], upper: bool, multi_storey: bool) -> Vec<Spot> {
    use RoomKind::*;
    let mut used = vec![0usize; tpl.len()];
    let mut spots = Vec::with_capacity(rects.len());
    for &rc in rects {
        let mut best_k = if upper { Bedroom } else if multi_storey { Living } else { Bedroom };
        let mut best_ti = None;
        let mut best_score = f32::NEG_INFINITY;
        let area = rc.area().max(0.1);
        let short = rc.w().min(rc.d());
        let ok_hab = rc.is_habitable_shape();
        for (ti, &(k, tb)) in tpl.iter().enumerate() {
            if habitable(k) && (!ok_hab || area < min_area_of(k)) {
                continue;
            }
            let ov = rc.intersect(&tb).map_or(0.0, |x| x.area()) / area;
            let dist = {
                let (c0, c1) = (rc.centre(), tb.centre());
                (c0.0 - c1.0).hypot(c0.1 - c1.1)
            };
            let sc = ov * 10.0 - dist * 0.25 - used[ti] as f32 * 2.2;
            if sc > best_score {
                best_score = sc;
                best_k = k;
                best_ti = Some(ti);
            }
        }
        if let Some(ti) = best_ti {
            used[ti] += 1;
        }
        if habitable(best_k) && (!ok_hab || area < min_area_of(best_k)) {
            best_k = if area >= 2.6 && short >= MIN_FITTED_W { Bathroom } else if upper { Storage } else { Utility };
        }
        spots.push(Spot { kind: best_k, rc, ensuite: false });
    }
    spots
}

impl<'a> B<'a> {
    fn place_garage(&self, candidates: &[GarageOpening], mask: &FloorMask, front_in: (f32, f32), surr: crate::interior_model::Surroundings) -> Option<(Rect, GarageOpening)> {
        if !matches!(self.b.kind, BuildingKind::House | BuildingKind::Terrace) {
            return None;
        }
        if surr.has_detached_garage && self.b.garage.is_none_or(|g| g.attached != Some(true)) {
            return None;
        }
        let inn = self.inner;
        let mut ordered: Vec<GarageOpening> = candidates.to_vec();
        ordered.sort_by(|a, b| {
            let side_of = |g: &GarageOpening| {
                let d = -g.out;
                let (s, t) = (d.dot(self.f.u), d.dot(self.f.v));
                if t > 0.6 { Some(crate::interior_model::Side::Front) } else if t < -0.6 { Some(crate::interior_model::Side::Rear) } else if s > 0.6 { Some(crate::interior_model::Side::Left) } else if s < -0.6 { Some(crate::interior_model::Side::Right) } else { None }
            };
            let ma = (side_of(a) == surr.driveway_side && surr.driveway_side.is_some()) as u8;
            let mb = (side_of(b) == surr.driveway_side && surr.driveway_side.is_some()) as u8;
            b.observed.cmp(&a.observed).then_with(|| mb.cmp(&ma)).then_with(|| b.width.total_cmp(&a.width))
        });
        let want_two = self.b.garage.is_some_and(|g| g.cars >= 2);
        let narrow = inn.w().min(inn.d()) < 6.5;
        for cand in ordered {
            if narrow && !cand.observed && self.b.garage.is_none() {
                continue;
            }
            let lp = self.f.to_local(cand.mid);
            let in_dir = -cand.out;
            let (in_s, in_t) = (in_dir.dot(self.f.u), in_dir.dot(self.f.v));
            let side = if in_t > 0.6 {
                0
            } else if in_t < -0.6 {
                1
            } else if in_s > 0.6 {
                2
            } else if in_s < -0.6 {
                3
            } else {
                continue;
            };
            let sizes: &[(f32, f32)] = if cand.width >= 4.2 || want_two {
                &[(5.8, 5.8), (5.2, 5.4), (3.5, 5.6), (3.1, 4.8)]
            } else {
                &[(3.6, 5.8), (3.2, 5.2), (3.0, 4.8)]
            };
            let (along_t, pos_dir) = (side <= 1, side % 2 == 0);
            let span_1d = |c: f32, bw: f32, lo: f32, hi: f32| {
                let mut a = (c - bw * 0.5).clamp(lo, (hi - bw).max(lo));
                let mut b = (a + bw).min(hi);
                if a - lo < 1.25 { a = lo; }
                if hi - b < 1.25 { b = hi; }
                (a, b)
            };
            for &(bw, bd) in sizes {
                let raw = if along_t {
                    let (s0, s1) = span_1d(lp.x, bw, inn.s0, inn.s1);
                    let (t0, t1) = if pos_dir {
                        let t0 = (lp.y + OUTER_WALL_M).clamp(inn.t0, (inn.t1 - 1.0).max(inn.t0));
                        (t0, (t0 + bd).min(inn.t1))
                    } else {
                        let t1 = (lp.y - OUTER_WALL_M).clamp((inn.t0 + 1.0).min(inn.t1), inn.t1);
                        ((t1 - bd).max(inn.t0), t1)
                    };
                    Rect { s0, s1, t0, t1 }
                } else {
                    let (t0, t1) = span_1d(lp.y, bw, inn.t0, inn.t1);
                    let (s0, s1) = if pos_dir {
                        let s0 = (lp.x + OUTER_WALL_M).clamp(inn.s0, (inn.s1 - 1.0).max(inn.s0));
                        (s0, (s0 + bd).min(inn.s1))
                    } else {
                        let s1 = (lp.x - OUTER_WALL_M).clamp((inn.s0 + 1.0).min(inn.s1), inn.s1);
                        ((s1 - bd).max(inn.s0), s1)
                    };
                    Rect { s0, s1, t0, t1 }
                };
                let grc = mask.snap_rect(raw);
                let (bay_w, bay_d) = if along_t { (grc.w(), grc.d()) } else { (grc.d(), grc.w()) };
                if bay_w < 2.8 || bay_d < 4.6 || mask.rect_valid_frac(grc) < 0.90 {
                    continue;
                }
                let door_w = cand.width.min(bay_w - 0.35).min(4.9);
                if door_w < 2.3 {
                    continue;
                }
                let half_d = door_w * 0.5 + 0.15;
                let (door_s, door_t, car_box) = if along_t {
                    let ds = lp.x.clamp(grc.s0 + half_d, grc.s1 - half_d);
                    let (dt, t0, t1) = if pos_dir { (grc.t0 - OUTER_WALL_M, grc.t0, (grc.t0 + 4.5).min(grc.t1)) } else { (grc.t1 + OUTER_WALL_M, (grc.t1 - 4.5).max(grc.t0), grc.t1) };
                    (ds, dt, Rect { s0: ds - 1.2, s1: ds + 1.2, t0, t1 })
                } else {
                    let dt = lp.y.clamp(grc.t0 + half_d, grc.t1 - half_d);
                    let (ds, s0, s1) = if pos_dir { (grc.s0 - OUTER_WALL_M, grc.s0, (grc.s0 + 4.5).min(grc.s1)) } else { (grc.s1 + OUTER_WALL_M, (grc.s1 - 4.5).max(grc.s0), grc.s1) };
                    (ds, dt, Rect { s0, s1, t0: dt - 1.2, t1: dt + 1.2 })
                };
                if mask.rect_valid_frac(car_box) < 0.98 {
                    continue;
                }
                let expanded = Rect { s0: grc.s0 - 0.5, s1: grc.s1 + 0.5, t0: grc.t0 - 0.5, t1: grc.t1 + 0.5 };
                if expanded.contains_pt(front_in.0, front_in.1) {
                    continue;
                }
                let mut rem = mask.clone();
                rem.clear_rect(grc);
                let rem_total = rem.cells.iter().filter(|&&c| c).count();
                if rem_total == 0 {
                    continue;
                }
                let conn = rem.connected_from(front_in);
                let main_n = conn.iter().filter(|&&c| c).count();
                let main_m2 = main_n as f32 * rem.dx * rem.dy;
                let min_house = if self.storeys == 1 { 36.0 } else { 24.0 };
                if (main_n as f32) < 0.92 * rem_total as f32 || main_m2 < min_house {
                    continue;
                }
                let adj = (0..rem.ny)
                    .flat_map(|y| (0..rem.nx).map(move |x| (x, y)))
                    .filter(|&(x, y)| conn[y * rem.nx + x])
                    .filter(|&(x, y)| {
                        let (s, t) = rem.cell_centre(x, y);
                        let ds = if s < grc.s0 { grc.s0 - s } else if s > grc.s1 { s - grc.s1 } else { 0.0 };
                        let dt = if t < grc.t0 { grc.t0 - t } else if t > grc.t1 { t - grc.t1 } else { 0.0 };
                        (ds <= rem.dx && dt == 0.0) || (dt <= rem.dy && ds == 0.0)
                    })
                    .count();
                if adj as f32 * rem.dx.min(rem.dy) < 1.0 {
                    continue;
                }
                let adj_mid = self.w(door_s, door_t);
                return Some((grc, GarageOpening { mid: adj_mid, width: door_w, out: cand.out, observed: cand.observed }));
            }
        }
        None
    }

    fn place_stair_core(&self, core_mask: &FloorMask, front_in: (f32, f32), grc: Option<Rect>, need_dual: bool) -> Option<Rect> {
        let inn = self.inner;
        let want_w = if need_dual && inn.w() >= 5.6 { 2.05 } else if inn.w() >= 5.4 { 1.8 } else { 1.5 };
        let want_d = (if need_dual && want_w < 2.0 { 4.8f32 } else { 4.2f32 }).min(inn.d());
        let mut xs: Vec<f32> = vec![front_in.0 - want_w * 0.5, inn.s0, inn.s1 - want_w];
        if let Some(g) = grc {
            xs.push(g.s1);
            xs.push(g.s0 - want_w);
        }
        xs.push((inn.s0 + inn.s1 - want_w) * 0.5);
        let strip_run = |rc: Rect, ds: isize, dt: isize| -> f32 {
            let cx = (((rc.centre().0 - core_mask.origin_s) / core_mask.dx).floor() as isize).clamp(0, core_mask.nx as isize - 1);
            let cy = (((rc.centre().1 - core_mask.origin_t) / core_mask.dy).floor() as isize).clamp(0, core_mask.ny as isize - 1);
            let mut x = if ds < 0 {
                ((rc.s0 - core_mask.origin_s) / core_mask.dx).round() as isize - 1
            } else if ds > 0 {
                ((rc.s1 - core_mask.origin_s) / core_mask.dx).round() as isize
            } else {
                cx
            };
            let mut y = if dt < 0 {
                ((rc.t0 - core_mask.origin_t) / core_mask.dy).round() as isize - 1
            } else if dt > 0 {
                ((rc.t1 - core_mask.origin_t) / core_mask.dy).round() as isize
            } else {
                cy
            };
            let mut k = 0usize;
            while x >= 0 && y >= 0 && (x as usize) < core_mask.nx && (y as usize) < core_mask.ny && core_mask.cells[y as usize * core_mask.nx + x as usize] {
                k += 1;
                x += ds;
                y += dt;
            }
            k as f32 * if ds != 0 { core_mask.dx } else { core_mask.dy }
        };
        let mut best: Option<(f32, Rect)> = None;
        for &raw_s0 in &xs {
            let mut s0 = raw_s0.clamp(inn.s0, (inn.s1 - want_w).max(inn.s0));
            let mut s1 = (s0 + want_w).min(inn.s1);
            if s0 - inn.s0 < MIN_ROOM_W && s0 - inn.s0 > 0.05 {
                s0 = inn.s0;
                s1 = (s0 + want_w).min(inn.s1);
            } else if inn.s1 - s1 < MIN_ROOM_W && inn.s1 - s1 > 0.05 {
                s1 = inn.s1;
                s0 = (s1 - want_w).max(inn.s0);
            }
            if let Some(g) = grc {
                if s0 > g.s1 && s0 - g.s1 < MIN_ROOM_W {
                    s0 = g.s1;
                    s1 = (s0 + want_w).min(inn.s1);
                } else if g.s0 > s1 && g.s0 - s1 < MIN_ROOM_W {
                    s1 = g.s0;
                    s0 = (s1 - want_w).max(inn.s0);
                }
            }
            for &raw_t0 in &[inn.t0, (inn.t0 + inn.t1 - want_d) * 0.5] {
                let mut t0 = raw_t0.clamp(inn.t0, (inn.t1 - want_d).max(inn.t0));
                let mut t1 = (t0 + want_d).min(inn.t1);
                if t0 - inn.t0 < MIN_ROOM_W {
                    t0 = inn.t0;
                    t1 = (t0 + want_d).min(inn.t1);
                }
                if inn.t1 - t1 < MIN_ROOM_W {
                    t1 = inn.t1;
                }
                let mut rc = core_mask.snap_rect(Rect { s0, s1, t0, t1 });
                if rc.w() < 1.2 || rc.d() < 2.6 || core_mask.rect_valid_frac(rc) < 0.98 {
                    continue;
                }
                let back_run = strip_run(rc, 0, 1);
                if back_run > 0.05 && back_run < 1.8 {
                    let ext = core_mask.snap_rect(Rect { t1: rc.t1 + back_run, ..rc });
                    if core_mask.rect_valid_frac(ext) >= 0.98 {
                        rc = ext;
                    }
                }
                let runs = [strip_run(rc, -1, 0), strip_run(rc, 1, 0), strip_run(rc, 0, -1), strip_run(rc, 0, 1)];
                let pinch: usize = runs.into_iter().filter(|&v| v > 0.1 && v < 2.15).count();
                let hits_door = (rc.t0 - front_in.1).abs() < 0.6 && ((rc.s0 - front_in.0).abs() < 0.35 || (rc.s1 - front_in.0).abs() < 0.35);
                let dist = (rc.centre().0 - front_in.0).hypot(rc.t0 - inn.t0);
                let score = dist + pinch as f32 * 8.0 + if hits_door { 6.0 } else { 0.0 };
                if best.is_none_or(|b| score < b.0) {
                    best = Some((score, rc));
                }
            }
        }
        best.map(|b| b.1).or_else(|| {
            let big = core_mask.largest_rect()?;
            let w = want_w.min(big.w());
            let d = want_d.min(big.d());
            let s0 = (front_in.0 - w * 0.5).clamp(big.s0, (big.s1 - w).max(big.s0));
            let t0 = (front_in.1 - 0.5).clamp(big.t0, (big.t1 - d).max(big.t0));
            Some(core_mask.snap_rect(Rect { s0, s1: s0 + w, t0, t1: t0 + d }))
        })
    }

    fn emit_core_stairs(&mut self, hall: Rect, from_k: usize, to_k: usize, basement: bool) -> Option<(f32, f32, f32)> {
        let dual = to_k > from_k && basement;
        let mut zone = None;
        for k in from_k..to_k {
            zone = Some(self.emit_stair_in_rect(hall, false, self.storey(k), self.storey(k + 1), dual, false, k % 2 == 1));
        }
        if basement {
            if let Some(bl) = self.below() {
                let z = self.emit_stair_in_rect(hall, false, bl, self.g, dual, true, true);
                zone.get_or_insert(z);
            }
        }
        zone
    }

    pub(super) fn house(
        &mut self,
        door_at: Option<Vec2>,
        candidates: &[GarageOpening],
        year: u16,
        pred: Option<crate::interior_model::Prediction>,
        surr: crate::interior_model::Surroundings,
        r: &mut R,
    ) {
        use RoomKind::*;
        let inn = self.inner;
        let basement = self.has_basement();
        let climbs = self.storeys > 1 || basement;
        let front_in = door_at.map_or((inn.s0 + inn.w() * 0.5, inn.t0 + 0.4), |p| {
            let lp = self.f.to_local(self.door_inward(p));
            (lp.x.clamp(inn.s0 + 0.12, inn.s1 - 0.12), lp.y.clamp(inn.t0 + 0.12, inn.t1 - 0.12))
        });

        let mut masks: Vec<FloorMask> = (0..self.storeys).map(|k| self.mask_for(self.storey(k))).collect();
        let garage_res = self.place_garage(candidates, &masks[0], front_in, surr);
        let grc = garage_res.map(|(rc, op)| {
            self.garage_door = Some(op);
            masks[0].clear_rect(rc);
            rc
        });

        let floor_m2: f32 = masks.iter().map(|m| m.area()).sum();
        let bedrooms = pred.map_or_else(|| 1 + [70.0, 110.0, 190.0, 280.0].iter().filter(|m2| floor_m2 >= **m2).count(), |p| p.bedrooms);
        let target_baths = pred.map_or(if bedrooms >= 4 { 2 } else { 1 }, |p| p.bathrooms);
        let tpl = crate::interior_model::pick_template(inn.w() / inn.d().max(1.0), bedrooms, grc.is_some(), false, r.0.below(3) as usize);
        let open_rate = pred.map_or(0.35, |p| p.open_plan_rate);
        let open_plan = tpl.is_some_and(|t| t.open_plan) || year >= 1985 || r.chance(open_rate);
        let flip_u = match (tpl, grc) {
            (Some(t), Some(g)) => {
                let gu = (g.centre().0 - inn.s0) / inn.w().max(1.0);
                t.rooms
                    .iter()
                    .find(|rm| rm.0 == GarageBay)
                    .map_or_else(|| r.chance(0.5), |rm| {
                        let tu = (rm.1 + rm.3) * 0.5;
                        ((1.0 - tu) - gu).abs() < (tu - gu).abs()
                    })
            }
            (Some(t), None) => {
                let du = (front_in.0 - inn.s0) / inn.w().max(1.0);
                t.rooms
                    .iter()
                    .find(|rm| rm.0 == Hall)
                    .map_or_else(|| r.chance(0.5), |rm| {
                        let tu = (rm.1 + rm.3) * 0.5;
                        ((1.0 - tu) - du).abs() < (tu - du).abs()
                    })
            }
            _ => r.chance(0.5),
        };

        let mut halls: Vec<Vec<Rect>> = vec![Vec::new(); self.storeys];
        let mut stair_zones: Vec<Option<(f32, f32, f32)>> = vec![None; self.storeys];
        if climbs {
            let mut core_mask = masks[0].clone();
            if self.storeys > 1 {
                let ov = core_mask.intersect(&masks[1]);
                if ov.area() >= 4.0 {
                    core_mask = ov;
                }
            }
            if basement {
                let bm = self.mask_for(0);
                let ov = core_mask.intersect(&bm);
                if ov.area() >= 4.0 {
                    core_mask = ov;
                }
            }
            if let Some(hall) = self.place_stair_core(&core_mask, front_in, grc, self.storeys > 1 && basement) {
                halls[0].push(hall);
                let mut reach_k = 0usize;
                for k in 1..self.storeys {
                    if masks[k].rect_valid_frac(hall) >= 0.9 {
                        halls[k].push(hall);
                        reach_k = k;
                    } else {
                        break;
                    }
                }
                let z0 = self.emit_core_stairs(hall, 0, reach_k, basement);
                for k in 0..=reach_k {
                    stair_zones[k] = z0;
                }
                for k in reach_k..self.storeys.saturating_sub(1) {
                    let mut ov = masks[k].intersect(&masks[k + 1]);
                    for &existing in &halls[k] {
                        ov.clear_rect(existing);
                    }
                    if let Some(sub) = self.place_stair_core(&ov, hall.centre(), None, false) {
                        let zs = self.emit_core_stairs(sub, k, k + 1, false);
                        halls[k].push(sub);
                        halls[k + 1].push(sub);
                        if stair_zones[k].is_none() {
                            stair_zones[k] = zs;
                        }
                        if stair_zones[k + 1].is_none() {
                            stair_zones[k + 1] = zs;
                        }
                    }
                }
            }
        } else if floor_m2 >= 65.0 && masks[0].area() >= 55.0 {
            let hw = 1.8f32.min(inn.w() * 0.25);
            let hd = 2.4f32.min(inn.d() * 0.35);
            let s0 = (front_in.0 - hw * 0.5).clamp(inn.s0, (inn.s1 - hw).max(inn.s0));
            let cand = masks[0].snap_rect(Rect { s0, s1: s0 + hw, t0: inn.t0, t1: inn.t0 + hd });
            let left = cand.s0 - inn.s0;
            let right = inn.s1 - cand.s1;
            if cand.w() >= 1.3 && cand.d() >= 1.6 && masks[0].rect_valid_frac(cand) >= 0.98 && (left < 0.1 || left >= 2.2) && (right < 0.1 || right >= 2.2) {
                halls[0].push(cand);
            }
        }

        for k in 0..self.storeys {
            let li = self.storey(k);
            let upper = k > 0;
            let mut free = masks[k].clone();
            let mut spots: Vec<Spot> = Vec::new();
            for &h in &halls[k] {
                spots.push(Spot { kind: Hall, rc: h, ensuite: false });
                free.clear_rect(h);
            }
            if !upper {
                if let Some(g) = grc {
                    spots.push(Spot { kind: GarageBay, rc: g, ensuite: false });
                }
            }
            let tpl_boxes = tpl.map_or_else(Vec::new, |t| map_template_boxes(t, inn, flip_u, upper, self.storeys > 1, target_baths >= 2));
            let mut free_rects = free.decompose(1.4, 0.9);
            let max_area = if upper { 28.0 } else { 32.0 };
            let mut leaves = Vec::new();
            for rc in free_rects.drain(..) {
                split_by_template(rc, &tpl_boxes, free.dx, free.dy, (free.origin_s, free.origin_t), (!upper).then_some(front_in), max_area, 0, &mut leaves);
            }
            merge_slivers(&mut leaves);
            let per_floor = bedrooms.max(if upper { 2 } else { 1 }).div_ceil(self.storeys.saturating_sub(1).max(1));
            let cap = if upper {
                (per_floor + target_baths.clamp(1, 2) + 1).clamp(3, 6)
            } else if self.storeys == 1 {
                (bedrooms + target_baths.clamp(1, 2) + 3).clamp(4, 7)
            } else {
                5
            };
            merge_excess(&mut leaves, cap);
            let mut room_spots = assign_kinds(&leaves, &tpl_boxes, upper, self.storeys > 1);
            spots.append(&mut room_spots);

            self.tune_floor_kinds(k, &mut spots, bedrooms, target_baths);
            let root_pt = if !upper {
                front_in
            } else {
                halls[k].first().map_or(front_in, |h| h.centre())
            };
            let used = self.connect_floor(li, k, &mut spots, root_pt, open_plan, stair_zones[k], r);
            if !upper {
                self.pick_back_door(&spots, &used, surr, r);
            }
            for (sp, &u) in spots.iter().zip(&used) {
                if u && sp.kind != Hall {
                    self.todo.push((li, sp.kind, sp.rc, None, false));
                }
            }
        }
    }

    fn tune_floor_kinds(&self, k: usize, spots: &mut Vec<Spot>, bedrooms: usize, target_baths: usize) {
        use RoomKind::*;
        let upper = k > 0;
        let need_bath = k == 1 || self.storeys == 1;
        fn relabel_by(spots: &mut [Spot], kind: RoomKind, keep: usize, key: fn(f32) -> f32, mut next: impl FnMut(&[Spot], usize) -> RoomKind) {
            let mut ids: Vec<usize> = (0..spots.len()).filter(|&i| spots[i].kind == kind).collect();
            ids.sort_by(|&a, &b| key(spots[a].rc.area()).total_cmp(&key(spots[b].rc.area())));
            for &i in ids.iter().skip(keep) {
                spots[i].kind = next(spots, i);
            }
        }
        if !upper {
            relabel_by(spots, Kitchen, 1, |a| (a - 12.0).abs(), |sp, i| {
                if !sp.iter().any(|s| s.kind == Dining) && sp[i].rc.is_habitable() { Dining } else { Utility }
            });
            relabel_by(spots, Utility, 1, |a| a, |sp, i| {
                if sp[i].rc.is_habitable() && !sp.iter().any(|s| s.kind == Dining) { Dining }
                else if sp[i].rc.is_habitable() && !sp.iter().any(|s| s.kind == Office) { Office }
                else { Storage }
            });
            if self.storeys > 1 {
                relabel_by(spots, Bathroom, usize::from(target_baths >= 2), |a| a, |sp, _| {
                    if !sp.iter().any(|s| s.kind == Utility) { Utility } else { Storage }
                });
            }
        } else {
            for sp in spots.iter_mut().filter(|sp| matches!(sp.kind, Living | Kitchen | Dining | Utility)) {
                sp.kind = if sp.rc.is_habitable() { Bedroom } else { Storage };
            }
        }

        for (_, want) in [(!upper, Living), (!upper, Kitchen), (upper || self.storeys == 1, Bedroom), (need_bath, Bathroom)]
            .into_iter()
            .filter(|w| w.0)
        {
            self.ensure_room(spots, want);
        }

        if upper || self.storeys == 1 {
            let max_baths = target_baths.clamp(1, 2);
            relabel_by(spots, Bathroom, max_baths, |a| (a - 5.5).abs(), |sp, i| {
                if sp[i].rc.is_habitable() { Bedroom } else { Storage }
            });
            let per_floor = bedrooms.max(if upper && spots.len() >= 4 { 2 } else { 1 }).div_ceil(self.storeys.saturating_sub(1).max(1));
            let mut beds: Vec<usize> = (0..spots.len()).filter(|&i| spots[i].kind == Bedroom).collect();
            beds.sort_by(|&a, &b| spots[a].rc.area().total_cmp(&spots[b].rc.area()));
            let spare = beds.len().saturating_sub(per_floor.max(2));
            for i in beds.into_iter().take(spare) {
                let bath_n = spots.iter().filter(|s| s.kind == Bathroom).count();
                spots[i].kind = if spots[i].rc.area() < 9.5 && bath_n < max_baths {
                    Bathroom
                } else if !spots.iter().any(|s| s.kind == Office) && spots[i].rc.is_habitable() {
                    Office
                } else {
                    Storage
                };
            }
            let baths: Vec<usize> = (0..spots.len()).filter(|&i| spots[i].kind == Bathroom).collect();
            if baths.len() >= 2 {
                if let Some(&bi) = baths.iter().find(|&&bi| spots.iter().any(|o| o.kind == Bedroom && o.rc.shared(&spots[bi].rc).is_some())) {
                    spots[bi].ensuite = true;
                }
            }
        }
        while let Some((i, j, u)) = (0..spots.len())
            .filter(|&i| spots[i].kind == Storage)
            .flat_map(|i| (i + 1..spots.len()).filter(|&j| spots[j].kind == Storage).map(move |j| (i, j)))
            .find_map(|(i, j)| full_edge_union(spots[i].rc, spots[j].rc, f32::INFINITY).map(|u| (i, j, u)))
        {
            spots[i].rc = u;
            spots.remove(j);
        }
        let max_area = |k: RoomKind| match k {
            Kitchen => 22.0,
            Living => 38.0,
            Bedroom => 26.0,
            Bathroom => 10.0,
            _ => f32::INFINITY,
        };
        let try_merge_into = |spots: &mut Vec<Spot>, idx: usize, allow: fn(RoomKind) -> bool| -> bool {
            let r = spots[idx].rc;
            let best = (0..spots.len())
                .filter(|&j| j != idx && allow(spots[j].kind))
                .filter_map(|j| full_edge_union(r, spots[j].rc, 3.0).filter(|u| u.area() <= max_area(spots[j].kind)).map(|u| (j, u)))
                .min_by(|a, b| a.1.area().total_cmp(&b.1.area()));
            if let Some((j, u)) = best {
                spots[j].rc = u;
                spots.remove(idx);
                true
            } else {
                false
            }
        };
        loop {
            let mut stos: Vec<usize> = (0..spots.len()).filter(|&i| spots[i].kind == Storage).collect();
            stos.sort_by(|&a, &b| spots[a].rc.is_habitable().cmp(&spots[b].rc.is_habitable()).then_with(|| spots[a].rc.area().total_cmp(&spots[b].rc.area())));
            let target = stos.iter().enumerate().find_map(|(idx, &i)| (idx > 0 || (spots[i].rc.is_habitable() && spots[i].rc.area() >= 14.0)).then_some(i));
            let Some(i) = target else { break };
            if try_merge_into(spots, i, |k| !matches!(k, Hall | GarageBay | Bathroom)) {
                continue;
            }
            if spots[i].rc.is_habitable() {
                let offs = spots.iter().filter(|s| s.kind == Office).count();
                spots[i].kind = if upper {
                    if offs == 0 { Office } else { Bedroom }
                } else if !spots.iter().any(|s| s.kind == Dining) {
                    Dining
                } else if offs == 0 {
                    Office
                } else if self.storeys == 1 || bedrooms >= 4 {
                    Bedroom
                } else if !spots.iter().any(|s| s.kind == Utility) {
                    Utility
                } else {
                    Dining
                };
            } else if !spots.iter().any(|s| s.kind == Utility) && spots[i].rc.w().min(spots[i].rc.d()) >= MIN_FITTED_W {
                spots[i].kind = Utility;
            } else {
                break;
            }
        }
        loop {
            let mut livs: Vec<usize> = (0..spots.len()).filter(|&i| spots[i].kind == Living).collect();
            if livs.len() <= usize::from(!upper) {
                break;
            }
            livs.sort_by(|&a, &b| spots[b].rc.area().total_cmp(&spots[a].rc.area()));
            let i = livs[usize::from(!upper)];
            if try_merge_into(spots, i, |k| !matches!(k, Hall | GarageBay | Bathroom)) {
                continue;
            }
            let offs = spots.iter().filter(|s| s.kind == Office).count();
            spots[i].kind = if upper {
                Bedroom
            } else if !spots.iter().any(|s| s.kind == Dining) && spots[i].rc.is_habitable() {
                Dining
            } else if offs < 1 && spots[i].rc.is_habitable() {
                Office
            } else if (self.storeys == 1 || bedrooms >= 4) && spots[i].rc.is_habitable() {
                Bedroom
            } else {
                Utility
            };
        }
        loop {
            let mut offs: Vec<usize> = (0..spots.len()).filter(|&i| spots[i].kind == Office).collect();
            if offs.len() <= 1 {
                break;
            }
            offs.sort_by(|&a, &b| (spots[a].rc.area() - 12.0).abs().total_cmp(&(spots[b].rc.area() - 12.0).abs()));
            let i = offs[1];
            if try_merge_into(spots, i, |k| matches!(k, Living | Dining | Bedroom | Office)) {
                continue;
            }
            if offs.len() <= 2 {
                break;
            }
            spots[i].kind = if upper || self.storeys == 1 || bedrooms >= 4 {
                Bedroom
            } else if !spots.iter().any(|s| s.kind == Dining) {
                Dining
            } else {
                Storage
            };
        }
    }

    fn pick_spare(spots: &[Spot], active: impl Fn(usize) -> bool, ok: impl Fn(&Rect) -> bool, smallest: bool) -> Option<usize> {
        use RoomKind::*;
        let spare = |i: usize| {
            let k = spots[i].kind;
            matches!(k, Storage | Utility | Office | Dining)
                || (!matches!(k, Hall | GarageBay) && (0..spots.len()).filter(|&j| active(j) && spots[j].kind == k).count() > 1)
        };
        (0..spots.len())
            .filter(|&i| active(i) && spare(i) && ok(&spots[i].rc))
            .max_by(|&a, &b| if smallest { spots[b].rc.area().total_cmp(&spots[a].rc.area()) } else { spots[a].rc.area().total_cmp(&spots[b].rc.area()) })
    }

    fn ensure_room(&self, spots: &mut Vec<Spot>, want: RoomKind) {
        use RoomKind::*;
        if spots.iter().any(|s| s.kind == want) {
            return;
        }
        let least = min_area_of(want);
        let fit = |rc: &Rect| rc.area() >= least && if habitable(want) { rc.is_habitable_shape() } else { rc.w().min(rc.d()) >= MIN_FITTED_W };
        if let Some(i) = Self::pick_spare(spots, |_| true, fit, want == Bathroom) {
            spots[i].kind = want;
            spots[i].ensuite = false;
            return;
        }
        let largest = (0..spots.len())
            .filter(|&i| !matches!(spots[i].kind, Hall | GarageBay))
            .max_by(|&a, &b| spots[a].rc.area().total_cmp(&spots[b].rc.area()));
        let Some(i) = largest else { return };
        let rc = spots[i].rc;
        let split_s = rc.w() >= rc.d();
        let want_frac = if want == Bathroom { (2.0 / rc.w().max(rc.d())).clamp(0.28, 0.45) } else { 0.5 };
        let (a, b) = if split_s {
            let cut = rc.s1 - rc.w() * want_frac;
            (Rect { s1: cut, ..rc }, Rect { s0: cut, ..rc })
        } else {
            let cut = rc.t1 - rc.d() * want_frac;
            (Rect { t1: cut, ..rc }, Rect { t0: cut, ..rc })
        };
        let ok_a = a.w().min(a.d()) >= if habitable(spots[i].kind) { 2.1 } else { MIN_FITTED_W } && a.area() >= min_area_of(spots[i].kind);
        if ok_a && fit(&b) {
            spots[i].rc = a;
            spots.push(Spot { kind: want, rc: b, ensuite: false });
            return;
        }
        if let Some(j) = Self::pick_spare(spots, |_| true, |r| r.area() >= least * 0.7, false) {
            spots[j].kind = want;
            spots[j].ensuite = false;
        }
    }

    fn door_spot(&self, li: usize, seg: Seg, zone: Option<(f32, f32, f32)>, w: f32, r: &mut R) -> Option<f32> {
        let (a, b) = seg;
        let len = (b.0 - a.0).hypot(b.1 - a.1);
        let half = w * 0.5 + 0.04;
        if len < 2.0 * half {
            return None;
        }
        let at = |k: f32| (a.0 + (b.0 - a.0) * k / len, a.1 + (b.1 - a.1) * k / len);
        let fits = |k: f32, check_zone: bool| {
            let on_stair = check_zone
                && zone.is_some_and(|(zs, za, zb)| {
                    (a.0 - b.0).abs() < 0.05 && (a.0 - zs).abs() < 0.6 && at(k + half).1 > za && at(k - half).1 < zb
                });
            let beside = |o: f32| self.inside_level(li, at(k).0 - (b.1 - a.1) / len * o, at(k).1 + (b.0 - a.0) / len * o, 0.08);
            !on_stair && beside(DOOR_REACH) && beside(-DOOR_REACH) && [k - half, k, k + half].iter().all(|x| self.inside_level(li, at(*x).0, at(*x).1, 0.1))
        };
        let n = ((len - 2.0 * half) / 0.2).floor() as u32;
        let first = r.0.below(n + 1);
        for check_zone in [true, false] {
            if let Some(k) = (0..=n).map(|i| half + ((first + i) % (n + 1)) as f32 * 0.2).find(|&k| fits(k, check_zone)) {
                return Some(k);
            }
        }
        None
    }

    fn connect_floor(
        &mut self,
        li: usize,
        k: usize,
        spots: &mut [Spot],
        root_pt: (f32, f32),
        open_plan: bool,
        zone: Option<(f32, f32, f32)>,
        r: &mut R,
    ) -> Vec<bool> {
        use RoomKind::*;
        if spots.is_empty() {
            return Vec::new();
        }
        let rp_w = self.w(root_pt.0, root_pt.1);
        let root = (0..spots.len())
            .filter(|&i| spots[i].kind != GarageBay)
            .find(|&i| sim::map::point_in_polygon(rp_w, &spots[i].rc.outline(self.f)))
            .or_else(|| {
                (0..spots.len())
                    .filter(|&i| spots[i].kind != GarageBay)
                    .find(|&i| spots[i].rc.contains_pt(root_pt.0, root_pt.1))
            })
            .or_else(|| {
                (0..spots.len())
                    .filter(|&i| spots[i].kind != GarageBay)
                    .min_by(|&a, &b| {
                        let da = (spots[a].rc.centre().0 - root_pt.0).hypot(spots[a].rc.centre().1 - root_pt.1);
                        let db = (spots[b].rc.centre().0 - root_pt.0).hypot(spots[b].rc.centre().1 - root_pt.1);
                        da.total_cmp(&db)
                    })
            })
            .unwrap_or(0);
        if k == 0 && !matches!(spots[root].kind, Hall | Living) {
            if !spots[root].rc.is_habitable() {
                spots[root].kind = Hall;
            } else if let Some(liv) = spots.iter().position(|s| s.kind == Living) {
                let prev = spots[root].kind;
                spots[root].kind = Living;
                spots[liv].kind = prev;
            } else {
                spots[root].kind = Living;
            }
        }

        let is = |spots: &[Spot], i: usize, j: usize, a: RoomKind, b: RoomKind| {
            (spots[i].kind, spots[j].kind) == (a, b) || (spots[i].kind, spots[j].kind) == (b, a)
        };
        let pairs: Vec<(usize, usize, Seg)> = (0..spots.len())
            .flat_map(|i| (i + 1..spots.len()).map(move |j| (i, j)))
            .filter_map(|(i, j)| spots[i].rc.shared(&spots[j].rc).map(|s| (i, j, s)))
            .collect();
        let merged = |spots: &[Spot], i: usize, j: usize| (open_plan && is(spots, i, j, Kitchen, Dining)) || (spots[i].kind == Hall && spots[j].kind == Hall);
        let mut reached = vec![false; spots.len()];
        reached[root] = true;
        let mut doors: Vec<(usize, f32, bool, f32)> = Vec::new();

        for relaxed in [false, true] {
            loop {
                while let Some(&(i, j, _)) = pairs.iter().find(|(i, j, _)| merged(spots, *i, *j) && reached[*i] != reached[*j]) {
                    reached[i] = true;
                    reached[j] = true;
                }
                let mut ways: Vec<(u8, usize, usize, usize)> = pairs
                    .iter()
                    .enumerate()
                    .flat_map(|(pi, (i, j, _))| [(pi, *i, *j), (pi, *j, *i)])
                    .filter(|(pi, from, to)| reached[*from] && !reached[*to] && !merged(spots, pairs[*pi].0, pairs[*pi].1))
                    .filter_map(|(pi, from, to)| {
                        let rank = way_rank(&spots[from], &spots[to]).or_else(|| {
                            if !relaxed || spots[from].kind == GarageBay {
                                None
                            } else if spots[from].kind == Bathroom {
                                Some(9)
                            } else {
                                Some(7)
                            }
                        })?;
                        Some((rank, pi, from, to))
                    })
                    .collect();
                ways.sort();
                let picked = [DOOR_W, NARROW_DOOR_W, 0.5]
                    .into_iter()
                    .find_map(|w| ways.iter().find_map(|(_, pi, from, to)| self.door_spot(li, pairs[*pi].2, zone, w, r).map(|at| (*pi, *from, *to, at, w))));
                let Some((pi, from, to, at, w)) = picked else { break };
                reached[to] = true;
                let upper = li > self.g;
                let spare_bed = |spots: &[Spot]| spots.iter().filter(|sp| sp.kind == Bedroom).count() > 1 || (!upper && self.storeys > 1);
                let from_hab = spots[from].rc.is_habitable();
                let adj_hall = |spots: &[Spot], idx: usize| spots.iter().enumerate().any(|(j, sp)| j != idx && sp.kind == Hall && sp.rc.shared(&spots[idx].rc).is_some());
                match (spots[from].kind, spots[to].kind) {
                    (Bathroom, Bedroom) => {
                        if from_hab {
                            spots[from].kind = Bedroom;
                            spots[to].kind = Bathroom;
                        } else if !adj_hall(spots, from) {
                            spots[from].kind = Hall;
                        } else {
                            spots[from].kind = Storage;
                        }
                    }
                    (Bathroom, _) if spots.iter().filter(|sp| sp.kind == Bathroom).count() > 1 => {
                        spots[from].kind = if from_hab {
                            if upper { Office } else { Dining }
                        } else if !adj_hall(spots, from) {
                            Hall
                        } else {
                            Utility
                        };
                    }
                    (Bedroom, Bedroom) => {
                        spots[from].kind = if spare_bed(spots) && spots.iter().filter(|s| s.kind == Office).count() < 2 {
                            Office
                        } else if !upper && !spots.iter().any(|s| s.kind == Living) {
                            Living
                        } else if !upper && !spots.iter().any(|s| s.kind == Dining) {
                            Dining
                        } else {
                            Hall
                        };
                    }
                    (Kitchen, Bathroom) if spots.iter().filter(|sp| sp.kind == Bathroom).count() > 1 || (!upper && self.storeys > 1) => spots[to].kind = Utility,
                    (Kitchen, Bedroom) if spare_bed(spots) => spots[to].kind = Dining,
                    (Bedroom, Kitchen) if spare_bed(spots) => spots[from].kind = Dining,
                    _ => {}
                }
                let open = spots[from].kind != GarageBay && spots[to].kind != GarageBay && (spots[from].kind == Hall || kind_open(spots[to].kind, r));
                doors.push((pi, at, open, w.max(NARROW_DOOR_W)));
            }
        }

        for (pi, (i, j, seg)) in pairs.iter().enumerate() {
            if !reached[*i] || !reached[*j] {
                continue;
            }
            let extra = is(spots, *i, *j, Kitchen, Dining) || is(spots, *i, *j, Living, Dining) && r.chance(0.5);
            if extra && !merged(spots, *i, *j) && !doors.iter().any(|d| d.0 == pi) {
                if let Some(at) = self.door_spot(li, *seg, zone, DOOR_W, r) {
                    doors.push((pi, at, true, DOOR_W));
                }
            }
        }
        for (pi, (i, j, seg)) in pairs.iter().enumerate() {
            if !reached[*i] && !reached[*j] {
                continue;
            }
            if merged(spots, *i, *j) && reached[*i] && reached[*j] {
                let len = (seg.1 .0 - seg.0 .0).hypot(seg.1 .1 - seg.0 .1);
                self.door(li, seg.0, seg.1, len * 0.5, true, (len - 0.2).clamp(DOOR_W, 1.8));
                continue;
            }
            self.wall(li, seg.0, seg.1);
            for (_, at, open, w) in doors.iter().filter(|d| d.0 == pi) {
                self.door(li, seg.0, seg.1, *at, *open, *w);
            }
        }
        let upper = li > self.g;
        let need_bath = k == 1 || self.storeys == 1;
        for (_, want) in [(!upper, Living), (!upper, Kitchen), (upper || self.storeys == 1, Bedroom), (need_bath, Bathroom)]
            .into_iter()
            .filter(|w| w.0)
        {
            if spots.iter().zip(&reached).any(|(sp, &u)| u && sp.kind == want) {
                continue;
            }
            if let Some(i) = Self::pick_spare(spots, |i| reached[i] && !(k == 0 && i == root), |_| true, false) {
                spots[i].kind = want;
            }
        }
        for (sp, &u) in spots.iter().zip(&reached) {
            if u {
                self.room(li, sp.kind, sp.rc);
            }
        }
        reached
    }

    fn pick_back_door(&mut self, spots: &[Spot], used: &[bool], surr: crate::interior_model::Surroundings, r: &mut R) {
        use crate::interior_model::Side;
        use RoomKind::*;
        let inn = self.inner;
        let rank = |k: RoomKind| [Utility, Kitchen, Hall, Dining, Living, Office, Storage, Bedroom].iter().position(|x| *x == k);
        let anchor = surr.backyard_anchor.map(|p| self.f.to_local(p));
        let garage_mid = self.garage_door.map(|g| g.mid);
        let mut pick_on = |side: Side| -> Option<Vec2> {
            if side == Side::Front {
                return None;
            }
            let rc = spots
                .iter()
                .zip(used)
                .filter(|(sp, &u)| u && sp.kind != GarageBay)
                .map(|(sp, _)| sp)
                .filter(|sp| match side {
                    Side::Rear => inn.t1 - sp.rc.t1 < 0.35 && sp.rc.w() >= 1.1,
                    Side::Left => sp.rc.s0 - inn.s0 < 0.35 && sp.rc.d() >= 1.1,
                    Side::Right => inn.s1 - sp.rc.s1 < 0.35 && sp.rc.d() >= 1.1,
                    Side::Front => false,
                })
                .filter_map(|sp| rank(sp.kind).map(|n| (n, sp.rc)))
                .min_by_key(|(n, _)| *n)?
                .1;
            let mut pick = |lo: f32, hi: f32, pref: Option<f32>| {
                let (a, b) = (lo + 0.55, (hi - 0.55).max(lo + 0.56));
                pref.map_or_else(|| r.range(a, b), |v| v.clamp(a, b))
            };
            let pt = match side {
                Side::Rear => self.w(pick(rc.s0, rc.s1, anchor.map(|a| a.x)), rc.t1 + OUTER_WALL_M),
                Side::Left => self.w(rc.s0 - OUTER_WALL_M, pick(rc.t0, rc.t1, anchor.map(|a| a.y))),
                Side::Right => self.w(rc.s1 + OUTER_WALL_M, pick(rc.t0, rc.t1, anchor.map(|a| a.y))),
                Side::Front => unreachable!(),
            };
            if garage_mid.is_some_and(|gm| gm.dist(pt) < 2.5) {
                return None;
            }
            Some(pt)
        };
        let pref = surr.backyard_side.filter(|&s| Some(s) != surr.driveway_side).unwrap_or(Side::Rear);
        self.back_door = pick_on(pref).or_else(|| pick_on(Side::Rear)).or_else(|| pick_on(Side::Left)).or_else(|| pick_on(Side::Right));
    }
}
