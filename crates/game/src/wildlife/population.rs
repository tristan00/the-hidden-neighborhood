use super::{dens::is_ground_den, WildlifeDef, M2_PER_HA};
use crate::rng::Rng;
use crate::Ctx;
use anyhow::Result;
use map::game::Animal;
use std::collections::{BTreeMap, HashSet};

const VACANT_DEN_SHARE: f64 = 0.25;
const MIN_VACANT_GROUND_DENS: usize = 8;

fn is_nocturnal_ground(s: &super::SpeciesDef) -> bool {
    !s.body.can_fly && (s.active[0] >= 17.0 || s.active[1] <= 7.0)
}

fn vacant_reserve(total: usize) -> usize {
    if total < 2 {
        0
    } else {
        ((total as f64) * VACANT_DEN_SHARE).ceil().max(1.0).min((total - 1) as f64) as usize
    }
}

pub fn run(c: &mut Ctx, w: &WildlifeDef) -> Result<()> {
    let ha = (2.0 * c.map.meta.half_size).powi(2) / M2_PER_HA;
    let ground_at = |p: [f64; 2]| c.map.terrain.as_ref().map_or(0.0, |t| t.at(p));
    let mut by_species: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (i, d) in c.layer.dens.iter().enumerate() {
        by_species.entry(d.species.clone()).or_default().push(i);
    }
    let mut reserved: HashSet<usize> = HashSet::new();
    let mut reserved_per_species: BTreeMap<String, usize> = BTreeMap::new();
    let mut ground_pool: Vec<usize> = c
        .layer
        .dens
        .iter()
        .enumerate()
        .filter(|(_, d)| is_ground_den(d, ground_at(d.p)))
        .map(|(i, _)| i)
        .collect();
    let target_vacant_ground = ((ground_pool.len() as f64) * VACANT_DEN_SHARE)
        .ceil()
        .max(MIN_VACANT_GROUND_DENS as f64) as usize;
    let mut spread_pts: Vec<[f64; 2]> = Vec::new();
    while spread_pts.len() < target_vacant_ground {
        let mut best_pos: Option<usize> = None;
        let mut best_score = -1.0f64;
        for (pos, &di) in ground_pool.iter().enumerate() {
            let d = &c.layer.dens[di];
            let sp_total = by_species.get(&d.species).map_or(0, Vec::len);
            let sp_res = reserved_per_species.get(&d.species).copied().unwrap_or(0);
            if sp_total <= 1 || sp_res + 1 >= sp_total {
                continue;
            }
            let min_d = if spread_pts.is_empty() {
                d.p[0].hypot(d.p[1])
            } else {
                spread_pts.iter().map(|q| (q[0] - d.p[0]).hypot(q[1] - d.p[1])).fold(f64::INFINITY, f64::min)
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
        *reserved_per_species.entry(c.layer.dens[di].species.clone()).or_default() += 1;
        spread_pts.push(c.layer.dens[di].p);
    }

    let mut animals = vec![];
    let mut capped = vec![];
    for s in &w.species {
        let Some(mine) = by_species.get(&s.name) else { continue };
        if mine.is_empty() {
            continue;
        }
        let mut rng = Rng::new(c.layer.seed, &format!("wildlife/population/{}", s.name));
        let mut order: Vec<usize> = mine.iter().copied().filter(|di| !reserved.contains(di)).collect();
        rng.shuffle(&mut order);
        order.sort_by_key(|i| {
            let d = &c.layer.dens[*i];
            (!d.nursery, d.holes.is_empty())
        });
        let want_res = vacant_reserve(mine.len())
            .max(if mine.len() >= 4 { 2 } else { 0 })
            .min(mine.len().saturating_sub(1));
        let already_res = mine.len() - order.len();
        let extra_res = want_res.saturating_sub(already_res).min(order.len().saturating_sub(1));
        let active = &order[..order.len() - extra_res];
        let room: u32 = active.iter().map(|i| c.layer.dens[*i].sleeps).sum();
        let local_density = c
            .layer
            .species
            .iter()
            .find(|p| p.species == s.name && p.present)
            .map(|p| p.local_density)
            .filter(|&d| d > 0.0)
            .unwrap_or(s.animals_per_hectare);
        let raw_want = (local_density * ha).round() as u32;
        let floor = if is_nocturnal_ground(s) && !active.is_empty() {
            if ha >= 12.0 { 2 } else { 1 }
        } else {
            0
        };
        let want = raw_want.max(floor);
        let n = want.min(room);
        if n < want {
            capped.push(format!("{} {n} of {want}", s.name));
        }
        let mut left: Vec<u32> = active.iter().map(|i| c.layer.dens[*i].sleeps).collect();
        let mut made = 0;
        let mut slot = 0;
        while made < n {
            if left[slot] > 0 {
                left[slot] -= 1;
                let core = active[slot];
                let cp = c.layer.dens[core].p;
                let mut others: Vec<(f64, usize)> = active.iter().filter(|i| **i != core).map(|i| {
                    let q = c.layer.dens[*i].p;
                    ((q[0] - cp[0]).hypot(q[1] - cp[1]), *i)
                }).collect();
                others.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
                let mut dens = vec![core];
                dens.extend(others.into_iter().take(w.dens_per_animal).map(|x| x.1));
                let sex = if rng.chance(0.5) { "female" } else { "male" };
                animals.push(Animal { species: s.name.clone(), sex: sex.into(), core, dens, kingdom: None });
                made += 1;
            }
            slot = (slot + 1) % active.len();
        }
    }
    if !capped.is_empty() {
        c.note("wildlife", "population", format!("fewer animals than the density gives, capped by what the dens sleep: {}", capped.join("; ")));
    }
    c.layer.animals = animals;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::body::SpeciesBody;
    use crate::wildlife::{KingdomDef, SpeciesDef};
    use map::game::{Den, GameLayer};
    use map::ledger::Ledger;
    use map::schema::{Map, Meta};
    use std::collections::{BTreeMap, HashSet};

    fn make_species(name: &str, animals_per_hectare: f64) -> SpeciesDef {
        SpeciesDef {
            name: name.into(),
            taxon: String::new(),
            ranges: vec![],
            sites_per_hectare: 2.0,
            animals_per_hectare,
            keep_apart_m: 10.0,
            entrance_cm: [10.0, 10.0],
            sleeps: 1,
            nursery_share: 0.2,
            latrine_m: None,
            roof_on: vec![],
            ground: vec![],
            needs_cover: false,
            drey: None,
            hollow_at_base: false,
            burrow_by: vec![],
            kinds: BTreeMap::new(),
            active: [20.0, 5.0],
            walk: 1.0,
            run: 4.0,
            body: SpeciesBody::default(),
        }
    }

    #[test]
    fn reserves_vacant_dens_per_species_without_starving_sole_den() {
        let map = Map {
            meta: Meta { half_size: 100.0, ..Meta::default() },
            ..Map::default()
        };
        let mut layer = GameLayer { seed: 77, ..GameLayer::default() };
        for i in 0..10 {
            layer.dens.push(Den {
                species: "fox".into(),
                kind: "earth".into(),
                p: [(i as f64) * 15.0 - 70.0, 0.0],
                sleeps: 1,
                nursery: i < 2,
                ..Den::default()
            });
        }
        for i in 0..4 {
            layer.dens.push(Den {
                species: "hedgehog".into(),
                kind: "nest".into(),
                p: [(i as f64) * 20.0 - 30.0, 40.0],
                sleeps: 1,
                ..Den::default()
            });
        }
        layer.dens.push(Den {
            species: "badger".into(),
            kind: "sett".into(),
            p: [0.0, -40.0],
            sleeps: 1,
            ..Den::default()
        });

        let w = WildlifeDef {
            least_records: 1,
            grade: 1.0,
            host_clear_m: 1.0,
            ground_stride: 4,
            max_candidates: 100,
            dens_per_animal: 3,
            kind: BTreeMap::new(),
            kingdom: KingdomDef { ha_per_kingdom: 5.0, rounds: 10 },
            species: vec![
                make_species("fox", 5.0),
                make_species("hedgehog", 5.0),
                make_species("badger", 5.0),
            ],
        };

        let mut ledger = Ledger::default();
        let mut ctx = Ctx { map: &map, layer: &mut layer, ledger: &mut ledger, grid: None };
        run(&mut ctx, &w).expect("population run");

        let mut claimed: HashSet<usize> = HashSet::new();
        for a in &layer.animals {
            claimed.insert(a.core);
            for &di in &a.dens {
                claimed.insert(di);
            }
        }
        let fox_vacant = (0..10).filter(|i| !claimed.contains(i)).count();
        let hedge_vacant = (10..14).filter(|i| !claimed.contains(i)).count();
        let total_vacant = (0..layer.dens.len()).filter(|i| !claimed.contains(i)).count();
        assert!(total_vacant >= 8, "expected >=8 vacant ground dens, got {total_vacant}");
        assert!(fox_vacant >= 3, "expected >=3 vacant fox dens, got {fox_vacant}");
        assert!(hedge_vacant >= 1, "expected >=1 vacant hedgehog den, got {hedge_vacant}");
        assert!(claimed.contains(&14));
    }
}
