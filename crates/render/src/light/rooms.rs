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

/// the fixtures of every room: (place, flux, reach)
pub fn fixtures(map: &Map, d: &RoomsDef) -> Vec<([f64; 3], f64, f64)> {
    let mut out = vec![];
    for it in &map.interiors {
        let Some(bl) = map.buildings.get(it.building) else { continue };
        for lvl in &it.levels {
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
                let z = bl.base + lvl.z + (lvl.height - d.drop).max(lvl.height * 0.5);
                for k in 0..n {
                    let f = (k as f64 + 0.5) / n as f64;
                    let p = if along_x { [lo[0] + (hi[0] - lo[0]) * f, (lo[1] + hi[1]) / 2.0] } else { [(lo[0] + hi[0]) / 2.0, lo[1] + (hi[1] - lo[1]) * f] };
                    if render_kit::plane::inside(&room.rings, p) {
                        // bound range to the nearest room wall plus wall thickness so unshadowed
                        // interior fixtures never bleed across exterior walls onto streets or neighbours
                        let wall_dist = room
                            .rings
                            .iter()
                            .flat_map(|r| {
                                let pts = render_kit::plane::open_ring(r);
                                (0..pts.len()).map(move |i| render_kit::plane::seg_dist(p, pts[i], pts[(i + 1) % pts.len()]))
                            })
                            .fold(f64::INFINITY, f64::min);
                        let reach = (wall_dist + d.margin).max(d.drop + d.margin);
                        out.push(([p[0], p[1], z], flux, reach));
                    }
                }
            }
        }
    }
    out
}

/// the windows of buildings whose interiors are drawn: (inner place, flux per lux of daylight)
pub fn windows(map: &Map, d: &RoomsDef) -> Vec<([f64; 3], f64)> {
    let mut out = vec![];
    for it in &map.interiors {
        let Some(bl) = map.buildings.get(it.building) else { continue };
        for o in bl.openings.iter().filter(|o| o.kind == "window" && o.part.is_none()) {
            let Some(r) = bl.rings.get(o.ring) else { continue };
            let r = render_kit::plane::open_ring(r);
            let (Some(a), Some(c)) = (r.get(o.edge), r.get((o.edge + 1) % r.len().max(1))) else { continue };
            let Some((u, _)) = render_kit::plane::dir(*a, *c) else { continue };
            let n = [-u[1], u[0]];
            let s = |k: f64| [a[0] + u[0] * o.along + n[0] * k, a[1] + u[1] * o.along + n[1] * k];
            let p = if render_kit::plane::inside(&bl.rings, s(d.inset)) { s(d.inset) } else { s(-d.inset) };
            out.push(([p[0], p[1], bl.base + o.sill + o.height / 2.0], d.vertical_share * o.width * o.height * d.transmittance));
        }
    }
    out
}

pub fn spawn(commands: &mut Commands, map: &Map, d: &RoomsDef, planck: &PlanckDef) {
    let c = blackbody(d.kelvin, planck);
    for (at, lm, reach) in fixtures(map, d) {
        commands.spawn((PointLight { intensity: lm as f32, range: reach as f32, color: Color::linear_rgb(c[0], c[1], c[2]), shadow_maps_enabled: false, ..default() }, Transform::from_translation(to_bevy(at)), Visibility::Hidden, Lamp));
    }
    for (at, per_lux) in windows(map, d) {
        commands.spawn((PointLight { intensity: 0.0, range: d.window_reach as f32, shadow_maps_enabled: false, ..default() }, Transform::from_translation(to_bevy(at)), Visibility::Hidden, WindowDay(per_lux)));
    }
}

/// the windows' daylight follows the day's (hidden at night so they do not occupy clusters)
pub fn daylight(now: Res<Lighting>, mut q: Query<(&mut PointLight, &mut Visibility, &WindowDay)>) {
    let on = now.daylight_lux > 0.0;
    for (mut l, mut v, w) in &mut q {
        l.intensity = (w.0 * now.daylight_lux) as f32;
        *v = if on { Visibility::Inherited } else { Visibility::Hidden };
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
            margin: 0.85,
            vertical_share: 0.4,
            transmittance: 0.8,
            inset: 0.5,
            window_reach: 2.5,
        };
        let list = fixtures(&map, &d);
        assert_eq!(list.len(), 2);
        for (p, _, reach) in list {
            assert!(p[0] >= 0.0 && p[0] <= 4.0 && p[1] >= 0.0 && p[1] <= 6.0);
            // nearest wall is 1.5 m away, so reach <= 2.35 m (clears inner wall without crossing streets)
            assert!(reach <= 2.35 + 1e-6, "reach {reach} exceeds room wall bound");
        }
    }
}
