#![allow(deprecated)]

mod actions;
mod feed;
mod shelter;

use std::collections::BTreeMap;
use std::process::ExitCode;
use std::sync::mpsc::Receiver;
use std::sync::Mutex;

use bevy::app::AppExit;
use bevy::prelude::*;
use mechanics::api::Request;
use mechanics::calls::CallKind;
use mechanics::game::{Game, GameSpec};
use mechanics::Command;
use sim::map::{MapData, Vec2 as MapVec2};

use crate::devlevel::DevWorld;
use crate::drive::Driver;
use crate::minimap::Fog;
use crate::prefs::{Act, Binds};
use crate::screen::{AppPhase, SharedPipeline};
use crate::ui::settings::SettingsUi;
use crate::ui::widgets::{pressed, Btn, Nav};
use crate::Settings;

pub use actions::prompts;
pub use feed::refresh;

const TOAST_SECS: f32 = 5.0;
const NOTICE_M: f32 = 40.0;
const AT_HOME_M: f32 = 6.0;
const ORDERS: [(Act, &str); 5] = [(Act::Follow, "follow"), (Act::Stay, "stay"), (Act::Attack, "attack"), (Act::Decoy, "decoy"), (Act::Escape, "escape")];
const AIMED: [(Act, &str); 4] = [(Act::Bite, "bite"), (Act::Claw, "claw"), (Act::Feed, "feed"), (Act::Recruit, "recruit")];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Overlay { #[default] None, Pause, Shelter, Dead }
#[derive(Component, Clone, Debug)]
enum Press { Resume, Settings, Save, Load, MainMenu, Quit, Tab(usize), Row(usize), Turn(usize, i32), Page(i32) }

#[derive(Resource, Default)]
pub struct PlayUi {
    overlay: Overlay,
    tab: usize,
    page: usize,
    picks: BTreeMap<String, usize>,
    sure: Option<Command>,
    tabs: Vec<(&'static str, Vec<shelter::Row>)>,
    seen: usize,
    pub(super) last_tick: Option<u64>,
    ui_paused: bool,
    dirty: bool,
    pub senses: bool,
    pub toasts: Vec<(String, f32)>,
}

impl PlayUi {
    pub fn covered(&self) -> bool {
        self.overlay != Overlay::None
    }

    fn open(&mut self, o: Overlay) {
        *self = PlayUi {
            overlay: o,
            seen: self.seen,
            last_tick: self.last_tick,
            ui_paused: self.ui_paused,
            dirty: true,
            senses: self.senses,
            toasts: std::mem::take(&mut self.toasts),
            ..default()
        };
    }

    fn say(&mut self, what: impl Into<String>, now: f32) {
        self.toasts.push((what.into(), now + TOAST_SECS));
    }
}

#[derive(Resource)]
pub(crate) struct ApiPort(pub Mutex<Receiver<Request>>);

pub(crate) fn build_world(pipe: &place::Pipeline, mut settings: Settings, on_preview: &mut dyn FnMut(&MapData)) -> Result<crate::sandbox::BuiltWorld, String> {
    let (place, size) = match (&settings.place, settings.bbox) {
        (Some(p), _) => (p.clone(), area::DEFAULT_SIZE_M),
        (None, Some(b)) => {
            let (lat, lon, h, _) = area_describer::bbox_square(b);
            (place::PlaceSpec::LatLon { lat, lon }, h)
        }
        (None, None) => (place::PlaceSpec::Preset(settings.map.clone()), area::DEFAULT_SIZE_M),
    };
    let spec = GameSpec { place, size_m: if settings.size_given { settings.size as f64 } else { size }, seed: settings.seed, species: settings.species, residents: settings.residents_cap };
    let game = settings.load.as_deref().map_or_else(|| Game::start_with(spec, pipe), |n| Game::load_with(n, pipe))?;
    settings.species = game.spec.species;
    settings.menu = false;
    settings.game = true;
    settings.sandbox = true;
    let sh = &game.play().world().shared;
    let (mut map, player, at) = (game.play().map().clone(), Driver(sh.movers.drivers[&sh.player].clone()), game.me());
    settings.at = Some((at.x, at.y));
    on_preview(&map);
    println!("game: {} at {:.0},{:.0} on a {:.0} m map; {} squads", settings.species.name(), at.x, at.y, map.width, game.play().modules.squads.squads.len());
    let api = settings.api_port.map(|port| mechanics::api::listen(port).map(|rx| (port, Mutex::new(rx)))).transpose().map_err(|e| format!("--api: {e}"))?;
    let mut world = DevWorld::new(game, None, None, None);
    world.playing = true;
    let fog = Fog::load(&map, settings.load.as_deref());
    let prepared = crate::sandbox::prepare_map(&mut map, &settings);
    Ok(crate::sandbox::BuiltWorld { settings, map, prepared, town: None, course: None, driver: Some(player), dev: Some(world), fog: Some(fog), api })
}

pub fn run(settings: Settings) -> ExitCode {
    match build_world(&place::Pipeline::default(), settings, &mut |_| {}) {
        Ok(b) => crate::sandbox::run_app(b.settings.clone(), Some(b)),
        Err(e) => {
            eprintln!("urban_life: new game: {e}");
            ExitCode::FAILURE
        }
    }
}

pub struct PlayPlugin;

impl Plugin for PlayPlugin {
    fn build(&self, app: &mut App) {
        let playing = |s: Res<Settings>| s.game;
        app.init_resource::<PlayUi>()
            .add_plugins(crate::hud::HudPlugin)
            .add_systems(
                Update,
                (
                    serve_api.run_if(playing).run_if(resource_exists::<DevWorld>).run_if(resource_exists::<Driver>),
                    pause_key,
                    keys.run_if(playing).run_if(resource_exists::<DevWorld>).run_if(resource_exists::<Driver>),
                    clicks,
                    shade,
                )
                    .chain()
                    .before(crate::pointer::grab)
                    .before(crate::controls::read)
                    .before(crate::minimap::toggle)
                    .run_if(in_state(AppPhase::World)),
            )
            .add_systems(
                Update,
                (
                    (feed::refresh, feed::draw_senses).chain().run_if(playing).run_if(resource_exists::<DevWorld>).run_if(resource_exists::<Driver>),
                    shelter::sync_overlay,
                )
                    .chain()
                    .after(crate::sandbox::drive_player)
                    .run_if(in_state(AppPhase::World)),
            );
    }
}

pub fn dist(a: MapVec2, b: MapVec2) -> f32 {
    (a.x - b.x).hypot(a.y - b.y)
}

fn can_load(game: &Game) -> bool {
    Game::save_dir().join(format!("{}.log", game.spec.slot())).is_file()
}

fn save_or_load(w: &mut DevWorld, ui: &mut PlayUi, driver: &mut Driver, fog: &mut Fog, pipe: &place::Pipeline, save: bool, now: f32) -> bool {
    let name = w.game.spec.slot();
    let note = if save { w.game.save(&name).map(|_| "Saved") } else { w.game.restore_with(&name, pipe).map(|_| "Loaded") };
    let ok = note.is_ok();
    if ok {
        if save {
            fog.save(&name);
        } else {
            w.on_restore();
            *fog = Fog::load(w.sim().map(), Some(&name));
            ui.seen = w.sim().journal().len();
        }
        driver.0 = w.player_driver().clone();
        ui.dirty = true;
    }
    ui.say(note.map_or_else(|e| e, str::to_string), now);
    ok
}

fn pause_key(input: Res<ButtonInput<KeyCode>>, args: Res<Settings>, settings: Res<SettingsUi>, mm: Res<crate::minimap::Minimap>, w: Option<Res<DevWorld>>, mut ui: ResMut<PlayUi>) {
    if args.game && w.as_deref().is_some_and(|w| w.sim().is_over()) && ui.overlay != Overlay::Dead {
        ui.open(Overlay::Dead);
    }
    if !settings.open && input.just_pressed(KeyCode::Escape) && ui.overlay != Overlay::Dead && !mm.big && (args.game || !args.scripted()) {
        let next = if ui.covered() { Overlay::None } else { Overlay::Pause };
        ui.open(next);
    }
}

#[allow(clippy::too_many_arguments)]
fn keys(
    binds: Binds,
    time: Res<Time>,
    settings: Res<SettingsUi>,
    mm: Res<crate::minimap::Minimap>,
    pipe: Res<SharedPipeline>,
    mut w: ResMut<DevWorld>,
    mut ui: ResMut<PlayUi>,
    mut driver: ResMut<Driver>,
    mut fog: ResMut<Fog>,
) {
    let now = time.elapsed_secs();
    if !settings.open && binds.just_pressed(Act::Shelter) && !mm.big && matches!(ui.overlay, Overlay::None | Overlay::Shelter) {
        match (ui.overlay, w.game.in_shelter()) {
            (Overlay::Shelter, _) => ui.open(Overlay::None),
            (_, true) => ui.open(Overlay::Shelter),
            _ => ui.say("Only in a shelter", now),
        }
    }
    if ui.overlay == Overlay::Shelter && !w.game.in_shelter() {
        ui.open(Overlay::None);
    }
    if settings.open || ui.covered() || mm.big {
        return;
    }
    if binds.just_pressed(Act::Sense) {
        ui.senses = !ui.senses;
        let msg = if ui.senses { "Animal senses: on" } else { "Animal senses: off" };
        ui.say(msg, now);
    }
    if binds.just_pressed(Act::Use) {
        match actions::resolve_act(&w.game, Act::Use) {
            Some(a) => actions::act_cmd(&mut w, &mut ui, a.command, now),
            None => ui.say("Nothing here", now),
        }
    }
    if binds.just_pressed(Act::Knock) {
        match actions::resolve_act(&w.game, Act::Knock) {
            Some(a) => {
                actions::act_cmd(&mut w, &mut ui, a.command, now);
                if matches!(a.command, Command::Sabotage { .. }) {
                    ui.say(a.label, now);
                }
            }
            None => ui.say("Nothing to tip or sabotage here", now),
        }
    }
    if binds.just_pressed(Act::Call) {
        if let Some(a) = actions::resolve_act(&w.game, Act::Call) {
            actions::act_cmd(&mut w, &mut ui, a.command, now);
        }
    }
    if binds.just_pressed(Act::Carry) {
        match actions::resolve_act(&w.game, Act::Carry) {
            Some(a) => actions::act_cmd(&mut w, &mut ui, a.command, now),
            None => ui.say("Nothing to carry", now),
        }
    }
    for (key, verb) in AIMED {
        if binds.just_pressed(key) {
            match actions::resolve_act(&w.game, key) {
                Some(a) => actions::act_cmd(&mut w, &mut ui, a.command, now),
                None if matches!(key, Act::Feed | Act::Recruit) => ui.say(format!("No one to {verb}"), now),
                None => {}
            }
        }
    }
    for (key, call) in ORDERS {
        if !binds.just_pressed(key) {
            continue;
        }
        let kind = CallKind::parse(call).expect("order keys name calls");
        let me = w.game.me();
        let who = actions::nearest_squadmate(&w.game, mechanics::tuning::tuning().calls.voice_m).filter(|_| kind.is_directed());
        let place = if kind.has_place() {
            let target = if key == Act::Decoy {
                let h = &w.sim().world().modules.humans;
                h.humans
                    .iter()
                    .filter(|p| p.life.inside.is_none())
                    .filter_map(|p| w.sim().world().shared.bodies.get(&p.id).map(|b| (b.pos, dist(b.pos, me))))
                    .filter(|(_, d)| *d <= 45.0)
                    .min_by(|a, b| a.1.total_cmp(&b.1))
                    .map_or(me, |(p, _)| p)
            } else {
                let yaw = driver.0.body.heading;
                let ahead = MapVec2::new(me.x + yaw.cos() * 7.0, me.y + yaw.sin() * 7.0);
                if w.sim().map().in_bounds(ahead) { ahead } else { me }
            };
            ((target.x * 10.0) as i32, (target.y * 10.0) as i32)
        } else {
            (0, 0)
        };
        match (kind.is_directed(), who) {
            (true, None) => ui.say("No squad mate in earshot", now),
            _ => actions::act_cmd(&mut w, &mut ui, Command::Call { kind, who, x_dm: place.0, y_dm: place.1 }, now),
        }
    }
    for (key, save) in [(Act::Save, true), (Act::Load, false)] {
        if binds.just_pressed(key) {
            save_or_load(&mut w, &mut ui, &mut driver, &mut fog, &pipe.0, save, now);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn clicks(
    q: Query<(&Interaction, &Btn, &Press), Changed<Interaction>>,
    time: Res<Time>,
    args: Res<Settings>,
    pipe: Res<SharedPipeline>,
    mut settings: ResMut<SettingsUi>,
    mut w: Option<ResMut<DevWorld>>,
    mut ui: ResMut<PlayUi>,
    mut driver: Option<ResMut<Driver>>,
    mut fog: Option<ResMut<Fog>>,
    mut nav: ResMut<Nav>,
    mut next_phase: ResMut<NextState<AppPhase>>,
    mut exit: MessageWriter<AppExit>,
) {
    let now = time.elapsed_secs();
    if settings.open {
        return;
    }
    for a in pressed(&q) {
        match a {
            Press::Resume => ui.open(Overlay::None),
            Press::Settings => settings.show(),
            Press::Save => {
                if let (Some(w), Some(d), Some(f)) = (w.as_deref_mut(), driver.as_deref_mut(), fog.as_deref_mut()) {
                    save_or_load(w, &mut ui, d, f, &pipe.0, true, now);
                }
            }
            Press::Load => {
                if let (Some(w), Some(d), Some(f)) = (w.as_deref_mut(), driver.as_deref_mut(), fog.as_deref_mut()) {
                    if save_or_load(w, &mut ui, d, f, &pipe.0, false, now) {
                        ui.open(Overlay::None);
                    }
                }
            }
            Press::MainMenu | Press::Quit => {
                if args.game {
                    if let (Some(w), Some(d), Some(f)) = (w.as_deref_mut(), driver.as_deref_mut(), fog.as_deref_mut()) {
                        if !w.sim().is_over() && !save_or_load(w, &mut ui, d, f, &pipe.0, true, now) {
                            continue;
                        }
                    }
                }
                if matches!(a, Press::MainMenu) {
                    next_phase.set(AppPhase::Menu);
                } else {
                    exit.write(AppExit::Success);
                }
            }
            Press::Tab(i) => (ui.tab, ui.page, ui.sure, ui.dirty) = (i, 0, None, true),
            Press::Row(slot) => {
                if let Some(w) = w.as_deref_mut() {
                    if shelter::choose(w, &mut ui, slot, now) {
                        nav.at = None;
                    }
                }
            }
            Press::Turn(slot, d) => {
                if let Some(i) = shelter::row_index(&ui, slot) {
                    let tab = ui.tab.min(ui.tabs.len().saturating_sub(1));
                    let key = ui.tabs.get(tab).and_then(|t| t.1.get(i)).map(|r| (r.key(), r.options.len()));
                    if let Some((title, n)) = key {
                        let at = ui.picks.entry(title).or_insert(0);
                        *at = (*at as i32 + d).rem_euclid(n.max(1) as i32) as usize;
                        (ui.sure, ui.dirty) = (None, true);
                    }
                }
            }
            Press::Page(d) => (ui.page, ui.dirty) = ((ui.page as i32 + d).max(0) as usize, true),
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn shade(mut ui: ResMut<PlayUi>, settings: Res<SettingsUi>, mm: Res<crate::minimap::Minimap>, args: Res<Settings>, mut w: Option<ResMut<DevWorld>>, window: Query<&Window>, mut pointer: ResMut<crate::pointer::Pointer>, mut covered: ResMut<crate::prefs::Covered>, mut nav: ResMut<Nav>) {
    if let Some(mut w) = w.take().filter(|_| args.game) {
        w.resting = ui.overlay == Overlay::Shelter;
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

fn serve_api(port: Option<Res<ApiPort>>, mut w: ResMut<DevWorld>, mut driver: ResMut<Driver>) {
    let Some(port) = port else { return };
    let requests: Vec<Request> = port.0.lock().map(|rx| rx.try_iter().collect()).unwrap_or_default();
    for (line, reply) in requests {
        let _ = reply.send(mechanics::api::handle_running(&mut w.game, &line));
        driver.0 = w.player_driver().clone();
    }
}
