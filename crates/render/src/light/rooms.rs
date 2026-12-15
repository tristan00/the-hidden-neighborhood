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
use super::sky::{blackbody, PlanckDef};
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

fn room_fixtures(map: &Map, d: &RoomsDef) -> Vec<RoomFixture> {
    use rayon::prelude::*;
    let bdefs = render_buildings::Defs::load().ok();
    let roof_depth = bdefs.as_ref().map_or(0.25, |bd| bd.interior.trim.roof_depth);
    map.interiors
        .par_iter()
        .flat_map_iter(|it| {
            let mut out = vec![];
            let Some(bl) = map.buildings.get(it.building) else { return out };
            let ground = bl.ground.unwrap_or(0.0);
            let under = bdefs.as_ref().and_then(|bd| render_buildings::roof_under(bl, bd));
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
            out
        })
        .collect()
}

/// the windows of buildings whose interiors are drawn: (inner place, flux per lux of daylight)
pub fn windows(map: &Map, d: &RoomsDef) -> Vec<([f64; 3], f64)> {
    let mut out = vec![];
    for it in &map.interiors {
        let Some(bl) = map.buildings.get(it.building) else { continue };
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
    out
}

/// a streamed indoor light (ceiling fixture or window daylight), kept in a spatial grid so only
/// lights near the active camera become live Bevy PointLight entities
enum Spec {
    Fixture { at: Vec3, lm: f32, reach: f32, color: Color },
    Window { at: Vec3, per_lux: f64, reach: f32 },
}

const CELL_M: f32 = 24.0;
const SPAWN_M: f32 = 48.0;
const KEEP_M: f32 = 60.0;
const MOVE_STEP_M: f32 = 4.0;

struct Cell {
    min_y: f32,
    max_y: f32,
    lights: Vec<Spec>,
}

#[derive(Resource)]
pub struct RoomLights {
    cells: BTreeMap<(i32, i32), Cell>,
    live: BTreeMap<(i32, i32), Vec<Entity>>,
    last_cam: Option<Vec3>,
    last_lux: f64,
    last_lamps: bool,
}

fn cell_key(p: Vec3) -> (i32, i32) {
    ((p.x / CELL_M).floor() as i32, (p.z / CELL_M).floor() as i32)
}

fn cell_dist(k: (i32, i32), cell: &Cell, cam: Vec3) -> f32 {
    let cx = (k.0 as f32 + 0.5) * CELL_M;
    let cz = (k.1 as f32 + 0.5) * CELL_M;
    let dx = ((cam.x - cx).abs() - CELL_M * 0.5).max(0.0);
    let dz = ((cam.z - cz).abs() - CELL_M * 0.5).max(0.0);
    let dy = if cam.y < cell.min_y { cell.min_y - cam.y } else if cam.y > cell.max_y { cam.y - cell.max_y } else { 0.0 };
    dx.hypot(dz).hypot(dy)
}

pub fn spawn(commands: &mut Commands, map: &Map, d: &RoomsDef, planck: &PlanckDef) {
    let mut cells: BTreeMap<(i32, i32), Cell> = BTreeMap::new();
    let mut push = |p: Vec3, spec: Spec| {
        let e = cells.entry(cell_key(p)).or_insert_with(|| Cell { min_y: p.y, max_y: p.y, lights: vec![] });
        e.min_y = e.min_y.min(p.y);
        e.max_y = e.max_y.max(p.y);
        e.lights.push(spec);
    };
    for f in room_fixtures(map, d) {
        // natural evening occupancy (~58% of private rooms lit; halls/shops/offices always lit)
        // with per-room warm colour temperature variety (2350 K cosy amber to 3250 K warm white)
        if !f.always_lit && f.hash_occ >= 0.58 {
            continue;
        }
        let kelvin = (d.kelvin - 350.0 + 900.0 * f.hash_temp).clamp(2200.0, 3500.0);
        let c = blackbody(kelvin, planck);
        let p = to_bevy(f.at);
        push(p, Spec::Fixture { at: p, lm: (f.flux * (0.85 + 0.30 * f.hash_temp)) as f32, reach: f.reach as f32, color: Color::linear_rgb(c[0], c[1], c[2]) });
    }
    for (at, per_lux) in windows(map, d) {
        let p = to_bevy(at);
        push(p, Spec::Window { at: p, per_lux, reach: d.window_reach as f32 });
    }
    commands.insert_resource(RoomLights {
        cells,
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
        let gone: Vec<(i32, i32)> = r.live.keys().filter(|&&k| cell_dist(k, &r.cells[&k], cam) > KEEP_M).copied().collect();
        for k in gone {
            for e in r.live.remove(&k).unwrap_or_default() {
                commands.entity(e).despawn();
            }
        }
        let lamp_vis = if now.lamps_on { Visibility::Inherited } else { Visibility::Hidden };
        let day_vis = if now.daylight_lux > 0.0 { Visibility::Inherited } else { Visibility::Hidden };
        let want: Vec<(i32, i32)> = r.cells.iter().filter(|(&k, cell)| !r.live.contains_key(&k) && cell_dist(k, cell, cam) <= SPAWN_M).map(|(&k, _)| k).collect();
        for k in want {
            let mut ents = Vec::with_capacity(r.cells[&k].lights.len());
            for s in &r.cells[&k].lights {
                let e = match *s {
                    Spec::Fixture { at, lm, reach, color } => commands
                        .spawn((PointLight { intensity: lm, range: reach, color, shadow_maps_enabled: false, ..default() }, Transform::from_translation(at), lamp_vis, Lamp))
                        .id(),
                    Spec::Window { at, per_lux, reach } => commands
                        .spawn((PointLight { intensity: (per_lux * now.daylight_lux) as f32, range: reach, shadow_maps_enabled: false, ..default() }, Transform::from_translation(at), day_vis, WindowDay(per_lux)))
                        .id(),
                };
                ents.push(e);
            }
            r.live.insert(k, ents);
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
