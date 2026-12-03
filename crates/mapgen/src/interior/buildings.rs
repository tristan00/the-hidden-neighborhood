use super::furnish::overlaps;
use super::{
    inside, Found, Furniture, FurnitureKind, Interior, LevelKind, Passage, PassageKind, Rect, RoomKind, Stash, StashKind, StoreCategory,
    B, DOOR_W, FLAT_KITCHEN_W, HALL_W, MIN_FITTED_W, OUTER_WALL_M, R, STAIR_SLOPE, STAIR_W,
};
use sim::map::Vec2;

impl<'a> B<'a> {
    pub(super) fn garage(&mut self, r: &mut R) {
        let li = self.g;
        let inn = self.inner;
        self.room(li, RoomKind::GarageBay, inn);
        if inn.w() > 2.6 && inn.d() > 4.8 && r.chance(0.5) {
            let along = if inn.d() > inn.w() { self.f.v } else { self.f.u };
            let centre = self.w((inn.s0 + inn.s1) * 0.5, (inn.t0 + inn.t1) * 0.5 - 0.2);
            self.it.furniture.push(Furniture { kind: FurnitureKind::Car, level: li as u8, centre, along, half: Vec2::new(2.3, 0.9) });
        }
        self.furnish(li, RoomKind::GarageBay, Rect { s0: inn.s0, s1: inn.s1, t0: inn.t0 + 0.5, t1: inn.t1 }, r);
    }

    pub(super) fn shed(&mut self, _found: Found, r: &mut R) {
        let li = self.g;
        let inn = self.inner;
        self.room(li, RoomKind::Storage, inn);
        self.furnish(li, RoomKind::Storage, inn, r);
        if r.chance(0.3) {
            let p = self.w(inn.s0 + 0.3, inn.t1 - 0.3);
            self.it.stashes.push(Stash { kind: StashKind::StoredFeed, level: li as u8, pos: p, z: self.level(li).floor_z });
        }
    }

    pub(super) fn shop(&mut self, cat: StoreCategory, inn: Rect, with_upper: bool, r: &mut R) {
        use StoreCategory as C;
        let li = self.g;
        let floor = self.level(li).floor_z;
        let big = inn.w() * inn.d() > 400.0;
        let split = inn.t0 + inn.d() * if big { r.range(0.8, 0.88) } else { r.range(0.62, 0.75) };
        let front = Rect { t1: split, ..inn };
        let back = if with_upper && self.storeys > 1 && inn.w() > HALL_W + 1.6 {
            Rect { t0: split, s1: inn.s1 - HALL_W - 0.1, ..inn }
        } else {
            Rect { t0: split, ..inn }
        };
        self.room(li, RoomKind::Public, front);
        self.room(li, RoomKind::Back, back);
        self.wall_with_door(li, (inn.s0, split), (back.s1, split), true, r);
        let stash = |it: &mut Interior, kind: StashKind, p: Vec2, z: f32| it.stashes.push(Stash { kind, level: li as u8, pos: p, z });
        let tills = if cat == C::Supermarket { ((inn.w() / 4.0).floor() as usize).clamp(1, 8) } else { 1 };
        for k in 0..tills {
            let cs = inn.s0 + 1.2 + k as f32 * 3.0 + if tills == 1 { inn.w() * 0.1 } else { 0.0 };
            let half = if tills > 1 { Vec2::new(0.9, 0.4) } else { Vec2::new((inn.w() * 0.15).clamp(0.6, 1.5), 0.35) };
            let c = Furniture { kind: FurnitureKind::ServiceCounter, level: li as u8, centre: self.w(cs + half.x, front.t0 + 1.6), along: self.f.u, half };
            if self.inside_at(cs + half.x, front.t0 + 1.6, OUTER_WALL_M + 0.3) && !self.blocks_way(&c) && !self.it.furniture.iter().any(|f| overlaps(f, &c)) {
                self.it.furniture.push(c);
            }
        }
        let (piece, half, gap, row_gap): (FurnitureKind, Vec2, f32, f32) = match cat {
            C::FastFood | C::Restaurant | C::Cafe | C::Bakery | C::IceCream | C::Bar => (FurnitureKind::Table, Vec2::new(0.45, 0.45), 1.1, 1.8),
            C::Hardware => (FurnitureKind::Shelving, Vec2::new(2.0, 0.45), 1.6, 2.6),
            C::Books => (FurnitureKind::Bookcase, Vec2::new(1.6, 0.2), 1.4, 2.0),
            C::Clothing | C::Department | C::Furniture | C::Sports | C::Electronics | C::Other => (FurnitureKind::Table, Vec2::new(0.9, 0.6), 1.5, 2.4),
            C::Bank => (FurnitureKind::Desk, Vec2::new(0.7, 0.4), 2.0, 2.6),
            _ => (FurnitureKind::ShopShelf, Vec2::new(2.2, 0.35), 1.4, 2.2),
        };
        let rows = ((front.d() - 3.4) / row_gap).floor().max(0.0) as usize;
        for k in 0..rows {
            let t = front.t0 + 3.2 + k as f32 * row_gap;
            let mut s = inn.s0 + 0.9;
            while s + half.x * 2.0 < inn.s1 - 0.9 {
                let f = Furniture { kind: piece, level: li as u8, centre: self.w(s + half.x, t), along: self.f.u, half };
                s += half.x * 2.0 + gap;
                let lp = self.f.to_local(f.centre);
                if self.blocks_way(&f) || !self.inside_at(lp.x, lp.y, OUTER_WALL_M + 0.4) || self.it.furniture.iter().any(|o| overlaps(o, &f)) {
                    continue;
                }
                self.it.furniture.push(f);
                if piece == FurnitureKind::Table && cat.serves_food() {
                    for (ds, dt) in [(-0.7f32, 0.0f32), (0.7, 0.0)] {
                        let ch = Furniture { kind: FurnitureKind::Chair, level: li as u8, centre: f.centre + self.f.u * ds + self.f.v * dt, along: self.f.u, half: Vec2::new(0.22, 0.22) };
                        if !self.it.furniture.iter().any(|o| overlaps(o, &ch)) && !self.blocks_way(&ch) {
                            self.it.furniture.push(ch);
                        }
                    }
                }
                let stock = match cat {
                    C::Supermarket | C::Convenience => Some((StashKind::ShopStock, 0.9)),
                    C::Alcohol | C::Fuel | C::Pharmacy => Some((StashKind::ShopStock, 0.25)),
                    C::PetStore => Some((StashKind::PetFood, 0.7)),
                    C::Hardware => Some((StashKind::StoredFeed, 0.15)),
                    C::Department => Some((StashKind::ShopStock, 0.08)),
                    _ => None,
                };
                if let Some((kind, p)) = stock {
                    if r.chance(p) {
                        stash(&mut self.it, kind, f.centre, floor + 0.05);
                    }
                }
            }
        }
        if cat.sells_food() || matches!(cat, C::Bakery | C::IceCream) {
            let n = if cat == C::Supermarket { ((inn.w() - 2.0) / 1.2).floor().max(1.0) as usize } else { 2 };
            for k in 0..n {
                let s0 = inn.s0 + 0.8 + k as f32 * 1.2;
                let f = Furniture { kind: FurnitureKind::Fridge, level: li as u8, centre: self.w(s0 + 0.55, split - 0.5), along: self.f.u, half: Vec2::new(0.55, 0.35) };
                if s0 + 1.1 < inn.s1 - 0.5 && !self.blocks_way(&f) && !self.it.furniture.iter().any(|o| overlaps(o, &f)) {
                    self.it.furniture.push(f);
                    stash(&mut self.it, if matches!(cat, C::Bakery) { StashKind::Worktop } else { StashKind::Fridge }, f.centre, floor + 0.05);
                }
            }
        }
        if cat.serves_food() {
            self.furnish(li, RoomKind::Kitchen, back, r);
            let p = self.w((back.s0 + back.s1) * 0.5, (back.t0 + back.t1) * 0.5);
            stash(&mut self.it, StashKind::Restaurant, p, floor + 0.9);
        } else {
            self.furnish(li, RoomKind::Storage, back, r);
            let k = match cat {
                C::PetStore => Some(StashKind::PetFood),
                C::Hardware => Some(StashKind::StoredFeed),
                C::Supermarket | C::Convenience | C::Alcohol | C::Fuel | C::Pharmacy => Some(StashKind::ShopStock),
                _ => None,
            };
            if let Some(k) = k {
                let p = self.w(back.s0 + 0.4, back.t1 - 0.4);
                stash(&mut self.it, k, p, floor + 0.05);
            }
        }
        if with_upper {
            self.upper_floors(!cat.serves_food(), r);
        }
    }

    pub(super) fn shop_units(&mut self, cats: &[StoreCategory], r: &mut R) {
        let inn = self.inner;
        let n = cats.len().min(((inn.w() / 6.0).floor() as usize).max(1));
        if n <= 1 {
            return self.shop(cats[0], inn, true, r);
        }
        let weight = |c: StoreCategory| if matches!(c, StoreCategory::Supermarket | StoreCategory::Department | StoreCategory::Furniture) { 3.0 } else { 1.0 };
        let total: f32 = cats[..n].iter().map(|c| weight(*c)).sum();
        let li = self.g;
        let floor = self.level(li).floor_z;
        let inn = if inn.d() > 36.0 {
            let anchor = cats.iter().copied().find(|c| matches!(c, StoreCategory::Supermarket | StoreCategory::Department)).unwrap_or(StoreCategory::Department);
            let split = inn.t0 + 30.0;
            self.wall(li, (inn.s0, split), (inn.s1, split));
            self.shop(anchor, Rect { t0: split + 0.2, ..inn }, false, r);
            let mid = (inn.s0 + inn.s1) * 0.5;
            self.door(li, (inn.s0, split), (inn.s1, split), mid - inn.s0, true, DOOR_W);
            Rect { t1: split, ..inn }
        } else {
            inn
        };
        let mut s0 = inn.s0;
        for (k, cat) in cats[..n].iter().enumerate() {
            let w = inn.w() * weight(*cat) / total;
            let unit = Rect { s0, s1: if k + 1 == n { inn.s1 } else { s0 + w }, ..inn };
            if k > 0 {
                self.wall(li, (unit.s0, inn.t0), (unit.s0, inn.t1));
            }
            self.shop(*cat, Rect { s0: unit.s0 + 0.15, s1: unit.s1 - 0.15, ..inn }, false, r);
            let (sm, t) = ((unit.s0 + unit.s1) * 0.5, inn.t0);
            let a = self.w(sm, t - OUTER_WALL_M - 0.15);
            let bq = self.w(sm, t + 0.12);
            if inside(bq, &self.b.footprint) && !inside(a, &self.b.footprint) {
                self.it.passages.push(Passage { kind: PassageKind::DoorGap, a, b: bq, half_width_m: 0.6, bottom_z: floor, rise_m: 0.0, headroom_m: 0.015, gap_w_cm: 120.0, gap_h_cm: 1.5 });
            }
            s0 = unit.s1;
        }
        self.upper_floors(cats.iter().any(|c| !c.serves_food()), r);
    }

    fn upper_floors(&mut self, retail: bool, r: &mut R) {
        if self.storeys <= 1 {
            return;
        }
        let inn = self.inner;
        let hall = Rect { s0: inn.s1 - HALL_W - 0.1, s1: inn.s1, t0: (inn.t1 - 2.6).min(inn.t0 + inn.d() * 0.75).max(inn.t0), t1: inn.t1 };
        self.stairs_simple(hall, Rect { t0: inn.t0, ..hall });
        self.wall_with_door(self.g, (hall.s0, hall.t0), (hall.s0, hall.t1), true, r);
        let big = inn.w() * inn.d() > 600.0;
        for k in 1..self.storeys {
            let li = self.storey(k);
            let area = Rect { s0: inn.s0, s1: inn.s1 - HALL_W - 0.1, t0: inn.t0, t1: inn.t1 };
            if big && retail {
                self.room(li, RoomKind::Public, area);
                let mut t = area.t0 + 2.0;
                while t < area.t1 - 2.0 {
                    let mut s = area.s0 + 1.0;
                    while s + 2.0 < area.s1 - 1.0 {
                        let kind = if r.chance(0.5) { FurnitureKind::Table } else { FurnitureKind::ShopShelf };
                        let f = Furniture { kind, level: li as u8, centre: self.w(s + 0.9, t), along: self.f.u, half: Vec2::new(0.9, 0.5) };
                        if !self.blocks_way(&f) && self.inside_at(s + 0.9, t, OUTER_WALL_M + 0.5) {
                            self.it.furniture.push(f);
                        }
                        s += 3.4;
                    }
                    t += 3.0;
                }
            } else {
                self.flat_floor(li, area, hall, r);
            }
        }
    }

    fn stairs_simple(&mut self, hall: Rect, landing: Rect) {
        let s = (hall.s0 + hall.s1) * 0.5;
        let pad = 0.25f32.min(hall.d() * 0.15);
        for k in 0..self.storeys.saturating_sub(1) {
            let (from, to) = (self.storey(k), self.storey(k + 1));
            let rise = self.level(to).floor_z - self.level(from).floor_z;
            let run = (rise / STAIR_SLOPE).min((hall.d() - 2.0 * pad).max(0.4)).max(0.4);
            let t_lo = (hall.t0 + (hall.d() - run) * 0.5).max(hall.t0 + pad);
            self.stair(from, to, s, t_lo, t_lo + run, k % 2 == 0);
        }
        if let Some(bl) = self.below() {
            if self.level(bl).kind == LevelKind::Basement && hall.w() >= 0.9 {
                let rise = self.level(self.g).floor_z - self.level(bl).floor_z;
                let run = (rise / STAIR_SLOPE).min(hall.d() - 1.0).max(1.2);
                let s2 = if hall.w() >= 2.0 { hall.s1 - STAIR_W * 0.5 - 0.05 } else { s };
                let t_hi = hall.t1 - 0.4;
                if hall.w() >= 2.0 || self.storeys == 1 {
                    self.stair(bl, self.g, s2, t_hi - run, t_hi, true);
                }
            }
        }
        for k in 0..self.storeys {
            self.room(self.storey(k), RoomKind::Hall, if k == 0 { hall } else { landing });
        }
    }

    fn flat_floor(&mut self, li: usize, area: Rect, hall: Rect, r: &mut R) {
        if area.w() < 2.0 || area.d() < 2.0 {
            return;
        }
        let split = area.t0 + area.d() * 0.55;
        let living = Rect { t1: split, ..area };
        let back = Rect { t0: split, ..area };
        let bsplit = back.s0 + back.w() * 0.6;
        let bed = Rect { s1: bsplit, ..back };
        let bath = Rect { s0: bsplit, ..back };
        let s_wall = if (hall.s0 - area.s1).abs() < 0.2 { area.s1 } else { area.s0 };
        let apart = living.w() >= FLAT_KITCHEN_W && living.d() >= MIN_FITTED_W;
        let cook = if !apart { living.s0 } else if s_wall == area.s1 { area.s0 + area.w() * 0.4 } else { area.s0 + area.w() * 0.6 };
        let (kitchen, living) = if s_wall == area.s1 { (Rect { s1: cook, ..living }, Rect { s0: cook, ..living }) } else { (Rect { s0: cook, ..living }, Rect { s1: cook, ..living }) };
        let (kitchen, living) = if apart { (kitchen, living) } else { let whole = Rect { t1: split, ..area }; (Rect { s1: whole.s0 + (whole.w() * 0.5).max(1.6), ..whole }, whole) };
        self.room(li, RoomKind::Living, living);
        if apart { self.room(li, RoomKind::Kitchen, kitchen); }
        self.room(li, RoomKind::Bedroom, bed);
        self.room(li, RoomKind::Bathroom, bath);
        self.wall_with_door(li, (s_wall, area.t0), (s_wall, area.t1), r.chance(0.15), r);
        let (d0, d1) = if apart { (living.s0, bsplit.min(living.s1)) } else { (area.s0, area.s1) };
        if d0 > area.s0 + 0.05 { self.wall(li, (area.s0, split), (d0, split)); }
        self.wall_with_door(li, (d0, split), (d1, split), true, r);
        if d1 < area.s1 - 0.05 { self.wall(li, (d1, split), (area.s1, split)); }
        if apart { self.wall_with_door(li, (cook, area.t0), (cook, split), true, r); }
        self.wall_with_door(li, (bsplit, split), (bsplit, area.t1), r.chance(0.6), r);
        self.furnish(li, RoomKind::Living, living, r);
        self.furnish(li, RoomKind::Kitchen, kitchen, r);
        self.furnish(li, RoomKind::Bedroom, bed, r);
        self.furnish(li, RoomKind::Bathroom, bath, r);
    }

    pub(super) fn apartments(&mut self, r: &mut R) {
        let inn = self.inner;
        let hw = if self.below().is_some() { 2.2 } else { 1.4 };
        let hs = inn.s0 + (inn.w() - hw) * 0.5;
        let hall = Rect { s0: hs, s1: hs + hw, t0: inn.t0, t1: inn.t1 };
        self.stairs_simple(hall, hall);
        for k in 0..self.storeys {
            let li = self.storey(k);
            for side in [Rect { s1: hall.s0, ..inn }, Rect { s0: hall.s1, ..inn }] {
                let n = ((side.d() / 8.0).round() as usize).max(1);
                for j in 0..n {
                    let rc = Rect { t0: side.t0 + side.d() * j as f32 / n as f32, t1: side.t0 + side.d() * (j + 1) as f32 / n as f32, ..side };
                    if j > 0 {
                        self.wall(li, (rc.s0, rc.t0), (rc.s1, rc.t0));
                    }
                    self.flat_floor(li, rc, hall, r);
                }
            }
        }
    }

    pub(super) fn hall_building(&mut self, school: bool, r: &mut R) {
        let inn = self.inner;
        let along_s = inn.w() >= inn.d();
        let cw = 2.0;
        let mid = if along_s { (inn.t0 + inn.t1) * 0.5 } else { (inn.s0 + inn.s1) * 0.5 };
        let corridor = if along_s { Rect { t0: mid - cw * 0.5, t1: mid + cw * 0.5, ..inn } } else { Rect { s0: mid - cw * 0.5, s1: mid + cw * 0.5, ..inn } };
        let hall = if along_s { Rect { s0: inn.s0, s1: inn.s0 + 2.4, t0: corridor.t0, t1: corridor.t1 } } else { Rect { s0: corridor.s0, s1: corridor.s1, t0: inn.t0, t1: inn.t0 + 2.4 } };
        if self.storeys > 1 {
            let stair_hall = Rect { s0: hall.s0, s1: hall.s1, t0: hall.t0, t1: hall.t1.max(hall.t0 + 5.0).min(inn.t1) };
            self.stairs_simple(stair_hall, stair_hall);
        }
        let big = inn.w().max(inn.d()) < 8.0 && inn.w().min(inn.d()) < 6.0;
        for k in 0..self.storeys {
            let li = self.storey(k);
            if big {
                self.room(li, if school { RoomKind::Public } else { RoomKind::Storage }, inn);
                self.furnish(li, RoomKind::Storage, inn, r);
                continue;
            }
            self.room(li, RoomKind::Hall, corridor);
            let len = if along_s { inn.w() } else { inn.d() };
            let n = ((len / 7.0).round() as usize).max(1);
            for side in 0..2 {
                for j in 0..n {
                    let (a0, a1) = (j as f32 / n as f32, (j + 1) as f32 / n as f32);
                    let rc = if along_s {
                        let (t0, t1) = if side == 0 { (inn.t0, corridor.t0) } else { (corridor.t1, inn.t1) };
                        Rect { s0: inn.s0 + inn.w() * a0, s1: inn.s0 + inn.w() * a1, t0, t1 }
                    } else {
                        let (s0, s1) = if side == 0 { (inn.s0, corridor.s0) } else { (corridor.s1, inn.s1) };
                        Rect { s0, s1, t0: inn.t0 + inn.d() * a0, t1: inn.t0 + inn.d() * a1 }
                    };
                    if rc.w() < 1.5 || rc.d() < 1.5 {
                        continue;
                    }
                    let kind = if school { if j == 0 && side == 0 && k == 0 { RoomKind::Kitchen } else { RoomKind::Public } } else { RoomKind::Storage };
                    self.room(li, kind, rc);
                    if along_s {
                        let t = if side == 0 { rc.t1 } else { rc.t0 };
                        self.wall_with_door(li, (rc.s0, t), (rc.s1, t), r.chance(0.7), r);
                        if j > 0 {
                            self.wall(li, (rc.s0, rc.t0), (rc.s0, rc.t1));
                        }
                    } else {
                        let s = if side == 0 { rc.s1 } else { rc.s0 };
                        self.wall_with_door(li, (s, rc.t0), (s, rc.t1), r.chance(0.7), r);
                        if j > 0 {
                            self.wall(li, (rc.s0, rc.t0), (rc.s1, rc.t0));
                        }
                    }
                    if kind == RoomKind::Public && school {
                        let mut t = rc.t0 + 1.0;
                        while t + 0.8 < rc.t1 - 0.6 {
                            let mut s = rc.s0 + 0.9;
                            while s + 0.6 < rc.s1 - 0.6 {
                                let d = Furniture { kind: FurnitureKind::Desk, level: li as u8, centre: self.w(s + 0.4, t), along: self.f.u, half: Vec2::new(0.4, 0.3) };
                                if !self.blocks_way(&d) {
                                    self.it.furniture.push(d);
                                }
                                s += 1.4;
                            }
                            t += 1.5;
                        }
                    } else {
                        self.furnish(li, kind, rc, r);
                    }
                }
            }
        }
    }
}
