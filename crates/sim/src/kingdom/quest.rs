use super::diplomacy::{self, Diplomacy};
use super::social::{self, Attitude, Rank};
use super::{
    chronicle, controller_at, def, max_stash, name_of, nearest_vacant_den, ruler_of,
    MAX_KINGDOM_DEN_FORTIFY,
};
use crate::geom::{self, Pt};
use crate::skills::Skill;
use crate::world::{InteractionEvent, InteractionKind, Sim};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuestKind {
    StockStash,
    FortifyDen,
    ClearYardThreat,
    ScoutBorder,
    SurveyVacantDen,
    DeliverMessage,
    ForageFood,
    DriveOffTrespasser,
    BringFood,
    Lookout,
    RepairDen,
    DeliverItem,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Quest {
    pub kingdom: Option<usize>,
    pub giver_id: u32,
    pub giver_name: String,
    pub giver_species: String,
    pub den_idx: Option<usize>,
    pub kind: QuestKind,
    pub target_kingdom: Option<usize>,
    #[serde(default)]
    pub target_agent: Option<u32>,
    pub target_point: Option<Pt>,
    pub description: String,
    pub progress: u32,
    pub goal: u32,
}

impl QuestKind {
    pub fn key(self) -> &'static str {
        match self {
            QuestKind::StockStash => "stock_stash",
            QuestKind::FortifyDen => "fortify_den",
            QuestKind::ClearYardThreat => "clear_yard_threat",
            QuestKind::ScoutBorder => "scout_border",
            QuestKind::SurveyVacantDen => "survey_vacant_den",
            QuestKind::DeliverMessage => "deliver_message",
            QuestKind::ForageFood => "forage_food",
            QuestKind::DriveOffTrespasser => "drive_off_trespasser",
            QuestKind::BringFood => "bring_food",
            QuestKind::Lookout => "lookout",
            QuestKind::RepairDen => "repair_den",
            QuestKind::DeliverItem => "deliver_item",
        }
    }
}

impl Quest {
    pub fn short_prompt(&self, layer: &map::game::GameLayer) -> String {
        let kname = self.kingdom.map_or("", |k| name_of(layer, k));
        match self.kind {
            QuestKind::StockStash => format!("Stock {kname}'s stash"),
            QuestKind::FortifyDen => format!("Fortify {kname}'s den"),
            QuestKind::ClearYardThreat => format!("Clear threat near {kname}"),
            QuestKind::ScoutBorder => match self.target_kingdom {
                Some(rk) => format!("Scout {}", name_of(layer, rk)),
                None => "Scout rival den".into(),
            },
            QuestKind::SurveyVacantDen => format!("Survey a vacant den for {kname}"),
            QuestKind::DeliverMessage => match self.target_kingdom {
                Some(nk) => format!("Carry word to {}", name_of(layer, nk)),
                None => "Deliver diplomatic word".into(),
            },
            QuestKind::ForageFood => format!("Forage food for {kname}"),
            QuestKind::DriveOffTrespasser => format!("Drive off intruder near {kname}"),
            QuestKind::BringFood => format!("Help {} find food", self.giver_name),
            QuestKind::Lookout => format!("Keep lookout for {}", self.giver_name),
            QuestKind::RepairDen => format!("Dig out {}'s entrance", self.giver_name),
            QuestKind::DeliverItem => format!("Deliver parcel for {}", self.giver_name),
        }
    }

    pub fn observer_note(&self, layer: &map::game::GameLayer) -> String {
        let den_kind = self.den_idx.and_then(|di| layer.dens.get(di)).map_or("den", |d| d.kind.as_str());
        let sp = self.giver_species.replace('_', " ");
        let kname = self.kingdom.map_or("its group", |k| name_of(layer, k));
        match self.kind {
            QuestKind::BringFood => format!(
                "{} ({sp}) sniffs anxiously around empty earth by its {den_kind}, looking for food.",
                self.giver_name
            ),
            QuestKind::Lookout => format!(
                "{} ({sp}) peers toward the approach beyond its {den_kind}, wanting a lookout nearby.",
                self.giver_name
            ),
            QuestKind::RepairDen => format!("{} ({sp}) noses at soil spilled across its {den_kind} entrance.", self.giver_name),
            QuestKind::DeliverItem => format!(
                "{} ({sp}) nudges a small food parcel toward you, asking you to deliver it across the neighbourhood.",
                self.giver_name
            ),
            QuestKind::ClearYardThreat => format!(
                "{} ({sp}) watches the yard edge tensely, hoping you will drive off a nearby threat for {kname}.",
                self.giver_name
            ),
            QuestKind::StockStash => format!(
                "{} ({sp}) glances toward {kname}'s cache, wanting more food tucked away.",
                self.giver_name
            ),
            QuestKind::FortifyDen => format!(
                "{} ({sp}) inspects the entrance of {kname}'s den, wanting brush and bark to reinforce it.",
                self.giver_name
            ),
            QuestKind::ScoutBorder => format!(
                "{} ({sp}) stares toward the neighbouring block, wanting word on what lies near {kname}'s border.",
                self.giver_name
            ),
            QuestKind::SurveyVacantDen => format!(
                "{} ({sp}) noses toward a quiet vacant shelter nearby, hoping you will look it over for {kname}.",
                self.giver_name
            ),
            QuestKind::DeliverMessage => format!(
                "{} ({sp}) paces restlessly, wanting a friendly visit carried between {kname} and its neighbours.",
                self.giver_name
            ),
            QuestKind::ForageFood => format!(
                "{} ({sp}) tests the breeze for richer scraps across the neighbourhood for {kname}.",
                self.giver_name
            ),
            QuestKind::DriveOffTrespasser => format!(
                "{} ({sp}) bristles toward the edge of {kname}'s yard, watching an intruder prowling nearby.",
                self.giver_name
            ),
        }
    }
}

fn yard_threat_near(sim: &Sim, k: usize, exclude_idx: Option<usize>, from: Pt) -> Option<(u32, String, Pt)> {
    let den_pt = sim.kingdom_den(k).unwrap_or(from);
    let reach = def().patrol_m.max(95.0);
    let now = sim.now();
    sim.agents
        .iter()
        .enumerate()
        .filter(|&(j, o)| {
            Some(j) != exclude_idx
                && o.present
                && !o.sheltered
                && o.vitals.health > 0.0
                && o.body.indoor.is_none()
                && now >= o.sprayed_until
                && o.role == "cat"
                && (geom::dist(o.body.p, den_pt) <= reach || geom::dist(o.body.p, from) <= 65.0)
        })
        .min_by(|(_, a), (_, b)| {
            let da = geom::dist(a.body.p, from);
            let db = geom::dist(b.body.p, from);
            let sa = if da <= 65.0 { da } else { 100.0 + geom::dist(a.body.p, den_pt) };
            let sb = if db <= 65.0 { db } else { 100.0 + geom::dist(b.body.p, den_pt) };
            sa.total_cmp(&sb)
        })
        .map(|(_, o)| (o.id, o.name.clone(), o.body.p))
}

fn delivery_recipient_for(sim: &Sim, giver_idx: usize) -> Option<(u32, String, Pt, Option<usize>)> {
    let giver = sim.agents.get(giver_idx)?;
    let gp = giver.body.p;
    let p_idx = sim.player;
    let mut cands: Vec<(i32, f64, u32, String, Pt, Option<usize>)> = Vec::new();
    for (j, o) in sim.agents.iter().enumerate() {
        if j == giver_idx
            || Some(j) == p_idx
            || !o.present
            || o.sheltered
            || o.vitals.health <= 0.0
            || o.body.t.person
            || !o.role.is_empty()
            || o.body.t.can_fly
            || o.body.indoor.is_some()
        {
            continue;
        }
        let dist = geom::dist(gp, o.body.p);
        if !(18.0..=140.0).contains(&dist) {
            continue;
        }
        let prio = if o.kingdom.is_some() && matches!(o.rank, Rank::Ruler | Rank::Warden) {
            0
        } else if o.kingdom.is_some() {
            1
        } else {
            2
        };
        cands.push((prio, dist, o.id, o.name.clone(), o.body.p, o.kingdom));
    }
    cands.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
    cands.first().map(|c| (c.2, c.3.clone(), c.4, c.5))
}

fn trespasser_near(sim: &Sim, k: usize, exclude_idx: Option<usize>, from: Pt) -> Option<Pt> {
    let den_pt = sim.kingdom_den(k);
    let patrol = def().patrol_m;
    sim.agents
        .iter()
        .enumerate()
        .filter(|&(j, o)| {
            Some(j) != exclude_idx
                && o.present
                && !o.sheltered
                && o.vitals.health > 0.0
                && !o.body.t.person
                && o.kingdom != Some(k)
                && !super::is_asleep(sim, j)
                && (controller_at(sim, o.body.p) == Some(k)
                    || den_pt.is_some_and(|s| geom::dist(s, o.body.p) <= patrol))
        })
        .min_by(|(_, a), (_, b)| geom::dist(a.body.p, from).total_cmp(&geom::dist(b.body.p, from)))
        .map(|(_, o)| o.body.p)
}

fn distant_forage_spot(sim: &Sim, anchor: Pt) -> Option<(Pt, String)> {
    let diet: Option<&[String]> = sim.player.map(|p| sim.agents[p].body.t.diet.as_slice());
    let mut cands: Vec<(f64, Pt, String)> = sim
        .food_things
        .iter()
        .filter_map(|&idx| {
            let t = sim.things.get(idx)?;
            if !t.active || t.food == 0 || t.indoor.is_some() {
                return None;
            }
            let td = sim.thing_defs[idx];
            if diet.is_some_and(|dt| !dt.iter().any(|x| x == &td.food)) {
                return None;
            }
            let d = geom::dist(anchor, t.p);
            if !(16.0..=150.0).contains(&d) {
                return None;
            }
            let score = (d - 42.0).abs() - td.kcal * 0.06;
            Some((score, t.p, crate::act::thing_label(&t.kind).to_string()))
        })
        .collect();
    if cands.is_empty() {
        cands = sim
            .food_things
            .iter()
            .filter_map(|&idx| {
                let t = sim.things.get(idx)?;
                if !t.active || t.food == 0 || t.indoor.is_some() {
                    return None;
                }
                let td = sim.thing_defs[idx];
                if diet.is_some_and(|dt| !dt.iter().any(|x| x == &td.food)) {
                    return None;
                }
                let d = geom::dist(anchor, t.p);
                Some((d, t.p, crate::act::thing_label(&t.kind).to_string()))
            })
            .collect();
    }
    cands.sort_by(|a, b| a.0.total_cmp(&b.0));
    cands.into_iter().next().map(|(_, p, lbl)| (p, lbl))
}

pub fn quest_giver_in(sim: &Sim, k: usize) -> Option<(u32, String, String)> {
    if let Some(r) = ruler_of(sim, k) {
        if Some(r.id as usize) != sim.player {
            return Some((r.id, r.name.clone(), r.body.t.kind.clone()));
        }
    }
    sim.agents
        .iter()
        .enumerate()
        .find(|&(j, o)| Some(j) != sim.player && o.kingdom == Some(k) && o.vitals.health > 0.0 && matches!(o.rank, Rank::Ruler | Rank::Warden))
        .map(|(_, o)| (o.id, o.name.clone(), o.body.t.kind.clone()))
}

fn build_kingdom_quest(sim: &Sim, k: usize, giver_id: u32, giver_name: String, giver_species: String, kind: QuestKind) -> Option<Quest> {
    let kname = name_of(&sim.layer, k).to_string();
    let nbs = diplomacy::neighbors(sim, k);
    let den_pt = sim.kingdom_den(k);
    match kind {
        QuestKind::StockStash => {
            let cap = max_stash(sim, k);
            let member = sim.player.is_some_and(|p| sim.agents[p].kingdom == Some(k));
            let goal = if member && sim.kingdoms[k].stash >= 3 && sim.kingdoms[k].stash + 2 <= cap { 2 } else { 1 };
            let description = if goal == 1 {
                format!("Stash a portion of food at {kname}'s den stash")
            } else {
                format!("Stash {goal} portions of food at {kname}'s den stash")
            };
            Some(Quest {
                kingdom: Some(k),
                giver_id,
                giver_name,
                giver_species,
                den_idx: None,
                kind,
                target_kingdom: None,
                target_agent: None,
                target_point: den_pt,
                description,
                progress: 0,
                goal,
            })
        }
        QuestKind::FortifyDen => Some(Quest {
            kingdom: Some(k),
            giver_id,
            giver_name,
            giver_species,
            den_idx: None,
            kind,
            target_kingdom: None,
            target_agent: None,
            target_point: den_pt,
            description: format!("Fortify {kname}'s den and stash defences"),
            progress: 0,
            goal: 1,
        }),
        QuestKind::ClearYardThreat => {
            let anchor = den_pt.or_else(|| sim.player.map(|p| sim.agents[p].body.p)).unwrap_or([0.0, 0.0]);
            let (tid, tname, tp) = yard_threat_near(sim, k, sim.player, anchor)?;
            let (target_agent, target_point, description) = (Some(tid), Some(tp), format!("Drive off {tname} guarding the yard for {kname}"));
            Some(Quest {
                kingdom: Some(k),
                giver_id,
                giver_name,
                giver_species,
                den_idx: None,
                kind,
                target_kingdom: None,
                target_agent,
                target_point,
                description,
                progress: 0,
                goal: 1,
            })
        }
        QuestKind::ScoutBorder => {
            if nbs.is_empty() {
                return None;
            }
            let hostile: Vec<usize> = nbs
                .iter()
                .copied()
                .filter(|&nb| diplomacy::get(sim, k, nb) != Diplomacy::Peace)
                .collect();
            let pool = if hostile.is_empty() { &nbs } else { &hostile };
            let rival = pool[sim.quests_completed as usize % pool.len()];
            let rname = name_of(&sim.layer, rival).to_string();
            let target_pt = sim.kingdom_den(rival);
            Some(Quest {
                kingdom: Some(k),
                giver_id,
                giver_name,
                giver_species,
                den_idx: None,
                kind,
                target_kingdom: Some(rival),
                target_agent: None,
                target_point: target_pt,
                description: format!("Scout {rname}'s den for {kname}"),
                progress: 0,
                goal: 1,
            })
        }
        QuestKind::SurveyVacantDen => {
            let anchor = den_pt.or_else(|| sim.player.map(|p| sim.agents[p].body.p))?;
            let species = sim.player.map_or("default", |p| sim.agents[p].body.t.kind.as_str());
            let (d_idx, _) = nearest_vacant_den(sim, anchor, species, 140.0)?;
            let spot = sim.den_spot(d_idx).unwrap_or(sim.layer.dens[d_idx].p);
            let den_kind = sim.layer.dens[d_idx].kind.as_str();
            Some(Quest {
                kingdom: Some(k),
                giver_id,
                giver_name,
                giver_species,
                den_idx: Some(d_idx),
                kind,
                target_kingdom: None,
                target_agent: None,
                target_point: Some(spot),
                description: format!("Survey a vacant {den_kind} nearby for {kname}"),
                progress: 0,
                goal: 1,
            })
        }
        QuestKind::DeliverMessage => {
            let peaceful: Vec<usize> = nbs
                .iter()
                .copied()
                .filter(|&nb| diplomacy::get(sim, k, nb) == Diplomacy::Peace)
                .collect();
            if peaceful.is_empty() {
                return None;
            }
            let target = peaceful[sim.quests_completed as usize % peaceful.len()];
            let tname = name_of(&sim.layer, target).to_string();
            let target_pt = ruler_of(sim, target).map(|r| r.body.p).or_else(|| sim.kingdom_den(target));
            Some(Quest {
                kingdom: Some(k),
                giver_id,
                giver_name,
                giver_species,
                den_idx: None,
                kind,
                target_kingdom: Some(target),
                target_agent: None,
                target_point: target_pt,
                description: format!("Carry diplomatic word from {kname} to {tname}"),
                progress: 0,
                goal: 1,
            })
        }
        QuestKind::ForageFood => {
            let anchor = den_pt.or_else(|| sim.player.map(|p| sim.agents[p].body.p))?;
            let (spot, lbl) = distant_forage_spot(sim, anchor)?;
            Some(Quest {
                kingdom: Some(k),
                giver_id,
                giver_name,
                giver_species,
                den_idx: None,
                kind,
                target_kingdom: None,
                target_agent: None,
                target_point: Some(spot),
                description: format!("Forage a rich {lbl} across the neighbourhood for {kname}"),
                progress: 0,
                goal: 1,
            })
        }
        QuestKind::DriveOffTrespasser => Some(Quest {
            kingdom: Some(k),
            giver_id,
            giver_name,
            giver_species,
            den_idx: None,
            kind,
            target_kingdom: nbs.first().copied(),
            target_agent: None,
            target_point: den_pt.and_then(|s| trespasser_near(sim, k, sim.player, s)).or(den_pt),
            description: format!("Drive off a rival or prowling pet near {kname}"),
            progress: 0,
            goal: 1,
        }),
        QuestKind::BringFood | QuestKind::Lookout | QuestKind::RepairDen | QuestKind::DeliverItem => None,
    }
}

pub fn offered_quests_for(sim: &Sim, k: usize) -> Vec<Quest> {
    if k >= sim.kingdoms.len() || social::is_exiled(sim, k) {
        return vec![];
    }
    let Some((giver_id, giver_name, giver_species)) = quest_giver_in(sim, k) else { return vec![] };
    let nbs = diplomacy::neighbors(sim, k);
    let can_stock = sim.kingdoms[k].stash < max_stash(sim, k);
    let can_fortify = sim.kingdoms[k].fortified < MAX_KINGDOM_DEN_FORTIFY;
    let den_pt = sim.kingdom_den(k);
    let has_pet_threat = den_pt.is_some_and(|s| yard_threat_near(sim, k, sim.player, s).is_some());
    let has_trespasser = den_pt.is_some_and(|s| trespasser_near(sim, k, sim.player, s).is_some());
    let has_vacant = den_pt.is_some_and(|s| {
        let sp = sim.player.map_or("default", |p| sim.agents[p].body.t.kind.as_str());
        nearest_vacant_den(sim, s, sp, 140.0).is_some()
    });
    let has_peace_nb = nbs.iter().any(|&nb| diplomacy::get(sim, k, nb) == Diplomacy::Peace);
    let has_forage = den_pt.is_some_and(|s| distant_forage_spot(sim, s).is_some());

    let mut kinds: Vec<QuestKind> = Vec::with_capacity(8);
    if can_stock {
        kinds.push(QuestKind::StockStash);
    }
    if can_fortify {
        kinds.push(QuestKind::FortifyDen);
    }
    if has_pet_threat {
        kinds.push(QuestKind::ClearYardThreat);
    }
    if !nbs.is_empty() {
        kinds.push(QuestKind::ScoutBorder);
    }
    if has_vacant {
        kinds.push(QuestKind::SurveyVacantDen);
    }
    if has_peace_nb {
        kinds.push(QuestKind::DeliverMessage);
    }
    if has_forage {
        kinds.push(QuestKind::ForageFood);
    }
    if has_trespasser {
        kinds.push(QuestKind::DriveOffTrespasser);
    }
    if kinds.is_empty() {
        kinds.push(QuestKind::FortifyDen);
    }
    kinds
        .into_iter()
        .filter_map(|kind| build_kingdom_quest(sim, k, giver_id, giver_name.clone(), giver_species.clone(), kind))
        .collect()
}

pub fn offered_for(sim: &Sim, k: usize) -> Option<Quest> {
    let list = offered_quests_for(sim, k);
    if list.is_empty() {
        return None;
    }
    if let Some(q) = list.iter().find(|q| q.kind == QuestKind::ClearYardThreat) {
        return Some(q.clone());
    }
    if sim.kingdoms[k].stash <= 1 && sim.quests_completed == 0 {
        if let Some(stock) = list.iter().find(|q| q.kind == QuestKind::StockStash) {
            return Some(stock.clone());
        }
    }
    Some(list[(sim.quests_completed as usize + k) % list.len()].clone())
}

fn lookout_spot_for_den(sim: &Sim, den_idx: usize, seed: u64) -> Option<Pt> {
    let base = sim.den_spot(den_idx)?;
    let lim = (sim.map.meta.half_size - 8.0).max(12.0);
    let base_z = sim.solids.ground(base) + 0.35;
    let probe = crate::body::solids::Probe {
        r: 0.35,
        z0: base_z,
        z1: base_z + 0.8,
        squeeze: 0.3,
        opens: false,
        enter: false,
        indoor: None,
    };
    let mut best: Option<(f64, Pt)> = None;
    for radius in [10.0, 14.0, 18.0] {
        for step in 0..16 {
            let ang = ((seed % 360) as f64).to_radians() + std::f64::consts::TAU * (step as f64) / 16.0;
            let cand = [base[0] + ang.cos() * radius, base[1] + ang.sin() * radius];
            if cand[0].abs() >= lim || cand[1].abs() >= lim {
                continue;
            }
            if sim.solids.in_water(cand) || sim.traffic.near_lane(cand, 4.5) {
                continue;
            }
            let cand_z = sim.solids.ground(cand);
            let mut p_here = probe;
            p_here.z0 = cand_z + 0.25;
            p_here.z1 = cand_z + 0.85;
            if sim.solids.hit(cand, &p_here).is_some() {
                continue;
            }
            let mut in_bldg = false;
            sim.solids.for_each_building_near(cand, 0.5, |_| in_bldg = true);
            if in_bldg {
                continue;
            }
            let sight = sim.solids.clear(cand, cand_z + 0.45, base, base_z, None);
            let near_cover = [
                [cand[0] + 2.2, cand[1]],
                [cand[0] - 2.2, cand[1]],
                [cand[0], cand[1] + 2.2],
                [cand[0], cand[1] - 2.2],
            ]
            .iter()
            .any(|&pt| {
                let mut cp = p_here;
                cp.r = 0.25;
                sim.solids.hit(pt, &cp).is_some()
            });
            let score = sight * 2.0 + if near_cover { 1.5 } else { 0.0 } - (radius - 14.0).abs() * 0.08;
            if best.is_none_or(|(bs, _)| score > bs) {
                best = Some((score, cand));
            }
        }
        if best.is_some_and(|(bs, _)| bs >= 2.5) {
            break;
        }
    }
    best.map(|(_, p)| p).or(Some(base))
}

pub fn offered_for_agent(sim: &Sim, giver_idx: usize) -> Option<Quest> {
    let o = sim.agents.get(giver_idx)?;
    if Some(giver_idx) == sim.player
        || !o.present
        || o.sheltered
        || o.vitals.health <= 0.0
        || o.body.t.person
        || !o.role.is_empty()
    {
        return None;
    }
    let p_idx = sim.player?;
    if social::attitude(sim, giver_idx, sim.agents[p_idx].id) == Attitude::Grudge {
        return None;
    }
    if let Some(cur) = sim.active_quest.as_ref() {
        if cur.giver_id == o.id || (o.kingdom.is_some() && cur.kingdom == o.kingdom) {
            return None;
        }
    }
    if let Some(k) = o.kingdom {
        if matches!(o.rank, Rank::Ruler | Rank::Warden) && !social::is_exiled(sim, k) {
            if !sim.is_kingdom_discovered(k) {
                return None;
            }
            if let Some(mut q) = offered_for(sim, k) {
                if sim.active_quest.as_ref().is_some_and(|cur| cur.kind == q.kind && cur.target_agent == q.target_agent) {
                    return None;
                }
                q.giver_id = o.id;
                q.giver_name = o.name.clone();
                q.giver_species = o.body.t.kind.clone();
                return Some(q);
            }
        }
    }
    let den_idx = o.den?;
    let den_p = sim.den_spot(den_idx)?;
    let rd = &def().repair;
    let can_repair = !o.body.t.can_fly
        && sim.layer.dens.get(den_idx).is_some_and(|d| rd.kinds.contains(&d.kind) && (d.z - sim.solids.ground(d.p)).abs() <= rd.ground_m)
        && sim.den_build.get(den_idx).is_some_and(|b| !b.entrance_repaired);
    let delivery = delivery_recipient_for(sim, giver_idx);
    let roll = (o.seed.wrapping_add(sim.quests_completed as u64)) % 4;
    let kind = match roll {
        _ if can_repair => QuestKind::RepairDen,
        3 if delivery.is_some() => QuestKind::DeliverItem,
        1 => QuestKind::Lookout,
        _ => QuestKind::BringFood,
    };
    let den_kind = sim.layer.dens.get(den_idx).map_or("den", |d| d.kind.as_str());
    let (target_agent, target_kingdom, target_point, goal, description) = match kind {
        QuestKind::DeliverItem => {
            let (rid, rname, rp, rk) = delivery?;
            (Some(rid), rk, Some(rp), 1, format!("Deliver a food parcel from {} to {rname}", o.name))
        }
        QuestKind::BringFood => (None, None, Some(den_p), 1, format!("Bring food to {}'s {den_kind}", o.name)),
        QuestKind::Lookout => (
            None,
            None,
            lookout_spot_for_den(sim, den_idx, o.seed),
            120,
            format!("Keep lookout near {}'s {den_kind}", o.name),
        ),
        QuestKind::RepairDen => (None, None, Some(den_p), 1, format!("Dig out {}'s {den_kind} entrance", o.name)),
        _ => return None,
    };
    Some(Quest {
        kingdom: o.kingdom,
        giver_id: o.id,
        giver_name: o.name.clone(),
        giver_species: o.body.t.kind.clone(),
        den_idx: Some(den_idx),
        kind,
        target_kingdom,
        target_agent,
        target_point,
        description,
        progress: 0,
        goal,
    })
}

pub fn show_damage(sim: &mut Sim, g_idx: usize, q: &Quest) {
    let Some(pid) = sim.player.map(|p| sim.agents[p].id) else { return };
    if let Some(b) = q.den_idx.and_then(|di| sim.den_build.get_mut(di)) {
        if b.spill == 0 && !b.entrance_repaired {
            b.spill = def().repair.steps.max(1);
        }
    }
    sim.agents[g_idx].mind.walker = None;
    sim.agents[g_idx].mind.react = Some(crate::mind::Reaction { does: "wait".into(), at: pid, until: sim.now() + def().repair.giver_wait_s });
}

pub fn accept_quest(sim: &mut Sim, i: usize, giver_id: u32) -> bool {
    if Some(i) != sim.player || sim.agents[i].body.t.person {
        return false;
    }
    if !sim.has_offered_quest(giver_id) {
        return false;
    }
    let g_idx = giver_id as usize;
    let Some(o) = sim.agents.get(g_idx) else { return false };
    if !o.present || o.sheltered || o.vitals.health <= 0.0 {
        return false;
    }
    let reach = if matches!(o.rank, Rank::Ruler | Rank::Warden) && o.kingdom.is_some() { 10.0 } else { 6.0 };
    if geom::dist(sim.agents[i].body.p, o.body.p) > reach || !sim.can_interact_agent(i, g_idx, false) {
        return false;
    }
    let Some(q) = offered_for_agent(sim, g_idx) else { return false };
    if let Some(k) = q.kingdom {
        if matches!(o.rank, Rank::Ruler | Rank::Warden) && !sim.is_kingdom_discovered(k) {
            return false;
        }
    }
    if sim.active_quest.as_ref().is_some_and(|cur| {
        cur.giver_id == giver_id
            || (q.kingdom.is_some() && cur.kingdom == q.kingdom)
            || (cur.kind == q.kind && cur.target_agent == q.target_agent)
    }) {
        return false;
    }
    let pid = sim.agents[i].id;
    let trust = social::trust_of(&sim.agents[g_idx], pid);
    let subtitle = q.observer_note(&sim.layer);
    let cue = crate::world::vocal_cue(&q.giver_species).to_string();
    let den_idx = q.den_idx;
    let kingdom = q.kingdom;
    let is_delivery = q.kind == QuestKind::DeliverItem;
    if q.kind == QuestKind::RepairDen {
        show_damage(sim, g_idx, &q);
    }
    sim.active_quest = Some(q);
    sim.clear_offered_quest(giver_id);
    if is_delivery && sim.agents[i].cargo == 0 {
        sim.agents[i].cargo = 1;
        sim.agents[i].cargo_kind = crate::world::CargoKind::Food;
        sim.agents[i].cargo_kcal = 80.0;
    }
    if let Some(di) = den_idx {
        sim.discover_den(di);
    }
    sim.push_interaction_event(InteractionEvent {
        tick: sim.clock.tick,
        kind: InteractionKind::QuestAccepted,
        actor_id: pid,
        target_id: Some(giver_id),
        den_idx,
        kingdom,
        trust_before: trust,
        trust_after: trust,
        posture: "ears forward, nudging toward nearby den".into(),
        cue,
        subtitle: subtitle.clone(),
    });
    sim.note(subtitle);
    true
}

pub fn on_stash_stocked(sim: &mut Sim, i: usize, k: usize) {
    if Some(i) != sim.player {
        return;
    }
    let mut progress_note: Option<String> = None;
    let done = if let Some(q) = sim.active_quest.as_mut() {
        if q.kind == QuestKind::StockStash && q.kingdom == Some(k) {
            q.progress += 1;
            if q.progress >= q.goal {
                true
            } else {
                progress_note = Some(format!(
                    "quest progress: {}/{} stashed in {}'s stash",
                    q.progress,
                    q.goal,
                    name_of(&sim.layer, k)
                ));
                false
            }
        } else {
            false
        }
    } else {
        false
    };
    if let Some(msg) = progress_note {
        sim.note(msg);
    }
    if done {
        complete_quest(sim);
    }
}

pub fn on_kingdom_den_fortified(sim: &mut Sim, i: usize, k: usize) {
    if Some(i) != sim.player {
        return;
    }
    let done = sim.active_quest.as_mut().is_some_and(|q| {
        if q.kind == QuestKind::FortifyDen && q.kingdom == Some(k) {
            q.progress += 1;
            q.progress >= q.goal
        } else {
            false
        }
    });
    if done {
        complete_quest(sim);
    }
}

pub fn on_den_repaired(sim: &mut Sim, i: usize, den_idx: usize) {
    if Some(i) != sim.player {
        return;
    }
    if sim
        .active_quest
        .as_ref()
        .is_some_and(|q| q.kind == QuestKind::RepairDen && q.den_idx == Some(den_idx))
    {
        complete_quest(sim);
    }
}

pub fn on_food_dropped_for_quest(sim: &mut Sim, i: usize) {
    if Some(i) != sim.player {
        return;
    }
    let Some(q) = sim.active_quest.as_ref() else { return };
    if q.kind == QuestKind::DeliverItem {
        let p = sim.agents[i].body.p;
        let near_agent = q.target_agent.and_then(|aid| sim.agents.get(aid as usize)).is_some_and(|o| {
            o.present && !o.sheltered && geom::dist(p, o.body.p) <= 5.5 && sim.can_interact_agent(i, o.id as usize, false)
        });
        let near_pt = q.target_point.is_some_and(|tp| geom::dist(p, tp) <= 5.5);
        if near_agent || near_pt {
            if let Some(aid) = q.target_agent {
                let a_idx = aid as usize;
                if a_idx < sim.agents.len() {
                    let pid = sim.agents[i].id;
                    social::adjust_trust(sim, a_idx, pid, def().gift_trust_gain);
                    sim.agents[a_idx].mind.react = Some(crate::mind::Reaction {
                        does: "greet".into(),
                        at: pid,
                        until: sim.now() + 6.5,
                    });
                }
            }
            complete_quest(sim);
        }
        return;
    }
    if q.kind != QuestKind::BringFood {
        return;
    }
    let g_idx = q.giver_id as usize;
    let den_p = q.den_idx.and_then(|di| sim.den_spot(di));
    let n_p = sim.agents.get(g_idx).filter(|o| o.present && !o.sheltered).map(|o| o.body.p);
    let p = sim.agents[i].body.p;
    let near_den = den_p.is_some_and(|dp| geom::dist(p, dp) <= 5.5 && sim.can_interact_point(i, dp, sim.solids.ground(dp) + 0.35, None, false));
    let near_giver = n_p.is_some_and(|np| geom::dist(p, np) <= 5.5 && sim.can_interact_agent(i, g_idx, false));
    if near_den || near_giver {
        complete_quest(sim);
    }
}

pub fn on_vacant_den_inspected(sim: &mut Sim, i: usize, d_idx: usize) {
    if Some(i) != sim.player {
        return;
    }
    let Some(spot) = sim.den_spot(d_idx) else { return };
    let done = sim.active_quest.as_mut().is_some_and(|q| {
        if q.kind == QuestKind::SurveyVacantDen
            && q.target_point.is_none_or(|tp| geom::dist(tp, spot) <= 8.0)
        {
            q.progress += 1;
            q.progress >= q.goal
        } else {
            false
        }
    });
    if done {
        complete_quest(sim);
    }
}

pub fn on_food_foraged(sim: &mut Sim, i: usize, spot: Pt) {
    if Some(i) != sim.player {
        return;
    }
    let done = sim.active_quest.as_mut().is_some_and(|q| {
        if q.kind == QuestKind::ForageFood
            && q.target_point.is_none_or(|tp| geom::dist(tp, spot) <= 8.0)
        {
            q.progress += 1;
            q.progress >= q.goal
        } else {
            false
        }
    });
    if done {
        complete_quest(sim);
    }
}

pub fn on_trespasser_driven_off(sim: &mut Sim, i: usize, victim_idx: usize, victim_p: Pt) {
    if Some(i) != sim.player {
        return;
    }
    let Some((q_kingdom, q_target, q_kind)) = sim.active_quest.as_ref().and_then(|q| {
        if matches!(q.kind, QuestKind::DriveOffTrespasser | QuestKind::ClearYardThreat) {
            Some((q.kingdom?, q.target_agent, q.kind))
        } else {
            None
        }
    }) else {
        return;
    };
    let Some(v) = sim.agents.get(victim_idx) else { return };
    if v.kingdom == Some(q_kingdom) || v.body.t.person {
        return;
    }
    let matches_target = q_target == Some(v.id);
    if q_kind == QuestKind::ClearYardThreat && q_target.is_some() && !matches_target {
        return;
    }
    let in_territory = matches_target
        || controller_at(sim, victim_p) == Some(q_kingdom)
        || sim.kingdom_den(q_kingdom).is_some_and(|s| geom::dist(s, victim_p) <= def().patrol_m);
    if !in_territory {
        return;
    }
    if let Some(q) = sim.active_quest.as_mut() {
        q.progress += 1;
        if q.progress >= q.goal {
            complete_quest(sim);
        }
    }
}

pub fn step_quest(sim: &mut Sim) {
    let Some(p) = sim.player else { return };
    let kind = match sim.active_quest.as_ref() {
        Some(q) => q.kind,
        None => return,
    };
    match kind {
        QuestKind::ScoutBorder => {
            let reached = sim.active_quest.as_ref().is_some_and(|q| {
                q.target_point
                    .is_some_and(|tp| geom::dist(sim.agents[p].body.p, tp) <= def().campaign_objective_m)
            });
            if reached {
                complete_quest(sim);
            }
        }
        QuestKind::SurveyVacantDen => {
            let reached = sim.active_quest.as_ref().is_some_and(|q| {
                q.target_point
                    .is_some_and(|tp| geom::dist(sim.agents[p].body.p, tp) <= 6.5)
            });
            if reached {
                complete_quest(sim);
            }
        }
        QuestKind::DeliverMessage => {
            let reached = sim.active_quest.as_ref().is_some_and(|q| {
                let near_pt = q
                    .target_point
                    .is_some_and(|tp| geom::dist(sim.agents[p].body.p, tp) <= def().campaign_objective_m);
                let near_den = q
                    .target_kingdom
                    .and_then(|tk| sim.kingdom_den(tk))
                    .is_some_and(|sp| geom::dist(sim.agents[p].body.p, sp) <= def().campaign_objective_m);
                let near_ruler = q
                    .target_kingdom
                    .and_then(|tk| ruler_of(sim, tk))
                    .is_some_and(|r| geom::dist(sim.agents[p].body.p, r.body.p) <= 8.0);
                near_pt || near_den || near_ruler
            });
            if reached {
                complete_quest(sim);
            }
        }
        QuestKind::DriveOffTrespasser | QuestKind::ClearYardThreat => {
            if sim.clock.tick % 20 != 0 {
                return;
            }
            if let Some(tid) = sim.active_quest.as_ref().and_then(|q| q.target_agent) {
                if let Some(o) = sim.agents.get(tid as usize).filter(|o| o.present && !o.sheltered && o.vitals.health > 0.0 && o.body.indoor.is_none()) {
                    let tp = o.body.p;
                    if let Some(q) = sim.active_quest.as_mut() {
                        q.target_point = Some(tp);
                    }
                    return;
                }
            }
            let Some(qk) = sim.active_quest.as_ref().and_then(|q| q.kingdom) else { return };
            let den_pt = sim.kingdom_den(qk);
            let me_p = sim.agents[p].body.p;
            let found = if kind == QuestKind::ClearYardThreat {
                yard_threat_near(sim, qk, Some(p), me_p).map(|(_, _, tp)| tp)
            } else {
                trespasser_near(sim, qk, Some(p), me_p)
            };
            if let Some(q) = sim.active_quest.as_mut() {
                q.target_point = found.or(den_pt);
            }
        }
        QuestKind::DeliverItem => {
            if sim.clock.tick % 20 == 0 {
                if let Some(tid) = sim.active_quest.as_ref().and_then(|q| q.target_agent) {
                    if let Some(o) = sim.agents.get(tid as usize).filter(|o| o.present && !o.sheltered && o.vitals.health > 0.0) {
                        let tp = o.body.p;
                        if let Some(q) = sim.active_quest.as_mut() {
                            q.target_point = Some(tp);
                        }
                    }
                }
            }
        }
        QuestKind::Lookout => {
            let (reached, tp_opt, den_idx_opt, prog_before) = match sim.active_quest.as_ref() {
                Some(q) => (
                    q.target_point.is_some_and(|tp| geom::dist(sim.agents[p].body.p, tp) <= 5.5),
                    q.target_point,
                    q.den_idx,
                    q.progress,
                ),
                None => (false, None, None, 0),
            };
            if reached {
                if prog_before == 0 {
                    if let Some(base) = den_idx_opt.and_then(|di| sim.den_spot(di)) {
                        let tp = tp_opt.unwrap_or(base);
                        let dir = geom::norm(geom::sub(tp, base));
                        let approach = if geom::len(dir) > 0.1 {
                            geom::add(base, geom::mul(dir, 12.0))
                        } else {
                            [base[0] + 12.0, base[1]]
                        };
                        let p_k = sim.agents[p].kingdom;
                        let prowler = sim
                            .agents
                            .iter()
                            .enumerate()
                            .filter(|&(j, ag)| {
                                j != p
                                    && ag.present
                                    && !ag.sheltered
                                    && ag.vitals.health > 0.0
                                    && !ag.body.t.person
                                    && ag.mind.react.is_none()
                                    && geom::dist(ag.body.p, base) <= 45.0
                                    && (matches!(ag.body.t.kind.as_str(), "cat" | "dog" | "red_fox" | "raccoon" | "coyote")
                                        || (ag.kingdom.is_some() && ag.kingdom != p_k))
                            })
                            .min_by(|(_, a), (_, b)| {
                                geom::dist(a.body.p, base).total_cmp(&geom::dist(b.body.p, base))
                            })
                            .map(|(j, _)| j);
                        if let Some(j) = prowler {
                            let now = sim.now();
                            sim.agents[j].mind.investigate = Some((approach, None, now + 18.0));
                        }
                    }
                }
                let step = if sim.agents[p].body.gait == crate::body::Gait::Sneak { 2 } else { 1 };
                let done = if let Some(q) = sim.active_quest.as_mut() {
                    q.progress = (q.progress + step).min(q.goal);
                    q.progress >= q.goal
                } else {
                    false
                };
                if done {
                    complete_quest(sim);
                }
            }
        }
        QuestKind::BringFood => {
            let Some((g_idx, den_p)) = sim
                .active_quest
                .as_ref()
                .map(|q| (q.giver_id as usize, q.den_idx.and_then(|di| sim.den_spot(di))))
            else {
                return;
            };
            let pid = sim.agents[p].id;
            let has_gift = sim.drops.iter().any(|dr| {
                dr.by == Some(pid)
                    && dr.is_food()
                    && (den_p.is_some_and(|dp| geom::dist(dr.p, dp) <= 5.5)
                        || sim.agents.get(g_idx).is_some_and(|o| geom::dist(dr.p, o.body.p) <= 4.5))
            });
            if has_gift {
                complete_quest(sim);
            }
        }
        QuestKind::StockStash | QuestKind::FortifyDen | QuestKind::ForageFood | QuestKind::RepairDen => {}
    }
}

pub fn complete_quest(sim: &mut Sim) {
    let Some(q) = sim.active_quest.take() else { return };
    let Some(p) = sim.player else { return };
    let pid = sim.agents[p].id;
    let d = def();
    sim.quests_completed += 1;
    if let Some(qk) = q.kingdom {
        sim.completed_kingdom_quests.insert(qk);
    }
    let g_idx = q.giver_id as usize;
    let trust_before = sim.agents.get(g_idx).map_or(0.0, |o| social::trust_of(o, pid));
    if let Some(k) = q.kingdom {
        let cred = if q.kind == QuestKind::ClearYardThreat && sim.agents[p].kingdom.is_none() {
            d.join_cred.max(d.cred_quest)
        } else {
            d.cred_quest
        };
        social::award_cred(sim, k, cred);
    }
    match q.kind {
        QuestKind::StockStash => {
            sim.train_skill(p, Skill::Foraging, 1.5);
        }
        QuestKind::FortifyDen => {
            sim.train_skill(p, Skill::Construction, 2.0);
        }
        QuestKind::ClearYardThreat | QuestKind::DriveOffTrespasser => {
            sim.train_skill(p, Skill::Combat, 2.0);
        }
        QuestKind::ScoutBorder => {
            sim.train_skill(p, Skill::Athletics, 1.5);
            sim.train_skill(p, Skill::Stealth, 1.5);
        }
        QuestKind::SurveyVacantDen => {
            sim.train_skill(p, Skill::Foraging, 1.5);
            sim.train_skill(p, Skill::Construction, 1.5);
        }
        QuestKind::ForageFood => {
            sim.train_skill(p, Skill::Foraging, 2.0);
            sim.train_skill(p, Skill::Athletics, 1.0);
        }
        QuestKind::DeliverMessage | QuestKind::DeliverItem => {
            sim.train_skill(p, Skill::Athletics, 1.5);
            sim.train_skill(p, Skill::Foraging, 1.0);
            if let Some(tk) = q.target_kingdom {
                social::award_cred(sim, tk, 2);
                if let Some(rid) = sim.kingdoms.get(tk).and_then(|s| s.ruler) {
                    if (rid as usize) < sim.agents.len() {
                        social::adjust_trust(sim, rid as usize, pid, d.greet_trust_gain);
                    }
                }
            }
        }
        QuestKind::BringFood => {
            sim.train_skill(p, Skill::Foraging, 2.0);
        }
        QuestKind::Lookout => {
            sim.train_skill(p, Skill::Stealth, 2.0);
        }
        QuestKind::RepairDen => {
            sim.train_skill(p, Skill::Construction, 2.5);
        }
    }
    let trust_delta = if matches!(q.kind, QuestKind::BringFood | QuestKind::Lookout | QuestKind::RepairDen) {
        d.quest_trust_gain.max(0.32)
    } else {
        d.quest_trust_gain
    };
    if g_idx < sim.agents.len() {
        social::adjust_trust(sim, g_idx, pid, trust_delta);
        if matches!(q.kind, QuestKind::BringFood | QuestKind::Lookout | QuestKind::RepairDen) {
            social::adjust_trust(sim, p, q.giver_id, trust_delta * 0.75);
        }
        super::try_discover_kingdom(sim, p, g_idx);
    }
    if let Some(k) = q.kingdom {
        if let Some(rid) = sim.kingdoms.get(k).and_then(|s| s.ruler) {
            if rid != q.giver_id && (rid as usize) < sim.agents.len() {
                social::adjust_trust(sim, rid as usize, pid, d.quest_trust_gain * 0.5);
            }
        }
    }
    let trust_after = sim.agents.get(g_idx).map_or(trust_before + trust_delta, |o| social::trust_of(o, pid));
    let kname = q.kingdom.map_or_else(String::new, |k| name_of(&sim.layer, k).to_string());
    let msg = match (q.kind, q.target_kingdom) {
        (QuestKind::ScoutBorder, Some(rk)) if rk < sim.kingdoms.len() => {
            let rname = name_of(&sim.layer, rk);
            let stash = sim.kingdoms[rk].stash;
            let active = sim
                .agents
                .iter()
                .enumerate()
                .filter(|&(j, o)| o.kingdom == Some(rk) && o.present && !o.sheltered && !super::is_asleep(sim, j) && o.vitals.health > 0.0)
                .count();
            format!("you scout {rname} (stash {stash}, {active} active) for {kname}")
        }
        (QuestKind::DeliverMessage, Some(tk)) if tk < sim.kingdoms.len() => {
            let tname = name_of(&sim.layer, tk);
            format!("you deliver {kname}'s word to {tname}")
        }
        (QuestKind::SurveyVacantDen, _) => {
            format!("you survey a vacant den for {kname}")
        }
        (QuestKind::ForageFood, _) => {
            format!("you forage rich food for {kname}")
        }
        (QuestKind::FortifyDen, _) => {
            format!("you fortify {kname}'s den defences")
        }
        (QuestKind::BringFood, _) => format!("{} eats beside its den, posture softening", q.giver_name),
        (QuestKind::Lookout, _) => format!("{} slips clear while you keep lookout", q.giver_name),
        (QuestKind::RepairDen, _) => format!("{} noses the packed threshold and settles into its den", q.giver_name),
        _ => {
            if kname.is_empty() {
                format!("you complete a quest for {}", q.giver_name)
            } else {
                format!("you complete a quest for {kname} ({})", q.giver_name)
            }
        }
    };
    let cue = crate::world::vocal_cue(&q.giver_species).to_string();
    sim.push_interaction_event(InteractionEvent {
        tick: sim.clock.tick,
        kind: InteractionKind::QuestCompleted,
        actor_id: pid,
        target_id: Some(q.giver_id),
        den_idx: q.den_idx,
        kingdom: q.kingdom,
        trust_before,
        trust_after,
        posture: "relaxed posture, soft nose touch".into(),
        cue,
        subtitle: msg.clone(),
    });
    chronicle(sim, "quest", msg);
    if let Some(m) = d.gift.quest.get(q.kind.key()).or_else(|| d.gift.species.get(&q.giver_species)) {
        super::gift_material(sim, Some(g_idx).filter(|&gi| gi < sim.agents.len()), q.kingdom, m, &q.giver_name);
    }
    if q.kind == QuestKind::RepairDen && g_idx < sim.agents.len() && !sim.agents[g_idx].mind.react.as_ref().is_some_and(|r| r.does == "bring") {
        sim.agents[g_idx].mind.react = Some(crate::mind::Reaction { does: "settle".into(), at: pid, until: sim.now() + d.repair.settle_s });
    }
}

