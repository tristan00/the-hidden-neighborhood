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
use map::gx::GridMap;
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

/// spatial grid of light sources for O(1) illuminance queries
#[derive(Default)]
pub struct LightGrid {
    inv_cell: f64,
    cells: GridMap<(i64, i64), Vec<Light>>,
}

impl LightGrid {
    pub fn new(lights: &[Light], cell: f64) -> LightGrid {
        let inv_cell = 1.0 / cell.max(1.0);
        let mut cells: GridMap<(i64, i64), Vec<Light>> = GridMap::default();
        for &l in lights {
            let p = match l {
                Light::Point { p, .. } | Light::Window { p, .. } => p,
            };
            cells.entry(((p[0] * inv_cell).floor() as i64, (p[1] * inv_cell).floor() as i64)).or_default().push(l);
        }
        LightGrid { inv_cell, cells }
    }

    #[inline]
    pub fn contrib(&self, p: Pt, z: f64, d: &LightDef) -> f64 {
        if self.cells.is_empty() {
            return 0.0;
        }
        let cx = (p[0] * self.inv_cell).floor() as i64;
        let cy = (p[1] * self.inv_cell).floor() as i64;
        let mut lux = 0.0;
        for dy in -1..=1 {
            for dx in -1..=1 {
                if let Some(list) = self.cells.get(&(cx + dx, cy + dy)) {
                    for &l in list {
                        lux += light_contrib(l, p, z, d);
                    }
                }
            }
        }
        lux
    }
}

#[inline]
fn light_contrib(l: Light, p: Pt, z: f64, d: &LightDef) -> f64 {
    match l {
        Light::Point { p: q, z: lz, cd } => {
            let dx = p[0] - q[0];
            let dy = p[1] - q[1];
            let h2 = dx * dx + dy * dy;
            if h2 > d.lamp_reach_m * d.lamp_reach_m {
                return 0.0;
            }
            let up = (lz - z).max(0.0);
            let r2 = h2 + up * up;
            if r2 > 0.0 {
                cd * up / r2.sqrt() / r2
            } else {
                0.0
            }
        }
        Light::Window { p: q, z: wz } => {
            let dx = p[0] - q[0];
            let dy = p[1] - q[1];
            let dz = wz - z;
            let r2 = dx * dx + dy * dy + dz * dz;
            if r2 > d.window_reach_m * d.window_reach_m {
                return 0.0;
            }
            let behind = d.room_lux * d.glazing;
            (behind * d.window_m2 / (std::f64::consts::PI * r2)).min(behind)
        }
    }
}

pub struct Senses {
    pub lamps: Vec<Light>,
    lamp_grid: LightGrid,
    pub surfaces: Surfaces,
    shrubs: Vec<(Vec<Pt>, [f64; 4], f64)>,
    inv_shrub_cell: f64,
    shrub_grid: GridMap<(i64, i64), Vec<usize>>,
    gait_step_db: [f64; 4],
    gait_motion: [f64; 4],
    roof_step_db: f64,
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
        let lamps: Vec<Light> = map
            .props
            .iter()
            .filter(|p| d.lamp_kinds.iter().any(|k| *k == p.kind))
            .map(|p| Light::Point { p: p.p, z: solids.ground(p.p) + if p.height > 0.0 { p.height } else { d.lamp_height_m }, cd: d.lamp_cd })
            .collect();
        let lamp_grid = LightGrid::new(&lamps, d.lamp_reach_m.max(d.window_reach_m));
        let inv_shrub_cell = 1.0 / 16.0;
        let mut shrubs = Vec::with_capacity(map.shrubs.len());
        let mut shrub_grid: GridMap<(i64, i64), Vec<usize>> = GridMap::default();
        for s in &map.shrubs {
            if let Some(r) = s.rings.first() {
                let open = geom::open_ring(r);
                let (lo, hi) = geom::bbox(open.iter());
                let idx = shrubs.len();
                shrubs.push((open, [lo[0], lo[1], hi[0], hi[1]], s.height));
                let i0 = (lo[0] * inv_shrub_cell).floor() as i64;
                let i1 = (hi[0] * inv_shrub_cell).floor() as i64;
                let j0 = (lo[1] * inv_shrub_cell).floor() as i64;
                let j1 = (hi[1] * inv_shrub_cell).floor() as i64;
                for gy in j0..=j1 {
                    for gx in i0..=i1 {
                        shrub_grid.entry((gx, gy)).or_default().push(idx);
                    }
                }
            }
        }
        let snd = &def().sound;
        let still_db = snd.step["still"];
        let gait_step_db = [
            still_db,
            snd.step.get("sneak").copied().unwrap_or(still_db),
            snd.step.get("walk").copied().unwrap_or(still_db),
            snd.step.get("run").copied().unwrap_or(still_db),
        ];
        let m = &def().sight.motion;
        let gait_motion = [
            m.get("still").copied().unwrap_or(1.0),
            m.get("sneak").copied().unwrap_or(1.0),
            m.get("walk").copied().unwrap_or(1.0),
            m.get("run").copied().unwrap_or(1.0),
        ];
        let roof_step_db = snd.surface.get("roof").copied().unwrap_or(0.0);
        Senses { lamps, lamp_grid, surfaces: Surfaces::new(map), shrubs, inv_shrub_cell, shrub_grid, gait_step_db, gait_motion, roof_step_db }
    }

    /// illuminance (lux) at a point and height from the sun and every light given
    pub fn light(&self, p: Pt, z: f64, sun: f64, extra: &[Light]) -> f64 {
        let d = &def().light;
        let mut lux = daylight(sun) + self.lamp_grid.contrib(p, z, d);
        for &l in extra {
            lux += light_contrib(l, p, z, d);
        }
        lux
    }

    /// illuminance (lux) at a point and height from precomputed `day_lux` and indexed lights
    #[inline]
    pub fn light_grid(&self, p: Pt, z: f64, day_lux: f64, extra: Option<&LightGrid>) -> f64 {
        let d = &def().light;
        day_lux + self.lamp_grid.contrib(p, z, d) + extra.map_or(0.0, |g| g.contrib(p, z, d))
    }

    /// how surely an eye at (eye, eye_z) looking along `yaw` sees a target lit by `lux`: 0 not at
    /// all, up to 1 plainly (the target's size over the smallest size it would be seen at, capped)
    pub fn sight(&self, solids: &Solids, eye: Pt, eye_z: f64, yaw: f64, who: &Traits, t: &Seen, lux: f64) -> f64 {
        let off = geom::angle_gap(geom::yaw_of(geom::sub(t.p, eye)), yaw).abs();
        let dx = t.p[0] - eye[0];
        let dy = t.p[1] - eye[1];
        self.sight_with_clear(solids, eye, eye_z, off, dx * dx + dy * dy, who, t, lux).0
    }

    /// sight evaluation using precomputed view angle `off` and squared distance `d2`, performing a
    /// single-pass dual-height DDA raycast and returning `(strength, Some(mid_clear))` so callers
    /// can reuse `mid_clear` for scent without a second raycast
    pub(crate) fn sight_with_clear(
        &self,
        solids: &Solids,
        eye: Pt,
        eye_z: f64,
        off: f64,
        d2: f64,
        who: &Traits,
        t: &Seen,
        lux: f64,
    ) -> (f64, Option<f64>) {
        let s = &def().sight;
        if off > who.field {
            return (0.0, None);
        }
        let dist = d2.sqrt().max(who.radius);
        let rel = interp(&s.acuity_by_lux, (lux * who.night_gain).max(f64::MIN_POSITIVE).log10());
        let acuity = who.acuity * rel / (1.0 + off.to_degrees() / s.e2_deg);
        let motion = self.gait_motion[t.gait as usize];
        let needed = s.detect_cycles / acuity;
        let seen = (t.size * motion / dist).atan().to_degrees();
        let strength = (seen / needed - 1.0).clamp(0.0, 1.0);
        if strength <= 0.0 {
            return (0.0, None);
        }
        // hidden in a shrub bed lower than the bed, unless close (spatial grid lookup)
        if dist > s.shrub_reveal_m {
            let key = ((t.p[0] * self.inv_shrub_cell).floor() as i64, (t.p[1] * self.inv_shrub_cell).floor() as i64);
            if let Some(bucket) = self.shrub_grid.get(&key) {
                if bucket.iter().any(|&si| {
                    let (ref r, bb, h) = self.shrubs[si];
                    t.height <= h && t.p[0] >= bb[0] && t.p[0] <= bb[2] && t.p[1] >= bb[1] && t.p[1] <= bb[3] && geom::inside(t.p, r)
                }) {
                    return (0.0, None);
                }
            }
        }
        let (top_clear, mid_clear) = solids.clear_pair(eye, eye_z, t.p, t.z + t.height, t.z + t.height * 0.5, None);
        (strength * top_clear.max(mid_clear), Some(mid_clear))
    }

    /// footsteps of a body at 1 m (dB) on the surface under it, using precomputed mass dB and indexed surface dB
    #[inline]
    pub fn steps(&self, mass_step_db: f64, gait: Gait, p: Pt, on_roof: bool) -> f64 {
        let surf_db = if on_roof { self.roof_step_db } else { self.surfaces.step_db_at(p) };
        self.gait_step_db[gait as usize] + mass_step_db + surf_db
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
    #[inline]
    pub fn smells(who: &Traits, nose: Pt, at: Pt, closed: bool) -> bool {
        let lim = who.smell * if closed { def().smell.indoor_share } else { 1.0 };
        let dx = nose[0] - at[0];
        let dy = nose[1] - at[1];
        dx * dx + dy * dy <= lim * lim
    }
}

/// whether the line from a to b inside a ground storey's level passes no inner wall away from doors
/// (GAM129: one opening model, the level's doors, for reach and sight)
pub fn indoor_clear(level: &map::layers::Level, a: Pt, b: Pt) -> bool {
    let (ax0, ax1) = (a[0].min(b[0]), a[0].max(b[0]));
    let (ay0, ay1) = (a[1].min(b[1]), a[1].max(b[1]));
    !level.walls.iter().any(|w| {
        w.line.windows(2).any(|s| {
            let (p, q) = (s[0], s[1]);
            if p[0].max(q[0]) < ax0 || p[0].min(q[0]) > ax1 || p[1].max(q[1]) < ay0 || p[1].min(q[1]) > ay1 {
                return false;
            }
            geom::seg_cross(a, b, p, q).is_some_and(|(t, _)| {
                let x = geom::lerp(a, b, t);
                !level.doors.iter().any(|d| {
                    let dx = d.p[0] - x[0];
                    let dy = d.p[1] - x[1];
                    let r = d.width * 0.5;
                    dx * dx + dy * dy <= r * r
                })
            })
        })
    })
}
