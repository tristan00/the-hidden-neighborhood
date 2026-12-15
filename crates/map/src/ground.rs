//! The ground with its steps (VEG122): the terrain grid interpolates across every cell, so a
//! retaining wall's drop is smeared over a cell. Where a retaining wall crosses a cell, the ground
//! on each side of the wall is taken from that cell's nodes on the same side only, so the step
//! stays at the wall.

use crate::gx::{self, GridMap, P};
use crate::schema::{Map, Pt, Terrain};

/// the barrier kind whose line is a step in the ground (defs/concepts/barrier.toml)
pub const RETAINING: &str = "retaining_wall";

/// the ground of a map: its terrain and the retaining walls' segments
#[derive(Clone, Debug)]
pub struct Ground {
    pub terrain: Terrain,
    steps: Vec<[P; 2]>,
    /// sparse map from terrain cell index `j * nx + i` to the first retaining-wall segment crossing it
    step_cells: GridMap<usize, usize>,
}

fn pt(q: Pt) -> P {
    P { x: q[0], y: q[1] }
}

impl Ground {
    pub fn new(map: &Map) -> Option<Ground> {
        let terrain = map.terrain.clone()?;
        let steps: Vec<[P; 2]> = map.barriers.iter().filter(|b| b.kind == RETAINING).flat_map(|b| b.line.windows(2).map(|w| [pt(w[0]), pt(w[1])]).collect::<Vec<_>>()).collect();
        let mut step_cells = GridMap::default();
        if !steps.is_empty() && terrain.nx >= 2 && terrain.ny >= 2 {
            let t = &terrain;
            let inv = 1.0 / t.cell;
            let max_i = t.nx - 2;
            let max_j = t.ny - 2;
            for (si, s) in steps.iter().enumerate() {
                let x0 = s[0].x.min(s[1].x);
                let x1 = s[0].x.max(s[1].x);
                let y0 = s[0].y.min(s[1].y);
                let y1 = s[0].y.max(s[1].y);
                let i0 = (((x0 - t.x0) * inv).floor().max(0.0) as usize).min(max_i);
                let i1 = (((x1 - t.x0) * inv).floor().max(0.0) as usize).min(max_i);
                let j0 = (((y0 - t.y0) * inv).floor().max(0.0) as usize).min(max_j);
                let j1 = (((y1 - t.y0) * inv).floor().max(0.0) as usize).min(max_j);
                let d = gx::sub(s[1], s[0]);
                for j in j0..=j1 {
                    let cy0 = t.y0 + j as f64 * t.cell;
                    let cy1 = cy0 + t.cell;
                    for i in i0..=i1 {
                        let cell_id = j * t.nx + i;
                        if step_cells.contains_key(&cell_id) {
                            continue;
                        }
                        let cx0 = t.x0 + i as f64 * t.cell;
                        let cx1 = cx0 + t.cell;
                        let corners = [P { x: cx0, y: cy0 }, P { x: cx1, y: cy0 }, P { x: cx1, y: cy1 }, P { x: cx0, y: cy1 }];
                        let side = |c: P| gx::cross(d, gx::sub(c, s[0])) > 0.0;
                        let first = side(corners[0]);
                        if corners.iter().any(|&c| side(c) != first) && (0..4).any(|k| gx::seg_cross(corners[k], corners[(k + 1) % 4], s[0], s[1]).is_some()) {
                            step_cells.insert(cell_id, si);
                        }
                    }
                }
            }
        }
        Some(Ground { terrain, steps, step_cells })
    }

    /// the ground's height at p: the terrain's, except in a cell a retaining wall crosses, where
    /// it is the mean of that cell's nodes on p's side of the wall
    #[inline]
    pub fn at(&self, p: Pt) -> f64 {
        let t = &self.terrain;
        if self.step_cells.is_empty() || t.nx < 2 || t.ny < 2 {
            return t.at(p);
        }
        let fx = ((p[0] - t.x0) / t.cell).clamp(0.0, (t.nx - 1) as f64);
        let fy = ((p[1] - t.y0) / t.cell).clamp(0.0, (t.ny - 1) as f64);
        let (i, j) = ((fx as usize).min(t.nx - 2), (fy as usize).min(t.ny - 2));
        let Some(&si) = self.step_cells.get(&(j * t.nx + i)) else {
            return t.at(p);
        };
        let s = &self.steps[si];
        let node = |a: usize, b: usize| (P { x: t.x0 + a as f64 * t.cell, y: t.y0 + b as f64 * t.cell }, t.z[b * t.nx + a] as f64);
        let corners = [node(i, j), node(i + 1, j), node(i + 1, j + 1), node(i, j + 1)];
        let d = gx::sub(s[1], s[0]);
        let q_side = gx::cross(d, gx::sub(pt(p), s[0])) > 0.0;
        let mut sum = 0.0;
        let mut cnt = 0usize;
        for &(cp, cz) in &corners {
            if (gx::cross(d, gx::sub(cp, s[0])) > 0.0) == q_side {
                sum += cz;
                cnt += 1;
            }
        }
        if cnt == 0 {
            return t.at(p);
        }
        sum / cnt as f64
    }
}
