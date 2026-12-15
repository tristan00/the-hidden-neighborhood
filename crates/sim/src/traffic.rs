//! Moving vehicles: each route (from the game layer, or a scenario) sends vehicles of its kind along
//! its line at the rate it gives for the local hour, spawned on the headway's boundaries, driven by
//! the Intelligent Driver Model behind the vehicle ahead and braking for bodies on the carriageway.
//! Vehicles are solids while they move (bodies collide with them). Values in `defs/sim/traffic.toml`.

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

/// a line vehicles drive along, of one kind, so many an hour by local solar hour (24 values)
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
    /// distance along the route's line of the vehicle's front (m)
    pub s: f64,
    pub v: f64,
}

pub struct Traffic {
    pub routes: Vec<Route>,
    pub vehicles: Vec<Vehicle>,
    next_id: u32,
    next: Vec<f64>,
    route_bb: Vec<[f64; 4]>,
    route_len: Vec<f64>,
}

/// interaction between a moving vehicle and an outdoor body
#[derive(Clone, Copy, Debug)]
pub struct TrafficEvent {
    pub agent: usize,
    /// lateral unit push off the lane
    pub push: Pt,
    /// true when the moving vehicle actually struck the body; false when it startled it ahead
    pub struck: bool,
}

impl Traffic {
    pub fn new(routes: &[Route]) -> Traffic {
        let route_bb = routes
            .iter()
            .map(|r| {
                let (lo, hi) = geom::bbox(r.line.iter());
                [lo[0], lo[1], hi[0], hi[1]]
            })
            .collect();
        let route_len = routes.iter().map(|r| geom::line_length(&r.line)).collect();
        Traffic { routes: routes.to_vec(), vehicles: vec![], next_id: 0, next: vec![0.0; routes.len()], route_bb, route_len }
    }

    /// build traffic from scenario routes plus (when not bare) the busiest in-bounds game-layer flows
    pub fn from_layer(half_size: f64, layer: &map::game::GameLayer, extra: &[Route], bare: bool) -> Traffic {
        let mut routes = extra.to_vec();
        if !bare {
            let kinds = &def().kind;
            let mut cands: Vec<(f64, String, Vec<Pt>, [f64; 2], f64)> = layer
                .flows
                .iter()
                .filter(|f| f.headway > 0.0 && f.path.len() >= 2 && kinds.contains_key(&f.kind))
                .filter(|f| f.path.iter().any(|p| p[0].abs() < half_size && p[1].abs() < half_size))
                .filter_map(|f| {
                    let len = geom::line_length(&f.path);
                    if len < 15.0 {
                        return None;
                    }
                    let rate = crate::clock::Clock::hour_secs() / f.headway;
                    Some((len, f.kind.clone(), f.path.clone(), f.active, rate))
                })
                .collect();
            cands.sort_by(|a, b| b.0.total_cmp(&a.0));
            for (rank, (_, kind, line, active, rate)) in cands.into_iter().take(24).enumerate() {
                // keep sparse late-night vehicles on the top arterial routes so night crossings carry real hazard
                let night_rate = if rank < 8 { (rate * 0.15).clamp(2.0, 8.0) } else { 0.0 };
                let per_hour: Vec<f64> = (0..24)
                    .map(|h| if crate::mind::choose::in_hours(h as f64 + 0.5, active) { rate } else { night_rate })
                    .collect();
                routes.push(Route { kind, line, per_hour });
            }
        }
        Self::new(&routes)
    }

    fn kind(&self, r: usize) -> &'static Kind {
        def().kind.get(&self.routes[r].kind).unwrap_or_else(|| panic!("vehicle kind {} is not in defs/sim/traffic.toml", self.routes[r].kind))
    }

    /// where a vehicle is: front point, direction
    pub fn place(&self, v: &Vehicle) -> (Pt, Pt) {
        geom::along(&self.routes[v.route].line, v.s)
    }

    /// one tick at local solar `hour`, `now` seconds into the run; returns startle / strike events
    pub fn step(&mut self, solids: &mut Solids, agents: &[Agent], hour: f64, dt: f64, now: f64) -> Vec<TrafficEvent> {
        let mut events = vec![];
        if self.routes.is_empty() && self.vehicles.is_empty() {
            return events;
        }
        let d = def();
        // spawn on the headway's boundaries
        for r in 0..self.routes.len() {
            let rate = self.routes[r].per_hour.get(hour as usize).copied().unwrap_or(0.0);
            if rate <= 0.0 || now < self.next[r] {
                continue;
            }
            let k = self.kind(r);
            let clear = self.vehicles.iter().filter(|v| v.route == r).all(|v| v.s > k.size[0] + d.gap_m);
            if clear {
                let id = self.next_id;
                self.next_id = self.next_id.wrapping_add(1);
                self.vehicles.push(Vehicle { id, route: r, s: 0.0, v: k.cruise });
            }
            self.next[r] = now + crate::clock::Clock::hour_secs() / rate;
        }
        // the Intelligent Driver Model, behind the next vehicle on the route or a large body / person
        let n = self.vehicles.len();
        let mut acc = vec![0.0; n];
        for (i, a) in acc.iter_mut().enumerate() {
            let v = &self.vehicles[i];
            let k = self.kind(v.route);
            let mut gap = f64::INFINITY;
            let mut dv = 0.0;
            for (j, o) in self.vehicles.iter().enumerate() {
                if j != i && o.route == v.route && o.s > v.s {
                    let g = o.s - self.kind(o.route).size[0] - v.s;
                    if g < gap {
                        gap = g;
                        dv = v.v - o.v;
                    }
                }
            }
            let line = &self.routes[v.route].line;
            let bb = self.route_bb[v.route];
            let half_w = k.size[1] * 0.5;
            for (bi, b) in agents.iter().enumerate() {
                if !b.present || b.sheltered || b.vitals.health <= 0.0 || b.body.indoor.is_some() {
                    continue;
                }
                let pad = half_w + b.body.t.radius;
                let bp = b.body.p;
                if bp[0] < bb[0] - pad || bp[0] > bb[2] + pad || bp[1] < bb[1] - pad || bp[1] > bb[3] + pad {
                    continue;
                }
                let (q, _) = geom::line_closest(bp, line);
                if geom::dist(q, bp) > pad {
                    continue;
                }
                let s = s_along(line, bp);
                let g = s - v.s - b.body.t.radius;
                // drivers brake cleanly for people and large animals (dogs, badgers); smaller wild
                // animals darting into traffic are startled and risk being clipped
                if b.body.t.person || b.body.t.mass >= 10.0 {
                    if g > 0.0 && g < d.look_m && g < gap {
                        gap = g;
                        dv = v.v;
                    }
                }
                let struck = v.v >= 2.5 && g <= 0.0 && g >= -(k.size[0] + b.body.t.radius);
                let startled = !struck && !b.body.t.person && b.body.t.mass < 10.0 && v.v >= 2.0 && g > 0.0 && g < d.look_m;
                if struck || startled {
                    let (_, dir) = self.place(v);
                    let side = geom::perp(dir);
                    let sign = if geom::dot(geom::sub(bp, q), side) >= 0.0 { 1.0 } else { -1.0 };
                    events.push(TrafficEvent { agent: bi, push: geom::mul(side, sign), struck });
                }
            }
            let want = d.gap_m + v.v * d.headway_s + v.v * dv / (2.0 * (k.accel * k.brake).sqrt());
            let free = 1.0 - (v.v / k.cruise).powi(4);
            *a = k.accel * (free - if gap.is_finite() { (want.max(0.0) / gap.max(f64::EPSILON)).powi(2) } else { 0.0 });
        }
        for (v, a) in self.vehicles.iter_mut().zip(acc) {
            let k = def().kind.get(&self.routes[v.route].kind).expect("kind");
            // hard braking is about twice the comfortable rate (IDM's comfortable 1.7-4 m/s2 against
            // the 8 m/s2 a car stops with on a dry road)
            let a = a.max(-k.brake * 2.0);
            v.v = (v.v + a * dt).max(0.0);
            v.s += v.v * dt;
        }
        let routes = &self.routes;
        let route_len = &self.route_len;
        self.vehicles.retain(|v| v.s - def().kind[&routes[v.route].kind].size[0] < route_len[v.route]);
        solids.dynamic.clear();
        for (i, v) in self.vehicles.iter().enumerate() {
            let k = self.kind(v.route);
            let (front, dir) = self.place(v);
            let back = geom::sub(front, geom::mul(dir, k.size[0]));
            let z = solids.ground(front);
            let form = Form::Line { a: back, b: front, half: k.size[1] * 0.5 };
            let bb = crate::body::solids::form_bb(&form);
            solids.dynamic.push(Solid { form, bb, base: z, top: z + k.size[2], ridge: z + k.size[2], grip: "none", gap: 0.0, width: k.size[1], perch: 0.0, doors: vec![], owner: Owner::Vehicle(i), see_through: 0.0 });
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

/// distance along a line of the point on it closest to p
fn s_along(line: &[Pt], p: Pt) -> f64 {
    let mut best = (f64::MAX, 0.0);
    let mut walked = 0.0;
    for w in line.windows(2) {
        let (q, t) = geom::seg_closest(p, w[0], w[1]);
        let l = geom::dist(w[0], w[1]);
        let d = geom::dist(p, q);
        if d < best.0 {
            best = (d, walked + t * l);
        }
        walked += l;
    }
    best.1
}
