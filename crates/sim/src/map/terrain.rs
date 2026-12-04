use super::{MapData, Vec2};
use std::collections::{BTreeMap, VecDeque};

const LEVEL_M: f32 = 8.0;
const BED_M: f32 = 0.35;
const DOOR_M: f32 = 1.4;
const SEEN_M: f32 = 0.4;
const SILL_M: f32 = 0.04;
const FINE_M: f32 = 1.0;
const GRADE_STEP_M: f32 = 2.0;
const GRADE_WINDOW: usize = 4;
const TRACK_WINDOW: usize = 16;
const TRACK_HALF_M: f32 = 2.2;
const GRADE_BLEND_M: f32 = 3.0;
const NEAREST_WAY: i32 = 4;

fn shore_level(t: &area::Terrain, shore: &[Vec2], p: Vec2) -> f32 {
    let mut near: Vec<(f32, f32)> = shore.iter().filter_map(|&q| Some((q.dist(p), t.sample(q)?))).collect();
    near.sort_by(|a, b| a.0.total_cmp(&b.0));
    let n = near.iter().filter(|q| q.0 <= LEVEL_M).count().max(2).min(near.len());
    near[..n].iter().map(|q| q.1).sum::<f32>() / n.max(1) as f32
}

fn refine(t: &area::Terrain) -> area::Terrain {
    let k = (t.spacing_m / FINE_M).round().max(1.0);
    let (w, h) = ((t.width - 1) * k as u32 + 1, (t.height - 1) * k as u32 + 1);
    let spacing_m = t.spacing_m / k;
    let at = |x: u32, y: u32| t.sample(t.origin + Vec2::new(x as f32, y as f32) * spacing_m).map(|z| z + t.reference_m);
    area::Terrain { width: w, height: h, spacing_m, elevations_m: (0..h).flat_map(|y| (0..w).map(move |x| at(x, y))).collect(), ..t.clone() }
}

fn cell(v: f32, o: f32, step: f32, n: usize) -> usize {
    (((v - o) / step).max(0.0) as usize).min(n - 1)
}

impl MapData {
    pub fn is_pool(&self, outline: &[Vec2]) -> bool {
        self.yard_objects.iter().any(|y| matches!(y.kind, super::YardKind::Pool | super::YardKind::HotTub) && y.outline == outline)
    }

    pub fn ground_height(&self, p: Vec2) -> f32 {
        self.terrain_height(p) + self.street_lift(p)
    }

    pub fn terrain_height(&self, p: Vec2) -> f32 {
        let Some(t) = &self.terrain else { return 0.0 };
        let at = |p: Vec2| t.sample(p).unwrap_or(0.0);
        let Some((a, b)) = self.wall_at(p) else { return at(p) };
        let edge = b - a;
        let side = |q: Vec2| edge.cross(q - a);
        let own = side(p);
        let base = t.origin + Vec2::new(((p.x - t.origin.x) / t.spacing_m).floor(), ((p.y - t.origin.y) / t.spacing_m).floor()) * t.spacing_m;
        let corners = [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)].map(|(i, j)| base + Vec2::new(i, j) * t.spacing_m);
        let mine = corners.map(|c| side(c) * own >= 0.0);
        let same = mine.iter().filter(|s| **s).count();
        if same == 0 {
            let l = edge.len().max(1e-3) * own.signum();
            return at(p + edge.perp() * (t.spacing_m / l));
        }
        let mean = (0..4).filter(|&k| mine[k]).map(|k| at(corners[k])).sum::<f32>() / same as f32;
        let z = std::array::from_fn::<f32, 4, _>(|k| if mine[k] { at(corners[k]) } else { mean });
        let (u, v) = ((p.x - base.x) / t.spacing_m, (p.y - base.y) / t.spacing_m);
        if u + v <= 1.0 { z[0] + (z[1] - z[0]) * u + (z[2] - z[0]) * v } else { z[3] + (z[2] - z[3]) * (1.0 - u) + (z[1] - z[3]) * (1.0 - v) }
    }

    pub fn yard_base(&self, outline: &[Vec2]) -> f32 {
        if outline.is_empty() { 0.0 } else { self.ground_height(super::centroid(outline)) }
    }

    pub fn water_level(&self, shore: &[Vec2], p: Vec2) -> f32 {
        self.terrain.as_ref().map_or(0.0, |t| shore_level(t, shore, p))
    }

    fn dig_beds(&self, t: &mut area::Terrain) {
        let (w, h) = (t.width as usize, t.height as usize);
        let before = t.clone();
        for a in self.areas.iter().filter(|a| a.kind == super::AreaKind::Water && !self.is_pool(&a.polygon)) {
            let (lo, hi) = super::bbox(&a.polygon);
            let (xs, ys) = (cell(lo.x, t.origin.x, t.spacing_m, w)..=cell(hi.x, t.origin.x, t.spacing_m, w), cell(lo.y, t.origin.y, t.spacing_m, h)..=cell(hi.y, t.origin.y, t.spacing_m, h));
            for (x, y) in ys.flat_map(|y| xs.clone().map(move |x| (x, y))) {
                let p = t.origin + Vec2::new(x as f32, y as f32) * t.spacing_m;
                if a.contains(p) {
                    let bed = t.reference_m + shore_level(&before, &a.polygon, p) - BED_M;
                    t.elevations_m[y * w + x] = t.elevations_m[y * w + x].map(|z| z.min(bed));
                }
            }
        }
    }

    fn grade_ways(&self, t: &mut area::Terrain) -> Vec<f32> {
        let (w, h) = (t.width as usize, t.height as usize);
        let before = t.clone();
        let mut graded: Vec<(f32, f32, f32)> = vec![(0.0, 0.0, 0.0); w * h];
        for (way, half, window) in self.roads.iter().chain(&self.alleys).map(|r| (r, r.outer_half() + 0.5)).chain(self.paths.iter().filter(|p| p.foot_access != Some(super::FootAccess::Private)).map(|p| (p, p.width * 0.5 + 0.5))).map(|(r, half)| (r, half, GRADE_WINDOW)).chain(self.railways.iter().map(|r| (r, TRACK_HALF_M, TRACK_WINDOW))).filter(|(r, _, _)| !r.is_bridge()) {
            let total = way.along_to(way.points.len() - 1);
            let n = (total / GRADE_STEP_M).ceil().max(1.0) as usize;
            let spots: Vec<Vec2> = (0..=n).map(|i| way.at(total * i as f32 / n as f32).0).collect();
            let raw: Vec<f32> = spots.iter().map(|&p| before.sample(p).unwrap_or(0.0)).collect();
            let smooth: Vec<f32> = (0..=n).map(|i| {
                let r = window.min(i).min(n - i);
                raw[i - r..=i + r].iter().sum::<f32>() / (2 * r + 1) as f32
            }).collect();
            let mut near: BTreeMap<usize, (f32, f32)> = BTreeMap::new();
            for (i, s) in spots.windows(2).enumerate() {
                let d = s[1] - s[0];
                let heads = [if i == 0 { way.turn_start_m } else { 0.0 }, if i + 2 == spots.len() { way.turn_end_m } else { 0.0 }];
                let reach = half.max(heads[0]).max(heads[1]) + GRADE_BLEND_M;
                let (lo, hi) = super::bbox(s);
                for y in cell(lo.y - reach, t.origin.y, t.spacing_m, h)..=cell(hi.y + reach + t.spacing_m, t.origin.y, t.spacing_m, h) {
                    for x in cell(lo.x - reach, t.origin.x, t.spacing_m, w)..=cell(hi.x + reach + t.spacing_m, t.origin.x, t.spacing_m, w) {
                        let p = t.origin + Vec2::new(x as f32, y as f32) * t.spacing_m;
                        let u = ((p - s[0]).dot(d) / d.len_sq().max(1e-6)).clamp(0.0, 1.0);
                        let off = p.dist(s[0] + d * u) - if u == 0.0 { half.max(heads[0]) } else if u == 1.0 { half.max(heads[1]) } else { half };
                        if off >= GRADE_BLEND_M { continue }
                        let z = smooth[i] + (smooth[i + 1] - smooth[i]) * u;
                        near.entry(y * w + x).and_modify(|n| if off < n.0 { *n = (off, z) }).or_insert((off, z));
                    }
                }
            }
            for (i, (off, z)) in near {
                let weight = 1.0 - (off / GRADE_BLEND_M).clamp(0.0, 1.0);
                let g = &mut graded[i];
                let k = weight.powi(NEAREST_WAY);
                *g = (g.0 + z * k, g.1 + k, g.2.max(weight));
            }
        }
        for (z, (sum, k, weight)) in t.elevations_m.iter_mut().zip(&graded) {
            if *k > 0.0 { *z = z.map(|z| z + (t.reference_m + sum / k - z) * weight); }
        }
        graded.into_iter().map(|g| g.2).collect()
    }

    pub fn seat_building(&mut self, bi: usize, base: f32) {
        let b = &mut self.buildings[bi];
        let delta = base - b.base_m;
        b.base_m = base;
        if let Some(it) = self.interiors.iter_mut().find(|it| it.building as usize == bi) {
            for l in &mut it.levels { l.floor_z += delta; l.ceiling_z += delta; }
            for p in &mut it.passages { p.bottom_z += delta; }
            for s in &mut it.stashes { s.z += delta; }
            for w in &mut it.windows { w.sill_z += delta; w.top_z += delta; }
        }
    }

    pub fn place_on_terrain(&mut self) {
        let Some(mut t) = self.terrain.take().filter(|t| t.valid()) else { return };
        let (w, h) = (t.width as usize, t.height as usize);
        let measured: Vec<bool> = t.elevations_m.iter().map(Option::is_some).collect();
        let mut queue: VecDeque<usize> = measured.iter().enumerate().filter_map(|(i, &known)| known.then_some(i)).collect();
        if queue.is_empty() { return }
        let neighbors = |i: usize| [i.checked_sub(w), (i + w < w * h).then_some(i + w), (i % w > 0).then(|| i - 1), (i % w + 1 < w).then_some(i + 1)];
        while let Some(i) = queue.pop_front() {
            for n in neighbors(i).into_iter().flatten() {
                if t.elevations_m[n].is_none() {
                    t.elevations_m[n] = t.elevations_m[i];
                    queue.push_back(n);
                }
            }
        }
        for _ in 0..64 {
            let mut change = 0.0_f32;
            for (i, &known) in measured.iter().enumerate() {
                if known { continue }
                let mut sum = 0.0;
                let mut count = 0;
                for n in neighbors(i).into_iter().flatten() { sum += t.elevations_m[n].unwrap(); count += 1; }
                let z = sum / count as f32;
                change = change.max((z - t.elevations_m[i].unwrap()).abs());
                t.elevations_m[i] = Some(z);
            }
            if change < 0.005 { break }
        }
        let mut t = refine(&t);
        let graded = self.grade_ways(&mut t);
        let (w, h) = (t.width as usize, t.height as usize);
        let height = |p: Vec2| t.sample(p).unwrap_or(0.0);
        for bi in 0..self.buildings.len() {
            let b = &self.buildings[bi];
            let c = super::centroid(&b.footprint);
            let mut around: Vec<f32> = super::outset(&b.footprint, DOOR_M).into_iter().map(height).collect();
            around.sort_by(f32::total_cmp);
            let (low, high) = (around[around.len() / 10], around[around.len() * 9 / 10]);
            let seen = b.ground_elevation_m.filter(|z| z.is_finite()).map_or_else(|| height(c), |z| z - t.reference_m);
            let door = super::door_of(b, &self.roads).map(|d| d.at + d.out * DOOR_M);
            let paved = |p: Vec2| graded[cell(p.y, t.origin.y, t.spacing_m, h) * w + cell(p.x, t.origin.x, t.spacing_m, w)] > 0.9 || self.areas.iter().any(|a| a.kind.street() && a.contains(p));
            let sill = door.filter(|p| paved(*p)).map(height);
            let base = seen.clamp(low - SEEN_M, high + SEEN_M);
            let base = sill.map_or(base, |g| if base - g < SEEN_M { g + SILL_M } else { base });
            self.seat_building(bi, base);
        }
        self.dig_beds(&mut t);
        self.terrain = Some(t);
        self.roof_links = super::derive_roof_links(self);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::{Building, BuildingKind, Way};

    #[test]
    fn place_on_terrain_indexes_graded_grid_with_terrain_spacing() {
        let mut m = MapData { width: 40.0, height: 40.0, ..Default::default() };
        let spacing = 0.5;
        let side = 81u32;
        let elevations_m = (0..side * side).map(|i| Some(100.0 + (i % side) as f32 * 0.05)).collect();
        m.terrain = Some(area::Terrain { origin: Vec2::ZERO, spacing_m: spacing, width: side, height: side, elevations_m, reference_m: 100.0 });
        m.roads.push(Way::new(vec![Vec2::new(26.0, 2.0), Vec2::new(26.0, 38.0)], 6.0));
        let mut b = Building::new(BuildingKind::House, vec![Vec2::new(14.0, 16.0), Vec2::new(20.0, 16.0), Vec2::new(20.0, 24.0), Vec2::new(14.0, 24.0)], 6.0);
        b.ground_elevation_m = Some(100.0 + 21.4 * 0.1 + 0.25);
        m.buildings.push(b);
        m.place_on_terrain();
        let door = crate::map::door_of(&m.buildings[0], &m.roads).unwrap();
        let at = door.at + door.out * DOOR_M;
        let g = m.terrain_height(at);
        assert!((m.buildings[0].base_m - (g + SILL_M)).abs() < 0.02, "base={} g={}", m.buildings[0].base_m, g);
    }
}
