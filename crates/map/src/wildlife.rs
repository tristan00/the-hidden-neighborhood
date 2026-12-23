use crate::game::{Animal, Den, GameLayer, Presence};
use crate::ground::Ground;
use crate::schema::{Map, Pt};
use serde::Deserialize;
use std::collections::{BTreeMap, HashSet};
use std::sync::OnceLock;

const M2_PER_HA: f64 = 10_000.0;
const CM: f64 = 100.0;
const EDGE_MARGIN_M: f64 = 8.0;
const VACANT_DEN_SHARE: f64 = 0.25;
const MIN_VACANT_GROUND_DENS: usize = 8;

pub fn is_ground_den(d: &Den, ground: f64) -> bool {
    match d.kind.as_str() {
        "under" | "burrow" | "nest" | "bed" | "earth" | "sett" => true,
        "hollow" => (d.z - ground) <= 1.0,
        _ => false,
    }
}

fn vacant_reserve(total: usize) -> usize {
    if total < 2 {
        0
    } else {
        ((total as f64) * VACANT_DEN_SHARE).ceil().max(1.0).min((total - 1) as f64) as usize
    }
}

#[derive(Deserialize, Clone, Debug, Default)]
struct DreyDef {
    min_tree_height_m: f64,
    height_of_tree: f64,
    highest_m: f64,
    ball_cm: f64,
}

#[derive(Deserialize, Clone, Debug)]
struct SpeciesDef {
    name: String,
    taxon: String,
    #[serde(default)]
    ranges: Vec<[f64; 4]>,
    sites_per_hectare: f64,
    animals_per_hectare: f64,
    keep_apart_m: f64,
    entrance_cm: [f64; 2],
    sleeps: u32,
    nursery_share: f64,
    #[serde(default)]
    roof_on: Vec<String>,
    #[serde(default)]
    drey: Option<DreyDef>,
    #[serde(default)]
    hollow_at_base: bool,
    #[serde(default)]
    burrow_by: Vec<String>,
    kinds: BTreeMap<String, f64>,
}

#[derive(Deserialize, Clone, Debug, Default)]
#[serde(default)]
struct KindDef {
    host: String,
    min_eave_m: f64,
    below_eave_m: f64,
    min_tree_height_m: f64,
    low_of_branch: f64,
    low_min_m: f64,
    high_above_branch_m: f64,
    high_of_height: f64,
    base_m: f64,
    buildings: Vec<String>,
    elements: Vec<String>,
    min_height_m: f64,
    holes: [u32; 2],
    hole_spacing_m: [f64; 2],
    sleeps: u32,
    wall_out_m: f64,
    food_reach_m: f64,
    hedge_out_m: f64,
    every_m: f64,
}

#[derive(Deserialize, Clone, Debug)]
struct KingdomDef {
    ha_per_kingdom: f64,
    rounds: usize,
}

#[derive(Deserialize, Clone, Debug)]
struct WildlifeDef {
    host_clear_m: f64,
    dens_per_animal: usize,
    kind: BTreeMap<String, KindDef>,
    kingdom: KingdomDef,
    species: Vec<SpeciesDef>,
}

static W: OnceLock<WildlifeDef> = OnceLock::new();

fn def() -> &'static WildlifeDef {
    crate::defs::once(&W, "game/wildlife")
}

pub fn in_range(ranges: &[[f64; 4]], lat: f64, lon: f64) -> bool {
    ranges.iter().any(|r| lat >= r[0] && lat <= r[1] && lon >= r[2] && lon <= r[3])
}

pub fn biogeographic_species(lat: f64, lon: f64) -> Vec<String> {
    let w = def();
    let mut out: Vec<String> = w.species.iter().filter(|s| in_range(&s.ranges, lat, lon)).map(|s| s.name.clone()).collect();
    if out.is_empty() {
        if w.species.iter().any(|s| s.name == "brown_rat") {
            out.push("brown_rat".into());
        }
        if w.species.iter().any(|s| s.name == "fox") {
            out.push("fox".into());
        }
    }
    out
}

struct Rng(u64);

impl Rng {
    fn new(seed: u64, salt: &str) -> Self {
        let mut h = seed ^ 0x9e37_79b9_7f4a_7c15;
        for &b in salt.as_bytes() {
            h = (h ^ b as u64).wrapping_mul(0x100_0000_01b3);
        }
        Self(h)
    }
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    fn f(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / ((1u64 << 53) as f64)
    }
    fn range(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.f()
    }
    fn below(&mut self, n: usize) -> usize {
        if n == 0 { 0 } else { (self.next_u64() as usize) % n }
    }
    fn shuffle<T>(&mut self, slice: &mut [T]) {
        for i in (1..slice.len()).rev() {
            slice.swap(i, self.below(i + 1));
        }
    }
}

#[inline]
fn dist(a: Pt, b: Pt) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

#[inline]
fn off(p: Pt, d: Pt, k: f64) -> Pt {
    [p[0] + d[0] * k, p[1] + d[1] * k]
}

fn point_in_ring(p: Pt, ring: &[Pt]) -> bool {
    let n = if ring.len() > 1 && ring.first() == ring.last() { ring.len() - 1 } else { ring.len() };
    if n < 3 {
        return false;
    }
    let mut inside = false;
    for i in 0..n {
        let a = ring[i];
        let b = ring[(i + 1) % n];
        if ((a[1] > p[1]) != (b[1] > p[1])) && (p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0]) {
            inside = !inside;
        }
    }
    inside
}

fn point_in_rings(p: Pt, rings: &[Vec<Pt>]) -> bool {
    let Some(outer) = rings.first() else { return false };
    point_in_ring(p, outer) && !rings.iter().skip(1).any(|h| point_in_ring(p, h))
}

fn ring_centroid(ring: &[Pt]) -> Pt {
    let n = if ring.len() > 1 && ring.first() == ring.last() { ring.len() - 1 } else { ring.len() };
    if n == 0 {
        return [0.0, 0.0];
    }
    let (mut sx, mut sy) = (0.0, 0.0);
    for &p in &ring[..n] {
        sx += p[0];
        sy += p[1];
    }
    [sx / n as f64, sy / n as f64]
}

fn outer_walls(rings: &[Vec<Pt>]) -> Vec<(Pt, Pt, f64)> {
    let Some(r) = rings.first() else { return vec![] };
    if r.len() < 3 {
        return vec![];
    }
    let area: f64 = r.windows(2).map(|w| w[0][0] * w[1][1] - w[1][0] * w[0][1]).sum();
    r.windows(2)
        .filter_map(|w| {
            let dx = w[1][0] - w[0][0];
            let dy = w[1][1] - w[0][1];
            let l = dx.hypot(dy);
            if l <= 1e-4 {
                return None;
            }
            let (nx, ny) = (-dy / l, dx / l);
            let out = if area > 0.0 { [-nx, -ny] } else { [nx, ny] };
            Some(([(w[0][0] + w[1][0]) * 0.5, (w[0][1] + w[1][1]) * 0.5], out, l))
        })
        .collect()
}

fn dist_to_seg(p: Pt, a: Pt, b: Pt) -> f64 {
    let (vx, vy) = (b[0] - a[0], b[1] - a[1]);
    let l2 = vx * vx + vy * vy;
    if l2 <= 1e-12 {
        return dist(p, a);
    }
    let t = (((p[0] - a[0]) * vx + (p[1] - a[1]) * vy) / l2).clamp(0.0, 1.0);
    dist(p, [a[0] + t * vx, a[1] + t * vy])
}

fn apportion(total: usize, weights: &[f64]) -> Vec<usize> {
    let sum: f64 = weights.iter().sum();
    if sum <= 0.0 || total == 0 {
        return vec![0; weights.len()];
    }
    let exact: Vec<f64> = weights.iter().map(|w| w / sum * total as f64).collect();
    let mut out: Vec<usize> = exact.iter().map(|v| v.floor() as usize).collect();
    let rem = total.saturating_sub(out.iter().sum::<usize>());
    let mut order: Vec<usize> = (0..weights.len()).collect();
    order.sort_by(|&a, &b| (exact[b] - out[b] as f64).total_cmp(&(exact[a] - out[a] as f64)).then(a.cmp(&b)));
    for idx in order.into_iter().take(rem) {
        out[idx] += 1;
    }
    out
}

#[derive(Clone)]
struct Cand {
    p: Pt,
    z: f64,
    facing: Pt,
    from: String,
    score: f64,
}

pub fn ensure_populated(map: &Map, layer: &mut GameLayer) -> bool {
    if !layer.animals.is_empty() || !layer.dens.is_empty() {
        return false;
    }
    let w = def();
    let present_names = biogeographic_species(map.meta.lat, map.meta.lon);
    if present_names.is_empty() {
        return false;
    }

    if layer.species.is_empty() {
        layer.species = w
            .species
            .iter()
            .map(|s| Presence { species: s.name.clone(), taxon: s.taxon.clone(), records: 0, present: present_names.iter().any(|n| n == &s.name), local_density: 0.0 })
            .collect();
    } else {
        for p in &mut layer.species {
            if present_names.iter().any(|n| n == &p.species) {
                p.present = true;
            }
        }
    }

    let terrain = Ground::new(map);
    let ground_at = |p: Pt| terrain.as_ref().map_or(0.0, |g| g.at(p));
    let lim = (map.meta.half_size - EDGE_MARGIN_M).max(4.0);
    let in_bounds = |p: Pt| p[0].abs() < lim && p[1].abs() < lim;

    let bld_bb: Vec<[f64; 4]> = map
        .buildings
        .iter()
        .map(|b| {
            b.rings.first().map_or([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |r| {
                r.iter().fold([f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY], |a, p| {
                    [a[0].min(p[0]), a[1].min(p[1]), a[2].max(p[0]), a[3].max(p[1])]
                })
            })
        })
        .collect();
    let in_building = |p: Pt| -> bool {
        map.buildings.iter().enumerate().any(|(i, b)| {
            let bb = bld_bb[i];
            p[0] >= bb[0] && p[0] <= bb[2] && p[1] >= bb[1] && p[1] <= bb[3] && point_in_rings(p, &b.rings)
        })
    };
    let in_water = |p: Pt| -> bool {
        map.water.iter().any(|wt| point_in_rings(p, &wt.rings))
            || map.surfaces.iter().any(|s| matches!(s.kind.as_str(), "water" | "pool" | "hot_tub") && point_in_rings(p, &s.rings))
    };
    let street_bb: Vec<[f64; 4]> = map
        .streets
        .iter()
        .map(|s| {
            s.line.iter().fold([f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY], |a, p| {
                [a[0].min(p[0]), a[1].min(p[1]), a[2].max(p[0]), a[3].max(p[1])]
            })
        })
        .collect();
    let on_road = |p: Pt, pad: f64| -> bool {
        map.streets.iter().enumerate().any(|(i, s)| {
            let bb = street_bb[i];
            let r = s.half[0].max(s.half[1]).max(2.0) + pad;
            if p[0] < bb[0] - r || p[0] > bb[2] + r || p[1] < bb[1] - r || p[1] > bb[3] + r {
                return false;
            }
            s.line.windows(2).any(|w| dist_to_seg(p, w[0], w[1]) <= r)
        })
    };

    let food_pts: Vec<Pt> = layer
        .things
        .iter()
        .filter(|t| matches!(t.kind.as_str(), "home_bin" | "street_bin" | "dumpster" | "compost" | "pet_bowl" | "fruit_tree" | "shrub_forage"))
        .map(|t| t.p)
        .collect();
    let drain_pts: Vec<Pt> = layer
        .things
        .iter()
        .filter(|t| t.kind == "drain_inlet" && in_bounds(t.p))
        .map(|t| t.p)
        .collect();

    let mut cover_spots: Vec<(Pt, Pt, String, f64)> = Vec::new();
    for (si, sh) in map.shrubs.iter().enumerate() {
        let edges = outer_walls(&sh.rings);
        if edges.is_empty() {
            let Some(ring) = sh.rings.first() else { continue };
            let c = ring_centroid(ring);
            if in_bounds(c) && !in_water(c) && !in_building(c) && !on_road(c, 1.2) {
                cover_spots.push((c, [1.0, 0.0], format!("shrub:{si}"), sh.height + 1.0));
            }
        } else {
            for (m, o, l) in edges {
                if l < 0.3 {
                    continue;
                }
                let p = off(m, o, 0.30);
                if in_bounds(p) && !in_water(p) && !in_building(p) && !on_road(p, 1.2) {
                    cover_spots.push((p, o, format!("shrub:{si}"), sh.height + 1.0));
                }
            }
        }
    }
    for (hi, bar) in map.barriers.iter().enumerate().filter(|(_, b)| b.kind == "hedge") {
        for seg in bar.line.windows(2) {
            let dx = seg[1][0] - seg[0][0];
            let dy = seg[1][1] - seg[0][1];
            let l = dx.hypot(dy);
            if l < 2.0 {
                continue;
            }
            let mid = [(seg[0][0] + seg[1][0]) * 0.5, (seg[0][1] + seg[1][1]) * 0.5];
            let n = [-dy / l, dx / l];
            let p = off(mid, n, 0.8);
            if in_bounds(p) && !in_water(p) && !in_building(p) && !on_road(p, 1.4) {
                cover_spots.push((p, n, format!("barrier:{hi}"), 1.2));
            }
        }
    }
    for (si, surf) in map.surfaces.iter().enumerate() {
        if !matches!(surf.kind.as_str(), "forest_floor" | "scrub") {
            continue;
        }
        let Some(ring) = surf.rings.first() else { continue };
        let c = ring_centroid(ring);
        if in_bounds(c) && !in_water(c) && !in_building(c) && !on_road(c, 1.4) {
            cover_spots.push((c, [1.0, 0.0], format!("surface:{si}"), 1.5));
        }
    }

    let ha = (2.0 * map.meta.half_size).powi(2) / M2_PER_HA;
    let seed = layer.seed ^ (map.meta.lat.to_bits().rotate_left(17)) ^ map.meta.lon.to_bits();
    let mut dens: Vec<Den> = Vec::new();

    for s in w.species.iter().filter(|s| present_names.iter().any(|n| n == &s.name)) {
        let mut rng = Rng::new(seed, &format!("wildlife/dens/{}", s.name));
        let kinds: Vec<(&String, f64)> = s.kinds.iter().map(|(k, v)| (k, *v)).collect();
        let total_sites = (kinds.iter().map(|k| k.1).sum::<f64>() * ha * s.sites_per_hectare).round().max(1.0) as usize;
        let wanted = apportion(total_sites, &kinds.iter().map(|k| k.1).collect::<Vec<_>>());
        let first_den = dens.len();
        let ent = s.entrance_cm[0] / CM;

        for ((kind_name, _), n) in kinds.iter().zip(wanted) {
            if n == 0 {
                continue;
            }
            let Some(kd) = w.kind.get(*kind_name) else { continue };
            let mut cands: Vec<Cand> = Vec::new();
            match kd.host.as_str() {
                "eave" => {
                    for (bi, b) in map.buildings.iter().enumerate() {
                        if !s.roof_on.contains(&b.kind) || b.eave < kd.min_eave_m {
                            continue;
                        }
                        for (m, o, l) in outer_walls(&b.rings) {
                            let step_out = off(m, o, 0.5);
                            if l >= ent && in_bounds(m) && !in_water(step_out) {
                                cands.push(Cand { p: m, z: ground_at(m) + b.eave - kd.below_eave_m, facing: o, from: format!("building:{bi}"), score: 0.0 });
                            }
                        }
                    }
                }
                "chimney" => {
                    for (bi, b) in map.buildings.iter().enumerate() {
                        for e in b.elements.iter().filter(|e| e.kind == "chimney") {
                            if in_bounds(e.p) {
                                cands.push(Cand { p: e.p, z: ground_at(e.p) + e.z + e.size[2], facing: [1.0, 0.0], from: format!("building:{bi}"), score: 0.0 });
                            }
                        }
                    }
                }
                "trunk" => {
                    for (ti, t) in map.trees.iter().enumerate() {
                        if t.height < kd.min_tree_height_m || !in_bounds(t.p) || in_water(t.p) {
                            continue;
                        }
                        let a = rng.range(0.0, std::f64::consts::TAU);
                        let facing = [a.cos(), a.sin()];
                        let p = off(t.p, facing, (t.trunk * 0.5).max(0.15));
                        let h = if s.hollow_at_base {
                            kd.base_m
                        } else {
                            let lo = kd.low_min_m.max(t.crown_base * kd.low_of_branch);
                            let hi = (t.crown_base + kd.high_above_branch_m).min(t.height * kd.high_of_height);
                            if hi < lo { continue; }
                            rng.range(lo, hi)
                        };
                        cands.push(Cand { p, z: ground_at(t.p) + h, facing, from: format!("tree:{ti}"), score: t.height });
                    }
                }
                "crown" => {
                    if let Some(drey) = &s.drey {
                        for (ti, t) in map.trees.iter().enumerate() {
                            if t.height < drey.min_tree_height_m || !in_bounds(t.p) || in_water(t.p) {
                                continue;
                            }
                            let h = (t.height * drey.height_of_tree).min(drey.highest_m);
                            cands.push(Cand { p: t.p, z: ground_at(t.p) + h, facing: [1.0, 0.0], from: format!("tree:{ti}"), score: t.height });
                        }
                    }
                }
                "under" => {
                    for (bi, b) in map.buildings.iter().enumerate() {
                        if kd.buildings.contains(&b.kind) {
                            for (m, o, l) in outer_walls(&b.rings) {
                                let p = off(m, o, 0.25);
                                if l >= ent && in_bounds(p) && !in_water(p) && !on_road(p, 0.6) {
                                    cands.push(Cand { p, z: ground_at(p), facing: o, from: format!("building:{bi}"), score: 1.0 });
                                }
                            }
                        }
                        for (ei, e) in b.elements.iter().enumerate().filter(|(_, e)| kd.elements.contains(&e.kind)) {
                            let p = off(e.p, e.dir, 0.25);
                            if in_bounds(p) && !in_water(p) && !on_road(p, 0.6) {
                                cands.push(Cand { p, z: ground_at(p), facing: e.dir, from: format!("building:{bi}/element:{ei}"), score: 0.6 });
                            }
                        }
                    }
                }
                "shrub" => {
                    for (si, sh) in map.shrubs.iter().enumerate() {
                        if sh.height < kd.min_height_m {
                            continue;
                        }
                        let edges = outer_walls(&sh.rings);
                        if edges.is_empty() {
                            let Some(ring) = sh.rings.first() else { continue };
                            let p = ring_centroid(ring);
                            if in_bounds(p) && !in_water(p) && !in_building(p) {
                                cands.push(Cand { p, z: ground_at(p), facing: [1.0, 0.0], from: format!("shrub:{si}"), score: sh.height });
                            }
                        } else {
                            for (m, o, l) in edges {
                                if l < 0.3 {
                                    continue;
                                }
                                let p = off(m, o, 0.22);
                                if in_bounds(p) && !in_water(p) && !in_building(p) && !on_road(p, 0.8) {
                                    cands.push(Cand { p, z: ground_at(p), facing: o, from: format!("shrub:{si}"), score: sh.height + l.min(4.0) * 0.1 });
                                }
                            }
                        }
                    }
                }
                "wall_foot" => {
                    for (bi, b) in map.buildings.iter().enumerate() {
                        if !s.burrow_by.contains(&b.kind) {
                            continue;
                        }
                        for (m, o, l) in outer_walls(&b.rings) {
                            if l < ent {
                                continue;
                            }
                            let p = off(m, o, kd.wall_out_m.max(0.2));
                            if !in_bounds(p) || in_water(p) || in_building(p) {
                                continue;
                            }
                            let near = food_pts.iter().map(|f| dist(*f, p)).fold(f64::INFINITY, f64::min);
                            if food_pts.is_empty() || near <= kd.food_reach_m {
                                cands.push(Cand { p, z: ground_at(p), facing: o, from: format!("building:{bi}"), score: -near.min(kd.food_reach_m) });
                            }
                        }
                    }
                    for (di, &dp) in drain_pts.iter().enumerate() {
                        if !in_water(dp) && !in_building(dp) {
                            cands.push(Cand { p: dp, z: ground_at(dp), facing: [1.0, 0.0], from: format!("drain:{di}"), score: -4.0 });
                        }
                    }
                }
                "hedge_foot" => {
                    let step = kd.every_m.max(2.0);
                    for (hi, h) in map.barriers.iter().enumerate().filter(|(_, b)| b.kind == "hedge") {
                        for seg in h.line.windows(2) {
                            let dx = seg[1][0] - seg[0][0];
                            let dy = seg[1][1] - seg[0][1];
                            let len = dx.hypot(dy);
                            let count = (len / step).floor() as usize;
                            if len <= 1e-4 || count == 0 {
                                continue;
                            }
                            let nrm = [-dy / len, dx / len];
                            for k in 0..count {
                                let frac = (k as f64 + 0.5) / count as f64;
                                let q = [seg[0][0] + dx * frac, seg[0][1] + dy * frac];
                                let side = if rng.f() < 0.5 { 1.0 } else { -1.0 };
                                let f = [nrm[0] * side, nrm[1] * side];
                                let p = off(q, f, kd.hedge_out_m.max(0.4));
                                if in_bounds(p) && !in_water(p) && !in_building(p) && !on_road(p, 0.8) {
                                    cands.push(Cand { p, z: ground_at(p), facing: [-f[0], -f[1]], from: format!("barrier:{hi}"), score: 0.0 });
                                }
                            }
                        }
                    }
                }
                "ground" => {
                    for &(p, facing, ref from, score) in &cover_spots {
                        cands.push(Cand { p, z: ground_at(p), facing, from: from.clone(), score });
                    }
                }
                _ => {}
            }

            rng.shuffle(&mut cands);
            cands.truncate(2000);
            cands.sort_by(|a, b| b.score.total_cmp(&a.score));

            let mut got = 0usize;
            for cd in cands {
                if got == n {
                    break;
                }
                let crowded = dens.iter().any(|d| {
                    let dd = dist(d.p, cd.p);
                    (d.species == s.name && dd < s.keep_apart_m)
                        || (d.species != s.name && !cd.from.is_empty() && d.from == cd.from && dd < w.host_clear_m)
                });
                if crowded {
                    continue;
                }
                let entrance = match s.drey.as_ref().filter(|_| kd.host == "crown") {
                    Some(drey) => [drey.ball_cm / CM, drey.ball_cm / CM],
                    None => [s.entrance_cm[0] / CM, s.entrance_cm[1] / CM],
                };
                let mut holes = Vec::new();
                if kd.holes[1] > 0 {
                    let nh = kd.holes[0] + rng.below((kd.holes[1] - kd.holes[0] + 1) as usize) as u32;
                    let mut last = cd.p;
                    for _ in 1..nh {
                        let a = rng.range(0.0, std::f64::consts::TAU);
                        let q = off(last, [a.cos(), a.sin()], rng.range(kd.hole_spacing_m[0], kd.hole_spacing_m[1]));
                        if in_bounds(q) && !in_water(q) && !in_building(q) {
                            holes.push(q);
                            last = q;
                        }
                    }
                }
                dens.push(Den {
                    species: s.name.clone(),
                    kind: (*kind_name).clone(),
                    p: cd.p,
                    z: cd.z,
                    facing: cd.facing,
                    entrance,
                    holes,
                    sleeps: if kd.sleeps > 0 { kd.sleeps } else { s.sleeps },
                    nursery: false,
                    latrine: None,
                    from: cd.from,
                });
                got += 1;
            }
        }

        let mine: Vec<usize> = (first_den..dens.len()).collect();
        let nn = (mine.len() as f64 * s.nursery_share).round() as usize;
        let mut order = mine;
        rng.shuffle(&mut order);
        for di in order.into_iter().take(nn) {
            dens[di].nursery = true;
        }
    }

    if dens.is_empty() {
        return false;
    }

    let ground_sp = w
        .species
        .iter()
        .filter(|s| present_names.iter().any(|n| n == &s.name))
        .find(|s| matches!(s.name.as_str(), "raccoon" | "fox" | "opossum" | "hedgehog" | "skunk" | "badger" | "brown_rat"))
        .or_else(|| w.species.iter().find(|s| present_names.iter().any(|n| n == &s.name)));
    if let Some(sp) = ground_sp {
        let mut ground_pts: Vec<Pt> = dens.iter().filter(|d| is_ground_den(d, ground_at(d.p))).map(|d| d.p).collect();
        if ground_pts.len() < 12 || ground_pts.len() * 5 < dens.len() * 2 {
            let mut rng = Rng::new(seed, "wildlife/dens/ground_floor");
            let mut pool: Vec<(&'static str, Cand)> = Vec::new();
            for (bi, b) in map.buildings.iter().enumerate() {
                for (m, o, l) in outer_walls(&b.rings) {
                    if l >= 1.2 {
                        let p = off(m, o, 0.25);
                        if in_bounds(p) && !in_water(p) && !in_building(p) && !on_road(p, 0.6) {
                            pool.push(("under", Cand { p, z: ground_at(p), facing: o, from: format!("building:{bi}"), score: 1.0 }));
                        }
                    }
                }
            }
            for (si, sh) in map.shrubs.iter().enumerate() {
                for (m, o, l) in outer_walls(&sh.rings) {
                    if l >= 0.3 {
                        let p = off(m, o, 0.22);
                        if in_bounds(p) && !in_water(p) && !in_building(p) && !on_road(p, 0.6) {
                            pool.push(("bed", Cand { p, z: ground_at(p), facing: o, from: format!("shrub:{si}"), score: 0.9 }));
                        }
                    }
                }
            }
            let base_m = w.kind.get("hollow").map_or(0.15, |kd| kd.base_m).min(0.25);
            for (ti, t) in map.trees.iter().enumerate() {
                if !in_bounds(t.p) || in_water(t.p) {
                    continue;
                }
                let a = rng.range(0.0, std::f64::consts::TAU);
                let facing = [a.cos(), a.sin()];
                let p = off(t.p, facing, (t.trunk * 0.5).max(0.18));
                if in_bounds(p) && !in_water(p) && !in_building(p) && !on_road(p, 0.6) {
                    pool.push(("hollow", Cand { p, z: ground_at(p) + base_m, facing, from: format!("tree:{ti}"), score: 0.8 }));
                }
            }
            rng.shuffle(&mut pool);
            pool.truncate(1200);
            let ent = [sp.entrance_cm[0] / CM, sp.entrance_cm[1] / CM];
            while ground_pts.len() < 12 || ground_pts.len() * 5 < dens.len() * 2 {
                let mut best_idx: Option<usize> = None;
                let mut best_d = -1.0f64;
                for (idx, (_, cd)) in pool.iter().enumerate() {
                    let min_d = if ground_pts.is_empty() {
                        100.0
                    } else {
                        ground_pts.iter().map(|&q| dist(q, cd.p)).fold(f64::INFINITY, f64::min)
                    };
                    if min_d > best_d {
                        best_d = min_d;
                        best_idx = Some(idx);
                    }
                }
                let Some(idx) = best_idx else { break };
                if best_d < 5.0 && ground_pts.len() >= 12 {
                    break;
                }
                if best_d < 2.0 {
                    break;
                }
                let (kind, cd) = pool.swap_remove(idx);
                dens.push(Den {
                    species: sp.name.clone(),
                    kind: kind.to_string(),
                    p: cd.p,
                    z: cd.z,
                    facing: cd.facing,
                    entrance: ent,
                    holes: vec![],
                    sleeps: sp.sleeps.max(1),
                    nursery: false,
                    latrine: None,
                    from: cd.from,
                });
                ground_pts.push(cd.p);
            }
        }
    }
    let hollow_base = w.kind.get("hollow").map_or(0.15, |kd| kd.base_m).min(0.25);
    for d in &mut dens {
        let gr = ground_at(d.p);
        if is_ground_den(d, gr) {
            d.z = if d.kind == "hollow" { gr + hollow_base } else { gr };
        }
    }

    let mut by_species: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (i, d) in dens.iter().enumerate() {
        by_species.entry(d.species.clone()).or_default().push(i);
    }
    let mut reserved: HashSet<usize> = HashSet::new();
    let mut reserved_per_species: BTreeMap<String, usize> = BTreeMap::new();
    let mut ground_pool: Vec<usize> = dens
        .iter()
        .enumerate()
        .filter(|(_, d)| is_ground_den(d, ground_at(d.p)))
        .map(|(i, _)| i)
        .collect();
    let target_vacant_ground = ((ground_pool.len() as f64) * VACANT_DEN_SHARE)
        .ceil()
        .max(MIN_VACANT_GROUND_DENS as f64) as usize;
    let mut spread_pts: Vec<Pt> = Vec::new();
    while spread_pts.len() < target_vacant_ground {
        let mut best_pos: Option<usize> = None;
        let mut best_score = -1.0f64;
        for (pos, &di) in ground_pool.iter().enumerate() {
            let d = &dens[di];
            let sp_total = by_species.get(&d.species).map_or(0, Vec::len);
            let sp_res = reserved_per_species.get(&d.species).copied().unwrap_or(0);
            if sp_total <= 1 || sp_res + 1 >= sp_total {
                continue;
            }
            let min_d = if spread_pts.is_empty() {
                d.p[0].hypot(d.p[1])
            } else {
                spread_pts.iter().map(|&q| dist(q, d.p)).fold(f64::INFINITY, f64::min)
            };
            let nursery_pen = if d.nursery { 0.35 } else { 1.0 };
            let score = min_d * nursery_pen;
            if score > best_score {
                best_score = score;
                best_pos = Some(pos);
            }
        }
        let Some(pos) = best_pos else { break };
        let di = ground_pool.swap_remove(pos);
        reserved.insert(di);
        *reserved_per_species.entry(dens[di].species.clone()).or_default() += 1;
        spread_pts.push(dens[di].p);
    }

    let mut animals: Vec<Animal> = Vec::new();
    for s in w.species.iter().filter(|s| present_names.iter().any(|n| n == &s.name)) {
        let Some(mine) = by_species.get(&s.name) else { continue };
        if mine.is_empty() {
            continue;
        }
        let mut rng = Rng::new(seed, &format!("wildlife/population/{}", s.name));
        let mut order: Vec<usize> = mine.iter().copied().filter(|di| !reserved.contains(di)).collect();
        rng.shuffle(&mut order);
        order.sort_by_key(|&i| (!dens[i].nursery, dens[i].holes.is_empty()));
        let want_res = vacant_reserve(mine.len());
        let already_res = mine.len() - order.len();
        let extra_res = want_res.saturating_sub(already_res).min(order.len().saturating_sub(1));
        let active = &order[..order.len() - extra_res];
        let room: u32 = active.iter().map(|&i| dens[i].sleeps).sum();
        let exact = s.animals_per_hectare * ha;
        let want = if exact >= 0.35 { exact.round().max(1.0) as u32 } else { exact.round() as u32 };
        let n = want.min(room);
        let mut left: Vec<u32> = active.iter().map(|&i| dens[i].sleeps).collect();
        let mut made = 0u32;
        let mut slot = 0usize;
        while made < n {
            if left[slot] > 0 {
                left[slot] -= 1;
                let core = active[slot];
                let cp = dens[core].p;
                let mut others: Vec<(f64, usize)> = active.iter().filter(|&&i| i != core).map(|&i| (dist(dens[i].p, cp), i)).collect();
                others.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
                let mut use_dens = vec![core];
                use_dens.extend(others.into_iter().take(w.dens_per_animal).map(|x| x.1));
                let sex = if rng.f() < 0.5 { "female" } else { "male" };
                animals.push(Animal { species: s.name.clone(), sex: sex.into(), core, dens: use_dens, kingdom: None });
                made += 1;
            }
            slot = (slot + 1) % active.len();
        }
    }

    if animals.is_empty() {
        return false;
    }

    layer.dens = dens;
    layer.animals = animals;
    crate::kingdoms::partition(map, layer, w.kingdom.ha_per_kingdom, w.kingdom.rounds);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::{Barrier, Building, Meta, Shrub, Street, Tree};
    use std::path::PathBuf;

    fn init_defs() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        crate::defs::init(&root);
    }

    #[test]
    fn biogeographic_species_match_continents() {
        init_defs();
        let paris = biogeographic_species(48.94455, 2.34099);
        assert!(paris.contains(&"fox".to_string()));
        assert!(paris.contains(&"badger".to_string()));
        assert!(paris.contains(&"marten".to_string()));
        assert!(paris.contains(&"red_squirrel".to_string()));
        assert!(paris.contains(&"hedgehog".to_string()));
        assert!(paris.contains(&"brown_rat".to_string()));
        assert!(!paris.contains(&"raccoon".to_string()));
        assert!(!paris.contains(&"opossum".to_string()));
        assert!(!paris.contains(&"brushtail_possum".to_string()));

        let nyc = biogeographic_species(40.71, -74.0);
        assert!(nyc.contains(&"raccoon".to_string()));
        assert!(nyc.contains(&"grey_squirrel".to_string()));
        assert!(!nyc.contains(&"badger".to_string()));

        let sydney = biogeographic_species(-33.87, 151.21);
        assert!(sydney.contains(&"brushtail_possum".to_string()));
        assert!(sydney.contains(&"ringtail_possum".to_string()));
        assert!(!sydney.contains(&"hedgehog".to_string()));
        assert!(!sydney.contains(&"carrion_crow".to_string()));

        let london = biogeographic_species(51.51, -0.13);
        assert!(london.contains(&"fox".to_string()));
        assert!(london.contains(&"grey_squirrel".to_string()));
        assert!(london.contains(&"hedgehog".to_string()));
        assert!(!london.contains(&"marten".to_string()));
        assert!(!london.contains(&"red_squirrel".to_string()));
        assert!(!london.contains(&"raccoon".to_string()));

        let sf = biogeographic_species(37.77, -122.42);
        assert!(sf.contains(&"raccoon".to_string()));
        assert!(sf.contains(&"grey_squirrel".to_string()));
        assert!(sf.contains(&"fox_squirrel".to_string()));
        assert!(!sf.contains(&"carrion_crow".to_string()));
        assert!(!sf.contains(&"badger".to_string()));
    }

    #[test]
    fn ensure_populated_builds_concealed_dens_animals_and_kingdoms() {
        init_defs();
        let mut map = Map {
            meta: Meta { lat: 48.94455, lon: 2.34099, half_size: 250.0, label: "test_paris".into(), ..Meta::default() },
            ..Map::default()
        };
        for i in 0..40 {
            let x = -200.0 + (i % 8) as f64 * 55.0;
            let y = -200.0 + (i / 8) as f64 * 90.0;
            map.trees.push(Tree {
                p: [x, y],
                height: 12.0,
                crown: 4.0,
                crown_base: 4.0,
                leaf: String::new(),
                species: String::new(),
                genus: String::new(),
                leaf_cycle: String::new(),
                trunk: 0.4,
                form: String::new(),
                form_from: String::new(),
                profile: vec![],
                source: String::new(),
                inferred: false,
                filled_by: String::new(),
            });
            map.shrubs.push(Shrub {
                rings: vec![vec![[x + 6.0, y], [x + 9.0, y], [x + 9.0, y + 3.0], [x + 6.0, y + 3.0], [x + 6.0, y]]],
                height: 1.4,
                ..Shrub::default()
            });
            map.barriers.push(Barrier {
                kind: "hedge".into(),
                line: vec![[x + 12.0, y], [x + 24.0, y]],
                height: 1.5,
                ..Barrier::default()
            });
            map.buildings.push(Building {
                kind: if i % 4 == 0 { "shed".into() } else { "house".into() },
                rings: vec![vec![[x - 8.0, y + 10.0], [x - 2.0, y + 10.0], [x - 2.0, y + 16.0], [x - 8.0, y + 16.0], [x - 8.0, y + 10.0]]],
                eave: if i % 4 == 0 { 2.2 } else { 6.0 },
                ..Building::default()
            });
        }
        map.streets.push(Street { name: "Rue des Lilas".into(), line: vec![[-220.0, 0.0], [220.0, 0.0]], half: [3.0, 3.0], ..Street::default() });
        map.streets.push(Street { name: "Avenue Pasteur".into(), line: vec![[0.0, -220.0], [0.0, 220.0]], half: [3.0, 3.0], ..Street::default() });
        let mut layer = GameLayer { seed: 42, ..GameLayer::default() };
        assert!(ensure_populated(&map, &mut layer));
        assert!(layer.dens.len() >= 20, "expected >=20 dens, got {}", layer.dens.len());
        assert!(layer.animals.len() >= 35, "expected >=35 animals, got {}", layer.animals.len());
        assert!(layer.kingdoms.len() >= 3, "expected >=3 kingdoms, got {}", layer.kingdoms.len());
        let mut claimed: HashSet<usize> = HashSet::new();
        for a in &layer.animals {
            claimed.insert(a.core);
            for &di in &a.dens {
                claimed.insert(di);
            }
        }
        let ground_total = layer.dens.iter().filter(|d| is_ground_den(d, 0.0)).count();
        let vacant_total = (0..layer.dens.len()).filter(|i| !claimed.contains(i)).count();
        let vacant_ground = layer.dens.iter().enumerate().filter(|(i, d)| !claimed.contains(i) && is_ground_den(d, 0.0)).count();
        assert!(ground_total * 5 >= layer.dens.len() * 2, "expected >=40% ground dens, got {ground_total}/{}", layer.dens.len());
        assert!(vacant_total * 4 >= layer.dens.len(), "expected >=25% vacant dens, got {vacant_total}/{}", layer.dens.len());
        assert!(vacant_ground >= 8, "expected >=8 vacant ground dens, got {vacant_ground}");
        for d in layer.dens.iter().filter(|d| d.kind == "bed") {
            assert!((d.z - 0.0).abs() < 1e-6, "bed den z should align to ground, got {}", d.z);
            let inside_any_shrub = map.shrubs.iter().any(|sh| point_in_rings(d.p, &sh.rings));
            assert!(!inside_any_shrub, "bed den should sit at shrub edge, not buried inside shrub");
        }
        assert!(!ensure_populated(&map, &mut layer));
    }
}
