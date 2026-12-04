use area::geom::seg_intersect;
use area::grid::SpatialGrid;
use sim::map::{dist_seg, point_in_polygon, BuildingKind, MapData, OpeningKind, PassageKind, RoomKind, Vec2, YardKind};

pub const CELL: f32 = 0.5;
pub const DRIVE: u8 = 1;
pub const BUILDING: u8 = 2;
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
    pub fn at(&self, p: Vec2) -> u8 {
        self.cell(p).map_or(DRIVE | ROAD, |i| self.bits[i])
    }
    pub fn drivable(&self, p: Vec2) -> bool {
        self.at(p) & DRIVE != 0
    }
    fn stamp(&mut self, lo: Vec2, hi: Vec2, set: u8, clear: u8, inside: &dyn Fn(Vec2) -> bool) {
        let (x0, y0) = (((lo.x / CELL).floor() as i32).max(0), ((lo.y / CELL).floor() as i32).max(0));
        let (x1, y1) = (((hi.x / CELL).ceil() as i32).min(self.w - 1), ((hi.y / CELL).ceil() as i32).min(self.h - 1));
        for y in y0..=y1 {
            for x in x0..=x1 {
                let c = Vec2::new((x as f32 + 0.5) * CELL, (y as f32 + 0.5) * CELL);
                if inside(c) {
                    let i = (y * self.w + x) as usize;
                    self.bits[i] = (self.bits[i] & !clear) | set;
                }
            }
        }
    }
    pub fn build(m: &MapData) -> Ground {
        let (w, h) = ((m.width / CELL).ceil() as i32, (m.height / CELL).ceil() as i32);
        let mut g = Ground { w, h, bits: vec![0; (w * h) as usize] };
        let ways = m.roads.iter().map(|r| (r, r.width * 0.5 + 0.3)).chain(m.alleys.iter().map(|r| (r, r.width * 0.5 + 0.6)));
        for (r, half) in ways {
            for s in r.points.windows(2) {
                let (lo, hi) = sim::map::bbox(s);
                let pad = Vec2::new(half, half);
                g.stamp(lo - pad, hi + pad, DRIVE | ROAD, 0, &|c| dist_seg(c, s[0], s[1]) <= half);
            }
        }
        for y in m.yard_objects.iter().filter(|y| y.kind == YardKind::Driveway) {
            let (lo, hi) = sim::map::bbox(&y.outline);
            let pad = Vec2::new(0.4, 0.4);
            let o = &y.outline;
            g.stamp(lo - pad, hi + pad, DRIVE, 0, &|c| point_in_polygon(c, o) || sim::map::dist_to_boundary(o, c) < 0.4);
        }
        for a in m.areas.iter().filter(|a| a.kind.lot() || a.kind.carriage()) {
            let (lo, hi) = sim::map::bbox(&a.polygon);
            g.stamp(lo, hi, if a.kind.carriage() { DRIVE | ROAD } else { DRIVE }, 0, &|c| a.contains(c));
        }
        for b in &m.buildings {
            let (lo, hi) = sim::map::bbox(&b.footprint);
            let o = &b.footprint;
            let bit = if b.kind == BuildingKind::Garage { DRIVE } else { BUILDING };
            g.stamp(lo, hi, bit, 0, &|c| point_in_polygon(c, o) && !b.holes.iter().any(|h| point_in_polygon(c, h)));
        }
        for it in &m.interiors {
            let Some(b) = m.buildings.get(it.building as usize) else { continue };
            let bi = it.building as usize;
            let not_other = |c: Vec2| !m.buildings.iter().enumerate().any(|(j, ob)| j != bi && point_in_polygon(c, &ob.footprint));
            for rm in it.rooms.iter().filter(|r| r.kind == RoomKind::GarageBay) {
                let (lo, hi) = sim::map::bbox(&rm.outline);
                let pad = Vec2::new(0.35, 0.35);
                let o = &rm.outline;
                g.stamp(lo - pad, hi + pad, DRIVE, BUILDING, &|c| {
                    (point_in_polygon(c, o) || sim::map::dist_to_boundary(o, c) < 0.35) && point_in_polygon(c, &b.footprint)
                });
            }
            for p in it.passages.iter().filter(|p| p.kind == PassageKind::GarageDoorGap) {
                let (out, inn) = if !point_in_polygon(p.a, &b.footprint) { (p.a, p.b) } else { (p.b, p.a) };
                let dir = (out - inn).norm();
                let throat_a = inn - dir * 1.4;
                let throat_b = out + dir * 1.2;
                let hw = p.half_width_m.max(1.2);
                let (lo, hi) = sim::map::bbox(&[throat_a, throat_b]);
                let pad = Vec2::new(hw + 0.5, hw + 0.5);
                g.stamp(lo - pad, hi + pad, DRIVE, BUILDING, &|c| dist_seg(c, throat_a, throat_b) <= hw && not_other(c));
            }
        }
        g
    }
}

pub struct Fences {
    grid: SpatialGrid<(u32, Vec2, Vec2, f32)>,
}

impl Fences {
    pub fn new(m: &MapData) -> Fences {
        let mut grid = SpatialGrid::from_size(m.width.max(1.0), m.height.max(1.0), 5.0);
        for (fi, f) in m.fences.iter().enumerate() {
            let mut s = 0.0;
            for w in f.points.windows(2) {
                grid.insert_segment(w[0], w[1], 1.0, (fi as u32, w[0], w[1], s));
                s += w[0].dist(w[1]);
            }
        }
        Fences { grid }
    }
    pub fn near(&self, p: Vec2) -> &[(u32, Vec2, Vec2, f32)] {
        if self.grid.is_empty() { return &[] }
        &self.grid.cells[self.grid.bounds.slot(p)]
    }
}

pub fn opening_at(m: &MapData, fence: u32, s: f32, min_w: f32) -> Option<OpeningKind> {
    m.openings
        .iter()
        .find(|o| o.fence == fence && o.s0 - 0.05 <= s && s <= o.s1 + 0.05 && o.s1 - o.s0 >= min_w && o.human_passable(m.fences[fence as usize].height))
        .map(|o| o.kind)
}

pub fn measure(m: &MapData, g: &Ground, f: &Fences, line: &[Vec2]) -> (f32, f32, usize) {
    let r = measure_at(m, g, f, line);
    (r.0, r.1, r.2)
}

pub fn measure_at(m: &MapData, g: &Ground, f: &Fences, line: &[Vec2]) -> (f32, f32, usize, Option<Vec2>) {
    let (mut lawn, mut inside, mut crossings) = (0.0f32, 0.0f32, 0usize);
    let mut first: Option<Vec2> = None;
    for w in line.windows(2) {
        let len = w[0].dist(w[1]);
        let k = (len / 0.25).ceil().max(1.0) as usize;
        for j in 0..k {
            let q = w[0].lerp(w[1], (j as f32 + 0.5) / k as f32);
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
            let a0 = w[0].lerp(w[1], j as f32 / pieces as f32);
            let a1 = w[0].lerp(w[1], (j + 1) as f32 / pieces as f32);
            for &(fi, f0, f1, s0) in f.near(a0).iter().chain(f.near(a1)) {
                if let Some((_, u)) = seg_intersect(a0, a1, f0, f1) {
                    let s = s0 + u * f0.dist(f1);
                    let key = (fi, (s * 2.0) as i32);
                    if seen.contains(&key) {
                        continue;
                    }
                    seen.push(key);
                    if opening_at(m, fi, s, 2.0).is_none() {
                        crossings += 1;
                        first.get_or_insert(f0.lerp(f1, u));
                    }
                }
            }
        }
    }
    (lawn, inside, crossings, first)
}
