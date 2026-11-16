//! `--screenshot DIR`: renders the neighbourhood by day, dusk and night, plus the whole cast of
//! creatures, to PNGs in DIR (the committed ones live in `docs/screens`), then quits.
//! `--screenshot FILE.png` takes one picture of the current view after `--screenshot-at` seconds.

use std::path::PathBuf;

use bevy::app::AppExit;
use bevy::prelude::*;
use bevy::render::view::screenshot::{save_to_disk, Screenshot};

use crate::camera::CameraOverride;
use crate::gallery;
use crate::lighting::PinnedHour;
use crate::Settings;

#[derive(Clone, Copy)]
enum View {
    /// The real gameplay camera behind the animal.
    Follow,
    /// A fixed camera: (eye, look-at), Bevy coordinates.
    Fixed(Vec3, Vec3),
    /// One row of the gallery.
    Row(usize),
}

struct Shot {
    name: &'static str,
    hour: f32,
    view: View,
}

/// A low look along the main road of the test map, lamps and lit windows in view.
const STREET: View = View::Fixed(Vec3::new(30.0, 1.2, -98.5), Vec3::new(100.0, 2.5, -100.0));
/// The same street from the other end, lamp and lit houses in view.
const CORNER: View = View::Fixed(Vec3::new(66.0, 1.2, -92.0), Vec3::new(30.0, 2.5, -118.0));

const SHOTS: &[Shot] = &[
    Shot { name: "street-day", hour: 13.0, view: STREET },
    Shot { name: "street-dusk", hour: 19.6, view: CORNER },
    Shot { name: "street-night", hour: 22.0, view: STREET },
    Shot { name: "follow-day", hour: 13.0, view: View::Follow },
    Shot { name: "follow-night", hour: 22.0, view: View::Follow },
    Shot { name: "cast-mammals-1", hour: 13.0, view: View::Row(0) },
    Shot { name: "cast-mammals-2", hour: 13.0, view: View::Row(1) },
    Shot { name: "cast-birds-1", hour: 13.0, view: View::Row(2) },
    Shot { name: "cast-birds-2", hour: 13.0, view: View::Row(3) },
    Shot { name: "cast-people-and-pets", hour: 13.0, view: View::Row(4) },
    Shot { name: "cast-night", hour: 22.0, view: View::Row(0) },
];

/// Frames and seconds to let lighting, shadows and fog settle before a picture. Render pipelines
/// compile in the background, so wall-clock time matters as much as frame count.
const SETTLE_FRAMES: u32 = 30;
const SETTLE_SECS: f32 = 1.2;
/// The first picture also waits for the window and the first pipelines to come up.
const FIRST_SETTLE_SECS: f32 = 3.0;

#[derive(Default)]
struct Run {
    shot: usize,
    frames: u32,
    started: f32,
    taken_at: u32,
    taken: bool,
    /// File size at the last check; the picture is done once it stops growing.
    last_len: u64,
}

impl Settings {
    /// `Some(dir)` when `--screenshot` names a directory (the full tour) rather than one PNG.
    pub fn screenshot_dir(&self) -> Option<&PathBuf> {
        self.screenshot.as_ref().filter(|p| p.extension().is_none())
    }
}

pub struct ShotsPlugin;

impl Plugin for ShotsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, (single_shot, tour));
    }
}

fn single_shot(settings: Res<Settings>, time: Res<Time>, mut commands: Commands, mut done: Local<bool>) {
    if let (Some(path), false) = (&settings.screenshot, *done) {
        if settings.screenshot_dir().is_none() && time.elapsed_secs() >= settings.screenshot_at {
            *done = true;
            commands.spawn(Screenshot::primary_window()).observe(save_to_disk(path.clone()));
        }
    }
}

fn tour(
    settings: Res<Settings>,
    time: Res<Time>,
    mut run: Local<Run>,
    mut commands: Commands,
    mut hour: ResMut<PinnedHour>,
    mut forced: ResMut<CameraOverride>,
    mut exit: MessageWriter<AppExit>,
) {
    let Some(dir) = settings.screenshot_dir() else { return };
    let Some(shot) = SHOTS.get(run.shot) else {
        exit.write(AppExit::Success);
        return;
    };
    let path = dir.join(format!("{}.png", shot.name));
    if run.frames == 0 {
        std::fs::create_dir_all(dir).ok();
        let _ = std::fs::remove_file(&path);
        run.started = time.elapsed_secs();
        hour.0 = Some(shot.hour);
        forced.0 = match shot.view {
            View::Follow => None,
            View::Fixed(eye, look) => Some(Transform::from_translation(eye).looking_at(look, Vec3::Y)),
            View::Row(i) => Some(gallery::row_pose(i)),
        };
    }
    run.frames += 1;
    let wait = if run.shot == 0 { FIRST_SETTLE_SECS } else { SETTLE_SECS };
    let ready = run.frames >= SETTLE_FRAMES && time.elapsed_secs() - run.started >= wait;
    if ready && !run.taken {
        run.taken = true;
        run.taken_at = run.frames;
        commands.spawn(Screenshot::primary_window()).observe(save_to_disk(path.clone()));
    }
    if run.taken && run.frames > run.taken_at + 4 {
        let len = path.metadata().map_or(0, |m| m.len());
        if len > 0 && len == run.last_len {
            println!("screenshot {}", path.display());
            *run = Run { shot: run.shot + 1, ..default() };
        } else {
            run.last_len = len;
        }
    }
}
