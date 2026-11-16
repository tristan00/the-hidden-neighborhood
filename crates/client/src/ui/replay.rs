//! Replay of a saved action log (started from the menu or with `--replay LOG`): a banner with
//! progress, the hash-check verdict and playback speed. The sim is driven by the log (see
//! `session.rs`); here the player only watches, speeds up, slows down or pauses.
//!
//! Keys: `+` / `-` change speed (1x to 64x), Space pauses, Esc quits.

use bevy::prelude::*;

use super::overhead::HUD_Z;
use super::style::*;
use crate::session::{ReplayStatus, Session};

const SPEEDS: [f32; 7] = [1.0, 2.0, 4.0, 8.0, 16.0, 32.0, 64.0];

pub struct ReplayUiPlugin;

impl Plugin for ReplayUiPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(PlaybackSpeed(0))
            .add_systems(Startup, spawn_banner.run_if(is_replay))
            .add_systems(Update, (playback_keys, update_banner).chain().run_if(is_replay));
    }
}

pub fn is_replay(session: Option<Res<Session>>) -> bool {
    session.is_some_and(|s| s.replay.is_some())
}

#[derive(Resource)]
struct PlaybackSpeed(usize);

#[derive(Component)]
struct BannerTitle;
#[derive(Component)]
struct BannerLine;
#[derive(Component)]
struct BannerVerdict;

fn spawn_banner(mut commands: Commands) {
    commands
        .spawn((
            Node {
                left: Val::Percent(50.0),
                top: Val::Px(16.0),
                margin: UiRect::left(Val::Px(-230.0)),
                width: Val::Px(460.0),
                ..panel()
            },
            BackgroundColor(PANEL_BG),
            panel_border(),
            GlobalZIndex(HUD_Z),
        ))
        .with_children(|p| {
            p.spawn((Text::new(""), text(TEXT_SIZE + 2.0, INK), BannerTitle));
            p.spawn((Text::new(""), text(SMALL_SIZE, INK_DIM), BannerLine));
            p.spawn((Text::new(""), text(SMALL_SIZE, INK), BannerVerdict));
            p.spawn((Text::new("+ / -  speed      Space  pause      Esc  quit"), text(SMALL_SIZE, INK_DIM)));
        });
}

fn playback_keys(keys: Res<ButtonInput<KeyCode>>, mut speed: ResMut<PlaybackSpeed>, mut time: ResMut<Time<Virtual>>) {
    let faster = keys.just_pressed(KeyCode::Equal) || keys.just_pressed(KeyCode::NumpadAdd);
    let slower = keys.just_pressed(KeyCode::Minus) || keys.just_pressed(KeyCode::NumpadSubtract);
    if faster {
        speed.0 = (speed.0 + 1).min(SPEEDS.len() - 1);
    }
    if slower {
        speed.0 = speed.0.saturating_sub(1);
    }
    if keys.just_pressed(KeyCode::Space) {
        if time.is_paused() {
            time.unpause();
        } else {
            time.pause();
        }
    }
    if faster || slower {
        time.set_relative_speed(SPEEDS[speed.0]);
    }
}

fn update_banner(
    session: Res<Session>,
    speed: Res<PlaybackSpeed>,
    time: Res<Time<Virtual>>,
    mut title: Query<&mut Text, (With<BannerTitle>, Without<BannerLine>, Without<BannerVerdict>)>,
    mut line: Query<&mut Text, (With<BannerLine>, Without<BannerTitle>, Without<BannerVerdict>)>,
    mut verdict: Query<(&mut Text, &mut TextColor), (With<BannerVerdict>, Without<BannerTitle>, Without<BannerLine>)>,
) {
    let Some(r) = &session.replay else { return };
    let total = r.log.ticks();
    let tick = session.sim().tick().min(total);
    let w = &session.sim().world().shared;
    let paused = if time.is_paused() { "  (paused)" } else { "" };
    if let Ok(mut t) = title.single_mut() {
        t.0 = format!("Replay - {} in {}", w.species.name(), r.place);
    }
    if let Ok(mut l) = line.single_mut() {
        l.0 = format!(
            "{}\nday {}   tick {tick} / {total}   {}x{paused}",
            r.name,
            w.clock.day,
            SPEEDS[speed.0]
        );
    }
    if let Ok((mut v, mut c)) = verdict.single_mut() {
        let (msg, col) = match &r.status {
            ReplayStatus::Playing => ("checking every tick against the recording...".to_string(), INK_DIM),
            ReplayStatus::Verified => (format!("Done: all {total} ticks re-simulated, every state hash matched."), INK),
            ReplayStatus::Diverged { tick, expected, actual } => (
                format!("Stopped: the state differs from the recording at tick {tick} (log {expected:016x}, replay {actual:016x})."),
                WARN,
            ),
        };
        v.0 = msg;
        c.0 = col;
    }
}
