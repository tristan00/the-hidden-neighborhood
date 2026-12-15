//! Minimal grounded starter quest set offered by a kingdom's ruler or wardens, open to both
//! Independents and members across competing kingdoms:
//! - `StockLarder`: bring food to the kingdom's seat larder
//! - `ScoutBorder`: scout a neighboring rival's border or seat
//! - `DriveOffTrespasser`: drive off a rival or prowling pet near the kingdom's turf
//! Completing a quest awards kingdom cred + personal trust with the giver and ruler.

use super::diplomacy;
use super::social::{self, Rank};
use super::{chronicle, controller_at, def, name_of, ruler_of};
use crate::geom::{self, Pt};
use crate::world::Sim;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuestKind {
    StockLarder,
    ScoutBorder,
    DriveOffTrespasser,
}

#[derive(Clone, Debug, Serialize)]
pub struct Quest {
    pub kingdom: usize,
    pub giver_id: u32,
    pub giver_name: String,
    pub kind: QuestKind,
    pub target_kingdom: Option<usize>,
    pub target_point: Option<Pt>,
    pub description: String,
    pub progress: u32,
    pub goal: u32,
}

/// find an active ruler or warden in kingdom `k` who can offer a favor
pub fn quest_giver_in(sim: &Sim, k: usize) -> Option<(u32, String)> {
    if let Some(r) = ruler_of(sim, k) {
        if Some(r.id as usize) != sim.player {
            return Some((r.id, r.name.clone()));
        }
    }
    sim.agents
        .iter()
        .enumerate()
        .find(|&(j, o)| Some(j) != sim.player && o.kingdom == Some(k) && o.vitals.health > 0.0 && matches!(o.rank, Rank::Ruler | Rank::Warden))
        .map(|(_, o)| (o.id, o.name.clone()))
}

/// deterministic rotating starter quest currently offered by kingdom `k`'s ruler or wardens
pub fn offered_for(sim: &Sim, k: usize) -> Option<Quest> {
    if k >= sim.kingdoms.len() || social::is_exiled(sim, k) {
        return None;
    }
    let (giver_id, giver_name) = quest_giver_in(sim, k)?;
    let kname = name_of(&sim.layer, k).to_string();
    let nbs = diplomacy::neighbors(sim, k);
    let cycle = (sim.quests_completed as usize + k) % 3;
    match cycle {
        0 => Some(Quest {
            kingdom: k,
            giver_id,
            giver_name,
            kind: QuestKind::StockLarder,
            target_kingdom: None,
            target_point: sim.kingdom_seat(k),
            description: format!("Stash a portion of food at {kname}'s seat larder"),
            progress: 0,
            goal: 1,
        }),
        1 if !nbs.is_empty() => {
            let rival = nbs[sim.quests_completed as usize % nbs.len()];
            let rname = name_of(&sim.layer, rival).to_string();
            let target_pt = sim.kingdom_seat(rival);
            Some(Quest {
                kingdom: k,
                giver_id,
                giver_name,
                kind: QuestKind::ScoutBorder,
                target_kingdom: Some(rival),
                target_point: target_pt,
                description: format!("Scout {rname}'s seat for {kname}"),
                progress: 0,
                goal: 1,
            })
        }
        _ => Some(Quest {
            kingdom: k,
            giver_id,
            giver_name,
            kind: QuestKind::DriveOffTrespasser,
            target_kingdom: nbs.first().copied(),
            target_point: sim.kingdom_seat(k),
            description: format!("Drive off a rival or prowling pet near {kname}"),
            progress: 0,
            goal: 1,
        }),
    }
}

/// accept the starter quest offered by kingdom `k`
pub fn accept_quest(sim: &mut Sim, i: usize, k: usize) -> bool {
    if Some(i) != sim.player || sim.agents[i].body.t.person {
        return false;
    }
    if sim.active_quest.as_ref().is_some_and(|q| q.kingdom == k) {
        return false;
    }
    let Some(q) = offered_for(sim, k) else { return false };
    let desc = q.description.clone();
    let giver = q.giver_name.clone();
    sim.active_quest = Some(q);
    sim.note(format!("{giver} asks a favor: {desc}"));
    true
}

/// advance `StockLarder` when the player stashes food into kingdom `k`'s larder
pub fn on_larder_stashed(sim: &mut Sim, i: usize, k: usize) {
    if Some(i) != sim.player {
        return;
    }
    let done = if let Some(q) = sim.active_quest.as_mut() {
        if q.kind == QuestKind::StockLarder && q.kingdom == k {
            q.progress += 1;
            q.progress >= q.goal
        } else {
            false
        }
    } else {
        false
    };
    if done {
        complete_quest(sim);
    }
}

/// advance `DriveOffTrespasser` when the player drives off a rival or prowling pet on/near the quest kingdom's turf
pub fn on_trespasser_driven_off(sim: &mut Sim, i: usize, victim_p: Pt) {
    if Some(i) != sim.player {
        return;
    }
    let q_kingdom = match sim.active_quest.as_ref() {
        Some(q) if q.kind == QuestKind::DriveOffTrespasser => q.kingdom,
        _ => return,
    };
    let on_turf = controller_at(sim, victim_p) == Some(q_kingdom)
        || sim.kingdom_seat(q_kingdom).is_some_and(|s| geom::dist(s, victim_p) <= def().patrol_m);
    if !on_turf {
        return;
    }
    if let Some(q) = sim.active_quest.as_mut() {
        q.progress += 1;
        if q.progress >= q.goal {
            complete_quest(sim);
        }
    }
}

/// check `ScoutBorder` proximity each tick for the player
pub fn step_quest(sim: &mut Sim) {
    let Some(p) = sim.player else { return };
    let reached = sim.active_quest.as_ref().is_some_and(|q| {
        q.kind == QuestKind::ScoutBorder
            && q.target_point
                .is_some_and(|tp| geom::dist(sim.agents[p].body.p, tp) <= def().campaign_objective_m)
    });
    if reached {
        complete_quest(sim);
    }
}

/// complete the active quest, awarding cred + personal trust with giver and ruler
pub fn complete_quest(sim: &mut Sim) {
    let Some(q) = sim.active_quest.take() else { return };
    let Some(p) = sim.player else { return };
    let pid = sim.agents[p].id;
    let d = def();
    sim.quests_completed += 1;
    social::award_cred(sim, q.kingdom, d.cred_quest);
    if (q.giver_id as usize) < sim.agents.len() {
        social::adjust_trust(sim, q.giver_id as usize, pid, d.quest_trust_gain);
    }
    if let Some(rid) = sim.kingdoms.get(q.kingdom).and_then(|s| s.ruler) {
        if rid != q.giver_id && (rid as usize) < sim.agents.len() {
            social::adjust_trust(sim, rid as usize, pid, d.quest_trust_gain * 0.5);
        }
    }
    let kname = name_of(&sim.layer, q.kingdom).to_string();
    chronicle(
        sim,
        "quest",
        format!("you complete a favor for {kname} ({}) (+{} cred)", q.giver_name, d.cred_quest),
    );
}
