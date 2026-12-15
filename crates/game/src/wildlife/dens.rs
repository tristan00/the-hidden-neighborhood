//! Den sites. For each species present, its wanted number of dens of each kind (hectares x sites
//! per hectare x the kind's share, apportioned) is placed on the hosts the map has: walls under
//! eaves, chimneys, trunks, crowns, raised outbuildings and porches, shrubs, open ground, wall
//! feet near food, hedge feet. One candidate generator per host, the kinds a table; candidates are
//! shuffled by the seed, ranked by their score, and taken while they keep apart from the species'
//! other dens and from other species' dens in the same host, and while the species can reach
//! them (its walk grid joined by the route links its body can use).

use super::{KindDef, SpeciesDef, WildlifeDef, M2_PER_HA};
use crate::body::CM;
use crate::grid::pass::Walker;
use crate::grid::Grid;
use crate::rng::{apportion, Rng};
use crate::route::reach::Reach;
use crate::route::{centroid, inside};
use crate::{access, body, path, things, Ctx};
use anyhow::Result;
use map::game::{Den, Route};
use map::gx::{self, P};
use map::schema::{Map, Pt};
use std::collections::BTreeMap;

/// how a den is reached: from a ground point, or from a route node (a roof, a crown)
#[derive(Clone, Copy, Debug)]
pub enum Access {
    Ground(Pt),
    Node(usize),
}

#[derive(Clone, Debug)]
struct Cand {
    p: Pt,
    z: f64,
    facing: Pt,
    from: String,
    access: Access,
    score: f64,
}

fn pp(q: Pt) -> P {
    P { x: q[0], y: q[1] }
}

/// each outer wall of a ring: its midpoint, outward normal and length
fn walls(rings: &[Vec<Pt>]) -> Vec<(Pt, Pt, f64)> {
    let Some(r) = rings.first() else { return vec![] };
    let area: f64 = r.windows(2).map(|w| w[0][0] * w[1][1] - w[1][0] * w[0][1]).sum();
    r.windows(2)
        .filter_map(|w| {
            let d = gx::sub(pp(w[1]), pp(w[0]));
            let l = gx::len(d);
            if l <= 0.0 {
                return None;
            }
            let n = gx::perp(gx::mul(d, 1.0 / l));
            let out = if area > 0.0 { gx::mul(n, -1.0) } else { n };
            let m = gx::lerp(pp(w[0]), pp(w[1]), 0.5);
            Some(([m.x, m.y], [out.x, out.y], l))
        })
        .collect()
}

fn off(p: Pt, d: Pt, k: f64) -> Pt {
    [p[0] + d[0] * k, p[1] + d[1] * k]
}

fn node_of(route: &Route, kind: &str, from: &str) -> Option<usize> {
    route.nodes.iter().position(|n| n.kind == kind && n.from == from)
}

const DT_INF: u32 = u32::MAX / 4;

/// exact 1D squared Euclidean distance transform (Felzenszwalb & Huttenlocher 2012)
fn edt_1d(f: &[u32], out: &mut [u32], v: &mut [usize], z: &mut [f64]) {
    let n = f.len();
    let mut k = 0usize;
    let mut any = false;
    for q in 0..n {
        if f[q] >= DT_INF {
            continue;
        }
        if !any {
            v[0] = q;
            z[0] = f64::NEG_INFINITY;
            z[1] = f64::INFINITY;
            any = true;
            continue;
        }
        let fq = f[q] as f64;
        let qf = q as f64;
        let mut s;
        loop {
            let vk = v[k];
            let vkf = vk as f64;
            s = ((fq + qf * qf) - (f[vk] as f64 + vkf * vkf)) / (2.0 * (qf - vkf));
            if s <= z[k] {
                if k == 0 {
                    break;
                }
                k -= 1;
            } else {
                break;
            }
        }
        if s <= z[k] {
            v[0] = q;
            z[0] = f64::NEG_INFINITY;
            z[1] = f64::INFINITY;
        } else {
            k += 1;
            v[k] = q;
            z[k] = s;
            z[k + 1] = f64::INFINITY;
        }
    }
    if !any {
        out.fill(DT_INF);
        return;
    }
    let mut k = 0usize;
    for q in 0..n {
        let qf = q as f64;
        while z[k + 1] < qf {
            k += 1;
        }
        let vk = v[k];
        let d = q.abs_diff(vk) as u32;
        out[q] = f[vk].saturating_add(d.saturating_mul(d));
    }
}

/// exact 2D squared Euclidean distance (in cell^2 units) from every grid cell to the nearest cell
/// satisfying `pred`
fn edt_sq_2d(nx: usize, ny: usize, pred: impl Fn(usize) -> bool) -> Vec<u32> {
    let len = nx * ny;
    let mut h = vec![DT_INF; len];
    // pass 1: horizontal 1D distance^2 on 0/INF rows
    for j in 0..ny {
        let row = &mut h[j * nx..(j + 1) * nx];
        let base = j * nx;
        let mut d = DT_INF;
        for i in 0..nx {
            if pred(base + i) {
                d = 0;
            } else if d < DT_INF {
                d += 1;
            }
            row[i] = d;
        }
        let mut d = DT_INF;
        for i in (0..nx).rev() {
            if row[i] == 0 {
                d = 0;
            } else {
                if d < DT_INF {
                    d += 1;
                }
                if d < row[i] {
                    row[i] = d;
                }
            }
            row[i] = if row[i] >= DT_INF { DT_INF } else { row[i].saturating_mul(row[i]) };
        }
    }
    // pass 2: vertical 1D parabola lower envelope
    let mut out = vec![DT_INF; len];
    let mut col_in = vec![0u32; ny];
    let mut col_out = vec![0u32; ny];
    let mut v = vec![0usize; ny];
    let mut z = vec![0.0f64; ny + 1];
    for i in 0..nx {
        for j in 0..ny {
            col_in[j] = h[j * nx + i];
        }
        edt_1d(&col_in, &mut col_out, &mut v, &mut z);
        for j in 0..ny {
            out[j * nx + i] = col_out[j];
        }
    }
    out
}

#[inline]
fn within_dt(dt2: &[u32], k: usize, radius: f64, cell: f64) -> bool {
    if radius <= 0.0 || dt2[k] >= DT_INF {
        return false;
    }
    let lim = radius / cell;
    (dt2[k] as f64) <= lim * lim + 1e-9
}

struct Hosts<'a> {
    map: &'a Map,
    g: &'a Grid,
    node_idx: std::collections::HashMap<(&'a str, &'a str), usize>,
    w: &'a WildlifeDef,
    food: Vec<Pt>,
    open: Vec<String>,
    /// exact squared-cell-distance transforms for O(1) ground-candidate clearance and cover checks
    dt_bld: Vec<u32>,
    dt_road: Vec<u32>,
    dt_bar: Vec<u32>,
    dt_top: Vec<u32>,
    dt_cover: Vec<u32>,
}

impl<'a> Hosts<'a> {
    fn new(map: &'a Map, g: &'a Grid, route: &'a Route, w: &'a WildlifeDef, food: Vec<Pt>, open: Vec<String>) -> Self {
        use rayon::prelude::*;
        let mut node_idx = std::collections::HashMap::with_capacity(route.nodes.len());
        for (i, n) in route.nodes.iter().enumerate() {
            node_idx.entry((n.kind.as_str(), n.from.as_str())).or_insert(i);
        }
        let (nx, ny) = (g.f.nx, g.f.ny);
        let is_hedge: Vec<bool> = map.barriers.iter().map(|b| b.kind == "hedge").collect();
        let dts: Vec<Vec<u32>> = (0..5usize)
            .into_par_iter()
            .map(|kind| match kind {
                0 => edt_sq_2d(nx, ny, |m| g.bld[m] != 0),
                1 => edt_sq_2d(nx, ny, |m| g.road[m]),
                2 => edt_sq_2d(nx, ny, |m| g.bar[m] != 0),
                3 => edt_sq_2d(nx, ny, |m| g.top[m] > 0.0),
                _ => edt_sq_2d(nx, ny, |m| g.cover[m] > 0.0 || is_hedge.get((g.bar[m] as usize).wrapping_sub(1)).copied().unwrap_or(false)),
            })
            .collect();
        let mut it = dts.into_iter();
        Hosts {
            map,
            g,
            node_idx,
            w,
            food,
            open,
            dt_bld: it.next().unwrap(),
            dt_road: it.next().unwrap(),
            dt_bar: it.next().unwrap(),
            dt_top: it.next().unwrap(),
            dt_cover: it.next().unwrap(),
        }
    }

    #[inline]
    fn node_of(&self, kind: &str, from: &str) -> Option<usize> {
        self.node_idx.get(&(kind, from)).copied()
    }

    fn ground(&self, q: Pt) -> f64 {
        self.map.terrain.as_ref().map(|t| t.at(q)).unwrap_or(0.0)
    }

    fn candidates(&self, s: &SpeciesDef, kd: &KindDef, rng: &mut Rng) -> Vec<Cand> {
        let map = self.map;
        let mut out = vec![];
        let ent = s.entrance_cm[0] / CM;
        match kd.host.as_str() {
            "eave" => {
                for (bi, b) in map.buildings.iter().enumerate() {
                    if !s.roof_on.contains(&b.kind) || b.eave < kd.min_eave_m || self.open.contains(&b.kind) {
                        continue;
                    }
                    let Some(roof) = self.node_of("roof", &format!("building:{bi}")) else { continue };
                    for (m, o, l) in walls(&b.rings) {
                        if l >= ent {
                            out.push(Cand { p: m, z: self.ground(m) + b.eave - kd.below_eave_m, facing: o, from: format!("building:{bi}"), access: Access::Node(roof), score: 0.0 });
                        }
                    }
                }
            }
            "chimney" => {
                for (bi, b) in map.buildings.iter().enumerate() {
                    let Some(roof) = self.node_of("roof", &format!("building:{bi}")) else { continue };
                    for e in b.elements.iter().filter(|e| e.kind == "chimney") {
                        out.push(Cand { p: e.p, z: self.ground(e.p) + e.z + e.size[2], facing: [0.0, 0.0], from: format!("building:{bi}"), access: Access::Node(roof), score: 0.0 });
                    }
                }
            }
            "trunk" => {
                for (ti, t) in map.trees.iter().enumerate() {
                    if t.height < kd.min_tree_height_m {
                        continue;
                    }
                    let a = rng.range(0.0, std::f64::consts::TAU);
                    let facing = [a.cos(), a.sin()];
                    let p = off(t.p, facing, t.trunk * 0.5);
                    let (z, access) = if s.hollow_at_base {
                        (kd.base_m, Access::Ground(off(t.p, facing, t.trunk * 0.5 + self.g.f.cell)))
                    } else {
                        let lo = kd.low_min_m.max(t.crown_base * kd.low_of_branch);
                        let hi = (t.crown_base + kd.high_above_branch_m).min(t.height * kd.high_of_height);
                        if hi < lo {
                            continue;
                        }
                        let Some(n) = self.node_of("tree", &format!("tree:{ti}")) else { continue };
                        (rng.range(lo, hi), Access::Node(n))
                    };
                    out.push(Cand { p, z: self.ground(t.p) + z, facing, from: format!("tree:{ti}"), access, score: t.height });
                }
            }
            "crown" => {
                let Some(d) = &s.drey else { return out };
                for (ti, t) in map.trees.iter().enumerate() {
                    if t.height < d.min_tree_height_m {
                        continue;
                    }
                    let Some(n) = self.node_of("tree", &format!("tree:{ti}")) else { continue };
                    let z = (t.height * d.height_of_tree).min(d.highest_m);
                    out.push(Cand { p: t.p, z: self.ground(t.p) + z, facing: [0.0, 0.0], from: format!("tree:{ti}"), access: Access::Node(n), score: t.height });
                }
            }
            "under" => {
                for (bi, b) in map.buildings.iter().enumerate() {
                    if kd.buildings.contains(&b.kind) {
                        for (m, o, l) in walls(&b.rings) {
                            if l >= ent {
                                out.push(Cand { p: m, z: self.ground(m), facing: o, from: format!("building:{bi}"), access: Access::Ground(off(m, o, self.g.f.cell)), score: 0.0 });
                            }
                        }
                    }
                    for (ei, e) in b.elements.iter().enumerate().filter(|(_, e)| kd.elements.contains(&e.kind)) {
                        out.push(Cand { p: e.p, z: self.ground(e.p), facing: e.dir, from: format!("building:{bi}/element:{ei}"), access: Access::Ground(off(e.p, e.dir, e.size[1] + self.g.f.cell)), score: 0.0 });
                    }
                }
            }
            "shrub" => {
                for (si, sh) in map.shrubs.iter().enumerate() {
                    if sh.height < kd.min_height_m || sh.rings.is_empty() {
                        continue;
                    }
                    let c = centroid(&sh.rings);
                    let p = if inside(c, &sh.rings) { c } else { sh.rings[0][0] };
                    out.push(Cand { p, z: self.ground(p), facing: [0.0, 0.0], from: format!("shrub:{si}"), access: Access::Ground(p), score: sh.height });
                }
            }
            "ground" => out = self.ground_cands(s, kd),
            "wall_foot" => {
                if self.food.is_empty() {
                    return out;
                }
                for (bi, b) in map.buildings.iter().enumerate() {
                    if !s.burrow_by.contains(&b.kind) {
                        continue;
                    }
                    for (m, o, l) in walls(&b.rings) {
                        if l < ent {
                            continue;
                        }
                        let p = off(m, o, kd.wall_out_m);
                        let near = self.food.iter().map(|f| gx::dist(pp(*f), pp(p))).fold(f64::INFINITY, f64::min);
                        if near <= kd.food_reach_m {
                            out.push(Cand { p, z: self.ground(p), facing: o, from: format!("building:{bi}"), access: Access::Ground(off(p, o, self.g.f.cell)), score: -near });
                        }
                    }
                }
            }
            "hedge_foot" => {
                for (hi, h) in map.barriers.iter().enumerate().filter(|(_, h)| h.kind == "hedge") {
                    let line: Vec<P> = h.line.iter().map(|q| pp(*q)).collect();
                    let len = gx::length(&line);
                    let n = (len / kd.every_m).floor() as usize;
                    for i in 0..n {
                        let (q, d) = gx::along(&line, (i as f64 + 0.5) * kd.every_m);
                        let side = if rng.chance(0.5) { 1.0 } else { -1.0 };
                        let nrm = gx::mul(gx::perp(d), side);
                        let p = [q.x + nrm.x * kd.hedge_out_m, q.y + nrm.y * kd.hedge_out_m];
                        out.push(Cand { p, z: self.ground(p), facing: [-nrm.x, -nrm.y], from: format!("barrier:{hi}"), access: Access::Ground(p), score: 0.0 });
                    }
                }
            }
            _ => {}
        }
        out
    }

    /// open ground of the species' walk classes, clear of buildings, ways, fences and solids;
    /// ranked by slope (earths are dug into banks) and cover nearby; a sett also needs its piece of
    /// open ground to be large
    fn ground_cands(&self, s: &SpeciesDef, kd: &KindDef) -> Vec<Cand> {
        let g = self.g;
        let f = &g.f;
        let ok_class: Vec<bool> = g.classes.iter().map(|c| s.ground.contains(c)).collect();
        let open = |k: usize| ok_class[g.class[k] as usize] && g.bld[k] == 0 && !g.road[k] && g.bar[k] == 0 && g.top[k] <= 0.0 && g.water[k] <= 0.0;
        // area of each piece of open ground, for setts
        let mut piece = Vec::new();
        let mut area: Vec<f64> = vec![];
        if kd.min_ground_m2 > 0.0 {
            piece.resize(f.len(), u32::MAX);
            for st in 0..f.len() {
                if piece[st] != u32::MAX || !open(st) {
                    continue;
                }
                let id = area.len() as u32;
                let mut n = 0usize;
                let mut stack = vec![st];
                piece[st] = id;
                while let Some(k) = stack.pop() {
                    n += 1;
                    let (i, j) = f.ij(k);
                    for (di, dj) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                        if let Some(m) = f.k(i + di, j + dj) {
                            if piece[m] == u32::MAX && open(m) {
                                piece[m] = id;
                                stack.push(m);
                            }
                        }
                    }
                }
                area.push(n as f64 * f.cell * f.cell);
            }
        }
        let mut out = vec![];
        let stride = self.w.ground_stride.max(1);
        for j in (0..f.ny).step_by(stride) {
            for i in (0..f.nx).step_by(stride) {
                let k = j * f.nx + i;
                if !open(k) {
                    continue;
                }
                if kd.min_ground_m2 > 0.0 && area.get(piece[k] as usize).is_none_or(|a| *a < kd.min_ground_m2) {
                    continue;
                }
                if within_dt(&self.dt_bld, k, kd.building_clear_m, f.cell)
                    || within_dt(&self.dt_road, k, kd.way_clear_m, f.cell)
                    || within_dt(&self.dt_bar, k, kd.fence_clear_m, f.cell)
                    || within_dt(&self.dt_top, k, kd.prop_clear_m, f.cell)
                {
                    continue;
                }
                let cover = within_dt(&self.dt_cover, k, kd.cover_reach_m, f.cell);
                if s.needs_cover && !cover {
                    continue;
                }
                let p = f.centre(k);
                let (ii, jj) = (i as i64, j as i64);
                let z = |a: i64, b: i64| f.k(a, b).map(|m| g.floor[m] as f64).unwrap_or(g.floor[k] as f64);
                let slope = ((z(ii + 1, jj) - z(ii - 1, jj)).powi(2) + (z(ii, jj + 1) - z(ii, jj - 1)).powi(2)).sqrt() / (2.0 * f.cell);
                let score = slope + if cover { 1.0 } else { 0.0 };
                // the entrance faces down the slope
                let dn = [z(ii - 1, jj) - z(ii + 1, jj), z(ii, jj - 1) - z(ii, jj + 1)];
                let l = dn[0].hypot(dn[1]);
                let facing = if l > 0.0 { [dn[0] / l, dn[1] / l] } else { [1.0, 0.0] };
                out.push(Cand { p, z: g.floor[k] as f64, facing, from: String::new(), access: Access::Ground(p), score });
            }
        }
        out
    }
}

pub fn run(c: &mut Ctx, w: &WildlifeDef) -> Result<()> {
    let map = c.map;
    let g = c.grid()?;
    let bodies = body::all()?;
    let private = access::private_lots(map)?;
    let snap = path::pd()?.snap;
    let food_kinds = things::food_kinds()?;
    let food: Vec<Pt> = c.layer.things.iter().filter(|t| food_kinds.contains(&t.kind)).map(|t| t.p).collect();
    let open = crate::grid::gd()?.open_buildings;
    let route = c.layer.route.clone();
    use rayon::prelude::*;
    let hosts = Hosts::new(map, g, &route, w, food, open);
    let ha = (2.0 * map.meta.half_size).powi(2) / M2_PER_HA;
    let mut dens: Vec<Den> = vec![];
    let mut unreachable: BTreeMap<String, usize> = BTreeMap::new();
    let mut short: Vec<String> = vec![];
    let present: Vec<&SpeciesDef> = w.species.iter().filter(|s| c.layer.species.iter().any(|p| p.species == s.name && p.present)).collect();
    // precompute per-species Reach, main component, and deterministic ground candidates in parallel
    let prepped: Vec<(Reach, Option<usize>, BTreeMap<String, Vec<Cand>>)> = present
        .par_iter()
        .map(|s| {
            let b = &bodies[&s.name];
            let walker = Walker::new(g, b, map, &private);
            let mut reach = Reach::new(&walker, &route, snap);
            let mut size: BTreeMap<usize, usize> = BTreeMap::new();
            for k in 0..g.f.len() {
                if let Some(set) = reach.of_cell(k) {
                    *size.entry(set).or_default() += 1;
                }
            }
            let main = size.iter().max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(a.0))).map(|x| *x.0);
            let mut grounds = BTreeMap::new();
            if main.is_some() {
                for kind in s.kinds.keys() {
                    if let Some(kd) = w.kind.get(kind) {
                        if kd.host == "ground" {
                            grounds.insert(kind.clone(), hosts.ground_cands(s, kd));
                        }
                    }
                }
            }
            (reach, main, grounds)
        })
        .collect();
    for (s, (mut reach, main, mut grounds)) in present.into_iter().zip(prepped) {
        let mut rng = Rng::new(c.layer.seed, &format!("wildlife/dens/{}", s.name));
        let b = &bodies[&s.name];
        let walker = Walker::new(g, b, map, &private);
        let Some(main) = main else { continue };
        let kinds: Vec<(&String, f64)> = s.kinds.iter().map(|(k, v)| (k, *v)).collect();
        let total: f64 = kinds.iter().map(|k| k.1).sum::<f64>() * ha * s.sites_per_hectare;
        let wanted = apportion(total.round() as usize, &kinds.iter().map(|k| k.1).collect::<Vec<_>>());
        let first = dens.len();
        for ((kind, _), n) in kinds.iter().zip(wanted) {
            let Some(kd) = w.kind.get(*kind) else { anyhow::bail!("defs/game/wildlife.toml: {} names den kind {kind}, which has no [kind.{kind}]", s.name) };
            let mut cands = if let Some(gc) = grounds.remove(*kind) { gc } else { hosts.candidates(s, kd, &mut rng) };
            rng.shuffle(&mut cands);
            cands.truncate(w.max_candidates);
            cands.sort_by(|a, b| b.score.total_cmp(&a.score));
            let mut got = 0;
            for cd in cands {
                if got == n {
                    break;
                }
                let set = match cd.access {
                    Access::Node(nd) => Some(reach.of_node(nd)),
                    Access::Ground(q) => path::nearest(&walker, q, snap).and_then(|k| reach.of_cell(k)),
                };
                if set != Some(main) {
                    *unreachable.entry(s.name.clone()).or_default() += 1;
                    continue;
                }
                let crowded = dens.iter().any(|d| {
                    let dd = gx::dist(pp(d.p), pp(cd.p));
                    (d.species == s.name && dd < s.keep_apart_m) || (d.species != s.name && !cd.from.is_empty() && d.from == cd.from && dd < w.host_clear_m)
                });
                if crowded {
                    continue;
                }
                let ball = s.drey.as_ref().filter(|_| kd.host == "crown").map(|d| d.ball_cm / CM);
                let entrance = match ball {
                    Some(bc) => [bc, bc],
                    None => [s.entrance_cm[0] / CM, s.entrance_cm[1] / CM],
                };
                let mut den = Den { species: s.name.clone(), kind: kind.to_string(), p: cd.p, z: cd.z, facing: cd.facing, entrance, holes: vec![], sleeps: if kd.sleeps > 0 { kd.sleeps } else { s.sleeps }, nursery: false, latrine: None, from: cd.from.clone() };
                if kd.holes[1] > 0 {
                    let nh = kd.holes[0] + rng.below((kd.holes[1] - kd.holes[0] + 1) as usize) as u32;
                    let mut last = cd.p;
                    for _ in 1..nh {
                        let a = rng.range(0.0, std::f64::consts::TAU);
                        let q = off(last, [a.cos(), a.sin()], rng.range(kd.hole_spacing_m[0], kd.hole_spacing_m[1]));
                        if path::nearest(&walker, q, snap).is_some() {
                            den.holes.push(q);
                            last = q;
                        }
                    }
                }
                if let Some([lo, hi]) = s.latrine_m {
                    let a = rng.range(0.0, std::f64::consts::TAU);
                    let base = match cd.access {
                        Access::Ground(q) => q,
                        Access::Node(nd) => route.nodes[nd].p,
                    };
                    let q = off(base, [a.cos(), a.sin()], rng.range(lo, hi));
                    den.latrine = path::nearest(&walker, q, snap).map(|k| g.f.centre(k));
                }
                dens.push(den);
                got += 1;
            }
            if got < n {
                short.push(format!("{} {kind}: {got} of {n}", s.name));
            }
        }
        // nurseries: a share of the species' dens, setts and the largest hosts first
        let mine: Vec<usize> = (first..dens.len()).collect();
        let nn = (mine.len() as f64 * s.nursery_share).round() as usize;
        let mut order = mine.clone();
        rng.shuffle(&mut order);
        for i in order.into_iter().take(nn) {
            dens[i].nursery = true;
        }
    }
    let n_unreach: usize = unreachable.values().sum();
    if n_unreach > 0 {
        c.ledger.param("game.wildlife.den_candidates_unreachable", serde_json::json!(unreachable), true, n_unreach);
    }
    if !short.is_empty() {
        c.note("wildlife", "den hosts", format!("fewer hosts than the den rules want: {}", short.join("; ")));
    }
    c.layer.dens = dens;
    Ok(())
}

/// the route node or ground point a den is reached from (for the checks): as placed above
pub fn access_of(d: &Den, map: &Map, route: &Route, kd: &KindDef, cell: f64) -> Access {
    let node = |kind: &str| node_of(route, kind, &d.from);
    let ground = map.terrain.as_ref().map(|t| t.at(d.p)).unwrap_or(0.0);
    let or_ground = |n: Option<usize>| n.map(Access::Node).unwrap_or(Access::Ground(d.p));
    match kd.host.as_str() {
        "eave" | "chimney" => or_ground(node("roof")),
        "crown" => or_ground(node("tree")),
        "trunk" if d.z - ground > kd.base_m => or_ground(node("tree")),
        "trunk" | "under" | "wall_foot" => Access::Ground(off(d.p, d.facing, cell)),
        _ => Access::Ground(d.p),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edt_sq_2d_matches_brute_force() {
        let (nx, ny) = (17, 13);
        let mask: Vec<bool> = (0..nx * ny).map(|k| (k * 37 + 11) % 23 == 0).collect();
        let got = edt_sq_2d(nx, ny, |k| mask[k]);
        for j in 0..ny {
            for i in 0..nx {
                let mut best = DT_INF;
                for y in 0..ny {
                    for x in 0..nx {
                        if mask[y * nx + x] {
                            let d2 = (i.abs_diff(x).pow(2) + j.abs_diff(y).pow(2)) as u32;
                            best = best.min(d2);
                        }
                    }
                }
                assert_eq!(got[j * nx + i], best, "mismatch at ({i}, {j})");
            }
        }
        // empty mask returns DT_INF everywhere
        let empty = edt_sq_2d(5, 4, |_| false);
        assert!(empty.iter().all(|&v| v == DT_INF));
    }
}
