//! The start-up menu: type a city, see its map with a box the size of the default map, move the box
//! (drag it, or the arrow keys), pick an animal and a mode, and start the sandbox or the main game.
//!
//! The menu is its own small Bevy app. When the player starts a run it builds the map (so the loading
//! screen is honest and any OpenStreetMap download is cached), launches the game as a second `urban_life`
//! process, keeps the loading screen up until that window reports it is drawing (`--ready-file`) and then
//! closes itself. Replay works the same way through `--replay LOG`.
//!
//! Screens: Title -> Start (city search, map and box, animal, mode) -> Loading, and Title -> Replays -> Loading.
//! There is no coordinate entry anywhere: a place is a name, and the box is moved on the map.
//! The map is OpenStreetMap's own raster tiles (cached in the cache dir, attribution under the map).
//! `--menu-script "step;step"` drives the same code paths without a person, for checks (see [`exec_step`]).
//! Looks follow `ui/style.rs`: paper notes on a night scene.

#![allow(deprecated)] // `Interaction` still drives hover/press on plain UI nodes in Bevy 0.20

use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode, Stdio};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::{Mutex};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use bevy::app::AppExit;
use bevy::asset::RenderAssetUsages;
use bevy::image::{CompressedImageFormats, ImageSampler, ImageType};
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::input::ButtonState;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use bevy::ui::RelativeCursorPosition;
use mapgen::geocode::{self, Hit};
use mapgen::place::{PlaceSpec, RunNote};
use mapgen::tiles::{self, View};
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
/// The city map on screen, pixels a side (the 4 x 4 tiles are drawn at this size).
const MAP_PX: f32 = 520.0;
/// The box: the default map size, metres. The main game uses the middle `mapgen::SIZE_M` of it.
const BOX_M: f64 = crate::sandbox::DEFAULT_MAP_SIZE_M as f64;
/// Metres the arrow keys move the box (Shift: the big step).
const STEP_M: f64 = 50.0;
const BIG_STEP_M: f64 = 200.0;
/// Metres per degree of latitude (the spherical figure mapgen's projection uses).
const M_PER_DEG: f64 = 111_195.0;

// ---------------------------------------------------------------------------------------------
// State
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Screen {
    Title,
    Start,
    Replays,
    Loading,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Field {
    Search,
    LogPath,
}

/// What starting does with the box.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    /// Only your animal on the whole box (`--sandbox --bbox`).
    Sandbox,
    /// The full game on the middle of the box (`--place latlon:`).
    Main,
}

#[derive(Component, Clone, Debug, PartialEq)]
enum Action {
    Go(Screen),
    PickHit(usize),
    Search,
    Focus(Field),
    PickSpecies(Species),
    SetMode(Mode),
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

/// The city picked from the search: its name and middle, and the tiles of its map.
struct City {
    name: String,
    lat: f64,
    lon: f64,
    view: View,
    tiles: Vec<Option<Handle<Image>>>,
    failed: Option<String>,
}

impl City {
    fn loading(&self) -> bool {
        self.failed.is_none() && self.tiles.iter().any(Option::is_none)
    }
}

type TileMsg = (u64, usize, Result<Vec<u8>, String>);

#[derive(Resource)]
struct Menu {
    screen: Screen,
    city: Option<City>,
    /// Middle of the box, degrees. Always inside the city view.
    box_at: (f64, f64),
    /// Where inside the box a drag took hold, native map pixels from the box middle.
    grab: Option<(f64, f64)>,
    mode: Mode,
    seed: u64,
    species: Option<Species>,
    focus: Option<Field>,
    search: String,
    log_path: String,
    hits: Vec<Hit>,
    status: Option<(String, bool)>,
    searching: bool,
    dirty: bool,
    cache_dir: PathBuf,
    log_dir: PathBuf,
    logs: Vec<LogEntry>,
    /// Bumped for every city pick so tiles of a city the player has left are ignored.
    city_gen: u64,
    tile_rx: Option<Rx<TileMsg>>,
    search_rx: Option<Rx<Result<(Vec<Hit>, bool), String>>>,
    launch: Option<Launch>,
}

impl Menu {
    fn new(settings: &Settings) -> Menu {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map_or(7, |d| d.subsec_nanos() as u64 ^ d.as_secs());
        let log_dir = settings.log_path.parent().map_or_else(|| PathBuf::from("logs"), Path::to_path_buf);
        Menu {
            screen: Screen::Title,
            city: None,
            box_at: (0.0, 0.0),
            grab: None,
            mode: Mode::Sandbox,
            seed: nanos % 100_000,
            species: None,
            focus: None,
            search: String::new(),
            log_path: String::new(),
            hits: Vec::new(),
            status: None,
            searching: false,
            dirty: true,
            cache_dir: settings.cache_dir.clone(),
            log_dir: if log_dir.as_os_str().is_empty() { PathBuf::from("logs") } else { log_dir },
            logs: Vec::new(),
            city_gen: 0,
            tile_rx: None,
            search_rx: None,
            launch: None,
        }
    }

    fn goto(&mut self, s: Screen) {
        self.screen = s;
        self.focus = if s == Screen::Start && self.city.is_none() { Some(Field::Search) } else { None };
        self.status = None;
        self.dirty = true;
        if s == Screen::Replays {
            self.logs = scan_logs(&self.log_dir);
        }
    }

    fn region(&self) -> Option<&'static str> {
        self.city.as_ref().map(|c| mapgen::region::region_code(c.lat, c.lon))
    }

    fn city_name(&self) -> String {
        self.city.as_ref().map_or_else(|| "no city yet".into(), |c| c.name.clone())
    }

    /// Anything still going on that a script (or a screenshot) should wait for.
    fn busy(&self) -> bool {
        self.searching || (self.screen == Screen::Start && self.city.as_ref().is_some_and(City::loading))
    }

    /// The box as (south, west, north, east), degrees.
    fn bbox(&self) -> (f64, f64, f64, f64) {
        mapgen::square_bbox(self.box_at.0, self.box_at.1, BOX_M)
    }
}

pub fn run(settings: &Settings) -> ExitCode {
    let exit = App::new()
        .add_plugins(DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window { title: "Urban Life".into(), ..default() }),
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
            (script, typing, clicks, hover, collect_search, collect_tiles, drag_box, update_box, drive_launch, tour, rebuild).chain(),
        )
        .run();
    match exit {
        AppExit::Success => ExitCode::SUCCESS,
        AppExit::Error(_) => ExitCode::FAILURE,
    }
}

// ---------------------------------------------------------------------------------------------
// Steps: what a person does, as text. The scripted check and the screenshot tour both run these.
//   screen title|start|replays   search NAME   pick N   move EAST_M NORTH_M   key ArrowRight [COUNT]
//   drag DX DY (screen pixels on the map)   animal NAME   mode sandbox|main   start
// ---------------------------------------------------------------------------------------------

fn exec_step(m: &mut Menu, step: &str, time: &Time, exit: &mut MessageWriter<AppExit>, keys: &mut MessageWriter<KeyboardInput>, window: Entity) -> Result<(), String> {
    let step = step.trim();
    if m.screen == Screen::Title && matches!(step.split(' ').next(), Some("search" | "pick" | "move" | "key" | "drag" | "animal" | "mode" | "start")) {
        return Err(format!("'{step}' needs the start screen: begin the script with 'screen start'"));
    }
    let (cmd, rest) = step.split_once(' ').map_or((step, ""), |(c, r)| (c, r.trim()));
    let num = |s: &str| s.trim().parse::<f64>().map_err(|_| format!("'{s}' is not a number in step '{step}'"));
    match cmd {
        "screen" => match rest {
            "title" => m.goto(Screen::Title),
            "start" => apply(m, Action::Go(Screen::Start), time, exit),
            "replays" => m.goto(Screen::Replays),
            _ => return Err(format!("unknown screen '{rest}'")),
        },
        "search" => {
            m.search = rest.to_string();
            apply(m, Action::Search, time, exit);
        }
        "pick" => apply(m, Action::PickHit(rest.parse().map_err(|_| format!("bad hit number in '{step}'"))?), time, exit),
        "move" => {
            let (e, n) = rest.split_once(' ').ok_or("move needs EAST_M NORTH_M")?;
            move_box_m(m, num(e)?, num(n)?);
        }
        "key" => {
            let (name, count) = rest.split_once(' ').map_or((rest, 1), |(n, c)| (n, c.trim().parse().unwrap_or(1)));
            let (code, key) = match name {
                "ArrowLeft" => (KeyCode::ArrowLeft, Key::ArrowLeft),
                "ArrowRight" => (KeyCode::ArrowRight, Key::ArrowRight),
                "ArrowUp" => (KeyCode::ArrowUp, Key::ArrowUp),
                "ArrowDown" => (KeyCode::ArrowDown, Key::ArrowDown),
                "Enter" => (KeyCode::Enter, Key::Enter),
                _ => return Err(format!("unknown key '{name}'")),
            };
            for _ in 0..count {
                keys.write(KeyboardInput { key_code: code, logical_key: key.clone(), state: ButtonState::Pressed, text: None, repeat: false, window });
            }
        }
        "drag" => {
            let (dx, dy) = rest.split_once(' ').ok_or("drag needs DX DY")?;
            let (dx, dy) = (num(dx)?, num(dy)?);
            let Some(c) = &m.city else { return Err("drag: no city picked".into()) };
            let size = c.view.size_px();
            let (bx, by) = c.view.px_of(m.box_at.0, m.box_at.1);
            let k = size / MAP_PX as f64; // screen pixels -> native pixels
            pointer(m, bx / size, by / size, true);
            pointer(m, (bx + dx * k) / size, (by + dy * k) / size, false);
            m.grab = None;
        }
        "animal" => {
            let sp = Species::parse(rest).or_else(|| individual_named(rest).and_then(|i| Species::ALL.into_iter().find(|s| s.data_id() == i.species))).ok_or(format!("unknown animal '{rest}'"))?;
            let region = m.region().ok_or("animal: no city picked")?;
            if !eligible_species(region).iter().any(|(s, _)| *s == sp) {
                return Err(format!("{rest} does not live around {}", m.city_name()));
            }
            apply(m, Action::PickSpecies(sp), time, exit);
        }
        "mode" => match rest {
            "sandbox" => apply(m, Action::SetMode(Mode::Sandbox), time, exit),
            "main" | "game" => apply(m, Action::SetMode(Mode::Main), time, exit),
            _ => return Err(format!("unknown mode '{rest}'")),
        },
        "start" => {
            apply(m, Action::Start, time, exit);
            if m.launch.is_none() {
                return Err("start: pick a city and an animal first".into());
            }
        }
        _ => return Err(format!("unknown step '{step}'")),
    }
    Ok(())
}

#[derive(Default)]
struct ScriptRun {
    steps: Vec<String>,
    next: usize,
    step_at: f32,
    done: bool,
}

/// Run `--menu-script`: one step at a time, each once the previous one's work (search, tiles) is done.
fn script(
    settings: Res<Settings>,
    time: Res<Time>,
    mut menu: ResMut<Menu>,
    mut run: Local<ScriptRun>,
    mut keys: MessageWriter<KeyboardInput>,
    windows: Query<Entity, With<Window>>,
    mut exit: MessageWriter<AppExit>,
) {
    let Some(text) = &settings.menu_script else { return };
    if run.steps.is_empty() && !run.done {
        run.steps = text.split(';').map(str::trim).filter(|s| !s.is_empty()).map(String::from).collect();
        run.step_at = time.elapsed_secs();
    }
    let Ok(window) = windows.single() else { return };
    let now = time.elapsed_secs();
    if run.done {
        // After the last step: a failed launch is the script's failure; a started one ends with the menu.
        if menu.launch.as_ref().is_some_and(|l| l.error.is_some()) {
            eprintln!("menu script: the launch failed: {}", menu.launch.as_ref().and_then(|l| l.error.clone()).unwrap_or_default());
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
    let Some(step) = run.steps.get(run.next).cloned() else {
        run.done = true;
        return;
    };
    println!("menu script: {step}");
    if let Err(e) = exec_step(&mut menu, &step, &time, &mut exit, &mut keys, window) {
        eprintln!("menu script: {e}");
        exit.write(AppExit::Error(std::num::NonZeroU8::new(1).unwrap()));
    }
    if let Some(c) = &menu.city {
        let (e, n) = offset_m(c, menu.box_at);
        println!("menu script:   box is {e:.0} m east, {n:.0} m north of the middle of the city");
    }
    run.next += 1;
    run.step_at = now;
}

// ---------------------------------------------------------------------------------------------
// `--menu --screenshot DIR`: a picture of each screen, for the committed docs/screens set
// ---------------------------------------------------------------------------------------------

/// (file name, steps run before the picture). Each step list continues from the state the last one left.
const TOUR: &[(&str, &[&str])] = &[
    ("menu-title", &["screen title"]),
    ("menu-search", &["screen start", "search guelph"]),
    ("menu-map", &["pick 0"]),
    ("menu-modes", &["move 330 -140", "animal raccoon", "mode main"]),
    ("menu-replays", &["screen replays"]),
    ("menu-loading", &[]),
];

#[derive(Default)]
struct TourRun {
    step: usize,
    frames: u32,
    started: f32,
    taken_at: Option<u32>,
    last_len: u64,
}

fn tour(
    settings: Res<Settings>,
    time: Res<Time>,
    mut menu: ResMut<Menu>,
    mut run: Local<TourRun>,
    mut commands: Commands,
    mut exit: MessageWriter<AppExit>,
    mut keys: MessageWriter<KeyboardInput>,
    windows: Query<Entity, With<Window>>,
) {
    use bevy::render::view::screenshot::{save_to_disk, Screenshot};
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
        for s in *steps {
            if let Err(e) = exec_step(&mut menu, s, &time, &mut exit, &mut keys, window) {
                eprintln!("tour: {e}");
                exit.write(AppExit::Error(std::num::NonZeroU8::new(1).unwrap()));
            }
        }
        if *name == "menu-replays" {
            menu.log_dir = dir.join("logs");
            menu.goto(Screen::Replays);
        }
        if *name == "menu-loading" {
            menu.goto(Screen::Loading);
            menu.launch = Some(Launch {
                title: "Raccoon in Guelph (main game)".into(),
                stages: vec![
                    "Reading the OpenStreetMap data saved on this machine...".into(),
                    "Laying the streets, buildings and yards".into(),
                    "Filling in bins, fences, sheds and drains where the map runs out (412 buildings, 530 props)".into(),
                ],
                build: None,
                child: None,
                ready: PathBuf::new(),
                stderr_file: PathBuf::new(),
                started: Instant::now(),
                map_hash: Some(0x1234_5678_9abc_def0),
                preview: None,
                error: None,
                args: vec![],
            });
        }
        menu.dirty = true;
    }
    run.frames += 1;
    let wait = if run.step == 0 { 4.0 } else { 2.5 };
    if run.taken_at.is_none() && run.frames >= 30 && time.elapsed_secs() - run.started >= wait && !menu.busy() {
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

/// The roster individual with this name (any case).
fn individual_named(name: &str) -> Option<traverse::Individual> {
    traverse::roster().into_iter().find(|i| i.name.eq_ignore_ascii_case(name.trim()))
}

/// The named roster individual who stands for `sp` in the menu: every playable species has exactly one.
fn individual_of(sp: Species) -> Option<traverse::Individual> {
    traverse::roster().into_iter().find(|i| i.species == sp.data_id())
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
fn thumbnail(map: &sim::map::MapData) -> Thumb {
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
    Thumb { w: tw, h: th, rgba: out }
}

// ---------------------------------------------------------------------------------------------
// The box: where it is, how it moves (pure helpers, tested)
// ---------------------------------------------------------------------------------------------

/// East and north of the city's middle, metres.
fn offset_m(city: &City, at: (f64, f64)) -> (f64, f64) {
    ((at.1 - city.lon) * M_PER_DEG * city.lat.to_radians().cos(), (at.0 - city.lat) * M_PER_DEG)
}

/// "centred on the middle of Guelph" or "320 m east and 40 m north of the middle of Guelph".
fn offset_phrase(city: &City, at: (f64, f64)) -> String {
    let (e, n) = offset_m(city, at);
    let part = |v: f64, pos: &str, neg: &str| (v.abs() >= 5.0).then(|| format!("{:.0} m {}", v.abs(), if v >= 0.0 { pos } else { neg }));
    let parts: Vec<String> = [part(e, "east", "west"), part(n, "north", "south")].into_iter().flatten().collect();
    let short = city.name.split(',').next().unwrap_or(&city.name).trim();
    if parts.is_empty() {
        format!("centred on the middle of {short}")
    } else {
        format!("{} of the middle of {short}", parts.join(" and "))
    }
}

/// Move the box by metres (east, north), keeping it inside the city map.
fn move_box_m(m: &mut Menu, east: f64, north: f64) {
    let Some(c) = &m.city else { return };
    let (lat, lon) = m.box_at;
    let (nlat, nlon) = (lat + north / M_PER_DEG, lon + east / (M_PER_DEG * lat.to_radians().cos()));
    m.box_at = c.view.clamp_centre(nlat, nlon, BOX_M);
}

/// The pointer is at (`fx`, `fy`) as fractions of the map. A press takes hold of the box (keeping the spot
/// inside it, or jumping its middle to the pointer when pressed outside); moving then drags it.
fn pointer(m: &mut Menu, fx: f64, fy: f64, press: bool) {
    let Some(c) = &m.city else { return };
    let size = c.view.size_px();
    let (px, py) = (fx * size, fy * size);
    if press {
        let (bx, by) = c.view.px_of(m.box_at.0, m.box_at.1);
        let half = BOX_M / 2.0 / tiles::metres_per_px(m.box_at.0, c.view.zoom);
        m.grab = Some(if (px - bx).abs() <= half && (py - by).abs() <= half { (bx - px, by - py) } else { (0.0, 0.0) });
    }
    let (ox, oy) = m.grab.unwrap_or((0.0, 0.0));
    let (lat, lon) = c.view.latlon_of(px + ox, py + oy);
    m.box_at = c.view.clamp_centre(lat, lon, BOX_M);
}

/// (left, top, side) on screen in pixels of the box (`size_m` a side) over the map.
fn box_rect(m: &Menu, size_m: f64) -> Option<(f32, f32, f32)> {
    let c = m.city.as_ref()?;
    let k = MAP_PX as f64 / c.view.size_px();
    let (x, y) = c.view.px_of(m.box_at.0, m.box_at.1);
    let side = size_m / tiles::metres_per_px(m.box_at.0, c.view.zoom) * k;
    Some((((x * k) - side / 2.0) as f32, ((y * k) - side / 2.0) as f32, side as f32))
}

#[derive(Component)]
struct MapSurface;
#[derive(Component)]
struct BoxMarker;
#[derive(Component)]
struct InnerMarker;
#[derive(Component)]
struct BoxInfo;

fn drag_box(mouse: Res<ButtonInput<MouseButton>>, surf: Query<&RelativeCursorPosition, With<MapSurface>>, mut menu: ResMut<Menu>) {
    if menu.screen != Screen::Start {
        return;
    }
    if mouse.just_released(MouseButton::Left) {
        menu.grab = None;
    }
    let Ok(rel) = surf.single() else { return };
    let Some(n) = rel.normalized else { return };
    if !mouse.pressed(MouseButton::Left) || (menu.grab.is_none() && !(rel.cursor_over && mouse.just_pressed(MouseButton::Left))) {
        return;
    }
    let press = mouse.just_pressed(MouseButton::Left);
    pointer(&mut menu, n.x as f64 + 0.5, n.y as f64 + 0.5, press);
}

fn place_box<F: bevy::ecs::query::QueryFilter>(q: &mut Query<&mut Node, F>, r: Option<(f32, f32, f32)>) {
    let Some((l, t, s)) = r else { return };
    for mut n in q.iter_mut() {
        let (l, t, s) = (Val::Px(l), Val::Px(t), Val::Px(s));
        if n.left != l || n.top != t || n.width != s {
            n.left = l;
            n.top = t;
            n.width = s;
            n.height = s;
        }
    }
}

/// Keep the drawn box and its caption in step with `box_at` without rebuilding the screen.
fn update_box(
    menu: Res<Menu>,
    mut outer: Query<&mut Node, (With<BoxMarker>, Without<InnerMarker>)>,
    mut inner: Query<&mut Node, (With<InnerMarker>, Without<BoxMarker>)>,
    mut info: Query<&mut Text, With<BoxInfo>>,
) {
    if menu.screen != Screen::Start {
        return;
    }
    place_box(&mut outer, box_rect(&menu, BOX_M));
    place_box(&mut inner, box_rect(&menu, mapgen::SIZE_M));
    if let Some(c) = &menu.city {
        let line = format!("{:.0} m box, {}", BOX_M, offset_phrase(c, menu.box_at));
        for mut t in &mut info {
            if t.0 != line {
                t.0 = line.clone();
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Input
// ---------------------------------------------------------------------------------------------

fn focused_text(m: &mut Menu) -> Option<&mut String> {
    match m.focus? {
        Field::Search => Some(&mut m.search),
        Field::LogPath => Some(&mut m.log_path),
    }
}

fn typing(
    mut keys: MessageReader<KeyboardInput>,
    held: Res<ButtonInput<KeyCode>>,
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
                if focus.is_some() && !(menu.screen == Screen::Start && menu.city.is_none()) {
                    menu.focus = None;
                } else {
                    match menu.screen {
                        Screen::Title => {
                            exit.write(AppExit::Success);
                        }
                        Screen::Start | Screen::Replays => menu.goto(Screen::Title),
                        Screen::Loading => {
                            if menu.launch.as_ref().is_some_and(|l| l.error.is_some() || l.child.is_none()) {
                                cancel_launch(&mut menu);
                            }
                        }
                    }
                }
                menu.dirty = true;
            }
            Key::ArrowDown | Key::ArrowUp | Key::ArrowLeft | Key::ArrowRight if focus.is_none() && menu.screen == Screen::Start => {
                let step = if held.pressed(KeyCode::ShiftLeft) || held.pressed(KeyCode::ShiftRight) { BIG_STEP_M } else { STEP_M };
                let (e, n) = match ev.logical_key {
                    Key::ArrowLeft => (-step, 0.0),
                    Key::ArrowRight => (step, 0.0),
                    Key::ArrowUp => (0.0, step),
                    _ => (0.0, -step),
                };
                move_box_m(&mut menu, e, n);
            }
            Key::Tab => {
                let next = match (menu.screen, focus) {
                    (Screen::Start, None) => Some(Field::Search),
                    (Screen::Start, Some(_)) => None,
                    (Screen::Replays, None) => Some(Field::LogPath),
                    _ => None,
                };
                menu.focus = next;
                menu.dirty = true;
            }
            Key::Enter => match focus {
                Some(Field::Search) => actions.push(Action::Search),
                Some(Field::LogPath) => actions.push(Action::OpenLogPath),
                None => match menu.screen {
                    Screen::Title => actions.push(Action::Go(Screen::Start)),
                    Screen::Start if menu.city.is_some() && menu.species.is_some() => actions.push(Action::Start),
                    _ => {}
                },
            },
            Key::Backspace => {
                if let Some(t) = focused_text(&mut menu) {
                    t.pop();
                    menu.dirty = true;
                }
            }
            Key::Space | Key::Character(_) => {
                let ch: String = match &ev.logical_key {
                    Key::Space => " ".into(),
                    Key::Character(c) => c.to_string(),
                    _ => unreachable!(),
                };
                let Some(f) = focus else { continue };
                let max = if f == Field::Search { 80 } else { 260 };
                if let Some(t) = focused_text(&mut menu) {
                    for c in ch.chars().filter(|c| !c.is_control()) {
                        if t.chars().count() < max {
                            t.push(c);
                        }
                    }
                }
                menu.dirty = true;
            }
            _ => {}
        }
    }
    for a in actions {
        apply(&mut menu, a, &time, &mut exit);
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
    let _ = time;
    m.dirty = true;
    match a {
        Action::Quit => {
            exit.write(AppExit::Success);
        }
        Action::Go(s) => m.goto(s),
        Action::Focus(f) => m.focus = Some(f),
        Action::PickHit(i) => {
            if let Some(h) = m.hits.get(i).cloned() {
                pick_city(m, &h);
            }
        }
        Action::Search => {
            if m.searching {
                return;
            }
            let q = m.search.clone();
            if geocode::normalise(&q).len() < 2 {
                m.status = Some(("Type a city name first.".into(), true));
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
        Action::PickSpecies(s) => m.species = Some(s),
        Action::SetMode(mode) => m.mode = mode,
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

/// Make a search hit the current city: lay out its map, put the box in the middle and start loading the tiles.
fn pick_city(m: &mut Menu, h: &Hit) {
    let view = View::city(h.lat, h.lon);
    let city = City { name: clip(&h.name, 70), lat: h.lat, lon: h.lon, view, tiles: vec![None; view.tiles().len()], failed: None };
    m.box_at = view.clamp_centre(h.lat, h.lon, BOX_M);
    m.grab = None;
    let region = mapgen::region::region_code(h.lat, h.lon);
    let elig = eligible_species(region);
    if !m.species.is_some_and(|sp| elig.iter().any(|(s, _)| *s == sp)) {
        m.species = elig.first().map(|(s, _)| *s);
    }
    m.city = Some(city);
    m.focus = None;
    m.status = None;
    m.city_gen += 1;
    let (gen, dir) = (m.city_gen, m.cache_dir.clone());
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        for (i, (x, y)) in view.tiles().into_iter().enumerate() {
            if tx.send((gen, i, tiles::fetch_tile(&dir, view.zoom, x, y))).is_err() {
                return;
            }
        }
    });
    m.tile_rx = Some(Mutex::new(rx));
}

// ---------------------------------------------------------------------------------------------
// Background work: search, tiles, build and launch
// ---------------------------------------------------------------------------------------------

fn collect_tiles(mut menu: ResMut<Menu>, mut images: ResMut<Assets<Image>>) {
    let mut got = Vec::new();
    if let Some(rx) = &menu.tile_rx {
        while let Some(t) = poll(rx) {
            got.push(t);
        }
    }
    let gen = menu.city_gen;
    for (g, i, res) in got {
        if g != gen {
            continue;
        }
        let Some(c) = menu.city.as_mut() else { continue };
        match res.and_then(|png| {
            Image::from_buffer(&png, ImageType::Extension("png"), CompressedImageFormats::NONE, true, ImageSampler::linear(), RenderAssetUsages::default())
                .map_err(|e| e.to_string())
        }) {
            Ok(img) => {
                if let Some(slot) = c.tiles.get_mut(i) {
                    *slot = Some(images.add(img));
                }
            }
            Err(e) => c.failed = Some(e),
        }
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
                ("No place by that name. Try a bigger area or another spelling.".into(), true)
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

type MapJob = Box<dyn FnOnce() -> Result<sim::map::MapData, String> + Send>;

fn start_run(m: &mut Menu) {
    let (Some(city), Some(species)) = (&m.city, m.species) else { return };
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let (cache, seed) = (m.cache_dir.clone(), m.seed);
    let bbox = m.bbox();
    let (offset_e, offset_n) = offset_m(city, m.box_at);
    let (kind, args, job, first_stage): (&str, Vec<String>, MapJob, &str) = match m.mode {
        Mode::Sandbox => {
            println!(
                "menu: start sandbox, box {:.6},{:.6},{:.6},{:.6} (centre {:.0} m from the middle of {})",
                bbox.0, bbox.1, bbox.2, bbox.3, offset_e.hypot(offset_n), city.name
            );
            (
                "sandbox",
                vec![
                    "--sandbox".into(),
                    "--bbox".into(),
                    format!("{:.6},{:.6},{:.6},{:.6}", bbox.0, bbox.1, bbox.2, bbox.3),
                    "--species".into(),
                    species.name().into(),
                    "--animal".into(),
                    individual_of(species).map_or_else(|| species.name().to_string(), |i| i.name),
                ],
                Box::new(move || mapgen::load_area(bbox, mapgen::fill::DEFAULT_SEED, &cache).map_err(|e| e.to_string())),
                "Reading the OpenStreetMap data for the box (kept on this machine; the first time may need a minute online)...",
            )
        }
        Mode::Main => {
            let place = PlaceSpec::LatLon { lat: m.box_at.0, lon: m.box_at.1 };
            println!("menu: start main game at {} (centre {:.0} m from the middle of {})", place.to_arg(), offset_e.hypot(offset_n), city.name);
            (
                "main game",
                vec![
                    "--place".into(),
                    place.to_arg(),
                    "--seed".into(),
                    seed.to_string(),
                    "--species".into(),
                    species.name().into(),
                    "--log".into(),
                    m.log_dir.join(format!("session-{secs}.log")).to_string_lossy().into_owned(),
                ],
                Box::new(move || place.build(seed, &cache).map_err(|e| e.to_string())),
                "Reading the OpenStreetMap data for the box (kept on this machine; the first time may need a minute online)...",
            )
        }
    };
    let title = format!("{} in {} ({kind})", individual_of(species).map_or_else(|| species_db().get(species.data_id()).map_or(species.name().to_string(), |d| d.name.clone()), |i| i.name), city.name.split(',').next().unwrap_or(&city.name));
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let _ = tx.send(BuildMsg::Stage("Laying the streets, buildings and yards".into()));
        match job() {
            Ok(map) => {
                let _ = tx.send(BuildMsg::Stage(format!(
                    "Filling in bins, fences, sheds and drains where the map runs out ({} buildings, {} props)",
                    map.buildings.len(),
                    map.props.len()
                )));
                let thumb = thumbnail(&map);
                let _ = tx.send(BuildMsg::Done { hash: map.content_hash(), thumb });
            }
            Err(e) => {
                let _ = tx.send(BuildMsg::Failed(e));
            }
        }
    });
    m.launch = Some(Launch {
        title,
        stages: vec![first_stage.to_string()],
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
    std::env::temp_dir().join(format!("urban-life-ready-{}-{secs}", std::process::id()))
}

fn cancel_launch(m: &mut Menu) {
    if let Some(mut l) = m.launch.take() {
        if let Some(c) = l.child.as_mut() {
            let _ = c.kill();
        }
    }
    let back = if m.city.is_some() && m.species.is_some() { Screen::Start } else { Screen::Title };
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
        .args(settings.quit_after.map(|q| ["--quit-after".to_string(), q.to_string()]).into_iter().flatten())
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
        Screen::Start => start_screen(root, m),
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
    root.spawn((Text::new("URBAN LIFE"), text(92.0, INK)));
    root.spawn((Text::new("Small, hungry, and very much not supposed to be here."), text(TEXT_SIZE + 2.0, AMBER)));
    root.spawn(Node { height: Val::Px(14.0), ..default() });
    root.spawn(Node { flex_direction: FlexDirection::Column, row_gap: Val::Px(10.0), width: Val::Px(300.0), ..default() }).with_children(|c| {
        button(c, "New run", Action::Go(Screen::Start), true, true);
        button(c, "Replay a saved run", Action::Go(Screen::Replays), false, true);
        button(c, "Quit", Action::Quit, false, true);
    });
    root.spawn(Node { height: Val::Px(6.0), ..default() });
    root.spawn((note_panel(560.0), BackgroundColor(Color::srgba(0.13, 0.10, 0.08, 0.96)), panel_border())).with_children(|n| {
        n.spawn((Text::new("Type a city. Put the box where you want to be. Pick an animal that really lives there. Learn the bins, the dogs, the porch lights."), text(SMALL_SIZE, INK)));
        n.spawn((Text::new("Nobody is ever hurt. \"The Hendersons put a brick on the bin lid.\""), text(SMALL_SIZE, INK_DIM)));
    });
}

// ----- start: city, map and box, animal, mode -----

fn map_panel(p: &mut Kids, m: &Menu) {
    p.spawn(Node { flex_direction: FlexDirection::Column, row_gap: Val::Px(4.0), ..default() }).with_children(|left| {
        left.spawn((
            MapSurface,
            RelativeCursorPosition::default(),
            Node { width: Val::Px(MAP_PX), height: Val::Px(MAP_PX), flex_wrap: FlexWrap::Wrap, overflow: Overflow::clip(), justify_content: JustifyContent::Center, align_items: AlignItems::Center, border: UiRect::all(Val::Px(2.0)), ..default() },
            BackgroundColor(Color::srgb(0.10, 0.09, 0.08)),
            BorderColor::all(INK_DIM),
        ))
        .with_children(|map| {
            let Some(c) = &m.city else {
                map.spawn((Text::new("Search for a city and its map appears here."), text(SMALL_SIZE, INK_DIM)));
                return;
            };
            let tile = (MAP_PX - 4.0) / c.view.n as f32;
            map.spawn(Node { position_type: PositionType::Absolute, left: Val::Px(0.0), top: Val::Px(0.0), width: Val::Px(MAP_PX - 4.0), height: Val::Px(MAP_PX - 4.0), flex_wrap: FlexWrap::Wrap, ..default() })
                .with_children(|grid| {
                    for t in &c.tiles {
                        let mut e = grid.spawn(Node { width: Val::Px(tile), height: Val::Px(tile), flex_shrink: 0.0, ..default() });
                        match t {
                            Some(h) => {
                                e.insert(ImageNode::new(h.clone()));
                            }
                            None => {
                                e.insert(BackgroundColor(Color::srgb(0.14, 0.13, 0.11)));
                            }
                        }
                    }
                });
            if let Some(why) = &c.failed {
                map.spawn((Text::new(clip(&format!("The map could not be loaded: {why}"), 120)), text(SMALL_SIZE, WARN)));
            }
            let at = |r: Option<(f32, f32, f32)>| {
                let (l, t, s) = r.unwrap_or((0.0, 0.0, 0.0));
                Node { position_type: PositionType::Absolute, left: Val::Px(l), top: Val::Px(t), width: Val::Px(s), height: Val::Px(s), ..default() }
            };
            map.spawn((
                BoxMarker,
                Node { border: UiRect::all(Val::Px(3.0)), ..at(box_rect(m, BOX_M)) },
                BackgroundColor(Color::srgba(0.85, 0.62, 0.30, 0.16)),
                BorderColor::all(AMBER),
            ));
            map.spawn((
                InnerMarker,
                Node { display: if m.mode == Mode::Main { Display::Flex } else { Display::None }, border: UiRect::all(Val::Px(1.0)), ..at(box_rect(m, mapgen::SIZE_M)) },
                BorderColor::all(Color::srgb(0.95, 0.95, 0.9)),
            ));
        });
        left.spawn((Text::new("Map: (c) OpenStreetMap contributors (openstreetmap.org/copyright)"), text(SMALL_SIZE - 3.0, INK_DIM)));
    });
}

fn mode_card(p: &mut Kids, mode: Mode, selected: bool, title: &str, line: &str) {
    p.spawn((
        Action::SetMode(mode),
        Btn { base: if selected { BTN_HOVER } else { BTN }, hover: BTN_HOVER, enabled: true },
        Node { width: Val::Px(282.0), flex_direction: FlexDirection::Column, padding: UiRect::axes(Val::Px(12.0), Val::Px(7.0)), border: UiRect::left(Val::Px(4.0)), ..default() },
        BackgroundColor(if selected { BTN_HOVER } else { BTN }),
        BorderColor::all(if selected { AMBER } else { Color::NONE }),
    ))
    .with_children(|b| {
        b.spawn((Text::new(title), text(TEXT_SIZE, INK)));
        b.spawn((Text::new(line), text(SMALL_SIZE - 1.0, INK_DIM)));
    });
}

fn start_screen(root: &mut Kids, m: &Menu) {
    root.spawn((Text::new("Where do you want to play?"), text(30.0, INK)));
    root.spawn(Node { flex_direction: FlexDirection::Row, column_gap: Val::Px(24.0), align_items: AlignItems::FlexStart, ..default() }).with_children(|cols| {
        map_panel(cols, m);
        cols.spawn(Node { flex_direction: FlexDirection::Column, row_gap: Val::Px(7.0), width: Val::Px(590.0), ..default() }).with_children(|right| {
            // 1. the city
            right.spawn(Node { flex_direction: FlexDirection::Row, column_gap: Val::Px(8.0), align_items: AlignItems::FlexEnd, ..default() }).with_children(|r| {
                field(r, m, Field::Search, "City", &m.search, "e.g. Guelph", 440.0);
                button(r, if m.searching { "Searching..." } else { "Search" }, Action::Search, false, !m.searching);
            });
            status_line(right, m);
            for (i, h) in m.hits.iter().take(4).enumerate() {
                let sel = m.city.as_ref().is_some_and(|c| c.name == clip(&h.name, 70));
                right
                    .spawn((
                        Action::PickHit(i),
                        Btn { base: if sel { BTN_HOVER } else { BTN }, hover: BTN_HOVER, enabled: true },
                        Node { padding: UiRect::axes(Val::Px(10.0), Val::Px(4.0)), border: UiRect::left(Val::Px(4.0)), ..default() },
                        BackgroundColor(if sel { BTN_HOVER } else { BTN }),
                        BorderColor::all(if sel { AMBER } else { Color::NONE }),
                    ))
                    .with_children(|b| {
                        b.spawn((Text::new(clip(&h.name, 66)), text(SMALL_SIZE - 1.0, INK)));
                    });
            }
            // 2. the box
            right.spawn((note_panel(590.0), BackgroundColor(PANEL_BG), panel_border())).with_children(|n| match &m.city {
                None => {
                    n.spawn((Text::new("Pick a city from the list."), text(TEXT_SIZE, INK_DIM)));
                }
                Some(c) => {
                    n.spawn((Text::new(c.name.clone()), text(TEXT_SIZE, INK)));
                    n.spawn((Text::new(""), text(SMALL_SIZE, AMBER), BoxInfo));
                    n.spawn((Text::new("Drag the box on the map, or press the arrow keys (Shift: bigger steps)."), text(SMALL_SIZE - 1.0, INK_DIM)));
                }
            });
            // 3. the animal
            if let Some(region) = m.region() {
                let elig = eligible_species(region);
                right.spawn((Text::new(format!("You are ({} live around here)", short_region(&region_name(region)))), text(SMALL_SIZE - 1.0, INK_DIM)));
                right.spawn(Node { flex_direction: FlexDirection::Row, flex_wrap: FlexWrap::Wrap, column_gap: Val::Px(6.0), row_gap: Val::Px(6.0), ..default() }).with_children(|row| {
                    for (sp, def) in &elig {
                        let sel = m.species == Some(*sp);
                        row.spawn((
                            Action::PickSpecies(*sp),
                            Btn { base: if sel { BTN_HOVER } else { BTN }, hover: BTN_HOVER, enabled: true },
                            Node { padding: UiRect::axes(Val::Px(12.0), Val::Px(5.0)), border: UiRect::bottom(Val::Px(3.0)), flex_direction: FlexDirection::Column, align_items: AlignItems::Center, ..default() },
                            BackgroundColor(if sel { BTN_HOVER } else { BTN }),
                            BorderColor::all(if sel { AMBER } else { Color::NONE }),
                        ))
                        .with_children(|b| {
                            let who = individual_of(*sp).map_or_else(|| def.name.clone(), |i| i.name);
                            b.spawn((Text::new(who), text(SMALL_SIZE + 1.0, INK)));
                            b.spawn((Text::new(def.name.clone()), text(SMALL_SIZE - 2.0, INK_DIM)));
                        });
                    }
                });
                if let Some(def) = m.species.and_then(|s| species_db().get(s.data_id())) {
                    right.spawn((Text::new(active_phrase(def.active.start_hour(), def.active.end_hour())), text(SMALL_SIZE - 1.0, INK_DIM)));
                    right.spawn((
                        Text::new(clip(&format!("Eats {}. Tricks: {}.", list(def.diet.iter().map(|d| words(&format!("{d:?}")))), list(def.tricks.iter().map(|t| words(t)))), 100)),
                        text(SMALL_SIZE - 2.0, INK_DIM),
                    ));
                }
            }
            // 4. the mode
            right.spawn(Node { flex_direction: FlexDirection::Row, column_gap: Val::Px(8.0), ..default() }).with_children(|row| {
                mode_card(row, Mode::Sandbox, m.mode == Mode::Sandbox, "Sandbox", "Only you, on the whole 800 m box. Wander and look.");
                mode_card(row, Mode::Main, m.mode == Mode::Main, "Main game", "The full game on the middle 600 m (white square).");
            });
            right.spawn(Node { flex_direction: FlexDirection::Row, column_gap: Val::Px(12.0), ..default() }).with_children(|r| {
                button(r, "Back", Action::Go(Screen::Title), false, true);
                button(r, if m.mode == Mode::Sandbox { "Start the sandbox" } else { "Start the main game" }, Action::Start, true, m.city.is_some() && m.species.is_some());
            });
        });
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
            button(r, "Back", Action::Go(if m.species.is_some() && m.city.is_some() { Screen::Start } else { Screen::Title }), true, true);
        });
    }
}

// ---------------------------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use mapgen::presets::PRESETS;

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
    fn every_listed_species_is_a_named_individual() {
        let db = species_db();
        for r in &db.regions {
            for (sp, def) in eligible_species(&r.code) {
                let who = individual_of(sp).unwrap_or_else(|| panic!("{} has no named individual", def.name));
                assert_eq!(who.species, def.id);
                assert!(who.name != def.name, "{} is listed by its species name", def.name);
                assert_eq!(individual_named(&who.name.to_uppercase()).map(|i| i.species), Some(def.id.clone()));
            }
        }
        assert_eq!(traverse::roster().len(), Species::ALL.len());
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

    fn test_menu() -> Menu {
        let mut m = Menu::new(&Settings::test_defaults());
        let (lat, lon) = (43.5448, -80.2482);
        let view = View::city(lat, lon);
        m.city = Some(City { name: "Guelph, Ontario, Canada".into(), lat, lon, view, tiles: vec![None; 16], failed: None });
        m.box_at = view.clamp_centre(lat, lon, BOX_M);
        m
    }

    #[test]
    fn box_starts_on_the_city_and_arrows_move_it_by_the_step() {
        let mut m = test_menu();
        let c = m.city.as_ref().unwrap();
        let (e0, n0) = offset_m(c, m.box_at);
        assert!(e0.hypot(n0) < 260.0, "starts near the middle: {e0} {n0}");
        move_box_m(&mut m, STEP_M, 0.0);
        let c = m.city.as_ref().unwrap();
        let (e1, n1) = offset_m(c, m.box_at);
        assert!((e1 - e0 - STEP_M).abs() < 0.5 && (n1 - n0).abs() < 0.5, "{e0}->{e1}, {n0}->{n1}");
    }

    #[test]
    fn the_box_can_reach_300_m_from_the_middle_and_never_leaves_the_map() {
        let mut m = test_menu();
        for _ in 0..7 {
            move_box_m(&mut m, STEP_M, 0.0);
        }
        let d = offset_m(m.city.as_ref().unwrap(), m.box_at);
        assert!(d.0.hypot(d.1) >= 300.0, "moved {d:?}");
        // pushed far in every direction the box stays inside the tiles (so inside any saved extract)
        let view = m.city.as_ref().unwrap().view;
        for (e, n) in [(5000.0, 0.0), (-5000.0, 0.0), (0.0, 5000.0), (0.0, -5000.0)] {
            move_box_m(&mut m, e, n);
            let b = m.bbox();
            let v = view.bbox();
            assert!(b.0 >= v.0 && b.1 >= v.1 && b.2 <= v.2 && b.3 <= v.3, "{b:?} outside {v:?}");
        }
    }

    #[test]
    fn dragging_keeps_the_grip_and_clamps() {
        let mut m = test_menu();
        let view = m.city.as_ref().unwrap().view;
        let (bx, by) = view.px_of(m.box_at.0, m.box_at.1);
        let size = view.size_px();
        let before = m.box_at;
        // grab 40 native px right of the box middle, move 100 px right
        pointer(&mut m, (bx + 40.0) / size, by / size, true);
        pointer(&mut m, (bx + 140.0) / size, by / size, false);
        let (nx, ny) = view.px_of(m.box_at.0, m.box_at.1);
        assert!((nx - bx - 100.0).abs() < 1.0 && (ny - by).abs() < 1.0, "{nx} {ny} vs {bx} {by}");
        assert_ne!(before, m.box_at);
        // far outside: clamped
        pointer(&mut m, 5.0, 5.0, false);
        let b = m.bbox();
        assert!(b.2 <= view.bbox().2 && b.3 <= view.bbox().3);
    }

    #[test]
    fn the_box_given_to_the_sandbox_is_the_box_drawn() {
        let mut m = test_menu();
        move_box_m(&mut m, 300.0, -120.0);
        let b = m.bbox();
        let (lat, lon, h, w) = mapgen::bbox_square(b);
        assert!((h - BOX_M).abs() < 1e-3 && (w - BOX_M).abs() < 1e-3);
        assert!((lat - m.box_at.0).abs() < 1e-9 && (lon - m.box_at.1).abs() < 1e-9);
        // and the drawn rectangle is the right size: 800 m at zoom 16 is ~ MAP_PX * 800 / (view metres)
        let (_, _, side) = box_rect(&m, BOX_M).unwrap();
        let view = m.city.as_ref().unwrap().view;
        let expect = BOX_M / tiles::metres_per_px(lat, 16) / view.size_px() * MAP_PX as f64;
        assert!((side as f64 - expect).abs() < 0.01);
    }

    #[test]
    fn offsets_read_in_words() {
        let m = test_menu();
        let c = m.city.as_ref().unwrap();
        assert_eq!(offset_phrase(c, (c.lat, c.lon)), "centred on the middle of Guelph");
        let p = offset_phrase(c, (c.lat - 40.0 / M_PER_DEG, c.lon + 320.0 / (M_PER_DEG * c.lat.to_radians().cos())));
        assert_eq!(p, "320 m east and 40 m south of the middle of Guelph");
    }

    #[test]
    fn nothing_in_the_menu_asks_for_coordinates() {
        let src = include_str!("menu.rs");
        let tests_at = src.find("#[cfg(test)]").unwrap();
        let code = src[..tests_at].to_lowercase();
        for banned in ["field::lat", "field::lon", "uselatlon", "\"latitude\"", "\"longitude\""] {
            assert!(!code.contains(banned), "menu still has {banned}");
        }
    }
}
