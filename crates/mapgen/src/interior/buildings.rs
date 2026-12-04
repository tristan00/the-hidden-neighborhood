use super::furnish::overlaps;
use super::{
    inside, Found, Furniture, FurnitureKind, Passage, PassageKind, Rect, RoomKind, Stash, StashKind, StoreCategory, B, DOOR_W, OUTER_WALL_M, R,
};
use sim::map::Vec2;

fn split_large(rc: Rect, out: &mut Vec<Rect>) {
    let short = rc.w().min(rc.d());
    let long = rc.w().max(rc.d());
    if (rc.area() <= 38.0 && long <= short * 3.0) || short < 2.4 || long < 5.0 {
        out.push(rc);
        return;
    }
    let (a, b) = if rc.w() >= rc.d() {
        let s = (rc.s0 + rc.s1) * 0.5;
        (Rect { s1: s, ..rc }, Rect { s0: s, ..rc })
    } else {
        let t = (rc.t0 + rc.t1) * 0.5;
        (Rect { t1: t, ..rc }, Rect { t0: t, ..rc })
    };
    split_large(a, out);
    split_large(b, out);
}

impl<'a> B<'a> {
    pub(super) fn garage(&mut self, r: &mut R) {
        let (li, inn) = (self.g, self.inner);
        self.room(li, RoomKind::GarageBay, inn);
        if inn.w() > 2.6 && inn.d() > 4.8 && r.chance(0.5) {
            let along = if inn.d() > inn.w() { self.f.v } else { self.f.u };
            let centre = self.w((inn.s0 + inn.s1) * 0.5, (inn.t0 + inn.t1) * 0.5 - 0.2);
            let car = Furniture { kind: FurnitureKind::Car, level: li as u8, centre, along, half: Vec2::new(2.3, 0.9) };
            if car.corners().iter().all(|q| self.level_contains(li, *q, OUTER_WALL_M)) {
                self.it.furniture.push(car);
            }
        }
        self.furnish(li, RoomKind::GarageBay, Rect { t0: inn.t0 + 0.5, ..inn }, r);
    }

    pub(super) fn shed(&mut self, _found: Found, r: &mut R) {
        let (li, inn) = (self.g, self.inner);
        self.room(li, RoomKind::Storage, inn);
        self.furnish(li, RoomKind::Storage, inn, r);
        if r.chance(0.3) {
            let p = self.w(inn.s0 + 0.3, inn.t1 - 0.3);
            if self.level_contains(li, p, OUTER_WALL_M) {
                self.it.stashes.push(Stash { kind: StashKind::StoredFeed, level: li as u8, pos: p, z: self.level(li).floor_z });
            }
        }
    }

    fn place_piece(&mut self, li: usize, f: Furniture, pad: f32) -> bool {
        if f.corners().iter().all(|q| self.level_contains(li, *q, OUTER_WALL_M + pad))
            && !self.blocks_way(&f)
            && !self.it.furniture.iter().any(|o| overlaps(o, &f))
        {
            self.it.furniture.push(f);
            true
        } else {
            false
        }
    }

    fn furnish_public(&mut self, li: usize, rc: Rect, cat: Option<StoreCategory>, school: bool, r: &mut R) {
        use StoreCategory as C;
        if school {
            let mut t = rc.t0 + 1.0;
            while t + 0.8 < rc.t1 - 0.6 {
                let mut s = rc.s0 + 0.7;
                while s + 0.6 < rc.s1 - 0.5 {
                    let d = Furniture { kind: FurnitureKind::Desk, level: li as u8, centre: self.w(s + 0.4, t), along: self.f.u, half: Vec2::new(0.4, 0.3) };
                    if self.place_piece(li, d, 0.08) {
                        let ch = Furniture { kind: FurnitureKind::Chair, level: li as u8, centre: d.centre - self.f.v * 0.52, along: self.f.u, half: Vec2::new(0.22, 0.22) };
                        self.place_piece(li, ch, 0.06);
                    }
                    s += 1.4;
                }
                t += 1.6;
            }
            let bc = Furniture { kind: FurnitureKind::Bookcase, level: li as u8, centre: self.w((rc.s0 + rc.s1) * 0.5, rc.t1 - 0.3), along: self.f.u, half: Vec2::new(0.9, 0.2) };
            self.place_piece(li, bc, 0.08);
            return;
        }
        let Some(cat) = cat else {
            self.furnish(li, RoomKind::Storage, rc, r);
            return;
        };
        let floor = self.level(li).floor_z;
        let tills = if cat == C::Supermarket { ((rc.w() / 4.0).floor() as usize).clamp(1, 8) } else { 1 };
        let before = self.it.furniture.len();
        for k in 0..tills {
            let half = if tills > 1 { Vec2::new(0.9, 0.4) } else { Vec2::new((rc.w() * 0.18).clamp(0.5, 1.3), 0.35) };
            let cs = if tills > 1 { rc.s0 + 1.2 + k as f32 * 3.0 + half.x } else { rc.s0 + (rc.w() * 0.5).min(1.8) };
            let c = Furniture { kind: FurnitureKind::ServiceCounter, level: li as u8, centre: self.w(cs, rc.t0 + 1.2_f32.min(rc.d() * 0.35)), along: self.f.u, half };
            self.place_piece(li, c, 0.12);
        }
        let (piece, half, gap, row_gap) = match cat {
            C::FastFood | C::Restaurant | C::Cafe | C::Bakery | C::IceCream | C::Bar => (FurnitureKind::Table, Vec2::new(0.45, 0.45), 1.0, 1.7),
            C::Hardware => (FurnitureKind::Shelving, Vec2::new(1.4, 0.4), 1.4, 2.2),
            C::Books => (FurnitureKind::Bookcase, Vec2::new(1.3, 0.2), 1.2, 1.9),
            C::Clothing | C::Department | C::Furniture | C::Sports | C::Electronics | C::Other => (FurnitureKind::Table, Vec2::new(0.75, 0.5), 1.3, 2.1),
            C::Bank => (FurnitureKind::Desk, Vec2::new(0.7, 0.4), 1.6, 2.2),
            _ => (FurnitureKind::ShopShelf, Vec2::new(1.3, 0.32), 1.2, 2.0),
        };
        let stock = match cat {
            C::Supermarket | C::Convenience => Some((StashKind::ShopStock, 0.9)),
            C::Alcohol | C::Fuel | C::Pharmacy => Some((StashKind::ShopStock, 0.25)),
            C::PetStore => Some((StashKind::PetFood, 0.7)),
            C::Hardware => Some((StashKind::StoredFeed, 0.15)),
            C::Department => Some((StashKind::ShopStock, 0.08)),
            _ => None,
        };
        let mut t = rc.t0 + 1.5;
        while t + half.y < rc.t1 - 0.5 {
            let mut s = rc.s0 + 0.5;
            while s + half.x * 2.0 < rc.s1 - 0.5 {
                let f = Furniture { kind: piece, level: li as u8, centre: self.w(s + half.x, t), along: self.f.u, half };
                s += half.x * 2.0 + gap;
                if self.place_piece(li, f, 0.12) {
                    if piece == FurnitureKind::Table && cat.serves_food() {
                        for ds in [-0.7f32, 0.7] {
                            let ch = Furniture { kind: FurnitureKind::Chair, level: li as u8, centre: f.centre + self.f.u * ds, along: self.f.u, half: Vec2::new(0.22, 0.22) };
                            self.place_piece(li, ch, 0.08);
                        }
                    }
                    if let Some((kind, p)) = stock {
                        if r.chance(p) {
                            self.it.stashes.push(Stash { kind, level: li as u8, pos: f.centre, z: floor });
                        }
                    }
                }
            }
            t += row_gap;
        }
        if cat.sells_food() || matches!(cat, C::Bakery | C::IceCream) {
            let n = if cat == C::Supermarket { ((rc.w() - 1.6) / 1.2).floor().max(1.0) as usize } else { 2 };
            for k in 0..n {
                let s0 = rc.s0 + 0.6 + k as f32 * 1.2;
                if s0 + 1.1 >= rc.s1 - 0.4 {
                    break;
                }
                let f = Furniture { kind: FurnitureKind::Fridge, level: li as u8, centre: self.w(s0 + 0.55, rc.t1 - 0.45), along: self.f.u, half: Vec2::new(0.55, 0.35) };
                if self.place_piece(li, f, 0.12) {
                    let sk = if cat == C::Bakery { StashKind::Worktop } else { StashKind::Fridge };
                    self.it.stashes.push(Stash { kind: sk, level: li as u8, pos: f.centre, z: floor });
                }
            }
        }
        if self.it.furniture.len() == before {
            let (cs, ct) = rc.centre();
            let fb = Furniture { kind: FurnitureKind::ServiceCounter, level: li as u8, centre: self.w(cs, ct), along: self.f.u, half: Vec2::new((rc.w() * 0.28).clamp(0.45, 0.9), 0.32) };
            self.place_piece(li, fb, 0.08);
        }
    }

    pub(super) fn furnish_masked(&mut self, li: usize, kind: RoomKind, rc: Rect, ucat: Option<StoreCategory>, school: bool, r: &mut R) {
        use StoreCategory as C;
        let floor = self.level(li).floor_z;
        match kind {
            RoomKind::Public => self.furnish_public(li, rc, ucat, school, r),
            RoomKind::Back => {
                if ucat.is_some_and(|c| c.serves_food()) {
                    self.furnish(li, RoomKind::Kitchen, rc, r);
                    let surface = self.it.furniture.iter().rev().find(|f| f.level as usize == li && matches!(f.kind, FurnitureKind::Counter | FurnitureKind::Table) && rc.contains_pt(self.f.to_local(f.centre).x, self.f.to_local(f.centre).y));
                    if let Some(f) = surface {
                        self.it.stashes.push(Stash { kind: StashKind::Restaurant, level: li as u8, pos: f.centre, z: floor + f.kind.top_m() });
                    } else {
                        let p = self.w((rc.s0 + rc.s1) * 0.5, (rc.t0 + rc.t1) * 0.5);
                        if self.level_contains(li, p, OUTER_WALL_M) {
                            self.it.stashes.push(Stash { kind: StashKind::Restaurant, level: li as u8, pos: p, z: floor });
                        }
                    }
                } else {
                    self.furnish(li, RoomKind::Storage, rc, r);
                    let sk = ucat.and_then(|c| match c {
                        C::PetStore => Some(StashKind::PetFood),
                        C::Hardware => Some(StashKind::StoredFeed),
                        C::Supermarket | C::Convenience | C::Alcohol | C::Fuel | C::Pharmacy => Some(StashKind::ShopStock),
                        _ => None,
                    });
                    if let Some(sk) = sk {
                        let p = self.w(rc.s0 + 0.4, rc.t1 - 0.4);
                        if self.level_contains(li, p, OUTER_WALL_M) {
                            self.it.stashes.push(Stash { kind: sk, level: li as u8, pos: p, z: floor });
                        }
                    }
                }
            }
            _ => self.furnish(li, kind, rc, r),
        }
    }

    pub(super) fn masked_building(&mut self, cats: &[StoreCategory], school: bool, apt: bool, door_at: Option<Vec2>, r: &mut R) {
        use StoreCategory as C;
        let inn = self.inner;
        let has_base = self.has_basement();
        let masks: Vec<_> = (0..self.storeys).map(|k| self.mask_for(self.storey(k))).collect();
        let base_mask = has_base.then(|| self.mask_for(0));
        let front_in = door_at.map_or((inn.s0 + inn.w() * 0.5, inn.t0 + 0.4), |p| {
            let lp = self.f.to_local(self.door_inward(p));
            (lp.x.clamp(inn.s0 + 0.12, inn.s1 - 0.12), lp.y.clamp(inn.t0 + 0.12, inn.t1 - 0.12))
        });

        let mut level_rects: Vec<Vec<(RoomKind, Rect, Option<StoreCategory>, usize)>> = Vec::with_capacity(self.storeys);
        for k in 0..self.storeys {
            let li = self.storey(k);
            let floor = self.level(li).floor_z;
            let raw = masks[k].decompose(1.5, 0.9);
            let mut rooms = Vec::new();
            if k == 0 && !cats.is_empty() {
                let weight = |c: C| if matches!(c, C::Supermarket | C::Department | C::Furniture) { 3.0 } else { 1.0 };
                let multi_unit = cats.len() >= 2 && raw.len() == 1 && raw[0].w() >= 12.0;
                if multi_unit {
                    let rc = raw[0];
                    let n = cats.len().min(((rc.w() / 6.0).floor() as usize).max(1));
                    let total: f32 = cats[..n].iter().map(|c| weight(*c)).sum();
                    let mut s0 = rc.s0;
                    for (ui, &cat) in cats[..n].iter().enumerate() {
                        let w = rc.w() * weight(cat) / total;
                        let u = Rect { s0, s1: if ui + 1 == n { rc.s1 } else { s0 + w }, ..rc };
                        s0 = u.s1;
                        let sm = (u.s0 + u.s1) * 0.5;
                        let (a, bq) = (self.w(sm, u.t0 - OUTER_WALL_M - 0.15), self.w(sm, u.t0 + 0.12));
                        if inside(bq, &self.b.footprint) && !inside(a, &self.b.footprint) {
                            self.it.passages.push(Passage { kind: PassageKind::DoorGap, a, b: bq, half_width_m: 0.6, bottom_z: floor, rise_m: 0.0, headroom_m: 0.015, gap_w_cm: 120.0, gap_h_cm: 1.5 });
                        }
                        if u.d() >= 5.0 {
                            let split = u.t0 + u.d() * r.range(0.64, 0.76);
                            rooms.push((RoomKind::Public, Rect { t1: split, ..u }, Some(cat), ui));
                            rooms.push((RoomKind::Back, Rect { t0: split, ..u }, Some(cat), ui));
                        } else {
                            rooms.push((RoomKind::Public, u, Some(cat), ui));
                        }
                    }
                } else if raw.len() == 1 && raw[0].d() >= 5.0 {
                    let rc = raw[0];
                    let split = rc.t0 + rc.d() * if rc.area() > 400.0 { r.range(0.8, 0.88) } else { r.range(0.62, 0.75) };
                    rooms.push((RoomKind::Public, Rect { t1: split, ..rc }, Some(cats[0]), 0));
                    rooms.push((RoomKind::Back, Rect { t0: split, ..rc }, Some(cats[0]), 0));
                } else {
                    for (i, &rc) in raw.iter().enumerate() {
                        let kind = if rc.centre().1 <= inn.t0 + inn.d() * 0.65 || i == 0 { RoomKind::Public } else { RoomKind::Back };
                        rooms.push((kind, rc, Some(cats[0]), 0));
                    }
                }
            } else {
                let mut rects = Vec::new();
                for rc in raw {
                    if apt || school {
                        split_large(rc, &mut rects);
                    } else {
                        rects.push(rc);
                    }
                }
                for (i, &rc) in rects.iter().enumerate() {
                    let kind = if apt {
                        [RoomKind::Hall, RoomKind::Living, RoomKind::Bedroom, RoomKind::Bathroom][i % 4]
                    } else if school {
                        if k == 0 && i == 1 && rects.len() >= 2 { RoomKind::Kitchen } else { RoomKind::Public }
                    } else if !cats.is_empty() {
                        if rects.len() >= 2 && i > 0 { RoomKind::Office } else { RoomKind::Public }
                    } else {
                        RoomKind::Storage
                    };
                    rooms.push((kind, rc, cats.first().copied(), 0));
                }
            }
            for &(kind, rc, _, _) in &rooms {
                self.room(li, kind, rc);
            }
            level_rects.push(rooms);
        }

        let mut stair_overlaps: Vec<Rect> = Vec::new();
        for k in 0..self.storeys.saturating_sub(1) {
            let best = level_rects[k]
                .iter()
                .flat_map(|&(_, a, _, _)| level_rects[k + 1].iter().filter_map(move |&(_, b, _, _)| a.intersect(&b)))
                .max_by(|a, b| a.area().total_cmp(&b.area()));
            let Some(ov) = best else { continue };
            self.emit_stair_in_rect(ov, ov.w() >= ov.d(), self.storey(k), self.storey(k + 1), has_base && k == 0, false, k % 2 == 1);
            stair_overlaps.push(ov);
        }
        if let Some(bm) = base_mask {
            let brects = bm.decompose(1.5, 0.9);
            if let Some(bl) = self.below() {
                let first_ov = stair_overlaps.first().copied();
                let best = brects
                    .iter()
                    .flat_map(|&a| level_rects[0].iter().filter_map(move |&(_, b, _, _)| a.intersect(&b)))
                    .max_by(|a, b| {
                        let sep = |r: &Rect| first_ov.is_none_or(|o| r.intersect(&o).is_none()) as u8;
                        sep(a).cmp(&sep(b)).then_with(|| a.area().total_cmp(&b.area()))
                    });
                if let Some(ov) = best {
                    let same_ov = first_ov.is_some_and(|o| ov.intersect(&o).is_some());
                    let use_ov = first_ov.and_then(|o| ov.intersect(&o)).filter(|r| r.w() >= 1.2 && r.d() >= 1.2).unwrap_or(ov);
                    self.emit_stair_in_rect(use_ov, use_ov.w() >= use_ov.d(), bl, self.g, same_ov, true, true);
                }
            }
        }

        for k in 0..self.storeys {
            let li = self.storey(k);
            let rooms = &level_rects[k];
            if rooms.is_empty() {
                continue;
            }
            let root = (0..rooms.len()).find(|&i| rooms[i].1.contains_pt(front_in.0, front_in.1)).unwrap_or(0);
            let pairs: Vec<(usize, usize, ((f32, f32), (f32, f32)))> = (0..rooms.len())
                .flat_map(|i| (i + 1..rooms.len()).map(move |j| (i, j)))
                .filter_map(|(i, j)| rooms[i].1.shared(&rooms[j].1).map(|s| (i, j, s)))
                .collect();
            let mut reached = vec![false; rooms.len()];
            reached[root] = true;
            let mut tree = vec![false; pairs.len()];
            while let Some((pi, &(i, j, _))) = pairs.iter().enumerate().find(|(_, (i, j, _))| reached[*i] != reached[*j]) {
                reached[i] = true;
                reached[j] = true;
                tree[pi] = true;
            }
            for (pi, &(i, j, (a, b))) in pairs.iter().enumerate() {
                let len = (b.0 - a.0).hypot(b.1 - a.1);
                let open_arch = rooms[i].0 == RoomKind::Public && rooms[j].0 == RoomKind::Public && rooms[i].3 == rooms[j].3 && !cats.is_empty();
                if open_arch {
                    if tree[pi] {
                        self.door(li, a, b, len * 0.5, true, (len - 0.2).clamp(DOOR_W, 2.0));
                    }
                } else if tree[pi] {
                    self.wall_with_door(li, a, b, true, r);
                } else {
                    self.wall(li, a, b);
                }
            }
            for &(kind, rc, ucat, _) in rooms {
                self.todo.push((li, kind, rc, ucat, school));
            }
        }
    }
}
