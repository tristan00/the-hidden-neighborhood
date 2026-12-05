
use bevy::light::{CascadeShadowConfigBuilder, DirectionalLightShadowMap, GlobalAmbientLight, NotShadowCaster};
use bevy::pbr::{DistanceFog, FogFalloff};
use bevy::prelude::*;

use crate::camera::FollowCamera;
use crate::engine::{MatRole, StyleRole};
use crate::geom::{smooth, Geo};
use crate::paint::mix;
use crate::scene::{Lamps, SceneMats};
use crate::Settings;

#[derive(Resource, Default, Clone, Copy)]
pub struct TimeOfDay {
    pub hour: f32,
}

#[derive(Clone, Debug)]
pub struct Sky {
    pub daylight: f32,
    pub to_light: Vec3,
    pub sun_dir: Vec3,
    pub moon_dir: Vec3,
    pub light_colour: Color,
    pub illuminance: f32,
    pub ambient_colour: Color,
    pub ambient: f32,
    pub clear: Color,
    pub zenith: Color,
    pub cloud: f32,
    pub fog_visibility: f32,
    pub window_glow: f32,
    pub lamp_glow: f32,
    pub lamp_intensity: f32,
}

static DAY_OF_YEAR: std::sync::atomic::AtomicU16 = std::sync::atomic::AtomicU16::new(136);

pub fn set_day_of_year(day: u16) {
    DAY_OF_YEAR.store(day, std::sync::atomic::Ordering::Relaxed);
}

pub fn day_of_year() -> f32 {
    DAY_OF_YEAR.load(std::sync::atomic::Ordering::Relaxed) as f32
}

pub fn sun_at(hour: f32, lat_deg: f32) -> Vec3 {
    let (lat, tau) = (lat_deg.to_radians(), std::f32::consts::TAU);
    let decl = 23.44f32.to_radians() * (tau * (284.0 + day_of_year()) / 365.0).sin();
    let ha = (15.0 * (hour - 12.0)).to_radians();
    let sin_el = lat.sin() * decl.sin() + lat.cos() * decl.cos() * ha.cos();
    let el = sin_el.clamp(-1.0, 1.0).asin();
    let az = ha.sin().atan2(ha.cos() * lat.sin() - decl.tan() * lat.cos()) + std::f32::consts::PI;
    Vec3::new(az.sin() * el.cos(), el.sin(), -az.cos() * el.cos())
}

pub fn sky(hour: f32) -> Sky {
    let hour = hour.rem_euclid(24.0);
    let sun = sun_at(hour, crate::season::latitude());
    let cloud = crate::season::now().cloud;
    let overcast = smooth(0.7, 1.0, cloud);
    let d = smooth(-0.1, 0.1, sun.y);
    let elevation = sun.y.max(0.02).asin();
    let sun = Vec3::new(sun.x, sun.y.max(0.02), sun.z);
    let moon = Vec3::new(-0.5, 0.75, 0.45);
    let to_light = moon.normalize().lerp(sun.normalize(), d).normalize();
    let height = smooth(0.0, 0.5, elevation.sin());
    let sun_colour = mix(Color::srgb(1.0, 0.6, 0.3), Color::srgb(1.0, 0.93, 0.83), height);
    let dusk = 4.0 * d * (1.0 - d) + d * (1.0 - smooth(0.0, 0.25, elevation.sin())) * 0.6;
    let grey = Color::srgb(0.64, 0.68, 0.73);
    let zenith = mix(mix(Color::srgb(0.11, 0.30, 0.72), Color::srgb(0.18, 0.28, 0.56), dusk), grey, overcast * 0.9);
    let horizon = mix(mix(Color::srgb(0.64, 0.78, 0.93), Color::srgb(0.98, 0.64, 0.38), dusk * 0.85), grey, overcast * 0.85);
    let night = Color::srgb(0.030, 0.040, 0.095);
    let gloom = 1.0 - 0.3 * overcast;
    Sky {
        daylight: d,
        to_light,
        sun_dir: sun.normalize(),
        moon_dir: moon.normalize(),
        light_colour: mix(Color::srgb(0.62, 0.72, 1.0), mix(sun_colour, Color::srgb(0.92, 0.94, 0.98), overcast), d),
        illuminance: 1500.0 + (14_000.0 + 54_000.0 * height - 1500.0) * d * (1.0 - 0.80 * overcast),
        ambient_colour: mix(Color::srgb(0.50, 0.62, 1.0), mix(Color::srgb(0.76, 0.87, 1.0), Color::srgb(1.0, 0.85, 0.70), (1.0 - height) * 0.45 * (1.0 - overcast)), d),
        ambient: 420.0 + (220.0 - 420.0) * d,
        clear: mix(night, crate::paint::shade(horizon, gloom), d),
        zenith: mix(night, crate::paint::shade(zenith, gloom), d),
        cloud,
        fog_visibility: (170.0 + 1000.0 * d) * (1.0 - 0.3 * overcast),
        window_glow: 0.3 + (2.4 - 0.3) * (1.0 - d),
        lamp_glow: 0.35 + (3.2 - 0.35) * (1.0 - d),
        lamp_intensity: 950_000.0 * smooth(0.0, 0.7, 1.0 - d),
    }
}

const DAY_EV_SHIFT: f32 = 1.75;

fn day_ev_shift(s: &Sky) -> f32 {
    DAY_EV_SHIFT * s.daylight * (1.0 - 0.25 * smooth(0.7, 1.0, s.cloud))
}

pub fn day_exposure_scale(s: &Sky) -> f32 {
    2.0_f32.powf(day_ev_shift(s))
}

#[derive(Component)]
pub struct Sun;

#[derive(Component)]
pub struct LampLight;

const LAMP_POOL: usize = 8;

pub struct LightingPlugin;

impl Plugin for LightingPlugin {
    fn build(&self, app: &mut App) {
        bevy::asset::embedded_asset!(app, "sky.wesl");
        let hour = app.world().resource::<Settings>().hour;
        app.init_resource::<TimeOfDay>()
            .insert_resource(DirectionalLightShadowMap { size: 2048 })
            .insert_resource(ClearColor(Color::srgb(0.03, 0.04, 0.095)))
            .insert_resource(GlobalAmbientLight::default())
            .insert_resource(PinnedHour(hour))
            .add_plugins(MaterialPlugin::<SkyMaterial>::default())
            .add_systems(OnEnter(crate::screen::AppPhase::World), (spawn_lights, spawn_sky))
            .add_systems(Update, (advance_time, apply_sky, move_lamp_pool, update_sky, crate::skylight::light_sky).chain().run_if(in_state(crate::screen::AppPhase::World)));
    }
}

pub const DEFAULT_HOUR: f32 = 13.0;

#[derive(Resource)]
pub struct PinnedHour(pub Option<f32>);

fn spawn_lights(mut commands: Commands) {
    commands.spawn((
        Sun,
        DirectionalLight { shadow_maps_enabled: true, contact_shadows_enabled: true, ..default() },
        CascadeShadowConfigBuilder {
            num_cascades: 4,
            first_cascade_far_bound: 9.0,
            maximum_distance: 160.0,
            ..default()
        }
        .build(),
        Transform::from_xyz(-40.0, 60.0, 30.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));
    for _ in 0..LAMP_POOL {
        commands.spawn((
            LampLight,
            PointLight {
                color: Color::srgb(1.0, 0.72, 0.38),
                intensity: 0.0,
                range: 32.0,
                shadow_maps_enabled: false,
                ..default()
            },
            Transform::default(),
            Visibility::Hidden,
        ));
    }
}

#[derive(Component)]
struct SkyDome;
#[derive(Component)]
struct MoonDisc;
#[derive(Component)]
struct Stars;

#[derive(Clone, Copy, Debug, Default, bevy::render::render_resource::ShaderType)]
pub struct SkyParams {
    zenith: Vec4,
    horizon: Vec4,
    sun: Vec4,
    sun_colour: Vec4,
    cloud: Vec4,
    cloud_colour: Vec4,
}

#[derive(Asset, TypePath, bevy::render::render_resource::AsBindGroup, Debug, Clone, Default)]
pub struct SkyMaterial {
    #[uniform(0)]
    params: SkyParams,
}

impl Material for SkyMaterial {
    fn fragment_shader() -> bevy::shader::ShaderRef {
        bevy::shader::ShaderRef::Path(bevy::asset::AssetPath::from_path_buf(bevy::asset::embedded_path!("sky.wesl")).with_source("embedded"))
    }
}

#[derive(Resource)]
pub(crate) struct SkyMats {
    dome: Handle<SkyMaterial>,
    moon: Handle<StandardMaterial>,
    stars: Handle<StandardMaterial>,
}

const DOME_RADIUS: f32 = 900.0;
pub const SKY_GAIN: f32 = 1.7;

fn spawn_sky(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
    mut skies: ResMut<Assets<SkyMaterial>>,
) {
    let dome = skies.add(SkyMaterial::default());
    let mut g = Geo::default();
    g.lathe(Vec3::ZERO, &(0..=12).map(|i| { let a = -0.8 + i as f32 / 12.0 * (std::f32::consts::FRAC_PI_2 + 0.8); (DOME_RADIUS * a.cos(), DOME_RADIUS * a.sin()) }).collect::<Vec<_>>(), 32);
    let mut dome_mesh = g.into_mesh();
    if let Some(bevy::mesh::Indices::U32(ix)) = dome_mesh.indices_mut() {
        ix.chunks_mut(3).for_each(|t| t.swap(1, 2));
    }
    commands.spawn((SkyDome, NotShadowCaster, Mesh3d(meshes.add(dome_mesh)), MeshMaterial3d(dome.clone()), Transform::default()));
    let moon = mats.add(crate::engine::style::make_material(MatRole::Sky));
    commands.spawn((MoonDisc, NotShadowCaster, Mesh3d(meshes.add(Sphere::new(1.0).mesh().ico(1).unwrap())), MeshMaterial3d(moon.clone()), StyleRole(MatRole::Sky), Transform::default()));
    let mut st = Geo::default();
    st.colour(Color::WHITE);
    for i in 0..360_u32 {
        let h = |k: u32| crate::world_mesh::vary(i as f32 * 1.7, k as f32 * 3.1, 77 + k) as f32 / u32::MAX as f32;
        let (az, el) = (h(1) * std::f32::consts::TAU, 0.08 + h(2).powf(0.8) * 1.4);
        let dir = Vec3::new(az.cos() * el.cos(), el.sin(), az.sin() * el.cos());
        let (u, v) = (dir.cross(Vec3::Y).normalize() * 1.3, dir.cross(dir.cross(Vec3::Y)).normalize() * 1.3 * (0.6 + h(3)));
        let c = dir * (DOME_RADIUS * 0.95);
        st.tri(c - u - v, c + u - v, c + v, -dir);
    }
    let stars = mats.add(crate::engine::style::make_material(MatRole::Sky));
    commands.spawn((Stars, NotShadowCaster, Mesh3d(meshes.add(st.into_mesh())), MeshMaterial3d(stars.clone()), StyleRole(MatRole::Sky), Transform::default()));
    commands.insert_resource(SkyMats { dome, moon, stars });
}

#[allow(clippy::type_complexity)]
fn update_sky(
    tod: Res<TimeOfDay>,
    handles: Option<Res<SkyMats>>,
    mut assets: ResMut<Assets<StandardMaterial>>,
    mut skies: ResMut<Assets<SkyMaterial>>,
    cam: Query<&Transform, (With<FollowCamera>, Without<SkyDome>, Without<MoonDisc>, Without<Stars>)>,
    mut dome: Query<&mut Transform, (With<SkyDome>, Without<MoonDisc>, Without<Stars>)>,
    mut moon: Query<(&mut Transform, &mut Visibility), (With<MoonDisc>, Without<SkyDome>, Without<Stars>)>,
    mut stars: Query<(&mut Transform, &mut Visibility), (With<Stars>, Without<SkyDome>, Without<MoonDisc>)>,
) {
    let (Some(h), Ok(cam)) = (handles, cam.single()) else { return };
    let s = sky(tod.hour);
    let at = cam.translation;
    if let Ok(mut t) = dome.single_mut() {
        t.translation = at;
    }
    if let Ok((mut t, mut v)) = stars.single_mut() {
        t.translation = at;
        *v = if s.daylight < 0.6 { Visibility::Inherited } else { Visibility::Hidden };
    }
    let exp = day_exposure_scale(&s);
    if let Some(mut m) = assets.get_mut(&h.stars) {
        let k = (1.0 - s.daylight * 1.6).clamp(0.0, 1.0) * 2.5 * (1.0 - s.cloud) * exp;
        m.base_color = Color::linear_rgb(k, k, k);
    }
    if let Some(mut m) = skies.get_mut(&h.dome) {
        let v = |c: Color, k: f32| { let l = c.to_linear(); Vec4::new(l.red * k, l.green * k, l.blue * k, 1.0) };
        let lit = s.light_colour.to_linear();
        let k = SKY_GAIN * exp * (0.25 + 0.75 * s.daylight);
        m.params = SkyParams {
            zenith: v(s.zenith, SKY_GAIN * exp),
            horizon: v(s.clear, SKY_GAIN * exp),
            sun: s.sun_dir.extend(s.daylight * (1.0 - 0.7 * smooth(0.6, 1.0, s.cloud))),
            sun_colour: Vec4::new(lit.red, lit.green, lit.blue, 1.0) * 2.6 * exp,
            cloud: Vec4::new(s.cloud, tod.hour * 60.0, (day_of_year() * 3.7) % 40.0, (crate::season::latitude() * 1.3) % 40.0),
            cloud_colour: v(mix(Color::srgb(0.97, 0.97, 0.99), s.light_colour, 0.32), k * 1.32),
        };
    }
    if let (Ok((mut t, mut v)), Some(mut m)) = (moon.single_mut(), assets.get_mut(&h.moon)) {
        t.translation = at + s.moon_dir * (DOME_RADIUS * 0.9);
        t.scale = Vec3::splat(26.0);
        *v = if s.daylight < 0.6 && s.cloud < 0.7 { Visibility::Inherited } else { Visibility::Hidden };
        let k = (1.0 - s.daylight).max(0.0) * 2.2 * exp;
        m.base_color = Color::linear_rgb(0.85 * k, 0.92 * k, 1.0 * k);
    }
}

const NO_CLOCK_HOUR: f32 = 13.0;

fn advance_time(world: Option<Res<crate::devlevel::DevWorld>>, pinned: Res<PinnedHour>, mut tod: ResMut<TimeOfDay>) {
    tod.hour = pinned
        .0
        .or_else(|| world.map(|w| w.sim().world().shared.clock.hour_f32()))
        .unwrap_or(NO_CLOCK_HOUR);
}

#[allow(clippy::too_many_arguments)]
fn apply_sky(
    tod: Res<TimeOfDay>,
    mats: Option<Res<SceneMats>>,
    mut assets: ResMut<Assets<StandardMaterial>>,
    surfs: Option<ResMut<Assets<crate::surface::SurfaceMaterial>>>,
    mut sun: Query<(&mut DirectionalLight, &mut Transform), With<Sun>>,
    mut ambient: ResMut<GlobalAmbientLight>,
    mut clear: ResMut<ClearColor>,
    mut cam: Query<(&mut DistanceFog, &mut bevy::render::view::ColorGrading), With<FollowCamera>>,
) {
    let s = sky(tod.hour);
    let exp = day_exposure_scale(&s);
    if let Ok((mut light, mut t)) = sun.single_mut() {
        light.color = s.light_colour;
        light.illuminance = s.illuminance;
        *t = Transform::from_translation(s.to_light * 100.0).looking_at(Vec3::ZERO, Vec3::Y);
    }
    ambient.color = s.ambient_colour;
    ambient.brightness = s.ambient;
    clear.0 = s.clear;
    if let Ok((mut f, mut grade)) = cam.single_mut() {
        grade.global.exposure = 0.5 - 1.16 * s.daylight - day_ev_shift(&s);
        f.color = mix(Color::srgb(0.075, 0.10, 0.20), s.clear, s.daylight);
        f.falloff = FogFalloff::from_visibility_squared(s.fog_visibility);
    }
    if let Some(mut surfs) = surfs {
        let dirty: Vec<_> = surfs.iter().filter(|(_, m)| (m.extension.env.x - exp).abs() > 1e-4).map(|(id, _)| id).collect();
        for id in dirty {
            if let Some(mut m) = surfs.get_mut(id) {
                m.extension.env.x = exp;
            }
        }
    }
    if let Some(m) = mats {
        if let Some(mut mat) = assets.get_mut(&m.lit) {
            let amber = Color::srgb_u8(255, 210, 122).to_linear();
            let glass = crate::engine::look::WINDOW_GLASS.colour().to_linear();
            let day = |g: f32, a: f32| (g / a.max(1e-3)).min(4.0);
            let (d, g) = (s.daylight, s.window_glow);
            let mix = |day: f32| (day * d + g * (1.0 - d)) * exp;
            mat.base_color = Color::linear_rgb(
                mix(day(glass.red, amber.red)),
                mix(day(glass.green, amber.green)),
                mix(day(glass.blue, amber.blue)),
            );
        }
        if let Some(mut mat) = assets.get_mut(&m.pools) {
            let k = (1.0 - s.daylight * 1.4).clamp(0.0, 1.0);
            mat.base_color = Color::linear_rgba(1.0, 1.0, 1.0, k);
        }
        if let Some(mut mat) = assets.get_mut(&m.glow) {
            let g = s.lamp_glow * exp;
            mat.base_color = Color::linear_rgb(g, g, g);
        }
    }
}

fn move_lamp_pool(
    tod: Res<TimeOfDay>,
    lamps: Option<Res<Lamps>>,
    cam: Query<&Transform, (With<FollowCamera>, Without<LampLight>)>,
    mut pool: Query<(&mut PointLight, &mut Transform, &mut Visibility), With<LampLight>>,
) {
    let (Some(lamps), Ok(cam)) = (lamps, cam.single()) else { return };
    let intensity = sky(tod.hour).lamp_intensity;
    let mut order: Vec<(f32, Vec3)> = lamps.0.iter().map(|&p| (p.distance_squared(cam.translation), p)).collect();
    let n = LAMP_POOL.min(order.len());
    if n > 0 && order.len() > n {
        order.select_nth_unstable_by(n - 1, |a, b| a.0.total_cmp(&b.0));
    }
    let mut wanted: Vec<Vec3> = order.iter().take(n).map(|o| o.1).collect();
    let mut lights = pool.iter_mut().collect::<Vec<_>>();
    for (light, t, vis) in lights.iter_mut() {
        light.intensity = intensity;
        if intensity <= 0.0 {
            **vis = Visibility::Hidden;
            continue;
        }
        if let Some(i) = wanted.iter().position(|w| w.distance_squared(t.translation) < 0.01) {
            wanted.swap_remove(i);
            **vis = Visibility::Inherited;
        } else {
            **vis = Visibility::Hidden;
        }
    }
    for (_, t, vis) in lights.iter_mut() {
        if **vis == Visibility::Hidden {
            if let Some(p) = wanted.pop() {
                t.translation = p;
                **vis = if intensity > 0.0 { Visibility::Inherited } else { Visibility::Hidden };
            }
        }
    }
}
