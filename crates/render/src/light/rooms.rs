//! Light indoors (GAM72, GAM73): each room of the map's interiors lit by ceiling fixtures whose
//! flux gives the room the illuminance its kind calls for (lumen method: E x A / (UF x MF)), one
//! fixture per so many square metres up to a most per room, spread along the room's long axis
//! under the ceiling; they switch with the street lamps (Lamp). Each window of a building whose
//! interior the map has lets the day in: a light at its inner face whose flux is the window's share
//! of the daylight on a wall (half the horizontal) through the glass. A fixture's reach is its
//! room's (half its diagonal and a margin), so a room's light stays near its own walls, the way a
//! door is the only way out of a room for light. The engine's shading is GGX (Bevy PBR) under the
//! environment's hemisphere light. Values in defs/render/light.toml [rooms].

use super::lamps::Lamp;
use super::sky::blackbody;
use super::Lighting;
use crate::camera::to_bevy;
use bevy::prelude::*;
use map::schema::Map;
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct RoomsDef {
    /// maintained illuminance (lx) by room kind, and for kinds not listed
    pub lux: BTreeMap<String, f64>,
    pub lux_other: f64,
    /// utilisation and maintenance factors of the lumen method
    pub utilisation: f64,
    pub maintenance: f64,
    /// one fixture per this many square metres, at most `max` a room, this far under the ceiling
    pub area_per_fixture: f64,
    pub max: usize,
    pub drop: f64,
    pub kelvin: f64,
    /// a fixture reaches half its room's diagonal and this margin (m)
    pub margin: f64,
    /// daylight through a window: the vertical share of the horizontal daylight, the glass's
    /// transmittance, how far inside the light stands and how far it reaches (m)
    pub vertical_share: f64,
    pub transmittance: f64,
    pub inset: f64,
    pub window_reach: f64,
}

/// a window's daylight, its flux per lux of horizontal daylight
#[derive(Component)]
pub struct WindowDay(pub f64);

/// a room fixture before streaming: position, flux (lm), reach (m), room kind, and room hash (0..1)
struct RoomFixture {
    at: [f64; 3],
    flux: f64,
    reach: f64,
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

fn building_fixtures(bl: &map::schema::Building, it: &map::layers::Interior, d: &RoomsDef, bdefs: Option<&render_buildings::Defs>, out: &mut Vec<RoomFixture>) {
    let roof_depth = bdefs.map_or(0.25, |bd| bd.interior.trim.roof_depth);
    let ground = bl.ground.unwrap_or(0.0);
    let under = bdefs.and_then(|bd| render_buildings::roof_under(bl, bd));
    for lvl in &it.levels {
        // skip unlit utility spaces (crawlspaces, basements, bare rafter attics) so unshadowed
        // fixtures never punch glowing hotspots out through pitched roofs or foundations
        if matches!(lvl.kind.as_str(), "crawlspace" | "attic" | "basement") {
            continue;
        }
        for room in &lvl.rooms {
            let Some(ring) = room.rings.first() else { continue };
            let area = render_kit::plane::signed_area(render_kit::plane::open_ring(ring)).abs();
            if area <= 0.0 {
                continue;
            }
            let lux = d.lux.get(&room.kind).copied().unwrap_or(d.lux_other);
            // the room's long axis: its bounding box's longer side
            let (lo, hi) = ring.iter().fold(([f64::MAX; 2], [f64::MIN; 2]), |(lo, hi), p| ([lo[0].min(p[0]), lo[1].min(p[1])], [hi[0].max(p[0]), hi[1].max(p[1])]));
            let (dx, dy) = (hi[0] - lo[0], hi[1] - lo[1]);
            let along_x = dx >= dy;
            let aspect = dx.max(dy) / dx.min(dy).max(1.0);
            let n = ((area / d.area_per_fixture).max(aspect).ceil() as usize).clamp(1, d.max);
            let flux = lux * area / (d.utilisation * d.maintenance) / n as f64;
            let base_z = bl.base + lvl.z + (lvl.height - d.drop).max(lvl.height * 0.5);
            let (cx, cy) = ((lo[0] + hi[0]) * 0.5, (lo[1] + hi[1]) * 0.5);
            let hash_occ = room_hash(cx, cy, ground + bl.base + lvl.z, 1.3);
            let hash_temp = room_hash(cx, cy, ground + bl.base + lvl.z, 7.9);
            let always_lit = matches!(room.kind.as_str(), "hall" | "shop" | "office");
            for k in 0..n {
                let f = (k as f64 + 0.5) / n as f64;
                let p = if along_x { [lo[0] + (hi[0] - lo[0]) * f, (lo[1] + hi[1]) / 2.0] } else { [(lo[0] + hi[0]) / 2.0, lo[1] + (hi[1] - lo[1]) * f] };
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
                    // bound range to the nearest exterior wall (or room wall when no outline
                    // is given) plus wall thickness so unshadowed fixtures illuminate whole
                    // rooms warmly at night without leaking onto exterior facades or streets
                    let bound_rings = if bl.rings.is_empty() { &room.rings } else { &bl.rings };
                    let wall_dist = bound_rings
                        .iter()
                        .flat_map(|r| {
                            let pts = render_kit::plane::open_ring(r);
                            (0..pts.len()).map(move |i| render_kit::plane::seg_dist(p, pts[i], pts[(i + 1) % pts.len()]))
                        })
                        .fold(f64::INFINITY, f64::min);
                    let reach = (wall_dist + d.margin).max(0.5);
                    out.push(RoomFixture { at: [p[0], p[1], ground + z], flux, reach, always_lit, hash_occ, hash_temp });
                }
            }
        }
    }
}

fn building_windows(bl: &map::schema::Building, d: &RoomsDef, out: &mut Vec<([f64; 3], f64)>) {
    let ground = bl.ground.unwrap_or(0.0);
    for o in bl.openings.iter().filter(|o| o.kind == "window" && o.part.is_none()) {
        let Some(r) = bl.rings.get(o.ring) else { continue };
        let r = render_kit::plane::open_ring(r);
        let (Some(a), Some(c)) = (r.get(o.edge), r.get((o.edge + 1) % r.len().max(1))) else { continue };
        let Some((u, _)) = render_kit::plane::dir(*a, *c) else { continue };
        let n = [-u[1], u[0]];
        let s = |k: f64| [a[0] + u[0] * o.along + n[0] * k, a[1] + u[1] * o.along + n[1] * k];
        let p = if render_kit::plane::inside(&bl.rings, s(d.inset)) { s(d.inset) } else { s(-d.inset) };
        out.push(([p[0], p[1], ground + bl.base + o.sill + o.height / 2.0], d.vertical_share * o.width * o.height * d.transmittance));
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

const SPAWN_M: f32 = 48.0;
const KEEP_M: f32 = 60.0;
const MOVE_STEP_M: f32 = 4.0;

/// lightweight Bevy-space AABB for one interior building; its ceiling fixtures and window lights
/// are computed lazily only while the building is within `SPAWN_M` of the active camera
struct BuildingBox {
    idx: usize,
    min: Vec3,
    max: Vec3,
}

#[derive(Resource)]
pub struct RoomLights {
    boxes: Vec<BuildingBox>,
    live: BTreeMap<usize, Vec<Entity>>,
    last_cam: Option<Vec3>,
    last_lux: f64,
    last_lamps: bool,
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
        // to_bevy([x, y, z]) == [x, z, -y]
        boxes.push(BuildingBox {
            idx,
            min: Vec3::new(lo[0] as f32, z0 as f32, -hi[1] as f32),
            max: Vec3::new(hi[0] as f32, z1 as f32, -lo[1] as f32),
        });
    }
    commands.insert_resource(RoomLights {
        boxes,
        live: BTreeMap::new(),
        last_cam: None,
        last_lux: f64::NAN,
        last_lamps: false,
    });
}

/// stream indoor lights around the main camera and keep their intensities synced to `Lighting`
#[allow(clippy::type_complexity)]
pub fn update(
    mut commands: Commands,
    now: Res<Lighting>,
    map: Res<crate::TheMap>,
    defs: Res<crate::defs::Defs>,
    cams: Query<&Transform, (With<Camera3d>, Without<crate::ui::minimap::PlanCamera>)>,
    mut rooms: ResMut<RoomLights>,
    mut win_q: Query<(&mut PointLight, &mut Visibility, &WindowDay)>,
) {
    let Some(cam) = cams.iter().next().map(|t| t.translation) else { return };
    let lights_changed = rooms.last_lux != now.daylight_lux || rooms.last_lamps != now.lamps_on;
    let moved = rooms.last_cam.is_none_or(|p| p.distance_squared(cam) >= MOVE_STEP_M * MOVE_STEP_M);
    if !lights_changed && !moved {
        return;
    }
    if moved {
        let r = &mut *rooms;
        let gone: Vec<usize> = r.boxes.iter().filter(|b| r.live.contains_key(&b.idx) && box_dist(b, cam) > KEEP_M).map(|b| b.idx).collect();
        for idx in gone {
            for e in r.live.remove(&idx).unwrap_or_default() {
                commands.entity(e).despawn();
            }
        }
        let want: Vec<usize> = r.boxes.iter().filter(|b| !r.live.contains_key(&b.idx) && box_dist(b, cam) <= SPAWN_M).map(|b| b.idx).collect();
        if !want.is_empty() {
            let d = &defs.light.rooms;
            let planck = &defs.light.planck;
            let bdefs = building_defs();
            let lamp_vis = if now.lamps_on { Visibility::Inherited } else { Visibility::Hidden };
            let day_vis = if now.daylight_lux > 0.0 { Visibility::Inherited } else { Visibility::Hidden };
            let mut fixtures = Vec::new();
            let mut wins = Vec::new();
            for idx in want {
                let Some(it) = map.0.interiors.get(idx) else { continue };
                let Some(bl) = map.0.buildings.get(it.building) else { continue };
                fixtures.clear();
                wins.clear();
                building_fixtures(bl, it, d, bdefs, &mut fixtures);
                building_windows(bl, d, &mut wins);
                let mut ents = Vec::with_capacity(fixtures.len() + wins.len());
                for f in &fixtures {
                    // natural evening occupancy (~58% of private rooms lit; halls/shops/offices always lit)
                    // with per-room warm colour temperature variety (2350 K cosy amber to 3250 K warm white)
                    if !f.always_lit && f.hash_occ >= 0.58 {
                        continue;
                    }
                    let kelvin = (d.kelvin - 350.0 + 900.0 * f.hash_temp).clamp(2200.0, 3500.0);
                    let c = blackbody(kelvin, planck);
                    let lm = (f.flux * (0.85 + 0.30 * f.hash_temp)) as f32;
                    let e = commands
                        .spawn((PointLight { intensity: lm, range: f.reach as f32, color: Color::linear_rgb(c[0], c[1], c[2]), shadow_maps_enabled: false, ..default() }, Transform::from_translation(to_bevy(f.at)), lamp_vis, Lamp))
                        .id();
                    ents.push(e);
                }
                for &(at, per_lux) in &wins {
                    let e = commands
                        .spawn((PointLight { intensity: (per_lux * now.daylight_lux) as f32, range: d.window_reach as f32, shadow_maps_enabled: false, ..default() }, Transform::from_translation(to_bevy(at)), day_vis, WindowDay(per_lux)))
                        .id();
                    ents.push(e);
                }
                r.live.insert(idx, ents);
            }
        }
        r.last_cam = Some(cam);
    }
    if lights_changed {
        let day_vis = if now.daylight_lux > 0.0 { Visibility::Inherited } else { Visibility::Hidden };
        for (mut l, mut v, w) in &mut win_q {
            l.intensity = (w.0 * now.daylight_lux) as f32;
            *v = day_vis;
        }
        rooms.last_lux = now.daylight_lux;
        rooms.last_lamps = now.lamps_on;
    }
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
            // nearest wall is 1.5 m away, so reach <= 1.68 m (clears inner wall without bleeding through exterior facade)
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
