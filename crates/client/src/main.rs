
mod backdrop;
mod bike;
mod boot;
mod buildings;
mod camera;
mod capture;
mod car;
mod collision;
mod controls;
mod creature;
mod devlevel;
mod drive;
mod hud;
mod prefs;
mod engine;
mod explore;
mod fences;
mod fixtures;
mod flora;
mod furnishings;
mod geom;
mod ground;
mod indoor;
mod kit;
mod lighting;
mod menu;
mod objects;
mod models;
#[cfg(windows)]
mod mp4;
mod paint;
mod people;
mod probe;
mod props;
mod reach_view;
mod route_markers;
mod sandbox;
mod scene;
mod season;
mod screen;
mod play;
mod playground;
mod pointer;
mod minimap;
mod signs;
mod skylight;
mod studio;
mod surface;
mod tex;
mod tour;
mod trace;
mod vernacular;
mod shots;
mod marks;
mod views;
mod ui;
mod world_mesh;
mod yard;

use std::path::PathBuf;
use std::process::ExitCode;

use bevy::app::AppExit;
use bevy::prelude::*;
use sim::species::Species;

#[derive(Resource, Clone, Debug)]
pub struct Settings {
    pub seed: u64,
    pub species: Species,
    pub map: String,
    pub load: Option<String>,
    pub quit_after: Option<f32>,
    pub headless: bool,
    pub screenshot: Option<PathBuf>,
    pub screenshot_at: f32,
    pub cam_distance: Option<f32>,
    pub hour: Option<f32>,
    pub day_of_year: u16,
    pub snow: Option<f32>,
    pub clouds: Option<f32>,
    pub game: bool,
    pub api_port: Option<u16>,
    pub overhead: bool,
    pub place: Option<place::PlaceSpec>,
    pub cache_dir: PathBuf,
    pub ready_file: Option<PathBuf>,
    pub menu: bool,
    pub sandbox: bool,
    pub cam: sandbox::CamMode,
    pub cam_at: Vec<(f32, sandbox::CamMode)>,
    pub route: Vec<drive::RoutePoint>,
    pub explore_secs: f32,
    pub debug: bool,
    pub size: f32,
    pub at: Option<(f32, f32)>,
    pub heading: f32,
    pub cam_pitch: Option<f32>,
    pub cam_fov: Option<f32>,
    pub capture_size: Option<(u32, u32)>,
    pub cam_eye: Option<f32>,
    pub fixed_camera: Option<(f32, f32, f32)>,
    pub cam_yaw: Option<f32>,
    pub no_vsync: bool,
    pub view: Option<String>,
    pub stress: usize,
    pub shots: Vec<(PathBuf, f32)>,
    pub presses: Vec<sandbox::Press>,
    pub trace: Option<PathBuf>,
    pub gaitlab: Option<PathBuf>,
    pub collision: Option<PathBuf>,
    pub crowd: Option<u32>,
    pub fps: Option<f32>,
    pub animal: Option<String>,
    pub script: Option<String>,
    pub spots: Vec<probe::Spot>,
    pub reach: bool,
    pub shots_on: Vec<(String, PathBuf)>,
    pub bbox: Option<(f64, f64, f64, f64)>,
    pub menu_script: Option<String>,
    pub dev_level: Option<String>,
    pub when: Option<String>,
    pub residents_cap: Option<usize>,
    pub size_given: bool,
    pub studio: Option<PathBuf>,
    pub objects: Option<PathBuf>,
}

impl Settings {
    pub fn scripted(&self) -> bool {
        self.quit_after.is_some() || self.screenshot.is_some() || !self.shots.is_empty() || self.script.is_some() || self.menu_script.is_some() || self.studio.is_some() || self.objects.is_some()
    }
}

fn parse_args(it: impl Iterator<Item = String>) -> Result<Settings, String> {
    let mut s = Settings {
        seed: 1,
        species: Species::Raccoon,
        map: mapgen::TEST_MAP_NAME.to_string(),
        load: None,
        quit_after: None,
        headless: false,
        screenshot: None,
        screenshot_at: 5.0,
        cam_distance: None,
        hour: None,
        day_of_year: 136,
        snow: None,
        clouds: None,
        game: false,
        api_port: None,
        overhead: false,
        place: None,
        cache_dir: area_describer::cache_dir(),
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
        cam_fov: None,
        capture_size: None,
        cam_eye: None,
        fixed_camera: None,
        cam_yaw: None,
        no_vsync: false,
        view: None,
        stress: 0,
        shots: Vec::new(),
        presses: Vec::new(),
        trace: None,
        gaitlab: None,
        collision: None,
        crowd: None,
        fps: None,
        animal: None,
        script: None,
        spots: Vec::new(),
        reach: false,
        shots_on: Vec::new(),
        bbox: None,
        menu_script: None,
        dev_level: None,
        when: None,
        residents_cap: None,
        size_given: false,
        studio: None,
        objects: None,
    };
    let mut it = it.peekable();
    s.menu = it.peek().is_none();
    while let Some(flag) = it.next() {
        let mut val = |name: &str| it.next().ok_or_else(|| format!("{name} needs a value"));
        match flag.as_str() {
            "--seed" => s.seed = val("--seed")?.parse().map_err(|_| "bad --seed")?,
            "--map" => s.map = val("--map")?,
            "--load" => s.load = Some(val("--load")?),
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
            "--place" => s.place = Some(place::PlaceSpec::parse(&val("--place")?)?),
            "--cache-dir" => s.cache_dir = PathBuf::from(val("--cache-dir")?),
            "--api" => s.api_port = Some(val("--api")?.parse().map_err(|_| "bad --api port")?),
            "--ready-file" => s.ready_file = Some(PathBuf::from(val("--ready-file")?)),
            "--menu" => s.menu = true,
            "--sandbox" => s.sandbox = true,
            "--studio" => s.studio = Some(PathBuf::from(val("--studio")?)),
            "--objects" => s.objects = Some(PathBuf::from(val("--objects")?)),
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
            "--cam-fov" => {
                let fov: f32 = val("--cam-fov")?.parse().map_err(|_| "bad --cam-fov")?;
                if !(10.0..=120.0).contains(&fov) { return Err("--cam-fov must be vertical degrees in 10..120".into()); }
                s.cam_fov = Some(fov);
            }
            "--capture-size" => {
                let value = val("--capture-size")?;
                let (w, h) = value.split_once(',').ok_or("--capture-size needs width,height")?;
                let (w, h): (u32, u32) = (w.parse().map_err(|_| "bad capture width")?, h.parse().map_err(|_| "bad capture height")?);
                if !(128..=8192).contains(&w) || !(128..=8192).contains(&h) { return Err("capture dimensions must be128..8192 pixels".into()); }
                s.capture_size = Some((w, h));
            }
            "--cam-yaw" => s.cam_yaw = Some(val("--cam-yaw")?.parse().map_err(|_| "bad --cam-yaw")?),
            "--cam-eye" => s.cam_eye = Some(val("--cam-eye")?.parse().map_err(|_| "bad --cam-eye")?),
            "--fixed-camera" => {
                let v: Vec<f32> = val("--fixed-camera")?.split(',').map(|s| s.trim().parse().map_err(|_| "--fixed-camera needs X,Y,eye")).collect::<Result<_, _>>()?;
                if v.len() != 3 || v.iter().any(|n| !n.is_finite()) || v[2] <= 0.0 { return Err("--fixed-camera needs finite X,Y and eye above 0".into()); }
                s.fixed_camera = Some((v[0], v[1], v[2]));
            }
            "--no-vsync" => s.no_vsync = true,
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
            "--press" => s.presses.push(sandbox::Press::parse(&val("--press")?)?),
            "--gaitlab" => s.gaitlab = Some(PathBuf::from(val("--gaitlab")?)),
            "--collision" => s.collision = Some(PathBuf::from(val("--collision")?)),
            "--crowd" => s.crowd = Some(val("--crowd")?.parse().map_err(|_| "bad --crowd")?),
            "--trace" => s.trace = Some(PathBuf::from(val("--trace")?)),
            "--fps" => s.fps = Some(val("--fps")?.parse().map_err(|_| "bad --fps")?),
            "--animal" => s.animal = Some(val("--animal")?),
            "--dev-level" => {
                s.dev_level = Some(val("--dev-level")?);
                s.sandbox = true;
            }
            "--when" => s.when = Some(val("--when")?),
            "--day-of-year" => {
                s.day_of_year = val("--day-of-year")?.parse().map_err(|_| "bad --day-of-year")?;
                if !(1..=366).contains(&s.day_of_year) {
                    return Err("--day-of-year must be in 1..366".into());
                }
            }
            "--snow" => s.snow = Some(val("--snow")?.parse::<f32>().map_err(|_| "bad --snow")?.clamp(0.0, 1.0)),
            "--clouds" => s.clouds = Some(val("--clouds")?.parse::<f32>().map_err(|_| "bad --clouds")?.clamp(0.0, 1.0)),
            "--residents" => s.residents_cap = Some(val("--residents")?.parse().map_err(|_| "bad --residents")?),
            "--script" if s.dev_level.is_some() => {
                let v = val("--script")?;
                if !devlevel::script::NAMES.contains(&v.as_str()) {
                    return Err(format!("--script: '{v}' is not a dev level script ({})", devlevel::script::NAMES.join(", ")));
                }
                s.script = Some(v);
            }
            "--script" => {
                let v = val("--script")?;
                if !["course", "walk", "run", "sneak", "jump", "climb", "balance", "probe", "route", "explore", "tour"].contains(&v.as_str()) {
                    return Err(format!("--script: '{v}' is not a script (course, walk, run, sneak, jump, climb, balance, probe, route, explore, tour)"));
                }
                s.script = Some(v);
            }
            "--spot" => s.spots.push(probe::Spot::parse(&val("--spot")?)?),
            "--reach" => s.reach = true,
            "--shot-on" => {
                let v = val("--shot-on")?;
                let (place, file) = v.split_once(':').ok_or("--shot-on needs PLACE:FILE.png")?;
                let (kind, nth) = place.split_once('@').unwrap_or((place, "1"));
                if !["ground", "fence", "roof", "tree"].contains(&kind) || !nth.parse::<u32>().is_ok_and(|n| n >= 1) {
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
                if !(area_describer::MIN_SIZE_M as f32..=area_describer::MAX_SIZE_M as f32).contains(&s.size) {
                    return Err(format!("--size must be {}..{} metres", area_describer::MIN_SIZE_M, area_describer::MAX_SIZE_M));
                }
            }
            "--overhead" => s.overhead = true,
            "--headless" => s.headless = true,
            other => return Err(format!("unknown argument '{other}'")),
        }
    }
    s.game = !s.menu && !s.sandbox && s.studio.is_none() && s.objects.is_none();
    s.sandbox |= s.game || s.studio.is_some() || s.objects.is_some();
    if s.fixed_camera.is_some() && (!s.heading.is_finite() || s.cam_pitch.is_some_and(|p| !p.is_finite() || !(-90.0..=90.0).contains(&p))) { return Err("fixed-camera heading must be finite and pitch must be in -90..90".into()); }
    if (s.cam != sandbox::CamMode::Third || !s.cam_at.is_empty() || !s.route.is_empty() || s.debug || s.size != sandbox::DEFAULT_MAP_SIZE_M || s.at.is_some() || s.heading != 0.0 || s.bbox.is_some()
        || s.view.is_some() || s.cam_pitch.is_some() || s.cam_fov.is_some() || s.cam_eye.is_some() || s.fixed_camera.is_some() || s.cam_yaw.is_some() || s.no_vsync || s.stress > 0 || !s.shots.is_empty() || !s.presses.is_empty()
        || s.animal.is_some() || s.script.is_some() || !s.spots.is_empty() || s.reach || !s.shots_on.is_empty())
        && !s.sandbox
    {
        return Err("--free-cam, --cam, --cam-at, --route, --debug, --size, --at, --heading, --bbox, --cam-pitch, --cam-eye, --cam-yaw, --no-vsync, --view, --stress, --shot, --press, --animal, --script, --spot, --reach and --shot-on only apply with --sandbox".into());
    }
    if s.sandbox && !s.game && s.dev_level.is_none() && (s.headless || s.place.is_some()) {
        return Err("--sandbox cannot be combined with --headless or --place".into());
    }
    match (matches!(s.script.as_deref(), Some("probe" | "tour")), s.spots.is_empty()) {
        (true, true) => return Err("--script probe and tour need at least one --spot X,Y[@DEG]".into()),
        (false, false) => return Err("--spot only applies with --script probe or tour".into()),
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

#[derive(Resource, Default)]
struct FrameStats {
    ms: Vec<f32>,
}

fn signal_ready(settings: Res<Settings>, mut frames: Local<u32>) {
    *frames += 1;
    if *frames == 5 {
        if let Some(p) = &settings.ready_file {
            let _ = std::fs::write(p, "ready");
        }
    }
}

fn record_frame_time(time: Res<Time<Real>>, shown: Res<screen::Shown>, mut stats: ResMut<FrameStats>) {
    if shown.ready() {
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
        "frame time over {} frames: avg {avg:.2} ms, median {:.2} ms, p99 {:.2} ms, max {:.2} ms",
        v.len(),
        v[v.len() / 2],
        v[(v.len() * 99 / 100).min(v.len() - 1)],
        v[v.len() - 1]
    );
}

fn main() -> ExitCode {
    let settings = match parse_args(std::env::args().skip(1)) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("urban_life: {e}");
            return ExitCode::FAILURE;
        }
    };
    lighting::set_day_of_year(settings.day_of_year);
    season::set_weather(settings.snow, settings.clouds);
    if settings.game || settings.bbox.is_some() {
        boot::report(&settings);
    }
    if settings.studio.is_some() {
        return studio::run(settings);
    }
    if settings.objects.is_some() {
        return objects::run(settings);
    }
    if let Some(out) = &settings.gaitlab {
        return engine::lab::run(out);
    }
    if settings.menu {
        return menu::run(&settings);
    }
    if settings.dev_level.is_some() {
        return devlevel::run(settings);
    }
    if settings.game {
        return play::run(settings);
    }
    sandbox::run(settings)
}
