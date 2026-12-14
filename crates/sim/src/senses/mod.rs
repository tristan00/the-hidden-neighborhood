//! Senses: the light at a point (the sun at the place, street lamps, lit windows, motion lights),
//! sight (acuity in that light, off the line of gaze, motion, cover and the solids between), hearing
//! (levels falling with distance and through facades against the background) and smell. One model
//! for people and animals: each kind brings its own acuity, field, night gain and hearing (defs/sim/
//! species.toml). Values in `defs/sim/senses.toml`.

mod surface;

pub use surface::Surfaces;

use crate::body::solids::Solids;
use crate::body::Gait;
use crate::geom::{self, Pt};
use crate::mind::traits::{interp, Traits};
use map::schema::Map;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::sync::OnceLock;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    pub light: LightDef,
    pub sight: SightDef,
    pub sound: SoundDef,
    pub smell: SmellDef,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LightDef {
    pub daylight: Vec<[f64; 2]>,
    pub lamp_kinds: Vec<String>,
    pub lamp_cd: f64,
    pub lamp_height_m: f64,
    pub lamp_reach_m: f64,
    pub room_lux: f64,
    pub glazing: f64,
    pub window_m2: f64,
    pub window_reach_m: f64,
    pub motion_cd: f64,
    pub motion_height_m: f64,
    pub motion_detect_m: f64,
    pub motion_on_s: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SightDef {
    pub acuity_by_lux: Vec<[f64; 2]>,
    pub detect_cycles: f64,
    pub e2_deg: f64,
    pub motion: BTreeMap<String, f64>,
    pub rate: f64,
    pub forget: f64,
    pub think_s: f64,
    pub shrub_reveal_m: f64,
    pub reach_m: f64,
    pub indoor_m: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SoundDef {
    pub person_kg: f64,
    pub step: BTreeMap<String, f64>,
    pub surface: BTreeMap<String, f64>,
    pub vocal: BTreeMap<String, f64>,
    pub knock: f64,
    pub lid: f64,
    pub door: f64,
    pub rummage: f64,
    pub dig: f64,
    pub facade_db: f64,
    pub ambient_day: f64,
    pub ambient_night: f64,
    pub ambient_indoor: f64,
    pub reach_m: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SmellDef {
    pub indoor_share: f64,
}

static D: OnceLock<Def> = OnceLock::new();
pub fn def() -> &'static Def {
    map::defs::once(&D, "sim/senses")
}

/// decibels: ten times the decimal logarithm of a power ratio (ISO 80000-3), twenty of an amplitude
const DB_POWER: f64 = 10.0;
const DB_AMPLITUDE: f64 = 20.0;

/// a light source: where, how high (absolute), its intensity (cd) or, for a window, its lux and area
#[derive(Clone, Copy, Debug)]
pub enum Light {
    Point { p: Pt, z: f64, cd: f64 },
    Window { p: Pt, z: f64 },
}

/// what a body looks like to an eye
#[derive(Clone, Copy, Debug)]
pub struct Seen {
    pub p: Pt,
    pub z: f64,
    pub height: f64,
    /// the smaller side the eye sees (m)
    pub size: f64,
    pub gait: Gait,
    pub indoor: Option<usize>,
}

pub struct Senses {
    pub lamps: Vec<Light>,
    pub surfaces: Surfaces,
    shrubs: Vec<(Vec<Pt>, f64)>,
}

/// horizontal illuminance (lux) of the sun and sky at this sun elevation
pub fn daylight(sun: f64) -> f64 {
    let d = &def().light;
    if sun < d.daylight[0][0] {
        return 0.0;
    }
    DB_POWER.powf(interp(&d.daylight, sun))
}

impl Senses {
    pub fn new(map: &Map, solids: &Solids) -> Senses {
        let d = &def().light;
        let lamps = map
            .props
            .iter()
            .filter(|p| d.lamp_kinds.iter().any(|k| *k == p.kind))
            .map(|p| Light::Point { p: p.p, z: solids.ground(p.p) + if p.height > 0.0 { p.height } else { d.lamp_height_m }, cd: d.lamp_cd })
            .collect();
        let shrubs = map.shrubs.iter().filter_map(|s| s.rings.first().map(|r| (geom::open_ring(r), s.height))).collect();
        Senses { lamps, surfaces: Surfaces::new(map), shrubs }
    }

    /// illuminance (lux) at a point and height from the sun and every light given
    pub fn light(&self, p: Pt, z: f64, sun: f64, extra: &[Light]) -> f64 {
        let d = &def().light;
        let mut lux = daylight(sun);
        for l in self.lamps.iter().chain(extra) {
            lux += match *l {
                Light::Point { p: q, z: lz, cd } => {
                    let h = geom::dist(p, q);
                    if h > d.lamp_reach_m {
                        continue;
                    }
                    let up = (lz - z).max(0.0);
                    let r2 = h * h + up * up;
                    // inverse square, and the cosine of the angle to the vertical on a level ground
                    if r2 > 0.0 {
                        cd * up / r2.sqrt() / r2
                    } else {
                        0.0
                    }
                }
                Light::Window { p: q, z: wz } => {
                    let r = geom::dist(p, q).hypot(wz - z);
                    if r > d.window_reach_m {
                        continue;
                    }
                    let behind = d.room_lux * d.glazing;
                    (behind * d.window_m2 / (std::f64::consts::PI * r * r)).min(behind)
                }
            };
        }
        lux
    }

    /// how surely an eye at (eye, eye_z) looking along `yaw` sees a target lit by `lux`: 0 not at
    /// all, up to 1 plainly (the target's size over the smallest size it would be seen at, capped)
    pub fn sight(&self, solids: &Solids, eye: Pt, eye_z: f64, yaw: f64, who: &Traits, t: &Seen, lux: f64) -> f64 {
        let s = &def().sight;
        let dist = geom::dist(eye, t.p).max(who.radius);
        let off = geom::angle_gap(geom::yaw_of(geom::sub(t.p, eye)), yaw).abs();
        if off > who.field {
            return 0.0;
        }
        // hidden in a shrub bed lower than the bed, unless close
        if dist > s.shrub_reveal_m && self.shrubs.iter().any(|(r, h)| t.height <= *h && geom::inside(t.p, r)) {
            return 0.0;
        }
        let rel = interp(&s.acuity_by_lux, (lux * who.night_gain).max(f64::MIN_POSITIVE).log10());
        let acuity = who.acuity * rel / (1.0 + off.to_degrees() / s.e2_deg);
        let motion = *s.motion.get(t.gait.name()).unwrap_or(&1.0);
        let needed = s.detect_cycles / acuity;
        let seen = (t.size * motion / dist).atan().to_degrees();
        let strength = (seen / needed - 1.0).clamp(0.0, 1.0);
        if strength <= 0.0 {
            return 0.0;
        }
        let clear = solids.clear(eye, eye_z, t.p, t.z + t.height, None).max(solids.clear(eye, eye_z, t.p, t.z + t.height * 0.5, None));
        strength * clear
    }

    /// footsteps of a body at 1 m (dB) on the surface under it
    pub fn steps(&self, t: &Traits, gait: Gait, surface: &str) -> f64 {
        let s = &def().sound;
        s.step.get(gait.name()).copied().unwrap_or(s.step["still"]) + DB_POWER * (t.mass / s.person_kg).log10() + s.surface.get(surface).copied().unwrap_or(0.0)
    }

    /// the level (dB) of a source of `db` at 1 m heard at `ear`, through a facade when one of
    /// them is indoors and the other not
    pub fn level(db: f64, src: Pt, src_in: Option<usize>, ear: Pt, ear_in: Option<usize>) -> f64 {
        let s = &def().sound;
        let d = geom::dist(src, ear).max(1.0);
        db - DB_AMPLITUDE * d.log10() - if src_in != ear_in { s.facade_db } else { 0.0 }
    }

    /// by how many dB a level is above what this kind hears against the background (negative:
    /// not heard)
    pub fn heard(level: f64, who: &Traits, indoor: bool, dark: bool) -> f64 {
        let s = &def().sound;
        let ambient = if indoor {
            s.ambient_indoor
        } else if dark {
            s.ambient_night
        } else {
            s.ambient_day
        };
        level - (ambient + who.hearing_db)
    }

    /// whether a food source at `at` is smelt from `nose`
    pub fn smells(who: &Traits, nose: Pt, at: Pt, closed: bool) -> bool {
        let k = if closed { def().smell.indoor_share } else { 1.0 };
        geom::dist(nose, at) <= who.smell * k
    }
}

/// whether the line from a to b inside building b's ground storey passes no inner wall away from
/// the wall's doors (GAM129: one opening model, the level's doors, for reach and sight)
pub fn indoor_clear(map: &Map, building: usize, a: Pt, b: Pt) -> bool {
    let Some(level) = map.interiors.iter().find(|x| x.building == building).and_then(|x| x.levels.iter().filter(|l| l.z >= 0.0).min_by(|p, q| p.z.total_cmp(&q.z))) else { return true };
    !level.walls.iter().any(|w| {
        w.line.windows(2).any(|s| {
            geom::seg_cross(a, b, s[0], s[1]).is_some_and(|(t, _)| {
                let x = geom::lerp(a, b, t);
                !level.doors.iter().any(|d| geom::dist(d.p, x) <= d.width * 0.5)
            })
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn light_falls_off_and_dark_is_dark() {
        map::defs::init(&map::defs::test_root());
        assert!(daylight(30.0) > 10_000.0 && daylight(-8.0) < 3.4 && daylight(-30.0) == 0.0);
        let map = Map::default();
        let solids = Solids::from_map(&map, &Default::default(), &[], crate::body::def());
        let mut s = Senses::new(&map, &solids);
        s.lamps.push(Light::Point { p: [0.0, 0.0], z: 6.0, cd: 600.0 });
        let under = s.light([0.0, 0.0], 0.0, -20.0, &[]);
        let away = s.light([10.0, 0.0], 0.0, -20.0, &[]);
        assert!(under > 10.0 && away < under && away > 1.0, "{under} {away}");
        // a person sees a person 20 m off by day, not a rat 60 m off at night without lamps
        let me = Traits::of("person", 35.0, 1.0).unwrap();
        let other = Seen { p: [20.0, 0.0], z: 0.0, height: 1.7, size: 0.4, gait: Gait::Walk, indoor: None };
        assert!(s.sight(&solids, [0.0, 0.0], 1.6, 0.0, &me, &other, daylight(30.0)) > 0.5);
        let rat = Seen { p: [60.0, 0.0], z: 0.0, height: 0.1, size: 0.07, gait: Gait::Still, indoor: None };
        assert_eq!(s.sight(&solids, [0.0, 0.0], 1.6, 0.0, &me, &rat, daylight(-20.0)), 0.0);
        // behind the observer: not seen
        assert_eq!(s.sight(&solids, [40.0, 0.0], 1.6, 0.0, &me, &other, daylight(30.0)), 0.0);
        // a bark is heard 100 m off at night outdoors, a creeping fox is not 10 m off
        let bark = Senses::level(85.0, [0.0, 0.0], None, [100.0, 0.0], None);
        assert!(Senses::heard(bark, &me, false, true) > 0.0);
        let fox = Traits::of("red_fox", 3.0, 1.0).unwrap();
        let creep = Senses::level(s.steps(&fox, Gait::Sneak, "grass"), [0.0, 0.0], None, [10.0, 0.0], None);
        assert!(Senses::heard(creep, &me, false, true) < 0.0);
    }
}
