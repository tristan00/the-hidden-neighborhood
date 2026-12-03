mod buildings;
mod envelope;
mod furnish;
mod layout;

use area::geom::{clip_convex, Frame2D};
use sim::core::rng::Rng;
use sim::map::{
    centroid, door_of, longest_edge_dir, pitched_roof, point_in_polygon as inside, roof_height, signed_area, Building, BuildingKind, Furniture,
    FurnitureKind, InnerWall, Interior, Level, LevelKind, MapData, Passage, PassageKind, Room, RoomKind, Stash, StashKind, StoreCategory, Vec2,
    Window, OUTER_WALL_M, ROOF_THICK_M, SLAB_M, STOREY_CLEAR_M,
};

const SALT: u64 = 0x1A7E_4105_0000_0011;
const HALL_W: f32 = 1.1;
const WEDGE: f32 = 0.75;
const STAIR_ROOM_M: f32 = 2.2;
const STAIR_W: f32 = 0.9;
const STAIR_SLOPE: f32 = 0.72;
const DOOR_W: f32 = 0.84;
const NARROW_DOOR_W: f32 = 0.66;
const DOOR_H: f32 = 2.0;
const DOOR_GAP_CM: f32 = 1.5;
const MIN_ROOM_W: f32 = 2.2;
const SERVICE_W: f32 = 2.4;
const STAIR_FROM: f32 = 1.7;
const WING_W: f32 = 6.8;
const CORRIDOR_W: f32 = 1.1;
const DOOR_REACH: f32 = 0.4;
const SPLIT_W: f32 = 4.6;
const RANCH_W: f32 = 9.0;
const STAIR_CLEAR: f32 = 0.6;
const STAIR_ASIDE: f32 = 1.0;
const WING_D: f32 = 7.0;
const GALLERY_D: f32 = 3.6;
const DUCT_CLEAR_M: f32 = OUTER_WALL_M + 0.3;
const SNUG_M2: f32 = 12.0;
const MIN_FITTED_W: f32 = 1.2;
const FLAT_KITCHEN_W: f32 = 5.0;
const LOW_EAVE_M: f32 = 2.9;

type Seg = ((f32, f32), (f32, f32));

struct Spot {
    kind: RoomKind,
    rc: Rect,
    ensuite: bool,
}

struct Cell {
    share: f32,
    fixed: f32,
    kinds: &'static [RoomKind],
    ensuite: bool,
}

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
    fn outline(&self, f: Frame2D) -> Vec<Vec2> {
        [(self.s0, self.t0), (self.s1, self.t0), (self.s1, self.t1), (self.s0, self.t1)]
            .into_iter()
            .map(|(s, t)| f.to_world(Vec2::new(s, t)))
            .collect()
    }
}

pub(crate) fn blocks_door(passages: &[Passage], floor: f32, f: &Furniture) -> bool {
    !f.kind.open_under()
        && passages.iter().any(|p| {
            matches!(p.kind, PassageKind::Doorway | PassageKind::InnerDoorGap | PassageKind::DoorGap | PassageKind::OpenDoor)
                && (p.bottom_z - floor).abs() < 0.3
                && [p.a, p.b, p.centre()].iter().any(|q| f.covers(*q))
        })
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
            let floors: Vec<f32> = it.levels.iter().map(|l| l.floor_z).collect();
            let passages = &it.passages;
            it.furniture.retain(|f| !blocks_door(passages, floors[f.level as usize], f));
            out.push(it);
        }
    }
    map.interiors = out;
}

fn year_built(map: &MapData, b: &Building) -> u16 {
    let c = centroid(&b.footprint);
    map.lots.iter().find(|l| inside(c, &l.outline)).map_or(0, |l| l.year_built)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Found {
    Slab,
    Crawl,
    Basement,
    Skids,
}

struct B<'a> {
    b: &'a Building,
    f: Frame2D,
    inner: Rect,
    it: Interior,
    g: usize,
    storeys: usize,
    todo: Vec<(usize, RoomKind, Rect)>,
    back_door: Option<Vec2>,
    garage_door: Option<Vec2>,
    stair_cut: Option<(f32, f32, f32)>,
}

fn make(map: &MapData, bi: usize, h: &Habits, r: &mut R) -> Option<Interior> {
    let b = &map.buildings[bi];
    if b.footprint.len() < 3 {
        return None;
    }
    let door = if b.kind == BuildingKind::Garage { crate::lots::garage_door_of(map, b).or_else(|| door_of(b, &map.roads)) } else { door_of(b, &map.roads) };
    let e = longest_edge_dir(&b.footprint);
    let (u, v) = match door {
        Some(d) => {
            let nearest = |to: Vec2| [e, e.perp(), -e, -e.perp()].into_iter().max_by(|a, b| a.dot(to).total_cmp(&b.dot(to))).expect("four axes");
            let v = nearest(-d.out);
            let u = Vec2::new(v.y, -v.x);
            (if u.dot(d.along) < 0.0 { -u } else { u }, v)
        }
        None => (e, e.perp()),
    };
    let f0 = Frame2D { origin: Vec2::ZERO, u, v };
    let (mut s0, mut s1, mut t0, mut t1) = (f32::INFINITY, f32::NEG_INFINITY, f32::INFINITY, f32::NEG_INFINITY);
    for q in &b.footprint {
        let lp = f0.to_local(*q);
        s0 = s0.min(lp.x);
        s1 = s1.max(lp.x);
        t0 = t0.min(lp.y);
        t1 = t1.max(lp.y);
    }
    let f = Frame2D { origin: f0.to_world(Vec2::new(s0, t0)), u, v };
    let (w, d) = (s1 - s0, t1 - t0);
    let inner = Rect { s0: OUTER_WALL_M, s1: w - OUTER_WALL_M, t0: OUTER_WALL_M, t1: d - OUTER_WALL_M };
    if inner.w() < 1.0 || inner.d() < 1.0 {
        return None;
    }
    let year = year_built(map, b);
    let fp_m2 = signed_area(&b.footprint).abs();
    let small = matches!(b.kind, BuildingKind::Shed | BuildingKind::Garage) || fp_m2 < 25.0;
    let home = matches!(b.kind, BuildingKind::House | BuildingKind::Terrace);
    let surr = crate::interior_model::surroundings(map, bi, f.origin, f.u, f.v, w, d);
    let is_us = map.country == "US" || map.region.starts_with("na");
    let est_storeys = (b.storey_count() as usize).max(1);
    let pred = crate::interior_model::predict(fp_m2 * est_storeys as f32, fp_m2, est_storeys, surr.lot_m2, year, map.lat_lon.0 as f32, map.lat_lon.1 as f32, is_us, b.kind);
    let p_base = if home && is_us { pred.map_or(h.basement, |p| p.p_basement) } else { h.basement };
    let found = if home && b.height < LOW_EAVE_M {
        Found::Slab
    } else if small {
        if b.kind == BuildingKind::Shed && r.chance(0.7) { Found::Skids } else { Found::Slab }
    } else if b.basement == Some(true) {
        Found::Basement
    } else if b.basement == Some(false) {
        if home && r.chance(h.crawl) { Found::Crawl } else { Found::Slab }
    } else if b.kind == BuildingKind::Apartments || !home {
        if r.chance(h.basement.max(0.3)) { Found::Basement } else { Found::Slab }
    } else {
        let p = r.0.unit_f32();
        if p < p_base { Found::Basement } else if p < p_base + h.crawl * (1.0 - p_base) { Found::Crawl } else { Found::Slab }
    };
    let roof = pitched_roof(b);
    let mut bld = B {
        b,
        f,
        inner,
        it: Interior { building: bi as u32, levels: Vec::new(), rooms: Vec::new(), walls: Vec::new(), passages: Vec::new(), furniture: Vec::new(), stashes: Vec::new(), windows: Vec::new() },
        g: 0,
        storeys: 0,
        todo: Vec::new(),
        back_door: None,
        garage_door: None,
        stair_cut: None,
    };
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
            if cats.len() >= 2 { bld.shop_units(&cats, r) } else { bld.shop(cats.first().copied().unwrap_or(fallback), bld.inner, true, r) }
        }
        _ if !map.stores_in(bi).is_empty() && !matches!(b.kind, BuildingKind::Apartments | BuildingKind::School) => {
            let cats: Vec<StoreCategory> = map.stores_in(bi).iter().map(|s| s.category).collect();
            bld.shop_units(&cats, r)
        }
        BuildingKind::Apartments => bld.apartments(r),
        BuildingKind::School | BuildingKind::Other => bld.hall_building(b.kind == BuildingKind::School, r),
        BuildingKind::House | BuildingKind::Terrace => {
            let attached = sim::map::front_of(map, bi).into_iter().find_map(|f| {
                let (g0, g1) = f.garage?;
                let p = f.at((g0 + g1) * 0.5, 0.0);
                let out = f.at((g0 + g1) * 0.5, 1.2);
                let hit = map.yard_objects.iter().any(|y| y.kind == sim::map::YardKind::Driveway && sim::map::point_in_polygon(out, &y.outline))
                    || crate::streets::on_carriage(map, out, 0.3);
                hit.then_some(p)
            });
            bld.house(door.map(|d| d.at), attached, year, pred, surr, r)
        }
    }
    bld.below_and_above(found, r);
    bld.windows_and_entries(map, door.map(|d| d.at), h, year, found, r);
    for (li, kind, rc) in std::mem::take(&mut bld.todo) {
        bld.furnish(li, kind, rc, r);
    }
    bld.hidden(h, year, found, r);
    Some(bld.it)
}

impl<'a> B<'a> {
    fn w(&self, s: f32, t: f32) -> Vec2 {
        self.f.to_world(Vec2::new(s, t))
    }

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
        let wedge = self.b.footprint.len() < 6 && signed_area(&self.b.footprint).abs() < WEDGE * self.inner.d() * self.inner.w();
        let want = if wedge || self.inner.d().min(self.inner.w()) < STAIR_ROOM_M { 1 } else { want };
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
        let outline = clip_convex(&sim::map::outset(&self.b.footprint, -OUTER_WALL_M), &rc.outline(self.f));
        if outline.len() >= 3 && signed_area(&outline).abs() >= if kind == RoomKind::Hall { 0.5 } else { 1.0 } {
            self.it.rooms.push(Room { level: li as u8, kind, outline });
        }
    }

    fn usable(&self, rc: Rect) -> f32 {
        let cells = |a: f32, b: f32| (0..((b - a) / 0.25) as usize).map(move |i| a + 0.125 + i as f32 * 0.25);
        cells(rc.s0, rc.s1).flat_map(|s| cells(rc.t0, rc.t1).map(move |t| (s, t))).filter(|(s, t)| self.inside_at(*s, *t, 0.0)).count() as f32 * 0.0625
    }

    fn inside_at(&self, s: f32, t: f32, inset: f32) -> bool {
        let p = self.w(s, t);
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
            let ok = self.inside_at(s, t, 0.0) && !self.stair_cut.is_some_and(|(lane, t0, t1)| (s - lane).abs() < STAIR_W * 0.5 + 0.1 && t > t0 && t < t1);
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
            self.it.walls.push(InnerWall { level: li as u8, a: self.w(p0.0, p0.1), b: self.w(p1.0, p1.1) });
            kept.push((k0 * len, k1 * len));
        }
        kept
    }

    fn door(&mut self, li: usize, a: (f32, f32), bq: (f32, f32), at: f32, open: bool, w: f32) {
        let len = (bq.0 - a.0).hypot(bq.1 - a.1).max(1e-3);
        let (ux, uy) = ((bq.0 - a.0) / len, (bq.1 - a.1) / len);
        let c = (a.0 + ux * at, a.1 + uy * at);
        let (nx, ny) = (-uy, ux);
        let p0 = self.w(c.0 - nx * 0.2, c.1 - ny * 0.2);
        let p1 = self.w(c.0 + nx * 0.2, c.1 + ny * 0.2);
        let floor = self.level(li).floor_z;
        let (kind, head, gw, gh) = if open {
            (PassageKind::Doorway, DOOR_H, w * 100.0, DOOR_H * 100.0)
        } else {
            (PassageKind::InnerDoorGap, DOOR_GAP_CM / 100.0, w * 100.0, DOOR_GAP_CM)
        };
        self.it.passages.push(Passage { kind, a: p0, b: p1, half_width_m: w * 0.5, bottom_z: floor, rise_m: 0.0, headroom_m: head, gap_w_cm: gw, gap_h_cm: gh });
    }

    fn wall_with_door(&mut self, li: usize, a: (f32, f32), bq: (f32, f32), open: bool, r: &mut R) {
        let runs = self.wall(li, a, bq);
        if let Some(&(x0, x1)) = runs.iter().max_by(|p, q| (p.1 - p.0).total_cmp(&(q.1 - q.0))) {
            if x1 - x0 >= DOOR_W + 0.3 {
                let at = r.range(x0 + DOOR_W * 0.5 + 0.15, x1 - DOOR_W * 0.5 - 0.15);
                self.door(li, a, bq, at, open, DOOR_W);
            }
        }
    }

    fn stair(&mut self, from: usize, to: usize, s: f32, t_lo: f32, t_hi: f32, up_inward: bool) {
        let (z0, z1) = (self.level(from).floor_z, self.level(to).floor_z);
        let (ta, tb) = if up_inward { (t_lo, t_hi) } else { (t_hi, t_lo) };
        let w = STAIR_W.min(HALL_W);
        self.it.passages.push(Passage {
            kind: PassageKind::Stair,
            a: self.w(s, ta),
            b: self.w(s, tb),
            half_width_m: w * 0.5,
            bottom_z: z0,
            rise_m: z1 - z0,
            headroom_m: 2.0,
            gap_w_cm: w * 100.0,
            gap_h_cm: 200.0,
        });
    }

    fn stairs(&mut self, hall: Rect, lanes: [(f32, Option<f32>); 2], basement: bool) -> (f32, f32, f32) {
        let head = STAIR_FROM.min(((hall.d() - 2.4) * 0.5).max(1.15));
        let ways = (0..self.storeys.saturating_sub(1)).map(|k| (self.storey(k), self.storey(k + 1), k % 2 == 0)).chain(self.below().filter(|_| basement).map(|bl| (bl, self.g, false)));
        let flights: Vec<(usize, usize, bool, f32)> = ways.map(|(a, b, up)| (a, b, up, self.level(b).floor_z - self.level(a).floor_z)).collect();
        let most = (flights.iter().map(|f| f.3).fold(0.0, f32::max) / STAIR_SLOPE).min(hall.d() - head - head.min(1.4)).max(1.5);
        let clear = |(s, mouth): (f32, Option<f32>), t: f32, run: f32| {
            mouth.is_none_or(|m| t + run + 0.1 <= m - CORRIDOR_W * 0.5 || t - 0.1 >= m + CORRIDOR_W * 0.5)
                && (0..=((run + 2.0 * STAIR_CLEAR) / 0.3) as usize).all(|i| [-0.5, 0.5].iter().all(|k| self.inside_at(s + STAIR_W * k, t - STAIR_CLEAR + i as f32 * 0.3, OUTER_WALL_M + 0.15)))
        };
        let runs = (0..=((most - 1.5) / 0.4) as usize).map(|i| most - i as f32 * 0.4);
        let starts = |run: f32| (0..).map(move |i| hall.t0 + head + i as f32 * 0.3).take_while(move |t| *t == hall.t0 + head || t + run + STAIR_CLEAR <= hall.t1);
        let beside = [(hall.s0 - STAIR_W * 0.5 - STAIR_ASIDE, None), (hall.s1 + STAIR_W * 0.5 + STAIR_ASIDE, None)];
        let tries = |lanes: [(f32, Option<f32>); 2]| runs.clone().flat_map(move |run| starts(run).flat_map(move |t| lanes.map(|lane| (lane, t, run)))).find(|(lane, t, run)| clear(*lane, *t, *run));
        let inn = self.inner;
        let anywhere = || runs.clone().flat_map(|run| (0..((inn.d() - run) / 0.4).max(0.0) as usize).rev().flat_map(move |i| (0..(inn.w() / 0.3) as usize).map(move |j| ((inn.s0 + 0.5 + j as f32 * 0.3, None), inn.t0 + 0.4 + i as f32 * 0.4, run)))).find(|(lane, t, run)| clear(*lane, *t, *run));
        let inside = tries(lanes);
        let ((lane, _), t_lo, room) = inside.or_else(|| tries(beside)).or_else(anywhere).unwrap_or((lanes[0], hall.t0 + head, most));
        let mut longest = 0.0f32;
        for f in flights {
            let run = (f.3 / STAIR_SLOPE).min(room).max(1.5);
            self.stair(f.0, f.1, lane, t_lo, t_lo + run, f.2);
            longest = longest.max(run);
        }
        self.stair_cut = inside.is_none().then_some((lane, t_lo - 0.1, t_lo + longest + 0.1));
        (lane, t_lo - 0.1, t_lo + longest + 0.1)
    }

    fn kept(&self, from: (f32, f32), to: (f32, f32)) -> Option<Seg> {
        let n = ((to.0 - from.0).hypot(to.1 - from.1) / 0.2).max(1.0) as usize;
        let at = |i: usize| (from.0 + (to.0 - from.0) * i as f32 / n as f32, from.1 + (to.1 - from.1) * i as f32 / n as f32);
        let inside = |i: &usize| self.inside_at(at(*i).0, at(*i).1, DUCT_CLEAR_M);
        let all: Vec<usize> = (0..=n).collect();
        let run = all.chunk_by(|a, b| inside(a) == inside(b)).filter(|c| inside(&c[0]) && c.len() > 1).max_by_key(|c| c.len())?;
        Some((at(run[0]), at(run[run.len() - 1])))
    }
}
