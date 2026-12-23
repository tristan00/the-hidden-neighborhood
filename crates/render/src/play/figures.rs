use super::attention::AnimalMotion;
use super::held::{HandProp, Held};
use super::Play;
use crate::assets::{LoadedModel, LoadedSkinnedModel, ModelLibrary};
use crate::camera::controls::View;
use crate::camera::to_bevy;
use crate::defs::Defs;
use crate::light::{self, Conditions};
use crate::material::{Table, World};
use crate::stream;
use crate::stream::vehicle::{Axle, Chassis};
use bevy::camera::visibility::VisibilityRange;
use bevy::mesh::skinning::{SkinnedMesh, SkinnedMeshInverseBindposes};
use bevy::prelude::*;
use std::collections::{BTreeMap, HashMap};

const LARGE_OUTDOOR_SPAWN_M: f64 = 165.0;
const LARGE_OUTDOOR_KEEP_M: f64 = 180.0;
const SMALL_OUTDOOR_SPAWN_M: f64 = 100.0;
const SMALL_OUTDOOR_KEEP_M: f64 = 115.0;
const BODY_INDOOR_SPAWN_M: f64 = 55.0;
const BODY_INDOOR_KEEP_M: f64 = 70.0;
const MID_ANIM_DIST_M: f64 = 45.0;
const MID_ANIM_PERIOD_S: f32 = 1.0 / 20.0;
const FAR_ANIM_DIST_M: f64 = 80.0;
const FAR_ANIM_PERIOD_S: f32 = 1.0 / 12.0;
const SLEEP_ANIM_PERIOD_S: f32 = 0.16;
const PLACE_CACHE_S: f64 = 1.0 / 6.0;
const THING_SPAWN_M: f64 = 140.0;
const THING_KEEP_M: f64 = 175.0;

const TOP_PALETTE: [[u8; 3]; 14] = [
    [48, 58, 78],
    [62, 64, 68],
    [104, 48, 50],
    [82, 86, 62],
    [84, 104, 124],
    [186, 176, 158],
    [134, 82, 58],
    [52, 72, 60],
    [98, 104, 112],
    [150, 122, 72],
    [86, 62, 76],
    [150, 152, 154],
    [148, 126, 100],
    [62, 94, 98],
];

const BOTTOM_PALETTE: [[u8; 3]; 6] = [
    [58, 66, 84],
    [62, 64, 68],
    [116, 104, 84],
    [76, 70, 62],
    [48, 54, 64],
    [70, 76, 68],
];

const SKIN_PALETTE: [[u8; 3]; 6] = [
    [228, 184, 156],
    [216, 168, 136],
    [196, 146, 112],
    [164, 116, 84],
    [142, 100, 74],
    [116, 80, 60],
];

const HAIR_PALETTE: [[u8; 3]; 5] = [
    [38, 29, 24],
    [28, 24, 23],
    [62, 43, 31],
    [104, 74, 48],
    [158, 126, 84],
];

const DEEP_SKIN: usize = 3;
const DARK_HAIR: usize = 2;

const SHOE_PALETTE: [[u8; 3]; 4] = [
    [185, 185, 190],
    [75, 66, 56],
    [142, 158, 182],
    [152, 152, 156],
];

const PET_COAT_PALETTE: [[u8; 3]; 8] = [
    [255, 255, 255],
    [246, 232, 212],
    [238, 198, 152],
    [214, 210, 206],
    [186, 172, 158],
    [255, 244, 224],
    [154, 148, 144],
    [118, 114, 112],
];

const WILD_COAT_PALETTE: [[u8; 3]; 6] = [
    [255, 255, 255],
    [246, 236, 224],
    [232, 238, 244],
    [252, 242, 222],
    [226, 222, 216],
    [242, 228, 214],
];

fn clip_crossfade_s(from: &str, to: &str) -> f32 {
    if matches!(to, "attack" | "hit") || matches!(from, "attack" | "hit") {
        0.07
    } else if matches!(to, "sleep" | "curl" | "play_dead") || matches!(from, "sleep" | "curl" | "play_dead") {
        0.22
    } else {
        0.12
    }
}

const CAR_VARIANTS: [&str; 4] = [
    "vehicles/saloon",
    "vehicles/hatchback",
    "vehicles/suv",
    "vehicles/pickup",
];

pub(crate) fn hash64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

fn lerp_pose(prev: ([f64; 3], f64), curr: ([f64; 3], f64), alpha: f64) -> ([f64; 3], f64) {
    let d2 = (curr.0[0] - prev.0[0]).powi(2) + (curr.0[1] - prev.0[1]).powi(2) + (curr.0[2] - prev.0[2]).powi(2);
    if d2 > 16.0 || alpha >= 1.0 {
        return curr;
    }
    let a = alpha.clamp(0.0, 1.0);
    let at = [
        prev.0[0] + (curr.0[0] - prev.0[0]) * a,
        prev.0[1] + (curr.0[1] - prev.0[1]) * a,
        prev.0[2] + (curr.0[2] - prev.0[2]) * a,
    ];
    let turn = (curr.1 - prev.1 + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU) - std::f64::consts::PI;
    (at, prev.1 + turn * a)
}

pub(crate) fn ground_slope_angles(z_front: f64, z_back: f64, z_right: f64, z_left: f64, half_len: f64, half_w: f64) -> (f32, f32) {
    let pitch = ((z_front - z_back) / (2.0 * half_len.max(0.05))).atan().clamp(-0.69, 0.69) as f32;
    let roll = ((z_right - z_left) * (pitch as f64).cos() / (2.0 * half_w.max(0.04))).atan().clamp(-0.58, 0.58) as f32;
    (pitch, roll)
}

pub(crate) fn climb_transform(at: [f64; 3], normal: [f64; 2], up: bool, radius: f64, person: bool) -> (Vec3, Quat) {
    let n_out = to_bevy([normal[0], normal[1], 0.0]).normalize_or(Vec3::X);
    if person {
        let face_yaw = (-normal[1]).atan2(-normal[0]) as f32;
        let rot = Quat::from_rotation_y(face_yaw) * Quat::from_rotation_z(6.0_f32.to_radians());
        let pos = to_bevy(at) + n_out * (radius * 0.15) as f32;
        return (pos, rot);
    }
    let angle = 85.0_f32.to_radians();
    let (sin_a, cos_a) = (angle.sin(), angle.cos());
    let dorsal = (n_out * sin_a + Vec3::Y * cos_a).normalize();
    let fwd = if up {
        (Vec3::Y * sin_a - n_out * cos_a).normalize()
    } else {
        (-Vec3::Y * sin_a + n_out * cos_a).normalize()
    };
    let right = fwd.cross(dorsal).normalize_or(Vec3::Z);
    let rot = Quat::from_mat3(&Mat3::from_cols(fwd, dorsal, right));
    let pos = to_bevy(at) + n_out * (radius * 0.04) as f32;
    (pos, rot)
}

fn blink_scale(seed: u64, time: f64) -> f32 {
    let random = |salt| (hash64(seed ^ salt) >> 40) as f64 / 16_777_216.0;
    let period = 2.7 + 2.2 * random(0x2845);
    let cycle = time / period + random(0xa625);
    let delay = random((cycle.floor() as u64).wrapping_mul(0xa993) ^ 0x52f3);
    let t = (cycle.rem_euclid(1.0) - 0.08 - 0.66 * delay) * period;
    let phase = if t < 0.07 { t / 0.07 } else { (0.19 - t) / 0.12 };
    let k = phase.clamp(0.0, 1.0) as f32;
    1.0 - 0.985 * k * k * (3.0 - 2.0 * k)
}

pub(crate) enum Attention {
    Person(HumanMotion),
    Animal(AnimalMotion),
}

impl Attention {
    fn new(model: &LoadedSkinnedModel, seed: u64, person: bool) -> Option<Self> {
        if person {
            HumanMotion::new(model, seed).map(Attention::Person)
        } else {
            AnimalMotion::new(model, seed).map(Attention::Animal)
        }
    }

    fn amount(&self, clip: &str) -> f32 {
        match self {
            Attention::Person(_) => HumanMotion::amount(clip),
            Attention::Animal(_) => AnimalMotion::amount(clip),
        }
    }
}

pub(crate) struct HumanMotion {
    seed: u64,
    head: usize,
    head_up: Vec3,
    eyelids: usize,
    irises: Option<[usize; 2]>,
    chest: usize,
    chest_up: Vec3,
    chest_side: Vec3,
    shoulders: [(usize, Vec3); 2],
    arms: [(usize, Vec3); 2],
    lift: Vec3,
    phase: f64,
    period: f64,
}

impl HumanMotion {
    pub fn new(model: &LoadedSkinnedModel, seed: u64) -> Option<Self> {
        let index = |name| model.joints.iter().position(|j| j.name == name);
        let eyelids = index("eyelids")?;
        let irises = index("iris_l").zip(index("iris_r")).map(|(l, r)| [l, r]);
        let head = index("head")?;
        let chest = index("chest")?;
        let spine = model.joints[chest].parent?;
        let axis = |joint: usize, dir| model.joints[joint].inverse_bind.transform_vector3(dir).normalize();
        let chest_up = axis(chest, Vec3::Y);
        let chest_side = axis(chest, Vec3::X);
        let head_up = axis(head, Vec3::Y);
        let shoulders = [index("upperarm_l")?, index("upperarm_r")?].map(|i| (i, axis(i, Vec3::Z)));
        let arms = [index("upperarm_l")?, index("upperarm_r")?].map(|i| (i, axis(i, Vec3::X)));
        let lift = model.joints[spine].inverse_bind.transform_vector3(Vec3::new(0.0015, 0.0035, 0.0));
        let random = |salt| (hash64(seed ^ salt) >> 40) as f64 / 16_777_216.0;
        Some(Self { seed, head, head_up, eyelids, irises, chest, chest_up, chest_side, shoulders, arms, lift, phase: random(0x52a7), period: 3.4 + 1.9 * random(0x72aa) })
    }

    pub fn amount(clip: &str) -> f32 {
        match clip {
            "idle" => 1.0,
            "sit" => 0.55,
            "greet" | "chat" | "look" => 0.85,
            "warn" => 0.65,
            "walk" => 0.85,
            "crouch" => 0.55,
            "run" => 0.30,
            _ => 0.0,
        }
    }

    pub fn shoo(&self, pose: &mut [Transform], time: f64, k: f32) {
        if k <= 1e-3 {
            return;
        }
        let beat = ((time * SHOO_FLAP_HZ + self.phase) * std::f64::consts::TAU).sin() as f32;
        pose[self.chest].rotation *= Quat::from_axis_angle(self.chest_side, SHOO_LEAN_RAD * k);
        for (i, &(joint, axis)) in self.arms.iter().enumerate() {
            let side = if i == 0 { -1.0 } else { 1.0 };
            let lift = (SHOO_ARM_RAD + SHOO_FLAP_RAD * beat) * k;
            pose[joint].rotation *= Quat::from_axis_angle(axis, -side * lift);
            pose[joint].rotation *= Quat::from_axis_angle(self.shoulders[i].1, SHOO_SPREAD_RAD * k);
        }
    }

    pub fn look_at(&self, pose: &mut [Transform], turn: f32) {
        if turn.abs() < 1e-3 {
            return;
        }
        pose[self.chest].rotation *= Quat::from_axis_angle(self.chest_up, turn * 0.35);
        pose[self.head].rotation *= Quat::from_axis_angle(self.head_up, turn * 0.65);
    }

    pub fn apply(&self, pose: &mut [Transform], time: f64, strength: f32) {
        if strength <= 0.0 {
            return;
        }
        let breath = (time / self.period + self.phase) * std::f64::consts::TAU;
        let expansion = (breath.sin() - 0.12 * (2.0 * breath).cos()) as f32;
        pose[self.chest].translation += self.lift * (expansion * strength);
        let period = self.period + 0.9;
        let cycle = time / period + self.phase;
        let key = hash64(self.seed ^ (cycle.floor() as u64).wrapping_mul(0x412a3));
        let signed = |shift: u32| ((key >> shift) & 255) as f32 / 127.5 - 1.0;
        let t = cycle.rem_euclid(1.0) as f32 * period as f32;
        let smooth = |x: f32| {
            let x = x.clamp(0.0, 1.0);
            x * x * (3.0 - 2.0 * x)
        };
        let glance = smooth((t - 0.32) / 0.35) * smooth((1.78 + 0.55 * signed(16) - t) / 0.52);
        let turn = 0.32 * signed(0) * glance;
        if let Some(irises) = self.irises {
            let lead = smooth((t - 0.18) / 0.074) * smooth((1.37 + 0.55 * signed(16) - t) / 0.095);
            let refocus = smooth((t - 2.13) / 0.065) * smooth((2.58 - t) / 0.10);
            let gaze = (-0.0025 * signed(0) * (lead - 0.61 * glance) + 0.00074 * signed(32) * refocus) * strength;
            for (index, side) in irises.into_iter().zip([-1.0, 1.0]) {
                pose[index].translation += Vec3::new(-0.52 * side * gaze, 0.0, gaze);
            }
        }
        let follow = smooth((t - 0.44) / 0.48) * smooth((1.95 + 0.55 * signed(16) - t) / 0.61);
        let shift = (0.055 * signed(0) * follow + 0.012 * expansion) * strength;
        pose[self.chest].rotation *= Quat::from_axis_angle(self.chest_up, shift);
        for (i, &(joint, axis)) in self.shoulders.iter().enumerate() {
            let side = if i == 0 { -1.0 } else { 1.0 };
            let bias = ((hash64(self.seed ^ (i as u64 + 424)) >> 40) as f32 / 16_777_216.0 - 0.5) * 0.12;
            let settle = (breath * 0.79 + side * 0.9).sin() as f32;
            let swing = (bias + 0.021 * settle) * strength - side as f32 * shift * 0.55;
            pose[joint].rotation *= Quat::from_axis_angle(axis, swing);
        }
        let dip = (0.065 * signed(8) - 0.035) * glance - 0.008 * expansion;
        let tilt = 0.038 * signed(24) * glance + 0.009 * (breath * 0.52).sin() as f32;
        pose[self.head].rotation *= Quat::from_euler(EulerRot::YZX, turn * strength, dip * strength, tilt * strength);
        let lid = &mut pose[self.eyelids].scale.y;
        let weight = (strength * 5.0).min(1.0);
        let aperture = if strength >= 0.4 { 1.0 } else { *lid };
        *lid += (aperture * blink_scale(self.seed, time) - *lid) * weight;
    }
}

const LOOK_BLEND_S: f32 = 0.25;
const ANIMAL_LOOK_BLEND_S: f32 = 0.35;
const STALK_BLEND_S: f32 = 0.3;
const AIR_BLEND_S: f32 = 0.25;
const TAIL_LAY_ACTION: f32 = 0.85;
const YAW_RATE_MAX: f64 = 9.0;
const SHOO_FLAP_HZ: f64 = 2.3;
const SHOO_ARM_RAD: f32 = 1.05;
const SHOO_FLAP_RAD: f32 = 0.42;
const SHOO_SPREAD_RAD: f32 = 0.35;
const SHOO_LEAN_RAD: f32 = 0.16;
const LOOK_MAX_RAD: f32 = 70.0 * std::f32::consts::PI / 180.0;

fn look_turn(sim: &sim::Sim, a: &sim::world::Agent, body_yaw: f64) -> f32 {
    let Some(r) = a.mind.react.as_ref().filter(|r| matches!(r.does.as_str(), "look" | "recoil" | "wary" | "shoo" | "chat" | "greet")) else {
        return 0.0;
    };
    let Some(o) = sim.agents.get(r.at as usize).filter(|o| o.present && !o.sheltered) else {
        return 0.0;
    };
    let to = [o.body.p[0] - a.body.p[0], o.body.p[1] - a.body.p[1]];
    if to[0].hypot(to[1]) < 1e-3 {
        return 0.0;
    }
    let rel = (to[1].atan2(to[0]) - body_yaw + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU) - std::f64::consts::PI;
    (rel as f32).clamp(-LOOK_MAX_RAD, LOOK_MAX_RAD)
}

fn jump_progress(mode: sim::body::Mode, velocity: f64, takeoff: f64) -> f32 {
    match mode {
        sim::body::Mode::Vault { t, .. } => t.clamp(0.0, 1.0) as f32,
        _ => (0.5 - 0.5 * velocity / takeoff.max(0.1)).clamp(0.0, 1.0) as f32,
    }
}

fn travel_distance(prev: [f64; 3], at: [f64; 3], yaw: f64, dt: f32) -> f32 {
    let (dx, dy) = (at[0] - prev[0], at[1] - prev[1]);
    let distance = dx.hypot(dy);
    if dt <= 0.0 || distance > 4.0 {
        return 0.0;
    }
    let sign = if dx * yaw.cos() + dy * yaw.sin() < -0.5 * distance { -1.0 } else { 1.0 };
    (distance * sign) as f32
}

fn is_locomotion_clip(name: &str) -> bool {
    matches!(name, "walk" | "run" | "crouch")
}

pub(crate) fn resolve_figure_kind(kind: &str) -> String {
    if kind == sim::mind::traits::PERSON {
        sim::mind::traits::PERSON.to_string()
    } else {
        sim::mind::traits::kind_for(kind).unwrap_or_else(|| kind.to_string())
    }
}

pub(crate) fn figure_model_key(kind: &str) -> String {
    format!("figures/{}", resolve_figure_kind(kind))
}

pub(crate) fn figure_scale(kind: &str, height_m: f64, length_m: f64, model: &LoadedSkinnedModel) -> f32 {
    let resolved = resolve_figure_kind(kind);
    if resolved == sim::mind::traits::PERSON {
        if height_m > 0.1 {
            (height_m as f32 / model.height()).clamp(0.45, 1.35)
        } else {
            1.0
        }
    } else if length_m > 0.01 {
        sim::mind::traits::table()
            .kind
            .get(&resolved)
            .filter(|k| k.length_m > 0.01)
            .map_or(1.0, |k| (length_m / k.length_m) as f32)
            .clamp(0.55, 1.45)
    } else {
        1.0
    }
}

pub(crate) fn social_clip(clip: &'static str, pose: &str, person: bool) -> &'static str {
    match (person, clip, pose) {
        (_, "idle", "greet") => "greet",
        (true, "idle", "chat") => "chat",
        (true, "idle", "look") => "look",
        (true, "idle", "phone") => "phone",
        (true, "idle", "water") => "water",
        (true, "idle", "rake") => "rake",
        (true, "warn", "shoo") => "idle",
        _ => clip,
    }
}

pub(crate) fn choose_clip_and_rate(
    mode: &str,
    gait: &str,
    speed: f64,
    pose: &str,
    walk_speed: f64,
    run_speed: f64,
) -> (&'static str, f32) {
    choose_clip_and_rate_ex(mode, gait, speed, pose, false, walk_speed, run_speed, walk_speed, run_speed)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn choose_clip_and_rate_ex(
    mode: &str,
    gait: &str,
    speed: f64,
    pose: &str,
    crouched: bool,
    sim_walk: f64,
    sim_run: f64,
    cal_walk: f64,
    cal_run: f64,
) -> (&'static str, f32) {
    match mode {
        "fly" => return ("fly", (speed / 4.0).clamp(0.85, 1.8) as f32),
        "swim" => return ("swim", (speed / 0.8).clamp(0.65, 1.8) as f32),
        "climb_down" => {
            let rate = if speed < 0.05 { 0.0 } else { (speed / 0.85).clamp(0.45, 2.0) as f32 };
            return ("climb_down", rate);
        }
        "climb" => {
            let rate = if speed < 0.05 { 0.0 } else { (speed / 0.85).clamp(0.45, 2.0) as f32 };
            return ("climb", rate);
        }
        "air" | "vault" => return ("jump", 1.0),
        "recover" => return ("sleep", 0.6),
        _ => {}
    }
    let crouch_rate = if speed > 0.05 {
        (speed / (cal_walk * 0.65).max(0.15)).clamp(0.45, 2.2) as f32
    } else {
        0.0
    };
    match pose {
        "sleep" | "rest" | "lie" => return ("sleep", 0.8),
        "curl" | "curled" => return ("curl", 0.8),
        "play_dead" => return ("play_dead", 0.6),
        "eat" | "forage" | "drink" | "sniff" | "dig" | "groom" => return ("eat", 1.0),
        "hit" => return ("hit", 1.25),
        "attack" | "bite" | "claw" | "strike" => return ("attack", 1.35),
        "warn" => return ("warn", 1.0),
        "hiss" | "shoo" => if speed <= 0.35 { return ("warn", 1.0) },
        "recoil" => if speed <= 0.4 { return ("warn", 1.15) },
        "spray" => return ("spray", 1.0),
        "sit" => return ("sit", 1.0),
        "perch" => return ("perch", 1.0),
        "crouch" => return ("crouch", crouch_rate),
        "look" | "air" => {
            if !crouched && speed <= 0.4 {
                return ("idle", 1.0);
            }
        }
        "greet" | "chat" | "stand" | "rake" | "water" | "phone" => {
            if !crouched && speed <= 0.08 && !matches!(gait, "walk" | "run" | "sneak") {
                return ("idle", 1.0);
            }
        }
        "flee" => {
            if !crouched && speed <= 0.08 && !matches!(gait, "walk" | "run" | "sneak") {
                return ("idle", 1.15);
            }
        }
        _ => {}
    }
    if crouched || gait == "sneak" {
        return ("crouch", crouch_rate);
    }
    let run_thresh = ((sim_walk + sim_run) * 0.45).max(sim_walk * 1.25).max(0.4);
    if gait == "run" || (gait != "walk" && speed > 0.08 && speed >= run_thresh) {
        ("run", (speed / cal_run.max(0.1)).clamp(0.55, 3.2) as f32)
    } else if gait == "walk" || speed > 0.08 {
        ("walk", (speed / cal_walk.max(0.08)).clamp(0.45, 3.2) as f32)
    } else {
        ("idle", 1.0)
    }
}

fn pedestrian_mesh(part: &crate::assets::SkinnedPart, seed: u64, age: f64) -> Handle<Mesh> {
    if part.alternatives.is_empty() {
        return part.mesh.clone();
    }
    let choice = match part.mat_name.as_str() {
        "clothing_bottom" => ["", "straight", "tapered"][(hash64(seed ^ 0x2f) % 3) as usize],
        "shoes" => ["", "boot", "trainer"][(hash64(seed ^ 0x38) % 3) as usize],
        "skin" | "eye" if age >= 62.0 && hash64(seed ^ 0x31) % 2 == 0 => "mature",
        "skin" | "eye" => ["", "oval", "square", "round", "long"][(hash64(seed ^ 0x21) % 5) as usize],
        "hair" if age > 45.0 && hash64(seed ^ 0x15) % 3 == 0 => "receding",
        "hair" => ["", "crop", "wave", "bun", "bob"][(hash64(seed ^ 0x18) % 5) as usize],
        "clothing_top" => ["", "bomber", "crew", "stripe", "coat"][(hash64(seed ^ 0x23) % 5) as usize],
        _ => "",
    };
    if matches!(part.mat_name.as_str(), "clothing_top" | "clothing_bottom") {
        let fit = ["", "lean", "broad", "full", "curved"][(hash64(seed ^ 0x730b) % 5) as usize];
        let style = if choice.is_empty() { "base" } else { choice };
        if let Some((_, mesh)) = part.alternatives.iter().find(|(name, _)| name.split_once('/') == Some((style, fit))) {
            return mesh.clone();
        }
    }
    part.alternatives.iter().find(|(name, _)| name == choice).map_or_else(|| part.mesh.clone(), |(_, mesh)| mesh.clone())
}

fn figure_part_tint(kind: &str, mat_name: &str, seed: u64, age_years: f64) -> Option<[u8; 3]> {
    if kind == sim::mind::traits::PERSON {
        match mat_name {
            "clothing_top" => Some(TOP_PALETTE[(hash64(seed ^ 0x11) as usize) % TOP_PALETTE.len()]),
            "clothing_bottom" => Some(BOTTOM_PALETTE[(hash64(seed ^ 0x22) as usize) % BOTTOM_PALETTE.len()]),
            "shoes" if hash64(seed ^ 0x38) % 3 == 1 => {
                let leather = [[80, 53, 35], [58, 47, 41], [108, 68, 37], [42, 40, 38]];
                Some(leather[(hash64(seed ^ 0x66) % 4) as usize])
            }
            "shoes" => Some(SHOE_PALETTE[(hash64(seed ^ 0x66) as usize) % SHOE_PALETTE.len()]),
            "skin" => Some(SKIN_PALETTE[(hash64(seed ^ 0x33) as usize) % SKIN_PALETTE.len()]),
            "hair" => {
                let dark_skin = (hash64(seed ^ 0x33) as usize) % SKIN_PALETTE.len() >= DEEP_SKIN;
                let shades = if dark_skin { DARK_HAIR } else { HAIR_PALETTE.len() };
                let base = HAIR_PALETTE[(hash64(seed ^ 0x44) as usize) % shades];
                let onset = 38.0 + (hash64(seed ^ 0x65) % 22) as f64;
                let silver = ((age_years - onset) / 30.0).clamp(0.0, 1.0);
                Some(std::array::from_fn(|i| (base[i] as f64 * (1.0 - silver) + [208.0, 202.0, 192.0][i] * silver).round() as u8))
            }
            _ => None,
        }
    } else if (kind == "dog" || kind == "cat") && mat_name.ends_with("_fur") {
        Some(PET_COAT_PALETTE[(hash64(seed ^ 0x55) as usize) % PET_COAT_PALETTE.len()])
    } else if mat_name.ends_with("_fur") || mat_name.ends_with("_plumage") {
        Some(WILD_COAT_PALETTE[(hash64(seed ^ 0x77) as usize) % WILD_COAT_PALETTE.len()])
    } else {
        None
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn spawn_skinned_figure(
    commands: &mut Commands,
    lib: &mut ModelLibrary,
    materials: &mut Assets<World>,
    model_key: &str,
    kind: &str,
    seed: u64,
    age_years: f64,
    model: &LoadedSkinnedModel,
    root_xform: Transform,
    initial_pose: &[Transform],
    range: Option<VisibilityRange>,
) -> (Entity, Vec<Entity>, Vec<(Entity, usize)>) {
    let mut detail = Vec::new();
    let root = commands.spawn((root_xform, Visibility::default(), DespawnOnExit(crate::AppState::Playing))).id();
    let mut joint_ents = Vec::with_capacity(model.joints.len());
    for (ji, j) in model.joints.iter().enumerate() {
        let tr = initial_pose.get(ji).copied().unwrap_or(j.rest);
        joint_ents.push(commands.spawn((tr, Visibility::default())).id());
    }
    for (ji, j) in model.joints.iter().enumerate() {
        let parent = j.parent.and_then(|pi| joint_ents.get(pi).copied()).unwrap_or(root);
        commands.entity(joint_ents[ji]).insert(ChildOf(parent));
    }
    let resolved = resolve_figure_kind(kind);
    for (pi, part) in model.parts.iter().enumerate() {
        let mat = if let Some(rgb) = figure_part_tint(&resolved, &part.mat_name, seed, age_years) {
            lib.tinted_material(model_key, pi, rgb, &part.mat, materials)
        } else {
            part.mat.clone()
        };
        let skin = SkinnedMesh {
            inverse_bindposes: model.inverse_bindposes.clone(),
            joints: joint_ents.clone(),
        };
        let mut ec = commands.spawn((
            ChildOf(root),
            Mesh3d(pedestrian_mesh(part, seed, age_years)),
            MeshMaterial3d(mat),
            skin,
            Transform::IDENTITY,
        ));
        if let Some(r) = &range {
            if part.mat_name.contains("_card_") {
                let distance = if r.end_margin.end < 100.0 { 9.0 } else { 16.0 };
                ec.insert((VisibilityRange { end_margin: distance..distance + 5.0, ..r.clone() }, bevy::mesh::MeshTag::new(1)));
            } else {
                ec.insert(r.clone());
            }
        }
        if part.distant.is_some() {
            detail.push((ec.id(), pi));
        }
    }
    (root, joint_ents, detail)
}

fn joint_rest_positions(model: &LoadedSkinnedModel) -> (Vec<Vec3>, Vec<bool>) {
    let (xforms, has_child) = joint_rest_xforms(model);
    (xforms.into_iter().map(|t| t.translation).collect(), has_child)
}

fn joint_rest_xforms(model: &LoadedSkinnedModel) -> (Vec<Transform>, Vec<bool>) {
    let n = model.joints.len();
    let mut xforms = vec![Transform::IDENTITY; n];
    let mut has_child = vec![false; n];
    for (i, j) in model.joints.iter().enumerate() {
        if let Some(p) = j.parent {
            if p < n {
                has_child[p] = true;
                xforms[i] = xforms[p].mul_transform(j.rest);
                continue;
            }
        }
        xforms[i] = j.rest;
    }
    (xforms, has_child)
}

pub(crate) fn mouth_hold(model: &LoadedSkinnedModel, figure_scale: f32, item: &LoadedModel, item_m: f32) -> Option<(usize, Transform)> {
    let (idx, _) = find_mouth_joint(model)?;
    let (xforms, _) = joint_rest_xforms(model);
    let g = xforms[idx];
    let size = (item.bounds_max - item.bounds_min).max_element().max(1e-4);
    let fig = item_m / size / figure_scale.max(1e-3);
    let half = (item.bounds_max - item.bounds_min) * 0.5 * fig;
    let centre = (item.bounds_max + item.bounds_min) * 0.5 * fig;
    let target = g.translation + Vec3::new(half.x * HOLD_AHEAD, -half.y * HOLD_DROP, 0.0);
    let joint_scale = g.scale.max_element().max(1e-4);
    let turn = g.rotation.inverse();
    let local = g.compute_affine().inverse().transform_point3(target - centre);
    Some((idx, Transform::from_translation(local).with_rotation(turn).with_scale(Vec3::splat(fig / joint_scale))))
}

const HOLD_AHEAD: f32 = 0.9;
const HOLD_DROP: f32 = 0.45;
const APPLE_HELD_M: f32 = 0.075;
const BUNDLE_HELD_M: f32 = 0.5;
const BUNDLE_REF_LEN_M: f32 = 0.75;

pub(crate) fn find_mouth_joint(model: &LoadedSkinnedModel) -> Option<(usize, f32)> {
    let n = model.joints.len();
    if n == 0 {
        return None;
    }
    let (pos, has_child) = joint_rest_positions(model);
    let mut best: Option<(usize, f32, f32)> = None;
    for (i, j) in model.joints.iter().enumerate() {
        if has_child[i] {
            continue;
        }
        let Some(p) = j.parent.filter(|&p| p < n) else {
            continue;
        };
        if pos[i].z.abs() < 0.012 && pos[p].z.abs() < 0.012 && pos[i].x > pos[p].x * 0.5 && pos[i].x > 0.0 {
            let snout_len = (pos[i] - pos[p]).length().clamp(0.03, 0.24);
            let score = pos[i].x + pos[p].y * 0.5;
            if best.is_none_or(|(_, _, bs)| score > bs) {
                best = Some((i, snout_len, score));
            }
        }
    }
    best.map(|(i, sl, _)| (i, sl))
}

pub(crate) fn authored_stride_unit_speed(model: &LoadedSkinnedModel, clip_name: &str) -> Option<f64> {
    let clip_idx = model.clip(clip_name)?;
    let dur = model.clips.get(clip_idx).map_or(0.0, |c| c.duration);
    if dur <= 1e-3 || model.joints.is_empty() {
        return None;
    }
    let feet: Vec<usize> = model.joints.iter().enumerate()
        .filter(|(_, j)| j.name.contains("foot_") || j.name.contains("paw_"))
        .map(|(i, _)| i).collect();
    if feet.is_empty() {
        return None;
    }
    const N: usize = 64;
    let dt = dur / N as f32;
    let mut xs = vec![[0.0f32; N]; feet.len()];
    let mut ys = vec![[0.0f32; N]; feet.len()];
    let mut local_pose = Vec::new();
    let mut xforms = vec![Transform::IDENTITY; model.joints.len()];
    for step in 0..N {
        let t = (step as f32 / N as f32) * dur;
        model.sample_pose(clip_idx, t, &mut local_pose);
        for (i, j) in model.joints.iter().enumerate() {
            let tr = local_pose.get(i).copied().unwrap_or(j.rest);
            xforms[i] = j.parent.filter(|&p| p < i).map_or(tr, |p| xforms[p].mul_transform(tr));
        }
        for (fi, &ji) in feet.iter().enumerate() {
            xs[fi][step] = xforms[ji].translation.x;
            ys[fi][step] = xforms[ji].translation.y;
        }
    }
    let mut speeds = Vec::new();
    for (x, y) in xs.iter().zip(&ys) {
        let ymin = y.iter().copied().fold(f32::INFINITY, f32::min);
        let ymax = y.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        let threshold = ymin + 0.20 * (ymax - ymin).max(1e-4);
        for k in 0..N {
            let next = (k + 1) % N;
            let speed = (x[k] - x[next]) / dt;
            if y[k] <= threshold && y[next] <= threshold && speed > 0.01 && speed.is_finite() {
                speeds.push(speed);
            }
        }
    }
    speeds.sort_unstable_by(f32::total_cmp);
    speeds.get(speeds.len() / 2).copied().map(f64::from)
}

pub(crate) fn animal_action(model: &LoadedSkinnedModel, clip: &'static str, pose: &str) -> &'static str {
    if clip != "eat" {
        return clip;
    }
    let action = match pose {
        "forage" | "sniff" => "sniff",
        "drink" => "drink",
        "dig" => "dig",
        "groom" => "groom",
        _ => return clip,
    };
    if model.clip_index.contains_key(action) { action } else { clip }
}

fn held_stalk(clip: &'static str, rate: f32, animal: bool) -> (&'static str, f32) {
    if animal && clip == "crouch" && rate == 0.0 {
        ("idle", 1.0)
    } else {
        (clip, rate)
    }
}

fn resolve_clip(model: &LoadedSkinnedModel, clip_name: &str) -> usize {
    model
        .clip(clip_name)
        .or_else(|| (clip_name == "crouch").then(|| model.clip("walk")).flatten())
        .or_else(|| model.clip("idle"))
        .unwrap_or(0)
}

struct CargoAssets {
    food: LoadedModel,
    materials: Vec<(String, LoadedModel)>,
}

const FOOD_PROP: &str = "props/apple";

fn cargo_model(a: &sim::world::Agent) -> Option<&str> {
    if a.cargo == 0 {
        return None;
    }
    if a.cargo_kind == sim::world::CargoKind::Food {
        return Some(FOOD_PROP);
    }
    sim::act::material(&a.cargo_material).map(|m| m.model.as_str())
}

fn spawn_cargo_prop(
    commands: &mut Commands,
    parent: Entity,
    model: &LoadedModel,
    at: Transform,
    range: Option<VisibilityRange>,
) -> Entity {
    let mut root = commands.spawn((
        ChildOf(parent),
        at,
        Visibility::Hidden,
    ));
    if let Some(r) = range.clone() {
        root.insert(r);
    }
    let root_id = root.id();
    for part in &model.parts {
        let mut pc = commands.spawn((
            ChildOf(root_id),
            Mesh3d(part.mesh.clone()),
            MeshMaterial3d(part.mat.clone()),
            Transform::IDENTITY,
        ));
        if let Some(r) = range.clone() {
            pc.insert(r);
        }
    }
    root_id
}

struct TailTurn {
    joints: [usize; 7],
    lag: [f32; 7],
}

impl TailTurn {
    fn new(model: &LoadedSkinnedModel, kind: &str) -> Option<Self> {
        if !kind.ends_with("_squirrel") {
            return None;
        }
        let mut joints = [0; 7];
        for (i, name) in ["tail_a", "tail_b", "tail_c", "tail_d", "tail_e", "tail_f", "tail_g"].iter().enumerate() {
            joints[i] = model.joints.iter().position(|j| j.name == *name)?;
        }
        Some(Self { joints, lag: [0.0; 7] })
    }

    fn step(&mut self, turn: f32, dt: f32) {
        if dt <= 0.0 {
            return;
        }
        for (i, lag) in self.lag.iter_mut().enumerate() {
            let reach = (i + 1) as f32 / 7.0;
            let tau = 0.035 + reach * 0.17;
            let blend = 1.0 - (-dt / tau).exp();
            let target = (-turn / dt * tau * 0.85).clamp(-0.87, 0.87) * reach;
            *lag += blend * (target - *lag);
        }
    }

    fn apply(&self, pose: &mut [Transform]) {
        let mut parent = pose[0].rotation;
        let mut turned = parent;
        for (joint, angle) in self.joints.into_iter().zip(self.lag) {
            parent *= pose[joint].rotation;
            let target = Quat::from_euler(EulerRot::YXZ, angle, -0.34 * angle, 0.0) * parent;
            pose[joint].rotation = (turned.inverse() * target).normalize();
            turned = target;
        }
    }
}

struct Body {
    detail: Vec<(Entity, usize)>,
    distant: bool,
    model: LoadedSkinnedModel,
    root: Entity,
    joints: Vec<Entity>,
    held: Option<Held>,
    carry: Option<super::carry::Carry>,
    cargo_ents: Vec<(String, Entity)>,
    cargo_state: Option<Option<String>>,
    scale: f32,
    small: bool,
    last_position: [f64; 3],
    footing: super::footing::Footing,
    motion: Option<Attention>,
    attention: f32,
    look: f32,
    gaze: Vec2,
    stalk: f32,
    bristle: f32,
    lay: f32,
    air: f32,
    look_tick: Option<(u64, Option<([f64; 3], bool)>)>,
    flap: f32,
    yaw: f64,
    lean: f32,
    tail_turn: Option<TailTurn>,
    pitch: f32,
    roll: f32,
    clip: usize,
    clip_name: &'static str,
    clip_t: f32,
    rate: f32,
    prev_clip: usize,
    prev_t: f32,
    prev_rate: f32,
    prev_oneshot: bool,
    blend: f32,
    crossfade_s: f32,
    anim_acc: f32,
    joints_synced: bool,
    seen_frame: u64,
}

struct TrafficVehicle {
    root: Entity,
    chassis: Chassis,
    axles: Vec<(Entity, Axle)>,
    seen_frame: u64,
}

#[derive(Resource, Default)]
pub struct Shown {
    frame: u64,
    grid: Option<render_kit::Grid>,
    surfaces: Option<(usize, stream::SurfaceIndex)>,
    bodies: BTreeMap<u32, Body>,
    pose_a: Vec<Transform>,
    pose_b: Vec<Transform>,
    traffic: BTreeMap<u32, TrafficVehicle>,
    traffic_frame: u64,
    things: BTreeMap<usize, (ThingLook, Vec<Entity>)>,
    den_stash_piles: BTreeMap<usize, (u32, Vec<Entity>)>,
    dug_patch: Option<(Handle<Mesh>, Handle<StandardMaterial>)>,
    cargo_assets: Option<CargoAssets>,
    stride_speeds: HashMap<String, [Option<f64>; 3]>,
    prev_poses: HashMap<u32, ([f64; 3], f64)>,
    prev_traffic: HashMap<u32, (usize, f64)>,
    previous_tick: Option<u64>,
    cached_place: Option<(f64, crate::material::look::Place)>,
}

impl Shown {
    pub(super) fn before_tick(&mut self, sim: &sim::world::Sim) {
        self.previous_tick = Some(sim.clock.tick);
        self.prev_poses.clear();
        for a in &sim.agents {
            if a.present && !a.sheltered {
                self.prev_poses.insert(a.id, ([a.body.p[0], a.body.p[1], a.body.z], a.body.yaw));
            }
        }
        self.prev_traffic.clear();
        self.prev_traffic.extend(sim.traffic.vehicles.iter().map(|v| (v.id, (v.route, v.s))));
    }

    fn tick_fraction(&self, play: &Play) -> f64 {
        let clock = &play.rec.sim.clock;
        if self.previous_tick.and_then(|tick| tick.checked_add(1)) == Some(clock.tick) {
            (play.owed / clock.dt.max(1e-6)).clamp(0.0, 1.0)
        } else {
            1.0
        }
    }

    fn place_cached(&mut self, elapsed: f64, conditions: &Conditions, map: &map::schema::Map, light_def: &light::LightDef) -> crate::material::look::Place {
        if let Some((t, pl)) = self.cached_place {
            if (elapsed - t).abs() < PLACE_CACHE_S {
                return pl;
            }
        }
        let lighting = light::lighting(conditions, &map.meta, light_def);
        let pl = light::place(map, &lighting, light_def);
        self.cached_place = Some((elapsed, pl));
        pl
    }

    fn terrain_grid(&mut self, map: &map::schema::Map) -> Option<&render_kit::Grid> {
        if self.grid.is_none() {
            self.grid = map.terrain.as_ref().map(|t| render_kit::Grid {
                cell: t.cell,
                x0: t.x0,
                y0: t.y0,
                nx: t.nx,
                ny: t.ny,
                z: std::sync::Arc::from(t.z.as_slice()),
            });
        }
        self.grid.as_ref()
    }

    pub(super) fn ensure_surfaces(&mut self, map: &map::schema::Map) {
        let key = map.surfaces.len();
        if self.surfaces.as_ref().is_none_or(|(k, _)| *k != key) {
            self.surfaces = Some((key, stream::SurfaceIndex::build(map)));
        }
    }

    pub(super) fn ground_delta(&self, sim: &sim::Sim, body: &sim::body::Body, p: [f64; 2], z: f64) -> f64 {
        if body.indoor.is_none() && body.on.is_none() && body.mode == sim::body::Mode::Ground && (z - sim.solids.ground(p)).abs() < 0.04 {
            self.surface_lift(p) - sim.solids.surface_lift_at(p)
        } else {
            0.0
        }
    }

    pub(crate) fn reach(&self, id: u32) -> Option<f64> {
        let b = self.bodies.get(&id)?;
        let (lo, hi) = (b.model.bounds_min.abs(), b.model.bounds_max.abs());
        Some((lo.x.max(hi.x).max(lo.z).max(hi.z) * b.scale) as f64)
    }

    pub(crate) fn surface_lift(&self, p: [f64; 2]) -> f64 {
        self.surfaces.as_ref().map_or(0.0, |(_, s)| s.at(p))
    }
}

#[derive(bevy::ecs::system::SystemParam)]
pub struct FigureQueries<'w, 's> {
    heights: Res<'w, crate::flora::grass::RootHeights>,
    transforms: Query<'w, 's, &'static mut Transform>,
    visibilities: Query<'w, 's, &'static mut Visibility>,
}

#[allow(clippy::too_many_arguments)]
pub fn draw(
    mut commands: Commands,
    play: Res<Play>,
    view: Res<View>,
    time: Res<Time<Real>>,
    defs: Res<Defs>,
    conditions: Res<Conditions>,
    table: Res<Table>,
    mut lib: ResMut<ModelLibrary>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<World>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut bindposes: ResMut<Assets<SkinnedMeshInverseBindposes>>,
    mut shown: ResMut<Shown>,
    mut fq: FigureQueries,
) {
    let dt = if play.is_stopped() { 0.0 } else { time.delta_secs_f64().min(0.1) };
    let dt32 = (dt * play.speed_mult.max(0.0)) as f32;
    let elapsed = time.elapsed_secs_f64();
    let sim = &play.rec.sim;
    let now = sim.now();
    let player_id = sim.player.map(|i| sim.agents[i].id);
    let hide_id = if (view.mode == crate::camera::Mode::Walk && view.cam.top.is_none())
        || (play.is_observer() && view.mode == crate::camera::Mode::Fly)
    {
        player_id
    } else {
        None
    };
    let cam = [view.cam.x, view.cam.y];
    let shown = &mut *shown;
    let place = shown.place_cached(elapsed, &conditions, &sim.map, &defs.light);
    if shown.cargo_assets.is_none() {
        let mut keys: Vec<&str> = sim::act::def().material.values().map(|m| m.model.as_str()).collect();
        keys.sort_unstable();
        keys.dedup();
        let loaded: Option<Vec<(String, LoadedModel)>> = keys
            .into_iter()
            .map(|k| lib.get_or_load(k, &table, &defs, &conditions.weather, place, &mut images, &mut meshes, &mut materials).map(|m| (k.to_string(), m)))
            .collect();
        if let (Some(food), Some(materials)) = (lib.get_or_load(FOOD_PROP, &table, &defs, &conditions.weather, place, &mut images, &mut meshes, &mut materials), loaded) {
            shown.cargo_assets = Some(CargoAssets { food, materials });
        }
    }
    shown.frame = shown.frame.wrapping_add(1);
    let frame = shown.frame;

    shown.ensure_surfaces(&sim.map);
    let sim_dt = sim.clock.dt.max(0.01);
    let alpha = shown.tick_fraction(&play);
    let slope_smooth = (1.0 - (-16.0 * dt.max(0.0)).exp()) as f32;

    for (ai, a) in sim.agents.iter().enumerate() {
        if !a.present || a.sheltered || Some(a.id) == hide_id {
            continue;
        }
        let ab = &a.body;
        let dx = ab.p[0] - cam[0];
        let dy = ab.p[1] - cam[1];
        let d2 = dx * dx + dy * dy;
        let pinned = Some(a.id) == player_id;
        let already = shown.bodies.contains_key(&a.id);
        let small_guess = !ab.t.person && ab.t.height < 0.24;
        if !pinned {
            let lim = match (ab.indoor.is_some(), small_guess, already) {
                (true, _, false) => BODY_INDOOR_SPAWN_M,
                (true, _, true) => BODY_INDOOR_KEEP_M,
                (false, true, false) => SMALL_OUTDOOR_SPAWN_M,
                (false, true, true) => SMALL_OUTDOOR_KEEP_M,
                (false, false, false) => LARGE_OUTDOOR_SPAWN_M,
                (false, false, true) => LARGE_OUTDOOR_KEEP_M,
            };
            if d2 > lim * lim {
                continue;
            }
        }
        let dist = d2.sqrt();
        let curr_pose = ([ab.p[0], ab.p[1], ab.z], ab.yaw);
        let prev_pose = shown.prev_poses.get(&a.id).copied().unwrap_or(curr_pose);
        let (mut at, yaw) = lerp_pose(prev_pose, curr_pose, alpha);
        at[2] += shown.ground_delta(sim, ab, [at[0], at[1]], at[2]);
        let vel_z = (curr_pose.0[2] - prev_pose.0[2]) / sim_dt;
        let (raw_pose_str, prop_str) = a.pose(now);
        let in_den_rest = !ab.t.person && ab.indoor.is_none() && ab.z < sim.solids.ground(ab.p) - 0.25 && ab.speed < 0.05 && ab.crouched;
        let pose_str = if in_den_rest { "sleep" } else { raw_pose_str };
        let (mode_name, eff_speed) = match ab.mode {
            sim::body::Mode::Climb { up, .. } => {
                let vz = if ab.gait == sim::body::Gait::Still && vel_z.abs() < 0.05 { 0.0 } else { vel_z.abs().max(ab.speed) };
                (if up { "climb" } else { "climb_down" }, vz)
            }
            _ => (ab.mode.name(), ab.speed),
        };
        let airborne_phase = || {
            let jump = (ab.t.reach_top * 0.55).clamp(0.45, 0.95);
            let height = if ab.t.person { jump } else { jump * a.skills.jump_mult() };
            jump_progress(ab.mode, ab.vz, ab.t.take_off(ab.t.hip + height))
        };
        let model_key = figure_model_key(&ab.t.kind);
        let [unit_walk, unit_run, unit_crouch] = if let Some(&pair) = shown.stride_speeds.get(&model_key) {
            pair
        } else if let Some(m) = lib.get_or_load_skinned(
            &model_key,
            &table,
            &defs,
            &conditions.weather,
            place,
            &mut images,
            &mut meshes,
            &mut materials,
            &mut bindposes,
        ) {
            let pair = ["walk", "run", "crouch"].map(|clip| authored_stride_unit_speed(&m, clip));
            shown.stride_speeds.insert(model_key.clone(), pair);
            pair
        } else {
            [None; 3]
        };
        let scale_ref = shown.bodies.get(&a.id).map_or(1.0, |b| b.scale as f64);
        let cal_walk = unit_walk.map_or(ab.t.walk, |u| u * scale_ref);
        let cal_run = unit_run.map_or(ab.t.run, |u| u * scale_ref);
        let (clip_name, rate) = choose_clip_and_rate_ex(
            mode_name,
            ab.gait.name(),
            eff_speed,
            pose_str,
            ab.crouched,
            ab.t.walk,
            ab.t.run,
            cal_walk,
            cal_run,
        );

        let clip_name = social_clip(clip_name, pose_str, ab.t.person);
        let fit_roots = (pinned || dist < 42.0) && !ab.t.person && !ab.t.can_fly && ab.indoor.is_none() && ab.on.is_none() && ab.mode == sim::body::Mode::Ground;
        let heights = &*fq.heights;
        let surfaces = &shown.surfaces;
        let ground = |p| {
            let base = sim.solids.ground(p) - sim.solids.surface_lift_at(p) + surfaces.as_ref().map_or(0.0, |(_, s)| s.at(p));
            if fit_roots { heights.at(p, base) } else { base }
        };
        if fit_roots && (at[2] - sim.solids.ground([at[0], at[1]])).abs() < 0.25 {
            at[2] = heights.at([at[0], at[1]], at[2]);
        }
        let (target_pitch, target_roll) = if fit_roots {
            let g0 = sim.solids.ground([at[0], at[1]]);
            if (at[2] - g0).abs() < 0.25 {
                let fwd = [yaw.cos(), yaw.sin()];
                let right = [yaw.sin(), -yaw.cos()];
                let hl = (ab.t.length * 0.42).clamp(0.08, 0.75);
                let hw = (ab.t.radius * 0.85).clamp(0.05, 0.35);
                let zf = ground([at[0] + fwd[0] * hl, at[1] + fwd[1] * hl]);
                let zb = ground([at[0] - fwd[0] * hl, at[1] - fwd[1] * hl]);
                let zr = ground([at[0] + right[0] * hw, at[1] + right[1] * hw]);
                let zl = ground([at[0] - right[0] * hw, at[1] - right[1] * hw]);
                ground_slope_angles(zf, zb, zr, zl, hl, hw)
            } else {
                (0.0, 0.0)
            }
        } else {
            (0.0, 0.0)
        };

        let fit_ground = (pinned || dist < 32.0) && ab.indoor.is_none() && ab.on.is_none() && ab.mode == sim::body::Mode::Ground;
        let item = HandProp::select(clip_name, pose_str, prop_str, ab.t.person);
        let new_prop = item.filter(|&p| shown.bodies.get(&a.id).is_none_or(|body| {
            body.held.as_ref().is_none_or(|v| v.item != p) && body.clip_name == clip_name && body.blend >= 0.75
        })).and_then(|p| {
            lib.get_or_load(p.key(), &table, &defs, &conditions.weather, place, &mut images, &mut meshes, &mut materials).map(|obj| (p, obj))
        });
        let attach = |commands: &mut Commands, model: &LoadedSkinnedModel, joints: &[Entity]| {
            let (p, obj) = new_prop.as_ref()?;
            p.attach(commands, model, joints, obj)
        };
        if let Some(body) = shown.bodies.get_mut(&a.id) {
            body.seen_frame = frame;
            let threshold = if body.small { 16.0 } else { 32.0 };
            let distant = !pinned && dist > threshold * if body.distant { 0.9 } else { 1.0 };
            if distant != body.distant {
                for &(e, i) in &body.detail {
                    let part = &body.model.parts[i];
                    let mesh = if distant { part.distant.as_ref().unwrap_or(&part.mesh) } else { &part.mesh };
                    commands.entity(e).insert(Mesh3d(mesh.clone()));
                }
                body.distant = distant;
            }
            let yaw_rate = if body.small { 18.0 } else { 14.0 };
            let yaw_smooth = 1.0 - (-yaw_rate * dt).exp();
            let yaw_diff = (yaw - body.yaw + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU) - std::f64::consts::PI;
            let yaw_step = (yaw_diff * yaw_smooth).clamp(-YAW_RATE_MAX * dt, YAW_RATE_MAX * dt);
            body.yaw += yaw_step;
            if let Some(tail) = &mut body.tail_turn {
                let turn = if fit_ground { yaw_step as f32 } else { 0.0 };
                tail.step(turn, if play.is_stopped() { 0.0 } else { dt as f32 });
            }
            let target_lean = if ab.mode == sim::body::Mode::Ground && eff_speed > 0.15 {
                (yaw_diff as f32 * (eff_speed as f32).min(4.0) * 0.18).clamp(-0.20, 0.20)
            } else {
                0.0
            };
            body.lean += (target_lean - body.lean) * slope_smooth;
            body.pitch += (target_pitch - body.pitch) * slope_smooth;
            body.roll += (target_roll - body.roll) * slope_smooth;
            let (vis_pos, vis_rot) = match ab.mode {
                sim::body::Mode::Climb { normal, up, .. } => climb_transform(at, normal, up, ab.t.radius, ab.t.person),
                _ => (
                    to_bevy(at),
                    Quat::from_rotation_y(body.yaw as f32) * Quat::from_rotation_z(body.pitch) * Quat::from_rotation_x(-body.roll - body.lean),
                ),
            };
            if let Ok(mut rt) = fq.transforms.get_mut(body.root) {
                rt.set_if_neq(Transform { translation: vis_pos, rotation: vis_rot, scale: Vec3::splat(body.scale) });
            }
            let want_cargo = cargo_model(a).map(str::to_string);
            if body.cargo_state.as_ref() != Some(&want_cargo) {
                for (key, e) in &body.cargo_ents {
                    if let Ok(mut vis) = fq.visibilities.get_mut(*e) {
                        *vis = if want_cargo.as_deref() == Some(key.as_str()) { Visibility::Visible } else { Visibility::Hidden };
                    }
                }
                body.cargo_state = Some(want_cargo);
            }
            let travel = travel_distance(body.last_position, at, yaw, dt32);
            body.last_position = at;
            let cull_end = if body.small { 98.0 } else { 165.0 };
            if !pinned && dist > cull_end {
                continue;
            }
            let (clip_name, rate) = held_stalk(animal_action(&body.model, clip_name, pose_str), rate, matches!(body.motion, Some(Attention::Animal(_))));
            let target_clip = resolve_clip(&body.model, clip_name);
            if target_clip != body.clip {
                let phase = if is_locomotion_clip(body.clip_name) && is_locomotion_clip(clip_name) {
                    let old_dur = body.model.clips.get(body.clip).map_or(1.0, |c| c.duration).max(1e-4);
                    let new_dur = body.model.clips.get(target_clip).map_or(1.0, |c| c.duration).max(1e-4);
                    (body.clip_t / old_dur).rem_euclid(1.0) * new_dur
                } else {
                    0.0
                };
                let old_name = body.clip_name;
                body.prev_clip = body.clip;
                body.prev_t = body.clip_t;
                body.prev_rate = body.rate;
                body.prev_oneshot = matches!(old_name, "attack" | "hit" | "jump" | "greet");
                body.clip = target_clip;
                body.clip_name = clip_name;
                body.clip_t = phase;
                body.blend = 0.0;
                body.crossfade_s = clip_crossfade_s(old_name, clip_name);
                body.joints_synced = false;
            } else {
                body.clip_name = clip_name;
            }
            let stride = match clip_name {
                "walk" => unit_walk,
                "run" => unit_run,
                "crouch" => unit_crouch,
                _ => None,
            };
            let rate = match stride {
                Some(speed) if dt32 > 0.0 => travel / (dt32 * speed as f32 * body.scale).max(1e-6),
                _ => rate,
            };
            body.rate = rate;
            let oneshot = matches!(clip_name, "attack" | "hit" | "greet");
            if clip_name == "jump" {
                let duration = body.model.clips.get(body.clip).map_or(1.0, |c| c.duration).max(1e-3);
                let target = airborne_phase() * (duration - 1e-4);
                let blend = 1.0 - (-30.0 * dt32).exp();
                body.clip_t += (target - body.clip_t) * blend;
                body.rate = 0.0;
            } else if oneshot {
                let dur = body.model.clips.get(body.clip).map_or(0.5, |c| c.duration).max(1e-3);
                body.clip_t = (body.clip_t + dt32 * rate).min((dur - 1e-4).max(0.0));
            } else {
                let duration = body.model.clips.get(body.clip).map_or(1.0, |c| c.duration).max(1e-4);
                body.clip_t = (body.clip_t + dt32 * rate).rem_euclid(duration);
            }
            if body.blend < 1.0 {
                if body.prev_oneshot {
                    let prev_dur = body.model.clips.get(body.prev_clip).map_or(0.5, |c| c.duration).max(1e-3);
                    body.prev_t = (body.prev_t + dt32 * body.prev_rate).min((prev_dur - 1e-4).max(0.0));
                } else {
                    body.prev_t += dt32 * body.prev_rate;
                }
                body.blend = (body.blend + dt32 / body.crossfade_s.max(0.05)).min(1.0);
                body.joints_synced = false;
            }
            if body.held.as_ref().map(|v| v.item) != item {
                let old = body.held.take();
                body.held = attach(&mut commands, &body.model, &body.joints);
                if let Some(previous) = old {
                    commands.entity(previous.root).despawn();
                }
            }
            let live_idle = body.motion.is_some() && dist <= 38.0 && clip_name != "sleep";
            if (dt32 == 0.0 || (rate == 0.0 && !is_locomotion_clip(clip_name) && !live_idle)) && body.blend >= 0.999 && body.joints_synced {
                continue;
            }
            body.anim_acc += dt as f32;
            if !pinned {
                if clip_name == "sleep" && body.blend >= 0.999 && dist > 12.0 && body.anim_acc < SLEEP_ANIM_PERIOD_S {
                    continue;
                }
                if dist > FAR_ANIM_DIST_M && body.anim_acc < FAR_ANIM_PERIOD_S {
                    continue;
                }
                if dist > MID_ANIM_DIST_M && body.anim_acc < MID_ANIM_PERIOD_S {
                    continue;
                }
            }
            body.anim_acc = 0.0;
            body.model.sample_blended(
                body.prev_clip,
                body.prev_t,
                body.clip,
                body.clip_t,
                body.blend,
                &mut shown.pose_a,
                &mut shown.pose_b,
            );
            if let Some(tail) = &body.tail_turn {
                tail.apply(&mut shown.pose_b);
            }
            let near = ((38.0 - dist) / 10.0).clamp(0.0, 1.0) as f32;
            if let Some(target) = body.motion.as_ref().map(|m| m.amount(clip_name)) {
                body.attention += (target - body.attention) * (1.0 - (-12.0 * dt32).exp());
            }
            let strength = if clip_name == "sleep" { 0.0 } else { body.attention * near };
            match &mut body.motion {
                Some(Attention::Person(motion)) => {
                    motion.apply(&mut shown.pose_b, now + alpha * sim_dt, strength);
                    let want = look_turn(sim, a, body.yaw);
                    body.look += (want - body.look) * (1.0 - (-dt32 / LOOK_BLEND_S).exp());
                    motion.look_at(&mut shown.pose_b, body.look);
                    let flap_to = if pose_str == "shoo" { 1.0 } else { 0.0 };
                    body.flap += (flap_to - body.flap) * (1.0 - (-dt32 / LOOK_BLEND_S).exp());
                    motion.shoo(&mut shown.pose_b, now + alpha * sim_dt, body.flap);
                }
                Some(Attention::Animal(motion)) => {
                    let stalking = (ab.crouched || ab.gait == sim::body::Gait::Sneak) && matches!(clip_name, "crouch" | "idle") && fit_ground;
                    body.stalk += (f32::from(stalking) - body.stalk) * (1.0 - (-dt32 / STALK_BLEND_S).exp());
                    motion.stalk(&body.model, &mut shown.pose_b, body.stalk, &defs.play.stalk);
                    let laying = matches!(pose_str, "dig" | "eat" | "drink" | "forage" | "sniff") && fit_ground;
                    body.lay += (f32::from(laying) * TAIL_LAY_ACTION - body.lay) * (1.0 - (-dt32 / STALK_BLEND_S).exp());
                    motion.lay_tail(&body.model, &mut shown.pose_b, body.lay);
                    let reading = pose_str == "air";
                    body.air += (f32::from(reading) - body.air) * (1.0 - (-dt32 / AIR_BLEND_S).exp());
                    let scenting = pinned && play.scent_active;
                    let sniffing = reading || scenting;
                    let point = if near <= 0.0 {
                        None
                    } else if let Some((tick, point)) = body.look_tick.filter(|(t, _)| *t == sim.clock.tick) {
                        let _ = tick;
                        point
                    } else {
                        let point = super::attention::look_point(sim, ai, scenting, reading);
                        body.look_tick = Some((sim.clock.tick, point));
                        point
                    };
                    let time = now + alpha * sim_dt;
                    let (want, alert) = match point {
                        Some((p, alert)) => {
                            let (dx, dy) = (p[0] - at[0], p[1] - at[1]);
                            let flat = dx.hypot(dy).max(0.3);
                            let rel = (dy.atan2(dx) - body.yaw + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU) - std::f64::consts::PI;
                            let eye = at[2] + ab.t.height * 0.8;
                            let pitch = ((p[2] - eye) / flat).atan().clamp(-0.6, 0.6);
                            (Vec2::new((rel as f32).clamp(-LOOK_MAX_RAD, LOOK_MAX_RAD), pitch as f32), alert)
                        }
                        None => (motion.idle_glance(time) * strength, false),
                    };
                    body.gaze += (want - body.gaze) * (1.0 - (-dt32 / ANIMAL_LOOK_BLEND_S).exp());
                    motion.apply(&mut shown.pose_b, time, strength, body.gaze * near, sniffing, if alert { strength } else { 0.0 }, body.air * near);
                    let ramp = dt32 / defs.play.bristle.ramp_s.max(1e-3);
                    body.bristle = if clip_name == "warn" { (body.bristle + ramp).min(1.0) } else { (body.bristle - ramp).max(0.0) };
                    motion.bristle(&mut shown.pose_b, body.bristle, &defs.play.bristle);
                }
                None => {}
            }
            if fit_ground {
                let transform = Transform::from_translation(vis_pos).with_rotation(vis_rot).with_scale(Vec3::splat(body.scale));
                body.footing.fit(&body.model, &mut shown.pose_b, transform, clip_name, ground);
            } else {
                body.footing.release();
            }
            if let Some(carry) = &mut body.carry {
                let transform = Transform::from_translation(vis_pos).with_rotation(vis_rot).with_scale(Vec3::splat(body.scale));
                carry.fit(&body.model, &mut shown.pose_b, transform, body.held.as_ref().map(|h| h.item), body.clip, body.clip_t, ground);
            }
            if let Some(held) = &body.held {
                held.advance(body.clip_t, &mut fq.transforms);
            }
            for (&je, &jt) in body.joints.iter().zip(shown.pose_b.iter()) {
                if let Ok(mut tr) = fq.transforms.get_mut(je) {
                    tr.set_if_neq(jt);
                }
            }
            body.joints_synced = true;
        } else {
            let Some(model) = lib.get_or_load_skinned(
                &model_key,
                &table,
                &defs,
                &conditions.weather,
                place,
                &mut images,
                &mut meshes,
                &mut materials,
                &mut bindposes,
            ) else {
                continue;
            };
            let scale = figure_scale(&ab.t.kind, ab.t.height, ab.t.length, &model);
            let small = (model.height() * scale) < 0.30;
            let cal_w = unit_walk.map_or(ab.t.walk, |u| u * scale as f64);
            let cal_r = unit_run.map_or(ab.t.run, |u| u * scale as f64);
            let (clip_name, rate) = choose_clip_and_rate_ex(
                mode_name,
                ab.gait.name(),
                eff_speed,
                pose_str,
                ab.crouched,
                ab.t.walk,
                ab.t.run,
                cal_w,
                cal_r,
            );
            let clip_name = social_clip(clip_name, pose_str, ab.t.person);
            let (clip_name, rate) = held_stalk(animal_action(&model, clip_name, pose_str), rate, !ab.t.person && AnimalMotion::new(&model, a.seed).is_some());
            let clip = resolve_clip(&model, clip_name);
            let duration = model.clips.get(clip).map_or(1.0, |c| c.duration).max(1e-3);
            let phase = match clip_name {
                "jump" => airborne_phase() * (duration - 1e-4),
                "attack" | "hit" | "greet" | "look" => 0.0,
                _ => (hash64(a.seed) >> 40) as f32 * (duration / 16_777_216.0),
            };
            model.sample_pose(clip, phase, &mut shown.pose_b);
            let motion = Attention::new(&model, a.seed, ab.t.person);
            let attention = motion.as_ref().map_or(0.0, |m| m.amount(clip_name));
            if let Some(Attention::Person(motion)) = &motion {
                let near = ((38.0 - dist) / 10.0).clamp(0.0, 1.0) as f32;
                motion.apply(&mut shown.pose_b, now + alpha * sim_dt, attention * near);
            }
            let (vis_pos, vis_rot) = match ab.mode {
                sim::body::Mode::Climb { normal, up, .. } => climb_transform(at, normal, up, ab.t.radius, ab.t.person),
                _ => (
                    to_bevy(at),
                    Quat::from_rotation_y(yaw as f32) * Quat::from_rotation_z(target_pitch) * Quat::from_rotation_x(-target_roll),
                ),
            };
            let root_xform = Transform::from_translation(vis_pos)
                .with_rotation(vis_rot)
                .with_scale(Vec3::splat(scale));
            let mut footing = super::footing::Footing::new(&model);
            if fit_ground {
                footing.fit(&model, &mut shown.pose_b, root_xform, clip_name, ground);
            }
            let range = if pinned {
                None
            } else if small {
                Some(VisibilityRange { start_margin: 0.0..0.0, end_margin: 82.0..98.0, use_aabb: false })
            } else {
                Some(VisibilityRange { start_margin: 0.0..0.0, end_margin: 145.0..165.0, use_aabb: false })
            };
            let mut carry = super::carry::Carry::new(&model, unit_walk.unwrap_or(ab.t.walk));
            if let Some(c) = &mut carry {
                c.fit(&model, &mut shown.pose_b, root_xform, item, clip, phase, ground);
            }
            let (root, joints, detail) = spawn_skinned_figure(
                &mut commands,
                &mut lib,
                &mut materials,
                &model_key,
                &ab.t.kind,
                a.seed,
                ab.t.age,
                &model,
                root_xform,
                &shown.pose_b,
                range.clone(),
            );
            let held = attach(&mut commands, &model, &joints);
            let mut cargo_ents: Vec<(String, Entity)> = Vec::new();
            if !ab.t.person {
                if let (Some(ca), Some((mouth_idx, _))) = (&shown.cargo_assets, find_mouth_joint(&model)) {
                    if let Some(&mouth_e) = joints.get(mouth_idx) {
                        let items = std::iter::once((FOOD_PROP, &ca.food, APPLE_HELD_M)).chain(ca.materials.iter().map(|(k, m)| (k.as_str(), m, BUNDLE_HELD_M * (ab.t.length as f32 / BUNDLE_REF_LEN_M).clamp(0.35, 1.4))));
                        for (key, item, held) in items {
                            if let Some((_, hold)) = mouth_hold(&model, scale, item, held) {
                                cargo_ents.push((key.to_string(), spawn_cargo_prop(&mut commands, mouth_e, item, hold, range.clone())));
                            }
                        }
                        let want = cargo_model(a);
                        if let Some((_, e)) = cargo_ents.iter().find(|(k, _)| Some(k.as_str()) == want) {
                            commands.entity(*e).insert(Visibility::Visible);
                        }
                    }
                }
            }
            shown.bodies.insert(
                a.id,
                Body {
                    detail,
                    distant: false,
                    tail_turn: TailTurn::new(&model, &ab.t.kind),
                    motion,
                    attention,
                    look: 0.0,
                    gaze: Vec2::ZERO,
                    stalk: 0.0,
                    bristle: 0.0,
                    lay: 0.0,
                    air: 0.0,
                    look_tick: None,
                    flap: 0.0,
                    model,
                    root,
                    joints,
                    held,
                    carry,
                    cargo_ents,
                    cargo_state: Some(cargo_model(a).map(str::to_string)),
                    scale,
                    small,
                    last_position: at,
                    footing,
                    yaw,
                    lean: 0.0,
                    pitch: target_pitch,
                    roll: target_roll,
                    clip,
                    clip_name,
                    clip_t: phase,
                    rate,
                    prev_clip: clip,
                    prev_t: phase,
                    prev_rate: rate,
                    prev_oneshot: matches!(clip_name, "attack" | "hit" | "jump" | "greet"),
                    blend: 1.0,
                    crossfade_s: 0.12,
                    anim_acc: 0.0,
                    joints_synced: true,
                    seen_frame: frame,
                },
            );
        }
    }

    shown.bodies.retain(|_, b| {
        let keep = b.seen_frame == frame;
        if !keep {
            commands.entity(b.root).despawn();
        }
        keep
    });
}

fn traffic_vehicle_key(kind_name: &str, length: f64, id: u32) -> &'static str {
    if kind_name == "car" {
        CAR_VARIANTS[(id as usize) % CAR_VARIANTS.len()]
    } else {
        stream::vehicle_glb_key(kind_name, length, "")
    }
}

fn traffic_vehicle_colour(kind_name: &str, id: u32) -> [u8; 3] {
    match kind_name {
        "bus" => {
            const BUS: [[u8; 3]; 3] = [[182, 42, 38], [38, 88, 152], [44, 118, 72]];
            BUS[(id as usize) % BUS.len()]
        }
        "tram" => {
            const TRAM: [[u8; 3]; 2] = [[196, 152, 42], [44, 98, 156]];
            TRAM[(id as usize) % TRAM.len()]
        }
        "van" => {
            const VAN: [[u8; 3]; 4] = [[230, 232, 236], [176, 182, 188], [52, 76, 114], [198, 186, 154]];
            VAN[(id as usize) % VAN.len()]
        }
        _ => stream::CAR_PALETTE[(id as usize) % stream::CAR_PALETTE.len()],
    }
}

#[allow(clippy::too_many_arguments)]
pub fn traffic(
    mut commands: Commands,
    play: Res<Play>,
    time: Res<Time<Real>>,
    defs: Res<Defs>,
    conditions: Res<Conditions>,
    table: Res<Table>,
    mut lib: ResMut<ModelLibrary>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<World>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut shown: ResMut<Shown>,
    mut transforms: Query<&mut Transform>,
    world_gen: Res<crate::WorldGen>,
    mut seen_gen: Local<u64>,
    mut last_t: Local<Option<f64>>,
) {
    if *seen_gen != world_gen.0 {
        *seen_gen = world_gen.0;
        *last_t = None;
    }
    let alpha = shown.tick_fraction(&play);
    let now = play.rec.sim.now() + alpha * play.rec.sim.clock.dt;
    if *last_t == Some(now) {
        return;
    }
    let t = &play.rec.sim.traffic;
    if t.vehicles.is_empty() && shown.traffic.is_empty() {
        *last_t = Some(now);
        return;
    }
    let sim = &play.rec.sim;
    let shown = &mut *shown;
    shown.ensure_surfaces(&sim.map);
    let place = shown.place_cached(time.elapsed_secs_f64(), &conditions, &sim.map, &defs.light);
    shown.traffic_frame = shown.traffic_frame.wrapping_add(1);
    let tf = shown.traffic_frame;
    let grid = shown.terrain_grid(&sim.map).cloned();
    let surfaces = &shown.surfaces;
    let ground = |q| {
        let lift = surfaces.as_ref().map_or(0.0, |(_, s)| s.at(q));
        let road = if lift > 0.0 { lift } else { render_ground::surface_cap_z("asphalt", 0.0) };
        grid.as_ref().map_or(0.0, |g| g.at(q)) + road
    };
    let veh_range = VisibilityRange { start_margin: 0.0..0.0, end_margin: 230.0..260.0, use_aabb: false };

    for v in &t.vehicles {
        let kind_name = &t.routes[v.route].kind;
        let Some(kind) = sim::traffic::def().kind.get(kind_name) else { continue };
        let mut visual = v.clone();
        if let Some(&(route, previous)) = shown.prev_traffic.get(&v.id) {
            if route == v.route && previous <= v.s {
                visual.s = previous + (v.s - previous) * alpha;
            }
        }
        let (front, tangent) = t.place(&visual);
        let distance = visual.s;

        let place_car = |chassis: Chassis| {
            let mut rear = visual.clone();
            rear.s -= chassis.half_length * 1.65;
            let (back, _) = t.place(&rear);
            let delta = [front[0] - back[0], front[1] - back[1]];
            let length = delta[0].hypot(delta[1]);
            let dir = if length > 0.01 { [delta[0] / length, delta[1] / length] } else { tangent };
            let heading = dir[0].atan2(dir[1]);
            let mid = [front[0] - dir[0] * chassis.half_length, front[1] - dir[1] * chassis.half_length];
            chassis.place(mid, heading, ground)
        };
        if let Some(tv) = shown.traffic.get_mut(&v.id) {
            tv.seen_frame = tf;
            if let Ok(mut tr) = transforms.get_mut(tv.root) {
                *tr = place_car(tv.chassis);
            }
            for &(entity, axle) in &tv.axles {
                if let Ok(mut tr) = transforms.get_mut(entity) {
                    *tr = axle.roll(distance);
                }
            }
            continue;
        }

        let key = traffic_vehicle_key(kind_name, kind.size[0], v.id);
        let Some(model) = lib.get_or_load(key, &table, &defs, &conditions.weather, place, &mut images, &mut meshes, &mut materials) else {
            continue;
        };
        let chassis = Chassis::fit(&model, kind.size[0], kind.size[1], kind.size[2]);
        let xform = place_car(chassis);
        let colour = traffic_vehicle_colour(kind_name, v.id);
        let (root, axles) = stream::vehicle::spawn_rig(
            &mut commands, &mut lib, &mut materials, key, &model, xform, colour, distance, veh_range.clone(),
        );
        shown.traffic.insert(v.id, TrafficVehicle { root, chassis, axles, seen_frame: tf });
    }

    shown.traffic.retain(|_, tv| {
        let keep = tv.seen_frame == tf;
        if !keep {
            commands.entity(tv.root).despawn();
        }
        keep
    });
    *last_t = Some(now);
}

type ThingLook = (bool, bool, Option<[i64; 2]>, u32);
type Watched = (usize, Option<usize>, Option<String>, Option<String>);

pub struct ThingWatch {
    cell: f64,
    items: Vec<Watched>,
    grid: map::gx::GridMap<(i64, i64), Vec<usize>>,
}

impl ThingWatch {
    fn build(sim: &sim::world::Sim, defs: &Defs) -> ThingWatch {
        const CELL: f64 = 32.0;
        let inv = 1.0 / CELL;
        let mut items = Vec::new();
        let mut grid: map::gx::GridMap<(i64, i64), Vec<usize>> = map::gx::GridMap::default();
        for (n, st) in sim.things.iter().enumerate() {
            if !st.active {
                continue;
            }
            let layer_t = sim.layer.things.get(n);
            let prop = layer_t.and_then(|t| render_things::prop_of(&t.from));
            let row = defs
                .play
                .rows
                .get(&st.kind)
                .filter(|_| layer_t.is_none_or(|t| t.from.is_empty()))
                .cloned();
            let fallen = defs.play.windfall.get(&st.kind).cloned();
            if prop.is_some() || row.is_some() || fallen.is_some() || sim.thing_def(n).dig {
                let idx = items.len();
                let key = ((st.p[0] * inv).floor() as i64, (st.p[1] * inv).floor() as i64);
                grid.entry(key).or_default().push(idx);
                items.push((n, prop, row, fallen));
            }
        }
        ThingWatch { cell: CELL, items, grid }
    }
}

fn thing_glb_key(kind: &str, open: bool, prop: Option<&map::schema::Prop>) -> Option<&'static str> {
    if open {
        match kind {
            "wheelie_bin" => return Some("props/wheelie_bin_open"),
            "dumpster" | "waste_disposal" => return Some("props/dumpster_open"),
            _ => {}
        }
    }
    if let Some(p) = prop {
        return stream::prop_glb_key(p);
    }
    let dummy = map::schema::Prop {
        kind: kind.to_string(),
        p: [0.0, 0.0],
        yaw: 0.0,
        height: 0.0,
        text: String::new(),
        source: String::new(),
        inferred: false,
        attrs: BTreeMap::new(),
        filled_by: String::new(),
    };
    stream::prop_glb_key(&dummy)
}

fn dug_patch_image(colour: [u8; 3]) -> Image {
    let size = DUG_TEX_PX;
    let half = (size as f32 - 1.0) * 0.5;
    let noise = |x: f32, y: f32, cell: f32, salt: u64| {
        let (gx, gy) = ((x / cell).floor(), (y / cell).floor());
        let (fx, fy) = (x / cell - gx, y / cell - gy);
        let at = |i: f32, j: f32| (hash64(((gx + i) as i64 as u64).wrapping_mul(0x9e37) ^ ((gy + j) as i64 as u64).wrapping_mul(0x7f4a) ^ salt) >> 40) as f32 / 16_777_216.0;
        let (sx, sy) = (fx * fx * (3.0 - 2.0 * fx), fy * fy * (3.0 - 2.0 * fy));
        let top = at(0.0, 0.0) + (at(1.0, 0.0) - at(0.0, 0.0)) * sx;
        let bottom = at(0.0, 1.0) + (at(1.0, 1.0) - at(0.0, 1.0)) * sx;
        top + (bottom - top) * sy
    };
    let mut data = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let (nx, ny) = ((x as f32 - half) / half, (y as f32 - half) / half);
            let r = nx.hypot(ny);
            let theta = ny.atan2(nx);
            let rim = 0.66 + 0.16 * noise(theta.cos() * 3.0 + 4.0, theta.sin() * 3.0 + 4.0, 1.0, 0x51) + 0.08 * noise(x as f32, y as f32, 9.0, 0x52);
            let edge = ((rim - r) / (rim * 0.45)).clamp(0.0, 1.0);
            let alpha = edge * edge * (3.0 - 2.0 * edge);
            let clods = 0.62 + 0.55 * noise(x as f32, y as f32, 6.0, 0x53) + 0.25 * noise(x as f32, y as f32, 2.5, 0x54);
            let wet = 1.0 - 0.25 * edge;
            let px = colour.map(|c| (c as f32 * clods * wet).clamp(0.0, 255.0) as u8);
            data.extend_from_slice(&[px[0], px[1], px[2], (alpha * DUG_ALPHA * 255.0) as u8]);
        }
    }
    Image::new(
        bevy::render::render_resource::Extent3d { width: size, height: size, depth_or_array_layers: 1 },
        bevy::render::render_resource::TextureDimension::D2,
        data,
        bevy::render::render_resource::TextureFormat::Rgba8UnormSrgb,
        bevy::asset::RenderAssetUsages::default(),
    )
}

pub(crate) fn windfall_spots(trunk: [f64; 2], seed: usize, soft: impl Fn([f64; 2]) -> bool) -> Vec<([f64; 2], f32)> {
    let cands: Vec<([f64; 2], f32)> = (0..WINDFALL_MAX as usize * WINDFALL_TRIES)
        .map(|k| {
            let h = hash64((seed as u64) << 8 | k as u64);
            let ang = (h >> 40) as f64 / 16_777_216.0 * std::f64::consts::TAU;
            let r = WINDFALL_R[0] + (WINDFALL_R[1] - WINDFALL_R[0]) * ((h >> 16) & 0xff_ffff) as f64 / 16_777_216.0;
            ([trunk[0] + ang.cos() * r, trunk[1] + ang.sin() * r], (h & 0xffff) as f32 / 65_536.0 * std::f32::consts::TAU)
        })
        .collect();
    let (mut on_grass, paved): (Vec<_>, Vec<_>) = cands.into_iter().partition(|(p, _)| soft(*p));
    on_grass.extend(paved);
    on_grass.truncate(WINDFALL_MAX as usize);
    on_grass
}

const WINDFALL_MAX: u32 = 4;
const WINDFALL_TRIES: usize = 6;
const WINDFALL_R: [f64; 2] = [0.6, 1.6];
const WINDFALL_SCALE: f32 = 2.0;
const SOFT_GROUND: [&str; 8] = ["grass", "turf", "bare", "dirt", "earth", "soil", "mulch", "scrub"];
const DUG_TEX_PX: u32 = 128;
const DUG_ALPHA: f32 = 0.96;

#[derive(Default)]
pub struct ThingsCache {
    seen_gen: u64,
    watch: Option<ThingWatch>,
    last: Option<(u64, [i64; 2])>,
}

pub(crate) fn stash_item_scale(extent: f32, elevated: bool, count: u32) -> f32 {
    let tier_scale = match count {
        1 => 0.85f32,
        2..=3 => 1.0,
        4..=6 => 1.12,
        _ => 1.15,
    };
    let target_m = if elevated { 0.085 } else { 0.105 } * tier_scale;
    target_m / extent.max(1e-4)
}

#[allow(clippy::too_many_arguments)]
pub fn things(
    mut commands: Commands,
    play: Res<Play>,
    view: Res<View>,
    time: Res<Time<Real>>,
    defs: Res<Defs>,
    conditions: Res<Conditions>,
    table: Res<Table>,
    mut lib: ResMut<ModelLibrary>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<World>>,
    mut decals: ResMut<Assets<StandardMaterial>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut shown: ResMut<Shown>,
    world_gen: Res<crate::WorldGen>,
    mut cache: Local<ThingsCache>,
) {
    if cache.seen_gen != world_gen.0 {
        *cache = ThingsCache { seen_gen: world_gen.0, ..default() };
    }
    let ThingsCache { ref mut watch, ref mut last, .. } = *cache;
    let cam = [view.cam.x, view.cam.y];
    let key = (play.rec.sim.clock.tick, [cam[0].floor() as i64, cam[1].floor() as i64]);
    if *last == Some(key) {
        return;
    }
    *last = Some(key);
    let sim = &play.rec.sim;
    let map = &sim.map;
    let watch = watch.get_or_insert_with(|| ThingWatch::build(sim, &defs));
    let shown = &mut *shown;
    let place = shown.place_cached(time.elapsed_secs_f64(), &conditions, map, &defs.light);
    let spawn2 = THING_SPAWN_M * THING_SPAWN_M;
    let keep2 = THING_KEEP_M * THING_KEEP_M;
    let thing_range = VisibilityRange { start_margin: 0.0..0.0, end_margin: 115.0..140.0, use_aabb: false };
    let grid = shown.terrain_grid(map).cloned();
    shown.ensure_surfaces(map);

    shown.things.retain(|n, (_, ents)| {
        let keep = sim.things.get(*n).is_some_and(|st| {
            st.active && {
                let (dx, dy) = (st.p[0] - cam[0], st.p[1] - cam[1]);
                dx * dx + dy * dy <= keep2
            }
        });
        if !keep {
            for e in ents.drain(..) {
                commands.entity(e).despawn();
            }
        }
        keep
    });

    let inv = 1.0 / watch.cell;
    let rad = (THING_SPAWN_M * inv).ceil() as i64;
    let cx = (cam[0] * inv).floor() as i64;
    let cy = (cam[1] * inv).floor() as i64;
    for gy in (cy - rad)..=(cy + rad) {
        for gx in (cx - rad)..=(cx + rad) {
            let Some(bucket) = watch.grid.get(&(gx, gy)) else { continue };
            for &wi in bucket {
                let (n, prop, ref row, ref fallen) = watch.items[wi];
                let Some(state) = sim.things.get(n) else { continue };
                let (dx, dy) = (state.p[0] - cam[0], state.p[1] - cam[1]);
                if dx * dx + dy * dy > spawn2 {
                    continue;
                }
                let dug_cm = state.dug.map(|q| [(q[0] * 100.0).round() as i64, (q[1] * 100.0).round() as i64]);
                let lying = if fallen.is_some() { state.food.min(WINDFALL_MAX) } else { 0 };
                let now = (state.lid > 0, state.tipped, dug_cm, lying);
                if shown.things.get(&n).is_some_and(|(st, _)| *st == now) {
                    continue;
                }
                if let Some((_, mut old)) = shown.things.remove(&n) {
                    for e in old.drain(..) {
                        commands.entity(e).despawn();
                    }
                }
                let placed = if let Some(i) = prop {
                    let Some(p) = map.props.get(i) else { continue };
                    let Some(gk) = thing_glb_key(&p.kind, now.0, Some(p)) else { continue };
                    Some((gk, p.p, p.yaw))
                } else if let Some(r) = row.as_deref() {
                    let Some(gk) = thing_glb_key(r, now.0, None) else { continue };
                    let facing = sim.layer.things.get(n).and_then(|t| t.facing).unwrap_or([0.0, 1.0]);
                    Some((gk, state.p, facing[0].atan2(facing[1])))
                } else {
                    None
                };
                let mut ents: Vec<Entity> = Vec::new();
                if let Some((glb_key, pos, yaw)) = placed {
                    let Some(model) = lib.get_or_load(glb_key, &table, &defs, &conditions.weather, place, &mut images, &mut meshes, &mut materials) else {
                        continue;
                    };
                    let size = model.bounds_max - model.bounds_min;
                    let z = grid.as_ref().map_or(0.0, |g| g.at(pos)) + shown.surface_lift(pos);
                    let (rot, lift) = if now.1 {
                        (Quat::from_rotation_y(-yaw as f32) * Quat::from_rotation_x(std::f32::consts::FRAC_PI_2), (size.z * 0.5).max(0.08) as f64)
                    } else {
                        (Quat::from_rotation_y(-yaw as f32), 0.0)
                    };
                    let xform = Transform::from_translation(to_bevy([pos[0], pos[1], z + lift])).with_rotation(rot);
                    ents.extend(model.parts.iter().map(|part| {
                        commands
                            .spawn((
                                Mesh3d(part.mesh.clone()),
                                MeshMaterial3d(part.mat.clone()),
                                xform,
                                thing_range.clone(),
                                DespawnOnExit(crate::AppState::Playing),
                            ))
                            .id()
                    }));
                }
                if let Some(model) = fallen.as_deref().filter(|_| lying > 0).and_then(|k| lib.get_or_load(k, &table, &defs, &conditions.weather, place, &mut images, &mut meshes, &mut materials)) {
                    let soft = |q: [f64; 2]| SOFT_GROUND.contains(&sim.senses.surfaces.at(q));
                    for (k, (spot, spin)) in windfall_spots(state.p, n, soft).into_iter().take(lying as usize).enumerate() {
                        let z = grid.as_ref().map_or(sim.solids.ground(spot), |g| g.at(spot)) + shown.surface_lift(spot) - model.bounds_min.y as f64 * WINDFALL_SCALE as f64;
                        let tilt = Quat::from_rotation_y(spin) * Quat::from_rotation_x(0.3 + k as f32 * 0.4);
                        let xform = Transform::from_translation(to_bevy([spot[0], spot[1], z])).with_rotation(tilt).with_scale(Vec3::splat(WINDFALL_SCALE));
                        ents.extend(model.parts.iter().map(|part| {
                            commands
                                .spawn((Mesh3d(part.mesh.clone()), MeshMaterial3d(part.mat.clone()), xform, thing_range.clone(), DespawnOnExit(crate::AppState::Playing)))
                                .id()
                        }));
                    }
                }
                if let Some(at) = state.dug {
                    if shown.dug_patch.is_none() {
                        let side = (defs.play.dug_soil_r * 2.0) as f32;
                        let mesh = meshes.add(Plane3d::default().mesh().size(side, side));
                        let texture = images.add(dug_patch_image(defs.play.dug_soil));
                        let material = decals.add(StandardMaterial {
                            base_color_texture: Some(texture),
                            alpha_mode: AlphaMode::Blend,
                            perceptual_roughness: 0.97,
                            reflectance: 0.2,
                            depth_bias: 4.0,
                            ..default()
                        });
                        shown.dug_patch = Some((mesh, material));
                    }
                    if let Some((mesh, mat)) = shown.dug_patch.clone() {
                        let z = grid.as_ref().map_or(sim.solids.ground(at), |g| g.at(at)) + shown.surface_lift(at) + 0.012;
                        let spin = (hash64(n as u64) >> 40) as f32 / 16_777_216.0 * std::f32::consts::TAU;
                        ents.push(
                            commands
                                .spawn((
                                    Mesh3d(mesh),
                                    MeshMaterial3d(mat),
                                    Transform::from_translation(to_bevy([at[0], at[1], z])).with_rotation(Quat::from_rotation_y(spin)),
                                    thing_range.clone(),
                                    DespawnOnExit(crate::AppState::Playing),
                                ))
                                .id(),
                        );
                    }
                }
                shown.things.insert(n, (now, ents));
            }
        }
    }

    let seat_stash: Vec<u32> = (0..sim.layer.dens.len())
        .map(|di| {
            let mut total = sim.den_stash.get(di).copied().unwrap_or(0);
            for (k, kg) in sim.layer.kingdoms.iter().enumerate() {
                if kg.seat == Some(di) {
                    total += sim.kingdoms.get(k).map_or(0, |s| s.stash);
                }
            }
            total
        })
        .collect();
    shown.den_stash_piles.retain(|&di, (_, ents)| {
        let keep = sim.layer.dens.get(di).is_some_and(|den| {
            let sp = sim.den_spot(di).unwrap_or(den.p);
            let (dx, dy) = (sp[0] - cam[0], sp[1] - cam[1]);
            dx * dx + dy * dy <= keep2 && seat_stash.get(di).copied().unwrap_or(0) > 0
        });
        if !keep {
            for e in ents.drain(..) {
                commands.entity(e).despawn();
            }
        }
        keep
    });
    for (di, den) in sim.layer.dens.iter().enumerate() {
        let count = seat_stash[di];
        if count == 0 {
            continue;
        }
        let sp = sim.den_spot(di).unwrap_or(den.p);
        let (dx, dy) = (sp[0] - cam[0], sp[1] - cam[1]);
        if dx * dx + dy * dy > spawn2 {
            continue;
        }
        if shown.den_stash_piles.get(&di).is_some_and(|(n, _)| *n == count) {
            continue;
        }
        if let Some((_, mut old)) = shown.den_stash_piles.remove(&di) {
            for e in old.drain(..) {
                commands.entity(e).despawn();
            }
        }
        let food_loaded = lib
            .get_or_load("props/cargo_food", &table, &defs, &conditions.weather, place, &mut images, &mut meshes, &mut materials)
            .map(|m| (m.bounds_min.y, (m.bounds_max - m.bounds_min).max_element().max(1e-4), m.parts.iter().map(|p| (p.mesh.clone(), p.mat.clone())).collect::<Vec<_>>()));
        let apple_loaded = lib
            .get_or_load("props/apple", &table, &defs, &conditions.weather, place, &mut images, &mut meshes, &mut materials)
            .map(|m| (m.bounds_min.y, (m.bounds_max - m.bounds_min).max_element().max(1e-4), m.parts.iter().map(|p| (p.mesh.clone(), p.mat.clone())).collect::<Vec<_>>()));
        let fl = den.facing[0].hypot(den.facing[1]);
        let f = if fl > 1e-4 { [den.facing[0] / fl, den.facing[1] / fl] } else { [0.0, 1.0] };
        let r = [-f[1], f[0]];
        let g_base = grid.as_ref().map_or(sim.solids.ground(sp), |g| g.at(sp)) + shown.surface_lift(sp);
        let elevated = den.z.is_finite() && den.z > g_base + 0.35;
        if !elevated && sim.solids.den_burrow(di).is_some_and(|db| !db.is_box) {
            continue;
        }
        let anchor = if elevated {
            [sp[0] + f[0] * 0.05, sp[1] + f[1] * 0.05]
        } else {
            [sp[0] + f[0] * 0.48, sp[1] + f[1] * 0.48]
        };
        let shown_n = count.min(8) as usize;
        let offsets: &[(f64, f64, f64)] = &[
            (0.0, 0.0, 0.0),
            (-0.14, 0.08, 0.0),
            (0.15, 0.07, 0.0),
            (-0.08, -0.11, 0.0),
            (0.10, -0.10, 0.0),
            (0.0, 0.02, 0.10),
            (-0.11, 0.01, 0.09),
            (0.11, 0.02, 0.09),
        ];
        let mut ents = Vec::new();
        for k in 0..shown_n {
            let Some((min_y, extent, ref parts)) = (if k % 2 == 0 { food_loaded.as_ref().or(apple_loaded.as_ref()) } else { apple_loaded.as_ref().or(food_loaded.as_ref()) }) else {
                continue;
            };
            let (ox, oy, oz) = offsets[k];
            let (sx, sy) = if elevated { (ox * 0.42, oy * 0.30) } else { (ox, oy) };
            let p = [anchor[0] + r[0] * sx + f[0] * sy, anchor[1] + r[1] * sx + f[1] * sy];
            let pz = if elevated {
                den.z + 0.055 + oz * 0.45
            } else {
                grid.as_ref().map_or(sim.solids.ground(p), |g| g.at(p)) + shown.surface_lift(p) + oz
            };
            let item_scale = stash_item_scale(*extent, elevated, count);
            let z = pz - *min_y as f64 * item_scale as f64;
            let spin = ((hash64((di as u64) << 12 | k as u64) >> 40) as f32 / 16_777_216.0) * std::f32::consts::TAU;
            let xform = Transform::from_translation(to_bevy([p[0], p[1], z]))
                .with_rotation(Quat::from_rotation_y(spin))
                .with_scale(Vec3::splat(item_scale));
            ents.extend(parts.iter().map(|(mesh, mat)| {
                commands
                    .spawn((
                        Mesh3d(mesh.clone()),
                        MeshMaterial3d(mat.clone()),
                        xform,
                        thing_range.clone(),
                        DespawnOnExit(crate::AppState::Playing),
                    ))
                    .id()
            }));
        }
        shown.den_stash_piles.insert(di, (count, ents));
    }
}

pub fn eye_inside_body(eye: Vec3, root: &Transform, bounds: (Vec3, Vec3), pad: f32) -> bool {
    let scale = root.scale.max_element().max(1e-4);
    let local = root.rotation.inverse() * (eye - root.translation) / scale;
    let pad = Vec3::splat(pad / scale);
    local.cmpge(bounds.0 - pad).all() && local.cmple(bounds.1 + pad).all()
}

#[allow(clippy::too_many_arguments)]
pub fn self_fade(
    play: Res<Play>,
    defs: Res<Defs>,
    shown: Res<Shown>,
    cams: Query<&Transform, (With<Camera3d>, Without<crate::ui::minimap::PlanCamera>)>,
    roots: Query<&Transform, Without<Camera3d>>,
    children: Query<&Children>,
    mut parts: Query<&mut Visibility, With<Mesh3d>>,
    mut hidden: Local<Vec<(Entity, Visibility)>>,
) {
    let sim = &play.rec.sim;
    let body = sim.player.and_then(|i| shown.bodies.get(&sim.agents[i].id));
    let inside = match (body, cams.iter().next()) {
        (Some(b), Some(cam)) => roots.get(b.root).is_ok_and(|rt| eye_inside_body(cam.translation, rt, (b.model.bounds_min, b.model.bounds_max), defs.camera.self_fade_pad_m as f32)),
        _ => false,
    };
    if !inside {
        for (e, was) in hidden.drain(..) {
            if let Ok(mut v) = parts.get_mut(e) {
                *v = was;
            }
        }
        return;
    }
    let Some(b) = body else { return };
    for e in children.iter_descendants(b.root) {
        let Ok(mut v) = parts.get_mut(e) else { continue };
        if *v != Visibility::Hidden {
            hidden.push((e, *v));
            *v = Visibility::Hidden;
        }
    }
}

#[cfg(test)]
mod self_fade_tests {
    use super::eye_inside_body;
    use bevy::prelude::*;

    #[test]
    fn the_eye_inside_the_turned_and_scaled_badger_counts_as_inside() {
        let bounds = (Vec3::new(-0.5, 0.0, -0.18), Vec3::new(0.37, 0.43, 0.17));
        let root = Transform::from_translation(Vec3::new(10.0, 2.0, -4.0)).with_rotation(Quat::from_rotation_y(1.2)).with_scale(Vec3::splat(0.9));
        let rump = root.transform_point(Vec3::new(-0.45, 0.2, 0.0));
        assert!(eye_inside_body(rump, &root, bounds, 0.08));
        let behind = root.transform_point(Vec3::new(-0.5 - 0.06 / 0.9, 0.2, 0.0));
        assert!(eye_inside_body(behind, &root, bounds, 0.08), "the pad reaches just past the tail");
        let clear = root.transform_point(Vec3::new(-0.5 - 0.2 / 0.9, 0.2, 0.0));
        assert!(!eye_inside_body(clear, &root, bounds, 0.08));
        let above = root.transform_point(Vec3::new(0.0, 0.43 + 0.2 / 0.9, 0.0));
        assert!(!eye_inside_body(above, &root, bounds, 0.08));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn social_poses_preserve_locomotion_and_animal_clips() {
        for action in ["greet", "chat", "look", "phone", "water", "rake"] {
            assert_eq!(social_clip("idle", action, true), action);
            assert_eq!(social_clip("idle", action, false), if action == "greet" { "greet" } else { "idle" });
            for clip in ["walk", "run", "crouch", "jump", "climb"] {
                assert_eq!(social_clip(clip, action, true), clip);
            }
        }
    }

    #[test]
    fn blink_timing_is_independent_of_stride_and_actor_specific() {
        let track = |seed| (0..600).map(|tick| blink_scale(seed, tick as f64 / 100.0)).collect::<Vec<_>>();
        let one = track(11);
        assert_eq!(one, track(11));
        assert_ne!(one, track(12));
        assert!(one.iter().any(|&scale| scale < 0.03));
        assert!(one.iter().filter(|&&scale| scale == 1.0).count() > 530);
    }

    #[test]
    fn jump_pose_tracks_the_arc_and_holds_through_long_falls() {
        use sim::body::Mode;
        for (velocity, phase) in [(5.0, 0.0), (2.0, 0.25), (0.0, 0.5), (-2.0, 0.75), (-12.0, 1.0)] {
            assert_eq!(jump_progress(Mode::Air, velocity, 4.0), phase);
        }
        let vault = Mode::Vault { from: [0.0; 2], to: [1.0; 2], from_z: 0.0, to_z: 0.5, t: 0.68, dur: 0.4, solid: 0 };
        assert_eq!(jump_progress(vault, 0.0, 4.0), 0.68);
    }

    #[test]
    fn stride_distance_tracks_motion_including_reverse_blocked_and_paused_frames() {
        let from = ([1.0, 2.0, 0.0], 0.0);
        let to = ([1.4, 2.0, 0.25], 0.0);
        for count in [1, 3, 10, 24] {
            let mut prev = from.0;
            let mut distance = 0.0;
            for step in 1..=count {
                let (p, yaw) = lerp_pose(from, to, step as f64 / count as f64);
                distance += travel_distance(prev, p, yaw, 0.1 / count as f32);
                prev = p;
            }
            assert!((distance - 0.4).abs() < 1e-5);
        }
        assert_eq!(travel_distance(from.0, from.0, 0.0, 0.1), 0.0);
        assert_eq!(travel_distance(from.0, to.0, 0.0, 0.0), 0.0);
        assert_eq!(travel_distance(from.0, [30.0; 3], 0.0, 0.1), 0.0);
        assert!(travel_distance(to.0, from.0, 0.0, 0.1) < 0.0);
    }

    #[test]
    fn clip_selection_covers_modes_poses_and_gaits() {
        assert_eq!(choose_clip_and_rate("fly", "run", 6.0, "", 1.0, 3.0).0, "fly");
        assert_eq!(choose_clip_and_rate("swim", "walk", 1.0, "", 1.0, 3.0).0, "swim");
        assert_eq!(choose_clip_and_rate("climb", "walk", 0.9, "", 1.0, 3.0).0, "climb");
        assert_eq!(choose_clip_and_rate("climb_down", "walk", 0.9, "", 1.0, 3.0).0, "climb_down");
        assert_eq!(choose_clip_and_rate("climb", "still", 0.0, "", 1.0, 3.0).1, 0.0);
        assert_eq!(choose_clip_and_rate("air", "run", 3.0, "", 1.0, 3.0).0, "jump");
        assert_eq!(choose_clip_and_rate("vault", "run", 3.0, "", 1.0, 3.0).0, "jump");
        assert_eq!(choose_clip_and_rate("ground", "still", 0.0, "sleep", 1.0, 3.0).0, "sleep");
        assert_eq!(choose_clip_and_rate("ground", "still", 0.0, "eat", 1.0, 3.0).0, "eat");
        assert_eq!(choose_clip_and_rate("ground", "still", 0.0, "sit", 1.0, 3.0).0, "sit");
        assert_eq!(choose_clip_and_rate("ground", "still", 0.0, "hiss", 1.0, 3.0).0, "warn");
        assert_eq!(choose_clip_and_rate("ground", "still", 0.0, "warn", 1.0, 3.0).0, "warn");
        assert_eq!(choose_clip_and_rate("ground", "still", 0.0, "greet", 1.0, 3.0).0, "idle");
        assert_eq!(choose_clip_and_rate("ground", "still", 0.0, "stand", 1.0, 3.0).0, "idle");
        assert_eq!(choose_clip_and_rate("ground", "still", 0.0, "curl", 1.0, 3.0).0, "curl");
        assert_eq!(choose_clip_and_rate("ground", "still", 0.0, "play_dead", 1.0, 3.0).0, "play_dead");
        assert_eq!(choose_clip_and_rate("ground", "still", 0.0, "spray", 1.0, 3.0).0, "spray");
        assert_eq!(choose_clip_and_rate("ground", "still", 0.0, "perch", 1.0, 3.0).0, "perch");
        assert_eq!(choose_clip_and_rate("ground", "still", 0.0, "lie", 1.0, 3.0).0, "sleep");
        assert_eq!(choose_clip_and_rate("ground", "still", 0.0, "attack", 1.0, 3.0).0, "attack");
        assert_eq!(choose_clip_and_rate("ground", "still", 0.0, "hit", 1.0, 3.0).0, "hit");
        assert_eq!(choose_clip_and_rate("ground", "sneak", 0.5, "", 1.2, 4.0).0, "crouch");
        assert_eq!(choose_clip_and_rate("ground", "walk", 1.0, "", 1.2, 4.0).0, "walk");
        assert_eq!(choose_clip_and_rate("ground", "run", 4.0, "", 1.2, 4.0).0, "run");
        assert_eq!(choose_clip_and_rate("ground", "still", 0.0, "", 1.2, 4.0).0, "idle");
        assert_eq!(choose_clip_and_rate_ex("ground", "still", 0.0, "stand", true, 1.0, 4.0, 0.3, 0.8), ("crouch", 0.0));
        assert_eq!(held_stalk("crouch", 0.0, true), ("idle", 1.0));
        assert_eq!(held_stalk("crouch", 0.0, false), ("crouch", 0.0));
        assert_eq!(held_stalk("crouch", 0.8, true), ("crouch", 0.8));
        assert_eq!(choose_clip_and_rate_ex("ground", "walk", 0.9, "", false, 1.0, 4.0, 0.2, 0.6).0, "walk");
    }

    #[test]
    fn climb_orientation_faces_wall_and_hugs_surface() {
        let (pos_up, rot_up) = climb_transform([0.0, 0.0, 2.0], [-1.0, 0.0], true, 0.2, false);
        let head_up = rot_up * Vec3::X;
        let back_up = rot_up * Vec3::Y;
        assert!(head_up.y > 0.95, "head should point up: {head_up:?}");
        assert!(back_up.x < -0.95, "back should face outward (-X): {back_up:?}");
        assert!(pos_up.x < -0.005, "body should stay cleanly outside +X wall along outward -X normal: {pos_up:?}");

        let (pos_dn, rot_dn) = climb_transform([0.0, 0.0, 2.0], [-1.0, 0.0], false, 0.2, false);
        let head_dn = rot_dn * Vec3::X;
        let back_dn = rot_dn * Vec3::Y;
        assert!(head_dn.y < -0.95, "head should point down: {head_dn:?}");
        assert!(back_dn.x < -0.95, "back should still face outward (-X) descending: {back_dn:?}");
        assert!(pos_dn.x < -0.005, "body should stay cleanly outside +X wall descending: {pos_dn:?}");
    }

    #[test]
    fn ground_slope_alignment_tilts_uphill_and_banked() {
        let (pitch, roll) = ground_slope_angles(1.2, 1.0, 1.1, 1.0, 0.5, 0.25);
        assert!(pitch > 0.15 && pitch < 0.25);
        assert!(roll > 0.15 && roll < 0.25);
        let rot = Quat::from_rotation_z(pitch) * Quat::from_rotation_x(-roll);
        assert!((rot * Vec3::X).y > 0.15);
        assert!((rot * Vec3::Z).y > 0.15);
    }

    #[test]
    fn diagonal_grade_has_both_axes_tangent_to_the_ground() {
        let (pitch, roll) = ground_slope_angles(0.31, -0.31, -0.12, 0.12, 0.5, 0.25);
        let rot = Quat::from_rotation_z(pitch) * Quat::from_rotation_x(-roll);
        let normal = Vec3::new(-0.62, 1.0, 0.48).normalize();
        assert!((rot * Vec3::Y).distance(normal) < 0.0001);
    }

    fn check_mammal_face(model: &LoadedSkinnedModel, species: &str) {
        let mut pose = Vec::new();
        let lids = ["upper_lid_l", "upper_lid_r", "lower_lid_l", "lower_lid_r"]
            .map(|name| model.joints.iter().position(|j| j.name == name).unwrap());
        for (clip, time, closed) in [("idle", 0.0, false), ("idle", 3.312, true), ("idle", 3.6, false), ("sleep", 1.0, true)] {
            model.sample_pose(model.clip(clip).unwrap(), time, &mut pose);
            for i in lids {
                let angle = pose[i].rotation.angle_between(Quat::IDENTITY);
                assert!(if closed { angle > 0.46 } else { angle < 0.01 }, "{species} {clip} {time} {angle}");
                assert_eq!(pose[i].scale, Vec3::ONE);
            }
            if closed {
                for side in 0..2 {
                    let upper = pose[lids[side]].rotation.to_scaled_axis();
                    let lower = pose[lids[side + 2]].rotation.to_scaled_axis();
                    assert!(upper.dot(lower) < 0.0);
                }
            }
        }
        let [nose, left, right] = ["nose", "whiskers_l", "whiskers_r"]
            .map(|name| model.joints.iter().position(|j| j.name == name).unwrap());
        let sniff = model.clip("sniff").unwrap();
        model.sample_pose(sniff, 0.0, &mut pose);
        let start = pose.clone();
        let mut excursion = Vec3::ZERO;
        for frame in 1..48 {
            model.sample_pose(sniff, model.clips[sniff].duration * frame as f32 / 48.0, &mut pose);
            excursion = excursion.max(Vec3::new(
                pose[nose].translation.distance(start[nose].translation),
                pose[left].rotation.angle_between(start[left].rotation),
                pose[right].rotation.angle_between(start[right].rotation),
            ));
        }
        assert!(excursion.x > 0.0001 && excursion.y > 0.045 && excursion.z > 0.045, "{species} {excursion:?}");
    }

    fn check_mammal_contact(model: &LoadedSkinnedModel, species: &str) {
        let feet = ["fore_paw_l", "fore_paw_r", "hind_foot_l", "hind_foot_r"]
            .map(|name| model.joints.iter().position(|j| j.name == name).unwrap());
        let mut pose = Vec::new();
        let world = |pose: &[Transform], index: usize| {
            let mut v = Vec3::ZERO;
            let mut node = Some(index);
            while let Some(i) = node {
                v = pose[i].transform_point(v);
                node = model.joints[i].parent;
            }
            v
        };
        let jump = model.clip("jump").unwrap();
        for (phase, direction) in [(0.0, 1.0), (0.999, -1.0)] {
            model.sample_pose(jump, model.clips[jump].duration * phase, &mut pose);
            let front = world(&pose, feet[0]);
            let rear = world(&pose, feet[2]);
            assert!(direction * (front.y - rear.y) > 0.002, "{species} jump paw order at {phase}");
        }
        for action in ["sniff", "drink", "dig"] {
            assert_eq!(animal_action(model, "eat", action), action);
            assert_eq!(animal_action(model, "jump", action), "jump");
        }
        assert_eq!(animal_action(model, "eat", "forage"), "sniff");
        if species == "virginia_opossum" {
            assert_ne!(model.clip("play_dead"), model.clip("sleep"));
            assert_eq!(animal_action(model, "eat", "groom"), "eat");
        }
        if matches!(species, "brown_rat" | "virginia_opossum") {
            let joint = |name| model.joints.iter().position(|j| j.name == name).unwrap();
            let tail = joint("tail_h");
            let whiskers = joint("whiskers_l");
            let mut motion = 0.0f32;
            let clip = model.clip("sniff").unwrap();
            for step in 0..64 {
                model.sample_pose(clip, model.clips[clip].duration * step as f32 / 64.0, &mut pose);
                let tip = world(&pose, tail);
                assert!((0.0..0.016).contains(&tip.y), "{species} floating tail {tip:?}");
                motion = motion.max(pose[whiskers].rotation.angle_between(Quat::IDENTITY));
            }
            assert!(motion > 0.22, "{species} whisker sweep");
        }
        if species.ends_with("_squirrel") {
            let mut turn = TailTurn::new(model, species).unwrap();
            let first = turn.joints[0];
            let tip = turn.joints[6];
            model.sample_pose(model.clip("idle").unwrap(), 0.0, &mut pose);
            let resting = world(&pose, tip) - world(&pose, first);
            model.sample_pose(model.clip("run").unwrap(), 0.0, &mut pose);
            let extended = world(&pose, tip) - world(&pose, first);
            assert!(extended.x < resting.x - 0.07 && resting.y > extended.y + 0.04, "{species}: {extended:?} {resting:?}");
            let straight = pose.clone();
            for _ in 0..15 {
                turn.step(0.05, 1.0 / 60.0);
            }
            turn.apply(&mut pose);
            assert!(world(&pose, tip).distance(world(&straight, tip)) > 0.015);
            for _ in 0..100 {
                turn.step(0.0, 1.0 / 60.0);
            }
            pose.clone_from(&straight);
            turn.apply(&mut pose);
            assert!(world(&pose, tip).distance(world(&straight, tip)) < 0.001);
        }
        if species.ends_with("_squirrel") || species == "brown_rat" {
            assert_eq!(animal_action(model, "eat", "groom"), "groom");
            let mouth = model.joints.iter().position(|j| j.name == "mouth").unwrap();
            let clip = model.clip("eat").unwrap();
            for step in 0..32 {
                model.sample_pose(clip, model.clips[clip].duration * step as f32 / 32.0, &mut pose);
                for &paw in &feet[..2] {
                    assert!(world(&pose, paw).distance(world(&pose, mouth)) < 0.04, "{species} feeding reach");
                }
            }
        }
        let pad = feet.map(|i| model.joints[i].inverse_bind.inverse().w_axis.y);
        let (pitch, roll) = ground_slope_angles(0.31, -0.31, -0.12, 0.12, 0.5, 0.25);
        let root = Transform::from_rotation(Quat::from_rotation_z(pitch) * Quat::from_rotation_x(-roll));
        let normal = Vec3::new(-0.62, 1.0, 0.48).normalize();
        let ground = |p: [f64; 2]| 0.62 * p[0] + 0.48 * p[1];
        model.sample_pose(model.clip("idle").unwrap(), 0.0, &mut pose);
        let mut footing = crate::play::footing::Footing::new(model);
        footing.fit(model, &mut pose, root, "idle", ground);
        for (i, foot) in feet.iter().copied().enumerate() {
            let distance = root.transform_point(world(&pose, foot)).dot(normal);
            assert!((distance - pad[i]).abs() < 0.004, "{species} leg {i} on bank {distance}");
        }
        for gait in ["idle", "eat", "sniff", "dig", "drink", "walk", "run", "crouch"] {
            let clip = model.clip(gait).unwrap();
            let mut low = [f32::INFINITY; 4];
            let mut high = [f32::NEG_INFINITY; 4];
            for frame in 0..64 {
                model.sample_pose(clip, model.clips[clip].duration * frame as f32 / 64.0, &mut pose);
                let mut lowest = f32::INFINITY;
                for (leg, foot) in feet.iter().copied().enumerate() {
                    let clearance = world(&pose, foot).y - pad[leg];
                    lowest = lowest.min(clearance);
                    low[leg] = low[leg].min(clearance);
                    high[leg] = high[leg].max(clearance);
                }
                if gait != "run" {
                    assert!(lowest.abs() < 0.004, "{species} {gait} {frame} paw height {lowest}");
                }
            }
            if matches!(gait, "walk" | "run" | "crouch") {
                for i in 0..4 {
                    assert!(low[i].abs() < 0.004 && high[i] - low[i] > 0.005, "{species} {gait} leg {i} range {low:?} {high:?}");
                }
            }
        }
    }

    fn check_foot_contact(model: &LoadedSkinnedModel) {
        let index = model.clip("walk").unwrap();
        let duration = model.clips[index].duration;
        let speed = authored_stride_unit_speed(model, "walk").unwrap() as f32;
        let foot = model.joints.iter().position(|j| j.name == "foot_l").unwrap();
        let ankle = |pose: &[Transform], root: Transform| {
            let mut point = Vec3::ZERO;
            let mut node = Some(foot);
            while let Some(i) = node {
                point = pose[i].transform_point(point);
                node = model.joints[i].parent;
            }
            root.transform_point(point)
        };
        let mut pose = Vec::new();
        for grade in [-0.24, 0.0, 0.24] {
            let mut footing = crate::play::footing::Footing::new(model);
            let mut first = None;
            let mut peak_slip = 0.0_f32;
            let mut peak_height_error = 0.0_f32;
            for frame in 0..=27 {
                let t = duration * frame as f32 / 50.0;
                let x = t * speed;
                let root = Transform::from_xyz(x, grade * x, 0.0);
                model.sample_pose(index, t, &mut pose);
                let clearance = ankle(&pose, Transform::IDENTITY).y;
                footing.fit(model, &mut pose, root, "walk", |p| p[0] * grade as f64);
                let planted = ankle(&pose, root);
                peak_slip = peak_slip.max(planted.distance(*first.get_or_insert(planted)));
                peak_height_error = peak_height_error.max((planted.y - grade * planted.x - clearance).abs());
            }
            assert!(peak_slip < 0.012, "grade {grade}, ankle movement {peak_slip} m");
            assert!(peak_height_error < 0.006, "grade {grade}, ankle clearance error {peak_height_error} m");
        }
    }

    fn check_standing_actions(model: &LoadedSkinnedModel) {
        let joint = |name| model.joints.iter().position(|j| j.name == name).unwrap();
        let feet = [joint("foot_l"), joint("foot_r")];
        let world = |pose: &[Transform], id: usize| {
            let mut point = Vec3::ZERO;
            let mut current = Some(id);
            while let Some(j) = current {
                point = pose[j].transform_point(point);
                current = model.joints[j].parent;
            }
            point
        };
        let mut pose = Vec::new();
        let motion = HumanMotion::new(model, 42).unwrap();
        for action in ["idle", "greet", "chat", "look", "rake", "phone", "water"] {
            let index = model.clip(action).unwrap();
            let mut footing = crate::play::footing::Footing::new(model);
            let terrain = |p: [f64; 2]| p[0] * 0.20 - p[1] * 0.10;
            let mut planted = [None; 2];
            let mut high = 0.0_f32;
            let mut low = f32::MAX;
            let mut mouth = 0.0_f32;
            for frame in 0..120 {
                let t = model.clips[index].duration * frame as f32 / 120.0;
                model.sample_pose(index, t, &mut pose);
                motion.apply(&mut pose, t as f64, HumanMotion::amount(action));
                let flat = feet.map(|id| world(&pose, id));
                footing.fit(model, &mut pose, Transform::IDENTITY, action, terrain);
                for (side, id) in feet.iter().copied().enumerate() {
                    let p = world(&pose, id);
                    let lift = terrain([p.x as f64, -p.z as f64]) as f32;
                    assert!((p.y - lift - flat[side].y).abs() < 0.001, "{action} slope");
                    assert!(p.distance(*planted[side].get_or_insert(p)) < 0.001, "{action} foot slip");
                }
                let y = world(&pose, joint("grip_r")).y;
                high = high.max(y);
                low = low.min(y);
                let jaw = joint("jaw");
                mouth = mouth.max(pose[jaw].rotation.angle_between(model.joints[jaw].rest.rotation));
            }
            if action == "greet" {
                assert!(high > 1.5 && low < 0.85);
            } else if action == "chat" {
                assert!(high - low > 0.28 && mouth > 0.05);
            }
        }
    }

    fn check_animal_attention(model: &LoadedSkinnedModel, stalk: &super::super::attention::Stalk) {
        let mut motion = AnimalMotion::new(model, 7).expect("quadruped attention layer");
        let world = |pose: &[Transform], id: usize| {
            let mut point = Vec3::ZERO;
            let mut current = Some(id);
            while let Some(j) = current {
                point = pose[j].transform_point(point);
                current = model.joints[j].parent;
            }
            point
        };
        let feet: Vec<usize> = model.joints.iter().enumerate().filter(|(_, j)| j.name.contains("paw_") || j.name.contains("foot_")).map(|(i, _)| i).collect();
        let root = model.joints.iter().position(|j| j.name == "root").unwrap();
        let head = model.joints.iter().position(|j| j.name == "head").unwrap();
        let rest_y = model.joints[root].inverse_bind.inverse().w_axis.y;
        for clip in ["idle", "crouch"] {
            let mut pose = Vec::new();
            model.sample_pose(model.clip(clip).unwrap(), 0.3, &mut pose);
            let before: Vec<Vec3> = feet.iter().map(|&f| world(&pose, f)).collect();
            motion.stalk(model, &mut pose, 1.0, stalk);
            assert!((pose[root].translation.y - rest_y * (1.0 - stalk.drop)).abs() < 0.004, "{clip} body drops to the stalk height");
            for (&f, b) in feet.iter().zip(&before) {
                let slip = world(&pose, f).distance(*b);
                assert!(slip < 0.003, "{clip} {} stays planted while the body sinks, slipped {slip:.4} m of a {rest_y:.3} m tall animal", model.joints[f].name);
            }
            let still = pose.clone();
            motion.apply(&mut pose, 2.0, 1.0, Vec2::new(0.8, 0.1), false, 0.0, 0.0);
            assert!(pose[head].rotation.angle_between(still[head].rotation) > 0.2, "{clip} head turns toward a look target");
        }
        if let (Some(tail), Some(clip)) = (model.joints.iter().rposition(|j| j.name.starts_with("tail")), model.clip("dig").or_else(|| model.clip("eat"))) {
            let base = model.joints.iter().position(|j| j.name == "tail_a").unwrap();
            let mut pose = Vec::new();
            model.sample_pose(clip, 0.4, &mut pose);
            let raised = world(&pose, tail) - world(&pose, base);
            motion.lay_tail(model, &mut pose, 1.0);
            let laid = world(&pose, tail) - world(&pose, base);
            assert!(laid.x < -0.85 * laid.length() && laid.y < 0.3 * laid.length(), "tail lies back and low while digging: {raised} -> {laid}");
        }
        if model.clip_index.contains_key("dig") {
            assert_eq!(animal_action(model, "eat", "dig"), "dig");
        }
        if model.clip_index.contains_key("sniff") {
            assert_eq!(animal_action(model, "eat", "sniff"), "sniff");
        }
    }

    fn check_bristle(model: &LoadedSkinnedModel, stem: &str, bristle: &super::super::attention::Bristle) {
        let motion = AnimalMotion::new(model, 7).unwrap_or_else(|| panic!("{stem} quadruped attention layer"));
        let world = |pose: &[Transform], id: usize| {
            let mut point = Vec3::ZERO;
            let mut current = Some(id);
            while let Some(j) = current {
                point = pose[j].transform_point(point);
                current = model.joints[j].parent;
            }
            point
        };
        let joint = |name: &str| model.joints.iter().position(|j| j.name == name).unwrap_or_else(|| panic!("{stem} has no {name}"));
        let (shoulders, ears, chest, head, snout) = ((joint("fore_upper_l"), joint("fore_upper_r")), (joint("ear_l"), joint("ear_r")), joint("chest"), joint("head"), joint("mouth"));
        let feet: Vec<usize> = model.joints.iter().enumerate().filter(|(_, j)| j.name.contains("paw_") || j.name.contains("foot_")).map(|(i, _)| i).collect();
        let mut calm = Vec::new();
        model.sample_pose(model.clip("warn").unwrap_or_else(|| panic!("{stem} has no warn clip")), 0.3, &mut calm);
        let mut puffed = calm.clone();
        motion.bristle(&mut puffed, 1.0, bristle);
        let span = |pose: &[Transform], (l, r): (usize, usize)| world(pose, l).distance(world(pose, r));
        let wider = span(&puffed, shoulders) / span(&calm, shoulders);
        assert!(wider > 1.0 + 0.6 * (bristle.wide - 1.0), "{stem} broadens across the shoulders: x{wider:.3}");
        let head_size = span(&puffed, ears) / span(&calm, ears);
        assert!((0.93..1.07).contains(&head_size), "{stem} head keeps its size: x{head_size:.3}");
        assert!(world(&puffed, chest).y > world(&calm, chest).y + 0.004, "{stem} back rises");
        let dip = |pose: &[Transform]| {
            let d = world(pose, snout) - world(pose, head);
            d.y / d.length()
        };
        assert!(dip(&puffed) < dip(&calm) - 0.08, "{stem} head lowers: {:.3} -> {:.3}", dip(&calm), dip(&puffed));
        let low = |pose: &[Transform]| feet.iter().map(|&f| world(pose, f).y).fold(f32::INFINITY, f32::min);
        assert!((low(&puffed) - low(&calm)).abs() < 0.02, "{stem} paws stay on the ground: {:.3} -> {:.3}", low(&calm), low(&puffed));
    }

    fn check_human_motion(model: &LoadedSkinnedModel) {
        let mut base = Vec::new();
        model.sample_pose(model.clip("idle").unwrap(), 0.0, &mut base);
        let a = HumanMotion::new(model, 14).unwrap();
        let b = HumanMotion::new(model, 25).unwrap();
        let sample = |actor: &HumanMotion, time, clip| {
            let mut pose = base.clone();
            actor.apply(&mut pose, time, HumanMotion::amount(clip));
            pose
        };
        assert_eq!(sample(&a, 1.2, "sleep"), base);
        assert_eq!(sample(&a, 1.2, "idle"), sample(&a, 1.2, "idle"));
        assert_ne!(sample(&a, 1.2, "idle")[a.head], sample(&b, 1.2, "idle")[b.head]);
        let mut last = sample(&a, 0.0, "idle");
        let mut turn = 0.0_f32;
        let mut glance = 0.0_f32;
        let [left, right] = a.irises.unwrap();
        for i in 1..=900 {
            let pose = sample(&a, i as f64 / 60.0, "idle");
            let l = pose[left].translation - base[left].translation;
            let r = pose[right].translation - base[right].translation;
            assert!((l.z - r.z).abs() < 1e-6 && (l.x + r.x).abs() < 1e-6);
            assert!(pose[left].translation.distance(last[left].translation) < 0.0012);
            glance = glance.max(l.z.abs());
            assert!(pose[a.head].rotation.angle_between(last[a.head].rotation) < 0.035);
            assert!(pose[a.chest].translation.distance(base[a.chest].translation) < 0.005);
            assert!(pose[a.eyelids].scale.y > 0.0 && pose[a.eyelids].scale.y <= 1.0);
            for (k, joint) in model.joints.iter().enumerate() {
                if joint.name.starts_with("foot") || joint.name == "root" {
                    assert_eq!(pose[k], base[k]);
                }
            }
            turn = turn.max(pose[a.head].rotation.angle_between(base[a.head].rotation));
            last = pose;
        }
        assert!((0.16..0.36).contains(&turn));
        assert!((0.001..0.0026).contains(&glance));
        let joint = |name| model.joints.iter().position(|j| j.name == name).unwrap();
        for (clip, name, axis, min, max) in [
            ("greet", "corner_l", Vec3::Y, 0.004, 0.007),
            ("greet", "brow_r", Vec3::Y, 0.003, 0.006),
            ("chat", "lips", Vec3::X, 0.002, 0.004),
            ("warn", "brow_l", Vec3::NEG_Y, 0.002, 0.004),
        ] {
            let idx = model.clip(clip).unwrap();
            let bone = joint(name);
            let mut peak = 0.0_f32;
            let mut pose = Vec::new();
            for frame in 0..=100 {
                model.sample_pose(idx, model.clips[idx].duration * frame as f32 / 100.0, &mut pose);
                let displacement = (pose[bone].translation - base[bone].translation).dot(axis);
                peak = peak.max(displacement);
                if frame == 0 || frame == 100 {
                    assert!(displacement.abs() < 1e-5);
                }
            }
            assert!((min..max).contains(&peak), "{clip} {name} peak {peak}");
        }
    }

    fn check_outfits(model: &LoadedSkinnedModel, meshes: &Assets<Mesh>) {
        let mut looks = std::collections::HashSet::new();
        for seed in 0..256 {
            let appearance = |age| model.parts.iter().map(|part| pedestrian_mesh(part, seed, age).id()).collect::<Vec<_>>();
            assert_eq!(appearance(33.0), appearance(33.0));
            looks.insert(appearance(33.0));
            looks.insert(appearance(75.0));
        }
        assert!(looks.len() > 200);
        let top = model.parts.iter().find(|p| p.mat_name == "clothing_top").unwrap();
        let bottom = model.parts.iter().find(|p| p.mat_name == "clothing_bottom").unwrap();
        let mut combinations = std::collections::HashSet::new();
        for seed in 0..2048 {
            let fit = |part: &crate::assets::SkinnedPart| {
                let mesh = pedestrian_mesh(part, seed, 33.0);
                let name = part.alternatives.iter().find(|(_, h)| h == &mesh).map_or("", |(n, _)| n.as_str());
                (mesh.id(), name.split_once('/').map(|(_, fit)| fit.to_owned()))
            };
            let (shirt, upper_fit) = fit(top);
            let (pants, lower_fit) = fit(bottom);
            assert_eq!(upper_fit, lower_fit);
            combinations.insert((shirt, pants));
        }
        assert_eq!(combinations.len(), 75);
        for part in &model.parts {
            let expected = match part.mat_name.as_str() {
                "skin" | "hair" | "eye" => 5,
                "clothing_top" => 24,
                "clothing_bottom" => 14,
                "shoes" => 2,
                _ => 0,
            };
            assert_eq!(part.alternatives.len(), expected, "{}", part.mat_name);
            for mesh in std::iter::once(&part.mesh).chain(part.alternatives.iter().map(|(_, mesh)| mesh)) {
                let mesh = meshes.get(mesh).unwrap();
                let Some(bevy::mesh::VertexAttributeValues::Uint16x4(joints)) = mesh.attribute(Mesh::ATTRIBUTE_JOINT_INDEX) else { panic!("missing joints") };
                let Some(bevy::mesh::VertexAttributeValues::Float32x4(weights)) = mesh.attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT) else { panic!("missing weights") };
                assert_eq!(joints.len(), mesh.count_vertices());
                assert_eq!(weights.len(), mesh.count_vertices());
                assert!(joints.iter().flatten().all(|&i| usize::from(i) < model.joints.len()));
                assert!(weights.iter().all(|w| (w.iter().sum::<f32>() - 1.0).abs() < 1e-4));
                assert!(mesh.indices().unwrap().len() >= 3);
            }
        }
    }

    #[test]
    fn all_figure_and_vehicle_glbs_load_and_sample() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let defs = Defs::load().expect("defs");
        let weather = defs.weather.get(&defs.weather.default).expect("weather");
        let place = crate::material::look::Place {
            daylight_lux: 40000.0,
            frost: 0.0,
            switch_lux: 400.0,
            sun_dir: Vec3::new(0.4, 0.8, 0.4).normalize(),
        };
        let mut images = Assets::<Image>::default();
        let mut meshes = Assets::<Mesh>::default();
        let mut materials = Assets::<World>::default();
        let mut bindposes = Assets::<SkinnedMeshInverseBindposes>::default();
        let table = crate::material::build(
            root.clone(),
            &defs.materials,
            &weather,
            &defs.weather,
            place,
            &std::collections::BTreeSet::new(),
            &mut images,
            &mut materials,
        );
        let mut lib = ModelLibrary::new(root.clone());

        let mut fig_count = 0usize;
        let mut held_apples = Vec::new();
        let mut pose_a = Vec::new();
        let mut pose_b = Vec::new();
        for entry in std::fs::read_dir(root.join("assets/models/figures")).expect("figures dir") {
            let p = entry.expect("entry").path();
            if p.extension().and_then(|s| s.to_str()) != Some("glb") {
                continue;
            }
            let stem = p.file_stem().and_then(|s| s.to_str()).expect("stem");
            let key = format!("figures/{stem}");
            let model = lib
                .get_or_load_skinned(&key, &table, &defs, &weather, place, &mut images, &mut meshes, &mut materials, &mut bindposes)
                .unwrap_or_else(|| panic!("failed to load {key}"));
            assert!(!model.parts.is_empty(), "{key} has no parts");
            assert!(!model.joints.is_empty(), "{key} has no joints");
            assert!(!model.clips.is_empty(), "{key} has no clips");
            for part in &model.parts {
                let mesh = meshes.get(&part.mesh).expect("mesh");
                assert!(mesh.attribute(Mesh::ATTRIBUTE_JOINT_INDEX).is_some(), "{key} missing joint indices");
                assert!(mesh.attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT).is_some(), "{key} missing joint weights");
            }
            for gait in ["walk", "run", "crouch"] {
                let speed = authored_stride_unit_speed(&model, gait).unwrap_or_else(|| panic!("{key} {gait} has no ground contact"));
                assert!((0.01..20.0).contains(&speed), "{key} {gait} speed {speed}");
                let index = model.clip(gait).unwrap();
                let duration = model.clips[index].duration;
                let mut footing = crate::play::footing::Footing::new(&model);
                let ground = |p: [f64; 2]| p[0] * 0.18 - p[1] * 0.09;
                for frame in 0..32 {
                    let time = duration * frame as f32 / 32.0;
                    model.sample_pose(index, time, &mut pose_a);
                    pose_b.clone_from(&pose_a);
                    let x = time * speed as f32;
                    let root = Transform::from_xyz(x, 0.18 * x, 0.0);
                    footing.fit(&model, &mut pose_b, root, gait, ground);
                    for (i, (before, after)) in pose_a.iter().zip(&pose_b).enumerate() {
                        assert!(after.rotation.is_finite() && after.rotation.is_normalized(), "{key} {gait} {i}");
                        if i > 0 {
                            assert_eq!(before.translation, after.translation);
                        }
                    }
                }
            }
            if matches!(stem, "brushtail_possum" | "ringtail_possum" | "striped_skunk" | "stone_marten" | "european_hedgehog" | "grey_squirrel" | "fox_squirrel" | "red_squirrel" | "virginia_opossum" | "brown_rat" | "red_fox" | "raccoon" | "eurasian_badger" | "cat" | "dog") {
                check_mammal_contact(&model, stem);
                check_mammal_face(&model, stem);
                check_animal_attention(&model, &defs.play.stalk);
            }
            if matches!(stem, "eurasian_badger" | "cat" | "dog" | "red_fox" | "raccoon") {
                check_bristle(&model, stem, &defs.play.bristle);
            }
            if stem == "person" {
                check_outfits(&model, &meshes);
                check_human_motion(&model);
                {
                    let hm = HumanMotion::new(&model, 7).unwrap();
                    let idle = model.clip("idle").unwrap();
                    model.sample_pose(idle, 0.0, &mut pose_a);
                    hm.shoo(&mut pose_a, 0.0, 1.0);
                    let mut world = vec![Transform::IDENTITY; model.joints.len()];
                    for (i, j) in model.joints.iter().enumerate() {
                        let parent = j.parent.map_or(Transform::IDENTITY, |p| world[p]);
                        world[i] = parent.mul_transform(pose_a[i]);
                    }
                    let hl = world[model.joints.iter().position(|j| j.name == "hand_l").unwrap()].translation;
                    let hr = world[model.joints.iter().position(|j| j.name == "hand_r").unwrap()].translation;
                    assert!(hl.z < -0.30, "left hand must swing outward during shoo, got {hl:?}");
                    assert!(hr.z > 0.30, "right hand must swing outward during shoo, got {hr:?}");
                }
                super::super::held::check_grips(&model);
                check_standing_actions(&model);
                check_foot_contact(&model);
                let joint = |name: &str| model.joints.iter().position(|j| j.name == name).unwrap();
                let lid = joint("eyelids");
                let idle = model.clip("idle").unwrap();
                model.sample_pose(idle, model.clips[idle].duration * 0.69, &mut pose_a);
                assert!(pose_a[lid].scale.y < 0.20);
                let eat = model.clip("eat").unwrap();
                model.sample_pose(eat, model.clips[eat].duration * 0.5, &mut pose_a);
                let posed = |name: &str, p: Vec3| {
                    let id = joint(name);
                    let mut v = model.joints[id].inverse_bind.transform_point3(p);
                    let mut node = Some(id);
                    while let Some(i) = node {
                        v = pose_a[i].transform_point(v);
                        node = model.joints[i].parent;
                    }
                    v
                };
                let mouth = posed("head", Vec3::new(0.11, 1.558, 0.0));
                let fingertip = posed("grip_r", Vec3::new(0.015, 0.680, 0.199));
                assert!(mouth.distance(fingertip) < 0.032);
                let jump = model.clip("jump").unwrap();
                for frame in 0..30 {
                    model.sample_pose(jump, model.clips[jump].duration * frame as f32 / 30.0, &mut pose_a);
                    assert!((pose_a[0].translation.y - model.joints[0].rest.translation.y).abs() < 0.1);
                }
            }
            let c0 = model.clip("idle").expect("idle clip");
            let c1 = model.clip("walk").expect("walk clip");
            model.sample_blended(c0, 0.25, c1, 0.4, 0.5, &mut pose_a, &mut pose_b);
            assert_eq!(pose_b.len(), model.joints.len());
            for tr in &pose_b {
                assert!(tr.translation.is_finite() && tr.rotation.is_finite() && tr.scale.is_finite());
            }
            if stem != "person" {
                let (midx, sl) = find_mouth_joint(&model).unwrap_or_else(|| panic!("{key} missing mouth joint"));
                assert!(midx < model.joints.len() && sl > 0.0);
                held_apples.push((key.clone(), model.clone(), midx));
                for part in &model.parts {
                    assert!(
                        part.mat_name.contains("_fur") || part.mat_name.contains("_plumage") || part.mat_name.contains("_eye") || part.mat_name.ends_with("_nose"),
                        "{key} unexpected material {}",
                        part.mat_name
                    );
                }
            }
            fig_count += 1;
        }
        assert_eq!(fig_count, 19);

        for item in [HandProp::Phone, HandProp::Rake, HandProp::WateringCan, HandProp::Apple, HandProp::Cane, HandProp::Tote] {
            let prop = lib.get_or_load(item.key(), &table, &defs, &weather, place, &mut images, &mut meshes, &mut materials).unwrap();
            assert!(!prop.parts.is_empty());
            assert_eq!(prop.parts.iter().any(|part| part.mat_name == "spray"), item == HandProp::WateringCan);
        }
        let food_prop = lib
            .get_or_load("props/apple", &table, &defs, &weather, place, &mut images, &mut meshes, &mut materials)
            .expect("props/apple");
        assert!(!food_prop.parts.is_empty());
        for (key, model, midx) in &held_apples {
            let figure = 1.1;
            let (idx, hold) = mouth_hold(model, figure, &food_prop, APPLE_HELD_M).unwrap();
            assert_eq!(idx, *midx);
            let (xf, _) = joint_rest_xforms(model);
            let world = xf[idx].mul_transform(hold);
            let size = (food_prop.bounds_max - food_prop.bounds_min).max_element() * world.scale.max_element() * figure;
            assert!((0.065..=0.085).contains(&size), "{key} carries a {size:.3} m apple");
            let ahead = (world.translation.x - xf[idx].translation.x) * figure;
            assert!(ahead > 0.02 && ahead < 0.06, "{key} apple sits {ahead:.3} m ahead of the snout tip");
        }
        let bedding_prop = lib
            .get_or_load("props/cargo_bedding", &table, &defs, &weather, place, &mut images, &mut meshes, &mut materials)
            .expect("props/cargo_bedding");
        assert!(!bedding_prop.parts.is_empty());
        for (key, model, _) in &held_apples {
            let figure = 1.1;
            let (idx, hold) = mouth_hold(model, figure, &bedding_prop, BUNDLE_HELD_M).unwrap();
            let (xf, _) = joint_rest_xforms(model);
            let world = xf[idx].mul_transform(hold);
            let ext = world.rotation * ((bedding_prop.bounds_max - bedding_prop.bounds_min) * world.scale) * figure;
            assert!(ext.z.abs() > 0.45 && ext.x.abs() < 0.2 && ext.y.abs() < 0.2, "{key} holds the bundle crosswise in its jaws: {ext:?}");
            let mid = world.transform_point((bedding_prop.bounds_max + bedding_prop.bounds_min) * 0.5);
            let off = (mid - xf[idx].translation) * figure;
            assert!(off.x > 0.0 && off.x < 0.12 && off.y < 0.0 && off.y > -0.1 && off.z.abs() < 0.01, "{key} bundle sits at the jaws: {off:?}");
        }

        for kind in ["street_lamp", "street_lamp_post_top", "street_lamp_gas"] {
            let key = format!("props/{kind}");
            let model = lib.get_or_load(&key, &table, &defs, &weather, place, &mut images, &mut meshes, &mut materials).unwrap();
            let mut lamp = map::schema::Prop {
                kind: kind.into(), p: [0.0; 2], yaw: 0.0, height: 6.0, text: String::new(),
                source: String::new(), inferred: false, attrs: BTreeMap::new(), filled_by: String::new(),
            };
            lamp.attrs.insert("light:lumen".into(), "3175".into());
            let transform = Transform::from_xyz(2.0, 3.0, 0.0)
                .with_rotation(Quat::from_rotation_y(-std::f32::consts::FRAC_PI_2))
                .with_scale(Vec3::new(1.0, 0.8, 1.0));
            let (pos, lm) = crate::light::lamps::fixture(&lamp, &model, transform, &defs.light.lamps).unwrap();
            assert_eq!(lm, 3175.0);
            assert!(pos.y > 5.0 && pos.y < 3.0 + 0.8 * model.bounds_max.y);
            let expected = if kind == "street_lamp" { 3.5 } else { 2.0 };
            assert!((pos.x - expected).abs() < 0.05, "{kind} {pos:?}");
        }

        let mut veh_count = 0usize;
        for entry in std::fs::read_dir(root.join("assets/models/vehicles")).expect("vehicles dir") {
            let p = entry.expect("entry").path();
            if p.extension().and_then(|s| s.to_str()) != Some("glb") {
                continue;
            }
            let stem = p.file_stem().and_then(|s| s.to_str()).expect("stem");
            let key = format!("vehicles/{stem}");
            let model = lib
                .get_or_load(&key, &table, &defs, &weather, place, &mut images, &mut meshes, &mut materials)
                .unwrap_or_else(|| panic!("failed to load {key}"));
            assert!(!model.parts.is_empty(), "{key} has no parts");
            if stem != "bicycle" {
                assert!(stream::vehicle::Headlamps::of(&model).is_some(), "{key} missing headlight lenses");
                for part in model.parts.iter().filter(|part| part.is_emissive_lamp) {
                    let parked = lib.parked_lens(part, &mut materials);
                    assert_eq!(materials.get(&parked).unwrap().base.emissive.red, 0.0);
                    assert!(materials.get(&part.mat).unwrap().base.emissive.red > 0.0);
                }
            }
            if !matches!(stem, "bicycle" | "tram") {
                let mut tyres = Vec::new();
                let mut rims = Vec::new();
                for part in &model.parts {
                    if let Some(axle) = Axle::of(part, Vec3::ONE) {
                        let centre = (part.bounds_min + part.bounds_max) * 0.5;
                        assert!(axle.roll(7.1).transform_point(centre).distance(centre) < 1e-5);
                        if part.mat_name == "tyre" {
                            tyres.push(centre);
                        } else {
                            rims.push(centre);
                        }
                    }
                }
                assert_eq!(tyres.len(), if stem == "bus" { 3 } else { 2 }, "{key}");
                assert_eq!(tyres.len(), rims.len());
                assert!(tyres.iter().all(|t| rims.iter().any(|r| r.distance(*t) < 0.001)), "{key} wheel centres");
            }
            veh_count += 1;
        }
        assert_eq!(veh_count, 9);
    }

    #[test]
    fn stash_pile_items_normalize_to_realistic_extent() {
        for (extent, elevated, count) in [
            (0.782f32, true, 1u32),
            (2.0f32, true, 1u32),
            (0.782f32, true, 6u32),
            (2.0f32, false, 8u32),
        ] {
            let world = extent * stash_item_scale(extent, elevated, count);
            assert!((0.07..=0.13).contains(&world), "extent={extent} elevated={elevated} count={count} -> {world:.3}m");
        }
    }

    #[test]
    fn windfall_apples_lie_under_the_tree_and_stay_put() {
        let trunk = [79.69, 60.84];
        let lawn = |p: [f64; 2]| p[1] > trunk[1];
        let a = windfall_spots(trunk, 449, lawn);
        assert_eq!(a.len(), WINDFALL_MAX as usize);
        assert_eq!(a, windfall_spots(trunk, 449, lawn));
        for (p, _) in &a {
            let r = (p[0] - trunk[0]).hypot(p[1] - trunk[1]);
            assert!((WINDFALL_R[0] - 1e-9..=WINDFALL_R[1] + 1e-9).contains(&r), "apple {r:.2} m from the trunk");
            assert!(lawn(*p), "windfalls lie on the grass, not the path");
        }
    }

    #[test]
    fn dog_glb_has_no_root_bound_leg_vertices() {
        let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/models/figures/dog.glb");
        let raw = std::fs::read(&path).expect("read dog.glb");
        assert!(raw.len() > 20 && &raw[0..4] == b"glTF");
        let mut off = 12usize;
        let mut json_slice = &[][..];
        let mut bin_slice = &[][..];
        while off + 8 <= raw.len() {
            let clen = u32::from_le_bytes(raw[off..off + 4].try_into().unwrap()) as usize;
            let ctype = u32::from_le_bytes(raw[off + 4..off + 8].try_into().unwrap());
            off += 8;
            if ctype == 0x4E4F534A {
                json_slice = &raw[off..off + clen];
            } else if ctype == 0x004E4942 {
                bin_slice = &raw[off..off + clen];
            }
            off += clen;
        }
        let gltf: serde_json::Value = serde_json::from_slice(json_slice).expect("parse gltf json");
        let nodes = gltf["nodes"].as_array().unwrap();
        let joints = gltf["skins"][0]["joints"].as_array().unwrap();
        let root_idx = joints
            .iter()
            .position(|j| nodes[j.as_u64().unwrap() as usize]["name"].as_str() == Some("root"))
            .unwrap() as u16;
        let attrs = &gltf["meshes"][0]["primitives"][0]["attributes"];
        let accs = gltf["accessors"].as_array().unwrap();
        let bvs = gltf["bufferViews"].as_array().unwrap();
        let read_view = |ai: usize| -> (&[u8], usize, usize, u64) {
            let a = &accs[ai];
            let bv = &bvs[a["bufferView"].as_u64().unwrap() as usize];
            let start = bv["byteOffset"].as_u64().unwrap_or(0) as usize + a["byteOffset"].as_u64().unwrap_or(0) as usize;
            let count = a["count"].as_u64().unwrap() as usize;
            let ctype = a["componentType"].as_u64().unwrap();
            let stride = bv["byteStride"].as_u64().unwrap_or(0) as usize;
            (&bin_slice[start..], count, stride, ctype)
        };
        let (pb, pcount, pstride, _) = read_view(attrs["POSITION"].as_u64().unwrap() as usize);
        let (jb, _, jstride, jct) = read_view(attrs["JOINTS_0"].as_u64().unwrap() as usize);
        let (wb, _, wstride, _) = read_view(attrs["WEIGHTS_0"].as_u64().unwrap() as usize);
        let ps = if pstride == 0 { 12 } else { pstride };
        let jel = if jct == 5121 { 1 } else { 2 };
        let js = if jstride == 0 { jel * 4 } else { jstride };
        let ws = if wstride == 0 { 16 } else { wstride };
        let mut bad = 0usize;
        for v in 0..pcount {
            let py = f32::from_le_bytes(pb[v * ps + 4..v * ps + 8].try_into().unwrap());
            if py >= 0.25 {
                continue;
            }
            for k in 0..4 {
                let ji = if jct == 5121 {
                    jb[v * js + k] as u16
                } else {
                    u16::from_le_bytes(jb[v * js + k * 2..v * js + k * 2 + 2].try_into().unwrap())
                };
                let w = f32::from_le_bytes(wb[v * ws + k * 4..v * ws + k * 4 + 4].try_into().unwrap());
                if ji == root_idx && w > 1e-4 {
                    bad += 1;
                    break;
                }
            }
        }
        assert_eq!(bad, 0, "dog.glb has {bad} root-bound leg vertices below y=0.25");
    }
}
