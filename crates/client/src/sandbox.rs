//! `--sandbox`: the player's animal alone on a map. No sim and no `Session`, so there are no humans,
//! pets, other animals, cars, crew, survival, capture or death. The animal moves with the traverse crate
//! (`drive.rs` holds the controller): it runs fences, climbs, jumps alleys roof to roof, sneaks and squeezes through
//! gaps, each by what its own body allows.
//!
//! Keys: WASD move (relative to the camera), Shift run, Ctrl sneak, Space jump (the one jump key: it takes the
//! roof gap ahead if there is one). Climbing is automatic: walk into a fence, wall, pipe or trunk and the animal
//! mounts it if its body can. Tab (or 1-5) switches to the next roster individual, G shows what the animal can
//! reach, L opens the roster ledger (O sorts it). Q/E or right-drag turn the camera, wheel zooms.
//!
//! Three cameras ([`CamMode`]); C cycles them, F jumps to the free camera and back:
//! * **third person** (the default): orbits behind the animal, kept out of walls and roofs.
//! * **first person**: at the animal's eyes, looking where it looks (right-drag or Q/E turn, and WASD moves
//!   relative to the view); the animal's own model is hidden. In a scripted run the view turns with the animal and
//!   tilts up while it climbs.
//! * **free**: a fly camera (WASD fly, Space/Ctrl up/down, Shift faster, right-drag look); the animal stands still
//!   unless a script drives it.
//!
//! F3 toggles the detail overlay, V cycles the render style (see `engine/style.rs`).
//! `--cam third|first|free` picks the starting camera, `--cam-at SECS:MODE` switches it during a run (script clock
//! in a scripted run, like `--shot`). `--script route --route "X,Y X,Yr ..."` walks waypoints over the real map
//! (no course is added), with the third-person camera swinging round behind the animal as it turns.
//! `--animal NAME` picks the individual, `--script course` runs the scripted route over the sandbox course and
//! exits, `--free-cam` / `--debug` / `--reach` start with those on. `--overhead` looks straight down from
//! `--cam-distance` metres (default 90) and marks the generated routes (gates, holes, pipes, roof jumps;
//! `route_markers.rs`).

use std::process::ExitCode;

use bevy::app::AppExit;
use bevy::input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll};
use bevy::prelude::*;
use sim::map::{MapData, Vec2 as MapVec2};
use sim::species::Species;
use sim::Gait;
use traverse::course::Course;

use crate::camera::FollowCamera;
use crate::drive::{self, Driver, Input, Place, Script, TICK};
use crate::engine::{self, Crowd, LocoIntent, LocoState, ModelRegistry, SpawnCx};
use crate::geom::to_bevy;
use crate::models;
use crate::ui::style::{panel, panel_border, text, INK, INK_DIM, PANEL_BG, SMALL_SIZE, TEXT_SIZE, WARN};
use crate::Settings;

/// Side of the sandbox map when `--size` is not given, metres. The largest size in 200..800 m that met the
/// budget in `docs/sandbox/audit.md` (cold load, p99 frame time, 60 s survival); `default_size_is_the_audited_one`
/// pins it.
pub const DEFAULT_MAP_SIZE_M: f32 = 800.0;

/// Radius of the animal's footprint against walls, metres (the old 2D controller, kept for its tests).
const BODY_RADIUS: f32 = 0.15;
const MIN_DISTANCE: f32 = 0.45;
/// Furthest the camera orbits, metres; overhead mode goes much higher.
const MAX_DISTANCE: f32 = 40.0;
const OVERHEAD_MAX_DISTANCE: f32 = 400.0;
const OVERHEAD_DEFAULT_DISTANCE: f32 = 90.0;
/// Steepest follow-camera pitch (radians); overhead looks almost straight down.
const MAX_PITCH: f32 = 1.35;
const OVERHEAD_PITCH: f32 = 1.5;
/// The highest step the 2D controller climbs without a traverse move: a door step (14 cm), kerb (14 cm) or deck (30 cm)
/// yes; a fence top or a wall no. Measured against the surface under the animal's body and its four probes.
pub const MAX_STEP_UP: f32 = 0.35;
/// Feet may hang this far above the surface (never below it).
pub const FEET_TOLERANCE_M: f32 = 0.02;
const FREE_SPEED: f32 = 6.0;
/// Where the free camera starts: this far behind the animal and this high, looking down at it, so
/// switching it on visibly lifts the view off the follow orbit into a fly-over.
const FREE_START_BACK: f32 = 7.0;
const FREE_START_UP: f32 = 9.0;
/// How far up a climbing animal's body tilts, radians.
/// A scripted run ends this long after its last leg, seconds.
const SCRIPT_LINGER_S: f32 = 1.5;
/// A place picture is taken once the animal has rested there this long, seconds.
const PLACE_SHOT_DWELL_S: f32 = 0.5;

/// The map the animal walks on.
#[derive(Resource)]
pub struct SandboxMap(pub MapData);

/// Where the sandbox course went (see `traverse::course`), when the map had room for it.
#[derive(Resource, Clone, Copy)]
pub struct SandboxCourse(pub Course);

/// A driver built before the app (a dev level builds the player's driver with the level): `spawn_world` takes it
/// instead of building one.
#[derive(Resource)]
pub struct PresetDriver(pub Option<Driver>);

/// The scripted run in progress (`--script course`).
#[derive(Resource)]
pub struct ScriptRun {
    script: Script,
    finished_at: Option<f32>,
}

/// The probe run in progress (`--script probe`, see `probe.rs`).
#[derive(Resource)]
pub struct ProbeRun {
    probe: crate::probe::Probe,
    finished_at: Option<f32>,
}

/// The visible state of the animal: where its model stands and how it moves. The truth is in [`Driver`]; this
/// is what the model and the rest of the client read.
#[derive(Component)]
pub struct SandboxPlayer {
    pub pos: MapVec2,
    pub heading: MapVec2,
    pub speed: f32,
    pub gait: Gait,
    stride: f32,
    /// Height of the feet above the world datum.
    pub feet: f32,
    /// The roster index this model shows.
    who: usize,
    /// The body's position last frame, whether it was climbing, and the visual lag left after a mantle.
    last: traverse::Vec3,
    was_climbing: bool,
    vis_off: Vec3,
    /// How far the drawn body is slid to keep it out of walls (see `body_clearance`), eased.
    clear: MapVec2,
}

/// Frames in which the feet were below the surface (sim::map::surface_height); a run should end with none.
#[derive(Resource, Default)]
pub struct BelowSurface {
    pub frames: u32,
}

/// Frames the follow camera was checked, and how many it was inside a building or roof. A run should end with none.
#[derive(Resource, Default, Debug, Clone, Copy)]
pub struct CameraAudit {
    pub frames: u32,
    pub inside: u32,
    /// Frames the camera sat within 10 cm of a wall (it would fill the screen with the wall's colour).
    pub close: u32,
    /// Frames the camera sat inside a hedge, fence, shrub, car, prop or tree (`drive::inside_scenery`).
    pub in_scenery: u32,
    /// Frames the camera had to be pulled in or lifted to stay out.
    pub adjusted: u32,
}

/// Camera and overlay state.
#[derive(Resource)]
pub struct SandboxView {
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
    /// Furthest the wheel zooms out, metres.
    pub max_distance: f32,
    pub max_pitch: f32,
    pub eye: f32,
    /// The camera in use.
    pub mode: CamMode,
    /// The last camera that was not the free one (F returns to it).
    pub ground_mode: CamMode,
    /// First person: how far the view looks up (+) or down (-), radians.
    pub look_pitch: f32,
    pub debug: bool,
}

impl SandboxView {
    pub fn free_cam(&self) -> bool {
        self.mode == CamMode::Free
    }

    /// Switch to `mode`, remembering the last ground camera for F.
    pub fn set_mode(&mut self, mode: CamMode) {
        if mode != CamMode::Free {
            self.ground_mode = mode;
        }
        self.mode = mode;
    }
}

/// Which camera the sandbox looks through (see the module docs).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CamMode {
    #[default]
    Third,
    First,
    Free,
}

impl CamMode {
    pub fn parse(s: &str) -> Option<CamMode> {
        match s.to_ascii_lowercase().as_str() {
            "third" | "3rd" | "follow" => Some(CamMode::Third),
            "first" | "1st" | "fp" => Some(CamMode::First),
            "free" => Some(CamMode::Free),
            _ => None,
        }
    }

    /// The next camera for C: third person -> first person -> free -> third person.
    pub fn next(self) -> CamMode {
        match self {
            CamMode::Third => CamMode::First,
            CamMode::First => CamMode::Free,
            CamMode::Free => CamMode::Third,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            CamMode::Third => "third person",
            CamMode::First => "first person",
            CamMode::Free => "free camera",
        }
    }
}

/// First person: the eyes are this share of the body length above the feet, and this share of it ahead of the body's
/// centre (the head is at the front).
const FP_EYE_SHARE: f32 = 0.42;
const FP_AHEAD_SHARE: f32 = 0.42;
/// First person: how far the view tilts up while the animal climbs, radians.
const FP_CLIMB_PITCH: f32 = 0.75;
/// First person: a slightly wider lens than the follow camera's 1.0 rad, so the ground at the paws stays in view.
const FP_FOV: f32 = 1.2;
const FOLLOW_FOV: f32 = 1.0;
/// How fast a scripted run's camera swings round to the animal's heading (1/s): first person, third person.
const FP_TURN_RATE: f32 = 7.0;
const CHASE_TURN_RATE: f32 = 2.2;

/// The camera yaw (see [`drive_player`]: yaw 0 looks north) that looks along the map heading `h`.
pub fn yaw_for_heading(h: MapVec2) -> f32 {
    (-h.x).atan2(h.y)
}

/// `a` eased toward `b` by `k` (0..1) the short way round.
fn ease_angle(a: f32, b: f32, k: f32) -> f32 {
    let d = (b - a + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
    a + d * k
}

#[derive(Component)]
struct DebugOverlay;

/// The "FREE CAMERA" banner, shown whenever the free camera is on (with or without the overlay).
#[derive(Component)]
struct FreeCamBanner;

/// The always-on panel: who is being played and where, the last move's verdict, the keys.
#[derive(Component)]
struct HudPanel;

#[derive(Component, Clone, Copy, PartialEq, Eq)]
enum HudLine {
    Who,
    Verdict,
    Keys,
    Legend,
}

/// Move from `pos` by `dir * speed * dt` (`dir` need not be unit length). Each axis is tried on its
/// own, so the animal slides along walls; a step into a building, water or off the map is refused, and so is a
/// step up of more than [MAX_STEP_UP] (a fence, say). Returns the new position. A zero `dir` or `dt` leaves it where it is.
/// (The sandbox itself moves with `traverse` now; this is the flat controller it replaced.)
#[allow(dead_code)]
pub fn step_controller(map: &MapData, pos: MapVec2, dir: MapVec2, speed: f32, dt: f32) -> MapVec2 {
    let len = (dir.x * dir.x + dir.y * dir.y).sqrt();
    if len < 1e-4 || speed <= 0.0 || dt <= 0.0 {
        return pos;
    }
    let (dx, dy) = (dir.x / len * speed * dt, dir.y / len * speed * dt);
    let probes = [(0.0, 0.0), (BODY_RADIUS, 0.0), (-BODY_RADIUS, 0.0), (0.0, BODY_RADIUS), (0.0, -BODY_RADIUS)];
    let free = |from: MapVec2, to: MapVec2| {
        let here = map.surface_height(from);
        probes.iter().all(|(ox, oy)| {
            let q = MapVec2::new(to.x + ox, to.y + oy);
            !map.is_blocked(q) && map.surface_height(q) - here <= MAX_STEP_UP
        })
    };
    let mut p = pos;
    let tx = MapVec2::new(p.x + dx, p.y);
    if free(p, tx) {
        p = tx;
    }
    let ty = MapVec2::new(p.x, p.y + dy);
    if free(p, ty) {
        p = ty;
    }
    p
}

/// A flat, open patch of grass near the map's spawn for the sandbox course (19 x 11 m plus a margin): no building,
/// lake, road, path, fence or prop on it. `None` when the map has none within 200 m.
pub fn course_origin(map: &MapData) -> Option<MapVec2> {
    const MARGIN: f32 = 1.5;
    let (ex, ey) = traverse::course::EXTENT;
    let free = |o: MapVec2| -> bool {
        let (x0, y0, x1, y1) = (o.x - MARGIN, o.y - MARGIN, o.x + ex + MARGIN, o.y + ey + MARGIN);
        if x0 < 1.0 || y0 < 1.0 || x1 > map.width - 1.0 || y1 > map.height - 1.0 {
            return false;
        }
        let inside = |p: MapVec2| p.x >= x0 && p.x <= x1 && p.y >= y0 && p.y <= y1;
        let mut y = y0;
        while y <= y1 {
            let mut x = x0;
            while x <= x1 {
                let p = MapVec2::new(x, y);
                if map.is_blocked(p) || map.surface_height(p) > sim::map::GRASS_TOP + 1e-3 {
                    return false;
                }
                x += 1.0;
            }
            y += 1.0;
        }
        let fence_in = |f: &sim::map::Fence| {
            f.points.windows(2).any(|w| {
                let n = ((w[1].x - w[0].x).hypot(w[1].y - w[0].y)).ceil().max(1.0) as usize;
                (0..=n).any(|i| {
                    let t = i as f32 / n as f32;
                    inside(MapVec2::new(w[0].x + (w[1].x - w[0].x) * t, w[0].y + (w[1].y - w[0].y) * t))
                })
            })
        };
        !map.props.iter().any(|p| inside(p.pos)) && !map.fences.iter().any(fence_in)
    };
    let c = |o: MapVec2| MapVec2::new(o.x - ex / 2.0, o.y - ey / 2.0);
    (0..=40).find_map(|ring| {
        let r = ring as f32 * 5.0;
        let n = if ring == 0 { 1 } else { 16 };
        (0..n).map(|k| {
            let a = k as f32 * std::f32::consts::TAU / n as f32;
            c(MapVec2::new(map.spawn.x + a.cos() * r, map.spawn.y + a.sin() * r))
        }).find(|&o| free(o))
    })
}

pub fn run(mut settings: Settings, resolution: bevy::window::WindowResolution) -> ExitCode {
    let started = std::time::Instant::now();
    let built = match settings.bbox {
        Some(b) => {
            println!("sandbox: bbox {:.6},{:.6},{:.6},{:.6}", b.0, b.1, b.2, b.3);
            mapgen::load_area(b, mapgen::fill::DEFAULT_SEED, &settings.cache_dir)
        }
        None => mapgen::load_bundled_sized(&settings.map, mapgen::fill::DEFAULT_SEED, settings.size as f64, &settings.cache_dir),
    };
    let mut map = match built {
        Ok(m) => m,
        Err(e) => {
            eprintln!("urban_life: sandbox map: {e}");
            return ExitCode::FAILURE;
        }
    };
    // The course goes in before the map is checked and indexed, like any other content.
    let probing = settings.script.as_deref() == Some("probe");
    // A route walks the real map as it is: no course is added to it.
    let routing = matches!(settings.script.as_deref(), Some("route" | "explore"));
    let course = if probing || routing { None } else { course_origin(&map).map(|o| traverse::course::add_course(&mut map, o)) };
    match &course {
        Some(c) => println!("sandbox: course at {:.0}, {:.0}", c.origin.x, c.origin.y),
        None if routing => {}
        None if settings.script.is_some() && !probing => {
            eprintln!("urban_life: --script course needs a flat 22 x 14 m patch near the spawn and this map has none");
            return ExitCode::FAILURE;
        }
        None if probing => {}
        None => println!("sandbox: no room for the course on this map"),
    }
    if let Err(e) = map.validate() {
        eprintln!("urban_life: map '{}' is invalid: {e}", map.name);
        return ExitCode::FAILURE;
    }
    // Store doors stand open while the store is open (a Wednesday, at the hour the sandbox shows).
    let hour = settings.hour.unwrap_or(crate::lighting::DEFAULT_HOUR);
    mapgen::brands::apply_hours(&mut map, 2, (hour * 60.0) as u16);
    map.build_index();
    println!("sandbox: map {:.0} m built in {:.0} ms", map.width, started.elapsed().as_secs_f64() * 1000.0);
    if let Some(name) = settings.view.clone() {
        let Some(p) = crate::views::resolve(&map, &name) else {
            eprintln!("urban_life: --view {name}: this map has no such place");
            return ExitCode::FAILURE;
        };
        println!("sandbox: view {name} at {:.1}, {:.1} heading {:.0}", p.at.x, p.at.y, p.heading);
        settings.at.get_or_insert((p.at.x, p.at.y));
        if settings.heading == 0.0 {
            settings.heading = p.heading;
        }
        settings.cam_distance.get_or_insert(p.distance);
        settings.cam_pitch.get_or_insert(p.pitch);
        settings.cam_eye.get_or_insert(p.eye);
    }
    let mut app = App::new();
    app.add_plugins(DefaultPlugins.set(WindowPlugin {
        primary_window: Some(Window {
            title: "Urban Life - sandbox".into(),
            resolution,
            present_mode: if settings.no_vsync { bevy::window::PresentMode::AutoNoVsync } else { default() },
            ..default()
        }),
        ..default()
    }));
    let style = settings.style.clone();
    configure(&mut app, map, settings);
    if let Some(c) = course {
        app.insert_resource(SandboxCourse(c));
    }
    if let Some(id) = style {
        if let Err(e) = engine::select_style(&mut app, &id) {
            eprintln!("urban_life: --style: {e}");
            return ExitCode::FAILURE;
        }
    }
    let exit = app.run();
    match exit {
        AppExit::Success => ExitCode::SUCCESS,
        AppExit::Error(_) => ExitCode::FAILURE,
    }
}

/// Everything the sandbox adds on top of Bevy's own plugins: the map, the settings, lighting, the
/// sandbox itself and the shared `--quit-after` / `--screenshot` / frame-time systems. [`run`] and the
/// tests both build the app through this, so the tests see exactly the plugin set the game runs.
/// It deliberately adds no sim, session, AI, survival or main-game UI plugins.
pub(crate) fn configure(app: &mut App, map: MapData, settings: Settings) {
    app.insert_resource(SandboxMap(map))
        .insert_resource(settings)
        .add_plugins((engine::EnginePlugin, crate::lighting::LightingPlugin, SandboxPlugin, crate::reach_view::ReachViewPlugin))
        .init_resource::<crate::FrameStats>()
        .add_systems(
            Update,
            (crate::quit_after_timer, crate::record_frame_time, crate::signal_ready, crate::shots::single_shot, crate::scene::report_budget),
        )
        .add_systems(Last, crate::report_frame_times);
}

pub struct SandboxPlugin;

impl Plugin for SandboxPlugin {
    fn build(&self, app: &mut App) {
        let s = app.world().resource::<Settings>();
        let size = models::species_length_m(s.species.data_id());
        let view = SandboxView {
            yaw: -s.heading.to_radians() + s.cam_yaw.unwrap_or(0.0).to_radians(),
            pitch: if s.overhead { OVERHEAD_PITCH } else { s.cam_pitch.map_or(0.22, |d| d.to_radians().clamp(0.02, 1.35)) },
            max_distance: if s.overhead { OVERHEAD_MAX_DISTANCE } else { MAX_DISTANCE },
            max_pitch: if s.overhead { OVERHEAD_PITCH } else { MAX_PITCH },
            distance: s
                .cam_distance
                .unwrap_or(if s.overhead { OVERHEAD_DEFAULT_DISTANCE } else { (size * 5.5).clamp(1.4, 4.5) })
                .clamp(MIN_DISTANCE, if s.overhead { OVERHEAD_MAX_DISTANCE } else { MAX_DISTANCE }),
            eye: s.cam_eye.unwrap_or((size * 0.65).clamp(0.2, 0.6)),
            mode: s.cam,
            ground_mode: if s.cam == CamMode::Free { CamMode::Third } else { s.cam },
            look_pitch: -0.08,
            debug: s.debug,
        };
        app.insert_resource(view)
            .init_resource::<crate::indoor::IndoorShown>()
            .init_resource::<BelowSurface>()
            .init_resource::<CameraAudit>()
            .add_systems(Startup, spawn_world)
            .add_systems(
                Update,
                (
                    inject_presses,
                    toggles,
                    scheduled_cams,
                    engine::style::cycle_style_on_key,
                    drive_player,
                    swap_model,
                    animate_player.before(engine::anim::drive_animation).before(engine::gait::drive_gait),
                    check_feet,
                    show_indoors,
                    camera,
                    update_hud,
                    update_overlay,
                    shot_on_place,
                )
                    .chain(),
            )
            .add_systems(Update, (models::animate_creatures.after(engine::anim::drive_animation), extra_shots, report_crowd))
            .add_systems(Last, (report_below_surface, report_run));
    }
}

const KEYS_LINE: &str = "WASD move  Shift run  Ctrl sneak  Space jump  Tab switch  G reach  L ledger  F3 detail";

fn hud_node() -> Node {
    let mut n = panel();
    n.left = Val::Px(8.0);
    n.top = Val::Px(8.0);
    n
}

/// Spawn the player's model for the driver's current individual. The new entity carries [`SandboxPlayer`].
fn spawn_animal(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    mats: &mut Assets<StandardMaterial>,
    registry: &ModelRegistry,
    d: &Driver,
) -> Option<Entity> {
    let m = d.me();
    let id = engine::source::individual_model_id(&m.who);
    let id = id.as_str();
    let size = m.traits.length_m();
    let heading = MapVec2::new(d.body.heading.cos(), d.body.heading.sin());
    let at = Transform::from_translation(to_bevy(d.pos(), d.body.pos.z)).with_rotation(facing(heading));
    let root = {
        let mut cx = SpawnCx { commands, meshes, mats };
        registry.spawn(&mut cx, id, size, at, "player animal")?
    };
    commands.entity(root).insert(LocoIntent::default()).insert(engine::gait::IndividualTraits(m.traits.clone())).insert(SandboxPlayer {
        pos: d.pos(),
        heading,
        speed: 0.0,
        gait: Gait::Walk,
        stride: 3.0 / size.max(0.15),
        feet: d.body.pos.z,
        who: d.who,
        last: d.body.pos,
        was_climbing: false,
        vis_off: Vec3::ZERO,
        clear: MapVec2::new(0.0, 0.0),
    });
    Some(root)
}

/// Everything the sandbox puts in the world: the map, the camera, the one animal and the overlay.
#[allow(clippy::too_many_arguments)]
pub(crate) fn spawn_world(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
    map: Res<SandboxMap>,
    settings: Res<Settings>,
    mut view: ResMut<SandboxView>,
    registry: Res<ModelRegistry>,
    mut crowd: ResMut<Crowd>,
    course: Option<Res<SandboxCourse>>,
    style: Res<engine::ActiveStyle>,
    mut ledger: ResMut<engine::StyleLedger>,
    mut preset: Option<ResMut<PresetDriver>>,
) {
    crate::scene::spawn_map(&mut commands, &mut meshes, &mut mats, &mut ledger, &style.0, &map.0);
    if settings.overhead {
        let n = crate::route_markers::spawn(&mut commands, &mut meshes, &mut mats, &map.0);
        println!("sandbox: overhead route markers: {n:?}");
    }
    crate::camera::spawn_camera(commands.reborrow());

    let probing = settings.script.as_deref() == Some("probe");
    let routing = settings.script.as_deref() == Some("route") && !settings.route.is_empty();
    let exploring = settings.script.as_deref() == Some("explore");
    let scripted = settings.script.is_some().then(|| course.as_deref().copied()).flatten();
    let start = match (settings.at, scripted) {
        (Some((x, y)), _) => MapVec2::new(x, y),
        (None, _) if routing => settings.route[0].at,
        (None, Some(c)) => Script::start(&c.0),
        (None, None) => settings.spots.first().map_or(map.0.spawn, |s| s.at),
    };
    let built = preset.as_mut().and_then(|p| p.0.take()).map(Ok);
    let mut driver = match built.unwrap_or_else(|| Driver::new(&map.0, start, settings.animal.as_deref(), settings.species.data_id())) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("urban_life: sandbox: {e}");
            commands.write_message(AppExit::Error(std::num::NonZeroU8::new(1).unwrap()));
            return;
        }
    };
    driver.body.heading = if routing {
        // Facing the first waypoint, so the camera starts behind the animal.
        let to = settings.route.get(1).map_or(start, |r| r.at);
        (to.y - start.y).atan2(to.x - start.x)
    } else if scripted.is_some() {
        0.0
    } else {
        let deg = settings.heading.to_radians();
        deg.cos().atan2(deg.sin())
    };
    let size = driver.me().traits.length_m();
    view.eye = (size * 0.65).clamp(0.2, 0.6);
    if settings.cam_distance.is_none() && !settings.overhead {
        view.distance = (size * 5.5).clamp(1.4, 4.5);
    }
    let Some(_) = spawn_animal(&mut commands, &mut meshes, &mut mats, &registry, &driver) else {
        eprintln!("urban_life: no model for species '{}'", driver.me().who.species);
        commands.write_message(AppExit::Error(std::num::NonZeroU8::new(1).unwrap()));
        return;
    };
    if settings.stress > 0 {
        stress_crowd(&mut crowd, &registry, &map.0, start, settings.stress);
    }
    println!(
        "sandbox: {} the {} (mass {:.2} kg, squeeze {:.1} cm, take-off {:.2} m/s, run {:.2} m/s) on {} ({:.0} x {:.0} m), camera {}, debug {}",
        driver.me().who.name,
        driver.me().who.species,
        driver.me().traits.mass_kg,
        driver.me().traits.squeeze_cm,
        driver.me().traits.take_off_ms,
        driver.me().traits.run_ms,
        map.0.name,
        map.0.width,
        map.0.height,
        view.mode.label(),
        if view.debug { "on" } else { "off" }
    );
    if exploring {
        let script = Script::explore(&map.0, settings.seed, settings.explore_secs);
        println!("sandbox: exploring for {:.0} s (seed {})", settings.explore_secs, settings.seed);
        commands.insert_resource(ScriptRun { script, finished_at: None });
    } else if routing {
        let script = Script::route(&settings.route);
        println!("sandbox: scripted route over {} waypoint(s)", settings.route.len());
        commands.insert_resource(ScriptRun { script, finished_at: None });
        // The camera starts behind the animal, facing the way it sets off.
        let h = driver.body.heading;
        view.yaw = yaw_for_heading(MapVec2::new(h.cos(), h.sin()));
    } else if let (Some(c), Some(_)) = (scripted, &settings.script) {
        let name = settings.script.as_deref().unwrap_or("course");
        let script = Script::scenario(name, &c.0).unwrap_or_else(|| Script::course(&c.0));
        commands.insert_resource(ScriptRun { script, finished_at: None });
        println!("sandbox: scripted run '{name}' over the course");
    }
    if probing {
        match crate::probe::Probe::new(settings.spots.clone(), view.yaw) {
            Ok(probe) => {
                commands.insert_resource(ProbeRun { probe, finished_at: None });
                println!("sandbox: probe run over {} spot(s)", settings.spots.len());
            }
            Err(e) => {
                eprintln!("urban_life: {e}");
                commands.write_message(AppExit::Error(std::num::NonZeroU8::new(1).unwrap()));
                return;
            }
        }
    }
    commands.insert_resource(crate::reach_view::ReachFrom(start));
    commands.insert_resource(driver);

    // The panel that is always there: who, where, the last verdict, the keys.
    commands
        .spawn((HudPanel, hud_node(), BackgroundColor(PANEL_BG), panel_border()))
        .with_children(|p| {
            p.spawn((HudLine::Who, Text::new(""), text(TEXT_SIZE, INK)));
            p.spawn((HudLine::Verdict, Text::new(""), text(SMALL_SIZE, WARN)));
            p.spawn((HudLine::Legend, Text::new(""), text(SMALL_SIZE, INK_DIM)));
            p.spawn((
                HudLine::Keys,
                Text::new(KEYS_LINE),
                text(SMALL_SIZE - 1.0, INK_DIM),
            ));
        });
    commands.spawn((
        DebugOverlay,
        Node {
            position_type: PositionType::Absolute,
            left: Val::Px(8.0),
            top: Val::Px(116.0),
            padding: UiRect::all(Val::Px(6.0)),
            ..default()
        },
        BackgroundColor(PANEL_BG),
        if view.debug { Visibility::Inherited } else { Visibility::Hidden },
        children![(Text::new(""), text(SMALL_SIZE, INK))],
    ));
    commands.spawn((
        FreeCamBanner,
        Node {
            // At the bottom: the HUD panel holds the top-left corner and a wide window would put the two on one line.
            position_type: PositionType::Absolute,
            bottom: Val::Px(8.0),
            width: Val::Percent(100.0),
            justify_content: JustifyContent::Center,
            ..default()
        },
        if view.free_cam() { Visibility::Inherited } else { Visibility::Hidden },
        children![(
            Node { padding: UiRect::axes(Val::Px(14.0), Val::Px(6.0)), ..default() },
            BackgroundColor(PANEL_BG),
            children![(Text::new(FREE_CAM_BANNER), text(TEXT_SIZE, WARN))],
        )],
    ));
}

/// How far around the start `--stress` scatters its models, metres.
const STRESS_RADIUS_M: f32 = 55.0;

/// Scatter `n` crowd models (every species, people and pets in turn) on walkable ground around `start`.
/// Deterministic: the same map and `n` give the same crowd.
pub fn stress_crowd(crowd: &mut Crowd, reg: &ModelRegistry, map: &MapData, start: MapVec2, n: usize) {
    let mut ids: Vec<String> = models::species_db().species.iter().map(|s| s.id.clone()).collect();
    ids.extend(["human:resident", "human:child", "pet:labrador", "pet:tabby-cat"].map(String::from));
    ids.retain(|id| reg.has(id));
    let mut state = 0x9E37_79B9_7F4A_7C15_u64;
    let mut next = move || {
        state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) >> 40) as f32 / (1u64 << 24) as f32
    };
    let mut placed = 0;
    let mut tries = 0;
    while placed < n && tries < n * 50 {
        tries += 1;
        let (a, r) = (next() * std::f32::consts::TAU, 3.0 + next().sqrt() * (STRESS_RADIUS_M - 3.0));
        let p = MapVec2::new(start.x + a.cos() * r, start.y + a.sin() * r);
        if !(0.0..map.width).contains(&p.x) || !(0.0..map.height).contains(&p.y) || map.is_blocked(p) {
            continue;
        }
        let id = &ids[placed % ids.len()];
        let size = reg.natural_size_m(id).unwrap_or(0.5);
        let yaw = Quat::from_rotation_y(next() * std::f32::consts::TAU);
        let at = Transform::from_translation(to_bevy(p, map.surface_height(p))).with_rotation(yaw);
        crowd.add(id, at, size);
        placed += 1;
    }
}

/// `--press SECS:KEY`: hold a key for one frame at the given time, so a run can show a key's effect unattended.
fn inject_presses(
    time: Res<Time>,
    settings: Res<Settings>,
    mut keys: ResMut<ButtonInput<KeyCode>>,
    mut done: Local<Vec<usize>>,
    mut held: Local<Vec<KeyCode>>,
) {
    for k in held.drain(..) {
        keys.release(k);
    }
    for (i, (t, k)) in settings.presses.iter().enumerate() {
        if time.elapsed_secs() >= *t && !done.contains(&i) {
            done.push(i);
            keys.press(*k);
            held.push(*k);
        }
    }
}

/// `--cam-at SECS:MODE`: switch the camera at that time, on the same clock as `--shot`.
fn scheduled_cams(
    settings: Res<Settings>,
    time: Res<Time>,
    driver: Option<Res<Driver>>,
    mut view: ResMut<SandboxView>,
    mut done: Local<Vec<usize>>,
) {
    let now = match (&settings.script, &driver) {
        (Some(_), Some(d)) => d.clock,
        _ => time.elapsed_secs(),
    };
    for (i, (t, mode)) in settings.cam_at.iter().enumerate() {
        if now >= *t && !done.contains(&i) {
            done.push(i);
            view.set_mode(*mode);
            println!("sandbox: camera {} at {now:.1} s", mode.label());
        }
    }
}

/// `--shot FILE.png@SECS`: save the window at that time. In a scripted run the time is the script's own clock (fixed
/// 1/60 s ticks, the same on every machine), so a frame strip shows the same instants every run.
fn extra_shots(
    settings: Res<Settings>,
    time: Res<Time>,
    driver: Option<Res<Driver>>,
    mut commands: Commands,
    mut done: Local<Vec<usize>>,
) {
    let now = match (&settings.script, &driver) {
        (Some(_), Some(d)) => d.clock,
        _ => time.elapsed_secs(),
    };
    for (i, (path, t)) in settings.shots.iter().enumerate() {
        if now >= *t && !done.contains(&i) {
            done.push(i);
            commands
                .spawn(bevy::render::view::screenshot::Screenshot::primary_window())
                .observe(bevy::render::view::screenshot::save_to_disk(path.clone()));
        }
    }
}

/// One line a few seconds in: how the crowd is being drawn.
fn report_crowd(time: Res<Time>, crowd: Res<Crowd>, mut done: Local<bool>) {
    if !*done && time.elapsed_secs() >= 4.0 && !crowd.members.is_empty() {
        *done = true;
        let (rigs, cells) = crowd.counts();
        println!("crowd: {} models drawn as {rigs} rigged near + {cells} merged cells", crowd.members.len());
    }
}

fn facing(h: MapVec2) -> Quat {
    Quat::from_rotation_y((-h.x).atan2(h.y))
}

fn toggles(keys: Res<ButtonInput<KeyCode>>, mut view: ResMut<SandboxView>) {
    if keys.just_pressed(KeyCode::KeyF) {
        let m = if view.free_cam() { view.ground_mode } else { CamMode::Free };
        view.set_mode(m);
    }
    if keys.just_pressed(KeyCode::KeyC) {
        let m = view.mode.next();
        view.set_mode(m);
    }
    if keys.just_pressed(KeyCode::F3) {
        view.debug = !view.debug;
    }
}

/// The keys that pick a roster individual directly.
const ROSTER_KEYS: [KeyCode; 9] = [
    KeyCode::Digit1,
    KeyCode::Digit2,
    KeyCode::Digit3,
    KeyCode::Digit4,
    KeyCode::Digit5,
    KeyCode::Digit6,
    KeyCode::Digit7,
    KeyCode::Digit8,
    KeyCode::Digit9,
];

/// Read the keys (or the script), run as many fixed ticks as the frame is long, and print what the driver logged.
#[allow(clippy::too_many_arguments)]
pub fn drive_player(
    keys: Res<ButtonInput<KeyCode>>,
    time: Res<Time>,
    mut view: ResMut<SandboxView>,
    mut driver: ResMut<Driver>,
    mut script: Option<ResMut<ScriptRun>>,
    mut probe: Option<ResMut<ProbeRun>>,
    mut exit: MessageWriter<AppExit>,
    mut acc: Local<f32>,
    mut jump: Local<bool>,
    mut dev: Option<ResMut<crate::devlevel::DevWorld>>,
) {
    if keys.just_pressed(KeyCode::Tab) {
        let next = driver.next_member();
        driver.switch_to(next);
    }
    for (i, k) in ROSTER_KEYS.iter().enumerate() {
        if keys.just_pressed(*k) {
            driver.switch_to(i);
        }
    }
    if keys.just_pressed(KeyCode::Space) {
        *jump = true;
    }
    let scripted = script.as_ref().map_or(false, |s| !s.script.finished);
    let axis = |pos: KeyCode, neg: KeyCode| keys.pressed(pos) as i32 as f32 - keys.pressed(neg) as i32 as f32;
    // The animal stands still while the free camera flies.
    let (fwd, side) = if view.free_cam() { (0.0, 0.0) } else { (axis(KeyCode::KeyW, KeyCode::KeyS), axis(KeyCode::KeyD, KeyCode::KeyA)) };
    let (sy, cy) = view.yaw.sin_cos();
    // Camera yaw 0 looks north: forward = (-sin, cos), right = (cos, sin) in map coordinates.
    let mut dir = MapVec2::new(-sy * fwd + cy * side, cy * fwd + sy * side);
    let m = dir.x.hypot(dir.y);
    if m > 1.0 {
        dir = MapVec2::new(dir.x / m, dir.y / m);
    }
    let typed = Input {
        dir,
        run: keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]),
        sneak: keys.any_pressed([KeyCode::ControlLeft, KeyCode::ControlRight]) && !view.free_cam(),
        jump: false,
    };
    *acc = (*acc + time.delta_secs().min(0.1)).min(6.0 * TICK);
    while *acc >= TICK {
        *acc -= TICK;
        let input = match (probe.as_mut(), script.as_mut()) {
            (Some(p), _) if !p.probe.finished() => {
                let step = p.probe.step(&mut driver, TICK);
                if let Some(yaw) = step.and_then(|s| s.yaw) {
                    view.yaw = yaw;
                }
                step.map(|s| s.input)
            }
            (_, Some(s)) if scripted => s.script.input(&mut driver, TICK),
            _ => Some(Input { jump: std::mem::take(&mut *jump), ..typed }),
        };
        let mut input = input.unwrap_or_default();
        if let Some(dw) = dev.as_mut() {
            input = dw.player_input(&mut driver, input, TICK);
        }
        driver.tick(input, TICK);
        if let Some(dw) = dev.as_mut() {
            dw.after_tick(&driver, TICK);
        }
    }
    for line in driver.take_new_lines() {
        println!("sandbox: {line}");
    }
    if let Some(dw) = dev.as_mut() {
        for line in dw.take_new_lines() {
            println!("dev: {line}");
        }
    }
    if let Some(s) = script.as_mut() {
        if s.script.finished && s.finished_at.is_none() {
            s.finished_at = Some(time.elapsed_secs());
            println!("sandbox: script finished: {}", Script::summary(&driver));
            if let Some(e) = &s.script.explore {
                println!("sandbox: explore summary: {}", e.summary(&driver));
            }
        }
        if s.finished_at.map_or(false, |t| time.elapsed_secs() - t >= SCRIPT_LINGER_S) {
            exit.write(AppExit::Success);
        }
    }
    if let Some(p) = probe.as_mut() {
        if p.probe.finished() && p.finished_at.is_none() {
            p.finished_at = Some(time.elapsed_secs());
            println!("sandbox: probe finished: {}", p.probe.summary());
        }
        if p.finished_at.map_or(false, |t| time.elapsed_secs() - t >= SCRIPT_LINGER_S) {
            let code = if p.probe.passed() { AppExit::Success } else { AppExit::Error(std::num::NonZeroU8::new(2).unwrap()) };
            exit.write(code);
        }
    }
}

/// When the roster switch changed the individual, replace the model with the new one's.
#[allow(clippy::too_many_arguments)]
fn swap_model(
    mut commands: Commands,
    driver: Res<Driver>,
    registry: Res<ModelRegistry>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
    mut view: ResMut<SandboxView>,
    settings: Res<Settings>,
    player: Query<(Entity, &SandboxPlayer)>,
) {
    let Ok((e, p)) = player.single() else { return };
    if p.who == driver.who {
        return;
    }
    commands.entity(e).despawn();
    if spawn_animal(&mut commands, &mut meshes, &mut mats, &registry, &driver).is_none() {
        eprintln!("urban_life: no model for species '{}'", driver.me().who.species);
    }
    let size = driver.me().traits.length_m();
    view.eye = (size * 0.65).clamp(0.2, 0.6);
    if settings.cam_distance.is_none() && !settings.overhead {
        view.distance = (size * 5.5).clamp(1.4, 4.5);
    }
}

fn animate_player(time: Res<Time>, driver: Res<Driver>, mut q: Query<(&mut Transform, &mut SandboxPlayer, &mut LocoIntent)>) {
    let Ok((mut t, mut p, mut intent)) = q.single_mut() else { return };
    let dt = time.delta_secs().max(1e-4);
    let b = &driver.body;
    p.pos = b.pos.xy();
    p.feet = b.pos.z;
    p.heading = MapVec2::new(b.heading.cos(), b.heading.sin());
    p.speed = driver.speed;
    p.gait = driver.gait;
    let climbing = matches!(b.mode, traverse::Mode::Climbing { .. });
    let on_fence = driver.place == crate::drive::Place::Fence;
    let plank = engine::gait::Surface::Plank { half_width: sim::map::FENCE_TOP_HALF_WIDTH };
    // The animation interface takes it from here (engine/anim.rs): state in, pose out.
    let mut look = p.heading;
    let mut li = LocoIntent::default();
    li.stride = p.stride;
    let (state, speed) = match b.mode {
        traverse::Mode::Climbing { speed, .. } => {
            if let Some((dir, s)) = driver.climb_surface() {
                look = dir;
                li.surface = s;
            } else {
                li.surface = engine::gait::Surface::Wall { dist: 0.2 };
            }
            (LocoState::Climb, speed)
        }
        traverse::Mode::Airborne { vel, .. } => {
            li.vz = vel.z;
            li.vh = vel.x.hypot(vel.y);
            (LocoState::Airborne, driver.speed)
        }
        traverse::Mode::Recovering { left_s } => {
            li.progress = (left_s / 0.8).clamp(0.0, 1.0);
            (LocoState::Recovering, 0.0)
        }
        traverse::Mode::Ground if driver.squeezing => (LocoState::Squeeze, driver.speed),
        traverse::Mode::Ground => match driver.windup {
            Some((el, len)) => {
                li.progress = (el / len.max(1e-3)).clamp(0.0, 1.0);
                (LocoState::Anticipate, driver.speed)
            }
            None if on_fence => (if p.speed < 0.05 { LocoState::Idle } else { LocoState::Balance }, p.speed),
            None => (LocoState::ground(p.gait, p.speed), p.speed),
        },
    };
    if on_fence && !climbing {
        li.surface = plank;
    }
    // A mantle moves the body in one tick (up a pipe onto a roof, over a fence top); the picture catches up.
    if p.was_climbing && !climbing {
        let old = to_bevy(MapVec2::new(p.last.x, p.last.y), p.last.z);
        p.vis_off = old - to_bevy(p.pos, p.feet);
    }
    p.was_climbing = climbing;
    p.last = b.pos;
    p.vis_off *= (-9.0 * dt).exp();
    if p.vis_off.length() < 1e-3 {
        p.vis_off = Vec3::ZERO;
    }
    // The body is a point to the traversal, but the drawn animal is as long as the animal: on the ground, its nose, tail
    // and flanks are kept out of building walls and solid fences (it noses up to a wall, it does not sink its head
    // into it). Only the picture moves.
    let mut clear = if matches!(b.mode, traverse::Mode::Ground) && !driver.squeezing { body_clearance(&driver, p.pos, p.feet, look) } else { MapVec2::new(0.0, 0.0) };
    // Climbing a building's wall: the body's point can sit on or just inside the wall line, which would draw the
    // animal inside the wall facing out. Draw it on the outside face, belly a body-depth off the wall, facing in.
    if climbing {
        if let Some((off, face)) = climb_clearance(&driver, p.pos, p.feet) {
            clear = off;
            look = face;
        }
    }
    p.clear = MapVec2::new(p.clear.x + (clear.x - p.clear.x) * (1.0 - (-20.0 * dt).exp()), p.clear.y + (clear.y - p.clear.y) * (1.0 - (-20.0 * dt).exp()));
    t.translation = to_bevy(MapVec2::new(p.pos.x + p.clear.x, p.pos.y + p.clear.y), p.feet) + p.vis_off;
    // The catch-up after a mantle comes from below (the climb ended under the top): it slides the picture along, but
    // never draws the feet under what the animal now stands on.
    if !climbing && p.vis_off.y < 0.0 {
        let floor = driver.world.stand_height(driver.traits(), p.pos, p.feet);
        t.translation.y = t.translation.y.max(floor);
    }
    let target = facing(look);
    t.rotation = t.rotation.slerp(target, 1.0 - (-16.0 * dt).exp());
    li.state = state;
    li.speed = speed;
    *intent = li;
}

/// For a body climbing a building wall: the slide that puts it on the wall's outside face a body-depth off it, and the
/// direction it then faces (into the wall). `None` when it is not on a building wall (a pipe, a trunk, a fence).
fn climb_clearance(driver: &Driver, pos: MapVec2, feet: f32) -> Option<(MapVec2, MapVec2)> {
    let w = &driver.world;
    if driver.world.pipes_near(pos, 0.3).next().is_some() || driver.world.trees_near(pos, 0.6).next().is_some() {
        return None;
    }
    let depth = (driver.me().traits.length_m() * 0.16).max(0.04) + 0.02;
    let (bi, q) = w.walls_near(pos, 0.6).min_by(|a, b| ((a.1.x - pos.x).hypot(a.1.y - pos.y)).total_cmp(&(b.1.x - pos.x).hypot(b.1.y - pos.y)))?;
    let b = &w.map().buildings[bi as usize];
    if feet >= sim::map::roof_height(b, q) - 0.05 {
        return None;
    }
    // The wall's outward normal at q: from a point just inside the footprint to q.
    let inside = traverse::world::point_in_polygon(pos, &b.footprint);
    let (dx, dy) = (q.x - pos.x, q.y - pos.y);
    let d = dx.hypot(dy);
    let n = if d > 1e-3 {
        if inside { MapVec2::new(dx / d, dy / d) } else { MapVec2::new(-dx / d, -dy / d) }
    } else {
        // Exactly on the wall: the normal of the nearest footprint edge, pointing out.
        let fp = &b.footprint;
        let k = (0..fp.len()).min_by(|&i, &j| {
            let di = sim::map::dist_seg(q, fp[i], fp[(i + 1) % fp.len()]);
            let dj = sim::map::dist_seg(q, fp[j], fp[(j + 1) % fp.len()]);
            di.total_cmp(&dj)
        })?;
        let (a, c) = (fp[k], fp[(k + 1) % fp.len()]);
        let l = (c.x - a.x).hypot(c.y - a.y).max(1e-4);
        let s = if sim::map::signed_area(fp) > 0.0 { 1.0 } else { -1.0 };
        MapVec2::new((c.y - a.y) / l * s, -(c.x - a.x) / l * s)
    };
    // The drawn body sits `depth` out from the wall face.
    let target = MapVec2::new(q.x + n.x * depth, q.y + n.y * depth);
    Some((MapVec2::new(target.x - pos.x, target.y - pos.y), MapVec2::new(-n.x, -n.y)))
}

/// How far to slide the drawn body so no part of it is inside a building wall or a solid fence: the deepest
/// penetration among its nose, tail, flanks and shoulders, as a push out of what it is in.
fn body_clearance(driver: &Driver, pos: MapVec2, feet: f32, heading: MapVec2) -> MapVec2 {
    let w = &driver.world;
    let len = driver.me().traits.length_m();
    let (hl, hw) = (len * 0.5, (len * 0.16).max(0.03));
    let (fx, fy) = (heading.x, heading.y);
    let (sx, sy) = (-fy, fx);
    let mut push = MapVec2::new(0.0, 0.0);
    let mut deepest = 0.0f32;
    for (a, s) in [(1.0f32, 0.0f32), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0), (0.6, 0.8), (0.6, -0.8), (-0.6, 0.8), (-0.6, -0.8)] {
        let q = MapVec2::new(pos.x + fx * hl * a + sx * hw * s, pos.y + fy * hl * a + sy * hw * s);
        // Inside a building's walls (unless the body is indoors in it).
        if let Some(bi) = w.building_at(q) {
            if w.building_at(pos) != Some(bi) && feet < sim::map::roof_height(&w.map().buildings[bi as usize], q) - 0.05 {
                if let Some((_, edge)) = w.walls_near(q, 3.0).filter(|(k, _)| *k == bi).min_by(|x, y| ((x.1.x - q.x).hypot(x.1.y - q.y)).total_cmp(&(y.1.x - q.x).hypot(y.1.y - q.y))) {
                    let d = (edge.x - q.x).hypot(edge.y - q.y) + 0.01;
                    if d > deepest {
                        deepest = d;
                        let l = d.max(1e-4);
                        push = MapVec2::new((edge.x - q.x) / l * d, (edge.y - q.y) / l * d);
                    }
                }
            }
        }
        // Inside a solid fence or wall body (not a hedge: an animal pushes into a hedge), below its top.
        for (fi, on) in w.fences_near(q, 0.2) {
            let f = w.fence(fi);
            if f.material == sim::map::FenceMaterial::Hedge || feet >= f.height - 0.05 || w.opening_at(q).is_some() {
                continue;
            }
            let half = if matches!(f.material, sim::map::FenceMaterial::Brick | sim::map::FenceMaterial::Stone) { 0.12 } else { 0.04 };
            let d = (q.x - on.x).hypot(q.y - on.y);
            // Which side the body's centre is on: push the sample back to that side.
            let (cx, cy) = (pos.x - on.x, pos.y - on.y);
            let (nx, ny) = if d > 1e-4 { ((q.x - on.x) / d, (q.y - on.y) / d) } else { (cx, cy) };
            let same_side = nx * cx + ny * cy >= 0.0;
            let depth = if same_side { half - d } else { half + d };
            if depth > 0.0 && depth > deepest {
                deepest = depth;
                let (ux, uy) = { let l = cx.hypot(cy).max(1e-4); (cx / l, cy / l) };
                let _ = (nx, ny);
                push = MapVec2::new(ux * depth, uy * depth);
            }
        }
    }
    let m = push.x.hypot(push.y);
    if m > hl {
        MapVec2::new(push.x / m * hl, push.y / m * hl)
    } else {
        push
    }
}

/// Warn (to stderr) when the animal's feet are below the surface under it. The count is printed on exit. The surface
/// is the traversal world's: the map's surface height, except where a hole or gap this body fits through cuts a fence.
fn check_feet(driver: Res<Driver>, mut below: ResMut<BelowSurface>, q: Query<(&Transform, &SandboxPlayer)>) {
    let Ok((t, p)) = q.single() else { return };
    if matches!(driver.body.mode, traverse::Mode::Climbing { .. }) {
        return; // going up a trunk the feet are below the canopy they are heading for
    }
    let surface = driver.world.stand_height(driver.traits(), p.pos, t.translation.y);
    if t.translation.y < surface - 1e-3 {
        below.frames += 1;
        if below.frames <= 5 {
            eprintln!(
                "urban_life: warning: feet below surface at {:.2}, {:.2}: feet {:.3} m, surface {:.3} m",
                p.pos.x, p.pos.y, t.translation.y, surface
            );
        }
    }
}

fn report_below_surface(mut exits: MessageReader<AppExit>, below: Res<BelowSurface>) {
    if exits.read().next().is_some() {
        println!("sandbox: below-surface warnings: {}", below.frames);
    }
}

/// On exit: what the run did, and whether the camera ever sat inside a building or roof.
fn report_run(mut exits: MessageReader<AppExit>, driver: Option<Res<Driver>>, audit: Res<CameraAudit>) {
    if exits.read().next().is_some() {
        if let Some(d) = driver {
            println!("sandbox: run summary: {}", Script::summary(&d));
        }
        println!(
            "sandbox: camera inside a building or roof: {} of {} frames ({} within 10 cm of a wall, {} inside a hedge, fence, shrub, car, prop or tree, {} frames pulled in, turned or lifted to stay out)",
            audit.inside, audit.frames, audit.close, audit.in_scenery, audit.adjusted
        );
    }
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn camera(
    keys: Res<ButtonInput<KeyCode>>,
    mouse: Res<ButtonInput<MouseButton>>,
    motion: Res<AccumulatedMouseMotion>,
    scroll: Res<AccumulatedMouseScroll>,
    time: Res<Time>,
    mut view: ResMut<SandboxView>,
    settings: Res<Settings>,
    driver: Res<Driver>,
    script: Option<Res<ScriptRun>>,
    dev: Option<Res<crate::devlevel::DevWorld>>,
    probe: Option<Res<ProbeRun>>,
    mut audit: ResMut<CameraAudit>,
    mut player: Query<(&Transform, &SandboxPlayer, &mut Visibility), Without<FollowCamera>>,
    mut cam: Query<(&mut Transform, &mut Projection), With<FollowCamera>>,
    mut last: Local<Option<CamMode>>,
    mut placed: Local<bool>,
) {
    let (Ok((p, sp, mut model_vis)), Ok((mut t, mut proj))) = (player.single_mut(), cam.single_mut()) else { return };
    let p = *p;
    let dt = time.delta_secs();
    let look = mouse.pressed(MouseButton::Right);
    // Over a roof the camera may not end up inside the building or under the roof it looks across.
    let target = p.translation + Vec3::Y * view.eye;
    let stay_out = |at: Vec3| drive::clear_camera(&driver.world, target, at);
    if !*placed {
        // First frame: stand behind the animal, whichever camera mode is on.
        *t = follow_pose(&view, p.translation);
        t.translation = stay_out(t.translation);
        *placed = true;
    }
    let entered = *last != Some(view.mode);
    *last = Some(view.mode);
    // The animal's own model would fill a first-person view.
    let want_vis = if view.mode == CamMode::First { Visibility::Hidden } else { Visibility::Inherited };
    if *model_vis != want_vis {
        *model_vis = want_vis;
    }
    if let Projection::Perspective(pp) = proj.as_mut() {
        let fov = if view.mode == CamMode::First { FP_FOV } else { FOLLOW_FOV };
        if pp.fov != fov {
            pp.fov = fov;
        }
    }
    // A script (or probe) is steering: the view follows the animal's heading instead of the keys.
    let steered = script.as_ref().map_or(false, |s| !s.script.finished) || probe.as_ref().map_or(false, |p| !p.probe.finished()) || dev.as_ref().is_some_and(|d| d.script.as_ref().is_some_and(|s| !s.finished()));
    let heading_yaw = yaw_for_heading(sp.heading);
    match view.mode {
        CamMode::Free => {
            if entered {
                // Start the fly-through high above and behind the animal, looking down at it, and at least
                // FREE_ROOF_CLEAR_M above every roof near that spot: from roof height in a side yard the frame is two
                // walls. If the spot is still inside a building or roof, rise straight up until clear (pulling in
                // toward the animal would wedge the camera in the same slot).
                let mut at = free_start_pose(view.yaw, p.translation).translation;
                at.y = at.y.max(roofs_near(driver.world.map(), MapVec2::new(at.x, -at.z), FREE_ROOF_RADIUS_M) + FREE_ROOF_CLEAR_M);
                for _ in 0..60 {
                    if !drive::inside_building(&driver.world, at) {
                        break;
                    }
                    at.y += 1.0;
                }
                *t = Transform::from_translation(at).looking_at(p.translation, Vec3::Y);
            }
            let (mut yaw, mut pitch, _) = t.rotation.to_euler(EulerRot::YXZ);
            if look {
                yaw -= motion.delta.x * 0.003;
                pitch = (pitch - motion.delta.y * 0.003).clamp(-1.5, 1.5);
            }
            t.rotation = Quat::from_euler(EulerRot::YXZ, yaw, pitch, 0.0);
            let axis = |pos: KeyCode, neg: KeyCode| keys.pressed(pos) as i32 as f32 - keys.pressed(neg) as i32 as f32;
            let fast = if keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]) { 4.0 } else { 1.0 };
            let step = Vec3::new(axis(KeyCode::KeyD, KeyCode::KeyA), axis(KeyCode::Space, KeyCode::ControlLeft), -axis(KeyCode::KeyW, KeyCode::KeyS));
            let moved = t.rotation * Vec3::new(step.x, 0.0, step.z) + Vec3::Y * step.y;
            t.translation += moved * FREE_SPEED * fast * dt;
            t.translation.y = t.translation.y.max(0.1);
            return;
        }
        CamMode::First => {
            let climbing = matches!(driver.body.mode, traverse::Mode::Climbing { .. });
            if steered {
                let k = if entered { 1.0 } else { 1.0 - (-FP_TURN_RATE * dt).exp() };
                view.yaw = ease_angle(view.yaw, heading_yaw, k);
                let want_pitch = if climbing { FP_CLIMB_PITCH } else { -0.08 };
                view.look_pitch += (want_pitch - view.look_pitch) * (1.0 - (-4.0 * dt).exp());
            } else {
                view.yaw += (keys.pressed(KeyCode::KeyQ) as i32 - keys.pressed(KeyCode::KeyE) as i32) as f32 * 1.8 * dt;
                if look {
                    view.yaw -= motion.delta.x * 0.004;
                    view.look_pitch = (view.look_pitch - motion.delta.y * 0.004).clamp(-1.3, 1.3);
                }
            }
            let len = driver.me().traits.length_m();
            let eye_h = (len * FP_EYE_SHARE).clamp(0.05, 0.9);
            let fwd = Vec3::new(-view.yaw.sin(), 0.0, -view.yaw.cos());
            let body = p.translation + Vec3::Y * eye_h;
            let head = body + fwd * len * FP_AHEAD_SHARE;
            // Nose against a wall: keep the eyes on this side of it.
            let blocked = drive::with_open(&driver.world, body, || drive::inside_building(&driver.world, head));
            t.translation = if blocked { drive::clear_camera(&driver.world, body, head) } else { head };
            t.rotation = Quat::from_euler(EulerRot::YXZ, view.yaw, view.look_pitch, 0.0);
            audit.frames += 1;
            if drive::with_open(&driver.world, body, || drive::inside_building(&driver.world, t.translation)) {
                audit.inside += 1;
            }
            return;
        }
        CamMode::Third => {}
    }
    if settings.stress > 0 {
        // A stress run turns the view slowly, so level-of-detail changes happen while it is measured.
        view.yaw += 0.35 * dt;
    }
    // A route run swings the camera round behind the animal as it turns (only while it moves, so a stop does not spin it).
    if steered && matches!(settings.script.as_deref(), Some("route" | "explore")) && sp.speed > 0.2 {
        view.yaw = ease_angle(view.yaw, heading_yaw, 1.0 - (-CHASE_TURN_RATE * dt).exp());
    }
    view.yaw += (keys.pressed(KeyCode::KeyE) as i32 - keys.pressed(KeyCode::KeyQ) as i32) as f32 * 1.8 * dt;
    if look {
        view.yaw -= motion.delta.x * 0.005;
        view.pitch = (view.pitch + motion.delta.y * 0.004).clamp(0.02, view.max_pitch);
    }
    view.distance = (view.distance - scroll.delta.y * 0.5).clamp(MIN_DISTANCE, view.max_distance);
    let orbit = follow_pose(&view, p.translation).translation;
    let want = stay_out(orbit);
    // Ease toward the spot so small stutters do not shake the view (turning round the animal, never cutting through
    // it), then keep the eased spot out of buildings too. Coming back from first person or the fly camera, jump there.
    let k = if entered { 1.0 } else { 1.0 - (-14.0 * dt).exp() };
    let eased = target + drive::ease_offset(t.translation - target, want - target, k);
    t.translation = stay_out(eased);
    t.look_at(target, Vec3::Y);
    audit.frames += 1;
    if want != orbit || t.translation != eased {
        audit.adjusted += 1;
    }
    if let Some((a, b)) = std::env::var("UL_CAM_TRACE").ok().and_then(|v| v.split_once(',').and_then(|(a, b)| Some((a.parse::<u32>().ok()?, b.parse::<u32>().ok()?)))) {
        if (a..b).contains(&audit.frames) && audit.frames % 5 == 0 {
            let xy = MapVec2::new(t.translation.x, -t.translation.z);
            let fs: Vec<String> = driver.world.fences_near(xy, 1.0).map(|(fi, on)| format!("{:?} h{:.1} d{:.2}", driver.world.fence(fi).material, driver.world.fence(fi).height, (on.x - xy.x).hypot(on.y - xy.y))).collect();
            eprintln!("cam-trace {}: cam ({:.2},{:.2},{:.2}) target ({:.2},{:.2},{:.2}) want ({:.2},{:.2},{:.2}) fences {:?}", audit.frames, xy.x, xy.y, t.translation.y, target.x, -target.z, target.y, want.x, -want.z, want.y, fs);
        }
    }
    let (inside, close) = drive::with_open(&driver.world, target, || {
        (drive::inside_building(&driver.world, t.translation), drive::near_wall(&driver.world, t.translation, drive::CAM_CLEARANCE * 0.5))
    });
    if inside {
        audit.inside += 1;
        if audit.inside % 20 == 1 && std::env::var("UL_CAM_DEBUG").is_ok() {
            let bs: Vec<u32> = driver.world.buildings_near(MapVec2::new(t.translation.x, -t.translation.z)).collect();
            eprintln!("cam-debug: inside at ({:.1},{:.1},{:.1}) target ({:.1},{:.1},{:.1}) want ({:.1},{:.1},{:.1}) mode {:?} buildings {:?}", t.translation.x, -t.translation.z, t.translation.y, target.x, -target.z, target.y, want.x, -want.z, want.y, driver.body.mode, bs);
        }
    }
    if close {
        audit.close += 1;
    }
    if drive::inside_scenery(&driver.world, t.translation, target) {
        audit.in_scenery += 1;
        if audit.in_scenery % 10 == 1 && std::env::var("UL_CAM_DEBUG").is_ok() {
            let xy = MapVec2::new(t.translation.x, -t.translation.z);
            let fs: Vec<(u32, String)> = driver.world.fences_near(xy, 0.5).map(|(fi, _)| (fi, format!("{:?} h {:.1}", driver.world.fence(fi).material, driver.world.fence(fi).height))).collect();
            eprintln!("cam-debug: in scenery at ({:.2},{:.2},{:.2}) target ({:.2},{:.2},{:.2}) fences {:?} surface {:?}", xy.x, xy.y, t.translation.y, target.x, -target.z, target.y, fs, driver.world.map().surface_at(xy).kind);
        }
    }
}

/// The free camera starts this far above the highest roof or tree top within [`FREE_ROOF_RADIUS_M`] of its spot, metres.
const FREE_ROOF_CLEAR_M: f32 = 6.0;
const FREE_ROOF_RADIUS_M: f32 = 10.0;

/// Height of the highest roof top (wall height plus roof rise) of any building within `r` of `p` (by its bounding
/// box), or of any tree whose crown reaches within `r`; 0 when there is none.
fn roofs_near(map: &MapData, p: MapVec2, r: f32) -> f32 {
    let roofs = map
        .buildings
        .iter()
        .filter(|b| {
            let (lo, hi) = sim::map::bbox(&b.footprint);
            p.x >= lo.x - r && p.x <= hi.x + r && p.y >= lo.y - r && p.y <= hi.y + r
        })
        .map(|b| b.height + b.roof.rise_m);
    let trees = map.trees.iter().filter_map(|t| {
        let at = map.props.get(t.prop as usize)?.pos;
        ((at.x - p.x).hypot(at.y - p.y) <= r + t.crown_radius_m).then_some(t.height_m)
    });
    roofs.chain(trees).fold(0.0, f32::max)
}

/// The free camera's starting pose:`FREE_START_BACK` behind the animal (on the follow camera's
/// side, `yaw`) and `FREE_START_UP` above it, looking at it.
fn free_start_pose(yaw: f32, animal: Vec3) -> Transform {
    let at = animal + Vec3::new(yaw.sin(), 0.0, yaw.cos()) * FREE_START_BACK + Vec3::Y * FREE_START_UP;
    Transform::from_translation(at).looking_at(animal, Vec3::Y)
}

/// Draw the inside of the building the animal is in (see `indoor.rs`), with the map's own material.
fn show_indoors(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    map: Res<SandboxMap>,
    mut shown: ResMut<crate::indoor::IndoorShown>,
    player: Query<&SandboxPlayer>,
    mats: Query<(&engine::StyleRole, &MeshMaterial3d<StandardMaterial>), With<crate::scene::StaticMap>>,
) {
    let Ok(p) = player.single() else { return };
    let Some(mat) = mats.iter().find(|(r, _)| r.0 == engine::MatRole::Map).map(|(_, m)| m.0.clone()) else { return };
    crate::indoor::update_indoor(&mut commands, &mut meshes, mat, &mut shown, &map.0, p.pos, p.feet);
}

/// The follow camera's pose: orbiting the animal's head at `yaw`, `pitch` and `distance`.
fn follow_pose(view: &SandboxView, animal: Vec3) -> Transform {
    let target = animal + Vec3::Y * view.eye;
    let offset =
        Vec3::new(view.yaw.sin() * view.pitch.cos(), view.pitch.sin(), view.yaw.cos() * view.pitch.cos()) * view.distance;
    let mut at = target + offset;
    at.y = at.y.max(animal.y.min(0.0) + 0.15);
    Transform::from_translation(at).looking_at(target, Vec3::Y)
}

const FREE_CAM_BANNER: &str = "FREE CAMERA  -  WASD fly, Space/Ctrl up/down, F returns, C cycles";

/// The debug overlay's text: frames per second, the animal's map position, the map size and the
/// camera mode (with the free camera's height, so a fly-over is obvious).
pub fn overlay_text(fps: f32, pos: MapVec2, map: &MapData, species: Species, free_cam: Option<Vec3>) -> String {
    let cam = match free_cam {
        Some(c) => format!("camera FREE, {:.1} m up", c.y),
        None => "camera follow".to_string(),
    };
    format!(
        "{}  {:.0} fps\npos {:.1}, {:.1} m\nmap {:.0} x {:.0} m ({})\n{cam}",
        species.data_id(),
        fps,
        pos.x,
        pos.y,
        map.width,
        map.height,
        map.name
    )
}

/// The overlay's second half: the body's numbers and the last few log lines.
pub fn detail_text(d: &Driver) -> String {
    let t = d.traits();
    let mut s = format!(
        "{} | {:.1} kg, squeeze {:.1} cm, take-off {:.2} m/s, run {:.1} m/s, hop-up {:.2} m\nmode {:?}, place {}, z {:.2} m",
        d.me().who.name,
        t.mass_kg,
        t.squeeze_cm,
        t.take_off_ms,
        t.run_ms,
        t.hop_up_m(),
        d.body.mode,
        d.place.name(),
        d.body.pos.z
    );
    for l in d.log.iter().rev().take(6).rev() {
        s.push('\n');
        s.push_str(l);
    }
    s
}

/// The panel's lines: "Pip | grey squirrel | roof 0", the last verdict while it is fresh, the reach legend.
pub fn who_line(d: &Driver) -> String {
    format!("{}  |  {}  |  {}", d.me().who.name, d.me().who.species.replace('_', " "), d.place.name())
}

#[allow(clippy::type_complexity)]
fn update_hud(
    driver: Res<Driver>,
    view: Res<SandboxView>,
    reach: Res<crate::reach_view::ReachState>,
    script: Option<Res<ScriptRun>>,
    settings: Res<Settings>,
    mut lines: Query<(&HudLine, &mut Text, &mut TextColor)>,
) {
    for (line, mut text, mut colour) in &mut lines {
        match line {
            HudLine::Who => text.0 = who_line(&driver),
            HudLine::Verdict => {
                let fresh = driver.shown.as_ref().filter(|s| driver.clock - s.at <= drive::VERDICT_SHOWN_S);
                text.0 = fresh.map_or(String::new(), |s| s.text.clone());
                colour.0 = if fresh.map_or(true, |s| s.allowed) { Color::srgb(0.6, 0.95, 0.6) } else { WARN };
            }
            HudLine::Legend => {
                text.0 = match (&script, reach.on) {
                    (Some(s), _) if !s.script.finished => {
                        format!("script: {}", s.script.leg().map_or("done", |l| l.stage))
                    }
                    (_, true) => format!("reach view: blue = {} can get there, red = cannot", driver.me().who.name),
                    _ => crate::indoor::store_line(driver.world.map(), driver.pos(), driver.body.pos.z, settings.hour.unwrap_or(crate::lighting::DEFAULT_HOUR)).unwrap_or_default(),
                }
            }
            HudLine::Keys => {
                let want = format!("{KEYS_LINE}  C camera: {}", view.mode.label());
                if text.0 != want {
                    text.0 = want;
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn update_overlay(
    time: Res<Time<Real>>,
    view: Res<SandboxView>,
    map: Res<SandboxMap>,
    settings: Res<Settings>,
    driver: Res<Driver>,
    player: Query<&SandboxPlayer>,
    cam: Query<&Transform, With<FollowCamera>>,
    mut banner: Query<&mut Visibility, (With<FreeCamBanner>, Without<DebugOverlay>)>,
    mut root: Query<(&mut Visibility, &Children), With<DebugOverlay>>,
    mut texts: Query<&mut Text>,
    mut fps: Local<f32>,
) {
    if let Ok(mut v) = banner.single_mut() {
        *v = if view.free_cam() { Visibility::Inherited } else { Visibility::Hidden };
    }
    let (Ok((mut vis, kids)), Ok(p)) = (root.single_mut(), player.single()) else { return };
    *vis = if view.debug { Visibility::Inherited } else { Visibility::Hidden };
    if !view.debug {
        return;
    }
    let inst = 1.0 / time.delta_secs().max(1e-4);
    *fps = if *fps == 0.0 { inst } else { *fps + (inst - *fps) * 0.1 };
    let species = Species::ALL.into_iter().find(|s| s.data_id() == driver.me().who.species).unwrap_or(settings.species);
    for kid in kids.iter() {
        if let Ok(mut t) = texts.get_mut(kid) {
            let free = view.free_cam().then(|| cam.single().map(|c| c.translation).unwrap_or(Vec3::ZERO));
            t.0 = format!("{}\n{}\ncamera mode: {}", overlay_text(*fps, p.pos, &map.0, species, free), detail_text(&driver), view.mode.label());
        }
    }
}

/// `--shot-on PLACE[@N]:FILE.png`: a picture once the animal has rested on that kind of place for a moment, the
/// Nth time it got there (default the first).
fn shot_on_place(settings: Res<Settings>, time: Res<Time>, driver: Res<Driver>, mut commands: Commands, mut state: Local<Vec<ShotState>>) {
    if settings.shots_on.is_empty() {
        return;
    }
    state.resize(settings.shots_on.len(), ShotState::default());
    let here = driver.place;
    let resting = driver.body.mode == traverse::Mode::Ground;
    for (i, (spec, path)) in settings.shots_on.iter().enumerate() {
        let (kind, nth) = spec.split_once('@').map_or((spec.as_str(), 1), |(k, n)| (k, n.parse().unwrap_or(1)));
        let on = match kind {
            "ground" => here == Place::Ground,
            "fence" => here == Place::Fence,
            "roof" => matches!(here, Place::Roof(_)),
            _ => here == Place::Tree,
        } && resting;
        let s = &mut state[i];
        if s.done {
            continue;
        }
        if on && !s.was_on {
            s.entries += 1;
            s.dwell = 0.0;
        }
        s.was_on = on;
        if on && s.entries == nth {
            s.dwell += time.delta_secs();
        }
        if s.dwell >= PLACE_SHOT_DWELL_S {
            s.done = true;
            println!("sandbox: picture {} on {} at t={:.2}", path.display(), here.name(), driver.clock);
            commands
                .spawn(bevy::render::view::screenshot::Screenshot::primary_window())
                .observe(bevy::render::view::screenshot::save_to_disk(path.clone()));
        }
    }
}

#[derive(Clone, Copy, Default)]
struct ShotState {
    done: bool,
    was_on: bool,
    entries: u32,
    dwell: f32,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::Locomotion;

    /// The sandbox app exactly as [`run`] builds it (through [`configure`]), with headless stand-ins
    /// for `DefaultPlugins`, after `frames` updates.
    fn app(species: Species, free_cam: bool, frames: usize) -> App {
        app_cam(species, if free_cam { CamMode::Free } else { CamMode::Third }, frames)
    }

    fn app_cam(species: Species, cam: CamMode, frames: usize) -> App {
        let mut s = Settings::test_defaults();
        s.sandbox = true;
        s.species = species;
        s.cam = cam;
        s.debug = true;
        let mut map = sim::map::test_map();
        map.build_index();
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default(), bevy::input::InputPlugin))
            .init_asset::<Mesh>()
            .init_asset::<Image>()
            .init_asset::<StandardMaterial>();
        configure(&mut app, map, s);
        for _ in 0..frames {
            app.update();
        }
        app
    }

    /// The sandbox runs no sim and none of the main game's plugins, and after running for a while its
    /// world holds the map, one camera and exactly one creature (the player's animal): no humans,
    /// pets, crew, cars or survival state.
    #[test]
    fn sandbox_spawns_only_the_players_animal() {
        let mut app = app(Species::Fox, false, 10);
        macro_rules! not_added {
            ($($p:ty),* $(,)?) => {$(
                assert!(!app.is_plugin_added::<$p>(), "the sandbox must not add {}", stringify!($p));
            )*};
        }
        not_added!(
            crate::session::SessionPlugin,
            crate::knowledge::KnowledgePlugin,
            crate::camera::CameraPlugin,
            crate::input::InputPlugin,
            crate::scene::ScenePlugin,
            crate::animal::AnimalPlugin,
            crate::gallery::GalleryPlugin,
            crate::shots::ShotsPlugin,
            crate::ui::UiPlugin,
            crate::ui::humans::HumansPlugin,
            crate::ui::survival::SurvivalUiPlugin,
            crate::ui::crew::CrewUiPlugin,
            crate::feel::FeelPlugin,
            crate::audio::AudioFeelPlugin,
        );
        assert!(app.is_plugin_added::<SandboxPlugin>());
        let w = app.world_mut();
        assert!(w.get_resource::<crate::session::Session>().is_none(), "the sandbox must not run a sim session");
        assert!(w.get_resource::<crate::ui::humans::StagedTells>().is_none());
        let creatures: Vec<String> = w
            .query_filtered::<&Name, With<Locomotion>>()
            .iter(w)
            .map(|n| n.as_str().to_string())
            .collect();
        assert_eq!(creatures, vec!["player animal".to_string()]);
        assert_eq!(w.query::<&SandboxPlayer>().iter(w).count(), 1);
        assert_eq!(w.query::<&FollowCamera>().iter(w).count(), 1);
        // Nothing is named like a person, pet, crew member or vehicle.
        let banned = ["human", "person", "dog", "cat", "pet", "crew", "car", "vehicle"];
        for n in w.query::<&Name>().iter(w) {
            let n = n.as_str().to_lowercase();
            assert!(!banned.iter().any(|b| n.contains(b)), "unexpected entity '{n}'");
        }
    }

    /// `--cam first` puts the camera at the animal's eyes (low, a little ahead of its body, looking level), widens the
    /// lens and hides the animal's own model; third person shows the model.
    #[test]
    fn first_person_sits_at_the_eyes_and_hides_the_model() {
        for mode in [CamMode::First, CamMode::Third] {
            let mut app = app_cam(Species::Fox, mode, 3);
            let w = app.world_mut();
            let (animal, vis) = w.query_filtered::<(&Transform, &Visibility), With<SandboxPlayer>>().single(w).map(|(t, v)| (t.translation, *v)).unwrap();
            let (cam, proj) = w.query_filtered::<(&Transform, &Projection), With<FollowCamera>>().single(w).map(|(t, p)| (*t, p.clone())).unwrap();
            let len = w.resource::<Driver>().me().traits.length_m();
            let Projection::Perspective(pp) = proj else { panic!("perspective camera") };
            if mode == CamMode::First {
                let up = cam.translation.y - animal.y;
                assert!((up - len * FP_EYE_SHARE).abs() < 0.05, "eyes {up} m up for a {len} m fox");
                let flat = Vec2::new(cam.translation.x - animal.x, cam.translation.z - animal.z).length();
                assert!(flat <= len * FP_AHEAD_SHARE + 0.01, "eyes {flat} m from the body");
                assert!(cam.forward().y.abs() < 0.2, "first person looks about level, not {:?}", cam.forward());
                assert_eq!(vis, Visibility::Hidden);
                assert_eq!(pp.fov, FP_FOV);
            } else {
                assert_eq!(vis, Visibility::Inherited);
                assert_eq!(pp.fov, FOLLOW_FOV);
            }
        }
    }

    /// C cycles third -> first -> free -> third; F jumps to the free camera and back to the camera it left.
    #[test]
    fn c_cycles_the_three_cameras_and_f_returns_to_the_last_one() {
        let mut v = SandboxView { yaw: 0.0, pitch: 0.2, distance: 3.0, max_distance: 40.0, max_pitch: 1.3, eye: 0.4, mode: CamMode::Third, ground_mode: CamMode::Third, look_pitch: 0.0, debug: false };
        let mut seen = vec![v.mode];
        for _ in 0..3 {
            let m = v.mode.next();
            v.set_mode(m);
            seen.push(v.mode);
        }
        assert_eq!(seen, vec![CamMode::Third, CamMode::First, CamMode::Free, CamMode::Third]);
        v.set_mode(CamMode::First);
        v.set_mode(CamMode::Free);
        assert_eq!(v.ground_mode, CamMode::First, "F from the free camera goes back to first person");
        for (s, m) in [("third", CamMode::Third), ("1st", CamMode::First), ("FREE", CamMode::Free)] {
            assert_eq!(CamMode::parse(s), Some(m));
        }
        assert_eq!(CamMode::parse("orbit"), None);
        // The heading <-> yaw convention the first-person and chase cameras use: yaw 0 looks north, east is -pi/2.
        assert!(yaw_for_heading(MapVec2::new(0.0, 1.0)).abs() < 1e-6);
        assert!((yaw_for_heading(MapVec2::new(1.0, 0.0)) + std::f32::consts::FRAC_PI_2).abs() < 1e-6);
        assert!((ease_angle(3.0, -3.0, 0.5) - (3.0 + (std::f32::consts::TAU - 6.0) * 0.5)).abs() < 1e-5, "eases the short way round");
    }

    /// `--free-cam` lifts the camera into a fly-over well above the follow orbit and shows the banner;
    /// without it the camera orbits close to the animal and the banner is hidden.
    #[test]
    fn free_cam_flies_above_and_shows_banner() {
        for free in [false, true] {
            let mut app = app(Species::Fox, free, 3);
            let w = app.world_mut();
            let animal = w.query_filtered::<&Transform, With<SandboxPlayer>>().single(w).unwrap().translation;
            let cam = w.query_filtered::<&Transform, With<FollowCamera>>().single(w).unwrap().translation;
            let banner = *w.query_filtered::<&Visibility, With<FreeCamBanner>>().single(w).unwrap();
            let up = cam.y - animal.y;
            if free {
                assert!(up >= FREE_START_UP - 0.5, "free camera is {up} m up");
                let map = w.resource::<SandboxMap>();
                let roofs = roofs_near(&map.0, MapVec2::new(cam.x, -cam.z), FREE_ROOF_RADIUS_M);
                let want = (animal.y + FREE_START_UP).max(roofs + FREE_ROOF_CLEAR_M);
                assert!(cam.y >= want - 0.05, "free camera at {} m, roofs near it {roofs} m: it should start at {want} m or higher", cam.y);
                assert_eq!(banner, Visibility::Inherited);
            } else {
                assert!(up < 3.0, "follow camera is {up} m up");
                assert_eq!(banner, Visibility::Hidden);
            }
        }
    }

    #[test]
    fn controller_moves_and_is_stopped_by_walls_and_bounds() {
        let map = sim::map::test_map();
        let start = map.spawn;
        assert!(!map.is_blocked(start));
        // A step in the open moves the right distance.
        let open = (0..8)
            .map(|k| k as f32 * std::f32::consts::FRAC_PI_4)
            .map(|a| MapVec2::new(a.cos(), a.sin()))
            .find(|d| step_controller(&map, start, *d, 2.5, 0.1) != start)
            .expect("some direction is open from the spawn");
        let moved = step_controller(&map, start, open, 2.5, 0.1);
        let d = ((moved.x - start.x).powi(2) + (moved.y - start.y).powi(2)).sqrt();
        assert!((d - 0.25).abs() < 1e-3, "moved {d}");
        // No input, no motion; walking off the map is refused; a long walk never ends inside a wall.
        assert_eq!(step_controller(&map, start, MapVec2::new(0.0, 0.0), 2.5, 0.1), start);
        let edge = MapVec2::new(0.3, 0.3);
        assert_eq!(step_controller(&map, edge, MapVec2::new(-1.0, -1.0), 5.0, 1.0), edge);
        let mut p = start;
        for i in 0..4000 {
            let a = i as f32 * 0.01;
            p = step_controller(&map, p, MapVec2::new(a.cos(), a.sin()), 5.0, 0.05);
            assert!(!map.is_blocked(p), "inside a wall at {p:?}");
        }
    }

    /// The same app as [`app`], over the sandbox course, one fixed 1/60 s frame per update, running `--script course`
    /// for the individual `animal`; `presses` are `--press` keys.
    fn scripted_app(animal: &str, frames: usize, presses: &[(f32, KeyCode)]) -> App {
        let mut s = Settings::test_defaults();
        s.sandbox = true;
        s.animal = Some(animal.to_string());
        s.script = Some("course".into());
        s.presses = presses.to_vec();
        let (map, course) = traverse::course::course_map();
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default(), bevy::input::InputPlugin))
            .init_asset::<Mesh>()
            .init_asset::<Image>()
            .init_asset::<StandardMaterial>()
            .insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(std::time::Duration::from_secs_f32(TICK)));
        let mut map = map;
        map.build_index();
        configure(&mut app, map, s);
        app.insert_resource(SandboxCourse(course));
        for _ in 0..frames {
            app.update();
        }
        app
    }

    /// The scripted run for the squirrel logs each stage, and the camera never sits inside a building or roof,
    /// including while the animal is on one.
    #[test]
    fn scripted_squirrel_run_logs_transitions_and_keeps_the_camera_out_of_buildings() {
        let app = scripted_app("Pip", 60 * 45, &[]);
        let log = app.world().resource::<Driver>().log.join("
");
        for want in ["transition ground -> fence", "-> tree", "alley jump:", "transition roof", "gait run -> sneak"] {
            assert!(log.contains(want), "missing '{want}' in
{log}");
        }
        let audit = *app.world().resource::<CameraAudit>();
        assert!(audit.frames > 1000, "{audit:?}");
        assert_eq!(audit.inside, 0, "{audit:?}");
        assert_eq!(audit.close, 0, "{audit:?}");
        assert!(app.world().resource::<ScriptRun>().script.finished);
    }

    /// The same script with the fat raccoon is refused the squeeze and the jump; Tab (a scripted key press) switches
    /// the roster and the model with it.
    #[test]
    fn fat_raccoon_is_refused_and_tab_switches_the_roster() {
        let mut app = scripted_app("Biscuit", 60 * 45, &[(35.0, KeyCode::Tab)]);
        let d = app.world().resource::<Driver>();
        let log = d.log.join("
");
        assert!(log.contains("refused squeeze"), "{log}");
        assert!(log.contains("refused alley jump"), "{log}");
        assert!(log.contains("roster switch: Biscuit -> Pip"), "{log}");
        assert_eq!(d.me().who.name, "Pip");
        assert_eq!(app.world().resource::<CameraAudit>().inside, 0);
        let w = app.world_mut();
        let shown: Vec<usize> = w.query::<&SandboxPlayer>().iter(w).map(|p| p.who).collect();
        assert_eq!(shown, vec![1], "one model, and it is Pip's");
    }

    /// The camera stays out of a roof even when the orbit would put it under the roof's edge.
    #[test]
    fn camera_is_lifted_over_a_roof_it_would_sink_into() {
        let (map, course) = traverse::course::course_map();
        let w = traverse::World3D::build(&map);
        let on_roof = to_bevy(course.at(4.0, 2.5), 3.0) + Vec3::Y * 0.3;
        // Behind and below: inside garage A.
        let inside = to_bevy(course.at(4.0, 2.5), 1.0);
        assert!(drive::inside_building(&w, inside));
        let cam = drive::clear_camera(&w, on_roof, inside);
        assert!(!drive::inside_building(&w, cam), "{cam:?}");
        assert!(cam.y >= 3.0, "{cam:?}"); // lifted to the roof
    }

    /// Every pitched roof's overhang is inside (between the eave and the roof surface) though it is outside the
    /// walls, and so are the chimneys; the push-out clears them all. This is where the raccoon run's camera sat
    /// for 7 frames (garage 9's eave, by the tree) when only the wall footprint was tested.
    #[test]
    fn roof_overhangs_and_chimneys_count_as_inside_and_are_cleared() {
        let (map, _) = traverse::course::course_map();
        let w = traverse::World3D::build(&map);
        let mut checked = 0;
        for (bi, b) in map.buildings.iter().enumerate() {
            let Some(r) = sim::map::pitched_roof(b) else { continue };
            for i in 0..4 {
                // Just inside the roof's outer edge, mid-way along each side: under the roof, outside the walls.
                let (a, c) = (r.corners[i], r.corners[(i + 1) % 4]);
                let mid = MapVec2::new((a.x + c.x) * 0.5, (a.y + c.y) * 0.5);
                let cen = MapVec2::new(r.corners.iter().map(|q| q.x).sum::<f32>() / 4.0, r.corners.iter().map(|q| q.y).sum::<f32>() / 4.0);
                let d = ((cen.x - mid.x).powi(2) + (cen.y - mid.y).powi(2)).sqrt();
                let q = MapVec2::new(mid.x + (cen.x - mid.x) * 0.15 / d, mid.y + (cen.y - mid.y) * 0.15 / d);
                assert!(!traverse::world::point_in_polygon(q, &b.footprint), "building {bi} side {i}");
                let top = r.height_at(q);
                let p = to_bevy(q, (r.eave + top) * 0.5);
                assert!(drive::inside_building(&w, p), "building {bi} side {i}: {p:?} eave {} top {top}", r.eave);
                assert!(!drive::inside_building(&w, to_bevy(q, r.eave - 0.2)), "under the eave is open air");
                let target = p + Vec3::new(0.0, 3.0, 0.0);
                let cam = drive::clear_camera(&w, target, p);
                assert!(!drive::inside_building(&w, cam), "building {bi} side {i}: {cam:?}");
                checked += 1;
            }
            for (c, size) in crate::world_mesh::roof_boxes(b, bi) {
                assert!(drive::inside_building(&w, c), "chimney of {bi}");
                let cam = drive::clear_camera(&w, c + Vec3::Y * 4.0, c);
                assert!(!drive::inside_building(&w, cam) && cam.y >= c.y + size.y * 0.5, "{cam:?}");
            }
        }
        assert!(checked >= 8, "the course has pitched roofs to check");
    }

    /// Wherever the orbit puts it round a building, the cleared camera is never inside any drawn part of it.
    #[test]
    fn cleared_camera_is_never_inside_round_any_building() {
        let (map, _) = traverse::course::course_map();
        let w = traverse::World3D::build(&map);
        let mut tried = 0;
        for b in &map.buildings {
            let (lo, hi) = sim::map::bbox(&b.footprint);
            for ix in 0..=20 {
                for iz in 0..=20 {
                    let q = MapVec2::new(lo.x - 1.0 + (hi.x - lo.x + 2.0) * ix as f32 / 20.0, lo.y - 1.0 + (hi.y - lo.y + 2.0) * iz as f32 / 20.0);
                    for k in 0..12 {
                        let desired = to_bevy(q, k as f32 * 0.6);
                        let target = to_bevy(MapVec2::new(q.x + 2.0, q.y + 1.0), b.height + 1.0);
                        let cam = drive::clear_camera(&w, target, desired);
                        assert!(!drive::inside_building(&w, cam), "{desired:?} -> {cam:?}");
                        tried += 1;
                    }
                }
            }
        }
        assert!(tried > 1000);
    }

    /// Every world material (the map's layers, the water, the lit windows, the lamp pools, the sky) was made by the
    /// active style, and nothing in the world is drawn with a material the style does not know. Switching the style
    /// re-skins them all and the ledger follows.
    #[test]
    fn every_world_material_was_created_by_the_active_style() {
        use crate::engine::{style::make_material, ActiveStyle, MatRole, StyleLedger, StyleRole};
        use crate::scene::StaticMap;

        let mut app = app(Species::Fox, false, 6);
        let check = |app: &mut App| {
            let active = app.world().resource::<ActiveStyle>().0.clone();
            let ledger_len = app.world().resource::<StyleLedger>().made.len();
            let w = app.world_mut();
            let mut roles = std::collections::BTreeSet::new();
            let mut seen = 0;
            let mut q = w.query::<(Entity, &MeshMaterial3d<StandardMaterial>, Option<&StyleRole>, Has<StaticMap>)>();
            let rows: Vec<_> = q.iter(w).map(|(e, m, r, s)| (e, m.0.clone(), r.copied(), s)).collect();
            let ledger = w.resource::<StyleLedger>();
            let mats = w.resource::<Assets<StandardMaterial>>();
            for (e, handle, role, is_static) in rows {
                let world_role = role.map_or(false, |r| r.0.is_world());
                if !(world_role || is_static) {
                    continue; // creatures and the like are the model source's business
                }
                seen += 1;
                let role = role.unwrap_or_else(|| panic!("world mesh {e:?} has no StyleRole")).0;
                let (by, made_for) = *ledger
                    .made
                    .get(&handle.id())
                    .unwrap_or_else(|| panic!("world material of {e:?} ({role:?}) was not created by a style"));
                assert_eq!(by, active.id, "{role:?} was made by '{by}', the active style is '{}'", active.id);
                assert_eq!(made_for, role, "material made for {made_for:?} is on a {role:?} mesh");
                // And it still has the shape the style gives that role (colour aside: time of day owns that for lit things).
                let want = make_material(&active, role);
                let got = mats.get(&handle).expect("the material exists");
                assert_eq!(got.perceptual_roughness, want.perceptual_roughness, "{role:?} roughness");
                assert_eq!(got.reflectance, want.reflectance, "{role:?} reflectance");
                assert_eq!(got.unlit, want.unlit, "{role:?} unlit");
                assert_eq!(got.alpha_mode, want.alpha_mode, "{role:?} alpha mode");
                assert!(got.base_color_texture.is_none() && got.normal_map_texture.is_none(), "{role:?}: the guide allows no textures");
                roles.insert(format!("{role:?}"));
            }
            assert!(seen >= 6, "only {seen} world meshes seen");
            for r in ["Map", "Sky"] {
                assert!(roles.contains(r), "no {r} material in the world: {roles:?}");
            }
            // The map's matte rule: roughness 1, no specular (the guide), but for the water.
            assert!(ledger_len >= 6);
        };
        check(&mut app);
        // A second style: every material is skinned again and the ledger names the new style.
        let next = {
            let reg = app.world().resource::<crate::engine::StyleRegistry>();
            let cur = app.world().resource::<ActiveStyle>().0.id;
            reg.next_after(cur).clone()
        };
        app.world_mut().resource_mut::<ActiveStyle>().0 = next;
        app.update();
        check(&mut app);
        let _ = MatRole::Map;
    }

    /// The default map size is the audited one, and `--size` changes it within the allowed range.
    #[test]
    fn default_size_is_the_audited_one() {
        let p = |a: &[&str]| crate::parse_args(a.iter().map(|s| s.to_string()));
        assert_eq!(DEFAULT_MAP_SIZE_M, 800.0, "update docs/sandbox/audit.md (Budget) with this");
        assert_eq!(p(&["--sandbox"]).unwrap().size, DEFAULT_MAP_SIZE_M);
        assert_eq!(p(&["--sandbox", "--size", "400"]).unwrap().size, 400.0);
        assert!(p(&["--sandbox", "--size", "100"]).is_err());
        assert!(p(&["--sandbox", "--size", "900"]).is_err());
        assert!(p(&["--size", "400"]).is_err());
    }

    #[test]
    fn overlay_shows_fps_position_and_map_size() {
        let map = sim::map::test_map();
        let t = overlay_text(59.6, MapVec2::new(12.34, 5.0), &map, Species::Raccoon, None);
        assert!(t.contains("60 fps") && t.contains("12.3, 5.0") && t.contains(&format!("{:.0} x {:.0}", map.width, map.height)));
        assert!(t.contains("camera follow"));
        let t = overlay_text(60.0, MapVec2::new(1.0, 1.0), &map, Species::Raccoon, Some(Vec3::new(0.0, 9.04, 0.0)));
        assert!(t.contains("camera FREE, 9.0 m up"), "{t}");
    }

    #[test]
    fn sandbox_flags_need_sandbox_and_exclude_sim_modes() {
        let p = |a: &[&str]| crate::parse_args(a.iter().map(|s| s.to_string()));
        let s = p(&["--sandbox", "--map", "london-hackney", "--species", "fox", "--free-cam", "--debug", "--quit-after", "5"]).unwrap();
        assert!(s.sandbox && s.cam == CamMode::Free && s.debug && !s.menu && s.quit_after == Some(5.0));
        assert!(p(&["--debug"]).is_err());
        assert!(p(&["--sandbox", "--headless"]).is_err());
        let s = p(&["--sandbox", "--cam", "first", "--cam-at", "4:free", "--cam-at", "8.5:third", "--script", "route", "--route", "10,20 30,40r;50,60"]).unwrap();
        assert_eq!(s.cam, CamMode::First);
        assert_eq!(s.cam_at, vec![(4.0, CamMode::Free), (8.5, CamMode::Third)]);
        assert_eq!(s.route.len(), 3);
        assert!(!s.route[0].run && s.route[1].run && s.route[2].at == MapVec2::new(50.0, 60.0));
        assert!(p(&["--sandbox", "--cam", "orbit"]).is_err());
        assert!(p(&["--cam", "first"]).is_err(), "--cam needs --sandbox");
        assert!(p(&["--sandbox", "--script", "route"]).is_err(), "a route needs waypoints");
        assert!(p(&["--sandbox", "--route", "1,2 3,4"]).is_err(), "waypoints need --script route");
    }
}
