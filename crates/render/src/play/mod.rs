//! The play layer: the game's sim run live in the window when the map has a game layer
//! (game.json beside it). The player is a body in the sim at the camera's place: the camera's
//! movement each frame is the player's wish (its gait by speed), and the camera then stands where
//! the sim put the body, so walls, fences and climbs are the sim's (in flight the camera is free). A click on the ground sets a
//! goal the player walks to. Keys set the sim's speed (paused to fast) and Tab follows the next
//! animal. Every body the sim shows is drawn by render_figures (built at the detail its distance
//! calls for, its pose stepped at that detail's rate, its shown place smoothed between ticks), the
//! traffic by render_things, the game's things in their state (a lid open, a bin knocked over),
//! and the windows the sim says are lit glow at night (world.wesl). A
//! readout gives the clock, the speed and what the followed body is doing; the HUD (overlay.rs) the
//! player's vitals, prompts and feed; actions.rs the action keys, pause, save and load; boot.rs how
//! the run starts; explore.rs the explored map; reach.rs the reach overlay.
//! Values in defs/render/play.toml.

mod actions;
pub mod below;
pub mod boot;
pub mod explore;
mod figures;
pub mod overlay;
pub mod reach;

use crate::audio;
use crate::camera::controls::{smooth, View};
use crate::camera::{to_bevy, Cam, Mode};
use crate::defs::Defs;
use crate::light::Conditions;
use crate::material::{look, Table};
use crate::ui::hud;
use crate::ui::minimap::Plan;
use crate::ui::settings::Settings;
use anyhow::Result;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;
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
    /// the body the player plays and its age (person vs wild animal)
    pub player_kind: String,
    pub player_age: f64,
    pub player_animal_age: f64,
    /// the run's seed
    pub seed: u64,
    /// sim seconds per real second on the keys 0, 1, 2, ...
    pub speeds: Vec<f64>,
    /// the speed a run starts at (an index into `speeds`)
    pub start_speed: usize,
    /// the most sim ticks one frame runs (a slow frame slows the clock, not the window)
    pub max_ticks: usize,
    /// click-to-move: arrived within `arrive` m; given up after `stuck_s` s without getting
    /// `stuck_m` m closer; the goal ring's radius (m) and pulse period (s)
    pub arrive: f64,
    pub stuck_s: f64,
    pub stuck_m: f64,
    pub ring: f64,
    /// the ring's inner radius as a share of its outer, and its lift over the ground (m)
    pub ring_inner: f64,
    pub ring_lift: f64,
    pub ring_period: f64,
    pub ring_pulse: f64,
    /// how often the lit windows are read from the sim (sim s)
    pub lights_s: f64,
    /// the air temperature people are dressed for where the map holds no climate normals (C)
    pub unstated_air_c: f64,
    /// a swimmer's water rings: sides, width (m), lift over the water (m) and their foam colour
    pub splash_sides: usize,
    pub splash_width: f64,
    pub splash_lift: f64,
    pub splash_colour: render_kit::Rgb,
    /// the part row (defs/render/parts.toml) each kind of thing the game makes is drawn by
    pub rows: std::collections::BTreeMap<String, String>,
    /// the player's name in the sim (its journal lines feed the HUD)
    pub player_name: String,
    /// saves: the folder beside the map, the quick slot's name, the explored map's extension
    pub saves: String,
    pub quick_slot: String,
    pub fog_ext: String,
    /// the HUD: bar size [w, h] (px), row gap (px), track and fill colours
    pub bar_px: [f64; 2],
    pub bar_gap: f64,
    pub bar_back: [u8; 3],
    pub bar_colours: [[u8; 3]; 4],
    pub cargo_px: f64,
    pub cargo_colour: [u8; 3],
    /// the hurt flash: colour, most opacity and how long it fades (s)
    pub flash_colour: [u8; 3],
    pub flash_alpha: f64,
    pub flash_s: f64,
    /// the feed: how long a line stays (s) and how many are shown
    pub feed_s: f64,
    pub feed_lines: usize,
    /// awareness (0-1) from which a body counts as having noticed the player
    pub noticed: f64,
    /// world cues: rings' radius, lift and reach (m), colours; reactions that ready a strike
    pub cue_ring: f64,
    pub cue_lift: f64,
    pub cue_reach: f64,
    pub cue_use: [u8; 3],
    pub cue_dropped: [u8; 3],
    pub cue_scent_food: [u8; 3],
    pub cue_strike: [u8; 3],
    pub cue_track_ally: [u8; 3],
    pub cue_track_rival: [u8; 3],
    pub track_reach: f64,
    pub cue_seat_ally: [u8; 3],
    pub cue_seat_rival: [u8; 3],
    pub seat_ring: f64,
    pub seat_reach: f64,
    pub cue_campaign_skirmish: [u8; 3],
    pub cue_campaign_raid: [u8; 3],
    pub cue_campaign_defence: [u8; 3],
    pub scent_food_max: usize,
    pub strike_does: Vec<String>,
    /// the explored map: radius explored round the player (m), cell (m), the grey over the rest,
    /// the most icons and their glyphs
    pub explore_m: f64,
    pub explore_cell: f64,
    pub fog_grey: [u8; 4],
    pub icons: usize,
    pub icon_goal: String,
    pub icon_follow: String,
    pub icon_view: String,
    pub icon_seat: String,
    pub icon_rival_seat: String,
    pub icon_skirmish: String,
    pub icon_raid: String,
    pub icon_defence: String,
    /// the reach overlay: plate radius and lift (m), the dimming of what is not reached, the colour
    /// of each kind of route node
    pub reach_plate: f32,
    pub reach_lift: f32,
    pub reach_dim: f32,
    pub reach_colours: std::collections::BTreeMap<String, [f32; 3]>,
}

/// a click-to-move goal
struct Goal {
    p: [f64; 2],
    best: f64,
    since: f64,
}

/// selectable entries on the interactive Pause / Death modal
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PauseItem {
    Resume,
    Save,
    Load,
    Controls,
    Settings,
    Quit,
}

/// ordered menu items for the Pause or Death screen
pub fn pause_items(dead: bool) -> &'static [PauseItem] {
    const DEAD: &[PauseItem] = &[PauseItem::Load, PauseItem::Controls, PauseItem::Settings, PauseItem::Quit];
    const PAUSED: &[PauseItem] = &[
        PauseItem::Resume,
        PauseItem::Save,
        PauseItem::Load,
        PauseItem::Controls,
        PauseItem::Settings,
        PauseItem::Quit,
    ];
    if dead { DEAD } else { PAUSED }
}

#[derive(Resource)]
pub struct Play {
    /// the run, recording every command (a save is its log)
    rec: Recorder,
    /// the map and game files the run was made from (log::files)
    files: String,
    /// calendar year of the run (used for formatting dates on HUD/pause)
    pub year: i64,
    speed: usize,
    speed_mult: f64,
    owed: f64,
    goal: Option<Goal>,
    follow: Option<u32>,
    weather: render_figures::Weather,
    marker: Option<Entity>,
    marker_mesh: Option<Handle<Mesh>>,
    /// last Steer command sent to the sim so unchanged frames don't bloat the replay log
    last_steer: Option<([f64; 2], Gait)>,
    /// commands the action keys gave, for the next tick
    pending: Vec<Command>,
    pub paused: bool,
    pub pause_sel: usize,
    /// whether at least one save slot exists beside this map (updated at start and on save)
    pub has_save: bool,
    /// set on the single frame Escape opened Pause so `actions::keys` does not react on the same frame
    pub pause_opened_frame: bool,
    sneaking: bool,
    sneak_toggled: bool,
    last_health: f64,
    hurt_at: Option<f64>,
    hurt_strength: f64,
    hurt_acc: f64,
    last_attrition_at: f64,
    feed: Vec<(f64, String)>,
    /// last sim time whose world noises were played as audio
    noise_at: f64,
    /// time accumulated toward the next footstep sound (s)
    step_clock: f64,
    /// alternates left/right stereo footstep pan subtly
    step_side: bool,
    /// previous locomotion mode of the tracked body (for landing audio cues)
    last_mode: Option<sim::body::Mode>,
    /// last HUD state key `(sim_tick, paused, follow, suppressed, modal)` to skip idle-frame HUD rebuilds
    last_hud: Option<(u64, bool, Option<u32>, bool, bool)>,
}

#[derive(Resource)]
struct ReadoutHandles {
    root: Entity,
    header: Entity,
    badge: Entity,
    badge_text: Entity,
    body: Entity,
    follow_block: Entity,
    follow_title: Entity,
    follow_body: Entity,
}

/// the month (1-12) and day of the month of a day of the year (map/calendar.rs)
fn month_day(year: i64, day: u32) -> (usize, u32) {
    let (mut m, mut d) = (0, day.max(1));
    let months = map::calendar::month_days(year);
    while m + 1 < months.len() && d > months[m] {
        d -= months[m];
        m += 1;
    }
    (m + 1, d)
}

/// the date and time "YYYY-MM-DD hh:mm:ss" of a day of the year and minutes after midnight UTC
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

/// pick a clear compass yaw (deg), unit direction, and score from `at` where the forward
/// sightline (and optional rear third-person boom) stay clear of buildings, water, and barriers
fn open_camera_yaw(map: &map::schema::Map, at: [f64; 2], pref_dir: Option<[f64; 2]>, check_back: bool) -> (f64, [f64; 2], f64) {
    let mut best_dir = pref_dir.unwrap_or([1.0, 0.0]);
    let mut best_score = -1.0f64;
    for k in 0..16 {
        let ang = std::f64::consts::TAU * k as f64 / 16.0;
        let d = [ang.cos(), ang.sin()];
        let fwd = ray_clear(map, at, d, 10.5, 1.5);
        let back = if check_back { ray_clear(map, at, [-d[0], -d[1]], 3.2, 0.4) * 1.4 } else { 0.0 };
        let align = pref_dir.map_or(0.0, |h| (d[0] * h[0] + d[1] * h[1]).max(0.0) * 1.5);
        let score = fwd * 2.0 + back + align;
        if score > best_score {
            best_score = score;
            best_dir = d;
        }
    }
    let yaw = crate::camera::bearing(best_dir[0].atan2(best_dir[1]).to_degrees());
    (yaw, best_dir, best_score)
}

/// pick a welcoming starting spot and outward compass yaw for a wild animal player: beside a
/// friendly den or seat in a kingdom that has members of its species, stepped clear of walls and
/// water into open ground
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
    // anchor well inside the chosen kingdom: prefer its central seat or a friendly species den
    // that lies cleanly inside its ward, and ensure the stepped-out spawn remains in the same ward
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
    // pick an open spawn spot near the den/seat inside `best_k` and a viewing yaw where BOTH the
    // forward sightline and the third-person camera boom stay clear of buildings, water, and fences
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

/// the month (1-12) of a day of the year
pub fn month(year: i64, day: u32) -> usize {
    month_day(year, day).0
}

impl Play {
    /// where the player's body stands (map m)
    pub fn player_at(&self) -> Option<[f64; 2]> {
        let s = &self.rec.sim;
        s.player.map(|i| s.agents[i].body.p)
    }

    /// whether the tracked body (followed animal or player) is currently indoors
    pub fn indoor(&self) -> bool {
        let s = &self.rec.sim;
        let id = self.follow.or_else(|| s.player.map(|i| s.agents[i].id));
        id.and_then(|id| s.agents.iter().find(|a| a.present && a.id == id)).is_some_and(|a| a.body.indoor.is_some())
    }

    /// whether the player body has died
    pub fn dead(&self) -> bool {
        let s = &self.rec.sim;
        s.player.is_some_and(|i| s.agents[i].vitals.health <= 0.0)
    }

    /// whether a blocking play overlay (paused or death screen) is currently shown
    pub fn blocking_overlay(&self) -> bool {
        self.paused || self.dead()
    }

    /// opens the Pause modal cleanly from the top item and clears any transient toast
    pub fn open_pause(&mut self, notice: Option<&mut hud::Notice>) {
        self.paused = true;
        self.pause_sel = 0;
        self.pause_opened_frame = true;
        if let Some(n) = notice {
            n.text.clear();
            n.until = 0.0;
        }
    }

    /// whether the simulation clock is currently paused or at 0x speed
    pub fn is_stopped(&self) -> bool {
        self.paused || self.speed_mult <= 0.0
    }

    pub fn has_kingdoms(&self) -> bool {
        !self.rec.sim.kingdoms.is_empty()
    }

    pub fn has_followable(&self) -> bool {
        let s = &self.rec.sim;
        let player = s.player.map(|i| s.agents[i].id);
        s.agents.iter().any(|a| is_followable(a, player))
    }

    pub fn has_goal(&self) -> bool {
        self.goal.is_some()
    }

    pub fn is_following(&self) -> bool {
        self.follow.is_some()
    }

    pub fn is_observer(&self) -> bool {
        let s = &self.rec.sim;
        s.player.is_none_or(|i| s.agents[i].body.t.person)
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

    pub fn sim_sun(&self) -> f64 {
        self.rec.sim.clock.sun()
    }

    /// effective wetness (0..=1), honoring window weather and any scenario rain override
    pub fn wet(&self, base_wet: f64) -> f64 {
        if base_wet > 0.0 {
            base_wet
        } else if self.rec.sim.spec.weather.is_some_and(|w| w.rain) {
            0.8
        } else {
            0.0
        }
    }

    /// number of active traffic vehicles within `radius` m of map point `p`
    pub fn nearby_vehicles(&self, p: [f64; 2], radius: f64) -> usize {
        let t = &self.rec.sim.traffic;
        let r2 = radius * radius;
        t.vehicles
            .iter()
            .filter(|v| {
                let (pos, _) = t.place(v);
                let (dx, dy) = (pos[0] - p[0], pos[1] - p[1]);
                dx * dx + dy * dy <= r2
            })
            .count()
    }
}

/// sets a click-to-move goal at map position `p` and places the pulsing 3D goal ring on the terrain
pub(super) fn set_goal(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    table: &Table,
    defs: &Defs,
    play: &mut Play,
    p: [f64; 2],
) {
    play.goal = Some(Goal { p, best: f64::MAX, since: 0.0 });
    if play.follow.is_some() {
        play.follow = None;
        play.last_mode = None;
    }
    if let Some(e) = play.marker.take() {
        commands.entity(e).despawn();
    }
    let z = play.rec.sim.map.terrain.as_ref().map_or(0.0, |t| t.at(p));
    let hit = to_bevy([p[0], p[1], z]);
    let ring = play
        .marker_mesh
        .get_or_insert_with(|| meshes.add(Annulus::new((defs.play.ring * defs.play.ring_inner) as f32, defs.play.ring as f32)))
        .clone();
    if let Some(m) = table.handles.get("marking") {
        let e = commands.spawn((Mesh3d(ring), MeshMaterial3d(m.clone()), Transform::from_translation(hit + Vec3::Y * defs.play.ring_lift as f32).with_rotation(Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2)))).id();
        play.marker = Some(e);
    }
}

/// the play layer added to the window's app, when the map has a game layer: `files` are the map
/// and game files' text hashes (log::files), `saves` the map's saves folder
#[allow(clippy::too_many_arguments)]
pub fn start(app: &mut App, map: Arc<map::schema::Map>, mut layer: GameLayer, files: String, saves: &std::path::Path, boot: &boot::Boot, conditions: &Conditions, cam: &Cam, d: &PlayDef) -> Result<()> {
    let t = &conditions.time;
    let air = map.season.as_ref().and_then(|s| s.temp_c.get(month(t.year, t.day) - 1).copied());
    let rain = conditions.weather.wet > 0.0;
    if let Some(n) = boot.residents {
        boot::cap_residents(&mut layer, n);
    }
    let kind = boot.kind.clone().unwrap_or_else(|| d.player_kind.clone());
    let age = if kind == sim::mind::traits::PERSON { d.player_age } else { d.player_animal_age };
    let player = Spawn { kind, at: [cam.x, cam.y], age, name: d.player_name.clone(), ..Default::default() };
    let base = boot.scenario()?.unwrap_or_else(|| Spec { start: stamp(t.year, t.day, t.minutes_utc), weather: air.map(|air_c| Weather { air_c, rain }), ..Default::default() });
    let spec = Spec { seed: boot.seed.unwrap_or(d.seed), player: Some(player), ..base };
    let mut explored = explore::Explored::new(map.meta.half_size, d.explore_cell);
    let mut rec = Recorder::of(map, layer, files.clone(), spec)?;
    rec.sim.watch = true;
    let weather = render_figures::Weather { air_c: air.unwrap_or(d.unstated_air_c), rain };
    let speed_mult = d.speeds.get(d.start_speed).copied().unwrap_or(1.0);
    let init_health = rec.sim.player.map_or(1.0, |i| rec.sim.agents[i].vitals.health);
    let has_save = sim::replay::log::slots(saves).is_ok_and(|s| !s.is_empty());
    let mut play = Play {
        rec,
        files,
        year: t.year,
        speed: d.start_speed,
        speed_mult,
        owed: 0.0,
        goal: None,
        follow: None,
        weather,
        marker: None,
        marker_mesh: None,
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
        hurt_strength: 0.0,
        hurt_acc: 0.0,
        last_attrition_at: -10.0,
        feed: vec![],
        noise_at: -1.0,
        step_clock: 0.0,
        step_side: false,
        last_mode: None,
        last_hud: None,
    };
    if let Some(slot) = &boot.load {
        actions::load(&mut play, &mut explored, saves, Some(slot), &d.fog_ext)?;
    }
    app.insert_resource(play)
        .insert_resource(explored)
        .init_resource::<figures::Shown>()
        .init_resource::<reach::Overlay>()
        .add_systems(Startup, (spawn_readout, overlay::spawn, reach::spawn))
        .add_systems(Update, (actions::keys, keys, click, explore::click, step, pulse, figures::draw, figures::traffic, figures::things, lights, readout, overlay::update).chain().after(crate::camera::controls::steer).before(crate::camera::controls::place))
        .add_systems(Update, (explore::spawn, explore::update_fit.before(crate::ui::minimap::follow), explore::follow.after(crate::ui::minimap::follow), reach::keys, reach::draw, overlay::cues, overlay::kingdom_panel, below::draw));
    Ok(())
}

fn spawn_readout(mut commands: Commands, defs: Res<Defs>, fonts: Res<crate::ui::UiFonts>) {
    let d = &defs.ui;
    let m = d.margin as f32;
    let fs = d.font_size as f32;
    let top = Val::Px(m + d.minimap_px as f32 + 8.0);
    let mut header = Entity::PLACEHOLDER;
    let mut badge = Entity::PLACEHOLDER;
    let mut badge_text = Entity::PLACEHOLDER;
    let mut body = Entity::PLACEHOLDER;
    let mut follow_block = Entity::PLACEHOLDER;
    let mut follow_title = Entity::PLACEHOLDER;
    let mut follow_body = Entity::PLACEHOLDER;
    let root = commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                right: Val::Px(m),
                top,
                width: Val::Px(d.minimap_px as f32),
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(4.0),
                padding: UiRect::axes(Val::Px(12.0), Val::Px(9.0)),
                border: UiRect::all(Val::Px(d.border_px as f32)),
                border_radius: BorderRadius::all(Val::Px(crate::ui::RADIUS_CARD)),
                ..default()
            },
            crate::ui::card_border(d),
            crate::ui::panel_bg(d),
            GlobalZIndex(crate::ui::Z_HUD),
            crate::ui::HudBlock,
        ))
        .with_children(|card| {
            card.spawn(Node {
                flex_direction: FlexDirection::Row,
                flex_wrap: FlexWrap::Wrap,
                align_items: AlignItems::Center,
                column_gap: Val::Px(6.0),
                row_gap: Val::Px(3.0),
                ..default()
            })
            .with_children(|hdr| {
                header = hdr.spawn((Text::new(""), fonts.font_bold((fs - 0.5).max(12.0)), TextColor(crate::ui::text_color(d)))).id();
                badge = hdr
                    .spawn((
                        Node {
                            padding: UiRect::axes(Val::Px(6.0), Val::Px(1.5)),
                            border_radius: BorderRadius::all(Val::Px(crate::ui::RADIUS_PILL)),
                            display: Display::None,
                            ..default()
                        },
                        BackgroundColor(Color::srgba_u8(28, 92, 58, 220)),
                    ))
                    .with_children(|p| {
                        badge_text = p.spawn((Text::new(""), fonts.font_bold((fs - 3.0).max(10.0)), TextColor(crate::ui::COL_OK))).id();
                    })
                    .id();
            });
            body = card.spawn((Text::new(""), fonts.font_regular((fs - 2.0).max(11.0)), TextColor(crate::ui::COL_MUTED))).id();
            follow_block = card
                .spawn((
                    Node {
                        width: Val::Percent(100.0),
                        flex_direction: FlexDirection::Column,
                        row_gap: Val::Px(2.0),
                        margin: UiRect::top(Val::Px(3.0)),
                        padding: UiRect::top(Val::Px(6.0)),
                        border: UiRect::top(Val::Px(1.0)),
                        display: Display::None,
                        ..default()
                    },
                    BorderColor::all(crate::ui::COL_DIVIDER),
                ))
                .with_children(|fb| {
                    follow_title = fb.spawn((Text::new(""), fonts.font_bold((fs - 2.0).max(11.0)), TextColor(crate::ui::COL_ACCENT))).id();
                    follow_body = fb.spawn((Text::new(""), fonts.font_regular((fs - 2.0).max(11.0)), TextColor(Color::srgb_u8(204, 214, 228)))).id();
                })
                .id();
        })
        .id();
    commands.insert_resource(ReadoutHandles { root, header, badge, badge_text, body, follow_block, follow_title, follow_body });
}

/// single predicate deciding whether a non-player animal can be followed by `Tab`
fn is_followable(a: &sim::world::Agent, player: Option<u32>) -> bool {
    a.present && !a.sheltered && a.body.indoor.is_none() && a.vitals.health > 0.0 && !a.body.t.person && Some(a.id) != player
}

/// cycles the camera to the next (or previous when `reverse`) wildlife agent, returning to the player after the end
pub fn cycle_follow(
    play: &mut Play,
    view: &mut View,
    notice: &mut hud::Notice,
    sound: &mut MessageWriter<audio::Play>,
    now: f64,
    notice_s: f64,
    reverse: bool,
) {
    let sim = &play.rec.sim;
    let player = sim.player.map(|i| sim.agents[i].id);
    let mut active: Vec<(u8, u32)> = vec![];
    let mut resting: Vec<u32> = vec![];
    for (idx, a) in sim.agents.iter().enumerate() {
        if !is_followable(a, player) {
            continue;
        }
        if sim::kingdom::is_asleep(sim, idx) {
            resting.push(a.id);
        } else {
            // surface dramatic moments (standoffs/chases/raids), rulers, and food carriers first
            let drama = a.mind.react.as_ref().is_some_and(|r| matches!(r.does.as_str(), "warn" | "chase" | "stalk"))
                || a.mind.activity().is_some_and(|act| matches!(act.name.as_str(), "campaign" | "raid" | "rally"));
            let prio = if drama {
                4
            } else if a.rank == sim::kingdom::Rank::Ruler {
                3
            } else if a.cargo > 0 {
                2
            } else if a.rank == sim::kingdom::Rank::Warden {
                1
            } else {
                0
            };
            active.push((prio, a.id));
        }
    }
    active.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    let mut animals: Vec<u32> = active.into_iter().map(|(_, id)| id).collect();
    animals.extend(resting);
    if animals.is_empty() && play.follow.is_none() {
        *notice = hud::Notice { text: "No wildlife out right now".into(), until: now + notice_s };
        sound.write(audio::Play::ui("ui_deny"));
        return;
    }
    play.follow = match (play.follow, reverse) {
        (None, false) => animals.first().copied(),
        (None, true) => animals.last().copied(),
        (Some(f), false) => animals.iter().position(|a| *a == f).and_then(|i| animals.get(i + 1)).copied(),
        (Some(f), true) => animals.iter().position(|a| *a == f).and_then(|i| i.checked_sub(1).and_then(|j| animals.get(j))).copied(),
    };
    // always frame a followed animal in third-person from an unobstructed angle favoring its heading
    view.cam.top = None;
    if let Some(fa) = play.follow.and_then(|id| play.rec.sim.agents.iter().find(|a| a.id == id)) {
        view.mode = Mode::Third;
        let heading = [fa.body.yaw.cos(), fa.body.yaw.sin()];
        let (yaw, _, _) = open_camera_yaw(&play.rec.sim.map, fa.body.p, Some(heading), true);
        view.cam.yaw = yaw;
        if view.cam.pitch > -6.0 || view.cam.pitch < -45.0 {
            view.cam.pitch = -16.0;
        }
        view.snapped = true;
    } else if view.mode == Mode::Fly {
        view.mode = Mode::Third;
    }
    play.last_mode = None;
    let msg = match play.follow.and_then(|id| animals.iter().position(|a| *a == id).zip(play.rec.sim.agents.iter().find(|a| a.id == id))) {
        Some((idx, a)) => {
            let kind = crate::ui::title_case(&a.body.t.kind);
            let who = if a.name.is_empty() { kind } else { format!("{} ({kind})", a.name) };
            format!("Following {who} ({} of {})", idx + 1, animals.len())
        }
        None => "Returned to you".to_string(),
    };
    *notice = hud::Notice { text: msg, until: now + notice_s };
    sound.write(audio::Play::ui("click"));
}

/// the speed keys (Digit0, Digit1, ...) and Tab / Shift+Tab to cycle followed animals
/// (returning to the player after the end)
#[allow(clippy::too_many_arguments)]
fn keys(
    input: Res<ButtonInput<KeyCode>>,
    settings: Res<Settings>,
    help: Option<Res<hud::Help>>,
    defs: Res<Defs>,
    time: Res<Time<Real>>,
    mut view: ResMut<View>,
    mut play: ResMut<Play>,
    mut notice: ResMut<hud::Notice>,
    mut sound: MessageWriter<audio::Play>,
) {
    if crate::ui::modal_open(&settings, help.as_deref()) || play.blocking_overlay() {
        return;
    }
    let digits = [KeyCode::Digit0, KeyCode::Digit1, KeyCode::Digit2, KeyCode::Digit3, KeyCode::Digit4, KeyCode::Digit5, KeyCode::Digit6, KeyCode::Digit7, KeyCode::Digit8, KeyCode::Digit9];
    for (k, key) in digits.iter().enumerate().take(defs.play.speeds.len()) {
        if input.just_pressed(*key) {
            play.speed = k;
            play.speed_mult = defs.play.speeds[k];
            let pitch = if play.speed_mult <= 0.0 { 0.84 } else { (0.92 + k as f32 * 0.08).clamp(0.84, 1.32) };
            sound.write(audio::Play::ui_soft("ui_tick", 0.75).with_pitch(pitch));
        }
    }
    if input.just_pressed(KeyCode::Tab) {
        let shift = input.pressed(KeyCode::ShiftLeft) || input.pressed(KeyCode::ShiftRight);
        cycle_follow(&mut play, &mut view, &mut notice, &mut sound, time.elapsed_secs_f64(), defs.ui.notice_s, shift);
    }
}

/// a short left click on the ground (on foot, not a look-drag, mouse not captured) sets the player's goal
#[allow(clippy::too_many_arguments)]
fn click(
    mut commands: Commands,
    view: Res<View>,
    settings: Res<Settings>,
    help: Option<Res<hud::Help>>,
    windows: Query<&Window, With<PrimaryWindow>>,
    cams: Query<(&Camera, &GlobalTransform), (With<Camera3d>, Without<crate::ui::minimap::PlanCamera>)>,
    hud_blocks: Query<(&ComputedNode, &bevy::ui::UiGlobalTransform), With<crate::ui::HudBlock>>,
    defs: Res<Defs>,
    table: Res<Table>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut play: ResMut<Play>,
    plan: Option<Res<Plan>>,
    mut sound: MessageWriter<audio::Play>,
) {
    let on_foot = view.mode != Mode::Fly && view.cam.top.is_none();
    if !on_foot || crate::ui::modal_open(&settings, help.as_deref()) || play.blocking_overlay() || view.captured || !view.short_click || plan.is_some_and(|p| p.big) {
        return;
    }
    let (Ok(w), Ok((cam, at))) = (windows.single(), cams.single()) else { return };
    let Some(c) = w.cursor_position() else { return };
    // ignore clicks over any visible HUD card (minimap, readout, vitals, action prompts, reachability ledger)
    let phys = w.physical_cursor_position();
    if hud_blocks.iter().any(|(node, gt)| node.size.x > 0.0 && node.size.y > 0.0 && crate::ui::settings::node_hovered(phys, node, gt)) {
        return;
    }
    let Some(ray) = cam.viewport_to_world(at, c).ok() else { return };
    // iteratively refine ray-ground height against terrain so clicks on slopes land accurately
    let mut z = view.cam.ground;
    let mut p = [0.0; 2];
    for _ in 0..3 {
        let plane = to_bevy([view.cam.x, view.cam.y, z]);
        let Some(t) = ray.intersect_plane(plane, InfinitePlane3d::new(Vec3::Y)) else { return };
        if t < 0.0 {
            return;
        }
        let hit = ray.get_point(t);
        p = [hit.x as f64, -hit.z as f64];
        z = play.rec.sim.map.terrain.as_ref().map_or(z, |ter| ter.at(p));
    }
    let half = play.rec.sim.map.meta.half_size;
    if p[0].abs() > half || p[1].abs() > half {
        return;
    }
    set_goal(&mut commands, &mut meshes, &table, &defs, &mut play, p);
    sound.write(audio::Play::ui("click"));
}

/// the player's wish, the sim run for the frame's share of sim time, the camera smoothly tracking
/// the player (or followed body) including elevation and species eye height, and nearby world sounds
#[allow(clippy::too_many_arguments)]
fn step(
    mut commands: Commands,
    time: Res<Time<Real>>,
    defs: Res<Defs>,
    settings: Res<Settings>,
    conditions: Res<Conditions>,
    mut view: ResMut<View>,
    mut play: ResMut<Play>,
    mut notice: ResMut<hud::Notice>,
    mut sound: MessageWriter<audio::Play>,
) {
    let d = &defs.play;
    let ce = &defs.camera;
    let dt = time.delta_secs_f64().min(0.1);
    let play = &mut *play;
    // in flight or top view the camera is free: the player stands still where it was left
    let on_foot = view.mode != Mode::Fly && view.cam.top.is_none();
    // keyboard movement on foot immediately cancels click-to-move and returns from following another animal
    if on_foot && view.moving_keys {
        play.goal = None;
        if play.follow.is_some() {
            play.follow = None;
            play.last_mode = None;
        }
    }
    let player = play.rec.sim.player.map(|i| play.rec.sim.agents[i].id);
    let me_p = play.rec.sim.player.map(|i| &play.rec.sim.agents[i]).filter(|a| a.present).map(|a| a.body.p);
    let want_steer = if let (Some(me_p), true) = (me_p, on_foot) {
        let (dir, fast) = if let Some(g) = &mut play.goal {
            let off = [g.p[0] - me_p[0], g.p[1] - me_p[1]];
            let dist = off[0].hypot(off[1]);
            if dist < g.best - d.stuck_m {
                (g.best, g.since) = (dist, 0.0);
            } else {
                g.since += dt;
            }
            if dist <= d.arrive {
                play.goal = None;
                sound.write(audio::Play::ui_soft("ui_tick", 0.45));
                ([0.0, 0.0], false)
            } else if g.since > d.stuck_s {
                play.goal = None;
                *notice = hud::Notice { text: "couldn't reach that spot".into(), until: time.elapsed_secs_f64() + defs.ui.notice_s };
                sound.write(audio::Play::ui("ui_deny"));
                ([0.0, 0.0], false)
            } else {
                ([off[0] / dist, off[1] / dist], view.want_run)
            }
        } else {
            (view.wish, view.want_run)
        };
        let gait = if dir == [0.0, 0.0] { Gait::Still } else if play.sneaking { Gait::Sneak } else if fast { Gait::Run } else { Gait::Walk };
        Some((dir, gait))
    } else if play.last_steer.is_some_and(|(d, _)| d != [0.0, 0.0]) {
        Some(([0.0, 0.0], Gait::Still))
    } else {
        None
    };
    // keep the 3D goal marker entity in sync with `play.goal` (handles arrival, cancel, and save loads)
    if play.goal.is_none() {
        if let Some(e) = play.marker.take() {
            commands.entity(e).despawn();
        }
    }
    if play.paused {
        view.sprinting = false;
        return;
    }
    play.owed += dt * play.speed_mult;
    let tick = play.rec.sim.clock.dt;
    // only consume steer changes and pending action presses on frames that actually step the sim
    // (at 60+ fps, most frames have `owed < tick` and must preserve queued inputs for the next tick)
    if play.owed >= tick {
        let mut cmds = vec![];
        if let Some(steer) = want_steer {
            if play.last_steer != Some(steer) {
                play.last_steer = Some(steer);
                cmds.push(Command::Steer { dir: steer.0, gait: steer.1 });
            }
        }
        cmds.append(&mut play.pending);
        let mut n = 0;
        while play.owed >= tick && n < d.max_ticks {
            play.rec.step(if n == 0 { &cmds } else { &[] });
            play.owed -= tick;
            n += 1;
        }
        if n == d.max_ticks {
            play.owed = 0.0;
        }
    }
    let running_clock = !play.is_stopped();
    let wet = play.wet(conditions.weather.wet);
    let target = on_foot.then(|| play.follow.or(player)).flatten();
    let mut listener_indoor: Option<usize> = None;
    view.sprinting = false;
    if let Some(a) = target.and_then(|id| play.rec.sim.agents.iter().find(|a| a.present && a.id == id)) {
        let b = &a.body;
        listener_indoor = b.indoor;
        view.sprinting = running_clock && b.gait == Gait::Run && b.speed > 0.5;
        let sneak_k = if target == player && play.sneaking { 0.80 } else { 1.0 };
        let eye = (b.t.height * ce.eye_ratio * sneak_k).clamp(ce.min_eye, ce.eye);
        let target_z = b.z + eye;
        let target_scale = (b.t.height / ce.eye.max(f64::EPSILON)).sqrt().clamp(0.28, 1.0);
        let jump = (b.p[0] - view.cam.x).hypot(b.p[1] - view.cam.y);
        if jump > ce.snap_m || !view.cam.absolute {
            view.cam.x = b.p[0];
            view.cam.y = b.p[1];
            view.cam.z = target_z;
            view.follow_scale = target_scale;
            view.snapped = true;
        } else {
            view.cam.x = smooth(view.cam.x, b.p[0], ce.follow_smooth_s, dt);
            view.cam.y = smooth(view.cam.y, b.p[1], ce.follow_smooth_s, dt);
            view.cam.z = smooth(view.cam.z, target_z, ce.follow_smooth_s, dt);
            view.follow_scale = smooth(view.follow_scale, target_scale, 0.15, dt);
        }
        view.cam.ground = play.rec.sim.map.terrain.as_ref().map_or(0.0, |t| t.at([view.cam.x, view.cam.y]));
        view.cam.absolute = true;
        // rhythmic surface-, gait-, and species-scaled stereo footsteps + synced first-person walk cadence bob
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
        // landing thud or water splash (plus subtle vertical camera landing impulse) when touching down from air
        if running_clock && matches!(play.last_mode, Some(sim::body::Mode::Air)) {
            match b.mode {
                sim::body::Mode::Ground | sim::body::Mode::Recover { .. } => {
                    let cue = if wet > 0.25 { "step_wet" } else { "land" };
                    sound.write(audio::Play::world(cue, 0.85));
                    view.land_dip = -(0.065 * target_scale).min(0.07);
                }
                sim::body::Mode::Swim => {
                    sound.write(audio::Play::world("splash", 0.9));
                    view.land_dip = -(0.08 * target_scale).min(0.085);
                }
                _ => {}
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
            let pitch = audio::species_pitch(b.t.height, false);
            sound.write(audio::Play::world_spatial(cue, gain, pan, false).with_pitch(pitch));
        }
    } else {
        play.last_mode = None;
        play.step_clock = 0.0;
        if on_foot && play.follow.is_some() {
            play.follow = None;
        }
    }
    // world noises emitted by the sim since last frame: loudness-scaled 3D attenuation,
    // indoor/outdoor & distance spectral muffling, stereo pan, and nearby non-tracked body footsteps
    let eye = view.cam.eye(ce.top_height);
    if target.is_none() {
        listener_indoor = audio::building_at(&play.rec.sim.map, eye);
    }
    let max_world_hearing = defs.audio.hearing_m * 1.65;
    let max_world_hearing2 = max_world_hearing * max_world_hearing;
    let fast_forward = play.speed_mult > 4.0;
    let mut latest = play.noise_at;
    for noise in play.rec.sim.noises.iter().rev() {
        if noise.t <= play.noise_at {
            break;
        }
        if noise.cue.is_empty() {
            continue;
        }
        latest = latest.max(noise.t);
        let is_step = noise.cue == "step";
        if is_step && (target == Some(noise.by) || fast_forward) {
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
        let nz = play.rec.sim.map.terrain.as_ref().map_or(0.0, |t| t.at(noise.p));
        let dz = nz - eye[2];
        let dist = (h2 + dz * dz).sqrt();
        let db_k = audio::db_scale(noise.db);
        let hearing = if is_step { 14.0 } else { defs.audio.hearing_m * db_k };
        let cross_boundary = noise.indoor != listener_indoor;
        let muffle = if cross_boundary { defs.audio.ambient.indoor_gain } else { 1.0 };
        let ff_scale = if fast_forward { 0.45 } else { 1.0 };
        let scale = if is_step { 0.45 } else { db_k.clamp(0.45, 1.2) as f32 } * ff_scale;
        let gain = (audio::attenuation(dist, defs.audio.ref_dist_m, hearing) * muffle * scale).clamp(0.0, 1.0);
        if gain > 0.01 {
            let cue = if is_step {
                let surf = play.rec.sim.senses.surfaces.at(noise.p);
                audio::step_cue(surf, noise.indoor.is_some(), sim::body::Mode::Ground, wet)
            } else {
                noise.cue
            };
            let pan = audio::stereo_pan([noise.p[0], noise.p[1], nz], eye, view.cam.yaw);
            let muffled = cross_boundary || dist > hearing * 0.55;
            let vocal_or_step = is_step || matches!(noise.kind, sim::world::NoiseKind::Alarm | sim::world::NoiseKind::Call);
            let pitch = if vocal_or_step {
                let h = play.rec.sim.agents.iter().find(|a| a.id == noise.by).map_or(0.52, |a| a.body.t.height);
                audio::species_pitch(h, noise.kind == sim::world::NoiseKind::Alarm)
            } else {
                1.0
            };
            sound.write(audio::Play::world_spatial(cue, gain, pan, muffled).with_pitch(pitch));
        }
    }
    play.noise_at = latest;
}

/// the goal's ring swells and shrinks
fn pulse(play: Res<Play>, time: Res<Time<Real>>, defs: Res<Defs>, mut rings: Query<&mut Transform>) {
    let Some(e) = play.marker else { return };
    let Ok(mut t) = rings.get_mut(e) else { return };
    let d = &defs.play;
    let k = 1.0 + d.ring_pulse * (std::f64::consts::TAU * time.elapsed_secs_f64() / d.ring_period).sin();
    t.scale = Vec3::splat(k as f32);
}

/// the windows the sim says are lit, handed to the material table's lit-window texture
fn lights(play: Res<Play>, defs: Res<Defs>, table: Res<Table>, mut images: ResMut<Assets<Image>>, mut at: Local<Option<f64>>) {
    let now = play.rec.sim.now();
    if at.is_some_and(|t| (now - t).abs() < defs.play.lights_s) {
        return;
    }
    *at = Some(now);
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
    let _ = images.insert(table.lit.id(), look::lit_image(&pts));
}

/// compact turf, kingdom standing, and followed-body card aligned flush beneath the minimap
#[allow(clippy::too_many_arguments)]
fn readout(
    play: Res<Play>,
    settings: Res<Settings>,
    help: Option<Res<hud::Help>>,
    plan: Option<Res<Plan>>,
    hud_visible: Option<Res<hud::HudVisible>>,
    handles: Res<ReadoutHandles>,
    mut nodes: Query<&mut Node>,
    mut texts: Query<&mut Text>,
    mut text_colors: Query<&mut TextColor>,
    mut bgs: Query<&mut BackgroundColor>,
    mut last: Local<Option<(u64, bool, Option<u32>, bool, bool)>>,
) {
    let s = &play.rec.sim;
    let suppressed = crate::ui::hud_suppressed(hud_visible.as_deref(), &settings, help.as_deref(), plan.as_deref(), Some(&play));
    let key = (s.clock.tick, play.sneaking, play.follow, play.goal.is_some(), suppressed);
    if *last == Some(key) {
        return;
    }
    *last = Some(key);
    crate::ui::set_disp(&mut nodes, handles.root, if suppressed { Display::None } else { Display::Flex });
    if suppressed {
        return;
    }
    let mut header = String::new();
    let mut badge: Option<(&str, Color, Color)> = None;
    let mut lines: Vec<String> = Vec::new();
    let followed = play.follow.and_then(|f| s.agents.iter().find(|a| a.id == f));
    if let Some(i) = s.player {
        let a = &s.agents[i];
        let focus_p = followed.map_or(a.body.p, |fa| fa.body.p);
        let turf = sim::kingdom::turf_label(s, focus_p, a.kingdom);
        let place = sim::act::place(s, i);
        let mut on_home_turf = false;
        if let Some(base) = turf.strip_suffix(" (home turf)") {
            header = crate::ui::title_case(base);
            badge = Some(("Home turf", Color::srgba_u8(28, 92, 58, 220), crate::ui::COL_OK));
            on_home_turf = true;
        } else if let Some(base) = turf.strip_suffix(" (rival turf)") {
            header = crate::ui::title_case(base);
            badge = Some(("Rival turf", Color::srgba_u8(126, 36, 36, 225), crate::ui::COL_DANGER));
        } else if let Some(base) = turf.strip_suffix(" territory") {
            header = crate::ui::title_case(base);
            if !a.body.t.person {
                badge = Some(("Independent", Color::srgba_u8(46, 78, 118, 210), crate::ui::COL_ACCENT));
            }
        } else if !turf.is_empty() {
            header = crate::ui::title_case(&turf);
        } else {
            header = crate::ui::title_case(place);
        }
        if followed.is_none() {
            if play.sneaking {
                if badge.is_none() {
                    badge = Some(("Sneaking", Color::srgba_u8(88, 60, 22, 220), crate::ui::COL_WARN));
                } else {
                    lines.push("Sneaking".into());
                }
            }
            if let Some(k) = a.kingdom.filter(|&k| k < s.kingdoms.len()) {
                let st = &s.kingdoms[k];
                let pack = sim::kingdom::pack_allies(s, i);
                let ruler = sim::kingdom::ruler_of(s, k)
                    .filter(|r| r.id != a.id)
                    .map(|r| format!(" · led by {}", r.name))
                    .unwrap_or_default();
                let role = a.rank.label();
                if on_home_turf {
                    lines.push(format!("{role}{ruler}"));
                } else {
                    lines.push(format!("{} ({role}){ruler}", crate::ui::title_case(sim::kingdom::name_of(&s.layer, k))));
                }
                let mut stats = format!("Larder {}", st.stash);
                if pack > 0 {
                    stats.push_str(&format!(" · {pack} kin near"));
                }
                lines.push(stats);
            } else if !a.body.t.person && !s.kingdoms.is_empty() {
                // Independent wild player: show local kingdom cred & progress to join
                if let Some(local_k) = sim::kingdom::controller_at(s, a.body.p) {
                    let c = sim::kingdom::cred_of(s, local_k);
                    let need = sim::kingdom::def().join_cred;
                    if sim::kingdom::is_exiled(s, local_k) {
                        lines.push("Exiled from this ward".into());
                    } else if c >= need {
                        lines.push(format!("Cred {c} · Ready to join"));
                    } else {
                        lines.push(format!("Cred {c}/{need} to join"));
                    }
                } else {
                    lines.push("Roam independent · M map".into());
                }
            } else if !s.kingdoms.is_empty() {
                let active = s
                    .agents
                    .iter()
                    .enumerate()
                    .filter(|(idx, x)| x.den.is_some() && x.present && !sim::kingdom::is_asleep(s, *idx) && x.vitals.health > 0.0)
                    .count();
                let resting = s
                    .agents
                    .iter()
                    .enumerate()
                    .filter(|(idx, x)| x.den.is_some() && sim::kingdom::is_asleep(s, *idx) && x.vitals.health > 0.0)
                    .count();
                let cars = s.traffic.vehicles.len();
                let bands = s.layer.kingdoms.iter().filter(|k| k.members > 0).count();
                lines.push(format!("{bands} bands · {active} active · {resting} resting"));
                if cars > 0 {
                    lines.push(format!("{cars} vehicles on streets"));
                }
            }
            if let Some(q) = &s.active_quest {
                lines.push(format!("Favor: {}", q.description));
            }
            if let Some(c) = sim::kingdom::active_for_agent(s, a.id) {
                let tgt = crate::ui::title_case(sim::kingdom::name_of(&s.layer, c.target_kingdom));
                lines.push(format!("{} vs {tgt}", c.kind.label()));
            }
            if matches!(a.body.t.defence.as_str(), "spray" | "play_dead" | "curl") {
                let now = s.now();
                let cd = (a.next_defence - now).max(0.0);
                let label = match a.body.t.defence.as_str() {
                    "play_dead" => "play dead",
                    other => other,
                };
                lines.push(if cd <= 0.0 { format!("Defence {label} ready") } else { format!("Defence {label} ({cd:.0}s)") });
            }
        }
    }
    if play.goal.is_some() {
        lines.push("Walking to waypoint".into());
    }
    let body = lines.join("\n");
    let trivial_ground = header.eq_ignore_ascii_case("ground") && badge.is_none() && body.is_empty() && followed.is_none();
    if trivial_ground || (header.is_empty() && badge.is_none() && body.is_empty() && followed.is_none()) {
        crate::ui::set_disp(&mut nodes, handles.root, Display::None);
        return;
    }
    crate::ui::set_text(&mut texts, handles.header, &header);
    match badge {
        Some((lbl, bg, fg)) => {
            crate::ui::set_disp(&mut nodes, handles.badge, Display::Flex);
            crate::ui::set_bg(&mut bgs, handles.badge, bg);
            crate::ui::set_text(&mut texts, handles.badge_text, lbl);
            crate::ui::set_tc(&mut text_colors, handles.badge_text, fg);
        }
        None => crate::ui::set_disp(&mut nodes, handles.badge, Display::None),
    }
    crate::ui::set_disp(&mut nodes, handles.body, if body.is_empty() { Display::None } else { Display::Flex });
    crate::ui::set_text(&mut texts, handles.body, &body);
    match followed {
        Some(a) => {
            let act = a.mind.react.as_ref().map_or_else(|| a.mind.activity().map_or("", |x| x.name.as_str()), |r| r.does.as_str());
            let kind = crate::ui::title_case(&a.body.t.kind);
            let title = if a.name.is_empty() {
                format!("{kind} ({})", a.body.t.stage())
            } else {
                format!("{} · {kind} ({})", a.name, a.body.t.stage())
            };
            let mut detail_lines: Vec<String> = Vec::new();
            if let Some(k) = a.kingdom.filter(|&k| k < s.kingdoms.len()) {
                let st = &s.kingdoms[k];
                detail_lines.push(format!(
                    "{} · {} · Larder {}",
                    crate::ui::title_case(sim::kingdom::name_of(&s.layer, k)),
                    a.rank.label(),
                    st.stash
                ));
            }
            let kd = sim::kingdom::def();
            let friends = a.mind.memory.values().filter(|&&v| v >= kd.greet_trust).count();
            let grudges = a.mind.memory.values().filter(|&&v| v <= kd.grudge_trust).count();
            let mut parts: Vec<String> = Vec::new();
            if !act.is_empty() {
                parts.push(crate::ui::title_case(act));
            }
            if let Some(pi) = s.player {
                let p = &s.agents[pi];
                if !p.body.t.person && p.kingdom != a.kingdom && a.role.is_empty() {
                    let att = sim::kingdom::attitude(s, a.id as usize, p.id).label();
                    parts.push(format!("Toward you: {att}"));
                }
            }
            if a.cargo > 0 {
                parts.push("Carrying food".into());
            }
            if friends > 0 {
                parts.push(format!("{friends} bonds"));
            }
            if grudges > 0 {
                parts.push(format!("{grudges} grudges"));
            }
            if !parts.is_empty() {
                detail_lines.push(parts.join(" · "));
            }
            crate::ui::set_disp(&mut nodes, handles.follow_block, Display::Flex);
            crate::ui::set_text(&mut texts, handles.follow_title, &title);
            crate::ui::set_text(&mut texts, handles.follow_body, &detail_lines.join("\n"));
        }
        None => crate::ui::set_disp(&mut nodes, handles.follow_block, Display::None),
    }
}
