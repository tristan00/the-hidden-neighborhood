//! Senses: light levels, vision cones, hearing of noise events and smell. Pure functions of
//! positions and state, so the same human always reacts the same way.

use super::nav::{dist, sight_blocked};
use crate::clock::Clock;
use crate::map::{MapData, PropKind, Vec2};

/// Light in moonlit shadow at night.
pub const NIGHT_AMBIENT: f32 = 0.12;
/// Streetlamp pool radius (m).
pub const LAMP_RADIUS: f32 = 12.0;
pub const LAMP_STRENGTH: f32 = 0.9;
/// Glow from a lit window reaches this far (m).
pub const WINDOW_RADIUS: f32 = 6.0;
pub const WINDOW_STRENGTH: f32 = 0.35;
/// Visibility below this is "can't make anything out".
pub const VISION_FLOOR: f32 = 0.08;

/// A point light that is not part of the static map (window glow, motion lights).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LightSource {
    pub pos: Vec2,
    pub radius: f32,
    pub strength: f32,
}

/// Natural light `NIGHT_AMBIENT..=1` for the time of day: full by day, ramps at dusk and dawn.
pub fn ambient(clock: &Clock) -> f32 {
    let h = clock.hour_f32();
    let f = if (7.0..19.0).contains(&h) {
        1.0
    } else if (5.0..7.0).contains(&h) {
        (h - 5.0) / 2.0
    } else if (19.0..21.0).contains(&h) {
        (21.0 - h) / 2.0
    } else {
        0.0
    };
    NIGHT_AMBIENT + (1.0 - NIGHT_AMBIENT) * f
}

fn pool(d: f32, radius: f32, strength: f32) -> f32 {
    if d >= radius {
        0.0
    } else {
        let t = d / radius;
        strength * (1.0 - t * t)
    }
}

/// Light `0..=1` at `p`: ambient plus streetlamp pools (fading in at dusk) plus extra sources.
pub fn light_at(map: &MapData, clock: &Clock, extra: &[LightSource], p: Vec2) -> f32 {
    let amb = ambient(clock);
    let mut l = amb;
    let darkness = 1.0 - (amb - NIGHT_AMBIENT) / (1.0 - NIGHT_AMBIENT);
    if darkness > 0.0 {
        for prop in map.props.iter().filter(|q| q.kind == PropKind::Streetlamp) {
            l += pool(dist(p, prop.pos), LAMP_RADIUS, LAMP_STRENGTH) * darkness;
        }
    }
    for s in extra {
        l += pool(dist(p, s.pos), s.radius, s.strength);
    }
    l.clamp(0.0, 1.0)
}

/// How an observer sees, hears and smells.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Senses {
    pub vision_range: f32,
    /// Full cone angle in radians.
    pub fov: f32,
    /// Multiplier on perceived light, saturating at 1 (night vision).
    pub night_gain: f32,
    /// Multiplier on noise radius.
    pub hearing: f32,
    /// Smell range in metres (0 = none).
    pub smell_range: f32,
}

impl Senses {
    pub const HUMAN: Senses =
        Senses { vision_range: 20.0, fov: 2.0, night_gain: 1.0, hearing: 1.0, smell_range: 0.0 };
    pub const DOG: Senses =
        Senses { vision_range: 16.0, fov: 2.4, night_gain: 1.6, hearing: 1.7, smell_range: 14.0 };
    pub const CAT: Senses =
        Senses { vision_range: 14.0, fov: 2.6, night_gain: 2.6, hearing: 1.5, smell_range: 5.0 };
}

/// How conspicuous the player's movement is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Motion {
    Still,
    Sneak,
    Walk,
    Run,
}

impl Motion {
    pub fn visibility(self) -> f32 {
        match self {
            Motion::Still => 0.6,
            Motion::Sneak => 0.75,
            Motion::Walk => 1.0,
            Motion::Run => 1.25,
        }
    }
    /// Footstep noise radius in metres.
    pub fn noise_radius(self) -> f32 {
        match self {
            Motion::Still | Motion::Sneak => 0.0,
            Motion::Walk => 4.0,
            Motion::Run => 9.0,
        }
    }
}

/// Angle between a heading vector and the direction from `from` to `to` (0 if degenerate).
pub fn angle_off(heading: Vec2, from: Vec2, to: Vec2) -> f32 {
    let (dx, dy) = (to.x - from.x, to.y - from.y);
    let l = (dx * dx + dy * dy).sqrt();
    let hl = (heading.x * heading.x + heading.y * heading.y).sqrt();
    if l <= 1e-4 || hl <= 1e-4 {
        return 0.0;
    }
    ((dx * heading.x + dy * heading.y) / (l * hl)).clamp(-1.0, 1.0).acos()
}

/// Everything vision needs besides the observer: the world it looks through.
pub struct Scene<'a> {
    pub map: &'a MapData,
    pub clock: &'a Clock,
    pub lights: &'a [LightSource],
}

/// Vision stimulus `0..=1.25`: zero if out of range, outside the cone, behind a building or too dark.
pub fn vision_strength(scene: &Scene, senses: &Senses, eye: Vec2, heading: Vec2, target: Vec2, motion: Motion) -> f32 {
    let d = dist(eye, target);
    if d >= senses.vision_range {
        return 0.0;
    }
    if d > 0.5 && angle_off(heading, eye, target) > senses.fov * 0.5 {
        return 0.0;
    }
    if sight_blocked(scene.map, eye, target) {
        return 0.0;
    }
    let light = (light_at(scene.map, scene.clock, scene.lights, target) * senses.night_gain).min(1.0);
    let s = light * motion.visibility() * (1.0 - d / senses.vision_range);
    if s < VISION_FLOOR {
        0.0
    } else {
        s
    }
}

/// Smell stimulus `0..=0.8`: ignores light, cone and walls.
pub fn smell_strength(senses: &Senses, from: Vec2, target: Vec2) -> f32 {
    let d = dist(from, target);
    if senses.smell_range <= 0.0 || d >= senses.smell_range {
        0.0
    } else {
        0.8 * (1.0 - d / senses.smell_range)
    }
}

/// Hearing stimulus `0..1` of a noise of `radius` at `at`: zero beyond `radius * hearing * muffle`.
/// `muffle` scales hearing (0.4 indoors).
pub fn hearing_strength(senses: &Senses, muffle: f32, from: Vec2, at: Vec2, radius: f32) -> f32 {
    let reach = radius * senses.hearing * muffle;
    let d = dist(from, at);
    if reach <= 0.0 || d >= reach {
        0.0
    } else {
        1.0 - d / reach
    }
}
