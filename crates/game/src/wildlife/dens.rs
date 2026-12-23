pub use super::shelters::Access;
use super::shelters::{off, valid_ground_spot, ShelterHost, ShelterSite};
use super::{KindDef, SpeciesDef, WildlifeDef, M2_PER_HA};
use crate::body::CM;
use crate::grid::pass::Walker;
use crate::rng::Rng;
use crate::route::reach::Reach;
use crate::{access, body, path, Ctx};
use anyhow::Result;
use map::game::{Den, Presence, Route};
use map::gx::{self, P};
use map::schema::{Map, Pt};
use std::collections::BTreeMap;

const MAX_EFFECTIVE_SLEEPS_PER_DEN: u32 = 5;
const VACANT_MARGIN: f64 = 1.35;

fn pp(q: Pt) -> P {
    P { x: q[0], y: q[1] }
}

fn node_of(route: &Route, kind: &str, from: &str) -> Option<usize> {
    route.nodes.iter().position(|n| n.kind == kind && n.from == from)
}

pub fn is_ground_den(d: &Den, ground: f64) -> bool {
    match d.kind.as_str() {
        "under" | "burrow" | "nest" | "bed" | "earth" | "sett" => true,
        "hollow" => (d.z - ground) <= 1.0,
        _ => false,
    }
}

fn site_matches_kind(site: &ShelterSite, s: &SpeciesDef, kd: &KindDef, ent: f64) -> bool {
    match (kd.host.as_str(), site.host) {
        ("eave", ShelterHost::Eave) => {
            s.roof_on.contains(&site.building_kind) && site.eave_m >= kd.min_eave_m && site.span_m >= ent
        }
        ("chimney", ShelterHost::Chimney) => true,
        ("trunk", ShelterHost::TrunkBase) => s.hollow_at_base && site.tree_height_m >= kd.min_tree_height_m,
        ("trunk", ShelterHost::TrunkHigh) => !s.hollow_at_base && site.tree_height_m >= kd.min_tree_height_m,
        ("crown", ShelterHost::Crown) => s.drey.as_ref().is_some_and(|d| site.tree_height_m >= d.min_tree_height_m),
        ("under", ShelterHost::Under) => site.span_m >= ent,
        ("shrub", ShelterHost::Shrub) => true,
        ("wall_foot", ShelterHost::WallFoot) => {
            s.burrow_by.contains(&site.building_kind) && site.span_m >= ent && site.near_food_m <= kd.food_reach_m
        }
        ("hedge_foot", ShelterHost::HedgeFoot) => true,
        ("ground", ShelterHost::Ground) => {
            if !s.ground.contains(&site.ground_class) {
                return false;
            }
            if kd.min_ground_m2 > 0.0 && site.ground_patch_m2 < kd.min_ground_m2 {
                return false;
            }
            if s.needs_cover && !site.has_cover {
                return false;
            }
            site.clear_bld_m >= kd.building_clear_m
                && site.clear_way_m >= kd.way_clear_m
                && site.clear_fence_m >= kd.fence_clear_m
                && site.clear_prop_m >= kd.prop_clear_m
        }
        _ => false,
    }
}

fn target_den_count(s: &SpeciesDef, p: &Presence, ha: f64, w: &WildlifeDef) -> usize {
    let density = if p.local_density > 0.0 { p.local_density } else { s.animals_per_hectare };
    let want_animals = (density * ha).round().max(1.0) as u32;
    let avg_sleeps = s
        .kinds
        .keys()
        .filter_map(|k| w.kind.get(k))
        .map(|kd| if kd.sleeps > 0 { kd.sleeps } else { s.sleeps })
        .max()
        .unwrap_or(s.sleeps)
        .clamp(1, MAX_EFFECTIVE_SLEEPS_PER_DEN);
    let occupied_dens = want_animals.div_ceil(avg_sleeps) as f64;
    let from_pop = (occupied_dens * VACANT_MARGIN).ceil().max(2.0) as usize;
    let from_sites = (s.sites_per_hectare * ha * (density / s.animals_per_hectare.max(0.01)).clamp(0.4, 1.6))
        .round()
        .max(2.0) as usize;
    from_pop.max(from_sites)
}

struct SpeciesPool<'a> {
    sp: &'a SpeciesDef,
    target: usize,
    placed: Vec<Pt>,
    cands: Vec<(usize, String, f64)>,
}

pub fn assign(c: &mut Ctx, w: &WildlifeDef, shelters: &[ShelterSite]) -> Result<()> {
    let map = c.map;
    let g = c.grid()?;
    let bodies = body::all()?;
    let private = access::private_lots(map)?;
    let snap = path::pd()?.snap;
    let route = c.layer.route.clone();
    let ha = (2.0 * map.meta.half_size).powi(2) / M2_PER_HA;
    let ground_at = |q: Pt| map.terrain.as_ref().map(|t| t.at(q)).unwrap_or(0.0);

    let present_pairs: Vec<(&SpeciesDef, &Presence)> = w
        .species
        .iter()
        .filter_map(|s| c.layer.species.iter().find(|p| p.species == s.name && p.present).map(|p| (s, p)))
        .collect();

    use rayon::prelude::*;
    let compat_per_sp: Vec<(usize, Vec<(usize, String, f64)>, usize)> = present_pairs
        .par_iter()
        .map(|(s, p)| {
            let b = &bodies[&s.name];
            let walker = Walker::new(g, b, map, &private);
            let mut reach = Reach::new(&walker, &route, snap);
            let mut size: BTreeMap<usize, usize> = BTreeMap::new();
            for k in 0..g.f.len() {
                if let Some(set) = reach.of_cell(k) {
                    *size.entry(set).or_default() += 1;
                }
            }
            let Some(main) = size.iter().max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(a.0))).map(|x| *x.0) else {
                return (0, Vec::new(), 0);
            };
            let ent = s.entrance_cm[0] / CM;
            let mut best_for_site: Vec<(usize, String, f64)> = Vec::new();
            let mut unreach = 0usize;
            for (si, site) in shelters.iter().enumerate() {
                let mut best_kind: Option<(&str, f64)> = None;
                for (kname, &kw) in &s.kinds {
                    let Some(kd) = w.kind.get(kname) else { continue };
                    if site_matches_kind(site, s, kd, ent) {
                        if best_kind.is_none_or(|(_, bw)| kw > bw) {
                            best_kind = Some((kname.as_str(), kw));
                        }
                    }
                }
                let Some((kname, kw)) = best_kind else { continue };
                let set = match site.access {
                    Access::Node(nd) => Some(reach.of_node(nd)),
                    Access::Ground(q) => path::nearest(&walker, q, snap).and_then(|k| reach.of_cell(k)),
                };
                if set != Some(main) {
                    unreach += 1;
                    continue;
                }
                best_for_site.push((si, kname.to_string(), kw));
            }
            let target = target_den_count(s, p, ha, w);
            (target, best_for_site, unreach)
        })
        .collect();

    let mut pools: Vec<SpeciesPool<'_>> = Vec::with_capacity(present_pairs.len());
    let mut unreachable: BTreeMap<String, usize> = BTreeMap::new();
    for ((s, _), (target, cands, unreach)) in present_pairs.into_iter().zip(compat_per_sp.into_iter()) {
        if unreach > 0 {
            unreachable.insert(s.name.clone(), unreach);
        }
        pools.push(SpeciesPool { sp: s, target, placed: Vec::new(), cands });
    }

    let mut claimed_site = vec![false; shelters.len()];
    let mut dens: Vec<Den> = Vec::new();
    let mut sp_dens: Vec<Vec<usize>> = vec![Vec::new(); pools.len()];

    loop {
        let mut chosen_sp: Option<usize> = None;
        let mut best_ratio = f64::INFINITY;
        for (pi, pool) in pools.iter().enumerate() {
            let need = pool.target.saturating_sub(pool.placed.len());
            if need == 0 {
                continue;
            }
            let avail = pool.cands.iter().filter(|(si, _, _)| !claimed_site[*si]).count();
            if avail == 0 {
                continue;
            }
            let ratio = avail as f64 / need as f64;
            if ratio < best_ratio {
                best_ratio = ratio;
                chosen_sp = Some(pi);
            }
        }
        let Some(pi) = chosen_sp else { break };

        let keep_apart = if pools[pi].sp.name == "brown_rat" {
            pools[pi].sp.keep_apart_m.min(18.0)
        } else {
            pools[pi].sp.keep_apart_m
        };
        let mut best_pick: Option<(usize, String, f64)> = None;
        for &(si, ref kname, kw) in &pools[pi].cands {
            if claimed_site[si] {
                continue;
            }
            let site = &shelters[si];
            let min_own = if pools[pi].placed.is_empty() {
                100.0
            } else {
                pools[pi].placed.iter().map(|q| gx::dist(pp(*q), pp(site.p))).fold(f64::INFINITY, f64::min)
            };
            if min_own < keep_apart {
                continue;
            }
            let spread_term = min_own.min(120.0) / 120.0;
            let total = spread_term * 2.0 + kw + site.score * 0.4;
            if best_pick.as_ref().is_none_or(|b| total > b.2) {
                best_pick = Some((si, kname.clone(), total));
            }
        }
        if best_pick.is_none() {
            for &(si, ref kname, kw) in &pools[pi].cands {
                if claimed_site[si] {
                    continue;
                }
                let site = &shelters[si];
                let min_own = if pools[pi].placed.is_empty() {
                    100.0
                } else {
                    pools[pi].placed.iter().map(|q| gx::dist(pp(*q), pp(site.p))).fold(f64::INFINITY, f64::min)
                };
                if min_own < (keep_apart * 0.45).max(4.0) {
                    continue;
                }
                let total = (min_own.min(120.0) / 120.0) * 2.0 + kw + site.score * 0.4;
                if best_pick.as_ref().is_none_or(|b| total > b.2) {
                    best_pick = Some((si, kname.clone(), total));
                }
            }
        }
        let Some((si, kname, _)) = best_pick else {
            pools[pi].cands.clear();
            continue;
        };

        let site = &shelters[si];
        claimed_site[si] = true;
        for (oi, other) in shelters.iter().enumerate() {
            if claimed_site[oi] {
                continue;
            }
            let d = gx::dist(pp(site.p), pp(other.p));
            if d < 1.5 || (!site.from.is_empty() && other.from == site.from && d < w.host_clear_m) {
                claimed_site[oi] = true;
            }
        }

        let sp = pools[pi].sp;
        let kd = &w.kind[&kname];
        let mut rng = Rng::new(c.layer.seed, &format!("wildlife/den/{}/{}", sp.name, dens.len()));
        let ball = sp.drey.as_ref().filter(|_| kd.host == "crown").map(|d| d.ball_cm / CM);
        let entrance = match ball {
            Some(bc) => [bc, bc],
            None => [sp.entrance_cm[0] / CM, sp.entrance_cm[1] / CM],
        };
        let z = if kd.host == "crown" {
            if let Some(drey) = &sp.drey {
                ground_at(site.p) + (site.tree_height_m * drey.height_of_tree).min(drey.highest_m)
            } else {
                site.z
            }
        } else {
            site.z
        };
        let mut den = Den {
            species: sp.name.clone(),
            kind: kname.clone(),
            p: site.p,
            z,
            facing: site.facing,
            entrance,
            holes: Vec::new(),
            sleeps: if kd.sleeps > 0 { kd.sleeps } else { sp.sleeps },
            nursery: false,
            latrine: None,
            from: site.from.clone(),
        };
        if kd.holes[1] > 0 {
            let nh = kd.holes[0] + rng.below((kd.holes[1] - kd.holes[0] + 1) as usize) as u32;
            let mut last = site.p;
            for _ in 1..nh {
                for _attempt in 0..8 {
                    let a = rng.range(0.0, std::f64::consts::TAU);
                    let dist = rng.range(kd.hole_spacing_m[0], kd.hole_spacing_m[1]);
                    let q = off(last, [a.cos(), a.sin()], dist);
                    if valid_ground_spot(c.map, g, q, [a.cos(), a.sin()], false) {
                        den.holes.push(q);
                        last = q;
                        break;
                    }
                }
            }
        }
        if let Some([lo, hi]) = sp.latrine_m {
            let a = rng.range(0.0, std::f64::consts::TAU);
            let q = off(site.p, [a.cos(), a.sin()], rng.range(lo, hi));
            if valid_ground_spot(c.map, g, q, [a.cos(), a.sin()], false) {
                den.latrine = Some(q);
            }
        }
        let gr = ground_at(den.p);
        if is_ground_den(&den, gr) {
            den.z = if den.kind == "hollow" {
                gr + w.kind.get("hollow").map_or(0.15, |hk| hk.base_m).min(0.25)
            } else {
                gr
            };
        }
        let idx = dens.len();
        dens.push(den);
        pools[pi].placed.push(site.p);
        sp_dens[pi].push(idx);
    }

    let mut short = Vec::new();
    for (pi, pool) in pools.iter().enumerate() {
        let mine = &sp_dens[pi];
        if mine.len() < pool.target {
            short.push(format!("{}: {} of {}", pool.sp.name, mine.len(), pool.target));
        }
        let nn = (mine.len() as f64 * pool.sp.nursery_share).round() as usize;
        let mut order = mine.clone();
        let mut rng = Rng::new(c.layer.seed, &format!("wildlife/nursery/{}", pool.sp.name));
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
        c.note("wildlife", "den hosts", format!("fewer valid hosts than target: {}", short.join("; ")));
    }
    c.layer.dens = dens;
    Ok(())
}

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
