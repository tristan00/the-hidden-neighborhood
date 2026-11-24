//! `urban_life`: the Bevy client. Drives the deterministic sim at a fixed 20 Hz, renders its
//! state, sends player `Command`s and records the action log (written on quit).
//! See ARCHITECTURE.md ("Client plugin pattern").
//!
//! Usage: urban_life [--seed N] [--species NAME] [--map NAME] [--log PATH]
//!                   [--place preset:NAME|latlon:LAT,LON] [--cache-dir DIR] [--replay LOG] [--menu]
//!                   [--sandbox [--animal NAME] [--script course|walk|run|sneak|jump|climb|balance|probe [--spot X,Y[@DEG[/DEG...]]]...] [--reach] [--free-cam] [--cam-pitch DEG] [--cam-eye M] [--cam-yaw DEG] [--style ID] [--view gap|hole|pipe|roofgap|garden|street] [--debug] [--size METRES] [--bbox S,W,N,E] [--at X,Y] [--heading DEG]]
//!                   [--menu-script STEPS]
//!                   [--demo] [--quit-after SECS] [--hour H] [--gallery] [--overhead] (with --sandbox: top-down camera and route markers)
//!                   [--screenshot DIR|FILE.png] [--headless --ticks N]

mod animal;
mod audio;
mod blueprint;
mod camera;
mod demo;
mod devlevel;
mod drive;
mod engine;
mod explore;
mod feel;
mod gallery;
mod geom;
mod headless;
mod indoor;
mod input;
mod knowledge;
mod lighting;
mod menu;
mod models;
mod paint;
mod probe;
mod reach_view;
mod roof_dress;
mod route_markers;
mod sandbox;
mod scene;
mod session;
mod shots;
mod synth;
mod views;
mod ui;
mod world_mesh;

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
    /// `--screenshot DIR` renders day, dusk, night and the whole cast of creatures to PNGs in DIR
    /// and quits; `--screenshot FILE.png` saves one picture after `screenshot_at` seconds.
    pub screenshot: Option<PathBuf>,
    pub screenshot_at: f32,
    /// Starting camera distance in metres (default: scaled to the animal).
    pub cam_distance: Option<f32>,
    /// Pin the time of day (game hours) instead of following the sim clock.
    pub hour: Option<f32>,
    /// Show the creature gallery stage instead of the street.
    pub gallery: bool,
    /// Open the overhead blueprint view (at start, or just before the `--screenshot` picture).
    pub overhead: bool,
    /// A place chosen in the menu (or `--place`): the map is built from it with `seed` as fill seed.
    pub place: Option<mapgen::place::PlaceSpec>,
    /// Where cached Overpass / Nominatim answers live.
    pub cache_dir: PathBuf,
    /// Replay this saved action log instead of playing.
    pub replay: Option<PathBuf>,
    /// Touched once the first frame is up (the menu waits for it before closing).
    pub ready_file: Option<PathBuf>,
    /// Show the title screen and new-run flow (the default when started with no arguments).
    pub menu: bool,
    /// `--sandbox`: only the player's animal on the map, client-side movement (see `sandbox.rs`).
    pub sandbox: bool,
    /// Sandbox: the camera to start with (`--cam third|first|free`; `--free-cam` = `--cam free`). C cycles, F toggles free.
    pub cam: sandbox::CamMode,
    /// Sandbox: switch the camera at a time (`--cam-at SECS:MODE`, repeatable). In a scripted run the time is the
    /// script's clock, like `--shot`.
    pub cam_at: Vec<(f32, sandbox::CamMode)>,
    /// Sandbox: the waypoints `--script route` walks (`--route "X,Y X,Yr ..."`, map metres; `r` runs that leg).
    pub route: Vec<drive::RoutePoint>,
    /// Sandbox: how long `--script explore` explores, seconds of script time (`--explore-secs`, default 300).
    pub explore_secs: f32,
    /// Sandbox: start with the debug overlay on (`--debug`).
    pub debug: bool,
    /// Sandbox: side of the square map in metres (`--size`; default `sandbox::DEFAULT_MAP_SIZE_M`).
    pub size: f32,
    /// Sandbox: start here instead of the map's spawn point, map metres (`--at X,Y`).
    pub at: Option<(f32, f32)>,
    /// Sandbox: the animal's starting heading in degrees, 0 = north, 90 = east (`--heading`).
    pub heading: f32,
    /// Sandbox: camera pitch above the horizon in degrees (`--cam-pitch`; default about 12.6).
    pub cam_pitch: Option<f32>,
    /// Sandbox: height of the point the camera looks at above the animal's feet, metres (`--cam-eye`).
    pub cam_eye: Option<f32>,
    /// Sandbox: turn the camera around the animal from behind it, degrees; 90 looks at its left side, 180 at its face (`--cam-yaw`).
    pub cam_yaw: Option<f32>,
    /// Sandbox: do not wait for vertical sync, so frame times show what a style costs instead of the 144 Hz step (`--no-vsync`).
    pub no_vsync: bool,
    /// Sandbox: start in this style (`--style ID`; V cycles).
    pub style: Option<String>,
    /// Sandbox: stand at the nearest route feature or place of this kind (`--view gap|hole|pipe|roofgap|garden|street`).
    pub view: Option<String>,
    /// Sandbox: add this many crowd models around the start (`--stress N`) and slowly orbit the camera.
    pub stress: usize,
    /// Sandbox: extra screenshots (`--shot FILE.png@SECS`, repeatable).
    pub shots: Vec<(PathBuf, f32)>,
    /// Sandbox: key presses injected at a time (`--press SECS:KEY`, repeatable; KEY is V, F, C, F3, TAB, G, L, O, SPACE).
    pub presses: Vec<(f32, KeyCode)>,
    /// Sandbox: the roster individual to play (`--animal NAME`; default: the first of `--species`).
    pub animal: Option<String>,
    /// Sandbox: run a scripted route instead of the keyboard (`--script course`: the sandbox course).
    pub script: Option<String>,
    /// Sandbox: the places `--script probe` visits (`--spot X,Y[@DEG[/DEG...]]`, repeatable; see `probe.rs`).
    pub spots: Vec<probe::Spot>,
    /// Sandbox: start with the reachable-surface view on (`--reach`; G toggles).
    pub reach: bool,
    /// Sandbox: a picture once the animal has rested on a place for half a second (`--shot-on PLACE:FILE.png`;
    /// PLACE is ground, fence, roof or tree, with `@N` for the Nth time it gets there, e.g. `roof@2`).
    pub shots_on: Vec<(String, PathBuf)>,
    /// Sandbox: build the map for this box (south, west, north, east, degrees) instead of a bundled map
    /// (`--bbox S,W,N,E`; the menu passes the box the player placed on the city map).
    pub bbox: Option<(f64, f64, f64, f64)>,
    /// `--menu-script "step;step"`: drive the menu without a person (see `menu::script`), for checks.
    pub menu_script: Option<String>,
    /// `--dev-level NAME`: a dev level (see `devlevel.rs`), built for `--place latlon:LAT,LON`.
    pub dev_level: Option<String>,
    /// Dev level: local date and time at the start (`--when "2026-05-16 14:00"`), how many people (`--residents`).
    pub when: Option<String>,
    pub residents: usize,
    /// Whether `--size` was given (dev levels default to 300 m).
    pub size_given: bool,
}

impl Settings {
    /// Plain defaults for tests.
    #[cfg(test)]
    pub fn test_defaults() -> Settings {
        parse_args(["--headless".to_string()].into_iter()).unwrap()
    }
}

fn parse_args(it: impl Iterator<Item = String>) -> Result<Settings, String> {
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
        cam_distance: None,
        hour: None,
        gallery: false,
        overhead: false,
        place: None,
        cache_dir: mapgen::cache_dir(),
        replay: None,
        ready_file: None,
        menu: false,
        sandbox: false,
        cam: sandbox::CamMode::Third,
        cam_at: Vec::new(),
        route: Vec::new(),
        explore_secs: 300.0,
        debug: false,
        size: sandbox::DEFAULT_MAP_SIZE_M,
        at: None,
        heading: 0.0,
        cam_pitch: None,
        cam_eye: None,
        cam_yaw: None,
        no_vsync: false,
        style: None,
        view: None,
        stress: 0,
        shots: Vec::new(),
        presses: Vec::new(),
        animal: None,
        script: None,
        spots: Vec::new(),
        reach: false,
        shots_on: Vec::new(),
        bbox: None,
        menu_script: None,
        dev_level: None,
        when: None,
        residents: 5,
        size_given: false,
    };
    let mut it = it.peekable();
    s.menu = it.peek().is_none();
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
                s.cam_distance = Some(val("--cam-distance")?.parse().map_err(|_| "bad --cam-distance")?)
            }
            "--hour" => {
                let h: f32 = val("--hour")?.parse().map_err(|_| "bad --hour")?;
                if !(0.0..24.0).contains(&h) {
                    return Err("--hour must be in 0..24".into());
                }
                s.hour = Some(h);
            }
            "--place" => s.place = Some(mapgen::place::PlaceSpec::parse(&val("--place")?)?),
            "--cache-dir" => s.cache_dir = PathBuf::from(val("--cache-dir")?),
            "--replay" => s.replay = Some(PathBuf::from(val("--replay")?)),
            "--ready-file" => s.ready_file = Some(PathBuf::from(val("--ready-file")?)),
            "--menu" => s.menu = true,
            "--sandbox" => s.sandbox = true,
            "--free-cam" => s.cam = sandbox::CamMode::Free,
            "--cam" => {
                let v = val("--cam")?;
                s.cam = sandbox::CamMode::parse(&v).ok_or_else(|| format!("--cam: '{v}' is not one of third, first, free"))?;
            }
            "--cam-at" => {
                let v = val("--cam-at")?;
                let (t, m) = v.split_once(':').ok_or("--cam-at needs SECS:MODE")?;
                let mode = sandbox::CamMode::parse(m).ok_or_else(|| format!("--cam-at: '{m}' is not one of third, first, free"))?;
                s.cam_at.push((t.parse().map_err(|_| "bad --cam-at time")?, mode));
            }
            "--route" => s.route = drive::RoutePoint::parse_list(&val("--route")?)?,
            "--explore-secs" => {
                s.explore_secs = val("--explore-secs")?.parse().map_err(|_| "bad --explore-secs")?;
                if !(s.explore_secs > 0.0) {
                    return Err("--explore-secs must be above 0".into());
                }
            }
            "--debug" => s.debug = true,
            "--at" => {
                let v = val("--at")?;
                let (x, y) = v.split_once(',').ok_or("--at needs X,Y")?;
                s.at = Some((x.trim().parse().map_err(|_| "bad --at")?, y.trim().parse().map_err(|_| "bad --at")?));
            }
            "--cam-pitch" => s.cam_pitch = Some(val("--cam-pitch")?.parse().map_err(|_| "bad --cam-pitch")?),
            "--cam-yaw" => s.cam_yaw = Some(val("--cam-yaw")?.parse().map_err(|_| "bad --cam-yaw")?),
            "--cam-eye" => s.cam_eye = Some(val("--cam-eye")?.parse().map_err(|_| "bad --cam-eye")?),
            "--no-vsync" => s.no_vsync = true,
            "--style" => s.style = Some(val("--style")?),
            "--view" => {
                let v = val("--view")?;
                if !views::NAMES.contains(&v.as_str()) {
                    return Err(format!("--view: '{v}' is not one of {}", views::NAMES.join(", ")));
                }
                s.view = Some(v);
            }
            "--stress" => s.stress = val("--stress")?.parse().map_err(|_| "bad --stress")?,
            "--shot" => {
                let v = val("--shot")?;
                let (f, t) = v.rsplit_once('@').ok_or("--shot needs FILE.png@SECS")?;
                s.shots.push((PathBuf::from(f), t.parse().map_err(|_| "bad --shot time")?));
            }
            "--press" => {
                let v = val("--press")?;
                let (t, k) = v.split_once(':').ok_or("--press needs SECS:KEY")?;
                let key = match k {
                    "V" => KeyCode::KeyV,
                    "F" => KeyCode::KeyF,
                    "F3" => KeyCode::F3,
                    "TAB" => KeyCode::Tab,
                    "G" => KeyCode::KeyG,
                    "L" => KeyCode::KeyL,
                    "O" => KeyCode::KeyO,
                    "SPACE" => KeyCode::Space,
                    "C" => KeyCode::KeyC,
                    _ => return Err(format!("--press: key '{k}' is not one of V, F, C, F3, TAB, G, L, O, SPACE")),
                };
                s.presses.push((t.parse().map_err(|_| "bad --press time")?, key));
            }
            "--animal" => s.animal = Some(val("--animal")?),
            "--dev-level" => {
                s.dev_level = Some(val("--dev-level")?);
                s.sandbox = true;
            }
            "--when" => s.when = Some(val("--when")?),
            "--residents" => s.residents = val("--residents")?.parse().map_err(|_| "bad --residents")?,
            "--script" if s.dev_level.is_some() => {
                let v = val("--script")?;
                if !devlevel::script::NAMES.contains(&v.as_str()) {
                    return Err(format!("--script: '{v}' is not a dev level script ({})", devlevel::script::NAMES.join(", ")));
                }
                s.script = Some(v);
            }
            "--script" => {
                let v = val("--script")?;
                if !["course", "walk", "run", "sneak", "jump", "climb", "balance", "probe", "route", "explore"].contains(&v.as_str()) {
                    return Err(format!("--script: '{v}' is not a script (course, walk, run, sneak, jump, climb, balance, probe, route, explore)"));
                }
                s.script = Some(v);
            }
            "--spot" => s.spots.push(probe::Spot::parse(&val("--spot")?)?),
            "--reach" => s.reach = true,
            "--shot-on" => {
                let v = val("--shot-on")?;
                let (place, file) = v.split_once(':').ok_or("--shot-on needs PLACE:FILE.png")?;
                let (kind, nth) = place.split_once('@').unwrap_or((place, "1"));
                if !["ground", "fence", "roof", "tree"].contains(&kind) || !nth.parse::<u32>().map_or(false, |n| n >= 1) {
                    return Err(format!("--shot-on: place '{place}' is not one of ground, fence, roof, tree (optionally @N: the Nth time there)"));
                }
                s.shots_on.push((place.to_string(), PathBuf::from(file)));
            }
            "--bbox" => {
                let v = val("--bbox")?;
                let p: Vec<f64> = v.split(',').map(|x| x.trim().parse().map_err(|_| "bad --bbox")).collect::<Result<_, _>>()?;
                let [south, west, north, east] = p[..] else { return Err("--bbox needs S,W,N,E".into()) };
                if !(south < north && west < east && (-85.0..=85.0).contains(&south) && (-85.0..=85.0).contains(&north)) {
                    return Err("--bbox must be south,west,north,east in degrees".into());
                }
                s.bbox = Some((south, west, north, east));
            }
            "--menu-script" => {
                s.menu_script = Some(val("--menu-script")?);
                s.menu = true;
            }
            "--heading" => s.heading = val("--heading")?.parse().map_err(|_| "bad --heading")?,
            "--size" => {
                s.size_given = true;
                s.size = val("--size")?.parse().map_err(|_| "bad --size")?;
                if !(mapgen::MIN_SIZE_M as f32..=mapgen::MAX_SIZE_M as f32).contains(&s.size) {
                    return Err(format!("--size must be {}..{} metres", mapgen::MIN_SIZE_M, mapgen::MAX_SIZE_M));
                }
            }
            "--gallery" => s.gallery = true,
            "--overhead" => s.overhead = true,
            "--demo" => s.demo = true,
            "--headless" => s.headless = true,
            other => return Err(format!("unknown argument '{other}'")),
        }
    }
    if (s.cam != sandbox::CamMode::Third || !s.cam_at.is_empty() || !s.route.is_empty() || s.debug || s.size != sandbox::DEFAULT_MAP_SIZE_M || s.at.is_some() || s.heading != 0.0 || s.bbox.is_some()
        || s.style.is_some() || s.view.is_some() || s.cam_pitch.is_some() || s.cam_eye.is_some() || s.cam_yaw.is_some() || s.no_vsync || s.stress > 0 || !s.shots.is_empty() || !s.presses.is_empty()
        || s.animal.is_some() || s.script.is_some() || !s.spots.is_empty() || s.reach || !s.shots_on.is_empty())
        && !s.sandbox
    {
        return Err("--free-cam, --cam, --cam-at, --route, --debug, --size, --at, --heading, --bbox, --cam-pitch, --cam-eye, --cam-yaw, --no-vsync, --style, --view, --stress, --shot, --press, --animal, --script, --spot, --reach and --shot-on only apply with --sandbox".into());
    }
    if s.sandbox && s.dev_level.is_none() && (s.headless || s.gallery || s.replay.is_some() || s.place.is_some() || s.demo) {
        return Err("--sandbox cannot be combined with --headless, --gallery, --replay, --place or --demo".into());
    }
    match (s.script.as_deref() == Some("probe"), s.spots.is_empty()) {
        (true, true) => return Err("--script probe needs at least one --spot X,Y[@DEG]".into()),
        (false, false) => return Err("--spot only applies with --script probe".into()),
        _ => {}
    }
    match (s.script.as_deref() == Some("route"), s.route.len()) {
        (true, 0) => return Err("--script route needs --route \"X,Y X,Y ...\" (at least one waypoint)".into()),
        (false, n) if n > 0 => return Err("--route only applies with --script route".into()),
        _ => {}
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

/// Frame times for the `--quit-after` smoke run: printed on exit so a slow scene is noticed.
#[derive(Resource, Default)]
struct FrameStats {
    ms: Vec<f32>,
}

/// Tell a waiting menu that the game window is up (after a few frames, so it is really drawn).
fn signal_ready(settings: Res<Settings>, mut frames: Local<u32>) {
    *frames += 1;
    if *frames == 5 {
        if let Some(p) = &settings.ready_file {
            let _ = std::fs::write(p, "ready");
        }
    }
}

fn record_frame_time(time: Res<Time<Real>>, mut stats: ResMut<FrameStats>) {
    // Skip start-up frames, where pipelines are still compiling.
    if time.elapsed_secs() > 2.0 {
        stats.ms.push(time.delta_secs() * 1000.0);
    }
}

fn report_frame_times(mut exits: MessageReader<AppExit>, stats: Res<FrameStats>) {
    if exits.read().next().is_none() || stats.ms.is_empty() {
        return;
    }
    let mut v = stats.ms.clone();
    v.sort_by(f32::total_cmp);
    let avg = v.iter().sum::<f32>() / v.len() as f32;
    println!(
        "frame time over {} frames: avg {avg:.2} ms, p99 {:.2} ms, max {:.2} ms",
        v.len(),
        v[(v.len() * 99 / 100).min(v.len() - 1)],
        v[v.len() - 1]
    );
}

fn main() -> ExitCode {
    // `--dump-audio DIR` writes every music layer and sound effect as a WAV file and exits (to listen to them).
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let [flag, dir] = args.as_slice() {
        if flag == "--dump-audio" {
            return synth::dump(std::path::Path::new(dir));
        }
    }
    let settings = match parse_args(std::env::args().skip(1)) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("urban_life: {e}");
            return ExitCode::FAILURE;
        }
    };
    if settings.menu {
        return menu::run(&settings);
    }
    if settings.dev_level.is_some() {
        return devlevel::run(settings, default());
    }
    if settings.headless {
        return match headless::run(&settings) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("urban_life: {e}");
                ExitCode::FAILURE
            }
        };
    }
    // The screenshot tour renders at a fixed size so the committed pictures are comparable.
    let resolution = if settings.screenshot_dir().is_some() {
        bevy::window::WindowResolution::new(1600, 900).with_scale_factor_override(1.0)
    } else {
        default()
    };
    if settings.sandbox {
        return sandbox::run(settings, resolution);
    }
    let exit = App::new()
        .add_plugins(DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window { title: "Urban Life".into(), resolution, ..default() }),
            ..default()
        }))
        .insert_resource(settings)
        .add_plugins((
            session::SessionPlugin,
            knowledge::KnowledgePlugin,
            camera::CameraPlugin,
            input::InputPlugin,
            engine::EnginePlugin,
            lighting::LightingPlugin,
            scene::ScenePlugin,
            animal::AnimalPlugin,
            gallery::GalleryPlugin,
            shots::ShotsPlugin,
            ui::UiPlugin,
            feel::FeelPlugin,
            audio::AudioFeelPlugin,
        ))
        .init_resource::<FrameStats>()
        .add_systems(Update, (quit_after_timer, record_frame_time, signal_ready))
        .add_systems(Last, report_frame_times)
        .run();
    match exit {
        AppExit::Success => ExitCode::SUCCESS,
        AppExit::Error(_) => ExitCode::FAILURE,
    }
}
