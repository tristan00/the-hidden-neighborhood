//! 3-state king-set diplomacy between neighboring kingdoms (`Peace`, `Tense`, `War`) plus
//! autonomous AI ruler diplomacy decisions.

use super::{chronicle, def, name_of, ruler_of};
use crate::replay::rng::Rng;
use crate::world::Sim;
use serde::{Deserialize, Serialize};

/// 3-state diplomatic posture between two neighboring kingdoms
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Diplomacy {
    #[default]
    Peace,
    /// allows Stash Raids and heightens border tension
    Tense,
    /// allows both Border Skirmishes and Stash Raids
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

/// current diplomatic posture between kingdoms `a` and `b`
pub fn get(sim: &Sim, a: usize, b: usize) -> Diplomacy {
    if a == b {
        return Diplomacy::Peace;
    }
    sim.diplomacy.get(&pair(a, b)).copied().unwrap_or(Diplomacy::Peace)
}

/// set diplomatic posture between kingdoms `a` and `b` (symmetric), chronicling any shift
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
    } else {
        sim.diplomacy.insert(key, state);
    }
    let an = name_of(&sim.layer, a).to_string();
    let bn = name_of(&sim.layer, b).to_string();
    let text = match state {
        Diplomacy::War => format!("{an} declares war on {bn}"),
        Diplomacy::Tense => format!("tensions flare between {an} and {bn}"),
        Diplomacy::Peace => format!("{an} and {bn} settle into peace"),
    };
    chronicle(sim, "diplomacy", text);
    true
}

/// inhabited neighboring kingdoms sharing a frontier with `k`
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

/// seed lived-in initial diplomacy across neighboring kingdoms on populated maps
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
    // on populated neighborhoods, seed one Tense frontier (and one War frontier when 3+ pairs exist)
    // so living raids/skirmishes happen organically without turning every border into chaos
    let tense_idx = rng.below(n);
    sim.diplomacy.insert(pairs[tense_idx], Diplomacy::Tense);
    if n >= 3 {
        let war_idx = (tense_idx + 1 + rng.below(n - 1)) % n;
        sim.diplomacy.insert(pairs[war_idx], Diplomacy::War);
    }
}

/// autonomous AI ruler diplomacy reassessment (never overrides a kingdom ruled by the player)
pub fn step_diplomacy(sim: &mut Sim) {
    let now = sim.now();
    let d = def();
    if sim.spec.bare || sim.kingdoms.len() < 2 || now < sim.next_diplomacy {
        return;
    }
    sim.next_diplomacy = now + d.diplomacy_tick_s;
    let player_id = sim.player.map(|i| sim.agents[i].id);
    let mut rng = Rng::new(sim.spec.seed).fork(sim.clock.tick ^ 0xD191_0002);
    for k in 0..sim.kingdoms.len() {
        let Some(r) = ruler_of(sim, k) else { continue };
        if Some(r.id) == player_id {
            continue;
        }
        let nbs = neighbors(sim, k);
        if nbs.is_empty() {
            continue;
        }
        let other = nbs[rng.below(nbs.len())];
        // respect player-ruled neighbor's peace unless already raided or provoked
        let other_player_ruled = ruler_of(sim, other).is_some_and(|or| Some(or.id) == player_id);
        let cur = get(sim, k, other);
        let my_stash = sim.kingdoms[k].stash;
        let their_stash = sim.kingdoms[other].stash;
        match cur {
            Diplomacy::Peace => {
                // lean larder eyeing a stocked neighbor raises tensions to allow Stash Raids
                if my_stash <= 2 && their_stash >= 3 && (!other_player_ruled || rng.chance(0.25)) && rng.chance(0.35) {
                    set(sim, k, other, Diplomacy::Tense);
                }
            }
            Diplomacy::Tense => {
                // active clashes or raids escalate Tense -> War; calm abundance cools to Peace
                if (sim.kingdoms[k].raids + sim.kingdoms[other].raids > 0 || sim.kingdoms[k].skirmishes > 0) && rng.chance(0.25) {
                    set(sim, k, other, Diplomacy::War);
                } else if my_stash >= 5 && rng.chance(0.20) {
                    set(sim, k, other, Diplomacy::Peace);
                }
            }
            Diplomacy::War => {
                // wars eventually cool back to Tense if no campaign is actively running between them
                let active_between = sim.campaigns.iter().any(|c| {
                    (c.attacker == k && c.target_kingdom == other) || (c.attacker == other && c.target_kingdom == k)
                });
                if !active_between && rng.chance(0.18) {
                    set(sim, k, other, Diplomacy::Tense);
                }
            }
        }
    }
}
