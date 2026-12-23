use super::diplomacy::{self, Diplomacy};
use super::social::{self, Rank};
use super::{chronicle, controller_at, def, den_owner, effective_mass, is_asleep, name_of, ruler_of};
use crate::body::Gait;
use crate::geom::{self, Pt};
use crate::replay::rng::Rng;
use crate::skills::Skill;
use crate::world::{Agent, Noise, NoiseKind, Sim};
use serde::{Deserialize, Serialize};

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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PartyGroup {
    #[default]
    All,
    Heavy,
    Agile,
}

impl PartyGroup {
    pub const ALL: [PartyGroup; 3] = [PartyGroup::All, PartyGroup::Heavy, PartyGroup::Agile];

    pub fn name(self) -> &'static str {
        match self {
            PartyGroup::All => "all",
            PartyGroup::Heavy => "heavy",
            PartyGroup::Agile => "agile",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            PartyGroup::All => "All",
            PartyGroup::Heavy => "Heavy",
            PartyGroup::Agile => "Agile",
        }
    }

    pub fn parse(s: &str) -> Option<PartyGroup> {
        match s.trim().to_ascii_lowercase().as_str() {
            "all" => Some(PartyGroup::All),
            "heavy" => Some(PartyGroup::Heavy),
            "agile" => Some(PartyGroup::Agile),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MoveOrder {
    MoveTo(Pt),
    Follow,
    Advance,
    #[default]
    Charge,
    Hold,
    Fallback,
    Flank,
    Loot,
}

impl MoveOrder {
    pub fn name(self) -> &'static str {
        match self {
            MoveOrder::MoveTo(_) => "move_to",
            MoveOrder::Follow => "follow",
            MoveOrder::Advance => "advance",
            MoveOrder::Charge => "charge",
            MoveOrder::Hold => "hold",
            MoveOrder::Fallback => "fallback",
            MoveOrder::Flank => "flank",
            MoveOrder::Loot => "loot",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            MoveOrder::MoveTo(_) => "Move Here",
            MoveOrder::Follow => "Follow Me",
            MoveOrder::Advance => "Advance",
            MoveOrder::Charge => "Charge",
            MoveOrder::Hold => "Hold Position",
            MoveOrder::Fallback => "Fallback",
            MoveOrder::Flank => "Flank",
            MoveOrder::Loot => "Raid Stash",
        }
    }

    pub fn code(self) -> u64 {
        match self {
            MoveOrder::MoveTo(_) => 0,
            MoveOrder::Follow => 1,
            MoveOrder::Advance => 2,
            MoveOrder::Charge => 3,
            MoveOrder::Hold => 4,
            MoveOrder::Fallback => 5,
            MoveOrder::Flank => 6,
            MoveOrder::Loot => 7,
        }
    }

    pub fn parse_simple(s: &str) -> Option<MoveOrder> {
        match s.trim().to_ascii_lowercase().as_str() {
            "follow" => Some(MoveOrder::Follow),
            "advance" => Some(MoveOrder::Advance),
            "charge" => Some(MoveOrder::Charge),
            "hold" => Some(MoveOrder::Hold),
            "fallback" | "regroup" => Some(MoveOrder::Fallback),
            "flank" => Some(MoveOrder::Flank),
            "loot" => Some(MoveOrder::Loot),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Formation {
    #[default]
    Loose,
    Line,
    Circle,
    Wedge,
}

impl Formation {
    pub const ALL: [Formation; 4] = [Formation::Loose, Formation::Line, Formation::Circle, Formation::Wedge];

    pub fn name(self) -> &'static str {
        match self {
            Formation::Loose => "loose",
            Formation::Line => "line",
            Formation::Circle => "circle",
            Formation::Wedge => "wedge",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Formation::Loose => "Loose",
            Formation::Line => "Line",
            Formation::Circle => "Circle",
            Formation::Wedge => "Wedge",
        }
    }

    pub fn parse(s: &str) -> Option<Formation> {
        match s.trim().to_ascii_lowercase().as_str() {
            "loose" => Some(Formation::Loose),
            "line" => Some(Formation::Line),
            "circle" => Some(Formation::Circle),
            "wedge" => Some(Formation::Wedge),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Stance {
    #[default]
    Engage,
    Stealth,
}

impl Stance {
    pub const ALL: [Stance; 2] = [Stance::Engage, Stance::Stealth];

    pub fn name(self) -> &'static str {
        match self {
            Stance::Engage => "engage",
            Stance::Stealth => "stealth",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Stance::Engage => "Engage",
            Stance::Stealth => "Stealth",
        }
    }

    pub fn parse(s: &str) -> Option<Stance> {
        match s.trim().to_ascii_lowercase().as_str() {
            "engage" => Some(Stance::Engage),
            "stealth" => Some(Stance::Stealth),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct GroupOrder {
    pub move_order: MoveOrder,
    pub formation: Formation,
    pub stance: Stance,
    pub order_point: Pt,
    pub facing: Pt,
    pub order_at: f64,
}

impl GroupOrder {
    pub fn initial(anchor: Pt, facing: Pt, now: f64) -> Self {
        let dir = if geom::len(facing) > 1e-6 { geom::norm(facing) } else { [1.0, 0.0] };
        Self {
            move_order: MoveOrder::Charge,
            formation: Formation::Loose,
            stance: Stance::Engage,
            order_point: anchor,
            facing: dir,
            order_at: now,
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Campaign {
    pub id: u32,
    pub kind: CampaignKind,
    pub attacker: usize,
    pub target_kingdom: usize,
    pub leader: u32,
    pub members: Vec<u32>,
    pub objective: Pt,
    pub phase: CampaignPhase,
    pub started_at: f64,
    pub expires_at: f64,
    pub progress: f64,
    pub loot: u32,
    pub player_joined: bool,
    pub heavy_order: GroupOrder,
    pub agile_order: GroupOrder,
}

impl Campaign {
    pub fn order_for(&self, group: PartyGroup) -> GroupOrder {
        match group {
            PartyGroup::Agile => self.agile_order,
            PartyGroup::All | PartyGroup::Heavy => self.heavy_order,
        }
    }

    pub fn set_move(&mut self, group: PartyGroup, order: MoveOrder, anchor: Pt, facing: Pt, now: f64) {
        let dir = if geom::len(facing) > 1e-6 { geom::norm(facing) } else { [1.0, 0.0] };
        let apply = |g: &mut GroupOrder| {
            g.move_order = order;
            g.order_point = match order {
                MoveOrder::MoveTo(pt) => pt,
                _ => anchor,
            };
            g.facing = dir;
            g.order_at = now;
        };
        match group {
            PartyGroup::All => {
                apply(&mut self.heavy_order);
                apply(&mut self.agile_order);
            }
            PartyGroup::Heavy => apply(&mut self.heavy_order),
            PartyGroup::Agile => apply(&mut self.agile_order),
        }
    }

    pub fn set_formation(&mut self, group: PartyGroup, formation: Formation, now: f64) {
        match group {
            PartyGroup::All => {
                self.heavy_order.formation = formation;
                self.heavy_order.order_at = now;
                self.agile_order.formation = formation;
                self.agile_order.order_at = now;
            }
            PartyGroup::Heavy => {
                self.heavy_order.formation = formation;
                self.heavy_order.order_at = now;
            }
            PartyGroup::Agile => {
                self.agile_order.formation = formation;
                self.agile_order.order_at = now;
            }
        }
    }

    pub fn set_stance(&mut self, group: PartyGroup, stance: Stance, now: f64) {
        match group {
            PartyGroup::All => {
                self.heavy_order.stance = stance;
                self.heavy_order.order_at = now;
                self.agile_order.stance = stance;
                self.agile_order.order_at = now;
            }
            PartyGroup::Heavy => {
                self.heavy_order.stance = stance;
                self.heavy_order.order_at = now;
            }
            PartyGroup::Agile => {
                self.agile_order.stance = stance;
                self.agile_order.order_at = now;
            }
        }
    }
}

pub fn agent_band_group(a: &Agent) -> PartyGroup {
    let heavy_kind = matches!(
        a.body.t.kind.as_str(),
        "eurasian_badger" | "red_fox" | "raccoon" | "dog"
    );
    if heavy_kind || a.body.t.mass >= 4.0 {
        PartyGroup::Heavy
    } else {
        PartyGroup::Agile
    }
}

pub fn band_group_of(sim: &Sim, i: usize) -> PartyGroup {
    sim.agents.get(i).map_or(PartyGroup::Agile, agent_band_group)
}

pub fn formation_slot(anchor: Pt, facing: Pt, formation: Formation, slot_idx: usize, count: usize) -> Pt {
    let n = count.max(1);
    let idx = slot_idx.min(n - 1);
    let fwd = if geom::len(facing) > 1e-6 { geom::norm(facing) } else { [1.0, 0.0] };
    let right = geom::perp(fwd);
    match formation {
        Formation::Loose => {
            if n == 1 {
                return anchor;
            }
            let ang = (idx as f64) * 2.399_963_229_728_653;
            let r = 2.6 + (idx as f64 / n as f64) * 2.4;
            [anchor[0] + ang.cos() * r, anchor[1] + ang.sin() * r]
        }
        Formation::Line => {
            let center = (n as f64 - 1.0) * 0.5;
            let lateral = (idx as f64 - center) * 1.8;
            geom::add(anchor, geom::mul(right, lateral))
        }
        Formation::Circle => {
            let r = (2.4 + n as f64 * 0.35).clamp(2.4, 5.0);
            let ang = std::f64::consts::TAU * (idx as f64) / (n as f64);
            let off = geom::add(geom::mul(fwd, ang.cos() * r), geom::mul(right, ang.sin() * r));
            geom::add(anchor, off)
        }
        Formation::Wedge => {
            if idx == 0 {
                return geom::add(anchor, geom::mul(fwd, 1.6));
            }
            let row = ((idx + 1) / 2) as f64;
            let side = if idx % 2 == 1 { 1.0 } else { -1.0 };
            let back = 1.6 - row * 1.6;
            let lat = side * row * 1.5;
            geom::add(anchor, geom::add(geom::mul(fwd, back), geom::mul(right, lat)))
        }
    }
}

pub fn active_for_agent(sim: &Sim, agent_id: u32) -> Option<&Campaign> {
    sim.campaigns.iter().find(|c| c.members.contains(&agent_id))
}

pub fn can_command_party(sim: &Sim, i: usize) -> bool {
    let Some(a) = sim.agents.get(i) else { return false };
    let Some(c) = active_for_agent(sim, a.id) else { return false };
    c.leader == a.id || (a.kingdom == Some(c.attacker) && matches!(a.rank, Rank::Warden | Rank::Ruler))
}

fn wake_band_for_order(sim: &mut Sim, c_idx: usize, group: PartyGroup, clear_react: bool, leader_idx: usize) {
    let members = sim.campaigns[c_idx].members.clone();
    let leader_id = sim.agents[leader_idx].id;
    for mid in members {
        if mid == leader_id {
            continue;
        }
        let j = mid as usize;
        if j >= sim.agents.len() {
            continue;
        }
        let g = agent_band_group(&sim.agents[j]);
        if group != PartyGroup::All && g != group {
            continue;
        }
        sim.agents[j].mind.next_think = 0.0;
        sim.agents[j].mind.until = None;
        if clear_react {
            sim.agents[j].mind.react = None;
            sim.agents[j].mind.chase = None;
        }
    }
}

fn emit_order_cue(sim: &mut Sim, i: usize, quiet: bool) {
    let now = sim.now();
    let a = &sim.agents[i];
    let s = &crate::senses::def().sound;
    let base_db = s.vocal.get(&a.body.t.kind).copied().unwrap_or(s.vocal["default"]);
    let db = if quiet { (base_db - 18.0).max(20.0) } else { base_db };
    let cue = crate::world::vocal_cue(&a.body.t.kind);
    sim.noises.push_back(Noise::new(a.body.p, a.body.indoor, db, now, a.id, NoiseKind::Call, a.kingdom, None, cue));
}

pub fn issue_party_move(sim: &mut Sim, i: usize, group: PartyGroup, order: MoveOrder) -> bool {
    if !can_command_party(sim, i) {
        return false;
    }
    let aid = sim.agents[i].id;
    let Some(pos) = sim.campaigns.iter().position(|c| c.members.contains(&aid)) else { return false };
    let now = sim.now();
    let p = sim.agents[i].body.p;
    let obj = sim.campaigns[pos].objective;
    let facing = match order {
        MoveOrder::Advance | MoveOrder::Charge | MoveOrder::Flank => {
            let v = geom::sub(obj, p);
            if geom::len(v) > 0.5 { geom::norm(v) } else { geom::heading(sim.agents[i].body.yaw) }
        }
        _ => geom::heading(sim.agents[i].body.yaw),
    };
    sim.campaigns[pos].set_move(group, order, p, facing, now);
    let quiet = sim.campaigns[pos].order_for(group).stance == Stance::Stealth && order != MoveOrder::Charge;
    emit_order_cue(sim, i, quiet);
    let clear_react = matches!(order, MoveOrder::Fallback | MoveOrder::Follow | MoveOrder::MoveTo(_) | MoveOrder::Hold);
    wake_band_for_order(sim, pos, group, clear_react, i);
    let who = match group {
        PartyGroup::All => "Party",
        PartyGroup::Heavy => "Heavy party",
        PartyGroup::Agile => "Agile party",
    };
    let msg = match order {
        MoveOrder::MoveTo(_) => format!("{who} moves to marked ground"),
        MoveOrder::Follow => format!("{who} rallies to follow you"),
        MoveOrder::Advance => format!("{who} advances in formation"),
        MoveOrder::Charge => format!("{who} charges forward!"),
        MoveOrder::Hold => format!("{who} holds this ground"),
        MoveOrder::Fallback => format!("{who} falls back to regroup"),
        MoveOrder::Flank => format!("{who} swings wide to flank"),
        MoveOrder::Loot => format!("{who} rushes the enemy stash"),
    };
    chronicle(sim, "order", msg);
    true
}

pub fn issue_party_formation(sim: &mut Sim, i: usize, group: PartyGroup, formation: Formation) -> bool {
    if !can_command_party(sim, i) {
        return false;
    }
    let aid = sim.agents[i].id;
    let Some(pos) = sim.campaigns.iter().position(|c| c.members.contains(&aid)) else { return false };
    let now = sim.now();
    sim.campaigns[pos].set_formation(group, formation, now);
    let quiet = sim.campaigns[pos].order_for(group).stance == Stance::Stealth;
    emit_order_cue(sim, i, quiet);
    wake_band_for_order(sim, pos, group, false, i);
    let who = match group {
        PartyGroup::All => "Party",
        PartyGroup::Heavy => "Heavy party",
        PartyGroup::Agile => "Agile party",
    };
    chronicle(sim, "order", format!("{who} forms {} formation", formation.name()));
    true
}

pub fn issue_party_stance(sim: &mut Sim, i: usize, group: PartyGroup, stance: Stance) -> bool {
    if !can_command_party(sim, i) {
        return false;
    }
    let aid = sim.agents[i].id;
    let Some(pos) = sim.campaigns.iter().position(|c| c.members.contains(&aid)) else { return false };
    let now = sim.now();
    sim.campaigns[pos].set_stance(group, stance, now);
    emit_order_cue(sim, i, stance == Stance::Stealth);
    wake_band_for_order(sim, pos, group, stance == Stance::Stealth, i);
    let who = match group {
        PartyGroup::All => "Party",
        PartyGroup::Heavy => "Heavy party",
        PartyGroup::Agile => "Agile party",
    };
    let msg = match stance {
        Stance::Engage => format!("{who} readies to engage freely"),
        Stance::Stealth => format!("{who} drops low into stealth"),
    };
    chronicle(sim, "order", msg);
    true
}

pub fn campaign_order_for(sim: &Sim, i: usize) -> Option<GroupOrder> {
    let a = sim.agents.get(i)?;
    let c = active_for_agent(sim, a.id)?;
    Some(c.order_for(agent_band_group(a)))
}

pub fn campaign_gait_for(sim: &Sim, i: usize) -> Gait {
    let Some(a) = sim.agents.get(i) else { return Gait::Run };
    let Some(ord) = campaign_order_for(sim, i) else { return Gait::Run };
    if ord.stance == Stance::Stealth && !matches!(ord.move_order, MoveOrder::Charge | MoveOrder::Fallback) {
        return Gait::Sneak;
    }
    match ord.move_order {
        MoveOrder::Advance => {
            if let Some(tgt) = campaign_target_for(sim, i) {
                if geom::dist(a.body.p, tgt) > 10.0 { Gait::Run } else { Gait::Walk }
            } else {
                Gait::Walk
            }
        }
        MoveOrder::Hold | MoveOrder::MoveTo(_) => {
            if let Some(tgt) = campaign_target_for(sim, i) {
                if geom::dist(a.body.p, tgt) > 6.0 { Gait::Run } else { Gait::Walk }
            } else {
                Gait::Walk
            }
        }
        _ => Gait::Run,
    }
}

pub fn opposing_campaign<'a>(sim: &'a Sim, c: &Campaign) -> Option<&'a Campaign> {
    sim.campaigns.iter().find(|o| {
        o.attacker == c.target_kingdom
            && o.target_kingdom == c.attacker
            && match c.kind {
                CampaignKind::Defence => o.kind != CampaignKind::Defence,
                _ => o.kind == CampaignKind::Defence,
            }
    })
}

fn default_objective_for(sim: &Sim, c: &Campaign, a: &Agent) -> Option<Pt> {
    match (c.kind, c.phase) {
        (CampaignKind::Raid, CampaignPhase::Returning) => sim.kingdom_den(c.attacker),
        (CampaignKind::Raid, _) if a.cargo > 0 => sim.kingdom_den(c.attacker),
        (CampaignKind::Defence, _) => {
            if let Some(inv) = opposing_campaign(sim, c).filter(|o| o.kind == CampaignKind::Raid && o.phase == CampaignPhase::Returning) {
                let carrier = inv
                    .members
                    .iter()
                    .filter_map(|&id| sim.agents.get(id as usize))
                    .filter(|o| o.present && !o.sheltered && o.vitals.health > 0.0 && o.cargo > 0)
                    .min_by(|x, y| geom::dist(a.body.p, x.body.p).total_cmp(&geom::dist(a.body.p, y.body.p)));
                if let Some(raider) = carrier {
                    return Some(raider.body.p);
                }
            }
            Some(c.objective)
        }
        _ => Some(c.objective),
    }
}

pub fn campaign_target_for(sim: &Sim, i: usize) -> Option<Pt> {
    let a = &sim.agents[i];
    let c = active_for_agent(sim, a.id)?;
    let grp = agent_band_group(a);
    let ord = c.order_for(grp);
    let leader_agent = sim.agents.get(c.leader as usize).filter(|o| o.present && o.vitals.health > 0.0);
    let leader_p = leader_agent.map_or(ord.order_point, |l| l.body.p);
    let leader_fwd = leader_agent.map_or(ord.facing, |l| geom::heading(l.body.yaw));
    let obj_p = default_objective_for(sim, c, a)?;

    if a.id == c.leader && ord.move_order == MoveOrder::Charge {
        return Some(obj_p);
    }

    let (anchor, axis) = match ord.move_order {
        MoveOrder::MoveTo(pt) => (pt, ord.facing),
        MoveOrder::Hold => (ord.order_point, ord.facing),
        MoveOrder::Follow => {
            let behind = geom::sub(leader_p, geom::mul(leader_fwd, 2.2));
            (behind, leader_fwd)
        }
        MoveOrder::Fallback => {
            let retreat = sim.kingdom_den(c.attacker).unwrap_or(ord.order_point);
            let axis = geom::sub(c.objective, retreat);
            (retreat, axis)
        }
        MoveOrder::Advance => {
            let to = geom::sub(obj_p, leader_p);
            let d = geom::len(to);
            let step_p = if d > 10.0 {
                geom::add(leader_p, geom::mul(geom::norm(to), 10.0))
            } else {
                obj_p
            };
            (step_p, to)
        }
        MoveOrder::Charge => {
            let axis = geom::sub(obj_p, leader_p);
            (obj_p, axis)
        }
        MoveOrder::Flank => {
            let to = geom::sub(obj_p, leader_p);
            let fwd = if geom::len(to) > 1e-6 { geom::norm(to) } else { ord.facing };
            let side_sign = if grp == PartyGroup::Agile { 1.0 } else { -1.0 };
            let wing = geom::mul(geom::perp(fwd), side_sign * 14.0);
            let flank_wp = geom::add(geom::lerp(leader_p, obj_p, 0.65), wing);
            if geom::dist(a.body.p, flank_wp) <= 6.0 {
                (obj_p, geom::sub(obj_p, a.body.p))
            } else {
                (flank_wp, fwd)
            }
        }
        MoveOrder::Loot => {
            if a.cargo > 0 {
                let home = sim.kingdom_den(c.attacker).unwrap_or(ord.order_point);
                (home, geom::sub(home, a.body.p))
            } else {
                let tgt = sim.kingdom_den(c.target_kingdom).unwrap_or(c.objective);
                (tgt, geom::sub(tgt, leader_p))
            }
        }
    };

    let mut peers: Vec<u32> = c
        .members
        .iter()
        .copied()
        .filter(|&mid| {
            mid != c.leader
                && sim.agents.get(mid as usize).is_some_and(|o| {
                    o.present && o.vitals.health > 0.0 && agent_band_group(o) == grp
                })
        })
        .collect();
    if peers.is_empty() || !peers.contains(&a.id) {
        peers.push(a.id);
    }
    let slot_idx = peers.iter().position(|&id| id == a.id).unwrap_or(0);
    Some(formation_slot(anchor, axis, ord.formation, slot_idx, peers.len()))
}

pub fn can_start(sim: &Sim, i: usize, kind: CampaignKind, target: usize) -> bool {
    if kind == CampaignKind::Defence {
        return false;
    }
    let a = &sim.agents[i];
    let Some(k) = a.kingdom.filter(|&k| k < sim.kingdoms.len()) else { return false };
    if target >= sim.kingdoms.len() || target == k || sim.layer.kingdoms[target].members == 0 {
        return false;
    }
    if active_for_agent(sim, a.id).is_some() {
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
    if kind == CampaignKind::Skirmish {
        let target_seat = sim.layer.kingdoms[target].seat;
        let has_frontier_den = (0..sim.layer.dens.len())
            .any(|di| Some(di) != target_seat && den_owner(sim, di) == Some(target));
        if !has_frontier_den {
            return false;
        }
    }
    !sim.campaigns.iter().any(|c| c.attacker == k && c.kind != CampaignKind::Defence)
}

pub fn skirmish_point(sim: &Sim, a: usize, b: usize, body: &crate::body::Body) -> Option<Pt> {
    let sa = sim.kingdom_den(a)?;
    let b_seat_idx = sim.layer.kingdoms.get(b).and_then(|kg| kg.seat);
    let mut frontier_dens: Vec<(f64, Pt)> = (0..sim.layer.dens.len())
        .filter(|&di| Some(di) != b_seat_idx && den_owner(sim, di) == Some(b))
        .filter_map(|di| {
            let raw = sim.den_spot(di)?;
            let pt = sim.nav.as_ref().and_then(|n| n.snap(body, raw)).unwrap_or(raw);
            Some((geom::dist(pt, sa), pt))
        })
        .collect();
    frontier_dens.sort_by(|x, y| x.0.total_cmp(&y.0));
    frontier_dens.first().map(|&(_, pt)| pt)
}

fn recruit_band(sim: &Sim, k: usize, leader_idx: usize, anchor: Pt) -> Vec<u32> {
    let d = def();
    let sun = sim.clock.sun();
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
                && o.body.t.active_at(sun)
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
            (prio, geom::dist(o.body.p, anchor), o.id)
        })
        .collect();
    cands.sort_by(|x, y| x.0.cmp(&y.0).then(x.1.total_cmp(&y.1)).then(x.2.cmp(&y.2)));
    for (_, _, id) in cands.into_iter().take(d.campaign_max_party.saturating_sub(1)) {
        members.push(id);
    }
    members
}

pub fn start_campaign(sim: &mut Sim, leader_idx: usize, kind: CampaignKind, target: usize) -> Option<u32> {
    if !can_start(sim, leader_idx, kind, target) {
        return None;
    }
    let attacker = sim.agents[leader_idx].kingdom?;
    let leader_body = sim.agents[leader_idx].body.clone();
    let objective = match kind {
        CampaignKind::Skirmish => skirmish_point(sim, attacker, target, &leader_body)?,
        CampaignKind::Raid => sim.kingdom_den(target)?,
        CampaignKind::Defence => return None,
    };
    let members = recruit_band(sim, attacker, leader_idx, leader_body.p);
    let is_player_led = Some(leader_idx) == sim.player;
    if !is_player_led && members.len() < def().campaign_min_party {
        return None;
    }
    let now = sim.now();
    let id = sim.next_campaign_id;
    sim.next_campaign_id += 1;
    let leader_id = sim.agents[leader_idx].id;
    let leader_name = sim.agents[leader_idx].name.clone();
    let count = members.len();
    let facing = geom::sub(objective, leader_body.p);
    let init_order = GroupOrder::initial(leader_body.p, facing, now);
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
        heavy_order: init_order,
        agile_order: init_order,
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
            "{} a stash raid for {an} against {tn} ({count} strong)",
            crate::act::actor_verb(&leader_name, "lead", "leads")
        ),
        CampaignKind::Defence => String::new(),
    };
    chronicle(sim, "campaign", msg);
    if kind == CampaignKind::Skirmish {
        raise_defence(sim, target, attacker, objective);
    }
    Some(id)
}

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
    let sun = sim.clock.sun();
    let leader_idx = ruler_of(sim, defender_k)
        .filter(|r| r.present && !r.sheltered && !is_asleep(sim, r.id as usize) && r.body.t.active_at(sun) && Some(r.id as usize) != sim.player)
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
                        && o.body.t.active_at(sun)
                        && o.vitals.health > 0.35
                        && o.kingdom == Some(defender_k)
                })
                .min_by(|(_, a), (_, b)| {
                    b.rank
                        .cmp(&a.rank)
                        .then(geom::dist(a.body.p, objective).total_cmp(&geom::dist(b.body.p, objective)))
                })
                .map(|(j, _)| j)
        })
        .or_else(|| {
            sim.player.filter(|&p| sim.agents[p].kingdom == Some(defender_k) && sim.agents[p].vitals.health > 0.0)
        })?;
    let members = recruit_band(sim, defender_k, leader_idx, objective);
    let now = sim.now();
    let id = sim.next_campaign_id;
    sim.next_campaign_id += 1;
    let leader_id = sim.agents[leader_idx].id;
    let leader_name = sim.agents[leader_idx].name.clone();
    let leader_p = sim.agents[leader_idx].body.p;
    let is_player_led = Some(leader_idx) == sim.player;
    let count = members.len();
    let init_order = GroupOrder::initial(objective, geom::sub(objective, leader_p), now);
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
        player_joined: is_player_led,
        heavy_order: init_order,
        agile_order: init_order,
    });
    let dn = name_of(&sim.layer, defender_k).to_string();
    let inv = name_of(&sim.layer, invading_k).to_string();
    let noun = if count == 1 { "defender" } else { "defenders" };
    let verb = crate::act::actor_verb(&leader_name, "rally", "rallies");
    chronicle(sim, "defence", format!("{verb} {dn} to repel {inv} ({count} {noun})"));
    Some(id)
}

pub fn can_join_campaign(sim: &Sim, i: usize, campaign_id: u32) -> bool {
    let a = &sim.agents[i];
    if a.body.t.person {
        return false;
    }
    let Some(c) = sim.campaigns.iter().find(|c| c.id == campaign_id) else { return false };
    if c.members.contains(&a.id) || active_for_agent(sim, a.id).is_some() {
        return false;
    }
    if social::is_exiled(sim, c.attacker) {
        return false;
    }
    if Some(i) == sim.player {
        if !sim.is_kingdom_discovered(c.attacker) {
            return false;
        }
        if a.kingdom != Some(c.attacker)
            && c.kind != CampaignKind::Defence
            && social::cred_of(sim, c.attacker) < def().join_cred / 2
        {
            return false;
        }
    }
    match a.kingdom {
        Some(k) => k == c.attacker,
        None => true,
    }
}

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

pub fn apply_border_shift(sim: &mut Sim, winner: usize, loser: usize, center: Pt) -> usize {
    let base_radius = def().skirmish_strip_m;
    let loser_seat = sim.layer.kingdoms.get(loser).and_then(|kg| kg.seat);
    let r2 = base_radius * base_radius;
    let mut candidates: Vec<(f64, usize)> = (0..sim.layer.dens.len())
        .filter(|&d_idx| Some(d_idx) != loser_seat && sim.den_owners.get(d_idx).copied().flatten() == Some(loser))
        .filter_map(|d_idx| {
            let spot = sim.den_spot(d_idx).unwrap_or(sim.layer.dens[d_idx].p);
            let dx = spot[0] - center[0];
            let dy = spot[1] - center[1];
            let d2 = dx * dx + dy * dy;
            (d2 <= r2).then_some((d2, d_idx))
        })
        .collect();
    candidates.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    let captured: Vec<usize> = candidates.into_iter().take(2).map(|(_, di)| di).collect();
    if captured.is_empty() {
        return 0;
    }
    let mut transferred = 0usize;
    let player_id = sim.player.map(|p| sim.agents[p].id);
    for d_idx in captured {
        if let Some(slot) = sim.den_owners.get_mut(d_idx) {
            *slot = Some(winner);
        }
        transferred += 1;
        let fallback_den = loser_seat.or_else(|| {
            (0..sim.layer.dens.len()).find(|&di| sim.den_owners.get(di).copied().flatten() == Some(loser))
        });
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
    sim.dens_captured += transferred;
    sim.recompute_territory();
    let wn = name_of(&sim.layer, winner).to_string();
    let ln = name_of(&sim.layer, loser).to_string();
    let den_note = match transferred {
        1 => " and claims 1 den".into(),
        n => format!(" and claims {n} dens"),
    };
    chronicle(sim, "border", format!("{wn} pushes back {ln}'s border{den_note}"));
    transferred
}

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

pub fn cancel_between(sim: &mut Sim, a: usize, b: usize, skirmish_only: bool) {
    let mut cancelled_pairs: Vec<(usize, usize)> = Vec::new();
    sim.campaigns.retain(|c| {
        let same_pair = (c.attacker == a && c.target_kingdom == b) || (c.attacker == b && c.target_kingdom == a);
        if !same_pair {
            return true;
        }
        let drop_it = if skirmish_only { c.kind == CampaignKind::Skirmish } else { true };
        if drop_it && c.kind != CampaignKind::Defence {
            cancelled_pairs.push((c.target_kingdom, c.attacker));
        }
        !drop_it
    });
    for (def_k, inv_k) in cancelled_pairs {
        close_defence(sim, def_k, inv_k);
    }
}

pub fn on_raid_delivered(sim: &mut Sim, agent_idx: usize, k: usize) {
    let aid = sim.agents[agent_idx].id;
    let won = sim
        .campaigns
        .iter()
        .position(|c| c.kind == CampaignKind::Raid && c.attacker == k && c.members.contains(&aid) && c.loot > 0);
    if let Some(pos) = won {
        let c = sim.campaigns.remove(pos);
        let now = sim.now();
        sim.kingdoms[c.attacker].last_campaign_at = Some(now);
        sim.kingdoms[c.target_kingdom].last_targeted_at = Some(now);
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
            chronicle(sim, "raid", format!("{an}'s raid returns with loot from {tn}'s stash"));
        }
        CampaignKind::Defence => {
            chronicle(sim, "defence", format!("{an}'s defenders repel {tn}"));
        }
    }
    for &mid in &c.members {
        let idx = mid as usize;
        if idx < sim.agents.len() && sim.agents[idx].vitals.health > 0.0 {
            sim.train_skill(idx, Skill::Combat, 3.5);
            sim.train_skill(idx, Skill::Athletics, 1.5);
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

pub fn step_campaigns(sim: &mut Sim) {
    let now = sim.now();
    let d = def();
    if now < sim.next_campaign_tick {
        return;
    }
    let dt = d.campaign_tick_s;
    sim.next_campaign_tick = now + dt;

    let obj_r2 = d.campaign_objective_m * d.campaign_objective_m;
    let player_id = sim.player.map(|i| sim.agents[i].id);
    let mut to_resolve: Vec<(usize, bool)> = Vec::new();
    let mut need_defence: Vec<(usize, usize, Pt)> = Vec::new();

    let mut campaigns = std::mem::take(&mut sim.campaigns);
    let offensive_pairs: Vec<(usize, usize)> = campaigns
        .iter()
        .filter(|c| c.kind != CampaignKind::Defence)
        .map(|c| (c.attacker, c.target_kingdom))
        .collect();
    let defence_volunteers: Vec<(usize, usize, Vec<u32>)> = campaigns
        .iter()
        .filter(|c| c.kind == CampaignKind::Defence)
        .map(|c| (c.attacker, c.target_kingdom, c.members.clone()))
        .collect();
    for (idx, c) in campaigns.iter_mut().enumerate() {
        c.members.retain(|&id| {
            sim.agents.get(id as usize).is_some_and(|a| {
                a.present
                    && a.vitals.health > 0.0
                    && (Some(id) == player_id || (!a.sheltered && !is_asleep(sim, id as usize)))
            })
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
                        let is_def_member = o.kingdom == Some(c.target_kingdom)
                            || defence_volunteers
                                .iter()
                                .any(|(dk, inv, ms)| *dk == c.target_kingdom && *inv == c.attacker && ms.contains(&o.id));
                        o.present
                            && !o.sheltered
                            && o.vitals.health > 0.0
                            && is_def_member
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
                        let mult = if attackers_at == 0.0 { 1.75 } else { 1.0 };
                        c.progress = (c.progress - step * mult).max(-1.0);
                    } else if attackers_at == 0.0 && defenders_at == 0.0 {
                        c.progress = (c.progress - step * 0.35).max(-1.0);
                    }
                    if c.progress >= 1.0 {
                        to_resolve.push((idx, true));
                    } else if c.progress <= -1.0 {
                        to_resolve.push((idx, false));
                    }
                }
            }
            CampaignKind::Raid => {
                if c.phase == CampaignPhase::Advancing {
                    let raid_spotted = attackers_at > 0.0
                        || c.members.iter().any(|&id| {
                            sim.agents.get(id as usize).is_some_and(|a| {
                                a.present
                                    && !a.sheltered
                                    && a.vitals.health > 0.0
                                    && (controller_at(sim, a.body.p) == Some(c.target_kingdom)
                                        || geom::dist(a.body.p, c.objective) <= 36.0)
                            })
                        });
                    if raid_spotted {
                        need_defence.push((c.target_kingdom, c.attacker, c.objective));
                    }
                    if attackers_at > 0.0 {
                        c.phase = CampaignPhase::Contesting;
                    }
                }
                let raid_failed = (c.phase == CampaignPhase::Contesting && sim.kingdoms[c.target_kingdom].stash == 0 && c.loot == 0)
                    || (c.phase == CampaignPhase::Returning
                        && c.loot > 0
                        && !c.members.iter().any(|&id| sim.agents.get(id as usize).is_some_and(|a| a.cargo > 0)));
                if raid_failed {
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

    to_resolve.sort_by(|a, b| b.0.cmp(&a.0));
    to_resolve.dedup_by_key(|x| x.0);
    for (idx, won) in to_resolve {
        if idx >= sim.campaigns.len() {
            continue;
        }
        let c = sim.campaigns.remove(idx);
        if c.kind != CampaignKind::Defence {
            sim.kingdoms[c.attacker].last_campaign_at = Some(now);
            sim.kingdoms[c.target_kingdom].last_targeted_at = Some(now);
        }
        if won {
            finish_campaign_victory(sim, &c);
            if c.kind != CampaignKind::Defence {
                close_defence(sim, c.target_kingdom, c.attacker);
            }
        } else if c.kind != CampaignKind::Defence {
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

    let offensive_count = sim.campaigns.iter().filter(|c| c.kind != CampaignKind::Defence).count();
    if sim.spec.bare || sim.kingdoms.len() < 2 || now < sim.next_ai_campaign || offensive_count >= 2 {
        return;
    }
    sim.next_ai_campaign = now + 30.0;
    let sun = sim.clock.sun();
    let target_breather = d.campaign_cooldown_s * 0.5;
    let mut rng = Rng::new(sim.spec.seed).fork(sim.clock.tick ^ 0xCA11_0003);
    for k in 0..sim.kingdoms.len() {
        if sim.campaigns.iter().filter(|c| c.kind != CampaignKind::Defence).count() >= 2 {
            break;
        }
        if sim.kingdoms[k].last_campaign_at.is_some_and(|t| now - t < d.campaign_cooldown_s) {
            continue;
        }
        if sim.campaigns.iter().any(|c| c.attacker == k && c.kind != CampaignKind::Defence) {
            continue;
        }
        let leader = sim
            .agents
            .iter()
            .enumerate()
            .find(|&(j, o)| {
                Some(o.id) != player_id
                    && o.present
                    && !o.sheltered
                    && !is_asleep(sim, j)
                    && o.body.t.active_at(sun)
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
                let rested = sim.kingdoms[t].last_targeted_at.is_none_or(|lt| now - lt >= target_breather);
                let under_attack = sim.campaigns.iter().any(|c| c.kind != CampaignKind::Defence && c.target_kingdom == t);
                (dip != Diplomacy::Peace && rested && !under_attack).then_some((t, dip))
            })
            .collect();
        if hostile.is_empty() {
            continue;
        }
        let (target, dip) = hostile[rng.below(hostile.len())];
        let target_awake = sim
            .agents
            .iter()
            .enumerate()
            .filter(|&(j, o)| {
                o.kingdom == Some(target)
                    && o.present
                    && o.vitals.health > 0.35
                    && (Some(o.id) == player_id || (!o.sheltered && !is_asleep(sim, j) && o.body.t.active_at(sun)))
            })
            .count();
        let target_has_player = sim.player.is_some_and(|p| sim.agents[p].kingdom == Some(target));
        let skirmish_fair = target_awake >= d.campaign_min_party || target_has_player;
        let my_stash = sim.kingdoms[k].stash;
        let their_stash = sim.kingdoms[target].stash;
        let raid_needed = their_stash > 0
            && (my_stash < 6 || (dip == Diplomacy::War && my_stash < 8 && their_stash >= 3))
            && (target_awake >= d.campaign_min_party || target_has_player || (target_awake >= 1 && my_stash <= 2));
        let kind = if dip == Diplomacy::War && skirmish_fair && (!raid_needed || rng.chance(0.65)) {
            CampaignKind::Skirmish
        } else if raid_needed {
            CampaignKind::Raid
        } else {
            continue;
        };
        start_campaign(sim, leader_idx, kind, target);
    }
}
