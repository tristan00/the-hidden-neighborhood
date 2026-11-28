
use sim::core::rng::Rng;
use sim::map::{
    door_of, longest_edge_dir, pitched_roof, point_in_polygon as inside, roof_height, Building, BuildingKind, Furniture, FurnitureKind, InnerWall,
    Interior, Level, LevelKind, MapData, Passage, PassageKind, Room, RoomKind, Stash, StashKind, Vec2, Window, OUTER_WALL_M, ROOF_THICK_M,
    SLAB_M, STOREY_CLEAR_M, StoreCategory,
};

const SALT: u64 = 0x1A7E_4105_0000_0011;
const HALL_W: f32 = 1.1;
const STAIR_W: f32 = 0.9;
const STAIR_SLOPE: f32 = 0.72;
const DOOR_W: f32 = 0.84;
const DOOR_H: f32 = 2.0;
const DOOR_GAP_CM: f32 = 1.5;

struct R(Rng);

impl R {
    fn chance(&mut self, p: f32) -> bool {
        self.0.unit_f32() < p
    }
    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.0.unit_f32()
    }
    fn pick<T: Copy>(&mut self, v: &[T]) -> T {
        v[self.0.below(v.len() as u32) as usize]
    }
}

#[derive(Clone, Copy)]
struct Frame {
    o: Vec2,
    u: Vec2,
    v: Vec2,
}

impl Frame {
    fn w(&self, s: f32, t: f32) -> Vec2 {
        Vec2::new(self.o.x + self.u.x * s + self.v.x * t, self.o.y + self.u.y * s + self.v.y * t)
    }
    fn local(&self, p: Vec2) -> (f32, f32) {
        let (dx, dy) = (p.x - self.o.x, p.y - self.o.y);
        (dx * self.u.x + dy * self.u.y, dx * self.v.x + dy * self.v.y)
    }
}

#[derive(Clone, Copy, Debug)]
struct Rect {
    s0: f32,
    s1: f32,
    t0: f32,
    t1: f32,
}

impl Rect {
    fn w(&self) -> f32 {
        self.s1 - self.s0
    }
    fn d(&self) -> f32 {
        self.t1 - self.t0
    }
    fn area(&self) -> f32 {
        self.w().max(0.0) * self.d().max(0.0)
    }
    fn outline(&self, f: &Frame) -> Vec<Vec2> {
        vec![f.w(self.s0, self.t0), f.w(self.s1, self.t0), f.w(self.s1, self.t1), f.w(self.s0, self.t1)]
    }
}

struct Habits {
    basement: f32,
    crawl: f32,
    frame_walls: f32,
    cat_flap: f32,
    ducts: f32,
    air_bricks: bool,
}

fn habits(region: &str) -> Habits {
    match region {
        "na_east" => Habits { basement: 0.7, crawl: 0.2, frame_walls: 0.85, cat_flap: 0.06, ducts: 0.75, air_bricks: false },
        "na_west" => Habits { basement: 0.2, crawl: 0.6, frame_walls: 0.95, cat_flap: 0.06, ducts: 0.8, air_bricks: false },
        "uk_ireland" => Habits { basement: 0.05, crawl: 0.55, frame_walls: 0.1, cat_flap: 0.25, ducts: 0.05, air_bricks: true },
        "europe_central" => Habits { basement: 0.6, crawl: 0.05, frame_walls: 0.05, cat_flap: 0.12, ducts: 0.05, air_bricks: false },
        "au_east" | "au_south" | "nz" => Habits { basement: 0.03, crawl: 0.55, frame_walls: 0.7, cat_flap: 0.2, ducts: 0.2, air_bricks: false },
        _ => Habits { basement: 0.3, crawl: 0.3, frame_walls: 0.5, cat_flap: 0.1, ducts: 0.3, air_bricks: false },
    }
}

pub fn add_interiors(map: &mut MapData, seed: u64) {
    let h = habits(&map.region);
    let mut out = Vec::with_capacity(map.buildings.len());
    for bi in 0..map.buildings.len() {
        let mut r = R(Rng::new(seed ^ SALT ^ (bi as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15)));
        if let Some(mut it) = make(map, bi, &h, &mut r) {
            it.passages.retain(|p| {
                let nums = [p.half_width_m, p.bottom_z, p.rise_m, p.headroom_m, p.gap_w_cm, p.gap_h_cm];
                nums.iter().all(|v| v.is_finite())
                    && p.length() >= 1e-3
                    && p.half_width_m > 0.0
                    && p.headroom_m > 0.0
                    && p.gap_w_cm > 0.0
                    && p.gap_h_cm > 0.0
            });
            out.push(it);
        }
    }
    map.interiors = out;
}

fn year_built(map: &MapData, b: &Building) -> u16 {
    let c = centroid(&b.footprint);
    map.lots.iter().find(|l| inside(c, &l.outline)).map_or(0, |l| l.year_built)
}

fn centroid(p: &[Vec2]) -> Vec2 {
    let n = p.len().max(1) as f32;
    Vec2::new(p.iter().map(|q| q.x).sum::<f32>() / n, p.iter().map(|q| q.y).sum::<f32>() / n)
}

fn dist(a: Vec2, b: Vec2) -> f32 {
    (a.x - b.x).hypot(a.y - b.y)
}

struct B<'a> {
    b: &'a Building,
    f: Frame,
    inner: Rect,
    it: Interior,
    g: usize,
    storeys: usize,
    inner_full: Rect,
}

fn make(map: &MapData, bi: usize, h: &Habits, r: &mut R) -> Option<Interior> {
    let b = &map.buildings[bi];
    if b.footprint.len() < 3 {
        return None;
    }
    let door = if b.kind == BuildingKind::Garage { crate::lots::garage_door_of(map, b).or_else(|| door_of(b, &map.roads)) } else { door_of(b, &map.roads) };
    let (u, v) = match door {
        Some(d) => (d.along, Vec2::new(-d.out.x, -d.out.y)),
        None => {
            let u = longest_edge_dir(&b.footprint);
            let c = centroid(&b.footprint);
            let v = Vec2::new(-u.y, u.x);
            let _ = c;
            (u, v)
        }
    };
    let f0 = Frame { o: Vec2::new(0.0, 0.0), u, v };
    let (mut s0, mut s1, mut t0, mut t1) = (f32::INFINITY, f32::NEG_INFINITY, f32::INFINITY, f32::NEG_INFINITY);
    for q in &b.footprint {
        let (s, t) = f0.local(*q);
        s0 = s0.min(s);
        s1 = s1.max(s);
        t0 = t0.min(t);
        t1 = t1.max(t);
    }
    let f = Frame { o: f0.w(s0, t0), u, v };
    let (w, d) = (s1 - s0, t1 - t0);
    let inner = Rect { s0: OUTER_WALL_M, s1: w - OUTER_WALL_M, t0: OUTER_WALL_M, t1: d - OUTER_WALL_M };
    if inner.w() < 1.0 || inner.d() < 1.0 {
        return None;
    }
    let year = year_built(map, b);
    let small = matches!(b.kind, BuildingKind::Shed | BuildingKind::Garage) || signed_area(&b.footprint).abs() < 25.0;
    let home = matches!(b.kind, BuildingKind::House | BuildingKind::Terrace);
    let found = if small {
        if b.kind == BuildingKind::Shed && r.chance(0.7) { Found::Skids } else { Found::Slab }
    } else if b.kind == BuildingKind::Apartments || !home {
        if r.chance(h.basement.max(0.3)) { Found::Basement } else { Found::Slab }
    } else {
        let p = r.0.unit_f32();
        if p < h.basement {
            Found::Basement
        } else if p < h.basement + h.crawl {
            Found::Crawl
        } else {
            Found::Slab
        }
    };
    let roof = pitched_roof(b);
    let mut bld = B { b, f, inner, it: Interior { building: bi as u32, levels: Vec::new(), rooms: Vec::new(), walls: Vec::new(), passages: Vec::new(), furniture: Vec::new(), stashes: Vec::new(), windows: Vec::new() }, g: 0, storeys: 0, inner_full: inner };
    bld.levels(found, roof.map(|r| r.ridge), r);
    if bld.storeys == 0 {
        return None;
    }
    match b.kind {
        BuildingKind::Greenhouse => return None,
        BuildingKind::Shed => bld.shed(found, r),
        BuildingKind::Garage => bld.garage(r),
        BuildingKind::Shop | BuildingKind::Restaurant => {
            let fallback = if b.kind == BuildingKind::Restaurant { StoreCategory::Restaurant } else { StoreCategory::Other };
            let cats: Vec<StoreCategory> = map.stores_in(bi).iter().map(|s| s.category).collect();
            if cats.len() >= 2 {
                bld.shop_units(&cats, r)
            } else {
                bld.shop(cats.first().copied().unwrap_or(fallback), r)
            }
        }
        _ if !map.stores_in(bi).is_empty() && !matches!(b.kind, BuildingKind::Apartments | BuildingKind::School) => {
            let cats: Vec<StoreCategory> = map.stores_in(bi).iter().map(|s| s.category).collect();
            bld.shop_units(&cats, r)
        }
        BuildingKind::Apartments => bld.apartments(r),
        BuildingKind::School | BuildingKind::Other => bld.hall_building(b.kind == BuildingKind::School, r),
        BuildingKind::House | BuildingKind::Terrace => bld.house(r),
    }
    bld.below_and_above(found, r);
    bld.windows_and_entries(map, door.map(|d| d.at), h, year, found, r);
    bld.hidden(h, year, found, r);
    Some(bld.it)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Found {
    Slab,
    Crawl,
    Basement,
    Skids,
}

fn signed_area(p: &[Vec2]) -> f32 {
    sim::map::signed_area(p)
}

impl<'a> B<'a> {
    fn level(&self, li: usize) -> Level {
        self.it.levels[li]
    }

    fn levels(&mut self, found: Found, ridge: Option<f32>, r: &mut R) {
        let eave = self.b.height;
        let ground = match found {
            Found::Slab => 0.14,
            Found::Crawl => r.range(0.55, 0.75),
            Found::Basement => r.range(0.45, 0.8),
            Found::Skids => 0.3,
        };
        match found {
            Found::Basement => self.it.levels.push(Level { kind: LevelKind::Basement, floor_z: ground - SLAB_M - 2.15, ceiling_z: ground - SLAB_M }),
            Found::Crawl | Found::Skids => self.it.levels.push(Level { kind: LevelKind::Crawlspace, floor_z: 0.0, ceiling_z: ground - if found == Found::Skids { 0.06 } else { SLAB_M } }),
            Found::Slab => {}
        }
        self.g = self.it.levels.len();
        let commercial = matches!(self.b.kind, BuildingKind::Shop | BuildingKind::Restaurant | BuildingKind::School | BuildingKind::Other);
        let base_clear = if commercial { 3.6 } else { STOREY_CLEAR_M };
        let want = if commercial {
            (((eave - ground - 0.15 + SLAB_M) / (base_clear + SLAB_M)).floor() as usize).clamp(1, self.b.storey_count().max(1) as usize)
        } else {
            self.b.storey_count().max(1) as usize
        };
        let room_for = |n: usize| ground + n as f32 * (base_clear + SLAB_M) - SLAB_M + 0.15;
        let mut n = want;
        let mut clear = base_clear;
        while n > 1 && room_for(n) > eave + 0.05 {
            let c = (eave - 0.15 - ground - (n as f32 - 1.0) * SLAB_M) / n as f32;
            if c >= 2.1 {
                clear = c;
                break;
            }
            n -= 1;
        }
        if n == 1 {
            clear = (eave - 0.15 - ground).clamp(1.2, base_clear.max(eave - 0.15 - ground).min(6.0));
        }
        if eave - ground < 1.4 {
            return;
        }
        for k in 0..n {
            let fz = ground + k as f32 * (clear + SLAB_M);
            self.it.levels.push(Level { kind: LevelKind::Storey, floor_z: fz, ceiling_z: fz + clear });
        }
        self.storeys = n;
        let top = self.it.levels.last().unwrap().ceiling_z;
        if let Some(ridge) = ridge {
            if ridge - (top + SLAB_M) > 0.9 {
                self.it.levels.push(Level { kind: LevelKind::Attic, floor_z: top + SLAB_M, ceiling_z: ridge - ROOF_THICK_M });
            }
        }
    }

    fn storey(&self, k: usize) -> usize {
        self.g + k
    }

    fn top_storey(&self) -> usize {
        self.g + self.storeys - 1
    }

    fn attic(&self) -> Option<usize> {
        self.it.levels.iter().position(|l| l.kind == LevelKind::Attic)
    }

    fn below(&self) -> Option<usize> {
        (self.g > 0).then_some(0)
    }

    fn room(&mut self, li: usize, kind: RoomKind, rc: Rect) {
        if rc.area() < 1.0 {
            return;
        }
        let outline = rc.outline(&self.f);
        self.it.rooms.push(Room { level: li as u8, kind, outline });
    }

    fn inside_at(&self, s: f32, t: f32, inset: f32) -> bool {
        let p = self.f.w(s, t);
        inside(p, &self.b.footprint) && sim::map::dist_to_boundary(&self.b.footprint, p) >= inset
    }

    fn wall(&mut self, li: usize, a: (f32, f32), bq: (f32, f32)) -> Vec<(f32, f32)> {
        let len = (bq.0 - a.0).hypot(bq.1 - a.1);
        if len < 0.3 {
            return Vec::new();
        }
        let n = (len / 0.2).ceil() as usize;
        let at = |k: f32| (a.0 + (bq.0 - a.0) * k, a.1 + (bq.1 - a.1) * k);
        let mut runs = Vec::new();
        let mut start: Option<usize> = None;
        for i in 0..=n {
            let (s, t) = at(i as f32 / n as f32);
            let ok = self.inside_at(s, t, 0.0);
            match (ok, start) {
                (true, None) => start = Some(i),
                (false, Some(st)) => {
                    runs.push((st, i - 1));
                    start = None;
                }
                _ => {}
            }
        }
        if let Some(st) = start {
            runs.push((st, n));
        }
        let mut kept = Vec::new();
        for (i0, i1) in runs {
            if i1 <= i0 {
                continue;
            }
            let (k0, k1) = (i0 as f32 / n as f32, i1 as f32 / n as f32);
            let (p0, p1) = (at(k0), at(k1));
            self.it.walls.push(InnerWall { level: li as u8, a: self.f.w(p0.0, p0.1), b: self.f.w(p1.0, p1.1) });
            kept.push((k0 * len, k1 * len));
        }
        kept
    }

    fn door(&mut self, li: usize, a: (f32, f32), bq: (f32, f32), at: f32, open: bool) {
        let len = (bq.0 - a.0).hypot(bq.1 - a.1).max(1e-3);
        let (ux, uy) = ((bq.0 - a.0) / len, (bq.1 - a.1) / len);
        let c = (a.0 + ux * at, a.1 + uy * at);
        let (nx, ny) = (-uy, ux);
        let p0 = self.f.w(c.0 - nx * 0.2, c.1 - ny * 0.2);
        let p1 = self.f.w(c.0 + nx * 0.2, c.1 + ny * 0.2);
        let floor = self.level(li).floor_z;
        let (kind, head, gw, gh) = if open {
            (PassageKind::Doorway, DOOR_H, DOOR_W * 100.0, DOOR_H * 100.0)
        } else {
            (PassageKind::InnerDoorGap, DOOR_GAP_CM / 100.0, DOOR_W * 100.0, DOOR_GAP_CM)
        };
        self.it.passages.push(Passage { kind, a: p0, b: p1, half_width_m: DOOR_W * 0.5, bottom_z: floor, rise_m: 0.0, headroom_m: head, gap_w_cm: gw, gap_h_cm: gh });
    }

    fn wall_with_door(&mut self, li: usize, a: (f32, f32), bq: (f32, f32), open: bool, r: &mut R) {
        let runs = self.wall(li, a, bq);
        if let Some(&(x0, x1)) = runs.iter().max_by(|p, q| (p.1 - p.0).total_cmp(&(q.1 - q.0))) {
            if x1 - x0 >= DOOR_W + 0.3 {
                let at = r.range(x0 + DOOR_W * 0.5 + 0.15, x1 - DOOR_W * 0.5 - 0.15);
                self.door(li, a, bq, at, open);
            }
        }
    }

    fn stair(&mut self, from: usize, to: usize, s: f32, t_lo: f32, t_hi: f32, up_inward: bool) {
        let (z0, z1) = (self.level(from).floor_z, self.level(to).floor_z);
        let (ta, tb) = if up_inward { (t_lo, t_hi) } else { (t_hi, t_lo) };
        let a = self.f.w(s, ta);
        let bq = self.f.w(s, tb);
        let w = STAIR_W.min(HALL_W);
        self.it.passages.push(Passage {
            kind: PassageKind::Stair,
            a,
            b: bq,
            half_width_m: w * 0.5,
            bottom_z: z0,
            rise_m: z1 - z0,
            headroom_m: 2.0,
            gap_w_cm: w * 100.0,
            gap_h_cm: 200.0,
        });
    }

    fn stairs(&mut self, hall: Rect, base_lane: Option<f32>) {
        let s = hall.s0 + STAIR_W * 0.5 + 0.05;
        let room = hall.d() - 1.4;
        for k in 0..self.storeys.saturating_sub(1) {
            let (from, to) = (self.storey(k), self.storey(k + 1));
            let rise = self.level(to).floor_z - self.level(from).floor_z;
            let run = (rise / STAIR_SLOPE).min(room).max(1.5);
            let t_lo = hall.t0 + 0.9;
            self.stair(from, to, s, t_lo, t_lo + run, k % 2 == 0);
        }
        if let (Some(lane), Some(bl)) = (base_lane, self.below()) {
            if self.level(bl).kind == LevelKind::Basement {
                let rise = self.level(self.g).floor_z - self.level(bl).floor_z;
                let run = (rise / STAIR_SLOPE).min(room).max(1.5);
                let t_hi = hall.t1 - 0.6;
                self.stair(bl, self.g, lane, t_hi - run, t_hi, true);
            }
        }
    }

    fn house(&mut self, r: &mut R) {
        let inn = self.inner;
        let basement = self.below().is_some_and(|l| self.level(l).kind == LevelKind::Basement);
        let hall_w = if basement { HALL_W * 2.0 } else { HALL_W } + 0.1;
        let narrow = inn.w() < hall_w + 2.6;
        let h0 = if narrow { if r.chance(0.5) { inn.s0 } else { inn.s1 - hall_w } } else { inn.s0 + (inn.w() - hall_w) * r.range(0.3, 0.7) };
        let hall = Rect { s0: h0, s1: h0 + hall_w, t0: inn.t0, t1: inn.t1 };
        let lane = basement.then_some(hall.s0 + HALL_W + 0.1 + STAIR_W * 0.5);
        self.stairs(hall, lane);
        let sides = [Rect { s0: inn.s0, s1: hall.s0, t0: inn.t0, t1: inn.t1 }, Rect { s0: hall.s1, s1: inn.s1, t0: inn.t0, t1: inn.t1 }];
        for k in 0..self.storeys {
            let li = self.storey(k);
            self.room(li, RoomKind::Hall, hall);
            let mut rooms: Vec<(RoomKind, Rect)> = Vec::new();
            let ground = k == 0;
            let mut kitchen_done = false;
            let mut bath_done = false;
            for (si, side) in sides.iter().enumerate() {
                if side.w() < 1.5 {
                    continue;
                }
                let n = ((side.d() / 4.2).round() as usize).clamp(1, 3);
                for j in 0..n {
                    let rc = Rect { s0: side.s0, s1: side.s1, t0: side.t0 + side.d() * j as f32 / n as f32, t1: side.t0 + side.d() * (j + 1) as f32 / n as f32 };
                    let back = j + 1 == n;
                    let kind = if ground {
                        if back && !kitchen_done {
                            kitchen_done = true;
                            RoomKind::Kitchen
                        } else if j == 0 && si == 0 {
                            RoomKind::Living
                        } else if back {
                            if self.storeys == 1 && !bath_done {
                                bath_done = true;
                                RoomKind::Bathroom
                            } else {
                                RoomKind::Dining
                            }
                        } else if self.storeys == 1 {
                            RoomKind::Bedroom
                        } else {
                            r.pick(&[RoomKind::Dining, RoomKind::Office, RoomKind::Living])
                        }
                    } else if !bath_done && (back || rc.area() < 7.0) {
                        bath_done = true;
                        RoomKind::Bathroom
                    } else {
                        RoomKind::Bedroom
                    };
                    rooms.push((kind, rc));
                }
            }
            if rooms.is_empty() {
                continue;
            }
            for (kind, rc) in &rooms {
                self.room(li, *kind, *rc);
            }
            for (kind, rc) in rooms.clone() {
                let on_left = (rc.s1 - hall.s0).abs() < 0.05;
                let s = if on_left { rc.s1 } else { rc.s0 };
                let open = kind_open(kind, r);
                self.wall_with_door(li, (s, rc.t0), (s, rc.t1), open, r);
                if rc.t1 < inn.t1 - 0.05 {
                    self.wall(li, (rc.s0, rc.t1), (rc.s1, rc.t1));
                }
            }
            if ground {
                for (kind, rc) in rooms.clone() {
                    if kind == RoomKind::Kitchen && rc.t0 > inn.t0 + 0.05 {
                        self.door(li, (rc.s0, rc.t0), (rc.s1, rc.t0), rc.w() * 0.5, true);
                    }
                }
            }
            for (kind, rc) in rooms {
                self.furnish(li, kind, rc, r);
            }
        }
    }

    fn furnish(&mut self, li: usize, kind: RoomKind, rc: Rect, r: &mut R) {
        let floor = self.level(li).floor_z;
        let items: Vec<(FurnitureKind, f32, f32)> = match kind {
            RoomKind::Kitchen => {
                let mut v = vec![(FurnitureKind::Counter, (rc.w() - 1.4).clamp(1.2, 3.6), 0.6), (FurnitureKind::Fridge, 0.7, 0.7), (FurnitureKind::Pantry, 0.6, 0.6), (FurnitureKind::KitchenBin, 0.4, 0.4)];
                if rc.d() > 2.8 {
                    v.push((FurnitureKind::Counter, (rc.d() - 1.6).clamp(1.0, 2.4), 0.6));
                }
                v
            }
            RoomKind::Living => vec![(FurnitureKind::Sofa, 2.0, 0.9), (FurnitureKind::TvUnit, 1.4, 0.45), (FurnitureKind::Armchair, 0.9, 0.9), (FurnitureKind::Bookcase, 0.9, 0.35)],
            RoomKind::Dining => vec![(FurnitureKind::Dresser, 1.2, 0.45), (FurnitureKind::Bookcase, 0.9, 0.35)],
            RoomKind::Bedroom => vec![(FurnitureKind::Bed, if rc.w().min(rc.d()) > 2.9 { 1.5 } else { 0.95 }, 2.0), (FurnitureKind::Wardrobe, 1.2, 0.6), (FurnitureKind::Dresser, 0.9, 0.45)],
            RoomKind::Bathroom => vec![(FurnitureKind::Bath, 1.7, 0.75), (FurnitureKind::Toilet, 0.4, 0.7)],
            RoomKind::Office => vec![(FurnitureKind::Desk, 1.4, 0.7), (FurnitureKind::Bookcase, 0.9, 0.35)],
            RoomKind::Utility => vec![(FurnitureKind::Washer, 0.6, 0.6), (FurnitureKind::Shelving, 1.2, 0.45)],
            RoomKind::Basement => vec![(FurnitureKind::Furnace, 0.8, 0.8), (FurnitureKind::WaterHeater, 0.6, 0.6), (FurnitureKind::Washer, 0.6, 0.6), (FurnitureKind::Shelving, 1.8, 0.45), (FurnitureKind::Boxes, 1.2, 0.8)],
            RoomKind::Attic => vec![(FurnitureKind::Boxes, 1.2, 0.8)],
            RoomKind::GarageBay => vec![(FurnitureKind::Shelving, 1.8, 0.45), (FurnitureKind::Workbench, 1.6, 0.6), (FurnitureKind::Boxes, 1.0, 0.8)],
            RoomKind::Storage => vec![(FurnitureKind::Shelving, 1.2, 0.45), (FurnitureKind::Boxes, 0.9, 0.7)],
            RoomKind::Public | RoomKind::Back | RoomKind::Hall | RoomKind::Crawlspace => Vec::new(),
        };
        let mut placed: Vec<Furniture> = Vec::new();
        let walls = [
            ((rc.s0, rc.t0), (1.0, 0.0), (0.0, 1.0), rc.w()),
            ((rc.s1, rc.t0), (0.0, 1.0), (-1.0, 0.0), rc.d()),
            ((rc.s1, rc.t1), (-1.0, 0.0), (0.0, -1.0), rc.w()),
            ((rc.s0, rc.t1), (0.0, -1.0), (1.0, 0.0), rc.d()),
        ];
        let start = r.0.below(4) as usize;
        let mut cursor = [0.15f32; 4];
        for (kind, len, depth) in items {
            let mut done = false;
            for k in 0..4 {
                let wi = (start + k) % 4;
                let (o, along, into, wlen) = walls[wi];
                if cursor[wi] + len + 0.15 > wlen {
                    continue;
                }
                let s_mid = cursor[wi] + len * 0.5;
                let c = (o.0 + along.0 * s_mid + into.0 * (depth * 0.5 + 0.02), o.1 + along.1 * s_mid + into.1 * (depth * 0.5 + 0.02));
                let centre = self.f.w(c.0, c.1);
                let ax = self.f.w(o.0 + along.0, o.1 + along.1);
                let o_w = self.f.w(o.0, o.1);
                let au = Vec2::new(ax.x - o_w.x, ax.y - o_w.y);
                let piece = Furniture { kind, level: li as u8, centre, along: au, half: Vec2::new(len * 0.5, depth * 0.5) };
                let corners_ok = piece.corners().iter().all(|q| inside(*q, &self.b.footprint) && sim::map::dist_to_boundary(&self.b.footprint, *q) >= OUTER_WALL_M - 0.01);
                if corners_ok && !self.blocks_way(&piece) && !placed.iter().any(|p| overlaps(p, &piece)) {
                    cursor[wi] += len + 0.1;
                    placed.push(piece);
                    done = true;
                    break;
                }
                cursor[wi] += 0.5;
            }
            let _ = done;
        }
        if matches!(kind, RoomKind::Kitchen | RoomKind::Dining) && rc.w() > 2.6 && rc.d() > 2.6 {
            let (cs, ct) = ((rc.s0 + rc.s1) * 0.5, (rc.t0 + rc.t1) * 0.5);
            let centre = self.f.w(cs, ct);
            let table = Furniture { kind: FurnitureKind::Table, level: li as u8, centre, along: self.f.u, half: Vec2::new(0.7, 0.45) };
            if !placed.iter().any(|p| overlaps(p, &table)) && !self.blocks_way(&table) {
                placed.push(table);
                for (ds, dt) in [(0.0, -0.75), (0.0, 0.75), (-1.05, 0.0), (1.05, 0.0)] {
                    let chair = Furniture { kind: FurnitureKind::Chair, level: li as u8, centre: self.f.w(cs + ds, ct + dt), along: self.f.u, half: Vec2::new(0.22, 0.22) };
                    if !placed.iter().any(|p| overlaps(p, &chair)) && !self.blocks_way(&chair) {
                        placed.push(chair);
                    }
                }
            }
        }
        if kind == RoomKind::Office || (kind == RoomKind::Bedroom && r.chance(0.3)) {
            if let Some(desk) = placed.iter().find(|p| p.kind == FurnitureKind::Desk).copied() {
                let c = Vec2::new(desk.centre.x - desk.along.y * 0.6, desk.centre.y + desk.along.x * 0.6);
                let chair = Furniture { kind: FurnitureKind::Chair, level: li as u8, centre: c, along: desk.along, half: Vec2::new(0.22, 0.22) };
                if !placed.iter().any(|p| overlaps(p, &chair)) && !self.blocks_way(&chair) {
                    placed.push(chair);
                }
            }
        }
        for p in &placed {
            let top = floor + p.kind.top_m();
            let st = match p.kind {
                FurnitureKind::Pantry => Some((StashKind::Pantry, floor + 0.05)),
                FurnitureKind::Fridge => Some((StashKind::Fridge, floor + 0.05)),
                FurnitureKind::KitchenBin => Some((StashKind::KitchenBin, top)),
                FurnitureKind::Counter if kind == RoomKind::Kitchen => Some((StashKind::Worktop, top)),
                FurnitureKind::Table if kind == RoomKind::Kitchen && r.chance(0.5) => Some((StashKind::Worktop, top)),
                FurnitureKind::Shelving if matches!(kind, RoomKind::GarageBay | RoomKind::Basement) && r.chance(0.35) => Some((StashKind::StoredFeed, floor + 0.05)),
                _ => None,
            };
            if let Some((k, z)) = st {
                if !self.it.stashes.iter().any(|s| s.kind == k && s.level as usize == li && dist(s.pos, p.centre) < 0.5) {
                    self.it.stashes.push(Stash { kind: k, level: li as u8, pos: p.centre, z });
                }
            }
        }
        if kind == RoomKind::Kitchen && r.chance(0.35) {
            let pos = self.f.w((rc.s0 + rc.s1) * 0.5 + r.range(-0.5, 0.5), rc.t1 - 0.35);
            if !placed.iter().any(|p| p.covers(pos)) {
                self.it.stashes.push(Stash { kind: StashKind::PetFood, level: li as u8, pos, z: floor });
            }
        }
        self.it.furniture.extend(placed);
    }

    fn blocks_way(&self, piece: &Furniture) -> bool {
        let floor = self.level(piece.level as usize).floor_z;
        self.it.passages.iter().any(|ps| {
            let near_level = (ps.bottom_z - floor).abs() < 0.3 || (ps.kind == PassageKind::Stair && (ps.floor_at(1.0) - floor).abs() < 0.3);
            if !near_level {
                return false;
            }
            let grow = if matches!(ps.kind, PassageKind::Doorway | PassageKind::InnerDoorGap) { 0.9 } else { 0.25 };
            let c = ps.centre();
            let reach = ps.length() * 0.5 + grow;
            piece.corners().iter().chain(std::iter::once(&piece.centre)).any(|q| {
                let (dx, dy) = (q.x - c.x, q.y - c.y);
                let (len, ux, uy) = {
                    let (ex, ey) = (ps.b.x - ps.a.x, ps.b.y - ps.a.y);
                    let l = ex.hypot(ey).max(1e-6);
                    (l, ex / l, ey / l)
                };
                let _ = len;
                let s = dx * ux + dy * uy;
                let lat = -dx * uy + dy * ux;
                s.abs() <= reach && lat.abs() <= ps.half_width_m + grow
            }) || {
                false
            }
        })
    }

    fn garage(&mut self, r: &mut R) {
        let li = self.g;
        let inn = self.inner;
        self.room(li, RoomKind::GarageBay, inn);
        if inn.w() > 2.6 && inn.d() > 4.8 && r.chance(0.5) {
            let along = if inn.d() > inn.w() { self.f.v } else { self.f.u };
            let (hs, ht) = if inn.d() > inn.w() { (2.3, 0.9) } else { (2.3, 0.9) };
            let centre = self.f.w((inn.s0 + inn.s1) * 0.5, (inn.t0 + inn.t1) * 0.5 - 0.2);
            self.it.furniture.push(Furniture { kind: FurnitureKind::Car, level: li as u8, centre, along, half: Vec2::new(hs, ht) });
        }
        self.furnish(li, RoomKind::GarageBay, Rect { s0: inn.s0, s1: inn.s1, t0: inn.t0 + 0.5, t1: inn.t1 }, r);
    }

    fn shed(&mut self, _found: Found, r: &mut R) {
        let li = self.g;
        let inn = self.inner;
        self.room(li, RoomKind::Storage, inn);
        self.furnish(li, RoomKind::Storage, inn, r);
        if r.chance(0.3) {
            let p = self.f.w(inn.s0 + 0.3, inn.t1 - 0.3);
            self.it.stashes.push(Stash { kind: StashKind::StoredFeed, level: li as u8, pos: p, z: self.level(li).floor_z });
        }
    }

    fn shop(&mut self, cat: StoreCategory, r: &mut R) {
        use StoreCategory as C;
        let inn = self.inner;
        let li = self.g;
        let floor = self.level(li).floor_z;
        let big = inn.w() * inn.d() > 400.0;
        let split = inn.t0 + inn.d() * if big { r.range(0.8, 0.88) } else { r.range(0.62, 0.75) };
        let front = Rect { t1: split, ..inn };
        let back = Rect { t0: split, ..inn };
        self.room(li, RoomKind::Public, front);
        self.room(li, RoomKind::Back, back);
        self.wall_with_door(li, (inn.s0, split), (inn.s1, split), true, r);
        let stash = |it: &mut Interior, kind: StashKind, p: Vec2, z: f32| it.stashes.push(Stash { kind, level: li as u8, pos: p, z });
        let tills = if cat == C::Supermarket { ((inn.w() / 4.0).floor() as usize).clamp(1, 8) } else { 1 };
        for k in 0..tills {
            let cs = inn.s0 + 1.2 + k as f32 * 3.0 + if tills == 1 { inn.w() * 0.1 } else { 0.0 };
            let half = if tills > 1 { Vec2::new(0.9, 0.4) } else { Vec2::new((inn.w() * 0.15).clamp(0.6, 1.5), 0.35) };
            let c = Furniture { kind: FurnitureKind::ServiceCounter, level: li as u8, centre: self.f.w(cs + half.x, front.t0 + 1.6), along: self.f.u, half };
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
        let mut n_on = 0usize;
        for k in 0..rows {
            let t = front.t0 + 3.2 + k as f32 * row_gap;
            let mut s = inn.s0 + 0.9;
            while s + half.x * 2.0 < inn.s1 - 0.9 {
                let f = Furniture { kind: piece, level: li as u8, centre: self.f.w(s + half.x, t), along: self.f.u, half };
                s += half.x * 2.0 + gap;
                if self.blocks_way(&f) || !self.inside_at(f_s(&self.f, f.centre), f_t(&self.f, f.centre), OUTER_WALL_M + 0.4) || self.it.furniture.iter().any(|o| overlaps(o, &f)) {
                    continue;
                }
                self.it.furniture.push(f);
                n_on += 1;
                if piece == FurnitureKind::Table && cat.serves_food() {
                    for (ds, dt) in [(-0.7f32, 0.0f32), (0.7, 0.0)] {
                        let cpos = f.centre;
                        let ch = Furniture { kind: FurnitureKind::Chair, level: li as u8, centre: Vec2::new(cpos.x + self.f.u.x * ds + self.f.v.x * dt, cpos.y + self.f.u.y * ds + self.f.v.y * dt), along: self.f.u, half: Vec2::new(0.22, 0.22) };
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
        let _ = n_on;
        if cat.sells_food() || matches!(cat, C::Bakery | C::IceCream) {
            let n = if cat == C::Supermarket { ((inn.w() - 2.0) / 1.2).floor().max(1.0) as usize } else { 2 };
            for k in 0..n {
                let s0 = inn.s0 + 0.8 + k as f32 * 1.2;
                let f = Furniture { kind: FurnitureKind::Fridge, level: li as u8, centre: self.f.w(s0 + 0.55, split - 0.5), along: self.f.u, half: Vec2::new(0.55, 0.35) };
                if s0 + 1.1 < inn.s1 - 0.5 && !self.blocks_way(&f) && !self.it.furniture.iter().any(|o| overlaps(o, &f)) {
                    self.it.furniture.push(f);
                    stash(&mut self.it, if matches!(cat, C::Bakery) { StashKind::Worktop } else { StashKind::Fridge }, f.centre, floor + 0.05);
                }
            }
        }
        if cat.serves_food() {
            self.furnish(li, RoomKind::Kitchen, back, r);
            stash(&mut self.it, StashKind::Restaurant, self.f.w((back.s0 + back.s1) * 0.5, (back.t0 + back.t1) * 0.5), floor + 0.9);
        } else {
            self.furnish(li, RoomKind::Storage, back, r);
            let k = match cat {
                C::PetStore => Some(StashKind::PetFood),
                C::Hardware => Some(StashKind::StoredFeed),
                C::Supermarket | C::Convenience | C::Alcohol | C::Fuel | C::Pharmacy => Some(StashKind::ShopStock),
                _ => None,
            };
            if let Some(k) = k {
                stash(&mut self.it, k, self.f.w(back.s0 + 0.4, back.t1 - 0.4), floor + 0.05);
            }
        }
        let _ = back;
        self.upper_floors(!cat.serves_food(), r);
    }

    fn shop_units(&mut self, cats: &[StoreCategory], r: &mut R) {
        let inn = self.inner;
        self.inner_full = inn;
        let n = cats.len().min(((inn.w() / 6.0).floor() as usize).max(1));
        if n <= 1 {
            return self.shop(cats[0], r);
        }
        let weight = |c: StoreCategory| if matches!(c, StoreCategory::Supermarket | StoreCategory::Department | StoreCategory::Furniture) { 3.0 } else { 1.0 };
        let total: f32 = cats[..n].iter().map(|c| weight(*c)).sum();
        let storeys = self.storeys;
        let li = self.g;
        let floor = self.level(li).floor_z;
        let inn = if inn.d() > 36.0 {
            let anchor = cats.iter().copied().find(|c| matches!(c, StoreCategory::Supermarket | StoreCategory::Department)).unwrap_or(StoreCategory::Department);
            let split = inn.t0 + 30.0;
            self.wall(li, (inn.s0, split), (inn.s1, split));
            self.inner = Rect { t0: split + 0.2, ..inn };
            self.storeys = 1;
            self.shop(anchor, r);
            self.storeys = storeys;
            let mid = (inn.s0 + inn.s1) * 0.5;
            self.door(li, (inn.s0, split), (inn.s1, split), mid - inn.s0, true);
            self.inner = inn;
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
            self.inner = Rect { s0: unit.s0 + 0.15, s1: unit.s1 - 0.15, ..inn };
            self.storeys = 1;
            self.shop(*cat, r);
            self.storeys = storeys;
            let (sm, t) = ((unit.s0 + unit.s1) * 0.5, inn.t0);
            let a = self.f.w(sm, t - OUTER_WALL_M - 0.15);
            let bq = self.f.w(sm, t + 0.12);
            self.it.passages.push(Passage { kind: PassageKind::DoorGap, a, b: bq, half_width_m: 0.6, bottom_z: floor, rise_m: 0.0, headroom_m: 0.015, gap_w_cm: 120.0, gap_h_cm: 1.5 });
            s0 = unit.s1;
        }
        self.inner = self.inner_full;
        self.upper_floors(cats.iter().any(|c| !c.serves_food()), r);
    }

    fn upper_floors(&mut self, retail: bool, r: &mut R) {
        if self.storeys <= 1 {
            return;
        }
        let inn = self.inner;
        let hall = Rect { s0: inn.s1 - HALL_W - 0.1, s1: inn.s1, t0: inn.t0 + inn.d() * 0.75, t1: inn.t1 };
        self.stairs_simple(hall);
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
                        let f = Furniture { kind, level: li as u8, centre: self.f.w(s + 0.9, t), along: self.f.u, half: Vec2::new(0.9, 0.5) };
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

    fn stairs_simple(&mut self, hall: Rect) {
        let s = (hall.s0 + hall.s1) * 0.5;
        for k in 0..self.storeys.saturating_sub(1) {
            let (from, to) = (self.storey(k), self.storey(k + 1));
            let rise = self.level(to).floor_z - self.level(from).floor_z;
            let run = (rise / STAIR_SLOPE).min(hall.d() - 1.0).max(1.2);
            let t_lo = hall.t0 + 0.5;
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
            self.room(self.storey(k), RoomKind::Hall, hall);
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
        self.room(li, RoomKind::Living, living);
        self.room(li, RoomKind::Bedroom, bed);
        self.room(li, RoomKind::Bathroom, bath);
        let s_wall = if (hall.s0 - area.s1).abs() < 0.2 { area.s1 } else { area.s0 };
        self.wall_with_door(li, (s_wall, area.t0), (s_wall, area.t1), r.chance(0.15), r);
        self.wall_with_door(li, (area.s0, split), (area.s1, split), true, r);
        self.wall_with_door(li, (bsplit, split), (bsplit, area.t1), r.chance(0.6), r);
        self.furnish(li, RoomKind::Living, living, r);
        self.furnish(li, RoomKind::Kitchen, Rect { s0: living.s0, s1: living.s0 + (living.w() * 0.5).max(1.6), t0: living.t0, t1: living.t1 }, r);
        self.furnish(li, RoomKind::Bedroom, bed, r);
        self.furnish(li, RoomKind::Bathroom, bath, r);
    }

    fn apartments(&mut self, r: &mut R) {
        let inn = self.inner;
        let hw = if self.below().is_some() { 2.2 } else { 1.4 };
        let hs = inn.s0 + (inn.w() - hw) * 0.5;
        let hall = Rect { s0: hs, s1: hs + hw, t0: inn.t0, t1: inn.t1 };
        self.stairs_simple(hall);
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

    fn hall_building(&mut self, school: bool, r: &mut R) {
        let inn = self.inner;
        let along_s = inn.w() >= inn.d();
        let cw = 2.0;
        let mid = if along_s { (inn.t0 + inn.t1) * 0.5 } else { (inn.s0 + inn.s1) * 0.5 };
        let corridor = if along_s { Rect { t0: mid - cw * 0.5, t1: mid + cw * 0.5, ..inn } } else { Rect { s0: mid - cw * 0.5, s1: mid + cw * 0.5, ..inn } };
        let hall = if along_s { Rect { s0: inn.s0, s1: inn.s0 + 2.4, t0: corridor.t0, t1: corridor.t1 } } else { Rect { s0: corridor.s0, s1: corridor.s1, t0: inn.t0, t1: inn.t0 + 2.4 } };
        if self.storeys > 1 {
            let stair_hall = Rect { s0: hall.s0, s1: hall.s1, t0: hall.t0, t1: hall.t1.max(hall.t0 + 5.0).min(inn.t1) };
            self.stairs_simple(stair_hall);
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
                        let floor = self.level(li).floor_z;
                        let _ = floor;
                        let mut t = rc.t0 + 1.0;
                        while t + 0.8 < rc.t1 - 0.6 {
                            let mut s = rc.s0 + 0.9;
                            while s + 0.6 < rc.s1 - 0.6 {
                                let d = Furniture { kind: FurnitureKind::Desk, level: li as u8, centre: self.f.w(s + 0.4, t), along: self.f.u, half: Vec2::new(0.4, 0.3) };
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

    fn below_and_above(&mut self, found: Found, r: &mut R) {
        let inn = self.inner;
        if let Some(bl) = self.below() {
            match found {
                Found::Basement => {
                    self.room(bl, RoomKind::Basement, inn);
                    self.furnish(bl, RoomKind::Basement, inn, r);
                    if r.chance(0.3) {
                        let p = self.f.w(inn.s0 + 0.5, inn.t0 + 0.5);
                        self.it.stashes.push(Stash { kind: StashKind::Pantry, level: bl as u8, pos: p, z: self.level(bl).floor_z + 0.05 });
                    }
                }
                _ => self.room(bl, RoomKind::Crawlspace, inn),
            }
        }
        if let Some(at) = self.attic() {
            self.room(at, RoomKind::Attic, inn);
            let (cs, ct) = ((inn.s0 + inn.s1) * 0.5, (inn.t0 + inn.t1) * 0.5);
            let piece = Furniture { kind: FurnitureKind::Boxes, level: at as u8, centre: self.f.w(cs + r.range(-1.0, 1.0), ct + r.range(-0.6, 0.6)), along: self.f.u, half: Vec2::new(0.5, 0.35) };
            let top = self.level(at).floor_z + piece.kind.top_m();
            if piece.corners().iter().all(|q| inside(*q, &self.b.footprint) && roof_height(self.b, *q) - ROOF_THICK_M > top + 0.1) && !self.blocks_way(&piece) {
                self.it.furniture.push(piece);
            }
        }
    }

    fn on_edge(&self, e: usize, s: f32, inward: f32) -> (Vec2, Vec2, Vec2) {
        let poly = &self.b.footprint;
        let n = poly.len();
        let (a, bq) = (poly[e], poly[(e + 1) % n]);
        let len = dist(a, bq).max(1e-6);
        let u = Vec2::new((bq.x - a.x) / len, (bq.y - a.y) / len);
        let sgn = if signed_area(poly) > 0.0 { 1.0 } else { -1.0 };
        let into = Vec2::new(-u.y * sgn, u.x * sgn);
        let p = Vec2::new(a.x + u.x * s + into.x * inward, a.y + u.y * s + into.y * inward);
        (p, u, into)
    }

    #[allow(clippy::too_many_arguments)]
    fn through_wall(&mut self, kind: PassageKind, e: usize, s: f32, w_m: f32, bottom: f32, h_m: f32, inner_floor: f32) {
        let (p_out, _, into) = self.on_edge(e, s, -0.15);
        let (p_in, _, _) = self.on_edge(e, s, OUTER_WALL_M + 0.12);
        let _ = into;
        let _ = inner_floor;
        self.it.passages.push(Passage { kind, a: p_out, b: p_in, half_width_m: (w_m * 0.5).max(0.02), bottom_z: bottom, rise_m: 0.0, headroom_m: h_m.max(0.02), gap_w_cm: w_m * 100.0, gap_h_cm: h_m * 100.0 });
    }

    fn edges(&self) -> Vec<(usize, f32)> {
        let poly = &self.b.footprint;
        let n = poly.len();
        (0..n).map(|i| (i, dist(poly[i], poly[(i + 1) % n]))).collect()
    }

    fn edge_of(&self, p: Vec2) -> (usize, f32) {
        let poly = &self.b.footprint;
        let n = poly.len();
        let mut best = (0, 0.0, f32::INFINITY);
        for i in 0..n {
            let (a, bq) = (poly[i], poly[(i + 1) % n]);
            let d = sim::map::dist_seg(p, a, bq);
            if d < best.2 {
                let len = dist(a, bq).max(1e-6);
                let s = ((p.x - a.x) * (bq.x - a.x) + (p.y - a.y) * (bq.y - a.y)) / len;
                best = (i, s.clamp(0.0, len), d);
            }
        }
        (best.0, best.1)
    }

    fn edge_facing(&self, out: Vec2) -> Option<(usize, f32)> {
        let poly = &self.b.footprint;
        let sgn = if signed_area(poly) > 0.0 { 1.0 } else { -1.0 };
        self.edges()
            .into_iter()
            .filter(|(_, l)| *l >= 1.6)
            .max_by(|(i, li), (j, lj)| {
                let face = |k: usize, l: f32| {
                    let (a, bq) = (poly[k], poly[(k + 1) % poly.len()]);
                    let o = Vec2::new((bq.y - a.y) / l * sgn, -(bq.x - a.x) / l * sgn);
                    (o.x * out.x + o.y * out.y) + l * 0.01
                };
                face(*i, *li).total_cmp(&face(*j, *lj))
            })
    }

    fn windows_and_entries(&mut self, map: &MapData, door_at: Option<Vec2>, h: &Habits, year: u16, found: Found, r: &mut R) {
        let old = year > 0 && year < 1950;
        let home = matches!(self.b.kind, BuildingKind::House | BuildingKind::Terrace | BuildingKind::Apartments);
        let edges = self.edges();
        let country = map.country.as_str();
        let historic = year > 0 && year < 1919 || year == 0 && self.b.kind == BuildingKind::Terrace && matches!(country, "GB" | "IE" | "NL" | "BE");
        let (bay, width, height): (f32, f32, f32) = if historic {
            match country { "US" | "CA" => (2.0, 0.95, 1.8), "NL" | "BE" => (1.9, 1.1, 1.9), "DE" | "AT" => (2.4, 1.15, 1.9), _ => (2.3, 0.95, 1.65) }
        } else if year >= 1986 { (3.0, 1.8, 1.9) } else if year >= 1946 { (3.0, 2.0, 1.3) } else { (2.6, 1.3, 1.4) };
        let front = door_at.map(|p| self.edge_of(p).0);
        let outward = |e: usize| {
            let a = self.b.footprint[e];
            let b = self.b.footprint[(e + 1) % self.b.footprint.len()];
            let d = dist(a, b).max(0.001);
            Vec2::new((b.y - a.y) / d, (a.x - b.x) / d)
        };
        let front_normal = front.map(outward);
        for k in 0..self.storeys {
            let li = self.storey(k);
            let floor = self.level(li).floor_z;
            if matches!(self.b.kind, BuildingKind::Shed | BuildingKind::Garage) && r.chance(0.6) {
                continue;
            }
            for &(e, len) in &edges {
                if len < 2.4 {
                    continue;
                }
                let normal = outward(e);
                let side = front_normal.is_some_and(|f| (f.x * normal.x + f.y * normal.y).abs() < 0.35);
                let spacing = bay * if side { 1.5 } else { 1.0 };
                let spans = if k == 0 && front == Some(e) {
                    let ds = self.edge_of(door_at.unwrap()).1;
                    vec![(0.35, ds - 0.75), (ds + 0.75, len - 0.35)]
                } else { vec![(0.35, len - 0.35)] };
                let slots: Vec<_> = spans.into_iter().filter(|(a, b)| b - a >= 0.8).flat_map(|(a, b)| {
                    let cols = ((b - a) / spacing).floor().max(1.0) as usize;
                    (0..cols).map(move |c| (a + (b - a) * (c as f32 + 0.5) / cols as f32, (b - a) / cols as f32))
                }).collect();
                for (s, span) in slots {
                    let (p, u, _) = self.on_edge(e, s, 0.0);
                    let inner = self.on_edge(e, s, OUTER_WALL_M + 0.5).0;
                    let room = self.it.rooms.iter().find(|r| r.level as usize == li && inside(inner, &r.outline)).map(|r| r.kind);
                    if self.b.kind != BuildingKind::Other && matches!(room, Some(RoomKind::Storage | RoomKind::GarageBay)) { continue; }
                    let service = matches!(room, Some(RoomKind::Bathroom | RoomKind::Utility));
                    let ww = (if service { 0.7 } else { width }).min(span - 0.3).max(0.45);
                    let a = Vec2::new(p.x - u.x * ww * 0.5, p.y - u.y * ww * 0.5);
                    let bq = Vec2::new(p.x + u.x * ww * 0.5, p.y + u.y * ww * 0.5);
                    let outside = self.on_edge(e, s, -0.35).0;
                    if map.buildings.iter().any(|b| b.footprint != self.b.footprint && [-0.5, 0.0, 0.5].iter().any(|t| inside(Vec2::new(outside.x + u.x * ww * t, outside.y + u.y * ww * t), &b.footprint))) { continue; }
                    let wh = if service { 0.65 } else { height.min(self.level(li).ceiling_z - floor - 0.65) };
                    let sill = floor + if service { 1.35 } else { ((self.level(li).ceiling_z - floor - wh) * 0.5).max(0.5) };
                    let top = sill + wh;
                    if top > self.level(li).ceiling_z + 0.05 {
                        continue;
                    }
                    self.it.windows.push(Window { level: li as u8, a, b: bq, sill_z: sill, top_z: top });
                    let p_open = if home { 0.035 } else { 0.015 };
                    if r.chance(p_open) {
                        self.through_wall(PassageKind::OpenWindow, e, s, r.range(0.25, ww * 0.9), sill, r.range(0.15, 0.5), floor);
                    } else if r.chance(if old { 0.012 } else { 0.004 }) {
                        self.through_wall(PassageKind::BrokenWindow, e, s, r.range(0.12, 0.3), sill + r.range(0.1, 0.8), r.range(0.1, 0.3), floor);
                    }
                }
            }
        }
        let g = self.g;
        let gfloor = self.level(g).floor_z;
        if let Some(d) = door_at {
            let (e, s) = self.edge_of(d);
            if r.chance(0.015) {
                self.through_wall(PassageKind::OpenDoor, e, s, 0.85, gfloor, 2.0, gfloor);
            } else {
                self.through_wall(PassageKind::DoorGap, e, s, 0.85, gfloor, r.range(0.6, 2.4) / 100.0, gfloor);
            }
        }
        let back = self.edge_facing(self.f.v);
        if let Some((e, len)) = back {
            let s = len * r.range(0.25, 0.75);
            if home && r.chance(h.cat_flap) {
                self.through_wall(PassageKind::CatFlap, e, s, 0.18, gfloor + 0.1, 0.19, gfloor);
            } else if !matches!(self.b.kind, BuildingKind::Shed) {
                self.through_wall(PassageKind::DoorGap, e, s, 0.85, gfloor, r.range(0.8, 3.0) / 100.0, gfloor);
            }
        }
        match self.b.kind {
            BuildingKind::Garage => {
                let wall = match door_at {
                    Some(p) => {
                        let (e, _) = self.edge_of(p);
                        let fp = &self.b.footprint;
                        Some((e, dist(fp[e], fp[(e + 1) % fp.len()])))
                    }
                    None => self.edge_facing(Vec2::new(-self.f.v.x, -self.f.v.y)),
                };
                if let Some((e, len)) = wall {
                    let gap = if r.chance(0.25) { r.range(6.0, 12.0) } else { r.range(1.0, 4.0) };
                    self.through_wall(PassageKind::GarageDoorGap, e, len * 0.5, (len - 0.8).max(1.0).min(4.8), gfloor, gap / 100.0, gfloor);
                }
            }
            BuildingKind::Shed => {
                if let Some((e, len)) = self.edge_facing(Vec2::new(-self.f.v.x, -self.f.v.y)) {
                    let gap = if r.chance(0.4) { r.range(5.0, 12.0) } else { r.range(1.0, 4.0) };
                    self.through_wall(PassageKind::DoorGap, e, len * 0.5, 0.8, gfloor, gap / 100.0, gfloor);
                }
            }
            _ => {}
        }
        if let Some(bl) = self.below() {
            let l = self.level(bl);
            for &(e, len) in &edges {
                if len < 2.0 {
                    continue;
                }
                let n = (len / 4.0).floor().max(1.0) as usize;
                for c in 0..n {
                    let s = len * (c as f32 + 0.5) / n as f32;
                    match found {
                        Found::Crawl if h.air_bricks || (old && h.air_bricks) => {
                            if r.chance(0.12) {
                                self.through_wall(PassageKind::AirBrick, e, s, r.range(0.08, 0.2), (l.ceiling_z - 0.25).max(0.05), r.range(0.05, 0.075), l.floor_z);
                            }
                        }
                        Found::Crawl => {
                            if r.chance(0.07) {
                                let (w, hh) = if r.chance(0.25) { (r.range(0.3, 0.45), r.range(0.15, 0.2)) } else { (r.range(0.06, 0.2), r.range(0.05, 0.15)) };
                                self.through_wall(PassageKind::CrawlVent, e, s, w, (l.ceiling_z - 0.22).max(0.05), hh, l.floor_z);
                            }
                        }
                        Found::Skids => {
                            if r.chance(0.5) {
                                let gap = (l.ceiling_z - 0.02).max(0.05);
                                self.through_wall(PassageKind::CrawlVent, e, s, r.range(0.2, (len - 0.3).max(0.3)), 0.0, gap * r.range(0.5, 1.0), 0.0);
                            }
                        }
                        Found::Basement => {
                            if c == 0 && r.chance(0.012) {
                                let (w, hh) = if r.chance(0.35) { (r.range(0.35, 0.6), r.range(0.18, 0.32)) } else { (r.range(0.08, 0.2), r.range(0.06, 0.14)) };
                                self.through_wall(PassageKind::BasementWindow, e, s, w, 0.05, hh, l.floor_z);
                            }
                        }
                        Found::Slab => {}
                    }
                }
            }
        }
        if home || matches!(self.b.kind, BuildingKind::Restaurant | BuildingKind::Shop) {
            let walls: Vec<(usize, f32)> = edges.iter().copied().filter(|(_, l)| *l >= 2.0).collect();
            if !walls.is_empty() {
                if r.chance(0.3) {
                    let (e, len) = r.pick(&walls);
                    let z = if found == Found::Basement { 0.35 } else { gfloor + 0.5 };
                    self.through_wall(PassageKind::Vent, e, len * r.range(0.2, 0.8), 0.1, z, 0.1, gfloor);
                }
                if r.chance(0.38) {
                    let (e, len) = r.pick(&walls);
                    let gap = r.range(0.025, 0.06);
                    self.through_wall(PassageKind::PipeHole, e, len * r.range(0.2, 0.8), gap, (gfloor + 0.1).min(0.6), gap, gfloor);
                }
            }
        }
        if let Some(at) = self.attic() {
            let l = self.level(at);
            let roof = pitched_roof(self.b);
            if let Some(roof) = roof {
                if r.chance(0.08) {
                    let (e, len) = edges.iter().copied().max_by(|a, b| a.1.total_cmp(&b.1)).unwrap_or((0, 1.0));
                    let (p, u, into) = self.on_edge(e, len * r.range(0.2, 0.8), 0.35);
                    let w = r.range(0.1, 0.35);
                    let top = roof_height(self.b, p) + 0.05;
                    let _ = into;
                    let a = Vec2::new(p.x - u.x * 0.15, p.y - u.y * 0.15);
                    let bq = Vec2::new(p.x + u.x * 0.15, p.y + u.y * 0.15);
                    self.it.passages.push(Passage { kind: PassageKind::SoffitGap, a, b: bq, half_width_m: 0.12, bottom_z: l.floor_z, rise_m: 0.0, headroom_m: top - l.floor_z, gap_w_cm: w * 100.0, gap_h_cm: r.range(0.08, 0.2) * 100.0 });
                }
                if roof.form == sim::map::RoofForm::Gable && r.chance(0.07) {
                    if let Some((e, len)) = self.edge_facing(self.f.u) {
                        let z = l.floor_z + 0.4;
                        self.through_wall(PassageKind::GableVent, e, len * 0.5, r.range(0.12, 0.3), z, r.range(0.1, 0.25), l.floor_z);
                    }
                }
                if r.chance(0.04) {
                    let c = centroid(&self.b.footprint);
                    let top = roof_height(self.b, c) + 0.05;
                    let a = Vec2::new(c.x - self.f.u.x * 0.12, c.y - self.f.u.y * 0.12);
                    let bq = Vec2::new(c.x + self.f.u.x * 0.12, c.y + self.f.u.y * 0.12);
                    if top - l.floor_z > 0.3 {
                        let w = r.range(0.1, 0.25);
                        self.it.passages.push(Passage { kind: PassageKind::RoofVent, a, b: bq, half_width_m: 0.1, bottom_z: l.floor_z, rise_m: 0.0, headroom_m: top - l.floor_z, gap_w_cm: w * 100.0, gap_h_cm: w * 100.0 });
                    }
                }
            }
        }
        let _ = map;
    }

    fn hidden(&mut self, h: &Habits, year: u16, found: Found, r: &mut R) {
        let lowest = self.it.levels[0];
        let g = self.g;
        let gfloor = self.level(g).floor_z;
        let top_ceiling = self.level(self.top_storey()).ceiling_z;
        let attic = self.attic();
        let roof_space_floor = attic.map(|a| self.level(a).floor_z);
        let small = matches!(self.b.kind, BuildingKind::Shed | BuildingKind::Garage);
        let frame = r.chance(h.frame_walls) || self.b.wall == sim::map::WallKind::Wood;
        let brick_cavity = !frame && year >= 1930 && matches!(self.b.wall, sim::map::WallKind::Brick) && r.chance(0.6);
        if (frame || brick_cavity) && !small {
            let depth = if frame { 0.089 } else { 0.05 };
            let bottom = gfloor - 0.05;
            let top = roof_space_floor.map_or(top_ceiling + SLAB_M - 0.02, |f| f + 0.02);
            let edges = self.edges();
            for (e, len) in edges {
                if len < 1.5 {
                    continue;
                }
                let (a, _, _) = self.on_edge(e, 0.3, OUTER_WALL_M * 0.5);
                let (bq, _, _) = self.on_edge(e, len - 0.3, OUTER_WALL_M * 0.5);
                self.it.passages.push(Passage { kind: PassageKind::WallCavity, a, b: bq, half_width_m: depth * 0.5, bottom_z: bottom, rise_m: 0.0, headroom_m: top - bottom, gap_w_cm: depth * 100.0, gap_h_cm: 36.0 });
                let ci = self.it.passages.len() - 1;
                for k in 0..self.storeys {
                    if r.chance(0.3) {
                        let li = self.storey(k);
                        let s = len * r.range(0.25, 0.75);
                        let fz = self.level(li).floor_z;
                        let w = r.range(0.04, 0.12);
                        let (p0, _, _) = self.on_edge(e, s, OUTER_WALL_M * 0.5);
                        let (p1, _, _) = self.on_edge(e, s, OUTER_WALL_M + 0.15);
                        self.it.passages.push(Passage { kind: PassageKind::CavityHole, a: p0, b: p1, half_width_m: w * 0.5, bottom_z: fz, rise_m: 0.0, headroom_m: w, gap_w_cm: w * 100.0, gap_h_cm: w * 100.0 });
                    }
                }
                if let Some(f) = roof_space_floor {
                    let s = len * 0.5;
                    let (p0, _, _) = self.on_edge(e, s, OUTER_WALL_M * 0.5);
                    let (p1, _, _) = self.on_edge(e, s, OUTER_WALL_M + 0.4);
                    self.it.passages.push(Passage { kind: PassageKind::CavityHole, a: p0, b: p1, half_width_m: 0.15, bottom_z: f, rise_m: 0.0, headroom_m: 0.12, gap_w_cm: depth * 100.0, gap_h_cm: 36.0 });
                }
                let _ = ci;
            }
        }
        if !small {
            let kitchen = self.it.rooms.iter().find(|rm| rm.kind == RoomKind::Kitchen).or_else(|| self.it.rooms.iter().find(|rm| rm.level as usize == g)).map(|rm| rm.outline.clone());
            if let Some(o) = kitchen {
                let c = Vec2::new(o[2].x + (o[1].x - o[2].x) * 0.15 + (o[3].x - o[2].x) * 0.08, o[2].y + (o[1].y - o[2].y) * 0.15 + (o[3].y - o[2].y) * 0.08);
                if inside(c, &self.b.footprint) && sim::map::dist_to_boundary(&self.b.footprint, c) >= OUTER_WALL_M + 0.05 {
                    let w = r.range(0.05, 0.12);
                    let top = roof_space_floor.map_or(top_ceiling, |f| f + 0.1);
                    let a = Vec2::new(c.x - self.f.u.x * 0.15, c.y - self.f.u.y * 0.15);
                    let bq = Vec2::new(c.x + self.f.u.x * 0.15, c.y + self.f.u.y * 0.15);
                    self.it.passages.push(Passage { kind: PassageKind::PipeChase, a, b: bq, half_width_m: 0.06, bottom_z: lowest.floor_z, rise_m: 0.0, headroom_m: top - lowest.floor_z, gap_w_cm: w * 100.0, gap_h_cm: w * 100.0 });
                }
            }
        }
        let home = matches!(self.b.kind, BuildingKind::House | BuildingKind::Terrace);
        if home && r.chance(h.ducts) {
            let inn = self.inner;
            let (zb, zt, rooms_level, up) = match (found, attic) {
                (Found::Basement | Found::Crawl, _) => (self.level(0).ceiling_z, gfloor - 0.02, g, true),
                (_, Some(a)) => (self.level(a).floor_z, self.level(a).floor_z + 0.3, self.top_storey(), false),
                _ => (top_ceiling, top_ceiling + SLAB_M - 0.02, self.top_storey(), false),
            };
            let tmid = (inn.t0 + inn.t1) * 0.5;
            let a = self.f.w(inn.s0 + 0.4, tmid);
            let bq = self.f.w(inn.s1 - 0.4, tmid);
            let (dw, dh) = (r.range(0.2, 0.3), (zt - zb).clamp(0.12, 0.25));
            self.it.passages.push(Passage { kind: PassageKind::Duct, a, b: bq, half_width_m: dw * 0.5, bottom_z: zb, rise_m: 0.0, headroom_m: dh, gap_w_cm: dw * 100.0, gap_h_cm: dh * 100.0 });
            let rooms: Vec<Vec<Vec2>> = self.it.rooms.iter().filter(|rm| rm.level as usize == rooms_level && rm.kind != RoomKind::Hall).map(|rm| rm.outline.clone()).collect();
            let fz = self.level(rooms_level).floor_z;
            let cz = self.level(rooms_level).ceiling_z;
            for o in rooms {
                let c = centroid(&o);
                let (_, tc) = self.f.local(c);
                let (sc, _) = self.f.local(c);
                let p_trunk = self.f.w(sc, tmid);
                let _ = tc;
                let reg = c;
                if dist(p_trunk, reg) > 0.3 {
                    self.it.passages.push(Passage { kind: PassageKind::Duct, a: p_trunk, b: reg, half_width_m: 0.08, bottom_z: zb, rise_m: 0.0, headroom_m: dh.min(0.15), gap_w_cm: 15.0, gap_h_cm: dh.min(0.15) * 100.0 });
                }
                let open = r.chance(0.3);
                let (gw, gh) = if open { (25.0, 10.0) } else { (1.2, 25.0) };
                let ra = Vec2::new(reg.x - self.f.u.x * 0.12, reg.y - self.f.u.y * 0.12);
                let rb = Vec2::new(reg.x + self.f.u.x * 0.12, reg.y + self.f.u.y * 0.12);
                if up {
                    self.it.passages.push(Passage { kind: PassageKind::Register, a: ra, b: rb, half_width_m: 0.06, bottom_z: zb, rise_m: 0.0, headroom_m: fz + 0.1 - zb, gap_w_cm: gw, gap_h_cm: gh });
                } else {
                    self.it.passages.push(Passage { kind: PassageKind::Register, a: ra, b: rb, half_width_m: 0.06, bottom_z: cz - 0.3, rise_m: 0.0, headroom_m: zt - (cz - 0.3), gap_w_cm: gw, gap_h_cm: gh });
                }
            }
            if found == Found::Basement {
                let a = self.f.w(inn.s0 + 0.4, tmid - 0.12);
                let bq = self.f.w(inn.s0 + 0.4, tmid + 0.12);
                let open = r.chance(0.4);
                let (gw, gh) = if open { (30.0, 20.0) } else { (1.2, 30.0) };
                self.it.passages.push(Passage { kind: PassageKind::Register, a, b: bq, half_width_m: 0.12, bottom_z: self.level(0).floor_z, rise_m: 0.0, headroom_m: zt - self.level(0).floor_z, gap_w_cm: gw, gap_h_cm: gh });
            }
        }
        if found == Found::Crawl {
            let inn = self.inner;
            let l0 = self.level(0);
            let s = inn.s0 + inn.w() * r.range(0.2, 0.8);
            let a = self.f.w(s, inn.t0 + 0.2);
            let bq = self.f.w(s, inn.t1 - 0.2);
            let hh = (gfloor - 0.02 - l0.ceiling_z).max(0.1);
            self.it.passages.push(Passage { kind: PassageKind::JoistGap, a, b: bq, half_width_m: 0.18, bottom_z: l0.ceiling_z, rise_m: 0.0, headroom_m: hh, gap_w_cm: 36.0, gap_h_cm: hh * 100.0 });
        }
        if let Some(at) = attic {
            if !small && r.chance(0.15) {
                let hall = self.it.rooms.iter().find(|rm| rm.level as usize == self.top_storey() && rm.kind == RoomKind::Hall).map(|rm| centroid(&rm.outline));
                if let Some(c) = hall {
                    let top_f = self.level(self.top_storey()).floor_z;
                    let a = Vec2::new(c.x - self.f.v.x * 0.3, c.y - self.f.v.y * 0.3);
                    let bq = Vec2::new(c.x + self.f.v.x * 0.3, c.y + self.f.v.y * 0.3);
                    let hh = self.level(at).floor_z + 0.3 - top_f;
                    self.it.passages.push(Passage { kind: PassageKind::Hatch, a, b: bq, half_width_m: 0.3, bottom_z: top_f, rise_m: 0.0, headroom_m: hh, gap_w_cm: 60.0, gap_h_cm: 60.0 });
                }
            }
        }
    }
}

fn kind_open(kind: RoomKind, r: &mut R) -> bool {
    let p = match kind {
        RoomKind::Bedroom => 0.55,
        RoomKind::Bathroom => 0.45,
        RoomKind::Utility | RoomKind::Storage => 0.5,
        _ => 0.85,
    };
    r.chance(p)
}

fn f_s(f: &Frame, p: Vec2) -> f32 {
    f.local(p).0
}

fn f_t(f: &Frame, p: Vec2) -> f32 {
    f.local(p).1
}

fn overlaps(a: &Furniture, b: &Furniture) -> bool {
    a.level == b.level && (a.corners().iter().any(|q| b.covers(*q)) || b.corners().iter().any(|q| a.covers(*q)) || a.covers(b.centre) || b.covers(a.centre))
}
