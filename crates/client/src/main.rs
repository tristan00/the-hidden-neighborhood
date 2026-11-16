//! `pest_heist`: the Bevy client. Drives the deterministic sim at a fixed 20 Hz, renders its
//! state, sends player `Command`s and records the action log (written on quit).
//! See ARCHITECTURE.md ("Client plugin pattern").
//!
//! Usage: pest_heist [--seed N] [--species NAME] [--map NAME] [--log PATH]
//!                   [--demo] [--quit-after SECS] [--screenshot PATH] [--headless --ticks N]

mod animal;
mod camera;
mod demo;
mod geom;
mod headless;
mod input;
mod scene;
mod session;
mod ui;

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

use bevy::app::AppExit;
use bevy::prelude::*;
use sim::species::Species;

/// Command-line settings, available to every plugin as a resource.
#[derive(Resource, Clone, Debug)]
pub struct Settings {
    pub seed: u64,
    pub species: Species,
    pub map: String,
    pub log_path: PathBuf,
    /// Scripted walk instead of keyboard input.
    pub demo: bool,
    /// Quit automatically after this many seconds.
    pub quit_after: Option<f32>,
    /// No window: run the scripted walk for `ticks` ticks.
    pub headless: bool,
    pub ticks: u64,
    /// Save a screenshot of the window after `screenshot_at` seconds (smoke tests).
    pub screenshot: Option<PathBuf>,
    pub screenshot_at: f32,
    /// Starting camera distance in metres.
    pub cam_distance: f32,
}

fn parse_args(mut it: impl Iterator<Item = String>) -> Result<Settings, String> {
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let mut s = Settings {
        seed: 1,
        species: Species::Raccoon,
        map: mapgen::TEST_MAP_NAME.to_string(),
        log_path: PathBuf::from(format!("logs/session-{secs}.log")),
        demo: false,
        quit_after: None,
        headless: false,
        ticks: 400,
        screenshot: None,
        screenshot_at: 5.0,
        cam_distance: 8.0,
    };
    while let Some(flag) = it.next() {
        let mut val = |name: &str| it.next().ok_or_else(|| format!("{name} needs a value"));
        match flag.as_str() {
            "--seed" => s.seed = val("--seed")?.parse().map_err(|_| "bad --seed")?,
            "--ticks" => s.ticks = val("--ticks")?.parse().map_err(|_| "bad --ticks")?,
            "--map" => s.map = val("--map")?,
            "--log" | "--save-log" => s.log_path = PathBuf::from(val("--log")?),
            "--quit-after" => {
                s.quit_after = Some(val("--quit-after")?.parse().map_err(|_| "bad --quit-after")?)
            }
            "--species" => {
                let v = val("--species")?;
                s.species = Species::parse(&v).ok_or(format!("unknown species '{v}'"))?;
            }
            "--screenshot" => s.screenshot = Some(PathBuf::from(val("--screenshot")?)),
            "--screenshot-at" => {
                s.screenshot_at = val("--screenshot-at")?.parse().map_err(|_| "bad --screenshot-at")?
            }
            "--cam-distance" => {
                s.cam_distance = val("--cam-distance")?.parse().map_err(|_| "bad --cam-distance")?
            }
            "--demo" => s.demo = true,
            "--headless" => s.headless = true,
            other => return Err(format!("unknown argument '{other}'")),
        }
    }
    Ok(s)
}

fn quit_after_timer(settings: Res<Settings>, time: Res<Time>, mut exit: MessageWriter<AppExit>) {
    if let Some(t) = settings.quit_after {
        if time.elapsed_secs() >= t {
            exit.write(AppExit::Success);
        }
    }
}

fn screenshot_timer(
    settings: Res<Settings>,
    time: Res<Time>,
    mut commands: Commands,
    mut done: Local<bool>,
) {
    if let (Some(path), false) = (&settings.screenshot, *done) {
        if time.elapsed_secs() >= settings.screenshot_at {
            *done = true;
            commands
                .spawn(bevy::render::view::screenshot::Screenshot::primary_window())
                .observe(bevy::render::view::screenshot::save_to_disk(path.clone()));
        }
    }
}

fn main() -> ExitCode {
    let settings = match parse_args(std::env::args().skip(1)) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("pest_heist: {e}");
            return ExitCode::FAILURE;
        }
    };
    if settings.headless {
        return match headless::run(&settings) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("pest_heist: {e}");
                ExitCode::FAILURE
            }
        };
    }
    let exit = App::new()
        .add_plugins(DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window { title: "Pest Heist".into(), ..default() }),
            ..default()
        }))
        .insert_resource(settings)
        .add_plugins((
            session::SessionPlugin,
            camera::CameraPlugin,
            input::InputPlugin,
            scene::ScenePlugin,
            animal::AnimalPlugin,
            ui::UiPlugin,
        ))
        .add_systems(Update, (quit_after_timer, screenshot_timer))
        .run();
    match exit {
        AppExit::Success => ExitCode::SUCCESS,
        AppExit::Error(_) => ExitCode::FAILURE,
    }
}
