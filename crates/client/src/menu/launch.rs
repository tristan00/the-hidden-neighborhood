use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use area::store::Key as Square;
use area_describer::gather::Status;
use area_describer::{Event, Stage};
use bevy::asset::RenderAssetUsages;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use mechanics::game::{Game, GameSpec};
use place::PlaceSpec;
use sim::map::MapData;
use sim::progress::Phase;
use sim::species::Species;

use crate::sandbox::{BuiltWorld, PendingWorld};
use crate::screen::AppPhase;
use crate::Settings;

use super::state::{animal_name, poll, species_name, Menu, Mode, Rx, Screen};

const PREVIEW_PX: usize = 400;

pub(super) enum BuildMsg {
    Stage(Stage),
    Source(String, Status),
    Phase(Phase, f32),
    Preview(u32, u32, Vec<u8>),
    Ready(Box<BuiltWorld>),
    Failed(String),
}

#[derive(Clone)]
pub(super) enum Target {
    Main { place: PlaceSpec, size: f64, seed: u64, species: Species },
    Sandbox { bbox: (f64, f64, f64, f64), species: Species, animal: String },
    Scenario(String),
    Save(String),
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Step { Describe(Stage), Run(Phase) }

impl Step {
    pub fn label(self) -> &'static str {
        match self {
            Step::Describe(Stage::FetchData) => "Map data",
            Step::Describe(Stage::StreetsAndLots) => "Streets and lots",
            Step::Describe(Stage::Buildings) => "Buildings and roofs",
            Step::Describe(Stage::YardsAndGround) => "Yards and surfaces",
            Step::Describe(Stage::Businesses) => "Businesses and brands",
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
            Step::Describe(Stage::FetchData) | Step::Run(Phase::Doors | Phase::World) => 8.0,
            Step::Describe(Stage::StreetsAndLots | Stage::YardsAndGround) | Step::Run(Phase::Streets | Phase::People | Phase::Replay | Phase::Window) => 4.0,
            Step::Describe(Stage::Buildings) => 3.0,
            Step::Describe(Stage::Businesses) | Step::Run(Phase::Yards | Phase::Rooms) => 2.0,
        }
    }
}

pub(super) struct Launch {
    pub title: String,
    pub target: Option<Target>,
    pub steps: Vec<Step>,
    pub took: Vec<f32>,
    pub share: f32,
    pub sources: Vec<(String, Status)>,
    pub rx: Option<Rx<BuildMsg>>,
    pub cancelled: Arc<AtomicBool>,
    pub preview: Option<Handle<Image>>,
    pub error: Option<(&'static str, PathBuf)>,
    pub started: Instant,
}

impl Launch {
    pub fn new(title: String, target: Option<Target>, rx: Option<Receiver<BuildMsg>>, cancelled: Arc<AtomicBool>) -> Launch {
        let save = matches!(target, Some(Target::Save(_)));
        let skip_describe = matches!(target, Some(Target::Save(_) | Target::Scenario(_)));
        let steps = (!skip_describe).then_some(Stage::ALL).into_iter().flatten().map(Step::Describe).chain(Phase::ALL.into_iter().filter(|p| save || *p != Phase::Replay).map(Step::Run)).collect();
        Launch { title, target, steps, took: Vec::new(), share: 0.0, sources: Vec::new(), rx: rx.map(Mutex::new), cancelled, preview: None, error: None, started: Instant::now() }
    }

    pub fn is_save(&self) -> bool { matches!(self.target, Some(Target::Save(_))) }
    pub fn is_scenario(&self) -> bool { matches!(self.target, Some(Target::Scenario(_))) }
    pub fn step(&self) -> Step { self.steps[self.took.len().min(self.steps.len() - 1)] }

    pub fn reach(&mut self, step: Step, share: f32) -> bool {
        let Some(at) = self.steps.iter().position(|s| *s == step) else { return false };
        let moved = at > self.took.len();
        while self.took.len() < at { self.took.push(self.started.elapsed().as_secs_f32() - self.took.iter().sum::<f32>()); }
        self.share = share;
        moved
    }

    pub fn done(&self) -> f32 {
        let share = match self.step() {
            Step::Describe(Stage::FetchData) => self.sources.iter().filter(|s| !matches!(s.1, Status::Waiting | Status::Loading)).count() as f32 / self.sources.len().max(1) as f32,
            _ => self.share,
        };
        let passed: f32 = self.steps[..self.took.len()].iter().map(|s| s.weight()).sum();
        (passed + share * self.step().weight()) / self.steps.iter().map(|s| s.weight()).sum::<f32>()
    }

    pub fn fail(&mut self, why: &'static str, detail: &str) {
        let ms = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis());
        let dir = area::data_dir().join("logs");
        let log = dir.join(format!("urban-life-{}-{ms}.txt", std::process::id()));
        if let Err(e) = std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(&log, format!("{}\n{why}\nwhile: {}\n\n{detail}\n", self.title, self.step().label()))) {
            eprintln!("urban_life: launch log: {e}");
        }
        (self.error, self.rx) = (Some((why, log)), None);
    }
}

fn preview_rgba(map: &MapData) -> (u32, u32, Vec<u8>) {
    let (w, h, px) = mapgen::png::render_rgba(map);
    let f = (w / PREVIEW_PX).max(1);
    let (tw, th) = (w / f, h / f);
    let mut out = Vec::with_capacity(tw * th * 4);
    for (ty, tx) in (0..th).flat_map(|y| (0..tw).map(move |x| (y, x))) {
        let mut sum = [0u32; 3];
        for (dy, dx) in (0..f).flat_map(|y| (0..f).map(move |x| (y, x))) {
            let i = ((ty * f + dy) * w + tx * f + dx) * 4;
            for c in 0..3 { sum[c] += px[i + c] as u32; }
        }
        out.extend(sum.map(|v| (v / (f * f) as u32) as u8));
        out.push(255);
    }
    (tw as u32, th as u32, out)
}

static BUILD_LOCK: Mutex<()> = Mutex::new(());

fn launch_settings(base: &Settings) -> Settings {
    Settings {
        quit_after: base.quit_after,
        headless: base.headless,
        screenshot: base.screenshot.clone(),
        screenshot_at: base.screenshot_at,
        hour: base.hour,
        day_of_year: base.day_of_year,
        snow: base.snow,
        clouds: base.clouds,
        capture_size: base.capture_size,
        no_vsync: base.no_vsync,
        shots: base.shots.clone(),
        presses: base.presses.clone(),
        trace: base.trace.clone(),
        fps: base.fps,
        ..Settings::default_for_launch(base.quit_after)
    }
}

fn launch_target(m: &mut Menu, title: String, target: Target, base: &Settings, pipe: &Arc<place::Pipeline>) {
    let (tx, rx) = channel();
    let cancelled = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&cancelled);
    let mut settings = launch_settings(base);
    let run_target = target.clone();
    let pipe_bg = Arc::clone(pipe);
    let use_cache = m.use_cache;
    std::thread::spawn(move || {
        let described = match &run_target {
            Target::Main { place, size, .. } => place.coords().and_then(|(lat, lon)| pipe_bg.describe_with_cache(Square::new(lat, lon, *size), use_cache, &mut |ev| {
                let _ = tx.send(match ev { Event::Stage(s) => BuildMsg::Stage(s), Event::Source(n, st) => BuildMsg::Source(n.into(), st) });
            })),
            Target::Sandbox { bbox, .. } => place::box_square(*bbox).and_then(|sq| pipe_bg.describe_with_cache(sq, use_cache, &mut |ev| {
                let _ = tx.send(match ev { Event::Stage(s) => BuildMsg::Stage(s), Event::Source(n, st) => BuildMsg::Source(n.into(), st) });
            })),
            Target::Save(_) | Target::Scenario(_) => Ok(()),
        };
        if let Err(e) = described { let _ = tx.send(BuildMsg::Failed(e)); return; }
        if flag.load(Ordering::Relaxed) { return; }
        let _build = BUILD_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        if flag.load(Ordering::Relaxed) { return; }
        let (tx_p, tx_prev) = (tx.clone(), tx.clone());
        let built = sim::progress::with_listener(move |p, sh| { let _ = tx_p.send(BuildMsg::Phase(p, sh)); }, || {
            let mut prev = |map: &MapData| { let (w, h, rgba) = preview_rgba(map); let _ = tx_prev.send(BuildMsg::Preview(w, h, rgba)); };
            match run_target {
                Target::Main { place, size, seed, species } => { (settings.place, settings.size, settings.size_given, settings.seed, settings.species) = (Some(place), size as f32, true, seed, species); crate::play::build_world(&pipe_bg, settings, &mut prev) }
                Target::Scenario(id) => { settings.scenario = Some(id); crate::play::build_world(&pipe_bg, settings, &mut prev) }
                Target::Save(name) => { settings.load = Some(name); crate::play::build_world(&pipe_bg, settings, &mut prev) }
                Target::Sandbox { bbox, species, animal } => { (settings.bbox, settings.species, settings.animal) = (Some(bbox), species, Some(animal)); crate::sandbox::build_world(&pipe_bg, settings, &mut prev) }
            }
        });
        if !flag.load(Ordering::Relaxed) {
            let _ = tx.send(built.map_or_else(BuildMsg::Failed, |w| BuildMsg::Ready(Box::new(w))));
        }
    });
    m.launch = Some(Launch::new(title, Some(target), Some(rx), cancelled));
    m.goto(Screen::Loading, pipe);
}

pub(super) fn start_run(m: &mut Menu, settings: &Settings, pipe: &Arc<place::Pipeline>) {
    let (Some(spot), Some(species)) = (&m.spot, m.species) else { return };
    let ((lat, lon), size) = (m.box_at, m.size_m);
    let title = format!("{}, {}", species_name(species), spot.name);
    let target = match m.mode {
        Mode::Sandbox => {
            let bbox = area_describer::square_bbox(lat, lon, size);
            println!("menu: start sandbox, box {:.6},{:.6},{:.6},{:.6}", bbox.0, bbox.1, bbox.2, bbox.3);
            Target::Sandbox { bbox, species, animal: animal_name(species) }
        }
        Mode::Main => {
            let place = PlaceSpec::LatLon { lat, lon };
            println!("menu: start main game at {}", place.to_arg());
            let spec = GameSpec { place: place.clone(), size_m: size, seed: m.seed, species, residents: None };
            if let Err(e) = std::fs::create_dir_all(Game::save_dir()).and_then(|()| std::fs::write(Game::save_dir().join(format!("{}.name", spec.slot())), &spot.name)) {
                eprintln!("urban_life: save name: {e}");
            }
            Target::Main { place, size, seed: m.seed, species }
        }
    };
    launch_target(m, title, target, settings, pipe);
}

pub(super) fn start_scenario(m: &mut Menu, id: String, title: String, settings: &Settings, pipe: &Arc<place::Pipeline>) {
    launch_target(m, title, Target::Scenario(id), settings, pipe);
}

pub(super) fn load_save(m: &mut Menu, name: String, settings: &Settings, pipe: &Arc<place::Pipeline>) {
    let title = m.saves.as_slice().iter().find(|s| s.name == name).map_or_else(|| name.clone(), |s| s.title.clone());
    launch_target(m, title, Target::Save(name), settings, pipe);
}

pub(super) fn cancel_launch(m: &mut Menu, pipe: &Arc<place::Pipeline>) {
    let Some(l) = m.launch.take() else { return };
    l.cancelled.store(true, Ordering::Relaxed);
    m.goto(if l.is_save() { Screen::Saves } else if l.is_scenario() { Screen::Scenarios } else { Screen::Start }, pipe);
}

pub(super) fn retry_launch(m: &mut Menu, settings: &Settings, pipe: &Arc<place::Pipeline>) {
    match m.launch.take().and_then(|l| l.target.map(|t| (l.title, t))) {
        Some((title, target)) => launch_target(m, title, target, settings, pipe),
        None => start_run(m, settings, pipe),
    }
}

pub(super) fn drive_launch(mut menu: ResMut<Menu>, mut images: ResMut<Assets<Image>>, mut pending: ResMut<PendingWorld>, mut next_phase: ResMut<NextState<AppPhase>>) {
    let m = &mut *menu;
    let Some(l) = m.launch.as_mut().filter(|l| l.error.is_none()) else { return };
    let mut ready = None;
    while let Some(msg) = l.rx.as_ref().and_then(poll) {
        match msg {
            BuildMsg::Stage(stage) => m.dirty_ui |= l.reach(Step::Describe(stage), 0.0),
            BuildMsg::Source(name, status) => {
                match l.sources.iter_mut().find(|s| s.0 == name) { Some(s) => s.1 = status, None => l.sources.push((name, status)) }
                m.dirty_ui = true;
            }
            BuildMsg::Phase(phase, share) => m.dirty_ui |= l.reach(Step::Run(phase), share),
            BuildMsg::Preview(width, height, rgba) => {
                l.preview = Some(images.add(Image::new(Extent3d { width, height, depth_or_array_layers: 1 }, TextureDimension::D2, rgba, TextureFormat::Rgba8UnormSrgb, RenderAssetUsages::RENDER_WORLD)));
                m.dirty_ui = true;
            }
            BuildMsg::Ready(world) => { ready = Some(*world); break; }
            BuildMsg::Failed(e) => {
                let why = match l.step() {
                    Step::Describe(_) => "The map data for this place could not be prepared.",
                    Step::Run(Phase::World | Phase::Window) => "The game stopped while opening this place.",
                    _ if l.is_save() => "This save could not be opened.",
                    _ => "A map could not be made here. Try moving the box or changing its size.",
                };
                l.fail(why, &e);
                m.dirty_ui = true;
                return;
            }
        }
    }
    if let Some(world) = ready {
        pending.0 = Some(world);
        m.launch = None;
        next_phase.set(AppPhase::World);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launch_settings_preserves_cli_flags_and_clears_menu() {
        let mut base = Settings::default_for_launch(Some(12.0));
        base.menu = true;
        base.menu_script = Some("screen start".into());
        base.screenshot = Some(PathBuf::from("shot.png"));
        base.screenshot_at = 7.5;
        base.fps = Some(30.0);
        base.no_vsync = true;
        base.capture_size = Some((1280, 720));
        base.hour = Some(19.0);
        base.day_of_year = 200;
        base.snow = Some(0.5);
        base.clouds = Some(0.8);
        base.trace = Some(PathBuf::from("trace.txt"));
        base.headless = true;
        base.shots.push((PathBuf::from("a.png"), 2.0));
        base.place = Some(PlaceSpec::Preset("old".into()));
        let out = launch_settings(&base);
        assert!(!out.menu && out.menu_script.is_none() && out.place.is_none());
        assert_eq!(out.quit_after, Some(12.0));
        assert_eq!(out.screenshot, Some(PathBuf::from("shot.png")));
        assert_eq!(out.screenshot_at, 7.5);
        assert_eq!(out.fps, Some(30.0));
        assert!(out.no_vsync && out.headless);
        assert_eq!(out.capture_size, Some((1280, 720)));
        assert_eq!(out.hour, Some(19.0));
        assert_eq!(out.day_of_year, 200);
        assert_eq!(out.snow, Some(0.5));
        assert_eq!(out.clouds, Some(0.8));
        assert_eq!(out.trace, Some(PathBuf::from("trace.txt")));
        assert_eq!(out.shots.len(), 1);
    }
}
