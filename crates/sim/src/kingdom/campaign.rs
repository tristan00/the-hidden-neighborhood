//! Physical military campaigns led across the neighborhood by a Ruler or Warden with 2–5 awake
//! kin:
//! 1. **Border Skirmish** (`War` required): contests a border strip; victor shifts the border
//!    slightly and transfers dens in that strip.
//! 2. **Stash Raid** (`Tense` or `War`): sneaks to a rival seat larder, grabs portions, and
//!    carries them home.
//! 3. **Defence** (automatic): raised when a rival Skirmish or Raid targets a kingdom; rallies
//!    defenders to intercept and repel the incoming band.

use super::diplomacy::{self, Diplomacy};
use super::social::{self, Rank};
use super::{border_samples, chronicle, def, effective_mass, is_asleep, name_of, ruler_of};
use crate::geom::{self, Pt};
use crate::replay::rng::Rng;
use crate::world::Sim;
use serde::{Deserialize, Serialize};

/// the 3 simple physical military campaign types
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CampaignKind {
    Skirmish,
    Raid,
    Defence,
}

impl CampaignKind {
    pub fn name(self) -> &'static str {
        match self {
            CampaignKind::Skirmish => "skirmish",
            CampaignKind::Raid => "raid",
            CampaignKind::Defence => "defence",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            CampaignKind::Skirmish => "Border Skirmish",
            CampaignKind::Raid => "Stash Raid",
            CampaignKind::Defence => "Defence",
        }
    }

    pub fn parse(s: &str) -> Option<CampaignKind> {
        match s {
            "skirmish" => Some(CampaignKind::Skirmish),
            "raid" => Some(CampaignKind::Raid),
            "defence" | "defense" => Some(CampaignKind::Defence),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CampaignPhase {
    Advancing,
    Contesting,
    Returning,
}

/// a physical band of 2–5 awake kin marching to contest a border, raid a larder, or defend turf
#[derive(Clone, Debug, Serialize)]
pub struct Campaign {
    pub id: u32,
    pub kind: CampaignKind,
    /// kingdom running this band (for Defence, the defending kingdom)
    pub attacker: usize,
    /// rival kingdom targeted (for Defence, the invading kingdom)
    pub target_kingdom: usize,
    pub leader: u32,
    pub members: Vec<u32>,
    pub objective: Pt,
    pub phase: CampaignPhase,
    pub started_at: f64,
    pub expires_at: f64,
    /// skirmish contest progress in [-1.0, 1.0]: +1 attacker wins, -1 defender repels
    pub progress: f64,
    pub loot: u32,
    pub player_joined: bool,
}

/// a border strip won in a physical Border Skirmish, shifting local territory control from `loser` to `winner`
#[derive(Clone, Debug, Serialize)]
pub struct BorderShift {
    pub winner: usize,
    pub loser: usize,
    pub center: Pt,
    pub radius: f64,
}

/// active campaign that agent `agent_id` is currently marching in, if any
pub fn active_for_agent(sim: &Sim, agent_id: u32) -> Option<&Campaign> {
    sim.campaigns.iter().find(|c| c.members.contains(&agent_id))
}

/// movement target for an AI member of an active campaign
pub fn campaign_target_for(sim: &Sim, i: usize) -> Option<Pt> {
    let a = &sim.agents[i];
    let c = active_for_agent(sim, a.id)?;
    match (c.kind, c.phase) {
        (CampaignKind::Raid, CampaignPhase::Returning) => sim.kingdom_seat(c.attacker),
        (CampaignKind::Raid, _) if a.cargo > 0 => sim.kingdom_seat(c.attacker),
        _ => Some(c.objective),
    }
}

/// whether agent `i` can start an offensive `Skirmish` or `Raid` campaign against `target`
pub fn can_start(sim: &Sim, i: usize, kind: CampaignKind, target: usize) -> bool {
    if kind == CampaignKind::Defence {
        return false;
    }
    let a = &sim.agents[i];
    let Some(k) = a.kingdom.filter(|&k| k < sim.kingdoms.len()) else { return false };
    if target >= sim.kingdoms.len() || target == k || sim.layer.kingdoms[target].members == 0 {
        return false;
    }
    if !matches!(a.rank, Rank::Warden | Rank::Ruler) {
        return false;
    }
    let dip = diplomacy::get(sim, k, target);
    let allowed = match kind {
        CampaignKind::Skirmish => dip.allows_skirmish(),
        CampaignKind::Raid => dip.allows_raid(),
        CampaignKind::Defence => false,
    };
    if !allowed {
        return false;
    }
    if kind == CampaignKind::Raid && sim.kingdoms[target].stash == 0 {
        return false;
    }
    // at most one active offensive campaign per kingdom at a time
    !sim.campaigns.iter().any(|c| c.attacker == k && c.kind != CampaignKind::Defence)
}

/// pick a reachable border strip midpoint between kingdoms `a` and `b` for a Border Skirmish
pub fn skirmish_point(sim: &Sim, a: usize, b: usize, body: &crate::body::Body) -> Option<Pt> {
    let sb = sim.kingdom_seat(b)?;
    let samples = border_samples(sim, a, body);
    // prefer frontier sample closest to `b`'s seat
    if let Some((_, pt)) = samples
        .iter()
        .filter(|(faces, _)| *faces)
        .min_by(|x, y| geom::dist(x.1, sb).total_cmp(&geom::dist(y.1, sb)))
    {
        return Some(*pt);
    }
    if let Some((_, pt)) = samples
        .iter()
        .min_by(|x, y| geom::dist(x.1, sb).total_cmp(&geom::dist(y.1, sb)))
    {
        return Some(*pt);
    }
    let sa = sim.kingdom_seat(a)?;
    let mid = geom::lerp(sa, sb, 0.5);
    Some(sim.nav.as_ref().and_then(|n| n.snap(body, mid)).unwrap_or(mid))
}

/// recruit 2–5 awake kin from kingdom `k` (always including `leader_idx` if present)
fn recruit_band(sim: &Sim, k: usize, leader_idx: usize, objective: Pt) -> Vec<u32> {
    let d = def();
    let mut members = vec![sim.agents[leader_idx].id];
    let mut cands: Vec<(u8, f64, u32)> = sim
        .agents
        .iter()
        .enumerate()
        .filter(|&(j, o)| {
            j != leader_idx
                && Some(j) != sim.player
                && o.present
                && !o.sheltered
                && !is_asleep(sim, j)
                && o.vitals.health > 0.35
                && o.kingdom == Some(k)
                && !sim.campaigns.iter().any(|c| c.members.contains(&o.id))
        })
        .map(|(_, o)| {
            let prio = match o.rank {
                Rank::Ruler => 0,
                Rank::Warden => 1,
                _ => 2,
            };
            (prio, geom::dist(o.body.p, objective), o.id)
        })
        .collect();
    cands.sort_by(|x, y| x.0.cmp(&y.0).then(x.1.total_cmp(&y.1)).then(x.2.cmp(&y.2)));
    for (_, _, id) in cands.into_iter().take(d.campaign_max_band.saturating_sub(1)) {
        members.push(id);
    }
    members
}

/// launch a Border Skirmish or Stash Raid led by `leader_idx` against `target`
pub fn start_campaign(sim: &mut Sim, leader_idx: usize, kind: CampaignKind, target: usize) -> Option<u32> {
    if !can_start(sim, leader_idx, kind, target) {
        return None;
    }
    let attacker = sim.agents[leader_idx].kingdom?;
    let leader_body = sim.agents[leader_idx].body.clone();
    let objective = match kind {
        CampaignKind::Skirmish => skirmish_point(sim, attacker, target, &leader_body)?,
        CampaignKind::Raid => sim.kingdom_seat(target)?,
        CampaignKind::Defence => return None,
    };
    let members = recruit_band(sim, attacker, leader_idx, objective);
    let is_player_led = Some(leader_idx) == sim.player;
    if !is_player_led && members.len() < def().campaign_min_band {
        return None;
    }
    let now = sim.now();
    let id = sim.next_campaign_id;
    sim.next_campaign_id += 1;
    let leader_id = sim.agents[leader_idx].id;
    let leader_name = sim.agents[leader_idx].name.clone();
    let count = members.len();
    sim.campaigns.push(Campaign {
        id,
        kind,
        attacker,
        target_kingdom: target,
        leader: leader_id,
        members,
        objective,
        phase: CampaignPhase::Advancing,
        started_at: now,
        expires_at: now + def().campaign_duration_s,
        progress: 0.0,
        loot: 0,
        player_joined: is_player_led,
    });
    sim.kingdoms[attacker].last_campaign_at = Some(now);
    let an = name_of(&sim.layer, attacker).to_string();
    let tn = name_of(&sim.layer, target).to_string();
    let msg = match kind {
        CampaignKind::Skirmish => format!(
            "{} a border skirmish for {an} against {tn} ({count} strong)",
            crate::act::actor_verb(&leader_name, "lead", "leads")
        ),
        CampaignKind::Raid => format!(
            "{} a stash raid for {an} on {tn}'s larder ({count} strong)",
            crate::act::actor_verb(&leader_name, "lead", "leads")
        ),
        CampaignKind::Defence => String::new(),
    };
    chronicle(sim, "campaign", msg);
    // alert defending kingdom immediately if the skirmish is on its border
    if kind == CampaignKind::Skirmish {
        raise_defence(sim, target, attacker, objective);
    }
    Some(id)
}

/// automatically rally a Defence band for `defender_k` against an incoming `invading_k` Skirmish or Raid
pub fn raise_defence(sim: &mut Sim, defender_k: usize, invading_k: usize, objective: Pt) -> Option<u32> {
    if defender_k >= sim.kingdoms.len() || invading_k >= sim.kingdoms.len() {
        return None;
    }
    if sim
        .campaigns
        .iter()
        .any(|c| c.kind == CampaignKind::Defence && c.attacker == defender_k && c.target_kingdom == invading_k)
    {
        return None;
    }
    // pick an awake ruler, warden, or healthy member of `defender_k` to rally the defence
    let leader_idx = ruler_of(sim, defender_k)
        .filter(|r| r.present && !r.sheltered && !is_asleep(sim, r.id as usize) && Some(r.id as usize) != sim.player)
        .map(|r| r.id as usize)
        .or_else(|| {
            sim.agents
                .iter()
                .enumerate()
                .filter(|&(j, o)| {
                    Some(j) != sim.player
                        && o.present
                        && !o.sheltered
                        && !is_asleep(sim, j)
                        && o.vitals.health > 0.35
                        && o.kingdom == Some(defender_k)
                })
                .min_by(|(_, a), (_, b)| {
                    b.rank
                        .cmp(&a.rank)
                        .then(geom::dist(a.body.p, objective).total_cmp(&geom::dist(b.body.p, objective)))
                })
                .map(|(j, _)| j)
        })?;
    let members = recruit_band(sim, defender_k, leader_idx, objective);
    let now = sim.now();
    let id = sim.next_campaign_id;
    sim.next_campaign_id += 1;
    let leader_id = sim.agents[leader_idx].id;
    let leader_name = sim.agents[leader_idx].name.clone();
    let count = members.len();
    sim.campaigns.push(Campaign {
        id,
        kind: CampaignKind::Defence,
        attacker: defender_k,
        target_kingdom: invading_k,
        leader: leader_id,
        members,
        objective,
        phase: CampaignPhase::Advancing,
        started_at: now,
        expires_at: now + def().campaign_duration_s,
        progress: 0.0,
        loot: 0,
        player_joined: false,
    });
    let dn = name_of(&sim.layer, defender_k).to_string();
    let inv = name_of(&sim.layer, invading_k).to_string();
    chronicle(sim, "defence", format!("{leader_name} rallies {dn} to repel {inv} ({count} defenders)"));
    Some(id)
}

/// whether agent `i` (the player) can join campaign `campaign_id`
pub fn can_join_campaign(sim: &Sim, i: usize, campaign_id: u32) -> bool {
    let a = &sim.agents[i];
    if a.body.t.person {
        return false;
    }
    let Some(c) = sim.campaigns.iter().find(|c| c.id == campaign_id) else { return false };
    if c.members.contains(&a.id) {
        return false;
    }
    if social::is_exiled(sim, c.attacker) {
        return false;
    }
    match a.kingdom {
        Some(k) => k == c.attacker,
        None => true, // Independents can aid any non-exiled kingdom's campaign to earn cred & trust!
    }
}

/// player joins an active campaign (Skirmish, Raid, or Defence)
pub fn join_campaign(sim: &mut Sim, i: usize, campaign_id: u32) -> bool {
    if !can_join_campaign(sim, i, campaign_id) {
        return false;
    }
    let aid = sim.agents[i].id;
    let Some(pos) = sim.campaigns.iter().position(|c| c.id == campaign_id) else { return false };
    sim.campaigns[pos].members.push(aid);
    if Some(i) == sim.player {
        sim.campaigns[pos].player_joined = true;
    }
    let k = sim.campaigns[pos].attacker;
    let kind_lbl = sim.campaigns[pos].kind.label();
    let leader_id = sim.campaigns[pos].leader;
    if Some(i) == sim.player {
        social::award_cred(sim, k, def().cred_campaign_join);
    }
    social::adjust_trust(sim, leader_id as usize, aid, def().greet_trust_gain * 0.5);
    let aname = sim.agents[i].name.clone();
    let kname = name_of(&sim.layer, k).to_string();
    chronicle(
        sim,
        "campaign",
        format!("{} {kname}'s {kind_lbl}", crate::act::actor_verb(&aname, "join", "joins")),
    );
    true
}

/// apply a won Border Skirmish: shift the border around `center` from `loser` to `winner` and
/// transfer non-seat dens inside the captured strip to `winner`
pub fn apply_border_shift(sim: &mut Sim, winner: usize, loser: usize, center: Pt) -> usize {
    let radius = def().skirmish_strip_m;
    sim.border_shifts.push(BorderShift { winner, loser, center, radius });
    sim.territory_rev = sim.territory_rev.wrapping_add(1);
    let loser_seat = sim.layer.kingdoms.get(loser).and_then(|kg| kg.seat);
    let r2 = radius * radius;
    let mut transferred = 0usize;
    for d_idx in 0..sim.layer.dens.len() {
        if Some(d_idx) == loser_seat {
            continue;
        }
        if sim.den_owners.get(d_idx).copied().flatten() != Some(loser) {
            continue;
        }
        let spot = sim.den_spot(d_idx).unwrap_or(sim.layer.dens[d_idx].p);
        let dx = spot[0] - center[0];
        let dy = spot[1] - center[1];
        if dx * dx + dy * dy <= r2 {
            if let Some(slot) = sim.den_owners.get_mut(d_idx) {
                *slot = Some(winner);
            }
            transferred += 1;
            // re-home any loser agent that relied on this transferred den onto another remaining den
            let fallback_den = loser_seat.or_else(|| {
                (0..sim.layer.dens.len()).find(|&di| sim.den_owners.get(di).copied().flatten() == Some(loser))
            });
            let player_id = sim.player.map(|p| sim.agents[p].id);
            for a in &mut sim.agents {
                if a.kingdom == Some(loser) {
                    a.dens.retain(|&di| di != d_idx);
                    if a.den == Some(d_idx) {
                        a.den = a.dens.first().copied().or(fallback_den);
                    }
                } else if a.kingdom == Some(winner) && Some(a.id) == player_id && !a.dens.contains(&d_idx) {
                    a.dens.push(d_idx);
                }
            }
        }
    }
    let wn = name_of(&sim.layer, winner).to_string();
    let ln = name_of(&sim.layer, loser).to_string();
    let den_note = match transferred {
        0 => String::new(),
        1 => " and claims 1 den".into(),
        n => format!(" and claims {n} dens"),
    };
    chronicle(sim, "border", format!("{wn} pushes back {ln}'s border{den_note}"));
    transferred
}

/// notify active Raid campaign when an agent grabs loot from `rival`'s seat larder
pub fn on_raid_loot(sim: &mut Sim, agent_idx: usize, rival: usize) {
    let aid = sim.agents[agent_idx].id;
    let mut hit: Option<(usize, Pt)> = None;
    for c in &mut sim.campaigns {
        if c.kind == CampaignKind::Raid && c.target_kingdom == rival && c.members.contains(&aid) {
            c.loot += 1;
            c.phase = CampaignPhase::Returning;
            hit.get_or_insert((c.attacker, c.objective));
        }
    }
    if let Some((atk, seat)) = hit {
        raise_defence(sim, rival, atk, seat);
    }
}

fn close_defence(sim: &mut Sim, defender_k: usize, invading_k: usize) {
    sim.campaigns
        .retain(|d| !(d.kind == CampaignKind::Defence && d.attacker == defender_k && d.target_kingdom == invading_k));
}

/// notify active Raid campaign when a raider delivers loot back to their own kingdom's seat larder
pub fn on_raid_delivered(sim: &mut Sim, agent_idx: usize, k: usize) {
    let aid = sim.agents[agent_idx].id;
    let won = sim
        .campaigns
        .iter()
        .position(|c| c.kind == CampaignKind::Raid && c.attacker == k && c.members.contains(&aid) && c.loot > 0);
    if let Some(pos) = won {
        let c = sim.campaigns.remove(pos);
        finish_campaign_victory(sim, &c);
        close_defence(sim, c.target_kingdom, c.attacker);
    }
}

fn finish_campaign_victory(sim: &mut Sim, c: &Campaign) {
    let d = def();
    let an = name_of(&sim.layer, c.attacker).to_string();
    let tn = name_of(&sim.layer, c.target_kingdom).to_string();
    match c.kind {
        CampaignKind::Skirmish => {
            sim.kingdoms[c.attacker].skirmishes += 1;
            apply_border_shift(sim, c.attacker, c.target_kingdom, c.objective);
        }
        CampaignKind::Raid => {
            chronicle(sim, "raid", format!("{an}'s raid returns with loot from {tn}'s larder"));
        }
        CampaignKind::Defence => {
            chronicle(sim, "defence", format!("{an}'s defenders repel {tn}"));
        }
    }
    for &mid in &c.members {
        let idx = mid as usize;
        if idx < sim.agents.len() && sim.agents[idx].vitals.health > 0.0 {
            if Some(idx) == sim.player {
                social::award_cred(sim, c.attacker, d.cred_campaign_win);
                for &ally in &c.members {
                    if ally != mid {
                        social::adjust_trust(sim, ally as usize, mid, d.greet_trust_gain);
                    }
                }
            } else {
                social::award_prestige(sim, idx, 3);
            }
        }
    }
}

/// step all active campaigns (contesting, defence alerts, resolutions) and launch autonomous AI campaigns
pub fn step_campaigns(sim: &mut Sim) {
    let now = sim.now();
    let d = def();
    if now < sim.next_campaign_tick {
        return;
    }
    let dt = d.campaign_tick_s;
    sim.next_campaign_tick = now + dt;

    let obj_r2 = d.campaign_objective_m * d.campaign_objective_m;
    let mut to_resolve: Vec<(usize, bool)> = Vec::new(); // (idx, attacker_won)
    let mut need_defence: Vec<(usize, usize, Pt)> = Vec::new();

    let mut campaigns = std::mem::take(&mut sim.campaigns);
    let offensive_pairs: Vec<(usize, usize)> = campaigns
        .iter()
        .filter(|c| c.kind != CampaignKind::Defence)
        .map(|c| (c.attacker, c.target_kingdom))
        .collect();
    for (idx, c) in campaigns.iter_mut().enumerate() {
        // prune fallen or absent members
        c.members.retain(|&id| {
            sim.agents
                .get(id as usize)
                .is_some_and(|a| a.present && a.vitals.health > 0.0)
        });
        if c.members.is_empty() || now >= c.expires_at {
            to_resolve.push((idx, false));
            continue;
        }
        let attackers_at: f64 = c
            .members
            .iter()
            .filter_map(|&id| {
                let a = sim.agents.get(id as usize)?;
                let dx = a.body.p[0] - c.objective[0];
                let dy = a.body.p[1] - c.objective[1];
                (dx * dx + dy * dy <= obj_r2 && a.mind.threat.is_none()).then_some(effective_mass(sim, id as usize))
            })
            .sum();

        match c.kind {
            CampaignKind::Skirmish => {
                let defenders_at: f64 = sim
                    .agents
                    .iter()
                    .enumerate()
                    .filter(|&(_, o)| {
                        o.present
                            && !o.sheltered
                            && o.vitals.health > 0.0
                            && o.kingdom == Some(c.target_kingdom)
                            && o.mind.threat.is_none()
                            && {
                                let dx = o.body.p[0] - c.objective[0];
                                let dy = o.body.p[1] - c.objective[1];
                                dx * dx + dy * dy <= obj_r2
                            }
                    })
                    .map(|(j, _)| effective_mass(sim, j))
                    .sum();
                if attackers_at > 0.0 {
                    c.phase = CampaignPhase::Contesting;
                    need_defence.push((c.target_kingdom, c.attacker, c.objective));
                }
                if c.phase == CampaignPhase::Contesting {
                    let step = dt / d.skirmish_win_s.max(1.0);
                    if attackers_at > defenders_at * 1.05 {
                        c.progress = (c.progress + step).min(1.0);
                    } else if defenders_at > attackers_at * 1.05 {
                        c.progress = (c.progress - step).max(-1.0);
                    }
                    if c.progress >= 1.0 {
                        to_resolve.push((idx, true));
                    } else if c.progress <= -1.0 {
                        to_resolve.push((idx, false));
                    }
                }
            }
            CampaignKind::Raid => {
                if c.phase == CampaignPhase::Advancing && attackers_at > 0.0 {
                    c.phase = CampaignPhase::Contesting;
                    need_defence.push((c.target_kingdom, c.attacker, c.objective));
                }
                if c.phase == CampaignPhase::Contesting && sim.kingdoms[c.target_kingdom].stash == 0 && c.loot == 0 {
                    to_resolve.push((idx, false));
                }
            }
            CampaignKind::Defence => {
                let inv_alive = offensive_pairs.iter().any(|&(atk, tgt)| atk == c.target_kingdom && tgt == c.attacker);
                if !inv_alive {
                    to_resolve.push((idx, true));
                }
            }
        }
    }
    sim.campaigns = campaigns;

    for (def_k, inv_k, obj) in need_defence {
        raise_defence(sim, def_k, inv_k, obj);
    }

    // resolve finished campaigns in reverse index order
    to_resolve.sort_by(|a, b| b.0.cmp(&a.0));
    to_resolve.dedup_by_key(|x| x.0);
    for (idx, won) in to_resolve {
        if idx >= sim.campaigns.len() {
            continue;
        }
        let c = sim.campaigns.remove(idx);
        if won {
            finish_campaign_victory(sim, &c);
            if c.kind != CampaignKind::Defence {
                close_defence(sim, c.target_kingdom, c.attacker);
            }
        } else if c.kind != CampaignKind::Defence {
            // attackers repelled -> defender wins!
            if let Some(def_pos) = sim
                .campaigns
                .iter()
                .position(|o| o.kind == CampaignKind::Defence && o.attacker == c.target_kingdom && o.target_kingdom == c.attacker)
            {
                let dc = sim.campaigns.remove(def_pos);
                finish_campaign_victory(sim, &dc);
            } else {
                let an = name_of(&sim.layer, c.attacker).to_string();
                let tn = name_of(&sim.layer, c.target_kingdom).to_string();
                chronicle(sim, "campaign", format!("{an}'s {} against {tn} breaks off", c.kind.name()));
            }
        }
    }

    // autonomous AI campaign launcher on populated neighborhoods (War -> Skirmish/Raid, Tense -> Raid)
    if sim.spec.bare || sim.kingdoms.len() < 2 || sim.campaigns.len() >= 4 {
        return;
    }
    let player_id = sim.player.map(|i| sim.agents[i].id);
    let mut rng = Rng::new(sim.spec.seed).fork(sim.clock.tick ^ 0xCA11_0003);
    for k in 0..sim.kingdoms.len() {
        if sim.campaigns.len() >= 4 {
            break;
        }
        if sim.kingdoms[k].last_campaign_at.is_some_and(|t| now - t < d.campaign_cooldown_s) {
            continue;
        }
        if sim.campaigns.iter().any(|c| c.attacker == k && c.kind != CampaignKind::Defence) {
            continue;
        }
        // pick an awake AI ruler or warden in kingdom `k`
        let leader = sim
            .agents
            .iter()
            .enumerate()
            .find(|&(j, o)| {
                Some(o.id) != player_id
                    && o.present
                    && !o.sheltered
                    && !is_asleep(sim, j)
                    && o.vitals.health > 0.5
                    && o.kingdom == Some(k)
                    && matches!(o.rank, Rank::Ruler | Rank::Warden)
            })
            .map(|(j, _)| j);
        let Some(leader_idx) = leader else { continue };
        let nbs = diplomacy::neighbors(sim, k);
        let hostile: Vec<(usize, Diplomacy)> = nbs
            .into_iter()
            .filter_map(|t| {
                let dip = diplomacy::get(sim, k, t);
                (dip != Diplomacy::Peace).then_some((t, dip))
            })
            .collect();
        if hostile.is_empty() {
            continue;
        }
        let (target, dip) = hostile[rng.below(hostile.len())];
        let kind = if dip == Diplomacy::War && (sim.kingdoms[target].stash == 0 || rng.chance(0.6)) {
            CampaignKind::Skirmish
        } else {
            CampaignKind::Raid
        };
        if can_start(sim, leader_idx, kind, target) && rng.chance(0.35) {
            start_campaign(sim, leader_idx, kind, target);
        }
    }
}
