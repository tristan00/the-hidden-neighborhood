//! How people notice animals: by sight (a view with a sharp centre, a near periphery and a far periphery that only
//! catches movement, nothing behind; distance, light, the animal's size and how it moves; cover in between) and by
//! sound (every noise has a radius; a person hears it inside that radius times their hearing, less indoors). No
//! randomness: the same scene gives the same reaction.

use crate::map::Vec2;

use super::grid::WalkGrid;
use super::plan::{Daylight, Senses};

/// How an animal is moving this tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Motion {
    Still,
    Sneak,
    Walk,
    Run,
    Climb,
    Air,
    /// Head down in a pot or a bed: small, busy movements.
    Eating,
    /// Keeping still the way an animal that knows how does (the `FreezeStill` trick): half as visible as still.
    Frozen,
}

impl Motion {
    /// How much easier the movement makes the animal to see (still = hard).
    pub fn visibility(self) -> f32 {
        match self {
            Motion::Still => 0.25,
            Motion::Frozen => 0.12,
            Motion::Sneak => 0.4,
            Motion::Eating => 0.5,
            Motion::Walk => 0.8,
            Motion::Climb => 1.0,
            Motion::Run => 1.2,
            Motion::Air => 1.2,
        }
    }
    /// Whether the far periphery (which only sees movement) catches it.
    pub fn moving(self) -> bool {
        !matches!(self, Motion::Still | Motion::Frozen)
    }
    /// The radius of the noise the movement makes, metres: footfalls on grass and paving.
    pub fn noise_m(self) -> f32 {
        match self {
            Motion::Still | Motion::Frozen | Motion::Eating => 0.0,
            Motion::Sneak => 0.6,
            Motion::Walk => 2.5,
            Motion::Climb => 3.0,
            Motion::Run => 5.0,
            Motion::Air => 0.0,
        }
    }
}

/// How fast awareness builds from a full-strength sighting, per second.
pub const SIGHT_RATE: f32 = 2.2;

/// Light at `now_s` seconds after local midnight on a day with `dl`: 1 by day, falling through dusk to 0.12 at night
/// (twilight lasts 40 minutes), plus streetlamp pools at night.
pub fn light_at(dl: Daylight, now_s: u32, lamps: &[Vec2], p: Vec2) -> f32 {
    let s = now_s % 86_400;
    let tw = 40.0 * 60.0;
    let (rise, set) = (dl.sunrise_s as f32, dl.sunset_s as f32);
    let t = s as f32;
    let day = if t >= rise && t <= set {
        1.0
    } else {
        let off = if t < rise { rise - t } else { t - set };
        (1.0 - off / tw).clamp(0.0, 1.0)
    };
    let ambient = 0.12 + 0.88 * day;
    let lamp = if day < 0.5 {
        lamps.iter().map(|l| (1.0 - (l.x - p.x).hypot(l.y - p.y) / 9.0).max(0.0) * 0.55).fold(0.0, f32::max)
    } else {
        0.0
    };
    (ambient + lamp).min(1.0)
}

/// Angle between the way `heading` points and the line from `from` to `to`, degrees (0..180).
pub fn angle_off_deg(heading: Vec2, from: Vec2, to: Vec2) -> f32 {
    let (dx, dy) = (to.x - from.x, to.y - from.y);
    let (l, hl) = (dx.hypot(dy), heading.x.hypot(heading.y));
    if l < 1e-4 || hl < 1e-4 {
        return 0.0;
    }
    let c = ((dx * heading.x + dy * heading.y) / (l * hl)).clamp(-1.0, 1.0);
    c.acos().to_degrees()
}

/// Which part of the view an angle falls in, and how much of a sighting that part delivers.
pub fn zone_factor(senses: &Senses, off_deg: f32, motion: Motion) -> f32 {
    if off_deg <= senses.focus_deg {
        1.0
    } else if off_deg <= senses.near_deg {
        0.55
    } else if off_deg <= senses.side_deg && motion.moving() {
        0.22
    } else {
        0.0
    }
}

/// What a person sees of an animal.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sighting {
    /// 0.. how strongly (0 = not at all).
    pub strength: f32,
    pub off_deg: f32,
    pub distance_m: f32,
    /// The cover was in the way.
    pub hidden: bool,
}

/// The animal being looked at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Seen {
    pub pos: Vec2,
    /// Height of its middle and top above the ground, metres.
    pub mid_z: f32,
    pub top_z: f32,
    pub length_m: f32,
    pub motion: Motion,
}

/// How strongly a person whose eyes are at `eye` (`eye_z` up), looking along `look`, sees `who` in light `light`.
pub fn sighting(grid: &WalkGrid, senses: &Senses, eye: Vec2, eye_z: f32, look: Vec2, who: &Seen, light: f32) -> Sighting {
    let d = (who.pos.x - eye.x).hypot(who.pos.y - eye.y);
    let off = angle_off_deg(look, eye, who.pos);
    let zone = zone_factor(senses, off, who.motion);
    // A small animal is harder to see far off: the range scales with its size (a 50 cm animal at the full range).
    let size = (who.length_m / 0.5).clamp(0.3, 1.6);
    let range = senses.vision_m * light.sqrt() * size.sqrt();
    let near = (1.0 - d / range.max(0.1)).max(0.0);
    let mut s = Sighting { strength: 0.0, off_deg: off, distance_m: d, hidden: false };
    if zone <= 0.0 || near <= 0.0 {
        return s;
    }
    // Seen if the line to its top or its middle clears the cover.
    let skip = 0.4;
    if !grid.sight_clear(eye, eye_z, who.pos, who.top_z, skip) && !grid.sight_clear(eye, eye_z, who.pos, who.mid_z, skip) {
        s.hidden = true;
        return s;
    }
    s.strength = zone * near * size * who.motion.visibility() * light;
    s
}

/// How strongly a person at `ear` hears a noise of `radius_m` at `at` (0 = not at all, 1 = right beside it).
pub fn hearing(senses: &Senses, indoors: bool, ear: Vec2, at: Vec2, radius_m: f32) -> f32 {
    let r = radius_m * senses.hearing * if indoors { 0.5 } else { 1.0 };
    if r <= 0.0 {
        return 0.0;
    }
    let d = (at.x - ear.x).hypot(at.y - ear.y);
    (1.0 - d / r).max(0.0)
}

/// How fast awareness builds from smelling an animal right under the nose, per second (a dog or a cat).
pub const SMELL_RATE: f32 = 0.9;

/// How strongly a pet at `nose` smells an animal at `at` (0 = not at all): within `range_m`, much less through a wall.
pub fn smelling(range_m: f32, indoors: bool, nose: Vec2, at: Vec2) -> f32 {
    let r = range_m * if indoors { 0.25 } else { 1.0 };
    if r <= 0.0 {
        return 0.0;
    }
    let d = (at.x - nose.x).hypot(at.y - nose.y);
    (1.0 - d / r).max(0.0)
}

/// Light from a lit window: this bright right at the wall, falling to nothing this far out.
pub const WINDOW_LIGHT: f32 = 0.45;
pub const WINDOW_LIGHT_M: f32 = 6.0;

/// How much louder footfalls are on the surface at `p` than on grass-and-paving: soft lawn muffles them, decking
/// and roofs drum, a fence rail creaks a little.
pub fn surface_noise(map: &crate::map::MapData, p: Vec2) -> f32 {
    use crate::map::SurfaceKind as S;
    match map.surface_at(p).kind {
        S::Ground => 0.7,
        S::Pavement | S::Road | S::Path | S::Kerb | S::Step | S::Rail => 1.0,
        S::Deck => 1.5,
        S::FenceTop => 0.8,
        S::Roof => 1.7,
        S::Object => 1.2,
    }
}

/// A motion-sensor light lights this far round the house it hangs on, and stays on this long once tripped.
pub const MOTION_LIGHT_M: f32 = 9.0;
pub const MOTION_LIGHT_S: f32 = 30.0;
