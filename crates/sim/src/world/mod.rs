mod boot;
mod populate;
mod query;
mod step;
#[cfg(test)]
mod tests;

pub use query::Awareness;

use crate::act::{self, Command, Controls};
use crate::body::nav::{Nav, Walker};
use crate::body::solids::Solids;
use crate::body::{self, Body, Event, Gait, Intent, MotionMods};
use crate::clock::Clock;
use crate::geom::{self, Pt};
use crate::kingdom::{self, Campaign, Diplomacy, DenBuild, Dropped, KingdomState, Quest, Rank, TrackMark, Work};
use crate::mind::needs::{Vitals, VitalsMods};
use crate::mind::traits::{size_factor, Traits, PERSON};
use crate::mind::{self, choose, perceive, Mind};
use crate::replay::hash::Hasher;
use crate::replay::rng::Rng;
use crate::senses::{Light, LightGrid, Senses};
use crate::skills::{Skill, SkillSet};
use crate::traffic::{Route, Traffic};
use anyhow::{bail, Result};
use map::game::GameLayer;
use map::schema::Map;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Spec {
    pub start: String,
    pub seed: u64,
    #[serde(default)]
    pub player: Option<Spawn>,
    #[serde(default)]
    pub spawns: Vec<Spawn>,
    #[serde(default)]
    pub routes: Vec<Route>,
    #[serde(default)]
    pub weather: Option<Weather>,
    #[serde(default)]
    pub bare: bool,
    #[serde(default)]
    pub preset: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub player_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub player_gender: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Spawn {
    pub kind: String,
    pub at: Pt,
    #[serde(default)]
    pub age: f64,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub goal: Option<Pt>,
    #[serde(default)]
    pub gait: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default)]
pub struct Weather {
    pub air_c: f64,
    pub rain: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CargoKind {
    #[default]
    Food,
    Bedding,
    Brace,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CombatEventKind {
    Hit,
    Whiff,
    Stun,
    Warn,
    Flee,
}

#[derive(Clone, Copy, Debug)]
pub struct CombatEvent {
    pub tick: u64,
    pub attacker: usize,
    pub target: Option<usize>,
    pub pos: Pt,
    pub z: f64,
    pub kind: CombatEventKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InteractionKind {
    Greet,
    OfferFood,
    QuestOffered,
    QuestAccepted,
    QuestCompleted,
    KingdomDiscovered,
    DenDiscovered,
    Stashed,
    Sprayed,
    Gift,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct InteractionEvent {
    pub tick: u64,
    pub kind: InteractionKind,
    pub actor_id: u32,
    pub target_id: Option<u32>,
    pub den_idx: Option<usize>,
    pub kingdom: Option<usize>,
    pub trust_before: f64,
    pub trust_after: f64,
    pub posture: String,
    pub cue: String,
    pub subtitle: String,
}

#[derive(Clone, Debug)]
pub struct Agent {
    pub id: u32,
    pub name: String,
    pub gender: String,
    pub role: String,
    pub body: Body,
    pub mind: Mind,
    pub vitals: Vitals,
    pub skills: SkillSet,
    pub home: Option<usize>,
    pub den: Option<usize>,
    pub dens: Vec<usize>,
    pub kingdom: Option<usize>,
    pub present: bool,
    pub seed: u64,
    pub script: Option<Walker>,
    pub has_mind: bool,
    pub base: Pt,
    pub cargo: u32,
    pub cargo_kind: CargoKind,
    pub cargo_material: String,
    pub cargo_kcal: f64,
    pub cargo_from: Option<usize>,
    pub next_eat: f64,
    pub next_call: f64,
    pub next_contact: f64,
    pub next_defence: f64,
    pub sprayed_until: f64,
    pub next_gather: f64,
    pub next_fortify: f64,
    pub attack_until: f64,
    pub hit_until: f64,
    pub rank: Rank,
    pub prestige: i32,
    pub sheltered: bool,
    pub last_track: Option<Pt>,
    pub doing: Option<(&'static str, f64)>,
    pub work: Option<(Work, usize, u8)>,
    pub(crate) mass_step_db: f64,
    pub(crate) activity_mask: u64,
    pub(crate) surf_cache_p: Pt,
    pub(crate) surf_cache_db: f64,
}

impl Agent {
    pub fn action_pose(&self, now: f64) -> Option<&'static str> {
        self.action_since(now).map(|(pose, _)| pose)
    }
    pub fn action_since(&self, now: f64) -> Option<(&'static str, f64)> {
        let (name, at) = self.doing?;
        let d = act::def().action.get(name)?;
        if now < at || now >= at + d.s || (self.body.speed >= 0.25 && self.body.vel == [0.0, 0.0]) {
            return None;
        }
        Some(if !d.lead.is_empty() && now < at + d.lead_s { (d.lead.as_str(), at) } else if d.lead.is_empty() { (d.pose.as_str(), at) } else { (d.pose.as_str(), at + d.lead_s) })
    }
    pub fn pose(&self, now: f64) -> (&str, &str) {
        if self.vitals.health <= 0.0 {
            ("play_dead", "")
        } else if now < self.attack_until {
            ("attack", "")
        } else if now < self.hit_until {
            ("hit", "")
        } else if now < self.mind.defence_until {
            (self.body.t.defence.as_str(), "")
        } else if let Some(pose) = self.action_pose(now) {
            (pose, "")
        } else {
            let (pose, prop) = self.mind.pose(now);
            if prop.is_empty()
                && self.role == "senior"
                && self.seed % 2 == 0
                && self.body.indoor.is_none()
                && !matches!(pose, "sleep" | "water" | "rake" | "sit")
            {
                (pose, "cane")
            } else {
                (pose, prop)
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct ThingState {
    pub kind: String,
    pub p: Pt,
    pub z: f64,
    pub home: Option<usize>,
    pub indoor: Option<usize>,
    pub food: u32,
    pub lid: u8,
    pub tipped: bool,
    pub dug: Option<Pt>,
    pub mess: bool,
    pub last_restock: i64,
    pub active: bool,
}

#[derive(Clone, Debug, Default)]
pub struct HomeState {
    pub raids: u32,
    pub defences: Vec<String>,
    pub light: Option<f64>,
    pub seen: Vec<u32>,
    pub mess_count: u16,
}

#[derive(Clone, Debug)]
pub struct OpenStore {
    pub building: usize,
    pub door: Pt,
    pub days: u8,
    pub hours: [f64; 2],
    pub food: bool,
}

impl OpenStore {
    pub fn is_open(&self, weekday: u32, hour: f64) -> bool {
        (self.days & (1u8 << (weekday % 7))) != 0 && choose::in_hours(hour, self.hours)
    }
}

fn parse_day_idx(s: &str) -> Option<u32> {
    match s {
        "Mo" => Some(0),
        "Tu" => Some(1),
        "We" => Some(2),
        "Th" => Some(3),
        "Fr" => Some(4),
        "Sa" => Some(5),
        "Su" => Some(6),
        _ => None,
    }
}

fn parse_hm(s: &str) -> Option<f64> {
    let (h, m) = s.trim().split_once(':')?;
    Some(h.parse::<f64>().ok()? + m.parse::<f64>().ok()? / 60.0)
}

pub(crate) fn parse_store_hours(raw: &str) -> (u8, [f64; 2]) {
    let s = raw.trim();
    if s == "24/7" {
        return (0b0111_1111, [0.0, 24.0]);
    }
    let mut days = 0u8;
    let mut best = [9.0, 18.0];
    let mut found = false;
    for rule in s.split(';').map(str::trim).filter(|r| !r.is_empty()) {
        let (d_part, t_part) = match rule.split_once(' ') {
            Some((a, b)) if a.chars().next().is_some_and(|c| c.is_ascii_uppercase()) => (Some(a), b.trim()),
            _ => (None, rule),
        };
        let Some((t0, t1)) = t_part.split(',').next().and_then(|x| x.split_once('-')) else { continue };
        let (Some(a), Some(b)) = (parse_hm(t0), parse_hm(t1)) else { continue };
        let mut mask = 0u8;
        if let Some(dp) = d_part {
            for seg in dp.split(',') {
                if let Some((d0, d1)) = seg.trim().split_once('-') {
                    if let (Some(i0), Some(i1)) = (parse_day_idx(d0.trim()), parse_day_idx(d1.trim())) {
                        let mut d = i0;
                        loop {
                            mask |= 1u8 << d;
                            if d == i1 {
                                break;
                            }
                            d = (d + 1) % 7;
                        }
                    }
                } else if let Some(i0) = parse_day_idx(seg.trim()) {
                    mask |= 1u8 << i0;
                }
            }
        } else {
            mask = 0b0111_1111;
        }
        if mask != 0 {
            days |= mask;
            if !found {
                best = [a, b];
                found = true;
            } else {
                best = [best[0].min(a), best[1].max(b)];
            }
        }
    }
    if found {
        (days, best)
    } else {
        (0b0011_1111, [9.0, 18.0])
    }
}

#[derive(Clone, Debug)]
pub struct Camera {
    pub p: Pt,
    pub z: f64,
    pub facing: Pt,
    pub range: f64,
    pub cone: f64,
    pub home: Option<usize>,
}

const DRAIN_PORTAL: &str = "drain_inlet";
pub const DEN_SIGHT_M: f64 = 12.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoiseKind {
    Step,
    Action,
    Alarm,
    Call,
}

pub fn vocal_cue(kind: &str) -> &'static str {
    match kind {
        "dog" => "bark",
        "cat" => "hiss",
        _ => "chatter",
    }
}

#[derive(Clone, Debug)]
pub struct Noise {
    pub p: Pt,
    pub indoor: Option<usize>,
    pub db: f64,
    pub(crate) power: f64,
    pub t: f64,
    pub by: u32,
    pub kind: NoiseKind,
    pub kingdom: Option<usize>,
    pub threat: Option<u32>,
    pub cue: &'static str,
    pub yaw: Option<f64>,
}

impl Noise {
    #[inline]
    pub fn new(p: Pt, indoor: Option<usize>, db: f64, t: f64, by: u32, kind: NoiseKind, kingdom: Option<usize>, threat: Option<u32>, cue: &'static str) -> Noise {
        Noise { p, indoor, db, power: (db * (std::f64::consts::LN_10 * 0.1)).exp(), t, by, kind, kingdom, threat, cue, yaw: None }
    }

    #[inline]
    pub fn with_yaw(mut self, yaw: f64) -> Noise {
        self.yaw = Some(yaw);
        self
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct View {
    pub id: u32,
    pub kind: String,
    pub role: String,
    pub name: String,
    pub seed: u64,
    pub age_years: f64,
    pub height_m: f64,
    pub mass_kg: f64,
    pub p: [f64; 3],
    pub yaw: f64,
    pub speed: f64,
    pub gait: String,
    pub mode: String,
    pub pose: String,
    pub prop: String,
    pub indoor: Option<usize>,
    pub stage: String,
    pub condition: f64,
    pub activity: String,
    pub react: Option<(String, u32)>,
    pub threat: Option<u32>,
}

pub struct Sim {
    pub map: Arc<Map>,
    pub layer: Arc<GameLayer>,
    pub spec: Spec,
    pub clock: Clock,
    pub solids: Solids,
    pub senses: Senses,
    pub nav: Option<Nav>,
    pub agents: Vec<Agent>,
    pub things: Vec<ThingState>,
    pub cameras: Vec<Camera>,
    pub(crate) camera_grid_inv: f64,
    pub(crate) camera_grid: map::gx::GridMap<(i64, i64), Vec<usize>>,
    pub combat_events: Vec<CombatEvent>,
    pub pending_sprays: Vec<(f64, usize, Option<usize>)>,
    pub homes: Vec<HomeState>,
    pub kingdoms: Vec<KingdomState>,
    pub diplomacy: BTreeMap<(usize, usize), Diplomacy>,
    pub(crate) diplomacy_changed_at: BTreeMap<(usize, usize), f64>,
    pub(crate) pair_clashes: BTreeMap<(usize, usize), u32>,
    pub campaigns: Vec<Campaign>,
    pub territory: map::kingdoms::TerritoryField,
    pub dens_captured: usize,
    pub den_owners: Vec<Option<usize>>,
    pub den_build: Vec<DenBuild>,
    pub den_stash: Vec<u32>,
    pub player_home_den: Option<usize>,
    pub cred: Vec<i32>,
    pub exiled_until: Vec<f64>,
    pub active_quest: Option<Quest>,
    pub quests_completed: u32,
    pub completed_kingdom_quests: BTreeSet<usize>,
    pub discovered_dens: BTreeSet<usize>,
    pub gaze_driven: bool,
    pub discovered_kingdoms: BTreeSet<usize>,
    pub offered_quests: Vec<u32>,
    pub interaction_events: Vec<InteractionEvent>,
    pub territory_rev: u64,
    pub(crate) next_campaign_id: u32,
    pub(crate) next_diplomacy: f64,
    pub(crate) next_campaign_tick: f64,
    pub(crate) next_ai_campaign: f64,
    pub drops: Vec<Dropped>,
    pub gifts: Vec<kingdom::Gift>,
    pub tracks: Vec<TrackMark>,
    pub noises: VecDeque<Noise>,
    pub(crate) noise_base: u64,
    pub traffic: Traffic,
    pub rng: Rng,
    pub controls: Controls,
    pub player: Option<usize>,
    pub journal: Vec<String>,
    pub chronicle: Vec<kingdom::ChronicleEntry>,
    pub watch: bool,
    pub(crate) building_windows: Vec<Vec<(Pt, f64)>>,
    pub(crate) home_things: Vec<Vec<usize>>,
    pub(crate) home_agents: Vec<Vec<usize>>,
    pub(crate) water_things: Vec<usize>,
    pub(crate) food_things: Vec<usize>,
    pub(crate) food_grid_inv: f64,
    pub(crate) food_grid: map::gx::GridMap<(i64, i64), Vec<usize>>,
    pub(crate) indoor_food_things: map::gx::GridMap<usize, Vec<usize>>,
    pub(crate) motion_light_homes: Vec<usize>,
    pub(crate) mess_count: usize,
    pub(crate) last_restock_day: i64,
    pub(crate) agent_index: Option<perceive::AgentIndex>,
    pub(crate) legacy_households: bool,
    pub(crate) departures: BTreeMap<(usize, [u64; 2]), f64>,
    pub(crate) building_interior: Vec<Option<usize>>,
    pub(crate) building_home: Vec<Option<usize>>,
    pub(crate) floor_cache: std::collections::HashMap<(usize, u32, u32), Option<crate::body::indoor::Floor>>,
    pub(crate) thing_defs: Vec<&'static act::ThingDef>,
    kingdom_dens: Vec<Option<Pt>>,
    den_spots: Vec<Pt>,
    pub(crate) kingdom_bb: Vec<[f64; 4]>,
    pub(crate) kingdom_borders: Vec<Vec<Pt>>,
    pub(crate) walkway_spots: Vec<Pt>,
    pub(crate) open_stores: Vec<OpenStore>,
    pub(crate) last_store_sync_min: i64,
    pub(crate) seat_spots: Vec<Pt>,
    extra_lights_cache: Option<(Vec<u64>, LightGrid)>,
    target_lux_scratch: Vec<f64>,
    noise_index: Option<perceive::NoiseIndex>,
}


impl Sim {
    pub(crate) fn separate_units(&self, b: usize, me: &Agent, other: &Agent) -> bool {
        if self.legacy_households || me.home == other.home {
            return false;
        }
        let (Some(h), Some(k)) = (me.home, other.home) else { return false };
        let (a, o) = (&self.layer.homes[h], &self.layer.homes[k]);
        a.building == b && o.building == b && a.unit != o.unit
    }
}

pub fn reacts() -> &'static [mind::React] {
    &mind::def().react
}

