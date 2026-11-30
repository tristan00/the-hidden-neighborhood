use super::{bbox, dist_seg, outset, pitched_roof, point_in_polygon, prop_yaw, signed_area, vary, BarrierForm, BuildingKind, FenceMaterial, MapData, OpeningKind, PitchedRoof, PropKind, RoofForm, RoofShape, Vec2, YardKind};
use crate::humans::{Thing, ThingKind};

pub const PARAPET_RISE: f32 = 0.35;
pub const PARAPET_OUT: f32 = 0.03;
pub const EAVE_THICK: f32 = 0.14;
pub const DOOR_OUT: f32 = 0.11;
pub const PORCH_HEAD: f32 = 2.15;
pub const GATE_SWING: f32 = 1.6;
pub const HEDGE_REACH: f32 = 0.12;
pub const PIER: f32 = 0.28;
pub const COPING: f32 = 0.36;
const GUTTER_HALF: f32 = 0.1;
const DOOR_CLEAR: f32 = 0.55;
pub const FENCE_CAP: f32 = 0.04;
pub const POOL_RIM: f32 = 0.28;
pub const POOL_APRON: f32 = 0.6;
pub const NEVER: f32 = 1e6;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Owner {
    Building(u32),
    Fence(u32),
    Wall(u32),
    Pipe(u32),
    Prop(u32),
    Thing(u32),
    Yard(u32),
    Bridge,
    Car(u32),
    Body(u32),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Form {
    Disc { c: Vec2, r: f32 },
    Rect { c: Vec2, u: Vec2, half: Vec2 },
    Poly(Vec<Vec2>),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gap {
    pub d: f32,
    pub n: Vec2,
    pub at: Vec2,
}

fn sub(a: Vec2, b: Vec2) -> Vec2 {
    Vec2::new(a.x - b.x, a.y - b.y)
}

fn along(a: Vec2, d: Vec2, k: f32) -> Vec2 {
    Vec2::new(a.x + d.x * k, a.y + d.y * k)
}

fn dot(a: Vec2, b: Vec2) -> f32 {
    a.x * b.x + a.y * b.y
}

fn unit(v: Vec2) -> Vec2 {
    let l = v.x.hypot(v.y);
    if l > 1e-6 { Vec2::new(v.x / l, v.y / l) } else { Vec2::new(1.0, 0.0) }
}

fn nearest(p: Vec2, a: Vec2, b: Vec2) -> Vec2 {
    let d = sub(b, a);
    let t = (dot(sub(p, a), d) / dot(d, d).max(1e-12)).clamp(0.0, 1.0);
    along(a, d, t)
}

fn between(a: Vec2, b: Vec2, c: Vec2, d: Vec2) -> (Vec2, Vec2, bool) {
    let (ab, cd, ac) = (sub(b, a), sub(d, c), sub(c, a));
    let den = ab.x * cd.y - ab.y * cd.x;
    if den.abs() > 1e-9 {
        let (t, u) = ((ac.x * cd.y - ac.y * cd.x) / den, (ac.x * ab.y - ac.y * ab.x) / den);
        if (0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u) {
            let p = along(a, ab, t);
            return (p, p, true);
        }
    }
    let far = |p: &(Vec2, Vec2)| (p.0.x - p.1.x).hypot(p.0.y - p.1.y);
    let pairs = [(a, nearest(a, c, d)), (b, nearest(b, c, d)), (nearest(c, a, b), c), (nearest(d, a, b), d)];
    let (p, q) = pairs.into_iter().min_by(|x, y| far(x).total_cmp(&far(y))).expect("four pairs");
    (p, q, false)
}

impl Form {
    pub fn wall(a: Vec2, b: Vec2, half: f32) -> Form {
        let l = (b.x - a.x).hypot(b.y - a.y);
        Form::Rect { c: along(a, sub(b, a), 0.5), u: unit(sub(b, a)), half: Vec2::new(l * 0.5, half) }
    }

    pub fn bounds(&self) -> (Vec2, Vec2) {
        match self {
            Form::Disc { c, r } => (Vec2::new(c.x - r, c.y - r), Vec2::new(c.x + r, c.y + r)),
            Form::Rect { c, u, half } => {
                let (x, y) = (u.x.abs() * half.x + u.y.abs() * half.y, u.y.abs() * half.x + u.x.abs() * half.y);
                (Vec2::new(c.x - x, c.y - y), Vec2::new(c.x + x, c.y + y))
            }
            Form::Poly(p) => bbox(p),
        }
    }

    pub fn covers(&self, p: Vec2) -> bool {
        match self {
            Form::Disc { c, r } => (p.x - c.x).hypot(p.y - c.y) <= *r,
            Form::Rect { c, u, half } => {
                let d = sub(p, *c);
                dot(d, *u).abs() <= half.x && (d.y * u.x - d.x * u.y).abs() <= half.y
            }
            Form::Poly(q) => point_in_polygon(p, q),
        }
    }

    pub fn gap(&self, a: Vec2, b: Vec2) -> Gap {
        match self {
            Form::Disc { c, r } => {
                let q = nearest(*c, a, b);
                let d = sub(q, *c);
                Gap { d: d.x.hypot(d.y) - r, n: unit(d), at: q }
            }
            Form::Rect { c, u, half } => rect_gap(*c, *u, *half, a, b),
            Form::Poly(p) => poly_gap(p, a, b),
        }
    }
}

fn rect_gap(c: Vec2, u: Vec2, half: Vec2, a: Vec2, b: Vec2) -> Gap {
    let local = |p: Vec2| Vec2::new(dot(sub(p, c), u), (p.y - c.y) * u.x - (p.x - c.x) * u.y);
    let out = |v: Vec2| Vec2::new(v.x * u.x - v.y * u.y, v.x * u.y + v.y * u.x);
    let (p, q) = (local(a), local(b));
    let m = unit(Vec2::new(p.y - q.y, q.x - p.x));
    let mut best = (f32::MAX, Vec2::new(1.0, 0.0));
    for n in [Vec2::new(1.0, 0.0), Vec2::new(-1.0, 0.0), Vec2::new(0.0, 1.0), Vec2::new(0.0, -1.0), m, Vec2::new(-m.x, -m.y)] {
        let over = half.x * n.x.abs() + half.y * n.y.abs() - dot(p, n).min(dot(q, n));
        if over < best.0 {
            best = (over, n);
        }
    }
    if best.0 > 0.0 {
        let deep = |v: Vec2| dot(v, best.1);
        let at = if (deep(p) - deep(q)).abs() < 1e-4 { along(a, sub(b, a), 0.5) } else if deep(p) < deep(q) { a } else { b };
        return Gap { d: -best.0, n: out(best.1), at };
    }
    let clamp = |v: Vec2| Vec2::new(v.x.clamp(-half.x, half.x), v.y.clamp(-half.y, half.y));
    let corner = |x: f32, y: f32| Vec2::new(x * half.x, y * half.y);
    let pairs = [(p, clamp(p)), (q, clamp(q))].into_iter().chain([(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|(x, y)| (nearest(corner(x, y), p, q), corner(x, y))));
    let far = |x: &(Vec2, Vec2)| (x.0.x - x.1.x).hypot(x.0.y - x.1.y);
    let (s, t) = pairs.min_by(|x, y| far(x).total_cmp(&far(y))).expect("six pairs");
    let at = out(s);
    Gap { d: far(&(s, t)), n: out(unit(sub(s, t))), at: Vec2::new(c.x + at.x, c.y + at.y) }
}

pub fn seg_gap(a: Vec2, b: Vec2, nose: Vec2, tail: Vec2) -> Gap {
    let (p, q, _) = between(nose, tail, a, b);
    let d = sub(p, q);
    Gap { d: d.x.hypot(d.y), n: unit(d), at: p }
}

pub fn poly_gap(poly: &[Vec2], a: Vec2, b: Vec2) -> Gap {
    let n = poly.len();
    let mut best = Gap { d: f32::MAX, n: Vec2::new(1.0, 0.0), at: a };
    let mut crossed = false;
    let (lo, hi) = (Vec2::new(a.x.min(b.x), a.y.min(b.y)), Vec2::new(a.x.max(b.x), a.y.max(b.y)));
    let apart = |p: Vec2, q: Vec2| (p.x.min(q.x) - hi.x).max(lo.x - p.x.max(q.x)).max(p.y.min(q.y) - hi.y).max(lo.y - p.y.max(q.y));
    for (i, &v) in poly.iter().enumerate() {
        let w = poly[(i + 1) % n];
        if apart(v, w) >= best.d {
            continue;
        }
        let (p, q, hit) = between(a, b, v, w);
        crossed |= hit;
        let d = sub(p, q);
        let l = d.x.hypot(d.y);
        if !hit && l < best.d {
            best = Gap { d: l, n: unit(d), at: p };
        }
    }
    let mid = along(a, sub(b, a), 0.5);
    let deepest = [a, mid, b].into_iter().filter(|p| point_in_polygon(*p, poly)).map(|p| {
        let (q, d) = super::nearest_on_boundary(poly, p);
        Gap { d: -d, n: unit(sub(q, p)), at: p }
    }).min_by(|x, y| x.d.total_cmp(&y.d));
    match deepest {
        Some(g) => g,
        None if crossed => Gap { d: 0.0, ..best },
        None => best,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Solid {
    pub owner: Owner,
    pub form: Form,
    pub lo: f32,
    pub hi: f32,
    pub draped: bool,
    pub stand_cm: f32,
    pub pass_cm: f32,
    pub roof: Option<Box<PitchedRoof>>,
}

impl Solid {
    pub fn span(&self, map: &MapData, at: Vec2) -> (f32, f32) {
        if let Some(r) = &self.roof {
            return (self.lo, r.height_at(at));
        }
        let up = if self.draped { map.ground_height(at) } else { 0.0 };
        (self.lo + up, self.hi + up)
    }
}

const WALL_STEP_M: f32 = 0.5;
const WALL_HALF_M: f32 = 0.17;
const WALL_LIP_M: f32 = 0.06;

pub fn retaining(map: &MapData, line: &[Vec2]) -> Vec<(Vec2, Vec2, f32, f32)> {
    let mut pts = vec![line[0]];
    for s in line.windows(2) {
        let v = sub(s[1], s[0]);
        let n = (v.x.hypot(v.y) / WALL_STEP_M).ceil().max(1.0) as usize;
        pts.extend((1..=n).map(|k| along(s[0], v, k as f32 / n as f32)));
    }
    let n = pts.len();
    let mut rows: Vec<(Vec2, Vec2, f32, f32)> = (0..n).map(|i| {
        let u = unit(sub(pts[(i + 1).min(n - 1)], pts[i.saturating_sub(1)]));
        let side = |d: f32| Vec2::new(pts[i].x - u.y * d, pts[i].y + u.x * d);
        let z = [-0.3, 0.3].map(|d| map.terrain_height(side(d)));
        (side(-WALL_HALF_M), side(WALL_HALF_M), z[0].min(z[1]) - 0.4, z[0].max(z[1]) + WALL_LIP_M)
    }).collect();
    let tops: Vec<f32> = (0..n).map(|i| rows[i.saturating_sub(2)..(i + 3).min(n)].iter().map(|r| r.3).fold(f32::MIN, f32::max)).collect();
    rows.iter_mut().zip(tops).for_each(|(r, top)| r.3 = top);
    rows
}

fn retaining_wall(map: &MapData, wi: usize, out: &mut Vec<Solid>) {
    for r in retaining(map, &map.walls[wi]).windows(2) {
        let mid = |r: &(Vec2, Vec2, f32, f32)| along(r.0, sub(r.1, r.0), 0.5);
        out.push(Solid { owner: Owner::Wall(wi as u32), form: Form::wall(mid(&r[0]), mid(&r[1]), WALL_HALF_M), lo: r[0].2.min(r[1].2), hi: r[0].3.max(r[1].3), draped: false, stand_cm: 200.0 * WALL_HALF_M, pass_cm: 0.0, roof: None });
    }
}

pub fn hedge_half(height_m: f32) -> f32 {
    (0.2 + height_m * 0.07).min(0.34)
}

pub fn tree_stem(height_m: f32, trunk_radius_m: f32) -> f32 {
    (trunk_radius_m * 0.9).min(0.05 + 0.013 * height_m).clamp(0.02, 1.6)
}

pub fn trunk_flare(stem: f32, y: f32) -> f32 {
    0.75 * (-y.max(0.0) / (0.12 + stem * 0.9)).exp()
}

pub fn car_front(map: &MapData, cen: Vec2, u: Vec2) -> Vec2 {
    let flip = Vec2::new(-u.x, -u.y);
    let left_hand = matches!(map.region.as_str(), "uk_ireland" | "au_east" | "au_south" | "nz");
    let kerbside = map.roads.iter().chain(&map.alleys).filter(|w| !w.service).map(|w| (w, super::dist_to_way(cen, w))).filter(|(w, d)| *d <= w.width * 0.5 + 0.8).min_by(|a, b| a.1.total_cmp(&b.1));
    if let Some((w, _)) = kerbside {
        let near = w.points.windows(2).map(|s| (nearest(cen, s[0], s[1]), unit(sub(s[1], s[0])))).min_by(|a, b| (a.0.x - cen.x).hypot(a.0.y - cen.y).total_cmp(&(b.0.x - cen.x).hypot(b.0.y - cen.y)));
        if let Some((q, d)) = near {
            let on_right = dot(sub(cen, q), Vec2::new(d.y, -d.x)) >= 0.0;
            return if (dot(u, d) >= 0.0) == (on_right != left_hand) { u } else { flip };
        }
    }
    let home = map.buildings.iter().map(|b| (centroid(&b.footprint), super::dist_to_boundary(&b.footprint, cen))).filter(|(_, d)| *d <= 14.0).min_by(|a, b| a.1.total_cmp(&b.1));
    if home.is_some_and(|(c, _)| dot(sub(c, cen), u) < 0.0) { flip } else { u }
}

pub fn yard_axes(o: &[Vec2]) -> (Vec2, Vec2, f32, f32) {
    let n = o.len();
    let edge = |i: usize| sub(o[(i + 1) % n], o[i]);
    let u = unit((0..n).map(edge).max_by(|a, b| a.x.hypot(a.y).total_cmp(&b.x.hypot(b.y))).expect("an outline"));
    let mut b = [f32::MAX, f32::MIN, f32::MAX, f32::MIN];
    for p in o {
        let (s, t) = (dot(*p, u), p.y * u.x - p.x * u.y);
        b = [b[0].min(s), b[1].max(s), b[2].min(t), b[3].max(t)];
    }
    let (s, t) = ((b[0] + b[1]) * 0.5, (b[2] + b[3]) * 0.5);
    (Vec2::new(u.x * s - u.y * t, u.y * s + u.x * t), u, b[1] - b[0], b[3] - b[2])
}

pub fn centroid(poly: &[Vec2]) -> Vec2 {
    let n = poly.len().max(1) as f32;
    Vec2::new(poly.iter().map(|p| p.x).sum::<f32>() / n, poly.iter().map(|p| p.y).sum::<f32>() / n)
}

pub(super) struct Parts<'a> {
    pub owner: Owner,
    pub c: Vec2,
    pub u: Vec2,
    pub base: f32,
    pub out: &'a mut Vec<Solid>,
}

impl Parts<'_> {
    pub fn at(&self, s: f32, t: f32) -> Vec2 {
        Vec2::new(self.c.x + self.u.x * s - self.u.y * t, self.c.y + self.u.y * s + self.u.x * t)
    }

    pub fn put(&mut self, form: Form, lo: f32, hi: f32, stand_cm: f32) {
        self.out.push(Solid { owner: self.owner, form, lo: self.base + lo, hi: self.base + hi, draped: false, stand_cm, pass_cm: 0.0, roof: None });
    }

    pub fn slab(&mut self, (s, t): (f32, f32), half: (f32, f32), lo: f32, hi: f32) {
        let form = Form::Rect { c: self.at(s, t), u: self.u, half: Vec2::new(half.0, half.1) };
        self.put(form, lo, hi, 200.0 * half.0.min(half.1));
    }

    pub fn disc(&mut self, (s, t): (f32, f32), r: f32, lo: f32, hi: f32) {
        self.put(Form::Disc { c: self.at(s, t), r }, lo, hi, 200.0 * r);
    }

    pub fn ramp(&mut self, (s, t): (f32, f32), half: (f32, f32), lo: f32, ends: (f32, f32)) {
        let corner = |x: f32, y: f32| self.at(s + x * half.0, t + y * half.1);
        let corners = [corner(-1.0, -1.0), corner(-1.0, 1.0), corner(1.0, 1.0), corner(1.0, -1.0)];
        self.roofed(corners, lo, ends, RoofForm::Skillion);
    }

    fn roofed(&mut self, corners: [Vec2; 4], lo: f32, (eave, ridge): (f32, f32), form: RoofForm) {
        let roof = PitchedRoof { corners, eave: self.base + eave, ridge: self.base + ridge, form };
        let c = Vec2::new((corners[0].x + corners[2].x) * 0.5, (corners[0].y + corners[2].y) * 0.5);
        let across = sub(corners[1], corners[0]);
        let deep = sub(corners[2], corners[1]);
        let half = Vec2::new(0.5 * across.x.hypot(across.y), 0.5 * deep.x.hypot(deep.y));
        let shape = Form::Rect { c, u: unit(across), half };
        self.out.push(Solid { owner: self.owner, form: shape, lo: self.base + lo, hi: self.base + eave.max(ridge), draped: false, stand_cm: NEVER, pass_cm: 0.0, roof: Some(Box::new(roof)) });
    }

    pub fn poly(&mut self, outline: Vec<Vec2>, lo: f32, hi: f32) {
        self.put(Form::Poly(outline), lo, hi, NEVER);
    }

    pub fn wheelie(&mut self, x: f32, tall: f32) {
        let s = tall / 1.04;
        self.block((x, 0.26 * s, 0.0), (0.52 * s, 0.52 * s, 0.6 * s));
        self.block((x, 0.7 * s, 0.0), (0.57 * s, 0.46 * s, 0.67 * s));
        self.block((x, 0.97 * s, 0.01 * s), (0.64 * s, 0.13 * s, 0.76 * s));
        self.block((x, 0.91 * s, -0.37 * s), (0.5 * s, 0.07 * s, 0.1 * s));
        for w in [-0.29, 0.29] {
            self.block((x + w * s, 0.1 * s, -0.27 * s), (0.07 * s, 0.2 * s, 0.2 * s));
        }
    }

    fn dumpster(&mut self, (w, h, d): (f32, f32, f32)) {
        self.block((0.0, 0.07 + 0.2 * h, -0.07 * d), (w, 0.4 * h - 0.14, 0.86 * d));
        self.block((0.0, 0.6 * h, 0.0), (w + 0.06, 0.44 * h, d + 0.06));
        self.block((0.0, 0.5 * h, 0.0), (w + 0.24, 0.2, 0.78 * d));
        for x in [-0.85, 0.85] {
            for z in [-0.7, 0.55] {
                self.block((x * 0.5 * w, 0.08, z * 0.5 * d), (0.1, 0.16, 0.16));
            }
        }
        let (c, u) = (self.c, self.u);
        self.u = Vec2::new(u.y, -u.x);
        self.ramp((0.0, 0.0), (0.5 * d + 0.05, 0.5 * w + 0.03), 0.7 * h, (0.99 * h + 0.03, 0.85 * h + 0.03));
        (self.c, self.u) = (c, u);
    }

    fn compost(&mut self, size: f32, h: f32) {
        self.block((0.0, 0.37 * h, 0.0), (size, 0.74 * h, size));
        for s in [-1.0, 1.0] {
            self.block((s * 0.5 * size, 0.5 * h, 0.0), (0.07, h, size));
        }
        self.block((0.0, 0.5 * h, -0.5 * size), (size, h, 0.07));
    }

    pub fn rail(&mut self, a: (f32, f32, f32), b: (f32, f32, f32), h: f32) {
        self.rod((a.0, a.1 + 0.5 * h, a.2), (b.0, b.1 + 0.5 * h, b.2), 0.018);
        let last = self.out.last_mut().expect("a rail");
        (last.lo, last.hi) = (self.base + a.1, self.base + a.1 + h);
        self.rod((a.0, a.1 + h, a.2), (b.0, b.1 + h, b.2), 0.05);
        for (x, y, z) in [a, b] {
            self.block((x, y + 0.5 * h, z), (0.085, h + 0.06, 0.085));
        }
    }

    fn porch(&mut self, len: f32, wid: f32, deck: f32, top: f32, door: f32) {
        self.block((0.0, 0.5 * deck - 0.5, 0.0), (len + 0.04, deck + 1.0, wid + 0.06));
        for (out, h) in super::porch_steps(deck) {
            self.block((door, 0.5 * h - 0.5, 0.5 * wid + out), (1.4, h + 1.0, 0.31));
        }
        for x in [-0.47, 0.47] {
            let z = 0.44 * wid;
            self.block((x * len, deck + 0.12, z), (0.2, 0.24, 0.2));
            self.drum((x * len, z), &[(0.08, deck + 0.2, top)]);
            let (a, b) = if x < 0.0 { (x * len + 0.09, door - 0.75) } else { (door + 0.75, x * len - 0.09) };
            if b - a > 0.3 {
                self.rail((a, deck, z), (b, deck, z), 0.85);
            }
            self.block((x * len * 1.06, top + 0.05, 0.0), (0.14, 0.22, 0.9 * wid));
        }
        self.block((0.0, top + 0.05, 0.44 * wid), (len + 0.1, 0.22, 0.2));
        let rise = (0.2 * wid).min(0.45);
        let (c, u) = (self.c, self.u);
        self.u = Vec2::new(u.y, -u.x);
        let half = 0.5 * wid + 0.18;
        let slope = rise / wid;
        self.ramp((0.06, 0.0), (half, 0.5 * len + 0.18), top + 0.13, (top + 0.22 + rise * 0.5 + slope * half, top + 0.22 + rise * 0.5 - slope * half));
        (self.c, self.u) = (c, u);
    }

    fn leaves(&mut self, r: f32, lo: f32, hi: f32) {
        self.put(Form::Disc { c: self.c, r }, lo, hi, 0.0);
    }
}

fn prop(map: &MapData, pi: usize, out: &mut Vec<Solid>) {
    let p = &map.props[pi];
    let detail = map.detail_of(pi);
    let yaw = map.facing_of(p.pos).map_or_else(|| prop_yaw(p.pos), |f| f.x.atan2(-f.y));
    let mut g = Parts { owner: Owner::Prop(pi as u32), c: p.pos, u: Vec2::new(yaw.cos(), yaw.sin()), base: map.ground_height(p.pos), out };
    match p.kind {
        PropKind::Bin => g.wheelie(0.0, 1.04),
        PropKind::Dumpster => g.dumpster((3.0, 1.4, 1.4)),
        PropKind::Compost => g.compost(1.0, 0.8),
        PropKind::Deck => {
            let (w, d) = super::DECK_SIZE;
            g.block((0.0, 0.5 * super::DECK_TOP, 0.0), (w, super::DECK_TOP, d));
            g.rail((-0.5 * w + 0.05, super::DECK_TOP, 0.5 * d - 0.05), (0.5 * w - 0.05, super::DECK_TOP, 0.5 * d - 0.05), 0.5);
            g.rail((0.5 * w - 0.05, super::DECK_TOP, 0.5 * d - 0.05), (0.5 * w - 0.05, super::DECK_TOP, 0.05 - 0.5 * d), 0.5);
            g.drum((-1.2, -0.8), &[(0.21, super::DECK_TOP, super::DECK_TOP + 0.36)]);
        }
        PropKind::Mailbox => {
            g.block((0.0, 0.5, 0.0), (0.1, 1.0, 0.1));
            g.rod((0.0, 0.72, 0.04), (0.0, 0.96, 0.2), 0.03);
            g.block((0.0, 1.0, 0.04), (0.13, 0.06, 0.48));
            g.block((0.0, 1.15, 0.03), (0.2, 0.25, 0.51));
        }
        PropKind::StreetSign => {
            let plates = sign_plates(map, p.pos);
            if !low_signs(map) {
                g.disc((0.0, 0.0), 0.035, 0.0, 2.69 - 0.18 * plates.len() as f32);
                return;
            }
            for n in plates {
                (g.c, g.u) = (n.at, n.along);
                g.block((0.0, 0.78, 0.0), (n.w, 0.26, 0.03));
                for k in [-1.0, 1.0] {
                    g.block((k * (n.w * 0.5 + 0.025), 0.45, 0.0), (0.05, 0.9, 0.05));
                }
            }
        }
        PropKind::Tree => {
            let t = map.trees.iter().find(|t| t.prop == pi as u32);
            let (h, trunk, palm) = t.map_or((crate::motion::world::DEFAULT_TREE.0, crate::motion::world::DEFAULT_TREE.1, false), |t| (t.height_m, t.trunk_radius_m, t.palm));
            let (r, slim) = (tree_stem(h, trunk), if palm { 1.12 } else { 1.04 });
            let top = crate::motion::world::CANOPY_FRACTION * h;
            let rings = [0.0, 0.07, 0.16, 0.28, 0.45, 0.7].windows(2).map(|y| (r * (slim + trunk_flare(r, y[0])), if y[0] > 0.0 { y[0] } else { -0.5 }, y[1]));
            g.drum((0.0, 0.0), &rings.chain([(r * slim, 0.0, top)]).collect::<Vec<_>>());
        }
        k => {
            if let Some(f) = k.fixture() {
                g.fixture(f, detail, super::country(map), vary(p.pos.x, p.pos.y, 5));
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SignPlate {
    pub at: Vec2,
    pub along: Vec2,
    pub text: String,
    pub w: f32,
}

pub fn low_signs(map: &MapData) -> bool {
    matches!(super::country(map), "GB" | "IE")
}

pub fn sign_plates(map: &MapData, pos: Vec2) -> Vec<SignPlate> {
    let yaw = prop_yaw(pos);
    let blank = (pos, String::new(), Vec2::new(yaw.cos(), yaw.sin()));
    let mut named: Vec<&(Vec2, String, Vec2)> = map.sign_names.iter().filter(|(q, ..)| (q.x - pos.x).hypot(q.y - pos.y) < 0.05).collect();
    if named.is_empty() {
        named.push(&blank);
    }
    named.into_iter().map(|(_, text, d)| {
        let w = (0.3 + 0.07 * text.chars().count() as f32).clamp(0.7, 1.6);
        let shifts = if low_signs(map) { [w * 0.5 + 0.2, -w * 0.5 - 0.2, 0.0] } else { [0.0, w * 0.5, -w * 0.5] };
        let s = shifts.into_iter().find(|s| !map.is_blocked(along(pos, *d, s - w * 0.5)) && !map.is_blocked(along(pos, *d, s + w * 0.5))).unwrap_or(shifts[0]);
        SignPlate { at: along(pos, *d, s), along: *d, text: text.clone(), w }
    }).collect()
}

pub fn thing_solids(i: u32, t: &Thing, base: f32, knocked: bool, out: &mut Vec<Solid>) {
    let f = unit(t.facing);
    let mut g = Parts { owner: Owner::Thing(i), c: t.pos, u: Vec2::new(-f.y, f.x), base, out };
    let (r, h) = (t.radius_m, t.height_m);
    if knocked {
        g.slab((0.0, -0.5 * h), (r, 0.5 * h), 0.0, 1.8 * r);
        return;
    }
    match t.kind {
        ThingKind::Pot => g.drum((0.0, 0.0), &[(r * 0.8, 0.0, 0.5 * h), (r * 1.06, 0.4 * h, h)]),
        ThingKind::RaisedBed if t.from_yard.is_none() => g.block((0.0, 0.5 * h, 0.0), (1.5 * r + 0.05, h, 1.5 * r + 0.05)),
        ThingKind::RaisedBed => {}
        ThingKind::TrashCan => g.wheelie(0.0, h),
        ThingKind::Compost => g.compost(1.6 * r, h),
        ThingKind::Dumpster => g.dumpster((2.0 * r, h, 1.1 * r)),
        ThingKind::GardenChair => {
            let (w, seat) = (1.4 * r, 0.47 * h);
            g.block((0.0, seat, 0.0), (0.92 * w, 0.04, 0.9 * w));
            for (y, z) in [(0.2, -0.48), (0.5, -0.54), (0.8, -0.6)] {
                g.block((0.0, seat + (h - seat) * y, z * w), (0.9 * w, 0.34 * (h - seat), 0.08));
            }
            for s in [-1.0, 1.0] {
                g.block((s * 0.47 * w, 1.46 * seat, 0.0), (0.07, 0.04, 0.95 * w));
                g.block((s * 0.48 * w, 0.72 * seat, 0.42 * w), (0.05, 1.44 * seat, 0.05));
                g.rod((s * 0.48 * w, 0.0, -0.44 * w), (s * 0.48 * w, seat, -0.4 * w), 0.025);
            }
        }
        ThingKind::GardenTable if t.look.is_multiple_of(3) => {
            g.block((0.0, h - 0.04, 0.0), (1.9 * r, 0.08, 1.8 * r));
            for (x, z) in [(-0.8, -0.75), (-0.8, 0.75), (0.8, -0.75), (0.8, 0.75)] {
                g.block((x * r, 0.48 * h, z * r), (0.07, 0.96 * h, 0.07));
            }
        }
        ThingKind::GardenTable => {
            g.drum((0.0, 0.0), &[(0.03, 0.0, h), (r, h - 0.05, h + 0.005)]);
            for (x, z) in [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
                g.rod((x * 0.62 * r, 0.02, z * 0.62 * r), (x * 0.1 * r, 0.12, z * 0.1 * r), 0.03);
            }
        }
        ThingKind::Bbq if t.look % 2 == 1 => {
            let (h, r) = (h.max(0.8), r.max(0.25));
            g.block((0.0, 0.34 * h, 0.0), (1.95 * r, 0.68 * h, 1.5 * r));
            g.block((0.0, 0.69 * h, 0.04), (1.95 * r, 0.14 * h, 1.6 * r + 0.08));
            g.block((0.0, 0.71 * h, 0.0), (1.95 * r + 0.62, 0.04, 1.3 * r));
            for (y, z) in [(0.78, 1.45), (0.88, 1.15), (0.95, 0.6)] {
                g.block((0.0, y * h, 0.0), (1.9 * r, 0.1 * h, z * r));
            }
        }
        ThingKind::Bbq => {
            let (h, r) = (h.max(0.8), r.max(0.25));
            for k in 0..3 {
                let (s, c) = (k as f32 * std::f32::consts::TAU / 3.0 + 0.5).sin_cos();
                g.rod((0.95 * r * c, 0.0, 0.95 * r * s), (0.5 * r * c, 0.6 * h, 0.5 * r * s), 0.02);
                if k < 2 {
                    g.drum((0.95 * r * c, 0.95 * r * s), &[(0.07, 0.0, 0.14)]);
                }
            }
            g.drum((0.0, 0.0), &[(0.47 * r, 0.29 * h, 0.32 * h), (0.6 * r, 0.52 * h, 0.6 * h), (0.93 * r, 0.6 * h, 0.7 * h), (1.03 * r, 0.7 * h, 0.78 * h), (0.93 * r, 0.75 * h, 0.85 * h), (0.65 * r, 0.84 * h, 0.95 * h)]);
        }
        ThingKind::PetBowl => [-0.12, 0.12].into_iter().for_each(|x| g.drum((x, 0.0), &[(0.1, 0.0, 0.064)])),
        ThingKind::Kennel => {
            let (w, h) = ((1.6 * r).max(0.7), h.max(0.7));
            let eave = 0.64 * h;
            g.block((0.0, 0.5 * eave, 0.02), (w, eave, 1.25 * w + 0.04));
            let rise = h - eave;
            let run = (0.5 * w).hypot(rise) + 0.1;
            let k = run / (0.5 * w).hypot(rise);
            let corner = |x: f32, z: f32| g.at(x * 0.5 * w * k, z * (0.625 * w + 0.09));
            g.roofed([corner(-1.0, -1.0), corner(-1.0, 1.0), corner(1.0, 1.0), corner(1.0, -1.0)], eave - 0.06, (h + 0.03 - rise * k, h + 0.03), RoofForm::Gable);
        }
        ThingKind::WashingLine => {
            let (r, h) = (r.max(1.0), h.max(1.8));
            g.disc((0.0, 0.0), 0.026, 0.0, h);
            let tip = |i: i32| { let (s, c) = (i as f32 * 0.5 * std::f32::consts::PI + 0.4).sin_cos(); (c * r, 0.95 * h, s * r) };
            for i in 0..4 {
                let (a, b) = (tip(i), tip(i + 1));
                g.rod((0.0, 0.62 * h + 0.06, 0.0), a, 0.012);
                g.rod(a, b, 0.01);
                if i < 3 {
                    let at = |t: f32| g.at(a.0 + (b.0 - a.0) * t, -a.2 - (b.2 - a.2) * t);
                    let form = Form::wall(at(0.235), at(0.765), 0.012);
                    g.put(form, 0.95 * h - 0.59, 0.95 * h - 0.01, 0.0);
                }
            }
        }
    }
}

fn yard(map: &MapData, yi: usize, out: &mut Vec<Solid>) {
    let y = &map.yard_objects[yi];
    let o = &y.outline;
    if o.len() < 3 {
        return;
    }
    let (c, u, len, wid) = yard_axes(o);
    let (mid, h) = (centroid(o), y.height_m);
    let mut g = Parts { owner: Owner::Yard(yi as u32), c, u, base: map.yard_base(o), out };
    let round = (signed_area(o).abs() / std::f32::consts::PI).sqrt();
    match y.kind {
        YardKind::Patio | YardKind::Driveway | YardKind::GardenBed => {}
        YardKind::Pool if h > 0.5 => {
            g.put(Form::Poly(o.clone()), -1.0, h - 0.1, 0.0);
            let rim: Vec<Form> = (0..o.len()).map(|i| Form::wall(o[i], o[(i + 1) % o.len()], 0.08)).collect();
            for form in rim {
                g.put(form, -1.0, h + 0.02, 16.0);
            }
            let (a, b) = (o[0], o[1]);
            let k = if signed_area(o) < 0.0 { -1.0 } else { 1.0 };
            (g.c, g.u) = (along(a, sub(b, a), 0.5), unit(Vec2::new((b.x - a.x) * k, (b.y - a.y) * k)));
            for x in [-0.22, 0.22] {
                g.rod((x, 0.0, 0.5), (x, h + 0.1, 0.12), 0.02);
                g.rod((x, h + 0.1, 0.12), (x, h + 0.5, 0.06), 0.02);
                g.rod((x, h + 0.5, 0.06), (x, h + 0.5, -0.1), 0.02);
                g.rod((x, h + 0.5, -0.1), (x, 0.15, -0.3), 0.02);
            }
            for i in 1..5 {
                let t = i as f32 / 5.0;
                g.block((0.0, (h + 0.1) * t, 0.5 - 0.38 * t), (0.46, 0.03, 0.09));
            }
        }
        YardKind::Pool => {
            let mid = outset(o, 0.5 * POOL_RIM);
            let apron = outset(o, 0.5 * (POOL_RIM + POOL_APRON));
            for i in 0..mid.len() {
                let j = (i + 1) % mid.len();
                g.put(Form::wall(mid[i], mid[j], 0.5 * POOL_RIM), -1.0, h.max(0.08), NEVER);
                g.put(Form::wall(apron[i], apron[j], 0.5 * (POOL_APRON - POOL_RIM)), -1.0, 0.012, NEVER);
            }
            if len > 3.0 && wid > 2.0 {
                let top = h.max(0.08);
                for s in [-0.24, 0.24] {
                    g.rod((s, top, -0.5 * wid - 0.32), (s, top + 0.55, -0.5 * wid - 0.3), 0.025);
                    g.rod((s, top + 0.55, -0.5 * wid - 0.3), (s, top + 0.68, -0.5 * wid - 0.1), 0.025);
                    g.rod((s, top + 0.68, -0.5 * wid - 0.1), (s, top - 0.1, 0.2 - 0.5 * wid), 0.025);
                }
            }
        }
        YardKind::HotTub => {
            (g.c, g.u) = (mid, Vec2::new(1.0, 0.0));
            g.drum((0.0, 0.0), &[(round, -1.0, h - 0.08), (round + 0.03, h - 0.08, h)]);
            for (z, y) in [(0.34, 0.18), (0.14, 0.36)] {
                g.block((0.0, 0.5 * y, round + z), (0.7, y, 0.26));
            }
        }
        YardKind::Deck => {
            g.poly(o.clone(), -1.0, h);
            if h > 0.25 && !map.is_blocked(g.at(0.0, 0.5 * wid + 0.16)) {
                g.block((0.0, 0.25 * h, -0.5 * wid - 0.16), (1.4, 0.5 * h, 0.32));
            }
        }
        YardKind::RaisedBed => g.poly(outset(o, 0.015), -1.0, h),
        YardKind::Steps => {
            if o.len() == 4 {
                let n = y.step_count();
                let edge = |k: f32| (along(o[0], sub(o[3], o[0]), k), along(o[1], sub(o[2], o[1]), k));
                g.base = map.step_base(y);
                for k in 0..n {
                    let ((a, b), (d, e)) = (edge(k as f32 / n as f32), edge((k + 1) as f32 / n as f32));
                    g.poly(vec![a, b, e, d], -1.0, h * (k + 1) as f32 / n as f32);
                }
            }
        }
        YardKind::Shrub => {
            g.c = mid;
            let (r, h) = (round.max(0.2), h.max(0.3));
            for (lo, hi, k) in [(0.0, 0.17, 0.85), (0.17, 0.5, 1.0), (0.5, 0.67, 0.95), (0.67, 0.83, 0.8), (0.83, 1.0, 0.55)] {
                g.leaves(r * k, h * lo, h * hi);
            }
        }
        YardKind::Trampoline => {
            (g.c, g.u) = (mid, Vec2::new(1.0, 0.0));
            let (r, h) = (round, 0.9);
            let ring = |g: &Parts, r: f32| (0..16).map(|k| { let (s, c) = (k as f32 * std::f32::consts::TAU / 16.0).sin_cos(); g.at(r * c, r * s) }).collect::<Vec<_>>();
            let (edge, net) = (ring(&g, r * 0.98), ring(&g, r));
            g.poly(edge, h - 0.06, h + 0.03);
            for i in 0..16 {
                g.put(Form::wall(net[i], net[(i + 1) % 16], 0.015), h, h + 1.6, 0.0);
            }
            for i in 0..4 {
                let a = i as f32 * 0.5 * std::f32::consts::PI + 0.5;
                let p = |a: f32, y: f32, k: f32| (a.cos() * r * k, y, a.sin() * r * k);
                g.rod(p(a - 0.34, 0.04, 0.97), p(a, 0.04, 0.97), 0.03);
                g.rod(p(a, 0.04, 0.97), p(a + 0.34, 0.04, 0.97), 0.03);
                for s in [-0.36, 0.36] {
                    g.rod(p(a + s, 0.0, 0.97), p(a + s, h, 0.97), 0.025);
                    g.rod(p(a + s, h - 0.25, 1.0), p(a + s, h + 1.6, 1.0), 0.035);
                }
            }
            for z in [-0.16, 0.16] {
                g.rod((r + 0.32, 0.0, z), (r, h, z), 0.016);
            }
            for i in 1..4 {
                let t = i as f32 / 4.0;
                g.block((r + 0.32 * (1.0 - t), h * t, 0.0), (0.08, 0.02, 0.34));
            }
        }
        YardKind::PlaySet => {
            g.c = mid;
            let (x0, x1) = (-0.47 * len, 0.1 * len);
            for x in [x0, x1] {
                for z in [-0.42, 0.42] {
                    g.rod((x, 0.0, z * wid), (x, h, 0.0), 0.055);
                }
                g.block((x, 0.42 * h, 0.0), (0.05, 0.09, 0.5 * wid));
            }
            g.rod((x0 - 0.12, h, 0.0), (x1 + 0.1, h, 0.0), 0.06);
            for k in [0.3, 0.72] {
                let x = x0 + (x1 - x0) * k;
                g.block((x, 0.44, 0.0), (0.48, 0.05, 0.18));
                for s in [-0.2, 0.2] {
                    g.rod((x + s, 0.45, 0.0), (x + s, h, 0.0), 0.012);
                }
            }
            let (px, pw, deck) = (0.3 * len, 0.28 * len, 0.55 * h);
            for x in [-0.5, 0.5] {
                for z in [-0.34, 0.34] {
                    g.block((px + x * pw, 0.55 * h, z * wid), (0.09, 1.1 * h, 0.09));
                }
            }
            g.block((px, deck, 0.0), (pw + 0.1, 0.04, 0.69 * wid));
            g.block((px, deck + 0.45, -0.34 * wid), (pw, 0.08, 0.04));
            g.block((px + 0.5 * pw, deck + 0.45, 0.0), (0.04, 0.08, 0.68 * wid));
            for i in 0..5 {
                g.block((px + 0.5 * pw, deck + 0.24, (i as f32 - 2.0) * 0.14 * wid), (0.025, 0.42, 0.05));
            }
            for i in 0..4 {
                g.block((px + 0.5 * pw + 0.06, deck * (i as f32 + 0.6) / 4.0, 0.0), (0.05, 0.04, 0.4 * wid));
            }
            for s in [-1.0, 1.0] {
                for (k, y) in [(0.07, 0.3), (0.2, 0.17), (0.33, 0.04)] {
                    g.block((px, 1.1 * h + y, s * k * wid), (pw + 0.34, 0.12, 0.14 * wid));
                }
            }
            let end = 0.5 * wid + 0.75;
            let pts: Vec<(f32, f32)> = (0..=8).map(|i| { let t = i as f32 / 8.0; (deck + 0.02 - (deck - 0.16) * (t * t * (3.0 - 2.0 * t)), 0.34 * wid + (end - 0.34 * wid) * t) }).collect();
            g.c = g.at(px, 0.0);
            g.chute(&pts, 0.22);
        }
        YardKind::Woodpile => g.slab((0.0, 0.0), (0.5 * len + 0.01, 0.5 * wid), 0.0, (h / 0.2).ceil().clamp(1.0, 8.0) * 0.19 + 0.01),
        YardKind::Greenhouse => {
            let ridge = h.max(1.6);
            let eave = (ridge - wid * 0.3).max(ridge * 0.6);
            g.poly(o.clone(), -0.5, eave);
            let corner = |x: f32, t: f32| g.at(x * 0.5 * len, t * 0.5 * wid);
            g.roofed([corner(-1.0, -1.0), corner(1.0, -1.0), corner(1.0, 1.0), corner(-1.0, 1.0)], eave - 0.05, (eave, ridge), RoofForm::Gable);
        }
        YardKind::Bay => g.poly(outset(o, 0.07), -0.5, h + 0.14),
        YardKind::Porch => {
            let flip = porch_turned(map, mid, u);
            (g.c, g.u) = (mid, if flip { Vec2::new(-u.x, -u.y) } else { u });
            g.porch(len, wid, h, h + PORCH_HEAD, 0.0);
        }
        YardKind::Car => {
            super::car_solids(map, Owner::Yard(yi as u32), mid, car_front(map, mid, u), (len, wid), vary(mid.x, mid.y, yi as u32), out);
        }
    }
}

pub fn porch_turned(map: &MapData, mid: Vec2, u: Vec2) -> bool {
    let near = map.buildings.iter().min_by(|a, b| super::dist_to_boundary(&a.footprint, mid).total_cmp(&super::dist_to_boundary(&b.footprint, mid)));
    near.is_some_and(|b| { let d = sub(centroid(&b.footprint), mid); d.x * u.y - d.y * u.x > 0.0 })
}

fn building(map: &MapData, bi: usize, out: &mut Vec<Solid>) {
    let b = &map.buildings[bi];
    let mut g = Parts { owner: Owner::Building(bi as u32), c: Vec2::new(0.0, 0.0), u: Vec2::new(1.0, 0.0), base: 0.0, out };
    for p in super::roof_pieces(b, bi) {
        (g.c, g.u) = (p.at, Vec2::new(p.yaw.cos(), p.yaw.sin()));
        let (w, d) = (2.0 * p.half.x, 2.0 * p.half.y);
        match p.kind {
            super::PieceKind::Vent => g.drum((0.0, 0.0), &[(0.36 * w, p.lo, p.hi), (0.6 * w, p.hi + 0.07, p.hi + 0.16)]),
            super::PieceKind::Chimney => {
                g.slab((0.0, 0.0), (p.half.x, p.half.y), p.lo, p.hi);
                g.block((0.0, p.hi - 0.06, 0.0), (w + 0.08, 0.24, d + 0.08));
                let pots: &[f32] = if w > 0.7 { &[-0.25, 0.25] } else { &[0.0] };
                pots.iter().for_each(|x| g.drum((x * w, 0.0), &[(0.12, p.hi, p.hi + 0.4)]));
            }
            _ => g.slab((0.0, 0.0), (p.half.x, p.half.y), p.lo, p.hi + 0.04),
        }
    }
    if b.kind == BuildingKind::Greenhouse && b.roof_faces.is_empty() {
        return;
    }
    if let Some(r) = pitched_roof(b) {
        let edge = outset(&b.footprint, super::ROOF_OVERHANG);
        for (i, &p) in edge.iter().enumerate() {
            let q = edge[(i + 1) % edge.len()];
            let level = |t: f32| (r.height_at(along(p, sub(q, p), t)) - r.eave).abs() < 0.05;
            if (q.x - p.x).hypot(q.y - p.y) > 0.6 && level(0.25) && level(0.5) {
                g.put(Form::wall(p, q, GUTTER_HALF), r.eave, r.eave + 0.055, 200.0 * GUTTER_HALF);
            }
        }
        g.out.push(Solid { owner: g.owner, form: Form::Poly(edge), lo: r.eave - EAVE_THICK, hi: r.ridge, draped: false, stand_cm: NEVER, pass_cm: 0.0, roof: Some(Box::new(r)) });
    } else if b.roof_faces.is_empty() && b.roof.shape != RoofShape::Complex {
        let top = b.base_m + b.height;
        let over = outset(&b.footprint, PARAPET_OUT - 0.1);
        for i in 0..over.len() {
            g.put(Form::wall(over[i], over[(i + 1) % over.len()], 0.1), top - 0.2, top + PARAPET_RISE, 20.0);
        }
    }
    g.base = b.base_m;
    let riser = if super::era(b, map) == super::Era::Historic { 0.55 } else { 0.3 } + 0.045;
    let ways: Vec<Vec2> = map.interior_of(bi).into_iter().flat_map(|it| &it.passages).filter(|p| p.kind.is_entry()).map(|p| p.a).collect();
    for x in super::shop_slots(map, bi) {
        g.c = x.centre;
        g.u = x.along;
        let t = if x.out.x * -x.along.y + x.out.y * x.along.x > 0.0 { 1.0 } else { -1.0 };
        let (w, top) = (x.width.max(2.0), x.sign_y + 0.45);
        let doors: Vec<f32> = ways.iter().map(|p| sub(*p, x.centre)).filter(|d| dot(*d, x.out).abs() < 1.0).map(|d| dot(d, x.along)).collect();
        if !x.anchor && x.store.as_ref().is_some_and(|s| s.category.serves_food()) {
            let y = x.sign_y - if super::era(b, map) == super::Era::Historic { 0.44 } else { 0.53 };
            let u = g.u;
            g.c = Vec2::new(x.centre.x + x.out.x * 0.9, x.centre.y + x.out.y * 0.9);
            g.u = x.out;
            g.ramp((0.0, 0.0), (0.6, w * 0.5 - 0.15), y - 0.84, (y + 0.05, y - 0.55));
            (g.c, g.u) = (x.centre, u);
        }
        let mut band = |s: f32, half: f32, out: f32, hi: f32| {
            let mut runs = vec![(s - half, s + half)];
            for d in &doors {
                runs = runs.iter().flat_map(|&(a, b)| [(a, b.min(d - DOOR_CLEAR)), (a.max(d + DOOR_CLEAR), b)]).collect();
            }
            for (a, b) in runs.into_iter().filter(|r| r.1 - r.0 > 0.05) {
                g.slab(((a + b) * 0.5, t * out * 0.5), ((b - a) * 0.5, out * 0.5), 0.0, hi);
            }
        };
        if x.anchor {
            let pw = 10.0f32.min(w * 0.5);
            band(0.0, pw * 0.5, 3.07, x.sign_y + 1.3);
            for k in 0..4 {
                g.slab((pw * 0.5 + 2.0 + k as f32 * 0.8, t * 2.2), (0.025, 1.2), 0.0, 1.0);
            }
            continue;
        }
        let half = (w * 0.5 - 0.945) * 0.5;
        band(0.0, 0.585, DOOR_OUT, x.sign_y - 0.5);
        for side in [-1.0, 1.0] {
            band(side * (w * 0.5 - 0.16), 0.16, 0.14, top);
            band(side * (0.625 + half), half, 0.17, riser);
            band(side * (0.625 + half), half, DOOR_OUT, x.sign_y - 0.5);
        }
    }
    for f in super::front_of(map, bi) {
        g.u = f.u;
        g.c = f.a;
        if let Some((g0, g1)) = f.garage {
            g.block(((g0 + g1) * 0.5, 1.1, 0.03), (g1 - g0 + 0.3, 2.3, 0.1));
        }
        if let Some((c0, w, door, top)) = f.porch {
            g.c = f.at(c0, super::PORCH_DEEP * 0.5);
            g.porch(w, super::PORCH_DEEP, super::PORCH_FLOOR, top, door - c0);
            g.c = f.a;
        }
        if let Some(d) = f.unit {
            g.block((d, 0.05, 0.55), (1.0, 0.1, 1.0));
            g.block((d, 0.5, 0.55), (0.85, 0.84, 0.85));
        }
        for &(d, t0, t1, y0, y1) in &f.dormers {
            let (mid, half) = ((t0 + t1) * 0.5, (t1 - t0) * 0.5);
            g.slab((d, mid), (0.8, half), y0 - 0.2, y1);
            let corner = |x: f32, t: f32| g.at(d + x * 0.98, mid + t * (half + 0.2) - 0.1);
            g.roofed([corner(-1.0, -1.0), corner(-1.0, 1.0), corner(1.0, 1.0), corner(1.0, -1.0)], y1 - 0.1, (y1 - 0.08, y1 + 0.54), RoofForm::Gable);
        }
        if let Some((d, top)) = f.bay {
            g.poly(super::BAY.iter().map(|&(x, o)| f.at(d + x, o)).collect(), -0.5, top + 0.15);
            g.poly(super::BAY.iter().map(|&(x, o)| f.at(d + x * 0.6, o * 0.5)).collect(), top, top + 0.35);
        }
        let Some(door) = f.door else { continue };
        g.slab((door, -super::STEP_OUT), (super::STEP_HALF_ALONG, super::STEP_HALF_OUT), -0.5, super::STEP_TOP);
        let open = map.interior_of(bi).is_some_and(|it| it.passages.iter().any(|p| p.kind == super::PassageKind::OpenDoor && dist_seg(f.at(door, 0.0), p.a, p.b) < 1.0));
        if !open {
            g.slab((door, 0.0), (0.86, DOOR_OUT), -0.5, 2.4);
        }
    }
}

fn fence(map: &MapData, fi: usize, out: &mut Vec<Solid>) {
    let f = &map.fences[fi];
    let body = f.height - FENCE_CAP;
    let owner = Owner::Fence(fi as u32);
    let form = f.resolved_form();
    let masonry = matches!(f.material, FenceMaterial::Brick | FenceMaterial::Stone);
    let hedge = f.material == FenceMaterial::Hedge;
    let chain = form == BarrierForm::ChainLink;
    let mut put = |form: Form, lo: f32, hi: f32, stand_cm: f32, pass_cm: f32| {
        if hi - lo > 1e-3 {
            out.push(Solid { owner, form, lo, hi, draped: true, stand_cm, pass_cm, roof: None });
        }
    };
    let mut s_base = 0.0;
    for seg in f.points.windows(2) {
        let (a, b) = (seg[0], seg[1]);
        let len = (b.x - a.x).hypot(b.y - a.y);
        if len < 1e-3 {
            continue;
        }
        let at = |s: f32| along(a, sub(b, a), ((s - s_base) / len).clamp(0.0, 1.0));
        let chunks = (len / 25.0).ceil().max(1.0) as usize;
        for k in 0..chunks {
            let (sa, sb) = (s_base + len * k as f32 / chunks as f32, s_base + len * (k + 1) as f32 / chunks as f32);
            let mut cuts: Vec<_> = map.openings.iter().filter(|o| o.fence == fi as u32 && o.s1 > sa && o.s0 < sb).map(|o| (o.s0.max(sa), o.s1.min(sb), o)).collect();
            cuts.sort_by(|x, y| x.0.total_cmp(&y.0));
            let mut panel = |s0: f32, s1: f32, y0: f32, y1: f32| {
                if s1 - s0 < 1e-3 || y1 - y0 < 1e-3 {
                    return;
                }
                let low = if y0 <= 0.0 { -0.3 } else { y0 };
                let run = Form::wall(at(s0), at(s1), 0.0);
                let side = |p: Vec2, z: f32| Vec2::new(p.x + (b.y - a.y) / len * z, p.y - (b.x - a.x) / len * z);
                let strip = |half: f32| Form::wall(at(s0), at(s1), half);
                let mut y0 = y0;
                let mut lo = low;
                if let Some(base) = f.base {
                    put(strip(0.12), low, y1.min(base.height_m), 24.0, 0.0);
                    put(strip(0.145), base.height_m - 0.05, y1.min(base.height_m), 29.0, 0.0);
                    y0 = y0.max(base.height_m);
                    lo = y0;
                    if y1 <= y0 {
                        return;
                    }
                }
                let rails = |put: &mut dyn FnMut(Form, f32, f32, f32, f32), half: f32, z: f32| {
                    for (l, h) in f.horizontal_members() {
                        put(Form::wall(side(at(s0), z), side(at(s1), z), half), l.max(y0), h.min(y1), 200.0 * half, 0.0);
                    }
                };
                let pickets = |put: &mut dyn FnMut(Form, f32, f32, f32, f32), pitch: f32, half: Vec2| {
                    let n = ((s1 - s0) / pitch + if f.material == FenceMaterial::Wood { 0.5 } else { 0.0 }).floor().max(1.0) as i32;
                    let Form::Rect { u, .. } = run else { return };
                    for j in 0..n {
                        let c = at(s0 + (s1 - s0) * (j as f32 + 0.5) / n as f32);
                        put(Form::Rect { c, u, half }, lo, y1, 0.0, 0.0);
                    }
                };
                match form {
                    _ if hedge => {
                        let reach = |s: f32| if (s - s_base).abs() < 1e-3 || (s - s_base - len).abs() < 1e-3 { HEDGE_REACH } else { 0.0 };
                        let (u, r0, r1) = (unit(sub(b, a)), reach(s0), reach(s1));
                        let (p, q) = (along(at(s0), u, -r0), along(at(s1), u, r1));
                        let (top, half) = (y1.max(y0 + 0.3), hedge_half(y1.max(y0 + 0.3)));
                        put(Form::wall(p, q, half * 0.98), low, top - 0.06, 0.0, 0.0);
                        put(Form::wall(p, q, half * 0.6), y0, top, 0.0, 0.0);
                    }
                    BarrierForm::Rail | BarrierForm::Slat => rails(&mut put, 0.035, 0.0),
                    BarrierForm::ChainLink => put(strip(0.012), lo, y1, 0.0, f.upper_gap_cm()),
                    _ if masonry => put(strip(0.115), lo, y1, 22.0, 0.0),
                    _ if form == BarrierForm::Panel || f.material == FenceMaterial::Wood && f.upper_gap_cm() < 1.5 => {
                        let wood = f.material == FenceMaterial::Wood;
                        put(strip(if wood { 0.026 } else { 0.02 }), lo, y1, 6.0, 0.0);
                        if wood {
                            rails(&mut put, 0.0225, -0.035);
                        }
                    }
                    _ if f.material == FenceMaterial::Metal => {
                        rails(&mut put, 0.015, 0.0);
                        pickets(&mut put, f.upper_gap_cm() / 100.0 + 0.022, Vec2::new(0.011, 0.011));
                    }
                    _ => {
                        rails(&mut put, 0.0225, -0.035);
                        pickets(&mut put, f.upper_gap_cm() / 100.0 + 0.09, Vec2::new(0.045, 0.012));
                    }
                }
            };
            let mut cursor = sa;
            let mut solid_runs = Vec::new();
            let mut cap_runs = Vec::new();
            let mut cap_from = sa;
            let mut leaves = Vec::new();
            for &(c0, c1, o) in &cuts {
                if c0 > cursor {
                    panel(cursor, c0, 0.0, body);
                    solid_runs.push((cursor, c0));
                }
                let (lo, hi) = (o.bottom_cm / 100.0, (o.top_cm / 100.0).min(body));
                let gate = o.kind == OpeningKind::Gate || o.kind == OpeningKind::Hole && o.width_cm() >= 90.0 && o.bottom_cm < 1.0 && (masonry || f.material == FenceMaterial::Metal);
                if gate {
                    let (p, mut q) = (at(c0), at(c1));
                    let open = o.kind == OpeningKind::Gate && hi >= body - 0.05;
                    if open {
                        let (d, (sn, cs)) = (sub(q, p), GATE_SWING.sin_cos());
                        q = Vec2::new(p.x + d.x * cs - d.y * sn, p.y + d.x * sn + d.y * cs);
                    }
                    let foot = if open { 0.05 } else { hi };
                    leaves.push((p, q, foot, (f.height - 0.05).max(foot + 0.3)));
                } else if hi < body {
                    panel(c0, c1, hi, body);
                }
                panel(c0, c1, 0.0, lo);
                if o.top_cm / 100.0 >= body - 0.01 || gate {
                    cap_runs.push((cap_from, c0));
                    cap_from = c1.max(cap_from);
                }
                cursor = c1.max(cursor);
            }
            if sb > cursor {
                panel(cursor, sb, 0.0, body);
                solid_runs.push((cursor, sb));
            }
            cap_runs.push((cap_from, sb));
            let low_picket = f.material == FenceMaterial::Wood && form == BarrierForm::Picket && f.height < 1.35;
            let wood = f.material == FenceMaterial::Wood;
            for (p, q, lo, hi) in leaves {
                let (u, long) = (unit(sub(q, p)), (q.x - p.x).hypot(q.y - p.y) - 0.04);
                let shift = if wood { Vec2::new(u.y * -0.03, u.x * 0.03) } else { Vec2::default() };
                let on = |d: f32| along(p, u, 0.02 + d);
                let rails = if wood { vec![(lo + 0.14, 0.045), (hi - 0.16, 0.045)] } else { vec![(lo + 0.05, 0.02), ((lo + hi) * 0.5, 0.02), (hi - 0.04, 0.02)] };
                for (y, half) in rails {
                    put(Form::wall(along(on(0.0), shift, 1.0), along(on(long), shift, 1.0), 0.0175), y - half, y + half, 0.0, 0.0);
                }
                if wood && !low_picket || chain {
                    put(Form::wall(on(0.0), on(long), 0.012), lo, hi, 0.0, 0.0);
                    continue;
                }
                let n = if wood { (long / 0.12).round().max(2.0) } else { (long / 0.12).floor().max(1.0) };
                for j in 0..n as i32 {
                    put(Form::Rect { c: on(long * (j as f32 + 0.5) / n), u, half: Vec2::new(if wood { 0.0425 } else { 0.01 }, 0.01) }, lo, hi, 0.0, 0.0);
                }
            }
            if hedge {
                continue;
            }
            let wide = if masonry { 0.16 } else if chain || f.material == FenceMaterial::Metal { 0.025 } else { 0.05 };
            for (s0, s1) in cap_runs.into_iter().filter(|(s0, s1)| s1 - s0 > 1e-3 && !low_picket && !matches!(form, BarrierForm::Rail | BarrierForm::Slat)) {
                put(Form::wall(at(s0), at(s1), wide), body, f.height, f.top_width_cm, 0.0);
            }
            let half = match f.material {
                FenceMaterial::ChainLink => Vec2::new(0.03, 0.03),
                FenceMaterial::Metal => Vec2::new(0.03, 0.03),
                FenceMaterial::Brick | FenceMaterial::Stone => Vec2::new(PIER * 0.5, PIER * 0.5),
                _ => Vec2::new(0.05, 0.05),
            };
            let u = unit(sub(b, a));
            let off = if masonry || chain || f.material == FenceMaterial::Metal { 0.0 } else { -0.03 };
            let top = if masonry { f.height + 0.06 } else { f.height + 0.02 };
            let spacing = f.post_spacing();
            let posts = solid_runs.iter().flat_map(|&(s0, s1)| {
                let m = ((s1 - s0) / spacing).ceil().max(1.0) as i32;
                (0..=m).map(move |j| s0 + (s1 - s0) * j as f32 / m as f32)
            }).chain(cuts.iter().flat_map(|c| [c.0, c.1]));
            for s in posts {
                put(Form::Rect { c: along(at(s), Vec2::new(u.y, -u.x), off), u, half }, -0.3, top, if masonry { PIER * 100.0 } else { 0.0 }, 0.0);
                if masonry {
                    put(Form::Rect { c: at(s), u, half: Vec2::new(COPING * 0.5, COPING * 0.5) }, f.height + 0.055, f.height + 0.14, COPING * 100.0, 0.0);
                }
            }
        }
        s_base += len;
    }
}

fn bridges(map: &MapData, out: &mut Vec<Solid>) {
    for w in map.paths.iter().chain(&map.roads).chain(&map.alleys).chain(&map.railways).filter(|w| w.is_bridge()) {
        let half = w.width * 0.5;
        let mut run = 0.0;
        for seg in w.points.windows(2) {
            let (a, b) = (seg[0], seg[1]);
            let len = (b.x - a.x).hypot(b.y - a.y);
            if len < 1e-3 {
                continue;
            }
            let u = unit(sub(b, a));
            let k = (len / 0.5).ceil().max(1.0) as usize;
            for i in 0..k {
                let (s0, s1) = (len * i as f32 / k as f32, len * (i + 1) as f32 / k as f32);
                let (h0, h1) = (map.bridge_height(w, run + s0), map.bridge_height(w, run + s1));
                let mut g = Parts { owner: Owner::Bridge, c: along(a, u, (s0 + s1) * 0.5), u, base: 0.0, out: &mut *out };
                g.ramp((0.0, 0.0), ((s1 - s0) * 0.5 + 0.01, half), h0.min(h1) - 0.2, (h0, h1));
                for side in [-1.0f32, 1.0] {
                    let edge = |s: f32| along(along(a, u, s), Vec2::new(-u.y, u.x), side * half);
                    let mut put = |form: Form, lo: f32, hi: f32| out.push(Solid { owner: Owner::Bridge, form, lo, hi, draped: false, stand_cm: 7.0, pass_cm: 0.0, roof: None });
                    put(Form::Rect { c: edge(s0), u, half: Vec2::new(0.03, 0.03) }, h0 - 0.1, h0 + 1.1);
                    for y in [0.55, 1.1] {
                        put(Form::wall(edge(s0), edge(s1), 0.035), h0.min(h1) + y - 0.035, h0.max(h1) + y + 0.035);
                    }
                }
            }
            run += len;
        }
    }
}

impl MapData {
    pub fn solids(&self) -> Vec<Solid> {
        type Make = fn(&MapData, usize, &mut Vec<Solid>);
        let makes: [(usize, Make); 5] = [(self.buildings.len(), building), (self.fences.len(), fence), (self.walls.len(), retaining_wall), (self.props.len(), prop), (self.yard_objects.len(), yard)];
        let jobs: Vec<(usize, Make)> = makes.into_iter().flat_map(|(n, make)| (0..n).map(move |i| (i, make))).collect();
        let mut out: Vec<Solid> = crate::par::map(&jobs, |&(i, make)| {
            let mut out = Vec::new();
            make(self, i, &mut out);
            out
        }).into_iter().flatten().collect();
        for (i, t) in self.things.iter().enumerate() {
            thing_solids(i as u32, t, self.thing_base(t), false, &mut out);
        }
        for (i, d) in self.drainpipes.iter().enumerate() {
            let b = &self.buildings[d.building as usize];
            let (q, _) = super::nearest_on_boundary(&b.footprint, d.pos);
            let inside = point_in_polygon(d.pos, &b.footprint);
            let n = unit(if inside { sub(q, d.pos) } else { sub(d.pos, q) });
            let r = d.diameter_cm / 200.0;
            let mut g = Parts { owner: Owner::Pipe(i as u32), c: along(d.pos, n, r + 0.02), u: n, base: b.base_m, out: &mut out };
            g.disc((0.0, 0.0), r + 0.02, -0.5, d.top_m);
        }
        bridges(self, &mut out);
        out
    }
}
