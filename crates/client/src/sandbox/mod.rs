mod cam;
mod harness;
mod hud;
mod town;

use std::process::ExitCode;

use bevy::app::AppExit;
use bevy::prelude::*;
use bevy::window::{CursorGrabMode, CursorOptions, PrimaryWindow};
use sim::map::{MapData, Vec2 as MapVec2};
use sim::motion::course::Course;

use crate::controls::Controls;
use crate::drive::{Driver, Input, Script, TICK};
use crate::engine::track::{Behind, Track};
use crate::engine::{self, LocoIntent, ModelRegistry};
use crate::geom::to_bevy;
use crate::models;
use crate::screen::{AppPhase, Persistent};
use crate::Settings;

pub use cam::{follow_distance, follow_eye, yaw_for_heading, CamMode, CameraAudit, SandboxView};
pub use harness::Press;

pub const DEFAULT_MAP_SIZE_M: f32 = area::DEFAULT_SIZE_M as f32;
const SCRIPT_LINGER_S: f32 = 1.5;
const ROSTER_KEYS: [KeyCode; 9] = [KeyCode::Digit1, KeyCode::Digit2, KeyCode::Digit3, KeyCode::Digit4, KeyCode::Digit5, KeyCode::Digit6, KeyCode::Digit7, KeyCode::Digit8, KeyCode::Digit9];

#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub enum WorldEnter { Load, Spawn, After }

pub struct BuiltWorld {
    pub settings: Settings,
    pub map: MapData,
    pub prepared: crate::scene::Prepared,
    pub town: Option<sim::humans::TownPlan>,
    pub course: Option<Course>,
    pub driver: Option<Driver>,
    pub dev: Option<crate::devlevel::DevWorld>,
    pub fog: Option<crate::minimap::Fog>,
}

#[derive(Resource, Default)]
pub struct PendingWorld(pub Option<BuiltWorld>);
#[derive(Resource)]
pub struct SandboxMap(pub MapData);
#[derive(Resource, Clone, Copy)]
pub struct SandboxCourse(pub Course);
#[derive(Resource)]
pub struct SandboxTown(pub sim::humans::TownPlan);
#[derive(Resource)]
pub struct PresetDriver(pub Option<Driver>);
#[derive(Resource)]
pub struct ScriptRun { script: Script, finished_at: Option<f32> }
#[derive(Resource)]
pub struct ProbeRun { probe: crate::probe::Probe, finished_at: Option<f32> }
#[derive(Resource, Default)]
pub struct BelowSurface { pub frames: u32 }
#[derive(Resource, Default)]
pub struct DriveState { acc: f32, jump: bool }

#[derive(Component)]
pub struct SandboxPlayer {
    pub pos: MapVec2,
    pub heading: MapVec2,
    pub speed: f32,
    pub feet: f32,
    who: usize,
}

pub fn course_origin(map: &MapData) -> Option<MapVec2> {
    const MARGIN: f32 = 1.5;
    let (ex, ey) = sim::motion::course::EXTENT;
    let free = |o: MapVec2| -> bool {
        let (x0, y0, x1, y1) = (o.x - MARGIN, o.y - MARGIN, o.x + ex + MARGIN, o.y + ey + MARGIN);
        if x0 < 1.0 || y0 < 1.0 || x1 > map.width - 1.0 || y1 > map.height - 1.0 { return false; }
        let inside = |p: MapVec2| p.x >= x0 && p.x <= x1 && p.y >= y0 && p.y <= y1;
        let mut y = y0;
        while y <= y1 {
            let mut x = x0;
            while x <= x1 {
                let p = MapVec2::new(x, y);
                if map.is_blocked(p) || map.surface_height(p) > sim::map::GRASS_TOP + 1e-3 { return false; }
                x += 1.0;
            }
            y += 1.0;
        }
        let fence_in = |f: &sim::map::Fence| f.points.windows(2).any(|w| {
            let n = (w[1].x - w[0].x).hypot(w[1].y - w[0].y).ceil().max(1.0) as usize;
            (0..=n).any(|i| { let t = i as f32 / n as f32; inside(MapVec2::new(w[0].x + (w[1].x - w[0].x) * t, w[0].y + (w[1].y - w[0].y) * t)) })
        });
        !map.props.iter().any(|p| inside(p.pos)) && !map.fences.iter().any(fence_in)
    };
    let c = |o: MapVec2| MapVec2::new(o.x - ex / 2.0, o.y - ey / 2.0);
    (0..=40).find_map(|ring| {
        let (r, n) = (ring as f32 * 5.0, if ring == 0 { 1 } else { 16 });
        (0..n).map(|k| { let a = k as f32 * std::f32::consts::TAU / n as f32; c(MapVec2::new(map.spawn.x + a.cos() * r, map.spawn.y + a.sin() * r)) }).find(|&o| free(o))
    })
}

pub(crate) fn prepare_map(map: &mut MapData, settings: &Settings) -> crate::scene::Prepared {
    if let Some((x, y, _)) = settings.fixed_camera {
        let cam = sim::map::Vec2::new(x, y);
        map.retain_yard_objects(|_, o| if o.kind == sim::map::YardKind::Car { o.outline.iter().all(|p| (p.x - x).hypot(p.y - y) > 8.0) } else { o.source != sim::map::Source::Generated || !sim::map::point_in_polygon(cam, &o.outline) });
        map.build_index();
    }
    crate::scene::prepare(map)
}

pub(crate) fn build_world(pipe: &place::Pipeline, mut settings: Settings, on_preview: &mut dyn FnMut(&MapData)) -> Result<BuiltWorld, String> {
    let started = std::time::Instant::now();
    let (mut map, area) = match settings.bbox {
        Some(b) => {
            println!("sandbox: bbox {:.6},{:.6},{:.6},{:.6}", b.0, b.1, b.2, b.3);
            let k = place::box_square(b)?;
            let (m, a) = pipe.at(k.lat, k.lon, k.size_m, mapgen::DEFAULT_SEED)?;
            (m, Some((k, a)))
        }
        None => (pipe.load_sized(&settings.map, mapgen::DEFAULT_SEED, settings.size as f64)?, None),
    };
    on_preview(&map);
    let town = area.and_then(|(k, a)| {
        let spec = place::PlanSpec { when: town::when(settings.day_of_year, settings.hour.unwrap_or(crate::lighting::DEFAULT_HOUR)), residents: None, stage: "life".into(), days: 1 };
        place::plan(&mut map, k.lat, k.lon, mapgen::surveyed_lots(&a), &spec, settings.seed).map(|g| g.plan).map_err(|e| println!("sandbox: no phase 2: {e}")).ok()
    });
    let (probing, routing) = (settings.script.as_deref() == Some("probe"), matches!(settings.script.as_deref(), Some("route" | "explore")));
    let course_script = settings.script.is_some() && !probing && !routing;
    let course = (course_script || settings.map == mapgen::TEST_MAP_NAME && settings.bbox.is_none() && !probing && !routing).then(|| course_origin(&map).map(|o| sim::motion::course::add_course(&mut map, o))).flatten();
    match &course {
        Some(c) => println!("sandbox: course at {:.0}, {:.0}", c.origin.x, c.origin.y),
        None if course_script => return Err("--script course needs a flat 22 x 14 m patch near the spawn and this map has none".into()),
        None => {}
    }
    map.validate().map_err(|e| format!("map '{}' is invalid: {e}", map.name))?;
    mapgen::stores::apply_hours(&mut map, 2, (settings.hour.unwrap_or(crate::lighting::DEFAULT_HOUR) * 60.0) as u16);
    map.build_index();
    println!("sandbox: map {:.0} m built in {:.0} ms", map.width, started.elapsed().as_secs_f64() * 1000.0);
    if let Some(name) = settings.view.clone() {
        let p = crate::views::resolve(&map, &name).ok_or_else(|| format!("--view {name}: this map has no such place"))?;
        println!("sandbox: view {name} at {:.1}, {:.1} heading {:.0}", p.at.x, p.at.y, p.heading);
        settings.at.get_or_insert((p.at.x, p.at.y));
        if settings.heading == 0.0 { settings.heading = p.heading; }
        settings.cam_distance.get_or_insert(p.distance);
        settings.cam_pitch.get_or_insert(p.pitch);
        settings.cam_eye.get_or_insert(p.eye);
    }
    (settings.menu, settings.game, settings.sandbox) = (false, false, true);
    let prepared = prepare_map(&mut map, &settings);
    Ok(BuiltWorld { settings, map, prepared, town, course, driver: None, dev: None, fog: None })
}

pub fn run(settings: Settings) -> ExitCode {
    if let Some(minutes) = settings.crowd {
        let Ok(spec) = settings.bbox.ok_or("--crowd needs --bbox".into()).and_then(place::box_square) else {
            eprintln!("hidden_neighborhood: --crowd needs a valid --bbox");
            return ExitCode::FAILURE;
        };
        println!("crowd: {}", crate::collision::crowd(mechanics::game::GameSpec { place: place::PlaceSpec::LatLon { lat: spec.lat, lon: spec.lon }, size_m: spec.size_m, seed: settings.seed, species: settings.species, residents: None }, minutes));
        return ExitCode::SUCCESS;
    }
    let collision = settings.collision.clone();
    match build_world(&place::Pipeline::default(), settings, &mut |_| {}) {
        Ok(b) if collision.is_some() => crate::collision::run(collision.as_ref().unwrap(), b.map, b.town),
        Ok(b) => run_app(b.settings.clone(), Some(b)),
        Err(e) => { eprintln!("hidden_neighborhood: sandbox map: {e}"); ExitCode::FAILURE }
    }
}

pub fn run_app(settings: Settings, initial: Option<BuiltWorld>) -> ExitCode {
    let phase = if initial.is_some() { AppPhase::World } else { AppPhase::Menu };
    let title = if settings.dev_level.is_some() { "Hidden Neighborhood - dev level" } else if initial.is_some() && !settings.game { "Hidden Neighborhood - sandbox" } else { "Hidden Neighborhood" };
    let mut app = App::new();
    app.add_plugins(crate::screen::plugins(title, &settings)).insert_state(phase).insert_resource(settings.clone()).insert_resource(PendingWorld(initial));
    if let Some(fps) = settings.fps { app.insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(std::time::Duration::from_secs_f32(1.0 / fps))); }
    if settings.trace.is_some() { app.add_plugins(crate::trace::TracePlugin); }
    let slabs = bevy::render::slab_allocator::SlabAllocatorSettings { max_slab_size: 64 << 20, large_threshold: 8 << 20, ..default() };
    app.sub_app_mut(bevy::render::RenderApp).insert_resource(bevy::render::mesh::allocator::MeshAllocatorSettings { slab_allocator_settings: slabs, ..default() });
    app.add_plugins((
        crate::screen::ScreenPlugin, crate::ui::settings::SettingsPlugin, crate::audio::AudioPlugin, engine::EnginePlugin,
        crate::lighting::LightingPlugin, crate::pointer::PointerPlugin, crate::minimap::MinimapPlugin, crate::reach_view::ReachViewPlugin,
        crate::marks::MarksPlugin, SandboxPlugin, crate::devlevel::view::DevViewPlugin, crate::play::PlayPlugin, crate::menu::MenuPlugin,
    ))
    .init_resource::<crate::FrameStats>()
    .add_systems(Update, (crate::quit_after_timer, crate::shots::timed_shots))
    .add_systems(Update, (crate::record_frame_time, crate::scene::report_budget.run_if(resource_exists::<crate::scene::BudgetReported>), crate::scene::stream.run_if(resource_exists::<crate::scene::Blocks>).run_if(any_with_component::<SandboxPlayer>).after(cam::camera)).run_if(in_state(AppPhase::World)))
    .add_systems(Last, crate::report_frame_times);
    match app.run() { AppExit::Success => ExitCode::SUCCESS, AppExit::Error(c) => ExitCode::from(c.get()) }
}

fn make_view(s: &Settings) -> SandboxView {
    let size = models::species_length_m(s.species.data_id());
    let max_d = if s.overhead { cam::OVERHEAD_MAX_DISTANCE } else { cam::MAX_DISTANCE };
    SandboxView {
        yaw: -s.heading.to_radians() + s.cam_yaw.unwrap_or(0.0).to_radians(),
        pitch: if s.overhead { cam::OVERHEAD_PITCH } else { s.cam_pitch.map_or(cam::DEFAULT_PITCH, |d| d.to_radians().clamp(cam::MIN_PITCH, cam::MAX_PITCH)) },
        max_distance: max_d,
        max_pitch: if s.overhead { cam::OVERHEAD_PITCH } else { cam::MAX_PITCH },
        distance: s.cam_distance.unwrap_or(if s.overhead { cam::OVERHEAD_DEFAULT_DISTANCE } else { follow_distance(size) }).clamp(cam::MIN_DISTANCE, max_d),
        zoom: 0.0,
        recentring: false,
        eye: s.cam_eye.unwrap_or(follow_eye(size)),
        mode: s.cam,
        ground_mode: if s.cam == CamMode::Free { CamMode::Third } else { s.cam },
        look_pitch: 0.0,
        debug: s.debug,
        jolt: 0.0,
    }
}

fn enter_world(world: &mut World) {
    let Some(b) = world.resource_mut::<PendingWorld>().0.take() else { return };
    crate::season::set_place(&b.map);
    world.insert_resource(make_view(&b.settings));
    world.insert_resource(crate::pointer::Pointer::new(!b.settings.scripted()));
    world.insert_resource(crate::reach_view::ReachState::new(b.settings.reach));
    world.insert_resource(crate::lighting::PinnedHour(b.settings.hour));
    world.insert_resource(crate::lighting::TimeOfDay::default());
    world.insert_resource(BelowSurface::default());
    world.insert_resource(CameraAudit::default());
    world.insert_resource(cam::Chase::default());
    world.insert_resource(DriveState::default());
    world.insert_resource(crate::scene::BudgetReported::default());
    world.insert_resource(Controls::default());
    world.insert_resource(crate::indoor::IndoorShown::default());
    world.insert_resource(crate::drainage::DrainShown::default());
    world.insert_resource(crate::minimap::Minimap::default());
    world.insert_resource(crate::minimap::MapMarks::default());
    world.insert_resource(crate::play::PlayUi::default());
    world.insert_resource(crate::prefs::Covered(false));
    world.insert_resource(b.settings);
    world.insert_resource(SandboxMap(b.map));
    world.insert_resource(crate::scene::Ahead(Some(b.prepared)));
    world.insert_resource(PresetDriver(b.driver));
    if let Some(t) = b.town { world.insert_resource(SandboxTown(t)); }
    if let Some(c) = b.course { world.insert_resource(SandboxCourse(c)); }
    if let Some(d) = b.dev { world.insert_resource(d); }
    if let Some(f) = b.fog { world.insert_resource(f); }
}

fn exit_world(world: &mut World) {
    let mut q = world.query_filtered::<Entity, (Without<ChildOf>, Without<Persistent>, Or<(With<Transform>, With<Node>, With<Visibility>)>)>();
    for e in q.iter(world).collect::<Vec<_>>() { if let Ok(ec) = world.get_entity_mut(e) { ec.despawn(); } }
    let mut s = world.query_filtered::<Entity, With<crate::ui::settings::SettingsRoot>>();
    for e in s.iter(world).collect::<Vec<_>>() { if let Ok(ec) = world.get_entity_mut(e) { ec.despawn(); } }
    for mut c in world.query_filtered::<&mut CursorOptions, With<PrimaryWindow>>().iter_mut(world) { (c.grab_mode, c.visible) = (CursorGrabMode::None, true); }
    if let Some(h) = world.get_resource::<crate::flora::leaves::LeafMat>().map(|m| m.0.clone()) {
        if let Some(mut m) = world.resource_mut::<Assets<crate::flora::leaves::LeafMaterial>>().get_mut(&h) {
            m.extension.reach = Vec4::ZERO;
        }
    }
    world.insert_resource(crate::ui::settings::SettingsUi::default());
    world.insert_resource(crate::ui::widgets::Nav::default());
    world.insert_resource(crate::prefs::Covered(true));
    world.insert_resource(crate::creature::Nursery::default());
    world.insert_resource(Behind::default());
    world.insert_resource(crate::pointer::Pointer::default());
    world.insert_resource(crate::marks::Marks::default());
    crate::drainage::reset_drain_visuals(world);
    world.remove_resource::<SandboxMap>();
    world.remove_resource::<SandboxTown>();
    world.remove_resource::<SandboxCourse>();
    world.remove_resource::<PresetDriver>();
    world.remove_resource::<Driver>();
    world.remove_resource::<crate::devlevel::DevWorld>();
    world.remove_resource::<ScriptRun>();
    world.remove_resource::<ProbeRun>();
    world.remove_resource::<crate::scene::Ahead>();
    world.remove_resource::<crate::scene::SceneMats>();
    world.remove_resource::<crate::scene::Lamps>();
    world.remove_resource::<crate::scene::IndoorMat>();
    world.remove_resource::<crate::scene::SceneStats>();
    world.remove_resource::<crate::scene::Blocks>();
    world.remove_resource::<crate::scene::BudgetReported>();
    world.remove_resource::<crate::car::Fleet>();
    world.remove_resource::<crate::minimap::Fog>();
    world.remove_resource::<crate::reach_view::ReachFrom>();
    world.remove_resource::<crate::flora::Grove>();
    world.remove_resource::<crate::flora::TendState>();
    world.remove_resource::<crate::flora::grass::Meadow>();
    world.remove_resource::<crate::signs::SignMat>();
    world.remove_resource::<crate::lighting::SkyMats>();
    world.remove_resource::<cam::Chase>();
    world.remove_resource::<DriveState>();
}

pub struct SandboxPlugin;

impl Plugin for SandboxPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<crate::indoor::IndoorShown>()
            .init_resource::<crate::drainage::DrainShown>()
            .init_resource::<Controls>()
            .configure_sets(OnEnter(AppPhase::World), (WorldEnter::Load, WorldEnter::Spawn, WorldEnter::After).chain())
            .add_systems(OnEnter(AppPhase::World), (enter_world.in_set(WorldEnter::Load), spawn_world.in_set(WorldEnter::Spawn), town::spawn_town.in_set(WorldEnter::After)))
            .add_systems(OnExit(AppPhase::World), exit_world)
            .add_systems(PreUpdate, harness::inject_presses.run_if(in_state(AppPhase::World)).run_if(|s: Res<Settings>| !s.presses.is_empty()).after(bevy::input::InputSystems).before(bevy::ui::UiSystems::Focus))
            .add_systems(
                Update,
                (
                    crate::controls::read, toggles, harness::scheduled_cams.run_if(|s: Res<Settings>| !s.cam_at.is_empty()),
                    drive_player, swap_model, animate_player.before(engine::anim::drive_animation).before(engine::gait::drive_gait),
                    check_feet, crate::shots::manifest_shots, show_indoors, show_drainage, cam::camera, hud::update_hud.run_if(|s: Res<Settings>| !s.game), hud::update_overlay,
                ).chain().run_if(in_state(AppPhase::World)).run_if(resource_exists::<Driver>),
            )
            .add_systems(Update, (models::animate_creatures.after(engine::anim::drive_animation), (town::stroll, town::crowd_around.run_if(resource_exists::<Driver>)).chain().before(engine::gait::drive_gait)).run_if(in_state(AppPhase::World)))
            .add_systems(PostUpdate, harness::fixed_capture_ui.run_if(in_state(AppPhase::World)).run_if(|s: Res<Settings>| s.fixed_camera.is_some() || s.shot_manifest.is_some()).before(bevy::camera::visibility::VisibilitySystems::VisibilityPropagate))
            .add_systems(Last, (harness::report_below_surface, harness::report_run));
    }
}

fn facing(h: MapVec2) -> Quat { Quat::from_rotation_y((-h.x).atan2(h.y)) }

fn spawn_animal(commands: &mut Commands, registry: &ModelRegistry, d: &Driver) -> Option<Entity> {
    let m = d.me();
    let heading = MapVec2::new(d.body.heading.cos(), d.body.heading.sin());
    let at = Transform::from_translation(to_bevy(d.pos(), d.body.pos.z)).with_rotation(facing(heading));
    let root = registry.spawn(commands, &engine::source::individual_model_id(&m.who), m.traits.length_m(), at, "player animal")?;
    commands.entity(root).insert((LocoIntent::default(), Track::default(), engine::gait::IndividualTraits(m.traits.clone()), SandboxPlayer { pos: d.pos(), heading, speed: 0.0, feet: d.body.pos.z, who: d.who }));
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
    course: Option<Res<SandboxCourse>>,
    (mut preset, mut ahead): (Option<ResMut<PresetDriver>>, ResMut<crate::scene::Ahead>),
    (mut grass, mut waters): (ResMut<Assets<crate::flora::grass::GrassMaterial>>, ResMut<Assets<crate::surface::WaterMaterial>>),
    town: Option<Res<SandboxTown>>,
) {
    crate::scene::spawn_map(&mut commands, &mut meshes, &mut mats, &mut surf, &mut images, (&textures, &leaf), ahead.0.take().expect("the prepared scene"), (&mut grass, &mut waters));
    if settings.overhead { println!("sandbox: overhead route markers: {:?}", crate::route_markers::spawn(&mut commands, &mut meshes, &mut mats, &map.0)); }
    crate::camera::spawn_camera(commands.reborrow(), Res::clone(&settings));
    let (probing, routing, exploring) = (settings.script.as_deref() == Some("probe"), settings.script.as_deref() == Some("route") && !settings.route.is_empty(), settings.script.as_deref() == Some("explore"));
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
        Err(e) => { eprintln!("hidden_neighborhood: sandbox: {e}"); commands.write_message(AppExit::Error(std::num::NonZeroU8::new(1).unwrap())); return; }
    };
    if let Some(t) = &town { driver.around = std::sync::Arc::new(crate::drive::standing_town(&map.0, &t.0, false)); }
    driver.face_to(if routing { let to = settings.route.get(1).map_or(start, |r| r.at); (to.y - start.y).atan2(to.x - start.x) } else if scripted.is_some() { 0.0 } else { let deg = settings.heading.to_radians(); deg.cos().atan2(deg.sin()) });
    let size = driver.me().traits.length_m();
    view.eye = follow_eye(size);
    if settings.cam_distance.is_none() && !settings.overhead { view.distance = follow_distance(size); }
    if spawn_animal(&mut commands, &registry, &driver).is_none() {
        eprintln!("hidden_neighborhood: no model for species '{}'", driver.me().who.species);
        commands.write_message(AppExit::Error(std::num::NonZeroU8::new(1).unwrap()));
        return;
    }
    println!("sandbox: {} the {} (mass {:.2} kg, squeeze {:.1} cm, take-off {:.2} m/s, run {:.2} m/s) on {} ({:.0} x {:.0} m), camera {}, debug {}", driver.me().who.name, driver.me().who.species, driver.me().traits.mass_kg, driver.me().traits.squeeze_cm, driver.me().traits.take_off_ms, driver.me().traits.run_ms, map.0.name, map.0.width, map.0.height, view.mode.label(), if view.debug { "on" } else { "off" });
    if exploring {
        println!("sandbox: exploring for {:.0} s (seed {})", settings.explore_secs, settings.seed);
        commands.insert_resource(ScriptRun { script: Script::explore(&map.0, settings.seed, settings.explore_secs), finished_at: None });
    } else if routing {
        println!("sandbox: scripted route over {} waypoint(s)", settings.route.len());
        commands.insert_resource(ScriptRun { script: Script::route(&settings.route), finished_at: None });
        let h = driver.body.heading;
        view.yaw = yaw_for_heading(MapVec2::new(h.cos(), h.sin()));
    } else if let (Some(c), Some(name)) = (scripted, settings.script.as_deref()) {
        commands.insert_resource(ScriptRun { script: Script::scenario(name, &c.0).unwrap_or_else(|| Script::course(&c.0)), finished_at: None });
        println!("sandbox: scripted run '{name}' over the course");
    }
    if probing {
        match crate::probe::Probe::new(settings.spots.clone(), view.yaw) {
            Ok(probe) => { commands.insert_resource(ProbeRun { probe, finished_at: None }); println!("sandbox: probe run over {} spot(s)", settings.spots.len()); }
            Err(e) => { eprintln!("hidden_neighborhood: {e}"); commands.write_message(AppExit::Error(std::num::NonZeroU8::new(1).unwrap())); return; }
        }
    }
    commands.insert_resource(crate::reach_view::ReachFrom(start));
    commands.insert_resource(driver);
    hud::spawn_hud(&mut commands, &settings, &view);
}

fn toggles(binds: Option<crate::prefs::Binds>, keys: Res<ButtonInput<KeyCode>>, covered: Res<crate::prefs::Covered>, mut view: ResMut<SandboxView>, dev: Option<Res<crate::devlevel::DevWorld>>) {
    if covered.0 { return; }
    let playing = dev.is_some_and(|d| d.playing);
    if keys.just_pressed(KeyCode::KeyF) && !playing { let m = if view.free_cam() { view.ground_mode } else { CamMode::Free }; view.set_mode(m); }
    if !playing && keys.just_pressed(KeyCode::KeyC) || binds.is_some_and(|b| b.open() && b.just_pressed(crate::prefs::Act::View)) { let m = view.mode.next(playing); view.set_mode(m); }
    if keys.just_pressed(KeyCode::F3) { view.debug = !view.debug; }
}

#[allow(clippy::too_many_arguments)]
pub fn drive_player(
    keys: Res<ButtonInput<KeyCode>>,
    controls: Res<Controls>,
    covered: Res<crate::prefs::Covered>,
    mut pointer: ResMut<crate::pointer::Pointer>,
    time: Res<Time>,
    mut view: ResMut<SandboxView>,
    mut driver: ResMut<Driver>,
    mut script: Option<ResMut<ScriptRun>>,
    mut probe: Option<ResMut<ProbeRun>>,
    mut exit: MessageWriter<AppExit>,
    mut behind: ResMut<Behind>,
    mut state: ResMut<DriveState>,
    mut dev: Option<ResMut<crate::devlevel::DevWorld>>,
) {
    let playing = dev.as_ref().is_some_and(|d| d.playing);
    if !playing && !covered.0 {
        if keys.just_pressed(KeyCode::Tab) { let next = driver.next_member(); driver.switch_to(next); }
        for (i, k) in ROSTER_KEYS.iter().enumerate() { if keys.just_pressed(*k) { driver.switch_to(i); } }
    }
    state.jump |= controls.jump && !view.free_cam();
    let scripted = script.as_ref().is_some_and(|s| !s.script.finished);
    if controls.wish != Vec2::ZERO || view.free_cam() { pointer.goal = None; }
    let typed = match pointer.steer(driver.pos(), time.delta_secs()) {
        Some((dir, run)) => Input { dir, run, sneak: controls.sneak, ..Input::default() },
        None if view.free_cam() => Input::default(),
        None => Input { dir: controls.heading(view.yaw), run: controls.run, sneak: controls.sneak, jump: false, cut: !controls.jump_held, manual: true },
    };
    state.acc = (state.acc + time.delta_secs().min(0.1)).min(6.0 * TICK);
    let mut ticks = (0, 0);
    while state.acc >= TICK {
        state.acc -= TICK;
        let input = match (probe.as_mut(), script.as_mut()) {
            (Some(p), _) if !p.probe.finished() => { let step = p.probe.step(&mut driver, TICK); if let Some(yaw) = step.and_then(|s| s.yaw) { view.yaw = yaw; } step.map(|s| s.input) }
            (_, Some(s)) if scripted => s.script.input(&mut driver, TICK),
            _ => Some(Input { jump: std::mem::take(&mut state.jump), ..typed }),
        }
        .unwrap_or_default();
        let passed = match dev.as_mut() { Some(dw) => dw.tick(&mut driver, input), None => { driver.tick(input, TICK); (1, 1) } };
        ticks = (ticks.0 + passed.0, ticks.1 + passed.1);
    }
    behind.pass(time.delta_secs(), ticks);
    for line in driver.take_new_lines() { println!("sandbox: {line}"); }
    if let Some(dw) = dev.as_mut() { for line in dw.take_new_lines() { println!("dev: {line}"); } }
    if let Some(s) = script.as_mut() {
        if s.script.finished && s.finished_at.is_none() {
            s.finished_at = Some(time.elapsed_secs());
            println!("sandbox: script finished: {}", Script::summary(&driver));
            if let Some(e) = &s.script.explore { println!("sandbox: explore summary: {}", e.summary(&driver)); }
        }
        if s.finished_at.is_some_and(|t| time.elapsed_secs() - t >= SCRIPT_LINGER_S) { exit.write(AppExit::Success); }
    }
    if let Some(p) = probe.as_mut() {
        if p.probe.finished() && p.finished_at.is_none() {
            p.finished_at = Some(time.elapsed_secs());
            println!("sandbox: probe finished: {}", p.probe.summary());
        }
        if p.finished_at.is_some_and(|t| time.elapsed_secs() - t >= SCRIPT_LINGER_S) {
            exit.write(if p.probe.passed() { AppExit::Success } else { AppExit::Error(std::num::NonZeroU8::new(2).unwrap()) });
        }
    }
}

fn swap_model(mut commands: Commands, driver: Res<Driver>, registry: Res<ModelRegistry>, mut view: ResMut<SandboxView>, settings: Res<Settings>, player: Query<(Entity, &SandboxPlayer)>) {
    let Ok((e, p)) = player.single() else { return };
    if p.who == driver.who { return; }
    commands.entity(e).despawn();
    if spawn_animal(&mut commands, &registry, &driver).is_none() { eprintln!("hidden_neighborhood: no model for species '{}'", driver.me().who.species); }
    let size = driver.me().traits.length_m();
    view.eye = follow_eye(size);
    if settings.cam_distance.is_none() && !settings.overhead { view.distance = follow_distance(size); }
}

fn animate_player(time: Res<Time>, driver: Res<Driver>, behind: Res<Behind>, mut q: Query<(&mut Transform, &mut SandboxPlayer, &mut Track, &mut LocoIntent)>) {
    let Ok((mut t, mut p, mut track, mut intent)) = q.single_mut() else { return };
    *intent = track.follow(&driver, behind.me, time.delta_secs(), &mut t);
    (p.pos, p.feet, p.heading, p.speed) = (driver.pos(), driver.body.pos.z, MapVec2::new(driver.body.heading.cos(), driver.body.heading.sin()), driver.speed);
}

fn check_feet(driver: Res<Driver>, mut below: ResMut<BelowSurface>, q: Query<(&Transform, &SandboxPlayer)>) {
    let Ok((t, p)) = q.single() else { return };
    if matches!(driver.body.mode, sim::motion::Mode::Climbing { .. } | sim::motion::Mode::Vault { .. }) { return; }
    let surface = driver.world.stand_height(driver.traits(), p.pos, t.translation.y);
    if t.translation.y < surface - 0.02 {
        below.frames += 1;
        if below.frames <= 5 { eprintln!("hidden_neighborhood: warning: feet below surface at {:.2}, {:.2}: feet {:.3} m, surface {:.3} m", p.pos.x, p.pos.y, t.translation.y, surface); }
    }
}

#[derive(bevy::ecs::system::SystemParam)]
struct IndoorRes<'w> {
    surfaces: ResMut<'w, Assets<crate::surface::SurfaceMaterial>>,
    mat: Option<Res<'w, crate::scene::IndoorMat>>,
    tod: Res<'w, crate::lighting::TimeOfDay>,
}

#[derive(bevy::ecs::system::SystemParam)]
struct DrainRes<'w> {
    surfaces: ResMut<'w, Assets<crate::surface::SurfaceMaterial>>,
    grass: ResMut<'w, Assets<crate::flora::grass::GrassMaterial>>,
    meadow: Option<Res<'w, crate::flora::grass::Meadow>>,
    mat: Option<Res<'w, crate::scene::IndoorMat>>,
}

fn show_indoors(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    map: Res<SandboxMap>,
    settings: Res<Settings>,
    mut shown: ResMut<crate::indoor::IndoorShown>,
    player: Query<&SandboxPlayer>,
    mut res: IndoorRes,
) {
    let (Ok(p), Some(m)) = (player.single(), res.mat) else { return };
    let (pos, z) = match settings.fixed_camera {
        Some((x, y, eye)) if settings.shot_manifest.is_some() => {
            let at = MapVec2::new(x, y);
            (at, if settings.fixed_abs_z { eye } else { map.0.walking_height(at) + eye })
        }
        _ => (p.pos, p.feet),
    };
    let mats = crate::indoor::Mats { surfaces: &mut res.surfaces, indoor: &m.indoor, world: &m.world, glass: &m.glass, glazed: &m.glazed };
    crate::indoor::update_indoor(&mut commands, &mut meshes, mats, &mut shown, &map.0, pos, z, crate::lighting::sky(res.tod.hour).daylight);
    if let Some(w_well) = res.surfaces.get(&m.world).map(|s| s.extension.well) {
        if let Some(mut g) = res.surfaces.get_mut(&m.ground) {
            if g.extension.well != w_well {
                g.extension.well = w_well;
            }
        }
    }
}

fn show_drainage(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    map: Res<SandboxMap>,
    mut drain: ResMut<crate::drainage::DrainShown>,
    player: Query<&SandboxPlayer>,
    mut res: DrainRes,
) {
    let (Ok(p), Some(m)) = (player.single(), res.mat) else { return };
    let drain_mats = crate::drainage::DrainMats {
        surfaces: &mut res.surfaces,
        grass: &mut res.grass,
        meadow: res.meadow.as_deref(),
        world: &m.world,
        ground: &m.ground,
        drain: &m.drain,
    };
    crate::drainage::update_drainage(&mut commands, &mut meshes, drain_mats, &mut drain, &map.0, p.pos, p.feet);
}
