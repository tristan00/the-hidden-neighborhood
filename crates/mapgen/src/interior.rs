
use sim::core::rng::Rng;
use sim::map::{
    door_of, longest_edge_dir, pitched_roof, point_in_polygon as inside, roof_height, Building, BuildingKind, Furniture, FurnitureKind, InnerWall,
    Interior, Level, LevelKind, MapData, Passage, PassageKind, Room, RoomKind, Stash, StashKind, Vec2, Window, OUTER_WALL_M, ROOF_THICK_M,
    SLAB_M, STOREY_CLEAR_M, StoreCategory,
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

fn sleeping(d: f32, main: bool, bath: bool, ensuite: bool) -> Vec<Cell> {
    const WASH: &[RoomKind] = &[RoomKind::Bathroom, RoomKind::Storage];
    let bed = |share| part(share, &[RoomKind::Bedroom]);
    let mut cells = if d >= 11.5 { vec![bed(1.1), bed(1.0), bed(1.0)] } else if d >= 6.4 { vec![bed(1.1), bed(1.0)] } else { vec![bed(1.0)] };
    if bath {
        cells.insert(1, band(if d >= 4.4 { 2.0 } else { 1.4 }, WASH));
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

fn clip(subject: &[Vec2], window: &[Vec2]) -> Vec<Vec2> {
    let turn = signed_area(window).signum();
    let mut out = subject.to_vec();
    for i in 0..window.len() {
        let (a, b) = (window[i], window[(i + 1) % window.len()]);
        let side = |p: Vec2| ((b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x)) * turn;
        let ring = std::mem::take(&mut out);
        for k in 0..ring.len() {
            let (p, q) = (ring[k], ring[(k + 1) % ring.len()]);
            if side(p) >= 0.0 {
                out.push(p);
            }
            if (side(p) >= 0.0) != (side(q) >= 0.0) {
                let x = side(p) / (side(p) - side(q));
                out.push(Vec2::new(p.x + (q.x - p.x) * x, p.y + (q.y - p.y) * x));
            }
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
        (Bedroom, _) => Some(4),
        (Kitchen, Bathroom) => Some(5),
        _ => Some(2),
    }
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
            let doors: Vec<(f32, [Vec2; 3])> = it.passages.iter().filter(|p| matches!(p.kind, PassageKind::Doorway | PassageKind::InnerDoorGap | PassageKind::DoorGap | PassageKind::OpenDoor)).map(|p| (p.bottom_z, [p.a, p.b, p.centre()])).collect();
            let floors: Vec<f32> = it.levels.iter().map(|l| l.floor_z).collect();
            it.furniture.retain(|f| f.kind.open_under() || !doors.iter().any(|(z, at)| (floors[f.level as usize] - z).abs() < 0.3 && at.iter().any(|q| f.covers(*q))));
            out.push(it);
        }
    }
    map.interiors = out;
}

const FLAT_KITCHEN_W: f32 = 5.0;
const LOW_EAVE_M: f32 = 2.9;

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
            let nearest = |to: Vec2| [e, Vec2::new(-e.y, e.x), Vec2::new(-e.x, -e.y), Vec2::new(e.y, -e.x)].into_iter().max_by(|a, b| (a.x * to.x + a.y * to.y).total_cmp(&(b.x * to.x + b.y * to.y))).expect("four axes");
            let v = nearest(Vec2::new(-d.out.x, -d.out.y));
            let u = Vec2::new(v.y, -v.x);
            (if u.x * d.along.x + u.y * d.along.y < 0.0 { Vec2::new(-u.x, -u.y) } else { u }, v)
        }
        None => (e, Vec2::new(-e.y, e.x)),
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
    let fp_m2 = signed_area(&b.footprint).abs();
    let small = matches!(b.kind, BuildingKind::Shed | BuildingKind::Garage) || fp_m2 < 25.0;
    let home = matches!(b.kind, BuildingKind::House | BuildingKind::Terrace);
    let surr = crate::interior_model::surroundings(map, bi, f.o, f.u, f.v, w, d);
    let is_us = map.country == "US" || map.region.starts_with("na");
    let est_storeys = (b.storey_count() as usize).max(1);
    let pred = crate::interior_model::predict(
        fp_m2 * est_storeys as f32,
        fp_m2,
        est_storeys,
        surr.lot_m2,
        year,
        map.lat_lon.0 as f32,
        map.lat_lon.1 as f32,
        is_us,
        b.kind,
    );
    let p_base = if home && is_us { pred.map_or(h.basement, |p| p.p_basement) } else { h.basement };
    let found = if home && b.height < LOW_EAVE_M { Found::Slab } else if small {
        if b.kind == BuildingKind::Shed && r.chance(0.7) { Found::Skids } else { Found::Slab }
    } else if b.basement == Some(true) {
        Found::Basement
    } else if b.basement == Some(false) {
        if home && r.chance(h.crawl) { Found::Crawl } else { Found::Slab }
    } else if b.kind == BuildingKind::Apartments || !home {
        if r.chance(h.basement.max(0.3)) { Found::Basement } else { Found::Slab }
    } else {
        let p = r.0.unit_f32();
        if p < p_base {
            Found::Basement
        } else if p < p_base + h.crawl * (1.0 - p_base) {
            Found::Crawl
        } else {
            Found::Slab
        }
    };
    let roof = pitched_roof(b);
    let mut bld = B { b, f, inner, it: Interior { building: bi as u32, levels: Vec::new(), rooms: Vec::new(), walls: Vec::new(), passages: Vec::new(), furniture: Vec::new(), stashes: Vec::new(), windows: Vec::new() }, g: 0, storeys: 0, inner_full: inner, todo: Vec::new(), back_door: None, garage_door: None, stair_cut: None };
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
        BuildingKind::House | BuildingKind::Terrace => bld.house(door.map(|d| d.at), year, pred, surr, r),
    }
    bld.below_and_above(found, r);
    bld.windows_and_entries(map, door.map(|d| d.at), h, year, found, r);
    for (li, kind, rc) in std::mem::take(&mut bld.todo) {
        bld.furnish(li, kind, rc, r);
    }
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
        let outline = clip(&sim::map::outset(&self.b.footprint, -OUTER_WALL_M), &rc.outline(&self.f));
        if outline.len() >= 3 && signed_area(&outline).abs() >= 1.0 {
            self.it.rooms.push(Room { level: li as u8, kind, outline });
        }
    }

    fn usable(&self, rc: Rect) -> f32 {
        let cells = |a: f32, b: f32| (0..((b - a) / 0.25) as usize).map(move |i| a + 0.125 + i as f32 * 0.25);
        cells(rc.s0, rc.s1).flat_map(|s| cells(rc.t0, rc.t1).map(move |t| (s, t))).filter(|(s, t)| self.inside_at(*s, *t, 0.0)).count() as f32 * 0.0625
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
            self.it.walls.push(InnerWall { level: li as u8, a: self.f.w(p0.0, p0.1), b: self.f.w(p1.0, p1.1) });
            kept.push((k0 * len, k1 * len));
        }
        kept
    }

    fn door(&mut self, li: usize, a: (f32, f32), bq: (f32, f32), at: f32, open: bool, w: f32) {
        let len = (bq.0 - a.0).hypot(bq.1 - a.1).max(1e-3);
        let (ux, uy) = ((bq.0 - a.0) / len, (bq.1 - a.1) / len);
        let c = (a.0 + ux * at, a.1 + uy * at);
        let (nx, ny) = (-uy, ux);
        let p0 = self.f.w(c.0 - nx * 0.2, c.1 - ny * 0.2);
        let p1 = self.f.w(c.0 + nx * 0.2, c.1 + ny * 0.2);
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

    fn stairs(&mut self, hall: Rect, lanes: [(f32, Option<f32>); 2], basement: bool) -> (f32, f32, f32) {
        let head = STAIR_FROM.min(((hall.d() - 2.4) * 0.5).max(1.15));
        let ways = (0..self.storeys.saturating_sub(1)).map(|k| (self.storey(k), self.storey(k + 1), k % 2 == 0)).chain(self.below().filter(|_| basement).map(|bl| (bl, self.g, false)));
        let flights: Vec<(usize, usize, bool, f32)> = ways.map(|(a, b, up)| (a, b, up, self.level(b).floor_z - self.level(a).floor_z)).collect();
        let most = (flights.iter().map(|f| f.3).fold(0.0, f32::max) / STAIR_SLOPE).min(hall.d() - head - head.min(1.4)).max(1.5);
        let clear = |(s, mouth): (f32, Option<f32>), t: f32, run: f32| {
            mouth.is_none_or(|m| t + run + 0.1 <= m - CORRIDOR_W * 0.5 || t - 0.1 >= m + CORRIDOR_W * 0.5)
                && (0..=((run + 2.0 * STAIR_CLEAR) / 0.3) as usize).all(|i| [-0.5, 0.5].iter().all(|k| self.inside_at(s + STAIR_W * k, t - STAIR_CLEAR + i as f32 * 0.3, 0.1)))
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

    fn house(&mut self, door_at: Option<Vec2>, year: u16, pred: Option<crate::interior_model::Prediction>, surr: crate::interior_model::Surroundings, r: &mut R) {
        use crate::interior_model::Side;
        let inn = self.inner;
        let d = inn.d();
        let basement = self.below().is_some_and(|l| self.level(l).kind == LevelKind::Basement);
        let climbs = self.storeys > 1 || basement;
        let hall_w = (if !climbs { HALL_W + 0.1 } else if inn.w() >= 5.0 { 2.0 } else { STAIR_W + 0.75 }).min(inn.w());
        let door_s = door_at.map_or((inn.s0 + inn.s1) * 0.5, |p| self.f.local(p).0);
        let mut h0 = (door_s - hall_w * 0.5).clamp(inn.s0, inn.s1 - hall_w);
        if h0 - inn.s0 < MIN_ROOM_W {
            h0 = inn.s0;
        }
        if inn.s1 - h0 - hall_w < MIN_ROOM_W && inn.s1 - hall_w - inn.s0 >= h0 - inn.s0 {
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
        let explicit_attached = self.b.garage.is_some_and(|g| g.attached != Some(false));
        let drive_hits = surr.driveway_side.is_some() && !surr.has_detached_garage;
        let want_garage = self.b.kind == BuildingKind::House
            && inn.w() >= 7.5
            && inn.d() >= 6.0
            && !lone
            && (explicit_attached || drive_hits || (!surr.has_detached_garage && pred.is_some_and(|p| p.p_garage > 0.68 && r.chance(p.p_garage))));
        let tpl = crate::interior_model::pick_template(inn.w() / inn.d().max(1.0), bedrooms, want_garage, false, r.0.below(3) as usize);
        let open_rate = pred.map_or(0.35, |p| p.open_plan_rate);
        let open_plan = tpl.is_some_and(|t| t.open_plan) || year >= 1985 || r.chance(open_rate);
        let snug = self.storeys == 1 && sides.len() == 2 && self.usable(sides[1].0) < SNUG_M2;
        let garage_bay = if want_garage {
            let cars = self.b.garage.map_or(if inn.w() >= 11.0 { 2.0 } else { 1.0 }, |g| g.cars.clamp(1, 3) as f32);
            let want_left = match surr.driveway_side {
                Some(Side::Left) => true,
                Some(Side::Right) => false,
                _ => sides.iter().find(|(_, hr)| *hr).map_or(false, |(rc, _)| rc.w() >= 3.4),
            };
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
                            self.garage_door = Some(self.f.w((grc.s0 + grc.s1) * 0.5, grc.t0 - OUTER_WALL_M));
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
                let bath = if upper { bath_d == 0.0 && i + 1 == sides.len() } else { true };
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
                        (false, true) => self.column(far, *hall_right, &sleeping(d, false, true, false)),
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
                    sleeping(d, i == 0, bath, upper && roomy && side.w() >= 3.2)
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
            spots.retain(|sp| self.usable(sp.rc) >= 1.5 && sp.rc.w().min(sp.rc.d()) >= 0.9);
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
            let wanted = [(!upper, Living), (!upper, Kitchen), (upper || self.storeys == 1, Bedroom), (upper || self.storeys == 1, Bathroom)];
            for (_, want) in wanted.into_iter().filter(|w| w.0) { self.ensure(&mut spots, want); }
            for i in 0..spots.len() {
                spots[i].ensuite &= spots.iter().any(|o| o.kind == Bedroom && shared(&o.rc, &spots[i].rc).is_some());
            }
            let used = self.floor(li, &mut spots, open_plan, zone, r);
            if !upper {
                let rank = |k: RoomKind| [Utility, Kitchen, Hall, Dining, Living, Office, Storage, Bedroom].iter().position(|x| *x == k);
                let anchor_local = surr.backyard_anchor.map(|p| self.f.local(p));
                let mut pick_on = |side: Side| -> Option<Vec2> {
                    match side {
                        Side::Rear => spots
                            .iter()
                            .filter(|sp| inn.t1 - sp.rc.t1 < 0.08 && sp.rc.w() >= 1.1)
                            .filter_map(|sp| rank(sp.kind).map(|n| (n, sp.rc)))
                            .min_by_key(|(n, _)| *n)
                            .map(|(_, rc)| {
                                let s = anchor_local
                                    .map(|a| a.0.clamp(rc.s0 + 0.55, (rc.s1 - 0.55).max(rc.s0 + 0.56)))
                                    .unwrap_or_else(|| r.range(rc.s0 + 0.55, (rc.s1 - 0.55).max(rc.s0 + 0.56)));
                                self.f.w(s, inn.t1 + OUTER_WALL_M)
                            }),
                        Side::Left => spots
                            .iter()
                            .filter(|sp| sp.rc.s0 - inn.s0 < 0.08 && sp.rc.d() >= 1.1)
                            .filter_map(|sp| rank(sp.kind).map(|n| (n, sp.rc)))
                            .min_by_key(|(n, _)| *n)
                            .map(|(_, rc)| {
                                let t = anchor_local
                                    .map(|a| a.1.clamp(rc.t0 + 0.55, (rc.t1 - 0.55).max(rc.t0 + 0.56)))
                                    .unwrap_or_else(|| r.range(rc.t0 + 0.55, (rc.t1 - 0.55).max(rc.t0 + 0.56)));
                                self.f.w(inn.s0 - OUTER_WALL_M, t)
                            }),
                        Side::Right => spots
                            .iter()
                            .filter(|sp| inn.s1 - sp.rc.s1 < 0.08 && sp.rc.d() >= 1.1)
                            .filter_map(|sp| rank(sp.kind).map(|n| (n, sp.rc)))
                            .min_by_key(|(n, _)| *n)
                            .map(|(_, rc)| {
                                let t = anchor_local
                                    .map(|a| a.1.clamp(rc.t0 + 0.55, (rc.t1 - 0.55).max(rc.t0 + 0.56)))
                                    .unwrap_or_else(|| r.range(rc.t0 + 0.55, (rc.t1 - 0.55).max(rc.t0 + 0.56)));
                                self.f.w(inn.s1 + OUTER_WALL_M, t)
                            }),
                        Side::Front => None,
                    }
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
        let Some(i) = (0..spots.len()).filter(|&i| spots[i].kind != Hall).max_by(|&a, &b| self.usable(spots[a].rc).total_cmp(&self.usable(spots[b].rc))) else { return };
        let rc = spots[i].rc;
        let (a, b) = if rc.w() > rc.d() { let s = (rc.s0 + rc.s1) * 0.5; (Rect { s1: s, ..rc }, Rect { s0: s, ..rc }) } else { let t = (rc.t0 + rc.t1) * 0.5; (Rect { t1: t, ..rc }, Rect { t0: t, ..rc }) };
        let (a, b) = if self.usable(a) >= self.usable(b) { (a, b) } else { (b, a) };
        if self.usable(b) < least || !wide(&a) || !wide(&b) { return }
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
            let Some((pi, from, to, at, w)) = [DOOR_W, NARROW_DOOR_W].into_iter().find_map(|w| ways.iter().find_map(|(_, pi, from, to)| self.door_spot(pairs[*pi].2, zone, w, r).map(|at| (*pi, *from, *to, at, w)))) else { break };
            reached[to] = true;
            match (spots[from].kind, spots[to].kind) {
                (Bedroom, Bedroom) => spots[from].kind = Office,
                (Kitchen, Bathroom) if spots.iter().filter(|sp| sp.kind == Bathroom).count() > 1 => spots[to].kind = Utility,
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
        let used: Vec<bool> = (0..spots.len()).map(|i| reached[i] || spots[i].kind != Storage).collect();
        for sp in spots.iter().zip(&used).filter(|(_, u)| **u).map(|(sp, _)| sp) {
            self.room(li, sp.kind, sp.rc);
        }
        used
    }

    fn furnish(&mut self, li: usize, kind: RoomKind, rc: Rect, r: &mut R) {
        use FurnitureKind as F;
        let floor = self.level(li).floor_z;
        let room = clip(&sim::map::outset(&self.b.footprint, -OUTER_WALL_M), &rc.outline(&self.f));
        let turn = signed_area(&room).signum();
        let walls: Vec<(Vec2, Vec2, Vec2, f32)> = (0..room.len())
            .map(|i| (room[i], room[(i + 1) % room.len()]))
            .filter(|(a, b)| dist(*a, *b) >= 0.8)
            .map(|(a, b)| {
                let u = Vec2::new((b.x - a.x) / dist(a, b), (b.y - a.y) / dist(a, b));
                (a, u, Vec2::new(-u.y * turn, u.x * turn), dist(a, b))
            })
            .collect();
        if walls.is_empty() {
            return;
        }
        let n = walls.len();
        let piece = |kind: F, wi: usize, mid: f32, len: f32, depth: f32, off: f32| {
            let (o, along, into, _) = walls[wi % n];
            let reach = depth * 0.5 + 0.02 + off;
            Furniture { kind, level: li as u8, centre: Vec2::new(o.x + along.x * mid + into.x * reach, o.y + along.y * mid + into.y * reach), along, half: Vec2::new(len * 0.5, depth * 0.5) }
        };
        let fits = |p: &Furniture, placed: &[Furniture]| p.corners().iter().all(|q| inside(Vec2::new(q.x + (p.centre.x - q.x) * 0.06, q.y + (p.centre.y - q.y) * 0.06), &room)) && self.fits(p, placed);
        let mut placed: Vec<Furniture> = Vec::new();
        let mut by_length: Vec<usize> = (0..n).collect();
        by_length.sort_by(|a, b| walls[*b].3.total_cmp(&walls[*a].3));
        let long = by_length[0];
        let start = r.0.below(n as u32) as usize;
        let area = signed_area(&room).abs();
        let bed_w = if rc.w().min(rc.d()) > 2.9 { 1.5 } else { 0.95 };
        let anchor: Option<(F, f32, f32)> = match kind {
            RoomKind::Living => Some((F::Sofa, 2.0, 0.9)),
            RoomKind::Bedroom => Some((F::Bed, bed_w, 2.0)),
            _ => None,
        };
        if let Some((k, len, depth)) = anchor {
            let spot = by_length.iter().flat_map(|wi| [0.5, 0.35, 0.65].map(|x| (*wi, walls[*wi].3 * x))).find(|(wi, mid)| fits(&piece(k, *wi, *mid, len, depth, 0.0), &placed));
            if let Some((wi, mid)) = spot {
                let seat = piece(k, wi, mid, len, depth, 0.0);
                placed.push(seat);
                let across = (0..n)
                    .filter(|j| walls[*j].2.x * walls[wi].2.x + walls[*j].2.y * walls[wi].2.y < -0.9)
                    .map(|j| (j, (seat.centre.x - walls[j].0.x) * walls[j].1.x + (seat.centre.y - walls[j].0.y) * walls[j].1.y))
                    .find(|(j, m)| *m > 0.85 && *m < walls[*j].3 - 0.85);
                let extras = match k {
                    F::Sofa => std::iter::once(piece(F::CoffeeTable, wi, mid, 1.0, 0.55, 1.35)).chain(across.map(|(j, m)| piece(F::TvUnit, j, m, 1.4, 0.45, 0.0))).collect(),
                    _ => vec![piece(F::Nightstand, wi, mid - len * 0.5 - 0.3, 0.45, 0.4, 0.0), piece(F::Nightstand, wi, mid + len * 0.5 + 0.3, 0.45, 0.4, 0.0)],
                };
                for e in extras {
                    if fits(&e, &placed) {
                        placed.push(e);
                    }
                }
            }
        }
        let run = (walls[long].3 - 3.4).clamp(0.8, 2.4);
        let items: Vec<(F, f32, f32)> = match kind {
            RoomKind::Kitchen => vec![(F::Fridge, 0.7, 0.7), (F::Fridge, 0.6, 0.6), (F::Stove, 0.6, 0.6), (F::Sink, 0.9, 0.6), (F::Sink, 0.6, 0.6), (F::Counter, 0.8, 0.6), (F::Counter, run, 0.6), (F::Pantry, 0.6, 0.6), (F::KitchenBin, 0.4, 0.4)],
            RoomKind::Living => vec![(F::Sofa, 2.0, 0.9), (F::Sofa, 1.5, 0.85), (F::Sofa, 1.2, 0.8), (F::TvUnit, 1.4, 0.45), (F::Armchair, 0.9, 0.9), (F::Bookcase, 0.9, 0.35)],
            RoomKind::Dining => vec![(F::Dresser, 1.4, 0.45)],
            RoomKind::Bedroom => vec![(F::Bed, bed_w, 2.0), (F::Bed, 0.95, 2.0), (F::Bed, 2.0, 0.95), (F::Bed, 1.9, 0.9), (F::Wardrobe, 1.2, 0.6), (F::Dresser, 0.9, 0.45)].into_iter().chain(r.chance(0.3).then_some((F::Desk, 1.2, 0.6))).collect(),
            RoomKind::Bathroom => vec![(F::Toilet, 0.45, 0.7), (F::Basin, 0.6, 0.45)].into_iter().chain(if area >= 4.4 { vec![(F::Bath, 1.7, 0.75), (F::Shower, 0.9, 0.9)] } else if area >= 3.4 { vec![(F::Shower, 0.9, 0.9)] } else { Vec::new() }).collect(),
            RoomKind::Office => vec![(F::Desk, 1.4, 0.7), (F::Bookcase, 0.9, 0.35), (F::Bookcase, 0.9, 0.35)],
            RoomKind::Utility => vec![(F::Washer, 0.6, 0.6), (F::Sink, 0.6, 0.6), (F::Washer, 0.6, 0.6), (F::Shelving, 1.2, 0.45)],
            RoomKind::Basement => vec![(F::Furnace, 0.8, 0.8), (F::WaterHeater, 0.6, 0.6), (F::Washer, 0.6, 0.6), (F::Shelving, 1.8, 0.45), (F::Boxes, 1.2, 0.8)],
            RoomKind::Attic => vec![(F::Boxes, 1.2, 0.8)],
            RoomKind::GarageBay => vec![(F::Shelving, 1.8, 0.45), (F::Workbench, 1.6, 0.6), (F::Boxes, 1.0, 0.8)],
            RoomKind::Storage => vec![(F::Shelving, 1.2, 0.45), (F::Boxes, 0.9, 0.7)],
            RoomKind::Public | RoomKind::Back | RoomKind::Hall | RoomKind::Crawlspace => Vec::new(),
        };
        for (k, len, depth) in items {
            if matches!(k, F::TvUnit | F::Sofa | F::Bed | F::Sink | F::Fridge) && placed.iter().any(|p| p.kind == k) || k == F::Shower && placed.iter().any(|p| p.kind == F::Bath) {
                continue;
            }
            let walls = &walls;
            let along = |off: f32| (0..n).map(|i| (start + i) % n).flat_map(move |wi| (0..((walls[wi].3 - len - 0.1) / 0.1).max(-1.0) as i32 + 1).map(move |i| (wi, 0.05 + len * 0.5 + i as f32 * 0.1, off)));
            let spot = [0.0, 0.15, 0.3].into_iter().flat_map(along).find(|(wi, mid, off)| fits(&piece(k, *wi, *mid, len, depth, *off), &placed));
            if let Some((wi, mid, off)) = spot {
                placed.push(piece(k, wi, mid, len, depth, off));
                if k == F::Desk {
                    let chair = piece(F::Chair, wi, mid, 0.44, 0.44, depth + 0.1 + off);
                    if fits(&chair, &placed) {
                        placed.push(chair);
                    }
                }
            }
        }
        let table = match kind {
            RoomKind::Dining if rc.w().min(rc.d()) > 2.6 && area >= 7.0 => Some((0.8, 0.45, &[(0.0, -0.75), (0.0, 0.75), (-1.15, 0.0), (1.15, 0.0), (-0.45, -0.75), (0.45, 0.75)][..])),
            RoomKind::Kitchen if rc.w().min(rc.d()) > 3.2 && area >= 11.0 => Some((0.6, 0.4, &[(0.0, -0.7), (0.0, 0.7), (-0.95, 0.0), (0.95, 0.0)][..])),
            _ => None,
        };
        if let Some((hs, ht, seats)) = table {
            let (c, (_, us, ut, _)) = (centroid(&room), walls[long]);
            let free = |kind: F, a: f32, b: f32, half: Vec2| Furniture { kind, level: li as u8, centre: Vec2::new(c.x + us.x * a + ut.x * b, c.y + us.y * a + ut.y * b), along: us, half };
            let top = free(F::Table, 0.0, 0.0, Vec2::new(hs, ht));
            if fits(&top, &placed) {
                placed.push(top);
                for (a, b) in seats {
                    let chair = free(F::Chair, *a, *b, Vec2::new(0.22, 0.22));
                    if fits(&chair, &placed) {
                        placed.push(chair);
                    }
                }
            }
        }
        for p in &placed {
            let top = floor + p.kind.top_m();
            let st = match p.kind {
                F::Pantry => Some((StashKind::Pantry, floor + 0.05)),
                F::Fridge => Some((StashKind::Fridge, floor + 0.05)),
                F::KitchenBin => Some((StashKind::KitchenBin, top)),
                F::Counter if kind == RoomKind::Kitchen => Some((StashKind::Worktop, top)),
                F::Table if kind == RoomKind::Kitchen && r.chance(0.5) => Some((StashKind::Worktop, top)),
                F::Shelving if matches!(kind, RoomKind::GarageBay | RoomKind::Basement) && r.chance(0.35) => Some((StashKind::StoredFeed, floor + 0.05)),
                _ => None,
            };
            if let Some((k, z)) = st {
                if !self.it.stashes.iter().any(|s| s.kind == k && s.level as usize == li && dist(s.pos, p.centre) < 0.5) {
                    self.it.stashes.push(Stash { kind: k, level: li as u8, pos: p.centre, z });
                }
            }
        }
        if kind == RoomKind::Kitchen && r.chance(0.35) {
            let pos = piece(F::KitchenBin, long, r.range(0.3, walls[long].3 - 0.3), 0.3, 0.3, 0.1).centre;
            if inside(pos, &room) && !placed.iter().any(|p| p.covers(pos)) {
                self.it.stashes.push(Stash { kind: StashKind::PetFood, level: li as u8, pos, z: floor });
            }
        }
        self.it.furniture.extend(placed);
    }

    fn fits(&self, piece: &Furniture, placed: &[Furniture]) -> bool {
        let reach = Furniture { half: Vec2::new(piece.half.x, piece.half.y + 0.5), ..*piece };
        let hides = piece.kind.top_m() >= 1.4 && self.it.windows.iter().any(|w| w.level == piece.level && [w.a, w.b].iter().any(|q| reach.covers(*q)));
        !hides
            && piece.corners().iter().all(|q| inside(*q, &self.b.footprint) && sim::map::dist_to_boundary(&self.b.footprint, *q) >= OUTER_WALL_M - 0.01)
            && !self.blocks_way(piece)
            && !self.it.furniture.iter().chain(placed).any(|p| overlaps(p, piece))
    }

    fn blocks_way(&self, piece: &Furniture) -> bool {
        let floor = self.level(piece.level as usize).floor_z;
        self.it.passages.iter().any(|ps| {
            let near_level = (ps.bottom_z - floor).abs() < 0.3 || (ps.kind == PassageKind::Stair && (ps.floor_at(1.0) - floor).abs() < 0.3);
            if !near_level {
                return false;
            }
            let grow = if matches!(ps.kind, PassageKind::Doorway | PassageKind::InnerDoorGap | PassageKind::DoorGap | PassageKind::OpenDoor | PassageKind::CatFlap) { 0.75 } else { 0.25 };
            let (c, len) = (ps.centre(), ps.length().max(1e-6));
            let u = Vec2::new((ps.b.x - ps.a.x) / len, (ps.b.y - ps.a.y) / len);
            let reach = len * 0.5 + grow;
            let zone = Furniture { centre: c, along: u, half: Vec2::new(reach, ps.half_width_m + grow.min(0.25)), ..*piece };
            overlaps(&zone, piece) || (-4..=4).any(|i| piece.covers(Vec2::new(c.x + u.x * reach * i as f32 * 0.25, c.y + u.y * reach * i as f32 * 0.25)))
        })
    }

    fn kept(&self, from: (f32, f32), to: (f32, f32)) -> Option<Seg> {
        let n = ((to.0 - from.0).hypot(to.1 - from.1) / 0.2).max(1.0) as usize;
        let at = |i: usize| (from.0 + (to.0 - from.0) * i as f32 / n as f32, from.1 + (to.1 - from.1) * i as f32 / n as f32);
        let inside = |i: &usize| self.inside_at(at(*i).0, at(*i).1, DUCT_CLEAR_M);
        let all: Vec<usize> = (0..=n).collect();
        let run = all.chunk_by(|a, b| inside(a) == inside(b)).filter(|c| inside(&c[0]) && c.len() > 1).max_by_key(|c| c.len())?;
        Some((at(run[0]), at(run[run.len() - 1])))
    }

    fn garage(&mut self, r: &mut R) {
        let li = self.g;
        let inn = self.inner;
        self.room(li, RoomKind::GarageBay, inn);
        if inn.w() > 2.6 && inn.d() > 4.8 && r.chance(0.5) {
            let along = if inn.d() > inn.w() { self.f.v } else { self.f.u };
            let (hs, ht) = (2.3, 0.9);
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
            self.door(li, (inn.s0, split), (inn.s1, split), mid - inn.s0, true, DOOR_W);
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
            if inside(bq, &self.b.footprint) && !inside(a, &self.b.footprint) {
                self.it.passages.push(Passage { kind: PassageKind::DoorGap, a, b: bq, half_width_m: 0.6, bottom_z: floor, rise_m: 0.0, headroom_m: 0.015, gap_w_cm: 120.0, gap_h_cm: 1.5 });
            }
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
        self.stairs_simple(hall, Rect { t0: inn.t0, ..hall });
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

    fn stairs_simple(&mut self, hall: Rect, landing: Rect) {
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

    fn apartments(&mut self, r: &mut R) {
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

    fn hall_building(&mut self, school: bool, r: &mut R) {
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
        let back = self.back_door.map(|p| self.edge_of(p)).or_else(|| self.edge_facing(self.f.v).map(|(e, len)| (e, len * r.range(0.25, 0.75))));
        let doors: Vec<(usize, f32)> = door_at.map(|p| self.edge_of(p)).into_iter().chain(back).collect();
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
                let mut cuts: Vec<f32> = doors.iter().filter(|(de, _)| k == 0 && *de == e).map(|(_, s)| *s).collect();
                cuts.sort_by(f32::total_cmp);
                let spans: Vec<(f32, f32)> = std::iter::once(0.35 - 0.75).chain(cuts.iter().copied()).zip(cuts.iter().copied().chain(std::iter::once(len - 0.35 + 0.75))).map(|(a, b)| (a + 0.75, b - 0.75)).collect();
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
        if let Some((e, s)) = back {
            if !matches!(self.b.kind, BuildingKind::Shed) {
                self.through_wall(PassageKind::DoorGap, e, s, 0.85, gfloor, r.range(0.8, 3.0) / 100.0, gfloor);
            }
            if home && r.chance(h.cat_flap) {
                self.through_wall(PassageKind::CatFlap, e, s, 0.18, gfloor + 0.1, 0.19, gfloor);
            }
        }
        if let Some(gp) = self.garage_door {
            let (e, s) = self.edge_of(gp);
            let gap = if r.chance(0.2) { r.range(4.0, 9.0) } else { r.range(1.0, 3.5) };
            self.through_wall(PassageKind::GarageDoorGap, e, s, 2.6, gfloor, gap / 100.0, gfloor);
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
                let far = o[3 % o.len()];
                let c = Vec2::new(o[2].x + (o[1].x - o[2].x) * 0.15 + (far.x - o[2].x) * 0.08, o[2].y + (o[1].y - o[2].y) * 0.15 + (far.y - o[2].y) * 0.08);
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
        let inn = self.inner;
        let tmid = (inn.t0 + inn.t1) * 0.5;
        if let Some(((s0, _), (s1, _))) = (home && r.chance(h.ducts)).then(|| self.kept((inn.s0 + 0.4, tmid), (inn.s1 - 0.4, tmid))).flatten() {
            let (zb, zt, rooms_level, up) = match (found, attic) {
                (Found::Basement | Found::Crawl, _) => (self.level(0).ceiling_z, gfloor - 0.02, g, true),
                (_, Some(a)) => (self.level(a).floor_z, self.level(a).floor_z + 0.3, self.top_storey(), false),
                _ => (top_ceiling, top_ceiling + SLAB_M - 0.02, self.top_storey(), false),
            };
            let (a, bq) = (self.f.w(s0, tmid), self.f.w(s1, tmid));
            let (dw, dh) = (r.range(0.2, 0.3), (zt - zb).clamp(0.12, 0.25));
            self.it.passages.push(Passage { kind: PassageKind::Duct, a, b: bq, half_width_m: dw * 0.5, bottom_z: zb, rise_m: 0.0, headroom_m: dh, gap_w_cm: dw * 100.0, gap_h_cm: dh * 100.0 });
            let rooms: Vec<Vec<Vec2>> = self.it.rooms.iter().filter(|rm| rm.level as usize == rooms_level && rm.kind != RoomKind::Hall).map(|rm| rm.outline.clone()).collect();
            let fz = self.level(rooms_level).floor_z;
            let cz = self.level(rooms_level).ceiling_z;
            for o in rooms {
                let c = centroid(&o);
                let (sc, tc) = self.f.local(c);
                let from = (sc.clamp(s0, s1), tmid);
                let p_trunk = self.f.w(from.0, from.1);
                let reg = c;
                if self.kept(from, (sc, tc)).is_none_or(|(start, end)| (start.0 - from.0).hypot(start.1 - from.1) + (end.0 - sc).hypot(end.1 - tc) > 0.3) {
                    continue;
                }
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
                let a = self.f.w(s0, tmid - 0.12);
                let bq = self.f.w(s0, tmid + 0.12);
                let open = r.chance(0.4);
                let (gw, gh) = if open { (30.0, 20.0) } else { (1.2, 30.0) };
                self.it.passages.push(Passage { kind: PassageKind::Register, a, b: bq, half_width_m: 0.12, bottom_z: self.level(0).floor_z, rise_m: 0.0, headroom_m: zt - self.level(0).floor_z, gap_w_cm: gw, gap_h_cm: gh });
            }
        }
        let joist = inn.s0 + inn.w() * if found == Found::Crawl { r.range(0.2, 0.8) } else { 0.5 };
        if let Some((a, bq)) = (found == Found::Crawl).then(|| self.kept((joist, inn.t0 + 0.2), (joist, inn.t1 - 0.2))).flatten() {
            let l0 = self.level(0);
            let (a, bq) = (self.f.w(a.0, a.1), self.f.w(bq.0, bq.1));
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
        RoomKind::Hall => return true,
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
