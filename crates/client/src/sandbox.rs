
use std::process::ExitCode;

use bevy::app::AppExit;
use bevy::input::mouse::AccumulatedMouseScroll;
use bevy::prelude::*;
use sim::map::{MapData, Vec2 as MapVec2};
use sim::species::Species;
use sim::Gait;
use sim::motion::course::Course;

use crate::camera::FollowCamera;
use crate::drive::{self, Driver, Input, Place, Script, TICK};
use crate::engine::{self, Crowd, LocoIntent, LocoState, ModelRegistry, SpawnCx};
use crate::geom::to_bevy;
use crate::models;
use crate::ui::style::{panel, panel_border, text, INK, INK_DIM, PANEL_BG, SMALL_SIZE, TEXT_SIZE, WARN};
use crate::Settings;

pub const DEFAULT_MAP_SIZE_M: f32 = area_describer::DEFAULT_SIZE_M as f32;

const BODY_RADIUS: f32 = 0.15;
const MIN_DISTANCE: f32 = 0.45;
const MAX_DISTANCE: f32 = 40.0;
const OVERHEAD_MAX_DISTANCE: f32 = 400.0;
const OVERHEAD_DEFAULT_DISTANCE: f32 = 90.0;
const MAX_PITCH: f32 = 1.35;
const LOOK_RATE: f32 = 0.0035;
const OVERHEAD_PITCH: f32 = 1.5;
pub const MAX_STEP_UP: f32 = 0.35;
const FREE_SPEED: f32 = 6.0;
const FREE_START_BACK: f32 = 7.0;
const FREE_START_UP: f32 = 9.0;
const SCRIPT_LINGER_S: f32 = 1.5;
const PLACE_SHOT_DWELL_S: f32 = 0.5;

#[derive(Resource)]
pub struct SandboxMap(pub MapData);

#[derive(Resource, Clone, Copy)]
pub struct SandboxCourse(pub Course);

#[derive(Resource)]
pub struct SandboxTown(pub sim::humans::TownPlan);

fn when(day_of_year: u16, hour: f32) -> String {
    let mut day = day_of_year.clamp(1, 365) as u32;
    let mut month = 1;
    for len in [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31] {
        if day <= len {
            break;
        }
        day -= len;
        month += 1;
    }
    let minutes = (hour * 60.0).round() as u32 % (24 * 60);
    format!("2023-{month:02}-{day:02}T{:02}:{:02}", minutes / 60, minutes % 60)
}

fn spawn_town(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>, mut mats: ResMut<Assets<StandardMaterial>>, registry: Res<ModelRegistry>, town: Option<Res<SandboxTown>>, map: Res<SandboxMap>, settings: Res<Settings>) {
    let Some(town) = town else { return };
    let away = |p: MapVec2, r: f32| settings.fixed_camera.is_none_or(|(x, y, _)| (p.x - x).hypot(p.y - y) > r);
    let mut g = crate::geom::Geo::default();
    for c in &town.0.cars {
        if let sim::humans::Parking::Driveway { pos, heading } | sim::humans::Parking::Street { pos, heading } = c.parking {
            let kerbside = |w: &sim::map::Way| (sim::map::dist_to_way(pos, w) - (w.width - c.width_m) * 0.5).abs() < 0.9;
            if !away(pos, c.length_m * 0.5 + 6.0) || matches!(c.parking, sim::humans::Parking::Street { .. }) && !map.0.roads.iter().any(kerbside) {
                continue;
            }
            let start = g.mark();
            crate::world_mesh::car(&mut g, pos, heading, c.length_m, c.width_m, c.look);
            g.translate_from(start, map.0.ground_height(pos));
        }
    }
    let lit = mats.add(StandardMaterial { base_color: Color::WHITE, perceptual_roughness: 0.6, ..default() });
    commands.spawn((Mesh3d(meshes.add(g.into_mesh())), MeshMaterial3d(lit)));
    let mut outside = 0;
    for r in town.0.residents.iter().filter(|r| r.start_inside.is_none() && !map.0.is_blocked(r.start_pos) && away(r.start_pos, 6.0) && !map.0.roads.iter().any(|w| sim::map::dist_to_way(r.start_pos, w) < w.width * 0.5)) {
        let at = Transform::from_translation(to_bevy(r.start_pos, map.0.walking_height(r.start_pos))).with_rotation(Quat::from_rotation_y((-r.start_facing.x).atan2(r.start_facing.y)));
        let mut cx = SpawnCx { commands: &mut commands, meshes: &mut meshes, mats: &mut mats };
        outside += usize::from(registry.spawn(&mut cx, &models::person_model_id(r.look, r.age, r.height_m), r.height_m, at, &r.name).is_some());
    }
    println!("sandbox: phase 2: {} residents ({outside} outdoors), {} cars", town.0.residents.len(), town.0.cars.len());
}

#[derive(Resource)]
pub struct PresetDriver(pub Option<Driver>);

#[derive(Resource)]
pub struct ScriptRun {
    script: Script,
    finished_at: Option<f32>,
}

#[derive(Resource)]
pub struct ProbeRun {
    probe: crate::probe::Probe,
    finished_at: Option<f32>,
}

#[derive(Component)]
pub struct SandboxPlayer {
    pub pos: MapVec2,
    pub heading: MapVec2,
    pub speed: f32,
    pub gait: Gait,
    stride: f32,
    pub feet: f32,
    who: usize,
    last: sim::motion::Vec3,
    was_climbing: bool,
    vis_off: Vec3,
    clear: MapVec2,
}

#[derive(Resource, Default)]
pub struct BelowSurface {
    pub frames: u32,
}

#[derive(Resource, Default, Debug, Clone, Copy)]
pub struct CameraAudit {
    pub frames: u32,
    pub inside: u32,
    pub close: u32,
    pub in_scenery: u32,
    pub adjusted: u32,
}

#[derive(Resource)]
pub struct SandboxView {
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
    pub max_distance: f32,
    pub max_pitch: f32,
    pub eye: f32,
    pub mode: CamMode,
    pub ground_mode: CamMode,
    pub look_pitch: f32,
    pub debug: bool,
}

impl SandboxView {
    pub fn free_cam(&self) -> bool {
        self.mode == CamMode::Free
    }

    pub fn set_mode(&mut self, mode: CamMode) {
        if mode != CamMode::Free {
            self.ground_mode = mode;
        }
        self.mode = mode;
    }
}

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

const FP_EYE_SHARE: f32 = 0.42;
const FP_AHEAD_SHARE: f32 = 0.42;
const FP_CLIMB_PITCH: f32 = 0.75;
const FP_FOV: f32 = 1.2;
const FOLLOW_FOV: f32 = 1.0;
const FP_TURN_RATE: f32 = 7.0;
const CHASE_TURN_RATE: f32 = 2.2;

pub fn yaw_for_heading(h: MapVec2) -> f32 {
    (-h.x).atan2(h.y)
}

fn ease_angle(a: f32, b: f32, k: f32) -> f32 {
    let d = (b - a + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
    a + d * k
}

#[derive(Component)]
struct DebugOverlay;

#[derive(Component)]
struct FreeCamBanner;

#[derive(Component)]
pub(crate) struct HudPanel;

#[derive(Component, Clone, Copy, PartialEq, Eq)]
enum HudLine {
    Who,
    Verdict,
    Keys,
    Legend,
}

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

pub fn course_origin(map: &MapData) -> Option<MapVec2> {
    const MARGIN: f32 = 1.5;
    let (ex, ey) = sim::motion::course::EXTENT;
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

pub fn run(mut settings: Settings) -> ExitCode {
    let started = std::time::Instant::now();
    let built = match settings.bbox {
        Some(b) => {
            println!("sandbox: bbox {:.6},{:.6},{:.6},{:.6}", b.0, b.1, b.2, b.3);
            place::box_square(b).and_then(|k| place::at(k.lat, k.lon, k.size_m, mapgen::DEFAULT_SEED).map(|(m, a)| (m, Some((k, a)))))
        }
        None => place::load_sized(&settings.map, mapgen::DEFAULT_SEED, settings.size as f64).map(|m| (m, None)),
    };
    let (mut map, area) = match built {
        Ok(m) => m,
        Err(e) => {
            eprintln!("urban_life: sandbox map: {e}");
            return ExitCode::FAILURE;
        }
    };
    let town = area.and_then(|(k, a)| {
        let spec = place::PlanSpec { when: when(settings.day_of_year, settings.hour.unwrap_or(crate::lighting::DEFAULT_HOUR)), residents: None, stage: "life".into(), days: 1 };
        match place::plan(&mut map, k.lat, k.lon, mapgen::surveyed_lots(&a), &spec, settings.seed) {
            Ok(g) => Some(g.plan),
            Err(e) => {
                println!("sandbox: no phase 2: {e}");
                None
            }
        }
    });
    let probing = settings.script.as_deref() == Some("probe");
    let routing = matches!(settings.script.as_deref(), Some("route" | "explore"));
    let course_script = settings.script.is_some() && !probing && !routing;
    let course = if course_script || settings.map == mapgen::TEST_MAP_NAME && settings.bbox.is_none() && !probing && !routing {
        course_origin(&map).map(|o| sim::motion::course::add_course(&mut map, o))
    } else { None };
    match &course {
        Some(c) => println!("sandbox: course at {:.0}, {:.0}", c.origin.x, c.origin.y),
        None if course_script => {
            eprintln!("urban_life: --script course needs a flat 22 x 14 m patch near the spawn and this map has none");
            return ExitCode::FAILURE;
        }
        None => {}
    }
    if let Err(e) = map.validate() {
        eprintln!("urban_life: map '{}' is invalid: {e}", map.name);
        return ExitCode::FAILURE;
    }
    let hour = settings.hour.unwrap_or(crate::lighting::DEFAULT_HOUR);
    mapgen::stores::apply_hours(&mut map, 2, (hour * 60.0) as u16);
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
    app.add_plugins(crate::screen::plugins("Urban Life - sandbox", &settings));
    if let Some(t) = town {
        app.insert_resource(SandboxTown(t));
    }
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

pub(crate) fn configure(app: &mut App, mut map: MapData, settings: Settings) {
    if let Some((x, y, _)) = settings.fixed_camera {
        let cam = sim::map::Vec2::new(x, y);
        map.yard_objects.retain(|o| if o.kind == sim::map::YardKind::Car { o.outline.iter().all(|p| (p.x - x).hypot(p.y - y) > 8.0) } else { o.source != sim::map::Source::Generated || !sim::map::point_in_polygon(cam, &o.outline) });
        map.build_index();
    }
    app.insert_resource(SandboxMap(map))
        .insert_resource(settings)
        .add_plugins((engine::EnginePlugin, crate::lighting::LightingPlugin, SandboxPlugin, crate::reach_view::ReachViewPlugin, crate::marks::MarksPlugin))
        .add_plugins((crate::screen::ScreenPlugin, crate::pointer::PointerPlugin, crate::minimap::MinimapPlugin))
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
            .add_systems(Startup, (spawn_world, spawn_town))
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
            .add_systems(PostUpdate, fixed_capture_ui.before(bevy::camera::visibility::VisibilitySystems::VisibilityPropagate))
            .add_systems(Last, (report_below_surface, report_run));
    }
}

fn fixed_capture_ui(settings: Res<Settings>, mut roots: Query<&mut Visibility, (With<Node>, Without<ChildOf>)>) {
    if settings.fixed_camera.is_none() { return; }
    for mut visibility in &mut roots { *visibility = Visibility::Hidden; }
}

const KEYS_LINE: &str = "Mouse look  WASD move  Shift run  Ctrl/RMB sneak  Space/LMB jump  Wheel zoom (all in: first person)
Esc free cursor, click ground or map to walk there  M map  Tab switch  G reach  L ledger  F3 detail  F4 mark  F11 fullscreen";

fn hud_node() -> Node {
    let mut n = panel();
    n.left = Val::Px(8.0);
    n.top = Val::Px(8.0);
    n
}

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

#[allow(clippy::too_many_arguments)]
pub(crate) fn spawn_world(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
    mut surf: ResMut<Assets<crate::surface::SurfaceMaterial>>,
    mut images: ResMut<Assets<Image>>,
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
    crate::scene::spawn_map(&mut commands, &mut meshes, &mut mats, &mut surf, &mut images, &mut ledger, &style.0, &map.0);
    if settings.overhead {
        let n = crate::route_markers::spawn(&mut commands, &mut meshes, &mut mats, &map.0);
        println!("sandbox: overhead route markers: {n:?}");
    }
    crate::camera::spawn_camera(commands.reborrow(), Res::clone(&settings));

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

const STRESS_RADIUS_M: f32 = 55.0;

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

fn toggles(keys: Res<ButtonInput<KeyCode>>, mouse: Res<ButtonInput<MouseButton>>, mut view: ResMut<SandboxView>, dev: Option<Res<crate::devlevel::DevWorld>>) {
    if keys.just_pressed(KeyCode::KeyF) && !dev.is_some_and(|d| d.playing) {
        let m = if view.free_cam() { view.ground_mode } else { CamMode::Free };
        view.set_mode(m);
    }
    if keys.just_pressed(KeyCode::KeyC) || mouse.just_pressed(MouseButton::Middle) {
        let m = view.mode.next();
        view.set_mode(m);
    }
    if keys.just_pressed(KeyCode::F3) {
        view.debug = !view.debug;
    }
}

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

#[allow(clippy::too_many_arguments)]
pub fn drive_player(
    keys: Res<ButtonInput<KeyCode>>,
    mouse: Res<ButtonInput<MouseButton>>,
    mut pointer: ResMut<crate::pointer::Pointer>,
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
    let playing = dev.as_ref().is_some_and(|d| d.playing);
    if keys.just_pressed(KeyCode::Tab) && !playing {
        let next = driver.next_member();
        driver.switch_to(next);
    }
    for (i, k) in ROSTER_KEYS.iter().enumerate() {
        if keys.just_pressed(*k) && !playing {
            driver.switch_to(i);
        }
    }
    if keys.just_pressed(KeyCode::Space) || (pointer.captured && mouse.just_pressed(MouseButton::Left)) {
        *jump = true;
    }
    let scripted = script.as_ref().is_some_and(|s| !s.script.finished);
    let axis = |pos: KeyCode, neg: KeyCode| keys.pressed(pos) as i32 as f32 - keys.pressed(neg) as i32 as f32;
    let (fwd, side) = if view.free_cam() { (0.0, 0.0) } else { (axis(KeyCode::KeyW, KeyCode::KeyS), axis(KeyCode::KeyD, KeyCode::KeyA)) };
    let (sy, cy) = view.yaw.sin_cos();
    let mut dir = MapVec2::new(-sy * fwd + cy * side, cy * fwd + sy * side);
    let m = dir.x.hypot(dir.y);
    if m > 1.0 {
        dir = MapVec2::new(dir.x / m, dir.y / m);
    }
    let mut run = keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]);
    if m > 0.0 || view.free_cam() {
        pointer.goal = None;
    } else if let Some((to, fast)) = pointer.steer(driver.pos(), time.delta_secs()) {
        dir = to;
        run |= fast;
    }
    let typed = Input {
        dir,
        run,
        sneak: (keys.any_pressed([KeyCode::ControlLeft, KeyCode::ControlRight]) || (pointer.captured && mouse.pressed(MouseButton::Right))) && !view.free_cam(),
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
        let input = input.unwrap_or_default();
        match dev.as_mut() {
            Some(dw) => dw.tick(&mut driver, input),
            None => driver.tick(input, TICK),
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
        if s.finished_at.is_some_and(|t| time.elapsed_secs() - t >= SCRIPT_LINGER_S) {
            exit.write(AppExit::Success);
        }
    }
    if let Some(p) = probe.as_mut() {
        if p.probe.finished() && p.finished_at.is_none() {
            p.finished_at = Some(time.elapsed_secs());
            println!("sandbox: probe finished: {}", p.probe.summary());
        }
        if p.finished_at.is_some_and(|t| time.elapsed_secs() - t >= SCRIPT_LINGER_S) {
            let code = if p.probe.passed() { AppExit::Success } else { AppExit::Error(std::num::NonZeroU8::new(2).unwrap()) };
            exit.write(code);
        }
    }
}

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
    let climbing = matches!(b.mode, sim::motion::Mode::Climbing { .. });
    let on_fence = driver.place == crate::drive::Place::Fence;
    let plank = engine::gait::Surface::Plank { half_width: sim::map::FENCE_TOP_HALF_WIDTH };
    let mut look = p.heading;
    let mut li = LocoIntent::default();
    li.stride = p.stride;
    let (state, speed) = match b.mode {
        sim::motion::Mode::Climbing { speed, .. } => {
            if let Some((dir, s)) = driver.climb_surface() {
                look = dir;
                li.surface = s;
            } else {
                li.surface = engine::gait::Surface::Wall { dist: 0.2 };
            }
            (LocoState::Climb, speed)
        }
        sim::motion::Mode::Airborne { vel, .. } => {
            li.vz = vel.z;
            li.vh = vel.x.hypot(vel.y);
            (LocoState::Airborne, driver.speed)
        }
        sim::motion::Mode::Recovering { left_s } => {
            li.progress = (left_s / 0.8).clamp(0.0, 1.0);
            (LocoState::Recovering, 0.0)
        }
        sim::motion::Mode::Ground if driver.squeezing => (LocoState::Squeeze, driver.speed),
        sim::motion::Mode::Ground => match driver.windup {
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
    let mut clear = if matches!(b.mode, sim::motion::Mode::Ground) && !driver.squeezing { body_clearance(&driver, p.pos, p.feet, look) } else { MapVec2::new(0.0, 0.0) };
    if climbing {
        if let Some((off, face)) = climb_clearance(&driver, p.pos, p.feet) {
            clear = off;
            look = face;
        }
    }
    p.clear = MapVec2::new(p.clear.x + (clear.x - p.clear.x) * (1.0 - (-20.0 * dt).exp()), p.clear.y + (clear.y - p.clear.y) * (1.0 - (-20.0 * dt).exp()));
    t.translation = to_bevy(MapVec2::new(p.pos.x + p.clear.x, p.pos.y + p.clear.y), p.feet + crate::indoor::stair_lift(driver.world.map(), p.pos, p.feet)) + p.vis_off;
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
    let inside = sim::motion::world::point_in_polygon(pos, &b.footprint);
    let (dx, dy) = (q.x - pos.x, q.y - pos.y);
    let d = dx.hypot(dy);
    let n = if d > 1e-3 {
        if inside { MapVec2::new(dx / d, dy / d) } else { MapVec2::new(-dx / d, -dy / d) }
    } else {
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
    let target = MapVec2::new(q.x + n.x * depth, q.y + n.y * depth);
    Some((MapVec2::new(target.x - pos.x, target.y - pos.y), MapVec2::new(-n.x, -n.y)))
}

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
        for (fi, on) in w.fences_near(q, 0.2) {
            let f = w.fence(fi);
            if f.material == sim::map::FenceMaterial::Hedge || feet >= f.height - 0.05 || w.opening_at(q).is_some() {
                continue;
            }
            let half = if matches!(f.material, sim::map::FenceMaterial::Brick | sim::map::FenceMaterial::Stone) { 0.12 } else { 0.04 };
            let d = (q.x - on.x).hypot(q.y - on.y);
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

fn check_feet(driver: Res<Driver>, mut below: ResMut<BelowSurface>, q: Query<(&Transform, &SandboxPlayer)>) {
    let Ok((t, p)) = q.single() else { return };
    if matches!(driver.body.mode, sim::motion::Mode::Climbing { .. }) {
        return;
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
    pointer: Res<crate::pointer::Pointer>,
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
    if let Some(pose) = crate::camera::fixed_pose(&settings, driver.world.map()) {
        *t = pose;
        *model_vis = Visibility::Hidden;
        if let Projection::Perspective(pp) = proj.as_mut() { pp.fov = settings.cam_fov.map_or(1.0, f32::to_radians); }
        if !*placed {
            println!("cam-trace fixed: cam ({:.2},{:.2},{:.2}) ground-relative eye {:.2}; vertical FOV {:.3}deg; actor-follow and collision correction disabled", t.translation.x, -t.translation.z, t.translation.y, settings.fixed_camera.unwrap().2, settings.cam_fov.unwrap_or(1.0f32.to_degrees()));
            *placed = true;
        }
        return;
    }
    let p = *p;
    let dt = time.delta_secs();
    let look = pointer.look;
    match view.mode {
        CamMode::Third if scroll.delta.y > 0.0 && view.distance <= MIN_DISTANCE + 1e-3 => view.set_mode(CamMode::First),
        CamMode::First if scroll.delta.y < 0.0 => {
            view.set_mode(CamMode::Third);
            view.distance = MIN_DISTANCE + 0.5;
        }
        _ => {}
    }
    let target = p.translation + Vec3::Y * view.eye;
    let stay_out = |at: Vec3| drive::clear_camera(&driver.world, target, at);
    if !*placed {
        *t = follow_pose(&view, p.translation);
        t.translation = stay_out(t.translation);
        *placed = true;
    }
    let entered = *last != Some(view.mode);
    *last = Some(view.mode);
    let want_vis = if view.mode == CamMode::First { Visibility::Hidden } else { Visibility::Inherited };
    if *model_vis != want_vis {
        *model_vis = want_vis;
    }
    if let Projection::Perspective(pp) = proj.as_mut() {
        let fov = settings.cam_fov.map(f32::to_radians).unwrap_or(if view.mode == CamMode::First { FP_FOV } else { FOLLOW_FOV });
        if pp.fov != fov {
            pp.fov = fov;
        }
    }
    let steered = script.as_ref().is_some_and(|s| !s.script.finished) || probe.as_ref().is_some_and(|p| !p.probe.finished()) || dev.as_ref().is_some_and(|d| d.script.as_ref().is_some_and(|s| !s.finished()));
    let heading_yaw = yaw_for_heading(sp.heading);
    match view.mode {
        CamMode::Free => {
            if entered {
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
            yaw -= look.x * LOOK_RATE;
            pitch = (pitch - look.y * LOOK_RATE).clamp(-1.5, 1.5);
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
            let climbing = matches!(driver.body.mode, sim::motion::Mode::Climbing { .. });
            if steered {
                let k = if entered { 1.0 } else { 1.0 - (-FP_TURN_RATE * dt).exp() };
                view.yaw = ease_angle(view.yaw, heading_yaw, k);
                let want_pitch = if climbing { FP_CLIMB_PITCH } else { -0.08 };
                view.look_pitch += (want_pitch - view.look_pitch) * (1.0 - (-4.0 * dt).exp());
            } else {
                view.yaw += (keys.pressed(KeyCode::KeyQ) as i32 - keys.pressed(KeyCode::KeyE) as i32) as f32 * 1.8 * dt;
                view.yaw -= look.x * LOOK_RATE;
                view.look_pitch = (view.look_pitch - look.y * LOOK_RATE).clamp(-1.3, 1.3);
            }
            let len = driver.me().traits.length_m();
            let eye_h = (len * FP_EYE_SHARE).clamp(0.05, 0.9);
            let fwd = Vec3::new(-view.yaw.sin(), 0.0, -view.yaw.cos());
            let body = p.translation + Vec3::Y * eye_h;
            let head = body + fwd * len * FP_AHEAD_SHARE;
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
        view.yaw += 0.35 * dt;
    }
    if steered && matches!(settings.script.as_deref(), Some("route" | "explore")) && sp.speed > 0.2 {
        view.yaw = ease_angle(view.yaw, heading_yaw, 1.0 - (-CHASE_TURN_RATE * dt).exp());
    }
    view.yaw += (keys.pressed(KeyCode::KeyE) as i32 - keys.pressed(KeyCode::KeyQ) as i32) as f32 * 1.8 * dt;
    view.yaw -= look.x * LOOK_RATE;
    view.pitch = (view.pitch + look.y * LOOK_RATE).clamp(0.02, view.max_pitch);
    view.distance = (view.distance * (1.0 - scroll.delta.y * 0.12)).clamp(MIN_DISTANCE, view.max_distance);
    let orbit = follow_pose(&view, p.translation).translation;
    let want = stay_out(orbit);
    let k = if entered { 1.0 } else { 1.0 - (-14.0 * dt).exp() };
    let eased = target + drive::ease_offset(t.translation - target, want - target, k);
    t.translation = stay_out(eased);
    t.look_at(target, Vec3::Y);
    audit.frames += 1;
    if want != orbit || t.translation != eased {
        audit.adjusted += 1;
    }
    if let Some((a, b)) = std::env::var("UL_CAM_TRACE").ok().and_then(|v| v.split_once(',').and_then(|(a, b)| Some((a.parse::<u32>().ok()?, b.parse::<u32>().ok()?)))) {
        if (a..b).contains(&audit.frames) && audit.frames.is_multiple_of(5) {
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

const FREE_ROOF_CLEAR_M: f32 = 6.0;
const FREE_ROOF_RADIUS_M: f32 = 10.0;

fn roofs_near(map: &MapData, p: MapVec2, r: f32) -> f32 {
    let roofs = map
        .buildings
        .iter()
        .filter(|b| {
            let (lo, hi) = sim::map::bbox(&b.footprint);
            p.x >= lo.x - r && p.x <= hi.x + r && p.y >= lo.y - r && p.y <= hi.y + r
        })
        .map(|b| b.base_m + b.height + b.roof.rise_m);
    let trees = map.trees.iter().filter_map(|t| {
        let at = map.props.get(t.prop as usize)?.pos;
        ((at.x - p.x).hypot(at.y - p.y) <= r + t.crown_radius_m).then_some(map.ground_height(at) + t.height_m)
    });
    roofs.chain(trees).fold(map.ground_height(p), f32::max)
}

fn free_start_pose(yaw: f32, animal: Vec3) -> Transform {
    let at = animal + Vec3::new(yaw.sin(), 0.0, yaw.cos()) * FREE_START_BACK + Vec3::Y * FREE_START_UP;
    Transform::from_translation(at).looking_at(animal, Vec3::Y)
}

fn show_indoors(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    map: Res<SandboxMap>,
    mut shown: ResMut<crate::indoor::IndoorShown>,
    player: Query<&SandboxPlayer>,
    mut surfaces: ResMut<Assets<crate::surface::SurfaceMaterial>>,
    mat: Option<Res<crate::scene::IndoorMat>>,
    tod: Res<crate::lighting::TimeOfDay>,
) {
    let (Ok(p), Some(m)) = (player.single(), mat) else { return };
    let mats = crate::indoor::Mats { surfaces: &mut surfaces, indoor: &m.indoor, world: &m.world, glass: &m.glass, glazed: &m.glazed };
    crate::indoor::update_indoor(&mut commands, &mut meshes, mats, &mut shown, &map.0, p.pos, p.feet, crate::lighting::sky(tod.hour).daylight);
}

fn follow_pose(view: &SandboxView, animal: Vec3) -> Transform {
    let target = animal + Vec3::Y * view.eye;
    let offset =
        Vec3::new(view.yaw.sin() * view.pitch.cos(), view.pitch.sin(), view.yaw.cos() * view.pitch.cos()) * view.distance;
    let mut at = target + offset;
    at.y = at.y.max(animal.y.min(0.0) + 0.15);
    Transform::from_translation(at).looking_at(target, Vec3::Y)
}

const FREE_CAM_BANNER: &str = "FREE CAMERA  -  WASD fly, Space/Ctrl up/down, F returns, C cycles";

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
                colour.0 = if fresh.is_none_or(|s| s.allowed) { Color::srgb(0.6, 0.95, 0.6) } else { WARN };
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

fn shot_on_place(settings: Res<Settings>, time: Res<Time>, driver: Res<Driver>, mut commands: Commands, mut state: Local<Vec<ShotState>>) {
    if settings.shots_on.is_empty() {
        return;
    }
    state.resize(settings.shots_on.len(), ShotState::default());
    let here = driver.place;
    let resting = driver.body.mode == sim::motion::Mode::Ground;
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
