use crate::common::{inside, line, p, FastMap};
use map::defs;
use map::gx::{self, SegIndex, P};
use map::schema::Map;
use serde::Deserialize;
use std::sync::OnceLock;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    pub margin: f64,
    pub door_depth: f64,
    pub door_side: f64,
    pub object_radius: f64,
    pub cell: f64,
    pub keep_clear: Vec<String>,
}

static D: OnceLock<Def> = OnceLock::new();
pub fn def() -> &'static Def {
    defs::once(&D, "fill/check")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fault {
    Building,
    Carriageway,
    Door,
    Path,
    Barrier,
    Water,
    Object,
}

pub struct Check {
    walls: SegIndex,
    rings: Vec<Vec<P>>,
    ring_bbs: Vec<(P, P)>,
    boxes: Buckets,
    road: SegIndex,
    half: Vec<[f64; 2]>,
    max_half: f64,
    lines: Vec<Vec<P>>,
    doors: Vec<(P, P, f64)>,
    door_boxes: Buckets,
    objs: Buckets,
    taken: Vec<(P, f64)>,
    paths: Vec<Vec<P>>,
    path_walk: Vec<bool>,
    path_bbs: Vec<(P, P)>,
    path_boxes: Buckets,
    barriers: SegIndex,
    barrier_half: Vec<f64>,
    max_barrier: f64,
    waters: Vec<Vec<P>>,
    water_bbs: Vec<(P, P)>,
    water_boxes: Buckets,
}

struct Buckets {
    inv_cell: f64,
    map: FastMap<(i64, i64), Vec<usize>>,
}

impl Buckets {
    fn new(cell: f64) -> Self {
        Buckets { inv_cell: 1.0 / cell, map: FastMap::default() }
    }
    #[inline]
    fn key(&self, x: f64, y: f64) -> (i64, i64) {
        ((x * self.inv_cell).floor() as i64, (y * self.inv_cell).floor() as i64)
    }
    fn add(&mut self, lo: P, hi: P, i: usize) {
        let (a, b) = (self.key(lo.x, lo.y), self.key(hi.x, hi.y));
        for x in a.0..=b.0 {
            for y in a.1..=b.1 {
                self.map.entry((x, y)).or_default().push(i);
            }
        }
    }
    fn any_near(&self, q: P, r: f64, mut f: impl FnMut(usize) -> bool) -> bool {
        let (a, b) = (self.key(q.x - r, q.y - r), self.key(q.x + r, q.y + r));
        for x in a.0..=b.0 {
            for y in a.1..=b.1 {
                if let Some(s) = self.map.get(&(x, y)) {
                    for &i in s {
                        if f(i) {
                            return true;
                        }
                    }
                }
            }
        }
        false
    }
}

impl Check {
    pub fn new(m: &Map) -> Self {
        let d = def();
        let mut c = Check {
            walls: SegIndex::new(),
            rings: vec![],
            ring_bbs: vec![],
            boxes: Buckets::new(d.cell),
            road: SegIndex::new(),
            half: vec![],
            max_half: 0.0,
            lines: vec![],
            doors: vec![],
            door_boxes: Buckets::new(d.cell),
            objs: Buckets::new(d.cell),
            taken: vec![],
            paths: vec![],
            path_walk: vec![],
            path_bbs: vec![],
            path_boxes: Buckets::new(d.cell),
            barriers: SegIndex::new(),
            barrier_half: vec![],
            max_barrier: 0.0,
            waters: vec![],
            water_bbs: vec![],
            water_boxes: Buckets::new(d.cell),
        };
        let add_solid_ring = |c: &mut Check, r: Vec<P>| {
            if r.len() < 3 {
                return;
            }
            let i = c.rings.len();
            c.walls.add_line(&r, i);
            let (lo, hi) = r.iter().fold((r[0], r[0]), |(lo, hi), q| (P { x: lo.x.min(q.x), y: lo.y.min(q.y) }, P { x: hi.x.max(q.x), y: hi.y.max(q.y) }));
            c.boxes.add(lo, hi, i);
            c.ring_bbs.push((lo, hi));
            c.rings.push(r);
        };
        for b in &m.buildings {
            for pg in gx::poly_of(&b.rings).0 {
                let r = pg.exterior().0.clone();
                if r.len() < 3 {
                    continue;
                }
                let i = c.rings.len();
                c.walls.add_line(&r, i);
                for hole in pg.interiors() {
                    if hole.0.len() >= 3 {
                        c.walls.add_line(&hole.0, i);
                    }
                }
                let (lo, hi) = r.iter().fold((r[0], r[0]), |(lo, hi), q| (P { x: lo.x.min(q.x), y: lo.y.min(q.y) }, P { x: hi.x.max(q.x), y: hi.y.max(q.y) }));
                c.boxes.add(lo, hi, i);
                c.ring_bbs.push((lo, hi));
                c.rings.push(r);
            }
            for e in &b.elements {
                let footprint = matches!(e.kind.as_str(), "porch" | "steps" | "bay_window" | "loading_dock" | "vestibule")
                    || (e.z < 1.5 && e.size[0] > 0.25 && e.size[1] > 0.25);
                if footprint && e.size[0] > 0.05 && e.size[1] > 0.05 {
                    let dir = gx::norm(p(e.dir));
                    if gx::len(dir) > 0.0 {
                        let center = gx::add(p(e.p), gx::mul(dir, e.size[1] * 0.5));
                        let ring = line(&crate::common::rect(center, dir, e.size[0], e.size[1]));
                        add_solid_ring(&mut c, ring);
                    }
                }
            }
            for dr in &b.doors {
                let a = p(dr.p);
                let pad = d.door_depth + dr.width * 0.5 + d.door_side;
                let di = c.doors.len();
                c.doors.push((a, p(dr.dir), dr.width));
                c.door_boxes.add(P { x: a.x - pad, y: a.y - pad }, P { x: a.x + pad, y: a.y + pad }, di);
            }
        }
        for (i, s) in m.streets.iter().enumerate() {
            let l = if s.bridge { vec![] } else { line(&s.line) };
            c.road.add_line(&l, i);
            c.lines.push(l);
            c.half.push(s.half);
            c.max_half = c.max_half.max(s.half[0].max(s.half[1]));
        }
        for s in m.surfaces.iter().filter(|s| d.keep_clear.contains(&s.kind)) {
            for r in &s.rings {
                let r = line(r);
                if r.len() < 3 {
                    continue;
                }
                let (lo, hi) = r.iter().fold((r[0], r[0]), |(lo, hi), q| (P { x: lo.x.min(q.x), y: lo.y.min(q.y) }, P { x: hi.x.max(q.x), y: hi.y.max(q.y) }));
                c.path_boxes.add(lo, hi, c.paths.len());
                c.path_walk.push(matches!(s.kind.as_str(), "walk" | "concrete"));
                c.path_bbs.push((lo, hi));
                c.paths.push(r);
            }
        }
        for (i, br) in m.barriers.iter().enumerate() {
            let l = line(&br.line);
            if l.len() >= 2 {
                let half_t = br.thickness.unwrap_or(0.2).max(0.12) * 0.5;
                c.barriers.add_line(&l, i);
                c.barrier_half.push(half_t);
                c.max_barrier = c.max_barrier.max(half_t);
            } else {
                c.barrier_half.push(0.0);
            }
        }
        let add_water = |c: &mut Check, r: Vec<P>| {
            if r.len() < 3 {
                return;
            }
            let (lo, hi) = r.iter().fold((r[0], r[0]), |(lo, hi), q| (P { x: lo.x.min(q.x), y: lo.y.min(q.y) }, P { x: hi.x.max(q.x), y: hi.y.max(q.y) }));
            c.water_boxes.add(lo, hi, c.waters.len());
            c.water_bbs.push((lo, hi));
            c.waters.push(r);
        };
        for w in &m.water {
            for r in &w.rings {
                add_water(&mut c, line(r));
            }
        }
        for s in m.surfaces.iter().filter(|s| matches!(s.kind.as_str(), "water" | "pool" | "hot_tub")) {
            for r in &s.rings {
                add_water(&mut c, line(r));
            }
        }
        for o in &m.props {
            c.take(p(o.p), d.object_radius);
        }
        for sh in &m.shrubs {
            if let Some(r) = sh.rings.first().filter(|r| !r.is_empty()) {
                let n = r.len() as f64;
                let cx = r.iter().map(|q| q[0]).sum::<f64>() / n;
                let cy = r.iter().map(|q| q[1]).sum::<f64>() / n;
                c.take(P { x: cx, y: cy }, 0.55);
            }
        }
        for t in &m.trees {
            c.take(p(t.p), d.object_radius);
        }
        reserve_yard_corridors(m, &mut c);
        c
    }

    pub fn add_path(&mut self, poly: &geo::MultiPolygon, walk: bool) {
        for pg in &poly.0 {
            let r = pg.exterior().0.clone();
            if r.len() < 3 {
                continue;
            }
            let (lo, hi) = r.iter().fold((r[0], r[0]), |(lo, hi), q| (P { x: lo.x.min(q.x), y: lo.y.min(q.y) }, P { x: hi.x.max(q.x), y: hi.y.max(q.y) }));
            self.path_boxes.add(lo, hi, self.paths.len());
            self.path_walk.push(walk);
            self.path_bbs.push((lo, hi));
            self.paths.push(r);
        }
    }

    pub fn in_building(&self, q: P, r: f64) -> bool {
        let d = def();
        self.walls.near(q, r + d.margin).is_some()
            || self.boxes.any_near(q, 0.0, |i| {
                let (lo, hi) = self.ring_bbs[i];
                q.x >= lo.x && q.x <= hi.x && q.y >= lo.y && q.y <= hi.y && inside(q, &self.rings[i])
            })
    }

    pub fn on_carriageway(&self, q: P, r: f64) -> bool {
        let d = def();
        let reach = self.max_half + r + d.margin;
        let mut hit = false;
        self.road.for_each_near(q, reach, |a, b, i| {
            if hit {
                return;
            }
            let (c, _) = gx::seg_closest(q, a, b);
            let side = if gx::cross(gx::sub(b, a), gx::sub(q, a)) > 0.0 { 0 } else { 1 };
            if gx::dist(q, c) < self.half[i][side] + r + d.margin {
                hit = true;
            }
        });
        hit
    }

    pub fn on_barrier(&self, q: P, r: f64) -> bool {
        let d = def();
        let reach = self.max_barrier + r + d.margin;
        let mut hit = false;
        self.barriers.for_each_near(q, reach, |a, b, i| {
            if hit {
                return;
            }
            if gx::seg_dist(q, a, b) < self.barrier_half[i] + r + d.margin {
                hit = true;
            }
        });
        hit
    }

    pub fn in_water(&self, q: P, r: f64) -> bool {
        let d = def();
        let pad = r + d.margin;
        self.water_boxes.any_near(q, pad, |i| {
            let (lo, hi) = self.water_bbs[i];
            q.x + pad >= lo.x && q.x - pad <= hi.x && q.y + pad >= lo.y && q.y - pad <= hi.y && (inside(q, &self.waters[i]) || gx::line_dist(q, &self.waters[i]) < pad)
        })
    }

    pub fn fault(&self, q: P, r: f64) -> Option<Fault> {
        self.fault_with(q, r, false)
    }
    pub fn fault_with(&self, q: P, r: f64, allow_walk: bool) -> Option<Fault> {
        let d = def();
        if self.in_building(q, r) {
            return Some(Fault::Building);
        }
        if self.on_carriageway(q, r) {
            return Some(Fault::Carriageway);
        }
        if self.on_barrier(q, r) {
            return Some(Fault::Barrier);
        }
        if self.in_water(q, r) {
            return Some(Fault::Water);
        }
        if self.door_boxes.any_near(q, r * 1.5, |i| {
            let (a, n, w) = self.doors[i];
            let v = gx::sub(q, a);
            let out = gx::dot(v, n);
            out > -r && out < d.door_depth + r && gx::cross(n, v).abs() < w * 0.5 + d.door_side + r
        }) {
            return Some(Fault::Door);
        }
        if self.path_boxes.any_near(q, r, |i| {
            if allow_walk && self.path_walk[i] {
                return false;
            }
            let (lo, hi) = self.path_bbs[i];
            q.x + r >= lo.x && q.x - r <= hi.x && q.y + r >= lo.y && q.y - r <= hi.y && (inside(q, &self.paths[i]) || gx::line_dist(q, &self.paths[i]) < r)
        }) {
            return Some(Fault::Path);
        }
        self.overlaps(q, r).then_some(Fault::Object)
    }

    pub fn overlaps(&self, q: P, r: f64) -> bool {
        self.objs.any_near(q, r, |i| {
            let (p, tr) = self.taken[i];
            let lim = r + tr;
            let dx = q.x - p.x;
            let dy = q.y - p.y;
            dx * dx + dy * dy < lim * lim
        })
    }

    pub fn line_fault(&self, l: &[P], r: f64, step: f64) -> Option<Fault> {
        for w in l.windows(2) {
            let n = (gx::dist(w[0], w[1]) / step).ceil().max(1.0) as usize;
            for k in 0..=n {
                let q = gx::lerp(w[0], w[1], k as f64 / n as f64);
                if self.boxes.any_near(q, 0.0, |i| {
                    let (lo, hi) = self.ring_bbs[i];
                    q.x >= lo.x && q.x <= hi.x && q.y >= lo.y && q.y <= hi.y && inside(q, &self.rings[i])
                }) || self.walls.near(q, r).is_some()
                {
                    return Some(Fault::Building);
                }
                if self.on_carriageway(q, r) {
                    return Some(Fault::Carriageway);
                }
            }
        }
        None
    }

    pub fn take(&mut self, q: P, r: f64) {
        let i = self.taken.len();
        self.taken.push((q, r));
        self.objs.add(P { x: q.x - r, y: q.y - r }, P { x: q.x + r, y: q.y + r }, i);
    }

    pub fn claim(&mut self, q: P, r: f64) -> Result<(), Fault> {
        self.claim_with(q, r, false)
    }
    pub fn claim_with(&mut self, q: P, r: f64, allow_walk: bool) -> Result<(), Fault> {
        match self.fault_with(q, r, allow_walk) {
            Some(f) => Err(f),
            None => {
                self.take(q, r);
                Ok(())
            }
        }
    }
}

fn seg_clear(a: P, b: P, c: &Check) -> bool {
    let n = (gx::dist(a, b) / 0.45).ceil().max(1.0) as usize;
    (1..n).all(|k| {
        let q = gx::lerp(a, b, k as f64 / n as f64);
        !c.in_building(q, 0.22) && !c.on_barrier(q, 0.18) && !c.in_water(q, 0.22)
    })
}

fn route_yard(a: P, b: P, house_bb: Option<(P, P)>, c: &Check) -> Vec<P> {
    if seg_clear(a, b, c) {
        return vec![a, b];
    }
    let Some((lo, hi)) = house_bb else { return vec![] };
    let pad = 0.9;
    let corners = [
        P { x: lo.x - pad, y: lo.y - pad },
        P { x: hi.x + pad, y: lo.y - pad },
        P { x: hi.x + pad, y: hi.y + pad },
        P { x: lo.x - pad, y: hi.y + pad },
    ];
    let mut best: Option<(f64, Vec<P>)> = None;
    for &c0 in &corners {
        if seg_clear(a, c0, c) && seg_clear(c0, b, c) {
            let l = gx::dist(a, c0) + gx::dist(c0, b);
            if best.as_ref().is_none_or(|x| l < x.0) {
                best = Some((l, vec![a, c0, b]));
            }
        }
    }
    if best.is_none() {
        for i in 0..4 {
            for j in [1, 3] {
                let c0 = corners[i];
                let c1 = corners[(i + j) % 4];
                if seg_clear(a, c0, c) && seg_clear(c0, c1, c) && seg_clear(c1, b, c) {
                    let l = gx::dist(a, c0) + gx::dist(c0, c1) + gx::dist(c1, b);
                    if best.as_ref().is_none_or(|x| l < x.0) {
                        best = Some((l, vec![a, c0, c1, b]));
                    }
                }
            }
        }
    }
    best.map(|x| x.1).unwrap_or_default()
}

fn reserve_yard_corridors(m: &Map, c: &mut Check) {
    for (li, lot) in m.lots.iter().enumerate() {
        let Some(hi) = lot.house.and_then(|id| m.buildings.iter().position(|b| b.id == id)).or_else(|| lot.buildings.first().copied()) else {
            continue;
        };
        let hb = &m.buildings[hi];
        if hb.doors.is_empty() {
            continue;
        }
        let house_bb = hb.rings.first().and_then(|r| {
            let pts = line(r);
            (!pts.is_empty()).then(|| pts.iter().fold((pts[0], pts[0]), |(lo, hi), q| (P { x: lo.x.min(q.x), y: lo.y.min(q.y) }, P { x: hi.x.max(q.x), y: hi.y.max(q.y) })))
        });
        let door_pt = |dr: &map::schema::Door| gx::add(p(dr.p), gx::mul(gx::norm(p(dr.dir)), 0.55));
        let front = hb.doors.iter().find(|d| matches!(d.kind.as_str(), "front" | "shop" | "main" | "entrance" | "default" | "")).or_else(|| hb.doors.first()).map(door_pt);
        let back = hb.doors.iter().find(|d| matches!(d.kind.as_str(), "back" | "garden" | "rear" | "side")).map(door_pt);
        let drive = front.and_then(|fp| {
            m.surfaces
                .iter()
                .filter(|s| s.kind == "driveway" && s.lot == Some(li))
                .flat_map(|s| s.rings.iter())
                .map(|r| gx::line_closest(fp, &line(r)).0)
                .min_by(|x, y| gx::dist(fp, *x).total_cmp(&gx::dist(fp, *y)))
        });
        let mut links = vec![];
        if let (Some(f), Some(d)) = (front, drive) {
            if gx::dist(f, d) > 0.8 && gx::dist(f, d) < 25.0 {
                links.push((f, d));
            }
        }
        if let (Some(f), Some(b)) = (front, back) {
            if gx::dist(f, b) > 0.8 && gx::dist(f, b) < 35.0 {
                links.push((f, b));
            }
        }
        for &oi in lot.buildings.iter().filter(|&&bi| bi != hi) {
            let ob = &m.buildings[oi];
            let op = ob.doors.first().map(door_pt).or_else(|| ob.rings.first().map(|r| crate::common::centroid(&line(r))));
            if let (Some(src), Some(dst)) = (back.or(front), op) {
                if gx::dist(src, dst) > 0.8 && gx::dist(src, dst) < 30.0 {
                    links.push((src, dst));
                }
            }
        }
        for (a, b) in links {
            let path = route_yard(a, b, house_bb, c);
            if path.len() >= 2 {
                c.add_path(&gx::strip(&path, 0.42, 0.42), false);
            }
        }
    }
}
