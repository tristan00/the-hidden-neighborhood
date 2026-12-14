//! How many animals, and which dens each uses: a species' density times the map's area, capped by
//! what its dens sleep. Core dens are filled nurseries and multi-hole dens first, then the rest in
//! the seed's order; each animal also uses its species' nearest other dens (a den is a site, not a
//! home: DR1 section 7 in defs/game/wildlife.toml).

use super::{WildlifeDef, M2_PER_HA};
use crate::rng::Rng;
use crate::Ctx;
use anyhow::Result;
use map::game::Animal;

pub fn run(c: &mut Ctx, w: &WildlifeDef) -> Result<()> {
    let ha = (2.0 * c.map.meta.half_size).powi(2) / M2_PER_HA;
    let mut animals = vec![];
    let mut capped = vec![];
    for s in &w.species {
        let mine: Vec<usize> = c.layer.dens.iter().enumerate().filter(|(_, d)| d.species == s.name).map(|(i, _)| i).collect();
        if mine.is_empty() {
            continue;
        }
        let mut rng = Rng::new(c.layer.seed, &format!("wildlife/population/{}", s.name));
        let room: u32 = mine.iter().map(|i| c.layer.dens[*i].sleeps).sum();
        let want = (s.animals_per_hectare * ha).round() as u32;
        let n = want.min(room);
        if n < want {
            capped.push(format!("{} {n} of {want}", s.name));
        }
        let mut order = mine.clone();
        rng.shuffle(&mut order);
        order.sort_by_key(|i| {
            let d = &c.layer.dens[*i];
            (!d.nursery, d.holes.is_empty())
        });
        let mut left: Vec<u32> = order.iter().map(|i| c.layer.dens[*i].sleeps).collect();
        let mut made = 0;
        let mut slot = 0;
        while made < n {
            if left[slot] > 0 {
                left[slot] -= 1;
                let core = order[slot];
                let cp = c.layer.dens[core].p;
                let mut others: Vec<(f64, usize)> = mine.iter().filter(|i| **i != core).map(|i| {
                    let q = c.layer.dens[*i].p;
                    ((q[0] - cp[0]).hypot(q[1] - cp[1]), *i)
                }).collect();
                others.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
                let mut dens = vec![core];
                dens.extend(others.into_iter().take(w.dens_per_animal).map(|x| x.1));
                // an even sex ratio: a game rule
                let sex = if rng.chance(0.5) { "female" } else { "male" };
                animals.push(Animal { species: s.name.clone(), sex: sex.into(), core, dens, kingdom: None });
                made += 1;
            }
            slot = (slot + 1) % order.len();
        }
    }
    if !capped.is_empty() {
        c.note("wildlife", "population", format!("fewer animals than the density gives, capped by what the dens sleep: {}", capped.join("; ")));
    }
    c.layer.animals = animals;
    Ok(())
}
