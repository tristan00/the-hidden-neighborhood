//! What a body can do on the walk grid: stand in a cell, step to a neighbour (risers, drops,
//! water, barriers and their openings, other people's lots), see from one point to another.

use super::{raster::cells_on, Grid, GATE, VEHICLE_GATE};
use crate::body::Body;
use map::schema::{Map, Pt};

/// the eight neighbours: (di, dj)
pub const DIRS: &[(i64, i64)] = &[(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (1, -1), (-1, 1), (-1, -1)];

/// how a step crosses a barrier
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cross {
    /// no barrier, or along one already crossed
    None,
    /// through a gate
    Gate,
    /// through an opening of the barrier's form, or under it
    Gap,
    /// over it in a stride
    Hop,
    /// climbing over it
    Climb,
}

pub struct Walker<'a> {
    pub g: &'a Grid,
    pub b: &'a Body,
    pub map: &'a Map,
    /// lots people keep out of unless it is their own (`access`), by lot index
    pub private: &'a [bool],
    /// a lot the walker may enter although it is private (its own), as lot index + 1
    pub own: u32,
}

impl<'a> Walker<'a> {
    pub fn new(g: &'a Grid, b: &'a Body, map: &'a Map, private: &'a [bool]) -> Walker<'a> {
        Walker { g, b, map, private, own: 0 }
    }

    /// may the body stand in cell k
    pub fn stand(&self, k: usize) -> bool {
        let g = self.g;
        // a vehicle stands on drivable ground (a garage's inside included), or crosses public
        // ground of the classes its body names (a sidewalk between a driveway and the road)
        if self.b.drives {
            let crossing = g.lot[k] == 0 && g.top[k] as f64 <= self.b.step && self.b.crosses.iter().any(|c| c == g.class_name(k));
            return (g.drive[k] || crossing) && g.water[k] as f64 <= self.b.wade;
        }
        if g.top[k] as f64 > self.b.step {
            return false;
        }
        if g.water[k] as f64 > self.b.wade && !self.b.swims {
            return false;
        }
        !(self.b.human && g.rail[k])
    }

    /// may the body step from cell a to its neighbour b, and how it crosses a barrier on the way
    pub fn step(&self, a: usize, b: usize) -> Option<Cross> {
        let g = self.g;
        if !self.stand(b) {
            return None;
        }
        let dz = (g.floor[b] - g.floor[a]) as f64;
        if dz > self.b.step && !self.climbs_ledge(dz) {
            return None;
        }
        if -dz > self.b.drop {
            return None;
        }
        if self.b.human && !self.may_enter(a, b) {
            return None;
        }
        if g.bar[b] == 0 || g.bar[b] == g.bar[a] {
            return Some(Cross::None);
        }
        self.cross(b)
    }

    /// a body that climbs walls gets up a ledge no higher than it would climb a wall
    fn climbs_ledge(&self, dz: f64) -> bool {
        self.b.climbs("wall") && dz <= self.b.hop.max(self.b.height)
    }

    /// people keep out of a private lot that is not theirs when they come from another lot
    /// (`access`): from public ground they may walk up to a door, never from yard to yard
    pub fn may_enter(&self, a: usize, b: usize) -> bool {
        let (la, lb) = (self.g.lot[a], self.g.lot[b]);
        if la == 0 || lb == 0 || la == lb || lb == self.own {
            return true;
        }
        let p = |l: u32| self.private.get(l as usize - 1).copied().unwrap_or(false);
        !(p(la) && p(lb))
    }

    /// how the body gets into barrier cell k, if it can
    pub fn cross(&self, k: usize) -> Option<Cross> {
        let g = self.g;
        let bar = &self.map.barriers[g.bar[k] as usize - 1];
        if g.gate[k] != 0 {
            if self.b.human && !self.b.drives || g.gate[k] == VEHICLE_GATE && self.b.drives || g.gate[k] == GATE && self.b.height <= g.def.gate_gap {
                return Some(Cross::Gate);
            }
        }
        if bar.height <= self.b.hop {
            return Some(Cross::Hop);
        }
        if let Some(gap) = g.def.form_gap.get(&bar.form) {
            if self.b.width <= *gap {
                return Some(Cross::Gap);
            }
        }
        let climb = match bar.form.as_str() {
            "wall" => self.b.climbs("wall"),
            "hedge" => false,
            _ => self.b.climbs("fence"),
        };
        climb.then_some(Cross::Climb)
    }

    /// the cells next to k the body can step to
    pub fn next(&self, k: usize, out: &mut Vec<(usize, f64, Cross)>) {
        out.clear();
        let (i, j) = self.g.f.ij(k);
        for &(di, dj) in DIRS {
            let Some(n) = self.g.f.k(i + di, j + dj) else { continue };
            // a diagonal step needs both side cells open, so it never cuts a corner or a barrier
            if di != 0 && dj != 0 {
                let (Some(s1), Some(s2)) = (self.g.f.k(i + di, j), self.g.f.k(i, j + dj)) else { continue };
                if self.step(k, s1).is_none() || self.step(k, s2).is_none() || self.g.bar[s1] != 0 || self.g.bar[s2] != 0 {
                    continue;
                }
            }
            if let Some(c) = self.step(k, n) {
                let d = if di != 0 && dj != 0 { std::f64::consts::SQRT_2 } else { 1.0 };
                out.push((n, d * self.g.f.cell, c));
            }
        }
    }
}

/// nothing on the sight line from a (eye height ea over its floor) to b (eb) is higher than the
/// line: solids by their tops, plants by their cover
pub fn sight_clear(g: &Grid, a: Pt, ea: f64, b: Pt, eb: f64) -> bool {
    let (za, zb) = (g.floor_at(a) + ea, g.floor_at(b) + eb);
    let total = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt().max(g.f.cell);
    let ends = [g.f.at(a), g.f.at(b)];
    let mut clear = true;
    cells_on(&g.f, &[a, b], |k, s| {
        let z = za + (zb - za) * (s / total).min(1.0);
        let block = g.floor[k] + g.top[k].max(g.cover[k]);
        if !ends.contains(&Some(k)) && block as f64 > z {
            clear = false;
        }
    });
    clear
}

/// a body may walk the straight line from a to b: every cell on it can be stepped to from the one
/// before
pub fn walk_clear(w: &Walker, a: Pt, b: Pt) -> bool {
    let mut prev: Option<usize> = None;
    let mut clear = true;
    cells_on(&w.g.f, &[a, b], |k, _| {
        if !clear {
            return;
        }
        match prev {
            None => clear = w.stand(k),
            Some(p) if p != k => clear = w.step(p, k) == Some(Cross::None),
            _ => {}
        }
        prev = Some(k);
    });
    clear
}

/// somewhere to put a walker or a thing down: a cell the body stands in, off the carriageway, off
/// every solid
pub fn clear_spot(w: &Walker, k: usize) -> bool {
    w.stand(k) && !w.g.road[k] && !w.g.drive[k] && w.g.top[k] <= 0.0 && w.g.bar[k] == 0
}
