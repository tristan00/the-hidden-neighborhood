use area::geom::{line_length, seg_intersect, simplify_line};
use sim::map::{bbox, dist_seg, dist_to_boundary, dist_to_way, point_in_polygon, signed_area, AreaKind, Cover, FootAccess, MapData, StreetClass, Vec2, YardKind};

const REACH_M: f32 = 12.0;
const BY_WALL_M: f32 = 3.0;
const SOFT_M: f32 = 3.0;
const YARD_PLAY_M: f32 = 0.5;
const TERRACE_M: f32 = 6.0;
const MAX_PLAY_M: f32 = 2.2;
const BASE_PLAY_M: f32 = 0.15;
const PAD_M: f32 = 1.05;
const PAD_PLAY_M: f32 = 1.1;
const DOOR_M: f32 = 1.6;
const STOOP_M: f32 = 0.3;
const KERB_REACH_M: f32 = 2.5;
const KERB_SLOPE: f32 = 0.55;
pub const PLINTH_M: f32 = 0.06;
const KEEP_M: f32 = 0.75;
const LOT_SOFT_M: f32 = 8.0;
const LOT_PLAY_M: f32 = 0.4;
const PITCH_BLEND_M: f32 = 4.0;
const MAX_PITCH: f32 = 0.02;
const WALL_SLOPE: f32 = 0.3;
const HILL: f32 = 0.2;
const MIN_STEP_M: f32 = 0.35;
const TERRACE_EDGE_M: f32 = 1.2;
const TERRACE_STEP_M: f32 = 0.9;
const MIN_WALL_M: f32 = 2.5;
const STAND_M: f32 = 0.4;
const CORRIDOR_M: f32 = 1.3;
const ESTATE_M2: f32 = 6000.0;
const SWEEPS: usize = 120;
const EASE_SWEEPS: usize = 80;
const BANK: f32 = 0.78;
const PULL: f32 = 1.5;

#[derive(Clone, Copy, PartialEq)]
enum Hold {
    Fixed,
    Pad,
    Free,
}

struct Nodes {
    w: usize,
    h: usize,
    origin: Vec2,
    step: f32,
    z: Vec<f32>,
    soft: Vec<f32>,
    hold: Vec<Hold>,
    zone: Vec<u32>,
    lo: Vec<f32>,
    hi: Vec<f32>,
    hill: Vec<bool>,
    corridor: Vec<bool>,
    cut: Vec<[bool; 2]>,
}

impl Nodes {
    fn at(&self, i: usize) -> Vec2 {
        Vec2::new(self.origin.x + (i % self.w) as f32 * self.step, self.origin.y + (i / self.w) as f32 * self.step)
    }

    fn within(&self, pts: &[Vec2], reach: f32) -> impl Iterator<Item = usize> + use<> {
        let (lo, hi) = bbox(pts);
        let cell = |v: f32, o: f32, n: usize| (((v - o) / self.step).max(0.0) as usize).min(n - 1);
        let (xs, ys, w) = (cell(lo.x - reach, self.origin.x, self.w)..=cell(hi.x + reach + self.step, self.origin.x, self.w), cell(lo.y - reach, self.origin.y, self.h)..=cell(hi.y + reach + self.step, self.origin.y, self.h), self.w);
        ys.flat_map(move |y| xs.clone().map(move |x| y * w + x))
    }

    fn blur(&self, v: &[f32], r: usize) -> Vec<f32> {
        let (w, h) = (self.w, self.h);
        let pass = |v: &[f32], n: usize, lines: usize, idx: &dyn Fn(usize, usize) -> usize| {
            let mut out = vec![0.0; v.len()];
            for line in 0..lines {
                let at = |k: isize| -> f64 {
                    let last = n as isize - 1;
                    let inner = v[idx(line, k.clamp(-k, 2 * last - k).clamp(0, last) as usize)] as f64;
                    if k < 0 { 2.0 * v[idx(line, 0)] as f64 - inner } else if k > last { 2.0 * v[idx(line, last as usize)] as f64 - inner } else { inner }
                };
                let mut sums = vec![0.0f64; n + 2 * r + 1];
                for k in 0..n + 2 * r { sums[k + 1] = sums[k] + at(k as isize - r as isize); }
                for k in 0..n { out[idx(line, k)] = ((sums[k + 2 * r + 1] - sums[k]) / (2 * r + 1) as f64) as f32; }
            }
            out
        };
        (0..2).fold(v.to_vec(), |v, _| pass(&pass(&v, w, h, &|line, k| line * w + k), h, w, &|line, k| k * w + line))
    }

    fn solve(&mut self, sweeps: usize) {
        use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
        use std::sync::Barrier;
        let (w, h) = (self.w, self.h);
        if w == 0 || h == 0 { return }
        let threads = std::thread::available_parallelism().map_or(1, usize::from).min(h / 8).max(1);
        let zs: Vec<AtomicU32> = self.z.iter().map(|v| AtomicU32::new(v.to_bits())).collect();
        let (hold, cut, lo, hi) = (&self.hold, &self.cut, &self.lo, &self.hi);
        let step_band = |r0: usize, r1: usize, parity: usize| -> f32 {
            let mut max_d = 0.0f32;
            for y in r0..r1 {
                let row = y * w;
                let mut x = (y & 1) ^ parity;
                while x < w {
                    let i = row + x;
                    if hold[i] == Hold::Free {
                        let (mut sum, mut n) = (0.0f32, 0.0f32);
                        if x > 0 && !cut[i - 1][0] { sum += f32::from_bits(zs[i - 1].load(Relaxed)); n += 1.0; }
                        if x + 1 < w && !cut[i][0] { sum += f32::from_bits(zs[i + 1].load(Relaxed)); n += 1.0; }
                        if y > 0 && !cut[i - w][1] { sum += f32::from_bits(zs[i - w].load(Relaxed)); n += 1.0; }
                        if y + 1 < h && !cut[i][1] { sum += f32::from_bits(zs[i + w].load(Relaxed)); n += 1.0; }
                        if n > 0.0 {
                            let old = f32::from_bits(zs[i].load(Relaxed));
                            let nz = (old + (sum / n - old) * PULL).clamp(lo[i], hi[i]);
                            max_d = max_d.max((nz - old).abs());
                            zs[i].store(nz.to_bits(), Relaxed);
                        }
                    }
                    x += 2;
                }
            }
            max_d
        };
        if threads == 1 {
            for _ in 0..sweeps {
                if step_band(0, h, 0).max(step_band(0, h, 1)) < 5e-4 { break }
            }
        } else {
            let barrier = Barrier::new(threads);
            let deltas: [Vec<AtomicU32>; 2] = [
                (0..threads).map(|_| AtomicU32::new(0)).collect(),
                (0..threads).map(|_| AtomicU32::new(0)).collect(),
            ];
            std::thread::scope(|s| {
                for tid in 0..threads {
                    let (r0, r1) = (h * tid / threads, h * (tid + 1) / threads);
                    let (barrier, deltas, step_band) = (&barrier, &deltas, &step_band);
                    s.spawn(move || {
                        for sw in 0..sweeps {
                            let d0 = step_band(r0, r1, 0);
                            barrier.wait();
                            let d1 = step_band(r0, r1, 1);
                            let slot = &deltas[sw & 1];
                            slot[tid].store(d0.max(d1).to_bits(), Relaxed);
                            barrier.wait();
                            if slot.iter().all(|a| f32::from_bits(a.load(Relaxed)) < 5e-4) { break }
                        }
                    });
                }
            });
        }
        for (z, a) in self.z.iter_mut().zip(zs) {
            *z = f32::from_bits(a.into_inner());
        }
    }

    fn links(&self) -> impl Iterator<Item = (usize, usize, usize)> + use<> {
        let (w, n) = (self.w, self.z.len());
        (0..n).flat_map(move |i| [(i % w + 1 < w).then_some((i, i + 1, 0)), (i + w < n).then_some((i, i + w, 1))]).flatten()
    }

    fn limit_slope(&mut self, max_step: f32, bounded: bool, sweeps: usize) {
        let (w, h) = (self.w, self.h);
        for _ in 0..sweeps {
            let mut max_d = 0.0f32;
            for y in 0..h {
                let row = y * w;
                let has_down = y + 1 < h;
                for x in 0..w {
                    let i = row + x;
                    let fi = self.hold[i] == Hold::Free;
                    for (ok, j, d) in [(x + 1 < w, i + 1, 0usize), (has_down, i + w, 1usize)] {
                        if !ok || self.cut[i][d] { continue }
                        let fj = self.hold[j] == Hold::Free;
                        if !fi && !fj { continue }
                        let dz = self.z[j] - self.z[i];
                        let over = dz.abs() - max_step;
                        if over <= 0.0 { continue }
                        let share = over * dz.signum() / (u8::from(fi) + u8::from(fj)) as f32;
                        if fi {
                            let old = self.z[i];
                            let nz = if bounded { (old + share).clamp(self.lo[i].min(old), self.hi[i].max(old)) } else { old + share };
                            max_d = max_d.max((nz - old).abs());
                            self.z[i] = nz;
                        }
                        if fj {
                            let old = self.z[j];
                            let nz = if bounded { (old - share).clamp(self.lo[j].min(old), self.hi[j].max(old)) } else { old - share };
                            max_d = max_d.max((nz - old).abs());
                            self.z[j] = nz;
                        }
                    }
                }
            }
            if max_d < 5e-4 { break }
        }
    }

    fn ease(&mut self) {
        self.limit_slope(BANK * self.step, true, EASE_SWEEPS);
    }

    fn relax(&mut self, max_step: f32, sweeps: usize) {
        self.limit_slope(max_step, false, sweeps);
    }

    fn part(&mut self) {
        for (i, j, d) in self.links() {
            self.cut[i][d] = self.zone[i] != self.zone[j] && (self.hold[i] == Hold::Free || self.hold[j] == Hold::Free) && !self.corridor[i] && !self.corridor[j] && (self.hill[i] && self.hill[j] && self.zone[i] * self.zone[j] > 0 || (self.z[i] - self.z[j]).abs() > WALL_SLOPE * self.step);
        }
    }

    fn height(&self, p: Vec2) -> f32 {
        let (x, y) = (((p.x - self.origin.x) / self.step).clamp(0.0, self.w as f32 - 1.001), ((p.y - self.origin.y) / self.step).clamp(0.0, self.h as f32 - 1.001));
        let (i, u, v) = (y as usize * self.w + x as usize, x.fract(), y.fract());
        (self.z[i] * (1.0 - u) + self.z[i + 1] * u) * (1.0 - v) + (self.z[i + self.w] * (1.0 - u) + self.z[i + self.w + 1] * u) * v
    }

    fn side(&self, p: Vec2, zone: u32, own: bool) -> Option<f32> {
        let (mut sum, mut weight) = (0.0, 0.0);
        for i in self.within(&[p], 1.5) {
            let d = self.at(i).dist(p);
            if (self.zone[i] == zone) != own || d > 1.5 { continue }
            sum += self.z[i] / (d + 0.2);
            weight += 1.0 / (d + 0.2);
        }
        (weight > 0.0).then(|| sum / weight)
    }

    fn level(&mut self, a: &sim::map::Area) {
        let inside: Vec<usize> = self.within(&a.polygon, 0.0).filter(|i| a.contains(self.at(*i))).collect();
        if inside.len() < 6 { return }
        let n = inside.len() as f32;
        let c = inside.iter().map(|i| self.at(*i)).fold(Vec2::new(0.0, 0.0), |c, p| Vec2::new(c.x + p.x / n, c.y + p.y / n));
        let mean = inside.iter().map(|i| self.soft[*i]).sum::<f32>() / n;
        let (mut xx, mut xy, mut yy, mut xz, mut yz) = (1e-3f32, 0.0f32, 1e-3f32, 0.0f32, 0.0f32);
        for &i in &inside {
            let (p, dz) = (self.at(i), self.soft[i] - mean);
            let (dx, dy) = (p.x - c.x, p.y - c.y);
            (xx, xy, yy, xz, yz) = (xx + dx * dx, xy + dx * dy, yy + dy * dy, xz + dx * dz, yz + dy * dz);
        }
        let det = (xx * yy - xy * xy).max(1e-6);
        let (sx, sy) = ((yy * xz - xy * yz) / det, (xx * yz - xy * xz) / det);
        let k = (if a.kind == AreaKind::Pitch { MAX_PITCH } else { 3.0 * MAX_PITCH } / sx.hypot(sy).max(1e-6)).min(1.0);
        for i in self.within(&a.polygon, PITCH_BLEND_M) {
            let p = self.at(i);
            let out = if a.contains(p) { 0.0 } else { a.edge_distance(p) };
            if out >= PITCH_BLEND_M { continue }
            let (plane, share) = (mean + ((p.x - c.x) * sx + (p.y - c.y) * sy) * k, 1.0 - out / PITCH_BLEND_M);
            self.z[i] += (plane - self.z[i]) * share;
            self.soft[i] += (plane - self.soft[i]) * share;
            if out == 0.0 { self.hold[i] = Hold::Fixed; }
        }
    }
}

fn divided(l: &sim::map::Lot) -> bool {
    l.residential && signed_area(&l.outline).abs() < ESTATE_M2
}

fn nodes(m: &MapData, t: &area::Terrain) -> Nodes {
    let n = t.elevations_m.len();
    let raw: Vec<f32> = t.elevations_m.iter().map(|z| z.unwrap_or(t.reference_m) - t.reference_m).collect();
    let mut g = Nodes { w: t.width as usize, h: t.height as usize, origin: Vec2::new(t.origin.x, t.origin.y), step: t.spacing_m, soft: Vec::new(), z: Vec::new(), hold: vec![Hold::Fixed; n], zone: vec![0; n], lo: vec![f32::MIN; n], hi: vec![f32::MAX; n], hill: vec![false; n], corridor: vec![false; n], cut: vec![[false; 2]; n] };
    g.soft = g.blur(&raw, (SOFT_M / g.step).round() as usize);
    g.z = g.blur(&raw, 2);
    for (li, l) in m.lots.iter().enumerate().filter(|(_, l)| divided(l)) {
        for i in g.within(&l.outline, 0.0) { if point_in_polygon(g.at(i), &l.outline) { (g.zone[i], g.hold[i]) = (li as u32 + 1, Hold::Free); } }
    }
    let mut by_wall = vec![false; n];
    for b in &m.buildings {
        for i in g.within(&b.footprint, BY_WALL_M) { by_wall[i] |= point_in_polygon(g.at(i), &b.footprint) || dist_to_boundary(&b.footprint, g.at(i)) < BY_WALL_M; }
        for i in g.within(&b.footprint, REACH_M) { if g.hold[i] == Hold::Fixed && (point_in_polygon(g.at(i), &b.footprint) || dist_to_boundary(&b.footprint, g.at(i)) < REACH_M) { g.hold[i] = Hold::Free; } }
    }
    for a in m.areas.iter().filter(|a| matches!(a.kind, AreaKind::Wood | AreaKind::Field | AreaKind::Wetland)) {
        for i in g.within(&a.polygon, 0.0) { if g.zone[i] == 0 && !by_wall[i] && a.contains(g.at(i)) { g.hold[i] = Hold::Fixed; } }
    }
    for a in m.areas.iter().filter(|a| matches!(a.kind, AreaKind::Pitch | AreaKind::Playground | AreaKind::Bare)) { g.level(a); }
    for i in 0..n {
        if g.hold[i] != Hold::Free { continue }
        let d = |a: usize, b: usize| (g.soft[b] - g.soft[a]) / (2.0 * g.step);
        let (x, y) = (i % g.w, i / g.w);
        let slope = if x == 0 || y == 0 || x + 1 == g.w || y + 1 == g.h { 0.0 } else { d(i - 1, i + 1).hypot(d(i - g.w, i + g.w)) };
        g.hill[i] = slope > HILL;
        let play = (YARD_PLAY_M + TERRACE_M * slope).min(MAX_PLAY_M);
        (g.lo[i], g.hi[i], g.z[i]) = (g.soft[i] - play, g.soft[i] + play, g.soft[i]);
    }
    let mut keep = |pts: &[Vec2], reach: f32, inside: &dyn Fn(Vec2) -> bool| {
        for i in g.within(pts, reach) { if inside(g.at(i)) { (g.hold[i], g.z[i]) = (Hold::Fixed, raw[i]); } }
    };
    for w in m.roads.iter().chain(&m.alleys).filter(|w| !w.is_bridge()) {
        let head = |p: Vec2| [(w.points[0], w.turn_start_m), (w.points[w.points.len() - 1], w.turn_end_m)].iter().any(|(q, r)| *r > 0.0 && q.dist(p) < *r + 0.3);
        keep(&w.points, w.outer_half().max(w.turn_start_m).max(w.turn_end_m) + 1.0, &|p| dist_to_way(p, w) < w.outer_half() + KEEP_M || head(p));
    }
    for w in m.paths.iter().filter(|w| w.foot_access != Some(FootAccess::Private) && !w.is_bridge()) { keep(&w.points, w.width + KEEP_M, &|p| dist_to_way(p, w) < w.width * 0.5 + KEEP_M); }
    for a in m.areas.iter().filter(|a| a.kind.street()) { keep(&a.polygon, 0.0, &|p| a.contains(p)); }
    for a in m.areas.iter().filter(|a| a.kind == AreaKind::Water && !m.is_pool(&a.polygon)) { keep(&a.polygon, SOFT_M, &|p| a.contains(p) || a.edge_distance(p) < SOFT_M); }
    let pub_roads: Vec<(Vec2, Vec2, usize)> = m.roads.iter().enumerate().filter(|(_, w)| !w.service).map(|(i, w)| {
        let (lo, hi) = bbox(&w.points);
        let r = w.outer_half() + 0.3;
        (lo - Vec2::new(r, r), hi + Vec2::new(r, r), i)
    }).collect();
    let public = |p: Vec2| pub_roads.iter().any(|&(lo, hi, i)| p.x >= lo.x && p.x <= hi.x && p.y >= lo.y && p.y <= hi.y && dist_to_way(p, &m.roads[i]) < m.roads[i].outer_half() + 0.3);
    let mut lot = vec![0.0f32; n];
    for a in m.areas.iter().filter(|a| a.kind.lot() || a.kind == AreaKind::Bay) {
        for i in g.within(&a.polygon, 0.0) { if a.contains(g.at(i)) && !public(g.at(i)) { lot[i] = 1.0; } }
    }
    for w in m.roads.iter().filter(|w| w.class == Some(StreetClass::ParkingAisle)) {
        for i in g.within(&w.points, w.width) { if dist_to_way(g.at(i), w) < w.width * 0.5 + KEEP_M && !public(g.at(i)) { lot[i] = 1.0; } }
    }
    let r = (LOT_SOFT_M / g.step).round() as usize;
    let (sum, weight) = (g.blur(&raw.iter().zip(&lot).map(|(z, k)| z * k).collect::<Vec<_>>(), r), g.blur(&lot, r));
    for i in (0..n).filter(|i| lot[*i] > 0.0) {
        let even = sum[i] / weight[i].max(1e-3);
        (g.hold[i], g.z[i], g.soft[i], g.lo[i], g.hi[i]) = (Hold::Free, even, even, even - LOT_PLAY_M, even + LOT_PLAY_M);
    }
    for w in m.paths.iter().filter(|w| w.foot_access == Some(FootAccess::Private)) {
        for i in g.within(&w.points, CORRIDOR_M) { g.corridor[i] |= dist_to_way(g.at(i), w) < CORRIDOR_M; }
    }
    for y in m.yard_objects.iter().filter(|y| y.kind == YardKind::Driveway) {
        for i in g.within(&y.outline, CORRIDOR_M) { g.corridor[i] |= point_in_polygon(g.at(i), &y.outline) || dist_to_boundary(&y.outline, g.at(i)) < CORRIDOR_M; }
    }
    g
}

fn seat(m: &mut MapData, g: &mut Nodes) {
    let mut in_building = vec![false; g.z.len()];
    for b in &m.buildings {
        for i in g.within(&b.footprint, 0.0) {
            if point_in_polygon(g.at(i), &b.footprint) { in_building[i] = true; }
        }
    }
    let road_boxes: Vec<(Vec2, Vec2, bool, usize)> = m.roads.iter().enumerate().map(|(i, w)| (false, i, w))
        .chain(m.alleys.iter().enumerate().map(|(i, w)| (true, i, w)))
        .map(|(alley, i, w)| {
            let (lo, hi) = bbox(&w.points);
            let r = w.width * 0.5 + 0.35;
            (lo - Vec2::new(r, r), hi + Vec2::new(r, r), alley, i)
        }).collect();
    let yard_floors: Vec<(Vec2, Vec2, usize)> = m.yard_objects.iter().enumerate()
        .filter(|(_, y)| matches!(y.kind, YardKind::Porch | YardKind::Deck | YardKind::Patio))
        .map(|(i, y)| { let (lo, hi) = bbox(&y.outline); (lo, hi, i) })
        .collect();
    for bi in 0..m.buildings.len() {
        let foot = m.buildings[bi].footprint.clone();
        let (flo, fhi) = bbox(&foot);
        let pad = PAD_M.max(g.step * 0.9);
        let outer: Vec<usize> = g.within(&foot, pad + g.step).filter(|&i| !in_building[i] && dist_to_boundary(&foot, g.at(i)) < pad).collect();
        if outer.is_empty() { continue }
        let mut z: Vec<f32> = outer.iter().map(|&i| if g.hold[i] == Hold::Fixed { g.z[i] } else { g.soft[i] }).collect();
        z.sort_by(f32::total_cmp);
        let fixed_z: Vec<f32> = outer.iter().filter(|i| g.hold[**i] == Hold::Fixed).map(|i| g.z[*i]).collect();
        let (street_lo, street_hi) = fixed_z.iter().fold((f32::MAX, f32::MIN), |(lo, hi), &v| (lo.min(v), hi.max(v)));
        let street_floor = if street_hi > f32::MIN {
            if street_hi - street_lo > 1.05 { (street_lo + street_hi) * 0.5 + 0.1 } else { street_hi + PLINTH_M * 0.5 }
        } else {
            f32::MIN
        };
        let hard: Vec<bool> = outer.iter().map(|&i| g.hold[i] != Hold::Fixed && { let c = m.footing(g.at(i)).cover; matches!(c, Cover::Footway | Cover::Paved | Cover::Bay) || c.carriageway() }).collect();
        let paved = hard.iter().filter(|h| **h).count() * 2 > hard.len();
        let low = if paved { z[z.len() * 8 / 10] + PLINTH_M } else { z[z.len() / 4] - BASE_PLAY_M };
        let base = m.buildings[bi].base_m.clamp(low, (z[z.len() * 7 / 10] + BASE_PLAY_M).max(low)).max(street_floor);
        let hard_at = |i: usize| outer.iter().position(|o| *o == i).is_some_and(|k| hard[k]);
        let cap = |g: &Nodes, i: usize| {
            let p = g.at(i);
            let kerb = g.within(&[p], KERB_REACH_M).filter(|&j| g.hold[j] == Hold::Fixed).map(|j| g.z[j] + KERB_SLOPE * g.at(j).dist(p)).fold(f32::MAX, f32::min);
            if g.hold[i] == Hold::Fixed { g.z[i] } else { (if hard_at(i) { g.soft[i] + BASE_PLAY_M } else { g.hi[i] + PAD_PLAY_M }).min(kerb) }
        };
        let door = crate::plots::Frame::of(m, &m.buildings[bi]).filter(|_| crate::gamify::homes::is_home(&m.buildings[bi])).map(|f| f.p(0.0, 0.5));
        let sill = door.map_or(f32::MAX, |d| outer.iter().filter(|&&i| g.at(i).dist(d) < DOOR_M).map(|&i| cap(g, i)).fold(f32::MAX, f32::min));
        let base = if sill < f32::MAX { base.min(sill + STOOP_M).max(if street_hi > f32::MIN { street_hi - 0.45 } else { f32::MIN }) } else { base };
        let base = if street_lo < f32::MAX && street_hi - street_lo <= 1.05 { base.min(street_lo + 0.65).max(street_hi - 0.45) } else { base };
        m.seat_building(bi, base);
        let floors: Vec<usize> = if crate::plots::is_home(&m.buildings[bi]) {
            yard_floors.iter()
                .filter(|&&(lo, hi, _)| lo.x <= fhi.x + 0.5 && hi.x >= flo.x - 0.5 && lo.y <= fhi.y + 0.5 && hi.y >= flo.y - 0.5)
                .map(|&(_, _, yi)| &m.yard_objects[yi])
                .filter(|y| y.outline.iter().any(|p| dist_to_boundary(&foot, *p) < 0.5))
                .flat_map(|y| g.within(&y.outline, 0.5).filter(|&i| { let p = g.at(i); !in_building[i] && (point_in_polygon(p, &y.outline) || dist_to_boundary(&y.outline, p) < 0.5) }).collect::<Vec<_>>())
                .collect()
        } else {
            Vec::new()
        };
        for &i in outer.iter().chain(&floors) {
            if g.hold[i] == Hold::Fixed {
                let p = g.at(i);
                let on_road = road_boxes.iter().any(|&(lo, hi, alley, wi)| {
                    p.x >= lo.x && p.x <= hi.x && p.y >= lo.y && p.y <= hi.y && {
                        let w = if alley { &m.alleys[wi] } else { &m.roads[wi] };
                        dist_to_way(p, w) <= w.width * 0.5 + 0.35
                    }
                });
                if !on_road && dist_to_boundary(&foot, p) < 0.85 {
                    g.z[i] = g.z[i].clamp(base - 0.62, base + 0.42);
                }
                continue;
            }
            let top = cap(g, i).min(base - PLINTH_M);
            let hi = top.max(base - 0.58).min(base - PLINTH_M);
            let lo = g.lo[i].max(base - 0.58).min(hi);
            if g.hold[i] == Hold::Pad {
                g.z[i] = ((g.z[i] + (base - PLINTH_M).clamp(lo, hi)) * 0.5).clamp(base - 0.62, base + 0.42);
                continue;
            }
            g.hi[i] = hi;
            g.lo[i] = lo;
            if hard_at(i) { g.z[i] = g.z[i].clamp(g.lo[i], g.hi[i]); g.hold[i] = Hold::Pad; continue }
            g.z[i] = (base - PLINTH_M).clamp(g.lo[i], g.hi[i]);
            g.hold[i] = Hold::Pad;
        }
        for i in g.within(&foot, 0.0).filter(|&i| point_in_polygon(g.at(i), &foot)).collect::<Vec<_>>() {
            (g.lo[i], g.hi[i], g.hold[i]) = (f32::MIN, base - PLINTH_M, Hold::Free);
            g.z[i] = g.z[i].min(g.hi[i]);
        }
    }
}

fn walls(m: &MapData, g: &Nodes) -> Vec<Vec<Vec2>> {
    let mut out: Vec<Vec<Vec2>> = Vec::new();
    for (li, l) in m.lots.iter().enumerate().filter(|(_, l)| divided(l)) {
        let mut runs = vec![Vec::new()];
        for k in 0..l.outline.len() {
            let (a, b) = (l.outline[k], l.outline[(k + 1) % l.outline.len()]);
            let n = (a.dist(b) / 0.5).ceil().max(1.0) as usize;
            for i in 0..=n {
                let p = a.lerp(b, i as f32 / n as f32);
                let step = g.side(p, li as u32 + 1, true).zip(g.side(p, li as u32 + 1, false)).map_or(0.0, |(i, o)| (i - o).abs());
                let clear = step > MIN_STEP_M && m.in_bounds(p) && !g.within(&[p], 0.0).any(|i| g.corridor[i])
                    && !m.buildings.iter().any(|b| point_in_polygon(p, &b.footprint) || dist_to_boundary(&b.footprint, p) < 0.15)
                    && !m.roads.iter().chain(&m.alleys).any(|w| dist_to_way(p, w) < w.outer_half() - 0.1)
                    && !out.iter().any(|w| w.windows(2).any(|s| dist_seg(p, s[0], s[1]) < 0.7));
                if clear { runs.last_mut().unwrap().push(p) } else if !runs[runs.len() - 1].is_empty() { runs.push(Vec::new()) }
            }
        }
        out.extend(runs.into_iter().filter(|r| line_length(r) > MIN_WALL_M).map(|r| simplify_line(&r, 0.03)));
    }
    for b in m.buildings.iter().filter(|b| crate::plots::is_home(b)) {
        let sign = signed_area(&b.footprint).signum();
        for k in 0..b.footprint.len() {
            let (a, c) = (b.footprint[k], b.footprint[(k + 1) % b.footprint.len()]);
            let l = a.dist(c);
            let u = (c - a) / l.max(1e-3);
            let at = |s: f32, d: f32| a + u * s - u.perp() * (sign * d);
            let mut runs = vec![Vec::new()];
            for i in 0..=(l / 0.5) as usize {
                let (near, p, far) = (at(i as f32 * 0.5, 0.5), at(i as f32 * 0.5, TERRACE_EDGE_M), at(i as f32 * 0.5, TERRACE_EDGE_M + 1.2));
                let clear = [near, p, far].iter().all(|q| m.in_bounds(*q)) && (g.height(near) - g.height(far)).abs() > TERRACE_STEP_M && !g.within(&[p], 0.0).any(|i| g.corridor[i])
                    && !m.buildings.iter().any(|b| point_in_polygon(p, &b.footprint) || dist_to_boundary(&b.footprint, p) < TERRACE_EDGE_M - 0.1)
                    && !m.roads.iter().chain(&m.alleys).any(|w| dist_to_way(p, w) < w.outer_half() + 0.2)
                    && !out.iter().any(|w| w.windows(2).any(|s| dist_seg(p, s[0], s[1]) < 0.7));
                if clear { runs.last_mut().unwrap().push(p) } else if !runs[runs.len() - 1].is_empty() { runs.push(Vec::new()) }
            }
            out.extend(runs.into_iter().filter(|r| line_length(r) > MIN_WALL_M).map(|r| simplify_line(&r, 0.03)));
        }
    }
    out
}

fn dense(w: &[Vec2]) -> Vec<Vec2> {
    let mut out = vec![w[0]];
    for s in w.windows(2) {
        let n = (s[0].dist(s[1]) / 0.5).ceil().max(1.0) as usize;
        out.extend((1..=n).map(|k| s[0].lerp(s[1], k as f32 / n as f32)));
    }
    out
}

fn onto_walls(m: &mut MapData) {
    m.build_index();
    let segs: Vec<(Vec2, Vec2)> = m.walls.iter().flat_map(|w| w.windows(2).map(|s| (s[0], s[1]))).collect();
    let moved: Vec<Vec<Vec2>> = m.fences.iter().map(|f| {
        if matches!(f.source, sim::map::Source::Observed | sim::map::Source::Lidar) || !f.points.windows(2).any(|s| segs.iter().any(|(a, b)| dist_seg(*a, s[0], s[1]) < STAND_M || dist_seg(*b, s[0], s[1]) < STAND_M || dist_seg(s[0], *a, *b) < STAND_M)) { return f.points.clone() }
        let moved_pts: Vec<Vec2> = dense(&f.points).into_iter().map(|p| {
            let Some((a, b)) = segs.iter().filter(|(a, b)| dist_seg(p, *a, *b) < STAND_M).min_by(|x, y| dist_seg(p, x.0, x.1).total_cmp(&dist_seg(p, y.0, y.1))) else { return p };
            let n = (*b - *a).norm().perp();
            let off = (p - *a).dot(n);
            let at = |d: f32| p + n * (d - off);
            let q = if m.terrain_height(at(0.28)) >= m.terrain_height(at(-0.28)) { at(0.28) } else { at(-0.28) };
            if m.in_bounds(q) && !m.footing(q).cover.carriageway() && !m.is_blocked(q) { q } else { p }
        }).collect();
        area::geom::simplify_line(&moved_pts, 0.03)
    }).collect();
    for (fi, points) in moved.into_iter().enumerate() {
        let before = m.fences[fi].length();
        m.fences[fi].points = points;
        let scale = m.fences[fi].length() / before.max(1e-3);
        for o in m.openings.iter_mut().filter(|o| o.fence as usize == fi) { (o.s0, o.s1) = (o.s0 * scale, o.s1 * scale); }
    }
}

pub fn breach(m: &mut MapData, line: &[Vec2]) {
    let near = |p: &Vec2| line.windows(2).any(|s| dist_seg(*p, s[0], s[1]) < CORRIDOR_M);
    let walls = std::mem::take(&mut m.walls);
    let styles = std::mem::take(&mut m.wall_styles);
    for (old_i, w) in walls.into_iter().enumerate() {
        if w.len() < 2 { continue }
        let start = m.walls.len();
        let pts = dense(&w);
        if !pts.iter().any(near) {
            m.walls.push(w);
        } else {
            m.walls.extend(pts.split(near).filter(|r| r.len() > 2).map(|r| area::geom::simplify_line(r, 0.03)));
        }
        for ws in styles.iter().filter(|s| s.wall as usize == old_i) {
            for ni in start..m.walls.len() {
                m.wall_styles.push(sim::map::WallStyle { wall: ni as u32, ..*ws });
            }
        }
    }
    m.invalidate_index();
}

fn wall_mids(fp: &[Vec2]) -> Vec<Vec2> {
    let s = signed_area(fp).signum();
    (0..fp.len()).map(|i| {
        let (p, q) = (fp[i], fp[(i + 1) % fp.len()]);
        p.lerp(q, 0.5) - ((q - p) / p.dist(q).max(1e-3)).perp() * (s * 0.6)
    }).collect()
}

pub fn grade(m: &mut MapData) {
    let Some(mut t) = m.terrain.clone() else { return };
    let mut g = nodes(m, &t);
    m.build_index();
    seat(m, &mut g);
    g.solve(SWEEPS);
    g.part();
    g.solve(SWEEPS);
    m.walls.extend(walls(m, &g));
    g.cut.fill([false; 2]);
    for s in m.walls.iter().flat_map(|w| w.windows(2)) {
        for i in g.within(s, g.step) {
            for (d, j) in [(0, i + 1), (1, i + g.w)] {
                if j < g.z.len() && (d > 0 || (i + 1) % g.w > 0) && seg_intersect(g.at(i), g.at(j), s[0], s[1]).is_some() { g.cut[i][d] = true; }
            }
        }
    }
    g.solve(SWEEPS / 2);
    g.ease();
    g.relax(0.88 * g.step, 45);
    t.elevations_m = g.z.iter().map(|z| Some(z + t.reference_m)).collect();
    m.terrain = Some(t);
    m.build_index();
    for bi in 0..m.buildings.len() {
        if !crate::gamify::homes::is_home(&m.buildings[bi]) { continue }
        let zs: Vec<f32> = wall_mids(&m.buildings[bi].footprint).into_iter().filter(|&p| !m.is_blocked(p)).map(|p| m.terrain_height(p)).collect();
        if zs.is_empty() { continue }
        let cur = m.buildings[bi].base_m;
        let bad = |b: f32| zs.iter().filter(|&&z| z - b > 0.5 || z - b < -0.7).count();
        if bad(cur) == 0 { continue }
        let (lo, hi) = zs.iter().fold((f32::MAX, f32::MIN), |(a, b), &v| (a.min(v), b.max(v)));
        let best = (0..=24).map(|k| lo - 0.1 + (hi - lo + 0.8) * k as f32 / 24.0)
            .min_by(|&a, &b| bad(a).cmp(&bad(b)).then((a - cur).abs().total_cmp(&(b - cur).abs())))
            .unwrap_or(cur);
        if bad(best) < bad(cur) { m.seat_building(bi, best); }
    }
    if let Some(mut t) = m.terrain.take() {
        let road_boxes: Vec<(Vec2, Vec2, bool, usize)> = m.roads.iter().enumerate().map(|(i, w)| (false, i, w))
            .chain(m.alleys.iter().enumerate().map(|(i, w)| (true, i, w)))
            .map(|(alley, i, w)| {
                let (lo, hi) = bbox(&w.points);
                let r = w.width * 0.5 + 0.35;
                (lo - Vec2::new(r, r), hi + Vec2::new(r, r), alley, i)
            }).collect();
        let bld_boxes: Vec<(Vec2, Vec2)> = m.buildings.iter().map(|b| bbox(&b.footprint)).collect();
        let on_road = |p: Vec2| road_boxes.iter().any(|&(lo, hi, alley, wi)| {
            p.x >= lo.x && p.x <= hi.x && p.y >= lo.y && p.y <= hi.y && {
                let w = if alley { &m.alleys[wi] } else { &m.roads[wi] };
                dist_to_way(p, w) <= w.width * 0.5 + 0.35
            }
        });
        for (bi, b) in m.buildings.iter().enumerate().filter(|(_, b)| crate::gamify::homes::is_home(b)) {
            for out in wall_mids(&b.footprint) {
                if on_road(out) || m.is_blocked(out) { continue }
                let z = t.sample(out).unwrap_or(b.base_m);
                if z > b.base_m + 0.45 || z < b.base_m - 0.65 {
                    let (lo_cap, hi_cap) = (b.base_m - 0.55, b.base_m + 0.35);
                    for gi in g.within(&[out], g.step * 1.1) {
                        let gp = g.at(gi);
                        if !on_road(gp) && gp.dist(out) <= g.step * 1.1 {
                            if z > b.base_m + 0.45 && g.z[gi] > hi_cap { g.z[gi] = hi_cap; }
                            if z < b.base_m - 0.65 && g.z[gi] < lo_cap && !m.buildings.iter().enumerate().any(|(oi, ob)| {
                                if oi == bi { return false }
                                let (lo, hi) = bld_boxes[oi];
                                gp.x >= lo.x - 1.2 && gp.x <= hi.x + 1.2 && gp.y >= lo.y - 1.2 && gp.y <= hi.y + 1.2
                                    && (point_in_polygon(gp, &ob.footprint) && ob.base_m - PLINTH_M < lo_cap || crate::plots::is_home(ob) && dist_to_boundary(&ob.footprint, gp) < 1.2 && ob.base_m + 0.35 < lo_cap)
                            }) {
                                g.z[gi] = lo_cap;
                            }
                        }
                    }
                }
            }
        }
        g.relax(0.72 * g.step, 45);
        t.elevations_m = g.z.iter().map(|z| Some(z + t.reference_m)).collect();
        m.terrain = Some(t);
    }
    m.roof_links = sim::map::derive_roof_links(m);
    onto_walls(m);
}
