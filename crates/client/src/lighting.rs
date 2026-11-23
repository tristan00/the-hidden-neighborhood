//! Day/night lighting. One directional light is the sun by day and the moon by night, blended
//! smoothly through dusk and dawn; sky, fog, ambient light, lit windows and streetlamps follow.
//! Time comes from the sim clock, or from `--hour` to pin it (screenshots, looking around).

use bevy::light::{CascadeShadowConfigBuilder, DirectionalLightShadowMap, GlobalAmbientLight, NotShadowCaster};
use bevy::pbr::{DistanceFog, FogFalloff};
use bevy::prelude::*;

use crate::camera::FollowCamera;
use crate::engine::{ActiveStyle, MatRole, StyleRole};
use crate::geom::Geo;
use crate::scene::{Lamps, SceneMats};
use crate::session::Session;
use crate::Settings;

/// Current time of day in game hours (`0.0..24.0`).
#[derive(Resource, Default, Clone, Copy)]
pub struct TimeOfDay {
    pub hour: f32,
}

/// Everything that depends on the time of day.
#[derive(Clone, Debug)]
pub struct Sky {
    /// 0 = full night, 1 = full day.
    pub daylight: f32,
    /// Direction towards the light source (unit).
    pub to_light: Vec3,
    pub sun_dir: Vec3,
    pub moon_dir: Vec3,
    pub light_colour: Color,
    pub illuminance: f32,
    pub ambient_colour: Color,
    pub ambient: f32,
    pub clear: Color,
    pub fog_visibility: f32,
    /// Multiplier on lit-window and lamp-bulb colours (HDR at night, dull glass by day).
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

pub fn sky(hour: f32) -> Sky {
    let hour = hour.rem_euclid(24.0);
    let d = smooth(5.0, 7.5, hour) * (1.0 - smooth(18.5, 21.0, hour));
    let t = ((hour - 6.0) / 14.0).clamp(0.0, 1.0);
    let elevation = 0.06 + (t * std::f32::consts::PI).sin() * 1.0;
    let sun = Vec3::new((t * std::f32::consts::PI).cos() * elevation.cos(), elevation.sin(), 0.5 * elevation.cos());
    let moon = Vec3::new(-0.5, 0.75, 0.45);
    let to_light = moon.normalize().lerp(sun.normalize(), d).normalize();
    let height = smooth(0.0, 0.4, elevation.sin());
    let sun_colour = mix(Color::srgb(1.0, 0.52, 0.28), Color::srgb(1.0, 0.95, 0.86), height);
    let dusk = 4.0 * d * (1.0 - d);
    let day_sky = mix(Color::srgb(0.46, 0.68, 0.92), Color::srgb(0.98, 0.5, 0.28), dusk * 0.85);
    Sky {
        daylight: d,
        to_light,
        sun_dir: sun.normalize(),
        moon_dir: moon.normalize(),
        light_colour: mix(Color::srgb(0.62, 0.72, 1.0), sun_colour, d),
        illuminance: 1700.0 + (1500.0 + 12500.0 * height - 1700.0) * d,
        ambient_colour: mix(Color::srgb(0.50, 0.62, 1.0), Color::srgb(0.78, 0.88, 1.0), d),
        ambient: 90.0 + (1100.0 - 90.0) * d,
        clear: mix(Color::srgb(0.030, 0.040, 0.095), day_sky, d),
        fog_visibility: 95.0 + 505.0 * d,
        window_glow: 0.3 + (2.4 - 0.3) * (1.0 - d),
        lamp_glow: 0.35 + (3.2 - 0.35) * (1.0 - d),
        lamp_intensity: 950_000.0 * smooth(0.0, 0.7, 1.0 - d),
    }
}

/// The sky for `hour` under the active style (the plain sky when there is no engine).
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

/// Real point lights are expensive; a small pool follows the lamps nearest the camera.
const LAMP_POOL: usize = 12;

pub struct LightingPlugin;

impl Plugin for LightingPlugin {
    fn build(&self, app: &mut App) {
        let hour = app.world().resource::<Settings>().hour;
        app.init_resource::<TimeOfDay>()
            .insert_resource(DirectionalLightShadowMap { size: 2048 })
            .insert_resource(ClearColor(Color::srgb(0.03, 0.04, 0.095)))
            .insert_resource(GlobalAmbientLight::default())
            .insert_resource(PinnedHour(hour))
            .add_systems(Startup, (spawn_lights, spawn_sky))
            .add_systems(Update, (advance_time, apply_sky, move_lamp_pool, update_sky).chain());
    }
}

/// The hour the sandbox's stores keep (doors open or shut, the HUD) when `--hour` does not pin one.
pub const DEFAULT_HOUR: f32 = 13.0;

/// `--hour`: pins the clock for lighting.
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
struct SunDisc;
#[derive(Component)]
struct MoonDisc;
#[derive(Component)]
struct Stars;

#[derive(Resource)]
struct SkyMats {
    dome: Handle<StandardMaterial>,
    sun: Handle<StandardMaterial>,
    moon: Handle<StandardMaterial>,
    stars: Handle<StandardMaterial>,
}

const DOME_RADIUS: f32 = 900.0;

/// The sky dome: horizon colour at the bottom, `zenith` times the horizon colour at the top (0.38 grey is the
/// original dome). The material's base colour is the horizon colour; these vertex colours shade it.
fn dome_mesh(zenith: Color) -> Mesh {
    let z = zenith.to_linear();
    let mut g = Geo::default();
    let steps = 10;
    let ring = |i: i32| {
        let a = -0.3 + (i as f32 / steps as f32) * (std::f32::consts::FRAC_PI_2 + 0.3);
        (DOME_RADIUS * a.cos(), DOME_RADIUS * a.sin(), a)
    };
    for i in 0..steps {
        let ((r0, y0, a0), (r1, y1, _)) = (ring(i), ring(i + 1));
        let k = 0.62 / (1.0 - 0.38) * (a0.max(0.0) / std::f32::consts::FRAC_PI_2).powf(0.55);
        let f = |zc: f32| 1.0 - (1.0 - zc) * k;
        g.colour(Color::linear_rgb(f(z.red), f(z.green), f(z.blue)));
        g.lathe(Vec3::ZERO, &[(r0, y0), (r1, y1)], 24);
    }
    g.into_mesh()
}

/// A gradient dome that follows the camera, plus a sun and a moon disc.
fn spawn_sky(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
    style: Option<Res<ActiveStyle>>,
    mut ledger: Option<ResMut<crate::engine::StyleLedger>>,
) {
    let dome_geo = dome_mesh(Color::linear_rgb(0.38, 0.38, 0.38));
    // The sky's materials are made by the active style like every other world material; the time-of-day systems
    // only set their colours afterwards.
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
    let (dome, sun, moon) = (sky_mat(&mut mats, Color::BLACK), sky_mat(&mut mats, Color::WHITE), sky_mat(&mut mats, Color::WHITE));
    commands.spawn((SkyDome, NotShadowCaster, Mesh3d(meshes.add(dome_geo)), MeshMaterial3d(dome.clone()), StyleRole(MatRole::Sky), Transform::default()));
    let disc = meshes.add(Sphere::new(1.0).mesh().ico(1).unwrap());
    commands.spawn((SunDisc, NotShadowCaster, Mesh3d(disc.clone()), MeshMaterial3d(sun.clone()), StyleRole(MatRole::Sky), Transform::default()));
    commands.spawn((MoonDisc, NotShadowCaster, Mesh3d(disc), MeshMaterial3d(moon.clone()), StyleRole(MatRole::Sky), Transform::default()));
    // A scatter of stars on the upper dome, fixed in the sky.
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
    commands.insert_resource(SkyMats { dome, sun, moon, stars });
}

#[allow(clippy::type_complexity)]
fn update_sky(
    tod: Res<TimeOfDay>,
    handles: Option<Res<SkyMats>>,
    mut assets: ResMut<Assets<StandardMaterial>>,
    cam: Query<&Transform, (With<FollowCamera>, Without<SkyDome>, Without<SunDisc>, Without<MoonDisc>, Without<Stars>)>,
    mut dome: Query<&mut Transform, (With<SkyDome>, Without<SunDisc>, Without<MoonDisc>, Without<Stars>)>,
    mut sun: Query<(&mut Transform, &mut Visibility), (With<SunDisc>, Without<SkyDome>, Without<MoonDisc>, Without<Stars>)>,
    mut moon: Query<(&mut Transform, &mut Visibility), (With<MoonDisc>, Without<SkyDome>, Without<SunDisc>, Without<Stars>)>,
    mut stars: Query<&mut Transform, (With<Stars>, Without<SkyDome>, Without<SunDisc>, Without<MoonDisc>)>,
    style: Option<Res<ActiveStyle>>,
    dome_handle: Query<&Mesh3d, With<SkyDome>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut dome_style: Local<&'static str>,
) {
    let (Some(h), Ok(cam)) = (handles, cam.single()) else { return };
    // The dome's top colour is part of the style: rebuild its vertex colours when the style changes.
    if let (Some(st), Ok(m)) = (style.as_ref(), dome_handle.single()) {
        if *dome_style != st.0.id {
            *dome_style = st.0.id;
            if let Some(mut mesh) = meshes.get_mut(&m.0) {
                *mesh = dome_mesh(st.0.palette.sky_zenith);
            }
        }
    }
    let s = styled(tod.hour, style.as_deref());
    let at = cam.translation;
    if let Ok(mut t) = dome.single_mut() {
        t.translation = at;
    }
    if let Ok(mut t) = stars.single_mut() {
        t.translation = at;
    }
    if let Some(mut m) = assets.get_mut(&h.stars) {
        let k = (1.0 - s.daylight * 1.6).clamp(0.0, 1.0) * 2.5;
        m.base_color = Color::linear_rgb(k, k, k);
    }
    if let Some(mut m) = assets.get_mut(&h.dome) {
        m.base_color = s.clear;
    }
    // The sun is only a disc while it is above the horizon; its colour warms as it sinks.
    if let (Ok((mut t, mut v)), Some(mut m)) = (sun.single_mut(), assets.get_mut(&h.sun)) {
        t.translation = at + s.sun_dir * (DOME_RADIUS * 0.9);
        t.scale = Vec3::splat(34.0);
        *v = if s.sun_dir.y > -0.02 && s.daylight > 0.02 { Visibility::Inherited } else { Visibility::Hidden };
        let warm = s.light_colour.to_linear();
        m.base_color = Color::linear_rgb(warm.red * 4.0, warm.green * 4.0, warm.blue * 4.0);
    }
    if let (Ok((mut t, mut v)), Some(mut m)) = (moon.single_mut(), assets.get_mut(&h.moon)) {
        t.translation = at + s.moon_dir * (DOME_RADIUS * 0.9);
        t.scale = Vec3::splat(26.0);
        *v = if s.daylight < 0.6 { Visibility::Inherited } else { Visibility::Hidden };
        let k = (1.0 - s.daylight).max(0.0) * 2.2;
        m.base_color = Color::linear_rgb(0.85 * k, 0.92 * k, 1.0 * k);
    }
}

/// Midday, for runs with no sim clock (the sandbox) and no `--hour`.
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
        // Night haze is a little lighter than the sky so distance reads as mist, not black.
        f.color = mix(Color::srgb(0.075, 0.10, 0.20), s.clear, s.daylight);
        f.falloff = FogFalloff::from_visibility_squared(s.fog_visibility);
    }
    if let Some(m) = mats {
        if let Some(mut mat) = assets.get_mut(&m.lit) {
            // By day an unlit window is glass (the guide's WINDOW_GLASS), whatever amber it is lit with at night: the
            // material multiplies the vertex colour by (glass / amber). Dusk blends between the two.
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
    // Keep each light on the same lamp while that lamp stays in the nearest set, so lights do not shuffle.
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

#[cfg(test)]
mod tests {
    use super::*;

    fn luma(c: Color) -> f32 {
        let l = c.to_linear();
        0.2126 * l.red + 0.7152 * l.green + 0.0722 * l.blue
    }

    #[test]
    fn day_and_night_are_distinctly_lit() {
        let (day, night) = (sky(13.0), sky(1.0));
        assert!(day.daylight > 0.99 && night.daylight < 0.01);
        assert!(day.illuminance > 2.0 * night.illuminance);
        assert!(day.ambient > 3.0 * night.ambient);
        assert!(luma(day.clear) > 8.0 * luma(night.clear));
        assert!(night.window_glow > 3.0 * day.window_glow);
        assert!(night.lamp_intensity > 0.0 && day.lamp_intensity == 0.0);
    }

    #[test]
    fn dusk_is_between_and_warm() {
        let (dusk, night, day) = (sky(19.5), sky(23.0), sky(13.0));
        assert!(dusk.daylight > 0.1 && dusk.daylight < 0.9);
        assert!(dusk.illuminance < day.illuminance && luma(dusk.clear) > luma(night.clear));
        let c = dusk.clear.to_linear();
        assert!(c.red > c.blue, "dusk sky should be warm");
    }
}
