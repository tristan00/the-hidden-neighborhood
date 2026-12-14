//! Lamps: a point light at every lamp the map has (and nowhere else), on while the daylight is
//! under the photocontrol's switching level. The engine's clustered lights draw all of them, so
//! which lamps light a frame does not depend on the camera.

use super::sky::{blackbody, PlanckDef};
use crate::camera::to_bevy;
use bevy::prelude::*;
use map::schema::Map;
use serde::Deserialize;

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct LampsDef {
    pub kinds: Vec<String>,
    /// the prop attribute that states a lamp's luminous flux (lm)
    pub lumens_attr: String,
    pub lumens: f64,
    pub kelvin: f64,
    pub height: f64,
    pub range: f64,
    pub switch_lux: f64,
}

/// a lamp's light
#[derive(Component)]
pub struct Lamp;

/// where the map's lamps are (map coordinates, the light's height included) and their flux
pub fn lamps(map: &Map, d: &LampsDef) -> Vec<([f64; 3], f64)> {
    map.props
        .iter()
        .filter(|p| d.kinds.iter().any(|k| *k == p.kind))
        .map(|p| {
            let ground = map.terrain.as_ref().map_or(0.0, |t| t.at(p.p));
            let h = if p.height > 0.0 { p.height } else { d.height };
            let lm = p.attrs.get(&d.lumens_attr).and_then(|v| v.trim().parse().ok()).unwrap_or(d.lumens);
            ([p.p[0], p.p[1], ground + h], lm)
        })
        .collect()
}

pub fn spawn(commands: &mut Commands, map: &Map, d: &LampsDef, planck: &PlanckDef) {
    let c = blackbody(d.kelvin, planck);
    for (at, lm) in lamps(map, d) {
        commands.spawn((
            PointLight { intensity: lm as f32, range: d.range as f32, color: Color::linear_rgb(c[0], c[1], c[2]), shadow_maps_enabled: false, ..default() },
            Transform::from_translation(to_bevy(at)),
            Visibility::Hidden,
            Lamp,
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::schema::Prop;

    #[test]
    fn a_light_at_each_mapped_lamp() {
        let d = LampsDef { kinds: vec!["street_lamp".into()], lumens_attr: "light:lumen".into(), lumens: 5000.0, kelvin: 3000.0, height: 6.0, range: 40.0, switch_lux: 21.5 };
        let prop = |kind: &str, h: f64| Prop { kind: kind.into(), p: [1.0, 2.0], yaw: 0.0, height: h, text: String::new(), source: String::new(), inferred: false, attrs: Default::default(), filled_by: String::new() };
        let mut map = Map::default();
        map.props = vec![prop("street_lamp", 0.0), prop("bench", 0.0), prop("street_lamp", 9.0)];
        map.props[2].attrs.insert("light:lumen".into(), "12000".into());
        let l = lamps(&map, &d);
        assert_eq!(l.len(), 2);
        assert_eq!(l[0], ([1.0, 2.0, 6.0], 5000.0));
        assert_eq!(l[1], ([1.0, 2.0, 9.0], 12000.0));
    }
}
