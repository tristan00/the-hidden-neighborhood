
use std::process::ExitCode;

use bevy::app::AppExit;
use bevy::prelude::*;
use sim::map::{MapData, Vec2 as MapVec2};
use sim::species::Species;
use sim::motion::course::Course;

use crate::camera::FollowCamera;
use crate::controls::Controls;
use crate::drive::{self, Driver, Input, Place, Script, TICK};
use crate::engine::track::{Behind, Track};
use crate::engine::{self, Crowd, LocoIntent, ModelRegistry, SpawnCx};
use crate::geom::to_bevy;
use crate::drive::line_length;
use crate::models;
use crate::people::{Act, Doing};
use crate::ui::style::{panel, panel_border, text, INK, INK_DIM, PANEL_BG, SMALL_SIZE, TEXT_SIZE, WARN};
use crate::Settings;

pub const DEFAULT_MAP_SIZE_M: f32 = area_describer::DEFAULT_SIZE_M as f32;

const MIN_DISTANCE: f32 = 0.45;
const MAX_DISTANCE: f32 = 40.0;
const OVERHEAD_MAX_DISTANCE: f32 = 400.0;
const OVERHEAD_DEFAULT_DISTANCE: f32 = 90.0;
const MAX_PITCH: f32 = 1.3;
const MIN_PITCH: f32 = -0.45;
const OVERHEAD_PITCH: f32 = 1.5;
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

#[derive(Component)]
struct Stroll {
    path: Vec<MapVec2>,
    at: f32,
    pace: f32,
    side: f32,
}

#[derive(Component)]
struct Standing(sim::motion::Other);

fn crowd_around(mut driver: ResMut<Driver>, walkers: Query<(), With<Stroll>>, people: Query<(&Standing, &Transform)>) {
    if !walkers.is_empty() {
        let others = people.iter().map(|(s, tf)| {
            let to = tf.rotation * Vec3::NEG_Z;
            sim::motion::Other { at: sim::motion::Vec3::at(MapVec2::new(tf.translation.x, -tf.translation.z), tf.translation.y), heading: (-to.z).atan2(to.x), ..s.0.clone() }
        }).collect();
        driver.around = std::sync::Arc::new(driver.around.with(others));
    }
}

fn stroll(time: Res<Time>, map: Res<SandboxMap>, mut q: Query<(&mut Stroll, &mut Transform)>) {
    let dt = time.delta_secs();
    for (mut s, mut tf) in &mut q {
        let whole = line_length(&s.path);
        s.at = (s.at + s.pace * dt).rem_euclid(whole * 2.0);
        let back = s.at > whole;
        let mut left = if back { 2.0 * whole - s.at } else { s.at };
        let Some(w) = s.path.windows(2).find(|w| {
            let l = line_length(w);
            let here = left <= l;
            if !here {
                left -= l;
            }
            here
        }) else { continue };
        let l = line_length(w).max(1e-4);
        let (dx, dy) = ((w[1].x - w[0].x) / l, (w[1].y - w[0].y) / l);
        let p = MapVec2::new(w[0].x + dx * left - dy * s.side, w[0].y + dy * left + dx * s.side);
        let (dx, dy) = if back { (-dx, -dy) } else { (dx, dy) };
        let k = 1.0 - (-6.0 * dt).exp();
        let to = to_bevy(p, map.0.walking_height(p));
        tf.translation = if tf.translation.distance(to) > 3.0 { to } else { tf.translation.lerp(to, k) };
        tf.rotation = tf.rotation.slerp(Quat::from_rotation_y((-dx).atan2(dy)), k);
    }
}

fn spawn_town(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>, mut mats: ResMut<Assets<StandardMaterial>>, registry: Res<ModelRegistry>, town: Option<Res<SandboxTown>>, map: Res<SandboxMap>, settings: Res<Settings>, mut fleet: ResMut<crate::car::Fleet>, world: Res<crate::scene::IndoorMat>) {
    let Some(town) = town else { return };
    let away = |p: MapVec2, r: f32| settings.fixed_camera.is_none_or(|(x, y, _)| (p.x - x).hypot(p.y - y) > r);
    for (_, c) in crate::drive::town_cars(&map.0, &town.0).filter(|(_, c)| away(c.parking.pos(), c.length_m * 0.5 + 6.0)) {
        let parked = crate::car::Parked::new(&map.0, c.parking.pos(), c.parking.heading(), c.length_m, c.width_m, c.look);
        fleet.spawn(&mut commands, &mut meshes, &parked);
    }
    let mut outside = 0;
    let people = crate::drive::town_people(&map.0, &town.0).into_iter().filter(|(_, r)| away(r.start_pos, 6.0)).map(|(i, r)| (i, r, None));
    for (i, r, path) in people.chain(crate::drive::town_walkers(&town.0).map(|(i, r, path)| (i, r, Some(path.clone())))) {
        let at = Transform::from_translation(to_bevy(r.start_pos, map.0.walking_height(r.start_pos))).with_rotation(Quat::from_rotation_y((-r.start_facing.x).atan2(r.start_facing.y)));
        if let sim::humans::StartPosture::Sitting { seat } = r.start_posture {
            let chair = &town.0.things[seat as usize];
            commands.spawn((Mesh3d(meshes.add(crate::furnishings::mesh(chair, 0, 0.0).0.into_mesh())), MeshMaterial3d(world.world.clone()), crate::furnishings::transform(chair, &map.0, false)));
        }
        let mut cx = SpawnCx { commands: &mut commands, meshes: &mut meshes, mats: &mut mats };
        let Some(e) = registry.spawn(&mut cx, &crate::people::model_id(r.look, r.age, r.height_m), r.height_m, at, &r.name) else { continue };
        outside += 1;
        cx.commands.entity(e).insert(Standing(crate::drive::standing(&map.0, i, r)));
        match path {
            Some(path) => cx.commands.entity(e).insert(Stroll { at: line_length(&path) * ((r.look * 37 % 100) as f32 / 100.0), pace: r.walk_mps * (0.9 + (r.look % 20) as f32 * 0.01), side: ((r.look % 9) as f32 - 4.0) * 0.05, path }),
            None => cx.commands.entity(e).insert(Doing { act: r.plan.get(r.start_act).map_or(Act::Stand, |a| crate::people::act_for(a, r.age)), gaze: 0.0 }),
        };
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
    pub feet: f32,
    who: usize,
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
    pub zoom: f32,
    pub recentring: bool,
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

    pub fn next(self, playing: bool) -> CamMode {
        match self {
            CamMode::Third => CamMode::First,
            CamMode::First if !playing => CamMode::Free,
            CamMode::First => CamMode::Third,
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
const FP_WIDER: f32 = 0.15;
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
    crate::boot::write_preview(&settings, &map);
    let area_spec = area.as_ref().map(|(k, _)| *k);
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
    let probing = matches!(settings.script.as_deref(), Some("probe" | "tour"));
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
    if let Some(minutes) = settings.crowd {
        let spec = area_spec.expect("--crowd needs --bbox");
        println!("crowd: {}", crate::collision::crowd(mechanics::game::GameSpec { place: place::PlaceSpec::LatLon { lat: spec.lat, lon: spec.lon }, size_m: spec.size_m, seed: settings.seed, species: settings.species, residents: None }, minutes));
        return ExitCode::SUCCESS;
    }
    if let Some(out) = &settings.collision {
        return crate::collision::run(out, map, town);
    }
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
    configure(&mut app, map, settings);
    if let Some(c) = course {
        app.insert_resource(SandboxCourse(c));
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
    if let Some(fps) = settings.fps {
        app.insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(std::time::Duration::from_secs_f32(1.0 / fps)));
    }
    if settings.trace.is_some() {
        app.add_plugins(crate::trace::TracePlugin);
    }
    app.insert_resource(crate::scene::Ahead(Some(crate::scene::prepare(&map))))
        .insert_resource(SandboxMap(map))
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

pub fn follow_distance(size: f32) -> f32 {
    (size * 2.9).clamp(0.8, 4.5)
}

pub fn follow_eye(size: f32) -> f32 {
    (size * 0.55).clamp(0.12, 0.6)
}

pub struct SandboxPlugin;

impl Plugin for SandboxPlugin {
    fn build(&self, app: &mut App) {
        let s = app.world().resource::<Settings>();
        let size = models::species_length_m(s.species.data_id());
        let view = SandboxView {
            yaw: -s.heading.to_radians() + s.cam_yaw.unwrap_or(0.0).to_radians(),
            pitch: if s.overhead { OVERHEAD_PITCH } else { s.cam_pitch.map_or(DEFAULT_PITCH, |d| d.to_radians().clamp(MIN_PITCH, MAX_PITCH)) },
            max_distance: if s.overhead { OVERHEAD_MAX_DISTANCE } else { MAX_DISTANCE },
            max_pitch: if s.overhead { OVERHEAD_PITCH } else { MAX_PITCH },
            distance: s
                .cam_distance
                .unwrap_or(if s.overhead { OVERHEAD_DEFAULT_DISTANCE } else { follow_distance(size) })
                .clamp(MIN_DISTANCE, if s.overhead { OVERHEAD_MAX_DISTANCE } else { MAX_DISTANCE }),
            zoom: 0.0,
            recentring: false,
            eye: s.cam_eye.unwrap_or(follow_eye(size)),
            mode: s.cam,
            ground_mode: if s.cam == CamMode::Free { CamMode::Third } else { s.cam },
            look_pitch: -0.08,
            debug: s.debug,
        };
        app.insert_resource(view)
            .init_resource::<crate::indoor::IndoorShown>()
            .init_resource::<BelowSurface>()
            .init_resource::<CameraAudit>()
            .init_resource::<Controls>()
            .add_systems(Startup, (spawn_world, spawn_town).chain())
            .add_systems(PreUpdate, inject_presses.after(bevy::input::InputSystems).before(bevy::ui::UiSystems::Focus))
            .add_systems(
                Update,
                (
                    crate::controls::read,
                    toggles,
                    scheduled_cams,
                    crate::tour::tour,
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
            .add_systems(Update, (models::animate_creatures.after(engine::anim::drive_animation), (stroll, crowd_around.run_if(resource_exists::<Driver>)).chain().before(engine::gait::drive_gait), extra_shots, report_crowd))
            .add_systems(PostUpdate, fixed_capture_ui.before(bevy::camera::visibility::VisibilitySystems::VisibilityPropagate))
            .add_systems(Last, (report_below_surface, report_run));
    }
}

fn fixed_capture_ui(settings: Res<Settings>, mut roots: Query<&mut Visibility, (With<Node>, Without<ChildOf>)>) {
    if settings.fixed_camera.is_none() { return; }
    for mut visibility in &mut roots { *visibility = Visibility::Hidden; }
}

const KEYS_LINE: &str = "Mouse look  WASD move  Shift run  Ctrl sneak  Space jump or climb  Wheel zoom (all in: first person)  Middle click behind
Esc free cursor  M map, click it to walk there  Tab switch  G reach  L ledger  F3 detail  F4 mark  F10 video  F11 fullscreen  F12 screenshot";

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
    commands.entity(root).insert((
        LocoIntent::default(),
        Track::default(),
        engine::gait::IndividualTraits(m.traits.clone()),
        SandboxPlayer { pos: d.pos(), heading, speed: 0.0, feet: d.body.pos.z, who: d.who },
    ));
    Some(root)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn spawn_world(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
    mut surf: ResMut<Assets<crate::surface::SurfaceMaterial>>,
    mut images: ResMut<Assets<Image>>,
    (map, textures, leaf): (Res<SandboxMap>, Res<crate::tex::Textures>, Res<crate::flora::leaves::LeafMat>),
    settings: Res<Settings>,
    mut view: ResMut<SandboxView>,
    registry: Res<ModelRegistry>,
    mut crowd: ResMut<Crowd>,
    course: Option<Res<SandboxCourse>>,
    (mut preset, mut ahead): (Option<ResMut<PresetDriver>>, ResMut<crate::scene::Ahead>),
    (mut grass, mut waters): (ResMut<Assets<crate::flora::grass::GrassMaterial>>, ResMut<Assets<crate::surface::WaterMaterial>>),
    town: Option<Res<SandboxTown>>,
) {
    crate::scene::spawn_map(&mut commands, &mut meshes, &mut mats, &mut surf, &mut images, (&textures, &leaf), ahead.0.take().expect("the prepared scene"), (&mut grass, &mut waters));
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
    if let Some(t) = &town {
        driver.around = std::sync::Arc::new(crate::drive::standing_town(&map.0, &t.0, false));
    }
    driver.face_to(if routing {
        let to = settings.route.get(1).map_or(start, |r| r.at);
        (to.y - start.y).atan2(to.x - start.x)
    } else if scripted.is_some() {
        0.0
    } else {
        let deg = settings.heading.to_radians();
        deg.cos().atan2(deg.sin())
    });
    let size = driver.me().traits.length_m();
    view.eye = follow_eye(size);
    if settings.cam_distance.is_none() && !settings.overhead {
        view.distance = follow_distance(size);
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
    ids.extend(["person:7:41:178", "person:20:8:124", "pet:labrador", "pet:tabby-cat"].map(String::from));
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

#[derive(Clone, Debug)]
pub struct Press {
    from: f32,
    to: f32,
    keys: Vec<KeyCode>,
    look: Vec2,
}

impl Press {
    pub fn parse(v: &str) -> Result<Press, String> {
        let bad = || format!("--press '{v}': expected SECS[-SECS]:KEY[+KEY...], KEY a letter, F3, TAB, SPACE, SHIFT, CONTROL, ESCAPE, ARROWUP... or LOOKx,y in pixels a second");
        let (at, names) = v.split_once(':').ok_or_else(bad)?;
        let (from, to) = at.split_once('-').unwrap_or((at, at));
        let mut p = Press { from: from.parse().map_err(|_| bad())?, to: to.parse().map_err(|_| bad())?, keys: Vec::new(), look: Vec2::ZERO };
        for k in names.split('+') {
            if let Some((x, y)) = k.strip_prefix("LOOK").and_then(|l| l.split_once(',')) {
                p.look = Vec2::new(x.parse().map_err(|_| bad())?, y.parse().map_err(|_| bad())?);
                continue;
            }
            let name = |c: &KeyCode| format!("{c:?}").trim_start_matches("Key").trim_end_matches("Left").to_uppercase();
            let extra = [KeyCode::Escape, KeyCode::Enter, KeyCode::F3, KeyCode::F4];
            p.keys.push(crate::prefs::KEYS.iter().chain(&extra).copied().find(|c| name(c) == k).ok_or_else(bad)?);
        }
        Ok(p)
    }
}

fn inject_presses(time: Res<Time>, settings: Res<Settings>, mut keys: ResMut<ButtonInput<KeyCode>>, mut motion: ResMut<bevy::input::mouse::AccumulatedMouseMotion>, mut held: Local<Vec<KeyCode>>, mut done: Local<Vec<bool>>) {
    let now = time.elapsed_secs();
    done.resize(settings.presses.len(), false);
    let mut down: Vec<KeyCode> = Vec::new();
    for (p, done) in settings.presses.iter().zip(done.iter_mut()) {
        if now >= p.from && (now < p.to || !*done) {
            down.extend(p.keys.iter().copied());
            motion.delta += p.look * time.delta_secs();
            *done = true;
        }
    }
    for k in held.iter().filter(|k| !down.contains(k)) {
        keys.release(*k);
    }
    for k in &down {
        keys.press(*k);
    }
    *held = down;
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

fn toggles(binds: Option<crate::prefs::Binds>, keys: Res<ButtonInput<KeyCode>>, mut view: ResMut<SandboxView>, dev: Option<Res<crate::devlevel::DevWorld>>) {
    let playing = dev.is_some_and(|d| d.playing);
    if keys.just_pressed(KeyCode::KeyF) && !playing {
        let m = if view.free_cam() { view.ground_mode } else { CamMode::Free };
        view.set_mode(m);
    }
    if !playing && keys.just_pressed(KeyCode::KeyC) || binds.is_some_and(|b| b.open() && b.just_pressed(crate::prefs::Act::View)) {
        let m = view.mode.next(playing);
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
    controls: Res<Controls>,
    mut pointer: ResMut<crate::pointer::Pointer>,
    time: Res<Time>,
    mut view: ResMut<SandboxView>,
    mut driver: ResMut<Driver>,
    mut script: Option<ResMut<ScriptRun>>,
    mut probe: Option<ResMut<ProbeRun>>,
    mut exit: MessageWriter<AppExit>,
    mut behind: ResMut<Behind>,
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
    *jump |= controls.jump && !view.free_cam();
    let scripted = script.as_ref().is_some_and(|s| !s.script.finished);
    let moving = controls.wish != Vec2::ZERO || view.free_cam();
    if moving {
        pointer.goal = None;
    }
    let goal = pointer.steer(driver.pos(), time.delta_secs());
    let typed = match goal {
        Some((dir, run)) => Input { dir, run, sneak: controls.sneak, ..Input::default() },
        None if view.free_cam() => Input::default(),
        None => Input { dir: controls.heading(view.yaw), run: controls.run, sneak: controls.sneak, jump: false, cut: !controls.jump_held, manual: true },
    };
    *acc = (*acc + time.delta_secs().min(0.1)).min(6.0 * TICK);
    let mut ticks = (0, 0);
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
        let passed = match dev.as_mut() {
            Some(dw) => dw.tick(&mut driver, input),
            None => {
                driver.tick(input, TICK);
                (1, 1)
            }
        };
        ticks = (ticks.0 + passed.0, ticks.1 + passed.1);
    }
    behind.pass(time.delta_secs(), ticks);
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
    view.eye = follow_eye(size);
    if settings.cam_distance.is_none() && !settings.overhead {
        view.distance = follow_distance(size);
    }
}

fn animate_player(time: Res<Time>, driver: Res<Driver>, behind: Res<Behind>, mut q: Query<(&mut Transform, &mut SandboxPlayer, &mut Track, &mut LocoIntent)>) {
    let Ok((mut t, mut p, mut track, mut intent)) = q.single_mut() else { return };
    *intent = track.follow(&driver, behind.me, time.delta_secs(), &mut t);
    p.pos = driver.pos();
    p.feet = driver.body.pos.z;
    p.heading = MapVec2::new(driver.body.heading.cos(), driver.body.heading.sin());
    p.speed = driver.speed;
}

fn check_feet(driver: Res<Driver>, mut below: ResMut<BelowSurface>, q: Query<(&Transform, &SandboxPlayer)>) {
    let Ok((t, p)) = q.single() else { return };
    if matches!(driver.body.mode, sim::motion::Mode::Climbing { .. } | sim::motion::Mode::Vault { .. }) {
        return;
    }
    let surface = driver.world.stand_height(driver.traits(), p.pos, t.translation.y);
    if t.translation.y < surface - 0.02 {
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

#[derive(Default)]
struct Chase {
    mode: Option<CamMode>,
    pivot: Vec3,
    up: engine::chain::Spring,
    rise: f32,
    feet: f32,
    room: f32,
    pitch: f32,
    tight: f32,
    unlooked: f32,
    glide: f32,
    lift: engine::chain::Spring,
    widen: engine::chain::Spring,
    cut: Vec4,
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn camera(
    controls: Res<Controls>,
    time: Res<Time>,
    mut view: ResMut<SandboxView>,
    prefs: Res<crate::prefs::Prefs>,
    settings: Res<Settings>,
    driver: Res<Driver>,
    script: Option<Res<ScriptRun>>,
    dev: Option<Res<crate::devlevel::DevWorld>>,
    probe: Option<Res<ProbeRun>>,
    mut audit: ResMut<CameraAudit>,
    mut player: Query<(&Transform, &SandboxPlayer, &mut Visibility), Without<FollowCamera>>,
    mut cam: Query<(&mut Transform, &mut Projection), With<FollowCamera>>,
    mut surfaces: ResMut<Assets<crate::surface::SurfaceMaterial>>,
    mut chase: Local<Chase>,
) {
    let (Ok((p, sp, mut model_vis)), Ok((mut t, mut proj))) = (player.single_mut(), cam.single_mut()) else { return };
    let entered = chase.mode.replace(view.mode) != Some(view.mode);
    if let Some(pose) = crate::camera::fixed_pose(&settings, driver.world.map()) {
        *t = pose;
        *model_vis = Visibility::Hidden;
        if let Projection::Perspective(pp) = proj.as_mut() { pp.fov = settings.cam_fov.map_or(1.0, f32::to_radians); }
        if entered {
            println!("cam-trace fixed: cam ({:.2},{:.2},{:.2}) ground-relative eye {:.2}; vertical FOV {:.3}deg; actor-follow and collision correction disabled", t.translation.x, -t.translation.z, t.translation.y, settings.fixed_camera.unwrap().2, settings.cam_fov.unwrap_or(1.0f32.to_degrees()));
        }
        return;
    }
    let p = *p;
    let dt = time.delta_secs();
    let k = |rate: f32| 1.0 - (-rate * dt).exp();
    match view.mode {
        CamMode::Third if controls.zoom > 0.0 && view.distance <= MIN_DISTANCE * 1.1 => view.set_mode(CamMode::First),
        CamMode::First if controls.zoom < 0.0 => {
            view.set_mode(CamMode::Third);
            view.zoom = (MIN_DISTANCE + 0.8) / view.distance;
        }
        _ => {}
    }
    let want_vis = if view.mode == CamMode::First || view.mode == CamMode::Third && chase.room <= HIDE_M && !entered { Visibility::Hidden } else { Visibility::Inherited };
    if *model_vis != want_vis {
        *model_vis = want_vis;
    }
    if let Projection::Perspective(pp) = proj.as_mut() {
        let fov = settings.cam_fov.map(f32::to_radians).unwrap_or(prefs.fov.to_radians() + if view.mode == CamMode::First { FP_WIDER } else { 0.0 });
        if pp.fov != fov {
            pp.fov = fov;
        }
    }
    let steered = script.as_ref().is_some_and(|s| !s.script.finished) || probe.as_ref().is_some_and(|p| !p.probe.finished()) || dev.as_ref().is_some_and(|d| d.script.as_ref().is_some_and(|s| !s.finished()));
    let heading_yaw = yaw_for_heading(sp.heading);
    let (feet, fresh) = (p.translation.y, entered || (p.translation - chase.pivot).length() > 4.0);
    if fresh {
        (chase.pivot, chase.up, chase.rise, chase.glide) = (p.translation, engine::chain::Spring { x: feet, v: 0.0 }, 0.0, 0.0);
    } else {
        chase.rise += ((feet - chase.feet) / dt.max(1e-4) - chase.rise).clamp(-4.0, 4.0) * k(5.0);
    }
    chase.feet = feet;
    chase.up.x += chase.rise * dt;
    let y = chase.up.to(feet, 10.0, dt);
    chase.pivot = chase.pivot.lerp(p.translation, k(24.0)).with_y(y);
    match view.mode {
        CamMode::Free => {
            if entered {
                let mut at = free_start_pose(view.yaw, p.translation).translation;
                at.y = at.y.max(roofs_near(driver.world.map(), MapVec2::new(at.x, -at.z), FREE_ROOF_RADIUS_M) + FREE_ROOF_CLEAR_M);
                *t = Transform::from_translation(at).looking_at(p.translation, Vec3::Y);
            }
            let (yaw, pitch, _) = t.rotation.to_euler(EulerRot::YXZ);
            t.rotation = Quat::from_euler(EulerRot::YXZ, yaw + controls.look.x, (pitch + controls.look.y).clamp(-1.5, 1.5), 0.0);
            let fast = if controls.run { 4.0 } else { 1.0 };
            let moved = t.rotation * Vec3::new(controls.wish.x, 0.0, -controls.wish.y) + Vec3::Y * (controls.jump_held as i32 - controls.sneak as i32) as f32;
            t.translation += moved * FREE_SPEED * fast * dt;
            t.translation.y = t.translation.y.max(0.1);
            return;
        }
        CamMode::First => {
            let climbing = matches!(driver.body.mode, sim::motion::Mode::Climbing { .. });
            if steered {
                view.yaw = ease_angle(view.yaw, heading_yaw, if entered { 1.0 } else { k(FP_TURN_RATE) });
                let want_pitch = if climbing { FP_CLIMB_PITCH } else { -0.08 };
                view.look_pitch += (want_pitch - view.look_pitch) * k(4.0);
            } else {
                view.yaw += controls.look.x;
                view.look_pitch = (view.look_pitch + controls.look.y).clamp(-1.3, 1.3);
            }
            let len = driver.me().traits.length_m();
            let body = chase.pivot + Vec3::Y * (len * FP_EYE_SHARE).clamp(0.05, 0.9);
            let ahead = Vec3::new(-view.yaw.sin(), 0.0, -view.yaw.cos());
            let room = drive::with_open(&driver.world, body, || drive::camera_room(&driver, body, ahead, len * FP_AHEAD_SHARE));
            t.translation = body + ahead * room.0;
            t.rotation = Quat::from_euler(EulerRot::YXZ, view.yaw, view.look_pitch, 0.0);
            audit.frames += 1;
            audit.inside += drive::with_open(&driver.world, body, || drive::inside_building(&driver.world, t.translation)) as u32;
            return;
        }
        CamMode::Third => {}
    }
    if settings.stress > 0 {
        view.yaw += 0.35 * dt;
    }
    if steered && matches!(settings.script.as_deref(), Some("route" | "explore")) && sp.speed > 0.2 {
        view.yaw = ease_angle(view.yaw, heading_yaw, k(CHASE_TURN_RATE));
    }
    chase.unlooked = if controls.look == Vec2::ZERO && sp.speed > ASSIST_FROM_MS { chase.unlooked + dt } else { 0.0 };
    let astray = ease_angle(0.0, heading_yaw - view.yaw, 1.0);
    let glide = if prefs.follow && settings.cam_yaw.is_none() && !steered && chase.unlooked > ASSIST_AFTER_S { (1.2 * astray).clamp(-ASSIST_RATE, ASSIST_RATE) } else { 0.0 };
    chase.glide += (glide - chase.glide) * k(3.0);
    view.yaw += chase.glide * dt;
    view.recentring = (view.recentring || controls.recentre) && controls.look == Vec2::ZERO && astray.abs() > 0.02;
    if view.recentring {
        view.yaw = ease_angle(view.yaw, heading_yaw, k(9.0));
        view.pitch += (DEFAULT_PITCH - view.pitch) * k(9.0);
    }
    view.yaw += controls.look.x;
    view.pitch = (view.pitch - controls.look.y).clamp(MIN_PITCH, view.max_pitch);
    let base = if view.zoom > 0.0 { view.zoom } else { 1.0 };
    let goal = (view.distance * base * (1.0 - controls.zoom)).clamp(MIN_DISTANCE, view.max_distance);
    let eased = view.distance + (goal - view.distance) * k(12.0);
    view.zoom = goal / eased.max(MIN_DISTANCE);
    view.distance = eased;
    let hung = matches!(driver.body.mode, sim::motion::Mode::Climbing { .. });
    let afloat = driver.world.afloat(driver.traits(), driver.pos()).is_some();
    let lift = chase.lift.to(if hung { 0.5 * driver.traits().length_m() } else { 0.0 }, 4.0, dt);
    let widen = 1.0 + chase.widen.to(if hung || afloat { 0.3 } else { 0.0 }, 3.0, dt);
    let target = chase.pivot + Vec3::Y * (view.eye + lift);
    let far = view.distance * widen;
    let w = &driver.world;
    let need = drive::pitch_over_ground(w, target - Vec3::Y * 0.7 * view.eye, Vec3::new(view.yaw.sin(), 0.0, view.yaw.cos()), far).max(view.pitch);
    chase.pitch = if fresh { need } else { chase.pitch + (need - chase.pitch) * k(if need > chase.pitch { 12.0 } else { 3.0 }) }.max(view.pitch);
    let back = |yaw: f32, pitch: f32| Vec3::new(yaw.sin() * pitch.cos(), pitch.sin(), yaw.cos() * pitch.cos());
    let (pitch, hard, soft) = drive::with_open(w, target, || {
        let (_, plain) = drive::camera_room(&driver, target, back(view.yaw, chase.pitch), far);
        let cramped = ((CRAMPED_M - plain) / (CRAMPED_M - HIDE_M)).clamp(0.0, 1.0);
        chase.tight = if fresh { cramped } else { chase.tight + (cramped - chase.tight) * k(5.0) };
        let pitch = chase.pitch + (CRAMPED_PITCH - chase.pitch).max(0.0) * chase.tight;
        let (hard, mut soft) = drive::camera_room(&driver, target, back(view.yaw, pitch), far);
        for (turn, trust) in [(0.15, 0.7), (0.35, 0.4), (0.6, 0.2)] {
            for side in [-1.0, 1.0] {
                let (_, room) = drive::camera_room(&driver, target, back(view.yaw + side * turn, pitch), far);
                soft = soft.min(far + (room - far) * trust);
            }
        }
        (pitch, hard, soft)
    });
    let rate = if soft < chase.room { 8.0 } else { 2.5 };
    let eased = chase.room + ((soft - chase.room) * k(rate)).max(-PULL_MS * dt);
    chase.room = if fresh { hard } else { eased.min(hard) };
    let eye = |room: f32| target + back(view.yaw, pitch) * room;
    let veiled = drive::with_open(w, target, || {
        let clear = |r: f32| !drive::inside_scenery(&driver, eye(r), target);
        let out = (0..).map(|k| chase.room + 0.01 * k as f32).take_while(|r| *r <= soft.min(hard) + 1e-3);
        let closer = (1..).map(|k| chase.room - 0.01 * k as f32).take_while(|r| *r > 0.12);
        chase.room = out.chain(closer).find(|r| clear(*r)).unwrap_or(0.15f32.min(chase.room));
        drive::veiled(&driver, target, back(view.yaw, pitch), chase.room)
    });
    t.translation = eye(chase.room);
    let size = driver.traits().length_m();
    let cut = if veiled { Vec4::new((chase.room * 10.0).round() / 10.0, 0.9 * size, 0.8 * size, 0.0) } else { Vec4::ZERO };
    if chase.cut != cut {
        chase.cut = cut;
        for (_, m) in surfaces.iter_mut() {
            m.extension.cut = cut;
        }
    }
    t.rotation = Quat::from_euler(EulerRot::YXZ, view.yaw, -pitch, 0.0);
    audit.frames += 1;
    audit.adjusted += (chase.room < far - 0.02) as u32;
    let (inside, close) = drive::with_open(w, target, || (drive::inside_building(w, t.translation), drive::near_wall(w, t.translation, drive::CAM_CLEARANCE * 0.5)));
    audit.inside += inside as u32;
    audit.close += close as u32;
    audit.in_scenery += drive::inside_scenery(&driver, t.translation, target) as u32;
}

const DEFAULT_PITCH: f32 = 0.22;
const ASSIST_AFTER_S: f32 = 0.8;
const ASSIST_FROM_MS: f32 = 0.3;
const ASSIST_RATE: f32 = 0.6;
const PULL_MS: f32 = 3.0;
const HIDE_M: f32 = 0.3;
const CRAMPED_M: f32 = 1.2;
const CRAMPED_PITCH: f32 = 1.0;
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
