//! The title screen and new-run flow: pick a real place, pick an animal that really lives there,
//! watch the map being built, then play (or replay a saved action log).
//!
//! The menu is its own small Bevy app. When the player starts a run it builds the map (so the
//! loading screen is honest and any OpenStreetMap download is cached), launches the game as a
//! second `pest_heist` process with `--place/--seed/--species`, keeps the loading screen up until
//! that window reports it is drawing (`--ready-file`) and then closes itself.
//! Replay works the same way through `--replay LOG`.
//!
//! Screens: Title -> Places -> Species -> Loading, and Title -> Replays -> Loading.
//! Looks follow `ui/style.rs`: paper notes on a night scene.

#![allow(deprecated)] // `Interaction` still drives hover/press on plain UI nodes in Bevy 0.20

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use bevy::app::AppExit;
use bevy::asset::RenderAssetUsages;
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use mapgen::geocode::{self, Hit};
use mapgen::place::{PlaceSpec, RunNote};
use mapgen::presets::PRESETS;
use sim::species::{Species, SpeciesDef};

use crate::models::species_db;
use crate::ui::style::*;
use crate::Settings;

const NIGHT: Color = Color::srgb(0.045, 0.055, 0.095);
const BTN: Color = Color::srgba(0.22, 0.17, 0.12, 0.92);
const BTN_HOVER: Color = Color::srgba(0.34, 0.25, 0.15, 0.96);
const BTN_OFF: Color = Color::srgba(0.14, 0.12, 0.10, 0.7);
const AMBER: Color = Color::srgb(0.85, 0.62, 0.30);
const AMBER_HOVER: Color = Color::srgb(0.95, 0.72, 0.38);
const DARK_INK: Color = Color::srgb(0.12, 0.08, 0.05);
const FIELD_BG: Color = Color::srgba(0.07, 0.06, 0.05, 0.9);
const GOOD: Color = Color::srgb(0.55, 0.78, 0.66);
const PREVIEW_PX: usize = 400;

// ---------------------------------------------------------------------------------------------
// State
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Screen {
    Title,
    Places,
    Species,
    Replays,
    Loading,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Field {
    Search,
    Lat,
    Lon,
    Seed,
    LogPath,
}

#[derive(Component, Clone, Debug, PartialEq)]
enum Action {
    Go(Screen),
    PickPreset(usize),
    PickHit(usize),
    Search,
    UseLatLon,
    Focus(Field),
    Reroll,
    PickSpecies(Species),
    Start,
    PlayLog(usize),
    OpenLogPath,
    Quit,
}

#[derive(Clone, Debug)]
struct LogEntry {
    path: PathBuf,
    species: String,
    seconds: u64,
    place: String,
    problem: Option<String>,
}

type Rx<T> = Mutex<Receiver<T>>;

fn poll<T>(rx: &Rx<T>) -> Option<T> {
    match rx.lock().ok()?.try_recv() {
        Ok(v) => Some(v),
        Err(TryRecvError::Empty | TryRecvError::Disconnected) => None,
    }
}

struct Thumb {
    seed: u64,
    name: String,
    w: usize,
    h: usize,
    rgba: Vec<u8>,
}

enum BuildMsg {
    Stage(String),
    Done { hash: u64, thumb: Thumb },
    Failed(String),
}

/// What the loading screen waits for.
struct Launch {
    title: String,
    stages: Vec<String>,
    build: Option<Rx<BuildMsg>>,
    child: Option<Child>,
    ready: PathBuf,
    stderr_file: PathBuf,
    started: Instant,
    map_hash: Option<u64>,
    preview: Option<Handle<Image>>,
    error: Option<String>,
    /// What to run once the map is built.
    args: Vec<String>,
}

#[derive(Resource)]
struct Menu {
    screen: Screen,
    place: Option<PlaceSpec>,
    custom_label: Option<String>,
    seed: u64,
    species: Option<Species>,
    focus: Option<Field>,
    search: String,
    lat: String,
    lon: String,
    seed_text: String,
    log_path: String,
    hits: Vec<Hit>,
    status: Option<(String, bool)>,
    searching: bool,
    dirty: bool,
    cache_dir: PathBuf,
    log_dir: PathBuf,
    logs: Vec<LogEntry>,
    previews: BTreeMap<String, Handle<Image>>,
    preview_for_seed: Option<u64>,
    preview_requested_at: Option<f32>,
    preview_seed: Arc<AtomicU64>,
    preview_rx: Option<Rx<Thumb>>,
    search_rx: Option<Rx<Result<(Vec<Hit>, bool), String>>>,
    launch: Option<Launch>,
}

impl Menu {
    fn new(settings: &Settings) -> Menu {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map_or(7, |d| d.subsec_nanos() as u64 ^ d.as_secs());
        let seed = nanos % 100_000;
        let log_dir = settings.log_path.parent().map_or_else(|| PathBuf::from("logs"), Path::to_path_buf);
        Menu {
            screen: Screen::Title,
            place: None,
            custom_label: None,
            seed,
            species: None,
            focus: None,
            search: String::new(),
            lat: String::new(),
            lon: String::new(),
            seed_text: seed.to_string(),
            log_path: String::new(),
            hits: Vec::new(),
            status: None,
            searching: false,
            dirty: true,
            cache_dir: settings.cache_dir.clone(),
            log_dir: if log_dir.as_os_str().is_empty() { PathBuf::from("logs") } else { log_dir },
            logs: Vec::new(),
            previews: BTreeMap::new(),
            preview_for_seed: None,
            preview_requested_at: Some(0.0),
            preview_seed: Arc::new(AtomicU64::new(seed)),
            preview_rx: None,
            search_rx: None,
            launch: None,
        }
    }

    fn goto(&mut self, s: Screen) {
        self.screen = s;
        self.focus = None;
        self.status = None;
        self.dirty = true;
        if s == Screen::Replays {
            self.logs = scan_logs(&self.log_dir);
        }
    }

    fn region_of_place(&self) -> Option<&'static str> {
        self.place.as_ref().and_then(PlaceSpec::region)
    }

    fn place_title(&self) -> String {
        match (&self.custom_label, &self.place) {
            (Some(l), _) => l.clone(),
            (None, Some(p)) => p.title(),
            _ => "no place yet".into(),
        }
    }
}

pub fn run(settings: &Settings) -> ExitCode {
    let exit = App::new()
        .add_plugins(DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window { title: "Pest Heist".into(), ..default() }),
            ..default()
        }))
        .insert_resource(ClearColor(NIGHT))
        .insert_resource(Menu::new(settings))
        .insert_resource(settings.clone())
        .add_systems(Startup, |mut c: Commands| {
            c.spawn(Camera2d);
        })
        .add_systems(
            Update,
            (
                typing,
                clicks,
                hover,
                start_previews,
                collect_previews,
                collect_search,
                drive_launch,
                tour,
                rebuild,
            )
                .chain(),
        )
        .run();
    match exit {
        AppExit::Success => ExitCode::SUCCESS,
        AppExit::Error(_) => ExitCode::FAILURE,
    }
}

// ---------------------------------------------------------------------------------------------
// `--menu --screenshot DIR`: a picture of every screen, for the committed docs/screens set
// ---------------------------------------------------------------------------------------------

const TOUR: &[&str] = &["menu-title", "menu-places", "menu-places-melbourne", "menu-species", "menu-species-melbourne", "menu-replays", "menu-loading"];

#[derive(Default)]
struct TourRun {
    step: usize,
    frames: u32,
    started: f32,
    taken_at: Option<u32>,
    last_len: u64,
}

fn tour(settings: Res<Settings>, time: Res<Time>, mut menu: ResMut<Menu>, mut run: Local<TourRun>, mut commands: Commands, mut exit: MessageWriter<AppExit>) {
    use bevy::render::view::screenshot::{save_to_disk, Screenshot};
    let Some(dir) = settings.screenshot_dir() else { return };
    let Some(name) = TOUR.get(run.step) else {
        exit.write(AppExit::Success);
        return;
    };
    let path = dir.join(format!("{name}.png"));
    if run.frames == 0 {
        let _ = std::fs::create_dir_all(dir);
        let _ = std::fs::remove_file(&path);
        run.started = time.elapsed_secs();
        let preset = |m: &mut Menu, i: usize| {
            m.place = Some(PlaceSpec::Preset(PRESETS[i].name.into()));
            m.custom_label = None;
        };
        match run.step {
            0 => menu.goto(Screen::Title),
            1 => {
                preset(&mut menu, 0);
                menu.goto(Screen::Places);
            }
            2 => {
                preset(&mut menu, 2);
                menu.search = "Fitzroy".into();
                menu.focus = Some(Field::Search);
                menu.goto(Screen::Places);
                menu.focus = Some(Field::Search);
            }
            3 | 4 => {
                preset(&mut menu, if run.step == 3 { 0 } else { 2 });
                menu.species = None;
                let region = menu.region_of_place().unwrap_or("na_east");
                menu.species = eligible_species(region).first().map(|(s, _)| *s);
                menu.goto(Screen::Species);
            }
            5 => {
                menu.log_dir = dir.join("logs");
                menu.goto(Screen::Replays);
            }
            _ => {
                menu.goto(Screen::Loading);
                menu.launch = Some(Launch {
                    title: "Raccoon in The Annex, Toronto".into(),
                    stages: vec![
                        "Reading the bundled OpenStreetMap extract...".into(),
                        "Laying the streets, buildings and yards".into(),
                        "Filling in bins, fences, sheds and drains where the map runs out (412 buildings, 530 props)".into(),
                    ],
                    build: None,
                    child: None,
                    ready: PathBuf::new(),
                    stderr_file: PathBuf::new(),
                    started: Instant::now(),
                    map_hash: Some(0x1234_5678_9abc_def0),
                    preview: menu.previews.get("toronto-annex").cloned(),
                    error: None,
                    args: vec![],
                });
            }
        }
        menu.dirty = true;
    }
    run.frames += 1;
    let wait = if run.step == 0 { 4.0 } else { 3.0 };
    if run.taken_at.is_none() && run.frames >= 30 && time.elapsed_secs() - run.started >= wait {
        run.taken_at = Some(run.frames);
        commands.spawn(Screenshot::primary_window()).observe(save_to_disk(path.clone()));
    }
    if let Some(at) = run.taken_at {
        if run.frames > at + 4 {
            let len = path.metadata().map_or(0, |m| m.len());
            if len > 0 && len == run.last_len {
                println!("screenshot {}", path.display());
                *run = TourRun { step: run.step + 1, ..default() };
            } else {
                run.last_len = len;
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Words for the cards (pure, tested)
// ---------------------------------------------------------------------------------------------

/// "OpenLids" -> "open lids", "PetFood" -> "pet food".
fn words(s: &str) -> String {
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if c == '_' {
            out.push(' ');
        } else if c.is_uppercase() && i > 0 {
            out.push(' ');
            out.extend(c.to_lowercase());
        } else {
            out.extend(c.to_lowercase());
        }
    }
    out
}

fn clock_12h(h: u32) -> String {
    match h % 24 {
        0 => "midnight".into(),
        12 => "noon".into(),
        h if h < 12 => format!("{h} am"),
        h => format!("{} pm", h - 12),
    }
}

/// "Out from 8 pm to 5 am - a night animal".
fn active_phrase(start: u32, end: u32) -> String {
    let kind = if (5..=12).contains(&start) { "a day animal" } else { "a night animal" };
    format!("Out from {} to {} - {kind}", clock_12h(start), clock_12h(end))
}

fn list(items: impl IntoIterator<Item = String>) -> String {
    let v: Vec<String> = items.into_iter().collect();
    if v.is_empty() { "nothing in particular".into() } else { v.join(", ") }
}

/// "45 s" or "12 min" of play time.
fn played(seconds: u64) -> String {
    if seconds < 90 { format!("{seconds} s") } else { format!("{} min", seconds / 60) }
}

fn short_region(name: &str) -> &str {
    name.split(" (").next().unwrap_or(name)
}

fn sim_species(def: &SpeciesDef) -> Option<Species> {
    Species::ALL.into_iter().find(|s| s.data_id() == def.id)
}

/// The playable animals living in a region, in data-file order.
fn eligible_species(region: &str) -> Vec<(Species, &'static SpeciesDef)> {
    species_db()
        .eligible(region)
        .map(|e| e.playable.iter().filter_map(|d| sim_species(d).map(|s| (s, *d))).collect())
        .unwrap_or_default()
}

fn region_name(code: &str) -> String {
    species_db().regions.iter().find(|r| r.code == code).map_or(code.to_string(), |r| r.name.clone())
}

fn clip(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        let t: String = s.chars().take(n.saturating_sub(3)).collect();
        format!("{t}...")
    }
}

// ---------------------------------------------------------------------------------------------
// Files and processes
// ---------------------------------------------------------------------------------------------

fn scan_logs(dir: &Path) -> Vec<LogEntry> {
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut files: Vec<(SystemTime, PathBuf)> = rd
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "log"))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    files.sort_by(|a, b| b.0.cmp(&a.0));
    files.into_iter().take(9).map(|(_, p)| log_entry(&p)).collect()
}

fn log_entry(path: &Path) -> LogEntry {
    let mut e = LogEntry { path: path.to_path_buf(), species: "?".into(), seconds: 0, place: String::new(), problem: None };
    match std::fs::read_to_string(path) {
        Err(err) => e.problem = Some(err.to_string()),
        Ok(text) => match sim::ActionLog::parse(&text) {
            Err(err) => e.problem = Some(err.to_string()),
            Ok(log) => {
                e.species = log.species.name().into();
                e.seconds = log.ticks() / sim::TICKS_PER_SECOND as u64;
                e.place = match RunNote::read_for(path) {
                    Some(n) => n.place.title(),
                    None => "place found by map hash".into(),
                };
            }
        },
    }
    e
}

fn image_from_rgba(w: usize, h: usize, rgba: Vec<u8>) -> Image {
    Image::new(
        Extent3d { width: w as u32, height: h as u32, depth_or_array_layers: 1 },
        TextureDimension::D2,
        rgba,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    )
}

/// Render a map to a `PREVIEW_PX`-wide RGBA thumbnail (box filter).
fn thumbnail(map: &sim::map::MapData, seed: u64, name: &str) -> Thumb {
    let (w, h, px) = mapgen::png::render_rgba(map);
    let f = (w / PREVIEW_PX).max(1);
    let (tw, th) = (w / f, h / f);
    let mut out = Vec::with_capacity(tw * th * 4);
    for ty in 0..th {
        for tx in 0..tw {
            let mut acc = [0u32; 3];
            for dy in 0..f {
                for dx in 0..f {
                    let i = ((ty * f + dy) * w + tx * f + dx) * 4;
                    for c in 0..3 {
                        acc[c] += px[i + c] as u32;
                    }
                }
            }
            let n = (f * f) as u32;
            out.extend_from_slice(&[(acc[0] / n) as u8, (acc[1] / n) as u8, (acc[2] / n) as u8, 255]);
        }
    }
    Thumb { seed, name: name.to_string(), w: tw, h: th, rgba: out }
}

// ---------------------------------------------------------------------------------------------
// Input
// ---------------------------------------------------------------------------------------------

fn focused_text(m: &mut Menu) -> Option<&mut String> {
    match m.focus? {
        Field::Search => Some(&mut m.search),
        Field::Lat => Some(&mut m.lat),
        Field::Lon => Some(&mut m.lon),
        Field::Seed => Some(&mut m.seed_text),
        Field::LogPath => Some(&mut m.log_path),
    }
}

fn typing(
    mut keys: MessageReader<KeyboardInput>,
    mut menu: ResMut<Menu>,
    time: Res<Time>,
    mut exit: MessageWriter<AppExit>,
    mut act: Local<Vec<Action>>,
) {
    let mut actions = std::mem::take(&mut *act);
    for ev in keys.read() {
        if !ev.state.is_pressed() {
            continue;
        }
        let focus = menu.focus;
        match &ev.logical_key {
            Key::Escape => {
                if focus.is_some() {
                    menu.focus = None;
                } else {
                    match menu.screen {
                        Screen::Title => {
                            exit.write(AppExit::Success);
                        }
                        Screen::Places | Screen::Replays => menu.goto(Screen::Title),
                        Screen::Species => menu.goto(Screen::Places),
                        Screen::Loading => {
                            if menu.launch.as_ref().is_some_and(|l| l.error.is_some() || l.child.is_none()) {
                                cancel_launch(&mut menu);
                            }
                        }
                    }
                }
                menu.dirty = true;
            }
            Key::ArrowDown | Key::ArrowUp if focus.is_none() => {
                let step: isize = if ev.logical_key == Key::ArrowDown { 1 } else { -1 };
                match menu.screen {
                    Screen::Places => {
                        let cur = PRESETS.iter().position(|p| menu.custom_label.is_none() && menu.place == Some(PlaceSpec::Preset(p.name.into())));
                        let n = PRESETS.len() as isize;
                        let next = cur.map_or(if step > 0 { 0 } else { n - 1 }, |c| (c as isize + step).rem_euclid(n));
                        actions.push(Action::PickPreset(next as usize));
                    }
                    Screen::Species => {
                        let elig = menu.region_of_place().map(eligible_species).unwrap_or_default();
                        if !elig.is_empty() {
                            let cur = elig.iter().position(|(s, _)| Some(*s) == menu.species).unwrap_or(0);
                            let next = (cur as isize + step).rem_euclid(elig.len() as isize) as usize;
                            actions.push(Action::PickSpecies(elig[next].0));
                        }
                    }
                    _ => {}
                }
            }
            Key::Tab => {
                let order: &[Field] = match menu.screen {
                    Screen::Places => &[Field::Search, Field::Lat, Field::Lon, Field::Seed],
                    Screen::Replays => &[Field::LogPath],
                    _ => &[],
                };
                if !order.is_empty() {
                    let i = focus.and_then(|f| order.iter().position(|o| *o == f)).map_or(0, |i| (i + 1) % order.len());
                    menu.focus = Some(order[i]);
                    menu.dirty = true;
                }
            }
            Key::Enter => match focus {
                Some(Field::Search) => actions.push(Action::Search),
                Some(Field::Lat | Field::Lon) => actions.push(Action::UseLatLon),
                Some(Field::LogPath) => actions.push(Action::OpenLogPath),
                Some(Field::Seed) => menu.focus = None,
                None => match menu.screen {
                    Screen::Title => actions.push(Action::Go(Screen::Places)),
                    Screen::Places if menu.place.is_some() => actions.push(Action::Go(Screen::Species)),
                    Screen::Species if menu.species.is_some() => actions.push(Action::Start),
                    _ => {}
                },
            },
            Key::Backspace => {
                if let Some(t) = focused_text(&mut menu) {
                    t.pop();
                    menu.dirty = true;
                    if focus == Some(Field::Seed) {
                        seed_edited(&mut menu, time.elapsed_secs());
                    }
                }
            }
            Key::Space | Key::Character(_) => {
                let ch: String = match &ev.logical_key {
                    Key::Space => " ".into(),
                    Key::Character(c) => c.to_string(),
                    _ => unreachable!(),
                };
                let Some(f) = focus else { continue };
                let allowed = |c: char| match f {
                    Field::Seed => c.is_ascii_digit(),
                    Field::Lat | Field::Lon => c.is_ascii_digit() || "+-., ".contains(c),
                    _ => !c.is_control(),
                };
                let max = match f {
                    Field::Seed => 9,
                    Field::Lat | Field::Lon => 14,
                    Field::Search => 80,
                    Field::LogPath => 260,
                };
                if let Some(t) = focused_text(&mut menu) {
                    for c in ch.chars().filter(|c| allowed(*c)) {
                        if t.chars().count() < max {
                            t.push(c);
                        }
                    }
                }
                menu.dirty = true;
                if f == Field::Seed {
                    seed_edited(&mut menu, time.elapsed_secs());
                }
            }
            _ => {}
        }
    }
    for a in actions {
        apply(&mut menu, a, &time, &mut exit);
    }
}

fn seed_edited(m: &mut Menu, now: f32) {
    if let Ok(s) = m.seed_text.trim().parse::<u64>() {
        m.seed = s;
        m.preview_requested_at = Some(now);
    }
}

#[derive(Component)]
#[require(Interaction, bevy::ui::FocusPolicy = bevy::ui::FocusPolicy::Block)]
struct Btn {
    base: Color,
    hover: Color,
    enabled: bool,
}

fn clicks(
    q: Query<(&Interaction, &Action), (Changed<Interaction>, With<Action>)>,
    mut menu: ResMut<Menu>,
    time: Res<Time>,
    mut exit: MessageWriter<AppExit>,
) {
    let pressed: Vec<Action> = q.iter().filter(|(i, _)| **i == Interaction::Pressed).map(|(_, a)| a.clone()).collect();
    for a in pressed {
        apply(&mut menu, a, &time, &mut exit);
    }
}

fn hover(mut q: Query<(&Interaction, &Btn, &mut BackgroundColor), Changed<Interaction>>) {
    for (i, b, mut bg) in &mut q {
        bg.0 = if !b.enabled {
            BTN_OFF
        } else if *i == Interaction::None {
            b.base
        } else {
            b.hover
        };
    }
}

fn apply(m: &mut Menu, a: Action, time: &Time, exit: &mut MessageWriter<AppExit>) {
    m.dirty = true;
    match a {
        Action::Quit => {
            exit.write(AppExit::Success);
        }
        Action::Go(s) => {
            if s == Screen::Species {
                let Some(region) = m.region_of_place() else { return };
                let elig = eligible_species(region);
                if !m.species.is_some_and(|sp| elig.iter().any(|(s, _)| *s == sp)) {
                    m.species = elig.first().map(|(s, _)| *s);
                }
            }
            m.goto(s);
        }
        Action::Focus(f) => m.focus = Some(f),
        Action::PickPreset(i) => {
            if let Some(p) = PRESETS.get(i) {
                m.place = Some(PlaceSpec::Preset(p.name.into()));
                m.custom_label = None;
                m.status = None;
            }
        }
        Action::PickHit(i) => {
            if let Some(h) = m.hits.get(i).cloned() {
                if let Ok(p) = PlaceSpec::lat_lon(h.lat, h.lon) {
                    m.place = Some(p);
                    m.custom_label = Some(clip(&h.name, 70));
                    m.status = None;
                }
            }
        }
        Action::UseLatLon => {
            let parse = |s: &str| s.trim().replace(',', ".").parse::<f64>().map_err(|_| format!("'{}' is not a number", s.trim()));
            match parse(&m.lat).and_then(|la| parse(&m.lon).map(|lo| (la, lo))).and_then(|(la, lo)| PlaceSpec::lat_lon(la, lo)) {
                Ok(p) => {
                    m.place = Some(p);
                    m.custom_label = None;
                    m.focus = None;
                    m.status = None;
                }
                Err(e) => m.status = Some((e, true)),
            }
        }
        Action::Search => {
            if m.searching {
                return;
            }
            let q = m.search.clone();
            if geocode::normalise(&q).len() < 2 {
                m.status = Some(("Type a place name first (a street, a suburb, a town).".into(), true));
                return;
            }
            let dir = m.cache_dir.clone();
            let (tx, rx) = channel();
            std::thread::spawn(move || {
                let _ = tx.send(geocode::search(&q, &dir));
            });
            m.search_rx = Some(Mutex::new(rx));
            m.searching = true;
            m.status = Some(("Searching OpenStreetMap's place names (one request a second, answers are kept)...".into(), false));
        }
        Action::Reroll => {
            let next = (m.seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407) >> 20) % 100_000;
            m.seed = next;
            m.seed_text = next.to_string();
            m.preview_requested_at = Some(time.elapsed_secs());
        }
        Action::PickSpecies(s) => m.species = Some(s),
        Action::Start => start_run(m),
        Action::PlayLog(i) => {
            if let Some(e) = m.logs.get(i).cloned() {
                start_replay(m, e.path);
            }
        }
        Action::OpenLogPath => {
            let p = PathBuf::from(m.log_path.trim().trim_matches('"'));
            if p.as_os_str().is_empty() {
                m.status = Some(("Type the path of an action log.".into(), true));
            } else if !p.is_file() {
                m.status = Some((format!("No file at {}", p.display()), true));
            } else {
                let e = log_entry(&p);
                match e.problem {
                    Some(why) => m.status = Some((format!("Not a usable action log: {why}"), true)),
                    None => start_replay(m, p),
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Background work: previews, search, build and launch
// ---------------------------------------------------------------------------------------------

fn start_previews(mut menu: ResMut<Menu>, time: Res<Time>) {
    let Some(at) = menu.preview_requested_at else { return };
    if time.elapsed_secs() - at < 0.35 || menu.screen == Screen::Loading {
        return;
    }
    menu.preview_requested_at = None;
    if menu.preview_for_seed == Some(menu.seed) {
        return;
    }
    let seed = menu.seed;
    menu.preview_for_seed = Some(seed);
    menu.preview_seed.store(seed, Ordering::SeqCst);
    let current = menu.preview_seed.clone();
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        for p in PRESETS {
            if current.load(Ordering::SeqCst) != seed {
                return; // a newer seed was asked for
            }
            if let Ok(map) = mapgen::load_bundled_seeded(p.name, seed) {
                if tx.send(thumbnail(&map, seed, p.name)).is_err() {
                    return;
                }
            }
        }
    });
    menu.preview_rx = Some(Mutex::new(rx));
}

fn collect_previews(mut menu: ResMut<Menu>, mut images: ResMut<Assets<Image>>) {
    let mut got = Vec::new();
    if let Some(rx) = &menu.preview_rx {
        while let Some(t) = poll(rx) {
            got.push(t);
        }
    }
    for t in got {
        if t.seed != menu.seed {
            continue;
        }
        let h = images.add(image_from_rgba(t.w, t.h, t.rgba));
        menu.previews.insert(t.name, h);
        menu.dirty = true;
    }
}

fn collect_search(mut menu: ResMut<Menu>) {
    let Some(rx) = &menu.search_rx else { return };
    let Some(res) = poll(rx) else { return };
    menu.search_rx = None;
    menu.searching = false;
    menu.dirty = true;
    match res {
        Ok((hits, cached)) => {
            menu.status = Some(if hits.is_empty() {
                ("No place by that name. Try a bigger area, or type coordinates.".into(), true)
            } else {
                (format!("{} found{}. Pick one.", hits.len(), if cached { " (from the saved answers)" } else { "" }), false)
            });
            menu.hits = hits;
        }
        Err(e) => {
            menu.hits.clear();
            menu.status = Some((e, true));
        }
    }
}

fn start_run(m: &mut Menu) {
    let (Some(place), Some(species)) = (m.place.clone(), m.species) else { return };
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let args = vec![
        "--place".into(),
        place.to_arg(),
        "--seed".into(),
        m.seed.to_string(),
        "--species".into(),
        species.name().into(),
        "--log".into(),
        m.log_dir.join(format!("session-{secs}.log")).to_string_lossy().into_owned(),
    ];
    let title = format!("{} in {}", species_db().get(species.data_id()).map_or(species.name(), |d| d.name.as_str()), m.place_title());
    let cache = m.cache_dir.clone();
    let seed = m.seed;
    let (tx, rx) = channel();
    let cached = match &place {
        PlaceSpec::LatLon { lat, lon } => Some(mapgen::fetch::cache_path(&cache, *lat, *lon).exists()),
        PlaceSpec::Preset(_) => None,
    };
    let stages = vec![match cached {
        None => "Reading the bundled OpenStreetMap extract...".to_string(),
        Some(true) => "Reading the OpenStreetMap data saved on this machine...".into(),
        Some(false) => "Asking OpenStreetMap for the streets here (kept for next time; can take a minute)...".into(),
    }];
    std::thread::spawn(move || {
        let _ = tx.send(BuildMsg::Stage("Laying the streets, buildings and yards".into()));
        match place.build(seed, &cache) {
            Ok(map) => {
                let _ = tx.send(BuildMsg::Stage(format!(
                    "Filling in bins, fences, sheds and drains where the map runs out ({} buildings, {} props)",
                    map.buildings.len(),
                    map.props.len()
                )));
                let thumb = thumbnail(&map, seed, "built");
                let _ = tx.send(BuildMsg::Done { hash: map.content_hash(), thumb });
            }
            Err(e) => {
                let _ = tx.send(BuildMsg::Failed(e.to_string()));
            }
        }
    });
    m.launch = Some(Launch {
        title,
        stages,
        build: Some(Mutex::new(rx)),
        child: None,
        ready: ready_path(),
        stderr_file: ready_path().with_extension("err"),
        started: Instant::now(),
        map_hash: None,
        preview: None,
        error: None,
        args,
    });
    m.goto(Screen::Loading);
}

fn start_replay(m: &mut Menu, path: PathBuf) {
    let entry = log_entry(&path);
    let title = format!("Replay of {} ({})", entry.species, path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned()));
    let args = vec!["--replay".into(), path.to_string_lossy().into_owned()];
    m.launch = Some(Launch {
        title,
        stages: vec![
            "Reading the action log...".into(),
            "Finding the map it was recorded on and rebuilding it...".into(),
        ],
        build: None,
        child: None,
        ready: ready_path(),
        stderr_file: ready_path().with_extension("err"),
        started: Instant::now(),
        map_hash: None,
        preview: None,
        error: None,
        args,
    });
    m.goto(Screen::Loading);
}

fn ready_path() -> PathBuf {
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis());
    std::env::temp_dir().join(format!("pest-heist-ready-{}-{secs}", std::process::id()))
}

fn cancel_launch(m: &mut Menu) {
    if let Some(mut l) = m.launch.take() {
        if let Some(c) = l.child.as_mut() {
            let _ = c.kill();
        }
    }
    let back = if m.place.is_some() && m.species.is_some() { Screen::Species } else { Screen::Title };
    m.goto(back);
}

fn spawn_game(settings: &Settings, l: &mut Launch) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(&l.ready);
    let err = std::fs::File::create(&l.stderr_file).map_err(|e| e.to_string())?;
    let child = Command::new(exe)
        .args(&l.args)
        .arg("--cache-dir")
        .arg(&settings.cache_dir)
        .arg("--ready-file")
        .arg(&l.ready)
        .stderr(Stdio::from(err))
        .spawn()
        .map_err(|e| format!("could not start the game: {e}"))?;
    l.child = Some(child);
    Ok(())
}

fn drive_launch(mut menu: ResMut<Menu>, settings: Res<Settings>, mut images: ResMut<Assets<Image>>, mut exit: MessageWriter<AppExit>) {
    let m = &mut *menu;
    let Some(l) = m.launch.as_mut() else { return };
    if m.screen != Screen::Loading || l.error.is_some() {
        return;
    }
    let mut changed = false;
    // Map build progress.
    let mut msgs = Vec::new();
    if let Some(rx) = &l.build {
        while let Some(msg) = poll(rx) {
            msgs.push(msg);
        }
    }
    for msg in msgs {
        changed = true;
        match msg {
            BuildMsg::Stage(s) => {
                l.stages.truncate(l.stages.len().min(3));
                l.stages.push(s);
            }
            BuildMsg::Done { hash, thumb } => {
                l.map_hash = Some(hash);
                l.preview = Some(images.add(image_from_rgba(thumb.w, thumb.h, thumb.rgba)));
                l.build = None;
                if let Err(e) = spawn_game(&settings, l) {
                    l.error = Some(e);
                }
            }
            BuildMsg::Failed(e) => {
                l.error = Some(format!("The map could not be built: {e}"));
                l.build = None;
            }
        }
    }
    // Replays have no build step here: the game window rebuilds the map itself.
    if l.build.is_none() && l.child.is_none() && l.error.is_none() && l.map_hash.is_none() && l.args.first().is_some_and(|a| a == "--replay") {
        if let Err(e) = spawn_game(&settings, l) {
            l.error = Some(e);
        }
        changed = true;
    }
    if let Some(c) = l.child.as_mut() {
        if l.ready.exists() {
            let _ = std::fs::remove_file(&l.ready);
            exit.write(AppExit::Success);
        } else if let Ok(Some(status)) = c.try_wait() {
            let why = std::fs::read_to_string(&l.stderr_file).unwrap_or_default();
            let why = why.lines().rev().find(|x| !x.trim().is_empty()).unwrap_or("").to_string();
            l.error = Some(if why.is_empty() { format!("The game closed straight away ({status}).") } else { why });
            changed = true;
        } else if l.started.elapsed().as_secs() > 180 {
            let _ = c.kill();
            l.error = Some("The game window did not appear within three minutes.".into());
            changed = true;
        }
    }
    if changed {
        m.dirty = true;
    }
}

// ---------------------------------------------------------------------------------------------
// Drawing
// ---------------------------------------------------------------------------------------------

#[derive(Component)]
struct MenuRoot;
#[derive(Component)]
struct LoadingDots;

fn root_node() -> Node {
    Node {
        position_type: PositionType::Absolute,
        width: Val::Percent(100.0),
        height: Val::Percent(100.0),
        flex_direction: FlexDirection::Column,
        align_items: AlignItems::Center,
        padding: UiRect::axes(Val::Px(36.0), Val::Px(24.0)),
        row_gap: Val::Px(12.0),
        ..default()
    }
}

fn rebuild(mut commands: Commands, mut menu: ResMut<Menu>, roots: Query<Entity, With<MenuRoot>>, time: Res<Time>, mut dots: Query<&mut Text, With<LoadingDots>>) {
    if menu.screen == Screen::Loading && !menu.dirty {
        // keep the "working" dots moving without rebuilding the screen
        let n = (time.elapsed_secs() * 2.0) as usize % 4;
        for mut t in &mut dots {
            t.0 = ".".repeat(n);
        }
    }
    if !menu.dirty {
        return;
    }
    menu.dirty = false;
    for e in &roots {
        commands.entity(e).despawn();
    }
    let m = &*menu;
    commands.spawn((MenuRoot, root_node())).with_children(|root| match m.screen {
        Screen::Title => title_screen(root),
        Screen::Places => places_screen(root, m),
        Screen::Species => species_screen(root, m),
        Screen::Replays => replays_screen(root, m),
        Screen::Loading => loading_screen(root, m),
    });
    // Attribution on every screen (ODbL).
    commands.spawn((
        MenuRoot,
        Node { position_type: PositionType::Absolute, bottom: Val::Px(8.0), width: Val::Percent(100.0), justify_content: JustifyContent::Center, ..default() },
        Text::new(mapgen::OSM_ATTRIBUTION.replace('\u{a9}', "(c)")),
        text(12.0, INK_DIM),
    ));
}

type Kids<'a> = ChildSpawnerCommands<'a>;

fn heading(p: &mut Kids, big: &str, small: &str) {
    p.spawn((Text::new(big), text(34.0, INK)));
    if !small.is_empty() {
        p.spawn((Text::new(small), text(TEXT_SIZE - 2.0, INK_DIM)));
    }
}

fn button(p: &mut Kids, label: &str, a: Action, primary: bool, enabled: bool) {
    let (base, hov, ink) = if !enabled {
        (BTN_OFF, BTN_OFF, INK_DIM)
    } else if primary {
        (AMBER, AMBER_HOVER, DARK_INK)
    } else {
        (BTN, BTN_HOVER, INK)
    };
    let mut e = p.spawn((
        Node { padding: UiRect::axes(Val::Px(18.0), Val::Px(9.0)), justify_content: JustifyContent::Center, align_items: AlignItems::Center, ..default() },
        BackgroundColor(base),
        Btn { base, hover: hov, enabled },
    ));
    if enabled {
        e.insert(a);
    }
    e.with_children(|b| {
        b.spawn((Text::new(label), text(TEXT_SIZE, ink)));
    });
}

fn field(p: &mut Kids, m: &Menu, f: Field, label: &str, value: &str, placeholder: &str, width: f32) {
    let focused = m.focus == Some(f);
    p.spawn(Node { flex_direction: FlexDirection::Column, row_gap: Val::Px(2.0), ..default() }).with_children(|c| {
        if !label.is_empty() {
            c.spawn((Text::new(label), text(SMALL_SIZE - 1.0, INK_DIM)));
        }
        c.spawn((
                Action::Focus(f),
            Btn { base: FIELD_BG, hover: FIELD_BG, enabled: true },
            Node { width: Val::Px(width), padding: UiRect::axes(Val::Px(8.0), Val::Px(6.0)), border: UiRect::all(Val::Px(2.0)), ..default() },
            BackgroundColor(FIELD_BG),
            BorderColor::all(if focused { AMBER } else { INK_DIM }),
        ))
        .with_children(|b| {
            let shown = if value.is_empty() && !focused { placeholder.to_string() } else if focused { format!("{value}|") } else { value.to_string() };
            b.spawn((Text::new(shown), text(TEXT_SIZE - 2.0, if value.is_empty() && !focused { INK_DIM } else { INK })));
        });
    });
}

fn note_panel(width: f32) -> Node {
    Node {
        width: Val::Px(width),
        padding: UiRect::axes(Val::Px(14.0), Val::Px(10.0)),
        flex_direction: FlexDirection::Column,
        row_gap: Val::Px(5.0),
        border: UiRect::left(Val::Px(3.0)),
        ..default()
    }
}

fn status_line(p: &mut Kids, m: &Menu) {
    if let Some((msg, err)) = &m.status {
        p.spawn((Text::new(msg.clone()), text(SMALL_SIZE, if *err { WARN } else { INK_DIM })));
    }
}

// ----- title -----

fn title_screen(root: &mut Kids) {
    // Night skyline behind everything: moon, dark houses with warm windows, a sodium streetlamp.
    root.spawn((
        Node { position_type: PositionType::Absolute, right: Val::Px(150.0), top: Val::Px(60.0), width: Val::Px(84.0), height: Val::Px(84.0), border_radius: BorderRadius::MAX, ..default() },
        BackgroundColor(Color::srgb(0.86, 0.86, 0.78)),
    ));
    root.spawn(Node {
        position_type: PositionType::Absolute,
        bottom: Val::Px(0.0),
        left: Val::Px(0.0),
        width: Val::Percent(100.0),
        height: Val::Px(300.0),
        align_items: AlignItems::FlexEnd,
        justify_content: JustifyContent::SpaceEvenly,
        ..default()
    })
    .with_children(|row| {
        let mut r: u32 = 11;
        let mut next = |n: u32| {
            r = r.wrapping_mul(1664525).wrapping_add(1013904223);
            (r >> 16) % n
        };
        for _ in 0..9 {
            let (w, h) = (96 + next(70), 120 + next(130));
            row.spawn((
                Node { width: Val::Px(w as f32), height: Val::Px(h as f32), flex_wrap: FlexWrap::Wrap, align_content: AlignContent::FlexStart, padding: UiRect::all(Val::Px(10.0)), column_gap: Val::Px(10.0), row_gap: Val::Px(14.0), ..default() },
                BackgroundColor(Color::srgb(0.07, 0.075, 0.12)),
            ))
            .with_children(|house| {
                for _ in 0..(((w - 20) / 26) * ((h - 20) / 32)).min(12) {
                    let lit = next(100) < 38;
                    house.spawn((
                        Node { width: Val::Px(14.0), height: Val::Px(18.0), ..default() },
                        BackgroundColor(if lit { Color::srgb(0.95, 0.70, 0.32) } else { Color::srgb(0.10, 0.11, 0.17) }),
                    ));
                }
            });
        }
    });
    root.spawn(Node { height: Val::Px(70.0), ..default() });
    root.spawn((Text::new("PEST HEIST"), text(92.0, INK)));
    root.spawn((Text::new("Small, hungry, and very much not supposed to be here."), text(TEXT_SIZE + 2.0, AMBER)));
    root.spawn(Node { height: Val::Px(14.0), ..default() });
    root.spawn(Node { flex_direction: FlexDirection::Column, row_gap: Val::Px(10.0), width: Val::Px(300.0), ..default() }).with_children(|c| {
        button(c, "New run", Action::Go(Screen::Places), true, true);
        button(c, "Replay a saved run", Action::Go(Screen::Replays), false, true);
        button(c, "Quit", Action::Quit, false, true);
    });
    root.spawn(Node { height: Val::Px(6.0), ..default() });
    root.spawn((note_panel(560.0), BackgroundColor(Color::srgba(0.13, 0.10, 0.08, 0.96)), panel_border())).with_children(|n| {
        n.spawn((Text::new("Pick a real neighbourhood. Pick an animal that really lives there. Learn the bins, the dogs, the porch lights."), text(SMALL_SIZE, INK)));
        n.spawn((Text::new("Nobody is ever hurt. \"The Hendersons put a brick on the bin lid.\""), text(SMALL_SIZE, INK_DIM)));
    });
}

// ----- places -----

fn thumb(p: &mut Kids, m: &Menu, name: &str, size: f32) {
    let mut e = p.spawn(Node { width: Val::Px(size), height: Val::Px(size), flex_shrink: 0.0, ..default() });
    match m.previews.get(name) {
        Some(h) => {
            e.insert(ImageNode::new(h.clone()));
        }
        None => {
            e.insert(BackgroundColor(Color::srgb(0.10, 0.09, 0.08)));
        }
    }
}

fn places_screen(root: &mut Kids, m: &Menu) {
    root.spawn((Text::new("Where does the run begin?"), text(30.0, INK)));
    root.spawn((Text::new("Real streets from OpenStreetMap. Pick one, or find your own."), text(TEXT_SIZE - 3.0, INK_DIM)));
    root.spawn(Node { flex_direction: FlexDirection::Row, column_gap: Val::Px(24.0), align_items: AlignItems::FlexStart, ..default() }).with_children(|cols| {
        // left: presets and the search
        cols.spawn(Node { flex_direction: FlexDirection::Column, row_gap: Val::Px(6.0), width: Val::Px(560.0), ..default() }).with_children(|left| {
            for (i, p) in PRESETS.iter().enumerate() {
                let selected = m.custom_label.is_none() && m.place == Some(PlaceSpec::Preset(p.name.into()));
                let region = mapgen::region::region_code(p.lat, p.lon);
                let n = eligible_species(region).len();
                left.spawn((
                                Action::PickPreset(i),
                    Btn { base: if selected { BTN_HOVER } else { BTN }, hover: BTN_HOVER, enabled: true },
                    Node { flex_direction: FlexDirection::Row, column_gap: Val::Px(12.0), align_items: AlignItems::Center, padding: UiRect::all(Val::Px(3.0)), border: UiRect::left(Val::Px(4.0)), ..default() },
                    BackgroundColor(if selected { BTN_HOVER } else { BTN }),
                    BorderColor::all(if selected { AMBER } else { Color::NONE }),
                ))
                .with_children(|row| {
                    thumb(row, m, p.name, 44.0);
                    row.spawn(Node { flex_direction: FlexDirection::Column, ..default() }).with_children(|t| {
                        t.spawn((Text::new(p.title), text(TEXT_SIZE, INK)));
                        t.spawn((Text::new(format!("{} | {n} animals to play", short_region(&region_name(region)))), text(SMALL_SIZE - 1.0, INK_DIM)));
                    });
                });
            }
            left.spawn(Node { height: Val::Px(4.0), ..default() });
            left.spawn((Text::new("Or any place on Earth"), text(TEXT_SIZE - 1.0, INK)));
            left.spawn(Node { flex_direction: FlexDirection::Row, column_gap: Val::Px(8.0), align_items: AlignItems::FlexEnd, ..default() }).with_children(|r| {
                field(r, m, Field::Search, "Place name", &m.search, "e.g. Kreuzberg, Berlin", 370.0);
                button(r, if m.searching { "Searching..." } else { "Search" }, Action::Search, false, !m.searching);
            });
            for (i, h) in m.hits.iter().take(5).enumerate() {
                let sel = m.custom_label.as_deref() == Some(clip(&h.name, 70).as_str());
                left.spawn((
                                Action::PickHit(i),
                    Btn { base: if sel { BTN_HOVER } else { BTN }, hover: BTN_HOVER, enabled: true },
                    Node { padding: UiRect::axes(Val::Px(10.0), Val::Px(4.0)), border: UiRect::left(Val::Px(4.0)), ..default() },
                    BackgroundColor(if sel { BTN_HOVER } else { BTN }),
                    BorderColor::all(if sel { AMBER } else { Color::NONE }),
                ))
                .with_children(|b| {
                    b.spawn((Text::new(format!("{}   ({:.3}, {:.3})", clip(&h.name, 62), h.lat, h.lon)), text(SMALL_SIZE - 1.0, INK)));
                });
            }
            left.spawn(Node { flex_direction: FlexDirection::Row, column_gap: Val::Px(8.0), align_items: AlignItems::FlexEnd, ..default() }).with_children(|r| {
                field(r, m, Field::Lat, "Latitude", &m.lat, "43.67", 130.0);
                field(r, m, Field::Lon, "Longitude", &m.lon, "-79.40", 130.0);
                button(r, "Use coordinates", Action::UseLatLon, false, true);
            });
            status_line(left, m);
        });
        // right: what is selected
        cols.spawn(Node { flex_direction: FlexDirection::Column, row_gap: Val::Px(8.0), width: Val::Px(440.0), ..default() }).with_children(|right| {
            right.spawn((note_panel(440.0), BackgroundColor(PANEL_BG), panel_border())).with_children(|n| {
                match &m.place {
                    None => {
                        n.spawn((Text::new("Nothing picked yet."), text(TEXT_SIZE, INK)));
                        n.spawn((Text::new("Choose a place on the left to see its streets."), text(SMALL_SIZE, INK_DIM)));
                    }
                    Some(p) => {
                        let name = if let PlaceSpec::Preset(n) = p { n.clone() } else { String::new() };
                        n.spawn((Text::new(m.place_title()), text(TEXT_SIZE + 2.0, INK)));
                        if let Some((la, lo)) = p.coordinates() {
                            n.spawn((Text::new(format!("{la:.4}, {lo:.4}")), text(SMALL_SIZE, INK_DIM)));
                        }
                        let preview = m.previews.get(&name);
                        match preview {
                            Some(h) => {
                                n.spawn((Node { width: Val::Px(300.0), height: Val::Px(300.0), ..default() }, ImageNode::new(h.clone())));
                            }
                            None if matches!(p, PlaceSpec::Preset(_)) => {
                                n.spawn((Node { width: Val::Px(300.0), height: Val::Px(300.0), ..default() }, BackgroundColor(Color::srgb(0.10, 0.09, 0.08))));
                                n.spawn((Text::new("drawing the map..."), text(SMALL_SIZE, INK_DIM)));
                            }
                            None => {
                                if let PlaceSpec::LatLon { lat, lon } = p {
                                    let cached = mapgen::fetch::cache_path(&m.cache_dir, *lat, *lon).exists();
                                    n.spawn((Text::new(if cached { "Streets already saved on this machine; the map shows while loading." } else { "Streets are downloaded from OpenStreetMap when the run starts (needs the internet once), then kept." }), text(SMALL_SIZE, INK_DIM)));
                                }
                            }
                        }
                        if let Some(r) = p.region() {
                            n.spawn((Text::new(format!("Wildlife region: {}", short_region(&region_name(r)))), text(SMALL_SIZE, INK_DIM)));
                            n.spawn((Text::new(format!("Animals you could be: {}", list(eligible_species(r).iter().map(|(_, d)| d.name.clone())))), text(SMALL_SIZE, INK)));
                        }
                    }
                }
            });
            right.spawn(Node { flex_direction: FlexDirection::Row, column_gap: Val::Px(8.0), align_items: AlignItems::FlexEnd, ..default() }).with_children(|r| {
                field(r, m, Field::Seed, "Seed (same place + same seed = same map)", &m.seed_text, "12345", 150.0);
                button(r, "Reroll", Action::Reroll, false, true);
            });
            right.spawn(Node { flex_direction: FlexDirection::Row, column_gap: Val::Px(12.0), ..default() }).with_children(|r| {
                button(r, "Back", Action::Go(Screen::Title), false, true);
                button(r, "Choose an animal", Action::Go(Screen::Species), true, m.place.is_some() && !m.seed_text.is_empty());
            });
        });
    });
}

// ----- species -----

fn species_screen(root: &mut Kids, m: &Menu) {
    let region = m.region_of_place().unwrap_or("na_east");
    heading(root, &format!("Who are you in {}?", m.place_title()), &format!("Only animals that really live in {} are on this list.", short_region(&region_name(region))));
    let elig = eligible_species(region);
    root.spawn(Node { flex_direction: FlexDirection::Row, column_gap: Val::Px(24.0), align_items: AlignItems::FlexStart, ..default() }).with_children(|cols| {
        cols.spawn(Node { flex_direction: FlexDirection::Column, row_gap: Val::Px(6.0), width: Val::Px(300.0), ..default() }).with_children(|left| {
            for (sp, def) in &elig {
                let sel = m.species == Some(*sp);
                left.spawn((
                                Action::PickSpecies(*sp),
                    Btn { base: if sel { BTN_HOVER } else { BTN }, hover: BTN_HOVER, enabled: true },
                    Node { flex_direction: FlexDirection::Column, padding: UiRect::axes(Val::Px(12.0), Val::Px(6.0)), border: UiRect::left(Val::Px(4.0)), ..default() },
                    BackgroundColor(if sel { BTN_HOVER } else { BTN }),
                    BorderColor::all(if sel { AMBER } else { Color::NONE }),
                ))
                .with_children(|b| {
                    b.spawn((Text::new(def.name.clone()), text(TEXT_SIZE, INK)));
                    b.spawn((Text::new(if (5..=12).contains(&def.active.start_hour()) { "out by day" } else { "out at night" }), text(SMALL_SIZE - 1.0, INK_DIM)));
                });
            }
        });
        cols.spawn((note_panel(600.0), BackgroundColor(PANEL_BG), panel_border())).with_children(|card| {
            let Some(def) = m.species.and_then(|s| species_db().get(s.data_id())) else {
                card.spawn((Text::new("Pick an animal to read about its life."), text(TEXT_SIZE, INK_DIM)));
                return;
            };
            card.spawn((Text::new(def.name.clone()), text(30.0, INK)));
            card.spawn((Text::new(active_phrase(def.active.start_hour(), def.active.end_hour())), text(TEXT_SIZE - 1.0, AMBER)));
            let rows: Vec<(&str, String)> = vec![
                ("Eats", list(def.diet.iter().map(|d| words(&format!("{d:?}"))))),
                ("Tricks", list(def.tricks.iter().map(|t| words(t)))),
                ("Good at", list(def.abilities.iter().map(|a| words(&format!("{a:?}"))))),
                ("Sleeps in", list(def.shelters.iter().map(|s| words(&format!("{s:?}"))))),
                ("Size", format!("{:.0} cm long, {:.1} kg; fits through a {:.0} cm gap", def.length_cm, def.mass_kg, def.squeeze_cm)),
                ("Dogs", format!("{}", words(&format!("{:?}", def.dogs)))),
                ("People think", format!("{} - {}", words(&format!("{:?}", def.opinion)), def.regard_note)),
            ];
            for (k, v) in rows {
                card.spawn(Node { flex_direction: FlexDirection::Row, column_gap: Val::Px(10.0), ..default() }).with_children(|r| {
                    r.spawn((Node { width: Val::Px(100.0), flex_shrink: 0.0, ..default() }, Text::new(k), text(SMALL_SIZE, INK_DIM)));
                    r.spawn((Node { width: Val::Px(450.0), ..default() }, Text::new(v), text(SMALL_SIZE, INK)));
                });
            }
        });
    });
    if let Ok(e) = species_db().eligible(region) {
        if !e.crew.is_empty() {
            root.spawn((Text::new(format!("Birds you may befriend here: {}", list(e.crew.iter().map(|d| d.name.clone())))), text(SMALL_SIZE - 1.0, INK_DIM)));
        }
    }
    root.spawn(Node { flex_direction: FlexDirection::Row, column_gap: Val::Px(12.0), ..default() }).with_children(|r| {
        button(r, "Back", Action::Go(Screen::Places), false, true);
        button(r, "Start the run", Action::Start, true, m.species.is_some());
    });
}

// ----- replays -----

fn replays_screen(root: &mut Kids, m: &Menu) {
    heading(root, "Replay a saved run", &format!("Action logs found in {} (newest first). The replay re-simulates every tick and checks it against the recording.", m.log_dir.display()));
    root.spawn(Node { flex_direction: FlexDirection::Column, row_gap: Val::Px(6.0), width: Val::Px(760.0), ..default() }).with_children(|col| {
        if m.logs.is_empty() {
            col.spawn((Text::new("No saved runs yet. Play one and quit; its log is saved automatically."), text(TEXT_SIZE, INK_DIM)));
        }
        for (i, e) in m.logs.iter().enumerate() {
            let ok = e.problem.is_none();
            let name = e.path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
            let mut row = col.spawn((
                        Btn { base: BTN, hover: BTN_HOVER, enabled: ok },
                Node { flex_direction: FlexDirection::Column, padding: UiRect::axes(Val::Px(12.0), Val::Px(5.0)), ..default() },
                BackgroundColor(if ok { BTN } else { BTN_OFF }),
            ));
            if ok {
                row.insert(Action::PlayLog(i));
            }
            row.with_children(|b| {
                b.spawn((Text::new(name), text(TEXT_SIZE - 1.0, if ok { INK } else { INK_DIM })));
                let detail = match &e.problem {
                    None => format!("{} | {} | {} played", e.species, e.place, played(e.seconds)),
                    Some(p) => format!("cannot be replayed: {}", clip(p, 90)),
                };
                b.spawn((Text::new(detail), text(SMALL_SIZE - 1.0, if ok { INK_DIM } else { WARN })));
            });
        }
    });
    root.spawn(Node { flex_direction: FlexDirection::Row, column_gap: Val::Px(8.0), align_items: AlignItems::FlexEnd, ..default() }).with_children(|r| {
        field(r, m, Field::LogPath, "Or a log file somewhere else", &m.log_path, "path\\to\\session.log", 560.0);
        button(r, "Replay it", Action::OpenLogPath, false, true);
    });
    status_line(root, m);
    root.spawn(Node { flex_direction: FlexDirection::Row, column_gap: Val::Px(12.0), ..default() }).with_children(|r| {
        button(r, "Back", Action::Go(Screen::Title), false, true);
    });
}

// ----- loading -----

fn loading_screen(root: &mut Kids, m: &Menu) {
    let Some(l) = &m.launch else { return };
    root.spawn(Node { height: Val::Px(40.0), ..default() });
    root.spawn((Text::new(if l.error.is_some() { "That did not work" } else { "Building the neighbourhood" }), text(40.0, INK)));
    root.spawn((Text::new(l.title.clone()), text(TEXT_SIZE + 2.0, AMBER)));
    root.spawn((note_panel(640.0), BackgroundColor(PANEL_BG), panel_border())).with_children(|n| {
        match &l.error {
            Some(e) => {
                n.spawn((Text::new(clip(e, 300)), text(TEXT_SIZE - 2.0, WARN)));
                n.spawn((Text::new("Check the place and try again. Esc goes back."), text(SMALL_SIZE, INK_DIM)));
            }
            None => {
                for (i, s) in l.stages.iter().enumerate() {
                    let last = i + 1 == l.stages.len();
                    n.spawn((Text::new(format!("{} {s}", if last { ">" } else { "-" })), text(SMALL_SIZE, if last { INK } else { INK_DIM })));
                }
                if let Some(h) = l.map_hash {
                    n.spawn((Text::new(format!("Map ready (fingerprint {h:016x}). Opening the game window")), text(SMALL_SIZE, GOOD)));
                }
                n.spawn((Text::new(""), text(TEXT_SIZE, AMBER), LoadingDots));
            }
        }
    });
    if let Some(h) = &l.preview {
        root.spawn((Node { width: Val::Px(300.0), height: Val::Px(300.0), ..default() }, ImageNode::new(h.clone())));
    }
    if l.error.is_some() {
        root.spawn(Node { flex_direction: FlexDirection::Row, column_gap: Val::Px(12.0), ..default() }).with_children(|r| {
            button(r, "Back", Action::Go(if m.species.is_some() && m.place.is_some() { Screen::Species } else { Screen::Title }), true, true);
        });
    }
}

// ---------------------------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_split_names() {
        assert_eq!(words("OpenLids"), "open lids");
        assert_eq!(words("pry_bin_lid"), "pry bin lid");
        assert_eq!(words("Scraps"), "scraps");
    }

    #[test]
    fn active_hours_read_naturally() {
        assert_eq!(active_phrase(20, 5), "Out from 8 pm to 5 am - a night animal");
        assert_eq!(active_phrase(7, 18), "Out from 7 am to 6 pm - a day animal");
        assert_eq!(clock_12h(0), "midnight");
    }

    #[test]
    fn every_preset_region_lists_animals_the_sim_can_run() {
        let mut sets = Vec::new();
        for p in PRESETS {
            let region = mapgen::region::region_code(p.lat, p.lon);
            let e = eligible_species(region);
            assert!(e.len() >= 2, "{} offers {} animals", p.name, e.len());
            let ids: Vec<&str> = e.iter().map(|(s, _)| s.name()).collect();
            if !sets.contains(&ids) {
                sets.push(ids);
            }
        }
        assert!(sets.len() >= 3, "presets should offer at least three different animal lists: {sets:?}");
    }

    #[test]
    fn every_region_offers_somebody_and_never_a_bird() {
        for r in &species_db().regions {
            let e = eligible_species(&r.code);
            assert!(!e.is_empty(), "{}", r.code);
            assert!(e.iter().all(|(_, d)| d.is_playable()));
        }
    }

    #[test]
    fn eligibility_differs_by_place() {
        let toronto = eligible_species("na_east");
        let melbourne = eligible_species("au_south");
        assert!(toronto.iter().any(|(s, _)| *s == Species::Raccoon));
        assert!(!melbourne.iter().any(|(s, _)| *s == Species::Raccoon));
        assert!(melbourne.iter().any(|(s, _)| *s == Species::Possum));
        assert!(!toronto.iter().any(|(s, _)| *s == Species::Possum));
    }

    #[test]
    fn clip_keeps_short_text() {
        assert_eq!(clip("abc", 5), "abc");
        assert_eq!(clip("abcdefgh", 5), "ab...");
    }
}
