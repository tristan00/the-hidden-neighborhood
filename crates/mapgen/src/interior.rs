mod buildings;
mod envelope;
mod furnish;
mod layout;

use area::geom::{clip_convex, Frame2D};
use sim::core::rng::Rng;
use sim::map::{
    centroid, door_of, longest_edge_dir, pitched_roof, point_in_polygon as inside, roof_height, signed_area, Building, BuildingKind, Furniture,
    FurnitureKind, InnerWall, Interior, Level, LevelKind, MapData, Passage, PassageKind, Room, RoomKind, Stash, StashKind, StoreCategory, Vec2,
    Window, OUTER_WALL_M, ROOF_THICK_M, SLAB_M,
};
use std::collections::VecDeque;

const SALT: u64 = 0x1A7E_4105_0000_0011;
const HALL_W: f32 = 1.2;
const WEDGE: f32 = 0.75;
const STAIR_ROOM_M: f32 = 2.2;
const STAIR_W: f32 = 0.9;
const STAIR_SLOPE: f32 = 0.72;
const DOOR_W: f32 = 0.84;
const NARROW_DOOR_W: f32 = 0.66;
const DOOR_H: f32 = 2.0;
const DOOR_GAP_CM: f32 = 1.5;
const MIN_ROOM_W: f32 = 2.2;
const DOOR_REACH: f32 = 0.4;
const DUCT_CLEAR_M: f32 = OUTER_WALL_M + 0.3;
const MIN_FITTED_W: f32 = 1.3;
const LOW_EAVE_M: f32 = 2.9;

type Seg = ((f32, f32), (f32, f32));

struct Spot {
    kind: RoomKind,
    rc: Rect,
    ensuite: bool,
}

#[derive(Clone, Copy, Debug)]
struct GarageOpening {
    mid: Vec2,
    width: f32,
    out: Vec2,
    observed: bool,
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
    fn is_habitable_shape(&self) -> bool {
        let (s, l) = (self.w().min(self.d()), self.w().max(self.d()));
        s >= 2.1 && l <= s * 3.1
    }
    fn is_habitable(&self) -> bool {
        self.is_habitable_shape() && self.area() >= 5.2
    }
    fn centre(&self) -> (f32, f32) {
        ((self.s0 + self.s1) * 0.5, (self.t0 + self.t1) * 0.5)
    }
    fn contains_pt(&self, s: f32, t: f32) -> bool {
        s >= self.s0 - 1e-3 && s <= self.s1 + 1e-3 && t >= self.t0 - 1e-3 && t <= self.t1 + 1e-3
    }
    fn intersect(&self, o: &Rect) -> Option<Rect> {
        let r = Rect { s0: self.s0.max(o.s0), s1: self.s1.min(o.s1), t0: self.t0.max(o.t0), t1: self.t1.min(o.t1) };
        (r.s1 > r.s0 + 1e-4 && r.t1 > r.t0 + 1e-4).then_some(r)
    }
    fn shared(&self, o: &Rect) -> Option<Seg> {
        let (s0, s1, t0, t1) = (self.s0.max(o.s0), self.s1.min(o.s1), self.t0.max(o.t0), self.t1.min(o.t1));
        if (t0 - t1).abs() < 0.03 && s1 - s0 > 0.35 {
            Some(((s0, t0), (s1, t0)))
        } else if (s0 - s1).abs() < 0.03 && t1 - t0 > 0.35 {
            Some(((s0, t0), (s0, t1)))
        } else {
            None
        }
    }
    fn outline(&self, f: Frame2D) -> Vec<Vec2> {
        [(self.s0, self.t0), (self.s1, self.t0), (self.s1, self.t1), (self.s0, self.t1)]
            .into_iter()
            .map(|(s, t)| f.to_world(Vec2::new(s, t)))
            .collect()
    }
}

#[derive(Clone)]
struct FloorMask {
    origin_s: f32,
    origin_t: f32,
    dx: f32,
    dy: f32,
    nx: usize,
    ny: usize,
    cells: Vec<bool>,
}

impl FloorMask {
    fn cell_rect(&self, x0: usize, x1: usize, y0: usize, y1: usize) -> Rect {
        Rect {
            s0: self.origin_s + x0 as f32 * self.dx,
            s1: self.origin_s + x1 as f32 * self.dx,
            t0: self.origin_t + y0 as f32 * self.dy,
            t1: self.origin_t + y1 as f32 * self.dy,
        }
    }

    fn cell_centre(&self, x: usize, y: usize) -> (f32, f32) {
        (self.origin_s + (x as f32 + 0.5) * self.dx, self.origin_t + (y as f32 + 0.5) * self.dy)
    }

    fn area(&self) -> f32 {
        self.cells.iter().filter(|&&c| c).count() as f32 * self.dx * self.dy
    }

    fn snap_rect(&self, rc: Rect) -> Rect {
        let clamp_x = |s: f32| (((s - self.origin_s) / self.dx).round() as isize).clamp(0, self.nx as isize) as usize;
        let clamp_y = |t: f32| (((t - self.origin_t) / self.dy).round() as isize).clamp(0, self.ny as isize) as usize;
        let (x0, x1) = (clamp_x(rc.s0), clamp_x(rc.s1));
        let (y0, y1) = (clamp_y(rc.t0), clamp_y(rc.t1));
        self.cell_rect(x0.min(x1), x1.max(x0), y0.min(y1), y1.max(y0))
    }

    fn clear_rect(&mut self, rc: Rect) {
        for y in 0..self.ny {
            for x in 0..self.nx {
                let (s, t) = self.cell_centre(x, y);
                if s >= rc.s0 && s <= rc.s1 && t >= rc.t0 && t <= rc.t1 {
                    self.cells[y * self.nx + x] = false;
                }
            }
        }
    }

    fn rect_valid_frac(&self, rc: Rect) -> f32 {
        let (mut tot, mut ok) = (0usize, 0usize);
        for y in 0..self.ny {
            for x in 0..self.nx {
                let (s, t) = self.cell_centre(x, y);
                if s >= rc.s0 && s <= rc.s1 && t >= rc.t0 && t <= rc.t1 {
                    tot += 1;
                    ok += self.cells[y * self.nx + x] as usize;
                }
            }
        }
        if tot == 0 { 0.0 } else { ok as f32 / tot as f32 }
    }

    fn intersect(&self, other: &FloorMask) -> FloorMask {
        let cells = self.cells.iter().zip(&other.cells).map(|(&a, &b)| a && b).collect();
        FloorMask { cells, ..*self }
    }

    fn connected_from(&self, seed: (f32, f32)) -> Vec<bool> {
        let mut seen = vec![false; self.nx * self.ny];
        let start = (0..self.ny)
            .flat_map(|y| (0..self.nx).map(move |x| (x, y)))
            .filter(|&(x, y)| self.cells[y * self.nx + x])
            .min_by(|&(x0, y0), &(x1, y1)| {
                let (s0, t0) = self.cell_centre(x0, y0);
                let (s1, t1) = self.cell_centre(x1, y1);
                ((s0 - seed.0).hypot(t0 - seed.1)).total_cmp(&((s1 - seed.0).hypot(t1 - seed.1)))
            });
        let Some((sx, sy)) = start else { return seen };
        let mut q = VecDeque::new();
        seen[sy * self.nx + sx] = true;
        q.push_back((sx, sy));
        while let Some((x, y)) = q.pop_front() {
            for (dx, dy) in [(1isize, 0isize), (-1, 0), (0, 1), (0, -1)] {
                let (nx, ny) = (x as isize + dx, y as isize + dy);
                if nx < 0 || ny < 0 || nx >= self.nx as isize || ny >= self.ny as isize {
                    continue;
                }
                let (ux, uy) = (nx as usize, ny as usize);
                let i = uy * self.nx + ux;
                if self.cells[i] && !seen[i] {
                    seen[i] = true;
                    q.push_back((ux, uy));
                }
            }
        }
        seen
    }

    fn largest_rect(&self) -> Option<Rect> {
        let mut h = vec![0usize; self.nx];
        let mut best = (0.0f32, 0usize, 0usize, 0usize, 0usize);
        for y in 0..self.ny {
            for x in 0..self.nx {
                h[x] = if self.cells[y * self.nx + x] { h[x] + 1 } else { 0 };
            }
            let mut stack: Vec<(usize, usize)> = Vec::new();
            for x in 0..=self.nx {
                let cur = if x < self.nx { h[x] } else { 0 };
                let mut start = x;
                while let Some(&(sx, sh)) = stack.last() {
                    if sh < cur { break; }
                    stack.pop();
                    let ar = (x - sx) as f32 * self.dx * sh as f32 * self.dy;
                    if ar > best.0 {
                        best = (ar, sx, x, y + 1 - sh, y + 1);
                    }
                    start = sx;
                }
                if cur > 0 {
                    stack.push((start, cur));
                }
            }
        }
        (best.0 > 0.0).then(|| self.cell_rect(best.1, best.2, best.3, best.4))
    }

    fn decompose(&self, min_area: f32, min_dim: f32) -> Vec<Rect> {
        let mut rem = self.clone();
        let mut out = Vec::new();
        while let Some(rc) = rem.largest_rect() {
            if rc.area() < min_area || rc.w().min(rc.d()) < min_dim {
                break;
            }
            rem.clear_rect(rc);
            out.push(rc);
        }
        self.absorb_voids(&mut out);
        out
    }

    fn absorb_voids(&self, rects: &mut [Rect]) {
        let mut claimed = vec![false; self.nx * self.ny];
        let to_grid = |rc: Rect| {
            let x0 = (((rc.s0 - self.origin_s) / self.dx).round() as isize).clamp(0, self.nx as isize) as usize;
            let x1 = (((rc.s1 - self.origin_s) / self.dx).round() as isize).clamp(0, self.nx as isize) as usize;
            let y0 = (((rc.t0 - self.origin_t) / self.dy).round() as isize).clamp(0, self.ny as isize) as usize;
            let y1 = (((rc.t1 - self.origin_t) / self.dy).round() as isize).clamp(0, self.ny as isize) as usize;
            (x0, x1, y0, y1)
        };
        for &rc in rects.iter() {
            let (x0, x1, y0, y1) = to_grid(rc);
            for y in y0..y1 {
                for x in x0..x1 {
                    claimed[y * self.nx + x] = true;
                }
            }
        }
        loop {
            let mut grew = false;
            for rc in rects.iter_mut() {
                let (mut x0, mut x1, mut y0, mut y1) = to_grid(*rc);
                if x0 > 0 && (y0..y1).all(|y| { let i = y * self.nx + (x0 - 1); self.cells[i] && !claimed[i] }) {
                    x0 -= 1;
                    for y in y0..y1 { claimed[y * self.nx + x0] = true; }
                    grew = true;
                }
                if x1 < self.nx && (y0..y1).all(|y| { let i = y * self.nx + x1; self.cells[i] && !claimed[i] }) {
                    for y in y0..y1 { claimed[y * self.nx + x1] = true; }
                    x1 += 1;
                    grew = true;
                }
                if y0 > 0 && (x0..x1).all(|x| { let i = (y0 - 1) * self.nx + x; self.cells[i] && !claimed[i] }) {
                    y0 -= 1;
                    for x in x0..x1 { claimed[y0 * self.nx + x] = true; }
                    grew = true;
                }
                if y1 < self.ny && (x0..x1).all(|x| { let i = y1 * self.nx + x; self.cells[i] && !claimed[i] }) {
                    for x in x0..x1 { claimed[y1 * self.nx + x] = true; }
                    y1 += 1;
                    grew = true;
                }
                *rc = self.cell_rect(x0, x1, y0, y1);
            }
            if !grew {
                break;
            }
        }
    }
}

pub(crate) fn obb_hits(c0: Vec2, u0: Vec2, h0: Vec2, c1: Vec2, u1: Vec2, h1: Vec2) -> bool {
    let d = c1 - c0;
    let r = h0.x + h0.y + h1.x + h1.y;
    if d.x.abs() >= r || d.y.abs() >= r {
        return false;
    }
    let (v0, v1) = (u0.perp(), u1.perp());
    for ax in [u0, v0, u1, v1] {
        let r0 = h0.x * u0.dot(ax).abs() + h0.y * v0.dot(ax).abs();
        let r1 = h1.x * u1.dot(ax).abs() + h1.y * v1.dot(ax).abs();
        if d.dot(ax).abs() >= r0 + r1 {
            return false;
        }
    }
    true
}

pub(crate) fn door_hits_furniture(p: &Passage, f: &Furniture) -> bool {
    let len = p.length().max(1e-4);
    let u = (p.b - p.a) / len;
    let half = Vec2::new(len * 0.5 + 0.32, (p.half_width_m - 0.10).max(0.10));
    obb_hits(p.centre(), u, half, f.centre, f.along, f.half)
}

pub(crate) fn blocks_door(passages: &[Passage], floor: f32, f: &Furniture) -> bool {
    !f.kind.open_under()
        && passages.iter().any(|p| {
            matches!(p.kind, PassageKind::Doorway | PassageKind::InnerDoorGap | PassageKind::DoorGap | PassageKind::OpenDoor)
                && (p.bottom_z - floor).abs() < 0.3
                && door_hits_furniture(p, f)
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

const HABITS: Habits = Habits { basement: 0.3, crawl: 0.3, frame_walls: 0.5, cat_flap: 0.1, ducts: 0.3, air_bricks: false };

pub fn add_interiors(map: &mut MapData, seed: u64) {
    let h = &HABITS;
    let ids: Vec<usize> = (0..map.buildings.len()).collect();
    let m: &MapData = map;
    let drives = if m.buildings.iter().any(|b| b.kind == BuildingKind::Garage) { crate::lots::joined_drives(m) } else { Vec::new() };
    let out: Vec<Interior> = sim::par::map(&ids, |&bi| {
        let mut r = R(Rng::new(seed ^ SALT ^ (bi as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15)));
        let mut it = make(m, bi, &drives, h, &mut r)?;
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
        let doors: Vec<Passage> = it.passages.iter().filter(|p| matches!(p.kind, PassageKind::Doorway | PassageKind::InnerDoorGap | PassageKind::DoorGap | PassageKind::OpenDoor)).cloned().collect();
        let mut removed = Vec::new();
        it.furniture.retain(|f| {
            let keep = !blocks_door(&doors, floors[f.level as usize], f);
            if !keep {
                removed.push((f.level, f.centre));
            }
            keep
        });
        if !removed.is_empty() {
            it.stashes.retain(|s| {
                let fz = floors.get(s.level as usize).copied().unwrap_or(0.0);
                !(s.z > fz + 0.1 && removed.iter().any(|&(lv, c)| lv == s.level && c.dist(s.pos) < 0.7))
            });
        }
        let clamp_pt = |p: Vec2| Vec2::new(p.x.clamp(0.0, m.width), p.y.clamp(0.0, m.height));
        for rm in &mut it.rooms {
            for q in &mut rm.outline {
                *q = clamp_pt(*q);
            }
        }
        it.rooms.retain(|rm| rm.outline.len() >= 3 && rm.outline.iter().all(|q| q.x.is_finite() && q.y.is_finite()));
        for w in &mut it.walls {
            w.a = clamp_pt(w.a);
            w.b = clamp_pt(w.b);
        }
        it.furniture.retain(|f| m.in_bounds(f.centre) && f.half.x > 0.0 && f.half.y > 0.0);
        it.stashes.retain(|s| m.in_bounds(s.pos) && s.z.is_finite());
        if it.rooms.is_empty() {
            return None;
        }
        let base = m.buildings[bi].base_m;
        if base != 0.0 {
            for l in &mut it.levels { l.floor_z += base; l.ceiling_z += base; }
            for p in &mut it.passages { p.bottom_z += base; }
            for s in &mut it.stashes { s.z += base; }
            for w in &mut it.windows { w.sill_z += base; w.top_z += base; }
        }
        Some(it)
    }).into_iter().flatten().collect();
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
    todo: Vec<(usize, RoomKind, Rect, Option<StoreCategory>, bool)>,
    back_door: Option<Vec2>,
    garage_door: Option<GarageOpening>,
}

fn make(map: &MapData, bi: usize, drives: &[(Vec2, Vec2, &[Vec2])], h: &Habits, r: &mut R) -> Option<Interior> {
    let b = &map.buildings[bi];
    if b.footprint.len() < 3 {
        return None;
    }
    let door = if b.kind == BuildingKind::Garage { crate::lots::garage_door_with(map, b, drives).or_else(|| door_of(b, &map.roads)) } else { door_of(b, &map.roads) };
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
    let fp_m2 = signed_area(&b.footprint).abs() - b.holes.iter().map(|h| signed_area(h).abs()).sum::<f32>();
    let small = matches!(b.kind, BuildingKind::Shed | BuildingKind::Garage) || fp_m2 < 25.0;
    let home = matches!(b.kind, BuildingKind::House | BuildingKind::Terrace);
    let surr = crate::interior_model::surroundings(map, bi, f.origin, f.u, f.v, w, d);
    let est_storeys = (b.storey_count() as usize).max(1);
    let pred = crate::interior_model::predict_for(map, fp_m2 * est_storeys as f32, fp_m2, est_storeys, surr.lot_m2, year, b.kind);
    let p_base = if home { pred.map_or(h.basement, |p| p.p_basement) } else { h.basement };
    let wedge = b.footprint.len() < 6 && fp_m2 < WEDGE * inner.d() * inner.w();
    let can_basement = !wedge && inner.w().min(inner.d()) >= STAIR_ROOM_M && fp_m2 >= 25.0;
    let found = if home && b.height < LOW_EAVE_M {
        Found::Slab
    } else if small {
        if b.kind == BuildingKind::Shed && r.chance(0.7) { Found::Skids } else { Found::Slab }
    } else if b.basement == Some(true) && can_basement {
        Found::Basement
    } else if b.basement == Some(false) {
        if home && r.chance(h.crawl) { Found::Crawl } else { Found::Slab }
    } else if !can_basement {
        Found::Slab
    } else if b.kind == BuildingKind::Apartments || !home {
        if r.chance(h.basement.max(0.3)) { Found::Basement } else { Found::Slab }
    } else {
        let p = r.0.unit_f32();
        if p < p_base { Found::Basement } else if p < p_base + h.crawl * (1.0 - p_base) { Found::Crawl } else { Found::Slab }
    };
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
    };
    bld.levels(found, r);
    if bld.storeys == 0 {
        return None;
    }
    match b.kind {
        BuildingKind::Greenhouse => return None,
        BuildingKind::Shed => bld.shed(found, r),
        BuildingKind::Garage => bld.garage(r),
        BuildingKind::Shop | BuildingKind::Restaurant => {
            let fallback = if b.kind == BuildingKind::Restaurant { StoreCategory::Restaurant } else { StoreCategory::Other };
            let mut cats: Vec<StoreCategory> = map.stores_in(bi).iter().map(|s| s.category).collect();
            if cats.is_empty() {
                cats.push(fallback);
            }
            bld.masked_building(&cats, false, false, door.map(|d| d.at), r);
        }
        _ if !map.stores_in(bi).is_empty() && !matches!(b.kind, BuildingKind::Apartments | BuildingKind::School) => {
            let cats: Vec<StoreCategory> = map.stores_in(bi).iter().map(|s| s.category).collect();
            bld.masked_building(&cats, false, false, door.map(|d| d.at), r);
        }
        BuildingKind::Apartments => {
            let mut cats: Vec<StoreCategory> = map.stores_in(bi).iter().map(|s| s.category).collect();
            if cats.is_empty() && !sim::map::shop_slots(map, bi).is_empty() {
                cats.push(StoreCategory::Other);
            }
            bld.masked_building(&cats, false, true, door.map(|d| d.at), r);
        }
        BuildingKind::School | BuildingKind::Other => bld.masked_building(&[], b.kind == BuildingKind::School, false, door.map(|d| d.at), r),
        BuildingKind::House | BuildingKind::Terrace => {
            let candidates: Vec<GarageOpening> = map.garage_candidates(bi)
                .into_iter()
                .filter_map(|(mid, _, out_dir, width)| {
                    let out = mid + out_dir * 1.2;
                    let drive = map.yard_objects.iter().find(|y| y.kind == sim::map::YardKind::Driveway && sim::map::point_in_polygon(out, &y.outline));
                    let hit = drive.is_some() || crate::streets::on_carriage(map, out, 0.3);
                    let observed = drive.is_some_and(|y| y.source != sim::map::Source::Generated);
                    hit.then_some(GarageOpening { mid, width, out: out_dir, observed })
                })
                .collect();
            bld.house(door.map(|d| d.at), &candidates, year, pred, surr, r)
        }
    }
    bld.below_and_above(found, r);
    bld.windows_and_entries(map, door.map(|d| d.at), h, year, found, r);
    if b.kind == BuildingKind::Apartments {
        bld.storefront_windows(map, door);
    }
    for (li, kind, rc, ucat, school) in std::mem::take(&mut bld.todo) {
        bld.furnish_masked(li, kind, rc, ucat, school, r);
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

    fn levels(&mut self, found: Found, r: &mut R) {
        let raw_ground = match found {
            Found::Slab => 0.14,
            Found::Crawl => r.range(0.55, 0.75),
            Found::Basement => r.range(0.45, 0.8),
            Found::Skids => 0.3,
        };
        let plan = self.b.level_plan_with_ground(raw_ground);
        if plan.storeys.is_empty() {
            return;
        }
        let ground = plan.ground_z;
        match found {
            Found::Basement => self.it.levels.push(Level { kind: LevelKind::Basement, floor_z: ground - SLAB_M - 2.15, ceiling_z: ground - SLAB_M }),
            Found::Crawl | Found::Skids => {
                let top = ground - if found == Found::Skids { 0.06 } else { SLAB_M };
                let bot = (top - 0.5).min(0.0);
                self.it.levels.push(Level { kind: LevelKind::Crawlspace, floor_z: bot, ceiling_z: top });
            }
            Found::Slab => {}
        }
        self.g = self.it.levels.len();
        for band in &plan.storeys {
            self.it.levels.push(Level { kind: LevelKind::Storey, floor_z: band.floor_z, ceiling_z: band.ceiling_z });
        }
        self.storeys = plan.storeys.len();
        if let Some(attic) = plan.attic {
            self.it.levels.push(Level { kind: LevelKind::Attic, floor_z: attic.floor_z, ceiling_z: attic.ceiling_z });
        }
    }

    fn storefront_windows(&mut self, map: &MapData, door: Option<sim::map::Door>) {
        let li = self.g;
        if !self.it.rooms.iter().any(|rm| rm.level as usize == li && rm.kind == RoomKind::Public) {
            return;
        }
        let Some(d) = door else { return };
        let poly = &self.b.footprint;
        let n = poly.len();
        if d.edge >= n {
            return;
        }
        let (ea, eb) = (poly[d.edge], poly[(d.edge + 1) % n]);
        let len = ea.dist(eb);
        if len < 3.0 {
            return;
        }
        let u = (eb - ea) / len;
        let into = u.perp() * if signed_area(poly) > 0.0 { 1.0 } else { -1.0 };
        let lv = self.level(li);
        let floor = lv.floor_z;
        let sill = floor + 0.35;
        let top = (lv.ceiling_z - 0.18).min(floor + 2.65);
        if top - sill < 1.2 {
            return;
        }
        let mut cuts: Vec<f32> = self.it.passages.iter()
            .filter(|p| matches!(p.kind, PassageKind::DoorGap | PassageKind::OpenDoor) && (p.bottom_z - floor).abs() < 0.3 && sim::map::dist_seg(p.centre(), ea, eb) < 0.35)
            .map(|p| (p.centre() - ea).dot(u))
            .collect();
        if cuts.is_empty() {
            cuts.push((d.at - ea).dot(u));
        }
        cuts.sort_by(f32::total_cmp);
        let spans: Vec<(f32, f32)> = std::iter::once(-0.45)
            .chain(cuts.iter().copied())
            .zip(cuts.iter().copied().chain(std::iter::once(len + 0.45)))
            .map(|(a, b)| (a + 0.75, b - 0.75))
            .filter(|(a, b)| b - a >= 1.5)
            .collect();
        let mut added = Vec::new();
        for (a, b) in spans {
            let cols = ((b - a) / 3.4).ceil().max(1.0) as usize;
            let step = (b - a) / cols as f32;
            for c in 0..cols {
                let s = a + step * (c as f32 + 0.5);
                let ww = (step - 0.3).clamp(1.2, 3.4);
                let p = ea + u * s;
                let inner = p + into * (OUTER_WALL_M + 0.5);
                if !self.it.rooms.iter().any(|rm| rm.level as usize == li && rm.kind == RoomKind::Public && inside(inner, &rm.outline)) {
                    continue;
                }
                let outside = p - into * 0.35;
                if map.buildings.iter().any(|o| o.footprint != self.b.footprint && [-0.5, 0.0, 0.5].iter().any(|t| inside(outside + u * (ww * t), &o.footprint))) {
                    continue;
                }
                added.push(Window { level: li as u8, a: p - u * (ww * 0.5), b: p + u * (ww * 0.5), sill_z: sill, top_z: top });
            }
        }
        if !added.is_empty() {
            self.it.windows.retain(|w| !(w.level as usize == li && sim::map::dist_seg(w.a, ea, eb) < 0.08 && sim::map::dist_seg(w.b, ea, eb) < 0.08));
            self.it.windows.extend(added);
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

    fn has_basement(&self) -> bool {
        self.below().is_some_and(|l| self.level(l).kind == LevelKind::Basement)
    }

    fn level_contains(&self, li: usize, p: Vec2, inset: f32) -> bool {
        let l = self.level(li);
        self.b.contains_on_level(l.kind, l.floor_z, l.ceiling_z, l.kind == LevelKind::Storey && li > self.g, p, inset)
    }

    fn mask_for(&self, li: usize) -> FloorMask {
        let inn = self.inner;
        let step = if inn.w().max(inn.d()) > 32.0 { 0.5 } else { 0.25 };
        let nx = (inn.w() / step).round().max(1.0) as usize;
        let ny = (inn.d() / step).round().max(1.0) as usize;
        let dx = inn.w() / nx as f32;
        let dy = inn.d() / ny as f32;
        let c_inset = OUTER_WALL_M.min(inn.w().min(inn.d()) * 0.25);
        let k_inset = (OUTER_WALL_M - 0.05).max(0.05);
        let mut cells = vec![false; nx * ny];
        for y in 0..ny {
            for x in 0..nx {
                let s0 = inn.s0 + x as f32 * dx;
                let s1 = s0 + dx;
                let t0 = inn.t0 + y as f32 * dy;
                let t1 = t0 + dy;
                let c = self.w((s0 + s1) * 0.5, (t0 + t1) * 0.5);
                if !self.level_contains(li, c, c_inset) {
                    continue;
                }
                let ok = [(s0, t0), (s1, t0), (s1, t1), (s0, t1)]
                    .into_iter()
                    .all(|(s, t)| self.level_contains(li, self.w(s, t), k_inset));
                cells[y * nx + x] = ok;
            }
        }
        FloorMask { origin_s: inn.s0, origin_t: inn.t0, dx, dy, nx, ny, cells }
    }

    fn room_outline(&self, li: usize, rc: Rect) -> Vec<Vec2> {
        let poly = rc.outline(self.f);
        let all_in = poly.iter().all(|&q| self.level_contains(li, q, OUTER_WALL_M - 0.06));
        if all_in {
            return poly;
        }
        if self.b.holes.is_empty() && self.b.parts.is_empty() {
            let clipped = clip_convex(&sim::map::outset(&self.b.footprint, -OUTER_WALL_M), &poly);
            if clipped.len() >= 3 {
                return clipped;
            }
        }
        poly
    }

    fn room(&mut self, li: usize, kind: RoomKind, rc: Rect) -> bool {
        let outline = self.room_outline(li, rc);
        let min_a = match kind {
            RoomKind::Hall => 0.4,
            RoomKind::Basement | RoomKind::Crawlspace | RoomKind::Attic => 0.8,
            _ => 1.0,
        };
        if outline.len() >= 3 && signed_area(&outline).abs() >= min_a {
            self.it.rooms.push(Room { level: li as u8, kind, outline });
            true
        } else {
            false
        }
    }

    fn inside_at(&self, s: f32, t: f32, inset: f32) -> bool {
        let p = self.w(s, t);
        inside(p, &self.b.footprint)
            && sim::map::dist_to_boundary(&self.b.footprint, p) >= inset
            && self.b.holes.iter().all(|h| !inside(p, h) && sim::map::dist_to_boundary(h, p) >= inset)
    }

    fn inside_level(&self, li: usize, s: f32, t: f32, inset: f32) -> bool {
        self.level_contains(li, self.w(s, t), inset)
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
            let ok = self.inside_level(li, s, t, 0.05);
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
            let span = x1 - x0;
            let dw = if span >= DOOR_W + 0.3 { DOOR_W } else if span >= NARROW_DOOR_W + 0.14 { NARROW_DOOR_W } else { return };
            let lo = x0 + dw * 0.5 + 0.07;
            let hi = (x1 - dw * 0.5 - 0.07).max(lo + 0.01);
            let at = r.range(lo, hi);
            self.door(li, a, bq, at, open, dw);
        }
    }

    fn stair_seg(&mut self, from: usize, to: usize, p0: (f32, f32), p1: (f32, f32)) {
        let (z0, z1) = (self.level(from).floor_z, self.level(to).floor_z);
        let w = STAIR_W.min(HALL_W);
        self.it.passages.push(Passage {
            kind: PassageKind::Stair,
            a: self.w(p0.0, p0.1),
            b: self.w(p1.0, p1.1),
            half_width_m: w * 0.5,
            bottom_z: z0,
            rise_m: z1 - z0,
            headroom_m: 2.0,
            gap_w_cm: w * 100.0,
            gap_h_cm: 200.0,
        });
    }

    fn emit_stair_in_rect(
        &mut self,
        rc: Rect,
        along_s: bool,
        from: usize,
        to: usize,
        dual: bool,
        second: bool,
        flip: bool,
    ) -> (f32, f32, f32) {
        let rise = self.level(to).floor_z - self.level(from).floor_z;
        let (span, wide) = if along_s { (rc.w(), rc.d()) } else { (rc.d(), rc.w()) };
        let pad = 0.35f32.min(span * 0.12);
        let side_by_side = dual && wide >= 2.0;
        let end_to_end = dual && !side_by_side && span >= 4.4;
        let avail = if end_to_end { (span * 0.5 - pad - 0.1).max(0.8) } else { (span - 2.0 * pad).max(0.8) };
        let run = (rise / STAIR_SLOPE).min(avail).max(0.8);
        let (lat_lo, lat_hi, ax_lo, ax_hi) = if along_s {
            (rc.t0, rc.t1, rc.s0, rc.s1)
        } else {
            (rc.s0, rc.s1, rc.t0, rc.t1)
        };
        let lat = if side_by_side {
            if second { lat_hi - STAIR_W * 0.5 - 0.05 } else { lat_lo + STAIR_W * 0.5 + 0.05 }
        } else {
            (lat_lo + lat_hi) * 0.5
        };
        let p0 = if end_to_end {
            if second { ax_hi - pad - run } else { ax_lo + pad }
        } else {
            ax_lo + (span - run) * 0.5
        };
        let (a, b) = if flip { (p0 + run, p0) } else { (p0, p0 + run) };
        let (pa, pb) = if along_s { ((a, lat), (b, lat)) } else { ((lat, a), (lat, b)) };
        self.stair_seg(from, to, pa, pb);
        (lat, p0 - 0.1, p0 + run + 0.1)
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
