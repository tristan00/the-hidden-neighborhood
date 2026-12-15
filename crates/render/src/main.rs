//! mapview: a mapmaker map in 3D, in a window or rendered to image files.
//!
//! mapview <map> [--fov DEG] [--cam x,y,yaw,pitch[,z]] [--abs] [--top [--span M]]
//! mapview <map> --shot file.png [--size WxH] [same view options] [time options]
//! mapview <map> --poses list.json [--size WxH] [--bench N] [time options]
//! mapview <map> --press SECS:KEY[:HOLD] --cam-at SECS:MODE --shot FILE@SECS --trail FILE.csv [--headless]
//!   (a scripted live/HUD run, in a window or offscreen with --headless: script.rs)
//! mapview <map> [--load SLOT] [--as KIND] [--seed N] [--residents N] [--scenario SPEC.json]
//!   (a play run's start, where the map has a game layer: play/boot.rs)
//! time options: --hour H (local solar), --day-of-year D, --when 'YYYY-MM-DD hh:mm:ss+hh:mm',
//! --weather NAME (defs/render/weather.toml); --materials draws the material sheet instead.
//!
//! <map> is a build directory (holding map.json), a map.json, or a build name under out/.
//! A poses list is JSON: [{"out": "a.png", "cam": [x, y, yaw, pitch, z?], "top": span?, "fov": deg?,
//! "absolute": bool?, "hour": h?, "day": d?, "when": "...", "weather": "..."}].
//!
//! The area crates (render_ground, render_buildings, render_plants, render_things) turn the map
//! into pieces; this crate draws them with the engine: camera and controls, sun, sky and lamps,
//! the material table, chunks and detail, the offline frames, the window's interface and sounds.

mod audio;
mod camera;
mod defs;
mod light;
mod material;
mod flora;
mod play;
mod script;
mod shots;
mod stream;
mod ui;

use anyhow::Result;
use bevy::app::ScheduleRunnerPlugin;
use bevy::camera::RenderTarget;
use bevy::log::{Level, LogPlugin};
use bevy::prelude::*;
use bevy::render::render_resource::{TextureFormat, TextureUsages};
use bevy::window::{ExitCondition, WindowResolution};
use bevy::winit::WinitPlugin;
use camera::controls::{View, Walls};
use camera::{collide::Solids, Cam};
use defs::Defs;
use light::Conditions;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;
use stream::{stats::Stats, Chunks, Detail};

/// the map being shown
#[derive(Resource)]
pub struct TheMap(pub Arc<map::schema::Map>);

/// the lens: vertical field of view (degrees) and how far anything is drawn (m)
#[derive(Resource)]
pub struct Lens {
    pub fov: f64,
    pub far: f64,
}

fn main() -> Result<()> {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let root = std::env::var_os("MAPMAKER_ROOT").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
    map::defs::init(&root);
    let defs = Defs::load()?;
    defs.materials.check()?;
    let (mut a, map, map_text) = shots::args::parse(&argv, &root, &defs)?;
    let map = Arc::new(map);
    let game_loaded = shots::args::read_game(&a.map, a.shots.is_some())?;
    let files_hash = match (map_text.as_deref(), game_loaded.as_ref().and_then(|(_, gt)| gt.as_deref())) {
        (Some(mt), Some(gt)) => Some(sim::replay::log::files(mt, gt)),
        _ => None,
    };
    drop(map_text);
    let mut layer = game_loaded.map(|(g, _)| g);
    let boot = if a.shots.is_none() && layer.is_some() { Some(play::boot::Boot::parse(&argv)?) } else { None };
    let explicit_cam = argv.iter().any(|x| x == "--cam" || x == "--top");
    let explicit_time = a.when.hour.is_some() || a.when.utc.is_some();
    // normalize severely lopsided legacy kingdom partitions before picking the wild player's spawn
    if let Some(l) = layer.as_mut() {
        if map::kingdoms::needs_rebalance(l) {
            let kd = sim::kingdom::def();
            map::kingdoms::partition(&map, l, kd.ha_per_kingdom, kd.cluster_rounds);
        }
    }
    // when launching directly as a wild animal without explicit --hour/--cam, start during its
    // active shift beside a friendly den in its home band
    let mut start_third = false;
    if let (Some(b), Some(l)) = (boot.as_ref(), layer.as_ref()) {
        let kind = b.kind.as_deref().unwrap_or(defs.play.player_kind.as_str());
        if kind != sim::mind::traits::PERSON {
            if !explicit_time {
                if let Ok(tr) = sim::mind::traits::Traits::of(kind, defs.play.player_animal_age, 1.0) {
                    a.when.hour = Some(if tr.is_diurnal() { 10.5 } else { 22.5 });
                }
            }
            if !explicit_cam {
                if let Some((p, yaw)) = play::wild_spawn_spot(&map, l, kind) {
                    a.cam.x = p[0];
                    a.cam.y = p[1];
                    a.cam.yaw = yaw;
                    a.cam.pitch = -14.0;
                    start_third = true;
                }
            }
        }
    }
    let ground = |c: &mut Cam| c.ground = map.terrain.as_ref().map_or(0.0, |t| t.at([c.x, c.y]));
    let sheet = &defs.materials.sheet;
    let conditions = light::conditions(&defs, &map.meta, a.when.day, a.when.hour, a.when.utc.as_deref(), a.when.weather.as_deref())?;
    let season = light::season::at(&conditions.time, map.season.as_ref(), &defs.light.season);
    let dry = light::season::dry(&conditions.time, map.season.as_ref());
    let pieces = if a.sheet { shots::sheet::pieces(&defs.materials, sheet) } else {
        let draw = stream::Draw { season, dry, wet: conditions.weather.wet > 0.0, year: conditions.time.year, live: a.shots.is_none(), trees: a.shots.is_some() };
        let mut all = stream::pieces(&map, layer.as_ref(), &defs, &draw)?;
        if let Some(list) = &a.figures {
            // bodies posed into the frames, dressed for the render's month (shots/figures.rs)
            let t = &conditions.time;
            let air = map.season.as_ref().and_then(|s| s.temp_c.get(play::month(t.year, t.day) - 1).copied());
            let weather = render_figures::Weather { air_c: air.unwrap_or(defs.play.unstated_air_c), rain: conditions.weather.wet > 0.0 };
            let ground = |p: [f64; 2]| map.terrain.as_ref().map_or(0.0, |g| g.at(p));
            all.extend(shots::figures::pieces(list, &weather, &ground)?);
        }
        all
    };
    if a.sheet && !argv.iter().any(|x| x == "--cam" || x == "--poses") {
        // the sheet's own camera, unless one is given; the sheet stands on the zero plane, wherever
        // the map's ground is
        let mut c = shots::sheet::camera(&defs.materials, sheet, a.fov, defs.camera.eye);
        c.absolute = true;
        a.cam = c.clone();
        for s in a.shots.iter_mut().flatten() {
            s.cam = c.clone();
        }
    }
    let lens = Lens { fov: a.fov, far: stream::reach(&pieces) };
    let live = a.shots.is_none();
    let live_walls = live.then(|| {
        let solid: Vec<&render_kit::Mesh> = pieces.iter().filter(|p| defs.materials.row(&p.material).is_ok_and(|(_, r)| r.solid)).map(|p| &p.mesh).collect();
        Solids::new(&solid, 8.0)
    });
    let started = Instant::now();
    // consume `pieces` so raw piece meshes are freed incrementally as chunks are built
    let chunks = stream::chunks(pieces, &defs, live, Some(map.meta.half_size))?;
    let stats = Stats { build_s: started.elapsed().as_secs_f64(), ..default() };
    let mut app = App::new();
    let log = LogPlugin { level: Level::WARN, ..default() };
    match a.shots.take() {
        Some(mut list) => {
            for s in &mut list {
                ground(&mut s.cam);
            }
            // offline: no window, no input, no sound, none of the interface
            let plugins = DefaultPlugins.set(log).set(WindowPlugin { primary_window: None, exit_condition: ExitCondition::DontExit, ..default() }).disable::<WinitPlugin>().disable::<bevy::audio::AudioPlugin>();
            app.add_plugins((plugins, ScheduleRunnerPlugin::run_loop(std::time::Duration::ZERO)));
            shots::plugin(&mut app);
            app.insert_resource(shots::Shots::new(list, a.bench)).insert_resource(Detail { tiers: false });
            let size = a.size;
            app.add_systems(Startup, move |mut commands: Commands, mut images: ResMut<Assets<Image>>, defs: Res<Defs>| {
                let mut img = Image::new_target_texture(size.0, size.1, TextureFormat::Rgba8UnormSrgb, None);
                img.texture_descriptor.usage |= TextureUsages::COPY_SRC;
                let h = images.add(img);
                commands.insert_resource(shots::Target(h.clone()));
                commands.spawn((Camera3d::default(), light::camera(&defs.light), Transform::default(), RenderTarget::Image(h.into())));
            });
        }
        None => {
            let headless = argv.iter().any(|x| x == "--headless");
            let scripted = script::parse(&argv)?;
            if headless && scripted.is_none() {
                anyhow::bail!("--headless requires a scripted --shot FILE@SECS (or --quit-at SECS)");
            }
            let mut c = a.cam.clone();
            ground(&mut c);
            let settings = ui::load_settings(&defs)?;
            if headless {
                let plugins = DefaultPlugins
                    .set(log)
                    .set(WindowPlugin { primary_window: None, exit_condition: ExitCondition::DontExit, ..default() })
                    .disable::<WinitPlugin>()
                    .disable::<bevy::audio::AudioPlugin>();
                app.add_plugins((plugins, ScheduleRunnerPlugin::run_loop(std::time::Duration::ZERO)));
                shots::track_pipelines(&mut app);
                app.insert_resource(ui::ViewportSize(Vec2::new(a.size.0 as f32, a.size.1 as f32)));
            } else {
                let window = Window { title: map.meta.label.clone(), resolution: WindowResolution::new(a.size.0, a.size.1), ..default() };
                app.add_plugins(DefaultPlugins.set(log).set(WindowPlugin { primary_window: Some(window), ..default() }));
            }
            let walls = live_walls.expect("live walls built before chunks");
            let mut view = View::new(c, &defs.camera);
            if start_third {
                view.mode = camera::Mode::Third;
                view.snapped = true;
            }
            app.insert_resource(Walls(walls))
                .insert_resource(view)
                .insert_resource(ui::marks::MapDir(a.map.parent().map(PathBuf::from).unwrap_or_default()))
                .insert_resource(Detail { tiers: true })
                .insert_resource(settings);
            let size = a.size;
            if headless {
                app.add_systems(Startup, move |mut commands: Commands, mut images: ResMut<Assets<Image>>, defs: Res<Defs>| {
                    let mut img = Image::new_target_texture(size.0, size.1, TextureFormat::Rgba8UnormSrgb, None);
                    img.texture_descriptor.usage |= TextureUsages::COPY_SRC;
                    let h = images.add(img);
                    commands.insert_resource(shots::Target(h.clone()));
                    commands.spawn((Camera3d::default(), IsDefaultUiCamera, light::camera(&defs.light), Transform::default(), RenderTarget::Image(h.into())));
                });
            } else {
                app.add_systems(Startup, |mut commands: Commands, defs: Res<Defs>, settings: Res<ui::settings::Settings>, mut windows: Query<&mut Window>| {
                    commands.spawn((Camera3d::default(), light::camera(&defs.light), Transform::default()));
                    for mut w in &mut windows {
                        ui::settings::apply(&settings, &mut w);
                    }
                });
            }
            app.add_systems(Update, (camera::controls::steer, camera::controls::place).chain());
            // a scripted run: keys pressed, modes set and shots taken on the script's clock
            if let Some(s) = scripted {
                app.insert_resource(s).add_systems(PreUpdate, script::run.after(bevy::input::InputSystems));
            }
            // the trees by level of detail, nearby building interiors, and the grass round the
            // camera (offline frames draw the trees and interiors in the chunks)
            if !a.sheet {
                flora::plugin(&mut app, season);
                app.add_systems(Startup, (flora::start_system, stream::interiors::start_system).after(table));
                app.add_systems(Update, stream::interiors::stream);
            }
            // the named viewpoints and route markers of the map and its game layer
            let found = camera::views::find(&map, layer.as_ref(), &defs.camera.views);
            app.insert_resource(camera::views::Views::new(found)).init_resource::<camera::zoom::Zoom>().add_systems(
                Update,
                (
                    camera::views::keys.before(camera::controls::steer),
                    camera::views::glide.after(camera::controls::steer).before(camera::controls::place),
                    camera::views::markers,
                    camera::zoom::wheel.before(camera::controls::place),
                ),
            );
            // load crisp OS sans-serif Unicode fonts before play and UI startup systems spawn text
            ui::init_fonts(&mut app);
            // the game's sim, live, where the map has a game layer
            if let (Some(layer), Some(files), Some(boot)) = (layer.take(), files_hash, boot) {
                let saves = a.map.parent().unwrap_or(std::path::Path::new(".")).join(&defs.play.saves);
                play::start(&mut app, Arc::clone(&map), layer, files, &saves, &boot, &conditions, &c, &defs.play)?;
            }
            ui::plugin(&mut app);
            if headless {
                app.add_message::<audio::Play>();
            } else {
                audio::plugin(&mut app);
            }
        }
    }
    material::plugin(&mut app);
    light::plugin(&mut app, &defs.light);
    app.insert_resource(TheMap(map)).insert_resource(Chunks(chunks)).insert_resource(lens).insert_resource(stats).insert_resource(conditions).insert_resource(defs);
    app.add_systems(Startup, (table, stream::spawn).chain());
    match app.run() {
        AppExit::Success => Ok(()),
        AppExit::Error(_) => anyhow::bail!("some frames were not written"),
    }
}

/// the material table, painted and baked once at start for the starting conditions
#[allow(clippy::too_many_arguments)]
fn table(
    mut commands: Commands,
    defs: Res<Defs>,
    conditions: Res<Conditions>,
    map: Res<TheMap>,
    chunks: Res<Chunks>,
    detail: Res<Detail>,
    device: Res<bevy::render::renderer::RenderDevice>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<material::World>>,
) {
    let place = light::place(&map.0, &light::lighting(&conditions, &map.0.meta, &defs.light), &defs.light);
    let bc = device.features().contains(bevy::render::settings::WgpuFeatures::TEXTURE_COMPRESSION_BC);
    let mut used: std::collections::BTreeSet<&str> = chunks.0.iter().map(|c| c.row.as_str()).collect();
    if detail.tiers {
        used.insert("marking");
        if let Ok((grass_row, _)) = defs.materials.row(&defs.flora.grass.material) {
            used.insert(grass_row);
        }
    }
    commands.insert_resource(material::build(&defs.materials, &conditions.weather, &defs.weather, place, bc, &used, &mut images, &mut materials));
}
