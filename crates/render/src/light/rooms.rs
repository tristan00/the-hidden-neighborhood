use super::lamps::Lamp;
use super::sky::blackbody;
use super::{anchor_pos, step_pool_slots, Lighting, PoolCand, PoolRule, PoolSlot};
use crate::camera::to_bevy;
use bevy::prelude::*;
use map::schema::Map;
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct RoomsDef {
    pub lux: BTreeMap<String, f64>,
    pub lux_other: f64,
    pub utilisation: f64,
    pub maintenance: f64,
    pub area_per_fixture: f64,
    pub max: usize,
    pub drop: f64,
    pub kelvin: f64,
    pub margin: f64,
    pub vertical_share: f64,
    pub transmittance: f64,
    pub inset: f64,
    pub window_reach: f64,
}


struct RoomFixture {
    building: usize,
    at: [f64; 3],
    flux: f64,
    reach: f64,
    fill: f64,
    is_shop: bool,
    is_bedroom: bool,
    always_lit: bool,
    hash_occ: f64,
    hash_temp: f64,
}

fn room_hash(x: f64, y: f64, z: f64, seed: f64) -> f64 {
    ((x * 12.9898 + y * 78.233 + z * 37.719 + seed).sin() * 43758.5453).fract().abs()
}

fn building_defs() -> Option<&'static render_buildings::Defs> {
    static BDEFS: std::sync::OnceLock<Option<render_buildings::Defs>> = std::sync::OnceLock::new();
    BDEFS.get_or_init(|| render_buildings::Defs::load().ok()).as_ref()
}

fn building_fixtures(
    bl: &map::schema::Building,
    it: &map::layers::Interior,
    d: &RoomsDef,
    bdefs: Option<&render_buildings::Defs>,
    out: &mut Vec<RoomFixture>,
) {
    let roof_depth = bdefs.map_or(0.25, |bd| bd.interior.trim.roof_depth);
    let ground = bl.ground.unwrap_or(0.0);
    let under = bdefs.and_then(|bd| render_buildings::roof_under(bl, bd));
    for lvl in &it.levels {
        if matches!(lvl.kind.as_str(), "crawlspace" | "attic") {
            continue;
        }
        for room in &lvl.rooms {
            let Some(ring) = room.rings.first() else { continue };
            let area = render_kit::plane::signed_area(render_kit::plane::open_ring(ring)).abs();
            if area <= 0.0 {
                continue;
            }
            let lux = d.lux.get(&room.kind).copied().unwrap_or(d.lux_other);
            let (lo, hi) = ring.iter().fold(([f64::MAX; 2], [f64::MIN; 2]), |(lo, hi), p| {
                ([lo[0].min(p[0]), lo[1].min(p[1])], [hi[0].max(p[0]), hi[1].max(p[1])])
            });
            let (dx, dy) = (hi[0] - lo[0], hi[1] - lo[1]);
            let along_x = dx >= dy;
            let aspect = dx.max(dy) / dx.min(dy).max(1.0);
            let n = ((area / d.area_per_fixture).max(aspect).ceil() as usize).clamp(1, d.max);
            let flux = lux * area / (d.utilisation * d.maintenance) / n as f64;
            let base_z = bl.base + lvl.z + (lvl.height - d.drop).max(lvl.height * 0.5);
            let (cx, cy) = ((lo[0] + hi[0]) * 0.5, (lo[1] + hi[1]) * 0.5);
            let hash_occ = room_hash(cx, cy, ground + bl.base + lvl.z, 1.3);
            let hash_temp = room_hash(cx, cy, ground + bl.base + lvl.z, 7.9);
            let is_shop = matches!(room.kind.as_str(), "shop" | "office" | "store");
            let is_bedroom = room.kind == "bedroom";
            let always_lit = matches!(room.kind.as_str(), "hall" | "shop" | "office");
            let half_ext = (dx.min(dy) * 0.52).max(0.45);
            for k in 0..n {
                let f = (k as f64 + 0.5) / n as f64;
                let p = if along_x {
                    [lo[0] + (hi[0] - lo[0]) * f, (lo[1] + hi[1]) / 2.0]
                } else {
                    [(lo[0] + hi[0]) / 2.0, lo[1] + (hi[1] - lo[1]) * f]
                };
                if render_kit::plane::inside(&room.rings, p) {
                    let mut z = base_z;
                    if let Some(u) = under.as_ref() {
                        let Some(ceil) = u.cap(p, roof_depth) else { continue };
                        if ceil <= bl.base + lvl.z + 0.6 {
                            continue;
                        }
                        z = z.min((ceil - 0.30).max(bl.base + lvl.z + 0.4));
                    } else if bl.ridge > bl.eave {
                        z = z.min((bl.base + bl.eave - 0.35).max(bl.base + lvl.z + 0.4));
                    }
                    let room_wall_dist = room
                        .rings
                        .iter()
                        .flat_map(|r| {
                            let pts = render_kit::plane::open_ring(r);
                            (0..pts.len()).map(move |i| render_kit::plane::seg_dist(p, pts[i], pts[(i + 1) % pts.len()]))
                        })
                        .fold(f64::INFINITY, f64::min);
                    let outer_wall_dist = if bl.rings.is_empty() {
                        room_wall_dist
                    } else {
                        bl.rings
                            .iter()
                            .flat_map(|r| {
                                let pts = render_kit::plane::open_ring(r);
                                (0..pts.len()).map(move |i| render_kit::plane::seg_dist(p, pts[i], pts[(i + 1) % pts.len()]))
                            })
                            .fold(f64::INFINITY, f64::min)
                    };
                    let tight_dist = room_wall_dist.min(outer_wall_dist).min(half_ext);
                    let reach = (tight_dist + d.margin).clamp(0.5, 4.2);
                    out.push(RoomFixture {
                        building: it.building,
                        at: [p[0], p[1], ground + z],
                        flux,
                        reach,
                        fill: ((dx / if along_x { n as f64 } else { 1.0 }).hypot(dy / if along_x { 1.0 } else { n as f64 }) * 0.5).hypot(lvl.height).mul_add(1.5, 0.8).clamp(3.5, 9.0),
                        is_shop,
                        is_bedroom,
                        always_lit,
                        hash_occ,
                        hash_temp,
                    });
                }
            }
        }
    }
}

fn building_windows(bl: &map::schema::Building, d: &RoomsDef, out: &mut Vec<([f64; 3], f64)>) {
    let ground = bl.ground.unwrap_or(0.0);
    for o in bl.openings.iter().filter(|o| {
        o.part.is_none()
            && (matches!(o.kind.as_str(), "window" | "shopfront" | "open")
                || (o.kind == "door"
                    && (o.attrs.get("leaf").is_some_and(|v| v == "glazed")
                        || o.attrs.get("state").is_some_and(|v| v == "open" || v == "ajar"))))
    }) {
        let Some(r) = bl.rings.get(o.ring) else { continue };
        let r = render_kit::plane::open_ring(r);
        let (Some(a), Some(c)) = (r.get(o.edge), r.get((o.edge + 1) % r.len().max(1))) else { continue };
        let Some((u, _)) = render_kit::plane::dir(*a, *c) else { continue };
        let n = [-u[1], u[0]];
        let s = |k: f64| [a[0] + u[0] * o.along + n[0] * k, a[1] + u[1] * o.along + n[1] * k];
        let p = if render_kit::plane::inside(&bl.rings, s(d.inset)) { s(d.inset) } else { s(-d.inset) };
        let boost = if matches!(o.kind.as_str(), "shopfront" | "open") { 1.35 } else { 1.0 };
        out.push(([p[0], p[1], ground + bl.base + o.sill + o.height / 2.0], d.vertical_share * o.width * o.height * d.transmittance * boost));
    }
}

#[cfg(test)]
fn room_fixtures(map: &Map, d: &RoomsDef) -> Vec<RoomFixture> {
    let bdefs = building_defs();
    let mut out = vec![];
    for it in &map.interiors {
        if let Some(bl) = map.buildings.get(it.building) {
            building_fixtures(bl, it, d, bdefs, &mut out);
        }
    }
    out
}

const MAX_ACTIVE_ROOMS: usize = 8;
const CACHE_M: f32 = 54.0;
const EVICT_M: f32 = 90.0;
const ACTIVE_ROOM_M: f32 = 45.0;
const KEEP_ROOM_M: f32 = 50.0;
const ROOM_HYSTERESIS_M: f32 = 3.5;
const MAX_ACTIVE_WINDOWS: usize = 4;
const ACTIVE_WINDOW_M: f32 = 24.0;
const KEEP_WINDOW_M: f32 = 28.0;
const WINDOW_HYSTERESIS_M: f32 = 3.0;
const SHADOW_ROOM_M: f32 = 16.0;
const SHADOW_KEEP_ROOM_M: f32 = 20.0;
const SHADOW_HYSTERESIS_M: f32 = 4.0;

struct BuildingBox {
    idx: usize,
    min: Vec3,
    max: Vec3,
}

#[derive(Clone)]
struct CachedRoom {
    key: u64,
    building: usize,
    pos: Vec3,
    base_lm: f32,
    range: f32,
    fill: f32,
    color: Color,
    is_shop: bool,
    is_bedroom: bool,
    always_lit: bool,
    hash_occ: f64,
}

#[derive(Clone, Copy)]
struct CachedWindow {
    key: u64,
    pos: Vec3,
    per_lux: f64,
    range: f32,
}

struct CachedBuilding {
    rooms: Vec<CachedRoom>,
    windows: Vec<CachedWindow>,
}

#[derive(Component)]
pub struct WindowPoolLamp;

#[derive(Component)]
pub struct RoomPoolLamp;

#[derive(Resource)]
pub struct RoomLights {
    boxes: Vec<BuildingBox>,
    cached: BTreeMap<usize, CachedBuilding>,
    room_slots: Vec<PoolSlot>,
    window_slots: Vec<PoolSlot>,
    last_cam: Option<Vec3>,
    last_lux: f64,
    last_lamps: bool,
    last_sim_bucket: i64,
    last_indoor: bool,
    last_cap: usize,
    last_shadow_cap: usize,
    pub active_shadows: usize,
}

impl RoomLights {
    pub fn lux_at(&self, eye: Vec3) -> f32 {
        self.room_slots
            .iter()
            .filter(|s| s.owner.is_some())
            .filter_map(|s| {
                let lamp = s.target?;
                let d2 = lamp.pos.distance_squared(eye).max(1.0);
                let falloff = (1.0 - (d2 / lamp.range.max(0.1).powi(2)).powi(2)).max(0.0);
                Some(super::smooth_fade(s.fade) * lamp.intensity * falloff * falloff / (4.0 * std::f32::consts::PI * d2))
            })
            .sum()
    }
}

#[inline]
fn box_dist(b: &BuildingBox, cam: Vec3) -> f32 {
    let dx = (b.min.x - cam.x).max(0.0).max(cam.x - b.max.x);
    let dy = (b.min.y - cam.y).max(0.0).max(cam.y - b.max.y);
    let dz = (b.min.z - cam.z).max(0.0).max(cam.z - b.max.z);
    (dx * dx + dy * dy + dz * dz).sqrt()
}

pub fn spawn(commands: &mut Commands, map: &Map) {
    let mut boxes = Vec::with_capacity(map.interiors.len());
    for (idx, it) in map.interiors.iter().enumerate() {
        let Some(bl) = map.buildings.get(it.building) else { continue };
        let mut lo = [f64::INFINITY; 2];
        let mut hi = [f64::NEG_INFINITY; 2];
        for p in bl.rings.iter().flatten().chain(it.levels.iter().flat_map(|l| l.rooms.iter().flat_map(|r| r.rings.iter().flatten()))) {
            lo[0] = lo[0].min(p[0]);
            lo[1] = lo[1].min(p[1]);
            hi[0] = hi[0].max(p[0]);
            hi[1] = hi[1].max(p[1]);
        }
        if !lo[0].is_finite() {
            continue;
        }
        let ground = bl.ground.unwrap_or(0.0);
        let z0 = ground + bl.base;
        let top = it.levels.iter().map(|l| l.z + l.height).fold(bl.ridge.max(bl.eave).max(3.0), f64::max);
        let z1 = ground + bl.base + top;
        boxes.push(BuildingBox {
            idx,
            min: Vec3::new(lo[0] as f32, z0 as f32, -hi[1] as f32),
            max: Vec3::new(hi[0] as f32, z1 as f32, -lo[1] as f32),
        });
    }
    let mut room_slots = Vec::with_capacity(MAX_ACTIVE_ROOMS);
    for _ in 0..MAX_ACTIVE_ROOMS {
        let entity = commands
            .spawn((
                PointLight {
                    intensity: 0.0,
                    range: 4.0,
                    shadow_maps_enabled: false,
                    shadow_normal_bias: 0.05,
                    shadow_depth_bias: 0.02,
                    ..default()
                },
                Transform::default(),
                Visibility::Hidden,
                Lamp,
                RoomPoolLamp,
                DespawnOnExit(crate::AppState::Playing),
            ))
            .id();
        room_slots.push(PoolSlot::new(entity));
    }
    let mut window_slots = Vec::with_capacity(MAX_ACTIVE_WINDOWS);
    for _ in 0..MAX_ACTIVE_WINDOWS {
        let entity = commands
            .spawn((
                PointLight {
                    intensity: 0.0,
                    range: 3.0,
                    shadow_maps_enabled: false,
                    ..default()
                },
                Transform::default(),
                Visibility::Hidden,
                WindowPoolLamp,
                DespawnOnExit(crate::AppState::Playing),
            ))
            .id();
        window_slots.push(PoolSlot::new(entity));
    }
    commands.insert_resource(RoomLights {
        boxes,
        cached: BTreeMap::new(),
        room_slots,
        window_slots,
        last_cam: None,
        last_lux: f64::NAN,
        last_lamps: false,
        last_sim_bucket: i64::MIN,
        last_indoor: false,
        last_cap: 0,
        last_shadow_cap: 0,
        active_shadows: 0,
    });
}

#[allow(clippy::type_complexity, clippy::too_many_arguments)]
pub fn update(
    now: Res<Lighting>,
    quality: Option<Res<crate::quality::Graphics>>,
    map: Res<crate::TheMap>,
    defs: Res<crate::defs::Defs>,
    play: Option<Res<crate::play::Play>>,
    time: Res<Time<Real>>,
    cams: Query<&Transform, (With<Camera3d>, Without<crate::ui::minimap::PlanCamera>)>,
    mut rooms: ResMut<RoomLights>,
    mut win_q: Query<(&mut Transform, &mut PointLight, &mut Visibility), (With<WindowPoolLamp>, Without<RoomPoolLamp>, Without<Camera3d>)>,
    mut room_q: Query<(&mut Transform, &mut PointLight, &mut Visibility), (With<RoomPoolLamp>, Without<WindowPoolLamp>, Without<Camera3d>)>,
) {
    let Some(cam) = cams.iter().next().map(|t| t.translation) else { return };
    let (anchor, has_player) = anchor_pos(play.as_deref(), &map.0, cam);
    let spec = quality.as_deref().copied().unwrap_or_default().spec();
    let max_active_rooms = spec.max_active_rooms.clamp(1, MAX_ACTIVE_ROOMS);
    let player_indoor = play.as_deref().is_some_and(crate::play::Play::indoor);
    let max_shadow_rooms = usize::from(spec.max_shadow_points > 0 && (player_indoor || (spec.max_shadow_points >= 2 && now.lamps_on)));
    let sim_bucket = play.as_deref().map_or(-1, |p| (p.sim_hour() * 12.0).floor() as i64);
    let lights_changed = rooms.last_lux != now.daylight_lux
        || rooms.last_lamps != now.lamps_on
        || rooms.last_sim_bucket != sim_bucket
        || rooms.last_indoor != player_indoor
        || rooms.last_cap != max_active_rooms
        || rooms.last_shadow_cap != max_shadow_rooms;
    let first_tick = rooms.last_cam.is_none();
    let moved = rooms.last_cam.is_none_or(|p| p.distance_squared(anchor) >= 1.0);
    let any_fading = rooms.room_slots.iter().any(PoolSlot::is_fading) || rooms.window_slots.iter().any(PoolSlot::is_fading);
    let any_outgoing = rooms.room_slots.iter().any(|s| s.fading_out) || rooms.window_slots.iter().any(|s| s.fading_out);
    if !lights_changed && !moved && !any_fading {
        return;
    }

    let dt = time.delta_secs();
    let instant = !has_player || first_tick;
    let room_rule = PoolRule {
        active_cap: max_active_rooms,
        enter_m: ACTIVE_ROOM_M,
        keep_m: KEEP_ROOM_M,
        hysteresis_m: ROOM_HYSTERESIS_M,
        shadow_cap: max_shadow_rooms,
        shadow_enter_m: SHADOW_ROOM_M,
        shadow_keep_m: SHADOW_KEEP_ROOM_M,
        shadow_hysteresis_m: SHADOW_HYSTERESIS_M,
    };
    let win_rule = PoolRule {
        active_cap: MAX_ACTIVE_WINDOWS,
        enter_m: ACTIVE_WINDOW_M,
        keep_m: KEEP_WINDOW_M,
        hysteresis_m: WINDOW_HYSTERESIS_M,
        shadow_cap: 0,
        shadow_enter_m: 0.0,
        shadow_keep_m: 0.0,
        shadow_hysteresis_m: 0.0,
    };

    let r = &mut *rooms;
    if !lights_changed && !moved && !any_outgoing {
        let (sh, _) = step_pool_slots(&mut r.room_slots, None, room_rule, dt, false, &mut room_q);
        step_pool_slots(&mut r.window_slots, None, win_rule, dt, false, &mut win_q);
        r.active_shadows = sh;
        return;
    }

    if r.cached.len() > 64 {
        let drop_keys: Vec<usize> = r
            .boxes
            .iter()
            .filter(|b| r.cached.contains_key(&b.idx) && box_dist(b, anchor) > EVICT_M)
            .map(|b| b.idx)
            .collect();
        for idx in drop_keys {
            r.cached.remove(&idx);
        }
    }
    let d = &defs.light.rooms;
    let planck = &defs.light.planck;
    let bdefs = building_defs();
    let mut tmp_fixtures = Vec::new();
    let mut tmp_wins = Vec::new();
    for b in &r.boxes {
        if r.cached.contains_key(&b.idx) || box_dist(b, anchor) > CACHE_M {
            continue;
        }
        let Some(it) = map.0.interiors.get(b.idx) else { continue };
        let Some(bl) = map.0.buildings.get(it.building) else { continue };
        tmp_fixtures.clear();
        tmp_wins.clear();
        building_fixtures(bl, it, d, bdefs, &mut tmp_fixtures);
        building_windows(bl, d, &mut tmp_wins);
        let rooms_vec = tmp_fixtures
            .iter()
            .enumerate()
            .map(|(k, f)| {
                let kelvin = (d.kelvin - 350.0 + 900.0 * f.hash_temp).clamp(2200.0, 3500.0);
                let c = blackbody(kelvin, planck);
                CachedRoom {
                    key: ((b.idx as u64) << 20) | (k as u64),
                    building: f.building,
                    pos: to_bevy(f.at),
                    base_lm: (f.flux * (0.85 + 0.30 * f.hash_temp)) as f32,
                    range: f.reach as f32,
                    fill: f.fill as f32,
                    color: Color::linear_rgb(c[0], c[1], c[2]),
                    is_shop: f.is_shop,
                    is_bedroom: f.is_bedroom,
                    always_lit: f.always_lit,
                    hash_occ: f.hash_occ,
                }
            })
            .collect();
        let win_range = d.window_reach as f32;
        let wins_vec = tmp_wins
            .iter()
            .enumerate()
            .map(|(k, &(at, per_lux))| CachedWindow {
                key: (1u64 << 62) | ((b.idx as u64) << 20) | (k as u64),
                pos: to_bevy(at),
                per_lux,
                range: win_range,
            })
            .collect();
        r.cached.insert(b.idx, CachedBuilding { rooms: rooms_vec, windows: wins_vec });
    }

    let within = if has_player && !player_indoor { None } else { super::lamps::roofed(&map.0, anchor) };
    let sim_state = play.as_deref().map(crate::play::below::room_light_state);
    let room_keep2 = KEEP_ROOM_M * KEEP_ROOM_M;
    let win_keep2 = KEEP_WINDOW_M * KEEP_WINDOW_M;
    let mut room_cands = Vec::new();
    let mut win_cands = Vec::new();
    for cb in r.cached.values() {
        for rl in &cb.rooms {
            let (on, boost) = if let Some(st) = sim_state.as_ref() {
                let store_open = st.open_stores.contains(&rl.building);
                let sleeping = st.sleeping_buildings.contains(&rl.building);
                let near_sim_lit = st.lit_windows.iter().any(|w| w.distance_squared(rl.pos) <= 36.0);
                if rl.is_shop && store_open {
                    (true, 1.35f32)
                } else if !now.lamps_on || (sleeping && rl.is_bedroom) {
                    (false, 1.0)
                } else if near_sim_lit {
                    let _ = st.has_sim_lights;
                    (true, 1.0)
                } else {
                    (rl.always_lit || rl.hash_occ < 0.58, 1.0)
                }
            } else {
                (now.lamps_on && (rl.always_lit || rl.hash_occ < 0.58), 1.0)
            };
            if on {
                let d2 = rl.pos.distance_squared(anchor);
                if d2 <= room_keep2 {
                    room_cands.push(PoolCand {
                        key: rl.key,
                        pos: rl.pos,
                        intensity: rl.base_lm * boost,
                        range: if within == Some(rl.building) { rl.fill } else { rl.range },
                        color: rl.color,
                        dist: d2.sqrt(),
                    });
                }
            }
        }
        if now.daylight_lux > 0.0 {
            for w in &cb.windows {
                let d2 = w.pos.distance_squared(anchor);
                if d2 <= win_keep2 {
                    win_cands.push(PoolCand {
                        key: w.key,
                        pos: w.pos,
                        intensity: (w.per_lux * now.daylight_lux) as f32,
                        range: w.range,
                        color: Color::WHITE,
                        dist: d2.sqrt(),
                    });
                }
            }
        }
    }

    let (sh, _) = step_pool_slots(&mut r.room_slots, Some(&room_cands), room_rule, dt, instant, &mut room_q);
    step_pool_slots(&mut r.window_slots, Some(&win_cands), win_rule, dt, instant, &mut win_q);
    r.active_shadows = sh;
    r.last_cam = Some(anchor);
    r.last_lux = now.daylight_lux;
    r.last_lamps = now.lamps_on;
    r.last_sim_bucket = sim_bucket;
    r.last_indoor = player_indoor;
    r.last_cap = max_active_rooms;
    r.last_shadow_cap = max_shadow_rooms;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn room_fixture_range_stays_inside_room_envelope() {
        let mut map = Map::default();
        map.buildings.push(map::schema::Building { base: 0.0, eave: 3.0, ridge: 3.0, ..Default::default() });
        let room = map::layers::Room {
            kind: "living".into(),
            rings: vec![vec![[0.0, 0.0], [4.0, 0.0], [4.0, 6.0], [0.0, 6.0], [0.0, 0.0]]],
            ..Default::default()
        };
        map.interiors.push(map::layers::Interior {
            building: 0,
            levels: vec![map::layers::Level { z: 0.0, height: 2.8, rooms: vec![room], ..Default::default() }],
            ..Default::default()
        });
        let d = RoomsDef {
            lux: BTreeMap::from([("living".into(), 150.0)]),
            lux_other: 150.0,
            utilisation: 1.0,
            maintenance: 1.0,
            area_per_fixture: 12.0,
            max: 4,
            drop: 0.75,
            kelvin: 2700.0,
            margin: 0.18,
            vertical_share: 0.4,
            transmittance: 0.8,
            inset: 0.5,
            window_reach: 2.5,
        };
        let list = room_fixtures(&map, &d);
        assert_eq!(list.len(), 2);
        for f in list {
            assert!(f.at[0] >= 0.0 && f.at[0] <= 4.0 && f.at[1] >= 0.0 && f.at[1] <= 6.0);
            assert!(f.reach <= 1.68 + 1e-6, "reach {} exceeds room wall bound", f.reach);
        }
    }

    #[test]
    fn room_fixtures_include_building_ground_elevation() {
        let mut map = Map::default();
        map.buildings.push(map::schema::Building { base: 0.0, eave: 3.0, ridge: 3.0, ground: Some(12.5), ..Default::default() });
        let room = map::layers::Room {
            kind: "living".into(),
            rings: vec![vec![[0.0, 0.0], [4.0, 0.0], [4.0, 4.0], [0.0, 4.0], [0.0, 0.0]]],
            ..Default::default()
        };
        map.interiors.push(map::layers::Interior {
            building: 0,
            levels: vec![map::layers::Level { z: 0.5, height: 2.5, rooms: vec![room], ..Default::default() }],
            ..Default::default()
        });
        let d = RoomsDef {
            lux: BTreeMap::from([("living".into(), 150.0)]),
            lux_other: 150.0,
            utilisation: 1.0,
            maintenance: 1.0,
            area_per_fixture: 12.0,
            max: 4,
            drop: 0.75,
            kelvin: 2700.0,
            margin: 0.08,
            vertical_share: 0.08,
            transmittance: 0.8,
            inset: 0.75,
            window_reach: 2.0,
        };
        let list = room_fixtures(&map, &d);
        assert!(!list.is_empty());
        for f in list {
            assert!(f.at[2] > 14.0 && f.at[2] < 16.0, "fixture z {} should include ground 12.5", f.at[2]);
        }
    }
}
