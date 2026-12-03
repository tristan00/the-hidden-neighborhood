#![allow(deprecated)]

use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use area_describer::geocode::{self, Hit};
use bevy::app::AppExit;
use bevy::clipboard::Clipboard;
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::input::ButtonState;
use bevy::prelude::*;
use mechanics::game::Game;
use sim::species::{Ability, Species, SpeciesDef};

use crate::models::species_db;
use crate::screen::SharedPipeline;
use crate::ui::settings::SettingsUi;
use crate::ui::widgets::{clip, pressed, Btn, Nav};
use crate::Settings;

use super::launch::{cancel_launch, load_save, retry_launch, start_run, start_scenario, Launch};
use super::saves::{start_scan, Save, SavesState};
use super::tiles::{move_box_m, pick_spot, pointer, refresh_fresh, Spot, TileState};

pub(super) const NIGHT: Color = Color::srgb(0.045, 0.055, 0.095);
pub(super) const MAP_PX: f32 = 700.0;
pub(super) const SIDE_PX: f32 = 460.0;
pub(super) const FIELD_CHARS: usize = 34;
const MAX_SEARCH: usize = 120;
pub(super) const PAGE_SAVES: usize = 8;
pub(super) const SIZE_STEP_M: f64 = 50.0;
const STEP_M: f64 = 50.0;
const BIG_STEP_M: f64 = 200.0;
pub(super) const M_PER_DEG: f64 = 111_195.0;

pub(super) type Rx<T> = Mutex<Receiver<T>>;
pub(super) fn poll<T>(rx: &Rx<T>) -> Option<T> { rx.lock().ok()?.try_recv().ok() }

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Screen { Title, Start, Scenarios, Saves, Loading }
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Mode { Main, Sandbox }
#[derive(Component, Clone, Debug, PartialEq)]
pub(super) enum Action { Go(Screen), PickHit(usize), FocusSearch, Search, Resize(f64), PickSpecies(Species), SetMode(Mode), SetCache(bool), Start, Scenario(usize), Load(usize), Forget(usize), Page(usize), Cancel, Retry, Settings, Quit }

#[derive(Resource)]
pub(super) struct Menu {
    pub screen: Screen,
    pub spot: Option<Spot>,
    pub box_at: (f64, f64),
    pub size_m: f64,
    pub grab: Option<(f64, f64)>,
    pub mode: Mode,
    pub use_cache: bool,
    pub seed: u64,
    pub species: Option<Species>,
    pub search: String,
    pub searched: String,
    pub search_focused: bool,
    pub hits: Vec<Hit>,
    pub problem: Option<String>,
    pub sure: Option<usize>,
    pub page: usize,
    pub cached_fresh: bool,
    pub fresh_key: Option<(u64, u64, u64)>,
    pub dirty_ui: bool,
    pub dirty_map: bool,
    pub saves: SavesState,
    pub saves_rx: Option<Rx<Vec<Save>>>,
    pub tiles: TileState,
    pub search_rx: Option<Rx<Result<Vec<Hit>, String>>>,
    pub launch: Option<Launch>,
}

impl Menu {
    pub fn new() -> Menu {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map_or(7, |d| d.subsec_nanos() as u64 ^ d.as_secs());
        Menu {
            screen: Screen::Title, spot: None, box_at: (0.0, 0.0), size_m: area::DEFAULT_SIZE_M, grab: None, mode: Mode::Main, use_cache: true,
            seed: nanos % 100_000, species: None, search: String::new(), searched: String::new(), search_focused: false,
            hits: presets(), problem: None, sure: None, page: 0, cached_fresh: false, fresh_key: None, dirty_ui: true, dirty_map: true,
            saves: SavesState::Loading, saves_rx: None, tiles: TileState::default(), search_rx: None, launch: None,
        }
    }

    pub fn mark_all(&mut self) { (self.dirty_ui, self.dirty_map) = (true, true); }

    pub fn rescan_saves(&mut self) {
        self.saves = SavesState::Loading;
        self.saves_rx = Some(start_scan());
        self.dirty_ui = true;
    }

    pub fn goto(&mut self, s: Screen, pipe: &Arc<place::Pipeline>) {
        (self.screen, self.search_focused, self.sure, self.page) = (s, false, None, 0);
        if s == Screen::Start && self.spot.is_none() && !self.hits.is_empty() { pick_spot(self, 0, pipe); }
        self.mark_all();
    }

    pub fn eligible(&self) -> Vec<(Species, &'static SpeciesDef)> {
        self.spot.as_ref().map_or_else(Vec::new, |c| eligible_species(area_describer::region::region_code(c.lat, c.lon)))
    }

    pub fn busy(&self) -> bool {
        self.search_rx.is_some() || (self.screen == Screen::Start && self.spot.as_ref().is_some_and(Spot::loading)) || (matches!(self.screen, Screen::Title | Screen::Saves) && self.saves.is_loading())
    }

    pub fn centre_box(&mut self, lat: f64, lon: f64) {
        if let Some(c) = &self.spot { self.box_at = c.view.clamp_centre(lat, lon, self.size_m); }
    }
}

static ROSTER: OnceLock<Vec<sim::motion::Individual>> = OnceLock::new();
fn roster() -> &'static [sim::motion::Individual] { ROSTER.get_or_init(sim::motion::roster) }
fn sim_species(def: &SpeciesDef) -> Option<Species> { Species::ALL.into_iter().find(|s| s.data_id() == def.id) }
fn individual_named(name: &str) -> Option<&'static sim::motion::Individual> { roster().iter().find(|i| i.name.eq_ignore_ascii_case(name.trim())) }
fn eligible_species(region: &str) -> Vec<(Species, &'static SpeciesDef)> {
    species_db().eligible(region).map(|e| e.playable.iter().filter_map(|d| sim_species(d).map(|s| (s, *d))).collect()).unwrap_or_default()
}
pub(super) fn species_name(sp: Species) -> String { species_db().get(sp.data_id()).map_or_else(|| sp.name().to_string(), |d| d.name.clone()) }
pub(super) fn animal_name(sp: Species) -> String { roster().iter().find(|i| i.species == sp.data_id()).map_or_else(|| species_name(sp), |i| i.name.clone()) }
fn presets() -> Vec<Hit> { area_describer::presets::all().iter().map(|p| Hit { name: p.title.clone(), lat: p.lat, lon: p.lon }).collect() }

pub(super) fn species_tagline(sp: Species) -> String {
    let Some(def) = species_db().get(sp.data_id()) else { return String::new() };
    let mut tags: Vec<&str> = [(Ability::Climb, "Climbs"), (Ability::OpenLids, "Opens lids"), (Ability::Dig, "Digs"), (Ability::Swim, "Swims")]
        .into_iter().filter(|(a, _)| def.abilities.contains(a)).map(|(_, l)| l).take(2).collect();
    let h = sp.active_hours().start_hour();
    tags.push(if h >= 18 || h < 5 { "Nocturnal" } else { "Diurnal" });
    tags.join(" | ")
}

pub(super) fn split_name(name: &str) -> (String, String) {
    let parts: Vec<&str> = name.split(", ").collect();
    let head = if parts.len() > 2 && !parts[0].contains(' ') && parts[0].starts_with(|c: char| c.is_ascii_digit()) { 2 } else { 1 };
    (parts[..head].join(" "), parts[head..].join(", "))
}

pub(super) fn navigation(menu: Res<Menu>, settings: Res<SettingsUi>, mut covered: ResMut<crate::prefs::Covered>, mut nav: ResMut<Nav>) {
    if !covered.0 { covered.0 = true; }
    let (arrows, tab) = (menu.screen != Screen::Start || settings.open, !menu.search_focused || settings.open);
    if nav.arrows != arrows { nav.arrows = arrows; }
    if nav.tab != tab { nav.tab = tab; }
    if menu.search_focused && !settings.open && (nav.at.is_some() || nav.focus.is_some()) { (nav.at, nav.focus) = (None, None); }
}

fn type_text(m: &mut Menu, s: &str) {
    if m.screen == Screen::Start {
        m.search = m.search.chars().chain(s.chars().map(|c| if c.is_control() { ' ' } else { c })).take(MAX_SEARCH).collect();
        m.dirty_ui = true;
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn typing(mut keys: MessageReader<KeyboardInput>, settings_ui: Res<SettingsUi>, settings: Res<Settings>, pipe: Res<SharedPipeline>, nav: Res<Nav>, held: Res<ButtonInput<KeyCode>>, mut menu: ResMut<Menu>, mut clipboard: ResMut<Clipboard>, mut exit: MessageWriter<AppExit>) {
    let (ctrl, alt) = (held.any_pressed([KeyCode::ControlLeft, KeyCode::ControlRight]), held.any_pressed([KeyCode::AltLeft, KeyCode::AltRight]));
    for ev in keys.read().filter(|ev| ev.state.is_pressed() && !settings_ui.open) {
        match &ev.logical_key {
            Key::Escape => {
                if menu.screen == Screen::Start && menu.search_focused { (menu.search_focused, menu.dirty_ui) = (false, true); continue; }
                let a = match menu.screen { Screen::Title => Action::Quit, Screen::Start | Screen::Scenarios | Screen::Saves => Action::Go(Screen::Title), Screen::Loading => Action::Cancel };
                apply(&mut menu, a, &settings, &pipe.0, &mut exit);
            }
            Key::ArrowDown | Key::ArrowUp | Key::ArrowLeft | Key::ArrowRight if menu.screen == Screen::Start && !menu.search_focused => {
                let step = if held.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]) { BIG_STEP_M } else { STEP_M };
                let (e, n) = match ev.logical_key { Key::ArrowLeft => (-step, 0.0), Key::ArrowRight => (step, 0.0), Key::ArrowUp => (0.0, step), _ => (0.0, -step) };
                move_box_m(&mut menu, e, n, &pipe.0);
            }
            Key::Enter if !ev.repeat && !alt && nav.at.is_none() => {
                let a = match menu.screen {
                    Screen::Title => menu.saves.newest().map_or(Action::Go(Screen::Start), Action::Load),
                    Screen::Start if menu.search_focused || menu.search != menu.searched => { menu.search_focused = false; Action::Search }
                    Screen::Start if menu.search_rx.is_none() && menu.problem.is_none() => Action::Start,
                    Screen::Loading if menu.launch.as_ref().is_some_and(|l| l.error.is_some()) => Action::Retry,
                    _ => continue,
                };
                apply(&mut menu, a, &settings, &pipe.0, &mut exit);
            }
            Key::Backspace if menu.screen == Screen::Start && menu.search_focused => {
                if ctrl { menu.search.clear(); } else { menu.search.pop(); }
                menu.dirty_ui = true;
            }
            Key::Character(c) if menu.screen == Screen::Start && !menu.search_focused && c.as_str() == "/" => (menu.search_focused, menu.dirty_ui) = (true, true),
            Key::Character(c) if ctrl && !alt && menu.search_focused => {
                if c.eq_ignore_ascii_case("v") { if let Some(Ok(s)) = clipboard.fetch_text().poll_result() { type_text(&mut menu, s.trim()); } }
            }
            Key::Space if menu.search_focused => type_text(&mut menu, " "),
            Key::Character(c) if menu.search_focused => type_text(&mut menu, c),
            _ => {}
        }
    }
}

pub(super) fn clicks(q: Query<(&Interaction, &Btn, &Action), Changed<Interaction>>, settings: Res<Settings>, pipe: Res<SharedPipeline>, mut settings_ui: ResMut<SettingsUi>, mut menu: ResMut<Menu>, mut exit: MessageWriter<AppExit>) {
    for a in pressed(&q) {
        match a { Action::Settings => settings_ui.show(), a => apply(&mut menu, a, &settings, &pipe.0, &mut exit) }
    }
}

pub(super) fn apply(m: &mut Menu, a: Action, settings: &Settings, pipe: &Arc<place::Pipeline>, exit: &mut MessageWriter<AppExit>) {
    if !matches!(a, Action::FocusSearch) && m.search_focused { (m.search_focused, m.dirty_ui) = (false, true); }
    match a {
        Action::Quit => { exit.write(AppExit::Success); }
        Action::Go(s) => m.goto(s, pipe),
        Action::PickHit(i) => { m.search_focused = false; pick_spot(m, i, pipe); }
        Action::FocusSearch => (m.search_focused, m.dirty_ui) = (true, true),
        Action::Search => { m.search_focused = false; start_search(m, pipe); m.dirty_ui = true; }
        Action::PickSpecies(s) => (m.species, m.dirty_ui) = (Some(s), true),
        Action::SetMode(mode) => (m.mode, m.dirty_ui) = (mode, true),
        Action::SetCache(on) => (m.use_cache, m.dirty_ui) = (on, true),
        Action::Start => start_run(m, settings, pipe),
        Action::Scenario(i) => if let Some(sc) = mechanics::game::SCENARIOS.get(i) { start_scenario(m, sc.id.into(), sc.name.into(), settings, pipe); },
        Action::Load(i) => if let Some(name) = m.saves.as_slice().get(i).map(|s| s.name.clone()) { load_save(m, name, settings, pipe); },
        Action::Forget(i) if m.sure == Some(i) => {
            if let Some(Save { name, .. }) = m.saves.as_slice().get(i) {
                for kind in ["log", "spec", "fog", "name"] { let _ = std::fs::remove_file(Game::save_dir().join(format!("{name}.{kind}"))); }
            }
            (m.sure, m.page) = (None, 0);
            m.rescan_saves();
        }
        Action::Forget(i) => (m.sure, m.dirty_ui) = (Some(i), true),
        Action::Page(p) => (m.page, m.dirty_ui) = (p, true),
        Action::Cancel => cancel_launch(m, pipe),
        Action::Retry => retry_launch(m, settings, pipe),
        Action::Resize(by) => {
            m.size_m = (m.size_m + by).clamp(area::MIN_SIZE_M, area::MAX_SIZE_M);
            m.centre_box(m.box_at.0, m.box_at.1);
            refresh_fresh(m, pipe);
            m.dirty_ui = true;
        }
        Action::Settings => {}
    }
}

fn start_search(m: &mut Menu, pipe: &Arc<place::Pipeline>) {
    if m.search_rx.is_some() || geocode::normalise(&m.search).len() < 2 { return; }
    let q = m.search.clone();
    let pipe = Arc::clone(pipe);
    (m.searched, m.problem) = (q.clone(), None);
    let (tx, rx) = channel();
    std::thread::spawn(move || { let _ = tx.send(geocode::search_with(&pipe.http, &q)); });
    m.search_rx = Some(Mutex::new(rx));
}

pub(super) fn collect_search(mut menu: ResMut<Menu>, pipe: Res<SharedPipeline>) {
    let Some(res) = menu.search_rx.as_ref().and_then(poll) else { return };
    (menu.search_rx, menu.dirty_ui) = (None, true);
    match res {
        Ok(hits) if hits.is_empty() => menu.problem = Some(format!("No match for {}", clip(&menu.searched, 40))),
        Ok(hits) => {
            let q = geocode::normalise(&menu.searched);
            let missed = geocode::house_number(&q).is_some_and(|n| !hits.iter().any(|h| geocode::has_house(n, &h.name)));
            menu.hits = hits;
            pick_spot(&mut menu, 0, &pipe.0);
            menu.problem = missed.then(|| "House not found, showing the street".into());
        }
        Err(e) => menu.problem = Some(e),
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn exec_step(m: &mut Menu, step: &str, settings: &Settings, pipe: &Arc<place::Pipeline>, exit: &mut MessageWriter<AppExit>, keys: &mut MessageWriter<KeyboardInput>, window: Entity) -> Result<(), String> {
    let step = step.trim();
    if m.screen == Screen::Title && matches!(step.split(' ').next(), Some("search" | "pick" | "move" | "size" | "key" | "drag" | "animal" | "mode" | "start")) {
        return Err(format!("'{step}' needs the start screen: begin the script with 'screen start'"));
    }
    let (cmd, rest) = step.split_once(' ').map_or((step, ""), |(c, r)| (c, r.trim()));
    let num = |s: &str| s.trim().parse::<f64>().map_err(|_| format!("'{s}' is not a number in step '{step}'"));
    match cmd {
        "screen" => match rest { "title" => m.goto(Screen::Title, pipe), "start" => apply(m, Action::Go(Screen::Start), settings, pipe, exit), "scenarios" => m.goto(Screen::Scenarios, pipe), "saves" => m.goto(Screen::Saves, pipe), _ => return Err(format!("unknown screen '{rest}'")) },
        "search" => { m.search = rest.to_string(); apply(m, Action::Search, settings, pipe, exit); }
        "pick" => apply(m, Action::PickHit(rest.parse().map_err(|_| format!("bad hit number in '{step}'"))?), settings, pipe, exit),
        "move" => { let (e, n) = rest.split_once(' ').ok_or("move needs EAST_M NORTH_M")?; move_box_m(m, num(e)?, num(n)?, pipe); }
        "key" => {
            let (name, count) = rest.split_once(' ').map_or((rest, 1), |(n, c)| (n, c.trim().parse().unwrap_or(1)));
            let (code, key) = match name { "ArrowLeft" => (KeyCode::ArrowLeft, Key::ArrowLeft), "ArrowRight" => (KeyCode::ArrowRight, Key::ArrowRight), "ArrowUp" => (KeyCode::ArrowUp, Key::ArrowUp), "ArrowDown" => (KeyCode::ArrowDown, Key::ArrowDown), "Enter" => (KeyCode::Enter, Key::Enter), _ => return Err(format!("unknown key '{name}'")) };
            for _ in 0..count { keys.write(KeyboardInput { key_code: code, logical_key: key.clone(), state: ButtonState::Pressed, text: None, repeat: false, window }); }
        }
        "drag" => {
            let (dx, dy) = rest.split_once(' ').ok_or("drag needs DX DY")?;
            let (dx, dy) = (num(dx)?, num(dy)?);
            let Some(c) = &m.spot else { return Err("drag: no place picked".into()) };
            let (size, (bx, by)) = (c.view.size_px(), c.view.px_of(m.box_at.0, m.box_at.1));
            let k = size / MAP_PX as f64;
            pointer(m, bx / size, by / size, true);
            pointer(m, (bx + dx * k) / size, (by + dy * k) / size, false);
            m.grab = None;
            refresh_fresh(m, pipe);
        }
        "animal" => {
            let sp = Species::parse(rest).or_else(|| individual_named(rest).and_then(|i| Species::ALL.into_iter().find(|s| s.data_id() == i.species))).ok_or(format!("unknown animal '{rest}'"))?;
            if !m.eligible().iter().any(|(s, _)| *s == sp) { return Err(format!("{rest} does not live here")); }
            apply(m, Action::PickSpecies(sp), settings, pipe, exit);
        }
        "size" => apply(m, Action::Resize(num(rest)? - m.size_m), settings, pipe, exit),
        "mode" => match rest { "sandbox" => apply(m, Action::SetMode(Mode::Sandbox), settings, pipe, exit), "main" => apply(m, Action::SetMode(Mode::Main), settings, pipe, exit), _ => return Err(format!("unknown mode '{rest}'")) },
        "start" => { apply(m, Action::Start, settings, pipe, exit); if m.launch.is_none() { return Err("start: pick a place and an animal first".into()); } }
        _ => return Err(format!("unknown step '{step}'")),
    }
    Ok(())
}

#[derive(Default)]
pub(super) struct ScriptRun { steps: Vec<String>, next: usize, step_at: f32, done: bool }

#[allow(clippy::too_many_arguments)]
pub(super) fn script(settings: Res<Settings>, pipe: Res<SharedPipeline>, time: Res<Time>, mut menu: ResMut<Menu>, mut run: Local<ScriptRun>, mut keys: MessageWriter<KeyboardInput>, windows: Query<Entity, With<Window>>, mut exit: MessageWriter<AppExit>) {
    let Some(text) = &settings.menu_script else { return };
    if run.steps.is_empty() && !run.done {
        run.steps = text.split(';').map(str::trim).filter(|s| !s.is_empty()).map(String::from).collect();
        run.step_at = time.elapsed_secs();
    }
    let Ok(window) = windows.single() else { return };
    let now = time.elapsed_secs();
    if run.done {
        if let Some((why, log)) = menu.launch.as_ref().and_then(|l| l.error.as_ref()) {
            eprintln!("menu script: the launch failed: {why} ({})", log.display());
            exit.write(AppExit::Error(std::num::NonZeroU8::new(1).unwrap()));
        }
        return;
    }
    if now < 1.0 || menu.busy() || now - run.step_at < 0.2 {
        if now - run.step_at > 60.0 {
            eprintln!("menu script: step '{}' did not finish in 60 s", run.steps.get(run.next).cloned().unwrap_or_default());
            exit.write(AppExit::Error(std::num::NonZeroU8::new(1).unwrap()));
        }
        return;
    }
    let Some(step) = run.steps.get(run.next).cloned() else { run.done = true; return; };
    println!("menu script: {step}");
    if let Err(e) = exec_step(&mut menu, &step, &settings, &pipe.0, &mut exit, &mut keys, window) {
        eprintln!("menu script: {e}");
        exit.write(AppExit::Error(std::num::NonZeroU8::new(1).unwrap()));
    }
    (run.next, run.step_at) = (run.next + 1, now);
}
