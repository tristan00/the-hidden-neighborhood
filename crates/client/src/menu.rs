#![allow(deprecated)]

use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Mutex;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use area::store::Key as Square;
use area_describer::gather::Status;
use area_describer::geocode::{self, Hit};
use area_describer::tiles::{self, View};
use bevy::app::AppExit;
use bevy::asset::RenderAssetUsages;
use bevy::clipboard::Clipboard;
use bevy::image::{CompressedImageFormats, ImageSampler, ImageType};
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::input::ButtonState;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use bevy::ui::RelativeCursorPosition;
use mechanics::game::{Game, GameSpec};
use place::PlaceSpec;
use sim::progress::Phase;
use sim::species::{Species, SpeciesDef};

use crate::models::species_db;
use crate::ui::settings::{SettingsPlugin, SettingsUi};
use crate::ui::style::*;
use crate::ui::widgets::*;
use crate::Settings;

const NIGHT: Color = Color::srgb(0.045, 0.055, 0.095);
const PIN: Color = Color::srgb(0.80, 0.16, 0.16);
const PIN_PX: f32 = 16.0;
const MAP_PX: f32 = 700.0;
const SIDE_PX: f32 = 460.0;
const FIELD_CHARS: usize = 34;
const MAX_SEARCH: usize = 120;
const PAGE_SAVES: usize = 8;
const SOURCE_ROWS: usize = 18;
const SOURCE_PX: f32 = 372.0;
const STEP_PX: f32 = 340.0;
const BAR_PX: f32 = 720.0;
const PREVIEW_PX: f32 = 340.0;
const SIZE_STEP_M: f64 = 50.0;
const STEP_M: f64 = 50.0;
const BIG_STEP_M: f64 = 200.0;
const M_PER_DEG: f64 = 111_195.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Screen {
    Title,
    Start,
    Saves,
    Loading,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    Main,
    Sandbox,
}

#[derive(Component, Clone, Debug, PartialEq)]
enum Action {
    Go(Screen),
    PickHit(usize),
    Search,
    Resize(f64),
    PickSpecies(Species),
    SetMode(Mode),
    Start,
    Load(usize),
    Forget(usize),
    Page(usize),
    Cancel,
    Retry,
    Settings,
    Quit,
}

struct Save {
    name: String,
    title: String,
    detail: Result<String, String>,
}

type Rx<T> = Mutex<Receiver<T>>;

fn poll<T>(rx: &Rx<T>) -> Option<T> {
    rx.lock().ok()?.try_recv().ok()
}

enum BuildMsg {
    Stage(area_describer::Stage),
    Source(String, Status),
    Done,
    Failed(String),
}

#[derive(Clone, Copy, PartialEq)]
enum Step {
    Describe(area_describer::Stage),
    Run(Phase),
}

impl Step {
    fn label(self) -> &'static str {
        match self {
            Step::Describe(s) => s.label(),
            Step::Run(Phase::Streets) => "Streets, lots and fences",
            Step::Run(Phase::Yards) => "Yards and gardens",
            Step::Run(Phase::Doors) => "Slopes, doors and gates",
            Step::Run(Phase::Rooms) => "Rooms and furniture",
            Step::Run(Phase::People) => "Residents and animals",
            Step::Run(Phase::Replay) => "Your progress",
            Step::Run(Phase::World) => "Buildings and plants",
            Step::Run(Phase::Window) => "Opening the game",
        }
    }

    fn weight(self) -> f32 {
        match self {
            Step::Describe(area_describer::Stage::FetchData) => 8.0,
            Step::Describe(area_describer::Stage::StreetsAndLots | area_describer::Stage::YardsAndGround) => 4.0,
            Step::Describe(area_describer::Stage::Buildings) => 3.0,
            Step::Describe(area_describer::Stage::Businesses) => 2.0,
            Step::Run(Phase::Doors | Phase::World) => 8.0,
            Step::Run(Phase::Streets | Phase::People | Phase::Replay | Phase::Window) => 4.0,
            Step::Run(Phase::Yards | Phase::Rooms) => 2.0,
        }
    }
}

struct Launch {
    title: String,
    args: Vec<String>,
    save: Option<String>,
    steps: Vec<Step>,
    took: Vec<f32>,
    share: f32,
    sources: Vec<(String, Status)>,
    build: Option<Rx<BuildMsg>>,
    child: Option<Child>,
    ready: PathBuf,
    preview: Option<Handle<Image>>,
    error: Option<(&'static str, PathBuf)>,
    started: Instant,
}

impl Launch {
    fn new(title: String, args: Vec<String>, save: Option<String>, build: Option<Receiver<BuildMsg>>, cached: bool) -> Launch {
        let ms = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis());
        let has_save = save.is_some();
        let describe: Vec<Step> = if has_save {
            Vec::new()
        } else if cached {
            vec![Step::Describe(area_describer::Stage::FetchData)]
        } else {
            area_describer::Stage::ALL.into_iter().map(Step::Describe).collect()
        };
        let steps: Vec<Step> = describe
            .into_iter()
            .chain(Phase::ALL.into_iter().filter(|p| has_save || *p != Phase::Replay).map(Step::Run))
            .collect();
        Launch {
            title,
            args,
            save,
            steps,
            took: Vec::new(),
            share: 0.0,
            sources: Vec::new(),
            build: build.map(Mutex::new),
            child: None,
            ready: std::env::temp_dir().join(format!("urban-life-ready-{}-{ms}", std::process::id())),
            preview: None,
            error: None,
            started: Instant::now(),
        }
    }

    fn step(&self) -> Step {
        self.steps[self.took.len().min(self.steps.len() - 1)]
    }

    fn reach(&mut self, step: Step, share: f32) -> bool {
        let Some(at) = self.steps.iter().position(|s| *s == step) else { return false };
        let moved = at > self.took.len();
        while self.took.len() < at {
            let spent = self.started.elapsed().as_secs_f32() - self.took.iter().sum::<f32>();
            self.took.push(spent);
        }
        self.share = share;
        moved
    }

    fn done(&self) -> f32 {
        let share = match self.step() {
            Step::Describe(area_describer::Stage::FetchData) => self.sources.iter().filter(|s| !matches!(s.1, Status::Waiting | Status::Loading)).count() as f32 / self.sources.len().max(1) as f32,
            Step::Describe(_) | Step::Run(_) => self.share,
        };
        let passed: f32 = self.steps[..self.took.len()].iter().map(|s| s.weight()).sum();
        (passed + share * self.step().weight()) / self.steps.iter().map(|s| s.weight()).sum::<f32>()
    }

    fn stderr_file(&self) -> PathBuf {
        self.ready.with_extension("err")
    }

    fn fail(&mut self, why: &'static str, detail: &str) {
        let dir = area_describer::data_dir().join("logs");
        let log = dir.join(self.ready.with_extension("txt").file_name().unwrap_or_default());
        let text = format!("{}\n{why}\nwhile: {}\nargs: {}\n\n{detail}\n", self.title, self.step().label(), self.args.join(" "));
        if let Err(e) = std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(&log, text)) {
            eprintln!("urban_life: launch log: {e}");
        }
        self.error = Some((why, log));
        self.tidy();
    }

    fn tidy(&self) {
        for f in [self.ready.clone(), self.stderr_file(), crate::boot::step_file(&self.ready), crate::boot::preview_file(&self.ready)] {
            let _ = std::fs::remove_file(f);
        }
    }
}

struct Spot {
    hit: usize,
    name: String,
    lat: f64,
    lon: f64,
    view: View,
    tiles: Vec<Option<Handle<Image>>>,
    failed: bool,
}

impl Spot {
    fn loading(&self) -> bool {
        !self.failed && self.tiles.iter().any(Option::is_none)
    }
}

type TileMsg = (usize, Result<Vec<u8>, String>);

#[derive(Resource)]
struct Menu {
    screen: Screen,
    spot: Option<Spot>,
    box_at: (f64, f64),
    size_m: f64,
    grab: Option<(f64, f64)>,
    mode: Mode,
    seed: u64,
    species: Option<Species>,
    search: String,
    searched: String,
    hits: Vec<Hit>,
    problem: Option<String>,
    sure: Option<usize>,
    page: usize,
    dirty: bool,
    cache_dir: PathBuf,
    saves: Vec<Save>,
    tile_rx: Option<Rx<TileMsg>>,
    search_rx: Option<Rx<Result<Vec<Hit>, String>>>,
    launch: Option<Launch>,
}

impl Menu {
    fn new(settings: &Settings) -> Menu {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map_or(7, |d| d.subsec_nanos() as u64 ^ d.as_secs());
        Menu {
            screen: Screen::Title,
            spot: None,
            box_at: (0.0, 0.0),
            size_m: area_describer::DEFAULT_SIZE_M,
            grab: None,
            mode: Mode::Main,
            seed: nanos % 100_000,
            species: None,
            search: String::new(),
            searched: String::new(),
            hits: presets(),
            problem: None,
            sure: None,
            page: 0,
            dirty: true,
            cache_dir: settings.cache_dir.clone(),
            saves: scan_saves(),
            tile_rx: None,
            search_rx: None,
            launch: None,
        }
    }

    fn goto(&mut self, s: Screen) {
        self.screen = s;
        self.saves = scan_saves();
        (self.sure, self.page) = (None, 0);
        self.dirty = true;
    }

    fn eligible(&self) -> Vec<(Species, &'static SpeciesDef)> {
        self.spot.as_ref().map_or_else(Vec::new, |c| eligible_species(area_describer::region::region_code(c.lat, c.lon)))
    }

    fn busy(&self) -> bool {
        self.search_rx.is_some() || (self.screen == Screen::Start && self.spot.as_ref().is_some_and(Spot::loading))
    }

    fn centre_box(&mut self, lat: f64, lon: f64) {
        if let Some(c) = &self.spot {
            self.box_at = c.view.clamp_centre(lat, lon, self.size_m);
        }
    }
}

pub fn run(settings: &Settings) -> ExitCode {
    let exit = App::new()
        .insert_resource(settings.clone())
        .add_plugins((crate::screen::plugins("Urban Life", settings), crate::screen::ScreenPlugin, SettingsPlugin))
        .insert_resource(ClearColor(NIGHT))
        .insert_resource(Menu::new(settings))
        .add_systems(Startup, |mut c: Commands| {
            c.spawn(Camera2d);
        })
        .add_systems(
            Update,
            (navigation, script, typing, clicks, collect_search, collect_tiles, drag_box, update_box, drive_launch, tour, rebuild, crate::shots::single_shot).chain(),
        )
        .run();
    match exit {
        AppExit::Success => ExitCode::SUCCESS,
        AppExit::Error(_) => ExitCode::FAILURE,
    }
}

fn navigation(menu: Res<Menu>, settings: Res<SettingsUi>, mut covered: ResMut<crate::prefs::Covered>, mut nav: ResMut<Nav>) {
    covered.0 = true;
    nav.arrows = menu.screen != Screen::Start || settings.open;
    nav.tab = true;
}

fn exec_step(m: &mut Menu, step: &str, exit: &mut MessageWriter<AppExit>, keys: &mut MessageWriter<KeyboardInput>, window: Entity) -> Result<(), String> {
    let step = step.trim();
    if m.screen == Screen::Title && matches!(step.split(' ').next(), Some("search" | "pick" | "move" | "size" | "key" | "drag" | "animal" | "mode" | "start")) {
        return Err(format!("'{step}' needs the start screen: begin the script with 'screen start'"));
    }
    let (cmd, rest) = step.split_once(' ').map_or((step, ""), |(c, r)| (c, r.trim()));
    let num = |s: &str| s.trim().parse::<f64>().map_err(|_| format!("'{s}' is not a number in step '{step}'"));
    match cmd {
        "screen" => match rest {
            "title" => m.goto(Screen::Title),
            "start" => apply(m, Action::Go(Screen::Start), exit),
            "saves" => m.goto(Screen::Saves),
            _ => return Err(format!("unknown screen '{rest}'")),
        },
        "search" => {
            m.search = rest.to_string();
            apply(m, Action::Search, exit);
        }
        "pick" => apply(m, Action::PickHit(rest.parse().map_err(|_| format!("bad hit number in '{step}'"))?), exit),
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
            let Some(c) = &m.spot else { return Err("drag: no place picked".into()) };
            let size = c.view.size_px();
            let (bx, by) = c.view.px_of(m.box_at.0, m.box_at.1);
            let k = size / MAP_PX as f64;
            pointer(m, bx / size, by / size, true);
            pointer(m, (bx + dx * k) / size, (by + dy * k) / size, false);
            m.grab = None;
        }
        "animal" => {
            let sp = Species::parse(rest).or_else(|| individual_named(rest).and_then(|i| Species::ALL.into_iter().find(|s| s.data_id() == i.species))).ok_or(format!("unknown animal '{rest}'"))?;
            if !m.eligible().iter().any(|(s, _)| *s == sp) {
                return Err(format!("{rest} does not live here"));
            }
            apply(m, Action::PickSpecies(sp), exit);
        }
        "size" => {
            let by = num(rest)? - m.size_m;
            apply(m, Action::Resize(by), exit);
        }
        "mode" => match rest {
            "sandbox" => apply(m, Action::SetMode(Mode::Sandbox), exit),
            "main" => apply(m, Action::SetMode(Mode::Main), exit),
            _ => return Err(format!("unknown mode '{rest}'")),
        },
        "start" => {
            apply(m, Action::Start, exit);
            if m.launch.is_none() {
                return Err("start: pick a place and an animal first".into());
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
    let Some(step) = run.steps.get(run.next).cloned() else {
        run.done = true;
        return;
    };
    println!("menu script: {step}");
    if let Err(e) = exec_step(&mut menu, &step, &mut exit, &mut keys, window) {
        eprintln!("menu script: {e}");
        exit.write(AppExit::Error(std::num::NonZeroU8::new(1).unwrap()));
    }
    run.next += 1;
    run.step_at = now;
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

fn tour(
    settings: Res<Settings>,
    time: Res<Time>,
    mut menu: ResMut<Menu>,
    mut panel: ResMut<SettingsUi>,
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
        panel.hide();
        for s in *steps {
            if let Some(page) = s.strip_prefix("settings ") {
                panel.show();
                panel.page(page);
            } else if let Err(e) = exec_step(&mut menu, s, &mut exit, &mut keys, window) {
                eprintln!("tour: {e}");
                exit.write(AppExit::Error(std::num::NonZeroU8::new(1).unwrap()));
            }
        }
        if *name == "menu-loading" {
            menu.goto(Screen::Loading);
            let (tx, rx) = channel();
            for (name, status) in [("OpenStreetMap", Status::Cached), ("Overture buildings", Status::Loaded), ("MassGIS 15 cm", Status::Unavailable), ("USGS 3DEP LiDAR", Status::Loading), ("Surface rasters", Status::Skipped), ("AllThePlaces", Status::Waiting)] {
                let _ = tx.send(BuildMsg::Source(name.into(), status));
            }
            menu.launch = Some(Launch::new("Biscuit, 29 Hancock Street".into(), vec![], None, Some(rx), false));
        }
        if let Some(l) = menu.launch.as_mut().filter(|_| *name == "menu-failed") {
            l.fail("A map could not be made here. Try moving the box or changing its size.", "tour");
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

fn sim_species(def: &SpeciesDef) -> Option<Species> {
    Species::ALL.into_iter().find(|s| s.data_id() == def.id)
}

fn individual_named(name: &str) -> Option<sim::motion::Individual> {
    sim::motion::roster().into_iter().find(|i| i.name.eq_ignore_ascii_case(name.trim()))
}

fn individual_of(sp: Species) -> Option<sim::motion::Individual> {
    sim::motion::roster().into_iter().find(|i| i.species == sp.data_id())
}

fn eligible_species(region: &str) -> Vec<(Species, &'static SpeciesDef)> {
    species_db()
        .eligible(region)
        .map(|e| e.playable.iter().filter_map(|d| sim_species(d).map(|s| (s, *d))).collect())
        .unwrap_or_default()
}

fn species_name(sp: Species) -> String {
    species_db().get(sp.data_id()).map_or_else(|| sp.name().to_string(), |d| d.name.clone())
}

fn animal_name(sp: Species) -> String {
    individual_of(sp).map_or_else(|| species_name(sp), |i| i.name)
}

fn newest(m: &Menu) -> Option<usize> {
    m.saves.iter().position(|s| s.detail.is_ok())
}

fn presets() -> Vec<Hit> {
    area_describer::presets::PRESETS.iter().map(|p| Hit { name: p.title.to_string(), lat: p.lat, lon: p.lon }).collect()
}

fn ago(at: SystemTime) -> String {
    let mins = at.elapsed().map_or(0, |d| d.as_secs() / 60);
    match mins {
        0..=59 => format!("{mins} min ago"),
        60..=1439 => format!("{} h ago", mins / 60),
        _ => format!("{} days ago", mins / 1440),
    }
}

fn split_name(name: &str) -> (String, String) {
    let parts: Vec<&str> = name.split(", ").collect();
    let numbered = parts.len() > 2 && !parts[0].contains(' ') && parts[0].starts_with(|c: char| c.is_ascii_digit());
    let head = if numbered { 2 } else { 1 };
    (parts[..head].join(" "), parts[head..].join(", "))
}

fn scan_saves() -> Vec<Save> {
    let Ok(rd) = std::fs::read_dir(Game::save_dir()) else { return Vec::new() };
    let mut files: Vec<(SystemTime, PathBuf)> = rd
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "log"))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    files.sort_by(|a, b| b.0.cmp(&a.0));
    files
        .into_iter()
        .map(|(at, p)| {
            let name = p.file_stem().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
            match save_detail(&p) {
                Ok((title, detail)) => Save { name, title, detail: Ok(format!("{detail}, {}", ago(at))) },
                Err(e) => Save { title: name.clone(), name, detail: Err(e) },
            }
        })
        .collect()
}

fn save_detail(log: &Path) -> Result<(String, String), String> {
    let read = |p: &Path| std::fs::read_to_string(p).map_err(|e| e.to_string());
    let spec = GameSpec::parse(&read(&log.with_extension("spec"))?)?;
    let minutes = mechanics::ActionLog::parse(&read(log)?).map_err(|e| e.to_string())?.ticks() / sim::TICKS_PER_SECOND as u64 / 60;
    let place = read(&log.with_extension("name")).unwrap_or_else(|_| spec.place.title());
    Ok((format!("{}, {place}", species_name(spec.species)), format!("{minutes} min played")))
}

fn image_from_rgba(width: u32, height: u32, rgba: Vec<u8>) -> Image {
    Image::new(
        Extent3d { width, height, depth_or_array_layers: 1 },
        TextureDimension::D2,
        rgba,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    )
}

fn move_box_m(m: &mut Menu, east: f64, north: f64) {
    let (lat, lon) = m.box_at;
    m.centre_box(lat + north / M_PER_DEG, lon + east / (M_PER_DEG * lat.to_radians().cos()));
}

fn pointer(m: &mut Menu, fx: f64, fy: f64, press: bool) {
    let Some(c) = &m.spot else { return };
    let size = c.view.size_px();
    let (px, py) = (fx * size, fy * size);
    if press {
        let (bx, by) = c.view.px_of(m.box_at.0, m.box_at.1);
        let half = m.size_m / 2.0 / tiles::metres_per_px(m.box_at.0, c.view.zoom);
        m.grab = Some(if (px - bx).abs() <= half && (py - by).abs() <= half { (bx - px, by - py) } else { (0.0, 0.0) });
    }
    let (ox, oy) = m.grab.unwrap_or((0.0, 0.0));
    let (lat, lon) = c.view.latlon_of(px + ox, py + oy);
    m.centre_box(lat, lon);
}

fn box_rect(m: &Menu) -> Option<(f32, f32, f32)> {
    let c = m.spot.as_ref()?;
    let k = MAP_PX as f64 / c.view.size_px();
    let (x, y) = c.view.px_of(m.box_at.0, m.box_at.1);
    let side = m.size_m / tiles::metres_per_px(m.box_at.0, c.view.zoom) * k;
    Some(((x * k - side / 2.0) as f32, (y * k - side / 2.0) as f32, side as f32))
}

#[derive(Component)]
struct MapSurface;
#[derive(Component)]
struct BoxMarker;

fn drag_box(mouse: Res<ButtonInput<MouseButton>>, surf: Query<&RelativeCursorPosition, With<MapSurface>>, mut menu: ResMut<Menu>) {
    if menu.screen != Screen::Start {
        return;
    }
    if mouse.just_released(MouseButton::Left) {
        menu.dirty |= menu.grab.take().is_some();
    }
    let Ok(rel) = surf.single() else { return };
    let Some(n) = rel.normalized else { return };
    if !mouse.pressed(MouseButton::Left) || (menu.grab.is_none() && !(rel.cursor_over && mouse.just_pressed(MouseButton::Left))) {
        return;
    }
    let press = mouse.just_pressed(MouseButton::Left);
    pointer(&mut menu, n.x as f64 + 0.5, n.y as f64 + 0.5, press);
}

fn update_box(menu: Res<Menu>, mut boxes: Query<&mut Node, With<BoxMarker>>) {
    let Some((l, t, s)) = box_rect(&menu) else { return };
    for mut n in &mut boxes {
        let (l, t, s) = (Val::Px(l), Val::Px(t), Val::Px(s));
        if n.left != l || n.top != t {
            n.left = l;
            n.top = t;
            n.width = s;
            n.height = s;
        }
    }
}

fn type_text(m: &mut Menu, s: &str) {
    if m.screen == Screen::Start {
        m.search = m.search.chars().chain(s.chars().map(|c| if c.is_control() { ' ' } else { c })).take(MAX_SEARCH).collect();
        m.dirty = true;
    }
}

fn typing(mut keys: MessageReader<KeyboardInput>, settings: Res<SettingsUi>, nav: Res<Nav>, held: Res<ButtonInput<KeyCode>>, mut menu: ResMut<Menu>, mut clipboard: ResMut<Clipboard>, mut exit: MessageWriter<AppExit>) {
    let ctrl = held.any_pressed([KeyCode::ControlLeft, KeyCode::ControlRight]);
    let alt = held.any_pressed([KeyCode::AltLeft, KeyCode::AltRight]);
    for ev in keys.read().filter(|ev| ev.state.is_pressed() && !settings.open) {
        match &ev.logical_key {
            Key::Escape => {
                let a = match menu.screen {
                    Screen::Title => Action::Quit,
                    Screen::Start | Screen::Saves => Action::Go(Screen::Title),
                    Screen::Loading => Action::Cancel,
                };
                apply(&mut menu, a, &mut exit);
            }
            Key::ArrowDown | Key::ArrowUp | Key::ArrowLeft | Key::ArrowRight if menu.screen == Screen::Start => {
                let step = if held.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]) { BIG_STEP_M } else { STEP_M };
                let (e, n) = match ev.logical_key {
                    Key::ArrowLeft => (-step, 0.0),
                    Key::ArrowRight => (step, 0.0),
                    Key::ArrowUp => (0.0, step),
                    _ => (0.0, -step),
                };
                move_box_m(&mut menu, e, n);
            }
            Key::Enter if !ev.repeat && !alt && nav.at.is_none() => {
                let a = match menu.screen {
                    Screen::Title => newest(&menu).map_or(Action::Go(Screen::Start), Action::Load),
                    Screen::Start if menu.search != menu.searched => Action::Search,
                    Screen::Start if menu.search_rx.is_none() && menu.problem.is_none() => Action::Start,
                    Screen::Loading if menu.launch.as_ref().is_some_and(|l| l.error.is_some()) => Action::Retry,
                    _ => continue,
                };
                apply(&mut menu, a, &mut exit);
            }
            Key::Backspace if menu.screen == Screen::Start => {
                if ctrl {
                    menu.search.clear();
                } else {
                    menu.search.pop();
                }
                menu.dirty = true;
            }
            Key::Character(c) if ctrl && !alt => {
                if c.eq_ignore_ascii_case("v") {
                    if let Some(Ok(s)) = clipboard.fetch_text().poll_result() {
                        type_text(&mut menu, s.trim());
                    }
                }
            }
            Key::Space => type_text(&mut menu, " "),
            Key::Character(c) => type_text(&mut menu, c),
            _ => {}
        }
    }
}

fn clicks(q: Query<(&Interaction, &Action), Changed<Interaction>>, mut settings: ResMut<SettingsUi>, mut menu: ResMut<Menu>, mut exit: MessageWriter<AppExit>) {
    for a in pressed(&q) {
        match a {
            Action::Settings => settings.show(),
            a => apply(&mut menu, a, &mut exit),
        }
    }
}

fn apply(m: &mut Menu, a: Action, exit: &mut MessageWriter<AppExit>) {
    m.dirty = true;
    match a {
        Action::Quit => {
            exit.write(AppExit::Success);
        }
        Action::Go(s) => m.goto(s),
        Action::PickHit(i) => pick_spot(m, i),
        Action::Search => start_search(m),
        Action::PickSpecies(s) => m.species = Some(s),
        Action::SetMode(mode) => m.mode = mode,
        Action::Start => start_run(m),
        Action::Load(i) => {
            if let Some(name) = m.saves.get(i).map(|s| s.name.clone()) {
                load_save(m, name);
            }
        }
        Action::Forget(i) if m.sure == Some(i) => {
            if let Some(Save { name, .. }) = m.saves.get(i) {
                for kind in ["log", "spec", "fog", "name"] {
                    let _ = std::fs::remove_file(Game::save_dir().join(format!("{name}.{kind}")));
                }
            }
            m.goto(Screen::Saves);
        }
        Action::Forget(i) => m.sure = Some(i),
        Action::Page(p) => m.page = p,
        Action::Cancel => cancel_launch(m),
        Action::Retry => match m.launch.take() {
            Some(Launch { save: Some(name), .. }) => load_save(m, name),
            _ => start_run(m),
        },
        Action::Resize(by) => {
            m.size_m = (m.size_m + by).clamp(area_describer::MIN_SIZE_M, area_describer::MAX_SIZE_M);
            m.centre_box(m.box_at.0, m.box_at.1);
        }
        Action::Settings => {}
    }
}

fn start_search(m: &mut Menu) {
    if m.search_rx.is_some() || geocode::normalise(&m.search).len() < 2 {
        return;
    }
    let (q, dir) = (m.search.clone(), m.cache_dir.clone());
    m.searched = q.clone();
    m.problem = None;
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let _ = tx.send(geocode::search(&q, &dir));
    });
    m.search_rx = Some(Mutex::new(rx));
}

fn pick_spot(m: &mut Menu, hit: usize) {
    let Some(Hit { name, lat, lon }) = m.hits.get(hit).cloned() else { return };
    let view = View::city(lat, lon);
    m.spot = Some(Spot { hit, name: split_name(&name).0, lat, lon, view, tiles: vec![None; view.tiles().len()], failed: false });
    m.centre_box(lat, lon);
    m.problem = None;
    m.grab = None;
    let elig = m.eligible();
    if !m.species.is_some_and(|sp| elig.iter().any(|(s, _)| *s == sp)) {
        m.species = elig.first().map(|(s, _)| *s);
    }
    let dir = m.cache_dir.clone();
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        for (i, (x, y)) in view.tiles().into_iter().enumerate() {
            if tx.send((i, tiles::fetch_tile(&dir, view.zoom, x, y))).is_err() {
                return;
            }
        }
    });
    m.tile_rx = Some(Mutex::new(rx));
}

fn collect_tiles(mut menu: ResMut<Menu>, mut images: ResMut<Assets<Image>>) {
    let m = &mut *menu;
    let (Some(rx), Some(c)) = (&m.tile_rx, &mut m.spot) else { return };
    while let Some((i, res)) = poll(rx) {
        let img = res.ok().and_then(|png| {
            Image::from_buffer(&png, ImageType::Extension("png"), CompressedImageFormats::NONE, true, ImageSampler::linear(), RenderAssetUsages::default()).ok()
        });
        match img {
            Some(img) => c.tiles[i] = Some(images.add(img)),
            None => c.failed = true,
        }
        m.dirty = true;
    }
}

fn collect_search(mut menu: ResMut<Menu>) {
    let Some(res) = menu.search_rx.as_ref().and_then(poll) else { return };
    menu.search_rx = None;
    menu.dirty = true;
    match res {
        Ok(hits) if hits.is_empty() => menu.problem = Some(format!("No match for {}", clip(&menu.searched, 40))),
        Ok(hits) => {
            let q = geocode::normalise(&menu.searched);
            let missed = geocode::house_number(&q).is_some_and(|n| !hits.iter().any(|h| geocode::has_house(n, &h.name)));
            menu.hits = hits;
            pick_spot(&mut menu, 0);
            menu.problem = missed.then(|| "House not found, showing the street".into());
        }
        Err(e) => menu.problem = Some(e),
    }
}

fn start_run(m: &mut Menu) {
    let (Some(spot), Some(species)) = (&m.spot, m.species) else { return };
    let (cache, (lat, lon), size) = (m.cache_dir.clone(), m.box_at, m.size_m);
    let mut args: Vec<String> = vec!["--species".into(), species.name().into()];
    let square = match m.mode {
        Mode::Sandbox => {
            let bbox = area_describer::square_bbox(lat, lon, size);
            let text = format!("{:.6},{:.6},{:.6},{:.6}", bbox.0, bbox.1, bbox.2, bbox.3);
            println!("menu: start sandbox, box {text}");
            args.extend(["--sandbox".into(), "--bbox".into(), text, "--animal".into(), animal_name(species)]);
            place::box_square(bbox)
        }
        Mode::Main => {
            let place = PlaceSpec::LatLon { lat, lon }.to_arg();
            println!("menu: start main game at {place}");
            let spec = GameSpec { place: PlaceSpec::parse(&place).expect("a place parses back"), size_m: size, seed: m.seed, species, residents: None };
            let named = std::fs::create_dir_all(Game::save_dir()).and_then(|()| std::fs::write(Game::save_dir().join(format!("{}.name", spec.slot())), &spot.name));
            if let Err(e) = named {
                eprintln!("urban_life: save name: {e}");
            }
            args.extend(["--place".into(), place, "--size".into(), size.to_string(), "--seed".into(), m.seed.to_string()]);
            Ok(Square::new(lat, lon, size))
        }
    };
    let cached = square.as_ref().is_ok_and(|k| area_describer::store().contains(*k));
    let (tx, rx) = channel();
    m.launch = Some(Launch::new(format!("{}, {}", animal_name(species), spot.name), args, None, Some(rx), cached));
    std::thread::spawn(move || {
        let tx_stage = tx.clone();
        area_describer::listen_stage(move |s| {
            let _ = tx_stage.send(BuildMsg::Stage(s));
        });
        let described = square.and_then(|s| place::describe_if_new(s, &cache, &mut |name, status| {
            let _ = tx.send(BuildMsg::Source(name.into(), status));
        }));
        area_describer::clear_stage_listener();
        let _ = tx.send(described.map_or_else(BuildMsg::Failed, |()| BuildMsg::Done));
    });
    m.goto(Screen::Loading);
}

fn cancel_launch(m: &mut Menu) {
    let Some(mut l) = m.launch.take() else { return };
    if let Some(c) = l.child.as_mut() {
        let _ = c.kill();
    }
    l.tidy();
    m.goto(if l.save.is_some() { Screen::Saves } else { Screen::Start });
}

fn load_save(m: &mut Menu, name: String) {
    let title = m.saves.iter().find(|s| s.name == name).map_or_else(|| name.clone(), |s| s.title.clone());
    m.launch = Some(Launch::new(title, vec!["--load".into(), name.clone()], Some(name), None, true));
    m.goto(Screen::Loading);
}

fn spawn_game(settings: &Settings, l: &mut Launch) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(&l.ready);
    let err = std::fs::File::create(l.stderr_file()).map_err(|e| e.to_string())?;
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
    let Some(l) = m.launch.as_mut().filter(|l| l.error.is_none()) else { return };
    while let Some(msg) = l.build.as_ref().and_then(poll) {
        m.dirty = true;
        match msg {
            BuildMsg::Stage(stage) => {
                l.reach(Step::Describe(stage), 0.0);
            }
            BuildMsg::Source(name, status) => match l.sources.iter_mut().find(|s| s.0 == name) {
                Some(s) => s.1 = status,
                None => l.sources.push((name, status)),
            },
            BuildMsg::Done => l.build = None,
            BuildMsg::Failed(e) => {
                l.fail("The map data for this place could not be prepared.", &e);
                return;
            }
        }
    }
    if l.build.is_some() {
        return;
    }
    if l.child.is_none() {
        l.reach(Step::Run(Phase::Streets), 0.0);
        if let Err(e) = spawn_game(&settings, l) {
            l.fail("The game could not be started.", &e);
        }
        m.dirty = true;
        return;
    }
    if let Some((phase, share)) = crate::boot::read(&l.ready) {
        m.dirty |= l.reach(Step::Run(phase), share);
    }
    if l.preview.is_none() {
        if let Some((w, h, rgba)) = crate::boot::read_preview(&l.ready) {
            l.preview = Some(images.add(image_from_rgba(w, h, rgba)));
            m.dirty = true;
        }
    }
    if l.ready.exists() {
        l.tidy();
        exit.write(AppExit::Success);
    } else if let Some(Ok(Some(status))) = l.child.as_mut().map(Child::try_wait) {
        let log = std::fs::read_to_string(l.stderr_file()).unwrap_or_default();
        let why = match l.step() {
            Step::Run(Phase::World | Phase::Window) => "The game stopped while opening this place.",
            _ if l.save.is_some() => "This save could not be opened.",
            _ => "A map could not be made here. Try moving the box or changing its size.",
        };
        l.fail(why, &format!("{status}\n{log}"));
        m.dirty = true;
    }
}

#[derive(Component)]
struct MenuRoot;
#[derive(Component)]
struct Clock;
#[derive(Component)]
struct Bar;

fn clock(l: &Launch) -> String {
    let secs = l.started.elapsed().as_secs();
    format!("Step {} of {}: {}  {}:{:02}", l.took.len() + 1, l.steps.len(), l.step().label(), secs / 60, secs % 60)
}

fn rebuild(mut commands: Commands, mut menu: ResMut<Menu>, roots: Query<Entity, With<MenuRoot>>, mut clocks: Query<&mut Text, With<Clock>>, mut bars: Query<&mut Node, With<Bar>>) {
    if let Some(l) = &menu.launch {
        for mut t in &mut clocks {
            t.set_if_neq(Text(clock(l)));
        }
        for mut n in &mut bars {
            n.width = Val::Percent(l.done() * 100.0);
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
    commands.spawn((MenuRoot, cover())).with_children(|root| {
        match m.screen {
            Screen::Title => title_screen(root, m),
            Screen::Start => start_screen(root, m),
            Screen::Saves => saves_screen(root, m),
            Screen::Loading => loading_screen(root, m),
        }
        if m.screen == Screen::Title {
            return;
        }
        root.spawn((
            Node { position_type: PositionType::Absolute, bottom: Val::Px(10.0), right: Val::Px(14.0), ..default() },
            Text::new(area_describer::OSM_ATTRIBUTION.replace('\u{a9}', "(c)")),
            text(11.0, INK_DIM),
        ));
    });
}

fn title_screen(root: &mut Kids, m: &Menu) {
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
    root.spawn((Node { margin: UiRect::bottom(Val::Px(16.0)), ..default() }, Text::new("URBAN LIFE"), text(92.0, INK)));
    root.spawn(Node { width: Val::Px(260.0), margin: UiRect::bottom(Val::Px(180.0)), ..column(10.0) }).with_children(|c| {
        let newest = newest(m);
        button(c, "Continue", Action::Load(newest.unwrap_or(0)), newest.is_some(), newest.is_some(), 0.0);
        button(c, "New game", Action::Go(Screen::Start), newest.is_none(), true, 0.0);
        button(c, "Load game", Action::Go(Screen::Saves), false, !m.saves.is_empty(), 0.0);
        button(c, "Settings", Action::Settings, false, true, 0.0);
        button(c, "Quit", Action::Quit, false, true, 0.0);
    });
}

fn map_panel(p: &mut Kids, m: &Menu) {
    p.spawn((
        MapSurface,
        RelativeCursorPosition::default(),
        Node { width: Val::Px(MAP_PX), height: Val::Px(MAP_PX), overflow: Overflow::clip(), justify_content: JustifyContent::Center, align_items: AlignItems::Center, ..default() },
        BackgroundColor(BTN_OFF),
    ))
    .with_children(|map| {
        let Some(c) = &m.spot else {
            map.spawn((Text::new("Search for an address, or pick a place on the right"), text(SMALL_SIZE, INK_DIM)));
            return;
        };
        let tile = MAP_PX / c.view.n as f32;
        let at = |l: f32, t: f32, s: f32| Node { position_type: PositionType::Absolute, left: Val::Px(l), top: Val::Px(t), width: Val::Px(s), height: Val::Px(s), ..default() };
        for (i, t) in c.tiles.iter().enumerate() {
            if let Some(h) = t {
                let n = c.view.n as usize;
                map.spawn((at((i % n) as f32 * tile, (i / n) as f32 * tile, tile + 2.0), ImageNode::new(h.clone())));
            }
        }
        if c.failed {
            map.spawn((Text::new("Map unavailable"), text(SMALL_SIZE, WARN)));
        }
        let border = UiRect::all(Val::Px(3.0));
        let (l, t, s) = box_rect(m).unwrap_or_default();
        map.spawn((BoxMarker, Node { border, ..at(l, t, s) }, BackgroundColor(AMBER.with_alpha(0.16)), BorderColor::all(AMBER)));
        let k = MAP_PX as f64 / c.view.size_px();
        let (x, y) = c.view.px_of(c.lat, c.lon);
        map.spawn((
            Node { border, border_radius: BorderRadius::MAX, ..at((x * k) as f32 - PIN_PX / 2.0, (y * k) as f32 - PIN_PX / 2.0, PIN_PX) },
            BackgroundColor(PIN),
            BorderColor::all(Color::WHITE),
        ));
        map.spawn((
            Node { position_type: PositionType::Absolute, bottom: Val::Px(8.0), padding: UiRect::axes(Val::Px(10.0), Val::Px(4.0)), border_radius: round(), ..default() },
            BackgroundColor(NIGHT.with_alpha(0.85)),
            children![(Text::new("Drag the box, or move it with the arrow keys"), text(13.0, INK))],
        ));
    });
}

fn search_row(p: &mut Kids, m: &Menu) {
    p.spawn(row(8.0)).with_children(|r| {
        let (shown, ink) = if m.search.is_empty() { ("|Address, city or coordinates".to_string(), INK_DIM) } else { (m.search.chars().skip(m.search.chars().count().saturating_sub(FIELD_CHARS)).chain(['|']).collect(), INK) };
        r.spawn((
            Node {
                flex_grow: 1.0,
                padding: UiRect::axes(Val::Px(12.0), Val::Px(10.0)),
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::all(Val::Px(4.0)),
                ..default()
            },
            BackgroundColor(BTN_OFF),
            BorderColor::all(AMBER),
        ))
        .with_child((Text::new(shown), text(15.0, ink)));
        let searching = m.search_rx.is_some();
        button(r, if searching { "..." } else { "Search" }, Action::Search, m.spot.is_none(), !searching, 0.0);
    });
}

fn heading(p: &mut Kids, words: &str) {
    p.spawn((Text::new(words), text(13.0, AMBER)));
}

fn start_screen(root: &mut Kids, m: &Menu) {
    root.spawn(row(24.0)).with_children(|cols| {
        map_panel(cols, m);
        cols.spawn(Node { width: Val::Px(SIDE_PX), height: Val::Px(MAP_PX), justify_content: JustifyContent::SpaceBetween, ..column(0.0) }).with_children(|side| {
            side.spawn(column(5.0)).with_children(|top| {
                heading(top, "1. Choose a place");
                search_row(top, m);
                if let Some(why) = &m.problem {
                    top.spawn((Text::new(why), text(SMALL_SIZE, WARN)));
                }
                for (i, h) in m.hits.iter().enumerate() {
                    let (title, detail) = split_name(&h.name);
                    let picked = m.spot.as_ref().is_some_and(|s| s.hit == i);
                    choice(top, Some(Action::PickHit(i)), picked, Val::Percent(100.0), &clip(&format!("{title}, {detail}"), 44), "");
                }
            });
            side.spawn(column(8.0)).with_children(|bottom| {
                heading(bottom, "2. Choose the map size");
                bottom.spawn(Node { align_items: AlignItems::Center, ..row(8.0) }).with_children(|r| {
                    button(r, "-", Action::Resize(-SIZE_STEP_M), false, m.size_m > area_describer::MIN_SIZE_M, 0.0);
                    r.spawn((Node { width: Val::Px(90.0), justify_content: JustifyContent::Center, ..default() }, children![(Text::new(format!("{:.0} m", m.size_m)), text(TEXT_SIZE, INK))]));
                    button(r, "+", Action::Resize(SIZE_STEP_M), false, m.size_m < area_describer::MAX_SIZE_M, 0.0);
                    r.spawn((Text::new("Bigger takes longer"), text(SMALL_SIZE, INK_DIM)));
                });
                heading(bottom, "3. Choose your animal");
                let half = Val::Px((SIDE_PX - 6.0) / 2.0);
                bottom.spawn(Node { flex_wrap: FlexWrap::Wrap, ..row(6.0) }).with_children(|r| {
                    for (sp, def) in m.eligible() {
                        choice(r, Some(Action::PickSpecies(sp)), m.species == Some(sp), half, &animal_name(sp), &def.name);
                    }
                });
                bottom.spawn(row(6.0)).with_children(|r| {
                    for (mode, title) in [(Mode::Main, "Full game"), (Mode::Sandbox, "Sandbox")] {
                        choice(r, Some(Action::SetMode(mode)), m.mode == mode, half, title, "");
                    }
                });
                let play = m.spot.as_ref().and(m.species);
                let note = match play {
                    Some(_) if area_describer::store().contains(Square::new(m.box_at.0, m.box_at.1, m.size_m)) => "Map data is saved on this computer.",
                    Some(_) => "Map data will be downloaded first.",
                    None => "Choose a place to continue.",
                };
                bottom.spawn((Text::new(note), text(SMALL_SIZE, INK_DIM)));
                bottom.spawn(row(8.0)).with_children(|r| {
                    button(r, "Back", Action::Go(Screen::Title), false, true, 0.0);
                    button(r, &play.map_or_else(|| "Play".into(), |sp| format!("Play as {}", animal_name(sp))), Action::Start, true, play.is_some(), 1.0);
                });
            });
        });
    });
}

fn saves_screen(root: &mut Kids, m: &Menu) {
    root.spawn(Node { width: Val::Px(SIDE_PX + 120.0), ..column(8.0) }).with_children(|col| {
        col.spawn((Text::new("Load game"), text(30.0, INK)));
        if m.saves.is_empty() {
            col.spawn((Text::new("No saved games"), text(TEXT_SIZE, INK_DIM)));
        }
        for (i, s) in m.saves.iter().enumerate().skip(m.page * PAGE_SAVES).take(PAGE_SAVES) {
            col.spawn(row(8.0)).with_children(|r| {
                r.spawn(Node { flex_grow: 1.0, ..default() }).with_children(|c| match &s.detail {
                    Ok(d) => choice(c, Some(Action::Load(i)), false, Val::Percent(100.0), &s.title, d),
                    Err(e) => choice(c, None::<Action>, false, Val::Percent(100.0), &s.title, &clip(&format!("Unreadable: {e}"), 54)),
                });
                button(r, if m.sure == Some(i) { "Sure?" } else { "Delete" }, Action::Forget(i), false, true, 0.0);
            });
        }
        col.spawn(row(8.0)).with_children(|r| {
            button(r, "Back", Action::Go(Screen::Title), false, true, 1.0);
            if m.saves.len() > PAGE_SAVES {
                button(r, "<", Action::Page(m.page.saturating_sub(1)), false, m.page > 0, 0.0);
                button(r, ">", Action::Page(m.page + 1), false, (m.page + 1) * PAGE_SAVES < m.saves.len(), 0.0);
            }
        });
    });
}

fn status_row(p: &mut Kids, name: &str, label: &str, ink: Color) {
    p.spawn(Node { justify_content: JustifyContent::SpaceBetween, ..row(8.0) }).with_children(|line| {
        line.spawn((Text::new(name), text(SMALL_SIZE, ink)));
        line.spawn((Text::new(label), text(SMALL_SIZE, ink)));
    });
}

fn loading_screen(root: &mut Kids, m: &Menu) {
    let Some(l) = &m.launch else { return };
    let faint = INK_DIM.with_alpha(0.5);
    root.spawn((Text::new(&l.title), text(30.0, INK)));
    match &l.error {
        Some((why, log)) => {
            root.spawn((Text::new(*why), text(TEXT_SIZE, WARN)));
            root.spawn((Text::new(format!("Details saved in {}", log.display())), text(SMALL_SIZE, INK_DIM)));
        }
        None => {
            root.spawn((Text::new(clock(l)), text(TEXT_SIZE, AMBER), Clock));
            root.spawn((Node { width: Val::Px(BAR_PX), height: Val::Px(10.0), border_radius: BorderRadius::MAX, overflow: Overflow::clip(), ..default() }, BackgroundColor(BTN)))
                .with_child((Bar, Node { width: Val::Percent(l.done() * 100.0), height: Val::Percent(100.0), ..default() }, BackgroundColor(AMBER)));
        }
    }
    root.spawn(row(28.0)).with_children(|r| {
        r.spawn(Node { width: Val::Px(STEP_PX), ..column(6.0) }).with_children(|c| {
            for (i, step) in l.steps.iter().enumerate() {
                let (label, ink) = match l.took.get(i) {
                    Some(s) => (format!("Done, {s:.0} s"), INK),
                    None if i > l.took.len() => ("Waiting".into(), faint),
                    None if l.error.is_some() => ("Failed".into(), WARN),
                    None => ("Working".into(), AMBER),
                };
                status_row(c, step.label(), &label, ink);
            }
        });
        if let Some(h) = &l.preview {
            r.spawn((Node { width: Val::Px(PREVIEW_PX), height: Val::Px(PREVIEW_PX), ..default() }, ImageNode::new(h.clone())));
            return;
        }
        for part in l.sources.chunks(SOURCE_ROWS) {
            r.spawn(Node { width: Val::Px(SOURCE_PX), ..column(4.0) }).with_children(|c| {
                for (name, status) in part {
                    let (label, ink) = match status {
                        Status::Waiting => ("Waiting", faint),
                        Status::Loading => ("Loading", AMBER),
                        Status::Loaded => ("Loaded", INK),
                        Status::Cached => ("Cached", INK),
                        Status::Unavailable => ("Unavailable", WARN),
                        Status::Skipped => ("Not needed", faint),
                    };
                    status_row(c, &clip(&name.split(" (").next().unwrap_or(name).replace('_', " "), 28), label, ink);
                }
            });
        }
    });
    root.spawn(row(8.0)).with_children(|r| {
        if l.error.is_some() {
            button(r, "Try again", Action::Retry, true, true, 0.0);
        }
        button(r, if l.error.is_some() { "Back" } else { "Cancel" }, Action::Cancel, false, true, 0.0);
    });
}
