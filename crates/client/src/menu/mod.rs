mod launch;
mod saves;
mod state;
mod tiles;
mod view;

use std::sync::atomic::AtomicBool;
use std::sync::mpsc::channel;
use std::sync::Arc;

use area_describer::gather::Status;
use bevy::app::AppExit;
use bevy::input::keyboard::KeyboardInput;
use bevy::prelude::*;

use crate::screen::{AppPhase, SharedPipeline};
use crate::ui::settings::SettingsUi;
use crate::Settings;

use launch::{BuildMsg, Launch};
use state::{exec_step, Menu, Screen, NIGHT};

#[derive(Component)]
struct MenuCamera;

pub struct MenuPlugin;

impl Plugin for MenuPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(Menu::new())
            .add_systems(OnEnter(AppPhase::Menu), enter_menu)
            .add_systems(OnExit(AppPhase::Menu), exit_menu)
            .add_systems(
                Update,
                (
                    state::navigation,
                    state::script,
                    state::typing,
                    state::clicks,
                    saves::collect_saves,
                    state::collect_search,
                    tiles::collect_tiles,
                    tiles::drag_box,
                    launch::drive_launch,
                    tour,
                    view::sync_ui,
                    view::sync_map,
                    view::tick_loading,
                    tiles::update_box,
                )
                    .chain()
                    .run_if(in_state(AppPhase::Menu)),
            );
    }
}

fn enter_menu(mut commands: Commands, mut clear: ResMut<ClearColor>, pipe: Res<SharedPipeline>, mut menu: ResMut<Menu>) {
    clear.0 = NIGHT;
    commands.spawn((MenuCamera, Camera2d));
    menu.goto(Screen::Title, &pipe.0);
    menu.rescan_saves();
}

fn exit_menu(mut commands: Commands, mut menu: ResMut<Menu>, roots: Query<Entity, With<view::MenuRoot>>, cams: Query<Entity, With<MenuCamera>>) {
    for e in roots.iter().chain(cams.iter()) {
        commands.entity(e).despawn();
    }
    menu.launch = None;
}

const TOUR: &[(&str, &[&str])] = &[
    ("menu-title", &["screen title"]),
    ("menu-start", &["screen start"]),
    ("menu-address", &["search 29 hancock st, lexington, ma 02420"]),
    ("menu-street", &["search 1500 n lamar blvd austin tx", "mode sandbox"]),
    ("menu-missing", &["search zzzzqqqq"]),
    ("menu-saves", &["screen saves"]),
    ("settings-controls", &["screen title", "settings controls"]),
    ("settings-camera", &["settings camera"]),
    ("settings-display", &["settings display"]),
    ("menu-loading", &[]),
    ("menu-failed", &[]),
];

#[derive(Default)]
struct TourRun {
    step: usize,
    frames: u32,
    started: f32,
    taken_at: Option<u32>,
    last_len: u64,
}

#[allow(clippy::too_many_arguments)]
fn tour(
    settings: Res<Settings>,
    pipe: Res<SharedPipeline>,
    time: Res<Time>,
    mut menu: ResMut<Menu>,
    mut panel: ResMut<SettingsUi>,
    mut run: Local<TourRun>,
    mut commands: Commands,
    mut exit: MessageWriter<AppExit>,
    mut keys: MessageWriter<KeyboardInput>,
    windows: Query<Entity, With<Window>>,
) {
    let Some(dir) = settings.screenshot_dir() else { return };
    let Ok(window) = windows.single() else { return };
    let Some((name, steps)) = TOUR.get(run.step) else {
        exit.write(AppExit::Success);
        return;
    };
    let path = dir.join(format!("{name}.png"));
    if run.frames == 0 {
        let _ = std::fs::create_dir_all(dir);
        let _ = std::fs::remove_file(&path);
        run.started = time.elapsed_secs();
        panel.hide();
        for s in *steps {
            if let Some(page) = s.strip_prefix("settings ") {
                panel.show();
                panel.page(page);
            } else if let Err(e) = exec_step(&mut menu, s, &settings, &pipe.0, &mut exit, &mut keys, window) {
                eprintln!("tour: {e}");
                exit.write(AppExit::Error(std::num::NonZeroU8::new(1).unwrap()));
            }
        }
        if *name == "menu-loading" {
            menu.goto(Screen::Loading, &pipe.0);
            let (tx, rx) = channel();
            for (name, status) in [("OpenStreetMap", Status::Loaded), ("Overture buildings", Status::Loaded), ("MassGIS 15 cm", Status::Unavailable), ("USGS 3DEP LiDAR", Status::Loading), ("Surface rasters", Status::Skipped), ("AllThePlaces", Status::Waiting)] {
                let _ = tx.send(BuildMsg::Source(name.into(), status));
            }
            menu.launch = Some(Launch::new("Biscuit, 29 Hancock Street".into(), None, Some(rx), Arc::new(AtomicBool::new(false))));
        }
        if let Some(l) = menu.launch.as_mut().filter(|_| *name == "menu-failed") {
            l.fail("A map could not be made here. Try moving the box or changing its size.", "tour");
        }
        menu.mark_all();
    }
    run.frames += 1;
    let wait = if run.step == 0 { 4.0 } else { 2.5 };
    if run.taken_at.is_none() && run.frames >= 30 && time.elapsed_secs() - run.started >= wait && !menu.busy() {
        run.taken_at = Some(run.frames);
        crate::shots::capture(&mut commands, path.clone());
    }
    if let Some(at) = run.taken_at {
        if run.frames > at + 4 && crate::shots::written(&path, &mut run.last_len) {
            println!("screenshot {}", path.display());
            *run = TourRun { step: run.step + 1, ..default() };
        }
    }
}
