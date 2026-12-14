//! The ground with its steps (VEG122): the terrain grid interpolates across every cell, so a
//! retaining wall's drop is smeared over a cell. Where a retaining wall crosses a cell, the ground
//! on each side of the wall is taken from that cell's nodes on the same side only, so the step
//! stays at the wall.

use crate::gx::{self, P};
use crate::schema::{Map, Pt, Terrain};

/// the barrier kind whose line is a step in the ground (defs/concepts/barrier.toml)
pub const RETAINING: &str = "retaining_wall";

/// the ground of a map: its terrain and the retaining walls' segments
#[derive(Clone, Debug)]
pub struct Ground {
    pub terrain: Terrain,
    steps: Vec<[P; 2]>,
}

fn pt(q: Pt) -> P {
    P { x: q[0], y: q[1] }
}

impl Ground {
    pub fn new(map: &Map) -> Option<Ground> {
        let terrain = map.terrain.clone()?;
        let steps = map.barriers.iter().filter(|b| b.kind == RETAINING).flat_map(|b| b.line.windows(2).map(|w| [pt(w[0]), pt(w[1])]).collect::<Vec<_>>()).collect();
        Some(Ground { terrain, steps })
    }

    /// the ground's height at p: the terrain's, except in a cell a retaining wall crosses, where
    /// it is the mean of that cell's nodes on p's side of the wall
    pub fn at(&self, p: Pt) -> f64 {
        let t = &self.terrain;
        if t.nx < 2 || t.ny < 2 {
            return t.at(p);
        }
        let fx = ((p[0] - t.x0) / t.cell).clamp(0.0, (t.nx - 1) as f64);
        let fy = ((p[1] - t.y0) / t.cell).clamp(0.0, (t.ny - 1) as f64);
        let (i, j) = ((fx as usize).min(t.nx - 2), (fy as usize).min(t.ny - 2));
        let node = |a: usize, b: usize| (P { x: t.x0 + a as f64 * t.cell, y: t.y0 + b as f64 * t.cell }, t.z[b * t.nx + a] as f64);
        let corners = [node(i, j), node(i + 1, j), node(i + 1, j + 1), node(i, j + 1)];
        let q = pt(p);
        // a wall that separates two of the cell's corners crosses it
        let wall = self.steps.iter().find(|s| {
            let side = |c: P| gx::cross(gx::sub(s[1], s[0]), gx::sub(c, s[0])) > 0.0;
            let first = side(corners[0].0);
            corners.iter().any(|c| side(c.0) != first) && (0..4).any(|k| gx::seg_cross(corners[k].0, corners[(k + 1) % 4].0, s[0], s[1]).is_some())
        });
        let Some(s) = wall else { return t.at(p) };
        let side = |c: P| gx::cross(gx::sub(s[1], s[0]), gx::sub(c, s[0])) > 0.0;
        let mine: Vec<f64> = corners.iter().filter(|c| side(c.0) == side(q)).map(|c| c.1).collect();
        if mine.is_empty() {
            return t.at(p);
        }
        mine.iter().sum::<f64>() / mine.len() as f64
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::Barrier;

    #[test]
    fn the_step_stays_at_the_wall() {
        crate::defs::init(&crate::defs::test_root());
        // nodes 2 m apart; ground 0 south of y = 1 and 1.5 north of it, a wall along y = 1
        let z = vec![0.0, 0.0, 0.0, 1.5, 1.5, 1.5, 1.5, 1.5, 1.5];
        let mut map = Map { terrain: Some(Terrain { cell: 2.0, x0: 0.0, y0: 0.0, nx: 3, ny: 3, datum: 0.0, z, filled: vec![] }), ..Default::default() };
        map.barriers.push(Barrier { kind: RETAINING.into(), line: vec![[-1.0, 1.0], [5.0, 1.0]], ..Default::default() });
        let g = Ground::new(&map).unwrap();
        assert!((g.at([1.0, 0.9]) - 0.0).abs() < 1e-9, "low side keeps the low ground");
        assert!((g.at([1.0, 1.1]) - 1.5).abs() < 1e-9, "high side keeps the high ground");
        // the plain terrain smears it
        assert!(map.terrain.as_ref().unwrap().at([1.0, 1.1]) < 1.0);
    }
}
