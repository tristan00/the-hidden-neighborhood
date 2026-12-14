//! What is underfoot at a point: the map's surface there (the smallest surface outline holding the
//! point, so a patio inside a lot is the patio), filed in cells for lookup.

use crate::geom::{self, Pt};
use map::schema::Map;

pub struct Surfaces {
    rings: Vec<(Vec<Pt>, f64, String)>,
    cell: f64,
    origin: Pt,
    n: [usize; 2],
    cells: Vec<Vec<u32>>,
}

impl Surfaces {
    pub fn new(map: &Map) -> Surfaces {
        let rings: Vec<(Vec<Pt>, f64, String)> = map
            .surfaces
            .iter()
            .filter_map(|s| s.rings.first().map(|r| geom::open_ring(r)))
            .zip(map.surfaces.iter())
            .filter(|(r, _)| r.len() >= 3)
            .map(|(r, s)| {
                let a = geom::ring_area(&r).abs();
                (r, a, s.kind.clone())
            })
            .collect();
        let cell = crate::body::def().cell_m;
        let half = map.meta.half_size.max(cell);
        let origin = [-half, -half];
        let side = ((half * 2.0) / cell).ceil() as usize + 1;
        let mut cells = vec![vec![]; side * side];
        for (k, (r, _, _)) in rings.iter().enumerate() {
            let (lo, hi) = geom::bbox(r.iter());
            let c = |v: f64, o: f64| (((v - o) / cell).floor().max(0.0) as usize).min(side - 1);
            for j in c(lo[1], origin[1])..=c(hi[1], origin[1]) {
                for i in c(lo[0], origin[0])..=c(hi[0], origin[0]) {
                    cells[j * side + i].push(k as u32);
                }
            }
        }
        Surfaces { rings, cell, origin, n: [side, side], cells }
    }

    /// the surface kind at p, empty where none is mapped
    pub fn at(&self, p: Pt) -> &str {
        let i = (p[0] - self.origin[0]) / self.cell;
        let j = (p[1] - self.origin[1]) / self.cell;
        if i < 0.0 || j < 0.0 || i as usize >= self.n[0] || j as usize >= self.n[1] {
            return "";
        }
        let mut best: Option<(f64, &str)> = None;
        for k in &self.cells[j as usize * self.n[0] + i as usize] {
            let (r, a, kind) = &self.rings[*k as usize];
            if best.is_none_or(|(ba, _)| *a < ba) && geom::inside(p, r) {
                best = Some((*a, kind));
            }
        }
        best.map_or("", |b| b.1)
    }
}
