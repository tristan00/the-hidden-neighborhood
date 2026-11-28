
use bevy::light::{CascadeShadowConfigBuilder, DirectionalLightShadowMap, GlobalAmbientLight, NotShadowCaster};
use bevy::pbr::{DistanceFog, FogFalloff};
use bevy::prelude::*;

use crate::camera::FollowCamera;
use crate::engine::{ActiveStyle, MatRole, StyleRole};
use crate::geom::Geo;
use crate::scene::{Lamps, SceneMats};
use crate::session::Session;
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

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn mix(a: Color, b: Color, t: f32) -> Color {
    let (a, b) = (a.to_linear(), b.to_linear());
    Color::LinearRgba(LinearRgba::new(
        a.red + (b.red - a.red) * t,
        a.green + (b.green - a.green) * t,
        a.blue + (b.blue - a.blue) * t,
        1.0,
    ))
}

static DAY_OF_YEAR: std::sync::atomic::AtomicU16 = std::sync::atomic::AtomicU16::new(136);

pub fn set_day_of_year(day: u16) {
    DAY_OF_YEAR.store(day, std::sync::atomic::Ordering::Relaxed);
}

pub fn day_of_year() -> f32 {
    DAY_OF_YEAR.load(std::sync::atomic::Ordering::Relaxed) as f32
}

/// The sun's direction (towards it, Bevy axes: x east, y up, -z north) at a local solar hour.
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
    let solar = if crate::season::latitude() > 0.0 { hour - 1.0 } else { hour };
    let sun = sun_at(solar, crate::season::latitude());
    let cloud = crate::season::now().cloud;
    let overcast = smooth(0.7, 1.0, cloud);
    let d = smooth(-0.1, 0.1, sun.y);
    let elevation = sun.y.max(0.02).asin();
    let sun = Vec3::new(sun.x, sun.y.max(0.02), sun.z);
    let moon = Vec3::new(-0.5, 0.75, 0.45);
    let to_light = moon.normalize().lerp(sun.normalize(), d).normalize();
    let height = smooth(0.0, 0.5, elevation.sin());
    let sun_colour = mix(Color::srgb(1.0, 0.6, 0.3), Color::srgb(1.0, 0.95, 0.88), height);
    let dusk = 4.0 * d * (1.0 - d) + d * (1.0 - smooth(0.0, 0.25, elevation.sin())) * 0.6;
    let grey = Color::srgb(0.66, 0.69, 0.72);
    let zenith = mix(mix(Color::srgb(0.08, 0.32, 0.78), Color::srgb(0.24, 0.34, 0.6), dusk), grey, overcast * 0.9);
    let horizon = mix(mix(Color::srgb(0.52, 0.69, 0.92), Color::srgb(0.98, 0.70, 0.46), dusk * 0.8), grey, overcast * 0.85);
    let night = Color::srgb(0.030, 0.040, 0.095);
    let gloom = 1.0 - 0.3 * overcast;
    Sky {
        daylight: d,
        to_light,
        sun_dir: sun.normalize(),
        moon_dir: moon.normalize(),
        light_colour: mix(Color::srgb(0.62, 0.72, 1.0), mix(sun_colour, Color::srgb(0.92, 0.94, 0.98), overcast), d),
        illuminance: 1700.0 + (3500.0 + 10500.0 * height - 1700.0) * d * (1.0 - 0.8 * overcast),
        ambient_colour: mix(Color::srgb(0.50, 0.62, 1.0), mix(Color::srgb(0.78, 0.88, 1.0), Color::srgb(1.0, 0.86, 0.72), (1.0 - height) * 0.45 * (1.0 - overcast)), d),
        ambient: 90.0 + (1100.0 - 90.0) * d * (0.6 + 0.4 * height) * (1.0 + 0.45 * overcast),
        clear: mix(night, crate::paint::shade(horizon, gloom), d),
        zenith: mix(night, crate::paint::shade(zenith, gloom), d),
        cloud,
        fog_visibility: (95.0 + 505.0 * d) * (1.0 - 0.3 * overcast),
        window_glow: 0.3 + (2.4 - 0.3) * (1.0 - d),
        lamp_glow: 0.35 + (3.2 - 0.35) * (1.0 - d),
        lamp_intensity: 950_000.0 * smooth(0.0, 0.7, 1.0 - d),
    }
}

fn styled(hour: f32, style: Option<&ActiveStyle>) -> Sky {
    match style {
        Some(st) => crate::engine::style::styled_sky(sky(hour), &st.0),
        None => sky(hour),
    }
}

#[derive(Component)]
pub struct Sun;

#[derive(Component)]
pub struct LampLight;

const LAMP_POOL: usize = 12;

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
            .add_systems(Startup, (spawn_lights, spawn_sky))
            .add_systems(Update, (advance_time, apply_sky, move_lamp_pool, update_sky).chain());
    }
}

pub const DEFAULT_HOUR: f32 = 13.0;

#[derive(Resource)]
pub struct PinnedHour(pub Option<f32>);

fn spawn_lights(mut commands: Commands) {
    commands.spawn((
        Sun,
        DirectionalLight { shadow_maps_enabled: true, ..default() },
        CascadeShadowConfigBuilder {
            num_cascades: 3,
            first_cascade_far_bound: 7.0,
            maximum_distance: 90.0,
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
struct SkyMats {
    dome: Handle<SkyMaterial>,
    moon: Handle<StandardMaterial>,
    stars: Handle<StandardMaterial>,
}

const DOME_RADIUS: f32 = 900.0;
const SKY_GAIN: f32 = 3.0;

fn spawn_sky(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
    mut skies: ResMut<Assets<SkyMaterial>>,
    style: Option<Res<ActiveStyle>>,
    mut ledger: Option<ResMut<crate::engine::StyleLedger>>,
) {
    let style = style.map_or_else(|| ActiveStyle::default().0, |s| s.0.clone());
    let mut sky_mat = |mats: &mut Assets<StandardMaterial>, base: Color| {
        let mut m = crate::engine::style::make_material(&style, MatRole::Sky);
        m.base_color = base;
        let h = mats.add(m);
        if let Some(l) = ledger.as_mut() {
            l.made.insert(h.id(), (style.id, MatRole::Sky));
        }
        h
    };
    let dome = skies.add(SkyMaterial::default());
    let mut g = Geo::default();
    g.lathe(Vec3::ZERO, &(0..=12).map(|i| { let a = -0.3 + i as f32 / 12.0 * (std::f32::consts::FRAC_PI_2 + 0.3); (DOME_RADIUS * a.cos(), DOME_RADIUS * a.sin()) }).collect::<Vec<_>>(), 32);
    let mut dome_mesh = g.into_mesh();
    if let Some(bevy::mesh::Indices::U32(ix)) = dome_mesh.indices_mut() {
        ix.chunks_mut(3).for_each(|t| t.swap(1, 2));
    }
    commands.spawn((SkyDome, NotShadowCaster, Mesh3d(meshes.add(dome_mesh)), MeshMaterial3d(dome.clone()), Transform::default()));
    let moon = sky_mat(&mut mats, Color::WHITE);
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
    let stars = sky_mat(&mut mats, Color::BLACK);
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
    style: Option<Res<ActiveStyle>>,
) {
    let (Some(h), Ok(cam)) = (handles, cam.single()) else { return };
    let s = styled(tod.hour, style.as_deref());
    let at = cam.translation;
    if let Ok(mut t) = dome.single_mut() {
        t.translation = at;
    }
    if let Ok((mut t, mut v)) = stars.single_mut() {
        t.translation = at;
        *v = if s.daylight < 0.6 { Visibility::Inherited } else { Visibility::Hidden };
    }
    if let Some(mut m) = assets.get_mut(&h.stars) {
        let k = (1.0 - s.daylight * 1.6).clamp(0.0, 1.0) * 2.5 * (1.0 - s.cloud);
        m.base_color = Color::linear_rgb(k, k, k);
    }
    if let Some(mut m) = skies.get_mut(&h.dome) {
        let v = |c: Color, k: f32| { let l = c.to_linear(); Vec4::new(l.red * k, l.green * k, l.blue * k, 1.0) };
        let lit = s.light_colour.to_linear();
        let k = SKY_GAIN * (0.25 + 0.75 * s.daylight);
        m.params = SkyParams {
            zenith: v(s.zenith, SKY_GAIN),
            horizon: v(s.clear, SKY_GAIN),
            sun: s.sun_dir.extend(s.daylight * (1.0 - 0.7 * smooth(0.6, 1.0, s.cloud))),
            sun_colour: Vec4::new(lit.red, lit.green, lit.blue, 1.0) * 2.0,
            cloud: Vec4::new(s.cloud, 0.0, (day_of_year() * 3.7) % 40.0, (crate::season::latitude() * 1.3) % 40.0),
            cloud_colour: v(mix(Color::srgb(0.95, 0.95, 0.96), s.light_colour, 0.25), k),
        };
    }
    if let (Ok((mut t, mut v)), Some(mut m)) = (moon.single_mut(), assets.get_mut(&h.moon)) {
        t.translation = at + s.moon_dir * (DOME_RADIUS * 0.9);
        t.scale = Vec3::splat(26.0);
        *v = if s.daylight < 0.6 && s.cloud < 0.7 { Visibility::Inherited } else { Visibility::Hidden };
        let k = (1.0 - s.daylight).max(0.0) * 2.2;
        m.base_color = Color::linear_rgb(0.85 * k, 0.92 * k, 1.0 * k);
    }
}

const NO_CLOCK_HOUR: f32 = 13.0;

fn advance_time(session: Option<Res<Session>>, pinned: Res<PinnedHour>, mut tod: ResMut<TimeOfDay>) {
    tod.hour = pinned
        .0
        .or_else(|| session.map(|s| s.sim().world().shared.clock.hour_f32()))
        .unwrap_or(NO_CLOCK_HOUR);
}

#[allow(clippy::too_many_arguments)]
fn apply_sky(
    tod: Res<TimeOfDay>,
    mats: Option<Res<SceneMats>>,
    mut assets: ResMut<Assets<StandardMaterial>>,
    mut sun: Query<(&mut DirectionalLight, &mut Transform), With<Sun>>,
    mut ambient: ResMut<GlobalAmbientLight>,
    mut clear: ResMut<ClearColor>,
    mut fog: Query<&mut DistanceFog, With<FollowCamera>>,
    style: Option<Res<ActiveStyle>>,
) {
    let s = styled(tod.hour, style.as_deref());
    if let Ok((mut light, mut t)) = sun.single_mut() {
        light.shadow_maps_enabled = style.as_ref().is_none_or(|st| st.0.lighting.shadows);
        light.color = s.light_colour;
        light.illuminance = s.illuminance;
        *t = Transform::from_translation(s.to_light * 100.0).looking_at(Vec3::ZERO, Vec3::Y);
    }
    ambient.color = s.ambient_colour;
    ambient.brightness = s.ambient;
    clear.0 = s.clear;
    if let Ok(mut f) = fog.single_mut() {
        f.color = mix(Color::srgb(0.075, 0.10, 0.20), s.clear, s.daylight);
        f.falloff = FogFalloff::from_visibility_squared(s.fog_visibility);
    }
    if let Some(m) = mats {
        if let Some(mut mat) = assets.get_mut(&m.lit) {
            let amber = Color::srgb_u8(255, 210, 122).to_linear();
            let glass = crate::engine::look::WINDOW_GLASS.colour().to_linear();
            let day = |g: f32, a: f32| (g / a.max(1e-3)).min(4.0);
            let (d, g) = (s.daylight, s.window_glow);
            let mix = |day: f32| day * d + g * (1.0 - d);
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
            mat.base_color = Color::linear_rgb(s.lamp_glow, s.lamp_glow, s.lamp_glow);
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
