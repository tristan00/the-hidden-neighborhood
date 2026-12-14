//! Where a filled object may stand: not inside a building, not on a carriageway, not in front of a
//! door, not on another object. `place`, `lot` and `street` ask before they add anything and record
//! what they add, so nothing filled overlaps. Values in `defs/fill/check.toml`.

use crate::common::{inside, line, outer, p};
use map::defs;
use map::gx::{self, SegIndex, P};
use map::schema::Map;
use serde::Deserialize;
use std::collections::BTreeMap;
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
    boxes: Buckets,
    road: SegIndex,
    half: Vec<[f64; 2]>,
    lines: Vec<Vec<P>>,
    doors: Vec<(P, P, f64)>,
    objs: Buckets,
    taken: Vec<(P, f64)>,
    paths: Vec<Vec<P>>,
    path_boxes: Buckets,
}

/// items by grid cell
struct Buckets {
    cell: f64,
    map: BTreeMap<(i64, i64), Vec<usize>>,
}

impl Buckets {
    fn new(cell: f64) -> Self {
        Buckets { cell, map: BTreeMap::new() }
    }
    fn key(&self, x: f64, y: f64) -> (i64, i64) {
        ((x / self.cell).floor() as i64, (y / self.cell).floor() as i64)
    }
    fn add(&mut self, lo: P, hi: P, i: usize) {
        let (a, b) = (self.key(lo.x, lo.y), self.key(hi.x, hi.y));
        for x in a.0..=b.0 {
            for y in a.1..=b.1 {
                self.map.entry((x, y)).or_default().push(i);
            }
        }
    }
    fn near(&self, q: P, r: f64) -> Vec<usize> {
        let (a, b) = (self.key(q.x - r, q.y - r), self.key(q.x + r, q.y + r));
        let mut v = vec![];
        for x in a.0..=b.0 {
            for y in a.1..=b.1 {
                if let Some(s) = self.map.get(&(x, y)) {
                    v.extend(s);
                }
            }
        }
        v.sort();
        v.dedup();
        v
    }
}

impl Check {
    pub fn new(m: &Map) -> Self {
        let d = def();
        let mut c = Check { walls: SegIndex::new(), rings: vec![], boxes: Buckets::new(d.cell), road: SegIndex::new(), half: vec![], lines: vec![], doors: vec![], objs: Buckets::new(d.cell), taken: vec![], paths: vec![], path_boxes: Buckets::new(d.cell) };
        for b in &m.buildings {
            let r = outer(b);
            if r.len() < 3 {
                continue;
            }
            let i = c.rings.len();
            c.walls.add_line(&r, i);
            let (lo, hi) = r.iter().fold((r[0], r[0]), |(lo, hi), q| (P { x: lo.x.min(q.x), y: lo.y.min(q.y) }, P { x: hi.x.max(q.x), y: hi.y.max(q.y) }));
            c.boxes.add(lo, hi, i);
            c.rings.push(r);
            for dr in &b.doors {
                c.doors.push((p(dr.p), p(dr.dir), dr.width));
            }
        }
        // a bridge's deck is in the air: what stands on the ground under it is not on its carriageway
        for (i, s) in m.streets.iter().enumerate() {
            let l = if s.bridge { vec![] } else { line(&s.line) };
            c.road.add_line(&l, i);
            c.lines.push(l);
            c.half.push(s.half);
        }
        for s in m.surfaces.iter().filter(|s| d.keep_clear.contains(&s.kind)) {
            for r in &s.rings {
                let r = line(r);
                if r.len() < 3 {
                    continue;
                }
                let (lo, hi) = r.iter().fold((r[0], r[0]), |(lo, hi), q| (P { x: lo.x.min(q.x), y: lo.y.min(q.y) }, P { x: hi.x.max(q.x), y: hi.y.max(q.y) }));
                c.path_boxes.add(lo, hi, c.paths.len());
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
        self.walls.near(q, r + d.margin).is_some() || self.boxes.near(q, 0.0).into_iter().any(|i| inside(q, &self.rings[i]))
    }

    /// whether a spot is on a carriageway
    pub fn on_carriageway(&self, q: P, r: f64) -> bool {
        let d = def();
        let reach = self.half.iter().map(|h| h[0].max(h[1])).fold(0.0, f64::max) + r + d.margin;
        self.road.tags_near(q, reach).into_iter().any(|i| {
            self.lines[i].windows(2).any(|w| {
                let (a, b) = (w[0], w[1]);
                let (c, _) = gx::seg_closest(q, a, b);
                let side = if gx::cross(gx::sub(b, a), gx::sub(q, a)) > 0.0 { 0 } else { 1 };
                gx::dist(q, c) < self.half[i][side] + r + d.margin
            })
        })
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
        if self.doors.iter().any(|&(a, n, w)| {
            let v = gx::sub(q, a);
            let out = gx::dot(v, n);
            out > -r && out < d.door_depth + r && gx::cross(n, v).abs() < w * 0.5 + d.door_side + r
        }) {
            return Some(Fault::Door);
        }
        if self.path_boxes.near(q, r).into_iter().any(|i| inside(q, &self.paths[i]) || gx::line_dist(q, &self.paths[i]) < r) {
            return Some(Fault::Path);
        }
        self.overlaps(q, r).then_some(Fault::Object)
    }

    /// whether a spot of radius r touches anything already recorded
    pub fn overlaps(&self, q: P, r: f64) -> bool {
        let reach = r + self.taken.iter().map(|t| t.1).fold(0.0, f64::max);
        self.objs.near(q, reach).into_iter().any(|i| gx::dist(q, self.taken[i].0) < r + self.taken[i].1)
    }

    /// whether a line (a fence, a walk) of half-width r crosses a building or a carriageway
    pub fn line_fault(&self, l: &[P], r: f64, step: f64) -> Option<Fault> {
        for w in l.windows(2) {
            let n = (gx::dist(w[0], w[1]) / step).ceil().max(1.0) as usize;
            for k in 0..=n {
                let q = gx::lerp(w[0], w[1], k as f64 / n as f64);
                if self.boxes.near(q, 0.0).into_iter().any(|i| inside(q, &self.rings[i])) || self.walls.near(q, r).is_some() {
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

#[cfg(test)]
mod tests {
    use super::*;
    use map::schema::{Building, Street};

    #[test]
    fn check_refuses_buildings_carriageways_doors_and_overlaps() {
        map::defs::init(&map::defs::test_root());
        let mut m = Map::default();
        let sq = vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0], [0.0, 0.0]];
        let mut b = Building { rings: vec![sq], ..Default::default() };
        b.doors.push(map::schema::Door { p: [5.0, 0.0], dir: [0.0, -1.0], width: 1.0, height: 2.0, kind: "door".into(), inferred: false, filled_by: String::new() });
        m.buildings.push(b);
        m.streets.push(Street { line: vec![[-50.0, -20.0], [50.0, -20.0]], half: [3.0, 3.0], ..Default::default() });
        let mut c = Check::new(&m);
        assert_eq!(c.fault(P { x: 5.0, y: 5.0 }, 0.3), Some(Fault::Building));
        assert_eq!(c.fault(P { x: 0.0, y: -20.5 }, 0.3), Some(Fault::Carriageway));
        assert_eq!(c.fault(P { x: 5.0, y: -0.6 - def().margin }, 0.1), Some(Fault::Door));
        let free = P { x: 20.0, y: 5.0 };
        assert_eq!(c.claim(free, 0.5), Ok(()));
        assert_eq!(c.fault(P { x: 20.6, y: 5.0 }, 0.5), Some(Fault::Object));
        assert!(c.line_fault(&[P { x: -5.0, y: 5.0 }, P { x: 15.0, y: 5.0 }], 0.1, 1.0).is_some());
    }
}
