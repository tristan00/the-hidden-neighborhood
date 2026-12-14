//! mapview: a mapmaker map in 3D, in a window or rendered to image files.
//!
//! mapview <map> [--fov DEG] [--cam x,y,yaw,pitch[,z]] [--top [--span M]]
//! mapview <map> --shot file.png [--size WxH] [same view options]
//! mapview <map> --poses list.json [--size WxH]
//!
//! <map> is a build directory (holding map.json), a map.json, or a build name under out/.
//! A poses list is JSON: [{"out": "a.png", "cam": [x, y, yaw, pitch, z?], "top": span?, "fov": deg?}].
//!
//! The area crates (render_ground, render_buildings, render_plants, render_things) turn the map
//! into pieces; this crate draws them with the engine: window, camera and controls, sun and sky,
//! the material table, and the offline frames.

mod args;
mod cam;
mod controls;
mod defs;
mod light;
mod scene;
mod shots;

use anyhow::Result;
use bevy::app::ScheduleRunnerPlugin;
use bevy::camera::{Exposure, RenderTarget};
use bevy::log::{Level, LogPlugin};
use bevy::prelude::*;
use bevy::render::render_resource::TextureFormat;
use bevy::render::view::{DebandDither, Msaa, Tonemapping};
use bevy::window::{ExitCondition, WindowResolution};
use bevy::winit::WinitPlugin;
use defs::Defs;
use std::path::PathBuf;

/// the map being shown
#[derive(Resource)]
pub struct TheMap(pub map::schema::Map);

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
    let a = args::parse(&argv, &root, &defs)?;
    let map = args::read_map(&a.map)?;
    let ground = |c: &mut cam::Cam| c.ground = map.terrain.as_ref().map_or(0.0, |t| t.at([c.x, c.y]));
    let pieces = scene::pieces(&map, &defs)?;
    let lens = Lens { fov: a.fov, far: scene::reach(&pieces) };
    let mut app = App::new();
    let log = LogPlugin { level: Level::WARN, ..default() };
    match a.shots {
        Some(mut list) => {
            for s in &mut list {
                ground(&mut s.cam);
            }
            app.add_plugins((DefaultPlugins.set(log).set(WindowPlugin { primary_window: None, exit_condition: ExitCondition::DontExit, ..default() }).disable::<WinitPlugin>(), ScheduleRunnerPlugin::run_loop(std::time::Duration::ZERO)));
            shots::plugin(&mut app);
            app.insert_resource(shots::Shots::new(list));
            let size = a.size;
            app.add_systems(Startup, move |mut commands: Commands, mut images: ResMut<Assets<Image>>, defs: Res<Defs>| {
                let mut img = Image::new_target_texture(size.0, size.1, TextureFormat::Rgba8UnormSrgb, None);
                img.texture_descriptor.usage |= bevy::render::render_resource::TextureUsages::COPY_SRC;
                let h = images.add(img);
                commands.insert_resource(shots::Target(h.clone()));
                commands.spawn((camera(&defs), RenderTarget::Image(h.into())));
            });
        }
        None => {
            let mut c = a.cam;
            ground(&mut c);
            let window = Window { title: "mapview".into(), resolution: WindowResolution::new(a.size.0, a.size.1).with_scale_factor_override(1.0), ..default() };
            app.add_plugins(DefaultPlugins.set(log).set(WindowPlugin { primary_window: Some(window), ..default() }));
            app.insert_resource(controls::View { cam: c, walk: true, captured: false, last_click: None, title: String::new() });
            app.add_systems(Startup, |mut commands: Commands, defs: Res<Defs>| {
                commands.spawn(camera(&defs));
            });
            app.add_systems(Update, (controls::steer, controls::place).chain());
        }
    }
    light::resources(&mut app, &defs.light);
    app.insert_resource(TheMap(map)).insert_resource(scene::Pieces(pieces)).insert_resource(lens).insert_resource(defs);
    app.add_systems(Startup, (scene::spawn, light::spawn_sun));
    match app.run() {
        AppExit::Success => Ok(()),
        AppExit::Error(_) => anyhow::bail!("some frames were not written"),
    }
}

/// the camera: no tone mapping or dithering (colours as the definitions give them), multisampled,
/// the engine's default exposure (the light is set for it), fog fading into the sky
fn camera(defs: &Defs) -> impl Bundle {
    (Camera3d::default(), Msaa::from_samples(defs.window.msaa), Tonemapping::None, DebandDither::Disabled, Exposure::default(), light::fog(&defs.light, false), Transform::default())
}
