//! The feel of a heist: how tense the moment is, and what the picture does about it.
//!
//! * [`Tension`] is one smoothed `0..=1` number: the live scheme's heat, or the danger from people
//!   and dogs who have noticed the player. Music (`audio.rs`) and the visuals below both follow it.
//! * Visuals: as it climbs the view narrows (field of view closes in), a dark tunnel vignette and a
//!   red tint creep in from the edges, the picture throbs with a heartbeat and shakes a little.
//! * Camera beats: when someone spots the player the camera punches in and glances at them.
//! * Near-miss slow-mo: when somebody who was onto the player loses them at close range, time slows
//!   for a breath and a handwritten "phew" appears.
//!
//! Nothing here touches the sim: slow-mo only changes how fast the fixed step is fed.

use bevy::prelude::*;
use sim::core::EventKind;
use sim::humans::Alert;
use sim::{EntityId, World as SimWorld};

use crate::camera::{follow_player, CameraOverride, FollowCamera};
use crate::session::Session;
use crate::ui::humans::{figures, FigureKind, FigureView};
use crate::ui::overhead::{Overhead, HUD_Z};
use crate::ui::style::*;
use crate::Settings;

pub struct FeelPlugin;

impl Plugin for FeelPlugin {
    fn build(&self, app: &mut App) {
        // `URBAN_LIFE_TENSION=0.8` pins the tension (to look at a hot scheme without playing one).
        let forced = std::env::var("URBAN_LIFE_TENSION").ok().and_then(|v| v.parse::<f32>().ok()).map(|v| v.clamp(0.0, 1.0));
        app.insert_resource(ForcedTension(forced)).init_resource::<Tension>()
            .init_resource::<Beats>()
            .add_systems(Startup, spawn_overlay)
            .add_systems(Update, (update_tension, watch_world, slow_motion, update_overlay, update_caption).chain())
            .add_systems(Update, camera_feel.after(follow_player));
    }
}

/// How tense it is right now.
#[derive(Resource, Default, Clone, Copy, Debug)]
pub struct Tension {
    /// Smoothed `0..=1`: what music and visuals follow.
    pub level: f32,
    /// A scheme is running (its heat counts even at zero).
    pub live: bool,
    /// The live scheme's heat, `0..=1`.
    pub heat: f32,
    /// Danger from people and pets that have noticed the player, `0..=1`.
    pub danger: f32,
}

/// Distance (m) within which somebody's alert is the player's problem.
const NEAR: f32 = 30.0;

/// The un-smoothed tension target: `(live, heat, danger, target)`.
pub fn raw_tension(world: &SimWorld) -> (bool, f32, f32, f32) {
    let live = world.modules.schemes.active();
    let heat = live.map_or(0.0, |r| r.heat.clamp(0.0, 1.0));
    let you = world.shared.bodies.get(&world.shared.player).map(|b| b.pos);
    let mut danger = 0.0f32;
    if let Some(you) = you {
        for f in figures(world) {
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

/// Eases `level` toward `target`: up in about half a second, down over a few seconds.
pub fn ease_level(level: f32, target: f32, dt: f32) -> f32 {
    let rate = if target > level { 2.2 } else { 0.35 };
    let next = level + (target - level) * (1.0 - (-rate * dt).exp());
    next.clamp(0.0, 1.0)
}

#[derive(Resource)]
struct ForcedTension(Option<f32>);

fn update_tension(session: Res<Session>, time: Res<Time<Real>>, forced: Res<ForcedTension>, mut tension: ResMut<Tension>) {
    let (live, heat, danger, mut target) = raw_tension(session.sim().world());
    if let Some(f) = forced.0 {
        target = f;
    }
    tension.live = live;
    tension.heat = heat;
    tension.danger = danger;
    tension.level = ease_level(tension.level, target, time.delta_secs());
}

// ---------------------------------------------------------------------------------------------
// Beats: spotted and near miss
// ---------------------------------------------------------------------------------------------

/// Camera beat and slow-mo state (real-time seconds).
#[derive(Resource, Default)]
pub struct Beats {
    seen: usize,
    prev: Vec<(EntityId, Alert)>,
    /// A spotted beat: when it started, how long it lasts, and who to glance at (bevy coordinates).
    spotted: Option<(f32, f32, Vec3)>,
    slow_start: f32,
    slow_until: f32,
    last_slow: f32,
    /// Near-miss caption and when it fades.
    caption: Option<(&'static str, f32)>,
    /// A near miss that has not been heard yet (audio drains it).
    pub near_miss_pending: bool,
}

/// Shape of a beat: sharp attack, long fade. `x` is progress `0..=1`.
fn bell(x: f32) -> f32 {
    if !(0.0..1.0).contains(&x) {
        return 0.0;
    }
    (x / 0.12).min(1.0) * (1.0 - x).powi(2)
}

/// Was this a near miss: somebody who was onto the player lost them at close range.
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

    // Journal: somebody just noticed the player.
    let start = beats.seen.min(w.shared.journal.len());
    for e in &w.shared.journal[start..] {
        if let EventKind::AlertChanged { who, to } = &e.kind {
            let Some(f) = views.iter().find(|f| f.id == *who && f.visible) else { continue };
            let reach = if *to == Alert::Chasing { NEAR } else { 20.0 };
            if matches!(to, Alert::Curious | Alert::Chasing) && dist(f) < reach {
                let dur = if *to == Alert::Chasing { 1.4 } else { 0.9 };
                // Do not restart a beat that is still playing unless this one is a chase.
                let playing = beats.spotted.is_some_and(|(t0, d, _)| now < t0 + d);
                if !playing || *to == Alert::Chasing {
                    let tall = if f.kind == FigureKind::Human { 1.6 } else { 0.8 };
                    beats.spotted = Some((now, dur, crate::geom::to_bevy(f.pos, tall)));
                }
            }
        }
    }
    beats.seen = w.shared.journal.len();

    // Near miss: compare each figure's alert with the last frame.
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

/// Slow motion: the fixed step is fed more slowly for a moment, then eases back to full speed.
fn slow_motion(settings: Res<Settings>, real: Res<Time<Real>>, beats: Res<Beats>, mut virt: ResMut<Time<Virtual>>) {
    let now = real.elapsed_secs();
    let speed = if enabled(&settings) && now < beats.slow_until {
        let k = ((now - beats.slow_start) / (beats.slow_until - beats.slow_start)).clamp(0.0, 1.0);
        // Dives to 0.3x at once, holds, then eases back up over the last third.
        0.3 + 0.7 * ((k - 0.66) / 0.34).clamp(0.0, 1.0)
    } else {
        1.0
    };
    if (virt.relative_speed() - speed).abs() > 0.001 {
        virt.set_relative_speed(speed);
    }
}

/// Field of view for the current tension and beat: the view closes in as the heat climbs.
pub fn field_of_view(level: f32, pulse: f32, punch: f32) -> f32 {
    (1.0 - 0.13 * level) * (1.0 - 0.012 * level * pulse) - 0.16 * punch
}

/// Heartbeat shape `0..=1` at `t` seconds; quickens with tension (60 to 130 beats a minute).
pub fn heartbeat(t: f32, level: f32) -> f32 {
    let bpm = 60.0 + 70.0 * level;
    let ph = (t * bpm / 60.0).fract();
    // lub at 0, dub at 0.22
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
    if forced.0.is_some() || overhead.on || !enabled(&settings) {
        p.fov = 1.0;
        return;
    }
    let t = time.elapsed_secs();
    let lvl = tension.level;
    let punch = beats.spotted.map_or(0.0, |(t0, d, _)| bell((t - t0) / d));
    p.fov = field_of_view(lvl, heartbeat(t, lvl), punch);
    // Handheld shake: a faint tremor when tense, a jolt on a spotted beat.
    let amp = 0.0035 * lvl * lvl + 0.012 * punch;
    if amp > 0.0 {
        tf.rotation *= Quat::from_euler(EulerRot::YXZ, (t * 37.0).sin() * amp, (t * 29.0 + 1.0).sin() * amp, (t * 23.0).sin() * amp * 0.5);
    }
    // The glance: the camera turns part of the way toward whoever spotted the player.
    if let Some((t0, d, at)) = beats.spotted {
        let k = bell((t - t0) / d);
        if k > 0.0 {
            let want = Transform::from_translation(tf.translation).looking_at(at, Vec3::Y).rotation;
            tf.rotation = tf.rotation.slerp(want, 0.35 * k);
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Overlay: tunnel vignette, red tint, near-miss caption
// ---------------------------------------------------------------------------------------------

const RINGS: usize = 8;

#[derive(Component)]
struct Ring(usize);
#[derive(Component)]
struct Tint;
#[derive(Component)]
struct CaptionPanel;
#[derive(Component)]
struct CaptionText;

/// Layers sit under the overhead view and the HUD.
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

/// Edge darkness of ring `k` at tension `level`: strongest at the screen edge.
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
        // The tunnel breathes with the heartbeat.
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

#[cfg(test)]
mod tests {
    use super::*;
    use sim::{Sim, SimConfig};

    #[test]
    fn tension_is_zero_in_a_quiet_world() {
        let sim = Sim::new(SimConfig { seed: 3, species: sim::species::Species::Raccoon }, sim::map::test_map()).unwrap();
        let (live, heat, danger, target) = raw_tension(sim.world());
        assert!(!live && heat == 0.0 && danger == 0.0 && target == 0.0);
    }

    #[test]
    fn level_rises_fast_and_falls_slowly() {
        let up = ease_level(0.0, 1.0, 1.0);
        let down = 1.0 - ease_level(1.0, 0.0, 1.0);
        assert!(up > 0.8 && down < 0.4, "up {up} down {down}");
        assert!((0.0..=1.0).contains(&ease_level(0.5, 7.0, 100.0)));
    }

    #[test]
    fn heat_noticeably_changes_the_picture() {
        // Field of view closes in by well over a degree-worth of tension, vignette gets dark at the edge.
        assert!(field_of_view(0.0, 0.0, 0.0) - field_of_view(1.0, 0.0, 0.0) > 0.1);
        assert_eq!(ring_alpha(0, 0.0), 0.0);
        assert!(ring_alpha(0, 1.0) > 0.5);
        assert!(ring_alpha(0, 1.0) > ring_alpha(RINGS - 1, 1.0));
        // The heartbeat is quicker when tense.
        let beats = |lvl: f32| (0..6000).filter(|i| heartbeat(*i as f32 / 100.0, lvl) > 0.8 && heartbeat((*i as f32 - 1.0) / 100.0, lvl) <= 0.8).count();
        assert!(beats(1.0) > beats(0.0) + 20);
    }

    #[test]
    fn near_miss_needs_closeness_and_a_lost_alert() {
        assert!(is_near_miss(Alert::Chasing, Alert::Searching, 4.0));
        assert!(is_near_miss(Alert::Curious, Alert::Unaware, 6.0));
        assert!(!is_near_miss(Alert::Chasing, Alert::Searching, 25.0));
        assert!(!is_near_miss(Alert::Unaware, Alert::Curious, 3.0));
        assert!(!is_near_miss(Alert::Curious, Alert::Chasing, 3.0));
    }

    #[test]
    fn beats_have_a_sharp_attack_and_end() {
        assert_eq!(bell(-0.1), 0.0);
        assert_eq!(bell(1.0), 0.0);
        assert!(bell(0.12) > bell(0.6));
    }
}
