pub(crate) mod actions;
pub mod below;
pub mod boot;
pub(crate) mod den_mouths;
pub(crate) mod drops;
pub mod explore;
pub(crate) mod figures;
pub(crate) mod footing;
pub(crate) mod attention;
pub(crate) mod held;
pub(crate) mod carry;
pub mod overlay;
pub mod reach;
pub(crate) mod tags;

use crate::audio;
use crate::camera::controls::{smooth, View};
use crate::camera::{to_bevy, Cam, Mode};
use crate::defs::Defs;
use crate::light::Conditions;
use crate::material::{look, Table};
use crate::ui::hud;
use crate::ui::settings::Settings;
use anyhow::Result;
use bevy::prelude::*;
use map::game::GameLayer;
use serde::Deserialize;
use sim::act::Command;
use sim::body::Gait;
use sim::replay::log::Recorder;
use sim::world::{Spawn, Weather};
use sim::Spec;
use std::sync::Arc;

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct PlayDef {
    pub player_kind: String,
    pub player_age: f64,
    pub player_animal_age: f64,
    pub seed: u64,
    pub speeds: Vec<f64>,
    pub start_speed: usize,
    pub max_ticks: usize,
    pub lights_s: f64,
    pub rows: std::collections::BTreeMap<String, String>,
    pub windfall: std::collections::BTreeMap<String, String>,
    pub player_name: String,
    pub saves: String,
    pub quick_slot: String,
    pub fog_ext: String,
    pub bar_px: [f64; 2],
    pub bar_gap: f64,
    pub bar_back: [u8; 3],
    pub bar_colours: [[u8; 3]; 4],
    pub cargo_colour: [u8; 3],
    pub flash_colour: [u8; 3],
    pub flash_alpha: f64,
    pub flash_s: f64,
    pub cue_ring: f64,
    pub cue_lift: f64,
    pub cue_reach: f64,
    pub cue_use: [u8; 3],
    pub cue_dropped: [u8; 3],
    pub cue_scent_food: [u8; 3],
    pub cue_strike: [u8; 3],
    pub spray_mist: [u8; 3],
    pub contact_dust: [u8; 3],
    pub dug_soil: [u8; 3],
    pub dig_dust: [u8; 3],
    pub dug_soil_r: f64,
    pub cue_scent_shelter: [u8; 3],
    pub cue_scent_animal: [u8; 3],
    pub cue_scent_water: [u8; 3],
    pub sniff_every_s: f64,
    pub trail_linger_s: f64,
    pub trail_puff_m: f64,
    pub stalk: attention::Stalk,
    pub bristle: attention::Bristle,
    pub cue_track_ally: [u8; 3],
    pub cue_den_ally: [u8; 3],
    pub cue_den_rival: [u8; 3],
    pub cue_campaign_skirmish: [u8; 3],
    pub cue_campaign_raid: [u8; 3],
    pub cue_campaign_defence: [u8; 3],
    pub explore_m: f64,
    pub explore_cell: f64,
    pub fog_grey: [u8; 4],
    pub icons: usize,
    pub reach_plate: f32,
    pub reach_lift: f32,
    pub reach_dim: f32,
    pub reach_colours: std::collections::BTreeMap<String, [f32; 3]>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PauseItem {
    Resume,
    Save,
    Load,
    Controls,
    Settings,
    MainMenu,
    Quit,
}

pub fn pause_items(dead: bool) -> &'static [PauseItem] {
    const DEAD: &[PauseItem] = &[
        PauseItem::Load,
        PauseItem::Controls,
        PauseItem::Settings,
        PauseItem::MainMenu,
        PauseItem::Quit,
    ];
    const PAUSED: &[PauseItem] = &[
        PauseItem::Resume,
        PauseItem::Save,
        PauseItem::Load,
        PauseItem::Controls,
        PauseItem::Settings,
        PauseItem::MainMenu,
        PauseItem::Quit,
    ];
    if dead { DEAD } else { PAUSED }
}

type FoleyBeat<'a> = (&'a str, [f64; 3], f32, bool, [f64; 2], Option<(f64, f64)>);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FxKind {
    Ring,
    DualRing,
    Slash,
    Burst,
    Spray,
    Soil,
}

#[derive(Clone, Copy, Debug)]
pub struct ActionFx {
    pub p: [f64; 3],
    pub yaw: f64,
    pub kind: FxKind,
    pub started: f64,
    pub duration: f64,
    pub max_radius: f32,
    pub colour: [u8; 3],
}

#[derive(Clone, Debug, Default)]
pub struct FocusState {
    pub active: bool,
    pub target: Option<sim::act::FocusTarget>,
    pub title: String,
    pub point: Option<[f64; 3]>,
    pub actions: Vec<sim::act::FocusAction>,
    pub selected: usize,
}

#[derive(Resource)]
pub struct Play {
    rec: Recorder,
    files: String,
    pub year: i64,
    pub zone_min: f64,
    speed_mult: f64,
    owed: f64,
    last_steer: Option<([f64; 2], Gait)>,
    pending: Vec<Command>,
    pub paused: bool,
    pub pause_sel: usize,
    pub has_save: bool,
    pub pause_opened_frame: bool,
    sneaking: bool,
    sneak_toggled: bool,
    last_health: f64,
    hurt_at: Option<f64>,
    last_hit_audio_at: f64,
    last_warn_audio_at: f64,
    hurt_strength: f64,
    pub hurt_from: Option<[f64; 2]>,
    hurt_acc: f64,
    last_attrition_at: f64,
    noise_at: f64,
    step_clock: f64,
    step_side: bool,
    last_mode: Option<sim::body::Mode>,
    last_vz: f64,
    pub fx: Vec<ActionFx>,
    pub action_flash: Option<(String, f64)>,
    pub vitals_disp: [f64; 4],
    pub vitals_trail: [f64; 4],
    pub vitals_gain: [f64; 4],
    pub vitals_prev: [f64; 4],
    pub observer_subtitle: Option<(String, Color, f64)>,
    spray_victim: Option<(u32, f64)>,
    pub next_heartbeat: f64,
    pub last_rank: Option<sim::kingdom::Rank>,
    pub last_quests_completed: u32,
    pub last_cred_total: i32,
    pub skip_before_hour: Option<f64>,
    pub skip_flash_until: f64,
    pub celebrate_until: f64,
    pub scent_active: bool,
    pub scent_blend: f32,
    pub trail_blend: f32,
    pub scent_seen_at: f64,
    pub sniff_at: f64,
    pub jump_buffer_until: f64,
    pub was_sprinting: bool,
    pub party_group: sim::kingdom::PartyGroup,
    pub party_menu_open: bool,
    pub carry_hold_at: Option<f64>,
    pub carry_hold_fired: bool,
    pub tactical_flash: Option<(String, f64)>,
    pub agent_audio_state: std::collections::HashMap<u32, (Option<usize>, bool)>,
    pub foley_beat: std::collections::HashMap<u32, (u64, i64)>,
    pub audio_seq: u32,
    pub focus: FocusState,
    last_hud: Option<(u64, bool, bool, bool, bool, bool, usize, usize)>,
    ipc_nav_cache: Option<([f64; 2], [f64; 2], Option<[f64; 2]>)>,
}

#[derive(Resource)]
pub struct ReadoutHandles;

fn month_day(year: i64, day: u32) -> (usize, u32) {
    let (mut m, mut d) = (0, day.max(1));
    let months = map::calendar::month_days(year);
    while m + 1 < months.len() && d > months[m] {
        d -= months[m];
        m += 1;
    }
    (m + 1, d)
}

fn stamp(year: i64, day: u32, minutes: f64) -> String {
    use map::units::{HOURS_PER_DAY, MIN_PER_HOUR, MS_PER_DAY};
    let (m, d) = month_day(year, day);
    let ms = (minutes / MIN_PER_HOUR / HOURS_PER_DAY * MS_PER_DAY).round() as i64;
    let t = jiff::civil::Time::midnight().wrapping_add(jiff::SignedDuration::from_millis(ms));
    format!("{year:04}-{m:02}-{d:02} {}", t.strftime("%H:%M:%S"))
}

fn spot_blocked(map: &map::schema::Map, p: [f64; 2]) -> bool {
    map.buildings.iter().any(|b| render_kit::plane::inside(&b.rings, p))
        || map.water.iter().any(|w| render_kit::plane::inside(&w.rings, p))
        || map.barriers.iter().any(|b| b.height >= 0.4 && render_kit::plane::line_near(&b.line, p).is_some_and(|(d, _, _)| d < 0.65))
}

fn ray_clear(map: &map::schema::Map, from: [f64; 2], dir: [f64; 2], max_m: f64, step_m: f64) -> f64 {
    let mut clear = 0.0;
    let mut dist = step_m;
    while dist <= max_m {
        if spot_blocked(map, [from[0] + dir[0] * dist, from[1] + dir[1] * dist]) {
            break;
        }
        clear = dist;
        dist += step_m;
    }
    clear
}

fn open_camera_yaw(map: &map::schema::Map, at: [f64; 2], pref_dir: Option<[f64; 2]>, check_back: bool) -> (f64, [f64; 2], f64) {
    let mut best_dir = pref_dir.unwrap_or([1.0, 0.0]);
    let mut best_score = -1.0f64;
    for k in 0..16 {
        let ang = std::f64::consts::TAU * k as f64 / 16.0;
        let d = [ang.cos(), ang.sin()];
        let fwd = ray_clear(map, at, d, 10.5, 1.5);
        let back = if check_back { ray_clear(map, at, [-d[0], -d[1]], 3.2, 0.4) * 1.4 } else { 0.0 };
        let align = pref_dir.map_or(0.0, |h| {
            let dot = (d[0] * h[0] + d[1] * h[1]).max(0.0);
            dot * dot * if fwd >= 3.0 { 30.0 } else { 4.0 }
        });
        let score = fwd * 1.2 + back + align;
        if score > best_score {
            best_score = score;
            best_dir = d;
        }
    }
    let yaw = crate::camera::bearing(best_dir[0].atan2(best_dir[1]).to_degrees());
    (yaw, best_dir, best_score)
}

pub fn wild_spawn_spot(map: &map::schema::Map, layer: &GameLayer, kind: &str) -> Option<([f64; 2], f64)> {
    let resolved = sim::mind::traits::kind_for(kind).unwrap_or_else(|| kind.to_string());
    let matches_kind = |sp: &str| sim::mind::traits::kind_for(sp).as_deref() == Some(resolved.as_str()) || sp == kind;
    let best_k = layer
        .kingdoms
        .iter()
        .enumerate()
        .filter(|(_, kg)| kg.members > 0)
        .max_by_key(|(_, kg)| {
            let own: usize = kg.makeup.iter().filter(|(sp, _)| matches_kind(sp)).map(|(_, &n)| n).sum();
            (own, kg.members)
        })
        .map(|(k, _)| k)?;
    let seat_p = sim::kingdom::seat_of(layer, best_k);
    let own_den = layer
        .animals
        .iter()
        .filter(|a| a.kingdom == Some(best_k) && matches_kind(&a.species))
        .filter_map(|a| layer.dens.get(a.core))
        .min_by(|a, b| {
            let da = seat_p.map_or(0.0, |s| (a.p[0] - s[0]).hypot(a.p[1] - s[1]));
            let db = seat_p.map_or(0.0, |s| (b.p[0] - s[0]).hypot(b.p[1] - s[1]));
            da.total_cmp(&db)
        });
    let (anchor, hint_dir) = match (seat_p, own_den) {
        (Some(sp), Some(d)) if (d.p[0] - sp[0]).hypot(d.p[1] - sp[1]) <= 45.0 => (d.p, d.facing),
        (Some(sp), _) => (sp, [0.0, 0.0]),
        (None, Some(d)) => (d.p, d.facing),
        (None, None) => return None,
    };
    let hl = hint_dir[0].hypot(hint_dir[1]);
    let hint_u = (hl > 0.01).then(|| [hint_dir[0] / hl, hint_dir[1] / hl]);
    let mut best_pos = [anchor[0] + 2.2, anchor[1]];
    let mut best_yaw = 90.0;
    let mut best_score = -1.0f64;
    for k in 0..16 {
        let ang = std::f64::consts::TAU * k as f64 / 16.0;
        let out = [ang.cos(), ang.sin()];
        let Some(pos) = [2.4, 3.4, 1.6]
            .into_iter()
            .map(|r| [anchor[0] + out[0] * r, anchor[1] + out[1] * r])
            .find(|&p| !spot_blocked(map, p) && sim::kingdom::kingdom_at(layer, p) == Some(best_k))
            .or_else(|| {
                [2.4, 3.4, 1.6]
                    .into_iter()
                    .map(|r| [anchor[0] + out[0] * r, anchor[1] + out[1] * r])
                    .find(|&p| !spot_blocked(map, p))
            })
        else {
            continue;
        };
        let in_ward_bonus = if sim::kingdom::kingdom_at(layer, pos) == Some(best_k) { 10.0 } else { 0.0 };
        let align = hint_u.map_or(0.0, |h| (out[0] * h[0] + out[1] * h[1]).max(0.0) * 0.6);
        let (yaw, _, cam_score) = open_camera_yaw(map, pos, None, true);
        let score = cam_score + align + in_ward_bonus;
        if score > best_score {
            best_score = score;
            best_pos = pos;
            best_yaw = yaw;
        }
    }
    Some((best_pos, best_yaw))
}

pub fn month(year: i64, day: u32) -> usize {
    month_day(year, day).0
}

pub fn player_camera_pose(map: &map::schema::Map, play: &Play) -> Option<([f64; 2], f64, f64)> {
    let s = &play.rec.sim;
    let pi = s.player?;
    let a = &s.agents[pi];
    let heading = [a.body.yaw.cos(), a.body.yaw.sin()];
    let (yaw, _, _) = open_camera_yaw(map, a.body.p, Some(heading), true);
    Some((a.body.p, a.body.z + (a.body.t.height * 1.45 + 0.25).clamp(0.4, 1.8), yaw))
}

const SPRAY_FRAME_S: f64 = 3.0;
const BURROW_CAM_INSET_M: f64 = 0.06;
const BURROW_CAM_KEEP_M: f64 = 0.12;
const BURROW_BOOM_SINK_M: f64 = 0.12;

pub fn in_view(sim: &sim::Sim, cam: &Cam, ce: &crate::defs::CameraDef, p: [f64; 3]) -> bool {
    let eye = cam.eye(ce.top_height);
    let f = cam.forward();
    let d = [p[0] - eye[0], p[1] - eye[1], p[2] - eye[2]];
    let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    if len < 1e-3 {
        return true;
    }
    let cos = (d[0] * f[0] + d[1] * f[1] + d[2] * f[2]) / len;
    cos >= (ce.fov * 0.65).to_radians().cos() && sim.solids.clear([eye[0], eye[1]], eye[2], [p[0], p[1]], p[2], None) > 0.0
}

pub fn aim_ground_point(sim: &sim::Sim, cam: &Cam, top_height: f64) -> [f64; 2] {
    let eye = cam.eye(top_height);
    let fwd = cam.forward();
    let half = (sim.map.meta.half_size - 1.0).max(1.0);
    let clamp_pt = |p: [f64; 2]| [p[0].clamp(-half, half), p[1].clamp(-half, half)];
    if fwd[2] < -0.04 {
        let mut z = cam.ground;
        let mut pt = [eye[0], eye[1]];
        for _ in 0..3 {
            let t = ((z - eye[2]) / fwd[2]).clamp(2.5, 48.0);
            pt = clamp_pt([eye[0] + fwd[0] * t, eye[1] + fwd[1] * t]);
            z = sim.map.terrain.as_ref().map_or(z, |ter| ter.at(pt));
        }
        return pt;
    }
    let hlen = fwd[0].hypot(fwd[1]);
    let dir = if hlen > 1e-6 { [fwd[0] / hlen, fwd[1] / hlen] } else { [0.0, 1.0] };
    let origin = sim.player.map_or([eye[0], eye[1]], |i| sim.agents[i].body.p);
    clamp_pt([origin[0] + dir[0] * 12.0, origin[1] + dir[1] * 12.0])
}

pub fn party_member_counts(s: &sim::Sim, c: &sim::kingdom::Campaign) -> (usize, usize, usize) {
    let mut heavy = 0usize;
    let mut agile = 0usize;
    for &mid in &c.members {
        if mid == c.leader {
            continue;
        }
        if let Some(a) = s.agents.get(mid as usize).filter(|o| o.present && o.vitals.health > 0.0) {
            match sim::kingdom::agent_band_group(a) {
                sim::kingdom::PartyGroup::Heavy => heavy += 1,
                _ => agile += 1,
            }
        }
    }
    (heavy + agile, heavy, agile)
}

pub fn issue_band_order(
    play: &mut Play,
    cmd: Command,
    fx_pt: Option<[f64; 2]>,
    flash_key: &str,
    toast: String,
    now: f64,
    notice_s: f64,
    notice: &mut hud::Notice,
    sound: &mut MessageWriter<audio::Play>,
) {
    let is_stealth = matches!(cmd, Command::PartyStance { stance: sim::kingdom::Stance::Stealth, .. });
    play.pending.push(cmd);
    play.tactical_flash = Some((flash_key.to_string(), now + 0.36));
    let pitch = if is_stealth { 0.92 } else { 1.12 };
    sound.write(audio::Play::ui("click").with_pitch(pitch));
    sound.write(audio::Play::world("kingdom", if is_stealth { 0.42 } else { 0.68 }).with_pitch(pitch));
    *notice = hud::Notice::ok(toast, now + notice_s.min(2.2));
    if let Some(pt) = fx_pt.or_else(|| play.player_at()) {
        let z = play.rec.sim.map.terrain.as_ref().map_or(0.0, |t| t.at(pt));
        let colour = match play.party_group {
            sim::kingdom::PartyGroup::Heavy => [242, 186, 82],
            sim::kingdom::PartyGroup::Agile => [110, 210, 255],
            sim::kingdom::PartyGroup::All => [116, 184, 248],
        };
        play.push_fx(ActionFx {
            p: [pt[0], pt[1], z + 0.08],
            yaw: f64::NAN,
            kind: FxKind::DualRing,
            started: now,
            duration: 0.72,
            max_radius: 2.2,
            colour,
        });
    }
}

impl Play {
    pub fn dens(&self) -> &[map::game::Den] {
        &self.rec.sim.layer.dens
    }

    pub fn tramplers(&self, reach: f64, max: usize) -> Vec<[f64; 2]> {
        let s = &self.rec.sim;
        let Some(me) = self.player_at() else { return vec![] };
        let mut near: Vec<(f64, [f64; 2])> = s
            .agents
            .iter()
            .enumerate()
            .filter(|&(j, o)| Some(j) != s.player && o.present && !o.sheltered && !o.body.t.person && o.body.indoor.is_none() && (o.body.z - s.solids.ground(o.body.p)).abs() < 0.3)
            .map(|(_, o)| (sim::geom::dist(o.body.p, me), o.body.p))
            .filter(|(dd, _)| *dd <= reach)
            .collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        std::iter::once(me).chain(near.into_iter().take(max).map(|(_, p)| p)).collect()
    }

    pub fn player_at(&self) -> Option<[f64; 2]> {
        let s = &self.rec.sim;
        s.player.map(|i| s.agents[i].body.p)
    }

    pub fn focus_subject(&self) -> Option<[f64; 3]> {
        let Some(sim::act::FocusTarget::Animal(j)) = self.focus.target.as_ref().filter(|_| self.focus.active) else { return None };
        let o = self.rec.sim.agents.get(*j).filter(|o| o.present && !o.sheltered)?;
        Some([o.body.p[0], o.body.p[1], o.body.z + o.body.t.height * 0.5])
    }

    pub fn focus_yaw_deg(&self) -> Option<f64> {
        let s = &self.rec.sim;
        let a = s.player.map(|i| &s.agents[i])?;
        let d = [a.body.yaw.cos(), a.body.yaw.sin()];
        Some(crate::camera::bearing(d[0].atan2(d[1]).to_degrees()))
    }

    pub fn indoor(&self) -> bool {
        let s = &self.rec.sim;
        s.player.is_some_and(|i| s.agents[i].body.indoor.is_some())
    }

    pub fn dead(&self) -> bool {
        let s = &self.rec.sim;
        s.player.is_some_and(|i| s.agents[i].vitals.health <= 0.0)
    }

    pub fn blocking_overlay(&self) -> bool {
        self.paused || self.dead()
    }

    pub fn open_pause(&mut self, notice: Option<&mut hud::Notice>) {
        self.paused = true;
        self.pause_sel = 0;
        self.pause_opened_frame = true;
        if let Some(n) = notice {
            n.text.clear();
            n.until = 0.0;
        }
    }

    pub fn is_stopped(&self) -> bool {
        self.paused || self.speed_mult <= 0.0
    }

    pub fn player_in_den(&self, underground: bool) -> bool {
        let s = &self.rec.sim;
        s.player.is_some_and(|pi| {
            let a = &s.agents[pi];
            a.sheltered
                || (underground
                    && s.layer.dens.iter().any(|dn| {
                        (dn.p[0] - a.body.p[0]).hypot(dn.p[1] - a.body.p[1]) <= 6.0
                            || dn.holes.iter().any(|hp| (hp[0] - a.body.p[0]).hypot(hp[1] - a.body.p[1]) <= 4.0)
                    }))
        })
    }

    pub fn viewer(&self) -> Option<usize> {
        if self.is_observer() {
            None
        } else {
            self.rec.sim.player
        }
    }

    pub fn has_kingdoms(&self) -> bool {
        self.rec.sim.knows_any_kingdom(self.viewer())
    }

    pub fn has_sidebar(&self) -> bool {
        self.has_kingdoms()
    }

    pub fn camera_bodies(&self, at: [f64; 2], within: f64, pad: f64) -> Vec<([f64; 3], f64)> {
        let me = self.rec.sim.player;
        self.rec
            .sim
            .agents
            .iter()
            .enumerate()
            .filter(|(i, a)| Some(*i) != me && a.present && !a.sheltered && a.body.indoor.is_none() && (a.body.p[0] - at[0]).hypot(a.body.p[1] - at[1]) <= within)
            .map(|(_, a)| ([a.body.p[0], a.body.p[1], a.body.z + a.body.t.height * 0.5], a.body.t.radius.max(a.body.t.height * 0.5) + pad))
            .chain(self.camera_things(at, within, pad))
            .collect()
    }

    fn camera_things(&self, at: [f64; 2], within: f64, pad: f64) -> Vec<([f64; 3], f64)> {
        let solids = &self.rec.sim.solids;
        let mut out = Vec::new();
        solids.for_each_near(at, within, |si| {
            let s = solids.get(si);
            if let (sim::body::solids::Owner::Thing(_), sim::body::solids::Form::Disc { c, r }) = (s.owner, &s.form) {
                let h = s.top - s.base;
                if h >= 0.3 {
                    out.push(([c[0], c[1], s.base + h * 0.5], r.max(h * 0.5) + pad));
                }
            }
        });
        out
    }

    pub fn camera_roof_floor(&self, p: [f64; 2]) -> Option<f64> {
        let me = self.rec.sim.player.and_then(|i| self.rec.sim.agents.get(i))?;
        if me.body.indoor.is_some() {
            return None;
        }
        let s = &self.rec.sim.solids;
        let mut best: Option<f64> = None;
        s.for_each_near_in(p, 0.5, None, |si| {
            let sol = s.get(si);
            if !matches!(sol.owner, sim::body::solids::Owner::Building(_)) {
                return;
            }
            if let sim::body::solids::Form::Ring { ring, .. } = &sol.form {
                if sim::geom::inside(p, ring) {
                    let rz = sim::body::solids::Solids::roof_z(sol, p);
                    let on_roof = me.body.on == Some(si) || me.body.z >= sol.top - 0.15;
                    if on_roof && best.is_none_or(|b| rz > b) {
                        best = Some(rz);
                    }
                }
            }
        });
        best
    }

    pub fn camera_threats(&self, within: f64, now_real: f64) -> Vec<(u32, [f64; 3])> {
        let Some(me) = self.rec.sim.player.and_then(|i| self.rec.sim.agents.get(i)) else { return vec![] };
        let near = |p: [f64; 2]| (p[0] - me.body.p[0]).hypot(p[1] - me.body.p[1]) <= within;
        let mut out: Vec<(u32, [f64; 3])> = self
            .rec
            .sim
            .agents
            .iter()
            .filter(|a| {
                a.id != me.id
                    && a.present
                    && !a.sheltered
                    && a.vitals.health > 0.0
                    && a.body.indoor == me.body.indoor
                    && !(me.kingdom.is_some() && a.kingdom == me.kingdom)
                    && near(a.body.p)
                    && (a.mind.react.as_ref().is_some_and(|r| r.at == me.id && matches!(r.does.as_str(), "chase" | "strike" | "stalk" | "warn" | "bark"))
                        || self.spray_victim.is_some_and(|(v, at)| v == a.id && now_real - at < SPRAY_FRAME_S))
            })
            .map(|a| (a.id, [a.body.p[0], a.body.p[1], a.body.z + a.body.t.height * 0.5]))
            .collect();
        if let (Some(hp), Some(at)) = (self.hurt_from, self.hurt_at) {
            if now_real - at < 2.0 && near(hp) && out.is_empty() {
                out.push((u32::MAX, [hp[0], hp[1], me.body.z + me.body.t.height * 0.5]));
            }
        }
        out
    }

    pub fn sight_clear(&self, from: [f64; 3], to: [f64; 3]) -> bool {
        self.rec.sim.solids.clear([from[0], from[1]], from[2], [to[0], to[1]], to[2], None) > 0.0
    }

    pub fn has_active_quest(&self) -> bool {
        self.rec.sim.active_quest.is_some()
    }

    pub fn has_known_dens(&self) -> bool {
        self.rec.sim.knows_any_den(self.viewer())
    }

    pub fn can_command_party(&self) -> bool {
        self.rec.sim.player.is_some_and(|i| sim::kingdom::can_command_party(&self.rec.sim, i))
    }

    pub fn is_observer(&self) -> bool {
        let s = &self.rec.sim;
        s.player.is_none_or(|i| s.agents[i].body.t.person)
    }

    pub fn compass_targets(&self, cam_xy: [f64; 2], shelter: [u8; 3]) -> Vec<([f64; 2], Color, bool)> {
        let mut out = Vec::with_capacity(4);
        let sim = &self.rec.sim;
        let Some(pi) = sim.player else { return out };
        let pa = &sim.agents[pi];
        let home_den = sim.player_home_den.or(pa.den);
        if let Some(di) = home_den {
            if let Some(sp) = sim.den_spot(di) {
                if (sp[0] - cam_xy[0]).hypot(sp[1] - cam_xy[1]) > 6.0 {
                    out.push((sp, crate::ui::COL_OK, false));
                }
            }
        }
        if let Some(q) = &sim.active_quest {
            if let Some(tp) = q.target_point {
                if (tp[0] - cam_xy[0]).hypot(tp[1] - cam_xy[1]) > 6.0 {
                    out.push((tp, crate::ui::COL_ACCENT, true));
                }
            }
        }
        if home_den.is_none() && !pa.body.t.person {
            let near_vacant = (0..sim.layer.dens.len())
                .filter(|&di| sim.awareness_of_den(Some(pi), di) != sim::Awareness::Unknown && sim::kingdom::is_vacant_den(sim, di))
                .filter_map(|di| {
                    let sp = sim.den_spot(di).unwrap_or(sim.layer.dens[di].p);
                    let d = (sp[0] - cam_xy[0]).hypot(sp[1] - cam_xy[1]);
                    (d > 6.0).then_some((d, sp))
                })
                .min_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((_, sp)) = near_vacant {
                out.push((sp, Color::srgb_u8(shelter[0], shelter[1], shelter[2]), false));
            }
        }
        out
    }

    pub fn pace_label(&self) -> String {
        if self.paused || self.speed_mult <= 0.0 {
            "Paused".into()
        } else {
            format!("{:.0}x", self.speed_mult)
        }
    }

    pub fn sim_hour(&self) -> f64 {
        self.rec.sim.clock.hour()
    }

    pub fn sim_day_of_year(&self) -> u32 {
        self.rec.sim.clock.day_of_year()
    }

    pub fn local_hour(&self) -> f64 {
        self.rec.sim.clock.hour_in(self.zone_min)
    }

    pub fn local_day_of_year(&self) -> u32 {
        self.rec.sim.clock.day_of_year_in(self.zone_min)
    }

    pub fn sim_sun(&self) -> f64 {
        self.rec.sim.clock.sun()
    }

    pub(crate) fn state_snapshot(&mut self, yaw_deg: f64, pitch_deg: f64, nav_goal: Option<[f64; 2]>, gaze: Option<[f64; 3]>) -> serde_json::Value {
        let nav_waypoint = if let (Some(goal), Some(pi)) = (nav_goal, self.rec.sim.player) {
            let body = self.rec.sim.agents[pi].body.clone();
            let reuse = self.ipc_nav_cache.and_then(|(cg, cp, wp)| {
                if sim::geom::dist(cg, goal) <= 0.25
                    && sim::geom::dist(cp, body.p) < 1.4
                    && wp.is_none_or(|w| sim::geom::dist(body.p, w) >= 1.6)
                {
                    Some(wp)
                } else {
                    None
                }
            });
            match reuse {
                Some(wp) => wp,
                None => {
                    let mut nav = self.rec.sim.nav.take();
                    let wp = nav.as_mut().and_then(|nv| {
                        let path = nv.path(&body, body.p, goal)?;
                        path.iter().copied().find(|&q| sim::geom::dist(body.p, q) >= 1.6).or_else(|| path.last().copied())
                    });
                    self.rec.sim.nav = nav;
                    self.ipc_nav_cache = Some((goal, body.p, wp));
                    wp
                }
            }
        } else {
            self.ipc_nav_cache = None;
            None
        };
        let sim = &self.rec.sim;
        let Some(pi) = sim.player else { return serde_json::json!({}) };
        let pa = &sim.agents[pi];
        let acts = sim::act::actions(sim, pi);
        let prompts: Vec<serde_json::Value> = acts
            .into_iter()
            .map(|(slot, cmd, lbl)| serde_json::json!({ "slot": slot, "cmd": format!("{cmd:?}"), "label": lbl }))
            .collect();
        let gaze_prompts: Vec<serde_json::Value> = sim::act::actions_with_gaze(sim, pi, gaze)
            .into_iter()
            .map(|(slot, cmd, lbl, at)| serde_json::json!({ "slot": slot, "cmd": format!("{cmd:?}"), "label": lbl, "at": at }))
            .collect();
        let vacant_dens: Vec<serde_json::Value> = (0..sim.layer.dens.len())
            .filter(|&di| sim::kingdom::is_vacant_den(sim, di))
            .filter_map(|di| {
                let sp = sim.den_spot(di)?;
                let d = sim::geom::dist(pa.body.p, sp);
                (d <= 90.0).then_some((d, di, sp, sim.layer.dens[di].kind.as_str()))
            })
            .map(|(d, di, sp, kind)| serde_json::json!({ "idx": di, "p": sp, "dist": d, "kind": kind, "facing": sim.layer.dens[di].facing }))
            .collect();
        let near_food: Vec<serde_json::Value> = sim
            .food_things()
            .iter()
            .filter_map(|&ti| {
                let t = &sim.things[ti];
                if !t.active || t.indoor.is_some() || t.food == 0 {
                    return None;
                }
                let d = sim::geom::dist(pa.body.p, t.p);
                (d <= 45.0).then_some((d, t.p, t.kind.as_str()))
            })
            .map(|(d, p, kind)| serde_json::json!({ "p": p, "dist": d, "kind": kind }))
            .collect();
        let near_people: Vec<serde_json::Value> = sim
            .agents
            .iter()
            .enumerate()
            .filter(|&(j, o)| j != pi && o.present && !o.sheltered && o.vitals.health > 0.0 && o.body.indoor.is_none() && o.body.t.person)
            .filter_map(|(_, o)| {
                let d = sim::geom::dist(pa.body.p, o.body.p);
                (d <= 45.0).then_some((d, o))
            })
            .map(|(d, o)| {
                serde_json::json!({
                    "id": o.id,
                    "name": o.name,
                    "role": o.role,
                    "p": o.body.p,
                    "dist": d,
                    "speed": o.body.speed,
                    "react": o.mind.react.as_ref().map(|r| (r.does.clone(), r.at)),
                })
            })
            .collect();
        let near_animals: Vec<serde_json::Value> = sim
            .agents
            .iter()
            .enumerate()
            .filter(|&(j, o)| j != pi && o.present && !o.sheltered && o.vitals.health > 0.0 && o.body.indoor.is_none() && !o.body.t.person)
            .filter_map(|(_, o)| {
                let d = sim::geom::dist(pa.body.p, o.body.p);
                (d <= 120.0).then_some((d, o))
            })
            .map(|(d, o)| {
                serde_json::json!({
                    "id": o.id,
                    "name": o.name,
                    "kind": o.body.t.kind,
                    "role": o.role,
                    "kingdom": o.kingdom,
                    "rank": format!("{:?}", o.rank),
                    "p": o.body.p,
                    "dist": d,
                    "sprayed": sim.now() < o.sprayed_until,
                    "speed": o.body.speed,
                    "react": o.mind.react.as_ref().map(|r| (r.does.clone(), r.at)),
                    "indoor": o.body.indoor.is_some(),
                    "offered_quest": sim.has_offered_quest(o.id),
                })
            })
            .collect();
        let quest = sim.active_quest.as_ref().map(|q| {
            serde_json::json!({
                "kind": format!("{:?}", q.kind),
                "giver_id": q.giver_id,
                "target_agent": q.target_agent,
                "target_point": q.target_point,
                "kingdom": q.kingdom,
                "description": q.description,
                "progress": q.progress,
                "goal": q.goal,
            })
        });
        let focus_actions: Vec<serde_json::Value> = if self.focus.active {
            self.focus
                .actions
                .iter()
                .enumerate()
                .map(|(idx, fa)| {
                    serde_json::json!({
                        "idx": idx,
                        "cmd": format!("{:?}", fa.cmd),
                        "label": fa.label,
                    })
                })
                .collect()
        } else {
            Vec::new()
        };
        let kingdom_cred = pa.kingdom.and_then(|k| sim.cred.get(k).copied());
        let drops: Vec<serde_json::Value> = sim
            .drops
            .iter()
            .filter_map(|dr| {
                let d = sim::geom::dist(pa.body.p, dr.p);
                (d <= 60.0).then(|| serde_json::json!({ "item": dr.item, "kind": format!("{:?}", dr.kind), "p": dr.p, "z": dr.z, "dist": d, "owner": dr.owner, "by": dr.by, "at": dr.at }))
            })
            .collect();
        let gifts: Vec<serde_json::Value> = sim
            .gifts
            .iter()
            .filter_map(|g| sim.agents.get(g.by).map(|a| serde_json::json!({ "by": a.id, "name": a.name, "material": g.material, "from": g.from, "p": a.body.p, "until": g.until })))
            .collect();
        let cred_by_kingdom: Vec<serde_json::Value> = sim
            .discovered_kingdoms
            .iter()
            .map(|&k| serde_json::json!({ "kingdom": k, "name": sim.layer.kingdoms.get(k).map(|x| x.name.as_str()), "cred": sim.cred.get(k).copied().unwrap_or(0) }))
            .collect();
        let ground_z = sim.map.terrain.as_ref().map_or(0.0, |tr| tr.at(pa.body.p));
        let in_burrow = sim.solids.in_burrow(pa.body.p, pa.body.z);
        let nearest_threat_m: Option<f64> = sim
            .agents
            .iter()
            .enumerate()
            .filter(|&(j, o)| {
                j != pi
                    && o.present
                    && !o.sheltered
                    && o.vitals.health > 0.0
                    && o.body.indoor.is_none()
                    && (o.body.t.person
                        || o.role == "dog"
                        || o.role == "cat"
                        || o.body.t.kind.contains("cat")
                        || o.body.t.kind.contains("dog"))
            })
            .map(|(_, o)| sim::geom::dist(pa.body.p, o.body.p))
            .min_by(|a, b| a.total_cmp(b));
        serde_json::json!({
            "t": sim.now(),
            "id": pa.id,
            "pos": pa.body.p,
            "z": pa.body.z,
            "ground_z": ground_z,
            "in_burrow": in_burrow,
            "crouched": self.sneaking,
            "health": pa.vitals.health,
            "defence_ready": sim.now() >= pa.next_defence,
            "discovered_kingdoms": sim.discovered_kingdoms.len(),
            "nearest_threat_m": nearest_threat_m,
            "yaw_deg": yaw_deg,
            "pitch_deg": pitch_deg,
            "cargo": pa.cargo,
            "cargo_kind": format!("{:?}", pa.cargo_kind),
            "cargo_material": pa.cargo_material,
            "home_den": sim.player_home_den,
            "home_den_p": sim.player_home_den.and_then(|di| sim.den_spot(di)),
            "home_den_facing": sim.player_home_den.and_then(|di| sim.layer.dens.get(di)).map(|d| d.facing),
            "home_den_fortify": sim.player_home_den.and_then(|di| sim.den_build.get(di)).map_or(0, sim::kingdom::DenBuild::tier),
            "home_den_build": sim.player_home_den.and_then(|di| sim.den_build.get(di)).map(|b| serde_json::json!({"lined": b.lined, "holes": b.holes.iter().map(|h| h.p).collect::<Vec<_>>(), "entrance_repaired": b.entrance_repaired, "cover": b.cover})),
            "work": pa.work.map(|(w, di, left)| serde_json::json!({"work": format!("{w:?}"), "den": di, "steps_left": left})),
            "home_den_stash": sim.player_home_den.and_then(|di| sim.den_stash.get(di).copied()).unwrap_or(0),
            "focus_actions": focus_actions,
            "kingdom": pa.kingdom,
            "rank": format!("{:?}", pa.rank),
            "tracks_count": sim.tracks.len(),
            "scent_active": self.scent_active,
            "stomp_ready": sim.now() < pa.mind.stomp_until,
            "nav_waypoint": nav_waypoint,
            "prompts": prompts,
            "gaze_prompts": gaze_prompts,
            "quest": quest,
            "vacant_dens": vacant_dens,
            "near_food": near_food,
            "near_animals": near_animals,
            "near_people": near_people,
            "drops": drops,
            "gifts": gifts,
            "cred": kingdom_cred,
            "cred_by_kingdom": cred_by_kingdom,
        })
    }

    pub(crate) fn progress_metrics(&self) -> serde_json::Value {
        let s = &self.rec.sim;
        let p = s.player.and_then(|i| s.agents.get(i));
        let kingdom = p.and_then(|a| a.kingdom);
        let cred = kingdom.and_then(|k| s.cred.get(k).copied()).unwrap_or(0);
        let rank = p.map(|a| format!("{:?}", a.rank)).unwrap_or_else(|| "None".into());
        let pos = p.map(|a| [a.body.p[0], a.body.p[1]]).unwrap_or([0.0, 0.0]);
        let my_raids = kingdom.and_then(|k| s.kingdoms.get(k)).map(|ks| ks.raids + ks.skirmishes).unwrap_or(0);
        let player_leading = p.is_some_and(|a| s.campaigns.iter().any(|c| c.leader == a.id));
        serde_json::json!({
            "pos": pos,
            "hunger": p.map(|a| a.vitals.hunger).unwrap_or(0.0),
            "health": p.map(|a| a.vitals.health).unwrap_or(0.0),
            "home_den_claimed": s.player_home_den.is_some(),
            "dens_discovered": s.discovered_dens.len(),
            "kingdoms_discovered": s.discovered_kingdoms.len(),
            "kingdom": kingdom,
            "rank": rank,
            "cred": cred,
            "active_quest": s.active_quest.is_some(),
            "quests_completed": s.quests_completed,
            "campaigns_active": s.campaigns.len(),
            "player_leading_campaign": player_leading,
            "kingdom_raids": my_raids,
            "dens_captured": s.dens_captured,
            "cred_by_kingdom": s.discovered_kingdoms.iter().map(|&k| serde_json::json!({ "kingdom": k, "cred": s.cred.get(k).copied().unwrap_or(0) })).collect::<Vec<_>>(),
        })
    }

    pub fn wet(&self, base_wet: f64) -> f64 {
        if base_wet > 0.0 {
            base_wet
        } else if self.rec.sim.spec.weather.is_some_and(|w| w.rain) {
            0.8
        } else {
            0.0
        }
    }

    pub fn push_fx(&mut self, fx: ActionFx) {
        if self.fx.len() >= 24 {
            self.fx.remove(0);
        }
        self.fx.push(fx);
    }

    pub fn nearby_vehicle_presence(&self, p: [f64; 2], radius: f64) -> (usize, f64, Option<[f64; 2]>) {
        let t = &self.rec.sim.traffic;
        let r2 = radius * radius;
        let mut count = 0usize;
        let mut nearest = f64::INFINITY;
        let mut nearest_pos = None;
        for v in &t.vehicles {
            let (pos, _) = t.place(v);
            let (dx, dy) = (pos[0] - p[0], pos[1] - p[1]);
            let d2 = dx * dx + dy * dy;
            if d2 <= r2 {
                count += 1;
                let d = d2.sqrt();
                if d < nearest {
                    nearest = d;
                    nearest_pos = Some(pos);
                }
            }
        }
        (count, nearest, nearest_pos)
    }

    pub fn sample_real_wildlife_sound(&self, eye: [f64; 3], seq: u32) -> Option<(&'static str, [f64; 3], f32, f32, bool)> {
        let s = &self.rec.sim;
        let player_id = s.player.map(|i| s.agents[i].id);
        let mut cands: Vec<(&'static str, [f64; 3], f32, f32, bool)> = Vec::new();
        for a in &s.agents {
            if !a.present || a.sheltered || a.body.t.person || a.vitals.health <= 0.0 || Some(a.id) == player_id {
                continue;
            }
            let dx = a.body.p[0] - eye[0];
            let dy = a.body.p[1] - eye[1];
            let d2 = dx * dx + dy * dy;
            if d2 > 38.0 * 38.0 {
                continue;
            }
            let dist = d2.sqrt();
            let k = a.body.t.kind.as_str();
            let hostile = a.mind.react.as_ref().is_some_and(|r| matches!(r.does.as_str(), "chase" | "stalk" | "warn"));
            let (cue, gain_k) = if k.contains("pigeon") {
                ("pigeon_coo", 0.55)
            } else if k.contains("crow") || k.contains("magpie") {
                ("crow_caw", 0.52)
            } else if k.contains("sparrow") || k.contains("bird") {
                (audio::bird_chirp_cue(seq.wrapping_add(a.id)), 0.50)
            } else if k.contains("cat") {
                if !hostile && dist <= 12.0 { ("cat_purr", 0.45) } else { ("meow", 0.48) }
            } else if k.contains("squirrel") {
                if (seq.wrapping_add(a.id)) % 3 == 0 { ("rustle", 0.40) } else { ("squirrel_chatter", 0.48) }
            } else if k.contains("raccoon") {
                if (seq.wrapping_add(a.id)) % 3 == 0 { ("raccoon_chitter", 0.46) } else { ("rustle", 0.36) }
            } else if k.contains("fox") {
                if (seq.wrapping_add(a.id)) % 4 == 0 { ("fox_yip", 0.48) } else { ("rustle", 0.36) }
            } else if k.contains("dog") {
                if (seq.wrapping_add(a.id)) % 5 == 0 { ("bark", 0.46) } else { ("rustle", 0.32) }
            } else if k.contains("badger") || k.contains("hedgehog") || k.contains("skunk") || k.contains("opossum") {
                if dist <= 12.0 && (seq.wrapping_add(a.id)) % 6 == 0 { ("grunt", 0.34) } else { ("rustle", 0.32) }
            } else if k.contains("rat") {
                if (seq.wrapping_add(a.id)) % 3 == 0 { ("chitter", 0.36) } else { ("rustle", 0.32) }
            } else {
                ("rustle", 0.34)
            };
            let pitch = audio::species_pitch(a.body.t.height, false);
            cands.push((cue, [a.body.p[0], a.body.p[1], a.body.z + a.body.t.height * 0.5], gain_k, pitch, a.body.indoor.is_some()));
        }
        for (di, d) in s.layer.dens.iter().enumerate() {
            let spot = s.den_spot(di).unwrap_or(d.p);
            let dx = spot[0] - eye[0];
            let dy = spot[1] - eye[1];
            if dx * dx + dy * dy > 18.0 * 18.0 {
                continue;
            }
            if !sim::kingdom::is_vacant_den(s, di) {
                let gz = s.map.terrain.as_ref().map_or(d.z, |t| t.at(spot));
                cands.push(("rustle", [spot[0], spot[1], gz + 0.2], 0.38, 0.92, false));
            }
        }
        if cands.is_empty() {
            return None;
        }
        let pick = (seq as usize) % cands.len();
        Some(cands[pick])
    }
}

#[allow(clippy::too_many_arguments)]
pub fn prepare(
    map: Arc<map::schema::Map>,
    mut layer: GameLayer,
    files: String,
    saves: &std::path::Path,
    boot: &boot::Boot,
    conditions: &Conditions,
    cam: &Cam,
    d: &PlayDef,
) -> Result<(Play, explore::Explored)> {
    let t = &conditions.time;
    let air = map.season.as_ref().and_then(|s| s.temp_c.get(month(t.year, t.day) - 1).copied());
    let rain = conditions.weather.wet > 0.0;
    if let Some(n) = boot.residents {
        boot::cap_residents(&mut layer, n);
    }
    let kind = boot.kind.clone().unwrap_or_else(|| d.player_kind.clone());
    let age = if kind == sim::mind::traits::PERSON { d.player_age } else { d.player_animal_age };
    let player_name = boot.name.clone().unwrap_or_else(|| d.player_name.clone());
    let fallback_player = Spawn { kind, at: [cam.x, cam.y], age, name: player_name, ..Default::default() };
    let base = boot.scenario()?.unwrap_or_else(|| Spec { start: stamp(t.year, t.day, t.minutes_utc), weather: air.map(|air_c| Weather { air_c, rain }), ..Default::default() });
    let player = base.player.or(Some(fallback_player));
    let preset = boot.preset.map(|p| p.name().to_string()).or(base.preset);
    let spec = Spec { seed: boot.seed.unwrap_or(d.seed), player, preset, ..base };
    let mut explored = explore::Explored::new(map.meta.half_size, d.explore_cell);
    let mut rec = Recorder::of(map, layer, files.clone(), spec)?;
    rec.sim.set_player_identity(boot.name.as_deref(), boot.gender.as_deref());
    rec.sim.watch = true;
    if let Some(pi) = rec.sim.player {
        let pa = &rec.sim.agents[pi];
        if !pa.body.t.person {
            explored.see(pa.body.p, d.explore_m);
            if let Some(k) = pa.kingdom {
                if let Some(seat) = rec.sim.kingdom_den(k) {
                    explored.see(seat, d.explore_m * 0.9);
                }
                for di in 0..rec.sim.layer.dens.len() {
                    if sim::kingdom::den_owner(&rec.sim, di) == Some(k) {
                        if let Some(spot) = rec.sim.den_spot(di) {
                            explored.see(spot, d.explore_m * 0.85);
                        }
                    }
                }
                if matches!(
                    boot.preset,
                    Some(
                        sim::preset::StartPreset::Ruler
                            | sim::preset::StartPreset::WardenRaid
                            | sim::preset::StartPreset::WardenSkirmish
                    )
                ) {
                    for nb in sim::kingdom::neighbors(&rec.sim, k) {
                        if let Some(seat) = rec.sim.kingdom_den(nb) {
                            explored.see(seat, d.explore_m * 0.9);
                        }
                        for di in 0..rec.sim.layer.dens.len() {
                            if sim::kingdom::den_owner(&rec.sim, di) == Some(nb) {
                                if let Some(spot) = rec.sim.den_spot(di) {
                                    explored.see(spot, d.explore_m * 0.7);
                                }
                            }
                        }
                    }
                    for c in &rec.sim.campaigns {
                        if c.player_joined {
                            explored.see(c.objective, d.explore_m);
                        }
                    }
                }
            }
        }
    }
    let speed_mult = d.speeds.get(d.start_speed).copied().unwrap_or(1.0);
    let init_vitals = rec.sim.player.map_or([1.0; 4], |i| {
        let v = &rec.sim.agents[i].vitals;
        [v.health, v.stamina, 1.0 - v.hunger, 1.0 - v.thirst]
    });
    let init_health = init_vitals[0];
    let init_rank = rec.sim.player.map(|i| rec.sim.agents[i].rank);
    let init_quests = rec.sim.quests_completed;
    let init_cred: i32 = (0..rec.sim.kingdoms.len()).map(|k| sim::kingdom::cred_of(&rec.sim, k)).sum();
    let has_save = sim::replay::log::slots(saves).is_ok_and(|s| !s.is_empty());
    let mut play = Play {
        rec,
        files,
        year: t.year,
        zone_min: t.zone_min,
        speed_mult,
        owed: 0.0,
        last_steer: None,
        pending: vec![],
        paused: false,
        pause_sel: 0,
        has_save,
        pause_opened_frame: false,
        sneaking: false,
        sneak_toggled: false,
        last_health: init_health,
        hurt_at: None,
        last_hit_audio_at: -10.0,
        last_warn_audio_at: -10.0,
        hurt_strength: 0.0,
        hurt_from: None,
        hurt_acc: 0.0,
        last_attrition_at: -10.0,
        noise_at: -1.0,
        step_clock: 0.0,
        step_side: false,
        last_mode: None,
        last_vz: 0.0,
        fx: vec![],
        action_flash: None,
        vitals_disp: init_vitals,
        vitals_trail: init_vitals,
        vitals_gain: [0.0; 4],
        vitals_prev: init_vitals,
        observer_subtitle: None,
        spray_victim: None,
        next_heartbeat: 0.0,
        last_rank: init_rank,
        last_quests_completed: init_quests,
        last_cred_total: init_cred,
        skip_before_hour: None,
        skip_flash_until: 0.0,
        celebrate_until: 0.0,
        scent_active: false,
        scent_blend: 0.0,
        trail_blend: 0.0,
        scent_seen_at: f64::MIN,
        sniff_at: f64::MIN,
        jump_buffer_until: 0.0,
        was_sprinting: false,
        party_group: sim::kingdom::PartyGroup::All,
        party_menu_open: false,
        carry_hold_at: None,
        carry_hold_fired: false,
        tactical_flash: None,
        agent_audio_state: std::collections::HashMap::new(),
        foley_beat: std::collections::HashMap::new(),
        audio_seq: 0,
        focus: FocusState::default(),
        last_hud: None,
        ipc_nav_cache: None,
    };
    if let Some(slot) = &boot.load {
        actions::load(&mut play, &mut explored, saves, Some(slot), &d.fog_ext)?;
    }
    Ok((play, explored))
}

pub fn save_session_start(play: &mut Play, explored: &explore::Explored, folder: &std::path::Path, d: &PlayDef) -> Result<()> {
    actions::write_save(play, explored, folder, d)
}

pub fn plugin(app: &mut App) {
    app.add_systems(OnEnter(crate::AppState::Playing), (spawn_readout, overlay::spawn, reach::spawn, crate::stream::vehicle::spawn_beams).run_if(resource_exists::<Play>))
        .add_systems(
            Update,
            (
                actions::keys,
                explore::click,
                step,
                figures::draw,
                figures::traffic,
                crate::stream::vehicle::update_beams,
                figures::things,
                lights,
                overlay::update,
            )
                .chain()
                .after(crate::camera::controls::steer)
                .before(crate::camera::controls::place)
                .run_if(in_state(crate::AppState::Playing))
                .run_if(resource_exists::<Play>),
        )
        .add_systems(
            Update,
            (
                explore::spawn,
                explore::update_fit.before(crate::ui::minimap::follow),
                explore::follow.after(crate::ui::minimap::follow),
                reach::keys,
                reach::draw,
                overlay::cues,
                overlay::kingdom_panel,
                below::draw,
                drops::draw,
                den_mouths::draw,
                tags::tags.after(crate::camera::controls::place),
                figures::self_fade.after(crate::camera::controls::place),
            )
                .run_if(in_state(crate::AppState::Playing))
                .run_if(resource_exists::<Play>),
        );
}

fn spawn_readout(mut commands: Commands) {
    commands.insert_resource(ReadoutHandles);
}

#[allow(clippy::too_many_arguments)]
pub(crate) const NOTICE_ARC_M: f64 = 12.0;
pub(crate) const FOOD_SCENT_M: f64 = 18.0;

pub(crate) fn wary_of(me: &sim::world::Agent, o: &sim::world::Agent) -> Option<f64> {
    let dist = (o.body.p[0] - me.body.p[0]).hypot(o.body.p[1] - me.body.p[1]);
    if dist > NOTICE_ARC_M || o.mind.react.as_ref().is_some_and(|r| r.at == me.id) {
        return None;
    }
    let threat = o.body.t.person
        || o.role == "dog"
        || o.role == "cat"
        || o.body.t.kind == "dog"
        || o.body.t.kind == "cat"
        || (me.kingdom != o.kingdom && o.body.t.mass >= me.body.t.mass * 0.85);
    let aw = o.mind.aware.get(&me.id).copied().unwrap_or(0.0);
    (threat && aw >= 0.42).then_some(aw)
}

pub(crate) fn smelled_food(s: &sim::Sim, me_idx: usize, reach: f64) -> Vec<(f64, [f64; 2], f64)> {
    let me = &s.agents[me_idx];
    let ground = |p: [f64; 2]| s.map.terrain.as_ref().map_or(0.0, |t| t.at(p));
    let mut out: Vec<(f64, [f64; 2], f64)> = s
        .food_things()
        .iter()
        .filter_map(|&ti| {
            let t = &s.things[ti];
            if t.food == 0 || t.indoor != me.body.indoor {
                return None;
            }
            let d2 = (t.p[0] - me.body.p[0]).powi(2) + (t.p[1] - me.body.p[1]).powi(2);
            let td = s.thing_def(ti);
            if d2 > reach * reach || td.food.is_empty() || !me.body.t.diet.iter().any(|x| x == &td.food) {
                return None;
            }
            let gz = ground(t.p);
            let open = s.solids.clear(me.body.p, me.body.z + 1.1, t.p, gz + 1.1, me.body.indoor) > 0.0 || d2 <= 81.0;
            open.then_some((d2, t.p, t.z.max(gz)))
        })
        .collect();
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out
}

const FOLEY_M: f64 = 18.0;
const TRAIL_HOLD: f32 = 0.6;

fn fast_forward_audio(speed: f64) -> bool {
    speed > 4.0
}

fn steer_for_tick(held: Option<([f64; 2], Gait)>, tap: Option<([f64; 2], bool)>, sneaking: bool, scent: bool) -> Option<([f64; 2], Gait)> {
    if let (Some((dir, _)), Some((pressed, run))) = (held, tap) {
        if dir == [0.0, 0.0] {
            let gait = if sneaking { Gait::Sneak } else if run && !scent { Gait::Run } else { Gait::Walk };
            return Some((pressed, gait));
        }
    }
    held
}

#[test]
fn short_direction_taps_last_one_tick_and_yield_to_held_input() {
    let stop = Some(([0.0, 0.0], Gait::Still));
    let held = Some(([0.0, 1.0], Gait::Walk));
    let mut tap = Some(([1.0, 0.0], true));
    assert_eq!(steer_for_tick(None, tap, false, false), None);
    assert_eq!(steer_for_tick(held, tap, false, false), held);
    assert_eq!(steer_for_tick(stop, tap, true, false), Some(([1.0, 0.0], Gait::Sneak)));
    assert_eq!(steer_for_tick(stop, tap, false, true), Some(([1.0, 0.0], Gait::Walk)));
    assert_eq!(steer_for_tick(stop, tap.take(), false, false), Some(([1.0, 0.0], Gait::Run)));
    assert_eq!(steer_for_tick(stop, tap.take(), false, false), stop);
}

fn step(
    time: Res<Time<Real>>,
    defs: Res<Defs>,
    settings: Res<Settings>,
    conditions: Res<Conditions>,
    mut view: ResMut<View>,
    mut play: ResMut<Play>,
    plan: Option<Res<crate::ui::minimap::Plan>>,
    script: Option<Res<crate::script::Script>>,
    mut shown: ResMut<figures::Shown>,
    mut notice: ResMut<hud::Notice>,
    mut sound: MessageWriter<audio::Play>,
) {
    let d = &defs.play;
    let ce = &defs.camera;
    let dt = time.delta_secs_f64().min(0.1);
    let play = &mut *play;
    play.rec.sim.gaze_driven = true;
    let on_foot = view.mode != Mode::Fly && view.cam.top.is_none();
    let player = play.rec.sim.player.map(|i| play.rec.sim.agents[i].id);
    let me_p = play.rec.sim.player.map(|i| &play.rec.sim.agents[i]).filter(|a| a.present).map(|a| a.body.p);
    let want_steer = if let (Some(_me_p), true) = (me_p, on_foot) {
        let (dir, fast) = (view.wish, view.want_run);
        let gait = if play.sneaking {
            Gait::Sneak
        } else if dir == [0.0, 0.0] {
            Gait::Still
        } else if play.scent_active {
            Gait::Sneak
        } else if fast {
            Gait::Run
        } else {
            Gait::Walk
        };
        Some((dir, gait))
    } else if play.last_steer.is_some_and(|(d, _)| d != [0.0, 0.0]) {
        Some(([0.0, 0.0], Gait::Still))
    } else {
        None
    };
    let dt_f = dt as f32;
    let now_real = time.elapsed_secs_f64();
    if play.scent_active {
        play.scent_blend = (play.scent_blend + dt_f / 0.55).min(1.0);
        play.trail_blend = (play.trail_blend + dt_f / 0.55).min(1.0);
        play.scent_seen_at = now_real;
    } else {
        play.scent_blend = (play.scent_blend - dt_f / 2.2).max(0.0);
        if now_real - play.scent_seen_at < d.trail_linger_s {
            let hold = TRAIL_HOLD.min(play.trail_blend);
            play.trail_blend += (hold - play.trail_blend) * (1.0 - (-dt_f / 0.6).exp());
        } else {
            play.trail_blend = (play.trail_blend - dt_f / 2.5).max(0.0);
        }
    }
    play.fx.retain(|f| now_real - f.started < f.duration);
    if play.paused || plan.as_deref().is_some_and(|p| p.big) {
        view.move_tap = None;
        view.sprinting = false;
        view.sneaking = false;
        play.was_sprinting = false;
        return;
    }
    if play.jump_buffer_until > now_real {
        if let Some(pi) = play.rec.sim.player {
            if matches!(play.rec.sim.agents[pi].body.mode, sim::body::Mode::Ground) {
                play.jump_buffer_until = 0.0;
                play.pending.push(Command::Jump);
            }
        }
    }
    let wait_ipc = script.as_deref().is_some_and(crate::script::Script::waiting_ipc_ready);
    if wait_ipc || play.is_stopped() || !on_foot {
        view.move_tap = None;
    }
    if !wait_ipc {
        play.owed += dt * play.speed_mult;
    }
    let tick = play.rec.sim.clock.dt;
    let mut combat_events: Vec<sim::CombatEvent> = Vec::new();
    let mut interaction_events: Vec<sim::world::InteractionEvent> = Vec::new();
    if !wait_ipc && play.owed >= tick {
        let mut cmds = vec![];
        let first_steer = steer_for_tick(want_steer, view.move_tap.take(), play.sneaking, play.scent_active);
        if let Some(steer) = first_steer {
            if play.last_steer != Some(steer) {
                play.last_steer = Some(steer);
                cmds.push(Command::Steer { dir: steer.0, gait: steer.1 });
            }
        }
        if !play.is_observer() {
            if let Some(pi) = play.rec.sim.player {
                let s = &play.rec.sim;
                let gaze = actions::gaze_dir(&view);
                if let Some(di) = s.visible_den_near_gaze(pi, sim::world::DEN_SIGHT_M, gaze) {
                    if !s.is_den_discovered(di) && !cmds.contains(&Command::DiscoverDen(di)) && !play.pending.contains(&Command::DiscoverDen(di)) {
                        cmds.push(Command::DiscoverDen(di));
                    }
                }
            }
        }
        cmds.append(&mut play.pending);
        let mut n = 0;
        while play.owed >= tick && n < d.max_ticks {
            if play.owed - tick < tick || n + 1 == d.max_ticks {
                shown.before_tick(&play.rec.sim);
            }
            if n == 1 && first_steer != want_steer {
                if let Some((dir, gait)) = want_steer {
                    play.last_steer = want_steer;
                    cmds.push(Command::Steer { dir, gait });
                }
            }
            play.rec.step(&cmds);
            cmds.clear();
            combat_events.extend(play.rec.sim.drain_combat_events());
            interaction_events.extend(play.rec.sim.drain_interaction_events());
            play.owed -= tick;
            n += 1;
        }
        if n == d.max_ticks {
            play.owed = 0.0;
        }
        if !play.is_observer() && !interaction_events.is_empty() {
            for ev in interaction_events {
                let ev_pos = ev
                    .target_id
                    .and_then(|tid| play.rec.sim.agents.iter().find(|ag| ag.id == tid && ag.present))
                    .map(|ag| [ag.body.p[0], ag.body.p[1], ag.body.z + d.cue_lift + 0.15])
                    .or_else(|| {
                        ev.den_idx
                            .and_then(|di| play.rec.sim.den_spot(di).map(|sp| (sp, play.rec.sim.layer.dens.get(di).map_or(0.0, |dn| dn.z))))
                            .map(|(sp, z)| [sp[0], sp[1], z + d.cue_lift + 0.15])
                    });
                let delta = ev.trust_after - ev.trust_before;
                match ev.kind {
                    sim::world::InteractionKind::DenDiscovered => {
                        if ev.cue == "dig" && !ev.subtitle.is_empty() {
                            play.observer_subtitle = Some((ev.subtitle.clone(), crate::ui::COL_ACCENT, now_real + 4.6));
                        } else if !ev.subtitle.is_empty() {
                            *notice = hud::Notice::ok(ev.subtitle.clone(), now_real + 3.6);
                        }
                        if let Some(p) = ev_pos {
                            play.push_fx(ActionFx { p, yaw: f64::NAN, kind: FxKind::DualRing, started: now_real, duration: 0.9, max_radius: 2.2, colour: [228, 178, 92] });
                        }
                        sound.write(audio::Play::ui_soft("ui_open", 0.22).with_pitch(0.85));
                    }
                    sim::world::InteractionKind::Stashed => {
                        if !ev.subtitle.is_empty() {
                            *notice = hud::Notice::ok(ev.subtitle.clone(), now_real + 3.4);
                        }
                        if let Some(p) = ev_pos {
                            play.push_fx(ActionFx { p, yaw: f64::NAN, kind: FxKind::DualRing, started: now_real, duration: 0.72, max_radius: 1.8, colour: d.cue_scent_food });
                        }
                        sound.write(audio::Play::ui_soft("rustle", 0.45));
                    }
                    sim::world::InteractionKind::KingdomDiscovered => {
                        if !ev.subtitle.is_empty() {
                            *notice = hud::Notice::ok(ev.subtitle.clone(), now_real + defs.ui.notice_s.max(5.0));
                        }
                        if let Some(p) = ev_pos {
                            play.push_fx(ActionFx { p, yaw: f64::NAN, kind: FxKind::DualRing, started: now_real, duration: 0.95, max_radius: 2.6, colour: d.cue_den_ally });
                        }
                        sound.write(audio::Play::ui("rank_up"));
                        if !ev.cue.is_empty() {
                            sound.write(audio::Play::world(&ev.cue, 0.52));
                        }
                    }
                    sim::world::InteractionKind::QuestOffered => {
                        if !ev.subtitle.is_empty() {
                            play.observer_subtitle = Some((ev.subtitle.clone(), crate::ui::COL_ACCENT, now_real + 4.8));
                        }
                        if !ev.cue.is_empty() {
                            sound.write(audio::Play::world(&ev.cue, 0.52));
                        }
                        if let Some(p) = ev_pos {
                            play.push_fx(ActionFx { p, yaw: f64::NAN, kind: FxKind::Ring, started: now_real, duration: 0.8, max_radius: 1.8, colour: d.cue_den_ally });
                        }
                    }
                    sim::world::InteractionKind::QuestAccepted => {
                        if !ev.subtitle.is_empty() {
                            play.observer_subtitle = Some((ev.subtitle.clone(), crate::ui::COL_ACCENT, now_real + 4.4));
                        }
                        if let Some(p) = ev_pos {
                            play.push_fx(ActionFx { p, yaw: f64::NAN, kind: FxKind::DualRing, started: now_real, duration: 0.8, max_radius: 2.2, colour: d.cue_den_ally });
                        }
                        sound.write(audio::Play::ui("ui_quest"));
                    }
                    sim::world::InteractionKind::QuestCompleted => {
                        let sub_line = if ev.subtitle.is_empty() {
                            "Quest completed".to_string()
                        } else {
                            ev.subtitle.clone()
                        };
                        *notice = hud::Notice::ok(sub_line, now_real + defs.ui.notice_s.max(5.0));
                        if let Some(p) = ev_pos {
                            play.push_fx(ActionFx { p, yaw: f64::NAN, kind: FxKind::DualRing, started: now_real, duration: 0.9, max_radius: 2.5, colour: d.cue_track_ally });
                        }
                        sound.write(audio::Play::ui("ui_quest"));
                    }
                    sim::world::InteractionKind::Gift => {
                        if !ev.subtitle.is_empty() {
                            play.observer_subtitle = Some((ev.subtitle.clone(), crate::ui::COL_OK, now_real + 6.0));
                        }
                        if let Some(p) = ev_pos {
                            play.push_fx(ActionFx { p, yaw: f64::NAN, kind: FxKind::Ring, started: now_real, duration: 0.8, max_radius: 1.4, colour: d.cue_track_ally });
                        }
                        sound.write(audio::Play::world("rustle", 0.45));
                    }
                    sim::world::InteractionKind::Sprayed => {
                        play.spray_victim = ev.target_id.map(|t| (t, now_real));
                        let seen = ev_pos.is_some_and(|p| in_view(&play.rec.sim, &view.cam, ce, p));
                        if !seen && !ev.subtitle.is_empty() {
                            play.observer_subtitle = Some((ev.subtitle.clone(), crate::ui::COL_OK, now_real + 4.2));
                        }
                    }
                    sim::world::InteractionKind::OfferFood | sim::world::InteractionKind::Greet => {
                        let col = if delta > 0.005 { crate::ui::COL_OK } else if delta < -0.005 { crate::ui::COL_WARN } else { crate::ui::COL_ACCENT };
                        if !ev.subtitle.is_empty() {
                            play.observer_subtitle = Some((ev.subtitle.clone(), col, now_real + 4.2));
                        }
                        if delta > 0.005 {
                            if let Some(p) = ev_pos {
                                play.push_fx(ActionFx { p, yaw: f64::NAN, kind: FxKind::Ring, started: now_real, duration: 0.65, max_radius: 1.6, colour: d.cue_track_ally });
                            }
                        }
                        if !ev.cue.is_empty() {
                            let gain = if ev.kind == sim::world::InteractionKind::OfferFood { 0.62 } else { 0.50 };
                            sound.write(audio::Play::world(&ev.cue, gain));
                        }
                    }
                }
            }
        }
        if let Some(before_h) = play.skip_before_hour.take() {
            let after_h = play.sim_hour();
            let clock = hud::format_hour(play.local_hour());
            let moved = ((after_h - before_h).rem_euclid(24.0)) > 0.05;
            let at_den = play.rec.sim.player.is_some_and(|i| sim::kingdom::at_friendly_den(&play.rec.sim, i));
            let msg = if at_den {
                format!("Rested until {clock}")
            } else if moved {
                format!("Skipped ahead to {clock}")
            } else {
                format!("Time is {clock}")
            };
            *notice = hud::Notice::ok(msg, now_real + defs.ui.notice_s);
            view.kick(0.0, 0.5, 0.0, -1.6, 0.0);
        }
    }
    let running_clock = !play.is_stopped();
    let wet = play.wet(conditions.weather.wet);
    let target = on_foot.then_some(player).flatten();
    let mut listener_indoor: Option<usize> = None;
    view.sprinting = false;
    view.sneaking = target == player && play.sneaking && running_clock;
    if let Some(a) = target.and_then(|id| play.rec.sim.agents.iter().find(|a| a.present && a.id == id)) {
        let b = &a.body;
        listener_indoor = b.indoor;
        view.sprinting = running_clock && b.gait == Gait::Run && b.speed > 0.5;
        if view.sprinting && !play.was_sprinting && target == player {
            view.kick(0.0, 0.35, 0.0, 1.35, -0.014);
            sound.write(audio::Play::world("sprint_whoosh", 0.34).with_pitch(audio::species_pitch(b.t.height, false)));
        }
        play.was_sprinting = view.sprinting;
        let target_exertion = if running_clock {
            let fatigue = (1.0 - a.vitals.stamina).clamp(0.0, 1.0);
            let hurt = (1.0 - a.vitals.health).clamp(0.0, 1.0);
            (fatigue * 0.85 + hurt * 0.45 + if view.sprinting { 0.35 } else { 0.0 }).clamp(0.0, 1.0)
        } else {
            0.0
        };
        view.impulse.exertion = smooth(view.impulse.exertion, target_exertion, 0.45, dt);
        let sneak_k = if target == player && play.sneaking { 0.72 } else { 1.0 };
        let min_eye = ce.min_eye * if target == player && play.sneaking { 0.72 } else { 1.0 };
        shown.ensure_surfaces(&play.rec.sim.map);
        let feet_z = b.z + shown.ground_delta(&play.rec.sim, b, b.p, b.z);
        let g_feet = play.rec.sim.solids.ground(b.p);
        let burrow_pivot = [b.p[0], b.p[1], feet_z + b.t.height * 0.5 + crate::camera::controls::BURROW_PIVOT_LIFT_M];
        let den_room = below::den_room_at(&play.rec.sim.solids, &defs.below, b.p, feet_z)
            .filter(|room| room.holds(burrow_pivot, -BURROW_CAM_INSET_M) || (view.burrow_cam && burrow_pivot[2] < g_feet - BURROW_CAM_KEEP_M));
        let boom_feet = if den_room.is_none() && view.mode == Mode::Third && play.rec.sim.solids.in_burrow(b.p, b.z) { feet_z.max(g_feet - BURROW_BOOM_SINK_M) } else { feet_z };
        let target_z = if view.mode == Mode::Third {
            let third_sneak = if target == player && play.sneaking { 0.85 } else { 1.0 };
            boom_feet + (b.t.height * 1.45 + 0.25).clamp(min_eye, ce.eye * 1.15) * third_sneak
        } else {
            feet_z + (b.t.height * ce.eye_ratio * sneak_k).clamp(min_eye, ce.eye)
        };
        let min_scale = if view.mode == Mode::Third { 0.52 } else { 0.40 };
        let target_scale = (b.t.height / ce.eye.max(f64::EPSILON)).sqrt().clamp(min_scale, 1.0);
        view.anchor = Some([b.p[0], b.p[1], target_z]);
        view.body = Some([b.p[0], b.p[1], feet_z + b.t.height * 0.5]);
        view.body_contact = Vec4::new(b.yaw.cos() as f32, -b.yaw.sin() as f32, b.t.length as f32, b.t.height as f32);
        view.body_reach = shown.reach(a.id).unwrap_or(b.t.length * 0.5);
        view.body_work = (a.work.is_some() || a.action_since(play.rec.sim.now()).is_some_and(|(pose, _)| pose == "dig")).then_some(b.yaw);
        let exit_dir = den_room
            .as_ref()
            .filter(|room| room.r > 0.0)
            .map_or([b.yaw.cos(), b.yaw.sin()], |room| room.f);
        view.exit_yaw_deg = Some(crate::camera::bearing(exit_dir[0].atan2(exit_dir[1]).to_degrees()));
        view.in_burrow = play.rec.sim.solids.in_burrow(b.p, b.z) && b.z < g_feet - 0.36;
        view.den_room = den_room;
        let jump = (b.p[0] - view.cam.x).hypot(b.p[1] - view.cam.y);
        if jump > ce.snap_m || !view.cam.absolute {
            view.cam.x = b.p[0];
            view.cam.y = b.p[1];
            view.cam.z = target_z;
            view.follow_scale = target_scale;
            view.snapped = true;
        } else {
            let follow_tau = if view.mode == Mode::Third && view.sprinting { ce.follow_smooth_s * 1.45 } else { ce.follow_smooth_s };
            view.cam.x = smooth(view.cam.x, b.p[0], follow_tau, dt);
            view.cam.y = smooth(view.cam.y, b.p[1], follow_tau, dt);
            view.cam.z = smooth(view.cam.z, target_z, ce.follow_smooth_s, dt);
            view.follow_scale = smooth(view.follow_scale, target_scale, 0.15, dt);
        }
        view.cam.ground = play.rec.sim.map.terrain.as_ref().map_or(0.0, |t| t.at([view.cam.x, view.cam.y]));
        view.cam.absolute = true;
        let gait = b.gait.name();
        let size_k = (b.t.height / ce.eye.max(f64::EPSILON)).clamp(0.4, 1.0);
        let interval = defs.audio.step_interval_s.get(gait).copied().unwrap_or(0.45) * (0.72 + 0.28 * size_k);
        let moving_fp = settings.head_bob && running_clock && view.mode == Mode::Walk && b.speed > 0.25 && b.mode == sim::body::Mode::Ground;
        if moving_fp {
            let cadence_hz = 1.0 / interval.max(0.15);
            view.bob_phase = (view.bob_phase + dt * std::f64::consts::TAU * cadence_hz).rem_euclid(std::f64::consts::TAU);
            let amp_target = (0.018 * target_scale * if b.gait == Gait::Run { 1.35 } else if b.gait == Gait::Sneak { 0.5 } else { 1.0 }).min(0.028);
            view.bob_amp = smooth(view.bob_amp, amp_target, 0.10, dt);
        } else {
            view.bob_amp = smooth(view.bob_amp, 0.0, 0.12, dt);
        }
        if b.mode == sim::body::Mode::Air {
            play.last_vz = play.last_vz.min(b.vz);
        }
        let landed_impact = if running_clock {
            match (play.last_mode, b.mode) {
                (Some(sim::body::Mode::Air), sim::body::Mode::Ground | sim::body::Mode::Recover { .. }) => {
                    let impact = ((-play.last_vz - 1.0) / 5.5).clamp(0.0, 1.0);
                    let cue = if wet > 0.25 { "step_wet" } else { "land" };
                    let gain = (0.58 + 0.42 * impact) as f32;
                    let pitch = (audio::species_pitch(b.t.height, false) * (1.06 - 0.18 * impact) as f32).clamp(0.65, 1.5);
                    sound.write(audio::Play::world(cue, gain).with_pitch(pitch));
                    let recover_extra = if matches!(b.mode, sim::body::Mode::Recover { .. }) { 0.22 } else { 0.0 };
                    let dip = -((0.04 + 0.075 * impact + recover_extra * 0.14) * target_scale).min(0.115);
                    view.kick((impact * 0.30 + recover_extra).min(0.6), -(0.6 + 1.8 * impact) * target_scale, 0.0, 0.0, dip);
                    play.last_vz = 0.0;
                    (impact > 0.22 || recover_extra > 0.0).then_some((b.p, b.z, d.cue_use, 0.45 + 0.55 * impact as f32, FxKind::Ring))
                }
                (Some(sim::body::Mode::Air), sim::body::Mode::Swim) => {
                    let impact = ((-play.last_vz - 1.0) / 5.5).clamp(0.0, 1.0);
                    sound.write(audio::Play::world("splash", (0.75 + 0.25 * impact) as f32));
                    view.kick(0.18 + impact * 0.22, -1.2 * target_scale, 0.0, 0.0, -(0.08 * target_scale).min(0.09));
                    play.last_vz = 0.0;
                    Some((b.p, b.z, [120, 195, 240], 1.25, FxKind::DualRing))
                }
                (Some(sim::body::Mode::Ground), sim::body::Mode::Swim) => {
                    sound.write(audio::Play::world("splash", 0.58));
                    view.kick(0.08, -0.5 * target_scale, 0.0, 0.0, -(0.03 * target_scale));
                    Some((b.p, b.z, [120, 195, 240], 0.90, FxKind::DualRing))
                }
                (Some(sim::body::Mode::Ground | sim::body::Mode::Climb { .. }), sim::body::Mode::Air) if b.vz > 0.2 => {
                    let pitch = audio::species_pitch(b.t.height, false);
                    sound.write(audio::Play::world("jump", 0.78).with_pitch(pitch));
                    view.kick(0.0, 0.9 * target_scale.max(0.55), 0.0, 0.75, 0.032 * target_scale.max(0.5));
                    Some((b.p, b.z, d.cue_use, (0.55 * target_scale as f32).max(0.32), FxKind::Ring))
                }
                (Some(prev), sim::body::Mode::Climb { .. }) if !matches!(prev, sim::body::Mode::Climb { .. }) => {
                    let pitch = audio::species_pitch(b.t.height, false);
                    sound.write(audio::Play::world("climb", 0.62).with_pitch(pitch));
                    view.kick(0.0, 1.1, 0.0, 0.0, 0.015);
                    None
                }
                (Some(prev), sim::body::Mode::Recover { .. }) if !matches!(prev, sim::body::Mode::Recover { .. }) => {
                    sound.write(audio::Play::world("land", 0.85).with_pitch(0.82));
                    view.kick(0.28, -1.5, 0.0, 0.0, -(0.06 * target_scale));
                    Some((b.p, b.z, d.cue_use, 0.7, FxKind::Ring))
                }
                _ => {
                    if !matches!(b.mode, sim::body::Mode::Air) {
                        play.last_vz = 0.0;
                    }
                    None
                }
            }
        } else {
            if !matches!(b.mode, sim::body::Mode::Air) {
                play.last_vz = 0.0;
            }
            None
        };
        if running_clock && b.indoor.is_none() {
            let (_, vdist, _) = play.nearby_vehicle_presence(b.p, 6.0);
            if vdist < 5.5 {
                let k = (1.0 - vdist / 5.5).powi(2);
                view.impulse.trauma = view.impulse.trauma.max(0.14 * k);
            }
        }
        play.last_mode = Some(b.mode);
        let stepping = running_clock && b.speed > 0.1 && matches!(b.mode, sim::body::Mode::Ground | sim::body::Mode::Swim | sim::body::Mode::Climb { .. });
        if audio::step_cadence(&mut play.step_clock, dt, interval, stepping) {
            play.step_side = !play.step_side;
            let pan = if play.step_side { 0.07 } else { -0.07 };
            let gain = defs.audio.step_gain.get(gait).copied().unwrap_or(0.5) * (0.55 + 0.45 * size_k as f32);
            let surf = play.rec.sim.senses.surfaces.at(b.p);
            let cue = audio::step_cue(surf, b.indoor.is_some(), b.mode, wet);
            let gait_pitch = match b.gait {
                Gait::Run => 1.07,
                Gait::Sneak => 0.90,
                _ => 1.0,
            };
            let pitch = (audio::species_pitch(b.t.height, false) * gait_pitch).clamp(0.65, 1.6);
            sound.write(audio::Play::world_spatial(cue, gain, pan, b.gait == Gait::Sneak).with_pitch(pitch));
            if b.gait == Gait::Run && b.mode == sim::body::Mode::Ground && view.mode == Mode::Walk {
                view.kick(0.0, -0.15 * target_scale, if play.step_side { 0.18 } else { -0.18 }, 0.0, -0.009 * target_scale);
            }
        }
        if let Some((lp, lz, col, rad, kind)) = landed_impact {
            play.push_fx(ActionFx {
                p: [lp[0], lp[1], lz + d.cue_lift],
                yaw: f64::NAN,
                kind,
                started: now_real,
                duration: if kind == FxKind::DualRing { 0.56 } else { 0.36 },
                max_radius: rad,
                colour: col,
            });
        }
    } else {
        view.anchor = None;
        view.body = None;
        view.in_burrow = false;
        view.den_room = None;
        view.exit_yaw_deg = None;
        play.last_mode = None;
        play.last_vz = 0.0;
        play.step_clock = 0.0;
        play.was_sprinting = false;
    }
    let eye = view.cam.eye(ce.top_height);
    if target.is_none() {
        listener_indoor = audio::building_at(&play.rec.sim.map, eye);
    }
    let player_idx = play.rec.sim.player;
    let mut event_fx: Vec<ActionFx> = Vec::new();
    for ev in combat_events {
        let is_player_attacker = player_idx == Some(ev.attacker);
        let is_player_target = player_idx.is_some() && ev.target == player_idx;
        let dx = ev.pos[0] - eye[0];
        let dy = ev.pos[1] - eye[1];
        let dz = ev.z - eye[2];
        let dist = (dx * dx + dy * dy + dz * dz).sqrt();
        let gain = if is_player_attacker || is_player_target {
            0.92
        } else {
            audio::attenuation(dist, defs.audio.ref_dist_m, defs.audio.hearing_m)
        };
        let pan = if is_player_attacker && ev.target.is_none() {
            0.0
        } else {
            audio::stereo_pan([ev.pos[0], ev.pos[1], ev.z], eye, view.cam.yaw)
        };
        let attacker = play.rec.sim.agents.get(ev.attacker);
        let target_agent = ev.target.and_then(|ti| play.rec.sim.agents.get(ti));
        let yaw = attacker.map_or(0.0, |a| a.body.yaw);
        match ev.kind {
            sim::CombatEventKind::Hit => {
                play.audio_seq = play.audio_seq.wrapping_add(1);
                let jitter = ((play.audio_seq % 9) as f32 - 4.0) * 0.035;
                if gain > 0.02 && (now_real - play.last_hit_audio_at >= 0.95) {
                    play.last_hit_audio_at = now_real;
                    let pitch = (attacker.map_or(1.0, |a| audio::species_pitch(a.body.t.height, true)) + jitter).clamp(0.70, 1.38);
                    sound.write(audio::Play::world_spatial("swipe_hit", (gain * 0.62).clamp(0.0, 0.68), pan, false).with_pitch(pitch));
                }
                event_fx.push(ActionFx {
                    p: [ev.pos[0], ev.pos[1], ev.z],
                    yaw,
                    kind: FxKind::Slash,
                    started: now_real,
                    duration: 0.28,
                    max_radius: 1.35,
                    colour: d.cue_strike,
                });
                event_fx.push(ActionFx {
                    p: [ev.pos[0], ev.pos[1], ev.z],
                    yaw: f64::NAN,
                    kind: FxKind::Burst,
                    started: now_real,
                    duration: 0.32,
                    max_radius: 0.38,
                    colour: d.contact_dust,
                });
                if is_player_attacker {
                    view.kick(0.24, 1.3, 2.2, 1.4, -0.015);
                }
                if is_player_target {
                    let recent_hurt = play.hurt_at.is_some_and(|t| now_real - t < 1.6);
                    play.hurt_at = Some(now_real);
                    play.hurt_strength = 0.85;
                    play.hurt_from = attacker.map(|a| a.body.p);
                    if !recent_hurt {
                        sound.write(audio::Play::world("hurt", 0.56).with_pitch((1.0 - jitter * 1.1).clamp(0.80, 1.20)));
                    }
                    let sign = if pan >= 0.0 { -1.0 } else { 1.0 };
                    view.kick(0.62, -1.6, sign * 2.4, 1.8, -0.035);
                }
            }
            sim::CombatEventKind::Whiff => {
                if is_player_attacker || dist < 12.0 {
                    let g = if is_player_attacker { 0.42 } else { gain * 0.45 };
                    sound.write(audio::Play::world_spatial("sprint_whoosh", g, pan, false).with_pitch(1.48));
                }
                if is_player_attacker {
                    view.kick(0.05, 0.45, 0.9, 0.5, 0.0);
                }
            }
            sim::CombatEventKind::Stun => {
                let is_spray = target_agent.is_some_and(|t| t.body.t.defence == "spray");
                if gain > 0.02 {
                    sound.write(audio::Play::world_spatial(if is_spray { "skunk_spray" } else { "grunt" }, gain, pan, false));
                }
                if !is_spray {
                    event_fx.push(ActionFx {
                        p: [ev.pos[0], ev.pos[1], ev.z],
                        yaw,
                        kind: FxKind::Burst,
                        started: now_real,
                        duration: 0.55,
                        max_radius: 1.4,
                        colour: d.cue_dropped,
                    });
                }
                if is_player_attacker || is_player_target {
                    view.kick(0.42, -1.4, 2.0, 1.6, -0.03);
                }
            }
            sim::CombatEventKind::Warn => {
                let cue = attacker.map_or("growl", |a| audio::species_threat_cue(&a.body.t.kind));
                let pitch = attacker.map_or(1.0, |a| audio::threat_pitch(&a.body.t.kind, a.body.t.height));
                if is_player_attacker {
                    play.last_warn_audio_at = now_real;
                    sound.write(audio::Play::world_spatial(cue, 0.9, pan, false).with_pitch(pitch).with_duck(0.6));
                } else if gain > 0.02 && (now_real - play.last_warn_audio_at >= 2.8) {
                    play.last_warn_audio_at = now_real;
                    sound.write(audio::Play::world_spatial(cue, (gain * 0.75).clamp(0.0, 0.78), pan, false).with_pitch(pitch));
                }
                if is_player_attacker {
                    view.kick(0.18, -0.8, -1.2, 1.2, -0.01);
                }
            }
            sim::CombatEventKind::Flee => {
                event_fx.push(ActionFx {
                    p: [ev.pos[0], ev.pos[1], ev.z - 0.15],
                    yaw: f64::NAN,
                    kind: FxKind::Burst,
                    started: now_real,
                    duration: 0.45,
                    max_radius: 0.55,
                    colour: d.contact_dust,
                });
                if gain > 0.02 {
                    let can_fly = target_agent.is_some_and(|t| t.body.t.can_fly);
                    let cue = if can_fly { "wing_flap" } else { "rustle" };
                    sound.write(audio::Play::world_spatial(cue, (gain * 0.85).min(0.9), pan, false));
                }
            }
        }
    }
    for fx in event_fx {
        play.push_fx(fx);
    }
    if running_clock {
        let now_sim = play.rec.sim.now();
        let mut foley: Vec<FoleyBeat> = Vec::new();
        for a in &play.rec.sim.agents {
            if !a.present || a.sheltered {
                continue;
            }
            let Some((pose, since)) = a.action_since(now_sim) else {
                play.foley_beat.remove(&a.id);
                continue;
            };
            let Some(f) = defs.audio.foley.get(pose) else { continue };
            let beat = ((now_sim - since) / f.every_s.max(0.05)).floor() as i64;
            if play.foley_beat.insert(a.id, (since.to_bits(), beat)) == Some((since.to_bits(), beat)) {
                continue;
            }
            let fwd = [a.body.yaw.cos(), a.body.yaw.sin()];
            let paws = [a.body.p[0] + fwd[0] * a.body.t.length * 0.55, a.body.p[1] + fwd[1] * a.body.t.length * 0.55];
            let pos = [paws[0], paws[1], a.body.z + 0.1];
            let dist = ((pos[0] - eye[0]).powi(2) + (pos[1] - eye[1]).powi(2) + (pos[2] - eye[2]).powi(2)).sqrt();
            if dist > FOLEY_M || fast_forward_audio(play.speed_mult) {
                continue;
            }
            let floor = if play.rec.sim.solids.in_burrow(a.body.p, a.body.z) { a.body.z } else { play.rec.sim.solids.ground(paws).max(a.body.z - 0.1) };
            foley.push((f.cue.as_str(), pos, (1.0 - 0.12 * ((beat % 3) as f32)).max(0.7), a.body.indoor != listener_indoor, paws, (pose == "dig").then_some((a.body.yaw, floor))));
        }
        for (cue, pos, scale, cross, paws, dig) in foley {
            let dist = ((pos[0] - eye[0]).powi(2) + (pos[1] - eye[1]).powi(2) + (pos[2] - eye[2]).powi(2)).sqrt();
            let muffle = if cross { defs.audio.ambient.indoor_gain } else { 1.0 };
            let gain = (audio::attenuation(dist, defs.audio.ref_dist_m, FOLEY_M) * scale * muffle).clamp(0.0, 0.95);
            play.audio_seq = play.audio_seq.wrapping_add(1);
            let pitch = 1.0 + ((play.audio_seq % 7) as f32 - 3.0) * 0.03;
            if gain > 0.02 {
                let pan = audio::stereo_pan(pos, eye, view.cam.yaw);
                sound.write(audio::Play::world_spatial(cue, gain, pan, cross).with_pitch(pitch));
            }
            if let (Some((yaw, floor)), false) = (dig, cross) {
                play.push_fx(ActionFx {
                    p: [paws[0], paws[1], floor + 0.03],
                    yaw,
                    kind: FxKind::Soil,
                    started: now_real,
                    duration: 0.8,
                    max_radius: 0.7,
                    colour: d.dig_dust,
                });
            }
        }
        let mut transitions: Vec<(&'static str, [f64; 3], f32, bool)> = Vec::new();
        for a in &play.rec.sim.agents {
            if !a.present || a.vitals.health <= 0.0 {
                continue;
            }
            let dx = a.body.p[0] - eye[0];
            let dy = a.body.p[1] - eye[1];
            let d2 = dx * dx + dy * dy;
            if d2 > 30.0 * 30.0 {
                play.agent_audio_state.remove(&a.id);
                continue;
            }
            let cur_air = matches!(a.body.mode, sim::body::Mode::Air);
            let cur_state = (a.body.indoor, cur_air);
            if let Some((prev_indoor, prev_air)) = play.agent_audio_state.insert(a.id, cur_state) {
                if prev_indoor != a.body.indoor {
                    let b_idx = a.body.indoor.or(prev_indoor);
                    let near_flap = b_idx
                        .and_then(|bi| play.rec.sim.map.buildings.get(bi))
                        .is_some_and(|b| {
                            b.elements.iter().any(|el| {
                                el.kind == "cat_flap" && (el.p[0] - a.body.p[0]).hypot(el.p[1] - a.body.p[1]) <= 2.8
                            })
                        });
                    let cue = if near_flap { "cat_flap" } else { "door_creak" };
                    let cross = a.body.indoor != listener_indoor && prev_indoor != listener_indoor;
                    transitions.push((cue, [a.body.p[0], a.body.p[1], a.body.z + 0.8], 0.72, cross));
                }
                if a.body.t.can_fly && !prev_air && cur_air {
                    let cross = a.body.indoor != listener_indoor;
                    transitions.push(("wing_flap", [a.body.p[0], a.body.p[1], a.body.z + 0.5], 0.78, cross));
                }
            }
        }
        for (cue, pos, scale, cross) in transitions {
            let dist = ((pos[0] - eye[0]).powi(2) + (pos[1] - eye[1]).powi(2) + (pos[2] - eye[2]).powi(2)).sqrt();
            let muffle = if cross { defs.audio.ambient.indoor_gain } else { 1.0 };
            let gain = (audio::attenuation(dist, defs.audio.ref_dist_m, 30.0) * scale * muffle).clamp(0.0, 0.9);
            if gain > 0.02 {
                let pan = audio::stereo_pan(pos, eye, view.cam.yaw);
                sound.write(audio::Play::world_spatial(cue, gain, pan, cross || dist > 18.0));
            }
        }
    }
    let max_world_hearing = defs.audio.hearing_m * 1.65;
    let max_world_hearing2 = max_world_hearing * max_world_hearing;
    let fast_forward = fast_forward_audio(play.speed_mult);
    let mut latest = play.noise_at;
    let mut noise_fx: Vec<ActionFx> = Vec::new();
    for noise in play.rec.sim.noises.iter().rev() {
        if noise.t <= play.noise_at {
            break;
        }
        let is_car_horn = noise.by == u32::MAX && noise.cue.is_empty();
        if noise.cue.is_empty() && !is_car_horn {
            continue;
        }
        latest = latest.max(noise.t);
        let is_step = noise.cue == "step";
        if (is_step && fast_forward) || ((is_step || noise.cue == "hiss") && target == Some(noise.by)) {
            continue;
        }
        if fast_forward && noise.cue == "chatter" {
            continue;
        }
        let dx = noise.p[0] - eye[0];
        let dy = noise.p[1] - eye[1];
        let h2 = dx * dx + dy * dy;
        let max_h2 = if is_step { 14.0 * 14.0 } else { max_world_hearing2 };
        if h2 >= max_h2 {
            continue;
        }
        let listener_underground = view.in_burrow || (view.cam.top.is_none() && eye[2] < view.cam.ground - 0.5);
        let nz = play.rec.sim.map.terrain.as_ref().map_or(0.0, |t| t.at(noise.p));
        let emitter_opt = (!is_car_horn).then(|| play.rec.sim.agents.iter().find(|a| a.id == noise.by)).flatten();
        let noise_z = emitter_opt.map_or(nz, |a| a.body.z);
        let noise_underground = play.rec.sim.solids.in_burrow(noise.p, noise_z) || noise_z < nz - 0.4;
        let under_cross = listener_underground != noise_underground;
        let dz = noise_z - eye[2];
        let dist = (h2 + dz * dz).sqrt();
        let db_k = audio::db_scale(noise.db);
        let hearing = if is_step { 14.0 } else { defs.audio.hearing_m * db_k };
        let cross_boundary = noise.indoor != listener_indoor || under_cross;
        let muffle = if under_cross {
            0.10
        } else if noise.indoor != listener_indoor {
            defs.audio.ambient.indoor_gain
        } else {
            1.0
        };
        let ff_scale = if fast_forward { 0.45 } else { 1.0 };
        let scale = if is_step { 0.45 } else { db_k.clamp(0.45, 1.2) as f32 } * ff_scale;
        let gain = (audio::attenuation(dist, defs.audio.ref_dist_m, hearing) * muffle * scale).clamp(0.0, 1.0);
        if gain > 0.01 {
            let emitter = emitter_opt;
            let vocal_cue = noise.cue == "chatter" || noise.cue == "shout" || noise.cue == "hiss" || matches!(noise.kind, sim::world::NoiseKind::Alarm | sim::world::NoiseKind::Call);
            let vocal_or_step = is_step || vocal_cue;
            play.audio_seq = play.audio_seq.wrapping_add(1);
            let cue = if is_car_horn {
                "car_horn"
            } else if is_step {
                let surf = play.rec.sim.senses.surfaces.at(noise.p);
                audio::step_cue(surf, noise.indoor.is_some(), sim::body::Mode::Ground, wet)
            } else if vocal_cue {
                match emitter {
                    Some(a) if a.body.t.person => {
                        if listener_underground && !noise_underground {
                            continue;
                        }
                        if noise.cue == "shout" || noise.cue == "hiss" || matches!(noise.kind, sim::world::NoiseKind::Alarm) {
                            "human_hey"
                        } else {
                            continue;
                        }
                    }
                    Some(a) if a.body.t.kind.contains("sparrow") => audio::bird_chirp_cue(play.audio_seq),
                    Some(a) => audio::species_vocal_cue(&a.body.t.kind, noise.cue),
                    None => noise.cue,
                }
            } else if noise.cue == "rummage" || noise.cue == "lid_clank" {
                let near_kind = play
                    .rec
                    .sim
                    .things
                    .iter()
                    .filter(|t| t.active && t.indoor == noise.indoor)
                    .filter_map(|t| {
                        let d = (t.p[0] - noise.p[0]).hypot(t.p[1] - noise.p[1]);
                        (d <= 2.2).then_some((d, t.kind.as_str()))
                    })
                    .min_by(|x, y| x.0.total_cmp(&y.0))
                    .map(|(_, k)| k);
                match (noise.cue, near_kind) {
                    ("rummage", Some("garden_bed" | "compost" | "shrub_forage")) => "dig_earth",
                    ("lid_clank", Some("home_bin" | "street_bin" | "dumpster" | "kitchen_bin")) => "bin_open",
                    _ => noise.cue,
                }
            } else {
                noise.cue
            };
            let pan = audio::stereo_pan([noise.p[0], noise.p[1], nz], eye, view.cam.yaw);
            let muffled = cross_boundary || dist > hearing * 0.55;
            let pitch = if is_car_horn {
                1.0
            } else if let Some(a) = emitter.filter(|a| a.body.t.person) {
                let s = ((a.seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 40) as f32) / ((1u64 << 24) as f32);
                let age_bias = if a.body.t.age < 16.0 { 0.14 } else if a.body.t.age > 60.0 { -0.06 } else { 0.0 };
                (0.84 + s * 0.28 + age_bias).clamp(0.84, 1.20)
            } else if vocal_or_step {
                let h = emitter.map_or(0.52, |a| a.body.t.height);
                audio::species_pitch(h, noise.kind == sim::world::NoiseKind::Alarm)
            } else {
                1.0
            };
            sound.write(audio::Play::world_spatial(cue, gain, pan, muffled).with_pitch(pitch));
            if noise.cue == "spray" && dist < 24.0 && !cross_boundary {
                let k = (1.0 - dist / 24.0).powi(2);
                view.kick(0.28 * k, -0.8 * k, 0.0, 0.9 * k, -0.018 * k);
                let spray_yaw = noise
                    .yaw
                    .unwrap_or_else(|| emitter.map_or(f64::NAN, |a| a.body.yaw + std::f64::consts::PI));
                let tail_z = emitter.map_or(nz + 0.2, |a| a.body.z + a.body.t.height * 0.55);
                noise_fx.push(ActionFx {
                    p: [noise.p[0], noise.p[1], tail_z],
                    yaw: spray_yaw,
                    kind: FxKind::Spray,
                    started: now_real,
                    duration: 1.5,
                    max_radius: sim::kingdom::def().spray_m as f32,
                    colour: d.spray_mist,
                });
            } else if noise.cue == "skunk_stomp" && dist < 18.0 && !cross_boundary {
                let k = (1.0 - dist / 18.0).powi(2);
                view.kick(0.14 * k, -0.45 * k, 0.0, 0.5 * k, -0.01 * k);
                noise_fx.push(ActionFx {
                    p: [noise.p[0], noise.p[1], nz + d.cue_lift + 0.08],
                    yaw: f64::NAN,
                    kind: FxKind::Burst,
                    started: now_real,
                    duration: 0.40,
                    max_radius: 0.65,
                    colour: [138, 108, 76],
                });
            } else if noise.cue == "bin_crash" && dist < 22.0 && !cross_boundary {
                let k = (1.0 - dist / 22.0).powi(2);
                view.kick(0.38 * k, -1.2 * k, 0.0, 0.8 * k, -0.025 * k);
                noise_fx.push(ActionFx {
                    p: [noise.p[0], noise.p[1], nz + d.cue_lift],
                    yaw: 0.0,
                    kind: FxKind::Ring,
                    started: now_real,
                    duration: 0.55,
                    max_radius: 2.2,
                    colour: d.cue_dropped,
                });
            } else if matches!(noise.kind, sim::world::NoiseKind::Alarm | sim::world::NoiseKind::Call)
                && dist < 34.0
                && !cross_boundary
                && Some(noise.by) != player
            {
                let col = if noise.kind == sim::world::NoiseKind::Alarm {
                    d.cue_strike
                } else {
                    noise.kingdom.map_or([116, 184, 248], |ki| crate::ui::KINGDOM_PALETTE[ki % crate::ui::KINGDOM_PALETTE.len()])
                };
                noise_fx.push(ActionFx {
                    p: [noise.p[0], noise.p[1], nz + d.cue_lift + 0.15],
                    yaw: emitter.map_or(f64::NAN, |a| a.body.yaw),
                    kind: FxKind::DualRing,
                    started: now_real,
                    duration: 0.75,
                    max_radius: 2.6,
                    colour: col,
                });
            }
        }
    }
    play.noise_at = latest;
    for fx in noise_fx {
        play.push_fx(fx);
    }
}

fn lights(
    play: Res<Play>,
    defs: Res<Defs>,
    table: Res<Table>,
    world_gen: Res<crate::WorldGen>,
    mut images: ResMut<Assets<Image>>,
    mut at: Local<Option<(u64, f64, Vec<[i32; 3]>)>>,
) {
    let now = play.rec.sim.now();
    if at.as_ref().is_some_and(|(g, t, _)| *g == world_gen.0 && (now - *t).abs() < defs.play.lights_s) {
        return;
    }
    let pts: Vec<Vec3> = play
        .rec
        .sim
        .lights()
        .iter()
        .filter_map(|l| match l {
            sim::senses::Light::Window { p, z } => Some(to_bevy([p[0], p[1], *z])),
            _ => None,
        })
        .collect();
    let key: Vec<[i32; 3]> = pts
        .iter()
        .map(|v| [(v.x * 4.0).round() as i32, (v.y * 4.0).round() as i32, (v.z * 4.0).round() as i32])
        .collect();
    let unchanged = at.as_ref().is_some_and(|(g, _, prev)| *g == world_gen.0 && *prev == key);
    *at = Some((world_gen.0, now, key));
    if !unchanged {
        let _ = images.insert(table.lit.id(), look::lit_image(&pts));
    }
}
