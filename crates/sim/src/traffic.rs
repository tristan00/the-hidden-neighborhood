use crate::body::solids::{Form, Owner, Solid, Solids};
use crate::geom::{self, Pt};
use crate::replay::hash::Hasher;
use crate::world::Agent;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::OnceLock;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    pub gap_m: f64,
    pub headway_s: f64,
    pub look_m: f64,
    pub kind: BTreeMap<String, Kind>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Kind {
    pub size: [f64; 3],
    pub cruise: f64,
    pub accel: f64,
    pub brake: f64,
}

static D: OnceLock<Def> = OnceLock::new();
pub fn def() -> &'static Def {
    map::defs::once(&D, "sim/traffic")
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Route {
    pub kind: String,
    pub line: Vec<Pt>,
    pub per_hour: Vec<f64>,
}

#[derive(Clone, Debug)]
pub struct Vehicle {
    pub id: u32,
    pub route: usize,
    pub s: f64,
    pub v: f64,
    pub stop_s: Option<f64>,
    pub stop_until: f64,
}

pub struct Traffic {
    pub routes: Vec<Route>,
    pub vehicles: Vec<Vehicle>,
    next_id: u32,
    seed: u64,
    modulated: bool,
    next: Vec<f64>,
    route_bb: Vec<[f64; 4]>,
    route_len: Vec<f64>,
    route_cum: Vec<Vec<f64>>,
    route_kind: Vec<&'static Kind>,
    route_stop: Vec<Option<f64>>,
    lane_inv: f64,
    lane_grid: map::gx::GridMap<(i64, i64), Vec<(u16, u16)>>,
    pub(crate) next_horn: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct TrafficEvent {
    pub agent: usize,
    pub push: Pt,
    pub struck: bool,
}

fn lerp_curve(pts: &[(f64, f64)], h: f64) -> f64 {
    let h = h.rem_euclid(24.0);
    for w in pts.windows(2) {
        if h >= w[0].0 && h <= w[1].0 {
            let t = (h - w[0].0) / (w[1].0 - w[0].0).max(f64::EPSILON);
            return w[0].1 + (w[1].1 - w[0].1) * t;
        }
    }
    pts.first().map_or(1.0, |p| p.1)
}

pub fn diurnal_mult(hour: f64, weekend: bool) -> f64 {
    const WEEKDAY: &[(f64, f64)] = &[
        (0.0, 0.14),
        (4.0, 0.10),
        (6.0, 0.48),
        (8.0, 1.55),
        (10.0, 0.90),
        (13.0, 0.85),
        (15.5, 1.25),
        (17.5, 1.60),
        (19.5, 0.92),
        (21.5, 0.45),
        (23.0, 0.22),
        (24.0, 0.14),
    ];
    const WEEKEND: &[(f64, f64)] = &[
        (0.0, 0.18),
        (5.0, 0.12),
        (8.0, 0.45),
        (10.5, 1.05),
        (13.0, 1.25),
        (16.0, 1.18),
        (19.0, 0.88),
        (21.5, 0.50),
        (23.0, 0.28),
        (24.0, 0.18),
    ];
    lerp_curve(if weekend { WEEKEND } else { WEEKDAY }, hour)
}

#[inline]
fn hash_unit(a: u64, b: u64) -> f64 {
    let mut x = a.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ b.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 30;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 27;
    ((x >> 11) as f64) * (1.0 / ((1u64 << 53) as f64))
}

fn end_dir(line: &[Pt]) -> Pt {
    if line.len() < 2 {
        return [1.0, 0.0];
    }
    geom::norm(geom::sub(line[line.len() - 1], line[line.len() - 2]))
}

fn start_dir(line: &[Pt]) -> Pt {
    if line.len() < 2 {
        return [1.0, 0.0];
    }
    geom::norm(geom::sub(line[1], line[0]))
}

fn chain_flows(raw: Vec<(String, Vec<Pt>, [f64; 2], f64, f64)>) -> Vec<(String, Vec<Pt>, [f64; 2], f64, f64)> {
    const JOIN_M: f64 = 3.5;
    const MIN_DOT: f64 = 0.45;
    const MAX_CHAIN_M: f64 = 650.0;
    let inv = 1.0 / JOIN_M;
    let cell_of = |p: Pt| ((p[0] * inv).floor() as i64, (p[1] * inv).floor() as i64);
    let mut by_start: map::gx::GridMap<(i64, i64), Vec<usize>> = map::gx::GridMap::default();
    let mut by_end: map::gx::GridMap<(i64, i64), Vec<usize>> = map::gx::GridMap::default();
    let sdirs: Vec<Pt> = raw.iter().map(|r| start_dir(&r.1)).collect();
    let edirs: Vec<Pt> = raw.iter().map(|r| end_dir(&r.1)).collect();
    for (j, r) in raw.iter().enumerate() {
        by_start.entry(cell_of(r.1[0])).or_default().push(j);
        by_end.entry(cell_of(*r.1.last().unwrap())).or_default().push(j);
    }
    let mut used = vec![false; raw.len()];
    let mut out = Vec::new();
    for seed_i in 0..raw.len() {
        if used[seed_i] {
            continue;
        }
        used[seed_i] = true;
        let kind = raw[seed_i].0.clone();
        let mut line = raw[seed_i].1.clone();
        let mut active = raw[seed_i].2;
        let mut rate = raw[seed_i].3;
        let mut len = raw[seed_i].4;
        loop {
            if len >= MAX_CHAIN_M {
                break;
            }
            let tail = *line.last().unwrap();
            let head = line[0];
            let td = end_dir(&line);
            let (cx, cy) = cell_of(tail);
            let mut best: Option<(f64, usize)> = None;
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let Some(bucket) = by_start.get(&(cx + dx, cy + dy)) else { continue };
                    for &j in bucket {
                        if used[j] || raw[j].0 != kind {
                            continue;
                        }
                        let cand = &raw[j].1;
                        let gap = geom::dist(tail, cand[0]);
                        if gap > JOIN_M || geom::dist(*cand.last().unwrap(), head) < 15.0 {
                            continue;
                        }
                        let align = geom::dot(td, sdirs[j]);
                        if align < MIN_DOT {
                            continue;
                        }
                        let sc = align * 10.0 - gap + raw[j].3.sqrt() * 0.15;
                        if best.is_none_or(|(bs, bi)| sc > bs || (sc == bs && j < bi)) {
                            best = Some((sc, j));
                        }
                    }
                }
            }
            let Some((_, j)) = best else { break };
            used[j] = true;
            let cand = &raw[j].1;
            let skip = usize::from(geom::dist(tail, cand[0]) < 0.5);
            line.extend_from_slice(&cand[skip..]);
            len += raw[j].4;
            if raw[j].3 > rate {
                rate = raw[j].3;
                active = raw[j].2;
            }
        }
        loop {
            if len >= MAX_CHAIN_M {
                break;
            }
            let head = line[0];
            let tail = *line.last().unwrap();
            let hd = start_dir(&line);
            let (cx, cy) = cell_of(head);
            let mut best: Option<(f64, usize)> = None;
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let Some(bucket) = by_end.get(&(cx + dx, cy + dy)) else { continue };
                    for &j in bucket {
                        if used[j] || raw[j].0 != kind {
                            continue;
                        }
                        let cand = &raw[j].1;
                        let ctail = *cand.last().unwrap();
                        let gap = geom::dist(ctail, head);
                        if gap > JOIN_M || geom::dist(cand[0], tail) < 15.0 {
                            continue;
                        }
                        let align = geom::dot(edirs[j], hd);
                        if align < MIN_DOT {
                            continue;
                        }
                        let sc = align * 10.0 - gap + raw[j].3.sqrt() * 0.15;
                        if best.is_none_or(|(bs, bi)| sc > bs || (sc == bs && j < bi)) {
                            best = Some((sc, j));
                        }
                    }
                }
            }
            let Some((_, j)) = best else { break };
            used[j] = true;
            let cand = &raw[j].1;
            let drop_last = usize::from(geom::dist(*cand.last().unwrap(), head) < 0.5);
            let mut prefix = cand[..cand.len() - drop_last].to_vec();
            prefix.append(&mut line);
            line = prefix;
            len += raw[j].4;
            if raw[j].3 > rate {
                rate = raw[j].3;
                active = raw[j].2;
            }
        }
        out.push((kind, line, active, rate, len));
    }
    out
}

impl Traffic {
    pub fn new(routes: &[Route]) -> Traffic {
        let kinds = &def().kind;
        let route_bb = routes
            .iter()
            .map(|r| {
                let (lo, hi) = geom::bbox(r.line.iter());
                [lo[0], lo[1], hi[0], hi[1]]
            })
            .collect();
        let mut route_cum = Vec::with_capacity(routes.len());
        let mut route_len = Vec::with_capacity(routes.len());
        let mut route_kind = Vec::with_capacity(routes.len());
        for r in routes {
            let mut cum = Vec::with_capacity(r.line.len());
            let mut acc = 0.0;
            if !r.line.is_empty() {
                cum.push(0.0);
                for w in r.line.windows(2) {
                    acc += geom::dist(w[0], w[1]);
                    cum.push(acc);
                }
            }
            route_len.push(acc);
            route_cum.push(cum);
            let k = kinds.get(&r.kind).unwrap_or_else(|| panic!("vehicle kind {} is not in defs/sim/traffic.toml", r.kind));
            route_kind.push(k);
        }
        let route_stop = vec![None; routes.len()];
        let lane_cell = 8.0;
        let lane_inv = 1.0 / lane_cell;
        let mut lane_grid: map::gx::GridMap<(i64, i64), Vec<(u16, u16)>> = map::gx::GridMap::default();
        for (ri, r) in routes.iter().enumerate() {
            if ri > u16::MAX as usize {
                break;
            }
            for (si, w) in r.line.windows(2).enumerate() {
                if si > u16::MAX as usize {
                    break;
                }
                let x0 = (w[0][0].min(w[1][0]) * lane_inv).floor() as i64;
                let x1 = (w[0][0].max(w[1][0]) * lane_inv).floor() as i64;
                let y0 = (w[0][1].min(w[1][1]) * lane_inv).floor() as i64;
                let y1 = (w[0][1].max(w[1][1]) * lane_inv).floor() as i64;
                for cy in y0..=y1 {
                    for cx in x0..=x1 {
                        lane_grid.entry((cx, cy)).or_default().push((ri as u16, si as u16));
                    }
                }
            }
        }
        Traffic {
            routes: routes.to_vec(),
            vehicles: vec![],
            next_id: 0,
            seed: 0,
            modulated: false,
            next: vec![0.0; routes.len()],
            route_bb,
            route_len,
            route_cum,
            route_kind,
            route_stop,
            lane_inv,
            lane_grid,
            next_horn: 0.0,
        }
    }

    pub fn from_layer(half_size: f64, layer: &map::game::GameLayer, extra: &[Route], bare: bool, seed: u64, start_hour: f64, weekend: bool, stop_hints: &[Pt]) -> Traffic {
        let mut routes = extra.to_vec();
        if !bare {
            let kinds = &def().kind;
            let mut raw: Vec<(String, Vec<Pt>, [f64; 2], f64, f64)> = layer
                .flows
                .iter()
                .filter(|f| f.headway > 0.0 && f.path.len() >= 2 && kinds.contains_key(&f.kind))
                .filter(|f| f.path.iter().any(|p| p[0].abs() < half_size && p[1].abs() < half_size))
                .filter_map(|f| {
                    let len = geom::line_length(&f.path);
                    if len < 8.0 {
                        return None;
                    }
                    let rate = crate::clock::Clock::hour_secs() / f.headway;
                    Some((f.kind.clone(), f.path.clone(), f.active, rate, len))
                })
                .collect();
            raw.sort_by(|a, b| (b.0 != "car").cmp(&(a.0 != "car")).then(b.3.total_cmp(&a.3)).then(b.4.total_cmp(&a.4)));
            let chained = chain_flows(raw);
            let mut special: Vec<_> = chained.iter().filter(|c| c.0 != "car" && c.4 >= 15.0).cloned().collect();
            let mut cars: Vec<_> = chained.into_iter().filter(|c| c.0 == "car" && c.4 >= 25.0).collect();
            let score = |c: &(String, Vec<Pt>, [f64; 2], f64, f64)| c.3.sqrt() * c.4.min(450.0);
            special.sort_by(|a, b| score(b).total_cmp(&score(a)));
            cars.sort_by(|a, b| score(b).total_cmp(&score(a)));
            let mut picked: Vec<_> = special.into_iter().take(4).collect();
            let car_slots = 24usize.saturating_sub(picked.len());
            picked.extend(cars.into_iter().take(car_slots));
            for (rank, (kind, line, active, rate, _)) in picked.into_iter().enumerate() {
                let night_floor = if kind == "car" && rank < 10 { (rate * 0.16).clamp(2.0, 8.0) } else { 0.0 };
                let per_hour: Vec<f64> = (0..24)
                    .map(|h| {
                        let hh = h as f64 + 0.5;
                        let mult = diurnal_mult(hh, false);
                        if crate::mind::choose::in_hours(hh, active) {
                            (rate * mult).max(night_floor)
                        } else {
                            night_floor * (0.65 + 0.35 * mult)
                        }
                    })
                    .collect();
                routes.push(Route { kind, line, per_hour });
            }
        }
        let mut t = Self::new(&routes);
        t.seed = seed;
        t.modulated = !bare && extra.is_empty();
        if t.modulated {
            for r in 0..t.routes.len() {
                if !matches!(t.routes[r].kind.as_str(), "van" | "bus") || t.route_len[r] < 45.0 {
                    continue;
                }
                let len = t.route_len[r];
                let mut best: Option<(f64, f64)> = None;
                for &hp in stop_hints {
                    let (_, d2, s) = closest_with_s(&t.routes[r].line, &t.route_cum[r], hp);
                    if d2 <= 20.0 * 20.0 && s >= 14.0 && s <= len - 14.0 {
                        if best.is_none_or(|(bd, _)| d2 < bd) {
                            best = Some((d2, s));
                        }
                    }
                }
                t.route_stop[r] = best.map(|(_, s)| s).or_else(|| {
                    let u = 0.35 + 0.30 * hash_unit(seed ^ 0x62E1_0A39, r as u64);
                    Some(len * u)
                });
            }
        }
        t.warm_start(0.0, start_hour, weekend);
        t
    }

    #[inline]
    fn weekend_scale(&self, hour: f64, weekend: bool) -> f64 {
        if self.modulated && weekend {
            diurnal_mult(hour, true) / diurnal_mult(hour, false).max(0.05)
        } else {
            1.0
        }
    }

    #[inline]
    fn vehicle_cruise(&self, route: usize, id: u32) -> f64 {
        let base = self.route_kind[route].cruise;
        if self.modulated {
            base * (0.88 + 0.24 * hash_unit(self.seed ^ 0xA105_4219, id as u64))
        } else {
            base
        }
    }

    pub fn warm_start(&mut self, now: f64, hour: f64, weekend: bool) {
        if !self.modulated || self.routes.is_empty() {
            return;
        }
        self.vehicles.clear();
        let hour_secs = crate::clock::Clock::hour_secs();
        let wk_scale = self.weekend_scale(hour, weekend);
        let mut seeded = 0usize;
        let phase_salt = (now as u64).wrapping_mul(0x9E37_79B9);
        for r in 0..self.routes.len() {
            let base_rate = self.routes[r].per_hour.get((hour.rem_euclid(24.0)) as usize).copied().unwrap_or(0.0);
            let rate = base_rate * wk_scale;
            let u = hash_unit(self.seed ^ 0x51A9_9E21 ^ phase_salt, r as u64);
            if rate > 0.0 {
                let hw = hour_secs / rate;
                self.next[r] = now + hw * (0.08 + 0.85 * u);
                let len = self.route_len[r];
                let k = self.route_kind[r];
                let expected = (rate / hour_secs) * (len / k.cruise.max(1.0));
                if seeded < 8 && len >= 60.0 && hash_unit(self.seed ^ 0x70A5_1123 ^ phase_salt, r as u64) < expected.clamp(0.0, 0.85) {
                    let id = self.next_id;
                    self.next_id = self.next_id.wrapping_add(1);
                    let pos_u = 0.15 + 0.70 * hash_unit(self.seed ^ 0x33C7_9A01, id as u64);
                    let cruise = self.vehicle_cruise(r, id);
                    let s0 = len * pos_u;
                    let stop_s = self.stop_for_trip(r, hour).filter(|&ss| ss > s0 + 18.0);
                    self.vehicles.push(Vehicle { id, route: r, s: s0, v: cruise, stop_s, stop_until: 0.0 });
                    seeded += 1;
                }
            } else {
                self.next[r] = now;
            }
        }
    }

    #[inline]
    fn stop_for_trip(&self, route: usize, hour: f64) -> Option<f64> {
        if !self.modulated {
            return None;
        }
        match self.routes[route].kind.as_str() {
            "bus" => self.route_stop[route],
            "van" if crate::mind::choose::in_hours(hour, [7.0, 18.0]) => self.route_stop[route],
            _ => None,
        }
    }

    pub fn headlight_lux(&self, p: Pt) -> f64 {
        let mut lux = 0.0;
        for v in &self.vehicles {
            if v.v <= 0.4 {
                continue;
            }
            let (front, dir) = self.place(v);
            let rel = geom::sub(p, front);
            let fwd = geom::dot(rel, dir);
            if fwd > 0.0 && fwd < 24.0 {
                let lat = geom::dot(rel, geom::perp(dir)).abs();
                if lat < 2.2 + fwd * 0.22 {
                    lux += 420.0 / (fwd * fwd + lat * lat + 4.0);
                }
            }
        }
        lux
    }

    pub fn place(&self, v: &Vehicle) -> (Pt, Pt) {
        let line = &self.routes[v.route].line;
        let cum = &self.route_cum[v.route];
        if line.len() < 2 {
            return (line.first().copied().unwrap_or([0.0, 0.0]), [1.0, 0.0]);
        }
        let s = v.s.max(0.0);
        let idx = cum.partition_point(|&c| c < s);
        if idx == 0 {
            let d = geom::norm(geom::sub(line[1], line[0]));
            return (line[0], d);
        }
        if idx >= line.len() {
            let last = line.len() - 1;
            let d = geom::norm(geom::sub(line[last], line[last - 1]));
            return (line[last], d);
        }
        let prev = idx - 1;
        let seg_len = cum[idx] - cum[prev];
        let t = if seg_len > 0.0 { (s - cum[prev]) / seg_len } else { 0.0 };
        let d = geom::norm(geom::sub(line[idx], line[prev]));
        (geom::lerp(line[prev], line[idx], t), d)
    }

    pub fn near_lane(&self, p: Pt, dist: f64) -> bool {
        if self.lane_grid.is_empty() {
            return false;
        }
        let d2 = dist * dist;
        let x0 = ((p[0] - dist) * self.lane_inv).floor() as i64;
        let x1 = ((p[0] + dist) * self.lane_inv).floor() as i64;
        let y0 = ((p[1] - dist) * self.lane_inv).floor() as i64;
        let y1 = ((p[1] + dist) * self.lane_inv).floor() as i64;
        for cy in y0..=y1 {
            for cx in x0..=x1 {
                let Some(segs) = self.lane_grid.get(&(cx, cy)) else { continue };
                for &(ri, si) in segs {
                    let line = &self.routes[ri as usize].line;
                    let (q, _) = geom::seg_closest(p, line[si as usize], line[si as usize + 1]);
                    let dx = p[0] - q[0];
                    let dy = p[1] - q[1];
                    if dx * dx + dy * dy <= d2 {
                        return true;
                    }
                }
            }
        }
        false
    }

    pub fn lane_threat(&self, p: Pt, dist: f64, look_m: f64) -> bool {
        if self.vehicles.is_empty() || self.lane_grid.is_empty() {
            return false;
        }
        let d2 = dist * dist;
        let x0 = ((p[0] - dist) * self.lane_inv).floor() as i64;
        let x1 = ((p[0] + dist) * self.lane_inv).floor() as i64;
        let y0 = ((p[1] - dist) * self.lane_inv).floor() as i64;
        let y1 = ((p[1] + dist) * self.lane_inv).floor() as i64;
        for cy in y0..=y1 {
            for cx in x0..=x1 {
                let Some(segs) = self.lane_grid.get(&(cx, cy)) else { continue };
                for &(ri, si) in segs {
                    let r = ri as usize;
                    if !self.vehicles.iter().any(|v| v.route == r && v.v >= 1.5) {
                        continue;
                    }
                    let line = &self.routes[r].line;
                    let idx = si as usize;
                    let (q, t) = geom::seg_closest(p, line[idx], line[idx + 1]);
                    let dx = p[0] - q[0];
                    let dy = p[1] - q[1];
                    if dx * dx + dy * dy <= d2 {
                        let cum = &self.route_cum[r];
                        let s = cum[idx] + t * (cum[idx + 1] - cum[idx]);
                        for v in &self.vehicles {
                            if v.route == r && v.v >= 1.5 {
                                let ahead = s - v.s;
                                if ahead > -2.0 && ahead <= look_m {
                                    return true;
                                }
                            }
                        }
                    }
                }
            }
        }
        false
    }

    fn corner_scale(&self, route: usize, s: f64) -> f64 {
        let line = &self.routes[route].line;
        let cum = &self.route_cum[route];
        if line.len() < 3 {
            return 1.0;
        }
        let mut idx = cum.partition_point(|&c| c < s);
        if idx == 0 {
            idx = 1;
        }
        let mut min_dot = 1.0f64;
        while idx + 1 < line.len() && cum[idx] <= s + 14.0 {
            let d1 = geom::norm(geom::sub(line[idx], line[idx - 1]));
            let d2 = geom::norm(geom::sub(line[idx + 1], line[idx]));
            min_dot = min_dot.min(geom::dot(d1, d2));
            idx += 1;
        }
        if min_dot < 0.94 {
            ((min_dot + 1.0) * 0.5).clamp(0.38, 1.0)
        } else {
            1.0
        }
    }

    pub fn step(
        &mut self,
        solids: &mut Solids,
        agents: &[Agent],
        agent_index: &crate::mind::perceive::AgentIndex,
        hour: f64,
        weekend: bool,
        dt: f64,
        now: f64,
    ) -> Vec<TrafficEvent> {
        let mut events = vec![];
        if self.routes.is_empty() && self.vehicles.is_empty() {
            return events;
        }
        let d = def();
        let wk_scale = self.weekend_scale(hour, weekend);
        for r in 0..self.routes.len() {
            let rate = self.routes[r].per_hour.get(hour as usize).copied().unwrap_or(0.0) * wk_scale;
            if rate <= 0.0 || now < self.next[r] {
                continue;
            }
            let k = self.route_kind[r];
            let clear = self.vehicles.iter().filter(|v| v.route == r).all(|v| v.s > k.size[0] + d.gap_m);
            if clear {
                let id = self.next_id;
                self.next_id = self.next_id.wrapping_add(1);
                let v0 = self.vehicle_cruise(r, id);
                let stop_s = self.stop_for_trip(r, hour);
                self.vehicles.push(Vehicle { id, route: r, s: 0.0, v: v0, stop_s, stop_until: 0.0 });
            }
            let jitter = if self.modulated {
                0.72 + 0.56 * hash_unit(self.seed ^ 0x4B21_7713, (r as u64).wrapping_mul(131) ^ self.next_id as u64)
            } else {
                1.0
            };
            self.next[r] = now + (crate::clock::Clock::hour_secs() / rate) * jitter;
        }
        if self.vehicles.is_empty() {
            solids.dynamic.clear();
            return events;
        }
        let n = self.vehicles.len();
        let placed: Vec<(Pt, Pt)> = self.vehicles.iter().map(|v| self.place(v)).collect();
        let mut acc = vec![0.0; n];
        for (i, a) in acc.iter_mut().enumerate() {
            let v = &self.vehicles[i];
            let k = self.route_kind[v.route];
            let (vfront, vdir) = placed[i];
            let half_w = k.size[1] * 0.5;
            let mut gap = f64::INFINITY;
            let mut dv = 0.0;
            if now < v.stop_until {
                gap = 0.05;
                dv = v.v;
            } else if let Some(ss) = v.stop_s {
                let rem = ss - v.s;
                if rem > 0.0 && rem < 22.0 && rem < gap {
                    gap = rem.max(0.1);
                    dv = v.v;
                }
            }
            for (j, o) in self.vehicles.iter().enumerate() {
                if j == i {
                    continue;
                }
                let ok = self.route_kind[o.route];
                if o.route == v.route {
                    if o.s > v.s {
                        let g = o.s - ok.size[0] - v.s;
                        if g < gap {
                            gap = g;
                            dv = v.v - o.v;
                        }
                    }
                } else {
                    let (ofront, odir) = placed[j];
                    let omid = geom::sub(ofront, geom::mul(odir, ok.size[0] * 0.5));
                    let rel = geom::sub(omid, vfront);
                    let fwd = geom::dot(rel, vdir);
                    if fwd > 0.0 && fwd < d.look_m {
                        let lat = geom::dot(rel, geom::perp(vdir)).abs();
                        let clear_w = half_w + ok.size[1] * 0.5 + 1.2;
                        let o_fwd = geom::dot(geom::sub(vfront, ofront), odir);
                        let yield_to_other = o_fwd <= 0.0 || fwd > o_fwd + 0.5 || ((fwd - o_fwd).abs() <= 0.5 && v.id > o.id);
                        if lat < clear_w && yield_to_other {
                            let g = (fwd - ok.size[0] * 0.5 - 0.8).max(0.1);
                            if g < gap {
                                gap = g;
                                dv = v.v;
                            }
                        }
                    }
                    let det = vdir[0] * odir[1] - vdir[1] * odir[0];
                    if det.abs() > 0.25 {
                        let dpos = geom::sub(ofront, vfront);
                        let dist_v = (dpos[0] * odir[1] - dpos[1] * odir[0]) / det;
                        let dist_o = (dpos[0] * vdir[1] - dpos[1] * vdir[0]) / det;
                        if dist_v > 0.0 && dist_v < d.look_m && dist_o > -ok.size[0] && dist_o < d.look_m {
                            let yield_cross = dist_o < dist_v - 0.5 || ((dist_o - dist_v).abs() <= 0.5 && v.id > o.id);
                            if yield_cross {
                                let g = (dist_v - ok.size[1] * 0.5 - 1.5).max(0.1);
                                if g < gap {
                                    gap = g;
                                    dv = v.v;
                                }
                            }
                        }
                    }
                }
            }
            if agent_index.has_outdoor() {
                let line = &self.routes[v.route].line;
                let cum = &self.route_cum[v.route];
                let bb = self.route_bb[v.route];
                let startle_look = d.look_m + 4.0;
                let max_reach = startle_look.max(k.size[0]) + half_w + 3.0;
                let max_reach2 = max_reach * max_reach;
                agent_index.for_each_within(vfront, max_reach, None, |bi| {
                    let b = &agents[bi];
                    if b.vitals.health <= 0.0 {
                        return;
                    }
                    let bp = b.body.p;
                    let dx = bp[0] - vfront[0];
                    let dy = bp[1] - vfront[1];
                    if dx * dx + dy * dy > max_reach2 {
                        return;
                    }
                    let radius = b.body.t.radius;
                    let pad = half_w + radius;
                    let startle_pad = pad + 1.2;
                    if bp[0] < bb[0] - startle_pad || bp[0] > bb[2] + startle_pad || bp[1] < bb[1] - startle_pad || bp[1] > bb[3] + startle_pad {
                        return;
                    }
                    let (q, dist2, s) = closest_with_s(line, cum, bp);
                    if dist2 > startle_pad * startle_pad {
                        return;
                    }
                    let on_lane = dist2 <= pad * pad;
                    let g = s - v.s - radius;
                    let is_large = b.body.t.person || b.body.t.mass >= 10.0;
                    if is_large && on_lane {
                        if g > 0.0 && g < d.look_m && g < gap {
                            gap = g;
                            dv = v.v;
                        }
                    }
                    let struck = on_lane && v.v >= 2.5 && g <= 0.0 && g >= -(k.size[0] + radius);
                    let startled = !struck && !is_large && v.v >= 2.0 && g > 0.0 && g < startle_look;
                    if struck || startled {
                        let side = geom::perp(vdir);
                        let sign = if geom::dot(geom::sub(bp, q), side) >= 0.0 { 1.0 } else { -1.0 };
                        events.push(TrafficEvent { agent: bi, push: geom::mul(side, sign), struck });
                    }
                });
            }
            let cruise = self.vehicle_cruise(v.route, v.id) * self.corner_scale(v.route, v.s);
            let want = d.gap_m + v.v * d.headway_s + v.v * dv / (2.0 * (k.accel * k.brake).sqrt());
            let free = 1.0 - (v.v / cruise).powi(4);
            *a = k.accel * (free - if gap.is_finite() { (want.max(0.0) / gap.max(f64::EPSILON)).powi(2) } else { 0.0 });
        }
        if events.len() > 1 {
            events.sort_by_key(|e| (e.agent, !e.struck));
        }
        for (v, a) in self.vehicles.iter_mut().zip(acc) {
            if now < v.stop_until {
                v.v = 0.0;
                continue;
            }
            let k = self.route_kind[v.route];
            let a = a.max(-k.brake * 2.0);
            v.v = (v.v + a * dt).max(0.0);
            v.s += v.v * dt;
            if let Some(ss) = v.stop_s {
                if ss - v.s <= d.gap_m + 0.8 && v.v <= 0.85 {
                    v.v = 0.0;
                    v.stop_s = None;
                    v.stop_until = now + 7.0 + 6.0 * hash_unit(self.seed ^ 0xD311_7A05, v.id as u64);
                }
            }
        }
        let route_kind = &self.route_kind;
        let route_len = &self.route_len;
        self.vehicles.retain(|v| v.s - route_kind[v.route].size[0] < route_len[v.route]);
        solids.dynamic.clear();
        for (i, v) in self.vehicles.iter().enumerate() {
            let k = self.route_kind[v.route];
            let (front, dir) = self.place(v);
            let back = geom::sub(front, geom::mul(dir, k.size[0]));
            let z = solids.ground(front);
            let form = Form::Line { a: back, b: front, half: k.size[1] * 0.5 };
            let mut vs = Solid::new(form, z, z + k.size[2], "none", Owner::Vehicle(i));
            vs.width = k.size[1];
            solids.dynamic.push(vs);
        }
        events
    }

    pub fn hash(&self, h: &mut Hasher) {
        for v in &self.vehicles {
            h.u64(v.route as u64);
            h.f64(v.s);
            h.f64(v.v);
        }
    }
}

fn closest_with_s(line: &[Pt], cum: &[f64], p: Pt) -> (Pt, f64, f64) {
    let mut best_q = line.first().copied().unwrap_or([0.0, 0.0]);
    let mut best_d2 = f64::INFINITY;
    let mut best_s = 0.0;
    for (idx, w) in line.windows(2).enumerate() {
        let (q, t) = geom::seg_closest(p, w[0], w[1]);
        let dx = p[0] - q[0];
        let dy = p[1] - q[1];
        let d2 = dx * dx + dy * dy;
        if d2 < best_d2 {
            best_d2 = d2;
            best_q = q;
            best_s = cum[idx] + t * (cum[idx + 1] - cum[idx]);
        }
    }
    (best_q, best_d2, best_s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closest_with_s_matches_arc_length_across_segments() {
        let line = [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0]];
        let cum = [0.0, 10.0, 20.0];
        let (q, d2, s) = closest_with_s(&line, &cum, [13.0, 4.0]);
        assert!((q[0] - 10.0).abs() < 1e-9 && (q[1] - 4.0).abs() < 1e-9);
        assert!((d2 - 9.0).abs() < 1e-9);
        assert!((s - 14.0).abs() < 1e-9);
    }

    #[test]
    fn diurnal_traffic_peaks_on_weekday_commutes_and_quiets_at_night() {
        let night = diurnal_mult(3.0, false);
        let am_peak = diurnal_mult(8.0, false);
        let midday = diurnal_mult(13.0, false);
        let pm_peak = diurnal_mult(17.5, false);
        let wknd_am = diurnal_mult(8.0, true);
        let wknd_mid = diurnal_mult(13.0, true);
        assert!(night < 0.2);
        assert!(am_peak > midday && pm_peak > midday);
        assert!(wknd_am < am_peak * 0.5);
        assert!(wknd_mid > wknd_am * 2.0);
    }

    #[test]
    fn crossing_vehicles_yield_at_intersection() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let r_east = Route { kind: "car".into(), line: vec![[-25.0, 0.0], [25.0, 0.0]], per_hour: vec![0.0; 24] };
        let r_north = Route { kind: "car".into(), line: vec![[0.0, -25.0], [0.0, 25.0]], per_hour: vec![0.0; 24] };
        let mut tr = Traffic::new(&[r_east, r_north]);
        tr.vehicles.push(Vehicle { id: 0, route: 0, s: 20.0, v: 6.0, stop_s: None, stop_until: 0.0 });
        tr.vehicles.push(Vehicle { id: 1, route: 1, s: 17.0, v: 6.0, stop_s: None, stop_until: 0.0 });
        let mut solids = Solids::from_map(&map::schema::Map::default(), &Default::default(), &[], crate::body::def());
        let idx = crate::mind::perceive::AgentIndex::build(&[], 24.0, 250.0, 0);
        let v1_before = tr.vehicles[1].v;
        for step in 0..10 {
            tr.step(&mut solids, &[], &idx, 12.0, false, 0.05, step as f64 * 0.05);
        }
        assert!(tr.vehicles[1].v < v1_before, "crossing vehicle must slow to yield");
    }

    #[test]
    fn chained_flows_stitch_segments_preserve_vans_and_slow_on_corners() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let mut layer = map::game::GameLayer::default();
        layer.flows.push(map::game::Flow {
            kind: "car".into(),
            path: vec![[-100.0, 0.0], [0.0, 0.0]],
            headway: 45.0,
            active: [6.0, 22.0],
            length: 4.5,
            width: 1.8,
            from: "test".into(),
        });
        layer.flows.push(map::game::Flow {
            kind: "car".into(),
            path: vec![[0.5, 0.0], [100.0, 0.0]],
            headway: 45.0,
            active: [6.0, 22.0],
            length: 4.5,
            width: 1.8,
            from: "test".into(),
        });
        layer.flows.push(map::game::Flow {
            kind: "van".into(),
            path: vec![[-30.0, 20.0], [30.0, 20.0]],
            headway: 300.0,
            active: [7.0, 18.0],
            length: 5.5,
            width: 2.0,
            from: "test".into(),
        });
        let tr = Traffic::from_layer(200.0, &layer, &[], false, 7, 12.0, false, &[[0.0, 20.0]]);
        assert!(tr.routes.iter().any(|r| r.kind == "van"), "van flow must be preserved");
        let car_len = tr
            .routes
            .iter()
            .filter(|r| r.kind == "car")
            .map(|r| geom::line_length(&r.line))
            .fold(0.0, f64::max);
        assert!(car_len > 190.0, "contiguous car segments should chain into one route, got {car_len}");

        let bend = Route { kind: "car".into(), line: vec![[0.0, 0.0], [20.0, 0.0], [20.0, 20.0]], per_hour: vec![0.0; 24] };
        let mut tr2 = Traffic::new(&[bend]);
        tr2.vehicles.push(Vehicle { id: 0, route: 0, s: 12.0, v: 8.0, stop_s: None, stop_until: 0.0 });
        assert!(tr2.corner_scale(0, 12.0) < 0.7, "approaching 90 deg turn must reduce cruise");
        assert!(tr2.lane_threat([18.0, 1.0], 3.0, 15.0));
        assert!(!tr2.lane_threat([4.0, 1.0], 3.0, 15.0));
        assert!(tr2.headlight_lux([19.0, 0.5]) > 1.0, "moving vehicle headlights must illuminate ahead");
        assert_eq!(tr2.headlight_lux([4.0, 0.0]), 0.0, "headlights must not shine behind vehicle");

        let van_route = Route { kind: "van".into(), line: vec![[0.0, 0.0], [80.0, 0.0]], per_hour: vec![0.0; 24] };
        let mut tr3 = Traffic::new(&[van_route]);
        tr3.vehicles.push(Vehicle { id: 0, route: 0, s: 18.0, v: 7.0, stop_s: Some(30.0), stop_until: 0.0 });
        let mut solids = Solids::from_map(&map::schema::Map::default(), &Default::default(), &[], crate::body::def());
        let idx = crate::mind::perceive::AgentIndex::build(&[], 24.0, 250.0, 0);
        let mut stopped = false;
        let mut resumed = false;
        for step in 0..460 {
            let now = step as f64 * 0.05;
            tr3.step(&mut solids, &[], &idx, 10.0, false, 0.05, now);
            let v = &tr3.vehicles[0];
            if v.stop_until > now && v.v == 0.0 {
                stopped = true;
            } else if stopped && v.v > 2.0 {
                resumed = true;
                break;
            }
        }
        assert!(stopped && resumed, "delivery van should pause smoothly at kerb stop and then resume");
    }
}
