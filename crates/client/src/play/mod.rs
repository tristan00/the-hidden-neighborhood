#![allow(deprecated)]

mod actions;
mod feed;

use std::process::ExitCode;

use bevy::app::AppExit;
use bevy::prelude::*;
use mechanics::game::{Game, GameSpec};
use sim::map::{MapData, Vec2 as MapVec2};

use crate::devlevel::DevWorld;
use crate::drive::Driver;
use crate::minimap::Fog;
use crate::prefs::{Act, Binds};
use crate::screen::{AppPhase, SharedPipeline};
use crate::ui::settings::SettingsUi;
use crate::ui::style::{panel_border, text, INK, INK_DIM, PANEL_BG};
use crate::ui::widgets::{button, column, cover, pressed, Btn, Nav};
use crate::Settings;

pub use actions::{hostile_pet_near, pet_standoff_near, primary_hint, vocal_hint};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Overlay {
    #[default]
    None,
    Pause,
    Dead,
}

#[derive(Component, Clone, Debug)]
enum Press {
    Resume,
    Settings,
    Save,
    Load,
    MainMenu,
    Quit,
}

#[derive(Component)]
struct OverlayRoot;

#[derive(Resource, Default)]
pub struct PlayUi {
    overlay: Overlay,
    seen: usize,
    pub(super) seen_people: usize,
    pub hurt_flash: f32,
    ui_paused: bool,
    dirty: bool,
}

impl PlayUi {
    pub fn covered(&self) -> bool {
        self.overlay != Overlay::None
    }

    fn set(&mut self, o: Overlay) {
        if self.overlay != o {
            self.overlay = o;
            self.dirty = true;
        }
    }
}

pub(crate) fn build_world(pipe: &place::Pipeline, mut settings: Settings, on_preview: &mut dyn FnMut(&MapData)) -> Result<crate::sandbox::BuiltWorld, String> {
    let game = match (&settings.scenario, &settings.load) {
        (Some(sc), _) => Game::start_scenario(sc)?,
        (None, Some(name)) => Game::load_with(name, pipe)?,
        (None, None) => {
            let place = settings.place.clone().ok_or("--place is required")?;
            let size = if settings.size_given { settings.size as f64 } else { area::DEFAULT_SIZE_M };
            let spec = GameSpec { place, size_m: size, seed: settings.seed, species: settings.species, residents: settings.residents_cap };
            Game::start_at(spec, pipe, settings.hour.map(|h| h as u32))?
        }
    };
    let mut map = game.play().map().clone();
    on_preview(&map);
    let prepared = crate::sandbox::prepare_map(&mut map, &settings);
    let driver = Driver(game.play().world().shared.movers.drivers[&game.play().world().shared.player].clone());
    let me = game.me();
    let fog = Some(Fog::load(&map, settings.load.as_deref()));
    settings.menu = false;
    settings.game = true;
    settings.species = game.spec.species;
    settings.at = Some((me.x, me.y));
    settings.hour = Some(game.play().world().shared.clock.hour_f32());
    let mut world = DevWorld::new(game, None, None);
    world.playing = true;
    Ok(crate::sandbox::BuiltWorld { settings, map, prepared, town: None, course: None, driver: Some(driver), dev: Some(world), fog })
}

pub fn run(settings: Settings) -> ExitCode {
    match build_world(&place::Pipeline::default(), settings, &mut |_| {}) {
        Ok(b) => crate::sandbox::run_app(b.settings.clone(), Some(b)),
        Err(e) => {
            eprintln!("hidden_neighborhood: {e}");
            ExitCode::FAILURE
        }
    }
}

pub struct PlayPlugin;

impl Plugin for PlayPlugin {
    fn build(&self, app: &mut App) {
        let playing = |s: Res<Settings>| s.game;
        app.add_plugins(crate::hud::HudPlugin)
            .add_systems(
                Update,
                (
                    pause_key.run_if(playing),
                    keys.run_if(playing).run_if(resource_exists::<DevWorld>).run_if(resource_exists::<Driver>),
                    clicks.run_if(playing),
                    shade.run_if(playing),
                    sync_overlay.run_if(playing),
                )
                    .chain()
                    .before(crate::sandbox::drive_player)
                    .run_if(in_state(AppPhase::World)),
            )
            .add_systems(
                Update,
                (feed::refresh, feed::draw_world_cues)
                    .chain()
                    .run_if(playing)
                    .run_if(resource_exists::<DevWorld>)
                    .after(crate::sandbox::drive_player)
                    .run_if(in_state(AppPhase::World)),
            );
    }
}

pub fn dist(a: MapVec2, b: MapVec2) -> f32 {
    (a.x - b.x).hypot(a.y - b.y)
}

fn can_load(game: &Game) -> bool {
    Game::save_dir().join(format!("{}.log", game.spec.slot())).exists()
}

fn save_or_load(w: &mut DevWorld, driver: &mut Driver, fog: &mut Fog, pipe: &place::Pipeline, save: bool) -> bool {
    let slot = w.game.spec.slot();
    if save {
        let ok = w.game.save(&slot).is_ok();
        if ok {
            fog.save(&slot);
        }
        ok
    } else if w.game.restore_with(&slot, pipe).is_ok() {
        w.on_restore();
        driver.0 = w.player_driver().clone();
        *fog = Fog::load(w.sim().map(), Some(&slot));
        true
    } else {
        false
    }
}

fn pause_key(
    input: Res<ButtonInput<KeyCode>>,
    settings: Res<SettingsUi>,
    mm: Res<crate::minimap::Minimap>,
    w: Option<Res<DevWorld>>,
    mut ui: ResMut<PlayUi>,
) {
    if w.as_ref().is_some_and(|w| w.sim().is_over()) {
        ui.set(Overlay::Dead);
        return;
    }
    if settings.open || mm.big || !input.just_pressed(KeyCode::Escape) {
        return;
    }
    match ui.overlay {
        Overlay::None => ui.set(Overlay::Pause),
        Overlay::Pause => ui.set(Overlay::None),
        Overlay::Dead => {}
    }
}

#[allow(clippy::too_many_arguments)]
fn keys(
    binds: Binds,
    pointer: Res<crate::pointer::Pointer>,
    view: Option<Res<crate::sandbox::SandboxView>>,
    mm: Res<crate::minimap::Minimap>,
    pipe: Res<SharedPipeline>,
    mut w: ResMut<DevWorld>,
    ui: Res<PlayUi>,
    mut driver: ResMut<Driver>,
    mut fog: ResMut<Fog>,
) {
    if ui.covered() || mm.big || !binds.open() {
        return;
    }
    if binds.just_pressed(Act::Save) {
        save_or_load(&mut w, &mut driver, &mut fog, &pipe.0, true);
        return;
    }
    if binds.just_pressed(Act::Load) {
        save_or_load(&mut w, &mut driver, &mut fog, &pipe.0, false);
        return;
    }
    for act in [Act::Use, Act::Carry, Act::Knock, Act::Call, Act::Swipe] {
        if act == Act::Swipe && !pointer.captured {
            continue;
        }
        if binds.just_pressed(act) {
            if let Some(a) = actions::resolve_act(&w.game, act) {
                let cmd = if act == Act::Swipe {
                    if let Some(v) = &view {
                        let (s, c) = v.yaw.sin_cos();
                        let scale = sim::AXIS_MAX as f32;
                        mechanics::Command::Swipe { x: (-s * scale).round() as i16, y: (c * scale).round() as i16 }
                    } else {
                        a.command
                    }
                } else {
                    a.command
                };
                actions::act_cmd(&mut w, cmd);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn clicks(
    q: Query<(&Interaction, &Btn, &Press), Changed<Interaction>>,
    pipe: Res<SharedPipeline>,
    mut w: Option<ResMut<DevWorld>>,
    mut driver: Option<ResMut<Driver>>,
    mut fog: Option<ResMut<Fog>>,
    mut ui: ResMut<PlayUi>,
    mut settings: ResMut<SettingsUi>,
    mut next: ResMut<NextState<AppPhase>>,
    mut exit: MessageWriter<AppExit>,
) {
    for p in pressed(&q) {
        match p {
            Press::Resume => ui.set(Overlay::None),
            Press::Settings => settings.show(),
            Press::Save => {
                if let (Some(w), Some(d), Some(f)) = (w.as_deref_mut(), driver.as_deref_mut(), fog.as_deref_mut()) {
                    if save_or_load(w, d, f, &pipe.0, true) {
                        ui.set(Overlay::None);
                    }
                }
            }
            Press::Load => {
                if let (Some(w), Some(d), Some(f)) = (w.as_deref_mut(), driver.as_deref_mut(), fog.as_deref_mut()) {
                    if save_or_load(w, d, f, &pipe.0, false) {
                        ui.set(Overlay::None);
                    }
                }
            }
            Press::MainMenu => {
                ui.set(Overlay::None);
                next.set(AppPhase::Menu);
            }
            Press::Quit => {
                exit.write(AppExit::Success);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn shade(
    mut ui: ResMut<PlayUi>,
    settings: Res<SettingsUi>,
    mm: Res<crate::minimap::Minimap>,
    args: Res<Settings>,
    mut w: Option<ResMut<DevWorld>>,
    window: Query<&Window>,
    mut pointer: ResMut<crate::pointer::Pointer>,
    mut covered: ResMut<crate::prefs::Covered>,
    mut nav: ResMut<Nav>,
) {
    if let Some(mut w) = w.take().filter(|_| args.game) {
        let want_pause = ui.overlay == Overlay::Pause || settings.open;
        if want_pause {
            w.game.paused = true;
        } else if ui.ui_paused {
            w.game.paused = false;
        }
        ui.ui_paused = want_pause;
    }
    let cov = ui.covered() || settings.open;
    if covered.0 != cov {
        covered.0 = cov;
    }
    if nav.arrows != cov {
        nav.arrows = cov;
    }
    let focused = window.single().is_ok_and(|w| w.focused);
    let cap = focused && !ui.covered() && !settings.open && !mm.big && !args.scripted();
    if pointer.captured != cap {
        pointer.captured = cap;
    }
}

fn sync_overlay(
    mut commands: Commands,
    w: Option<Res<DevWorld>>,
    args: Res<Settings>,
    mut ui: ResMut<PlayUi>,
    roots: Query<Entity, With<OverlayRoot>>,
) {
    if !ui.dirty {
        return;
    }
    ui.dirty = false;
    for e in &roots {
        commands.entity(e).despawn();
    }
    if !ui.covered() {
        return;
    }
    let game = w.as_deref().filter(|_| args.game).map(|w| &w.game);
    let dead = ui.overlay == Overlay::Dead;
    commands
        .spawn((
            OverlayRoot,
            cover(),
            GlobalZIndex(40),
            BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.55)),
            bevy::ui::FocusPolicy::Block,
        ))
        .with_children(|root| {
            root.spawn((
                Node { width: Val::Px(320.0), padding: UiRect::all(Val::Px(22.0)), ..column(10.0) },
                BackgroundColor(PANEL_BG),
                panel_border(),
            ))
            .with_children(|p| {
                p.spawn((Text::new(if dead { "Out of health" } else { "Paused" }), text(24.0, INK)));
                if let Some(g) = game {
                    let clk = &g.play().world().shared.clock;
                    let mins = (clk.seconds_of_day() / 60) % 60;
                    p.spawn((Text::new(format!("Day {}  {:02}:{:02}", clk.day + 1, clk.hour(), mins)), text(13.0, INK_DIM)));
                }
                if !dead {
                    button(p, "Resume", Press::Resume, true, true, 0.0);
                    button(p, "Save", Press::Save, false, game.is_some(), 0.0);
                }
                if game.is_some_and(can_load) {
                    button(p, "Load last save", Press::Load, dead, true, 0.0);
                }
                if !dead {
                    button(p, "Settings", Press::Settings, false, true, 0.0);
                }
                button(p, "Main menu", Press::MainMenu, false, true, 0.0);
                button(p, "Quit", Press::Quit, false, true, 0.0);
            });
        });
}
