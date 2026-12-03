use super::{
    BuildingKind, Cell, LevelKind, Rect, RoomKind, Seg, Spot, B, CORRIDOR_W, DOOR_REACH, DOOR_W, GALLERY_D, HALL_W,
    MIN_FITTED_W, MIN_ROOM_W, NARROW_DOOR_W, OUTER_WALL_M, R, RANCH_W, SERVICE_W, SNUG_M2, SPLIT_W, STAIR_W, WING_D, WING_W,
};
use sim::map::Vec2;

fn part(share: f32, kinds: &'static [RoomKind]) -> Cell {
    Cell { share, fixed: 0.0, kinds, ensuite: false }
}

fn band(fixed: f32, kinds: &'static [RoomKind]) -> Cell {
    Cell { share: 0.0, fixed, kinds, ensuite: false }
}

fn living(d: f32, w: f32, main: bool, alone: bool, upstairs: bool) -> Vec<Cell> {
    use RoomKind::*;
    const SERVICE: &[RoomKind] = &[Bathroom, Utility];
    match (main, alone) {
        (true, true) if d >= 11.0 => vec![part(1.2, &[Living]), part(0.9, &[Dining]), band(1.5, SERVICE), part(1.0, &[Kitchen])],
        (true, _) if d >= 10.5 => vec![part(1.2, &[Living]), part(0.9, &[Dining]), part(1.0, &[Kitchen])],
        (true, _) if d >= 8.5 && !upstairs => vec![part(1.2, &[Living]), part(1.0, &[Kitchen]), band(1.8, &[Utility])],
        (true, _) if d >= 4.8 => vec![part(1.2, &[Living]), part(1.0, &[Kitchen])],
        (true, _) if w >= SPLIT_W => vec![part(1.0, &[Kitchen, Living])],
        (true, _) => vec![part(1.0, &[Living])],
        (false, _) if d >= 10.5 => vec![part(1.1, &[Office]), band(1.5, SERVICE), part(1.0, &[Living])],
        (false, _) if d >= 9.0 => vec![part(1.1, &[Dining]), band(1.5, SERVICE), part(1.0, &[Office])],
        (false, _) if d >= 6.2 => vec![part(1.0, &[Dining]), band(1.5, SERVICE)],
        (false, _) if d < 4.8 => vec![part(1.0, &[Kitchen])],
        (false, _) => vec![part(1.0, &[Dining])],
    }
}

fn sleeping(d: f32, main: bool, bath: bool, ensuite: bool, lone: bool) -> Vec<Cell> {
    const WASH: &[RoomKind] = &[RoomKind::Bathroom, RoomKind::Storage];
    let bed = |share| part(share, &[RoomKind::Bedroom]);
    let mut cells = if d >= 11.5 { vec![bed(1.1), bed(1.0), bed(1.0)] } else if d >= 6.4 { vec![bed(1.1), bed(1.0)] } else { vec![bed(1.0)] };
    if bath {
        let cell = band(if d >= 4.4 { 2.0 } else { 1.4 }, WASH);
        if lone { cells.push(cell); } else { cells.insert(1, cell); }
    }
    if main && ensuite && d >= if bath { 11.0 } else { 8.5 } {
        cells.insert(1, Cell { ensuite: true, ..band(1.8, WASH) });
    }
    cells
}

fn wing(side: Rect, hall_right: bool, bath: bool, kinds: &[RoomKind]) -> Vec<Spot> {
    let two = side.d() >= WING_D;
    let mid = if two { (side.t0 + side.t1) * 0.5 } else { side.t1 - CORRIDOR_W * 0.5 };
    let rows = [(side.t0, mid - CORRIDOR_W * 0.5, bath && !two), (mid + CORRIDOR_W * 0.5, side.t1, bath)];
    let n = ((side.w() / 3.6).round() as usize).clamp(2, if two { 3 } else { 4 });
    let mut out = vec![Spot { kind: RoomKind::Hall, rc: Rect { t0: rows[0].1, t1: rows[1].0, ..side }, ensuite: false }];
    let mut kinds = kinds.iter().cycle();
    for (t0, t1, wash) in rows.into_iter().take(1 + two as usize) {
        let near = if wash { SERVICE_W } else { side.w() / n as f32 };
        let rest = (side.w() - near) / (n - 1) as f32;
        for i in 0..n {
            let (a, b) = if i == 0 { (0.0, near) } else { (near + rest * (i - 1) as f32, near + rest * i as f32) };
            let (s0, s1) = if hall_right { (side.s1 - b, side.s1 - a) } else { (side.s0 + a, side.s0 + b) };
            out.push(Spot { kind: if wash && i == 0 { RoomKind::Bathroom } else { *kinds.next().expect("kinds") }, rc: Rect { s0, s1, t0, t1 }, ensuite: false });
        }
    }
    out
}

fn recast(spots: &mut [Spot], size: &[f32], want: RoomKind, from: &[RoomKind]) {
    if spots.iter().any(|sp| sp.kind == want) {
        return;
    }
    let habitable = matches!(want, RoomKind::Living | RoomKind::Kitchen | RoomKind::Dining | RoomKind::Bedroom | RoomKind::Office);
    let fit = |i: &usize| from.contains(&spots[*i].kind) && !spots[*i].ensuite && size[*i] >= if want == RoomKind::Bathroom { 2.5 } else { 4.0 };
    let good = |i: &usize| !habitable || { let (s, l) = (spots[*i].rc.w().min(spots[*i].rc.d()), spots[*i].rc.w().max(spots[*i].rc.d())); s >= 2.1 && l <= s * 3.1 };
    let by_size = |a: &usize, b: &usize| good(a).cmp(&good(b)).then(size[*a].total_cmp(&size[*b]));
    let pick = if want == RoomKind::Bathroom { (0..spots.len()).filter(fit).min_by(by_size) } else { (0..spots.len()).filter(fit).max_by(by_size) };
    if let Some(i) = pick {
        spots[i].kind = want;
    }
}

fn cottage(d: f32, split: bool) -> Vec<Cell> {
    use RoomKind::*;
    if split && d < 7.0 {
        return vec![part(1.2, &[Kitchen, Living]), part(1.0, &[Bathroom, Bedroom])];
    }
    let rooms: [(f32, Cell); 5] = [(0.0, part(1.2, &[Living])), (4.8, part(0.9, &[Kitchen])), (6.4, band(1.6, &[Bathroom, Storage])), (7.0, part(1.0, &[Bedroom])), (13.0, part(1.0, &[Bedroom]))];
    rooms.into_iter().filter(|(min, _)| d >= *min).map(|(_, c)| c).collect()
}

fn stack(side: Rect, hall_right: bool, cells: &[Cell]) -> Vec<Spot> {
    let fixed: f32 = cells.iter().map(|c| c.fixed).sum();
    let shares: f32 = cells.iter().map(|c| c.share).sum::<f32>().max(1e-3);
    let near = SERVICE_W.min(side.w());
    let cut = if hall_right { side.s1 - near } else { side.s0 + near };
    let mut t = side.t0;
    let mut out = Vec::new();
    for c in cells {
        let t1 = t + c.fixed + (side.d() - fixed).max(0.0) * c.share / shares;
        let split = c.kinds.len() > 1 && side.w() - near >= 1.2;
        for (i, kind) in c.kinds.iter().take(if split { 2 } else { 1 }).enumerate() {
            let (s0, s1) = match (split, (i == 0) == hall_right) {
                (false, _) => (side.s0, side.s1),
                (true, true) => (cut, side.s1),
                (true, false) => (side.s0, cut),
            };
            out.push(Spot { kind: *kind, rc: Rect { s0, s1, t0: t, t1 }, ensuite: c.ensuite });
        }
        t = t1;
    }
    out
}

fn shared(a: &Rect, b: &Rect) -> Option<Seg> {
    let (s0, s1, t0, t1) = (a.s0.max(b.s0), a.s1.min(b.s1), a.t0.max(b.t0), a.t1.min(b.t1));
    if (t0 - t1).abs() < 0.02 && s1 - s0 > 0.3 {
        Some(((s0, t0), (s1, t0)))
    } else if (s0 - s1).abs() < 0.02 && t1 - t0 > 0.3 {
        Some(((s0, t0), (s0, t1)))
    } else {
        None
    }
}

fn way_rank(from: &Spot, to: &Spot) -> Option<u8> {
    use RoomKind::*;
    if to.ensuite {
        return (from.kind == Bedroom).then_some(0);
    }
    match (from.kind, to.kind) {
        (Bathroom | GarageBay, _) => None,
        (Hall, _) => Some(0),
        (Kitchen, Utility) | (Utility, GarageBay) | (Kitchen | Living | Dining, Kitchen | Living | Dining | Office) => Some(1),
        (Bedroom, Kitchen) | (Kitchen, Bedroom) => Some(6),
        (Bedroom, _) => Some(4),
        (Kitchen, Bathroom) => Some(5),
        _ => Some(2),
    }
}

fn kind_open(kind: RoomKind, r: &mut R) -> bool {
    let p = match kind {
        RoomKind::Hall => return true,
        RoomKind::Bedroom => 0.55,
        RoomKind::Bathroom => 0.45,
        RoomKind::Utility | RoomKind::Storage => 0.5,
        _ => 0.85,
    };
    r.chance(p)
}

impl<'a> B<'a> {
    fn column(&self, side: Rect, hall_right: bool, cells: &[Cell]) -> Vec<Spot> {
        let n = (side.d() / 0.25).ceil().max(1.0) as usize;
        let step = side.d() / n as f32;
        let across = |i: usize| (0..(side.w() / 0.25) as usize).filter(|k| self.inside_at(side.s0 + 0.125 + *k as f32 * 0.25, side.t0 + (i as f32 + 0.5) * step, 0.0)).count() as f32;
        let floor: Vec<f32> = (0..n).map(across).collect();
        let total: f32 = floor.iter().sum();
        let fair = |t: f32| {
            let mut left = (t - side.t0) / side.d() * total;
            for (i, w) in floor.iter().enumerate() {
                if left <= *w {
                    return side.t0 + (i as f32 + left / w.max(1e-3)) * step;
                }
                left -= w;
            }
            side.t1
        };
        let mut spots = stack(side, hall_right, cells);
        for sp in spots.iter_mut().filter(|_| total > 0.0) {
            (sp.rc.t0, sp.rc.t1) = (fair(sp.rc.t0), fair(sp.rc.t1));
        }
        spots
    }

    fn trim(&self, rc: Rect) -> Rect {
        let steps = |a: f32, b: f32| (0..((b - a) / 0.25).ceil() as usize).map(move |i| (a + i as f32 * 0.25, (a + (i + 1) as f32 * 0.25).min(b)));
        let mid = |x: (f32, f32)| (x.0 + x.1) * 0.5;
        let ss: Vec<(f32, f32)> = steps(rc.s0, rc.s1).filter(|s| steps(rc.t0, rc.t1).any(|t| self.inside_at(mid(*s), mid(t), 0.0))).collect();
        let ts: Vec<(f32, f32)> = steps(rc.t0, rc.t1).filter(|t| steps(rc.s0, rc.s1).any(|s| self.inside_at(mid(s), mid(*t), 0.0))).collect();
        match (ss.first(), ss.last(), ts.first(), ts.last()) {
            (Some(a), Some(b), Some(c), Some(d)) => Rect { s0: a.0, s1: b.1, t0: c.0, t1: d.1 },
            _ => rc,
        }
    }

    pub(super) fn house(&mut self, door_at: Option<Vec2>, attached_door: Option<Vec2>, year: u16, pred: Option<crate::interior_model::Prediction>, surr: crate::interior_model::Surroundings, r: &mut R) {
        use crate::interior_model::Side;
        let inn = self.inner;
        let d = inn.d();
        let basement = self.below().is_some_and(|l| self.level(l).kind == LevelKind::Basement);
        let climbs = self.storeys > 1 || basement;
        let hall_w = (if !climbs { HALL_W + 0.1 } else if inn.w() >= 5.0 { 2.0 } else { STAIR_W + 0.75 }).min(inn.w());
        let door_s = door_at.map_or((inn.s0 + inn.s1) * 0.5, |p| self.f.to_local(p).x);
        let mut h0 = (door_s - hall_w * 0.5).clamp(inn.s0, inn.s1 - hall_w);
        if h0 - inn.s0 < MIN_ROOM_W && door_s <= inn.s0 + hall_w - 0.15 {
            h0 = inn.s0;
        }
        if inn.s1 - h0 - hall_w < MIN_ROOM_W && door_s >= inn.s1 - hall_w + 0.15 && inn.s1 - hall_w - inn.s0 >= h0 - inn.s0 {
            h0 = inn.s1 - hall_w;
        }
        let hall = Rect { s0: h0, s1: h0 + hall_w, t0: inn.t0, t1: inn.t1 };
        let mut sides = [(Rect { s0: inn.s0, s1: hall.s0, ..inn }, true), (Rect { s0: hall.s1, s1: inn.s1, ..inn }, false)].into_iter().map(|(rc, at)| (self.trim(rc), at)).filter(|(rc, _)| rc.w() >= 1.5).collect::<Vec<_>>();
        sides.sort_by(|a, b| b.0.w().total_cmp(&a.0.w()));
        let halls = |rc: &Rect| rc.w() >= WING_W && rc.d() >= WING_D || rc.w() >= RANCH_W && rc.d() >= GALLERY_D;
        let mouth = |hall_right: bool| sides.iter().find(|(rc, at)| *at == hall_right && halls(rc)).map(|(rc, _)| if rc.d() >= WING_D { (rc.t0 + rc.t1) * 0.5 } else { rc.t1 - CORRIDOR_W * 0.5 });
        let lanes = [(hall.s0 + STAIR_W * 0.5 + 0.05, mouth(true)), (hall.s1 - STAIR_W * 0.5 - 0.05, mouth(false))];
        let right_first = hall.s0 - inn.s0 > 0.05 && inn.s1 - hall.s1 < 0.05;
        let bath_d = if self.storeys > 1 && hall_w >= 1.9 && d >= 9.5 { 2.4 } else { 0.0 };
        let landing = Rect { t1: hall.t1 - bath_d, ..hall };
        let zone = climbs.then(|| self.stairs(landing, if right_first { [lanes[1], lanes[0]] } else { lanes }, basement)).filter(|_| self.stair_cut.is_none()).map(|(s, a, b)| (if s > hall.s0 + hall.w() * 0.5 { hall.s1 } else { hall.s0 }, a, b));
        let lone = sides.is_empty();
        if lone {
            sides.push((inn, true));
        }
        let floor_m2 = self.usable(inn) * self.storeys as f32;
        let roomy = floor_m2 >= 170.0;
        let bedrooms = pred.map_or_else(|| 1 + [70.0, 110.0, 190.0, 280.0].iter().filter(|m2| floor_m2 >= **m2).count(), |p| p.bedrooms);
        let target_baths = pred.map_or(if bedrooms >= 4 { 2 } else { 1 }, |p| p.bathrooms);
        let want_garage = self.b.kind == BuildingKind::House && inn.w() >= 7.5 && inn.d() >= 6.0 && !lone && attached_door.is_some();
        let tpl = crate::interior_model::pick_template(inn.w() / inn.d().max(1.0), bedrooms, want_garage, false, r.0.below(3) as usize);
        let open_rate = pred.map_or(0.35, |p| p.open_plan_rate);
        let open_plan = tpl.is_some_and(|t| t.open_plan) || year >= 1985 || r.chance(open_rate);
        let snug = self.storeys == 1 && sides.len() == 2 && self.usable(sides[1].0) < SNUG_M2;
        let garage_bay = if let Some(gp) = attached_door.filter(|_| want_garage) {
            let cars = self.b.garage.map_or(if inn.w() >= 11.0 { 2.0 } else { 1.0 }, |g| g.cars.clamp(1, 3) as f32);
            let gs = self.f.to_local(gp).x;
            let want_left = gs < (hall.s0 + hall.s1) * 0.5;
            sides
                .iter()
                .position(|(rc, hr)| *hr == want_left && rc.w() >= 3.2 && rc.d() >= 5.2)
                .or_else(|| sides.iter().position(|(rc, _)| rc.w() >= 3.2 && rc.d() >= 5.2))
                .map(|si| {
                    let (rc, hr) = sides[si];
                    let gw = (cars * 2.8 + 0.5).clamp(3.2, rc.w().min(6.4));
                    let gd = 5.8f32.min(rc.d());
                    let grc = if hr { Rect { s0: rc.s0, s1: rc.s0 + gw, t0: rc.t0, t1: rc.t0 + gd } } else { Rect { s0: rc.s1 - gw, s1: rc.s1, t0: rc.t0, t1: rc.t0 + gd } };
                    (si, self.trim(grc))
                })
                .filter(|(_, grc)| grc.w() >= 2.8 && grc.d() >= 4.5 && self.usable(*grc) >= 13.0)
        } else {
            None
        };
        use RoomKind::*;
        for k in 0..self.storeys {
            let li = self.storey(k);
            let upper = k > 0;
            let mut spots: Vec<Spot> = (!lone).then_some(Spot { kind: Hall, rc: if upper { landing } else { hall }, ensuite: false }).into_iter().collect();
            if upper && bath_d > 0.0 {
                spots.push(Spot { kind: Bathroom, rc: Rect { t0: landing.t1, ..hall }, ensuite: false });
            }
            for (i, (side, hall_right)) in sides.iter().enumerate() {
                let mut side = *side;
                if !upper {
                    if let Some((gi, grc)) = garage_bay {
                        if gi == i {
                            spots.push(Spot { kind: GarageBay, rc: grc, ensuite: false });
                            self.garage_door = attached_door;
                            let rem_d = Rect { t0: grc.t1, ..side };
                            let rem_s = if *hall_right { Rect { s0: grc.s1, ..side } } else { Rect { s1: grc.s0, ..side } };
                            if rem_d.d() >= 2.2 {
                                side = self.trim(rem_d);
                            } else if rem_s.w() >= 2.2 {
                                side = self.trim(rem_s);
                            } else {
                                continue;
                            }
                        }
                    }
                }
                let bath = if upper { bath_d == 0.0 && i + 1 == sides.len() && (!lone || k == 1) } else { self.storeys == 1 };
                let beds = upper || self.storeys == 1 && i > 0 && !snug;
                let d = side.d();
                let wide = side.w() >= RANCH_W;
                if wide && !beds && d >= WING_D {
                    let near = (side.w() * 0.45).clamp(4.2, 7.5);
                    let cut = if *hall_right { side.s1 - near } else { side.s0 + near };
                    let (day, far) = if *hall_right { (Rect { s0: cut, ..side }, Rect { s1: cut, ..side }) } else { (Rect { s1: cut, ..side }, Rect { s0: cut, ..side }) };
                    let night = self.storeys == 1 && sides.len() == 1;
                    spots.extend(self.column(day, *hall_right, &living(d, day.w(), i == 0, sides.len() == 1, self.storeys > 1)));
                    spots.extend(match (far.w() >= WING_W, night) {
                        (true, _) => wing(far, *hall_right, night, if night { &[Bedroom] } else { &[Office, Living, Utility, Dining, Storage] }),
                        (false, true) => self.column(far, *hall_right, &sleeping(d, false, true, false, false)),
                        (false, false) => self.column(far, *hall_right, &living(d, far.w(), false, false, true)),
                    });
                    continue;
                }
                let cells = if snug && i > 0 {
                    vec![part(1.0, &[Utility])]
                } else if wide && (GALLERY_D..WING_D).contains(&d) || beds && side.w() >= WING_W && d >= WING_D {
                    spots.extend(wing(side, *hall_right, bath, if beds { &[Bedroom] } else if i == 0 { &[Living, Kitchen, Dining, Office] } else { &[Dining, Office, Utility, Storage] }));
                    continue;
                } else if beds {
                    sleeping(d, i == 0, bath, upper && roomy && side.w() >= 3.2, lone)
                } else if self.storeys > 1 || sides.len() > 1 && !snug {
                    living(d, side.w(), i == 0, sides.len() == 1, self.storeys > 1)
                } else {
                    cottage(d, !lone && side.w() >= SPLIT_W)
                };
                spots.extend(self.column(side, *hall_right, &cells));
            }
            for sp in &mut spots {
                sp.rc = self.trim(sp.rc);
            }
            spots.retain(|sp| sp.kind == Hall && self.usable(sp.rc) >= 0.7 && sp.rc.w().min(sp.rc.d()) >= 0.7 || self.usable(sp.rc) >= 1.5 && sp.rc.w().min(sp.rc.d()) >= 0.9);
            let mut si = 0;
            while si < spots.len() {
                let (k, rc) = (spots[si].kind, spots[si].rc);
                let (w, d) = (rc.w(), rc.d());
                if matches!(k, Living | Kitchen | Dining | Bedroom | Office) && w.max(d) > w.min(d) * 2.8 && w.max(d) >= 5.0 {
                    let (a, b) = if w > d { let s = (rc.s0 + rc.s1) * 0.5; (self.trim(Rect { s1: s, ..rc }), self.trim(Rect { s0: s, ..rc })) } else { let t = (rc.t0 + rc.t1) * 0.5; (self.trim(Rect { t1: t, ..rc }), self.trim(Rect { t0: t, ..rc })) };
                    if self.usable(a) >= 4.0 && self.usable(b) >= 4.0 {
                        spots[si].rc = a;
                        spots.push(Spot { kind: match k { Kitchen => Dining, Living | Dining => Office, _ => k }, rc: b, ensuite: false });
                        continue;
                    }
                }
                si += 1;
            }
            let size: Vec<f32> = spots.iter().map(|sp| self.usable(sp.rc)).collect();
            for (sp, m2) in spots.iter_mut().zip(&size) {
                let least = match sp.kind {
                    Kitchen => 4.0,
                    Bathroom => 2.6,
                    Bedroom | Office => 5.0,
                    Living | Dining => 6.0,
                    _ => 0.0,
                };
                let whole = if sp.kind == Bathroom { 0.6 } else { 0.45 };
                let habitable = matches!(sp.kind, Living | Kitchen | Dining | Bedroom | Office);
                let (short, long) = (sp.rc.w().min(sp.rc.d()), sp.rc.w().max(sp.rc.d()));
                if *m2 < least || least > 0.0 && (*m2 < whole * sp.rc.area() || short < if habitable { 2.1 } else { MIN_FITTED_W } || habitable && long > short * 3.1) {
                    sp.kind = if upper || inn.t1 - sp.rc.t1 > 0.05 { Storage } else { Utility };
                }
            }
            if !upper {
                recast(&mut spots, &size, Living, &[Dining, Office]);
                recast(&mut spots, &size, Kitchen, &[Dining, Office, Utility, Storage]);
                if !spots.iter().any(|sp| sp.kind == Kitchen) && spots.iter().filter(|sp| sp.kind == Living).count() > 1 {
                    spots.iter_mut().rfind(|sp| sp.kind == Living).expect("counted").kind = Kitchen;
                }
            }
            if upper || self.storeys == 1 {
                recast(&mut spots, &size, Bedroom, &[Office, Dining, Storage, Utility]);
                let several = spots.iter().filter(|sp| sp.kind == Bedroom).count() > 1;
                recast(&mut spots, &size, Bathroom, if several { &[Storage, Utility, Bedroom] } else { &[Storage, Utility, Office, Dining] });
                let mut beds: Vec<usize> = (0..spots.len()).filter(|i| spots[*i].kind == Bedroom).collect();
                beds.sort_by(|a, b| size[*a].total_cmp(&size[*b]));
                let spare = beds.len().saturating_sub(bedrooms.div_ceil(self.storeys.saturating_sub(1).max(1)));
                for (n, i) in beds.into_iter().take(spare).enumerate() {
                    let washes = spots.iter().filter(|sp| sp.kind == Bathroom).count();
                    spots[i].kind = if size[i] < 9.0 && washes < target_baths { Bathroom } else if size[i] < 7.0 { Storage } else { [Office, Living][n % 2] };
                }
            }
            if k > 1 && spots.len() <= 2 {
                for sp in spots.iter_mut().filter(|sp| sp.kind == Bathroom) { sp.kind = Office; }
            }
            let need_bath = k == 1 || self.storeys == 1;
            let wanted = [(!upper, Living), (!upper, Kitchen), (upper || self.storeys == 1, Bedroom), (need_bath, Bathroom)];
            for (_, want) in wanted.into_iter().filter(|w| w.0) { self.ensure(&mut spots, want); }
            for i in 0..spots.len() {
                spots[i].ensuite &= spots.iter().any(|o| o.kind == Bedroom && shared(&o.rc, &spots[i].rc).is_some());
            }
            let used = self.floor(li, &mut spots, open_plan, zone, r);
            if !upper {
                let rank = |k: RoomKind| [Utility, Kitchen, Hall, Dining, Living, Office, Storage, Bedroom].iter().position(|x| *x == k);
                let anchor = surr.backyard_anchor.map(|p| self.f.to_local(p));
                let mut pick_on = |side: Side| -> Option<Vec2> {
                    if side == Side::Front {
                        return None;
                    }
                    let rc = spots
                        .iter()
                        .filter(|sp| match side {
                            Side::Rear => inn.t1 - sp.rc.t1 < 0.08 && sp.rc.w() >= 1.1,
                            Side::Left => sp.rc.s0 - inn.s0 < 0.08 && sp.rc.d() >= 1.1,
                            Side::Right => inn.s1 - sp.rc.s1 < 0.08 && sp.rc.d() >= 1.1,
                            Side::Front => false,
                        })
                        .filter_map(|sp| rank(sp.kind).map(|n| (n, sp.rc)))
                        .min_by_key(|(n, _)| *n)?
                        .1;
                    let mut pick = |lo: f32, hi: f32, pref: Option<f32>| {
                        let (a, b) = (lo + 0.55, (hi - 0.55).max(lo + 0.56));
                        pref.map_or_else(|| r.range(a, b), |v| v.clamp(a, b))
                    };
                    Some(match side {
                        Side::Rear => self.w(pick(rc.s0, rc.s1, anchor.map(|a| a.x)), inn.t1 + OUTER_WALL_M),
                        Side::Left => self.w(inn.s0 - OUTER_WALL_M, pick(rc.t0, rc.t1, anchor.map(|a| a.y))),
                        Side::Right => self.w(inn.s1 + OUTER_WALL_M, pick(rc.t0, rc.t1, anchor.map(|a| a.y))),
                        Side::Front => unreachable!(),
                    })
                };
                let pref = surr.backyard_side.unwrap_or(Side::Rear);
                self.back_door = pick_on(pref).or_else(|| pick_on(Side::Rear));
            }
            self.todo.extend(spots.iter().zip(used).filter(|(_, u)| *u).map(|(sp, _)| (li, sp.kind, sp.rc)));
        }
    }

    fn ensure(&self, spots: &mut Vec<Spot>, want: RoomKind) {
        use RoomKind::*;
        if spots.iter().any(|s| s.kind == want) { return }
        let least = if want == Bathroom { 2.6 } else { 5.0 };
        let wide = |rc: &Rect| rc.w().min(rc.d()) >= MIN_FITTED_W;
        let spare = |s: &Spot| matches!(s.kind, Storage | Utility | Office | Dining) || s.kind != Hall && spots.iter().filter(|o| o.kind == s.kind).count() > 1;
        let pick = (0..spots.len()).filter(|&i| spare(&spots[i]) && wide(&spots[i].rc) && self.usable(spots[i].rc) >= least).max_by(|&a, &b| self.usable(spots[a].rc).total_cmp(&self.usable(spots[b].rc)));
        if let Some(i) = pick { (spots[i].kind, spots[i].ensuite) = (want, false); return }
        let fallback = (0..spots.len()).filter(|&i| spare(&spots[i])).max_by(|&a, &b| self.usable(spots[a].rc).total_cmp(&self.usable(spots[b].rc)));
        if let Some(i) = fallback.filter(|&i| self.usable(spots[i].rc) >= least * 0.7) {
            (spots[i].kind, spots[i].ensuite) = (want, false);
            return;
        }
        let Some(i) = (0..spots.len()).filter(|&i| spots[i].kind != Hall).max_by(|&a, &b| self.usable(spots[a].rc).total_cmp(&self.usable(spots[b].rc))) else { return };
        let rc = spots[i].rc;
        let (a, b) = if rc.w() > rc.d() { let s = (rc.s0 + rc.s1) * 0.5; (Rect { s1: s, ..rc }, Rect { s0: s, ..rc }) } else { let t = (rc.t0 + rc.t1) * 0.5; (Rect { t1: t, ..rc }, Rect { t0: t, ..rc }) };
        let (a, b) = if self.usable(a) >= self.usable(b) { (a, b) } else { (b, a) };
        if self.usable(b) < least || !wide(&a) || !wide(&b) {
            if want == Living && !matches!(spots[i].kind, Kitchen | Bathroom) {
                spots[i].kind = Living;
            }
            return;
        }
        spots[i].rc = a;
        spots.push(Spot { kind: want, rc: b, ensuite: false });
    }

    fn door_spot(&self, seg: Seg, zone: Option<(f32, f32, f32)>, w: f32, r: &mut R) -> Option<f32> {
        let (a, b) = seg;
        let len = (b.0 - a.0).hypot(b.1 - a.1);
        let half = w * 0.5 + 0.05;
        let at = |k: f32| (a.0 + (b.0 - a.0) * k / len, a.1 + (b.1 - a.1) * k / len);
        let fits = |k: f32| {
            let on_stair = zone.is_some_and(|(zs, za, zb)| (a.0 - zs).abs() < 0.05 && (b.0 - zs).abs() < 0.05 && at(k + half).1 > za && at(k - half).1 < zb);
            let beside = |o: f32| self.inside_at(at(k).0 - (b.1 - a.1) / len * o, at(k).1 + (b.0 - a.0) / len * o, 0.1);
            !on_stair && beside(DOOR_REACH) && beside(-DOOR_REACH) && [k - half, k, k + half].iter().all(|x| self.inside_at(at(*x).0, at(*x).1, 0.2))
        };
        let n = ((len - 2.0 * half) / 0.2).floor();
        if n < 0.0 {
            return None;
        }
        let first = r.0.below(n as u32 + 1);
        (0..=n as u32).map(|i| half + ((first + i) % (n as u32 + 1)) as f32 * 0.2).find(|k| fits(*k))
    }

    fn floor(&mut self, li: usize, spots: &mut [Spot], open_plan: bool, zone: Option<(f32, f32, f32)>, r: &mut R) -> Vec<bool> {
        use RoomKind::*;
        if spots.is_empty() { return Vec::new(); }
        let is = |spots: &[Spot], i: usize, j: usize, a: RoomKind, b: RoomKind| (spots[i].kind, spots[j].kind) == (a, b) || (spots[i].kind, spots[j].kind) == (b, a);
        let pairs: Vec<(usize, usize, Seg)> = (0..spots.len()).flat_map(|i| (i + 1..spots.len()).map(move |j| (i, j))).filter_map(|(i, j)| shared(&spots[i].rc, &spots[j].rc).map(|s| (i, j, s))).collect();
        let merged = |spots: &[Spot], i: usize, j: usize| open_plan && is(spots, i, j, Kitchen, Dining);
        let stair_room = |rc: &Rect| zone.is_some_and(|(zs, za, zb)| (rc.s0 - 0.1..=rc.s1 + 0.1).contains(&zs) && rc.t0 < zb && rc.t1 > za);
        let mut reached = vec![false; spots.len()];
        reached[0] = true;
        let mut doors: Vec<(usize, f32, bool, f32)> = Vec::new();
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
                .filter_map(|(pi, from, to)| way_rank(&spots[from], &spots[to]).map(|n| (n, pi, from, to)))
                .collect();
            ways.sort();
            let Some((pi, from, to, at, w)) = [zone, None].into_iter().find_map(|z| [DOOR_W, NARROW_DOOR_W].into_iter().find_map(|w| ways.iter().find_map(|(_, pi, from, to)| self.door_spot(pairs[*pi].2, z, w, r).map(|at| (*pi, *from, *to, at, w))))) else { break };
            reached[to] = true;
            let upper = li > self.g;
            let spare_bed = |spots: &[Spot]| spots.iter().filter(|sp| sp.kind == Bedroom).count() > 1 || (!upper && self.storeys > 1);
            match (spots[from].kind, spots[to].kind) {
                (Bedroom, Bedroom) => spots[from].kind = Office,
                (Kitchen, Bathroom) if spots.iter().filter(|sp| sp.kind == Bathroom).count() > 1 || (!upper && self.storeys > 1) => spots[to].kind = Utility,
                (Kitchen, Bedroom) if spare_bed(spots) => spots[to].kind = Dining,
                (Bedroom, Kitchen) if spare_bed(spots) => spots[from].kind = Dining,
                _ => {}
            }
            doors.push((pi, at, stair_room(&spots[from].rc) || stair_room(&spots[to].rc) || kind_open(spots[to].kind, r), w));
        }
        for (pi, (i, j, seg)) in pairs.iter().enumerate() {
            let extra = is(spots, *i, *j, Kitchen, Dining) || is(spots, *i, *j, Living, Dining) && r.chance(0.5);
            if extra && !merged(spots, *i, *j) && !doors.iter().any(|d| d.0 == pi) {
                if let Some(at) = self.door_spot(*seg, zone, DOOR_W, r) {
                    doors.push((pi, at, true, DOOR_W));
                }
            }
        }
        for (pi, (i, j, seg)) in pairs.iter().enumerate() {
            if merged(spots, *i, *j) {
                let len = (seg.1 .0 - seg.0 .0).hypot(seg.1 .1 - seg.0 .1);
                self.door(li, seg.0, seg.1, len * 0.5, true, DOOR_W);
                let gap = self.it.passages.last_mut().expect("just added");
                (gap.half_width_m, gap.gap_w_cm) = ((len * 0.5 - 0.1).min(0.9), (len - 0.2).min(1.8) * 100.0);
                continue;
            }
            self.wall(li, seg.0, seg.1);
            for (_, at, open, w) in doors.iter().filter(|d| d.0 == pi) {
                self.door(li, seg.0, seg.1, *at, *open, *w);
            }
        }
        let used = reached;
        let upper = li > self.g;
        let need_bath = li == self.g + 1 || self.storeys == 1;
        for (_, want) in [(!upper, Living), (!upper, Kitchen), (upper || self.storeys == 1, Bedroom), (need_bath, Bathroom)].into_iter().filter(|w| w.0) {
            if spots.iter().zip(&used).any(|(sp, u)| *u && sp.kind == want) { continue }
            let pick = (0..spots.len()).filter(|&i| used[i] && (matches!(spots[i].kind, Storage | Utility | Office | Dining) || spots[i].kind != Hall && spots.iter().zip(&used).filter(|(o, u)| **u && o.kind == spots[i].kind).count() > 1)).max_by(|&a, &b| self.usable(spots[a].rc).total_cmp(&self.usable(spots[b].rc)));
            if let Some(i) = pick { spots[i].kind = want; }
        }
        if !upper && self.storeys > 1 {
            for sp in spots.iter_mut().filter(|sp| sp.kind == Bathroom) { sp.kind = Utility; }
        }
        for sp in spots.iter().zip(&used).filter(|(_, u)| **u).map(|(sp, _)| sp) {
            self.room(li, sp.kind, sp.rc);
        }
        used
    }
}
