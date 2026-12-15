//! What is underfoot at a point: the map's surface there (the smallest surface outline holding the
//! point, so a patio inside a lot is the patio), filed in cells for lookup.

use crate::geom::{self, Pt};
use map::schema::Map;

struct RingEntry {
    ring: Vec<Pt>,
    bb: [f64; 4],
    area: f64,
    kind: String,
    step_db: f64,
}

pub struct Surfaces {
    rings: Vec<RingEntry>,
    inv_cell: f64,
    origin: Pt,
    n: [usize; 2],
    cells: Vec<Vec<u32>>,
}

impl Surfaces {
    pub fn new(map: &Map) -> Surfaces {
        let surf_db = &crate::senses::def().sound.surface;
        let rings: Vec<RingEntry> = map
            .surfaces
            .iter()
            .filter_map(|s| s.rings.first().map(|r| (geom::open_ring(r), s)))
            .filter(|(r, _)| r.len() >= 3)
            .map(|(ring, s)| {
                let (lo, hi) = geom::bbox(ring.iter());
                let area = geom::ring_area(&ring).abs();
                let step_db = surf_db.get(&s.kind).copied().unwrap_or(0.0);
                RingEntry { ring, bb: [lo[0], lo[1], hi[0], hi[1]], area, kind: s.kind.clone(), step_db }
            })
            .collect();
        let cell = crate::body::def().cell_m;
        let inv_cell = 1.0 / cell;
        let half = map.meta.half_size.max(cell);
        let origin = [-half, -half];
        let side = ((half * 2.0) * inv_cell).ceil() as usize + 1;
        let mut cells = vec![vec![]; side * side];
        for (k, entry) in rings.iter().enumerate() {
            let bb = entry.bb;
            let c = |v: f64, o: f64| (((v - o) * inv_cell).floor().max(0.0) as usize).min(side - 1);
            for j in c(bb[1], origin[1])..=c(bb[3], origin[1]) {
                for i in c(bb[0], origin[0])..=c(bb[2], origin[0]) {
                    cells[j * side + i].push(k as u32);
                }
            }
        }
        // sort each cell's candidate rings by ascending area (breaking ties by original index)
        // so queries return on the first matching ring instead of testing huge background polygons
        for bucket in &mut cells {
            if bucket.len() > 1 {
                bucket.sort_unstable_by(|&a, &b| rings[a as usize].area.total_cmp(&rings[b as usize].area).then(a.cmp(&b)));
            }
        }
        Surfaces { rings, inv_cell, origin, n: [side, side], cells }
    }

    #[inline]
    fn find(&self, p: Pt) -> Option<&RingEntry> {
        let i = (p[0] - self.origin[0]) * self.inv_cell;
        let j = (p[1] - self.origin[1]) * self.inv_cell;
        if i < 0.0 || j < 0.0 || i as usize >= self.n[0] || j as usize >= self.n[1] {
            return None;
        }
        for &k in &self.cells[j as usize * self.n[0] + i as usize] {
            let e = &self.rings[k as usize];
            if p[0] >= e.bb[0] && p[0] <= e.bb[2] && p[1] >= e.bb[1] && p[1] <= e.bb[3] && geom::inside(p, &e.ring) {
                return Some(e);
            }
        }
        None
    }

    /// the surface kind at p, empty where none is mapped
    pub fn at(&self, p: Pt) -> &str {
        self.find(p).map_or("", |e| e.kind.as_str())
    }

    /// precomputed footstep sound offset (dB) of the surface at p (0.0 where none/default)
    #[inline]
    pub fn step_db_at(&self, p: Pt) -> f64 {
        self.find(p).map_or(0.0, |e| e.step_db)
    }
}
