use crate::gx::{self, GridMap, P};
use crate::schema::{Map, Pt, Terrain};

pub const RETAINING: &str = "retaining_wall";

const SETTLE_ROUNDS: usize = 8;
const SETTLE_MOST_M: f32 = 0.18;
const SETTLE_STEP_M: f32 = 0.7;

fn in_rings(rings: &[Vec<Pt>], p: Pt) -> bool {
    let mut odd = false;
    for ring in rings {
        for i in 0..ring.len() {
            let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
            if (a[1] > p[1]) != (b[1] > p[1]) && p[0] < a[0] + (p[1] - a[1]) * (b[0] - a[0]) / (b[1] - a[1]) {
                odd = !odd;
            }
        }
    }
    odd
}

fn mark(t: &Terrain, rings: &[Vec<Pt>], pad: f64, mut f: impl FnMut(usize)) {
    let (mut lo, mut hi) = ([f64::MAX; 2], [f64::MIN; 2]);
    for p in rings.iter().flatten() {
        for k in 0..2 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    if lo[0] > hi[0] {
        return;
    }
    let col = |v: f64, from: f64, n: usize| ((v - from) / t.cell).clamp(0.0, (n - 1) as f64);
    let (i0, i1) = (col(lo[0] - pad, t.x0, t.nx).ceil() as usize, col(hi[0] + pad, t.x0, t.nx).floor() as usize);
    let (j0, j1) = (col(lo[1] - pad, t.y0, t.ny).ceil() as usize, col(hi[1] + pad, t.y0, t.ny).floor() as usize);
    for j in j0..=j1 {
        for i in i0..=i1 {
            let p = [t.x0 + i as f64 * t.cell, t.y0 + j as f64 * t.cell];
            if pad > 0.0 || in_rings(rings, p) {
                f(j * t.nx + i);
            }
        }
    }
}

const STRAY_FENCE_M: f64 = 8.5;
const STRAY_REACH_M: f64 = 1.2;

pub fn drop_stray_fences(map: &mut Map) {
    let span = |l: &[Pt]| l.windows(2).map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1])).sum::<f64>();
    let touches = |line: &[Pt], other: &[Pt]| {
        other.windows(2).any(|w| line.iter().any(|p| gx::seg_dist(pt(*p), pt(w[0]), pt(w[1])) < STRAY_REACH_M))
            || line.windows(2).any(|w| other.iter().any(|p| gx::seg_dist(pt(*p), pt(w[0]), pt(w[1])) < STRAY_REACH_M))
    };
    let stray: Vec<bool> = map
        .barriers
        .iter()
        .enumerate()
        .map(|(i, b)| {
            b.source == "lidar"
                && matches!(b.kind.as_str(), "fence" | "wall" | "barrier")
                && b.gates.is_empty()
                && span(&b.line) < STRAY_FENCE_M
                && !map.barriers.iter().enumerate().any(|(j, o)| j != i && o.kind != "hedge" && touches(&b.line, &o.line))
                && !map.buildings.iter().any(|h| h.rings.iter().any(|r| touches(&b.line, r)))
        })
        .collect();
    let mut at = stray.iter();
    map.barriers.retain(|_| !at.next().copied().unwrap_or(false));
}

pub fn settle_paving(map: &mut Map) {
    let Some(mut t) = map.terrain.take() else { return };
    let n = t.nx * t.ny;
    if t.nx < 3 || t.ny < 3 || t.z.len() != n || t.cell <= 0.0 {
        map.terrain = Some(t);
        return;
    }
    let mut loose = vec![false; n];
    for s in map.surfaces.iter().filter(|s| is_paved_surface(&s.kind) || s.kind == "turning_head" || s.lift > 0.05) {
        mark(&t, &s.rings, 0.0, |i| loose[i] = true);
    }
    for b in &map.buildings {
        mark(&t, &b.rings, 0.0, |i| loose[i] = false);
    }
    for w in map.surfaces.iter().filter(|s| matches!(s.kind.as_str(), "water" | "pool")).map(|s| &s.rings).chain(map.water.iter().map(|w| &w.rings)) {
        mark(&t, w, t.cell, |i| loose[i] = false);
    }
    for b in map.barriers.iter().filter(|b| b.kind == RETAINING) {
        for w in b.line.windows(2) {
            mark(&t, &[w.to_vec()], t.cell * 1.5, |i| loose[i] = false);
        }
    }
    let raw = t.z.clone();
    for _ in 0..SETTLE_ROUNDS {
        let was = t.z.clone();
        for j in 1..t.ny - 1 {
            for i in 1..t.nx - 1 {
                let c = j * t.nx + i;
                if !loose[c] {
                    continue;
                }
                let near = [c - 1, c + 1, c - t.nx, c + t.nx];
                if near.iter().any(|&k| (raw[k] - raw[c]).abs() > SETTLE_STEP_M) {
                    continue;
                }
                let mean = near.iter().map(|&k| was[k]).sum::<f32>() * 0.25;
                t.z[c] = (was[c] * 0.4 + mean * 0.6).clamp(raw[c] - SETTLE_MOST_M, raw[c] + SETTLE_MOST_M);
            }
        }
    }
    map.terrain = Some(t);
}

#[derive(Clone, Debug)]
pub struct Ground {
    pub terrain: Terrain,
    steps: Vec<[P; 2]>,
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
        let mut ground = Ground { terrain, steps, step_cells };
        ground.fit_banks();
        Some(ground)
    }

    fn fit_banks(&mut self) {
        let t = &self.terrain;
        let mut changes: GridMap<usize, (f64, f32)> = GridMap::default();
        for (&cell, &si) in &self.step_cells {
            let [a, b] = self.steps[si];
            let d = gx::sub(b, a);
            let length = gx::len(d);
            if length < t.cell {
                continue;
            }
            let n = [-d.y / length, d.x / length];
            for k in [cell, cell + 1, cell + t.nx, cell + t.nx + 1] {
                let p = [t.x0 + (k % t.nx) as f64 * t.cell, t.y0 + (k / t.nx) as f64 * t.cell];
                let offset = gx::sub(pt(p), a);
                let along = gx::dot(d, offset) / length;
                let side = gx::cross(d, offset) / length;
                let influence = (1.0 - side.abs() / (0.88 * t.cell)).clamp(0.0, 1.0)
                    * (along.min(length - along) / t.cell).clamp(0.0, 1.0);
                if influence <= 0.0 {
                    continue;
                }
                let foot = [p[0] - side * n[0], p[1] - side * n[1]];
                let left = self.bank_height(foot, n);
                let right = self.bank_height(foot, [-n[0], -n[1]]);
                if (left - right).abs() < t.cell * 0.55 {
                    continue;
                }
                let target = if side > 0.0 { left } else { right };
                let z = t.z[k] as f64;
                let weight = (influence * 1.8).min(1.0);
                let candidate = (influence, (z + weight * (target - z)) as f32);
                let best = changes.entry(k).or_insert(candidate);
                if candidate > *best {
                    *best = candidate;
                }
            }
        }
        for (k, (_, height)) in changes {
            self.terrain.z[k] = height;
        }
    }

    pub fn retaining_segment(&self, p: Pt) -> Option<[Pt; 2]> {
        let t = &self.terrain;
        if self.step_cells.is_empty() || t.nx < 2 || t.ny < 2 {
            return None;
        }
        let i = ((p[0] - t.x0) / t.cell).floor() as usize;
        let j = ((p[1] - t.y0) / t.cell).floor() as usize;
        if p[0] < t.x0 || p[1] < t.y0 || i >= t.nx - 1 || j >= t.ny - 1 {
            return None;
        }
        self.step_cells.get(&(j * t.nx + i)).map(|&si| self.steps[si].map(|q| [q.x, q.y]))
    }

    pub fn bank_height(&self, p: Pt, normal: Pt) -> f64 {
        let d = self.terrain.cell.clamp(0.5, 3.0);
        let sample = |shift: f64| self.terrain.at([
            p[0] + d * (normal[0] - normal[1] * shift),
            p[1] + d * (normal[1] + normal[0] * shift),
        ]);
        0.375 * sample(0.0) + 0.25 * (sample(-0.72) + sample(0.72)) + 0.0625 * (sample(-1.44) + sample(1.44))
    }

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
        let (u, v) = (fx - i as f64, fy - j as f64);
        let weights = [1.0 - u.max(v), (u - v).max(0.0), u.min(v), (v - u).max(0.0)];
        let corners = [node(i, j), node(i + 1, j), node(i + 1, j + 1), node(i, j + 1)];
        let d = gx::sub(s[1], s[0]);
        let length = gx::len(d);
        if length < 1e-6 {
            return t.at(p);
        }
        let along = gx::dot(d, gx::sub(pt(p), s[0])) / length;
        let blend = (along.min(length - along) / t.cell.min(1.0)).clamp(0.0, 1.0);
        let distance = gx::cross(d, gx::sub(pt(p), s[0])) / length;
        let mut height = 0.0;
        let mut mass = 0.0;
        for ((cp, cz), weight) in corners.into_iter().zip(weights) {
            if (gx::cross(d, gx::sub(cp, s[0])) > 0.0) == (distance > 0.0) {
                height += weight * cz;
                mass += weight;
            }
        }
        if mass >= 1.0 - 1e-8 || blend == 0.0 {
            return t.at(p);
        }
        let side = if distance > 0.0 { 1.0 } else { -1.0 };
        let normal = [-d.y / length * side, d.x / length * side];
        let foot = [p[0] - normal[0] * distance.abs(), p[1] - normal[1] * distance.abs()];
        let bank = self.bank_height(foot, normal);
        let pull = (1.0 - mass) / (1.0 - mass + distance.abs() / t.cell);
        let fitted = if mass > 1e-8 { bank * pull + height / mass * (1.0 - pull) } else { bank };
        t.at(p) * (1.0 - blend) + fitted * blend
    }
}

pub fn shrub_exclusions(map: &Map) -> geo::MultiPolygon {
    let mut blocked = geo::MultiPolygon::new(Vec::new());
    for surface in &map.surfaces {
        if surface.lot.is_some() && surface.kind == "asphalt" && surface.source == "fill/complete" {
            continue;
        }
        if matches!(surface.kind.as_str(), "road" | "asphalt" | "concrete_road" | "turning_head" | "parking_lane" | "parking_bay" | "cycle_track" | "driveway" | "apron" | "walk" | "sidewalk" | "footway")
            || (surface.lift > 0.0 && matches!(surface.kind.as_str(), "concrete" | "paving" | "paving_stones"))
        {
            blocked.0.extend(gx::poly_of(&surface.rings).0);
        }
    }
    for building in &map.buildings {
        if building.base < 0.5 && !matches!(building.kind.as_str(), "roof" | "canopy" | "carport") {
            blocked.0.extend(gx::poly_of(&building.rings).0);
        }
    }
    blocked
}

pub fn shrub_interior(rings: &gx::Rings) -> Option<Pt> {
    use geo::InteriorPoint;
    gx::poly_of(rings).interior_point().map(|p| [p.x(), p.y()])
}

pub fn effective_lift(kind: &str, lift: f64) -> f64 {
    if lift <= 0.0 || matches!(kind, "driveway" | "concrete_road" | "turning_head" | "parking_lane" | "parking_bay") {
        0.0
    } else {
        lift.clamp(0.0, 0.25)
    }
}

pub fn is_paved_surface(kind: &str) -> bool {
    matches!(
        kind,
        "road"
            | "asphalt"
            | "driveway"
            | "parking"
            | "paved"
            | "paving"
            | "paving_stones"
            | "concrete"
            | "walk"
            | "sidewalk"
            | "footway"
            | "path"
            | "patio"
            | "deck"
            | "sett"
            | "plaza"
            | "courtyard"
            | "terrace"
            | "cobble"
            | "verge"
    )
}

pub fn physical_lift(kind: &str, lift: f64) -> f64 {
    effective_lift(kind, lift).max(if is_paved_surface(kind) { 0.004 } else { 0.0 })
}

#[cfg(test)]
mod settle_tests {
    use super::*;

    #[test]
    fn paving_loses_survey_noise_but_keeps_its_slope() {
        let (nx, ny) = (21, 21);
        let z = (0..nx * ny).map(|k| (k % nx) as f32 * 0.1 + if (k % nx + k / nx) % 2 == 0 { 0.08 } else { -0.08 }).collect::<Vec<_>>();
        let square = vec![vec![[4.0, 4.0], [36.0, 4.0], [36.0, 36.0], [4.0, 36.0], [4.0, 4.0]]];
        let mut m = Map {
            terrain: Some(Terrain { cell: 2.0, x0: 0.0, y0: 0.0, nx, ny, datum: 0.0, z: z.clone(), filled: vec![] }),
            surfaces: vec![crate::schema::Surface { kind: "asphalt".into(), rings: square, ..Default::default() }],
            ..Default::default()
        };
        settle_paving(&mut m);
        let t = m.terrain.unwrap();
        for i in 8..12 {
            assert!((t.z[10 * nx + i] - i as f32 * 0.1).abs() < 0.02);
        }
        assert_eq!(t.z[0], z[0]);
    }

    #[test]
    fn settling_leaves_lone_survey_fence_scraps_out_but_keeps_joined_ones() {
        let fence = |source: &str, line: Vec<Pt>| crate::schema::Barrier { kind: "fence".into(), source: source.into(), line, height: 1.8, ..Default::default() };
        let mut m = Map {
            barriers: vec![
                fence("lidar", vec![[0.0, 0.0], [4.0, 0.0]]),
                fence("lidar", vec![[50.0, 0.0], [54.0, 0.0]]),
                fence("lidar", vec![[54.0, 0.5], [54.0, 20.0]]),
                fence("osm", vec![[90.0, 0.0], [93.0, 0.0]]),
            ],
            ..Default::default()
        };
        drop_stray_fences(&mut m);
        assert_eq!(m.barriers.len(), 3);
        assert_eq!(m.barriers[0].line[0], [50.0, 0.0]);
    }
}
