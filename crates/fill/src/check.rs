//! Where a filled object may stand: not inside a building, not on a carriageway, not in front of a
//! door, not on another object. `place`, `lot` and `street` ask before they add anything and record
//! what they add, so nothing filled overlaps. Values in `defs/fill/check.toml`.

use crate::common::{inside, line, p, FastMap};
use map::defs;
use map::gx::{self, SegIndex, P};
use map::schema::Map;
use serde::Deserialize;
use std::sync::OnceLock;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    /// a filled object keeps this far (m) from walls and the carriageway's edge
    pub margin: f64,
    /// the clear space (m) kept in front of a door, out from the wall
    pub door_depth: f64,
    /// and its width beyond the door leaf on each side (m)
    pub door_side: f64,
    /// radius (m) an observed prop or a tree trunk takes when nothing states its size
    pub object_radius: f64,
    /// bucket size (m) of the object index
    pub cell: f64,
    /// surface kinds kept clear: the ways people walk and drive to doors (nothing filled stands on them)
    pub keep_clear: Vec<String>,
}

static D: OnceLock<Def> = OnceLock::new();
pub fn def() -> &'static Def {
    defs::once(&D, "fill/check")
}

/// why a spot is refused
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fault {
    Building,
    Carriageway,
    Door,
    Path,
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
    path_bbs: Vec<(P, P)>,
    path_boxes: Buckets,
}

/// items by grid cell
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
            path_bbs: vec![],
            path_boxes: Buckets::new(d.cell),
        };
        for b in &m.buildings {
            // register every exterior polygon of multi-ring buildings (handling holes cleanly)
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
            for dr in &b.doors {
                let a = p(dr.p);
                let pad = d.door_depth + dr.width * 0.5 + d.door_side;
                let di = c.doors.len();
                c.doors.push((a, p(dr.dir), dr.width));
                c.door_boxes.add(P { x: a.x - pad, y: a.y - pad }, P { x: a.x + pad, y: a.y + pad }, di);
            }
        }
        // a bridge's deck is in the air: what stands on the ground under it is not on its carriageway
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
                c.path_bbs.push((lo, hi));
                c.paths.push(r);
            }
        }
        for o in &m.props {
            c.take(p(o.p), d.object_radius);
        }
        for t in &m.trees {
            c.take(p(t.p), d.object_radius);
        }
        c
    }

    /// whether a spot of radius r is inside or against a building
    pub fn in_building(&self, q: P, r: f64) -> bool {
        let d = def();
        self.walls.near(q, r + d.margin).is_some()
            || self.boxes.any_near(q, 0.0, |i| {
                let (lo, hi) = self.ring_bbs[i];
                q.x >= lo.x && q.x <= hi.x && q.y >= lo.y && q.y <= hi.y && inside(q, &self.rings[i])
            })
    }

    /// whether a spot is on a carriageway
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

    /// the first rule a spot of radius r breaks, if any
    pub fn fault(&self, q: P, r: f64) -> Option<Fault> {
        let d = def();
        if self.in_building(q, r) {
            return Some(Fault::Building);
        }
        if self.on_carriageway(q, r) {
            return Some(Fault::Carriageway);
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
            let (lo, hi) = self.path_bbs[i];
            q.x + r >= lo.x && q.x - r <= hi.x && q.y + r >= lo.y && q.y - r <= hi.y && (inside(q, &self.paths[i]) || gx::line_dist(q, &self.paths[i]) < r)
        }) {
            return Some(Fault::Path);
        }
        self.overlaps(q, r).then_some(Fault::Object)
    }

    /// whether a spot of radius r touches anything already recorded
    pub fn overlaps(&self, q: P, r: f64) -> bool {
        // each taken item (p, tr) is already filed in every cell overlapping [p - tr, p + tr], so
        // querying cells overlapping [q - r, q + r] is guaranteed to hit any overlapping item
        self.objs.any_near(q, r, |i| {
            let (p, tr) = self.taken[i];
            let lim = r + tr;
            let dx = q.x - p.x;
            let dy = q.y - p.y;
            dx * dx + dy * dy < lim * lim
        })
    }

    /// whether a line (a fence, a walk) of half-width r crosses a building or a carriageway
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

    /// record a spot as taken
    pub fn take(&mut self, q: P, r: f64) {
        let i = self.taken.len();
        self.taken.push((q, r));
        self.objs.add(P { x: q.x - r, y: q.y - r }, P { x: q.x + r, y: q.y + r }, i);
    }

    /// ask, and record when free
    pub fn claim(&mut self, q: P, r: f64) -> Result<(), Fault> {
        match self.fault(q, r) {
            Some(f) => Err(f),
            None => {
                self.take(q, r);
                Ok(())
            }
        }
    }
}
