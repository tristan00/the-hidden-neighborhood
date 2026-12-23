use super::rooms::RoomLights;
use super::sky::{blackbody, PlanckDef};
use super::{anchor_pos, step_pool_slots, Lighting, PoolCand, PoolRule, PoolSlot};
use bevy::prelude::*;
use map::schema::Prop;
use serde::Deserialize;

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct LampsDef {
    pub kinds: Vec<String>,
    pub lumens_attr: String,
    pub lumens: f64,
    pub kelvin: f64,
    pub height: f64,
    pub range: f64,
    pub switch_lux: f64,
}

#[derive(Component)]
pub struct Lamp;

#[derive(Component)]
pub struct StreetLamp;

const INNER_ANGLE: f32 = 32.0_f32.to_radians();
const OUTER_ANGLE: f32 = 71.0_f32.to_radians();
const MAX_ACTIVE_LAMPS: usize = 16;
const ACTIVE_LAMP_M: f32 = 45.0;
const KEEP_LAMP_M: f32 = 50.0;
const LAMP_HYSTERESIS_M: f32 = 3.5;
const MAX_TOTAL_SHADOW_POINTS: usize = 2;
const SHADOW_LAMP_M: f32 = 34.0;
const SHADOW_KEEP_M: f32 = 39.0;
const SHADOW_HYSTERESIS_M: f32 = 4.0;
const MAX_ADAPT_STOPS: f32 = 2.2;

#[derive(Resource)]
pub struct StreetLampPool {
    positions: Vec<(Vec3, f32)>,
    color: Color,
    range: f32,
    slots: Vec<PoolSlot>,
    last_state: Option<(Vec3, bool, usize, usize)>,
}

pub fn fixture(p: &Prop, model: &crate::assets::LoadedModel, transform: Transform, d: &LampsDef) -> Option<(Vec3, f32)> {
    let lens = model.parts.iter().find(|part| part.is_emissive_lamp)?;
    let center = (lens.bounds_min + lens.bounds_max) * 0.5;
    let emitter = transform.transform_point(center.with_y(lens.bounds_min.y)) - Vec3::Y * 0.06;
    let height = emitter.y - transform.translation.y;
    let rated = p.attrs.get(&d.lumens_attr).and_then(|v| v.trim().parse::<f32>().ok()).filter(|v| v.is_finite() && *v >= 0.0);
    let output = rated.unwrap_or_else(|| d.lumens as f32 * (height / 8.0).powi(2).clamp(0.18, 1.35));
    Some((emitter, output))
}

pub fn spawn(commands: &mut Commands, positions: Vec<(Vec3, f32)>, d: &LampsDef, planck: &PlanckDef) {
    let c = blackbody(d.kelvin, planck);
    let color = Color::linear_rgb(c[0], c[1], c[2]);
    let range = d.range as f32;
    let pool_len = positions.len().min(MAX_ACTIVE_LAMPS);
    let mut slots = Vec::with_capacity(pool_len);
    for _ in 0..pool_len {
        let entity = commands
            .spawn((
                SpotLight {
                    inner_angle: INNER_ANGLE,
                    outer_angle: OUTER_ANGLE,
                    radius: 0.11,
                    intensity: 0.0,
                    range,
                    color,
                    shadow_maps_enabled: false,
                    shadow_normal_bias: 0.05,
                    shadow_depth_bias: 0.02,
                    ..default()
                },
                Transform::default().looking_to(Vec3::NEG_Y, Vec3::Z),
                Visibility::Hidden,
                Lamp,
                StreetLamp,
                DespawnOnExit(crate::AppState::Playing),
            ))
            .id();
        slots.push(PoolSlot::new(entity));
    }
    commands.insert_resource(StreetLampPool {
        positions,
        color,
        range,
        slots,
        last_state: None,
    });
}

#[allow(clippy::too_many_arguments)]
pub fn update_shadows(
    now: Res<Lighting>,
    quality: Option<Res<crate::quality::Graphics>>,
    map: Res<crate::TheMap>,
    play: Option<Res<crate::play::Play>>,
    time: Res<Time<Real>>,
    rooms: Option<Res<RoomLights>>,
    mut pool: Option<ResMut<StreetLampPool>>,
    cams: Query<&Transform, (With<Camera3d>, Without<crate::ui::minimap::PlanCamera>)>,
    mut q: Query<(&mut Transform, &mut SpotLight, &mut Visibility), (With<StreetLamp>, Without<Camera3d>)>,
) {
    let Some(pool) = pool.as_mut() else { return };
    if pool.slots.is_empty() {
        return;
    }
    let Some(cam) = cams.iter().next().map(|t| t.translation) else { return };
    let (anchor, has_player) = anchor_pos(play.as_deref(), &map.0, cam);
    let spec = quality.as_deref().copied().unwrap_or_default().spec();
    let room_shadows = rooms.as_deref().map_or(0, |r| r.active_shadows);
    let shadow_budget = spec.max_shadow_points.min(MAX_TOTAL_SHADOW_POINTS).saturating_sub(room_shadows);
    let active_budget = spec.max_active_lamps.min(pool.slots.len());
    let first_tick = pool.last_state.is_none();
    let unchanged = pool
        .last_state
        .is_some_and(|(p, on, sb, ab)| on == now.lamps_on && sb == shadow_budget && ab == active_budget && p.distance_squared(anchor) < 1.0);
    let any_fading = pool.slots.iter().any(PoolSlot::is_fading);
    let any_outgoing = pool.slots.iter().any(|s| s.fading_out);
    if unchanged && !any_fading {
        return;
    }
    let rule = PoolRule {
        active_cap: active_budget,
        enter_m: ACTIVE_LAMP_M,
        keep_m: KEEP_LAMP_M,
        hysteresis_m: LAMP_HYSTERESIS_M,
        shadow_cap: shadow_budget,
        shadow_enter_m: SHADOW_LAMP_M,
        shadow_keep_m: SHADOW_KEEP_M,
        shadow_hysteresis_m: SHADOW_HYSTERESIS_M,
    };
    let dt = time.delta_secs();
    let instant = !has_player || first_tick;
    if unchanged && !any_outgoing {
        let StreetLampPool { slots, .. } = &mut **pool;
        step_pool_slots(slots, None, rule, dt, false, &mut q);
        return;
    }
    pool.last_state = Some((anchor, now.lamps_on, shadow_budget, active_budget));
    let mut cands = Vec::new();
    if now.lamps_on {
        let keep2 = KEEP_LAMP_M * KEEP_LAMP_M;
        let color = pool.color;
        let range = pool.range;
        cands.extend(pool.positions.iter().enumerate().filter_map(|(idx, &(pos, lm))| {
            let d2 = pos.distance_squared(anchor);
            (d2 <= keep2).then(|| PoolCand {
                key: idx as u64,
                pos,
                intensity: lm,
                range,
                color,
                dist: d2.sqrt(),
            })
        }));
    }
    let StreetLampPool { slots, .. } = &mut **pool;
    step_pool_slots(slots, Some(&cands), rule, dt, instant, &mut q);
}

fn incident_lux(cand: PoolCand, position: Vec3) -> f32 {
    let delta = cand.pos - position;
    if delta.y <= 0.0 || cand.range <= 0.0 {
        return 0.0;
    }
    let d2 = delta.length_squared().max(1.0);
    let cosine = delta.y / d2.sqrt();
    let beam = ((cosine - OUTER_ANGLE.cos()) / (INNER_ANGLE.cos() - OUTER_ANGLE.cos())).clamp(0.0, 1.0);
    let falloff = (1.0 - (d2 / cand.range.powi(2)).powi(2)).max(0.0);
    cand.intensity * cosine * (beam * falloff).powi(2) / (4.0 * std::f32::consts::PI * d2)
}

fn street_lux(pool: &StreetLampPool, camera: &Transform) -> f32 {
    let start = camera.translation - Vec3::Y * 1.35;
    let forward = camera.forward().as_vec3().with_y(0.0).normalize_or_zero();
    let mut lux = 0.0;
    for slot in &pool.slots {
        let Some(cand) = slot.target else { continue };
        let sample = |offset| incident_lux(cand, start + forward * offset);
        lux += super::smooth_fade(slot.fade) * (0.35 * sample(0.0) + 0.45 * sample(6.0) + 0.20 * sample(13.0));
    }
    lux
}

fn adaptation(lux: f32, base_lux: f32) -> f32 {
    (1.0 + 0.30 * lux / base_lux.max(0.1)).log2().min(MAX_ADAPT_STOPS)
}

pub fn roofed(map: &map::schema::Map, eye: Vec3) -> Option<usize> {
    let p = crate::camera::from_bevy(eye);
    map.buildings.iter().position(|b| {
        b.rings.first().is_some_and(|r| render_kit::plane::inside(std::slice::from_ref(r), [p[0], p[1]]))
            && p[2] < b.ground.unwrap_or(0.0) + b.base + b.ridge.max(b.eave)
    })
}

fn room_lux(rooms: &RoomLights, camera: &Transform) -> f32 {
    let ahead = camera.forward().as_vec3();
    [0.0, 1.2, 2.4, 3.6].map(|m| rooms.lux_at(camera.translation + ahead * m)).into_iter().fold(0.0, f32::max)
}

const INDOOR_SHARE: f32 = 0.55;
const INDOOR_MAX_STOPS: f32 = 9.0;

fn indoor_stops(lux: f32, base_lux: f32) -> f32 {
    (1.0 + INDOOR_SHARE * lux / base_lux.max(0.1)).log2().min(INDOOR_MAX_STOPS)
}

pub fn meter(
    now: Res<Lighting>,
    defs: Res<crate::defs::Defs>,
    pool: Option<Res<StreetLampPool>>,
    rooms: Option<Res<RoomLights>>,
    map: Res<crate::TheMap>,
    play: Option<Res<crate::play::Play>>,
    time: Res<Time<Real>>,
    mut previous: Local<Option<f32>>,
    mut frame: ResMut<crate::material::frame::Frame>,
    mut cams: Query<(&Transform, &mut bevy::camera::Exposure), (With<Camera3d>, Without<crate::ui::minimap::PlanCamera>)>,
) {
    let Some(pool) = pool else { return };
    let config = &defs.light.exposure;
    let base = (now.ev100.exp2() * config.calibration / config.iso) as f32;
    for (camera, mut exposure) in &mut cams {
        let indoor = play.as_deref().map_or_else(|| roofed(&map.0, camera.translation).is_some(), crate::play::Play::indoor);
        frame.shelter = if play.is_some() && !indoor {
            let [x, y, z] = crate::camera::from_bevy(camera.translation);
            let depth = map.0.terrain.as_ref().map_or(0.0, |t| t.at([x, y])) - z;
            let t = ((depth + 0.02) / 0.18).clamp(0.0, 1.0);
            (t * t * (3.0 - 2.0 * t)) as f32
        } else {
            0.0
        };
        let target = if indoor {
            let lux = rooms.as_deref().map_or(0.0, |r| room_lux(r, camera)) + street_lux(&pool, camera);
            let stops = indoor_stops(lux, base);
            let day_k = ((now.daylight_lux as f32 - 50.0) / 2000.0).clamp(0.0, 1.0);
            if day_k > 0.0 && lux < base * 0.25 {
                let deficit = (1.0 - lux / (base * 0.25).max(0.1)).clamp(0.0, 1.0);
                stops - 1.6 * day_k * deficit
            } else {
                stops
            }
        } else if now.lamps_on {
            adaptation(street_lux(&pool, camera), base)
        } else {
            0.0
        };
        let shift = if let (Some(_), Some(last)) = (play.as_ref(), *previous) {
            let rate = if target > last { 4.5 } else { 1.65 };
            target + (last - target) * (-time.delta_secs() * rate).exp()
        } else {
            target
        };
        *previous = Some(shift);
        let ev = now.ev100 as f32 + shift;
        if (ev - exposure.ev100).abs() > 0.001 {
            exposure.ev100 = ev;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lit_room_is_metered_and_a_dark_one_is_not() {
        assert_eq!(indoor_stops(0.0, 0.3), 0.0);
        assert!(indoor_stops(200.0, 0.3) > 7.0);
        assert!(indoor_stops(200.0, 20_000.0) < 0.1);
    }

    #[test]
    fn metering_follows_the_cone_and_fade_of_active_lamps() {
        let lamp = PoolCand { key: 1, pos: Vec3::Y * 6.0, intensity: 4000.0, range: 38.0, color: Color::WHITE, dist: 6.0 };
        let centre = incident_lux(lamp, Vec3::ZERO);
        assert!((8.7..8.9).contains(&centre));
        assert!(incident_lux(lamp, Vec3::X * 6.0) < centre * 0.4);
        assert_eq!(incident_lux(lamp, Vec3::Y * 7.0), 0.0);
        assert_eq!(incident_lux(lamp, Vec3::X * 20.0), 0.0);
        let mut slot = PoolSlot::new(Entity::PLACEHOLDER);
        slot.target = Some(lamp);
        slot.owner = Some(1);
        let mut pool = StreetLampPool {
            positions: vec![], slots: vec![slot], color: Color::WHITE, range: 38.0, last_state: None,
        };
        let camera = Transform::from_xyz(0.0, 1.35, 0.0);
        assert_eq!(adaptation(street_lux(&pool, &camera), 0.75), 0.0);
        pool.slots[0].fade = 0.5;
        let mid = adaptation(street_lux(&pool, &camera), 0.75);
        pool.slots[0].fade = 1.0;
        let full = adaptation(street_lux(&pool, &camera), 0.75);
        assert!(mid > 0.0 && mid < full && full <= MAX_ADAPT_STOPS);
        assert!(adaptation(street_lux(&pool, &camera), 400.0) < 0.01);
    }
}
