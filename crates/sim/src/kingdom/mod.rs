pub mod campaign;
pub mod diplomacy;
pub mod quest;
pub mod social;

pub use campaign::{
    active_for_agent, agent_band_group, apply_border_shift, band_group_of, campaign_gait_for,
    campaign_order_for, campaign_target_for, can_command_party, can_join_campaign, can_start,
    formation_slot, issue_party_formation, issue_party_move, issue_party_stance, join_campaign,
    on_raid_delivered, on_raid_loot, opposing_campaign, raise_defence, start_campaign,
    step_campaigns, PartyGroup, Campaign, CampaignKind, CampaignPhase, Formation, GroupOrder,
    MoveOrder, Stance,
};
pub use diplomacy::{get as diplomacy_of, neighbors, set as set_diplomacy, step_diplomacy, Diplomacy};
pub use quest::{
    accept_quest, offered_for, offered_for_agent, offered_quests_for, on_den_repaired,
    on_food_dropped_for_quest, on_food_foraged, on_kingdom_den_fortified, on_stash_stocked,
    on_trespasser_driven_off, on_vacant_den_inspected, step_quest, Quest, QuestKind,
};
pub use social::{
    adjust_trust, attitude, award_cred, award_prestige, can_join, check_succession, cred_of,
    decay_memories, exile_from, human_descriptor, init_societies, is_exiled, join_kingdom,
    leave_kingdom, pet_name, trust_of, Attitude, Rank,
};

pub const MAX_DEN_FORTIFY: u8 = 3;
pub const MAX_KINGDOM_DEN_FORTIFY: u8 = 5;

use crate::act::StashAt;
use crate::body::nav::Walker;
use crate::body::Gait;
use crate::clock::Clock;
use crate::geom::{self, Pt};
use crate::world::{Agent, CargoKind, InteractionEvent, InteractionKind, Noise, NoiseKind, Sim};
use map::game::GameLayer;
use map::schema::Map;
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    pub stash_reach_m: f64,
    pub max_stash: u32,
    pub den_alert_m: f64,
    pub drop_hours: f64,
    pub max_drops: usize,
    pub hedge_thick_m: f64,
    pub shrub_clear_h: f64,
    pub ha_per_kingdom: f64,
    pub cluster_rounds: usize,
    pub border_step_m: f64,
    pub neighbor_gap_m: f64,
    pub challenge_mass_ratio: f64,
    pub min_challenge_raw_ratio: f64,
    pub bold_mass_ratio: f64,
    pub pack_m: f64,
    pub pack_bonus: f64,
    pub pack_max: usize,
    pub turf_bonus: f64,
    pub turf_nerve_mult: f64,
    pub call_cooldown_s: f64,
    pub predator_m: f64,
    pub flee_nerve: f64,
    pub contact_nerve: f64,
    pub contact_hurt: f64,
    pub contact_cooldown_s: f64,
    pub greet_nerve: f64,
    pub greet_cooldown_s: f64,
    pub rally_m: f64,
    pub rally_s: f64,
    pub alarm_aware: f64,
    pub defence_cooldown_s: f64,
    pub spray_m: f64,
    pub spray_half_angle_deg: f64,
    pub spray_nerve: f64,
    pub spray_windup_s: f64,
    pub spray_turn_s: f64,
    pub spray_miss_cooldown_s: f64,
    pub pet_flee_m: f64,
    pub pet_flee_hold_s: f64,
    pub pet_fence_m: f64,
    pub pet_fence_beyond_m: f64,
    pub gift: GiftDef,
    pub repair: RepairDef,
    pub curl_damage_mult: f64,
    pub curl_recoil_hurt: f64,
    pub curl_recoil_nerve: f64,
    pub stand_nerve_mult: f64,
    pub stand_counter_nerve: f64,
    pub stand_counter_hurt: f64,
    pub ruler_bonus: f64,
    pub ruler_rally_mult: f64,
    pub ruler_nerve_mult: f64,
    pub warden_share: f64,
    pub succession_margin: i32,
    pub join_cred: i32,
    pub warden_cred: i32,
    pub ruler_cred: i32,
    pub cred_stash: i32,
    pub cred_quest: i32,
    pub cred_campaign_join: i32,
    pub cred_campaign_win: i32,
    pub quest_trust_gain: f64,
    pub exile_hours: f64,
    pub diplomacy_tick_s: f64,
    pub campaign_tick_s: f64,
    pub campaign_min_party: usize,
    pub campaign_max_party: usize,
    pub campaign_duration_s: f64,
    pub campaign_cooldown_s: f64,
    pub campaign_objective_m: f64,
    pub skirmish_strip_m: f64,
    pub skirmish_win_s: f64,
    pub ignore_trust: f64,
    pub greet_trust: f64,
    pub grudge_trust: f64,
    pub familiar_per_s: f64,
    pub greet_trust_gain: f64,
    pub gift_trust_gain: f64,
    pub grudge_trust_loss: f64,
    pub memory_decay_per_day: f64,
    pub max_memory: usize,
    pub warn_s: f64,
    pub warn_nerve_per_s: f64,
    pub warn_close_m: f64,
    pub danger_radius_m: f64,
    pub danger_merge_m: f64,
    pub max_dangers: usize,
    pub risk_weight_m: f64,
    pub rival_turf_penalty_m: f64,
    pub hungry_forage_at: f64,
    pub cross_border_smell_mult: f64,
    pub patrol_m: f64,
    pub concealed_dens: Vec<String>,
    pub max_chronicle: usize,
    pub animal_smell_scale: f64,
    pub animal_smell_rate: f64,
    pub scent_ref_kg: f64,
    pub scent_size: [f64; 2],
    pub track_step_m: f64,
    pub track_mins: f64,
    pub max_tracks: usize,
    pub names: Vec<String>,
    pub spawn: SpawnDef,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpawnDef {
    pub neighbour_min_m: f64,
    pub neighbour_max_m: f64,
    pub neighbour_bonus: f64,
    pub neighbour_cap: usize,
    pub neighbour_ground_m: f64,
    pub neighbour_big_kg: f64,
    pub arrival_reach_m: f64,
    pub arrival_ahead_m: [f64; 2],
    pub arrival_side_m: f64,
    pub arrival_view_z_m: f64,
    pub arrival_hiding_surfaces: Vec<String>,
    pub neighbour_small_weight: f64,
    pub vacant_radius_m: f64,
    pub vacant_den_near_m: f64,
    pub vacant_den_bonus: f64,
    pub den_crowd_m: f64,
    pub den_crowd_pen: f64,
    pub shrub_pen: f64,
    pub view_m: f64,
}

static D: OnceLock<Def> = OnceLock::new();
pub fn def() -> &'static Def {
    map::defs::once(&D, "sim/kingdom")
}

#[derive(Clone, Debug, Serialize)]
pub struct DangerSpot {
    pub p: Pt,
    pub radius: f64,
    pub until: f64,
    pub severity: f64,
}

#[derive(Clone, Debug, Serialize)]
pub struct ChronicleEntry {
    pub utc: String,
    pub local: String,
    pub kind: &'static str,
    pub text: String,
    #[serde(skip)]
    pub t: f64,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct KingdomState {
    #[serde(skip)]
    pub dangers: Vec<DangerSpot>,
    pub ruler: Option<u32>,
    #[serde(skip)]
    pub last_gather_at: Option<f64>,
    #[serde(skip)]
    pub last_cache_note: Option<f64>,
    #[serde(skip)]
    pub last_campaign_at: Option<f64>,
    #[serde(skip)]
    pub last_targeted_at: Option<f64>,
    pub stash: u32,
    pub stash_kcal: f64,
    pub fortified: u8,
    pub skirmishes: u32,
    pub standoffs: u32,
    pub rallies: u32,
    pub raids: u32,
    pub gatherings: u32,
}

#[derive(Clone, Debug, Serialize)]
pub struct Dropped {
    pub p: Pt,
    pub z: f64,
    pub kind: CargoKind,
    pub item: String,
    pub kcal: f64,
    pub at: f64,
    pub owner: Option<usize>,
    pub by: Option<u32>,
}

impl Dropped {
    pub fn is_food(&self) -> bool {
        self.kind == CargoKind::Food
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GiftDef {
    pub join: String,
    pub hand_m: f64,
    pub far_m: f64,
    pub near_m: f64,
    pub bring_s: f64,
    pub clear_m: f64,
    pub species: std::collections::BTreeMap<String, String>,
    pub quest: std::collections::BTreeMap<String, String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RepairDef {
    pub kinds: Vec<String>,
    pub ground_m: f64,
    pub reach_m: f64,
    pub steps: u8,
    pub giver_wait_s: f64,
    pub settle_s: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct BuiltHole {
    pub p: Pt,
    pub z: f64,
    pub braced: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct DenBuild {
    pub spill: u8,
    pub entrance_repaired: bool,
    pub lined: u8,
    pub holes: Vec<BuiltHole>,
    pub cover: bool,
}

impl DenBuild {
    pub fn tier(&self) -> u8 {
        (self.entrance_repaired as u8 + self.lined.min(1) + (!self.holes.is_empty()) as u8 + self.cover as u8).min(MAX_DEN_FORTIFY)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum Work {
    Repair,
    Line,
    BoltHole,
    Clear,
}

#[derive(Clone, Debug, Serialize)]
pub struct TrackMark {
    pub p: Pt,
    pub yaw: f64,
    pub species: String,
    pub kingdom: Option<usize>,
    pub at: f64,
}

impl TrackMark {
    pub fn strength(&self, now: f64) -> f64 {
        let life = def().track_mins * 60.0;
        if life <= 0.0 {
            return 0.0;
        }
        (1.0 - (now - self.at).max(0.0) / life).clamp(0.0, 1.0)
    }
}

pub fn actor_label(a: &Agent) -> String {
    if a.body.t.person {
        return if a.name.is_empty() { "a passerby".into() } else { a.name.clone() };
    }
    let kind = a.body.t.kind.replace('_', " ");
    let role_tag = if a.role.is_empty() {
        match a.rank {
            Rank::Ruler => ", ruler",
            Rank::Warden => ", warden",
            _ => "",
        }
    } else {
        ""
    };
    if a.name.is_empty() {
        kind
    } else if a.name.eq_ignore_ascii_case("you") {
        a.name.clone()
    } else {
        format!("{} ({kind}{role_tag})", a.name)
    }
}

pub fn effective_kingdom(sim: &Sim, a: &Agent) -> Option<usize> {
    a.kingdom.or_else(|| campaign::active_for_agent(sim, a.id).map(|c| c.attacker))
}

pub fn in_rings(p: Pt, rings: &[Vec<Pt>]) -> bool {
    let Some(outer) = rings.first() else { return false };
    if !geom::inside(p, geom::open_ring_slice(outer)) {
        return false;
    }
    !rings.iter().skip(1).any(|hole| geom::inside(p, geom::open_ring_slice(hole)))
}

pub fn kingdom_at(layer: &GameLayer, p: Pt) -> Option<usize> {
    layer.kingdoms.iter().position(|k| in_rings(p, &k.rings))
}

pub fn nearest_kingdom(layer: &GameLayer, p: Pt) -> Option<usize> {
    (0..layer.kingdoms.len())
        .filter_map(|k| seat_of(layer, k).map(|s| (k, geom::dist(p, s))))
        .min_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)))
        .map(|(k, _)| k)
}

pub fn controller_at(sim: &Sim, p: Pt) -> Option<usize> {
    sim.territory.owner_at(p)
}

pub fn den_owner(sim: &Sim, d_idx: usize) -> Option<usize> {
    sim.den_owners.get(d_idx).copied().flatten()
}

pub fn is_vacant_den(sim: &Sim, d_idx: usize) -> bool {
    if d_idx >= sim.layer.dens.len() {
        return false;
    }
    if sim.den_owners.get(d_idx).copied().flatten().is_some() {
        return false;
    }
    if sim.player_home_den == Some(d_idx) {
        return false;
    }
    !sim.agents.iter().any(|a| a.vitals.health > 0.0 && a.den == Some(d_idx))
}

pub fn den_species_tier(den_species: &str, species: &str) -> u8 {
    let sp_canon = crate::skills::canonical_species(species);
    let den_canon = crate::skills::canonical_species(den_species);
    if den_canon == sp_canon {
        return 0;
    }
    let my_mass = crate::mind::traits::Traits::of(&sp_canon, 2.0, 1.0).map(|t| t.mass).unwrap_or(2.0);
    let den_mass = crate::mind::traits::Traits::of(&den_canon, 2.0, 1.0).map(|t| t.mass).unwrap_or(2.0);
    if den_mass >= my_mass * 0.4 && den_mass <= my_mass * 3.0 {
        1
    } else {
        2
    }
}

fn nearest_vacant_den_inner(sim: &Sim, i: Option<usize>, p: Pt, species: &str, max_dist: f64, gaze_dir: Option<[f64; 3]>) -> Option<(usize, f64)> {
    let mut best: Option<(f64, usize, f64)> = None;
    let tier_weight = if max_dist <= 6.0 { 2.5 } else { 18.0 };
    for di in 0..sim.layer.dens.len() {
        if !is_vacant_den(sim, di) {
            continue;
        }
        let spot = sim.den_spot(di).unwrap_or(sim.layer.dens[di].p);
        let dist = geom::dist(p, spot);
        if dist > max_dist {
            continue;
        }
        let mut gaze_sc = dist;
        if let Some(ai) = i {
            let b = &sim.agents[ai].body;
            let gz = sim.solids.ground(spot);
            let dn_z = sim.layer.dens[di].z;
            let elevated = dn_z.is_finite() && dn_z > gz + 0.35;
            if dn_z - b.z > crate::act::stand_reach(b) && !crate::act::is_climber(b) {
                continue;
            }
            if max_dist <= 6.0 && elevated && (dn_z - b.z).abs() > 2.0 {
                continue;
            }
            let sz = if elevated { dn_z } else { gz + 0.35 };
            if !sim.can_interact_point(ai, spot, sz, None, true) {
                continue;
            }
            let Some(sc) = sim.gaze_score(ai, spot, sz, gaze_dir) else { continue };
            gaze_sc = sc;
        }
        let tier = den_species_tier(&sim.layer.dens[di].species, species);
        let score = if gaze_dir.is_some() { gaze_sc + tier as f64 * tier_weight } else { dist + tier as f64 * tier_weight };
        if best.is_none_or(|(bs, bi, _)| score < bs || ((score - bs).abs() <= 1e-9 && di < bi)) {
            best = Some((score, di, dist));
        }
    }
    best.map(|(_, di, dist)| (di, dist))
}

pub fn nearest_vacant_den(sim: &Sim, p: Pt, species: &str, max_dist: f64) -> Option<(usize, f64)> {
    nearest_vacant_den_inner(sim, None, p, species, max_dist, None)
}

pub fn vacant_den_near_gaze(sim: &Sim, i: usize, max_dist: f64, gaze_dir: Option<[f64; 3]>) -> Option<(usize, f64)> {
    let a = sim.agents.get(i)?;
    if a.body.t.person {
        return None;
    }
    nearest_vacant_den_inner(sim, Some(i), a.body.p, &a.body.t.kind, max_dist, gaze_dir)
}

pub fn vacant_den_near(sim: &Sim, i: usize, max_dist: f64) -> Option<(usize, f64)> {
    vacant_den_near_gaze(sim, i, max_dist, None)
}

pub fn claim_den(sim: &mut Sim, i: usize) -> bool {
    if i >= sim.agents.len() || sim.agents[i].body.t.person {
        return false;
    }
    let Some((d_idx, _)) = vacant_den_near(sim, i, 4.5) else { return false };
    if Some(i) == sim.player {
        if let Some(old) = sim.player_home_den {
            if old != d_idx && sim.agents[i].kingdom.is_none() {
                sim.agents[i].dens.retain(|&x| x != old);
            }
        }
        sim.player_home_den = Some(d_idx);
        sim.discover_den(d_idx);
    }
    sim.agents[i].den = Some(d_idx);
    if !sim.agents[i].dens.contains(&d_idx) {
        sim.agents[i].dens.push(d_idx);
    }
    sim.train_skill(i, crate::skills::Skill::Construction, 4.5);
    let kind_lbl = crate::act::den_label(&sim.layer.dens[d_idx]);
    let aname = sim.agents[i].name.clone();
    if Some(i) == sim.player {
        sim.push_interaction_event(InteractionEvent {
            tick: sim.clock.tick,
            kind: InteractionKind::DenDiscovered,
            actor_id: sim.agents[i].id,
            target_id: None,
            den_idx: Some(d_idx),
            kingdom: sim.agents[i].kingdom,
            trust_before: 0.0,
            trust_after: 0.0,
            posture: "settles inside the shelter".into(),
            cue: "rest".into(),
            subtitle: format!("Claimed this {kind_lbl} as your den."),
        });
    }
    if let Some(k) = sim.agents[i].kingdom {
        if d_idx < sim.den_owners.len() {
            sim.den_owners[d_idx] = Some(k);
        }
        sim.recompute_territory();
        if Some(i) == sim.player {
            award_cred(sim, k, 2);
        }
        let kname = name_of(&sim.layer, k).to_string();
        chronicle(sim, "den", format!("{} a vacant {kind_lbl} for {kname}", crate::act::actor_verb(&aname, "claim", "claims")));
    } else {
        chronicle(sim, "den", format!("{} into a vacant {kind_lbl}", crate::act::actor_verb(&aname, "move", "moves")));
    }
    quest::on_vacant_den_inspected(sim, i, d_idx);
    true
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuildTarget {
    Seat(usize),
    Den(usize, Work),
}

fn seat_build_target(sim: &Sim, i: usize, gaze_dir: Option<[f64; 3]>) -> Option<usize> {
    let a = &sim.agents[i];
    if sim.now() < a.next_fortify {
        return None;
    }
    let k = seat_within_gaze(sim, i, 4.5, gaze_dir)?;
    let has_quest = Some(i) == sim.player && sim.active_quest.as_ref().is_some_and(|q| q.kind == QuestKind::FortifyDen && q.kingdom == Some(k));
    let allowed = a.kingdom == Some(k) || (has_quest && !is_exiled(sim, k));
    (allowed && (sim.kingdoms[k].fortified < MAX_KINGDOM_DEN_FORTIFY || has_quest)).then_some(k)
}

pub fn repair_target_gaze(sim: &Sim, i: usize, gaze_dir: Option<[f64; 3]>) -> Option<usize> {
    if Some(i) != sim.player {
        return None;
    }
    let di = sim.active_quest.as_ref().filter(|q| q.kind == QuestKind::RepairDen).and_then(|q| q.den_idx)?;
    if sim.den_build.get(di).is_none_or(|b| b.spill == 0) {
        return None;
    }
    let mouth = sim.layer.dens.get(di)?.p;
    let a = &sim.agents[i];
    let mz = sim.solids.ground(mouth) + 0.15;
    (geom::dist(a.body.p, mouth) <= def().repair.reach_m + a.body.t.radius
        && sim.can_interact_point(i, mouth, mz, None, true)
        && sim.gaze_score(i, mouth, mz, gaze_dir).is_some())
    .then_some(di)
}

pub fn build_target_gaze(sim: &Sim, i: usize, gaze_dir: Option<[f64; 3]>) -> Option<BuildTarget> {
    let a = sim.agents.get(i)?;
    if a.body.t.person || a.work.is_some() {
        return None;
    }
    if let Some(di) = repair_target_gaze(sim, i, gaze_dir) {
        return Some(BuildTarget::Den(di, Work::Repair));
    }
    let player = Some(i) == sim.player;
    let home = if player { sim.player_home_den.or(a.den) } else { a.den };
    let home_build = home.and_then(|di| sim.den_build.get(di).map(|b| (di, b)));
    if let Some((di, b)) = home_build {
        let in_chamber = sim.solids.burrow_den_at(a.body.p, a.body.z) == Some(di);
        let near_mouth = sim.den_spot(di).is_some_and(|spot| {
            let sz = sim.solids.ground(spot) + 0.35;
            geom::dist(a.body.p, spot) <= def().stash_reach_m && sim.can_interact_point(i, spot, sz, None, true) && sim.gaze_score(i, spot, sz, gaze_dir).is_some()
        });
        let dug = sim.solids.den_burrow(di).is_some_and(|db| !db.is_box);
        if a.cargo > 0 && dug {
            if a.cargo_kind == CargoKind::Brace && in_chamber {
                return Some(BuildTarget::Den(di, Work::BoltHole));
            }
            if a.cargo_kind == CargoKind::Bedding && (in_chamber || near_mouth) && b.lined < crate::body::def().den_build.line_stages {
                return Some(BuildTarget::Den(di, Work::Line));
            }
        }
        if let Some(k) = seat_build_target(sim, i, gaze_dir) {
            return Some(BuildTarget::Seat(k));
        }
        if near_mouth && (a.cargo == 0 || a.cargo_kind == CargoKind::Food) && (!b.entrance_repaired || !b.cover) && sim.now() >= a.next_fortify {
            return Some(BuildTarget::Den(di, Work::Clear));
        }
        return None;
    }
    seat_build_target(sim, i, gaze_dir).map(BuildTarget::Seat)
}

pub fn build_target(sim: &Sim, i: usize) -> Option<BuildTarget> {
    build_target_gaze(sim, i, None)
}

pub fn build_label(sim: &Sim, i: usize, t: BuildTarget) -> String {
    let a = &sim.agents[i];
    let carried = crate::act::material(&a.cargo_material).map_or("bedding", |m| m.label.as_str());
    match t {
        BuildTarget::Seat(k) => format!("fortify {}'s den", name_of(&sim.layer, k)),
        BuildTarget::Den(di, Work::Repair) => {
            let who = sim.active_quest.as_ref().filter(|q| q.den_idx == Some(di)).map_or("the", |q| q.giver_name.as_str());
            if who == "the" {
                "dig out and pack the entrance".into()
            } else {
                format!("dig out and pack {who}'s entrance")
            }
        }
        BuildTarget::Den(_, Work::Line) => format!("line the chamber with {carried}"),
        BuildTarget::Den(di, Work::BoltHole) => {
            if bolt_hole_exit(sim, di, a.body.yaw).is_some() {
                format!("dig a tunnel braced with {carried}")
            } else {
                "ground too hard here".into()
            }
        }
        BuildTarget::Den(di, Work::Clear) => {
            if sim.den_build.get(di).is_some_and(|b| b.entrance_repaired) {
                "pull cover over the entrance".into()
            } else {
                "clear the entrance".into()
            }
        }
    }
}

fn is_hedge(br: &map::schema::Barrier) -> bool {
    br.kind == "hedge" || br.form == "hedge"
}

fn hedge_between(sim: &Sim, a: Pt, b: Pt) -> bool {
    sim.map.barriers.iter().filter(|br| is_hedge(br)).any(|br| br.line.windows(2).any(|w| geom::seg_cross(a, b, w[0], w[1]).is_some()))
}

pub(crate) struct Clearance<'a> {
    hedges: Vec<(&'a [Pt], f64)>,
    shrubs: Vec<&'a [Pt]>,
}

impl<'a> Clearance<'a> {
    pub(crate) fn around(sim: &'a Sim, c: Pt, r: f64) -> Clearance<'a> {
        let near = |ring: &[Pt]| ring.iter().any(|&q| geom::dist(q, c) <= r) || geom::line_closest(c, ring).1 <= r;
        let hedges = sim
            .map
            .barriers
            .iter()
            .filter(|br| is_hedge(br) && near(&br.line))
            .map(|br| (br.line.as_slice(), br.thickness.unwrap_or(def().hedge_thick_m) * 0.5))
            .collect();
        let shrubs = sim.map.shrubs.iter().filter(|sh| sh.height >= def().shrub_clear_h).filter_map(|sh| sh.rings.first()).filter(|ring| near(ring)).map(|ring| ring.as_slice()).collect();
        Clearance { hedges, shrubs }
    }

    pub(crate) fn open(&self, sim: &Sim, p: Pt, r: f64) -> bool {
        let lim = sim.map.meta.half_size - 2.0;
        if p[0].abs() >= lim || p[1].abs() >= lim || sim.solids.in_water(p) {
            return false;
        }
        let mut in_bldg = false;
        sim.solids.for_each_building_near(p, r, |_| in_bldg = true);
        if in_bldg {
            return false;
        }
        let gz = sim.solids.ground(p);
        let probe = crate::body::solids::Probe { r, z0: gz + 0.05, z1: gz + 0.5, squeeze: r, opens: false, enter: false, indoor: None };
        if sim.solids.hit(p, &probe).is_some() {
            return false;
        }
        let hedged = self.hedges.iter().any(|&(line, half)| geom::line_closest(p, line).1 <= half + r);
        !hedged && !self.shrubs.iter().any(|ring| geom::inside(p, ring))
    }

    pub(crate) fn toward(&self, sim: &Sim, want: Pt, from: Pt, r: f64) -> Option<Pt> {
        let span = geom::dist(want, from);
        let steps = (span / 0.15).ceil().max(1.0) as usize;
        (0..=steps).map(|k| geom::lerp(want, from, k as f64 / steps as f64)).find(|&q| self.open(sim, q, r))
    }
}

pub fn bolt_hole_exit(sim: &Sim, di: usize, yaw: f64) -> Option<Pt> {
    let db = sim.solids.den_burrow(di)?;
    if db.is_box {
        return None;
    }
    let bd = &crate::body::def().den_build;
    let clear = Clearance::around(sim, db.chamber, bd.hole_len_m[1] + 3.0);
    let mouths: Vec<Pt> = sim.layer.dens.iter().map(|d| d.p).chain(sim.solids.den_burrows.iter().flat_map(|x| x.holes.iter().map(|h| h.0))).collect();
    let steps = (bd.hole_cone_deg / 5.0).round() as i32;
    let mut best: Option<(f64, i32, Pt)> = None;
    for k in 0..=steps * 2 {
        let off = if k % 2 == 0 { k / 2 } else { -(k + 1) / 2 };
        let ang = yaw + (off as f64 * 5.0).to_radians();
        let dir = [ang.cos(), ang.sin()];
        let mut len = bd.hole_len_m[0];
        while len <= bd.hole_len_m[1] + 1e-6 {
            let cand = geom::add(db.chamber, geom::mul(dir, len));
            len += 0.5;
            if sim.traffic.near_lane(cand, 4.5) || mouths.iter().any(|&m| geom::dist(m, cand) < 1.5) || !clear.open(sim, cand, bd.hole_clear_m) {
                continue;
            }
            let hedge = if hedge_between(sim, db.mouth, cand) { bd.hedge_bonus } else { 0.0 };
            let roomy = if clear.open(sim, cand, bd.hole_roomy_m) { bd.roomy_bonus } else { 0.0 };
            let score = hedge + roomy - 0.1 * geom::dist(db.chamber, cand);
            let better = match best {
                None => true,
                Some((bs, bo, _)) => score > bs + 1e-9 || ((score - bs).abs() <= 1e-9 && off.abs() < bo.abs()),
            };
            if better {
                best = Some((score, off, cand));
            }
        }
    }
    best.map(|(_, _, p)| p)
}

fn take_cargo(sim: &mut Sim, i: usize) {
    let a = &mut sim.agents[i];
    a.cargo = a.cargo.saturating_sub(1);
    if a.cargo == 0 {
        a.cargo_kind = CargoKind::Food;
        a.cargo_material.clear();
        a.cargo_from = None;
    }
}

pub fn build_den(sim: &mut Sim, i: usize) -> bool {
    let Some(t) = build_target(sim, i) else { return false };
    let now = sim.now();
    match t {
        BuildTarget::Seat(k) => {
            sim.agents[i].next_fortify = now + 6.0;
            crate::act::begin_action(sim, i, "dig");
            sim.train_skill(i, crate::skills::Skill::Construction, 4.0);
            sim.kingdoms[k].fortified = (sim.kingdoms[k].fortified + 1).min(MAX_KINGDOM_DEN_FORTIFY);
            let tier = sim.kingdoms[k].fortified;
            let kname = name_of(&sim.layer, k).to_string();
            if Some(i) == sim.player {
                award_cred(sim, k, def().cred_stash);
                let p = sim.agents[i].body.p;
                adjust_kingdom_trust(sim, k, i, p, def().gift_trust_gain * 0.75, 0.5);
                quest::on_kingdom_den_fortified(sim, i, k);
            } else {
                award_prestige(sim, i, 1);
            }
            let aname = sim.agents[i].name.clone();
            chronicle(sim, "den", format!("{} {kname}'s den defences (tier {tier})", crate::act::actor_verb(&aname, "fortify", "fortifies")));
            true
        }
        BuildTarget::Den(di, w) => {
            if w == Work::BoltHole {
                let Some(exit) = bolt_hole_exit(sim, di, sim.agents[i].body.yaw) else {
                    sim.note("the ground is too hard to tunnel here".into());
                    return false;
                };
                face_the_dig(sim, i, di, exit);
            }
            if w == Work::Repair {
                let to = geom::sub(sim.layer.dens[di].p, sim.agents[i].body.p);
                if geom::len(to) > 1e-3 {
                    sim.agents[i].body.yaw = to[1].atan2(to[0]);
                }
            }
            let steps = match w {
                Work::Repair => def().repair.steps,
                Work::BoltHole => crate::body::def().den_build.hole_steps,
                Work::Line | Work::Clear => 1,
            };
            sim.agents[i].work = Some((w, di, steps.max(1)));
            sim.agents[i].next_fortify = now + 6.0;
            crate::act::begin_action(sim, i, "excavate");
            true
        }
    }
}

fn face_the_dig(sim: &mut Sim, i: usize, di: usize, exit: Pt) {
    let Some(db) = sim.solids.den_burrow(di) else { return };
    let to = geom::sub(exit, db.chamber);
    if geom::len(to) < 1e-3 {
        return;
    }
    let dir = geom::norm(to);
    let (u, f) = (db.side(), db.facing);
    let (du, df) = (geom::dot(dir, u).abs().max(1e-6), geom::dot(dir, f).abs().max(1e-6));
    let reach = ((db.width * 0.5 - DIG_WALL_CLEAR_M) / du).min((db.depth * 0.5 - DIG_WALL_CLEAR_M) / df).max(0.0);
    let b = &mut sim.agents[i].body;
    let stand = geom::add(db.chamber, geom::mul(dir, (reach - b.t.length * 0.5).max(0.0)));
    let step = geom::sub(stand, b.p);
    let along = geom::dot(step, dir).max(0.0);
    b.yaw = geom::yaw_of(dir);
    b.vel = geom::add(b.vel, geom::mul(dir, (along * crate::body::VEL_DECAY).min(DIG_STEP_MPS)));
}

fn den_built_holes(sim: &Sim, di: usize) -> Vec<Pt> {
    sim.den_build[di].holes.iter().map(|h| h.p).collect()
}

pub fn rebuild_den(sim: &mut Sim, di: usize) {
    let lined = sim.den_build[di].lined;
    let built = den_built_holes(sim, di);
    let layer = std::sync::Arc::clone(&sim.layer);
    sim.solids.rebuild_den(&layer, di, lined, &built);
}

fn den_event(sim: &mut Sim, i: usize, di: usize, posture: &str, subtitle: String) {
    if Some(i) != sim.player {
        return;
    }
    sim.discover_den(di);
    sim.push_interaction_event(InteractionEvent {
        tick: sim.clock.tick,
        kind: InteractionKind::DenDiscovered,
        actor_id: sim.agents[i].id,
        target_id: None,
        den_idx: Some(di),
        kingdom: None,
        trust_before: 0.0,
        trust_after: 0.0,
        posture: posture.into(),
        cue: "dig".into(),
        subtitle: subtitle.clone(),
    });
    sim.note(subtitle);
}

fn work_step(sim: &mut Sim, i: usize, w: Work, di: usize, left: u8) {
    let total = match w {
        Work::Repair => def().repair.steps,
        Work::BoltHole => crate::body::def().den_build.hole_steps,
        Work::Line | Work::Clear => 1,
    }
    .max(1);
    let first = left == total;
    let last = left <= 1;
    let carried = crate::act::material(&sim.agents[i].cargo_material).map_or_else(|| "bedding".to_string(), |m| m.label.clone());
    sim.train_skill(i, crate::skills::Skill::Construction, 2.5);
    match w {
        Work::Repair => {
            let b = &mut sim.den_build[di];
            b.spill = b.spill.saturating_sub(1);
            if b.spill == 0 {
                b.entrance_repaired = true;
                let who = sim.active_quest.as_ref().filter(|q| q.den_idx == Some(di)).map(|q| q.giver_name.clone());
                den_event(sim, i, di, "packing earth", format!("The spilled soil is dug out and the threshold packed firm{}.", who.map_or(String::new(), |n| format!(" for {n}"))));
                quest::on_den_repaired(sim, i, di);
            } else {
                den_event(sim, i, di, "digging", "Loose soil flies back from the entrance.".into());
            }
        }
        Work::Line => {
            if first {
                take_cargo(sim, i);
            }
            sim.den_build[di].lined = (sim.den_build[di].lined + 1).min(crate::body::def().den_build.line_stages);
            rebuild_den(sim, di);
            den_event(sim, i, di, "lining", format!("The chamber is dug deeper and wider and heaped with {carried}."));
        }
        Work::BoltHole => {
            if first {
                take_cargo(sim, i);
            }
            if last {
                if let Some(p) = bolt_hole_exit(sim, di, sim.agents[i].body.yaw) {
                    let z = sim.solids.ground(p);
                    sim.den_build[di].holes.push(BuiltHole { p, z, braced: true });
                    rebuild_den(sim, di);
                    den_event(sim, i, di, "tunnelling", "A braced tunnel now runs from the chamber to a new bolt-hole.".into());
                }
            } else if first {
                den_event(sim, i, di, "tunnelling", format!("A tunnel is started from the chamber, braced with {carried}."));
            } else {
                den_event(sim, i, di, "tunnelling", "The tunnel pushes on through the earth.".into());
            }
        }
        Work::Clear => {
            let b = &mut sim.den_build[di];
            let lbl = if b.entrance_repaired {
                b.cover = true;
                "Cover is pulled over the entrance."
            } else {
                b.entrance_repaired = true;
                "The entrance is cleared and widened."
            };
            den_event(sim, i, di, "digging", lbl.into());
        }
    }
    if last {
        sim.agents[i].work = None;
    } else {
        sim.agents[i].work = Some((w, di, left - 1));
        crate::act::begin_action(sim, i, "excavate");
    }
}

pub fn step_work(sim: &mut Sim) {
    let now = sim.now();
    let dig_s = crate::act::def().action.get("excavate").map_or(3.0, |d| d.s);
    for i in 0..sim.agents.len() {
        let Some((w, di, left)) = sim.agents[i].work else { continue };
        let a = &sim.agents[i];
        let cancel = match a.doing {
            Some(("excavate", at)) => {
                if now >= at + dig_s {
                    work_step(sim, i, w, di, left);
                    continue;
                }
                a.action_since(now).is_none() || a.vitals.health <= 0.0
            }
            _ => true,
        };
        if cancel {
            sim.agents[i].work = None;
            sim.agents[i].doing = None;
        }
    }
}

pub fn max_personal_stash(sim: &Sim, d_idx: usize) -> u32 {
    let tier = sim.den_build.get(d_idx).map_or(0, DenBuild::tier) as u32;
    6 + tier * 3
}

pub fn home_den_near(sim: &Sim, i: usize) -> Option<usize> {
    if Some(i) != sim.player {
        return None;
    }
    let d_idx = sim.player_home_den?;
    let spot = sim.den_spot(d_idx)?;
    let reach = def().stash_reach_m;
    (geom::dist(sim.agents[i].body.p, spot) <= reach).then_some(d_idx)
}

pub fn max_stash(sim: &Sim, k: usize) -> u32 {
    let base = def().max_stash as f64;
    let fort = sim.kingdoms.get(k).map_or(0, |s| s.fortified) as f64 * 2.0;
    let skill_bonus = sim
        .agents
        .iter()
        .filter(|a| a.kingdom == Some(k) && a.vitals.health > 0.0)
        .map(|a| a.skills.larder_bonus())
        .fold(0.0f64, f64::max);
    ((base + fort) * (1.0 + skill_bonus)).round() as u32
}

pub fn den_fortify_bonus(sim: &Sim, i: usize) -> f64 {
    let a = &sim.agents[i];
    let p = a.body.p;
    let reach = def().stash_reach_m;
    let r2 = reach * reach;
    let mut tier = 0u8;
    for d in a.dens.iter().copied().chain(a.den) {
        if let Some(spot) = sim.den_spot(d) {
            let dx = p[0] - spot[0];
            let dy = p[1] - spot[1];
            if dx * dx + dy * dy <= r2 {
                tier = tier.max(sim.den_build.get(d).map_or(0, DenBuild::tier));
            }
        }
    }
    if let Some(k) = a.kingdom {
        if at_kingdom_seat(sim, i, k) {
            tier = tier.max(sim.kingdoms[k].fortified.min(MAX_DEN_FORTIFY));
        }
    }
    1.0 + tier as f64 * 0.25
}

pub fn defends_at(sim: &Sim, k: usize, p: Pt) -> bool {
    controller_at(sim, p) == Some(k)
}

fn standing(sim: &Sim, k: usize) -> i32 {
    let living = sim.agents.iter().filter(|a| a.den.is_some() && a.kingdom == Some(k) && a.vitals.health > 0.0).count() as i32;
    let dens = (0..sim.layer.dens.len()).filter(|&di| den_owner(sim, di) == Some(k)).count() as i32;
    let stash = sim.kingdoms.get(k).map_or(0, |s| s.stash as i32);
    living * 2 + dens + stash
}

pub fn rank_of(sim: &Sim, k: usize) -> usize {
    if k >= sim.kingdoms.len() {
        return 1;
    }
    let my = standing(sim, k);
    1 + (0..sim.kingdoms.len())
        .filter(|&j| {
            j != k && {
                let sj = standing(sim, j);
                sj > my || (sj == my && j < k)
            }
        })
        .count()
}

#[inline]
fn is_pack_ally(sim: &Sim, me: &Agent, k: usize, o: &Agent, p2: f64) -> bool {
    o.present && !o.sheltered && o.vitals.health > 0.0 && o.body.indoor == me.body.indoor && effective_kingdom(sim, o) == Some(k) && {
        let dx = me.body.p[0] - o.body.p[0];
        let dy = me.body.p[1] - o.body.p[1];
        dx * dx + dy * dy <= p2
    }
}

pub fn ruler_nearby(sim: &Sim, i: usize) -> bool {
    let Some(k) = effective_kingdom(sim, &sim.agents[i]) else { return false };
    let Some(rid) = sim.kingdoms.get(k).and_then(|s| s.ruler) else { return false };
    if sim.agents[i].id == rid {
        return true;
    }
    let Some(r) = sim.agents.get(rid as usize) else { return false };
    let me = &sim.agents[i];
    let p2 = def().pack_m * def().pack_m;
    r.present && !r.sheltered && r.vitals.health > 0.0 && r.body.indoor == me.body.indoor && {
        let dx = me.body.p[0] - r.body.p[0];
        let dy = me.body.p[1] - r.body.p[1];
        dx * dx + dy * dy <= p2
    }
}

pub fn ruler_of(sim: &Sim, k: usize) -> Option<&Agent> {
    let rid = sim.kingdoms.get(k)?.ruler?;
    sim.agents.get(rid as usize).filter(|a| a.vitals.health > 0.0 && a.kingdom == Some(k))
}

pub fn wild_name(species: &str, idx: usize, seed: u64) -> String {
    let pool = &def().names;
    if pool.is_empty() {
        return format!("{species}-{idx}");
    }
    let shift = (seed.wrapping_mul(2654435761) as usize) % pool.len();
    let base = &pool[(idx + shift) % pool.len()];
    let cycle = idx / pool.len();
    match cycle {
        0 => base.clone(),
        1 => format!("Dark {base}"),
        2 => format!("Swift {base}"),
        3 => format!("Bright {base}"),
        _ => format!("{base} {}", cycle + 1),
    }
}

pub fn border_samples(sim: &Sim, k: usize, body: &crate::body::Body) -> Vec<(bool, Pt)> {
    let Some(raw) = sim.kingdom_borders.get(k) else { return vec![] };
    let Some(nav) = sim.nav.as_ref() else { return vec![] };
    let mut out = Vec::with_capacity(raw.len());
    for &v in raw {
        let Some(sp) = nav.snap(body, v) else { continue };
        if sim.solids.in_water(sp) {
            continue;
        }
        let faces_rival = (0..sim.layer.kingdoms.len()).any(|ok| {
            ok != k
                && sim.layer.kingdoms[ok].members > 0
                && sim.kingdom_bb.get(ok).is_some_and(|bb| {
                    sp[0] >= bb[0] - 12.0 && sp[0] <= bb[2] + 12.0 && sp[1] >= bb[1] - 12.0 && sp[1] <= bb[3] + 12.0
                })
        });
        out.push((faces_rival, sp));
    }
    out
}

fn local_hhmm(hour: f64) -> String {
    let mins = (hour.rem_euclid(24.0) * 60.0).floor() as u32 % (24 * 60);
    format!("{:02}:{:02}", mins / 60, mins % 60)
}

pub fn chronicle(sim: &mut Sim, kind: &'static str, text: String) {
    let max = def().max_chronicle;
    let now = sim.now();
    let involves_player = sim.player.is_some_and(|p| {
        let name = &sim.agents[p].name;
        !name.is_empty() && text.contains(name.as_str())
    });
    let mut text = text;
    if sim.player.is_some() {
        let player_k = sim.player.and_then(|p| sim.agents[p].kingdom);
        let mentions_player_k = player_k.is_some_and(|pk| {
            let kname = sim.layer.kingdoms[pk].name.as_str();
            !kname.is_empty() && text.contains(kname)
        });
        let mentions_discovered_k = (0..sim.layer.kingdoms.len()).any(|k| {
            let kname = sim.layer.kingdoms[k].name.as_str();
            !kname.is_empty() && sim.is_kingdom_discovered(k) && text.contains(kname)
        });
        let important = involves_player
            || matches!(kind, "quest" | "favor" | "player" | "skill" | "discover" | "join" | "exile")
            || (matches!(kind, "campaign" | "kingdom" | "rank" | "den") && (mentions_player_k || mentions_discovered_k));
        if !important && !mentions_player_k && !mentions_discovered_k && !text.starts_with("You") {
            let local = sim.player.is_some_and(|p| {
                let pp = sim.agents[p].body.p;
                sim.agents.iter().enumerate().any(|(i, ag)| {
                    i != p
                        && ag.present
                        && !ag.name.is_empty()
                        && text.contains(ag.name.as_str())
                        && (geom::dist(pp, ag.body.p) <= 28.0
                            || sim.awareness_of_agent(Some(p), i) == crate::world::Awareness::InSight)
                })
            });
            if !local {
                return;
            }
        }
        for k in 0..sim.layer.kingdoms.len() {
            if sim.is_kingdom_discovered(k) || player_k == Some(k) {
                continue;
            }
            let kname = sim.layer.kingdoms[k].name.as_str();
            if !kname.is_empty() && text.contains(kname) {
                if !important {
                    return;
                }
                text = text.replace(kname, "an unknown kingdom");
            }
        }
    }
    let quiet_s = match kind {
        "standoff" if !involves_player => 120.0,
        "skirmish" if !involves_player => 90.0,
        "grudge" if !involves_player => 180.0,
        "border" if !involves_player => 240.0,
        "traffic" if !involves_player => 180.0,
        _ => 0.0,
    };
    let dup_recent = sim
        .chronicle
        .iter()
        .rev()
        .take(6)
        .any(|e| e.text == text && now - e.t < 30.0);
    let suppressed = dup_recent
        || (quiet_s > 0.0
            && sim
                .chronicle
                .iter()
                .rev()
                .take_while(|e| now - e.t <= quiet_s)
                .any(|e| e.kind == kind));
    if max > 0 && !suppressed {
        let entry = ChronicleEntry { utc: sim.clock.utc(), local: local_hhmm(sim.clock.hour()), kind, text: text.clone(), t: now };
        sim.chronicle.push(entry);
        if sim.chronicle.len() > max {
            let excess = sim.chronicle.len() - max;
            sim.chronicle.drain(..excess);
        }
    }
    sim.note(text);
}

pub fn at_concealed_den(sim: &Sim, i: usize) -> bool {
    let a = &sim.agents[i];
    let p = a.body.p;
    let r2 = def().stash_reach_m * def().stash_reach_m;
    let concealed = &def().concealed_dens;
    a.dens
        .iter()
        .copied()
        .chain(a.den)
        .filter_map(|d| sim.layer.dens.get(d).map(|dn| (d, dn)))
        .any(|(d, dn)| {
            let spot = sim.den_spot(d).unwrap_or(dn.p);
            let dx = spot[0] - p[0];
            let dy = spot[1] - p[1];
            let z_ok = dn.kind != "hollow" || (dn.z - a.body.z).abs() <= 2.0;
            z_ok && dx * dx + dy * dy <= r2 && concealed.iter().any(|k| k == &dn.kind)
        })
}

pub fn is_asleep(sim: &Sim, i: usize) -> bool {
    let a = &sim.agents[i];
    a.sheltered || (a.mind.activity().is_some_and(|act| act.pose == "sleep") && a.mind.walker.is_none() && !a.mind.react.as_ref().is_some_and(|r| r.does == "bring"))
}

fn pack_allies_with(sim: &Sim, i: usize, idx: Option<&crate::mind::perceive::AgentIndex>) -> usize {
    let Some(k) = effective_kingdom(sim, &sim.agents[i]) else { return 0 };
    let d = def();
    let me = &sim.agents[i];
    let p2 = d.pack_m * d.pack_m;
    match idx {
        Some(idx) => {
            let mut allies = 0usize;
            idx.for_each_within(me.body.p, d.pack_m, me.body.indoor, |j| {
                if j != i && allies < d.pack_max && is_pack_ally(sim, me, k, &sim.agents[j], p2) {
                    allies += 1;
                }
            });
            allies
        }
        None => sim.agents.iter().enumerate().filter(|(j, o)| *j != i && is_pack_ally(sim, me, k, o, p2)).count().min(d.pack_max),
    }
}

pub fn pack_allies(sim: &Sim, i: usize) -> usize {
    pack_allies_with(sim, i, None)
}

pub fn on_friendly_turf(sim: &Sim, i: usize) -> bool {
    sim.agents[i].kingdom.is_some_and(|k| controller_at(sim, sim.agents[i].body.p) == Some(k))
}

fn effective_mass_with(sim: &Sim, i: usize, idx: Option<&crate::mind::perceive::AgentIndex>) -> f64 {
    let d = def();
    let pack = 1.0 + d.pack_bonus * pack_allies_with(sim, i, idx) as f64;
    let turf = if on_friendly_turf(sim, i) { 1.0 + d.turf_bonus } else { 1.0 };
    let ruler = if ruler_nearby(sim, i) { 1.0 + d.ruler_bonus } else { 1.0 };
    let strength = 1.0 + sim.agents[i].skills.carry_bonus() * 0.35;
    let fort = sim.agents[i]
        .kingdom
        .filter(|&k| at_kingdom_seat(sim, i, k))
        .map_or(1.0, |k| 1.0 + sim.kingdoms[k].fortified as f64 * 0.06);
    sim.agents[i].body.t.mass * pack * turf * ruler * strength * fort
}

pub fn effective_mass(sim: &Sim, i: usize) -> f64 {
    effective_mass_with(sim, i, None)
}

pub(crate) fn effective_mass_indexed(sim: &Sim, i: usize, idx: &crate::mind::perceive::AgentIndex) -> f64 {
    effective_mass_with(sim, i, Some(idx))
}

pub fn name_of(layer: &GameLayer, k: usize) -> &str {
    layer.kingdoms.get(k).map_or("wild", |x| x.name.as_str())
}

pub fn ensure_organic_kingdoms(map: &Map, layer: &mut GameLayer) {
    if map::kingdoms::needs_upgrade(map, layer) {
        map::kingdoms::partition(map, layer, def().ha_per_kingdom, 0);
    }
}

pub fn seat_of(layer: &GameLayer, k: usize) -> Option<Pt> {
    let kg = layer.kingdoms.get(k)?;
    if let Some(d) = kg.seat.and_then(|i| layer.dens.get(i)) {
        return Some(d.p);
    }
    let ring = geom::open_ring_slice(kg.rings.first()?);
    let n = ring.len().max(1) as f64;
    let centre = ring.iter().fold([0.0, 0.0], |s, p| geom::add(s, geom::mul(*p, 1.0 / n)));
    let best_den = layer
        .dens
        .iter()
        .filter(|d| in_rings(d.p, &kg.rings))
        .min_by(|a, b| {
            let pa = u8::from(!(a.kind == "sett" || a.nursery));
            let pb = u8::from(!(b.kind == "sett" || b.nursery));
            pa.cmp(&pb).then(geom::dist(a.p, centre).total_cmp(&geom::dist(b.p, centre)))
        });
    Some(best_den.map_or(centre, |d| d.p))
}

pub fn prune(sim: &mut Sim) {
    let now = sim.now();
    let d = def();
    let drop_life = d.drop_hours * Clock::hour_secs();
    let track_life = d.track_mins * 60.0;
    sim.drops.retain(|dr| now - dr.at < drop_life);
    sim.tracks.retain(|tr| now - tr.at < track_life);
    for st in &mut sim.kingdoms {
        st.dangers.retain(|sp| sp.until > now);
    }
}

pub fn record_track(sim: &mut Sim, i: usize) {
    let d = def();
    if d.max_tracks == 0 {
        return;
    }
    let a = &sim.agents[i];
    if !a.role.is_empty() || a.body.t.person || a.body.indoor.is_some() || a.body.mode != crate::body::Mode::Ground || a.body.on.is_some() {
        return;
    }
    let p = a.body.p;
    if let Some(prev) = a.last_track {
        let dx = p[0] - prev[0];
        let dy = p[1] - prev[1];
        if dx * dx + dy * dy < d.track_step_m * d.track_step_m {
            return;
        }
    }
    let now = sim.now();
    let yaw = a.body.yaw;
    let species = a.body.t.kind.clone();
    let kingdom = a.kingdom;
    sim.agents[i].last_track = Some(p);
    sim.tracks.push(TrackMark { p, yaw, species, kingdom, at: now });
    if sim.tracks.len() > d.max_tracks {
        let excess = sim.tracks.len() - d.max_tracks;
        sim.tracks.drain(..excess);
    }
}

pub fn seed_estimated_tracks(sim: &mut Sim) {
    let d = def();
    if d.max_tracks == 0 || sim.nav.is_none() {
        return;
    }
    let now = sim.now();
    let step_m = d.track_step_m.max(1.8);
    let track_life = d.track_mins * 60.0;
    let center = sim.player.map_or([0.0, 0.0], |pi| sim.agents[pi].body.p);
    let mut food_pts: Vec<Pt> = sim
        .food_things()
        .iter()
        .filter_map(|&ti| {
            let t = &sim.things[ti];
            (t.active && t.indoor.is_none() && t.food > 0).then_some(t.p)
        })
        .collect();
    for t in &sim.things {
        if t.active && t.indoor.is_none() && matches!(t.kind.as_str(), "puddle" | "garden_pond" | "pet_bowl") {
            food_pts.push(t.p);
        }
    }
    let mut rng = crate::replay::rng::Rng::new(sim.spec.seed ^ 0x5C3E_7A11);
    let mut routes: Vec<(crate::body::Body, Pt, Pt, String, Option<usize>, f64)> = Vec::new();
    let sample_t = crate::mind::traits::Traits::of("striped_skunk", 2.0, 1.0)
        .or_else(|_| crate::mind::traits::Traits::of("red_fox", 2.0, 1.0))
        .ok();
    let mut vacant_dens: Vec<(f64, Pt)> = (0..sim.layer.dens.len())
        .filter(|&di| is_vacant_den(sim, di))
        .filter_map(|di| {
            let sp = sim.den_spot(di)?;
            let dist = geom::dist(sp, center);
            (dist <= 110.0).then_some((dist, sp))
        })
        .collect();
    vacant_dens.sort_by(|a, b| a.0.total_cmp(&b.0));
    if let Some(tr) = sample_t {
        for &(_, den_p) in vacant_dens.iter().take(12) {
            let mut near_goals: Vec<(f64, Pt)> = food_pts
                .iter()
                .filter_map(|&fp| {
                    let dist = geom::dist(den_p, fp);
                    (dist >= 8.0 && dist <= 55.0).then_some((dist, fp))
                })
                .collect();
            near_goals.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut chosen = 0usize;
            for &(_, gp) in near_goals.iter().take(6) {
                if chosen >= 2 {
                    break;
                }
                let body = crate::body::Body::new(tr.clone(), den_p, 0.0);
                let age = rng.range(40.0, (track_life * 0.38).max(90.0));
                routes.push((body, den_p, gp, "wildlife".into(), None, now - age));
                chosen += 1;
            }
            if chosen == 0 && geom::dist(den_p, center) >= 6.0 && geom::dist(den_p, center) <= 45.0 {
                let body = crate::body::Body::new(tr.clone(), den_p, 0.0);
                let age = rng.range(45.0, (track_life * 0.35).max(90.0));
                routes.push((body, den_p, center, "wildlife".into(), None, now - age));
            }
        }
    }
    let mut wild_near: Vec<(f64, usize)> = sim
        .agents
        .iter()
        .enumerate()
        .filter(|&(i, a)| {
            Some(i) != sim.player
                && a.present
                && !a.sheltered
                && !a.body.t.person
                && a.role.is_empty()
                && !a.body.t.can_fly
                && a.body.indoor.is_none()
        })
        .map(|(i, a)| (geom::dist(a.body.p, center), i))
        .filter(|&(dist, _)| dist <= 130.0)
        .collect();
    wild_near.sort_by(|a, b| a.0.total_cmp(&b.0));
    for &(_, ai) in wild_near.iter().take(28) {
        let a = &sim.agents[ai];
        let goal = a
            .den
            .and_then(|di| sim.den_spot(di))
            .filter(|&dp| geom::dist(dp, a.body.p) >= 6.0 && geom::dist(dp, a.body.p) <= 65.0)
            .or_else(|| {
                food_pts
                    .iter()
                    .copied()
                    .filter(|&fp| {
                        let dist = geom::dist(fp, a.body.p);
                        dist >= 6.0 && dist <= 50.0
                    })
                    .min_by(|x, y| geom::dist(*x, a.body.p).total_cmp(&geom::dist(*y, a.body.p)))
            });
        if let Some(gp) = goal {
            let age = rng.range(12.0, (track_life * 0.32).max(60.0));
            routes.push((a.body.clone(), gp, a.body.p, a.body.t.kind.clone(), a.kingdom, now - age));
        }
    }
    let Some(mut nav) = sim.nav.take() else { return };
    let budget = (d.max_tracks * 3) / 4;
    for (body, from, to, species, kingdom, at) in routes {
        if sim.tracks.len() >= budget {
            break;
        }
        let Some(path) = nav.path(&body, from, to) else { continue };
        let mut last: Option<Pt> = None;
        for seg in path.windows(2) {
            let a = seg[0];
            let b = seg[1];
            let dv = geom::sub(b, a);
            let len = geom::len(dv);
            if len < 0.25 {
                continue;
            }
            let yaw = geom::yaw_of(dv);
            let steps = (len / step_m).ceil().max(1.0) as usize;
            for k in 0..steps {
                if sim.tracks.len() >= budget {
                    break;
                }
                let t = k as f64 / steps as f64;
                let p = geom::lerp(a, b, t);
                if last.is_some_and(|lp| geom::dist(lp, p) < step_m * 0.75) {
                    continue;
                }
                last = Some(p);
                sim.tracks.push(TrackMark { p, yaw, species: species.clone(), kingdom, at });
            }
        }
    }
    sim.nav = Some(nav);
}

pub fn call_kin(sim: &mut Sim, i: usize, explicit_threat: Option<u32>, force: bool) -> bool {
    let d = def();
    let now = sim.now();
    if !force && now < sim.agents[i].next_call {
        return false;
    }
    if !force {
        if let Some(k) = sim.agents[i].kingdom {
            let p = sim.agents[i].body.p;
            let r2 = d.rally_m * d.rally_m;
            if sim.noises.iter().any(|n| {
                n.kind == NoiseKind::Call
                    && n.kingdom == Some(k)
                    && now - n.t <= 20.0
                    && (n.p[0] - p[0]).powi(2) + (n.p[1] - p[1]).powi(2) <= r2
            }) {
                return false;
            }
        }
    }
    let s = &crate::senses::def().sound;
    let a = &sim.agents[i];
    let base_db = s.vocal.get(&a.body.t.kind).copied().unwrap_or(s.vocal["default"]);
    let db = if a.rank == Rank::Ruler { base_db + 3.0 } else { base_db };
    let near_hostile = explicit_threat.or_else(|| {
        sim.agents
            .iter()
            .find(|o| {
                o.present
                    && !o.sheltered
                    && o.id != a.id
                    && o.body.indoor == a.body.indoor
                    && !(a.kingdom.is_some() && o.kingdom == a.kingdom)
                    && (o.mind.react.as_ref().is_some_and(|r| r.at == a.id) || (o.kingdom.is_some() && geom::dist(o.body.p, a.body.p) <= d.pack_m))
            })
            .map(|o| o.id)
    });
    let (kind, threat, you_verb, third_verb) = match a.mind.threat {
        Some(t) => (NoiseKind::Alarm, Some(t), "sound an alarm", "sounds an alarm"),
        None => (NoiseKind::Call, near_hostile, "call out", "calls out"),
    };
    let cue = crate::world::vocal_cue(&a.body.t.kind);
    let n = Noise::new(a.body.p, a.body.indoor, db, now, a.id, kind, a.kingdom, threat, cue);
    let name = a.name.clone();
    let k_opt = a.kingdom;
    let is_ruler = a.rank == Rank::Ruler;
    let my_p = a.body.p;
    let my_id = a.id;
    let my_indoor = a.body.indoor;
    sim.agents[i].next_call = now + d.call_cooldown_s;
    sim.noises.push_back(n);
    let phr = crate::act::actor_verb(&name, you_verb, third_verb);
    if Some(i) == sim.player {
        let lim = d.rally_m * if is_ruler { d.ruler_rally_mult } else { 1.0 };
        let kin_in_earshot = k_opt.map_or(0, |k| {
            sim.agents
                .iter()
                .enumerate()
                .filter(|&(j, o)| {
                    j != i
                        && o.present
                        && !o.sheltered
                        && !is_asleep(sim, j)
                        && o.vitals.health > 0.0
                        && o.id != my_id
                        && o.body.indoor == my_indoor
                        && o.kingdom == Some(k)
                        && geom::dist(o.body.p, my_p) <= lim
                })
                .count()
        });
        if kin_in_earshot > 0 {
            sim.note(format!("{phr} ({kin_in_earshot} kin in earshot)"));
        } else {
            sim.note(phr);
        }
    } else {
        sim.note(phr);
    }
    true
}

pub fn record_danger(sim: &mut Sim, k: usize, p: Pt, until: f64, severity: f64) {
    let d = def();
    let now = sim.now();
    let Some(st) = sim.kingdoms.get_mut(k) else { return };
    st.dangers.retain(|sp| sp.until > now);
    if let Some(existing) = st.dangers.iter_mut().find(|sp| geom::dist(sp.p, p) <= d.danger_merge_m) {
        existing.p = geom::lerp(existing.p, p, 0.5);
        existing.until = existing.until.max(until);
        existing.severity = (existing.severity + severity * 0.5).min(2.5);
        return;
    }
    st.dangers.push(DangerSpot { p, radius: d.danger_radius_m, until, severity: severity.clamp(0.2, 2.5) });
    if st.dangers.len() > d.max_dangers {
        if let Some((idx, _)) = st.dangers.iter().enumerate().min_by(|a, b| a.1.until.total_cmp(&b.1.until)) {
            st.dangers.remove(idx);
        }
    }
}

pub fn spot_risk(sim: &Sim, i: usize, p: Pt) -> f64 {
    let a = &sim.agents[i];
    let d = def();
    let th = &crate::mind::def().threat;
    let now = sim.now();
    let mut risk = 0.0;
    if let Some(st) = a.kingdom.and_then(|k| sim.kingdoms.get(k)) {
        for sp in &st.dangers {
            if sp.until <= now {
                continue;
            }
            let dist = geom::dist(sp.p, p);
            if dist < sp.radius {
                risk += sp.severity * (1.0 - dist / sp.radius);
            }
        }
    }
    let mut my_eff: Option<f64> = None;
    for (&oid, &aware) in &a.mind.aware {
        if aware < 0.5 {
            continue;
        }
        let j = oid as usize;
        if j == i {
            continue;
        }
        let Some(o) = sim.agents.get(j) else { continue };
        if !o.present || o.sheltered || o.vitals.health <= 0.0 || o.body.indoor != a.body.indoor {
            continue;
        }
        let dist = geom::dist(o.body.p, p);
        let person = o.body.t.person;
        let pet = o.role == "dog" || o.role == "cat";
        let same_k = a.kingdom.is_some() && a.kingdom == o.kingdom;
        if person && dist <= a.body.t.flight + 4.0 {
            risk += 1.2 * (1.0 - dist / (a.body.t.flight + 4.0));
        } else if pet && now >= o.sprayed_until && dist <= th.pet_m {
            let eff = *my_eff.get_or_insert_with(|| effective_mass(sim, i));
            if eff < o.body.t.mass * d.bold_mass_ratio {
                risk += 1.4 * (1.0 - dist / th.pet_m);
            }
        } else if !same_k && o.kingdom.is_some() && dist <= d.predator_m {
            let att = attitude(sim, i, o.id);
            if matches!(att, Attitude::Grudge | Attitude::Warning) {
                let eff = *my_eff.get_or_insert_with(|| effective_mass(sim, i));
                if effective_mass(sim, j) > eff * 1.05 {
                    risk += 0.9 * (1.0 - dist / d.predator_m);
                }
            }
        }
    }
    risk
}

pub fn alert_defenders(sim: &mut Sim, rk: usize, challenger_idx: usize, p: Pt, max_dist: Option<f64>, rally: bool) {
    let d = def();
    let challenger_id = sim.agents[challenger_idx].id;
    let mut caller: Option<(usize, f64)> = None;
    for j in 0..sim.agents.len() {
        if j == challenger_idx || !sim.agents[j].present || is_asleep(sim, j) || sim.agents[j].vitals.health <= 0.0 || sim.agents[j].kingdom != Some(rk) {
            continue;
        }
        let dist = geom::dist(sim.agents[j].body.p, p);
        let lim = max_dist.unwrap_or_else(|| sim.agents[j].body.t.smell.max(d.rally_m * 0.5));
        if dist <= lim {
            let entry = sim.agents[j].mind.aware.entry(challenger_id).or_insert(0.0);
            *entry = entry.max(d.alarm_aware);
            if rally && caller.is_none_or(|(_, bd)| dist < bd) {
                caller = Some((j, dist));
            }
        }
    }
    if let Some((defender, _)) = caller {
        call_kin(sim, defender, Some(challenger_id), false);
    }
}

pub fn at_kingdom_seat_gaze(sim: &Sim, i: usize, k: usize, gaze_dir: Option<[f64; 3]>) -> bool {
    let Some(s) = sim.kingdom_den(k) else { return false };
    let reach = def().stash_reach_m;
    let p = sim.agents[i].body.p;
    let dx = p[0] - s[0];
    let dy = p[1] - s[1];
    let sz = sim.solids.ground(s) + 0.35;
    dx * dx + dy * dy <= reach * reach
        && sim.can_interact_point(i, s, sz, None, true)
        && sim.gaze_score(i, s, sz, gaze_dir).is_some()
}

pub fn at_kingdom_seat(sim: &Sim, i: usize, k: usize) -> bool {
    at_kingdom_seat_gaze(sim, i, k, None)
}

pub fn seat_within_gaze(sim: &Sim, i: usize, reach: f64, gaze_dir: Option<[f64; 3]>) -> Option<usize> {
    let p = sim.agents[i].body.p;
    let r2 = reach * reach;
    (0..sim.kingdoms.len())
        .filter_map(|k| {
            let s = sim.kingdom_den(k)?;
            let dx = p[0] - s[0];
            let dy = p[1] - s[1];
            let d2 = dx * dx + dy * dy;
            let sz = sim.solids.ground(s) + 0.35;
            if d2 > r2 || !sim.can_interact_point(i, s, sz, None, true) {
                return None;
            }
            let sc = sim.gaze_score(i, s, sz, gaze_dir)?;
            Some((k, sc))
        })
        .min_by(|x, y| x.1.total_cmp(&y.1).then(x.0.cmp(&y.0)))
        .map(|(k, _)| k)
}

pub fn seat_within(sim: &Sim, i: usize, reach: f64) -> Option<usize> {
    seat_within_gaze(sim, i, reach, None)
}

pub fn seat_near_gaze(sim: &Sim, i: usize, gaze_dir: Option<[f64; 3]>) -> Option<usize> {
    seat_within_gaze(sim, i, def().stash_reach_m, gaze_dir)
}

pub fn seat_near(sim: &Sim, i: usize) -> Option<usize> {
    seat_within_gaze(sim, i, def().stash_reach_m, None)
}

pub fn can_stash_at(sim: &Sim, i: usize, k: usize) -> bool {
    if k >= sim.kingdoms.len() || sim.kingdoms[k].stash >= max_stash(sim, k) {
        return false;
    }
    if Some(i) == sim.player && is_exiled(sim, k) {
        return false;
    }
    match sim.agents[i].kingdom {
        Some(my_k) if my_k == k => true,
        Some(my_k) => diplomacy::get(sim, my_k, k) == Diplomacy::Peace,
        None => true,
    }
}

pub fn at_friendly_den(sim: &Sim, i: usize) -> bool {
    let a = &sim.agents[i];
    if a.kingdom.is_some_and(|k| at_kingdom_seat(sim, i, k)) {
        return true;
    }
    let reach = def().stash_reach_m;
    let r2 = reach * reach;
    let p = a.body.p;
    a.dens.iter().copied().chain(a.den).filter_map(|d| sim.den_spot(d)).any(|spot| {
        let dx = p[0] - spot[0];
        let dy = p[1] - spot[1];
        dx * dx + dy * dy <= r2
            && sim.can_interact_point(i, spot, sim.solids.ground(spot) + 0.35, None, true)
    })
}

fn adjust_kingdom_trust(sim: &mut Sim, k: usize, actor_idx: usize, p: Pt, ruler_delta: f64, witness_mult: f64) {
    let aid = sim.agents[actor_idx].id;
    if let Some(rid) = sim.kingdoms[k].ruler {
        adjust_trust(sim, rid as usize, aid, ruler_delta);
    }
    let r2 = def().pack_m * def().pack_m;
    let witnesses: Vec<usize> = (0..sim.agents.len())
        .filter(|&j| {
            j != actor_idx
                && sim.agents[j].kingdom == Some(k)
                && sim.agents[j].present
                && !sim.agents[j].sheltered
                && {
                    let dx = sim.agents[j].body.p[0] - p[0];
                    let dy = sim.agents[j].body.p[1] - p[1];
                    dx * dx + dy * dy <= r2
                }
        })
        .collect();
    for j in witnesses {
        adjust_trust(sim, j, aid, ruler_delta * witness_mult);
    }
}

pub fn den_stash_here(sim: &Sim, i: usize) -> Option<usize> {
    let a = &sim.agents[i];
    let d_idx = sim.player_home_den.filter(|_| Some(i) == sim.player && a.cargo > 0 && a.cargo_kind == CargoKind::Food)?;
    let at_burrow = sim.solids.burrow_den_at(a.body.p, a.body.z) == Some(d_idx);
    let at_hollow = sim.layer.dens.get(d_idx).is_some_and(|dn| {
        dn.kind == "hollow"
            && (dn.z - a.body.z).abs() <= 2.0
            && geom::dist(a.body.p, sim.den_spot(d_idx).unwrap_or(dn.p)) <= def().stash_reach_m
    });
    ((at_burrow || at_hollow) && sim.den_stash.get(d_idx).copied().unwrap_or(0) < max_personal_stash(sim, d_idx)).then_some(d_idx)
}

pub fn seat_stash_here(sim: &Sim, i: usize, k: usize) -> bool {
    can_stash_at(sim, i, k) && (at_kingdom_seat(sim, i, k) || seat_near(sim, i) == Some(k))
}

pub fn stash_target(sim: &Sim, i: usize) -> Option<StashAt> {
    if let Some(d_idx) = den_stash_here(sim, i) {
        return Some(StashAt::Den(d_idx));
    }
    sim.agents[i]
        .kingdom
        .filter(|&k| seat_stash_here(sim, i, k))
        .or_else(|| seat_near(sim, i).filter(|&k| seat_stash_here(sim, i, k)))
        .map(StashAt::Seat)
}

pub fn stash_food(sim: &mut Sim, i: usize, at: StashAt) -> bool {
    let d = def();
    if sim.agents[i].cargo == 0 {
        return false;
    }
    if sim.agents[i].cargo_kind != CargoKind::Food {
        return false;
    }
    let target_k = match at {
        StashAt::Seat(k) => seat_stash_here(sim, i, k).then_some(k),
        StashAt::Den(_) => None,
    };
    if let StashAt::Den(d_idx) = at {
        if den_stash_here(sim, i) == Some(d_idx) {
            let cap = max_personal_stash(sim, d_idx);
            {
                sim.agents[i].cargo -= 1;
                if sim.agents[i].cargo == 0 {
                    sim.agents[i].cargo_from = None;
                }
                sim.den_stash[d_idx] += 1;
                let total = sim.den_stash[d_idx];
                sim.train_skill(i, crate::skills::Skill::Foraging, 1.2);
                sim.push_interaction_event(InteractionEvent {
                    tick: sim.clock.tick,
                    kind: InteractionKind::Stashed,
                    actor_id: sim.agents[i].id,
                    target_id: None,
                    den_idx: Some(d_idx),
                    kingdom: None,
                    trust_before: 0.0,
                    trust_after: 0.0,
                    posture: "tucks food into stash".into(),
                    cue: "rustle".into(),
                    subtitle: format!("Tucked food into your den stash ({total}/{cap})."),
                });
                let msg = format!("{} food in your den ({total}/{cap})", crate::act::actor_verb(&sim.agents[i].name, "stash", "stashes"));
                chronicle(sim, "stash", msg);
                return true;
            }
        }
        return false;
    }
    let Some(k) = target_k else { return false };

    let now = sim.now();
    let kcal = sim.agents[i].cargo_kcal;
    let stolen_from_same = sim.agents[i].cargo_from == Some(k);
    sim.agents[i].cargo -= 1;
    if sim.agents[i].cargo == 0 {
        sim.agents[i].cargo_from = None;
    }
    let st = &mut sim.kingdoms[k];
    let prev = st.stash as f64;
    st.stash += 1;
    st.stash_kcal = (st.stash_kcal * prev + kcal) / st.stash as f64;
    let total = st.stash;
    let fresh_note = st.last_cache_note.is_none_or(|t| now - t >= 600.0);
    let kname = name_of(&sim.layer, k).to_string();
    let aname = sim.agents[i].name.clone();
    let my_p = sim.agents[i].body.p;

    let known_k = sim.is_kingdom_discovered(k);
    if Some(i) == sim.player {
        if !stolen_from_same && known_k {
            award_cred(sim, k, d.cred_stash);
            adjust_kingdom_trust(sim, k, i, my_p, d.gift_trust_gain, 0.5);
            quest::on_stash_stocked(sim, i, k);
        }
        let sub = if known_k {
            format!("Tucked food into {kname}'s stash ({total}).")
        } else {
            format!("Left food at a hidden stash ({total}).")
        };
        sim.push_interaction_event(InteractionEvent {
            tick: sim.clock.tick,
            kind: InteractionKind::Stashed,
            actor_id: sim.agents[i].id,
            target_id: None,
            den_idx: sim.layer.kingdoms[k].seat,
            kingdom: known_k.then_some(k),
            trust_before: 0.0,
            trust_after: 0.0,
            posture: "tucks food into stash".into(),
            cue: "rustle".into(),
            subtitle: sub,
        });
    } else {
        award_prestige(sim, i, 1);
    }
    sim.train_skill(i, crate::skills::Skill::Construction, 0.8);
    campaign::on_raid_delivered(sim, i, k);

    let msg = if known_k || Some(i) != sim.player {
        format!("{} food in {kname}'s stash ({total})", crate::act::actor_verb(&aname, "stash", "stashes"))
    } else {
        format!("{} food at a hidden stash ({total})", crate::act::actor_verb(&aname, "leave", "leaves"))
    };
    if Some(i) == sim.player || (fresh_note && matches!(total, 3 | 8 | 16)) {
        sim.kingdoms[k].last_cache_note = Some(now);
        chronicle(sim, "stash", msg);
    } else {
        sim.note(msg);
    }
    true
}

pub fn eat_from_stash(sim: &mut Sim, i: usize) -> bool {
    let now = sim.now();
    let Some(k) = sim.agents[i].kingdom else { return false };
    if k >= sim.kingdoms.len() || sim.kingdoms[k].stash == 0 || now < sim.agents[i].next_eat || !at_kingdom_seat(sim, i, k) {
        return false;
    }
    let kcal = sim.kingdoms[k].stash_kcal * sim.agents[i].skills.forage_kcal_mult();
    let cd = crate::act::def().eat_cooldown_s / sim.agents[i].skills.forage_kcal_mult();
    sim.kingdoms[k].stash -= 1;
    let t = sim.agents[i].body.t.clone();
    sim.agents[i].vitals.eat(&t, kcal);
    sim.agents[i].next_eat = now + cd;
    crate::act::begin_action(sim, i, "eat");
    sim.train_skill(i, crate::skills::Skill::Foraging, 1.5);
    let kname = name_of(&sim.layer, k).to_string();
    let aname = sim.agents[i].name.clone();
    sim.note(format!("{} from {kname}'s stash", crate::act::actor_verb(&aname, "eat", "eats")));
    true
}

pub fn rival_stash_near_gaze(sim: &Sim, i: usize, gaze_dir: Option<[f64; 3]>) -> Option<usize> {
    let a = &sim.agents[i];
    let r2 = def().stash_reach_m * def().stash_reach_m;
    let p = a.body.p;
    let ally_campaign_k = campaign::active_for_agent(sim, a.id).map(|c| c.attacker);
    (0..sim.kingdoms.len())
        .filter(|&k| {
            Some(k) != a.kingdom
                && Some(k) != ally_campaign_k
                && sim.kingdoms[k].stash > 0
                && a.kingdom.is_none_or(|my_k| diplomacy::get(sim, my_k, k).allows_raid())
        })
        .filter_map(|k| {
            let s = sim.kingdom_den(k)?;
            let dx = p[0] - s[0];
            let dy = p[1] - s[1];
            let d2 = dx * dx + dy * dy;
            let sz = sim.solids.ground(s) + 0.35;
            if d2 > r2 || !sim.can_interact_point(i, s, sz, None, true) {
                return None;
            }
            let sc = sim.gaze_score(i, s, sz, gaze_dir)?;
            Some((k, sc))
        })
        .min_by(|x, y| x.1.total_cmp(&y.1).then(x.0.cmp(&y.0)))
        .map(|(k, _)| k)
}

pub fn rival_stash_near(sim: &Sim, i: usize) -> Option<usize> {
    rival_stash_near_gaze(sim, i, None)
}

pub fn raid_stash(sim: &mut Sim, i: usize, rival: usize) -> bool {
    let d = def();
    let now = sim.now();
    if rival >= sim.kingdoms.len()
        || sim.kingdoms[rival].stash == 0
        || sim.agents[i].kingdom == Some(rival)
        || campaign::active_for_agent(sim, sim.agents[i].id).is_some_and(|c| c.attacker == rival)
    {
        return false;
    }
    if let Some(my_k) = sim.agents[i].kingdom {
        if !diplomacy::get(sim, my_k, rival).allows_raid() {
            return false;
        }
    }
    let Some(seat) = sim.kingdom_den(rival) else { return false };
    if geom::dist(sim.agents[i].body.p, seat) > d.stash_reach_m
        || !sim.can_interact_point(i, seat, sim.solids.ground(seat) + 0.35, None, true)
    {
        return false;
    }
    let most = crate::act::max_cargo(&sim.agents[i]);
    if sim.agents[i].cargo >= most {
        return false;
    }
    let kcal = sim.kingdoms[rival].stash_kcal;
    sim.kingdoms[rival].stash -= 1;
    sim.agents[i].cargo += 1;
    sim.agents[i].cargo_kcal = kcal;
    sim.agents[i].cargo_from = Some(rival);
    sim.train_skill(i, crate::skills::Skill::Strength, 1.0);
    sim.train_skill(i, crate::skills::Skill::Foraging, 1.0);
    let my_k = sim.agents[i].kingdom;
    if let Some(k) = my_k.filter(|&k| k < sim.kingdoms.len()) {
        sim.kingdoms[k].raids += 1;
        *sim.pair_clashes.entry(diplomacy::pair(k, rival)).or_default() += 2;
    }
    let raider_id = sim.agents[i].id;
    let p = sim.agents[i].body.p;
    if Some(i) == sim.player {
        award_cred(sim, rival, -d.cred_stash * 2);
        adjust_kingdom_trust(sim, rival, i, p, -d.grudge_trust_loss, 0.75);
    }
    sim.noises.push_back(Noise::new(
        p,
        sim.agents[i].body.indoor,
        crate::senses::def().sound.rummage,
        now,
        raider_id,
        NoiseKind::Action,
        my_k,
        None,
        "rummage",
    ));
    alert_defenders(sim, rival, i, p, None, true);
    campaign::on_raid_loot(sim, i, rival);
    award_prestige(sim, i, 2);
    let aname = sim.agents[i].name.clone();
    let rname = name_of(&sim.layer, rival).to_string();
    let rv = crate::act::actor_verb(&aname, "raid", "raids");
    match my_k {
        Some(k) => {
            let my_name = name_of(&sim.layer, k).to_string();
            chronicle(sim, "raid", format!("{rv} {rname}'s stash for {my_name}"));
        }
        None => chronicle(sim, "raid", format!("{rv} {rname}'s stash")),
    }
    true
}

pub fn push_drop(sim: &mut Sim, dr: Dropped) {
    sim.drops.push(dr);
    let most = def().max_drops;
    if sim.drops.len() > most {
        let excess = sim.drops.len() - most;
        sim.drops.drain(..excess);
    }
}

pub fn drop_food(sim: &mut Sim, i: usize, reason: &str) -> bool {
    if sim.agents[i].cargo == 0 {
        return false;
    }
    prune(sim);
    let a = &sim.agents[i];
    let (p, z, now, owner) = (a.body.p, a.body.z, sim.now(), a.kingdom);
    let by = (reason == "dropped").then_some(a.id);
    let kind = a.cargo_kind;
    let aname = a.name.clone();
    if kind != CargoKind::Food {
        let item = a.cargo_material.clone();
        let label = crate::act::material(&item).map_or_else(|| item.clone(), |m| m.label.clone());
        take_cargo(sim, i);
        push_drop(sim, Dropped { p, z, kind, item, kcal: 0.0, at: now, owner, by: Some(sim.agents[i].id) });
        sim.note(format!("{} {label}", crate::act::actor_verb(&aname, "set down", "sets down")));
        return true;
    }
    let kcal = a.cargo_kcal;
    let item = a.body.t.diet.first().cloned().unwrap_or_else(|| "scraps".into());
    sim.agents[i].cargo -= 1;
    if sim.agents[i].cargo == 0 {
        sim.agents[i].cargo_from = None;
    }
    push_drop(sim, Dropped { p, z, kind, item, kcal, at: now, owner, by });
    let drop_msg = if reason == "dropped" {
        crate::act::actor_verb(&aname, "drop a morsel of food", "drops a morsel of food")
    } else {
        format!("{} food ({reason})", crate::act::actor_verb(&aname, "drop", "drops"))
    };
    sim.note(drop_msg);
    true
}

#[derive(Clone, Debug, Serialize)]
pub struct Gift {
    pub by: usize,
    pub material: String,
    pub from: String,
    pub until: f64,
}

fn gift_hander(sim: &Sim, giver_idx: Option<usize>, kingdom: Option<usize>) -> Option<usize> {
    let p_idx = sim.player?;
    let pp = sim.agents[p_idx].body.p;
    let near = def().gift.near_m;
    let seen = |j: usize| j != p_idx && sim.agents.get(j).is_some_and(|o| o.has_mind && !o.body.t.person && unafraid(sim, o) && geom::dist(o.body.p, pp) <= near) && sim.can_interact_agent(p_idx, j, false);
    giver_idx.filter(|&g| seen(g)).or_else(|| {
        let k = kingdom?;
        (0..sim.agents.len())
            .filter(|&j| effective_kingdom(sim, &sim.agents[j]) == Some(k) && seen(j))
            .min_by(|&x, &y| geom::dist(sim.agents[x].body.p, pp).total_cmp(&geom::dist(sim.agents[y].body.p, pp)).then(x.cmp(&y)))
    })
}

const GIFT_PASS_Z_M: f64 = 0.15;

fn place_gift(sim: &mut Sim, hander: Option<usize>, material: &str, from: &str) -> bool {
    let Some(m) = crate::act::material(material) else { return false };
    let Some(p_idx) = sim.player else { return false };
    let g = &def().gift;
    let pb = sim.agents[p_idx].body.clone();
    let pid = sim.agents[p_idx].id;
    let at_feet = geom::add(pb.p, geom::mul(geom::heading(pb.yaw), g.hand_m + pb.t.radius));
    let want = if let Some(h) = hander {
        let hp = sim.agents[h].body.p;
        let to = geom::sub(pb.p, hp);
        let dir = if geom::len(to) > 1e-3 { geom::norm(to) } else { geom::heading(sim.agents[h].body.yaw) };
        sim.agents[h].body.yaw = geom::yaw_of(dir);
        sim.agents[h].mind.walker = None;
        sim.agents[h].mind.react = Some(crate::mind::Reaction { does: "look".into(), at: pid, until: sim.now() + 6.0 });
        let lift = |z: f64| z + GIFT_PASS_Z_M;
        if sim.solids.walls_clear(hp, lift(sim.agents[h].body.z), pb.p, lift(pb.z)) {
            geom::add(hp, geom::mul(dir, (g.hand_m + sim.agents[h].body.t.radius).min((geom::len(to) - pb.t.radius - 0.15).max(0.2))))
        } else {
            geom::add(pb.p, geom::mul(geom::mul(dir, -1.0), g.hand_m + pb.t.radius))
        }
    } else {
        at_feet
    };
    let clear = Clearance::around(sim, want, 4.0);
    let at = clear.toward(sim, want, pb.p, g.clear_m).unwrap_or(pb.p);
    let z = sim.solids.ground(at);
    let now = sim.now();
    let by = hander.map(|h| sim.agents[h].id);
    push_drop(sim, Dropped { p: at, z, kind: m.cargo(), item: material.to_string(), kcal: 0.0, at: now, owner: None, by });
    let subtitle = match hander {
        Some(h) if sim.agents[h].name == from => format!("{from} pushes a bundle of {} toward you.", m.label),
        Some(h) => format!("{} pushes a bundle of {} from {from} toward you.", sim.agents[h].name, m.label),
        None => format!("A bundle of {} from {from} lies at your feet.", m.label),
    };
    sim.push_interaction_event(InteractionEvent {
        tick: sim.clock.tick,
        kind: InteractionKind::Gift,
        actor_id: by.unwrap_or(pid),
        target_id: Some(pid),
        den_idx: None,
        kingdom: None,
        trust_before: 0.0,
        trust_after: 0.0,
        posture: "nosing a bundle forward".into(),
        cue: "rustle".into(),
        subtitle: subtitle.clone(),
    });
    sim.note(subtitle);
    true
}

pub fn gift_material(sim: &mut Sim, giver_idx: Option<usize>, kingdom: Option<usize>, material: &str, from: &str) -> bool {
    if crate::act::material(material).is_none() {
        return false;
    }
    let Some(p_idx) = sim.player else { return false };
    let pp = sim.agents[p_idx].body.p;
    let far = def().gift.far_m;
    let able = |j: usize| j != p_idx && sim.agents.get(j).is_some_and(|o| o.present && !o.sheltered && !o.body.t.person && o.vitals.health > 0.0 && o.has_mind && unafraid(sim, o) && geom::dist(o.body.p, pp) <= far);
    let mut members: Vec<usize> = kingdom.map_or(vec![], |k| (0..sim.agents.len()).filter(|&j| able(j) && effective_kingdom(sim, &sim.agents[j]) == Some(k)).collect());
    members.sort_by(|&x, &y| geom::dist(sim.agents[x].body.p, pp).total_cmp(&geom::dist(sim.agents[y].body.p, pp)).then(x.cmp(&y)));
    let picks: Vec<usize> = giver_idx.filter(|&g| able(g)).into_iter().chain(gift_hander(sim, giver_idx, kingdom)).chain(members).collect();
    let reach = gift_reach(sim, p_idx);
    let runner = picks.into_iter().find(|&j| {
        let b = sim.agents[j].body.clone();
        geom::dist(b.p, pp) <= reach || sim.nav.as_mut().is_none_or(|n| n.can_reach(&b, b.p, pp))
    });
    let Some(r) = runner else { return place_gift(sim, None, material, from) };
    if geom::dist(sim.agents[r].body.p, pp) <= gift_reach(sim, p_idx) && sim.can_interact_agent(p_idx, r, false) {
        return place_gift(sim, Some(r), material, from);
    }
    let until = sim.now() + def().gift.bring_s;
    let pid = sim.agents[p_idx].id;
    sim.agents[r].mind.walker = None;
    sim.agents[r].mind.react = Some(crate::mind::Reaction { does: "bring".into(), at: pid, until });
    sim.gifts.push(Gift { by: r, material: material.to_string(), from: from.to_string(), until });
    true
}

fn unafraid(sim: &Sim, o: &crate::world::Agent) -> bool {
    let now = sim.now();
    o.mind.threat.is_none() && now >= o.mind.hide_until && now >= o.mind.defence_until
}

const GIFT_STALL_MPS: f64 = 0.15;
const GIFT_STALL_S: f64 = 1.5;

fn gift_reach(sim: &Sim, p_idx: usize) -> f64 {
    def().gift.hand_m * 2.0 + sim.agents[p_idx].body.t.radius + 0.6
}

pub fn step_gifts(sim: &mut Sim) {
    if sim.gifts.is_empty() {
        return;
    }
    let Some(p_idx) = sim.player else { return };
    let now = sim.now();
    let pp = sim.agents[p_idx].body.p;
    let reach = gift_reach(sim, p_idx);
    let mut k = 0;
    while k < sim.gifts.len() {
        let g = sim.gifts[k].clone();
        let o = &sim.agents[g.by];
        let pid = sim.agents[p_idx].id;
        let gone = !o.present || o.sheltered || o.vitals.health <= 0.0;
        let quit = !o.mind.react.as_ref().is_some_and(|r| r.does == "bring" && r.at == pid);
        let d = geom::dist(o.body.p, pp);
        let close = !gone && d <= reach && sim.can_interact_agent(p_idx, g.by, false);
        let balked = !gone
            && !quit
            && d <= def().gift.near_m
            && o.body.speed < GIFT_STALL_MPS
            && now >= g.until - def().gift.bring_s + GIFT_STALL_S
            && sim.solids.opaque_clear(o.body.p, o.body.z + o.body.t.height, pp, sim.agents[p_idx].body.z + sim.agents[p_idx].body.t.height);
        if close || balked || gone || quit || now >= g.until {
            sim.gifts.remove(k);
            let hander = if close || balked { Some(g.by) } else { gift_hander(sim, Some(g.by), sim.agents[g.by].kingdom) };
            place_gift(sim, hander, &g.material, &g.from);
        } else {
            k += 1;
        }
    }
}

pub fn is_hostile_toward(sim: &Sim, other: usize, actor_id: u32) -> bool {
    let o = &sim.agents[other];
    let now = sim.now();
    let att_val = attitude(sim, other, actor_id);
    let pet_alert = matches!(o.role.as_str(), "dog" | "cat")
        && o.mind.aware.get(&actor_id).copied().unwrap_or(0.0) >= 0.70;
    o.mind.react.as_ref().is_some_and(|r| r.at == actor_id && matches!(r.does.as_str(), "chase" | "stalk" | "warn" | "bark"))
        || att_val == Attitude::Grudge
        || o.mind.threat == Some(actor_id)
        || (o.mind.telegraph_until > now && o.mind.react.as_ref().is_some_and(|r| r.at == actor_id))
        || o.mind.chase_blocked.is_some_and(|(bid, u)| bid == actor_id && now < u)
        || now < o.sprayed_until
        || now < o.hit_until
        || pet_alert
}

pub fn retreat_from(sim: &mut Sim, victim: usize, attacker: usize) {
    let attacker_id = sim.agents[attacker].id;
    let attacker_p = sim.agents[attacker].body.p;
    let now = sim.now();
    let victim_p0 = sim.agents[victim].body.p;
    let away = geom::sub(victim_p0, attacker_p);
    if geom::len(away) > 1e-4 {
        sim.agents[victim].body.yaw = geom::yaw_of(away);
    }
    let home_b = sim.agents[victim].home.map(|h| (sim.layer.homes[h].building, sim.layer.homes[h].door));
    let is_pet = matches!(sim.agents[victim].role.as_str(), "dog" | "cat");
    sim.agents[victim].mind.investigate = None;
    if sim.agents[victim].body.t.defence == "stand" {
        sim.agents[victim].mind.defence_until = 0.0;
    }
    let fence = if sim.agents[victim].role == "cat" { cat_fence_escape(sim, victim, attacker_p) } else { None };
    let fence_p = fence.as_ref().map(|f| f.0);
    let flee_p = if is_pet { fence_p.or_else(|| pet_flee_point(sim, victim, attacker_p)) } else { None };
    let retreat = home_b
        .map(|(_, door)| door)
        .or_else(|| {
            sim.agents[victim]
                .dens
                .iter()
                .filter_map(|&d| sim.den_spot(d))
                .min_by(|a, b| geom::dist(victim_p0, *a).total_cmp(&geom::dist(victim_p0, *b)))
        })
        .or_else(|| sim.agents[victim].den.and_then(|d| sim.den_spot(d)))
        .unwrap_or(sim.agents[victim].base);
    let victim_p = sim.agents[victim].body.p;
    let victim_k = sim.agents[victim].kingdom;
    if let Some((b, door)) = home_b {
        if flee_p.is_none() && geom::dist(victim_p0, door) <= 2.8 {
            crate::mind::choose::go_inside(sim, victim, b);
            let o = &mut sim.agents[victim];
            o.mind.react = None;
            o.mind.chase = None;
            o.mind.act = None;
            o.mind.until = None;
            o.mind.target = None;
            o.mind.walker = None;
            o.mind.next_think = now + 20.0;
            o.mind.nerve = 0.0;
        } else {
            let o = &mut sim.agents[victim];
            o.mind.react = None;
            o.mind.chase = None;
            o.mind.act = None;
            o.mind.until = None;
            o.mind.target = Some(fence_p.map_or(crate::mind::Target::Inside(b), crate::mind::Target::Point));
            o.mind.walker = Some(match fence {
                Some((p, path, leap)) => {
                    let mut w = Walker::with_path(p, Gait::Run, path);
                    w.leap = leap;
                    w
                }
                None => Walker::new(flee_p.unwrap_or(door), Gait::Run),
            });
            o.mind.next_think = now + 20.0;
            o.mind.nerve = 0.0;
        }
    } else {
        let o = &mut sim.agents[victim];
        o.mind.react = None;
        o.mind.chase = None;
        o.mind.act = None;
        o.mind.until = None;
        o.mind.target = Some(crate::mind::Target::Point(retreat));
        o.mind.walker = Some(Walker::new(flee_p.unwrap_or(retreat), Gait::Run));
        o.mind.next_think = now + 10.0;
        o.mind.nerve = 0.0;
    }
    let o = &mut sim.agents[victim];
    if o.role.is_empty() && !o.body.t.person {
        o.mind.threat = Some(attacker_id);
        o.mind.hide_until = now + crate::mind::def().threat.hide_s;
    } else if is_pet && flee_p.is_some() {
        o.mind.hide_until = now + def().pet_flee_hold_s;
    }
    if let Some(vk) = victim_k {
        let mult = if sim.agents[attacker].role.is_empty() && !sim.agents[attacker].body.t.person { 0.25 } else { 1.0 };
        let until = now + crate::mind::def().threat.shun_h * mult * Clock::hour_secs();
        record_danger(sim, vk, victim_p, until, 1.0);
    }
    adjust_trust(sim, victim, attacker_id, -def().grudge_trust_loss);
    record_skirmish(sim, attacker, victim);
    if Some(attacker) == sim.player && sim.agents[attacker].kingdom.is_none() && !sim.agents[victim].body.t.person {
        if let Some(tk) = controller_at(sim, victim_p) {
            if victim_k != Some(tk) && !is_exiled(sim, tk) {
                award_cred(sim, tk, 2);
                adjust_kingdom_trust(sim, tk, attacker, victim_p, def().greet_trust_gain * 0.6, 0.75);
            }
        }
    }
    quest::on_trespasser_driven_off(sim, attacker, victim, victim_p);
}

pub fn spray_can_hit(sim: &Sim, i: usize, j: usize, max_dist: f64, check_cone: bool) -> bool {
    if j == i {
        return false;
    }
    let a = &sim.agents[i];
    let o = &sim.agents[j];
    if !o.present
        || o.sheltered
        || o.vitals.health <= 0.0
        || o.body.indoor != a.body.indoor
        || (a.kingdom.is_some() && o.kingdom == a.kingdom)
    {
        return false;
    }
    let dx = o.body.p[0] - a.body.p[0];
    let dy = o.body.p[1] - a.body.p[1];
    let d = dx.hypot(dy);
    if d > max_dist {
        return false;
    }
    if check_cone && d > 1e-4 {
        let rear = geom::heading(a.body.yaw + std::f64::consts::PI);
        let dot = (dx * rear[0] + dy * rear[1]) / d;
        if dot < def().spray_half_angle_deg.to_radians().cos() {
            return false;
        }
    }
    let me_z = a.body.z + a.body.t.height * 0.5;
    sim.solids.clear(a.body.p, me_z, o.body.p, o.body.z + o.body.t.height * 0.5, a.body.indoor) > 0.0
}

pub fn spray_target(sim: &Sim, i: usize, prefer: Option<usize>) -> Option<usize> {
    let reach = def().spray_m;
    if let Some(j) = prefer.filter(|&j| j < sim.agents.len() && spray_can_hit(sim, i, j, reach, false)) {
        return Some(j);
    }
    let me = &sim.agents[i];
    let hostile = |j: usize| {
        let o = &sim.agents[j];
        me.mind.threat == Some(o.id)
            || o.mind.react.as_ref().is_some_and(|r| r.at == me.id && matches!(r.does.as_str(), "chase" | "strike" | "stalk" | "warn" | "bark"))
    };
    (0..sim.agents.len())
        .filter(|&j| !sim.agents[j].body.t.person && spray_can_hit(sim, i, j, reach, false))
        .min_by(|&a, &b| {
            let da = geom::dist(me.body.p, sim.agents[a].body.p);
            let db = geom::dist(me.body.p, sim.agents[b].body.p);
            (!hostile(a)).cmp(&!hostile(b)).then(da.total_cmp(&db)).then(a.cmp(&b))
        })
}

pub fn skunk_should_spray(sim: &Sim, i: usize, prefer: Option<usize>) -> bool {
    if prefer.is_some_and(|j| j < sim.agents.len() && spray_can_hit(sim, i, j, SPRAY_CLOSE_M, false)) {
        return true;
    }
    if sim.now() < sim.agents[i].mind.stomp_until {
        return spray_target(sim, i, prefer).is_some();
    }
    (0..sim.agents.len()).any(|j| !sim.agents[j].body.t.person && spray_can_hit(sim, i, j, SPRAY_CLOSE_M, false))
}

const SPRAY_CLOSE_M: f64 = 2.8;
const DIG_WALL_CLEAR_M: f64 = 0.12;
const DIG_STEP_MPS: f64 = 3.5;
const SPRAY_RECOIL_MPS: f64 = 3.4;
const SPRAY_RECOIL_S: f64 = 0.75;

pub fn release_sprays(sim: &mut Sim) {
    if sim.pending_sprays.is_empty() {
        return;
    }
    let now = sim.now() + 1e-9;
    let due: Vec<(f64, usize, Option<usize>)> = sim.pending_sprays.iter().copied().filter(|p| p.0 <= now).collect();
    sim.pending_sprays.retain(|p| p.0 > now);
    for (_, i, aim) in due {
        if sim.agents[i].present && sim.agents[i].vitals.health > 0.0 {
            release_spray(sim, i, aim);
        }
    }
}

fn cat_fence_escape(sim: &mut Sim, victim: usize, from: Pt) -> Option<(Pt, Vec<Pt>, Option<(Pt, Pt)>)> {
    let d = def();
    let b = sim.agents[victim].body.clone();
    let lim = sim.map.meta.half_size - 4.0;
    let away = geom::sub(b.p, from);
    let away = if geom::len(away) > 1e-4 { geom::norm(away) } else { geom::heading(b.yaw) };
    let home = sim.agents[victim].home.map(|h| sim.layer.homes[h].door);
    let fence_min_w = crate::body::def().fence_top_share * b.t.length;
    let w = &sim.solids;
    let mut cands: Vec<(f64, Pt, Pt, Pt, bool)> = Vec::new();
    w.for_each_near(b.p, d.pet_fence_m, |si| {
        let s = w.get(si);
        let crate::body::solids::Owner::Barrier(bi) = s.owner else { return };
        let crate::body::solids::Form::Line { a: pa, b: pb, .. } = s.form else { return };
        let Some(br) = sim.map.barriers.get(bi) else { return };
        let on = |p: Pt, u: Pt, v: Pt| geom::dist(geom::seg_closest(p, u, v).0, p) < 0.02;
        let Some((a, e)) = br.line.windows(2).map(|x| (x[0], x[1])).find(|&(u, v)| on(pa, u, v) && on(pb, u, v)) else { return };
        let (len, edge) = (geom::dist(a, e), 2.0 + b.t.radius);
        if len < 2.0 * edge {
            return;
        }
        let (_, t) = geom::seg_closest(b.p, a, e);
        let q = geom::lerp(a, e, t.clamp(edge / len, 1.0 - edge / len));
        if !on(q, pa, pb) {
            return;
        }
        let to = geom::sub(q, b.p);
        let dist = geom::len(to);
        if dist > d.pet_fence_m || geom::dot(to, away) <= 0.3 * geom::len(to) {
            return;
        }
        let rise = s.top - w.ground(q);
        let standable = s.perch > 0.0 || s.width >= fence_min_w;
        let through = s.gap > 0.0 && b.t.squeeze <= s.gap;
        if rise <= b.t.step_up || rise > b.t.reach_top || !(standable || crate::body::can_climb_solid(&b, s)) || (through && !is_hedge(br)) {
            return;
        }
        let across = geom::perp(geom::norm(geom::sub(e, a)));
        let cross = if geom::dot(across, to) >= 0.0 { across } else { geom::mul(across, -1.0) };
        if geom::dot(cross, away) <= 0.0 {
            return;
        }
        let far = geom::add(q, geom::mul(cross, s.width + d.pet_fence_beyond_m));
        let gz = w.ground(far);
        let probe = crate::body::solids::Probe { r: b.t.radius, z0: gz + b.t.step_up, z1: gz + b.t.height, squeeze: b.t.squeeze, opens: false, enter: false, indoor: None };
        if far[0].abs() > lim || far[1].abs() > lim || w.in_water(far) || sim.traffic.near_lane(far, 1.5) || w.hit(far, &probe).is_some() || (gz - w.ground(q)).abs() > b.t.reach_top {
            return;
        }
        cands.push((dist - 2.0 * geom::dot(cross, away), far, a, e, through));
    });
    cands.sort_by(|x, y| x.0.total_cmp(&y.0));
    let nav = sim.nav.as_mut()?;
    cands.into_iter().find_map(|(_, far, a, e, through)| {
        let path = nav.path(&b, b.p, far)?;
        let over = std::iter::once(b.p).chain(path.iter().copied()).collect::<Vec<Pt>>().windows(2).any(|s| geom::seg_cross(s[0], s[1], a, e).is_some());
        (over && home.is_none_or(|h| nav.can_reach(&b, far, h))).then_some((far, path, through.then_some((a, e))))
    })
}

fn pet_flee_point(sim: &Sim, victim: usize, from: Pt) -> Option<Pt> {
    let v = &sim.agents[victim];
    let away = geom::sub(v.body.p, from);
    let base = if geom::len(away) > 1e-4 { geom::yaw_of(away) } else { v.body.yaw };
    let reach = def().pet_flee_m;
    let lim = sim.map.meta.half_size - 4.0;
    let z = v.body.z + v.body.t.height * 0.5;
    [0.0f64, 25.0, -25.0, 50.0, -50.0, 75.0, -75.0].iter().find_map(|&off| {
        let q = geom::add(v.body.p, geom::mul(geom::heading(base + off.to_radians()), reach));
        let qz = sim.solids.ground(q);
        (q[0].abs() <= lim
            && q[1].abs() <= lim
            && !sim.solids.in_water(q)
            && !sim.traffic.near_lane(q, 1.5)
            && sim.solids.walls_clear(v.body.p, z, q, qz + v.body.t.height * 0.5))
        .then_some(q)
    })
}

fn release_spray(sim: &mut Sim, i: usize, aim: Option<usize>) {
    let d = def();
    let now = sim.now();
    let me_id = sim.agents[i].id;
    let me_p = sim.agents[i].body.p;
    let me_indoor = sim.agents[i].body.indoor;
    let my_k = sim.agents[i].kingdom;
    let name = sim.agents[i].name.clone();
    let aim = aim.filter(|&j| spray_can_hit(sim, i, j, d.spray_m * 1.25, false)).or_else(|| spray_target(sim, i, None));
    let me_yaw = match aim {
        Some(j) => {
            let to = geom::sub(sim.agents[j].body.p, me_p);
            let rear_yaw = if geom::len(to) > 1e-4 { geom::yaw_of(to) + std::f64::consts::PI } else { sim.agents[i].body.yaw };
            sim.agents[i].body.yaw = rear_yaw;
            rear_yaw
        }
        None => sim.agents[i].body.yaw,
    };
    sim.agents[i].mind.defence_until = now + d.spray_turn_s;
    let nerve_mult = sim.agents[i].skills.combat_nerve_mult();
    sim.train_skill(i, crate::skills::Skill::Combat, 2.0);
    let spray_yaw = me_yaw + std::f64::consts::PI;
    let db = crate::senses::def().sound.vocal.get(&sim.agents[i].body.t.kind).copied().unwrap_or(74.0).max(74.0);
    let tail_p = geom::add(me_p, geom::mul(geom::heading(spray_yaw), 0.25));
    sim.noises.push_back(Noise::new(tail_p, me_indoor, db, now, me_id, NoiseKind::Action, my_k, None, "spray").with_yaw(spray_yaw));
    let victims: Vec<usize> = (0..sim.agents.len())
        .filter(|&j| spray_can_hit(sim, i, j, d.spray_m, true))
        .collect();
    sim.agents[i].next_defence = now + if victims.is_empty() { d.spray_miss_cooldown_s } else { d.defence_cooldown_s };
    for j in victims {
        let v_is_pet = matches!(sim.agents[j].role.as_str(), "cat" | "dog");
        let v_p = sim.agents[j].body.p;
        let v_z = sim.agents[j].body.z + sim.agents[j].body.t.height * 0.5;
        let v_name = sim.agents[j].name.clone();
        let v_id = sim.agents[j].id;
        sim.agents[j].mind.aware.remove(&me_id);
        sim.agents[j].mind.telegraph_until = 0.0;
        sim.agents[j].mind.react = None;
        sim.agents[j].mind.chase = None;
        sim.agents[j].next_contact = now + 2.5;
        sim.agents[j].mind.nerve = (sim.agents[j].mind.nerve - d.spray_nerve * nerve_mult).min(0.0);
        if !sim.agents[j].body.t.person {
            sim.agents[j].sprayed_until = now + 2.5 * 24.0 * Clock::hour_secs();
        }
        if v_is_pet {
            sim.noises.push_back(Noise::new(v_p, sim.agents[j].body.indoor, 78.0, now, v_id, NoiseKind::Alarm, None, Some(me_id), "yelp"));
        }
        retreat_from(sim, j, i);
        {
            let recoil = geom::sub(v_p, me_p);
            let recoil = if geom::len(recoil) > 1e-4 { geom::norm(recoil) } else { geom::heading(spray_yaw) };
            sim.agents[j].hit_until = now + SPRAY_RECOIL_S;
            sim.agents[j].body.vel = geom::add(sim.agents[j].body.vel, geom::mul(recoil, SPRAY_RECOIL_MPS));
        }
        sim.push_combat_event(crate::world::CombatEvent {
            tick: sim.clock.tick,
            attacker: i,
            target: Some(j),
            pos: v_p,
            z: v_z,
            kind: crate::world::CombatEventKind::Flee,
        });
        if Some(i) == sim.player {
            sim.push_interaction_event(InteractionEvent {
                tick: sim.clock.tick,
                kind: InteractionKind::Sprayed,
                actor_id: me_id,
                target_id: Some(v_id),
                den_idx: None,
                kingdom: my_k,
                trust_before: 0.0,
                trust_after: 0.0,
                posture: "yelps and flees from the musk spray".into(),
                cue: if v_is_pet { "yelp".into() } else { "spray".into() },
                subtitle: format!("{v_name} yelps and flees from the musk spray!"),
            });
        }
    }
    sim.agents[i].mind.threat = None;
    let v = crate::act::actor_verb(&name, "spray", "sprays");
    chronicle(sim, "defence", format!("{name} {v} musk, driving off nearby threats"));
}

pub fn trigger_defence(sim: &mut Sim, i: usize, prefer: Option<usize>) -> bool {
    let d = def();
    let now = sim.now();
    if now < sim.agents[i].next_defence {
        return false;
    }
    let defence = sim.agents[i].body.t.defence.clone();
    let me_id = sim.agents[i].id;
    let me_p = sim.agents[i].body.p;
    let me_z = sim.agents[i].body.z + sim.agents[i].body.t.height * 0.5;
    let me_indoor = sim.agents[i].body.indoor;
    let my_k = sim.agents[i].kingdom;
    let name = sim.agents[i].name.clone();
    match defence.as_str() {
        "spray" => {
            if sim.pending_sprays.iter().any(|&(_, s, _)| s == i) {
                return true;
            }
            if !skunk_should_spray(sim, i, prefer) {
                sim.agents[i].mind.stomp_until = now + 6.0;
                sim.agents[i].next_defence = now + 1.0;
                let db = crate::senses::def().sound.vocal.get(&sim.agents[i].body.t.kind).copied().unwrap_or(crate::senses::def().sound.vocal["default"]);
                sim.noises.push_back(Noise::new(me_p, me_indoor, db, now, me_id, NoiseKind::Action, my_k, None, "skunk_stomp"));
                sim.push_combat_event(crate::world::CombatEvent {
                    tick: sim.clock.tick,
                    attacker: i,
                    target: None,
                    pos: me_p,
                    z: me_z,
                    kind: crate::world::CombatEventKind::Warn,
                });
                let victims: Vec<usize> = (0..sim.agents.len())
                    .filter(|&j| spray_can_hit(sim, i, j, d.spray_m * 1.35, false))
                    .collect();
                for j in victims {
                    sim.agents[j].mind.nerve = (sim.agents[j].mind.nerve - d.spray_nerve * 0.25).max(0.0);
                }
                let v = crate::act::actor_verb(&name, "stomp", "stomps");
                sim.note(format!("{name} {v} its front feet in a sharp warning"));
                return true;
            }
            sim.agents[i].mind.stomp_until = 0.0;
            let aim = spray_target(sim, i, prefer);
            if let Some(j) = aim {
                let to = geom::sub(sim.agents[j].body.p, me_p);
                if geom::len(to) > 1e-4 {
                    sim.agents[i].body.yaw = geom::yaw_of(to);
                }
            }
            sim.agents[i].mind.defence_until = now + d.spray_windup_s + d.spray_turn_s;
            sim.agents[i].next_defence = now + d.spray_windup_s + d.spray_miss_cooldown_s;
            let db = crate::senses::def().sound.vocal.get(&sim.agents[i].body.t.kind).copied().unwrap_or(crate::senses::def().sound.vocal["default"]);
            sim.noises.push_back(Noise::new(me_p, me_indoor, db, now, me_id, NoiseKind::Action, my_k, None, "skunk_stomp"));
            sim.push_combat_event(crate::world::CombatEvent {
                tick: sim.clock.tick,
                attacker: i,
                target: aim,
                pos: me_p,
                z: me_z,
                kind: crate::world::CombatEventKind::Warn,
            });
            sim.pending_sprays.push((now + d.spray_windup_s, i, aim));
            let v = crate::act::actor_verb(&name, "stamp", "stamps");
            sim.note(format!("{name} {v} and raises its tail"));
            true
        }
        "play_dead" => {
            sim.agents[i].mind.defence_until = now + crate::mind::def().threat.defence_s;
            sim.agents[i].next_defence = now + d.defence_cooldown_s;
            sim.train_skill(i, crate::skills::Skill::Combat, 1.5);
            for j in 0..sim.agents.len() {
                if j != i && sim.agents[j].mind.react.as_ref().is_some_and(|r| r.at == me_id) {
                    sim.agents[j].mind.react = None;
                    sim.agents[j].mind.chase = None;
                    sim.agents[j].mind.aware.remove(&me_id);
                }
            }
            let v = crate::act::actor_verb(&name, "play", "plays");
            sim.note(format!("{name} {v} dead"));
            true
        }
        "curl" => {
            sim.agents[i].mind.defence_until = now + crate::mind::def().threat.defence_s;
            sim.agents[i].next_defence = now + d.defence_cooldown_s;
            sim.train_skill(i, crate::skills::Skill::Combat, 1.5);
            let v = crate::act::actor_verb(&name, "curl", "curls");
            sim.note(format!("{name} {v} into a spiny ball"));
            true
        }
        _ => false,
    }
}

pub fn resolve_defence_on_hit(sim: &mut Sim, attacker: usize, defender: usize) -> (f64, f64) {
    let d = def();
    let now = sim.now();
    let defence = sim.agents[defender].body.t.defence.clone();
    let active = now < sim.agents[defender].mind.defence_until;
    match defence.as_str() {
        "play_dead" if active => {
            let def_id = sim.agents[defender].id;
            sim.agents[attacker].mind.react = None;
            sim.agents[attacker].mind.chase = None;
            sim.agents[attacker].mind.aware.remove(&def_id);
            (0.0, 0.0)
        }
        "spray" if now >= sim.agents[defender].next_defence => {
            trigger_defence(sim, defender, Some(attacker));
            (1.0, 1.0)
        }
        "curl" if active => {
            sim.agents[attacker].vitals.hurt(d.curl_recoil_hurt);
            sim.agents[attacker].mind.nerve -= d.curl_recoil_nerve;
            let (aname, dname) = (sim.agents[attacker].name.clone(), sim.agents[defender].name.clone());
            let v = crate::act::actor_verb(&aname, "recoil", "recoils");
            sim.note(format!("{aname} {v} from {dname}'s spines"));
            if sim.agents[attacker].mind.nerve < 0.0 {
                retreat_from(sim, attacker, defender);
            }
            (d.curl_damage_mult, d.curl_damage_mult)
        }
        "stand" => {
            sim.agents[attacker].vitals.hurt(d.stand_counter_hurt);
            sim.agents[attacker].mind.nerve -= d.stand_counter_nerve;
            if sim.agents[attacker].mind.nerve < 0.0 {
                retreat_from(sim, attacker, defender);
            }
            (1.0, d.stand_nerve_mult)
        }
        _ => (1.0, 1.0),
    }
}

pub fn record_skirmish(sim: &mut Sim, winner: usize, loser: usize) {
    let (wk, lk) = (sim.agents[winner].kingdom, sim.agents[loser].kingdom);
    if let (Some(w), Some(l)) = (wk, lk) {
        if w != l {
            if let Some(ws) = sim.kingdoms.get_mut(w) {
                ws.skirmishes += 1;
            }
            *sim.pair_clashes.entry(diplomacy::pair(w, l)).or_default() += 1;
            award_prestige(sim, winner, 2);
            award_prestige(sim, loser, -2);
        }
    }
}

pub fn try_discover_kingdom(sim: &mut Sim, actor: usize, informant: usize) {
    if Some(actor) != sim.player || informant >= sim.agents.len() {
        return;
    }
    let d = def();
    let ida = sim.agents[actor].id;
    let idb = sim.agents[informant].id;
    let Some(k) = sim.agents[informant].kingdom else { return };
    let trust_after = trust_of(&sim.agents[informant], ida);
    if trust_after < d.greet_trust || !sim.discover_kingdom(k) {
        return;
    }
    let o_name = sim.agents[informant].name.clone();
    let o_rank = sim.agents[informant].rank;
    let o_kind = sim.agents[informant].body.t.kind.clone();
    let kname = name_of(&sim.layer, k).to_string();
    let rank_lbl = match o_rank {
        Rank::Ruler => "ruler",
        Rank::Warden => "warden",
        _ => "trusted member",
    };
    let dsub = format!("You learn of {kname} from {o_name}, a {rank_lbl}.");
    sim.push_interaction_event(InteractionEvent {
        tick: sim.clock.tick,
        kind: InteractionKind::KingdomDiscovered,
        actor_id: ida,
        target_id: Some(idb),
        den_idx: sim.agents[informant].den,
        kingdom: Some(k),
        trust_before: trust_after,
        trust_after,
        posture: "shares the scent of the kingdom".into(),
        cue: crate::world::vocal_cue(&o_kind).to_string(),
        subtitle: dsub.clone(),
    });
    chronicle(sim, "kingdom", dsub);
}

pub fn greet_kin(sim: &mut Sim, a: usize, b: usize) {
    let d = def();
    let now = sim.now();
    let (ida, idb) = (sim.agents[a].id, sim.agents[b].id);
    let trust_before = trust_of(&sim.agents[b], ida);
    for idx in [a, b] {
        sim.agents[idx].mind.nerve = (sim.agents[idx].mind.nerve + d.greet_nerve).min(1.0);
        sim.agents[idx].mind.greet_until = now + d.greet_cooldown_s;
    }
    adjust_trust(sim, a, idb, d.greet_trust_gain);
    adjust_trust(sim, b, ida, d.greet_trust_gain);
    let trust_after = trust_of(&sim.agents[b], ida);
    let same_k = sim.agents[a].kingdom.is_some() && sim.agents[a].kingdom == sim.agents[b].kingdom;
    if same_k {
        let (ta, tb) = (sim.agents[a].mind.threat, sim.agents[b].mind.threat);
        if let Some(t) = ta.filter(|&t| t != idb) {
            let entry = sim.agents[b].mind.aware.entry(t).or_insert(0.0);
            *entry = entry.max(d.alarm_aware);
        }
        if let Some(t) = tb.filter(|&t| t != ida) {
            let entry = sim.agents[a].mind.aware.entry(t).or_insert(0.0);
            *entry = entry.max(d.alarm_aware);
        }
    }
    if Some(a) == sim.player {
        let pa = sim.agents[a].body.p;
        let pb = sim.agents[b].body.p;
        if geom::dist(pa, pb) > 0.05 && !matches!(sim.agents[b].body.mode, crate::body::Mode::Climb { .. }) {
            sim.agents[b].body.yaw = geom::yaw_of(geom::sub(pa, pb));
        }
        let o_name = sim.agents[b].name.clone();
        let o_kind = sim.agents[b].body.t.kind.clone();
        let o_rank = sim.agents[b].rank;
        let o_kingdom = sim.agents[b].kingdom;
        let o_role = sim.agents[b].role.clone();
        let o_person = sim.agents[b].body.t.person;
        let posture = match o_kind.as_str() {
            "european_hedgehog" => "snuffles close with relaxed spines",
            "eurasian_badger" => "rumbles softly and touches snouts",
            "red_fox" => "dips its ears and touches noses softly",
            "stone_marten" => "arches low and sniffs cheek-to-cheek",
            "raccoon" => "chatters warmly and taps paws",
            "striped_skunk" => "drops its tail and snuffles softly",
            "virginia_opossum" => "clicks quietly and touches whiskers",
            "red_squirrel" | "grey_squirrel" | "fox_squirrel" => "chirps softly and dips its tail",
            "brown_rat" => "twitches its whiskers and chitters warmly",
            _ => "touches noses briefly in greeting",
        };
        let cue = crate::world::vocal_cue(&o_kind).to_string();
        let subtitle = if trust_after >= d.greet_trust {
            format!("{o_name} {posture} and eases close, sharing the scent of the yard.")
        } else {
            format!("{o_name} pauses, sizing you up cautiously with a brief sniff.")
        };
        sim.push_interaction_event(InteractionEvent {
            tick: sim.clock.tick,
            kind: InteractionKind::Greet,
            actor_id: ida,
            target_id: Some(idb),
            den_idx: sim.agents[b].den,
            kingdom: o_kingdom.filter(|&k| sim.is_kingdom_discovered(k)),
            trust_before,
            trust_after,
            posture: posture.into(),
            cue: cue.clone(),
            subtitle,
        });
        if let Some(k) = o_kingdom {
            let deep = trust_after >= d.greet_trust;
            if deep && sim.discover_kingdom(k) {
                let kname = name_of(&sim.layer, k).to_string();
                let rank_lbl = match o_rank {
                    Rank::Ruler => "ruler",
                    Rank::Warden => "warden",
                    _ => "trusted member",
                };
                let dsub = format!("You learn of {kname} from {o_name}, a {rank_lbl}.");
                sim.push_interaction_event(InteractionEvent {
                    tick: sim.clock.tick,
                    kind: InteractionKind::KingdomDiscovered,
                    actor_id: ida,
                    target_id: Some(idb),
                    den_idx: sim.agents[b].den,
                    kingdom: Some(k),
                    trust_before,
                    trust_after,
                    posture: posture.into(),
                    cue: cue.clone(),
                    subtitle: dsub.clone(),
                });
                chronicle(sim, "kingdom", dsub);
            }
            if sim.is_kingdom_discovered(k) && trust_after >= d.greet_trust {
                let kd = sim.agents[b].den.or_else(|| sim.den_owners.iter().position(|&o| o == Some(k)));
                if let Some(kd) = kd {
                    if sim.discover_den(kd) {
                        let kname = name_of(&sim.layer, k).to_string();
                        sim.push_interaction_event(InteractionEvent {
                            tick: sim.clock.tick,
                            kind: InteractionKind::DenDiscovered,
                            actor_id: ida,
                            target_id: Some(idb),
                            den_idx: Some(kd),
                            kingdom: Some(k),
                            trust_before,
                            trust_after,
                            posture: posture.into(),
                            cue: cue.clone(),
                            subtitle: format!("{o_name} shares the scent of {kname}'s den."),
                        });
                    }
                }
            }
        }
        if !o_person
            && o_role.is_empty()
            && sim.active_quest.as_ref().is_none_or(|q| q.giver_id != idb && (o_kingdom.is_none() || q.kingdom != o_kingdom))
        {
            if let Some(q) = quest::offered_for_agent(sim, b) {
                sim.mark_quest_offered(idb);
                if q.kind == QuestKind::RepairDen {
                    quest::show_damage(sim, b, &q);
                }
                let qsub = q.observer_note(&sim.layer);
                sim.push_interaction_event(InteractionEvent {
                    tick: sim.clock.tick,
                    kind: InteractionKind::QuestOffered,
                    actor_id: idb,
                    target_id: Some(ida),
                    den_idx: q.den_idx,
                    kingdom: q.kingdom,
                    trust_before,
                    trust_after,
                    posture: "glances back toward its den".into(),
                    cue,
                    subtitle: qsub,
                });
            }
        }
    }
}

pub fn impression(sim: &Sim, observer: usize, subject: usize) -> String {
    let o = &sim.agents[observer];
    let sub = &sim.agents[subject];
    let who = actor_label(o);
    let same_k = sub.kingdom.is_some() && sub.kingdom == o.kingdom;
    let att_tag = if o.role.is_empty() && !o.body.t.person && !same_k {
        format!(" [{}]", attitude(sim, observer, sub.id).label())
    } else {
        String::new()
    };
    if o.mind.threat == Some(sub.id) {
        let flee_body = match o.body.t.kind.as_str() {
            "european_hedgehog" => "huffs tightly and tucks its spines toward cover",
            "red_squirrel" | "grey_squirrel" | "fox_squirrel" => "barks sharply and scrambles for the nearest trunk",
            "eurasian_badger" => "grunts low and trots back toward its sett",
            _ => "flattens its ears and bolts for cover",
        };
        return format!("{who}{att_tag} {flee_body}");
    }
    if let Some(r) = o.mind.react.as_ref().filter(|r| r.at == sub.id) {
        let body = match r.does.as_str() {
            "warn" => {
                if o.role == "cat" {
                    "arches its back and hisses low, tail puffed".into()
                } else {
                    let sub_is_player = sim.player == Some(subject);
                    let kname = o
                        .kingdom
                        .filter(|&k| !sub_is_player || sim.awareness_of_kingdom(Some(subject), k) != crate::world::Awareness::Unknown)
                        .map_or("its territory", |k| name_of(&sim.layer, k));
                    match o.body.t.kind.as_str() {
                        "european_hedgehog" => format!("snorts and bristles its spines along {kname}'s border"),
                        "eurasian_badger" => format!("snorts and lowers its striped head, guarding {kname}'s border"),
                        "red_fox" => format!("arches its brush and bares teeth, warning you off {kname}'s territory"),
                        "red_squirrel" | "grey_squirrel" | "fox_squirrel" => format!("chatters and flicks its tail furiously at {kname}'s border"),
                        "striped_skunk" | "virginia_opossum" | "stone_marten" => {
                            format!("arches its back and hisses, warning you off {kname}'s border")
                        }
                        _ => format!("bristles and stamps, warning you off {kname}'s border"),
                    }
                }
            }
            "bark" => "barks sharply from the garden, hackles raised".into(),
            "chat" => "pauses to chat with a neighbour on the footpath".into(),
            "chase" => if o.role == "dog" { "bounds forward barking, chasing you off!".into() } else { "lunges toward you, ears pinned back!".into() },
            "stalk" => "crouches low and creeps closer, eyes locked on you".into(),
            "greet" => match o.body.t.kind.as_str() {
                "european_hedgehog" => "snuffles close with relaxed spines".into(),
                "eurasian_badger" => "rumbles softly and touches snouts".into(),
                "red_squirrel" | "grey_squirrel" | "fox_squirrel" => "chirps softly and dips its tail".into(),
                "brown_rat" => "twitches its whiskers and chitters warmly".into(),
                _ => "trots over, touching noses warmly".into(),
            },
            "shoo" => "waves and shouts to drive you away".into(),
            "look" => if o.role == "child" { "stops and stares in wide-eyed curiosity".into() } else { "turns to watch you closely".into() },
            other => format!("reacts ({other})"),
        };
        return format!("{who}{att_tag} {body}");
    }
    let body = if o.body.t.person {
        "glances in your direction"
    } else if same_k {
        if sub.rank == Rank::Ruler {
            match o.body.t.kind.as_str() {
                "european_hedgehog" => "flattens its spines and yields the path to its ruler",
                "eurasian_badger" => "dips its striped head in quiet deference to its ruler",
                "red_fox" => "lowers its ears and brush, deferring to its ruler",
                "red_squirrel" | "grey_squirrel" | "fox_squirrel" => "gives a soft chirp and steps aside for its ruler",
                _ => "dips its head and yields the path to its ruler",
            }
        } else if o.rank == Rank::Ruler {
            "holds its ground calmly, watching over the party"
        } else if sub.rank == Rank::Warden && o.rank == Rank::Member {
            "glances over with quiet respect for a warden"
        } else {
            match o.body.t.kind.as_str() {
                "european_hedgehog" => "huffs softly, spines lying flat beside kin",
                "eurasian_badger" => "rumbles low and dips its striped snout in greeting",
                "red_fox" => "flicks its brush and tilts an ear toward kin",
                "red_squirrel" | "grey_squirrel" | "fox_squirrel" => "gives a quiet chirp and lowers its tail",
                "brown_rat" => "twitches its whiskers, unbothered by kin",
                "stone_marten" => "glances over with a soft, relaxed chirp",
                _ => "recognises kin with a relaxed flick of the ears",
            }
        }
    } else {
        match attitude(sim, observer, sub.id) {
            Attitude::Greeting => "recognises a friend, posture relaxed",
            Attitude::Ignoring => "glances over, then calmly goes about its business",
            Attitude::Grudge => "stiffens and bares teeth, remembering an old clash",
            Attitude::Warning => "freezes briefly, watching warily",
        }
    };
    format!("{who}{att_tag} {body}")
}

pub fn compass_to(from: Pt, to: Pt) -> &'static str {
    let ang = (to[0] - from[0]).atan2(to[1] - from[1]).to_degrees().rem_euclid(360.0);
    const DIRS: [&str; 8] = ["north", "north-east", "east", "south-east", "south", "south-west", "west", "north-west"];
    DIRS[((ang + 22.5) / 45.0).floor() as usize % 8]
}

pub fn scent_impression(sim: &Sim, i: usize) -> Option<String> {
    let a = &sim.agents[i];
    if a.body.t.person || a.body.t.smell <= 0.0 {
        return None;
    }
    let now = sim.now();
    let p = a.body.p;
    let smell = a.body.t.smell;
    let danger_smell = smell * 0.6;
    if let Some((d, o)) = sim
        .agents
        .iter()
        .enumerate()
        .filter(|&(j, o)| {
            j != i
                && o.present
                && !o.sheltered
                && o.vitals.health > 0.0
                && o.body.indoor == a.body.indoor
                && (o.role == "dog" || o.role == "cat")
                && o.body.t.mass * def().bold_mass_ratio > effective_mass(sim, i)
        })
        .map(|(_, o)| (geom::dist(p, o.body.p), o))
        .filter(|(d, _)| *d > 2.5 && *d <= danger_smell)
        .min_by(|x, y| x.0.total_cmp(&y.0))
    {
        return Some(format!("sharp scent of a prowling {} drifts from the {} ({d:.0} m)", o.role, compass_to(p, o.body.p)));
    }
    if a.vitals.thirst >= 0.45 {
        let best_water = sim
            .water_things
            .iter()
            .filter_map(|&idx| {
                let t = &sim.things[idx];
                (t.indoor == a.body.indoor).then_some(t.p)
            })
            .chain(sim.solids.water.iter().filter(|_| a.body.indoor.is_none()).map(|r| geom::ring_closest(p, r).0))
            .map(|wp| (geom::dist(p, wp), wp))
            .filter(|(d, _)| *d > 2.0 && *d <= smell * 1.4)
            .min_by(|x, y| x.0.total_cmp(&y.0));
        if let Some((d, wp)) = best_water {
            return Some(format!("cool scent of water drifts from the {} ({d:.0} m)", compass_to(p, wp)));
        }
    }
    if a.cargo > 0 {
        let target_k = a.kingdom.or_else(|| controller_at(sim, p)).or_else(|| nearest_kingdom(&sim.layer, p));
        if let Some(k) = target_k.filter(|&k| can_stash_at(sim, i, k)) {
            if let Some(seat) = sim.kingdom_den(k) {
                let d = geom::dist(p, seat);
                if d > def().stash_reach_m {
                    return Some(format!("scent of {}'s den stash draws you {} ({d:.0} m)", name_of(&sim.layer, k), compass_to(p, seat)));
                }
            }
        }
    }
    if a.vitals.hunger >= 0.30 || a.cargo == 0 {
        let scent_mult = a.skills.scent_range_mult();
        let food_reach = (if a.vitals.hunger >= 0.45 { smell * 1.6 } else { smell * 1.2 }) * scent_mult;
        let best_food = sim
            .food_things
            .iter()
            .filter_map(|&idx| {
                let t = &sim.things[idx];
                if !t.active || t.food == 0 || t.indoor != a.body.indoor {
                    return None;
                }
                let td = sim.thing_defs[idx];
                if !a.body.t.diet.iter().any(|x| *x == td.food) {
                    return None;
                }
                let d = geom::dist(p, t.p);
                let lim = if t.lid > 0 && !t.tipped { food_reach * crate::senses::def().smell.indoor_share } else { food_reach };
                (d > 1.5 && d <= lim).then_some((d, t.p, td.food.as_str()))
            })
            .min_by(|x, y| x.0.total_cmp(&y.0));
        if let Some((d, fp, food)) = best_food {
            let scent = match food {
                "invertebrates" => "grubs and beetles",
                "scraps" => "discarded scraps",
                "pet_food" => "pet food",
                "seeds" => "fallen nuts and seeds",
                "fruit" => "sweet fallen fruit",
                other => other,
            };
            return Some(format!("scent of {scent} drifts from the {} ({d:.0} m)", compass_to(p, fp)));
        }
    }
    if let Some((d, tr)) = sim
        .tracks
        .iter()
        .filter(|tr| tr.strength(now) > 0.4 && tr.kingdom != a.kingdom)
        .map(|tr| (geom::dist(p, tr.p), tr))
        .filter(|(d, _)| *d <= 12.0)
        .min_by(|x, y| x.0.total_cmp(&y.0))
    {
        return Some(format!("fresh {} tracks pass {} ({d:.0} m)", tr.species.replace('_', " "), compass_to(p, tr.p)));
    }
    if let Some((d, o)) = sim
        .agents
        .iter()
        .enumerate()
        .filter(|&(j, o)| {
            j != i
                && o.present
                && !o.sheltered
                && !is_asleep(sim, j)
                && o.vitals.health > 0.0
                && o.body.indoor == a.body.indoor
                && o.role.is_empty()
                && !o.body.t.person
        })
        .map(|(_, o)| (geom::dist(p, o.body.p), o))
        .filter(|(d, _)| *d > 5.0 && *d <= smell * 1.1)
        .min_by(|x, y| {
            let rival_x = x.1.kingdom != a.kingdom;
            let rival_y = y.1.kingdom != a.kingdom;
            rival_y.cmp(&rival_x).then(x.0.total_cmp(&y.0))
        })
    {
        let sp = o.body.t.kind.replace('_', " ");
        let dir = compass_to(p, o.body.p);
        if o.kingdom.is_some() && o.kingdom == a.kingdom {
            return Some(format!("familiar scent of kin ({sp}) drifts from the {dir} ({d:.0} m)"));
        }
        let k_tag = o
            .kingdom
            .filter(|&k| Some(i) != sim.player || sim.is_kingdom_discovered(k))
            .map(|k| format!("{} ", name_of(&sim.layer, k)))
            .unwrap_or_default();
        return Some(format!("warm scent of a {k_tag}{sp} drifts from the {dir} ({d:.0} m)"));
    }
    None
}

pub fn turf_label(sim: &Sim, p: Pt, my_kingdom: Option<usize>) -> String {
    match (controller_at(sim, p), my_kingdom) {
        (Some(k), Some(me)) if k == me => format!("{} (home territory)", name_of(&sim.layer, k)),
        (Some(k), Some(_)) => format!("{} (rival territory)", name_of(&sim.layer, k)),
        (Some(k), None) => format!("{} territory", name_of(&sim.layer, k)),
        (None, _) => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::act::Command;
    use crate::world::{Sim, Spawn, Spec};
    use map::game::{Animal, Den, GameLayer, Kingdom, Thing};
    use map::schema::{Map, Meta};
    use std::collections::BTreeMap;
    use std::path::PathBuf;

    fn init_defs() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
    }

    fn two_kingdom_world() -> (Map, GameLayer) {
        init_defs();
        let map = Map {
            meta: Meta { lat: 35.72776, lon: 139.88384, half_size: 80.0, label: "test".into(), ..Meta::default() },
            ..Map::default()
        };
        let west = vec![vec![[-60.0, -60.0], [0.0, -60.0], [0.0, 60.0], [-60.0, 60.0], [-60.0, -60.0]]];
        let east = vec![vec![[0.0, -60.0], [60.0, -60.0], [60.0, 60.0], [0.0, 60.0], [0.0, -60.0]]];
        let layer = GameLayer {
            dens: vec![
                Den { species: "raccoon".into(), kind: "hollow".into(), p: [-25.0, 0.0], z: 0.0, facing: [1.0, 0.0], entrance: [0.2, 0.2], sleeps: 2, nursery: true, latrine: None, holes: vec![], from: String::new() },
                Den { species: "raccoon".into(), kind: "hollow".into(), p: [-10.0, 10.0], z: 0.0, facing: [1.0, 0.0], entrance: [0.2, 0.2], sleeps: 1, nursery: false, latrine: None, holes: vec![], from: String::new() },
                Den { species: "red_fox".into(), kind: "earth".into(), p: [25.0, 0.0], z: 0.0, facing: [-1.0, 0.0], entrance: [0.3, 0.3], sleeps: 2, nursery: true, latrine: None, holes: vec![], from: String::new() },
                Den { species: "red_fox".into(), kind: "earth".into(), p: [5.0, 0.0], z: 0.0, facing: [-1.0, 0.0], entrance: [0.3, 0.3], sleeps: 1, nursery: false, latrine: None, holes: vec![], from: String::new() },
            ],
            animals: vec![
                Animal { species: "raccoon".into(), sex: "female".into(), core: 0, dens: vec![0, 1], kingdom: Some(0) },
                Animal { species: "raccoon".into(), sex: "male".into(), core: 0, dens: vec![0, 1], kingdom: Some(0) },
                Animal { species: "red_fox".into(), sex: "female".into(), core: 2, dens: vec![2, 3], kingdom: Some(1) },
                Animal { species: "red_fox".into(), sex: "male".into(), core: 3, dens: vec![3, 2], kingdom: Some(1) },
            ],
            kingdoms: vec![
                Kingdom { name: "West Ward".into(), rings: west, members: 2, makeup: BTreeMap::from([("raccoon".into(), 2)]), seat: Some(0) },
                Kingdom { name: "East Ward".into(), rings: east, members: 2, makeup: BTreeMap::from([("red_fox".into(), 2)]), seat: Some(2) },
            ],
            things: vec![
                Thing { kind: "street_bin".into(), p: [-23.0, 0.0], z: 0.0, facing: None, home: None, from: String::new(), state: String::new(), stock: 0.0, range: 0.0, cone: 0.0, at: None },
            ],
            ..GameLayer::default()
        };
        (map, layer)
    }

    #[test]
    fn wild_player_spawns_independent_and_builds_cred_to_join_rank_and_exile() {
        let (map, layer) = two_kingdom_world();
        let spec = Spec {
            start: "2026-06-15 15:00:00".into(),
            seed: 7,
            player: Some(Spawn { kind: "raccoon".into(), at: [-24.0, 0.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
            ..Spec::default()
        };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        let p = sim.player.unwrap();
        assert_eq!(sim.agents[p].kingdom, None);
        assert_eq!(sim.agents[p].rank, Rank::Independent);
        assert!(!can_join(&sim, p, 0));

        sim.discover_kingdom(0);
        sim.agents[p].cargo = 2;
        sim.agents[p].cargo_kcal = 250.0;
        sim.step(&[Command::Stash(StashAt::Seat(0))]);
        assert_eq!(sim.kingdoms[0].stash, 1);
        assert_eq!(cred_of(&sim, 0), def().cred_stash);
        sim.step(&[Command::Stash(StashAt::Seat(0))]);
        assert!(cred_of(&sim, 0) >= def().join_cred);
        assert!(can_join(&sim, p, 0));

        sim.step(&[Command::JoinKingdom(0)]);
        assert_eq!(sim.agents[p].kingdom, Some(0));
        assert_eq!(sim.agents[p].rank, Rank::Member);
        assert!(at_friendly_den(&sim, p));

        award_cred(&mut sim, 0, def().warden_cred);
        assert_eq!(sim.agents[p].rank, Rank::Warden);
        award_cred(&mut sim, 0, def().ruler_cred);
        assert_eq!(sim.agents[p].rank, Rank::Ruler);
        assert_eq!(sim.kingdoms[0].ruler, Some(sim.agents[p].id));

        sim.agents[p].body.p = [-24.0, 0.0];
        sim.agents[p].body.yaw = 0.0;
        sim.agents[0].body.p = [-23.65, 0.0];
        sim.step(&[Command::Swipe]);
        assert_eq!(sim.agents[p].kingdom, None, "attacking kin must exile player");
        assert_eq!(sim.agents[p].rank, Rank::Independent);
        assert!(is_exiled(&sim, 0));
        assert_ne!(sim.kingdoms[0].ruler, Some(sim.agents[p].id), "succession must pick a new ruler after exile");
        assert!(sim.chronicle.iter().any(|e| e.kind == "exile"));
    }

    #[test]
    fn diplomacy_skirmish_border_shift_den_transfer_and_defence() {
        let (map, layer) = two_kingdom_world();
        let spec = Spec {
            start: "2026-06-15 15:00:00".into(),
            seed: 15,
            player: Some(Spawn { kind: "raccoon".into(), at: [-24.0, 0.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
            ..Spec::default()
        };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        let p = sim.player.unwrap();
        sim.discover_kingdom(0);
        sim.completed_kingdom_quests.insert(0);
        award_cred(&mut sim, 0, def().ruler_cred);
        assert!(join_kingdom(&mut sim, p, 0));
        assert_eq!(sim.agents[p].rank, Rank::Ruler);

        set_diplomacy(&mut sim, 0, 1, Diplomacy::Peace);
        assert!(!can_start(&sim, p, CampaignKind::Skirmish, 1));
        assert!(!can_start(&sim, p, CampaignKind::Raid, 1));

        sim.kingdoms[1].stash = 2;
        sim.kingdoms[1].stash_kcal = 220.0;
        sim.step(&[Command::SetDiplomacy { target: 1, state: Diplomacy::Tense }]);
        assert_eq!(diplomacy_of(&sim, 0, 1), Diplomacy::Tense);
        assert!(can_start(&sim, p, CampaignKind::Raid, 1));
        assert!(!can_start(&sim, p, CampaignKind::Skirmish, 1));

        sim.step(&[Command::SetDiplomacy { target: 1, state: Diplomacy::War }]);
        assert_eq!(diplomacy_of(&sim, 0, 1), Diplomacy::War);
        assert!(can_start(&sim, p, CampaignKind::Skirmish, 1));
        sim.step(&[Command::StartCampaign { kind: CampaignKind::Skirmish, target: 1 }]);
        assert!(sim.campaigns.iter().any(|c| c.kind == CampaignKind::Skirmish && c.attacker == 0 && c.target_kingdom == 1));
        assert!(sim.campaigns.iter().any(|c| c.kind == CampaignKind::Defence && c.attacker == 1 && c.target_kingdom == 0));

        assert_eq!(controller_at(&sim, [5.0, 0.0]), Some(1));
        assert_eq!(den_owner(&sim, 3), Some(1));
        if let Some(c) = sim.campaigns.iter_mut().find(|c| c.kind == CampaignKind::Skirmish) {
            c.objective = [5.0, 0.0];
            c.progress = 0.98;
            c.phase = CampaignPhase::Contesting;
        }
        sim.agents[p].body.p = [5.0, 0.0];
        sim.agents[0].body.p = [4.5, 0.0];
        sim.agents[2].body.p = [55.0, 50.0];
        sim.agents[3].body.p = [55.0, 48.0];
        sim.next_campaign_tick = 0.0;
        step_campaigns(&mut sim);

        assert_eq!(controller_at(&sim, [5.0, 0.0]), Some(0), "winning border skirmish must shift border");
        assert_eq!(den_owner(&sim, 3), Some(0), "border den inside captured strip must transfer to victor");
        assert_eq!(sim.dens_captured, 1);
        assert!(sim.territory_rev >= 1);
    }

    #[test]
    fn stash_raid_campaign_and_quest_completion() {
        let (map, layer) = two_kingdom_world();
        let spec = Spec {
            start: "2026-06-15 15:00:00".into(),
            seed: 23,
            player: Some(Spawn { kind: "raccoon".into(), at: [-24.0, 0.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
            ..Spec::default()
        };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        let p = sim.player.unwrap();
        let ruler_idx = sim.kingdoms[0].ruler.unwrap() as usize;
        sim.agents[ruler_idx].sheltered = false;
        sim.agents[ruler_idx].present = true;
        sim.agents[ruler_idx].body.p = [-23.0, 0.0];

        sim.step(&[Command::Greet]);
        assert!(!sim.is_kingdom_discovered(0), "first greet with a ruler must not instantly reveal their kingdom");
        sim.agents[ruler_idx].mind.greet_until = 0.0;
        sim.step(&[Command::Greet]);
        sim.agents[ruler_idx].mind.greet_until = 0.0;
        sim.step(&[Command::Greet]);
        assert!(sim.is_kingdom_discovered(0), "repeated greeting builds trust to reveal the kingdom");
        let giver_id = sim.kingdoms[0].ruler.unwrap();
        sim.step(&[Command::AcceptQuest(giver_id)]);
        assert!(sim.active_quest.is_some());
        sim.agents[p].cargo = 1;
        sim.agents[p].cargo_kcal = 250.0;
        sim.step(&[Command::Stash(StashAt::Seat(0))]);
        assert!(sim.active_quest.is_none(), "stashing food should complete StockStash quest");
        assert_eq!(sim.quests_completed, 1);
        assert!(cred_of(&sim, 0) >= def().cred_stash + def().cred_quest);

        assert!(join_kingdom(&mut sim, p, 0));
        award_cred(&mut sim, 0, def().warden_cred);
        assert_eq!(sim.agents[p].rank, Rank::Warden);
        set_diplomacy(&mut sim, 0, 1, Diplomacy::Tense);
        sim.kingdoms[1].stash = 2;
        sim.kingdoms[1].stash_kcal = 240.0;
        let cid = start_campaign(&mut sim, p, CampaignKind::Raid, 1).expect("raid started");
        assert!(sim.campaigns.iter().any(|c| c.id == cid && c.kind == CampaignKind::Raid));

        sim.agents[p].body.p = [24.5, 0.0];
        sim.step(&[Command::Carry]);
        assert_eq!(sim.agents[p].cargo, 1);
        assert_eq!(sim.kingdoms[1].stash, 1);
        assert!(sim.campaigns.iter().any(|c| c.kind == CampaignKind::Defence && c.attacker == 1));
        sim.agents[p].body.p = [-24.5, 0.0];
        let cred_before = cred_of(&sim, 0);
        sim.step(&[Command::Stash(StashAt::Seat(0))]);
        assert_eq!(sim.agents[p].cargo, 0);
        assert!(cred_of(&sim, 0) >= cred_before + def().cred_campaign_win);
        assert!(!sim.campaigns.iter().any(|c| c.id == cid), "delivered raid loot should resolve Raid victory");
    }

    #[test]
    fn species_signature_defences_remain_intact() {
        let (map, layer) = two_kingdom_world();
        let spec = Spec {
            start: "2026-06-15 15:00:00".into(),
            seed: 41,
            player: Some(Spawn { kind: "skunk".into(), at: [-5.0, 0.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
            ..Spec::default()
        };
        let mut sim = Sim::new(map.clone(), layer.clone(), spec).expect("sim");
        let p = sim.player.unwrap();
        let pid = sim.agents[p].id;
        sim.agents[p].body.yaw = std::f64::consts::PI;
        sim.agents[2].body.p = [-3.0, 0.0];
        sim.agents[2].mind.react = Some(crate::mind::Reaction { does: "chase".into(), at: pid, until: 100.0 });
        sim.step(&[Command::Threaten]);
        assert!(!sim.pending_sprays.is_empty(), "a chasing animal within reach makes the skunk wind up its spray");
        let start = sim.now();
        while !sim.pending_sprays.is_empty() && sim.now() - start < 1.0 {
            sim.step(&[]);
        }
        assert!(sim.noises.iter().any(|n| n.cue == "spray"));
        assert!(sim.agents[2].mind.react.is_none());

        let spec2 = Spec {
            start: "2026-06-15 15:00:00".into(),
            seed: 42,
            player: Some(Spawn { kind: "opossum".into(), at: [-5.0, 0.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
            ..Spec::default()
        };
        let mut sim2 = Sim::new(map.clone(), layer.clone(), spec2).expect("sim");
        let p2 = sim2.player.unwrap();
        let p2id = sim2.agents[p2].id;
        sim2.agents[2].body.p = [-3.0, 0.0];
        sim2.agents[2].mind.react = Some(crate::mind::Reaction { does: "chase".into(), at: p2id, until: 100.0 });
        sim2.step(&[Command::Threaten]);
        assert!(sim2.agents[2].mind.react.is_none());

        let spec3 = Spec {
            start: "2026-06-15 15:00:00".into(),
            seed: 43,
            player: Some(Spawn { kind: "hedgehog".into(), at: [-5.0, 0.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
            ..Spec::default()
        };
        let mut sim3 = Sim::new(map, layer, spec3).expect("sim");
        let p3 = sim3.player.unwrap();
        sim3.agents[2].body.p = [-4.5, 0.0];
        sim3.step(&[Command::Threaten]);
        let (dmg, _) = resolve_defence_on_hit(&mut sim3, 2, p3);
        assert!(dmg < 0.5);
        assert!(sim3.agents[2].vitals.health < 1.0);
    }

    #[test]
    fn replay_determinism_with_new_kingdom_commands() {
        let (map, layer) = two_kingdom_world();
        let (mj, gj) = (serde_json::to_string(&map).unwrap(), serde_json::to_string(&layer).unwrap());
        let spec = Spec {
            start: "2026-06-15 23:30:00".into(),
            seed: 42,
            player: Some(Spawn { kind: "raccoon".into(), at: [-23.4, 0.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
            ..Spec::default()
        };
        let mut rec = crate::replay::log::Recorder::new(&mj, &gj, spec).unwrap();
        rec.step(&[Command::Greet]);
        let giver_id = rec.sim.kingdoms[0].ruler.unwrap();
        rec.step(&[Command::AcceptQuest(giver_id)]);
        rec.step(&[Command::Carry]);
        rec.step(&[Command::Stash(StashAt::Seat(0))]);
        rec.step(&[Command::JoinKingdom(0)]);
        for _ in 0..40 {
            rec.step(&[]);
        }
        let h = rec.sim.hash();
        let replayed = crate::replay::log::replay(&mj, &gj, &rec.text()).unwrap();
        assert_eq!(replayed.hash(), h);
    }

    #[test]
    fn naturalistic_names_for_people_pets_and_wild_animals() {
        init_defs();
        let h = human_descriptor("senior", 85, 1);
        assert!(!h.contains("85") && !h.contains("Senior"));
        let c = human_descriptor("child", 27, 1);
        assert!(!c.contains("27") && !c.contains("Child"));
        let dog = pet_name("dog", 83, 1);
        assert!(!dog.starts_with("dog-"));
        let cat = pet_name("cat", 83, 1);
        assert!(!cat.starts_with("cat-"));
        let names: std::collections::BTreeSet<String> = (0..100).map(|idx| wild_name("brown_rat", idx, 1)).collect();
        assert_eq!(names.len(), 100);
    }

    #[test]
    fn all_wildlife_species_resolve_in_sim_and_figures() {
        init_defs();
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let wildlife_txt = std::fs::read_to_string(root.join("defs/game/wildlife.toml")).expect("wildlife.toml");
        let wildlife: toml::Value = toml::from_str(&wildlife_txt).expect("parse wildlife.toml");
        let species = wildlife.get("species").and_then(|v| v.as_array()).expect("wildlife [[species]]");
        assert!(!species.is_empty());
        for s in species {
            let name = s.get("name").and_then(|v| v.as_str()).expect("species name");
            let traits = crate::mind::traits::Traits::of(name, 2.0, 1.0).unwrap_or_else(|e| panic!("wildlife species {name} missing in sim/species.toml: {e}"));
            let glb = root.join("assets/models/figures").join(format!("{}.glb", traits.kind));
            assert!(glb.is_file(), "resolved kind {} (from wildlife {name}) missing GLB at {}", traits.kind, glb.display());
        }
    }

    fn badger_beside_a_seat() -> (Sim, usize, usize) {
        let (map, mut layer) = two_kingdom_world();
        layer.dens.push(Den { species: "badger".into(), kind: "earth".into(), p: [-22.0, 2.5], z: 0.0, facing: [0.0, 1.0], entrance: [0.3, 0.3], sleeps: 1, nursery: false, latrine: None, holes: vec![], from: String::new() });
        let d = layer.dens.len() - 1;
        let spec = Spec {
            start: "2026-06-15 23:30:00".into(),
            seed: 9,
            player: Some(Spawn { kind: "eurasian_badger".into(), at: [-22.0, 3.2], age: 2.0, name: "you".into(), goal: None, gait: None }),
            ..Spec::default()
        };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        let p = sim.player.unwrap();
        sim.player_home_den = Some(d);
        sim.agents[p].body.p = [-23.0, 2.2];
        sim.agents[p].body.z = 0.0;
        sim.agents[p].cargo = 1;
        sim.agents[p].cargo_kcal = 250.0;
        sim.agents[p].cargo_kind = CargoKind::Food;
        (sim, p, d)
    }

    #[test]
    fn food_goes_into_the_den_only_from_inside_its_chamber_and_never_into_a_nearby_seat_by_accident() {
        let (mut sim, p, d) = badger_beside_a_seat();
        let seat = sim.kingdom_den(0).unwrap();
        let here = sim.agents[p].body.p;
        assert!(geom::dist(here, seat) <= def().stash_reach_m && geom::dist(here, sim.layer.dens[d].p) <= def().stash_reach_m, "badger {here:?} seat {seat:?}");
        let offered = crate::act::actions_with_gaze(&sim, p, None);
        assert!(!offered.iter().any(|(_, c, _, _)| matches!(c, Command::Stash(StashAt::Den(_)))), "no den stash from the lawn: {offered:?}");
        assert_ne!(stash_target(&sim, p), Some(StashAt::Den(d)));
        let seat_stash = sim.kingdoms[0].stash;
        sim.step(&[Command::Stash(StashAt::Den(d))]);
        assert_eq!(sim.den_stash[d], 0);
        assert_eq!(sim.agents[p].cargo, 1);
        assert_eq!(sim.kingdoms[0].stash, seat_stash);

        let db = sim.solids.den_burrow(d).unwrap().clone();
        sim.agents[p].body.p = db.chamber;
        sim.agents[p].body.z = db.floor_z;
        assert_eq!(sim.solids.burrow_den_at(db.chamber, db.floor_z), Some(d));
        let offered = crate::act::actions_with_gaze(&sim, p, None);
        assert!(offered.iter().any(|(_, c, label, _)| *c == Command::Stash(StashAt::Den(d)) && label.contains("badger earth")), "inside the chamber the den stash is offered: {offered:?}");
        let stashes: Vec<u32> = sim.kingdoms.iter().map(|k| k.stash).collect();
        sim.step(&[Command::Stash(StashAt::Den(d))]);
        assert_eq!(sim.den_stash[d], 1);
        assert_eq!(sim.agents[p].cargo, 0);
        assert_eq!(sim.kingdoms.iter().map(|k| k.stash).collect::<Vec<_>>(), stashes);
    }

    #[test]
    fn den_labels_name_the_species_and_stash_commands_round_trip() {
        init_defs();
        let den = |species: &str, kind: &str| Den { species: species.into(), kind: kind.into(), ..Den::default() };
        assert_eq!(crate::act::den_label(&den("badger", "earth")), "badger earth");
        assert_eq!(crate::act::den_label(&den("red_fox", "earth")), "fox earth");
        assert_eq!(crate::act::den_label(&den("badger", "sett")), "badger sett");
        for c in [Command::Stash(StashAt::Den(298)), Command::Stash(StashAt::Seat(2))] {
            assert_eq!(Command::parse(&c.text()).unwrap(), c);
        }
        assert!(Command::parse("stash").is_err());
    }

    #[test]
    fn raid_restash_exploit_blocked_and_penalizes_cred() {
        let (map, layer) = two_kingdom_world();
        let spec = Spec {
            start: "2026-06-15 15:00:00".into(),
            seed: 51,
            player: Some(Spawn { kind: "raccoon".into(), at: [-24.0, 0.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
            ..Spec::default()
        };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        let p = sim.player.unwrap();
        sim.kingdoms[0].stash = 3;
        sim.kingdoms[0].stash_kcal = 240.0;
        let cred_before = cred_of(&sim, 0);
        assert!(raid_stash(&mut sim, p, 0));
        assert_eq!(sim.agents[p].cargo, 1);
        assert_eq!(sim.agents[p].cargo_from, Some(0));
        assert!(cred_of(&sim, 0) < cred_before);
        let cred_after_raid = cred_of(&sim, 0);
        assert!(stash_food(&mut sim, p, StashAt::Seat(0)));
        assert_eq!(sim.agents[p].cargo, 0);
        assert_eq!(sim.agents[p].cargo_from, None);
        assert_eq!(cred_of(&sim, 0), cred_after_raid);
    }

    #[test]
    fn skirmish_advances_frontier_and_prevents_duplicate_shifts() {
        let (map, layer) = two_kingdom_world();
        let spec = Spec {
            start: "2026-06-15 15:00:00".into(),
            seed: 52,
            player: Some(Spawn { kind: "raccoon".into(), at: [-24.0, 0.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
            ..Spec::default()
        };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        let p = sim.player.unwrap();
        let body = sim.agents[p].body.clone();
        let pt1 = campaign::skirmish_point(&sim, 0, 1, &body).expect("first skirmish point");
        assert_eq!(controller_at(&sim, pt1), Some(1));
        assert!(apply_border_shift(&mut sim, 0, 1, pt1) >= 1);
        assert_eq!(sim.dens_captured, 1);
        assert_eq!(apply_border_shift(&mut sim, 0, 1, pt1), 0);
        assert_eq!(sim.dens_captured, 1);
        if let Some(pt2) = campaign::skirmish_point(&sim, 0, 1, &body) {
            assert_eq!(controller_at(&sim, pt2), Some(1));
            assert!(geom::dist(pt1, pt2) > 1.0);
        }
    }

    #[test]
    fn raid_interception_and_independent_defence_volunteer() {
        let (map, layer) = two_kingdom_world();
        let spec = Spec {
            start: "2026-06-15 15:00:00".into(),
            seed: 53,
            player: Some(Spawn { kind: "raccoon".into(), at: [24.0, 0.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
            ..Spec::default()
        };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        let p = sim.player.unwrap();
        set_diplomacy(&mut sim, 0, 1, Diplomacy::Tense);
        sim.kingdoms[1].stash = 2;
        sim.kingdoms[1].stash_kcal = 240.0;
        let cid = start_campaign(&mut sim, 0, CampaignKind::Raid, 1).expect("raid started");
        sim.agents[0].body.p = [24.5, 0.0];
        assert!(raid_stash(&mut sim, 0, 1));
        let def_id = sim.campaigns.iter().find(|c| c.kind == CampaignKind::Defence && c.attacker == 1).map(|c| c.id).expect("defence raised");
        sim.discover_kingdom(1);
        assert!(join_campaign(&mut sim, p, def_id));
        let cred_after_join = cred_of(&sim, 1);
        assert!(drop_food(&mut sim, 0, "knocked loose"));
        sim.next_campaign_tick = 0.0;
        step_campaigns(&mut sim);
        assert!(!sim.campaigns.iter().any(|c| c.id == cid));
        assert!(cred_of(&sim, 1) >= cred_after_join + def().cred_campaign_win);
    }

    #[test]
    fn drive_off_quest_rejects_kin_and_rank_follows_cred() {
        let (map, layer) = two_kingdom_world();
        let spec = Spec {
            start: "2026-06-15 15:00:00".into(),
            seed: 54,
            player: Some(Spawn { kind: "raccoon".into(), at: [-24.0, 0.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
            ..Spec::default()
        };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        let p = sim.player.unwrap();
        sim.active_quest = Some(Quest {
            kingdom: Some(0),
            giver_id: 0,
            giver_name: sim.agents[0].name.clone(),
            giver_species: sim.agents[0].body.t.kind.clone(),
            den_idx: None,
            kind: QuestKind::DriveOffTrespasser,
            target_kingdom: Some(1),
            target_agent: None,
            target_point: sim.kingdom_den(0),
            description: "Drive off a rival or prowling pet near West Ward".into(),
            progress: 0,
            goal: 1,
        });
        quest::on_trespasser_driven_off(&mut sim, p, 1, [-20.0, 0.0]);
        assert!(sim.active_quest.is_some());
        quest::on_trespasser_driven_off(&mut sim, p, 2, [-20.0, 0.0]);
        assert!(sim.active_quest.is_none());

        sim.discover_kingdom(0);
        assert!(join_kingdom(&mut sim, p, 0));
        assert_eq!(sim.agents[p].rank, Rank::Member);
        sim.agents[p].prestige = 500;
        check_succession(&mut sim, 0);
        assert_eq!(sim.agents[p].rank, Rank::Member);

        award_cred(&mut sim, 0, def().warden_cred);
        assert_eq!(sim.agents[p].rank, Rank::Warden);
        award_cred(&mut sim, 0, def().ruler_cred);
        assert_eq!(sim.agents[p].rank, Rank::Ruler);
    }

    #[test]
    fn diplomacy_deescalation_wording_and_pair_cooldown() {
        let (map, layer) = two_kingdom_world();
        let spec = Spec {
            start: "2026-06-15 15:00:00".into(),
            seed: 55,
            player: None,
            ..Spec::default()
        };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        set_diplomacy(&mut sim, 0, 1, Diplomacy::War);
        set_diplomacy(&mut sim, 0, 1, Diplomacy::Tense);
        assert!(sim.chronicle.iter().any(|e| e.kind == "diplomacy" && e.text.contains("fighting ebbs")));
        let key = diplomacy::pair(0, 1);
        assert!(sim.diplomacy_changed_at.contains_key(&key));
        sim.next_diplomacy = 0.0;
        let len_before = sim.chronicle.len();
        step_diplomacy(&mut sim);
        assert_eq!(sim.chronicle.len(), len_before);
    }

    #[test]
    fn peace_cancels_active_campaigns_and_tense_cancels_skirmish() {
        let (map, layer) = two_kingdom_world();
        let spec = Spec {
            start: "2026-06-15 15:00:00".into(),
            seed: 56,
            player: Some(Spawn { kind: "raccoon".into(), at: [-24.0, 0.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
            ..Spec::default()
        };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        let p = sim.player.unwrap();
        sim.discover_kingdom(0);
        sim.completed_kingdom_quests.insert(0);
        award_cred(&mut sim, 0, def().ruler_cred);
        assert!(join_kingdom(&mut sim, p, 0));
        set_diplomacy(&mut sim, 0, 1, Diplomacy::War);
        sim.pair_clashes.insert(diplomacy::pair(0, 1), 5);
        assert!(start_campaign(&mut sim, p, CampaignKind::Skirmish, 1).is_some());
        assert_eq!(sim.campaigns.len(), 2);

        assert!(set_diplomacy(&mut sim, 0, 1, Diplomacy::Tense));
        assert!(sim.campaigns.is_empty());
        assert!(!sim.pair_clashes.contains_key(&diplomacy::pair(0, 1)));

        sim.kingdoms[1].stash = 2;
        sim.kingdoms[1].stash_kcal = 220.0;
        assert!(start_campaign(&mut sim, p, CampaignKind::Raid, 1).is_some());
        let seat1 = sim.kingdom_den(1).unwrap();
        raise_defence(&mut sim, 1, 0, seat1);
        assert_eq!(sim.campaigns.len(), 2);

        assert!(set_diplomacy(&mut sim, 0, 1, Diplomacy::Peace));
        assert!(sim.campaigns.is_empty());
    }

    #[test]
    fn defence_tracks_returning_raider_and_eat_never_raids_larder() {
        let (map, layer) = two_kingdom_world();
        let spec = Spec {
            start: "2026-06-15 15:00:00".into(),
            seed: 57,
            player: Some(Spawn { kind: "raccoon".into(), at: [-24.0, 0.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
            ..Spec::default()
        };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        let p = sim.player.unwrap();
        sim.kingdoms[0].stash = 3;
        sim.kingdoms[0].stash_kcal = 220.0;
        let acts = crate::act::actions(&sim, p);
        assert!(!acts.iter().any(|(slot, _, why)| *slot == "use" && why.contains("raid")));
        sim.step(&[Command::Eat]);
        assert_eq!(sim.kingdoms[0].stash, 3);

        set_diplomacy(&mut sim, 0, 1, Diplomacy::Tense);
        sim.kingdoms[1].stash = 2;
        sim.kingdoms[1].stash_kcal = 220.0;
        assert!(start_campaign(&mut sim, 0, CampaignKind::Raid, 1).is_some());
        sim.agents[0].body.p = [24.5, 0.0];
        assert!(raid_stash(&mut sim, 0, 1));
        sim.agents[0].body.p = [2.0, 12.0];
        let def_idx = sim.campaigns.iter().find(|c| c.kind == CampaignKind::Defence).map(|c| c.leader as usize).expect("defence");
        assert_eq!(campaign_target_for(&sim, def_idx), Some([2.0, 12.0]));
    }

    #[test]
    fn in_world_kingdom_prompt_avoids_accidental_defection_and_tracks_trespasser() {
        let (map, layer) = two_kingdom_world();
        let spec = Spec {
            start: "2026-06-15 15:00:00".into(),
            seed: 58,
            player: Some(Spawn { kind: "raccoon".into(), at: [-24.0, 0.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
            ..Spec::default()
        };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        let p = sim.player.unwrap();
        sim.discover_kingdom(0);
        sim.completed_kingdom_quests.insert(0);
        award_cred(&mut sim, 0, def().join_cred);
        award_cred(&mut sim, 1, def().join_cred);
        assert!(join_kingdom(&mut sim, p, 0));

        sim.agents[p].body.p = [24.0, 0.0];
        let acts = crate::act::actions(&sim, p);
        assert!(!acts.iter().any(|(_, cmd, _)| matches!(cmd, Command::JoinKingdom(1))));

        sim.agents[p].body.p = [-24.0, 0.0];
        sim.active_quest = Some(Quest {
            kingdom: Some(0),
            giver_id: 0,
            giver_name: sim.agents[0].name.clone(),
            giver_species: sim.agents[0].body.t.kind.clone(),
            den_idx: None,
            kind: QuestKind::DriveOffTrespasser,
            target_kingdom: Some(1),
            target_agent: None,
            target_point: sim.kingdom_den(0),
            description: "Drive off a rival or prowling pet near West Ward".into(),
            progress: 0,
            goal: 1,
        });
        sim.agents[2].body.p = [-12.0, 4.0];
        sim.clock.tick = 20;
        quest::step_quest(&mut sim);
        assert_eq!(sim.active_quest.as_ref().and_then(|q| q.target_point), Some([-12.0, 4.0]));

        sim.agents[2].body.p = [-22.5, 0.0];
        let pid = sim.agents[p].id;
        sim.step(&[Command::Greet]);
        let after_first = trust_of(&sim.agents[2], pid);
        assert!(after_first > 0.0);
        sim.step(&[Command::Greet]);
        assert_eq!(trust_of(&sim.agents[2], pid), after_first);
    }

    #[test]
    fn early_raid_defence_double_campaign_guard_and_band_solidarity() {
        let (map, layer) = two_kingdom_world();
        let spec = Spec {
            start: "2026-06-15 15:00:00".into(),
            seed: 61,
            player: Some(Spawn { kind: "raccoon".into(), at: [10.0, 0.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
            ..Spec::default()
        };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        let p = sim.player.unwrap();
        set_diplomacy(&mut sim, 0, 1, Diplomacy::Tense);
        sim.kingdoms[1].stash = 2;
        sim.kingdoms[1].stash_kcal = 220.0;
        let leader0 = sim.kingdoms[0].ruler.unwrap() as usize;
        let raid_id = start_campaign(&mut sim, leader0, CampaignKind::Raid, 1).expect("raid");
        assert!(!sim.campaigns.iter().any(|c| c.kind == CampaignKind::Defence));

        sim.agents[leader0].body.p = [4.0, 0.0];
        sim.next_campaign_tick = 0.0;
        step_campaigns(&mut sim);
        let def_id = sim
            .campaigns
            .iter()
            .find(|c| c.kind == CampaignKind::Defence && c.attacker == 1)
            .map(|c| c.id)
            .expect("crossing into defender turf must raise defence early");

        sim.discover_kingdom(1);
        assert!(join_campaign(&mut sim, p, def_id));
        assert!(!can_join_campaign(&sim, p, raid_id));
        sim.agents[2].body.p = [12.0, 0.0];
        assert!(pack_allies(&sim, p) >= 1);
    }

    #[test]
    fn independent_turf_defence_prioritized_prompts_and_home_defence_join() {
        let (map, layer) = two_kingdom_world();
        let spec = Spec {
            start: "2026-06-15 15:00:00".into(),
            seed: 62,
            player: Some(Spawn { kind: "raccoon".into(), at: [-15.0, 0.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
            ..Spec::default()
        };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        let p = sim.player.unwrap();
        sim.agents[2].body.p = [-14.0, 0.0];
        retreat_from(&mut sim, 2, p);
        assert!(cred_of(&sim, 0) >= 2);

        sim.discover_kingdom(0);
        sim.completed_kingdom_quests.insert(0);
        award_cred(&mut sim, 0, def().join_cred);
        assert!(join_kingdom(&mut sim, p, 0));
        sim.agents[0].body.p = [-14.5, 0.0];
        sim.agents[2].body.p = [-13.5, 0.0];
        sim.agents[2].mind.react = Some(crate::mind::Reaction { does: "chase".into(), at: sim.agents[p].id, until: 100.0 });
        let acts = crate::act::actions(&sim, p);
        assert!(acts.iter().any(|(slot, _, why)| *slot == "swipe" && why.contains(&sim.agents[2].name)));

        let def_id = raise_defence(&mut sim, 0, 1, [-5.0, 0.0]).expect("defence");
        sim.agents[p].body.p = [-50.0, 0.0];
        let acts2 = crate::act::actions(&sim, p);
        assert!(acts2.iter().any(|(slot, cmd, _)| *slot == "kingdom" && *cmd == Command::JoinCampaign(def_id)));
    }

    #[test]
    fn quest_avoids_missing_trespasser_and_scout_reports_intel() {
        let (map, layer) = two_kingdom_world();
        let spec = Spec {
            start: "2026-06-15 15:00:00".into(),
            seed: 63,
            player: Some(Spawn { kind: "raccoon".into(), at: [-24.0, 0.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
            ..Spec::default()
        };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        let p = sim.player.unwrap();
        sim.agents[2].body.p = [250.0, 250.0];
        sim.agents[3].body.p = [250.0, 250.0];
        for done in 0..4 {
            sim.quests_completed = done;
            let q = offered_for(&sim, 0).expect("quest");
            assert_ne!(q.kind, QuestKind::DriveOffTrespasser);
        }
        sim.kingdoms[1].stash = 4;
        sim.active_quest = Some(Quest {
            kingdom: Some(0),
            giver_id: 0,
            giver_name: sim.agents[0].name.clone(),
            giver_species: sim.agents[0].body.t.kind.clone(),
            den_idx: None,
            kind: QuestKind::ScoutBorder,
            target_kingdom: Some(1),
            target_agent: None,
            target_point: sim.kingdom_den(1),
            description: "Scout East Ward's den for West Ward".into(),
            progress: 0,
            goal: 1,
        });
        sim.agents[p].body.p = sim.kingdom_den(1).unwrap();
        quest::step_quest(&mut sim);
        assert!(sim.active_quest.is_none());
        assert!(sim.chronicle.iter().any(|e| e.kind == "quest" && e.text.contains("stash 4")));
    }

    #[test]
    fn vacant_den_starts_unowned_claim_fortify_join_and_leave_preserve_home() {
        let (map, mut layer) = two_kingdom_world();
        layer.dens.push(Den {
            species: "raccoon".into(),
            kind: "hollow".into(),
            p: [-14.0, -14.0],
            z: 0.0,
            facing: [1.0, 0.0],
            entrance: [0.2, 0.2],
            sleeps: 1,
            nursery: false,
            latrine: None,
            holes: vec![],
            from: String::new(),
        });
        let spec = Spec {
            start: "2026-06-15 15:00:00".into(),
            seed: 71,
            player: Some(Spawn { kind: "raccoon".into(), at: [-14.0, -14.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
            ..Spec::default()
        };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        let p = sim.player.unwrap();
        assert_eq!(den_owner(&sim, 4), None);
        assert!(is_vacant_den(&sim, 4));
        assert_eq!(nearest_vacant_den(&sim, [-14.0, -14.0], "raccoon", 4.5).map(|x| x.0), Some(4));

        let con0 = sim.agents[p].skills.get(crate::skills::Skill::Construction);
        sim.step(&[Command::ClaimDen]);
        assert_eq!(sim.player_home_den, Some(4));
        assert_eq!(sim.agents[p].den, Some(4));
        assert!(!is_vacant_den(&sim, 4));
        assert_eq!(den_owner(&sim, 4), None);
        assert!(sim.agents[p].skills.get(crate::skills::Skill::Construction) > con0);

        sim.step(&[Command::Build]);
        for _ in 0..(3.2 / sim.clock.dt) as usize {
            sim.step(&[]);
        }
        assert_eq!(sim.den_build[4].tier(), 1);
        assert!(den_fortify_bonus(&sim, p) > 1.0);

        let rev_before = sim.territory_rev;
        sim.discover_kingdom(0);
        sim.completed_kingdom_quests.insert(0);
        award_cred(&mut sim, 0, def().join_cred);
        let hay_before = sim.drops.iter().filter(|d| d.item == "hay").count();
        sim.step(&[Command::JoinKingdom(0)]);
        assert_eq!(den_owner(&sim, 4), Some(0));
        let hay = |sim: &Sim| sim.drops.iter().filter(|d| d.item == "hay" && d.kind == crate::world::CargoKind::Bedding).count();
        let until = sim.now() + def().gift.bring_s + 1.0;
        while hay(&sim) == hay_before && sim.now() < until {
            sim.step(&[]);
        }
        assert_eq!(hay(&sim), hay_before + 1, "joining a kingdom is paid in a bundle of hay");
        let dr = sim.drops.iter().rev().find(|d| d.item == "hay").unwrap();
        assert!(geom::dist(dr.p, sim.agents[p].body.p) <= def().gift.near_m + 1.0, "the hay lands where the badger can see it");
        assert!(sim.territory_rev > rev_before);

        let rev_mid = sim.territory_rev;
        sim.step(&[Command::LeaveKingdom]);
        assert_eq!(sim.agents[p].kingdom, None);
        assert_eq!(sim.agents[p].den, Some(4));
        assert_eq!(sim.player_home_den, Some(4));
        assert_eq!(den_owner(&sim, 4), None);
        assert!(sim.territory_rev > rev_mid);
    }

    #[test]
    fn all_seven_skills_train_and_produce_measurable_effects() {
        use crate::skills::Skill;
        let (map, mut layer) = two_kingdom_world();
        layer.dens.push(Den {
            species: "raccoon".into(),
            kind: "hollow".into(),
            p: [-14.0, -14.0],
            z: 0.0,
            facing: [1.0, 0.0],
            entrance: [0.2, 0.2],
            sleeps: 1,
            nursery: false,
            latrine: None,
            holes: vec![],
            from: String::new(),
        });
        let spec = Spec {
            start: "2026-06-15 15:00:00".into(),
            seed: 72,
            player: Some(Spawn { kind: "raccoon".into(), at: [-23.2, 0.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
            ..Spec::default()
        };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        let p = sim.player.unwrap();
        sim.set_player_identity(Some("Misty"), Some("male"));
        assert_eq!(sim.agents[p].name, "Misty");
        assert_eq!(sim.agents[p].gender, "male");

        let before = sim.agents[p].skills.clone();
        sim.step(&[Command::Eat]);
        assert!(sim.agents[p].skills.get(Skill::Foraging) > before.get(Skill::Foraging));

        sim.step(&[Command::Carry]);
        assert!(sim.agents[p].skills.get(Skill::Strength) > before.get(Skill::Strength));

        sim.agents[p].skills.set(Skill::Strength, 75.0);
        assert!(crate::act::max_cargo(&sim.agents[p]) >= 2);

        for _ in 0..30 {
            sim.step(&[Command::Steer { dir: [1.0, 0.0], gait: crate::body::Gait::Run }]);
        }
        assert!(sim.agents[p].skills.get(Skill::Athletics) > before.get(Skill::Athletics));

        for _ in 0..30 {
            sim.step(&[Command::Steer { dir: [0.0, 1.0], gait: crate::body::Gait::Sneak }]);
        }
        assert!(sim.agents[p].skills.get(Skill::Stealth) > before.get(Skill::Stealth));

        sim.agents[p].body.p = [-14.0, -14.0];
        sim.step(&[Command::ClaimDen]);
        assert!(sim.agents[p].skills.get(Skill::Construction) > before.get(Skill::Construction));

        sim.controls.dir = [0.0, 0.0];
        sim.agents[p].body.p = [4.65, 0.0];
        sim.agents[p].body.yaw = 0.0;
        sim.agents[3].body.p = [5.0, 0.0];
        sim.agents[3].vitals.health = 1.0;
        let hp_low_before = sim.agents[3].vitals.health;
        sim.agents[p].skills.set(Skill::Combat, 10.0);
        sim.agents[p].next_contact = 0.0;
        sim.step(&[Command::Swipe]);
        let dmg_low = hp_low_before - sim.agents[3].vitals.health;
        assert!(sim.agents[p].skills.get(Skill::Combat) > 10.0);

        sim.agents[p].body.p = [4.65, 0.0];
        sim.agents[p].body.yaw = 0.0;
        sim.agents[3].body.p = [5.0, 0.0];
        sim.agents[3].vitals.health = 1.0;
        sim.agents[p].skills.set(Skill::Combat, 75.0);
        sim.agents[p].next_contact = 0.0;
        sim.step(&[Command::Swipe]);
        let dmg_high = 1.0 - sim.agents[3].vitals.health;
        assert!(dmg_high > dmg_low);

        sim.agents[p].skills.set(Skill::Foraging, 49.9);
        let ms = sim.train_skill(p, Skill::Foraging, 5.0);
        assert_eq!(ms, Some(50));
        assert!(!sim.chronicle.iter().any(|e| e.kind == "skill"));
    }

    #[test]
    fn domestic_quest_fortify_and_adventuring_quests_work_across_playstyles() {
        let (map, mut layer) = two_kingdom_world();
        layer.dens.push(Den {
            species: "raccoon".into(),
            kind: "hollow".into(),
            p: [-14.0, -14.0],
            z: 0.0,
            facing: [1.0, 0.0],
            entrance: [0.2, 0.2],
            sleeps: 1,
            nursery: false,
            latrine: None,
            holes: vec![],
            from: String::new(),
        });
        let spec = Spec {
            start: "2026-06-15 15:00:00".into(),
            seed: 73,
            player: Some(Spawn { kind: "raccoon".into(), at: [-24.5, 0.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
            ..Spec::default()
        };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        let p = sim.player.unwrap();
        set_diplomacy(&mut sim, 0, 1, Diplomacy::Peace);
        let offered = offered_quests_for(&sim, 0);
        assert!(offered.iter().any(|q| q.kind == QuestKind::StockStash));
        assert!(offered.iter().any(|q| q.kind == QuestKind::FortifyDen));
        assert!(offered.iter().any(|q| q.kind == QuestKind::SurveyVacantDen));
        assert!(offered.iter().any(|q| q.kind == QuestKind::DeliverMessage));
        assert!(offered.iter().any(|q| q.kind == QuestKind::ForageFood));

        sim.active_quest = offered.iter().find(|q| q.kind == QuestKind::FortifyDen).cloned();
        let cap_before = max_stash(&sim, 0);
        sim.step(&[Command::Build]);
        assert!(sim.active_quest.is_none());
        assert_eq!(sim.kingdoms[0].fortified, 1);
        assert!(max_stash(&sim, 0) > cap_before);
        assert!(cred_of(&sim, 0) >= def().join_cred);

        sim.active_quest = offered.iter().find(|q| q.kind == QuestKind::SurveyVacantDen).cloned();
        sim.agents[p].body.p = [-14.0, -14.0];
        quest::step_quest(&mut sim);
        assert!(sim.active_quest.is_none());

        let fc = offered.iter().find(|q| q.kind == QuestKind::ForageFood).cloned().expect("forage food");
        let fc_pt = fc.target_point.expect("forage point");
        sim.active_quest = Some(fc);
        sim.agents[p].body.p = [fc_pt[0] + 0.3, fc_pt[1]];
        sim.agents[p].next_eat = 0.0;
        sim.step(&[Command::Eat]);
        assert!(sim.active_quest.is_none());

        sim.active_quest = offered.iter().find(|q| q.kind == QuestKind::DeliverMessage).cloned();
        sim.agents[p].body.p = sim.kingdom_den(1).unwrap();
        quest::step_quest(&mut sim);
        assert!(sim.active_quest.is_none());
        assert!(cred_of(&sim, 1) >= 2);
    }

    #[test]
    fn bannerlord_band_groups_formations_stances_and_replay_determinism() {
        let (map, mut layer) = two_kingdom_world();
        layer.animals.push(Animal { species: "grey_squirrel".into(), sex: "female".into(), core: 1, dens: vec![1, 0], kingdom: Some(0) });
        let (mj, gj) = (serde_json::to_string(&map).unwrap(), serde_json::to_string(&layer).unwrap());
        let spec = Spec {
            start: "2026-06-15 15:00:00".into(),
            seed: 77,
            player: Some(Spawn { kind: "raccoon".into(), at: [-24.0, 0.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
            ..Spec::default()
        };
        let mut rec = crate::replay::log::Recorder::new(&mj, &gj, spec).unwrap();
        let p = rec.sim.player.unwrap();
        rec.sim.discover_kingdom(0);
        rec.sim.completed_kingdom_quests.insert(0);
        award_cred(&mut rec.sim, 0, def().warden_cred);
        assert!(join_kingdom(&mut rec.sim, p, 0));
        set_diplomacy(&mut rec.sim, 0, 1, Diplomacy::War);
        let heavy_idx = (0..rec.sim.agents.len()).find(|&j| j != p && rec.sim.agents[j].kingdom == Some(0) && band_group_of(&rec.sim, j) == PartyGroup::Heavy).expect("heavy ally");
        let agile_idx = (0..rec.sim.agents.len()).find(|&j| j != p && rec.sim.agents[j].kingdom == Some(0) && band_group_of(&rec.sim, j) == PartyGroup::Agile).expect("agile ally");
        for j in [heavy_idx, agile_idx] {
            rec.sim.agents[j].sheltered = false;
            rec.sim.agents[j].body.p = [-22.0, 1.0];
        }
        let cid = start_campaign(&mut rec.sim, p, CampaignKind::Skirmish, 1).expect("skirmish");
        if let Some(c) = rec.sim.campaigns.iter_mut().find(|c| c.id == cid) {
            for j in [heavy_idx, agile_idx] {
                let id = rec.sim.agents[j].id;
                if !c.members.contains(&id) {
                    c.members.push(id);
                }
            }
        }
        let anchor = [-5.0, 8.0];
        rec.step(&[
            Command::PartyMove { group: PartyGroup::Heavy, order: MoveOrder::MoveTo(anchor) },
            Command::PartyFormation { group: PartyGroup::Heavy, formation: Formation::Line },
            Command::PartyMove { group: PartyGroup::Agile, order: MoveOrder::Flank },
            Command::PartyStance { group: PartyGroup::Agile, stance: Stance::Stealth },
        ]);
        let camp = active_for_agent(&rec.sim, rec.sim.agents[p].id).expect("active");
        assert_eq!(camp.heavy_order.move_order, MoveOrder::MoveTo(anchor));
        assert_eq!(camp.heavy_order.formation, Formation::Line);
        assert_eq!(camp.heavy_order.stance, Stance::Engage);
        assert_eq!(camp.agile_order.move_order, MoveOrder::Flank);
        assert_eq!(camp.agile_order.stance, Stance::Stealth);
        assert_eq!(campaign_gait_for(&rec.sim, agile_idx), crate::body::Gait::Sneak);
        let heavy_tgt = campaign_target_for(&rec.sim, heavy_idx).expect("heavy target");
        let agile_tgt = campaign_target_for(&rec.sim, agile_idx).expect("agile target");
        assert!(geom::dist(heavy_tgt, anchor) <= 3.0);
        assert!(geom::dist(agile_tgt, heavy_tgt) > 4.0);

        let line0 = formation_slot([0.0, 0.0], [1.0, 0.0], Formation::Line, 0, 3);
        let line2 = formation_slot([0.0, 0.0], [1.0, 0.0], Formation::Line, 2, 3);
        assert!((line0[1] + line2[1]).abs() < 1e-6 && (line2[1] - line0[1]).abs() > 3.0);
        let wedge0 = formation_slot([0.0, 0.0], [1.0, 0.0], Formation::Wedge, 0, 3);
        let wedge1 = formation_slot([0.0, 0.0], [1.0, 0.0], Formation::Wedge, 1, 3);
        assert!(wedge0[0] > wedge1[0]);
        let circ0 = formation_slot([0.0, 0.0], [1.0, 0.0], Formation::Circle, 0, 4);
        assert!(geom::dist(circ0, [0.0, 0.0]) >= 2.0);

        let parsed = Command::parse(&Command::PartyMove { group: PartyGroup::Heavy, order: MoveOrder::MoveTo(anchor) }.text()).unwrap();
        assert_eq!(parsed, Command::PartyMove { group: PartyGroup::Heavy, order: MoveOrder::MoveTo(anchor) });
        let parsed_f = Command::parse(&Command::PartyFormation { group: PartyGroup::All, formation: Formation::Wedge }.text()).unwrap();
        assert_eq!(parsed_f, Command::PartyFormation { group: PartyGroup::All, formation: Formation::Wedge });
        let parsed_s = Command::parse(&Command::PartyStance { group: PartyGroup::Agile, stance: Stance::Stealth }.text()).unwrap();
        assert_eq!(parsed_s, Command::PartyStance { group: PartyGroup::Agile, stance: Stance::Stealth });

        let mut rec2 = crate::replay::log::Recorder::new(&mj, &gj, Spec {
            start: "2026-06-15 15:00:00".into(),
            seed: 78,
            player: Some(Spawn { kind: "raccoon".into(), at: [-24.0, 0.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
            preset: Some("warden_skirmish".into()),
            ..Spec::default()
        }).unwrap();
        rec2.step(&[
            Command::PartyMove { group: PartyGroup::All, order: MoveOrder::Advance },
            Command::PartyFormation { group: PartyGroup::All, formation: Formation::Wedge },
            Command::PartyStance { group: PartyGroup::Agile, stance: Stance::Stealth },
        ]);
        for _ in 0..30 {
            rec2.step(&[]);
        }
        let h = rec2.sim.hash();
        let replayed = crate::replay::log::replay(&mj, &gj, &rec2.text()).unwrap();
        assert_eq!(replayed.hash(), h);
    }

    #[test]
    fn all_six_start_presets_stage_cleanly() {
        let (map, mut layer) = two_kingdom_world();
        layer.dens.push(Den {
            species: "raccoon".into(),
            kind: "hollow".into(),
            p: [-14.0, -14.0],
            z: 0.0,
            facing: [1.0, 0.0],
            entrance: [0.2, 0.2],
            sleeps: 1,
            nursery: false,
            latrine: None,
            holes: vec![],
            from: String::new(),
        });
        for preset in crate::preset::StartPreset::ALL {
            assert_eq!(crate::preset::StartPreset::parse(preset.name()), Some(preset));
            let spec = Spec {
                start: "2026-06-15 15:00:00".into(),
                seed: 81,
                player: Some(Spawn { kind: "raccoon".into(), at: [0.0, 0.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
                preset: Some(preset.name().into()),
                ..Spec::default()
            };
            let sim = Sim::new(map.clone(), layer.clone(), spec).expect(preset.name());
            let p = sim.player.unwrap();
            match preset {
                crate::preset::StartPreset::Start => {
                    assert_eq!(sim.agents[p].rank, Rank::Independent);
                    assert_eq!(sim.agents[p].kingdom, None);
                }
                crate::preset::StartPreset::Homestead => {
                    assert_eq!(sim.agents[p].rank, Rank::Independent);
                    assert_eq!(sim.player_home_den, Some(4));
                }
                crate::preset::StartPreset::Questing => {
                    assert!(sim.active_quest.is_some());
                }
                crate::preset::StartPreset::WardenRaid => {
                    assert_eq!(sim.agents[p].rank, Rank::Warden);
                    assert!(active_for_agent(&sim, sim.agents[p].id).is_some_and(|c| c.kind == CampaignKind::Raid));
                }
                crate::preset::StartPreset::WardenSkirmish => {
                    assert_eq!(sim.agents[p].rank, Rank::Warden);
                    assert!(active_for_agent(&sim, sim.agents[p].id).is_some_and(|c| c.kind == CampaignKind::Skirmish));
                }
                crate::preset::StartPreset::Ruler => {
                    assert_eq!(sim.agents[p].rank, Rank::Ruler);
                    assert!(sim.agents[p].kingdom.is_some());
                }
            }
        }
    }

    fn hedgehog_and_sparrow_world() -> Sim {
        let (map, mut layer) = two_kingdom_world();
        layer.dens.push(Den { species: "hedgehog".into(), kind: "nest".into(), p: [-10.0, -10.0], z: 0.0, facing: [1.0, 0.0], entrance: [0.15, 0.12], sleeps: 1, nursery: false, latrine: None, holes: vec![], from: String::new() });
        layer.dens.push(Den { species: "house_sparrow".into(), kind: "roof".into(), p: [10.0, -10.0], z: 5.0, facing: [1.0, 0.0], entrance: [0.06, 0.06], sleeps: 1, nursery: false, latrine: None, holes: vec![], from: String::new() });
        layer.animals.push(Animal { species: "hedgehog".into(), sex: "female".into(), core: 4, dens: vec![4], kingdom: None });
        layer.animals.push(Animal { species: "house_sparrow".into(), sex: "male".into(), core: 5, dens: vec![5], kingdom: None });
        let spec = Spec {
            start: "2026-06-15 21:30:00".into(),
            seed: 91,
            player: Some(Spawn { kind: "eurasian_badger".into(), at: [-12.0, -10.0], age: 3.0, name: "you".into(), goal: None, gait: None }),
            ..Spec::default()
        };
        Sim::new(map, layer, spec).expect("sim")
    }

    #[test]
    fn only_ground_denning_animals_ask_for_an_entrance_dig_and_the_hedgehog_pays_in_leaf_litter() {
        let mut sim = hedgehog_and_sparrow_world();
        let p = sim.player.unwrap();
        let hog = sim.agents.iter().position(|a| a.body.t.kind == "european_hedgehog" && a.den == Some(4)).expect("hedgehog");
        let sparrow = sim.agents.iter().position(|a| a.body.t.kind == "house_sparrow" && a.den == Some(5)).expect("sparrow");
        for i in [hog, sparrow] {
            sim.agents[i].present = true;
            sim.agents[i].sheltered = false;
        }
        assert!(offered_for_agent(&sim, sparrow).is_some(), "the sparrow does offer other favours");
        for seed in 0..50 {
            sim.agents[sparrow].seed = seed;
            assert!(offered_for_agent(&sim, sparrow).is_none_or(|q| q.kind != QuestKind::RepairDen), "a roof-nesting sparrow never asks for an entrance dig");
        }
        let seed = (0..50).find(|&s| {
            sim.agents[hog].seed = s;
            offered_for_agent(&sim, hog).is_some_and(|q| q.kind == QuestKind::RepairDen)
        });
        assert!(seed.is_some(), "a hedgehog with a ground nest asks for an entrance dig");
        let mouth = sim.layer.dens[4].p;
        for (i, a) in sim.agents.iter_mut().enumerate() {
            a.present = i == p || i == hog;
        }
        sim.agents[hog].body.p = [mouth[0] + 0.3, mouth[1] + 1.6];
        sim.agents[p].body.p = [mouth[0] + 0.95, mouth[1]];
        sim.agents[p].body.yaw = std::f64::consts::PI;
        let hid = sim.agents[hog].id;
        sim.mark_quest_offered(hid);
        assert!(quest::accept_quest(&mut sim, p, hid));
        assert_eq!(sim.den_build[4].spill, def().repair.steps);
        assert!(sim.agents[hog].mind.react.as_ref().is_some_and(|r| r.does == "wait"), "the giver waits by its entrance");
        let drops0 = sim.drops.len();
        sim.agents[p].body.p = [mouth[0] + 0.95, mouth[1]];
        sim.step(&[Command::Build]);
        assert!(sim.agents[p].work.is_some(), "digging out the spill is timed work");
        for _ in 0..(3.1 / sim.clock.dt) as usize {
            sim.step(&[]);
        }
        assert!(sim.active_quest.is_some(), "one dig is not enough to clear the spill");
        assert_eq!(sim.drops.len(), drops0);
        for _ in 0..(3.1 / sim.clock.dt) as usize {
            sim.step(&[]);
            if sim.active_quest.is_none() {
                break;
            }
        }
        assert!(sim.active_quest.is_none(), "two digs clear the spill and complete the quest");
        assert!(sim.den_build[4].entrance_repaired);
        let gifts: Vec<&Dropped> = sim.drops.iter().filter(|d| d.item == "leaf_litter").collect();
        assert_eq!(gifts.len(), 1, "the hedgehog pays in one bundle of leaf litter");
        let gift = gifts[0].clone();
        assert!(geom::dist(gift.p, sim.agents[hog].body.p) <= def().gift.hand_m + sim.agents[hog].body.t.radius + 0.5, "the bundle lands at the hedgehog's feet");
        assert!(sim.interaction_events.iter().any(|e| e.kind == InteractionKind::Gift && e.subtitle.contains("leaf litter")));
        assert!(sim.agents[hog].mind.react.as_ref().is_some_and(|r| r.does == "settle"));
        sim.agents[p].body.p = geom::add(gift.p, [0.5, 0.0]);
        sim.agents[p].body.yaw = std::f64::consts::PI;
        sim.step(&[Command::Carry]);
        assert_eq!(sim.agents[p].cargo, 1);
        assert_eq!(sim.agents[p].cargo_kind, CargoKind::Bedding);
        assert_eq!(sim.agents[p].cargo_material, "leaf_litter");
        assert!(!sim.drops.iter().any(|d| d.item == "leaf_litter"), "the bundle is now in the badger's jaws");
    }

    #[test]
    fn hidden_kingdoms_organic_upgrade_discovery_and_personal_favors() {
        let (map, layer) = two_kingdom_world();
        let spec = Spec {
            start: "2026-06-15 23:45:00".into(),
            seed: 131,
            player: Some(Spawn {
                kind: "raccoon".into(),
                at: [-24.0, 0.0],
                age: 2.0,
                name: "you".into(),
                goal: None,
                gait: None,
            }),
            ..Spec::default()
        };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        let p = sim.player.unwrap();
        assert!(sim.discovered_dens.is_empty(), "new game must start with no discovered dens");
        assert!(sim.discovered_kingdoms.is_empty(), "new game must start with no discovered kingdoms");

        sim.agents[1].rank = Rank::Member;
        sim.agents[1].prestige = 0;
        sim.agents[1].sheltered = false;
        sim.agents[1].present = true;
        sim.agents[1].body.p = [-22.6, 0.0];
        sim.agents[0].sheltered = true;

        let pid = sim.agents[p].id;
        sim.agents[1].mind.react = Some(crate::mind::Reaction { does: "warn".into(), at: pid, until: sim.now() + 20.0 });
        let imp_before = impression(&sim, 1, p);
        assert!(!imp_before.contains("West Ward") && !imp_before.contains("East Ward"));
        sim.agents[1].mind.react = None;
        assert!(scent_impression(&sim, p).is_none_or(|s| !s.contains("West Ward") && !s.contains("East Ward")));

        sim.discover_den(0);
        assert!(sim.is_den_discovered(0));
        assert!(sim.discovered_kingdoms.is_empty(), "visiting a den must not auto-reveal a kingdom");

        assert!(!sim.has_offered_quest(sim.agents[1].id));
        sim.step(&[Command::Greet]);
        assert!(sim.has_offered_quest(sim.agents[1].id));
        assert!(!sim.is_kingdom_discovered(0), "greeting an ordinary neighbour must not reveal their kingdom");
        assert!(trust_of(&sim.agents[1], pid) > 0.0);

        let ruler_idx = sim.kingdoms[0].ruler.unwrap() as usize;
        sim.agents[ruler_idx].sheltered = false;
        sim.agents[ruler_idx].present = true;
        sim.agents[ruler_idx].body.p = [-22.8, 0.0];
        sim.agents[1].body.p = [24.0, 0.0];
        sim.step(&[Command::Greet]);
        assert!(!sim.is_kingdom_discovered(0), "a single greet with a ruler must not bypass trust");
        assert!(!can_join(&sim, p, 0), "outsider must not be able to join before discovery and trust");
        sim.agents[p].cargo = 2;
        sim.agents[p].cargo_kcal = 250.0;
        sim.step(&[Command::Stash(StashAt::Seat(0))]);
        assert_eq!(cred_of(&sim, 0), 0, "blind stash at undiscovered seat must not grant cred");
        assert!(offered_for_agent(&sim, ruler_idx).is_none(), "undiscovered kingdom warden must not leak kingdom quests");
        sim.agents[ruler_idx].mind.greet_until = 0.0;
        sim.step(&[Command::Greet]);
        sim.agents[ruler_idx].mind.greet_until = 0.0;
        sim.step(&[Command::Greet]);
        assert!(sim.is_kingdom_discovered(0), "earned trust with a ruler must reveal their kingdom");
        if let Some(q) = offered_for_agent(&sim, ruler_idx) {
            let note = q.observer_note(&sim.layer);
            assert!(!note.starts_with(&format!("{}:", q.giver_name)), "kingdom quest subtitle must be observer prose: {note}");
        }
        assert!(sim.interaction_events.iter().any(|e| e.kind == crate::world::InteractionKind::KingdomDiscovered && e.kingdom == Some(0)));
        sim.agents[ruler_idx].mind.react = Some(crate::mind::Reaction { does: "warn".into(), at: pid, until: sim.now() + 20.0 });
        assert!(impression(&sim, ruler_idx, p).contains("West Ward"));
        sim.agents[ruler_idx].mind.react = None;

        let nid = sim.agents[1].id;
        sim.agents[1].body.p = [-22.4, 0.0];
        sim.agents[1].den = Some(1);
        sim.agents[0].sheltered = true;

        let seat_pos = sim.den_spot(1).unwrap();
        sim.agents[p].body.p = [seat_pos[0] - 1.2, seat_pos[1]];
        sim.agents[1].body.p = [seat_pos[0] + 1.2, seat_pos[1]];

        sim.agents[1].seed = 0;
        assert_eq!(offered_for_agent(&sim, 1).unwrap().kind, QuestKind::BringFood);
        assert!(sim.has_offered_quest(nid));
        assert!(crate::act::actions(&sim, p).iter().any(|(_, c, _)| matches!(c, Command::AcceptQuest(_))));
        let t0 = trust_of(&sim.agents[1], pid);
        sim.step(&[Command::AcceptQuest(nid)]);
        assert!(sim.active_quest.as_ref().is_some_and(|q| q.kind == QuestKind::BringFood));
        sim.agents[p].cargo = 1;
        sim.agents[p].cargo_kind = crate::world::CargoKind::Food;
        sim.agents[p].cargo_kcal = 120.0;
        sim.step(&[Command::Drop]);
        assert!(sim.active_quest.is_none());
        assert_eq!(sim.quests_completed, 1);
        assert!(trust_of(&sim.agents[1], pid) > t0);

        sim.agents[1].seed = 0;
        assert_eq!(offered_for_agent(&sim, 1).unwrap().kind, QuestKind::Lookout);
        sim.agents[1].mind.greet_until = 0.0;
        sim.step(&[Command::Greet]);
        let t1 = trust_of(&sim.agents[1], pid);
        sim.step(&[Command::AcceptQuest(nid)]);
        let lookout_p = sim.active_quest.as_ref().and_then(|q| q.target_point).unwrap();
        sim.agents[p].body.p = lookout_p;
        for _ in 0..125 {
            sim.step(&[]);
        }
        assert!(sim.active_quest.is_none());
        assert_eq!(sim.quests_completed, 2);
        assert!(trust_of(&sim.agents[1], pid) > t1);

        sim.agents[1].seed = 0;
        assert_ne!(offered_for_agent(&sim, 1).unwrap().kind, QuestKind::RepairDen, "a tree hollow is not an earth entrance to dig out");
        sim.agents[1].den = Some(3);
        assert_eq!(offered_for_agent(&sim, 1).unwrap().kind, QuestKind::RepairDen);
        let mouth = sim.layer.dens[3].p;
        sim.agents[p].body.p = [mouth[0] - 0.9, mouth[1]];
        sim.agents[p].body.yaw = 0.0;
        sim.agents[1].body.p = [mouth[0] - 1.6, mouth[1] + 1.4];
        sim.agents[1].mind.greet_until = 0.0;
        sim.step(&[Command::Greet]);
        sim.agents[1].mind.memory.insert(pid, 0.3);
        let t2 = trust_of(&sim.agents[1], pid);
        sim.step(&[Command::AcceptQuest(nid)]);
        assert_eq!(sim.den_build[3].spill, def().repair.steps);
        assert!(sim.agents[1].mind.react.as_ref().is_some_and(|r| r.does == "wait"));
        sim.agents[p].cargo = 1;
        sim.agents[p].cargo_kind = crate::world::CargoKind::Bedding;
        sim.agents[p].cargo_material = "leaf_litter".into();
        assert_eq!(build_target(&sim, p), Some(BuildTarget::Den(3, Work::Repair)));
        sim.agents[p].cargo = 0;
        sim.step(&[Command::Build]);
        for _ in 0..(3.1 / sim.clock.dt) as usize {
            sim.step(&[]);
        }
        assert_eq!(sim.den_build[3].spill, 1, "the first dig halves the spill");
        assert!(sim.active_quest.is_some());
        let beside = geom::dist(sim.agents[1].body.p, mouth);
        assert!(beside <= 1.4, "the giver waits beside its own entrance while the badger digs: {beside:.2} m");
        for _ in 0..(3.1 / sim.clock.dt) as usize {
            sim.step(&[]);
        }
        assert_eq!(sim.den_build[3].spill, 0);
        assert!(sim.den_build[3].entrance_repaired);
        assert!(sim.agents[1].mind.react.as_ref().is_some_and(|r| r.does == "settle"));
        assert!(sim.active_quest.is_none());
        assert_eq!(sim.quests_completed, 3);
        assert!(trust_of(&sim.agents[1], pid) > t2);
        assert_eq!(sim.agents[p].kingdom, None, "quests must work without kingdom membership");

        sim.agents[1].seed = 2;
        sim.quests_completed = 0;
        sim.agents[1].den = Some(1);
        sim.agents[1].mind.react = None;
        sim.agents[1].doing = None;
        sim.agents[1].body.p = [sim.agents[p].body.p[0] + 1.2, sim.agents[p].body.p[1]];
        sim.agents[1].mind.greet_until = 0.0;
        sim.step(&[Command::Greet]);
        assert!(accept_quest(&mut sim, p, nid));
    }

    #[test]
    fn proximity_alone_never_unlocks_quest_without_greeting() {
        let (map, layer) = two_kingdom_world();
        let seat_pos = layer.dens[0].p;
        let spec = Spec {
            start: "2026-06-15 23:30:00".into(),
            seed: 91,
            player: Some(Spawn { kind: "raccoon".into(), at: [seat_pos[0] + 1.0, seat_pos[1]], age: 2.0, name: "you".into(), goal: None, gait: None }),
            ..Spec::default()
        };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        let p = sim.player.unwrap();
        sim.discover_kingdom(0);
        sim.agents[0].sheltered = true;
        sim.agents[1].sheltered = false;
        sim.agents[1].present = true;
        sim.agents[1].body.p = [seat_pos[0] + 2.0, seat_pos[1]];
        sim.agents[1].den = Some(1);
        sim.agents[1].seed = 0;

        assert!(!crate::act::actions(&sim, p).iter().any(|(_, c, _)| matches!(c, Command::AcceptQuest(_))));
        let rid = sim.agents[0].id;
        let nid = sim.agents[1].id;
        assert!(!accept_quest(&mut sim, p, rid), "empty den proximity must not unlock kingdom quest");
        assert!(!accept_quest(&mut sim, p, nid), "neighbour proximity must not unlock quest");

        sim.agents[0].sheltered = false;
        sim.agents[0].present = true;
        sim.agents[0].body.p = [seat_pos[0] + 1.5, seat_pos[1]];
        sim.agents[1].body.p = [30.0, 30.0];
        assert!(!crate::act::actions(&sim, p).iter().any(|(_, c, _)| matches!(c, Command::AcceptQuest(_))));
        assert!(!accept_quest(&mut sim, p, rid), "ungreeted ruler proximity must not unlock kingdom quest");

        sim.step(&[Command::Greet]);
        assert!(sim.has_offered_quest(rid));
        assert!(crate::act::actions(&sim, p).iter().any(|(_, c, _)| matches!(c, Command::AcceptQuest(id) if *id == rid)));
        assert!(accept_quest(&mut sim, p, rid));
    }

    #[test]
    fn chronicle_hides_undiscovered_kingdom_names() {
        let (map, layer) = two_kingdom_world();
        let hidden_name = layer.kingdoms[1].name.clone();
        let seat_pos = layer.dens[0].p;
        let spec = Spec {
            start: "2026-06-15 23:30:00".into(),
            seed: 93,
            player: Some(Spawn { kind: "raccoon".into(), at: [seat_pos[0] + 1.0, seat_pos[1]], age: 2.0, name: "you".into(), goal: None, gait: None }),
            ..Spec::default()
        };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        chronicle(&mut sim, "border", format!("{hidden_name} patrol along the edge"));
        assert!(sim.chronicle.iter().all(|e| !e.text.contains(&hidden_name)));
        chronicle(&mut sim, "quest", format!("you cross near {hidden_name}"));
        assert!(sim.chronicle.iter().any(|e| e.text.contains("an unknown kingdom")));
        assert!(sim.chronicle.iter().all(|e| !e.text.contains(&hidden_name)));
        sim.discover_kingdom(1);
        chronicle(&mut sim, "border", format!("{hidden_name} patrol spotted"));
        assert!(sim.chronicle.iter().any(|e| e.text.contains(&hidden_name)));
    }
}
