//! `--sandbox`: the player's animal alone on a map. No sim and no `Session`, so there are no humans,
//! pets, other animals, cars, crew, survival, capture or death. The animal moves with a client-side
//! controller ([`step_controller`]) that only knows the map's walls and bounds, so a traversal
//! system can replace it later without touching the sim.
//!
//! Keys: WASD move (relative to the camera), Shift run, Ctrl sneak, Q/E or right-drag turn the camera,
//! wheel zooms, F toggles the free camera (WASD fly, Space/Ctrl up/down, Shift faster, right-drag
//! look; the animal stands still), F3 toggles the debug overlay (fps, position, map size), V cycles the
//! render style (see `engine/style.rs`).
//! `--free-cam` / `--debug` start with those on. `--overhead` looks straight down from `--cam-distance` metres
//! (default 90) and marks the generated routes (gates, holes, pipes, roof jumps; `route_markers.rs`).

use std::process::ExitCode;

use bevy::app::AppExit;
use bevy::input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll};
use bevy::prelude::*;
use sim::map::{MapData, Vec2 as MapVec2};
use sim::species::Species;
use sim::Gait;

use crate::camera::FollowCamera;
use crate::engine::{self, Crowd, LocoIntent, LocoState, ModelRegistry, SpawnCx};
use crate::geom::to_bevy;
use crate::models;
use crate::ui::style::{text, INK, PANEL_BG, SMALL_SIZE, TEXT_SIZE, WARN};
use crate::Settings;

/// Side of the sandbox map when `--size` is not given, metres. The largest size in 200..800 m that met the
/// budget in `docs/sandbox/audit.md` (cold load, p99 frame time, 60 s survival); `default_size_is_the_audited_one`
/// pins it.
pub const DEFAULT_MAP_SIZE_M: f32 = 800.0;

/// Radius of the animal's footprint against walls, metres.
const BODY_RADIUS: f32 = 0.15;
const MIN_DISTANCE: f32 = 1.0;
/// Furthest the camera orbits, metres; overhead mode goes much higher.
const MAX_DISTANCE: f32 = 40.0;
const OVERHEAD_MAX_DISTANCE: f32 = 400.0;
const OVERHEAD_DEFAULT_DISTANCE: f32 = 90.0;
/// Steepest follow-camera pitch (radians); overhead looks almost straight down.
const MAX_PITCH: f32 = 1.35;
const OVERHEAD_PITCH: f32 = 1.5;
/// The highest step the animal climbs without a traverse move: a door step (14 cm), kerb (14 cm) or deck (30 cm)
/// yes; a fence top or a wall no. Measured against the surface under the animal's body and its four probes.
pub const MAX_STEP_UP: f32 = 0.35;
/// Feet may hang this far above the surface (never below it).
pub const FEET_TOLERANCE_M: f32 = 0.02;
const FREE_SPEED: f32 = 6.0;
/// Where the free camera starts: this far behind the animal and this high, looking down at it, so
/// switching it on visibly lifts the view off the follow orbit into a fly-over.
const FREE_START_BACK: f32 = 7.0;
const FREE_START_UP: f32 = 9.0;

/// The map the animal walks on.
#[derive(Resource)]
pub struct SandboxMap(pub MapData);

/// The client-side body: map position, facing and how fast it is moving.
#[derive(Component)]
pub struct SandboxPlayer {
    pub pos: MapVec2,
    pub heading: MapVec2,
    pub speed: f32,
    pub gait: Gait,
    stride: f32,
    /// Height of the feet above the world datum: the surface under the animal, held up (never below it) while a
    /// step down eases.
    pub feet: f32,
}

/// Frames in which the feet were below the surface (sim::map::surface_height); a run should end with none.
#[derive(Resource, Default)]
pub struct BelowSurface {
    pub frames: u32,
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
    pub free_cam: bool,
    pub debug: bool,
}

#[derive(Component)]
struct DebugOverlay;

/// The "FREE CAMERA" banner, shown whenever the free camera is on (with or without the overlay).
#[derive(Component)]
struct FreeCamBanner;

/// Move from `pos` by `dir * speed * dt` (`dir` need not be unit length). Each axis is tried on its
/// own, so the animal slides along walls; a step into a building, water or off the map is refused, and so is a
/// step up of more than [MAX_STEP_UP] (a fence, say). Returns the new position. A zero `dir` or `dt` leaves it where it is.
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

/// Where an animal standing at pos rests its feet: the surface height there (see sim::map::surface_height).
pub fn feet_height(map: &MapData, pos: MapVec2) -> f32 {
    map.surface_height(pos)
}

/// Gait from the held keys: Shift runs, Ctrl sneaks.
fn gait_for(run: bool, sneak: bool) -> Gait {
    if run {
        Gait::Run
    } else if sneak {
        Gait::Sneak
    } else {
        Gait::Walk
    }
}

pub fn run(settings: Settings, resolution: bevy::window::WindowResolution) -> ExitCode {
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
            eprintln!("pest_heist: sandbox map: {e}");
            return ExitCode::FAILURE;
        }
    };
    if let Err(e) = map.validate() {
        eprintln!("pest_heist: map '{}' is invalid: {e}", map.name);
        return ExitCode::FAILURE;
    }
    map.build_index();
    println!("sandbox: map {:.0} m built in {:.0} ms", map.width, started.elapsed().as_secs_f64() * 1000.0);
    let mut app = App::new();
    app.add_plugins(DefaultPlugins.set(WindowPlugin {
        primary_window: Some(Window { title: "Pest Heist - sandbox".into(), resolution, ..default() }),
        ..default()
    }));
    let style = settings.style.clone();
    configure(&mut app, map, settings);
    if let Some(id) = style {
        if let Err(e) = engine::select_style(&mut app, &id) {
            eprintln!("pest_heist: --style: {e}");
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
        .add_plugins((engine::EnginePlugin, crate::lighting::LightingPlugin, SandboxPlugin))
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
            yaw: -s.heading.to_radians(),
            pitch: if s.overhead { OVERHEAD_PITCH } else { 0.22 },
            max_distance: if s.overhead { OVERHEAD_MAX_DISTANCE } else { MAX_DISTANCE },
            max_pitch: if s.overhead { OVERHEAD_PITCH } else { MAX_PITCH },
            distance: s
                .cam_distance
                .unwrap_or(if s.overhead { OVERHEAD_DEFAULT_DISTANCE } else { (size * 5.5).clamp(1.4, 4.5) })
                .clamp(MIN_DISTANCE, if s.overhead { OVERHEAD_MAX_DISTANCE } else { MAX_DISTANCE }),
            eye: (size * 0.65).clamp(0.2, 0.6),
            free_cam: s.free_cam,
            debug: s.debug,
        };
        app.insert_resource(view)
            .init_resource::<BelowSurface>()
            .add_systems(Startup, spawn_world)
            .add_systems(
                Update,
                (
                    inject_presses,
                    toggles,
                    engine::style::cycle_style_on_key,
                    move_player,
                    animate_player.before(engine::anim::drive_animation),
                    check_feet,
                    camera,
                    update_overlay,
                )
                    .chain(),
            )
            .add_systems(Update, (models::animate_creatures.after(engine::anim::drive_animation), extra_shots, report_crowd))
            .add_systems(Last, report_below_surface);
    }
}

/// Everything the sandbox puts in the world: the map, the camera, the one animal and the overlay.
pub(crate) fn spawn_world(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
    map: Res<SandboxMap>,
    settings: Res<Settings>,
    view: Res<SandboxView>,
    registry: Res<ModelRegistry>,
    mut crowd: ResMut<Crowd>,
) {
    crate::scene::spawn_map(&mut commands, &mut meshes, &mut mats, &map.0);
    if settings.overhead {
        let n = crate::route_markers::spawn(&mut commands, &mut meshes, &mut mats, &map.0);
        println!("sandbox: overhead route markers: {n:?}");
    }
    crate::camera::spawn_camera(commands.reborrow());

    let id = settings.species.data_id();
    let size = models::species_length_m(id);
    let start = settings.at.map_or(map.0.spawn, |(x, y)| MapVec2::new(x, y));
    let deg = settings.heading.to_radians();
    let heading = MapVec2::new(deg.sin(), deg.cos());
    let feet = map.0.surface_height(start);
    let at = Transform::from_translation(to_bevy(start, feet)).with_rotation(facing(heading));
    let mut cx = SpawnCx { commands: &mut commands, meshes: &mut meshes, mats: &mut mats };
    let Some(root) = registry.spawn(&mut cx, id, size, at, "player animal") else {
        eprintln!("pest_heist: no model for species '{id}'");
        commands.write_message(AppExit::Error(std::num::NonZeroU8::new(1).unwrap()));
        return;
    };
    if settings.stress > 0 {
        stress_crowd(&mut crowd, &registry, &map.0, start, settings.stress);
    }
    commands.entity(root).insert(LocoIntent::default()).insert(SandboxPlayer {
        pos: start,
        heading,
        speed: 0.0,
        gait: Gait::Walk,
        stride: 3.0 / size.max(0.15),
        feet,
    });

    commands.spawn((
        DebugOverlay,
        Node {
            position_type: PositionType::Absolute,
            left: Val::Px(8.0),
            top: Val::Px(8.0),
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
            position_type: PositionType::Absolute,
            top: Val::Px(8.0),
            width: Val::Percent(100.0),
            justify_content: JustifyContent::Center,
            ..default()
        },
        if view.free_cam { Visibility::Inherited } else { Visibility::Hidden },
        children![(
            Node { padding: UiRect::axes(Val::Px(14.0), Val::Px(6.0)), ..default() },
            BackgroundColor(PANEL_BG),
            children![(Text::new(FREE_CAM_BANNER), text(TEXT_SIZE, WARN))],
        )],
    ));
    println!(
        "sandbox: {} on {} ({:.0} x {:.0} m), free camera {}, debug {}",
        settings.species.data_id(),
        map.0.name,
        map.0.width,
        map.0.height,
        if view.free_cam { "on" } else { "off" },
        if view.debug { "on" } else { "off" }
    );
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

/// `--shot FILE.png@SECS`: save the window at that time.
fn extra_shots(settings: Res<Settings>, time: Res<Time>, mut commands: Commands, mut done: Local<Vec<usize>>) {
    for (i, (path, t)) in settings.shots.iter().enumerate() {
        if time.elapsed_secs() >= *t && !done.contains(&i) {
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
        view.free_cam = !view.free_cam;
    }
    if keys.just_pressed(KeyCode::F3) {
        view.debug = !view.debug;
    }
}

fn move_player(
    keys: Res<ButtonInput<KeyCode>>,
    time: Res<Time>,
    view: Res<SandboxView>,
    map: Res<SandboxMap>,
    settings: Res<Settings>,
    mut q: Query<&mut SandboxPlayer>,
) {
    let Ok(mut p) = q.single_mut() else { return };
    let axis = |pos: KeyCode, neg: KeyCode| keys.pressed(pos) as i32 as f32 - keys.pressed(neg) as i32 as f32;
    // The animal stands still while the free camera flies.
    let (fwd, side) = if view.free_cam { (0.0, 0.0) } else { (axis(KeyCode::KeyW, KeyCode::KeyS), axis(KeyCode::KeyD, KeyCode::KeyA)) };
    let (sy, cy) = view.yaw.sin_cos();
    // Camera yaw 0 looks north: forward = (-sin, cos), right = (cos, sin) in map coordinates.
    let dir = MapVec2::new(-sy * fwd + cy * side, cy * fwd + sy * side);
    if fwd == 0.0 && side == 0.0 {
        p.speed = 0.0;
        return;
    }
    let gait = gait_for(
        keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]),
        keys.any_pressed([KeyCode::ControlLeft, KeyCode::ControlRight]),
    );
    let speed = settings.species.speed(gait);
    let next = step_controller(&map.0, p.pos, dir, speed, time.delta_secs());
    let moved = ((next.x - p.pos.x).powi(2) + (next.y - p.pos.y).powi(2)).sqrt();
    p.speed = moved / time.delta_secs().max(1e-4);
    p.pos = next;
    p.gait = gait;
    let len = (dir.x * dir.x + dir.y * dir.y).sqrt();
    p.heading = MapVec2::new(dir.x / len, dir.y / len);
}

fn animate_player(time: Res<Time>, map: Res<SandboxMap>, mut q: Query<(&mut Transform, &mut SandboxPlayer, &mut LocoIntent)>) {
    let Ok((mut t, mut p, mut intent)) = q.single_mut() else { return };
    let dt = time.delta_secs().max(1e-4);
    // Up onto a kerb or step at once (never sunk into it); down again over a few frames.
    let want = map.0.surface_height(p.pos);
    p.feet = if want >= p.feet { want } else { p.feet + (want - p.feet) * (1.0 - (-24.0 * dt).exp()) };
    t.translation = to_bevy(p.pos, p.feet);
    t.rotation = t.rotation.slerp(facing(p.heading), 1.0 - (-16.0 * dt).exp());
    // The animation interface takes it from here (engine/anim.rs): state in, pose out.
    *intent = LocoIntent { state: LocoState::ground(p.gait, p.speed), speed: p.speed, stride: p.stride };
}

/// Warn (to stderr) when the animal's feet are below the surface under it. The count is printed on exit.
fn check_feet(map: Res<SandboxMap>, mut below: ResMut<BelowSurface>, q: Query<(&Transform, &SandboxPlayer)>) {
    let Ok((t, p)) = q.single() else { return };
    let surface = map.0.surface_height(p.pos);
    if t.translation.y < surface - 1e-3 {
        below.frames += 1;
        if below.frames <= 5 {
            eprintln!(
                "pest_heist: warning: feet below surface at {:.2}, {:.2}: feet {:.3} m, surface {:.3} m",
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

#[allow(clippy::too_many_arguments)]
fn camera(
    keys: Res<ButtonInput<KeyCode>>,
    mouse: Res<ButtonInput<MouseButton>>,
    motion: Res<AccumulatedMouseMotion>,
    scroll: Res<AccumulatedMouseScroll>,
    time: Res<Time>,
    mut view: ResMut<SandboxView>,
    settings: Res<Settings>,
    player: Query<&Transform, (With<SandboxPlayer>, Without<FollowCamera>)>,
    mut cam: Query<&mut Transform, With<FollowCamera>>,
    mut was_free: Local<bool>,
    mut placed: Local<bool>,
) {
    let (Ok(p), Ok(mut t)) = (player.single(), cam.single_mut()) else { return };
    let dt = time.delta_secs();
    let look = mouse.pressed(MouseButton::Right);
    if !*placed {
        // First frame: stand behind the animal, whichever camera mode is on.
        *t = follow_pose(&view, p.translation);
        *placed = true;
    }
    if view.free_cam {
        if !*was_free {
            // Start the fly-through high above and behind the animal, looking down at it.
            *t = free_start_pose(view.yaw, p.translation);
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
        *was_free = true;
        return;
    }
    *was_free = false;
    if settings.stress > 0 {
        // A stress run turns the view slowly, so level-of-detail changes happen while it is measured.
        view.yaw += 0.35 * dt;
    }
    view.yaw += (keys.pressed(KeyCode::KeyE) as i32 - keys.pressed(KeyCode::KeyQ) as i32) as f32 * 1.8 * dt;
    if look {
        view.yaw -= motion.delta.x * 0.005;
        view.pitch = (view.pitch + motion.delta.y * 0.004).clamp(0.02, view.max_pitch);
    }
    view.distance = (view.distance - scroll.delta.y * 0.5).clamp(MIN_DISTANCE, view.max_distance);
    let want = follow_pose(&view, p.translation);
    // Ease toward the spot so small stutters do not shake the view.
    let k = 1.0 - (-14.0 * dt).exp();
    t.translation = t.translation.lerp(want.translation, k);
    t.look_at(p.translation + Vec3::Y * view.eye, Vec3::Y);
}

/// The free camera's starting pose: `FREE_START_BACK` behind the animal (on the follow camera's
/// side, `yaw`) and `FREE_START_UP` above it, looking at it.
fn free_start_pose(yaw: f32, animal: Vec3) -> Transform {
    let at = animal + Vec3::new(yaw.sin(), 0.0, yaw.cos()) * FREE_START_BACK + Vec3::Y * FREE_START_UP;
    Transform::from_translation(at).looking_at(animal, Vec3::Y)
}

/// The follow camera's pose: orbiting the animal's head at `yaw`, `pitch` and `distance`.
fn follow_pose(view: &SandboxView, animal: Vec3) -> Transform {
    let target = animal + Vec3::Y * view.eye;
    let offset =
        Vec3::new(view.yaw.sin() * view.pitch.cos(), view.pitch.sin(), view.yaw.cos() * view.pitch.cos()) * view.distance;
    let mut at = target + offset;
    at.y = at.y.max(0.15);
    Transform::from_translation(at).looking_at(target, Vec3::Y)
}

const FREE_CAM_BANNER: &str = "FREE CAMERA  -  WASD fly, Space/Ctrl up/down, F returns";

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

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn update_overlay(
    time: Res<Time<Real>>,
    view: Res<SandboxView>,
    map: Res<SandboxMap>,
    settings: Res<Settings>,
    player: Query<&SandboxPlayer>,
    cam: Query<&Transform, With<FollowCamera>>,
    mut banner: Query<&mut Visibility, (With<FreeCamBanner>, Without<DebugOverlay>)>,
    mut root: Query<(&mut Visibility, &Children), With<DebugOverlay>>,
    mut texts: Query<&mut Text>,
    mut fps: Local<f32>,
) {
    if let Ok(mut v) = banner.single_mut() {
        *v = if view.free_cam { Visibility::Inherited } else { Visibility::Hidden };
    }
    let (Ok((mut vis, kids)), Ok(p)) = (root.single_mut(), player.single()) else { return };
    *vis = if view.debug { Visibility::Inherited } else { Visibility::Hidden };
    if !view.debug {
        return;
    }
    let inst = 1.0 / time.delta_secs().max(1e-4);
    *fps = if *fps == 0.0 { inst } else { *fps + (inst - *fps) * 0.1 };
    for kid in kids.iter() {
        if let Ok(mut t) = texts.get_mut(kid) {
            let free = view.free_cam.then(|| cam.single().map(|c| c.translation).unwrap_or(Vec3::ZERO));
            t.0 = overlay_text(*fps, p.pos, &map.0, settings.species, free);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::Locomotion;

    /// The sandbox app exactly as [`run`] builds it (through [`configure`]), with headless stand-ins
    /// for `DefaultPlugins`, after `frames` updates.
    fn app(species: Species, free_cam: bool, frames: usize) -> App {
        let mut s = Settings::test_defaults();
        s.sandbox = true;
        s.species = species;
        s.free_cam = free_cam;
        s.debug = true;
        let mut map = sim::map::test_map();
        map.build_index();
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default(), bevy::input::InputPlugin))
            .init_asset::<Mesh>()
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
                assert!((up - FREE_START_UP).abs() < 0.5, "free camera is {up} m up");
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
        assert!(s.sandbox && s.free_cam && s.debug && !s.menu && s.quit_after == Some(5.0));
        assert!(p(&["--debug"]).is_err());
        assert!(p(&["--sandbox", "--headless"]).is_err());
    }
}
