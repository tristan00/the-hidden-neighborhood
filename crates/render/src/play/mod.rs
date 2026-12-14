//! The play layer: the game's sim run live in the window when the map has a game layer
//! (game.json beside it). The player is a body in the sim at the camera's place: the camera's
//! movement each frame is the player's wish (its gait by speed), and the camera then stands where
//! the sim put the body, so walls, fences and climbs are the sim's (in flight the camera is free). A click on the ground sets a
//! goal the player walks to. Keys set the sim's speed (paused to fast) and Tab follows the next
//! animal. Every body the sim shows is drawn by render_figures (built at the detail its distance
//! calls for, its pose stepped at that detail's rate, its shown place smoothed between ticks), the
//! traffic by render_things, the game's things in their state (a lid open, a bin knocked over),
//! and the windows the sim says are lit glow at night (world.wesl). A
//! readout gives the clock, the speed, the player's vitals and what the followed body is doing.
//! Values in defs/render/play.toml.

mod figures;

use crate::camera::controls::View;
use crate::camera::{to_bevy, Cam, Mode};
use crate::defs::Defs;
use crate::light::Conditions;
use crate::material::{look, Table};
use crate::ui::hud;
use anyhow::Result;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use map::game::GameLayer;
use serde::Deserialize;
use sim::act::Command;
use sim::body::Gait;
use sim::world::{Spawn, Weather};
use sim::{Sim, Spec};

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct PlayDef {
    /// the body the player plays and its age
    pub player_kind: String,
    pub player_age: f64,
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
    pub ring_period: f64,
    pub ring_pulse: f64,
    /// a camera movement faster than this share of the walking speed is a run
    pub run_share: f64,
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
}

/// a click-to-move goal
struct Goal {
    p: [f64; 2],
    best: f64,
    since: f64,
}

#[derive(Resource)]
pub struct Play {
    sim: Sim,
    speed: usize,
    owed: f64,
    goal: Option<Goal>,
    follow: Option<u32>,
    last_cam: Option<[f64; 2]>,
    weather: render_figures::Weather,
    marker: Option<Entity>,
}

#[derive(Component)]
struct Readout;

/// the date and time "YYYY-MM-DD hh:mm:ss" of a day of the year and minutes after midnight UTC
fn stamp(year: i64, day: u32, minutes: f64) -> String {
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let months = [31, if leap { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    let (mut m, mut d) = (0, day.max(1));
    while m < 11 && d > months[m] {
        d -= months[m];
        m += 1;
    }
    let s = (minutes * 60.0).round() as i64;
    format!("{year:04}-{:02}-{d:02} {:02}:{:02}:{:02}", m + 1, s / 3600 % 24, s / 60 % 60, s % 60)
}

/// the month (1-12) of a day of the year
fn month(year: i64, day: u32) -> usize {
    stamp(year, day, 0.0)[5..7].parse().unwrap_or(1)
}

/// the play layer added to the window's app, when the map has a game layer
pub fn start(app: &mut App, map: &map::schema::Map, layer: GameLayer, conditions: &Conditions, cam: &Cam, d: &PlayDef) -> Result<()> {
    let t = &conditions.time;
    let air = map.season.as_ref().and_then(|s| s.temp_c.get(month(t.year, t.day) - 1).copied());
    let rain = conditions.weather.wet > 0.0;
    let player = Spawn { kind: d.player_kind.clone(), at: [cam.x, cam.y], age: d.player_age, ..Default::default() };
    let spec = Spec { start: stamp(t.year, t.day, t.minutes_utc), seed: d.seed, player: Some(player), weather: air.map(|air_c| Weather { air_c, rain }), ..Default::default() };
    let sim = Sim::new(map.clone(), layer, spec)?;
    let weather = render_figures::Weather { air_c: air.unwrap_or(d.unstated_air_c), rain };
    app.insert_resource(Play { sim, speed: d.start_speed, owed: 0.0, goal: None, follow: None, last_cam: None, weather, marker: None })
        .init_resource::<figures::Shown>()
        .add_systems(Startup, spawn_readout)
        .add_systems(Update, (keys, click, step, pulse, figures::draw, figures::traffic, figures::things, lights, readout).chain().after(crate::camera::controls::steer).before(crate::camera::controls::place));
    Ok(())
}

fn spawn_readout(mut commands: Commands, defs: Res<Defs>) {
    let d = &defs.ui;
    let m = Val::Px(d.margin as f32);
    commands.spawn((Node { position_type: PositionType::Absolute, right: m, top: m, padding: UiRect::all(m), ..default() }, hud::panel(d), hud::text(d, ""), Readout));
}

/// the speed keys (Digit0, Digit1, ...) and Tab to follow the next animal (Tab with nothing
/// left to follow returns to the player)
fn keys(input: Res<ButtonInput<KeyCode>>, defs: Res<Defs>, mut play: ResMut<Play>) {
    let digits = [KeyCode::Digit0, KeyCode::Digit1, KeyCode::Digit2, KeyCode::Digit3, KeyCode::Digit4, KeyCode::Digit5, KeyCode::Digit6, KeyCode::Digit7, KeyCode::Digit8, KeyCode::Digit9];
    for (k, key) in digits.iter().enumerate().take(defs.play.speeds.len()) {
        if input.just_pressed(*key) {
            play.speed = k;
        }
    }
    if input.just_pressed(KeyCode::Tab) {
        let player = play.sim.player.map(|i| play.sim.agents[i].id);
        let animals: Vec<u32> = play.sim.views().into_iter().filter(|v| v.kind != defs.play.player_kind && Some(v.id) != player).map(|v| v.id).collect();
        play.follow = match play.follow {
            None => animals.first().copied(),
            Some(f) => animals.iter().position(|a| *a == f).and_then(|i| animals.get(i + 1)).copied(),
        };
    }
}

/// a left click on the ground (the mouse not captured) sets the player's goal; its ring is shown
#[allow(clippy::too_many_arguments)]
fn click(
    mut commands: Commands,
    buttons: Res<ButtonInput<MouseButton>>,
    view: Res<View>,
    windows: Query<&Window, With<PrimaryWindow>>,
    cams: Query<(&Camera, &GlobalTransform), With<Camera3d>>,
    defs: Res<Defs>,
    table: Res<Table>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut play: ResMut<Play>,
) {
    if view.captured || !buttons.just_pressed(MouseButton::Left) {
        return;
    }
    let (Ok(w), Ok((cam, at))) = (windows.single(), cams.single()) else { return };
    let Some(ray) = w.cursor_position().and_then(|c| cam.viewport_to_world(at, c).ok()) else { return };
    let ground = to_bevy([view.cam.x, view.cam.y, view.cam.ground]);
    let Some(t) = ray.intersect_plane(ground, InfinitePlane3d::new(Vec3::Y)) else { return };
    let hit = ray.get_point(t);
    let p = [hit.x as f64, -hit.z as f64];
    play.goal = Some(Goal { p, best: f64::MAX, since: 0.0 });
    if let Some(e) = play.marker.take() {
        commands.entity(e).despawn();
    }
    let ring = meshes.add(Annulus::new((defs.play.ring * 0.8) as f32, defs.play.ring as f32));
    if let Some(m) = table.handles.get("marking") {
        let e = commands.spawn((Mesh3d(ring), MeshMaterial3d(m.clone()), Transform::from_translation(hit + Vec3::Y * 0.02).with_rotation(Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2)))).id();
        play.marker = Some(e);
    }
}

/// the player's wish, the sim run for the frame's share of sim time, and the camera put where
/// the sim has the player (or the followed body)
fn step(mut commands: Commands, time: Res<Time<Real>>, defs: Res<Defs>, mut view: ResMut<View>, mut play: ResMut<Play>) {
    let d = &defs.play;
    let dt = time.delta_secs_f64();
    let here = [view.cam.x, view.cam.y];
    let play = &mut *play;
    let player = play.sim.player.map(|i| play.sim.agents[i].id);
    let me = play.sim.views().into_iter().find(|v| Some(v.id) == player);
    // in flight the camera is free: the player stands still where it was left
    let on_foot = view.mode != Mode::Fly && view.cam.top.is_none();
    let mut cmds = vec![];
    if let (Some(me), true) = (&me, on_foot) {
        let walk = defs.controls.walk_speed;
        let (dir, fast) = if let Some(g) = &mut play.goal {
            let off = [g.p[0] - me.p[0], g.p[1] - me.p[1]];
            let dist = off[0].hypot(off[1]);
            if dist < g.best - d.stuck_m {
                (g.best, g.since) = (dist, 0.0);
            } else {
                g.since += dt;
            }
            if dist <= d.arrive || g.since > d.stuck_s {
                play.goal = None;
                if let Some(e) = play.marker.take() {
                    commands.entity(e).despawn();
                }
                ([0.0, 0.0], false)
            } else {
                ([off[0] / dist, off[1] / dist], false)
            }
        } else {
            let moved = play.last_cam.map_or([0.0, 0.0], |l| [here[0] - l[0], here[1] - l[1]]);
            let speed = moved[0].hypot(moved[1]) / dt.max(f64::EPSILON);
            if speed > 0.0 {
                let k = (speed / walk).min(1.0) / speed;
                ([moved[0] / dt * k, moved[1] / dt * k], speed > walk * d.run_share)
            } else {
                ([0.0, 0.0], false)
            }
        };
        let gait = if dir == [0.0, 0.0] { Gait::Still } else if fast { Gait::Run } else { Gait::Walk };
        cmds.push(Command::Steer { dir, gait });
    }
    play.owed += dt * d.speeds.get(play.speed).copied().unwrap_or(0.0);
    let tick = play.sim.clock.dt;
    let mut n = 0;
    while play.owed >= tick && n < d.max_ticks {
        play.sim.step(if n == 0 { &cmds } else { &[] });
        play.owed -= tick;
        n += 1;
    }
    if n == d.max_ticks {
        play.owed = 0.0;
    }
    let target = play.follow.or(player.filter(|_| on_foot));
    if let Some(v) = play.sim.views().into_iter().find(|v| Some(v.id) == target) {
        view.cam.x = v.p[0];
        view.cam.y = v.p[1];
    } else if play.follow.is_some() {
        play.follow = None;
    }
    play.last_cam = Some([view.cam.x, view.cam.y]);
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
    let now = play.sim.now();
    if at.is_some_and(|t| (now - t).abs() < defs.play.lights_s) {
        return;
    }
    *at = Some(now);
    let pts: Vec<Vec3> = play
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

/// the clock, the speed, the player's vitals and what the followed body is doing
fn readout(play: Res<Play>, defs: Res<Defs>, mut text: Query<&mut Text, With<Readout>>) {
    let s = &play.sim;
    let hour = s.clock.hour();
    let speed = defs.play.speeds.get(play.speed).copied().unwrap_or(0.0);
    let mut lines = vec![format!("{:02}:{:02}  {}", hour as u32, ((hour.fract()) * 60.0) as u32, if speed == 0.0 { "paused".to_string() } else { format!("x{speed}") })];
    if let Some(a) = s.player.map(|i| &s.agents[i]) {
        let v = &a.vitals;
        lines.push(format!("health {:.0}%  stamina {:.0}%  hunger {:.0}%  thirst {:.0}%", v.health * 100.0, v.stamina * 100.0, v.hunger * 100.0, v.thirst * 100.0));
        if let Some(i) = s.player {
            let can: Vec<String> = sim::act::actions(s, i).into_iter().map(|(slot, _, hint)| format!("{slot}: {hint}")).collect();
            lines.push(format!("{}  {}", sim::act::place(s, i), can.join("  ")));
        }
    }
    if let Some(a) = play.follow.and_then(|f| s.agents.iter().find(|a| a.id == f)) {
        let act = a.mind.activity().map_or("", |x| x.name.as_str());
        lines.push(format!("following {} ({}) {act}", if a.name.is_empty() { &a.body.t.kind } else { &a.name }, a.body.t.kind));
    }
    if play.goal.is_some() {
        lines.push("walking to the mark".into());
    }
    for mut t in &mut text {
        t.0 = lines.join("\n");
    }
}
