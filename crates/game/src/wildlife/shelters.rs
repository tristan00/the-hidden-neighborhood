use super::WildlifeDef;
use crate::grid::Grid;
use crate::rng::Rng;
use map::game::Route;
use map::gx::{self, P};
use map::schema::{Map, Pt};
use std::collections::HashMap;

pub const DT_INF: u32 = u32::MAX / 4;
const MAX_DEN_SLOPE: f64 = 0.45;
const MAX_DEN_STEP_SLOPE: f64 = 0.55;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Access {
    Ground(Pt),
    Node(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ShelterHost {
    Eave,
    Chimney,
    TrunkBase,
    TrunkHigh,
    Crown,
    Under,
    Shrub,
    WallFoot,
    HedgeFoot,
    Ground,
}

#[derive(Clone, Debug)]
pub struct ShelterSite {
    pub host: ShelterHost,
    pub p: Pt,
    pub z: f64,
    pub facing: Pt,
    pub from: String,
    pub access: Access,
    pub score: f64,
    pub span_m: f64,
    pub building_kind: String,
    pub eave_m: f64,
    pub tree_height_m: f64,
    pub tree_crown_base_m: f64,
    pub ground_class: String,
    pub ground_patch_m2: f64,
    pub has_cover: bool,
    pub near_food_m: f64,
    pub clear_bld_m: f64,
    pub clear_way_m: f64,
    pub clear_fence_m: f64,
    pub clear_prop_m: f64,
}

fn pp(q: Pt) -> P {
    P { x: q[0], y: q[1] }
}

pub fn off(p: Pt, d: Pt, k: f64) -> Pt {
    [p[0] + d[0] * k, p[1] + d[1] * k]
}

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

pub fn edt_sq_2d(nx: usize, ny: usize, pred: impl Fn(usize) -> bool) -> Vec<u32> {
    let len = nx * ny;
    let mut h = vec![DT_INF; len];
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
fn dt_dist_m(dt2: &[u32], k: usize, cell: f64) -> f64 {
    if dt2[k] >= DT_INF {
        f64::INFINITY
    } else {
        (dt2[k] as f64).sqrt() * cell
    }
}

fn cell_slope(g: &Grid, k: usize) -> (f64, f64, Pt) {
    let f = &g.f;
    let (i, j) = f.ij(k);
    let z = |a: i64, b: i64| f.k(a, b).map(|m| g.floor[m] as f64).unwrap_or(g.floor[k] as f64);
    let zc = g.floor[k] as f64;
    let slope = ((z(i + 1, j) - z(i - 1, j)).powi(2) + (z(i, j + 1) - z(i, j - 1)).powi(2)).sqrt() / (2.0 * f.cell);
    let step_slope = (z(i + 1, j) - zc)
        .abs()
        .max((z(i - 1, j) - zc).abs())
        .max((z(i, j + 1) - zc).abs())
        .max((z(i, j - 1) - zc).abs())
        / f.cell;
    let dn = [z(i - 1, j) - z(i + 1, j), z(i, j - 1) - z(i, j + 1)];
    let l = dn[0].hypot(dn[1]);
    let facing = if l > 1e-4 { [dn[0] / l, dn[1] / l] } else { [1.0, 0.0] };
    (slope, step_slope, facing)
}

pub fn terrain_slope_ok(map: &Map, p: Pt) -> bool {
    let Some(t) = map.terrain.as_ref() else { return true };
    let e = t.cell.max(0.5);
    let gx = (t.at([p[0] + e, p[1]]) - t.at([p[0] - e, p[1]])) / (2.0 * e);
    let gy = (t.at([p[0], p[1] + e]) - t.at([p[0], p[1] - e])) / (2.0 * e);
    gx.hypot(gy) <= MAX_DEN_SLOPE
}

pub fn valid_ground_spot(map: &Map, g: &Grid, p: Pt, facing: Pt, allow_near_host: bool) -> bool {
    let Some(k) = g.f.at(p) else { return false };
    if g.water[k] > 0.0 || g.road[k] || g.top[k] > 0.0 {
        return false;
    }
    if !allow_near_host && (g.bld[k] != 0 || g.bar[k] != 0) {
        return false;
    }
    if !terrain_slope_ok(map, p) {
        return false;
    }
    let (slope, step_slope, _) = cell_slope(g, k);
    if slope > MAX_DEN_SLOPE || step_slope > MAX_DEN_STEP_SLOPE {
        return false;
    }
    let fl = facing[0].hypot(facing[1]);
    if fl > 1e-4 {
        let out_p = off(p, [facing[0] / fl, facing[1] / fl], g.f.cell.max(0.5));
        let Some(ok) = g.f.at(out_p) else { return false };
        if g.water[ok] > 0.0 || g.bld[ok] != 0 || g.road[ok] {
            return false;
        }
    }
    true
}

pub fn survey(map: &Map, g: &Grid, route: &Route, w: &WildlifeDef, food: &[Pt], open_buildings: &[String], seed: u64) -> Vec<ShelterSite> {
    use rayon::prelude::*;
    let mut node_idx: HashMap<(&str, &str), usize> = HashMap::with_capacity(route.nodes.len());
    for (i, n) in route.nodes.iter().enumerate() {
        node_idx.entry((n.kind.as_str(), n.from.as_str())).or_insert(i);
    }
    let node_of = |kind: &str, from: &str| node_idx.get(&(kind, from)).copied();
    let ground = |q: Pt| map.terrain.as_ref().map(|t| t.at(q)).unwrap_or(0.0);

    let (nx, ny) = (g.f.nx, g.f.ny);
    let is_hedge: Vec<bool> = map.barriers.iter().map(|b| b.kind == "hedge").collect();
    let dts: Vec<Vec<u32>> = (0..6usize)
        .into_par_iter()
        .map(|kind| match kind {
            0 => edt_sq_2d(nx, ny, |m| g.bld[m] != 0),
            1 => edt_sq_2d(nx, ny, |m| g.road[m]),
            2 => edt_sq_2d(nx, ny, |m| g.bar[m] != 0),
            3 => edt_sq_2d(nx, ny, |m| g.top[m] > 0.0),
            4 => edt_sq_2d(nx, ny, |m| g.cover[m] > 0.0 || is_hedge.get((g.bar[m] as usize).wrapping_sub(1)).copied().unwrap_or(false)),
            _ => edt_sq_2d(nx, ny, |m| is_hedge.get((g.bar[m] as usize).wrapping_sub(1)).copied().unwrap_or(false)),
        })
        .collect();
    let (dt_bld, dt_road, dt_bar, dt_top, dt_cover, dt_hedge) = (&dts[0], &dts[1], &dts[2], &dts[3], &dts[4], &dts[5]);

    let mut out: Vec<ShelterSite> = Vec::new();
    let mut rng = Rng::new(seed, "wildlife/shelters");
    let cell = g.f.cell;

    let make_base = |host: ShelterHost, p: Pt, z: f64, facing: Pt, from: String, access: Access, score: f64| ShelterSite {
        host,
        p,
        z,
        facing,
        from,
        access,
        score,
        span_m: 1.0,
        building_kind: String::new(),
        eave_m: 0.0,
        tree_height_m: 0.0,
        tree_crown_base_m: 0.0,
        ground_class: String::new(),
        ground_patch_m2: 0.0,
        has_cover: false,
        near_food_m: f64::INFINITY,
        clear_bld_m: f64::INFINITY,
        clear_way_m: f64::INFINITY,
        clear_fence_m: f64::INFINITY,
        clear_prop_m: f64::INFINITY,
    };

    let under_kd = w.kind.get("under");
    let roof_kd = w.kind.get("roof");
    let wall_kd = w.kind.get("burrow");
    let hedge_kd = w.kind.get("nest");
    let shrub_kd = w.kind.get("bed");
    let hollow_kd = w.kind.get("hollow");

    for (bi, b) in map.buildings.iter().enumerate() {
        let from = format!("building:{bi}");
        let b_walls = walls(&b.rings);
        if let Some(roof_node) = node_of("roof", &from) {
            if !open_buildings.contains(&b.kind) {
                let below = roof_kd.map_or(0.3, |k| k.below_eave_m);
                let min_eave = roof_kd.map_or(2.4, |k| k.min_eave_m);
                if b.eave >= min_eave {
                    for &(m, o, l) in &b_walls {
                        let mut site = make_base(
                            ShelterHost::Eave,
                            m,
                            ground(m) + b.eave - below,
                            o,
                            from.clone(),
                            Access::Node(roof_node),
                            0.0,
                        );
                        site.span_m = l;
                        site.building_kind = b.kind.clone();
                        site.eave_m = b.eave;
                        out.push(site);
                    }
                }
            }
            for e in b.elements.iter().filter(|e| e.kind == "chimney") {
                let mut site = make_base(
                    ShelterHost::Chimney,
                    e.p,
                    ground(e.p) + e.z + e.size[2],
                    [0.0, 0.0],
                    from.clone(),
                    Access::Node(roof_node),
                    0.0,
                );
                site.building_kind = b.kind.clone();
                out.push(site);
            }
        }

        if let Some(uk) = under_kd {
            if uk.buildings.contains(&b.kind) {
                for &(m, o, l) in &b_walls {
                    let p = off(m, o, 0.15);
                    if !valid_ground_spot(map, g, p, o, true) {
                        continue;
                    }
                    let mut site = make_base(
                        ShelterHost::Under,
                        p,
                        ground(p),
                        o,
                        from.clone(),
                        Access::Ground(off(p, o, cell)),
                        0.4,
                    );
                    site.span_m = l;
                    site.building_kind = b.kind.clone();
                    out.push(site);
                }
            }
            for (ei, e) in b.elements.iter().enumerate().filter(|(_, e)| uk.elements.contains(&e.kind)) {
                let p = off(e.p, e.dir, e.size[1] * 0.5 + 0.35);
                if !valid_ground_spot(map, g, p, e.dir, true) {
                    continue;
                }
                let mut site = make_base(
                    ShelterHost::Under,
                    p,
                    ground(p),
                    e.dir,
                    format!("{from}/element:{ei}"),
                    Access::Ground(off(p, e.dir, cell)),
                    0.5,
                );
                site.building_kind = b.kind.clone();
                out.push(site);
            }
        }

        let wall_out = wall_kd.map_or(0.15, |k| k.wall_out_m);
        let max_food = wall_kd.map_or(40.0, |k| k.food_reach_m);
        if !food.is_empty() {
            for &(m, o, l) in &b_walls {
                let p = off(m, o, wall_out);
                let near = food.iter().map(|f| gx::dist(pp(*f), pp(p))).fold(f64::INFINITY, f64::min);
                if near > max_food || !valid_ground_spot(map, g, p, o, true) {
                    continue;
                }
                let mut site = make_base(
                    ShelterHost::WallFoot,
                    p,
                    ground(p),
                    o,
                    from.clone(),
                    Access::Ground(off(p, o, cell)),
                    (max_food - near) / max_food.max(1.0),
                );
                site.span_m = l;
                site.building_kind = b.kind.clone();
                site.near_food_m = near;
                out.push(site);
            }
        }
    }

    let base_m = hollow_kd.map_or(0.15, |k| k.base_m);
    let low_min = hollow_kd.map_or(1.2, |k| k.low_min_m);
    let low_of = hollow_kd.map_or(0.72, |k| k.low_of_branch);
    let high_above = hollow_kd.map_or(1.1, |k| k.high_above_branch_m);
    let high_of = hollow_kd.map_or(0.55, |k| k.high_of_height);
    let min_trunk_h = hollow_kd.map_or(9.0, |k| k.min_tree_height_m);

    for (ti, t) in map.trees.iter().enumerate() {
        let from = format!("tree:{ti}");
        let tree_node = node_of("tree", &from);
        if t.height >= 4.0 {
            if let Some(n) = tree_node {
                let mut site = make_base(
                    ShelterHost::Crown,
                    t.p,
                    ground(t.p) + t.height * 0.7,
                    [0.0, 0.0],
                    from.clone(),
                    Access::Node(n),
                    t.height * 0.05,
                );
                site.tree_height_m = t.height;
                site.tree_crown_base_m = t.crown_base;
                out.push(site);
            }
        }
        if t.height >= min_trunk_h {
            let a = rng.range(0.0, std::f64::consts::TAU);
            let facing = [a.cos(), a.sin()];
            let p = off(t.p, facing, (t.trunk * 0.5).max(0.18));
            if valid_ground_spot(map, g, p, facing, true) {
                let mut site = make_base(
                    ShelterHost::TrunkBase,
                    p,
                    ground(t.p) + base_m,
                    facing,
                    from.clone(),
                    Access::Ground(off(t.p, facing, t.trunk * 0.5 + cell)),
                    t.height * 0.05,
                );
                site.tree_height_m = t.height;
                site.tree_crown_base_m = t.crown_base;
                out.push(site);
            }
            if let Some(n) = tree_node {
                let lo = low_min.max(t.crown_base * low_of);
                let hi = (t.crown_base + high_above).min(t.height * high_of);
                if hi >= lo {
                    let mut site = make_base(
                        ShelterHost::TrunkHigh,
                        p,
                        ground(t.p) + rng.range(lo, hi),
                        facing,
                        from.clone(),
                        Access::Node(n),
                        t.height * 0.05,
                    );
                    site.tree_height_m = t.height;
                    site.tree_crown_base_m = t.crown_base;
                    out.push(site);
                }
            }
        }
    }

    let min_shrub_h = shrub_kd.map_or(0.5, |k| k.min_height_m);
    for (si, sh) in map.shrubs.iter().enumerate() {
        if sh.height < min_shrub_h || sh.rings.is_empty() {
            continue;
        }
        let from = format!("shrub:{si}");
        let edges = walls(&sh.rings);
        for (m, o, l) in edges {
            if l < 0.3 {
                continue;
            }
            let p = off(m, o, 0.22);
            if !valid_ground_spot(map, g, p, o, true) {
                continue;
            }
            let mut site = make_base(
                ShelterHost::Shrub,
                p,
                ground(p),
                o,
                from.clone(),
                Access::Ground(off(p, o, cell)),
                sh.height * 0.4 + l.min(4.0) * 0.1,
            );
            site.span_m = l;
            out.push(site);
        }
    }

    let hedge_out = hedge_kd.map_or(0.5, |k| k.hedge_out_m);
    let hedge_every = hedge_kd.map_or(2.0, |k| k.every_m).max(1.0);
    for (hi, h) in map.barriers.iter().enumerate().filter(|(_, h)| h.kind == "hedge") {
        let line: Vec<P> = h.line.iter().map(|q| pp(*q)).collect();
        let len = gx::length(&line);
        let n = (len / hedge_every).floor() as usize;
        let from = format!("barrier:{hi}");
        for i in 0..n {
            let (q, d) = gx::along(&line, (i as f64 + 0.5) * hedge_every);
            for side in [1.0, -1.0] {
                let nrm = gx::mul(gx::perp(d), side);
                let facing = [nrm.x, nrm.y];
                let p = [q.x + nrm.x * hedge_out, q.y + nrm.y * hedge_out];
                if !valid_ground_spot(map, g, p, facing, true) {
                    continue;
                }
                let site = make_base(
                    ShelterHost::HedgeFoot,
                    p,
                    ground(p),
                    facing,
                    from.clone(),
                    Access::Ground(off(p, facing, cell * 0.5)),
                    0.35,
                );
                out.push(site);
            }
        }
    }

    let soft_open = |k: usize| {
        let cname = g.classes.get(g.class[k] as usize).map(String::as_str).unwrap_or("");
        matches!(cname, "soft" | "ground") && g.bld[k] == 0 && !g.road[k] && g.bar[k] == 0 && g.top[k] <= 0.0 && g.water[k] <= 0.0
    };
    let mut piece = vec![u32::MAX; g.f.len()];
    let mut area: Vec<f64> = Vec::new();
    for st in 0..g.f.len() {
        if piece[st] != u32::MAX || !soft_open(st) {
            continue;
        }
        let id = area.len() as u32;
        let mut count = 0usize;
        let mut stack = vec![st];
        piece[st] = id;
        while let Some(k) = stack.pop() {
            count += 1;
            let (i, j) = g.f.ij(k);
            for (di, dj) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                if let Some(m) = g.f.k(i + di, j + dj) {
                    if piece[m] == u32::MAX && soft_open(m) {
                        piece[m] = id;
                        stack.push(m);
                    }
                }
            }
        }
        area.push(count as f64 * cell * cell);
    }

    let stride = w.ground_stride.max(1);
    let cover_reach = w.kind.get("earth").map_or(3.0, |k| k.cover_reach_m);
    for j in (0..g.f.ny).step_by(stride) {
        for i in (0..g.f.nx).step_by(stride) {
            let k = j * g.f.nx + i;
            if !soft_open(k) {
                continue;
            }
            let (slope, step_slope, facing) = cell_slope(g, k);
            let p = g.f.centre(k);
            if slope > MAX_DEN_SLOPE || step_slope > MAX_DEN_STEP_SLOPE || !terrain_slope_ok(map, p) {
                continue;
            }
            let zc = g.floor[k] as f64;
            let cover_dist = dt_dist_m(dt_cover, k, cell);
            let hedge_dist = dt_dist_m(dt_hedge, k, cell);
            let has_cover = cover_dist <= cover_reach || hedge_dist <= 4.5;
            let bank_pref = (0.30 - (slope - 0.16).abs()).max(0.0) * 4.0;
            let cover_tight = (cover_reach - cover_dist).clamp(0.0, cover_reach) / cover_reach.max(0.1) * 0.5;
            let hedge_bonus = if hedge_dist <= 4.5 {
                1.5 + (4.5 - hedge_dist) / 4.5 * 0.8
            } else {
                0.0
            };
            let score = bank_pref + if has_cover { 2.0 } else { 0.0 } + cover_tight + hedge_bonus;
            let mut site = make_base(
                ShelterHost::Ground,
                p,
                zc,
                facing,
                String::new(),
                Access::Ground(p),
                score,
            );
            site.ground_class = g.classes.get(g.class[k] as usize).cloned().unwrap_or_default();
            site.ground_patch_m2 = area.get(piece[k] as usize).copied().unwrap_or(0.0);
            site.has_cover = has_cover;
            site.clear_bld_m = dt_dist_m(dt_bld, k, cell);
            site.clear_way_m = dt_dist_m(dt_road, k, cell);
            site.clear_fence_m = dt_dist_m(dt_bar, k, cell);
            site.clear_prop_m = dt_dist_m(dt_top, k, cell);
            out.push(site);
        }
    }

    out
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
        let empty = edt_sq_2d(5, 4, |_| false);
        assert!(empty.iter().all(|&v| v == DT_INF));
    }
}
