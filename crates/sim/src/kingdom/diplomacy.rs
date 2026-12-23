use super::{chronicle, def, is_asleep, name_of, ruler_of};
use crate::replay::rng::Rng;
use crate::world::Sim;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Diplomacy {
    #[default]
    Peace,
    Tense,
    War,
}

impl Diplomacy {
    pub fn name(self) -> &'static str {
        match self {
            Diplomacy::Peace => "peace",
            Diplomacy::Tense => "tense",
            Diplomacy::War => "war",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Diplomacy::Peace => "Peace",
            Diplomacy::Tense => "Tense",
            Diplomacy::War => "War",
        }
    }

    pub fn parse(s: &str) -> Option<Diplomacy> {
        match s {
            "peace" => Some(Diplomacy::Peace),
            "tense" => Some(Diplomacy::Tense),
            "war" => Some(Diplomacy::War),
            _ => None,
        }
    }

    #[inline]
    pub fn allows_raid(self) -> bool {
        matches!(self, Diplomacy::Tense | Diplomacy::War)
    }

    #[inline]
    pub fn allows_skirmish(self) -> bool {
        matches!(self, Diplomacy::War)
    }
}

#[inline]
pub fn pair(a: usize, b: usize) -> (usize, usize) {
    if a <= b { (a, b) } else { (b, a) }
}

pub fn get(sim: &Sim, a: usize, b: usize) -> Diplomacy {
    if a == b {
        return Diplomacy::Peace;
    }
    sim.diplomacy.get(&pair(a, b)).copied().unwrap_or(Diplomacy::Peace)
}

pub fn set(sim: &mut Sim, a: usize, b: usize, state: Diplomacy) -> bool {
    if a == b || a >= sim.kingdoms.len() || b >= sim.kingdoms.len() {
        return false;
    }
    let key = pair(a, b);
    let prev = sim.diplomacy.get(&key).copied().unwrap_or(Diplomacy::Peace);
    if prev == state {
        return false;
    }
    if state == Diplomacy::Peace {
        sim.diplomacy.remove(&key);
        sim.pair_clashes.remove(&key);
        super::campaign::cancel_between(sim, a, b, false);
    } else {
        sim.diplomacy.insert(key, state);
        if state == Diplomacy::Tense && prev == Diplomacy::War {
            sim.pair_clashes.remove(&key);
            super::campaign::cancel_between(sim, a, b, true);
        }
    }
    sim.diplomacy_changed_at.insert(key, sim.now());
    let an = name_of(&sim.layer, a).to_string();
    let bn = name_of(&sim.layer, b).to_string();
    let text = match state {
        Diplomacy::War => format!("{an} declares war on {bn}"),
        Diplomacy::Tense if prev == Diplomacy::War => format!("fighting ebbs between {an} and {bn}"),
        Diplomacy::Tense => format!("tensions flare between {an} and {bn}"),
        Diplomacy::Peace => format!("{an} and {bn} settle into peace"),
    };
    chronicle(sim, "diplomacy", text);
    true
}

pub fn neighbors(sim: &Sim, k: usize) -> Vec<usize> {
    let Some(bb) = sim.kingdom_bb.get(k) else { return vec![] };
    let gap = def().neighbor_gap_m;
    let mut out: Vec<usize> = (0..sim.kingdoms.len())
        .filter(|&j| {
            j != k
                && sim.layer.kingdoms.get(j).is_some_and(|kg| kg.members > 0)
                && sim.kingdom_bb.get(j).is_some_and(|ob| {
                    ob[2] + gap >= bb[0] && ob[0] - gap <= bb[2] && ob[3] + gap >= bb[1] && ob[1] - gap <= bb[3]
                })
        })
        .collect();
    if out.is_empty() {
        out = (0..sim.kingdoms.len())
            .filter(|&j| j != k && sim.layer.kingdoms.get(j).is_some_and(|kg| kg.members > 0))
            .collect();
    }
    out
}

pub fn init_diplomacy(sim: &mut Sim) {
    if sim.spec.bare || sim.kingdoms.len() < 2 {
        return;
    }
    let mut pairs: Vec<(usize, usize)> = Vec::new();
    for a in 0..sim.kingdoms.len() {
        if sim.layer.kingdoms[a].members == 0 {
            continue;
        }
        for b in neighbors(sim, a) {
            if a < b {
                pairs.push((a, b));
            }
        }
    }
    if pairs.is_empty() {
        return;
    }
    let mut rng = Rng::new(sim.spec.seed).fork(0xD191_0001);
    let n = pairs.len();
    let tense_idx = rng.below(n);
    sim.diplomacy.insert(pairs[tense_idx], Diplomacy::Tense);
    if n >= 3 {
        let war_idx = (tense_idx + 1 + rng.below(n - 1)) % n;
        sim.diplomacy.insert(pairs[war_idx], Diplomacy::War);
    }
}

pub fn step_diplomacy(sim: &mut Sim) {
    let now = sim.now();
    let d = def();
    if sim.spec.bare || sim.kingdoms.len() < 2 || now < sim.next_diplomacy {
        return;
    }
    sim.next_diplomacy = now + d.diplomacy_tick_s;
    let active_pairs: Vec<(usize, usize)> = sim
        .campaigns
        .iter()
        .filter(|c| c.kind != super::campaign::CampaignKind::Defence)
        .map(|c| pair(c.attacker, c.target_kingdom))
        .collect();
    sim.pair_clashes.retain(|&k, v| {
        if !active_pairs.contains(&k) {
            *v = v.saturating_sub(1);
        }
        *v > 0
    });
    let sun = sim.clock.sun();
    let pair_cooldown = d.diplomacy_tick_s * 2.0;
    let player_id = sim.player.map(|i| sim.agents[i].id);
    let mut rng = Rng::new(sim.spec.seed).fork(sim.clock.tick ^ 0xD191_0002);
    for k in 0..sim.kingdoms.len() {
        let Some(r) = ruler_of(sim, k) else { continue };
        if Some(r.id) == player_id {
            continue;
        }
        let ruler_awake = r.present && !r.sheltered && !is_asleep(sim, r.id as usize) && r.body.t.active_at(sun);
        let warden_awake = !ruler_awake
            && sim.agents.iter().enumerate().any(|(j, o)| {
                Some(o.id) != player_id
                    && o.kingdom == Some(k)
                    && o.rank == super::social::Rank::Warden
                    && o.present
                    && !o.sheltered
                    && !is_asleep(sim, j)
                    && o.body.t.active_at(sun)
                    && o.vitals.health > 0.35
            });
        if !ruler_awake && !warden_awake {
            continue;
        }
        let nbs = neighbors(sim, k);
        if nbs.is_empty() {
            continue;
        }
        let other = nbs[rng.below(nbs.len())];
        let key = pair(k, other);
        if sim.diplomacy_changed_at.get(&key).is_some_and(|&t| now - t < pair_cooldown) {
            continue;
        }
        let other_player_ruled = ruler_of(sim, other).is_some_and(|or| Some(or.id) == player_id);
        let cur = get(sim, k, other);
        let my_stash = sim.kingdoms[k].stash;
        let their_stash = sim.kingdoms[other].stash;
        let clashes = sim.pair_clashes.get(&key).copied().unwrap_or(0);
        match cur {
            Diplomacy::Peace => {
                let hungry_envy = my_stash <= 2 && their_stash >= 3;
                let border_friction = clashes >= 2;
                if (hungry_envy || border_friction) && (!other_player_ruled || rng.chance(0.25)) && rng.chance(0.35) {
                    set(sim, k, other, Diplomacy::Tense);
                }
            }
            Diplomacy::Tense => {
                let desperate_war = my_stash <= 1 && their_stash >= 4;
                if (clashes >= 2 || desperate_war) && (!other_player_ruled || rng.chance(0.35)) && rng.chance(0.32) {
                    set(sim, k, other, Diplomacy::War);
                } else if my_stash >= 5 && clashes == 0 && rng.chance(0.25) {
                    set(sim, k, other, Diplomacy::Peace);
                }
            }
            Diplomacy::War => {
                let active_between = sim.campaigns.iter().any(|c| {
                    (c.attacker == k && c.target_kingdom == other) || (c.attacker == other && c.target_kingdom == k)
                });
                if !active_between && clashes <= 1 && rng.chance(0.25) {
                    set(sim, k, other, Diplomacy::Tense);
                }
            }
        }
    }
}
