
use crate::map::Vec2;

use super::grid::WalkGrid;
use super::plan::{Daylight, Senses};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Motion {
    Still,
    Sneak,
    Walk,
    Run,
    Climb,
    Air,
    Eating,
    Frozen,
}

impl Motion {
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
    pub fn moving(self) -> bool {
        !matches!(self, Motion::Still | Motion::Frozen)
    }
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

pub const SIGHT_RATE: f32 = 2.2;

pub fn light_at(dl: Daylight, now_s: u32, lamps: &[Vec2], p: Vec2) -> f32 {
    let t = (now_s % 86_400) as f32;
    let (rise, set) = (dl.sunrise_s as f32, dl.sunset_s as f32);
    let day = if t >= rise && t <= set { 1.0 } else { (1.0 - if t < rise { rise - t } else { t - set } / (40.0 * 60.0)).clamp(0.0, 1.0) };
    let lamp = if day < 0.5 { lamps.iter().map(|&l| (1.0 - l.dist(p) / 9.0).max(0.0) * 0.55).fold(0.0, f32::max) } else { 0.0 };
    (0.12 + 0.88 * day + lamp).min(1.0)
}

pub fn angle_off_deg(heading: Vec2, from: Vec2, to: Vec2) -> f32 {
    let d = to - from;
    let (l, hl) = (d.len(), heading.len());
    if l < 1e-4 || hl < 1e-4 { 0.0 } else { (d.dot(heading) / (l * hl)).clamp(-1.0, 1.0).acos().to_degrees() }
}

pub fn zone_factor(senses: &Senses, off_deg: f32, motion: Motion) -> f32 {
    if off_deg <= senses.focus_deg { 1.0 } else if off_deg <= senses.near_deg { 0.55 } else if off_deg <= senses.side_deg && motion.moving() { 0.22 } else { 0.0 }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sighting {
    pub strength: f32,
    pub off_deg: f32,
    pub distance_m: f32,
    pub hidden: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Seen {
    pub pos: Vec2,
    pub mid_z: f32,
    pub top_z: f32,
    pub length_m: f32,
    pub motion: Motion,
}

pub fn sighting(grid: &WalkGrid, senses: &Senses, eye: Vec2, eye_z: f32, look: Vec2, who: &Seen, light: f32) -> Sighting {
    let d = who.pos.dist(eye);
    let off = angle_off_deg(look, eye, who.pos);
    let zone = zone_factor(senses, off, who.motion);
    let size = (who.length_m / 0.5).clamp(0.3, 1.6);
    let near = (1.0 - d / (senses.vision_m * light.sqrt() * size.sqrt()).max(0.1)).max(0.0);
    let mut s = Sighting { strength: 0.0, off_deg: off, distance_m: d, hidden: false };
    if zone <= 0.0 || near <= 0.0 { return s; }
    if !grid.sight_clear(eye, eye_z, who.pos, who.top_z, 0.4) && !grid.sight_clear(eye, eye_z, who.pos, who.mid_z, 0.4) {
        s.hidden = true;
        return s;
    }
    s.strength = zone * near * size * who.motion.visibility() * light;
    s
}

fn falloff(a: Vec2, b: Vec2, r: f32) -> f32 {
    if r <= 0.0 { 0.0 } else { (1.0 - a.dist(b) / r).max(0.0) }
}

pub fn hearing(senses: &Senses, indoors: bool, ear: Vec2, at: Vec2, radius_m: f32) -> f32 {
    falloff(ear, at, radius_m * senses.hearing * if indoors { 0.5 } else { 1.0 })
}

pub const SMELL_RATE: f32 = 0.9;

pub fn smelling(range_m: f32, indoors: bool, nose: Vec2, at: Vec2) -> f32 {
    falloff(nose, at, range_m * if indoors { 0.25 } else { 1.0 })
}

pub const WINDOW_LIGHT: f32 = 0.45;
pub const WINDOW_LIGHT_M: f32 = 6.0;

pub fn surface_noise(map: &crate::map::MapData, p: Vec2) -> f32 {
    use crate::map::{Cover as C, StreetSurface as St, SurfaceKind as S};
    let paving = |s: Option<St>, base: f32| match s {
        Some(St::Gravel) => 1.45,
        Some(St::Wood | St::Woodchips) => 1.35,
        Some(St::Grass | St::Dirt | St::Sand | St::ArtificialTurf) => 0.7,
        _ => base,
    };
    match map.surface_at(p).kind {
        S::Ground => if map.footing(p).cover == C::Wetland { 1.15 } else { 0.7 },
        S::Pavement | S::Road | S::Path => {
            let g = map.footing(p);
            let s = match g.cover {
                C::Drive | C::Patio => map.yard_objects.get(g.of as usize).and_then(|y| y.surface),
                C::Path => map.paths.get(g.of as usize).and_then(|w| w.surface),
                C::Sidewalk => map.roads.get(g.of as usize).and_then(|w| w.sidewalk_surface),
                C::Street => map.roads.get(g.of as usize).and_then(|w| w.surface),
                C::Alley => map.alleys.get(g.of as usize).and_then(|w| w.surface),
                _ => None,
            };
            paving(s, 1.0)
        }
        S::Step | S::Rail => 1.0,
        S::Deck => 1.5,
        S::FenceTop => 0.8,
        S::Roof => 1.7,
        S::Object => 1.2,
    }
}

pub const MOTION_LIGHT_M: f32 = 9.0;
pub const MOTION_LIGHT_S: f32 = 30.0;
