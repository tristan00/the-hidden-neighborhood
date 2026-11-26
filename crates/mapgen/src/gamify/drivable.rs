//! Where a car may go, on a 0.5 m raster: carriageways with their verge and sidewalk (a car crosses them to reach a
//! drive), alleys, driveways, paving and garages are drivable; other buildings are buildings; everything else (lawn,
//! beds, footpaths) is not. Fence lines a car would cross are found from the fences themselves. Phase 2 checks every
//! planned drive against it (a car never leaves it) and `mapgen audit` measures the plan with it.

use std::collections::HashMap;

use sim::map::{dist_seg, point_in_polygon, AreaKind, BuildingKind, MapData, OpeningKind, Vec2, YardKind};

/// Raster cell size, metres.
pub const CELL: f32 = 0.5;
pub const DRIVE: u8 = 1;
pub const BUILDING: u8 = 2;
/// A carriageway or alley (with its verge and sidewalk): where a drive joins the street network.
pub const ROAD: u8 = 4;

pub struct Ground {
    pub w: i32,
    pub h: i32,
    pub bits: Vec<u8>,
}

impl Ground {
    pub fn cell(&self, p: Vec2) -> Option<usize> {
        let (x, y) = ((p.x / CELL).floor() as i32, (p.y / CELL).floor() as i32);
        (x >= 0 && y >= 0 && x < self.w && y < self.h).then(|| (y * self.w + x) as usize)
    }
    /// The bits at `p` (off the map counts as road: drives leave the map by road).
    pub fn at(&self, p: Vec2) -> u8 {
        self.cell(p).map_or(DRIVE | ROAD, |i| self.bits[i])
    }
    pub fn drivable(&self, p: Vec2) -> bool {
        let b = self.at(p);
        b & DRIVE != 0
    }
    fn stamp(&mut self, lo: Vec2, hi: Vec2, bit: u8, inside: &dyn Fn(Vec2) -> bool) {
        let (x0, y0) = (((lo.x / CELL).floor() as i32).max(0), ((lo.y / CELL).floor() as i32).max(0));
        let (x1, y1) = (((hi.x / CELL).ceil() as i32).min(self.w - 1), ((hi.y / CELL).ceil() as i32).min(self.h - 1));
        for y in y0..=y1 {
            for x in x0..=x1 {
                let c = Vec2::new((x as f32 + 0.5) * CELL, (y as f32 + 0.5) * CELL);
                if inside(c) {
                    self.bits[(y * self.w + x) as usize] |= bit;
                }
            }
        }
    }
    pub fn build(m: &MapData) -> Ground {
        let (w, h) = ((m.width / CELL).ceil() as i32, (m.height / CELL).ceil() as i32);
        let mut g = Ground { w, h, bits: vec![0; (w * h) as usize] };
        let ways = m.roads.iter().map(|r| (r, r.outer_half() + 0.3)).chain(m.alleys.iter().map(|r| (r, r.width * 0.5 + 0.6)));
        for (r, half) in ways {
            for s in r.points.windows(2) {
                let lo = Vec2::new(s[0].x.min(s[1].x) - half, s[0].y.min(s[1].y) - half);
                let hi = Vec2::new(s[0].x.max(s[1].x) + half, s[0].y.max(s[1].y) + half);
                g.stamp(lo, hi, DRIVE | ROAD, &|c| dist_seg(c, s[0], s[1]) <= half);
            }
        }
        for y in m.yard_objects.iter().filter(|y| y.kind == YardKind::Driveway) {
            let (lo, hi) = sim::map::bbox(&y.outline);
            let o = &y.outline;
            g.stamp(Vec2::new(lo.x - 0.4, lo.y - 0.4), Vec2::new(hi.x + 0.4, hi.y + 0.4), DRIVE, &|c| point_in_polygon(c, o) || sim::map::dist_to_boundary(o, c) < 0.4);
        }
        for a in m.areas.iter().filter(|a| a.kind == AreaKind::Paved) {
            let (lo, hi) = sim::map::bbox(&a.polygon);
            let o = &a.polygon;
            g.stamp(lo, hi, DRIVE, &|c| point_in_polygon(c, o));
        }
        for b in &m.buildings {
            let (lo, hi) = sim::map::bbox(&b.footprint);
            let o = &b.footprint;
            let bit = if b.kind == BuildingKind::Garage { DRIVE } else { BUILDING };
            g.stamp(lo, hi, bit, &|c| point_in_polygon(c, o));
        }
        g
    }
}

/// Fence segments bucketed on a 5 m grid: (fence, segment start, segment end, distance along the fence at start).
pub struct Fences {
    buckets: HashMap<(i32, i32), Vec<(u32, Vec2, Vec2, f32)>>,
}

impl Fences {
    pub fn new(m: &MapData) -> Fences {
        let mut buckets: HashMap<(i32, i32), Vec<(u32, Vec2, Vec2, f32)>> = HashMap::new();
        for (fi, f) in m.fences.iter().enumerate() {
            let mut s = 0.0;
            for w in f.points.windows(2) {
                let (lo, hi) = (Vec2::new(w[0].x.min(w[1].x) - 1.0, w[0].y.min(w[1].y) - 1.0), Vec2::new(w[0].x.max(w[1].x) + 1.0, w[0].y.max(w[1].y) + 1.0));
                for i in (lo.x / 5.0).floor() as i32..=(hi.x / 5.0).floor() as i32 {
                    for j in (lo.y / 5.0).floor() as i32..=(hi.y / 5.0).floor() as i32 {
                        buckets.entry((i, j)).or_default().push((fi as u32, w[0], w[1], s));
                    }
                }
                s += (w[1].x - w[0].x).hypot(w[1].y - w[0].y);
            }
        }
        Fences { buckets }
    }
    pub fn near(&self, p: Vec2) -> &[(u32, Vec2, Vec2, f32)] {
        self.buckets.get(&((p.x / 5.0).floor() as i32, (p.y / 5.0).floor() as i32)).map_or(&[], |v| v.as_slice())
    }
}

/// The opening at `s` metres along fence `fence` at least `min_w` wide that a person (or car) passes at ground level:
/// a gate, a missing panel, a wide gap.
pub fn opening_at(m: &MapData, fence: u32, s: f32, min_w: f32) -> Option<OpeningKind> {
    m.openings
        .iter()
        .find(|o| o.fence == fence && o.s0 - 0.05 <= s && s <= o.s1 + 0.05 && o.s1 - o.s0 >= min_w && o.bottom_cm < 10.0 && (o.kind != OpeningKind::Hole || o.top_cm >= 80.0))
        .map(|o| o.kind)
}

/// Where segment a-b crosses segment c-d: the fraction along c-d.
pub fn seg_cross(a: Vec2, b: Vec2, c: Vec2, d: Vec2) -> Option<f32> {
    let r = Vec2::new(b.x - a.x, b.y - a.y);
    let s = Vec2::new(d.x - c.x, d.y - c.y);
    let den = r.x * s.y - r.y * s.x;
    if den.abs() < 1e-9 {
        return None;
    }
    let t = ((c.x - a.x) * s.y - (c.y - a.y) * s.x) / den;
    let u = ((c.x - a.x) * r.y - (c.y - a.y) * r.x) / den;
    ((0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u)).then_some(u)
}

/// What a line driven from point to point meets: (metres over lawn or path, metres through buildings, fence lines
/// crossed where no opening 2 m wide lets a car through).
pub fn measure(m: &MapData, g: &Ground, f: &Fences, line: &[Vec2]) -> (f32, f32, usize) {
    let r = measure_at(m, g, f, line);
    (r.0, r.1, r.2)
}

/// As [`measure`], with the first place the line leaves the drivable ground or crosses a fence.
pub fn measure_at(m: &MapData, g: &Ground, f: &Fences, line: &[Vec2]) -> (f32, f32, usize, Option<Vec2>) {
    let (mut lawn, mut inside, mut crossings) = (0.0f32, 0.0f32, 0usize);
    let mut first: Option<Vec2> = None;
    for w in line.windows(2) {
        let len = (w[1].x - w[0].x).hypot(w[1].y - w[0].y);
        let k = (len / 0.25).ceil().max(1.0) as usize;
        for j in 0..k {
            let t = (j as f32 + 0.5) / k as f32;
            let q = Vec2::new(w[0].x + (w[1].x - w[0].x) * t, w[0].y + (w[1].y - w[0].y) * t);
            let bits = g.at(q);
            if bits & DRIVE == 0 {
                first.get_or_insert(q);
                if bits & BUILDING != 0 {
                    inside += len / k as f32;
                } else {
                    lawn += len / k as f32;
                }
            }
        }
        let pieces = (len / 2.0).ceil().max(1.0) as usize;
        let mut seen: Vec<(u32, i32)> = Vec::new();
        for j in 0..pieces {
            let (t0, t1) = (j as f32 / pieces as f32, (j + 1) as f32 / pieces as f32);
            let a0 = Vec2::new(w[0].x + (w[1].x - w[0].x) * t0, w[0].y + (w[1].y - w[0].y) * t0);
            let a1 = Vec2::new(w[0].x + (w[1].x - w[0].x) * t1, w[0].y + (w[1].y - w[0].y) * t1);
            for &(fi, f0, f1, s0) in f.near(a0).iter().chain(f.near(a1)) {
                if let Some(u) = seg_cross(a0, a1, f0, f1) {
                    let s = s0 + u * (f1.x - f0.x).hypot(f1.y - f0.y);
                    let key = (fi, (s * 2.0) as i32);
                    if seen.contains(&key) {
                        continue;
                    }
                    seen.push(key);
                    if opening_at(m, fi, s, 2.0).is_none() {
                        crossings += 1;
                        first.get_or_insert(Vec2::new(f0.x + (f1.x - f0.x) * u, f0.y + (f1.y - f0.y) * u));
                    }
                }
            }
        }
    }
    (lawn, inside, crossings, first)
}
