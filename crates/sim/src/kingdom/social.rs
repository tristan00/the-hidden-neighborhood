//! Kingdom social structure: the optional 4-tier rank ladder (`Independent -> Member -> Warden ->
//! Ruler`), per-kingdom cred, personal memory/trust (`Grudge -> Warning -> Ignoring -> Greeting`),
//! joining/leaving/defecting, exile for attacking kin, succession, and naturalistic names.

use super::{chronicle, def, name_of, ruler_of};
use crate::world::{Agent, Sim};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::OnceLock;

/// optional 4-tier rank ladder shared by wild animals and the player
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Rank {
    #[default]
    Independent,
    Member,
    Warden,
    Ruler,
}

impl Rank {
    pub fn name(self) -> &'static str {
        match self {
            Rank::Independent => "independent",
            Rank::Member => "member",
            Rank::Warden => "warden",
            Rank::Ruler => "ruler",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Rank::Independent => "Independent",
            Rank::Member => "Member",
            Rank::Warden => "Warden",
            Rank::Ruler => "Ruler",
        }
    }
}

/// personal attitude toward another individual derived from remembered trust
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Attitude {
    Grudge,
    Warning,
    Ignoring,
    Greeting,
}

impl Attitude {
    pub fn label(self) -> &'static str {
        match self {
            Attitude::Grudge => "hostile",
            Attitude::Warning => "wary",
            Attitude::Ignoring => "tolerant",
            Attitude::Greeting => "friendly",
        }
    }
}

#[derive(Deserialize)]
struct CensusPets {
    #[serde(default)]
    country: BTreeMap<String, CountryPets>,
}

#[derive(Deserialize)]
struct CountryPets {
    #[serde(default)]
    dog_names: Vec<String>,
    #[serde(default)]
    cat_names: Vec<String>,
}

struct PetPool {
    dogs: Vec<String>,
    cats: Vec<String>,
}

static PET_POOL: OnceLock<PetPool> = OnceLock::new();

fn pet_pool() -> &'static PetPool {
    PET_POOL.get_or_init(|| {
        let mut dogs = Vec::new();
        let mut cats = Vec::new();
        if let Ok(c) = map::defs::load::<CensusPets>("game/census") {
            for country in c.country.values() {
                for n in &country.dog_names {
                    if !dogs.contains(n) {
                        dogs.push(n.clone());
                    }
                }
                for n in &country.cat_names {
                    if !cats.contains(n) {
                        cats.push(n.clone());
                    }
                }
            }
        }
        if dogs.is_empty() {
            dogs = vec!["Luna".into(), "Max".into(), "Bella".into(), "Charlie".into(), "Milo".into(), "Daisy".into()];
        }
        if cats.is_empty() {
            cats = vec!["Oliver".into(), "Leo".into(), "Milo".into(), "Nala".into(), "Simba".into(), "Lucy".into()];
        }
        PetPool { dogs, cats }
    })
}

/// deterministic pet name drawn from `defs/game/census.toml`
pub fn pet_name(kind: &str, idx: usize, seed: u64) -> String {
    let pool = pet_pool();
    let list = if kind == "dog" { &pool.dogs } else { &pool.cats };
    let shift = (seed.wrapping_mul(2654435761) as usize) % list.len();
    list[(idx.wrapping_mul(7) + shift) % list.len()].clone()
}

/// naturalistic human descriptor replacing raw internal IDs (`Senior-85-0`, `Child-27-2`, `passerby-0`)
pub fn human_descriptor(role: &str, idx: usize, seed: u64) -> String {
    let h = idx.wrapping_add((seed.wrapping_mul(11400714819323198485) >> 32) as usize);
    match role {
        "child" => if h % 2 == 0 { "a child nearby" } else { "a child" }.into(),
        "senior" => if h % 2 == 0 { "an older neighbor" } else { "an elderly passerby" }.into(),
        "student" => if h % 2 == 0 { "a student" } else { "a young passerby" }.into(),
        "visitor" => match h % 3 {
            0 => "a passerby",
            1 => "a jogger",
            _ => "a walker",
        }
        .into(),
        _ => match h % 3 {
            0 => "a neighbor",
            1 => "a passerby",
            _ => "a jogger",
        }
        .into(),
    }
}

/// personal trust score agent `a` holds toward individual `other_id` (0.0 if unknown)
pub fn trust_of(a: &Agent, other_id: u32) -> f64 {
    a.mind.memory.get(&other_id).copied().unwrap_or(0.0)
}

/// personal attitude of agent `i` toward `other_id`: grudge / warning / ignoring / greeting
pub fn attitude(sim: &Sim, i: usize, other_id: u32) -> Attitude {
    let d = def();
    let t = trust_of(&sim.agents[i], other_id);
    if t <= d.grudge_trust {
        Attitude::Grudge
    } else if t >= d.greet_trust {
        Attitude::Greeting
    } else if t >= d.ignore_trust {
        Attitude::Ignoring
    } else {
        Attitude::Warning
    }
}

/// adjust agent `i`'s personal trust toward `other_id` and chronicle crossing friendship/grudge thresholds
pub fn adjust_trust(sim: &mut Sim, i: usize, other_id: u32, delta: f64) {
    if sim.agents[i].id == other_id || delta == 0.0 {
        return;
    }
    let d = def();
    let before = trust_of(&sim.agents[i], other_id);
    let after = (before + delta).clamp(-1.0, 1.0);
    let mem = &mut sim.agents[i].mind.memory;
    mem.insert(other_id, after);
    if mem.len() > d.max_memory {
        if let Some((&drop_id, _)) = mem
            .iter()
            .filter(|(&id, _)| id != other_id)
            .min_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))
        {
            mem.remove(&drop_id);
        }
    }
    if let Some(o) = sim.agents.get(other_id as usize) {
        let same_k = sim.agents[i].kingdom.is_some() && sim.agents[i].kingdom == o.kingdom;
        if !same_k {
            let i_who = super::actor_label(&sim.agents[i]);
            let o_who = super::actor_label(o);
            if before < d.greet_trust && after >= d.greet_trust {
                chronicle(sim, "bond", format!("{i_who} warms to {o_who}"));
            } else if before > d.grudge_trust && after <= d.grudge_trust {
                chronicle(sim, "grudge", format!("{i_who} holds a grudge against {o_who}"));
            }
        }
    }
}

/// gently decay personal memories once per day toward 0 so fleeting encounters fade naturally
pub fn decay_memories(sim: &mut Sim) {
    let decay = def().memory_decay_per_day;
    for a in &mut sim.agents {
        a.mind.memory.retain(|_, v| {
            if *v > 0.0 {
                *v = (*v - decay).max(0.0);
            } else {
                *v = (*v + decay).min(0.0);
            }
            v.abs() > 0.02
        });
    }
}

/// current player cred with kingdom `k`
pub fn cred_of(sim: &Sim, k: usize) -> i32 {
    sim.cred.get(k).copied().unwrap_or(0)
}

/// whether the player is currently exiled from kingdom `k`
pub fn is_exiled(sim: &Sim, k: usize) -> bool {
    sim.exiled_until.get(k).is_some_and(|&u| sim.now() < u)
}

/// whether agent `i` (normally the player) is eligible to join kingdom `k`
pub fn can_join(sim: &Sim, i: usize, k: usize) -> bool {
    if k >= sim.kingdoms.len() || sim.agents[i].body.t.person || sim.agents[i].kingdom == Some(k) {
        return false;
    }
    if is_exiled(sim, k) {
        return false;
    }
    cred_of(sim, k) >= def().join_cred
}

/// adjust player cred with kingdom `k` and check rank promotions if the player belongs to `k`
pub fn award_cred(sim: &mut Sim, k: usize, delta: i32) {
    if delta == 0 || k >= sim.cred.len() {
        return;
    }
    sim.cred[k] = (sim.cred[k] + delta).clamp(-20, 200);
    let Some(p) = sim.player else { return };
    if sim.agents[p].kingdom == Some(k) {
        if delta > 0 {
            sim.agents[p].prestige += delta;
        }
        sync_player_rank(sim, p, k);
    }
}

/// sync player's optional 4-tier rank within their kingdom (`Member -> Warden -> Ruler`)
pub fn sync_player_rank(sim: &mut Sim, p: usize, k: usize) {
    let d = def();
    let c = cred_of(sim, k);
    let cur = sim.agents[p].rank;
    let kname = name_of(&sim.layer, k).to_string();
    let pname = sim.agents[p].name.clone();
    if cur == Rank::Member && c >= d.warden_cred {
        sim.agents[p].rank = Rank::Warden;
        chronicle(
            sim,
            "role",
            format!("{} the rank of Warden in {kname}", crate::act::actor_verb(&pname, "earn", "earns")),
        );
    }
    if sim.agents[p].rank == Rank::Warden && c >= d.ruler_cred {
        let cur_ruler = sim.kingdoms[k].ruler;
        if cur_ruler != Some(sim.agents[p].id) {
            if let Some(old_id) = cur_ruler {
                if let Some(old) = sim.agents.get_mut(old_id as usize) {
                    if old.rank == Rank::Ruler {
                        old.rank = Rank::Warden;
                    }
                }
            }
            sim.agents[p].rank = Rank::Ruler;
            sim.kingdoms[k].ruler = Some(sim.agents[p].id);
            chronicle(
                sim,
                "ruler",
                format!("{} to lead {kname}", crate::act::actor_verb(&pname, "rise", "rises")),
            );
        }
    }
}

/// join kingdom `k` as a Member (or switch/defect from a previous kingdom cleanly)
pub fn join_kingdom(sim: &mut Sim, i: usize, k: usize) -> bool {
    if !can_join(sim, i, k) {
        return false;
    }
    if let Some(old_k) = sim.agents[i].kingdom {
        if old_k != k {
            leave_kingdom(sim, i);
        }
    }
    sim.agents[i].kingdom = Some(k);
    sim.agents[i].rank = Rank::Member;
    // grant access to kingdom dens (seat first, then dens owned by `k`)
    let mut dens: Vec<usize> = sim.layer.kingdoms[k].seat.into_iter().collect();
    for di in 0..sim.layer.dens.len() {
        if !dens.contains(&di) && super::den_owner(sim, di) == Some(k) {
            dens.push(di);
        }
    }
    sim.agents[i].den = dens.first().copied();
    sim.agents[i].dens = dens;
    sim.agents[i].prestige = (initial_prestige(&sim.agents[i]) / 2 + cred_of(sim, k)).max(6);
    if let Some(rid) = sim.kingdoms[k].ruler {
        adjust_trust(sim, rid as usize, sim.agents[i].id, def().greet_trust_gain);
    }
    let aname = sim.agents[i].name.clone();
    let kname = name_of(&sim.layer, k).to_string();
    chronicle(
        sim,
        "kingdom",
        format!("{} {kname} as a Member", crate::act::actor_verb(&aname, "join", "joins")),
    );
    if Some(i) == sim.player {
        sync_player_rank(sim, i, k);
    }
    true
}

/// leave current kingdom cleanly, returning to Independent status
pub fn leave_kingdom(sim: &mut Sim, i: usize) -> bool {
    let Some(k) = sim.agents[i].kingdom else { return false };
    let was_ruler = sim.kingdoms.get(k).and_then(|s| s.ruler) == Some(sim.agents[i].id);
    sim.agents[i].kingdom = None;
    sim.agents[i].rank = Rank::Independent;
    sim.agents[i].den = None;
    sim.agents[i].dens.clear();
    if Some(i) == sim.player && k < sim.cred.len() {
        sim.cred[k] = (sim.cred[k] - 4).max(0);
    }
    let aname = sim.agents[i].name.clone();
    let kname = name_of(&sim.layer, k).to_string();
    chronicle(
        sim,
        "kingdom",
        format!("{} {kname} to roam independent", crate::act::actor_verb(&aname, "leave", "leaves")),
    );
    if was_ruler {
        if let Some(st) = sim.kingdoms.get_mut(k) {
            st.ruler = None;
        }
        check_succession(sim, k);
    }
    true
}

/// exile agent `i` from kingdom `k` after attacking same-kingdom kin
pub fn exile_from(sim: &mut Sim, i: usize, k: usize) {
    if k >= sim.kingdoms.len() || sim.agents[i].kingdom != Some(k) {
        return;
    }
    let was_ruler = sim.kingdoms[k].ruler == Some(sim.agents[i].id);
    let culprit_id = sim.agents[i].id;
    let culprit_p = sim.agents[i].body.p;
    sim.agents[i].kingdom = None;
    sim.agents[i].rank = Rank::Independent;
    sim.agents[i].den = None;
    sim.agents[i].dens.clear();
    if Some(i) == sim.player {
        if k < sim.cred.len() {
            sim.cred[k] = -def().join_cred;
        }
        if k < sim.exiled_until.len() {
            sim.exiled_until[k] = sim.now() + def().exile_hours * crate::clock::Clock::hour_secs();
        }
        // cancel any active quest for this kingdom
        if sim.active_quest.as_ref().is_some_and(|q| q.kingdom == k) {
            sim.active_quest = None;
        }
    }
    // nearby kin turn hostile
    let r2 = def().rally_m * def().rally_m;
    let kin: Vec<usize> = (0..sim.agents.len())
        .filter(|&j| {
            j != i
                && sim.agents[j].kingdom == Some(k)
                && sim.agents[j].vitals.health > 0.0
                && {
                    let dx = sim.agents[j].body.p[0] - culprit_p[0];
                    let dy = sim.agents[j].body.p[1] - culprit_p[1];
                    dx * dx + dy * dy <= r2
                }
        })
        .collect();
    for j in kin {
        adjust_trust(sim, j, culprit_id, -def().grudge_trust_loss * 1.5);
    }
    let aname = sim.agents[i].name.clone();
    let kname = name_of(&sim.layer, k).to_string();
    chronicle(
        sim,
        "exile",
        format!(
            "{} exiled from {kname} for turning on kin",
            crate::act::actor_verb(&aname, "are", "is")
        ),
    );
    if was_ruler {
        sim.kingdoms[k].ruler = None;
        check_succession(sim, k);
    }
}

/// baseline prestige score used for initial organic ruler emergence (prime adult age, mass, condition)
pub(crate) fn initial_prestige(a: &Agent) -> i32 {
    let prime = if a.body.t.stage() == "adult" { 8 } else if a.body.t.stage() == "old" { 5 } else { 0 };
    let mass = (a.body.t.mass.sqrt() * 4.0).round() as i32;
    let cond = (a.body.t.condition * 1.5).round() as i32;
    prime + mass + cond
}

/// award or deduct personal prestige and check for role progression and leadership succession
pub fn award_prestige(sim: &mut Sim, i: usize, delta: i32) {
    if delta == 0 {
        return;
    }
    if let Some(k) = sim.agents[i].kingdom.filter(|&k| k < sim.kingdoms.len()) {
        if Some(i) == sim.player && delta > 0 {
            award_cred(sim, k, delta);
        } else {
            sim.agents[i].prestige += delta;
            if sim.agents[i].rank == Rank::Member && delta > 0 {
                let ruler_p = ruler_of(sim, k).map_or(16, |r| r.prestige);
                let warden_bar = (ruler_p - 4).max(12);
                if sim.agents[i].prestige >= warden_bar {
                    sim.agents[i].rank = Rank::Warden;
                }
            }
        }
        check_succession(sim, k);
    } else {
        sim.agents[i].prestige += delta;
    }
}

/// check whether kingdom `k`'s ruler has fallen or been organically surpassed by a respected member
pub fn check_succession(sim: &mut Sim, k: usize) {
    let Some(st) = sim.kingdoms.get(k) else { return };
    let cur = st.ruler.and_then(|id| {
        sim.agents
            .get(id as usize)
            .filter(|a| a.vitals.health > 0.0 && a.kingdom == Some(k))
            .map(|a| (id as usize, a.prestige))
    });
    let best = (0..sim.agents.len())
        .filter(|&i| sim.agents[i].kingdom == Some(k) && sim.agents[i].vitals.health > 0.0 && (sim.agents[i].has_mind || Some(i) == sim.player))
        .max_by(|&a, &b| sim.agents[a].prestige.cmp(&sim.agents[b].prestige).then(b.cmp(&a)));
    let Some(cand) = best else {
        if let Some(st) = sim.kingdoms.get_mut(k) {
            st.ruler = None;
        }
        return;
    };
    let should_replace = match cur {
        None => true,
        Some((cur_idx, cur_p)) if cur_idx != cand => sim.agents[cand].prestige >= cur_p + def().succession_margin,
        _ => false,
    };
    if should_replace {
        if let Some((old_idx, _)) = cur {
            if sim.agents[old_idx].rank == Rank::Ruler {
                sim.agents[old_idx].rank = Rank::Warden;
            }
        }
        sim.agents[cand].rank = Rank::Ruler;
        sim.kingdoms[k].ruler = Some(sim.agents[cand].id);
        let cname = sim.agents[cand].name.clone();
        let ckind = sim.agents[cand].body.t.kind.replace('_', " ");
        let kname = name_of(&sim.layer, k).to_string();
        let line = if cname.eq_ignore_ascii_case("you") {
            format!("{cname} rise to lead {kname}")
        } else {
            format!("{cname} ({ckind}) rises to lead {kname}")
        };
        chronicle(sim, "ruler", line);
    }
}

/// organically initialize respected rulers, wardens, members, starting larders, and diplomacy
pub fn init_societies(sim: &mut Sim) {
    let d = def();
    for k in 0..sim.kingdoms.len() {
        let mut members: Vec<usize> = (0..sim.agents.len())
            .filter(|&i| sim.agents[i].has_mind && sim.agents[i].kingdom == Some(k) && sim.agents[i].vitals.health > 0.0)
            .collect();
        if members.is_empty() {
            continue;
        }
        for &i in &members {
            sim.agents[i].prestige = initial_prestige(&sim.agents[i]);
            sim.agents[i].rank = Rank::Member;
        }
        members.sort_by(|&a, &b| sim.agents[b].prestige.cmp(&sim.agents[a].prestige).then(a.cmp(&b)));
        let ruler_idx = members[0];
        sim.agents[ruler_idx].rank = Rank::Ruler;
        sim.kingdoms[k].ruler = Some(sim.agents[ruler_idx].id);
        let adults: Vec<usize> = members
            .iter()
            .copied()
            .skip(1)
            .filter(|&i| sim.agents[i].body.t.stage() != "young")
            .collect();
        let want_wardens = ((adults.len() as f64) * d.warden_share).round().max(if adults.is_empty() { 0.0 } else { 1.0 }) as usize;
        for &i in adults.iter().take(want_wardens) {
            sim.agents[i].rank = Rank::Warden;
        }
    }
    // seed modest starting seat larders on lived-in neighborhoods
    if !sim.spec.bare && sim.layer.animals.len() >= 12 && sim.kingdoms.len() >= 2 {
        for k in 0..sim.kingdoms.len() {
            let members = sim.layer.kingdoms[k].members;
            if members == 0 {
                continue;
            }
            sim.kingdoms[k].stash = (members / 5).clamp(2, 4) as u32;
            sim.kingdoms[k].stash_kcal = 220.0;
        }
    }
    super::diplomacy::init_diplomacy(sim);
}
