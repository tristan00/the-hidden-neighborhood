use crate::geom::{self, Pt};
use crate::kingdom::{
    self, agent_band_group, PartyGroup, CampaignKind, Diplomacy, MoveOrder, QuestKind, Rank,
};
use crate::mind::perceive;
use crate::skills::Skill;
use crate::world::Sim;
use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StartPreset {
    #[default]
    Start,
    Homestead,
    Questing,
    WardenRaid,
    WardenSkirmish,
    Ruler,
}

pub const ALL_NAMES: &[&str] = &[
    "start",
    "homestead",
    "questing",
    "warden_raid",
    "warden_skirmish",
    "ruler",
];

impl StartPreset {
    pub const ALL: [StartPreset; 6] = [
        StartPreset::Start,
        StartPreset::Homestead,
        StartPreset::Questing,
        StartPreset::WardenRaid,
        StartPreset::WardenSkirmish,
        StartPreset::Ruler,
    ];

    pub fn name(self) -> &'static str {
        match self {
            StartPreset::Start => "start",
            StartPreset::Homestead => "homestead",
            StartPreset::Questing => "questing",
            StartPreset::WardenRaid => "warden_raid",
            StartPreset::WardenSkirmish => "warden_skirmish",
            StartPreset::Ruler => "ruler",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            StartPreset::Start => "Fresh Start",
            StartPreset::Homestead => "Homestead",
            StartPreset::Questing => "Questing",
            StartPreset::WardenRaid => "Warden Raid",
            StartPreset::WardenSkirmish => "Warden Skirmish",
            StartPreset::Ruler => "Ruler",
        }
    }

    pub fn parse(s: &str) -> Option<StartPreset> {
        let norm = s.trim().to_ascii_lowercase().replace('-', "_");
        match norm.as_str() {
            "start" => Some(StartPreset::Start),
            "homestead" => Some(StartPreset::Homestead),
            "questing" => Some(StartPreset::Questing),
            "warden_raid" => Some(StartPreset::WardenRaid),
            "warden_skirmish" => Some(StartPreset::WardenSkirmish),
            "ruler" => Some(StartPreset::Ruler),
            _ => None,
        }
    }
}

fn boost_skill(sim: &mut Sim, i: usize, skill: Skill, delta: f64) {
    let cur = sim.agents[i].skills.get(skill);
    sim.agents[i].skills.set(skill, cur + delta);
}

fn place_agent(sim: &mut Sim, i: usize, near: Pt) {
    let t = sim.agents[i].body.t.clone();
    let z0 = sim.solids.ground(near);
    let p = sim.free_spot(near, &t, z0, false);
    let z = sim.solids.floor(p, t.radius, sim.solids.ground(p) + t.step_up, None).0.max(sim.solids.ground(p));
    let a = &mut sim.agents[i];
    a.body.p = p;
    a.body.z = z;
    a.body.vz = 0.0;
    a.body.indoor = None;
    a.body.on = None;
    a.body.mode = crate::body::Mode::Ground;
    a.present = true;
    a.sheltered = false;
    a.mind.react = None;
    a.mind.threat = None;
    a.mind.walker = None;
    a.mind.until = None;
    a.mind.next_think = 0.0;
}

fn has_capturable_den(sim: &Sim, k: usize) -> bool {
    let seat = sim.layer.kingdoms.get(k).and_then(|kg| kg.seat);
    (0..sim.layer.dens.len()).any(|di| Some(di) != seat && kingdom::den_owner(sim, di) == Some(k))
}

fn pick_kingdom_and_target(sim: &Sim, require_skirmish_target: bool) -> Option<(usize, Option<usize>)> {
    if sim.kingdoms.is_empty() {
        return None;
    }
    let living_count = |k: usize| {
        sim.agents
            .iter()
            .enumerate()
            .filter(|&(j, o)| Some(j) != sim.player && o.kingdom == Some(k) && o.vitals.health > 0.0)
            .count()
    };
    let mut best: Option<(usize, usize, Option<usize>)> = None;
    for k in 0..sim.kingdoms.len() {
        let count = living_count(k);
        if count == 0 && sim.layer.kingdoms[k].members == 0 {
            continue;
        }
        let mut nbs = kingdom::neighbors(sim, k);
        if nbs.is_empty() {
            nbs = (0..sim.kingdoms.len())
                .filter(|&j| j != k && (living_count(j) > 0 || sim.layer.kingdoms[j].members > 0))
                .collect();
        }
        let target = if require_skirmish_target {
            nbs.iter().copied().find(|&nb| has_capturable_den(sim, nb))
        } else {
            nbs.first().copied()
        };
        if require_skirmish_target && target.is_none() {
            continue;
        }
        let score = count + if target.is_some() { 100 } else { 0 };
        if best.is_none_or(|(bs, _, _)| score > bs) {
            best = Some((score, k, target));
        }
    }
    best.map(|(_, k, t)| (k, t))
}

fn rouse_kin_band(sim: &mut Sim, k: usize, anchor: Pt, want: usize) -> Vec<u32> {
    let mut heavies: Vec<usize> = Vec::new();
    let mut agiles: Vec<usize> = Vec::new();
    for (j, o) in sim.agents.iter().enumerate() {
        if Some(j) == sim.player || o.kingdom != Some(k) || o.body.t.person || o.vitals.health <= 0.0 {
            continue;
        }
        if agent_band_group(o) == PartyGroup::Heavy {
            heavies.push(j);
        } else {
            agiles.push(j);
        }
    }
    let mut picked: Vec<usize> = Vec::with_capacity(want);
    let mut hi = 0usize;
    let mut ai = 0usize;
    while picked.len() < want && (hi < heavies.len() || ai < agiles.len()) {
        if hi < heavies.len() {
            picked.push(heavies[hi]);
            hi += 1;
        }
        if picked.len() < want && ai < agiles.len() {
            picked.push(agiles[ai]);
            ai += 1;
        }
    }
    let mut ids = Vec::with_capacity(picked.len());
    for (idx, j) in picked.into_iter().enumerate() {
        let ang = (idx as f64) * 1.57 + 0.4;
        let spot = [anchor[0] + ang.cos() * 2.2, anchor[1] + ang.sin() * 2.2];
        sim.agents[j].vitals.health = 1.0;
        sim.agents[j].vitals.stamina = 1.0;
        sim.agents[j].mind.nerve = 1.0;
        place_agent(sim, j, spot);
        ids.push(sim.agents[j].id);
    }
    ids
}

fn ensure_band_campaign(
    sim: &mut Sim,
    p: usize,
    k: usize,
    target: usize,
    kind: CampaignKind,
    staging: Pt,
    kin_ids: &[u32],
) {
    let cid = if let Some(id) = kingdom::start_campaign(sim, p, kind, target) {
        id
    } else {
        let obj = match kind {
            CampaignKind::Skirmish => kingdom::campaign::skirmish_point(sim, k, target, &sim.agents[p].body)
                .or_else(|| sim.kingdom_den(target))
                .unwrap_or(staging),
            CampaignKind::Raid => sim.kingdom_den(target).unwrap_or(staging),
            CampaignKind::Defence => staging,
        };
        let now = sim.now();
        let id = sim.next_campaign_id;
        sim.next_campaign_id += 1;
        let facing = geom::sub(obj, staging);
        let ord = kingdom::GroupOrder::initial(staging, facing, now);
        sim.campaigns.push(kingdom::Campaign {
            id,
            kind,
            attacker: k,
            target_kingdom: target,
            leader: sim.agents[p].id,
            members: vec![sim.agents[p].id],
            objective: obj,
            phase: kingdom::CampaignPhase::Advancing,
            started_at: now,
            expires_at: now + kingdom::def().campaign_duration_s,
            progress: 0.0,
            loot: 0,
            player_joined: true,
            heavy_order: ord,
            agile_order: ord,
        });
        if kind == CampaignKind::Skirmish {
            kingdom::raise_defence(sim, target, k, obj);
        }
        id
    };
    let now = sim.now();
    let p_pos = sim.agents[p].body.p;
    let p_yaw = sim.agents[p].body.yaw;
    if let Some(c) = sim.campaigns.iter_mut().find(|c| c.id == cid) {
        c.leader = sim.agents[p].id;
        c.player_joined = true;
        for &kid in kin_ids {
            if !c.members.contains(&kid) {
                c.members.push(kid);
            }
        }
        c.set_move(PartyGroup::All, MoveOrder::Follow, p_pos, geom::heading(p_yaw), now);
    }
}

pub fn apply(sim: &mut Sim, preset: StartPreset) -> Result<()> {
    let Some(p) = sim.player else {
        if preset == StartPreset::Start {
            return Ok(());
        }
        bail!("preset {} requires a player in spec", preset.name());
    };
    let kd = kingdom::def();
    match preset {
        StartPreset::Start => {
            sim.agents[p].kingdom = None;
            sim.agents[p].rank = Rank::Independent;
            sim.agents[p].den = None;
            sim.agents[p].dens.clear();
            sim.player_home_den = None;
        }
        StartPreset::Homestead => {
            sim.agents[p].kingdom = None;
            sim.agents[p].rank = Rank::Independent;
            let cur_p = sim.agents[p].body.p;
            let sp = sim.agents[p].body.t.kind.clone();
            if let Some((d_idx, _)) = kingdom::nearest_vacant_den(sim, cur_p, &sp, f64::INFINITY) {
                if let Some(spot) = sim.den_spot(d_idx) {
                    place_agent(sim, p, spot);
                    let _ = kingdom::claim_den(sim, p);
                }
            }
            boost_skill(sim, p, Skill::Foraging, 15.0);
            boost_skill(sim, p, Skill::Construction, 15.0);
            if let Some((k, _)) = pick_kingdom_and_target(sim, false) {
                if sim.kingdoms[k].stash >= kingdom::max_stash(sim, k) {
                    sim.kingdoms[k].stash = sim.kingdoms[k].stash.saturating_sub(2);
                }
            }
        }
        StartPreset::Questing => {
            boost_skill(sim, p, Skill::Athletics, 10.0);
            boost_skill(sim, p, Skill::Foraging, 10.0);
            boost_skill(sim, p, Skill::Stealth, 10.0);
            if let Some((k, _)) = pick_kingdom_and_target(sim, false) {
                sim.discover_kingdom(k);
                sim.completed_kingdom_quests.insert(k);
                kingdom::award_cred(sim, k, kd.join_cred);
                let _ = kingdom::join_kingdom(sim, p, k);
                if let Some(seat) = sim.kingdom_den(k) {
                    place_agent(sim, p, seat);
                }
                let offered = kingdom::offered_quests_for(sim, k);
                let pick = offered
                    .iter()
                    .find(|q| q.kind == QuestKind::SurveyVacantDen)
                    .or_else(|| offered.iter().find(|q| q.kind == QuestKind::ScoutBorder))
                    .or_else(|| offered.first())
                    .cloned();
                if let Some(q) = pick {
                    sim.active_quest = Some(q);
                }
            }
        }
        StartPreset::WardenRaid => {
            let Some((k, Some(target))) = pick_kingdom_and_target(sim, false) else {
                bail!("warden_raid requires at least 2 kingdoms");
            };
            sim.discover_kingdom(k);
            sim.completed_kingdom_quests.insert(k);
            kingdom::award_cred(sim, k, kd.warden_cred);
            let _ = kingdom::join_kingdom(sim, p, k);
            boost_skill(sim, p, Skill::Combat, 12.0);
            boost_skill(sim, p, Skill::Athletics, 12.0);
            boost_skill(sim, p, Skill::Stealth, 12.0);
            if kingdom::diplomacy_of(sim, k, target) == Diplomacy::Peace {
                kingdom::set_diplomacy(sim, k, target, Diplomacy::Tense);
            }
            sim.discover_kingdom(target);
            sim.kingdoms[target].stash = sim.kingdoms[target].stash.max(4);
            sim.kingdoms[target].stash_kcal = 220.0;
            let sa = sim.kingdom_den(k).unwrap_or(sim.agents[p].body.p);
            let sb = sim.kingdom_den(target).unwrap_or(sa);
            let staging = geom::lerp(sa, sb, 0.35);
            place_agent(sim, p, staging);
            let actual = sim.agents[p].body.p;
            sim.agents[p].body.yaw = geom::yaw_of(geom::sub(sb, actual));
            let kin = rouse_kin_band(sim, k, actual, 4);
            ensure_band_campaign(sim, p, k, target, CampaignKind::Raid, actual, &kin);
        }
        StartPreset::WardenSkirmish => {
            let Some((k, Some(target))) = pick_kingdom_and_target(sim, true) else {
                bail!("warden_skirmish requires a rival kingdom with a frontier den");
            };
            sim.discover_kingdom(k);
            sim.completed_kingdom_quests.insert(k);
            kingdom::award_cred(sim, k, kd.warden_cred);
            let _ = kingdom::join_kingdom(sim, p, k);
            boost_skill(sim, p, Skill::Combat, 12.0);
            boost_skill(sim, p, Skill::Athletics, 12.0);
            boost_skill(sim, p, Skill::Strength, 12.0);
            kingdom::set_diplomacy(sim, k, target, Diplomacy::War);
            sim.discover_kingdom(target);
            let sa = sim.kingdom_den(k).unwrap_or(sim.agents[p].body.p);
            let obj = kingdom::campaign::skirmish_point(sim, k, target, &sim.agents[p].body)
                .or_else(|| sim.kingdom_den(target))
                .unwrap_or(sa);
            let back = geom::norm(geom::sub(sa, obj));
            let staging = geom::add(obj, geom::mul(back, 12.0));
            place_agent(sim, p, staging);
            let actual = sim.agents[p].body.p;
            sim.agents[p].body.yaw = geom::yaw_of(geom::sub(obj, actual));
            let kin = rouse_kin_band(sim, k, actual, 4);
            ensure_band_campaign(sim, p, k, target, CampaignKind::Skirmish, actual, &kin);
        }
        StartPreset::Ruler => {
            let Some((k, _)) = pick_kingdom_and_target(sim, false) else {
                bail!("ruler preset requires at least 1 kingdom");
            };
            sim.discover_kingdom(k);
            sim.completed_kingdom_quests.insert(k);
            kingdom::award_cred(sim, k, kd.ruler_cred);
            let _ = kingdom::join_kingdom(sim, p, k);
            boost_skill(sim, p, Skill::Combat, 15.0);
            boost_skill(sim, p, Skill::Construction, 15.0);
            boost_skill(sim, p, Skill::Foraging, 10.0);
            boost_skill(sim, p, Skill::Athletics, 10.0);
            sim.kingdoms[k].stash = sim.kingdoms[k].stash.max(6);
            sim.kingdoms[k].stash_kcal = 220.0;
            let nbs = kingdom::neighbors(sim, k);
            for (idx, &nb) in nbs.iter().enumerate() {
                sim.kingdoms[nb].stash = sim.kingdoms[nb].stash.max(3);
                sim.kingdoms[nb].stash_kcal = 220.0;
                let want = match idx {
                    0 if nbs.len() >= 2 => Diplomacy::War,
                    0 | 1 => Diplomacy::Tense,
                    _ => Diplomacy::Peace,
                };
                kingdom::set_diplomacy(sim, k, nb, want);
            }
            if let Some(seat) = sim.kingdom_den(k) {
                place_agent(sim, p, seat);
                let actual = sim.agents[p].body.p;
                let _ = rouse_kin_band(sim, k, actual, 3);
            }
        }
    }
    sim.agent_index = Some(perceive::AgentIndex::build(&sim.agents, 24.0, sim.map.meta.half_size, sim.map.buildings.len()));
    Ok(())
}
