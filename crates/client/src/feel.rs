
use bevy::prelude::*;
use mechanics::Play;
use mechanics::EventKind;
use sim::humans::Alert;
use sim::EntityId;

use crate::camera::{follow_player, CameraOverride, FollowCamera};
use crate::session::Session;
use crate::ui::humans::{figures, FigureKind, FigureView};
use crate::ui::overhead::{Overhead, HUD_Z};
use crate::ui::style::*;
use crate::Settings;

pub struct FeelPlugin;

impl Plugin for FeelPlugin {
    fn build(&self, app: &mut App) {
        let forced = std::env::var("URBAN_LIFE_TENSION").ok().and_then(|v| v.parse::<f32>().ok()).map(|v| v.clamp(0.0, 1.0));
        app.insert_resource(ForcedTension(forced)).init_resource::<Tension>()
            .init_resource::<Beats>()
            .add_systems(Startup, spawn_overlay)
            .add_systems(Update, (update_tension, watch_world, slow_motion, update_overlay, update_caption).chain())
            .add_systems(Update, camera_feel.after(follow_player));
    }
}

#[derive(Resource, Default, Clone, Copy, Debug)]
pub struct Tension {
    pub level: f32,
    pub live: bool,
    pub heat: f32,
    pub danger: f32,
}

const NEAR: f32 = 30.0;

pub fn raw_tension(world: &Play) -> (bool, f32, f32, f32) {
    let live = world.modules.schemes.active();
    let heat = live.map_or(0.0, |r| r.heat.clamp(0.0, 1.0));
    let you = world.world().shared.bodies.get(&world.world().shared.player).map(|b| b.pos);
    let mut danger = 0.0f32;
    if let Some(you) = you {
        for f in figures(world.world()) {
            if !f.visible {
                continue;
            }
            let d = ((f.pos.x - you.x).powi(2) + (f.pos.y - you.y).powi(2)).sqrt();
            let (reach, weight) = match f.alert {
                Alert::Chasing => (NEAR, 1.0),
                Alert::Searching => (15.0, 0.55),
                Alert::Curious => (8.0, 0.3),
                Alert::Unaware => continue,
            };
            if d < reach {
                danger = danger.max(weight * (1.0 - 0.5 * d / reach));
            }
        }
    }
    let scheme = if live.is_some() { 0.12 + 0.88 * heat } else { 0.0 };
    (live.is_some(), heat, danger, scheme.max(danger * 0.85))
}

pub fn ease_level(level: f32, target: f32, dt: f32) -> f32 {
    let rate = if target > level { 2.2 } else { 0.35 };
    let next = level + (target - level) * (1.0 - (-rate * dt).exp());
    next.clamp(0.0, 1.0)
}

#[derive(Resource)]
struct ForcedTension(Option<f32>);

fn update_tension(session: Res<Session>, time: Res<Time<Real>>, forced: Res<ForcedTension>, mut tension: ResMut<Tension>) {
    let (live, heat, danger, mut target) = raw_tension(session.sim());
    if let Some(f) = forced.0 {
        target = f;
    }
    tension.live = live;
    tension.heat = heat;
    tension.danger = danger;
    tension.level = ease_level(tension.level, target, time.delta_secs());
}


#[derive(Resource, Default)]
pub struct Beats {
    seen: usize,
    prev: Vec<(EntityId, Alert)>,
    spotted: Option<(f32, f32, Vec3)>,
    slow_start: f32,
    slow_until: f32,
    last_slow: f32,
    caption: Option<(&'static str, f32)>,
    pub near_miss_pending: bool,
}

fn bell(x: f32) -> f32 {
    if !(0.0..1.0).contains(&x) {
        return 0.0;
    }
    (x / 0.12).min(1.0) * (1.0 - x).powi(2)
}

pub fn is_near_miss(before: Alert, now: Alert, distance: f32) -> bool {
    distance < 10.0
        && matches!(
            (before, now),
            (Alert::Chasing, Alert::Searching) | (Alert::Chasing, Alert::Unaware) | (Alert::Searching, Alert::Unaware) | (Alert::Curious, Alert::Unaware)
        )
}

fn enabled(settings: &Settings) -> bool {
    settings.replay.is_none() && !settings.gallery && (settings.screenshot.is_none() || std::env::var_os("URBAN_LIFE_TENSION").is_some())
}

fn watch_world(session: Res<Session>, settings: Res<Settings>, time: Res<Time<Real>>, mut beats: ResMut<Beats>) {
    let w = session.sim().world();
    let now = time.elapsed_secs();
    let Some(you) = w.shared.bodies.get(&w.shared.player).map(|b| b.pos) else { return };
    let views = figures(w);
    let dist = |f: &FigureView| ((f.pos.x - you.x).powi(2) + (f.pos.y - you.y).powi(2)).sqrt();

    let start = beats.seen.min(session.sim().journal().len());
    for e in &session.sim().journal()[start..] {
        if let EventKind::AlertChanged { who, to } = &e.kind {
            let Some(f) = views.iter().find(|f| f.id == *who && f.visible) else { continue };
            let reach = if *to == Alert::Chasing { NEAR } else { 20.0 };
            if matches!(to, Alert::Curious | Alert::Chasing) && dist(f) < reach {
                let dur = if *to == Alert::Chasing { 1.4 } else { 0.9 };
                let playing = beats.spotted.is_some_and(|(t0, d, _)| now < t0 + d);
                if !playing || *to == Alert::Chasing {
                    let tall = if f.kind == FigureKind::Human { 1.6 } else { 0.8 };
                    beats.spotted = Some((now, dur, crate::geom::to_bevy(f.pos, tall)));
                }
            }
        }
    }
    beats.seen = session.sim().journal().len();

    if enabled(&settings) {
        let mut hit = false;
        for f in views.iter().filter(|f| f.visible) {
            if let Some((_, before)) = beats.prev.iter().find(|(id, _)| *id == f.id) {
                hit |= is_near_miss(*before, f.alert, dist(f));
            }
        }
        if hit && now - beats.last_slow > 8.0 {
            beats.slow_start = now;
            beats.slow_until = now + 1.5;
            beats.last_slow = now;
            beats.caption = Some((PHEW[(w.shared.tick as usize / 7) % PHEW.len()], now + 3.0));
            beats.near_miss_pending = true;
        }
    }
    beats.prev = views.iter().map(|f| (f.id, f.alert)).collect();
}

const PHEW: [&str; 3] = ["Phew. That was close.", "Too close. Breathe.", "They looked right at you..."];

fn slow_motion(settings: Res<Settings>, real: Res<Time<Real>>, beats: Res<Beats>, mut virt: ResMut<Time<Virtual>>) {
    let now = real.elapsed_secs();
    let speed = if enabled(&settings) && now < beats.slow_until {
        let k = ((now - beats.slow_start) / (beats.slow_until - beats.slow_start)).clamp(0.0, 1.0);
        0.3 + 0.7 * ((k - 0.66) / 0.34).clamp(0.0, 1.0)
    } else {
        1.0
    };
    if (virt.relative_speed() - speed).abs() > 0.001 {
        virt.set_relative_speed(speed);
    }
}

pub fn field_of_view(level: f32, pulse: f32, punch: f32) -> f32 {
    (1.0 - 0.13 * level) * (1.0 - 0.012 * level * pulse) - 0.16 * punch
}

pub fn heartbeat(t: f32, level: f32) -> f32 {
    let bpm = 60.0 + 70.0 * level;
    let ph = (t * bpm / 60.0).fract();
    let lub = (-((ph) / 0.06).powi(2)).exp();
    let dub = 0.6 * (-((ph - 0.22) / 0.06).powi(2)).exp();
    lub.max(dub)
}

#[allow(clippy::too_many_arguments)]
fn camera_feel(
    settings: Res<Settings>,
    time: Res<Time<Real>>,
    tension: Res<Tension>,
    beats: Res<Beats>,
    forced: Res<CameraOverride>,
    overhead: Res<Overhead>,
    mut cam: Query<(&mut Projection, &mut Transform), With<FollowCamera>>,
) {
    let Ok((mut proj, mut tf)) = cam.single_mut() else { return };
    let Projection::Perspective(p) = &mut *proj else { return };
    if let Some(fov) = settings.cam_fov { p.fov = fov.to_radians(); return; }
    if forced.0.is_some() || overhead.on || !enabled(&settings) {
        p.fov = 1.0;
        return;
    }
    let t = time.elapsed_secs();
    let lvl = tension.level;
    let punch = beats.spotted.map_or(0.0, |(t0, d, _)| bell((t - t0) / d));
    p.fov = field_of_view(lvl, heartbeat(t, lvl), punch);
    let amp = 0.0035 * lvl * lvl + 0.012 * punch;
    if amp > 0.0 {
        tf.rotation *= Quat::from_euler(EulerRot::YXZ, (t * 37.0).sin() * amp, (t * 29.0 + 1.0).sin() * amp, (t * 23.0).sin() * amp * 0.5);
    }
    if let Some((t0, d, at)) = beats.spotted {
        let k = bell((t - t0) / d);
        if k > 0.0 {
            let want = Transform::from_translation(tf.translation).looking_at(at, Vec3::Y).rotation;
            tf.rotation = tf.rotation.slerp(want, 0.35 * k);
        }
    }
}


const RINGS: usize = 8;

#[derive(Component)]
struct Ring(usize);
#[derive(Component)]
struct Tint;
#[derive(Component)]
struct CaptionPanel;
#[derive(Component)]
struct CaptionText;

const FEEL_Z: i32 = 2;

fn spawn_overlay(mut commands: Commands) {
    for k in 0..RINGS {
        let inset = Val::Px(k as f32 * 12.0);
        commands.spawn((
            Node { position_type: PositionType::Absolute, left: inset, right: inset, top: inset, bottom: inset, border: UiRect::all(Val::Px(12.0)), ..default() },
            BorderColor::all(Color::srgba(0.02, 0.0, 0.04, 0.0)),
            GlobalZIndex(FEEL_Z),
            Visibility::Hidden,
            Ring(k),
        ));
    }
    commands.spawn((
        Node { position_type: PositionType::Absolute, width: Val::Percent(100.0), height: Val::Percent(100.0), ..default() },
        BackgroundColor(Color::srgba(0.8, 0.08, 0.04, 0.0)),
        GlobalZIndex(FEEL_Z),
        Visibility::Hidden,
        Tint,
    ));
    commands
        .spawn((
            Node { left: Val::Percent(50.0), top: Val::Px(120.0), margin: UiRect::left(Val::Px(-170.0)), width: Val::Px(340.0), ..panel() },
            BackgroundColor(PANEL_BG),
            panel_border(),
            GlobalZIndex(HUD_Z),
            Visibility::Hidden,
            CaptionPanel,
        ))
        .with_children(|p| {
            p.spawn((Text::new(""), text(TEXT_SIZE + 2.0, INK), CaptionText));
        });
}

pub fn ring_alpha(k: usize, level: f32) -> f32 {
    let f = 1.0 - k as f32 / RINGS as f32;
    (level * 0.62 * f.powf(1.6)).clamp(0.0, 0.85)
}

fn update_overlay(
    settings: Res<Settings>,
    time: Res<Time<Real>>,
    tension: Res<Tension>,
    mut rings: Query<(&Ring, &mut BorderColor, &mut Visibility), Without<Tint>>,
    mut tint: Query<(&mut BackgroundColor, &mut Visibility), (With<Tint>, Without<Ring>)>,
) {
    let on = enabled(&settings);
    let lvl = if on { tension.level } else { 0.0 };
    let beat = heartbeat(time.elapsed_secs(), lvl);
    for (r, mut border, mut vis) in &mut rings {
        let a = ring_alpha(r.0, lvl) * (1.0 + 0.25 * beat);
        *border = BorderColor::all(Color::srgba(0.03, 0.0, 0.05, a.min(0.9)));
        *vis = if a > 0.01 { Visibility::Inherited } else { Visibility::Hidden };
    }
    if let Ok((mut bg, mut vis)) = tint.single_mut() {
        let a = if lvl > 0.2 { (lvl - 0.2) * 0.11 + 0.04 * beat * lvl } else { 0.0 };
        bg.0 = Color::srgba(0.85, 0.08, 0.04, a);
        *vis = if a > 0.004 { Visibility::Inherited } else { Visibility::Hidden };
    }
}

fn update_caption(
    time: Res<Time<Real>>,
    beats: Res<Beats>,
    mut panel: Query<&mut Visibility, With<CaptionPanel>>,
    mut label: Query<&mut Text, With<CaptionText>>,
) {
    let now = time.elapsed_secs();
    let shown = beats.caption.filter(|(_, until)| now < *until);
    if let Ok(mut v) = panel.single_mut() {
        *v = if shown.is_some() { Visibility::Inherited } else { Visibility::Hidden };
    }
    if let Ok(mut t) = label.single_mut() {
        **t = shown.map(|(s, _)| s.to_string()).unwrap_or_default();
    }
}
