mod assets;
mod audio;
mod camera;
mod defs;
mod flora;
mod light;
mod material;
mod menu;
mod play;
mod quality;
mod script;
mod shots;
mod stream;
mod ui;

use anyhow::Result;
use assets::ModelLibrary;
use bevy::app::ScheduleRunnerPlugin;
use bevy::camera::RenderTarget;
use bevy::log::{Level, LogPlugin};
use bevy::prelude::*;
use bevy::render::render_resource::{TextureFormat, TextureUsages};
use bevy::render::view::screenshot::{Screenshot, ScreenshotCaptured};
use bevy::window::{CursorGrabMode, CursorOptions, ExitCondition, MonitorSelection, PresentMode, PrimaryWindow, WindowMode, WindowResolution};
use bevy::winit::WinitPlugin;
use camera::controls::{View, Walls};
use defs::Defs;
use light::Conditions;
use menu::loading::{LaunchTarget, PendingLaunch};
use shots::args::CliMode;
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Instant;
use stream::{stats::Stats, Chunks, Detail, WorldGameProps};

#[derive(States, Default, Clone, Copy, Eq, PartialEq, Debug, Hash)]
pub enum AppState {
    #[default]
    Menu,
    Building,
    LoadingWorld,
    Playing,
}

#[derive(Resource)]
pub struct TheMap(pub Arc<map::schema::Map>);

#[derive(Resource, Clone)]
pub struct AssetRoot(pub PathBuf);

#[derive(Resource)]
pub struct Lens {
    pub fov: f64,
    pub far: f64,
}

#[derive(Resource, Default, Clone, Copy, PartialEq, Eq)]
pub struct WorldGen(pub u64);

#[derive(Resource, Default, Clone, Copy)]
pub struct ViewerMode(pub bool);

#[derive(Component)]
pub struct MenuCamera;

#[derive(Resource)]
struct MenuShot {
    out: PathBuf,
    settled: u32,
    shooting: bool,
    pending: Arc<AtomicUsize>,
    failed: Arc<AtomicBool>,
}

fn main() -> Result<()> {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let root = std::env::var_os("MAPMAKER_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
    map::defs::init(&root);
    let defs = Defs::load()?;
    defs.materials.check()?;
    let preset = quality::from_args(&argv);
    let windowed = argv.iter().any(|a| a == "--windowed");
    let viewer = argv.iter().any(|a| a == "--viewer");
    match shots::args::parse_cli(&argv, &root, &defs)? {
        CliMode::Offline(a, map, layer) => run_offline(a, map, layer, root, defs, preset, &argv),
        CliMode::Live(live) => {
            let scripted = script::parse(&argv)?;
            if live.headless && scripted.is_none() {
                anyhow::bail!("--headless requires a scripted --shot FILE@SECS (or --quit-at SECS)");
            }
            let dir = live.map.parent().map(PathBuf::from).unwrap_or_default();
            let req = PendingLaunch {
                lat: 0.0,
                lon: 0.0,
                half: 250.0,
                label: dir.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default(),
                dir,
                map_path: live.map,
                species: live.boot.as_ref().and_then(|b| b.kind.clone()),
                name: live.boot.as_ref().and_then(|b| b.name.clone()),
                boot: live.boot,
                when: live.when,
                fov: Some(live.fov),
                cam_override: live.cam,
                top: live.top,
                abs: live.abs,
                explicit_cam: live.explicit_cam,
                explicit_time: live.explicit_time,
                sheet: live.sheet,
                headless: live.headless,
                skip_build: true,
            };
            let record_audio = argv.windows(2).find(|w| w[0] == "--record-audio").map(|w| PathBuf::from(&w[1]));
            run_unified(root, defs, preset, live.size, live.headless, windowed, viewer, None, Some(req), scripted, record_audio)
        }
        CliMode::Menu { headless, shot, size } => run_unified(root, defs, preset, size, headless, windowed, viewer, shot, None, None, None),
    }
}

fn render_plugins() -> bevy::app::PluginGroupBuilder {
    DefaultPlugins.set(bevy::pbr::PbrPlugin { use_gpu_instance_buffer_builder: false, ..default() })
}

#[allow(clippy::too_many_arguments)]
fn run_offline(
    mut a: shots::args::Args,
    map: map::schema::Map,
    layer: Option<map::game::GameLayer>,
    root: PathBuf,
    mut defs: Defs,
    preset: quality::Graphics,
    argv: &[String],
) -> Result<()> {
    let base_defs = quality::BaseDefs(defs.clone());
    quality::apply_defs_now(&mut defs, &base_defs.0, preset);
    let spec = preset.spec();
    let map = Arc::new(map);
    let sheet = &defs.materials.sheet;
    let init_when = a.shots.as_ref().and_then(|v| v.first()).map_or(&a.when, |s| &s.when);
    let conditions = light::conditions(&defs, &map.meta, init_when.day, init_when.hour, init_when.utc.as_deref(), init_when.weather.as_deref())?;
    let season = light::season::at(&conditions.time, map.season.as_ref(), &defs.light.season);
    let dry = light::season::dry(&conditions.time, map.season.as_ref());
    let mut list = a.shots.take().unwrap_or_default();
    let near_interiors: Option<BTreeSet<usize>> = if a.sheet || list.is_empty() || list.iter().any(|s| s.cam.top.is_some()) {
        None
    } else {
        let reach = spec.interior_spawn_m + 12.0;
        let reach2 = reach * reach;
        let mut keep = BTreeSet::new();
        for it in &map.interiors {
            let Some(bl) = map.buildings.get(it.building) else { continue };
            let bb = render_kit::plane::bbox(&bl.rings);
            if !bb[0].is_finite() {
                continue;
            }
            let near = list.iter().any(|s| {
                let dx = (bb[0] - s.cam.x).max(0.0).max(s.cam.x - bb[2]);
                let dy = (bb[1] - s.cam.y).max(0.0).max(s.cam.y - bb[3]);
                dx * dx + dy * dy <= reach2
            });
            if near {
                keep.insert(it.building);
            }
        }
        Some(keep)
    };
    let game_props = WorldGameProps {
        cars: layer.as_ref().map_or_else(Vec::new, |l| l.cars.clone()),
        dens: layer.as_ref().map_or_else(Vec::new, sim::body::solids::shown_dens),
        skip_props: BTreeSet::new(),
        offline_interiors: near_interiors.clone(),
        wet: conditions.weather.wet > 0.0,
        sheet: a.sheet,
    };
    let studio_figures = a.figures.as_deref().map(shots::figures::load).transpose()?;
    let pieces = if a.sheet {
        shots::sheet::pieces(&defs.materials, sheet)
    } else {
        let draw = stream::Draw { dry, wet: conditions.weather.wet > 0.0, year: conditions.time.year, live: false, interior_filter: near_interiors };
        stream::pieces(&map, layer.as_ref(), &defs, &draw)?
    };
    if a.sheet && !argv.iter().any(|x| x == "--cam" || x == "--poses") {
        let mut c = shots::sheet::camera(&defs.materials, sheet, a.fov, defs.camera.eye);
        c.absolute = true;
        a.cam = c.clone();
        for s in list.iter_mut() {
            s.cam = c.clone();
        }
    }
    let lens = Lens { fov: a.fov, far: stream::reach(&pieces) };
    let started = Instant::now();
    let chunks = stream::chunks(pieces, &defs, !a.sheet, Some(map.meta.half_size))?;
    let stats = Stats { build_s: started.elapsed().as_secs_f64(), ..default() };
    if list.iter().any(|s| !s.cam.absolute && s.cam.top.is_none()) {
        let ground = map::ground::Ground::new(&map);
        let surfaces = stream::SurfaceIndex::build(&map);
        for shot in list.iter_mut().filter(|s| !s.cam.absolute && s.cam.top.is_none()) {
            let p = [shot.cam.x, shot.cam.y];
            shot.cam.ground = ground.as_ref().map_or(0.0, |g| g.at(p)) + surfaces.at(p);
        }
    }
    let mut app = App::new();
    let log = LogPlugin { level: Level::WARN, ..default() };
    let plugins = render_plugins()
        .set(log)
        .set(WindowPlugin { primary_window: None, exit_condition: ExitCondition::DontExit, ..default() })
        .disable::<WinitPlugin>()
        .disable::<bevy::audio::AudioPlugin>();
    app.add_plugins((plugins, ScheduleRunnerPlugin::run_loop(std::time::Duration::ZERO)));
    shots::plugin(&mut app);
    app.insert_resource(shots::Shots::new(list, a.bench))
        .insert_resource(Detail { tiers: !a.sheet })
        .insert_resource(WorldGen(1));
    app.init_resource::<flora::grass::RootHeights>();
    if !a.sheet {
        app.insert_resource(flora::Planted(season));
        app.add_systems(Startup, (flora::spawn_world_flora, stream::spawn_world_glbs).after(table));
        app.add_systems(
            Startup,
            stream::release_static_geom
                .after(flora::spawn_world_flora)
                .after(stream::spawn_world_glbs),
        );
        app.add_systems(Update, (flora::grass::grow, play::below::draw_camera, stream::update_drain_wells).after(shots::step));
    }
    let size = a.size;
    app.add_systems(Startup, move |mut commands: Commands, mut images: ResMut<Assets<Image>>, defs: Res<Defs>| {
        let mut img = Image::new_target_texture(size.0, size.1, TextureFormat::Rgba8UnormSrgb, None);
        img.texture_descriptor.usage |= TextureUsages::COPY_SRC;
        let h = images.add(img);
        commands.insert_resource(shots::Target(h.clone()));
        commands.spawn((Camera3d::default(), light::camera(&defs.light), Transform::default(), RenderTarget::Image(h.into())));
    });
    material::plugin(&mut app);
    light::plugin(&mut app, &defs.light, false);
    app.insert_resource(preset);
    quality::plugin(&mut app, false);
    let mut lib = ModelLibrary::new(root.clone());
    lib.set_texture_limits(spec.max_texture_dim, spec.anisotropy);
    app.insert_resource(AssetRoot(root))
        .insert_resource(lib)
        .insert_resource(base_defs)
        .insert_resource(game_props)
        .insert_resource(TheMap(map))
        .insert_resource(Chunks(chunks))
        .insert_resource(lens)
        .insert_resource(stats)
        .insert_resource(conditions)
        .insert_resource(defs);
    if let Some(sf) = studio_figures {
        app.insert_resource(sf);
        app.add_systems(Startup, (shots::figures::spawn.after(table).before(stream::release_static_geom), stream::vehicle::spawn_beams));
        app.add_systems(Update, (shots::figures::advance.after(flora::grass::grow), stream::vehicle::update_beams).after(shots::step));
    }
    app.add_systems(Startup, (table, stream::spawn).chain());
    match app.run() {
        AppExit::Success => Ok(()),
        AppExit::Error(_) => anyhow::bail!("some frames were not written"),
    }
}

#[allow(clippy::too_many_arguments)]
fn run_unified(
    root: PathBuf,
    mut defs: Defs,
    preset: quality::Graphics,
    size: (u32, u32),
    headless: bool,
    windowed: bool,
    viewer: bool,
    menu_shot: Option<PathBuf>,
    live_launch: Option<PendingLaunch>,
    scripted: Option<script::Script>,
    record_audio: Option<PathBuf>,
) -> Result<()> {
    let base_defs = quality::BaseDefs(defs.clone());
    quality::apply_defs_now(&mut defs, &base_defs.0, preset);
    let spec = preset.spec();
    let menu_def = menu::def::load()?;
    let mut settings = ui::load_settings(&defs)?;
    if windowed {
        settings.fullscreen = false;
    }
    let mut app = App::new();
    let log = LogPlugin { level: Level::WARN, ..default() };
    if headless {
        let plugins = render_plugins()
            .set(log)
            .set(WindowPlugin { primary_window: None, exit_condition: ExitCondition::DontExit, ..default() })
            .disable::<WinitPlugin>()
            .disable::<bevy::audio::AudioPlugin>();
        app.add_plugins((plugins, ScheduleRunnerPlugin::run_loop(std::time::Duration::ZERO)));
        app.insert_resource(ui::ViewportSize(Vec2::new(size.0 as f32, size.1 as f32)));
        if let Some(wav_path) = record_audio {
            audio::plugin_record(&mut app, wav_path);
        } else {
            app.add_message::<audio::Play>();
        }
    } else {
        let win_w = if live_launch.is_some() { size.0 } else { menu_def.window[0] };
        let win_h = if live_launch.is_some() { size.1 } else { menu_def.window[1] };
        let window = Window {
            title: menu_def.title.clone(),
            resolution: WindowResolution::new(win_w, win_h),
            present_mode: if settings.vsync { PresentMode::AutoVsync } else { PresentMode::AutoNoVsync },
            mode: if settings.fullscreen {
                WindowMode::BorderlessFullscreen(MonitorSelection::Primary)
            } else {
                WindowMode::Windowed
            },
            ..default()
        };
        app.add_plugins(render_plugins().set(log).set(WindowPlugin { primary_window: Some(window), ..default() }));
        if let Some(wav_path) = record_audio {
            audio::plugin_record(&mut app, wav_path);
        } else {
            audio::plugin(&mut app);
        }
    }
    app.insert_resource(ViewerMode(viewer));
    shots::track_pipelines(&mut app);

    app.init_state::<AppState>();
    if let Some(req) = live_launch {
        app.insert_resource(LaunchTarget(req));
        app.insert_state(AppState::LoadingWorld);
    }

    ui::init_fonts(&mut app);
    let (menu_assets, grid_h) = {
        let mut imgs = app.world_mut().resource_mut::<Assets<Image>>();
        (menu::load_menu_assets(&root, &mut imgs), imgs.add(menu::picker::grid_image(1024, 768)))
    };
    let fetcher = menu::tiles::Fetcher::new(&menu_def, &root);
    let menu_state = menu::MenuState::new(root.clone(), &menu_def);

    let mut lib = ModelLibrary::new(root.clone());
    lib.set_texture_limits(spec.max_texture_dim, spec.anisotropy);
    app.insert_resource(AssetRoot(root))
        .insert_resource(lib)
        .insert_resource(base_defs)
        .insert_resource(preset)
        .insert_resource(WorldGen(0))
        .insert_resource(settings)
        .insert_resource(menu_def)
        .insert_resource(menu_assets)
        .insert_resource(menu_state)
        .insert_resource(menu::picker::TileImages {
            fetcher,
            images: Default::default(),
            shown: vec![],
            grid: grid_h,
        });

    if headless {
        let menu_only = menu_shot.is_some();
        app.add_systems(Startup, move |mut commands: Commands, mut images: ResMut<Assets<Image>>| {
            let mut img = Image::new_target_texture(size.0, size.1, TextureFormat::Rgba8UnormSrgb, None);
            img.texture_descriptor.usage |= TextureUsages::COPY_SRC;
            let h = images.add(img);
            commands.insert_resource(shots::Target(h.clone()));
            if menu_only {
                commands.spawn((Camera2d, IsDefaultUiCamera, MenuCamera, RenderTarget::Image(h.into())));
            } else {
                commands.spawn((Camera2d, Camera { is_active: false, ..default() }, MenuCamera));
            }
        });
        if let Some(out) = menu_shot {
            app.insert_resource(MenuShot {
                out,
                settled: 0,
                shooting: false,
                pending: Arc::new(AtomicUsize::new(0)),
                failed: Arc::new(AtomicBool::new(false)),
            })
            .add_systems(Update, capture_menu_shot.run_if(in_state(AppState::Menu)));
        }
    } else {
        app.add_systems(Startup, |mut commands: Commands, settings: Res<ui::settings::Settings>, mut windows: Query<&mut Window>| {
            commands.spawn((Camera2d, IsDefaultUiCamera, MenuCamera));
            for mut w in &mut windows {
                ui::settings::apply(&settings, &mut w);
            }
        });
    }

    material::plugin(&mut app);
    light::plugin(&mut app, &defs.light, true);
    quality::plugin(&mut app, true);
    flora::plugin(&mut app);
    ui::plugin(&mut app);
    play::plugin(&mut app);
    app.insert_resource(defs);

    app.add_systems(OnEnter(AppState::Menu), menu::enter_menu)
        .add_systems(Update, (menu::update_menu, menu::sync_wildlife_preview, menu::picker::update).chain().run_if(in_state(AppState::Menu)))
        .add_systems(OnExit(AppState::Menu), menu::exit_menu)
        .add_systems(OnEnter(AppState::Building), menu::loading::enter_building)
        .add_systems(Update, menu::loading::update_building.run_if(in_state(AppState::Building)))
        .add_systems(OnExit(AppState::Building), menu::loading::exit_building)
        .add_systems(OnEnter(AppState::LoadingWorld), menu::loading::enter_loading_world)
        .add_systems(Update, menu::loading::update_loading_world.run_if(in_state(AppState::LoadingWorld)))
        .add_systems(OnExit(AppState::LoadingWorld), menu::loading::exit_loading_world);

    let playing = in_state(AppState::Playing);
    let not_sheet = |gp: Option<Res<WorldGameProps>>| gp.is_some_and(|g| !g.sheet);
    let dev_views = |v: Option<Res<ViewerMode>>, p: Option<Res<play::Play>>| p.is_none() || v.is_some_and(|m| m.0);

    app.add_systems(
        OnEnter(AppState::Playing),
        (
            quality::apply_defs,
            enter_playing_camera,
            enter_playing_cursor,
            spawn_warmup_curtain,
            (
                table,
                stream::spawn,
                flora::spawn_world_flora.run_if(not_sheet),
                stream::spawn_world_glbs.run_if(not_sheet),
                stream::interiors::start_system.run_if(not_sheet),
                stream::release_static_geom.run_if(not_sheet),
            )
                .chain(),
        ),
    )
    .add_systems(
        Update,
        (
            update_warmup_curtain,
            (camera::controls::steer, camera::controls::place, camera::controls::veil).chain(),
            (stream::interiors::stream, stream::update_drain_wells, play::below::draw_camera).run_if(not_sheet),
            camera::views::keys.before(camera::controls::steer).run_if(dev_views),
            camera::views::glide.after(camera::controls::steer).before(camera::controls::place),
            camera::views::markers.run_if(dev_views),
            camera::zoom::wheel.before(camera::controls::place),
        )
            .run_if(playing.clone()),
    )
    .add_systems(OnExit(AppState::Playing), exit_playing_cleanup);

    if let Some(s) = scripted {
        app.insert_resource(s)
            .add_systems(PreUpdate, script::run.after(bevy::input::InputSystems).run_if(playing));
    }

    match app.run() {
        AppExit::Success => Ok(()),
        AppExit::Error(_) => anyhow::bail!("some frames were not written"),
    }
}

pub(crate) fn enter_playing_cursor(
    play: Option<Res<play::Play>>,
    script: Option<Res<script::Script>>,
    mut view: Option<ResMut<View>>,
    mut windows: Query<(&Window, &mut CursorOptions), With<PrimaryWindow>>,
) {
    let Some(view) = view.as_deref_mut() else { return };
    if script.as_deref().is_some_and(script::Script::is_ipc) {
        return;
    }
    if play.is_some() && view.cam.top.is_none() {
        view.captured = true;
        view.ignore_motion = true;
        if let Ok((w, mut cursor)) = windows.single_mut() {
            if w.focused {
                cursor.grab_mode = CursorGrabMode::Locked;
                cursor.visible = false;
            }
        }
    }
}

pub(crate) fn enter_playing_camera(
    mut commands: Commands,
    defs: Res<Defs>,
    target: Option<Res<shots::Target>>,
    mut menu_cams: Query<(Entity, &mut Camera), With<MenuCamera>>,
) {
    for (e, mut cam) in &mut menu_cams {
        cam.is_active = false;
        commands.entity(e).remove::<IsDefaultUiCamera>();
    }
    match target {
        Some(t) => {
            commands.spawn((
                Camera3d::default(),
                IsDefaultUiCamera,
                light::camera(&defs.light),
                Transform::default(),
                RenderTarget::Image(t.0.clone().into()),
                DespawnOnExit(AppState::Playing),
            ));
        }
        None => {
            commands.spawn((
                Camera3d::default(),
                IsDefaultUiCamera,
                light::camera(&defs.light),
                Transform::default(),
                DespawnOnExit(AppState::Playing),
            ));
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn exit_playing_cleanup(
    mut commands: Commands,
    menu_def: Res<menu::def::MenuDef>,
    mut menu_cams: Query<(Entity, &mut Camera), With<MenuCamera>>,
    mut windows: Query<(&mut Window, &mut CursorOptions), With<PrimaryWindow>>,
    mut settings: ResMut<ui::settings::Settings>,
    mut hud_visible: ResMut<ui::hud::HudVisible>,
    mut help: ResMut<ui::hud::Help>,
    mut debug: ResMut<ui::hud::Debug>,
    mut notice: ResMut<ui::hud::Notice>,
) {
    for (e, mut cam) in &mut menu_cams {
        cam.is_active = true;
        commands.entity(e).insert(IsDefaultUiCamera);
    }
    for (mut w, mut cursor) in &mut windows {
        cursor.grab_mode = CursorGrabMode::None;
        cursor.visible = true;
        w.title = menu_def.title.clone();
    }
    settings.open = false;
    settings.binding = None;
    hud_visible.0 = true;
    help.0 = false;
    debug.0 = false;
    *notice = ui::hud::Notice::default();

    commands.remove_resource::<TheMap>();
    commands.remove_resource::<Chunks>();
    commands.remove_resource::<Walls>();
    commands.remove_resource::<View>();
    commands.remove_resource::<Lens>();
    commands.remove_resource::<Stats>();
    commands.remove_resource::<Conditions>();
    commands.remove_resource::<WorldGameProps>();
    commands.remove_resource::<Detail>();
    commands.remove_resource::<flora::Planted>();
    commands.remove_resource::<camera::views::Views>();
    commands.remove_resource::<camera::zoom::Zoom>();
    commands.remove_resource::<ui::marks::MapDir>();
    commands.remove_resource::<material::Table>();
    commands.remove_resource::<light::lamps::StreetLampPool>();
    commands.remove_resource::<light::rooms::RoomLights>();
    commands.remove_resource::<stream::DrainWellIndex>();
    commands.remove_resource::<stream::interiors::Interiors>();
    commands.remove_resource::<ui::minimap::Plan>();
    commands.remove_resource::<ui::minimap::MinimapHandles>();
    commands.remove_resource::<ui::hud::HudHandles>();
    commands.remove_resource::<play::Play>();
    commands.remove_resource::<play::ReadoutHandles>();
    commands.remove_resource::<play::overlay::OverlayHandles>();
    commands.remove_resource::<play::reach::Overlay>();
    commands.remove_resource::<play::reach::LedgerHandles>();
    commands.remove_resource::<play::explore::Explored>();
    commands.remove_resource::<play::figures::Shown>();
}

fn capture_menu_shot(
    mut commands: Commands,
    d: Res<menu::def::MenuDef>,
    target: Option<Res<shots::Target>>,
    ready: Option<Res<shots::PipelinesReady>>,
    mut cap: ResMut<MenuShot>,
    mut exit: MessageWriter<AppExit>,
) {
    if cap.shooting {
        if cap.pending.load(Ordering::Acquire) > 0 {
            return;
        }
        exit.write(if cap.failed.load(Ordering::Acquire) { AppExit::error() } else { AppExit::Success });
        return;
    }
    let pipes_ok = ready.as_deref().is_none_or(|r| r.0.load(Ordering::Relaxed));
    cap.settled = if pipes_ok { cap.settled + 1 } else { 0 };
    if cap.settled < d.tour_frames {
        return;
    }
    let out = cap.out.clone();
    if let Some(dir) = out.parent().filter(|p| !p.as_os_str().is_empty()) {
        if let Err(e) = std::fs::create_dir_all(dir) {
            eprintln!("creating {}: {e:#}", dir.display());
            exit.write(AppExit::error());
            return;
        }
    }
    let (pend, failed) = (cap.pending.clone(), cap.failed.clone());
    pend.fetch_add(1, Ordering::AcqRel);
    cap.shooting = true;
    let req = match target.as_deref() {
        Some(tgt) => Screenshot::image(tgt.0.clone()),
        None => Screenshot::primary_window(),
    };
    commands.spawn(req).observe(move |shot: On<ScreenshotCaptured>| {
        let res = shot
            .image
            .clone()
            .try_into_dynamic()
            .map_err(anyhow::Error::from)
            .and_then(|img| Ok(img.to_rgb8().save(&out)?));
        if let Err(e) = res {
            eprintln!("writing {}: {e:#}", out.display());
            failed.store(true, Ordering::Release);
        }
        pend.fetch_sub(1, Ordering::AcqRel);
    });
}

#[allow(clippy::too_many_arguments)]
fn table(
    mut commands: Commands,
    root: Res<AssetRoot>,
    defs: Res<Defs>,
    conditions: Res<Conditions>,
    quality: Option<Res<quality::Graphics>>,
    map: Res<TheMap>,
    chunks: Res<Chunks>,
    detail: Res<Detail>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<material::World>>,
) {
    let place = light::place(&map.0, &light::lighting(&conditions, &map.0.meta, &defs.light), &defs.light);
    let mut used: BTreeSet<&str> = chunks.0.iter().map(|c| c.row.as_str()).collect();
    if detail.tiers {
        used.insert("marking");
        if let Ok((grass_row, _)) = defs.materials.row(&defs.flora.grass.material) {
            used.insert(grass_row);
        }
    }
    let spec = quality.as_deref().copied().unwrap_or_default().spec();
    commands.insert_resource(material::build_with_limits(
        root.0.clone(),
        &defs.materials,
        &conditions.weather,
        &defs.weather,
        place,
        &used,
        spec.max_texture_dim,
        spec.anisotropy,
        Some(&map.0),
        &mut images,
        &mut materials,
    ));
}

#[derive(Component)]
pub(crate) struct WarmupCurtain {
    settled: u32,
}

fn spawn_warmup_curtain(mut commands: Commands, target: Option<Res<shots::Target>>, ready: Option<Res<shots::PipelinesReady>>, fonts: Res<ui::UiFonts>) {
    if target.is_some() {
        return;
    }
    if let Some(r) = ready.as_deref() {
        r.0.store(false, Ordering::Release);
    }
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                right: Val::Px(0.0),
                top: Val::Px(0.0),
                bottom: Val::Px(0.0),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(8.0),
                ..default()
            },
            BackgroundColor(Color::srgb_u8(12, 16, 23)),
            GlobalZIndex(20_000),
            WarmupCurtain { settled: 0 },
            DespawnOnExit(AppState::Playing),
        ))
        .with_children(|c| {
            c.spawn((Text::new("Preparing 3D World"), fonts.font_bold(24.0), TextColor(Color::srgb_u8(238, 241, 246))));
            c.spawn((Text::new("Compiling shaders & lighting…"), fonts.font_regular(14.0), TextColor(Color::srgb_u8(152, 166, 188))));
        });
}

fn update_warmup_curtain(
    mut commands: Commands,
    ready: Option<Res<shots::PipelinesReady>>,
    plan: Option<Res<ui::minimap::Plan>>,
    defs: Res<Defs>,
    mut q: Query<(Entity, &mut WarmupCurtain)>,
) {
    let pipes_ok = ready.as_deref().is_none_or(|r| r.0.load(Ordering::Relaxed));
    let minimap_ok = plan.as_deref().is_none_or(|p| p.frames > defs.window.settle_frames);
    for (e, mut cur) in &mut q {
        if pipes_ok && minimap_ok {
            cur.settled += 1;
            if cur.settled >= 2 {
                commands.entity(e).despawn();
            }
        } else {
            cur.settled = 0;
        }
    }
}
