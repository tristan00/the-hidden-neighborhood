use super::collide::Solids;
use super::{bearing, from_bevy, to_bevy, Cam, Mode};
use crate::audio;
use crate::defs::{CameraDef, ControlsDef, Defs};
use crate::ui::hud::Help;
use crate::ui::minimap::{BigMapClose, Plan};
use crate::ui::settings::{node_hovered, Settings};
use crate::ui::HudBlock;
use crate::{Lens, TheMap};
use bevy::app::AppExit;
use bevy::ecs::system::SystemParam;
use bevy::input::mouse::AccumulatedMouseMotion;
use bevy::prelude::*;
use bevy::ui::UiGlobalTransform;
use bevy::window::{CursorGrabMode, CursorOptions, PrimaryWindow};
use map::schema::{Map, Terrain};

pub fn smooth(current: f64, target: f64, tau: f64, dt: f64) -> f64 {
    if tau <= 0.0 || dt <= 0.0 {
        return target;
    }
    let a = 1.0 - (-dt / tau).exp();
    current + (target - current) * a
}

#[derive(Default, Clone, Copy)]
pub struct Held {
    pub forward: bool,
    pub back: bool,
    pub left: bool,
    pub right: bool,
    pub run: bool,
    pub up: bool,
    pub down: bool,
    pub turn_left: bool,
    pub turn_right: bool,
}

#[derive(Default, Clone, Copy, Debug)]
pub struct CameraImpulse {
    pub trauma: f64,
    pub pitch: f64,
    pub roll: f64,
    pub fov: f64,
    pub dip: f64,
    pub bank: f64,
    pub sneak: f64,
    pub sprint_arm: f64,
    pub exertion: f64,
    pub clock: f64,
}

pub fn gait_bob(phase: f64, amp: f64) -> (f64, f64, f64) {
    if amp <= 1e-6 {
        return (0.0, 0.0, 0.0);
    }
    let vert = amp * (phase.sin() + 0.22 * (2.0 * phase - 0.5).sin());
    let sway = amp * 0.38 * (phase * 0.5).cos();
    let roll = amp * 14.0 * (phase * 0.5).sin();
    (vert, sway, roll)
}

impl CameraImpulse {
    pub fn kick(&mut self, trauma: f64, pitch_deg: f64, roll_deg: f64, fov_deg: f64, dip_m: f64) {
        self.trauma = (self.trauma + trauma.max(0.0)).min(1.0);
        self.pitch = (self.pitch + pitch_deg).clamp(-8.0, 8.0);
        self.roll = (self.roll + roll_deg).clamp(-7.0, 7.0);
        self.fov = (self.fov + fov_deg).clamp(-6.0, 8.0);
        self.dip = (self.dip + dip_m).clamp(-0.14, 0.08);
    }

    pub fn step(&mut self, dt: f64, target_bank: f64, sneaking: bool, sprinting: bool, motion_scale: f64) -> (f64, f64, f64, f64, f64) {
        let dt = dt.clamp(0.0, 0.1);
        self.clock += dt;
        self.trauma = (self.trauma - dt * 2.4).max(0.0);
        self.pitch = smooth(self.pitch, 0.0, 0.09, dt);
        self.roll = smooth(self.roll, 0.0, 0.10, dt);
        self.fov = smooth(self.fov, 0.0, 0.12, dt);
        self.dip = smooth(self.dip, 0.0, 0.11, dt);
        if self.pitch.abs() < 1e-4 { self.pitch = 0.0; }
        if self.roll.abs() < 1e-4 { self.roll = 0.0; }
        if self.fov.abs() < 1e-4 { self.fov = 0.0; }
        if self.dip.abs() < 1e-4 { self.dip = 0.0; }
        self.bank = smooth(self.bank, target_bank, 0.12, dt);
        if self.bank.abs() < 1e-4 { self.bank = 0.0; }
        self.sneak = smooth(self.sneak, if sneaking { 1.0 } else { 0.0 }, 0.14, dt);
        self.sprint_arm = smooth(self.sprint_arm, if sprinting { 1.0 } else { 0.0 }, 0.22, dt);
        let shake = self.trauma * self.trauma * motion_scale;
        let t = self.clock;
        let sp = shake * 1.35 * ((t * 37.0).sin() * 0.65 + (t * 61.0 + 1.1).sin() * 0.35);
        let sy = shake * 1.05 * ((t * 43.0 + 2.3).sin() * 0.6 + (t * 71.0 + 0.4).sin() * 0.4);
        let sr = shake * 1.85 * ((t * 31.0 + 0.7).sin() * 0.7 + (t * 53.0 + 2.1).sin() * 0.3);
        let pitch_off = (self.pitch + sp) * motion_scale;
        let yaw_off = sy;
        let roll_off = (self.roll + self.bank + sr) * motion_scale;
        let fov_off = self.fov * motion_scale - 2.5 * self.sneak;
        let dip_off = self.dip * motion_scale;
        (pitch_off, yaw_off, roll_off, fov_off, dip_off)
    }

    pub fn breath(&self, motion_scale: f64) -> (f64, f64) {
        if motion_scale < 0.5 {
            return (0.0, 0.0);
        }
        let ex = self.exertion.clamp(0.0, 1.0);
        let rate = 1.45 + 1.35 * ex;
        let phase = self.clock * rate;
        let dy = (0.0045 + 0.0055 * ex) * phase.sin();
        let dp = (0.06 + 0.08 * ex) * (phase - 0.4).sin();
        (dy, dp)
    }
}

pub fn mode_pitch(mode: Mode, top: bool) -> f32 {
    if top {
        1.18
    } else {
        match mode {
            Mode::Walk => 0.90,
            Mode::Third => 0.98,
            Mode::Fly => 1.12,
        }
    }
}

#[derive(Resource)]
pub struct View {
    pub cam: Cam,
    pub mode: Mode,
    pub captured: bool,
    pub captured_frame: bool,
    pub released_frame: bool,
    pub ignore_motion: bool,
    pub boom: Boom,
    pub threat: Option<u32>,
    pub threat_k: f64,
    pub threat_yaw: f64,
    pub follow_scale: f64,
    pub drag_px: f64,
    pub drag_suppressed: bool,
    pub moving_keys: bool,
    pub user_moved: bool,
    pub wish: [f64; 2],
    pub want_run: bool,
    pub move_tap: Option<([f64; 2], bool)>,
    pub sprinting: bool,
    pub sneaking: bool,
    pub vel: [f64; 3],
    pub yaw_vel: f64,
    pub mouse_yaw_rate: f64,
    pub smooth_look: Option<(f64, Option<f64>)>,
    pub strafe_input: f64,
    pub fov_boost: f64,
    pub focus_lens: f64,
    pub focus_k: f64,
    pub focus_aim: Option<[f64; 3]>,
    pub step_clock: f64,
    pub step_side: bool,
    pub bob_phase: f64,
    pub bob_amp: f64,
    pub impulse: CameraImpulse,
    pub snapped: bool,
    pub anchor: Option<[f64; 3]>,
    pub body: Option<[f64; 3]>,
    pub body_reach: f64,
    pub body_contact: Vec4,
    pub body_work: Option<f64>,
    pub exit_yaw_deg: Option<f64>,
    pub in_burrow: bool,
    pub den_room: Option<crate::play::below::DenRoom>,
    pub burrow_cam: bool,
    pub veil: f64,
    pub alt_unlocked: bool,
    pub modal_was_open: bool,
}

impl View {
    pub fn new(cam: Cam, _e: &CameraDef) -> View {
        View {
            cam,
            mode: Mode::Walk,
            captured: false,
            captured_frame: false,
            released_frame: false,
            ignore_motion: false,
            boom: Boom::default(),
            threat: None,
            threat_k: 0.0,
            threat_yaw: 0.0,
            follow_scale: 1.0,
            drag_px: 0.0,
            drag_suppressed: false,
            moving_keys: false,
            user_moved: false,
            wish: [0.0, 0.0],
            want_run: false,
            move_tap: None,
            sprinting: false,
            sneaking: false,
            vel: [0.0, 0.0, 0.0],
            yaw_vel: 0.0,
            mouse_yaw_rate: 0.0,
            smooth_look: None,
            strafe_input: 0.0,
            fov_boost: 0.0,
            focus_lens: 1.0,
            focus_k: 0.0,
            focus_aim: None,
            step_clock: 0.0,
            step_side: false,
            bob_phase: 0.0,
            bob_amp: 0.0,
            impulse: CameraImpulse::default(),
            snapped: false,
            anchor: None,
            body: None,
            body_reach: 0.0,
            body_contact: Vec4::ZERO,
            body_work: None,
            exit_yaw_deg: None,
            in_burrow: false,
            den_room: None,
            burrow_cam: false,
            veil: 0.0,
            alt_unlocked: false,
            modal_was_open: false,
        }
    }

    pub fn kick(&mut self, trauma: f64, pitch_deg: f64, roll_deg: f64, fov_deg: f64, dip_m: f64) {
        self.impulse.kick(trauma, pitch_deg, roll_deg, fov_deg, dip_m);
    }
}

#[derive(Resource)]
pub struct Walls(pub Solids);

pub fn look(cam: &mut Cam, dx: f64, dy: f64, c: &ControlsDef, s: &Settings, zoom: f64) {
    let dx = dx.clamp(-250.0, 250.0);
    let dy = dy.clamp(-250.0, 250.0);
    let k = c.look * s.sensitivity / zoom.max(1.0);
    cam.yaw = bearing(cam.yaw + dx * k);
    if cam.top.is_none() {
        let dy = if s.invert_y { -dy } else { dy };
        cam.pitch = (cam.pitch - dy * k).clamp(-c.max_pitch, c.max_pitch);
    }
}

pub fn top_pan_delta(dx_px: f64, dy_px: f64, span: f64, win_h: f64, yaw_deg: f64) -> [f64; 2] {
    let m_per_px = span / win_h.max(1.0);
    let y = yaw_deg.to_radians();
    let mx = -dx_px * m_per_px;
    let my = dy_px * m_per_px;
    [y.cos() * mx + y.sin() * my, -y.sin() * mx + y.cos() * my]
}

pub fn move_wish(yaw: f64, held: Held) -> [f64; 2] {
    let k = |on: bool| -> f64 { if on { 1.0 } else { 0.0 } };
    let y = yaw.to_radians();
    let (fw, rt) = ([y.sin(), y.cos()], [y.cos(), -y.sin()]);
    let (mut f, mut r) = (k(held.forward) - k(held.back), k(held.right) - k(held.left));
    let len = f.hypot(r);
    if len > 1.0 {
        f /= len;
        r /= len;
    }
    [fw[0] * f + rt[0] * r, fw[1] * f + rt[1] * r]
}

pub fn target_velocity(cam: &Cam, held: Held, mode: Mode, c: &ControlsDef, e: &CameraDef) -> [f64; 3] {
    let on_foot = mode != Mode::Fly && cam.top.is_none();
    let base = match (on_foot, held.run) {
        (true, false) => c.walk_speed,
        (true, true) => c.run_speed,
        (false, false) => c.fly_speed,
        (false, true) => c.fly_run,
    };
    let speed = match cam.top {
        Some(span) if e.top_span > 0.0 => base * (span / e.top_span).clamp(0.15, 4.0),
        None if mode == Mode::Fly => {
            let alt = (cam.eye(e.top_height)[2] - cam.ground).max(0.0);
            base * (1.0 + (alt / 60.0).clamp(0.0, 2.5))
        }
        _ => base,
    };
    let w = move_wish(cam.yaw, held);
    let k = |on: bool| if on { 1.0 } else { 0.0 };
    let vz = if on_foot || cam.top.is_some() { 0.0 } else { (k(held.up) - k(held.down)) * speed * 0.75 };
    [w[0] * speed, w[1] * speed, vz]
}

pub fn clamp_to_map(cam: &mut Cam, half_size: f64, on_foot: bool) {
    if half_size <= 0.0 {
        return;
    }
    let lim = if on_foot { half_size } else { half_size + 60.0 };
    cam.x = cam.x.clamp(-lim, lim);
    cam.y = cam.y.clamp(-lim, lim);
}

fn integrate(cam: &mut Cam, vel: [f64; 3], mode: Mode, dt: f64, e: &CameraDef, map: &Map, walls: Option<&Solids>) {
    let on_foot = mode != Mode::Fly && cam.top.is_none();
    cam.x += vel[0] * dt;
    cam.y += vel[1] * dt;
    clamp_to_map(cam, map.meta.half_size, on_foot);
    let target_ground = map.terrain.as_ref().map_or(0.0, |t| t.at([cam.x, cam.y]));
    cam.ground = if on_foot && (target_ground - cam.ground).abs() <= e.snap_m {
        smooth(cam.ground, target_ground, e.follow_smooth_s, dt)
    } else {
        target_ground
    };
    if on_foot {
        if !cam.absolute {
            cam.z = e.eye;
        }
    } else if cam.top.is_none() {
        cam.z = (cam.z + vel[2] * dt).clamp(e.near, e.top_height);
    }
    let Some(w) = walls.filter(|_| cam.top.is_none()) else { return };
    if on_foot {
        let mut z = e.body_radius;
        while z <= e.eye {
            let p = w.push_out([cam.x, cam.y, cam.ground + z], e.body_radius, true);
            (cam.x, cam.y) = (p[0], p[1]);
            z += e.body_radius;
        }
    } else {
        let eye = cam.eye(e.top_height);
        let p = w.push_out(eye, e.body_radius, false);
        (cam.x, cam.y) = (p[0], p[1]);
        cam.z += p[2] - eye[2];
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Boom {
    pub arm: f64,
    pub yaw: f64,
    pub pitch: f64,
    pub lift: f64,
}

impl Boom {
    pub fn straight(arm: f64) -> Boom {
        Boom { arm, ..Boom::default() }
    }
}

pub type Obstacle = ([f64; 3], f64);

fn third_person_pivot(cam: &Cam, e: &CameraDef, follow_scale: f64) -> [f64; 3] {
    let scale = follow_scale.clamp(0.25, 1.25);
    let head = cam.eye(e.top_height);
    [head[0], head[1], head[2] + e.third_lift * scale]
}

fn boom_origin(cam: &Cam, e: &CameraDef, follow_scale: f64, lift: f64) -> [f64; 3] {
    let p = third_person_pivot(cam, e, follow_scale);
    [p[0], p[1], p[2] + lift]
}

pub fn foliage_lift(cam: &Cam, e: &CameraDef, follow_scale: f64, walls: Option<&Solids>, lifted: bool) -> f64 {
    let pivot = third_person_pivot(cam, e, follow_scale);
    let pad = if lifted { FOLIAGE_HOLD_M } else { 0.0 };
    walls.and_then(|w| w.soft_top(pivot, pad)).map_or(0.0, |top| (top + e.foliage_clear_m - pivot[2]).clamp(0.0, e.foliage_lift_m))
}

const FOLIAGE_HOLD_M: f64 = 0.3;

fn boom_forward(cam: &Cam, yaw_off: f64, pitch_off: f64) -> [f64; 3] {
    let mut c = *cam;
    c.yaw += yaw_off;
    c.pitch = (c.pitch - pitch_off).clamp(-85.0, 89.0);
    c.forward()
}

fn sweep_radius(e: &CameraDef) -> f64 {
    (e.near + 0.22).max(0.32)
}

#[allow(clippy::too_many_arguments)]
pub fn third_person_reach(
    cam: &Cam,
    e: &CameraDef,
    ground: Option<&dyn Fn([f64; 2]) -> f64>,
    walls: Option<&Solids>,
    zoom: f64,
    follow_scale: f64,
    obstacles: &[Obstacle],
    yaw_off: f64,
    pitch_off: f64,
    lift: f64,
) -> f64 {
    let scale = follow_scale.clamp(0.25, 1.25);
    let pivot = boom_origin(cam, e, follow_scale, lift);
    let f = boom_forward(cam, yaw_off, pitch_off);
    let follow = e.follow * scale / zoom.max(f64::EPSILON);
    let mut arm = if let Some(w) = walls {
        let r = sweep_radius(e);
        let anchor = cam.eye(e.top_height);
        let start = w.push_out_safe(pivot, r, anchor);
        let to_c = [start[0] - f[0] * follow, start[1] - f[1] * follow, start[2] - f[2] * follow];
        (follow * w.sphere_sweep(start, to_c, r)).max(0.0)
    } else {
        follow
    };
    for &(c, r) in obstacles {
        let m = [pivot[0] - c[0], pivot[1] - c[1], pivot[2] - c[2]];
        let cc = m[0] * m[0] + m[1] * m[1] + m[2] * m[2] - r * r;
        if cc <= 0.0 {
            continue;
        }
        let b = -(m[0] * f[0] + m[1] * f[1] + m[2] * f[2]);
        let disc = b * b - cc;
        if disc < 0.0 {
            continue;
        }
        let s0 = -b - disc.sqrt();
        if s0 > 0.0 && s0 < arm {
            arm = s0;
        }
    }
    if arm > 0.0 {
        let ground_at = |x: f64, y: f64| ground.map_or(0.0, |height| height([x, y]));
        let min_clear = e.clearance.max(0.34);
        const STEPS: usize = 16;
        let mut prev_d = 0.0;
        let mut prev_clear = pivot[2] - (ground_at(pivot[0], pivot[1]) + min_clear);
        for i in 1..=STEPS {
            let d = arm * (i as f64 / STEPS as f64);
            let p = [pivot[0] - f[0] * d, pivot[1] - f[1] * d, pivot[2] - f[2] * d];
            let clear = p[2] - (ground_at(p[0], p[1]) + min_clear);
            if clear < 0.0 {
                let frac = if prev_clear > 0.0 { prev_clear / (prev_clear - clear) } else { 0.0 };
                arm = (prev_d + (d - prev_d) * frac).max(0.0);
                break;
            }
            prev_d = d;
            prev_clear = clear;
        }
    }
    arm
}

pub fn threat_swing(cam_yaw: f64, head: [f64; 3], threat: [f64; 3], e: &CameraDef) -> f64 {
    let bearing_deg = bearing((threat[0] - head[0]).atan2(threat[1] - head[1]).to_degrees());
    let rel = (bearing_deg - cam_yaw + 540.0).rem_euclid(360.0) - 180.0;
    rel - rel.clamp(-e.frame_threat_deg, e.frame_threat_deg)
}

#[allow(clippy::too_many_arguments)]
pub fn third_person_arm(
    cam: &Cam,
    e: &CameraDef,
    ground: Option<&dyn Fn([f64; 2]) -> f64>,
    walls: Option<&Solids>,
    zoom: f64,
    follow_scale: f64,
    obstacles: &[Obstacle],
    prefer_yaw: f64,
    lift: f64,
    prev: Boom,
) -> Boom {
    let reach = |y: f64, p: f64| third_person_reach(cam, e, ground, walls, zoom, follow_scale, obstacles, y, p, lift);
    let scale = follow_scale.clamp(0.25, 1.25);
    let follow = (e.follow * scale / zoom.max(f64::EPSILON)).max(1e-3);
    let min_arm = (e.min_arm * scale).min(follow);
    let max = e.swing_max_deg;
    let prefer = prefer_yaw.clamp(-max, max);
    let steps = e.swing_steps.max(1);
    let step = max / steps as f64;
    let mut yaws = vec![prefer, prev.yaw.clamp(-max, max)];
    for k in 1..=steps {
        let off = step * k as f64;
        yaws.push((prefer + off).clamp(-max, max));
        yaws.push((prefer - off).clamp(-max, max));
    }
    let mut pitches = Vec::with_capacity(e.swing_pitch_deg.len() + 2);
    pitches.push(0.0);
    pitches.extend_from_slice(&e.swing_pitch_deg);
    pitches.push(prev.pitch);
    yaws.dedup_by(|a, b| (*a - *b).abs() < 0.5);
    pitches.dedup_by(|a, b| (*a - *b).abs() < 0.5);
    let straight = reach(prefer, 0.0);
    if straight >= min_arm - 1e-6 {
        return Boom { arm: straight, yaw: prefer, pitch: 0.0, lift };
    }
    let mut best: Option<(f64, Boom)> = None;
    for &y in &yaws {
        for &p in &pitches {
            let arm = if (y - prefer).abs() < 1e-9 && p.abs() < 1e-9 { straight } else { reach(y, p) };
            let framed = if arm >= min_arm - 1e-6 { 1.0 } else { 0.0 };
            let sticky = if (y - prev.yaw).abs() < 0.5 && (p - prev.pitch).abs() < 0.5 { e.swing_hold } else { 0.0 };
            let score = framed + 0.25 * arm.min(follow) / follow - e.swing_cost * (y - prefer).abs() - e.pitch_cost * p + sticky;
            if best.as_ref().is_none_or(|(s, _)| score > *s + 1e-9) {
                best = Some((score, Boom { arm, yaw: y, pitch: p, lift }));
            }
        }
    }
    best.map_or(Boom { lift, ..Boom::straight(reach(0.0, 0.0)) }, |(_, b)| b)
}

pub fn third_person_eye(cam: &Cam, e: &CameraDef, boom: Boom, follow_scale: f64, ground: Option<&dyn Fn([f64; 2]) -> f64>, walls: Option<&Solids>) -> ([f64; 3], [f64; 3]) {
    let pivot = third_person_pivot(cam, e, follow_scale);
    let origin = boom_origin(cam, e, follow_scale, boom.lift);
    let f = boom_forward(cam, boom.yaw, boom.pitch);
    let arm = boom.arm;
    let r = sweep_radius(e);
    let anchor = cam.eye(e.top_height);
    let start = walls.map_or(origin, |w| w.push_out_safe(origin, r, anchor));
    let mut eye = [start[0] - f[0] * arm, start[1] - f[1] * arm, start[2] - f[2] * arm];
    if boom.lift > 0.0 {
        eye[2] = eye[2].max(start[2]);
    }
    let min_z = ground.map_or(0.0, |height| height([eye[0], eye[1]])) + e.clearance.max(0.34);
    if eye[2] < min_z {
        eye[2] = min_z;
    }
    if let Some(w) = walls {
        eye = w.push_out_safe(eye, r, start);
    }
    (eye, pivot)
}

pub const BURROW_PIVOT_LIFT_M: f64 = 0.08;
const FOCUS_LENS_MAX: f64 = 2.6;
const FOCUS_MARGIN_RAD: f64 = 0.13;
const FOCUS_EASE_S: f64 = 0.35;

fn frame_body(camera: &mut Transform, body: Vec3, vfov_deg: f64) {
    let local = camera.rotation.inverse() * (body - camera.translation);
    let depth = -local.z;
    if depth <= 0.0 {
        return;
    }
    let limit = 0.23 * vfov_deg.to_radians() as f32;
    let pitch = (local.y.atan2(depth) + limit).clamp(-18.0_f32.to_radians(), 0.0);
    camera.rotate_local_x(pitch * (depth / 0.45).min(1.0));
}

pub fn focus_lens(eye: [f64; 3], pivot: [f64; 3], subject: [f64; 3], vfov_deg: f64) -> (f64, [f64; 3]) {
    let a = [pivot[0] - eye[0], pivot[1] - eye[1], pivot[2] - eye[2]];
    let b = [subject[0] - eye[0], subject[1] - eye[1], subject[2] - eye[2]];
    let la = (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt().max(1e-4);
    let lb = (b[0] * b[0] + b[1] * b[1] + b[2] * b[2]).sqrt().max(1e-4);
    let spread = ((a[0] * b[0] + a[1] * b[1] + a[2] * b[2]) / (la * lb)).clamp(-1.0, 1.0).acos();
    let mid = [(a[0] / la + b[0] / lb) * 0.5, (a[1] / la + b[1] / lb) * 0.5, (a[2] / la + b[2] / lb) * 0.5];
    let aim = [eye[0] + mid[0] * lb, eye[1] + mid[1] * lb, eye[2] + mid[2] * lb];
    let lens = (vfov_deg.to_radians() * 0.5 / (spread * 0.5 + FOCUS_MARGIN_RAD)).clamp(1.0, FOCUS_LENS_MAX);
    (lens, aim)
}
const VEIL_FADE_S: f64 = 0.40;
const VEIL_PEAK: f64 = 0.96;

#[derive(Component)]
pub struct Veil;

pub fn veil(mut commands: Commands, view: Res<View>, mut q: Query<&mut BackgroundColor, With<Veil>>) {
    let a = (view.veil * view.veil * (3.0 - 2.0 * view.veil)) as f32;
    if let Ok(mut bg) = q.single_mut() {
        bg.0 = Color::srgba(0.0, 0.0, 0.0, a);
        return;
    }
    commands.spawn((
        Node {
            position_type: PositionType::Absolute,
            left: Val::Px(0.0),
            right: Val::Px(0.0),
            top: Val::Px(0.0),
            bottom: Val::Px(0.0),
            ..default()
        },
        BackgroundColor(Color::srgba(0.0, 0.0, 0.0, a)),
        GlobalZIndex(-50),
        bevy::picking::Pickable::IGNORE,
        Veil,
        DespawnOnExit(crate::AppState::Playing),
    ));
}

pub fn burrow_at(cam: &Cam, room: &crate::play::below::DenRoom, body: [f64; 3], arm: f64, reach: f64, work: Option<f64>) -> Transform {
    let pivot = [body[0], body[1], body[2] + BURROW_PIVOT_LIFT_M];
    let mut c = *cam;
    c.pitch = c.pitch.clamp(-30.0, 8.0) - 12.0;
    let f = c.forward();
    let gap = |q: [f64; 3]| ((q[0] - pivot[0]).powi(2) + (q[1] - pivot[1]).powi(2) + (q[2] - pivot[2]).powi(2)).sqrt();
    let lift = (room.r * 0.35).min(0.12);
    let up_tube = |t: f64| {
        let q = room.axis(t);
        [q[0], q[1], q[2] + lift]
    };
    let need = reach + BURROW_BODY_CLEAR_M;
    let work_eye = work.filter(|_| room.contains(body, 0.05)).map(|face| {
        let z = (pivot[2] + lift + BURROW_WORK_RISE_M).min(room.z0 + room.h - BURROW_MARGIN_M);
        let back = f[1].atan2(f[0]) + std::f64::consts::PI;
        (0..BURROW_WALL_BEARINGS * 2)
            .map(|k| {
                let a = face + std::f64::consts::PI * k as f64 / BURROW_WALL_BEARINGS as f64;
                let rel = a - face;
                let q = room.clamp([pivot[0] + a.cos() * BURROW_WORK_ARM_M, pivot[1] + a.sin() * BURROW_WORK_ARM_M, z], BURROW_WORK_MARGIN_M);
                let g = gap(q).min(BURROW_WORK_ARM_M);
                let short = if g < need { BURROW_WORK_SHORT } else { 0.0 };
                (q, BURROW_WORK_SIDE * rel.sin().abs() + BURROW_WORK_FRONT * rel.cos() + BURROW_WORK_STAY * (a - back).cos() + BURROW_WORK_REACH * g - short)
            })
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .map_or(pivot, |(q, _)| q)
    });
    let eye = if let Some(e) = work_eye {
        e
    } else if room.r > 0.0 && room.w < BURROW_CRAMPED_W_M && room.contains(body, 0.05) {
        let fl = room.f[0].hypot(room.f[1]).max(1e-6);
        let deep: Vec<[f64; 3]> = (1..=BURROW_CRAMPED_STEPS)
            .map(|k| {
                let s = room.d * k as f64 / BURROW_CRAMPED_STEPS as f64;
                let t = room.throat;
                let q = room.clamp([t[0] - room.f[0] / fl * s, t[1] - room.f[1] / fl * s, t[2]], BURROW_MARGIN_M);
                [q[0], q[1], q[2] + lift]
            })
            .collect();
        let tube: Vec<[f64; 3]> = (0..=BURROW_CRAMPED_STEPS).map(|k| up_tube(1.0 - k as f64 / BURROW_CRAMPED_STEPS as f64)).chain(deep).collect();
        let fh = f[0].hypot(f[1]).max(1e-6);
        let behind = |q: &[f64; 3]| (q[0] - pivot[0]) * f[0] / fh + (q[1] - pivot[1]) * f[1] / fh <= BURROW_BEHIND_SLACK_M;
        let rear: Vec<[f64; 3]> = tube.iter().copied().filter(behind).collect();
        let pool = if rear.iter().any(|q| gap(*q) >= need.max(BURROW_TUBE_GAP_M)) { rear } else { tube };
        let widest = pool.iter().copied().max_by(|a, b| gap(*a).total_cmp(&gap(*b))).unwrap_or(pivot);
        let enough = BURROW_CRAMPED_GAP_M.max(need);
        pool.iter().copied().filter(|q| gap(*q) >= enough).min_by(|a, b| gap(*a).total_cmp(&gap(*b))).unwrap_or_else(|| {
            if gap(widest) >= need {
                return widest;
            }
            let z = (pivot[2] + lift).min(room.z0 + room.h - BURROW_MARGIN_M);
            let wall = (0..BURROW_WALL_BEARINGS)
                .map(|k| {
                    let a = std::f64::consts::TAU * k as f64 / BURROW_WALL_BEARINGS as f64;
                    let dir = [a.cos(), a.sin()];
                    let q = room.clamp([pivot[0] + dir[0] * (room.w + room.d), pivot[1] + dir[1] * (room.w + room.d), z], BURROW_MARGIN_M);
                    let behind = -(dir[0] * f[0] + dir[1] * f[1]) / fh;
                    (q, gap(q).min(need + BURROW_BODY_CLEAR_M) + BURROW_WALL_BEHIND * behind)
                })
                .max_by(|a, b| a.1.total_cmp(&b.1))
                .map_or(widest, |(q, _)| q);
            if gap(wall) > gap(widest) { wall } else { widest }
        })
    } else if room.contains(body, 0.05) || room.r <= 0.0 {
        let fh = f[0].hypot(f[1]).max(1e-6);
        let (hx, hy) = (f[0] / fh, f[1] / fh);
        let (arm_h, rise) = (arm * fh, -f[2] * arm);
        let mut best: Option<([f64; 3], f64)> = None;
        for (k, off) in BURROW_ORBIT_DEG.iter().enumerate() {
            for side in [1.0, -1.0] {
                let (sa, ca) = (off * side).to_radians().sin_cos();
                let dir = [hx * ca - hy * sa, hx * sa + hy * ca];
                let want = [pivot[0] - dir[0] * arm_h, pivot[1] - dir[1] * arm_h, pivot[2] + rise];
                let eye = room.clamp(want, BURROW_MARGIN_M);
                let score = gap(eye).min(arm) - k as f64 * BURROW_ORBIT_COST;
                if best.is_none_or(|(_, s)| score > s) {
                    best = Some((eye, score));
                }
                if k == 0 {
                    break;
                }
            }
        }
        best.map_or(pivot, |(e, _)| e)
    } else {
        let (m, t) = (room.mouth, room.throat);
        let len = ((t[0] - m[0]).powi(2) + (t[1] - m[1]).powi(2) + (t[2] - m[2]).powi(2)).sqrt().max(1e-3);
        let down = (f[0] * (t[0] - m[0]) + f[1] * (t[1] - m[1])) >= 0.0;
        let (s_body, _) = room.along(pivot);
        let at = |s: f64| {
            let q = if s <= 1.0 {
                room.axis(s.max(0.0))
            } else {
                let deep = (s - 1.0) * len;
                room.clamp([t[0] - room.f[0] * deep, t[1] - room.f[1] * deep, t[2]], BURROW_MARGIN_M)
            };
            [q[0], q[1], q[2] + lift]
        };
        let primary = at(s_body + if down { -arm / len } else { arm / len });
        let other = at(s_body + if down { arm / len } else { -arm / len });
        if gap(primary) >= BURROW_TUBE_GAP_M || gap(primary) >= gap(other) { primary } else { other }
    };
    let look = [pivot[0] - eye[0], pivot[1] - eye[1], pivot[2] - eye[2]];
    let dir = if look[0].hypot(look[1]) + look[2].abs() > 1e-3 { look } else { [f[0], f[1], f[2]] };
    Transform::from_translation(super::to_bevy(eye)).looking_to(super::to_bevy(dir), Vec3::Y)
}

const BURROW_MARGIN_M: f64 = 0.16;
const BURROW_WORK_RISE_M: f64 = 0.1;
const BURROW_WORK_SIDE: f64 = 0.6;
const BURROW_WORK_FRONT: f64 = 0.25;
const BURROW_WORK_STAY: f64 = 0.08;
const BURROW_WORK_ARM_M: f64 = 0.95;
const BURROW_WORK_MARGIN_M: f64 = 0.2;
const BURROW_WORK_REACH: f64 = 0.9;
const BURROW_WORK_SHORT: f64 = 0.5;
const BURROW_BEHIND_SLACK_M: f64 = 0.05;
const BURROW_ORBIT_DEG: [f64; 6] = [0.0, 30.0, 60.0, 90.0, 135.0, 180.0];
const BURROW_ORBIT_COST: f64 = 0.04;
const BURROW_ARM_M: f64 = 1.05;
const BURROW_TUBE_GAP_M: f64 = 0.45;
const BURROW_CRAMPED_W_M: f64 = 1.6;
const BURROW_CRAMPED_GAP_M: f64 = 0.85;
const BURROW_CRAMPED_STEPS: usize = 20;
const BURROW_BODY_CLEAR_M: f64 = 0.15;
const BURROW_WALL_BEARINGS: usize = 16;
const BURROW_WALL_BEHIND: f64 = 0.1;
const BLOCKED_SHARE: f64 = 0.7;
const BLOCKED_SWING_SHARE: f64 = 0.2;

pub fn third_person_at(cam: &Cam, e: &CameraDef, boom: Boom, follow_scale: f64, ground: Option<&dyn Fn([f64; 2]) -> f64>, walls: Option<&Solids>) -> Transform {
    let (eye, pivot) = third_person_eye(cam, e, boom, follow_scale, ground, walls);
    let f = boom_forward(cam, boom.yaw, boom.pitch);
    let scale = follow_scale.clamp(0.25, 1.25);
    let level_k = cam.pitch.to_radians().cos().max(0.0);
    let y = (cam.yaw + boom.yaw).to_radians();
    let lead_m = 0.28 * scale * level_k * ((boom.arm - 0.35) / 1.0).clamp(0.0, 1.0);
    let near_arm = (e.min_arm * scale * 1.6).max(1e-3);
    let short_k = ((near_arm - boom.arm) / near_arm).clamp(0.0, 1.0);
    let target = [pivot[0] + y.sin() * lead_m, pivot[1] + y.cos() * lead_m, pivot[2] - short_k * (e.third_lift * 0.65) * scale];
    let to_pivot = [target[0] - eye[0], target[1] - eye[1], target[2] - eye[2]];
    let horiz = to_pivot[0].hypot(to_pivot[1]);
    let dist = horiz.hypot(to_pivot[2]);
    let blend = ((dist - 0.15) / 0.50).clamp(0.0, 1.0);
    let blend = blend * blend * (3.0 - 2.0 * blend);
    let raw_dir = if blend > 0.0 && horiz > 1e-3 && dist > 1e-4 {
        let aim = [to_pivot[0] / dist, to_pivot[1] / dist, to_pivot[2] / dist];
        let raw = [
            f[0] + (aim[0] - f[0]) * blend,
            f[1] + (aim[1] - f[1]) * blend,
            f[2] + (aim[2] - f[2]) * blend,
        ];
        let len = (raw[0] * raw[0] + raw[1] * raw[1] + raw[2] * raw[2]).sqrt();
        if len > 1e-4 && raw[0].hypot(raw[1]) > 1e-3 {
            [raw[0] / len, raw[1] / len, raw[2] / len]
        } else {
            f
        }
    } else {
        f
    };
    let min_z = -0.58;
    let look_dir = if raw_dir[2] < min_z {
        let h_len = raw_dir[0].hypot(raw_dir[1]).max(1e-4);
        let h_want = (1.0 - min_z * min_z).sqrt();
        [raw_dir[0] / h_len * h_want, raw_dir[1] / h_len * h_want, min_z]
    } else {
        raw_dir
    };
    Transform::from_translation(super::to_bevy(eye)).looking_to(super::to_bevy(look_dir), Vec3::Y)
}

pub fn switch_mode(view: &mut View, next: Mode, defs: &Defs, terrain: Option<&Terrain>, solid: Option<&Solids>, in_play: bool) {
    let prev = view.mode;
    let was_top = view.cam.top.is_some();
    if was_top || (prev == Mode::Third && next != Mode::Fly) || (next == Mode::Third && prev != Mode::Third) {
        view.snapped = true;
    }
    if prev != next || was_top {
        view.kick(0.0, 0.0, 0.0, 1.4, 0.0);
    }
    view.cam.top = None;
    view.mode = next;
    if next == Mode::Fly {
        let handoff_arm = if !was_top && prev == Mode::Third && view.boom.arm > 0.05 {
            Some(view.boom)
        } else if !was_top && prev == Mode::Walk && in_play {
            Some(Boom::straight((1.4 * view.follow_scale).max(0.65)))
        } else {
            None
        };
        if let Some(boom) = handoff_arm {
            let height = |p| terrain.map_or(0.0, |t| t.at(p));
            let (eye, _) = third_person_eye(&view.cam, &defs.camera, boom, view.follow_scale, Some(&height), solid);
            view.cam.x = eye[0];
            view.cam.y = eye[1];
            view.cam.ground = terrain.map_or(0.0, |t| t.at([eye[0], eye[1]]));
            view.cam.z = (eye[2] - view.cam.ground).clamp(defs.camera.near, defs.camera.top_height);
            view.cam.absolute = false;
        } else if view.cam.absolute {
            view.cam.z = (view.cam.z - view.cam.ground).max(defs.camera.near);
            view.cam.absolute = false;
        }
    } else if prev == Mode::Fly && (view.cam.z - defs.camera.eye).abs() > defs.camera.snap_m {
        view.snapped = true;
    }
}

fn key(s: &Settings, action: &str) -> KeyCode {
    s.keys.get(action).copied().unwrap_or(KeyCode::Unidentified(bevy::input::keyboard::NativeKeyCode::Unidentified))
}

#[derive(SystemParam)]
pub struct SteerWorld<'w> {
    defs: Res<'w, Defs>,
    settings: Res<'w, Settings>,
    conditions: Res<'w, crate::light::Conditions>,
    map: Res<'w, TheMap>,
    walls: Option<Res<'w, Walls>>,
    zoom: Option<Res<'w, super::zoom::Zoom>>,
    views: Option<ResMut<'w, super::views::Views>>,
    plan: Option<ResMut<'w, Plan>>,
    help: Option<ResMut<'w, Help>>,
    notice: Option<ResMut<'w, crate::ui::hud::Notice>>,
    reach: Option<ResMut<'w, crate::play::reach::Overlay>>,
    play: Option<ResMut<'w, crate::play::Play>>,
    script: Option<Res<'w, crate::script::Script>>,
}

#[derive(SystemParam)]
pub struct SteerUi<'w, 's> {
    hud_blocks: Query<'w, 's, (&'static ComputedNode, &'static UiGlobalTransform), With<HudBlock>>,
    big_close: Query<'w, 's, (&'static ComputedNode, &'static UiGlobalTransform), (With<BigMapClose>, Without<HudBlock>)>,
    warmup: Query<'w, 's, (), With<crate::WarmupCurtain>>,
}

#[allow(clippy::too_many_arguments)]
pub fn steer(
    keys: Res<ButtonInput<KeyCode>>,
    buttons: Res<ButtonInput<MouseButton>>,
    motion: Res<AccumulatedMouseMotion>,
    time: Res<Time<Real>>,
    mut ctx: SteerWorld,
    ui: SteerUi,
    mut view: ResMut<View>,
    mut window: Query<(&Window, &mut CursorOptions), With<PrimaryWindow>>,
    mut sound: MessageWriter<audio::Play>,
    mut exit: MessageWriter<AppExit>,
) {
    let defs = &ctx.defs;
    let settings = &ctx.settings;
    let map = &ctx.map;
    view.captured_frame = false;
    view.released_frame = false;
    view.moving_keys = false;
    view.user_moved = false;
    view.wish = [0.0, 0.0];
    view.want_run = false;
    let previous_tap = view.move_tap.take();
    if let Some(p) = ctx.plan.as_mut() {
        p.opened_frame = false;
    }
    let mut win_cursor = window.single_mut().ok();
    let c = &defs.controls;
    let release = |win_cursor: &mut Option<(&Window, Mut<CursorOptions>)>, view: &mut View| {
        if let Some((_, cursor)) = win_cursor.as_mut() {
            if cursor.grab_mode != CursorGrabMode::None {
                cursor.grab_mode = CursorGrabMode::None;
                cursor.visible = true;
            }
        }
        view.captured = false;
        view.vel = [0.0, 0.0, 0.0];
        view.yaw_vel = 0.0;
        view.mouse_yaw_rate = 0.0;
        view.smooth_look = None;
        view.sprinting = false;
        view.drag_px = 0.0;
        view.drag_suppressed = false;
        view.step_clock = 0.0;
    };
    let focused = win_cursor.as_ref().is_none_or(|(w, _)| w.focused);
    if !focused {
        release(&mut win_cursor, &mut view);
        return;
    }
    if settings.open || settings.closed_frame || ctx.help.as_ref().is_some_and(|h| h.0) {
        view.modal_was_open = true;
        view.alt_unlocked = false;
        release(&mut win_cursor, &mut view);
        return;
    }
    if ctx.play.as_ref().is_some_and(|pl| pl.blocking_overlay()) {
        view.modal_was_open = true;
        view.alt_unlocked = false;
        release(&mut win_cursor, &mut view);
        if keys.just_pressed(KeyCode::Escape) {
            if let Some(pl) = ctx.play.as_mut().filter(|pl| pl.paused && !pl.dead()) {
                pl.paused = false;
                sound.write(audio::Play::ui("ui_close"));
            } else {
                exit.write(AppExit::Success);
            }
        }
        return;
    }
    let mut big_map = ctx.plan.as_ref().is_some_and(|p| p.big);
    let band_menu = ctx.play.as_ref().is_some_and(|pl| pl.party_menu_open);
    if big_map || band_menu {
        view.modal_was_open = true;
        view.alt_unlocked = false;
        if view.captured {
            view.captured = false;
            view.ignore_motion = true;
        }
    } else if view.modal_was_open {
        view.modal_was_open = false;
        if ctx.play.is_some() && view.cam.top.is_none() && !view.alt_unlocked {
            view.captured = true;
            view.ignore_motion = true;
            view.captured_frame = true;
        }
    }
    let s = &**settings;
    let terrain = map.0.terrain.as_ref();
    let solid = ctx.walls.as_ref().map(|w| &w.0);
    let in_play = ctx.play.is_some();
    if !big_map && keys.just_pressed(key(s, "mode")) {
        let next = match view.mode {
            Mode::Walk => Mode::Third,
            Mode::Third | Mode::Fly => Mode::Walk,
        };
        switch_mode(&mut view, next, defs, terrain, solid, in_play);
        sound.write(audio::Play::ui("click").with_pitch(mode_pitch(next, false)));
    }
    let phys_cursor = win_cursor.as_ref().and_then(|(w, _)| w.physical_cursor_position());
    let cursor_ui = win_cursor.as_ref().and_then(|(w, _)| crate::ui::minimap::cursor_in_ui(w, settings.ui_scale));
    let mut map_clicked = false;
    if buttons.just_pressed(MouseButton::Left) && !view.captured {
        if let (Some((win, _)), Some(pos)) = (win_cursor.as_ref(), cursor_ui) {
            let has_sidebar = ctx.play.as_ref().is_some_and(|p| p.has_kingdoms());
            let r = crate::ui::minimap::rect(win.width() as f64, win.height() as f64, settings.ui_scale, big_map, has_sidebar, &defs.ui);
            let inside = crate::ui::minimap::contains(pos, r);
            let over_big_close = big_map && ui.big_close.iter().any(|(cn, at)| cn.size.y > 0.0 && node_hovered(phys_cursor, cn, at));
            let in_sidebar = big_map && has_sidebar && {
                let sw = crate::ui::minimap::sidebar_width(win.width() as f64, settings.ui_scale);
                let h = win.height() as f64 / settings.ui_scale.max(0.25);
                let m = defs.ui.margin;
                (m..=m + sw).contains(&pos[0]) && (m..=h - m).contains(&pos[1])
            };
            if !big_map && inside {
                if let Some(p) = ctx.plan.as_mut() {
                    p.big = true;
                    p.opened_frame = true;
                    big_map = true;
                    map_clicked = true;
                    view.drag_suppressed = true;
                    view.modal_was_open = true;
                    view.captured = false;
                    sound.write(audio::Play::ui("ui_open"));
                }
            } else if big_map && (over_big_close || (!inside && !in_sidebar)) {
                if let Some(p) = ctx.plan.as_mut() {
                    p.big = false;
                    big_map = false;
                    map_clicked = true;
                    view.drag_suppressed = true;
                    sound.write(audio::Play::ui("ui_close"));
                }
            } else if big_map && in_sidebar {
                map_clicked = true;
                view.drag_suppressed = true;
            } else if big_map && inside && ctx.play.is_none() {
                if let Some(p) = ctx.plan.as_mut() {
                    if let Some(dest) = crate::ui::minimap::to_map(pos, r, p.shown) {
                        p.big = false;
                        big_map = false;
                        map_clicked = true;
                        view.drag_suppressed = true;
                        let (yaw, pitch, abs) = (view.cam.yaw, view.cam.pitch, view.cam.absolute);
                        let target_z = if abs {
                            let h = (view.cam.z - view.cam.ground).max(defs.camera.eye);
                            map.0.terrain.as_ref().map_or(0.0, |t| t.at(dest)) + h
                        } else {
                            view.cam.z.max(defs.camera.eye)
                        };
                        if let Some(v) = ctx.views.as_mut() {
                            v.start_glide(&mut view, [dest[0], dest[1], target_z, yaw, pitch], defs.camera.glide_s, defs.camera.top_height, abs);
                        } else {
                            (view.cam.x, view.cam.y) = (dest[0], dest[1]);
                        }
                        sound.write(audio::Play::ui("click"));
                    }
                }
            }
        }
    }
    if !big_map
        && !map_clicked
        && !view.captured
        && (buttons.just_pressed(MouseButton::Left) || buttons.just_pressed(MouseButton::Right))
        && ui.hud_blocks.iter().any(|(cn, at)| cn.size.x > 0.0 && cn.size.y > 0.0 && node_hovered(phys_cursor, cn, at))
    {
        view.drag_suppressed = true;
    }
    if !big_map && !band_menu && (keys.just_pressed(KeyCode::AltLeft) || keys.just_pressed(KeyCode::AltRight)) {
        if view.captured {
            view.captured = false;
            view.alt_unlocked = true;
            view.ignore_motion = true;
            view.released_frame = true;
        } else if in_play && view.cam.top.is_none() {
            view.captured = true;
            view.alt_unlocked = false;
            view.ignore_motion = true;
            view.captured_frame = true;
        }
    }
    if buttons.just_pressed(MouseButton::Left) && !big_map && !band_menu && !map_clicked && !view.drag_suppressed {
        view.drag_px = 0.0;
        if view.cam.top.is_none() && !view.captured {
            view.captured = true;
            view.alt_unlocked = false;
            view.ignore_motion = true;
            view.captured_frame = true;
        }
    }
    if buttons.pressed(MouseButton::Left) && !big_map && !map_clicked && !view.drag_suppressed {
        view.drag_px += (motion.delta.x as f64).hypot(motion.delta.y as f64);
    }
    if buttons.just_released(MouseButton::Left) {
        view.drag_px = 0.0;
    }
    if !buttons.pressed(MouseButton::Left) && !buttons.pressed(MouseButton::Right) {
        view.drag_suppressed = false;
    }
    if keys.just_pressed(KeyCode::Escape) {
        if let Some(p) = ctx.plan.as_mut().filter(|p| p.big) {
            p.big = false;
            sound.write(audio::Play::ui("ui_close"));
        } else if let Some(pl) = ctx.play.as_mut().filter(|pl| pl.party_menu_open) {
            pl.party_menu_open = false;
            sound.write(audio::Play::ui("ui_close"));
        } else if let Some(r) = ctx.reach.as_mut().filter(|r| r.on) {
            r.on = false;
            sound.write(audio::Play::ui("ui_close"));
        } else if let Some(pl) = ctx.play.as_mut() {
            view.modal_was_open = true;
            view.alt_unlocked = false;
            release(&mut win_cursor, &mut view);
            pl.open_pause(ctx.notice.as_deref_mut());
            sound.write(audio::Play::ui("ui_open"));
            return;
        } else if view.captured {
            view.captured = false;
            view.ignore_motion = true;
            sound.write(audio::Play::ui("ui_close"));
        } else {
            exit.write(AppExit::Success);
        }
    }
    let ipc_active = ctx.script.as_deref().is_some_and(crate::script::Script::is_ipc);
    let grab = if view.captured && !ipc_active { CursorGrabMode::Locked } else { CursorGrabMode::None };
    if let Some((_, cursor)) = win_cursor.as_mut() {
        if cursor.grab_mode != grab {
            cursor.grab_mode = grab;
            cursor.visible = !view.captured;
        }
    }
    if big_map {
        view.vel = [0.0, 0.0, 0.0];
        view.yaw_vel = 0.0;
        view.mouse_yaw_rate = 0.0;
        view.smooth_look = None;
        view.sprinting = false;
        return;
    }
    let dt = time.delta_secs_f64().min(0.1);
    let skip_motion = std::mem::take(&mut view.ignore_motion) || !ui.warmup.is_empty();
    let optical_zoom = if view.mode == Mode::Third || view.cam.top.is_some() { 1.0 } else { ctx.zoom.as_ref().map_or(1.0, |z| z.current) };
    let left_drag = !view.drag_suppressed && buttons.pressed(MouseButton::Left) && view.drag_px >= c.drag_px;
    let right_drag = !view.drag_suppressed && buttons.pressed(MouseButton::Right);
    let delta = if skip_motion { Vec2::ZERO } else { motion.delta };
    let mut raw_mouse_yaw_rate = 0.0;
    if let Some(span) = view.cam.top {
        if left_drag && delta != Vec2::ZERO {
            if let Some((win, _)) = win_cursor.as_ref() {
                view.user_moved = true;
                let [dx, dy] = top_pan_delta(delta.x as f64, delta.y as f64, span, win.height() as f64, view.cam.yaw);
                view.cam.x += dx;
                view.cam.y += dy;
                clamp_to_map(&mut view.cam, map.0.meta.half_size, false);
                view.cam.ground = map.0.terrain.as_ref().map_or(0.0, |t| t.at([view.cam.x, view.cam.y]));
            }
        } else if (right_drag || view.captured) && delta != Vec2::ZERO {
            view.user_moved = true;
            look(&mut view.cam, delta.x as f64, 0.0, c, s, 1.0);
        }
    } else if left_drag || right_drag || view.captured {
        if delta != Vec2::ZERO {
            view.user_moved = true;
            let k = c.look * s.sensitivity / optical_zoom.max(1.0);
            raw_mouse_yaw_rate = (delta.x as f64).clamp(-250.0, 250.0) * k / dt.max(0.008);
            look(&mut view.cam, delta.x as f64, delta.y as f64, c, s, optical_zoom);
        }
    }
    view.mouse_yaw_rate = smooth(view.mouse_yaw_rate, raw_mouse_yaw_rate.clamp(-240.0, 240.0), 0.08, dt);
    if view.mouse_yaw_rate.abs() < 0.05 {
        view.mouse_yaw_rate = 0.0;
    }
    let p = |a: &str| keys.pressed(key(s, a));
    let arrows_free = !ctx.reach.as_ref().is_some_and(|r| r.on);
    let held = Held {
        forward: p("forward") || (arrows_free && keys.pressed(KeyCode::ArrowUp)),
        back: p("back") || (arrows_free && keys.pressed(KeyCode::ArrowDown)),
        left: p("left"),
        right: p("right"),
        run: p("run"),
        up: false,
        down: false,
        turn_left: arrows_free && keys.pressed(KeyCode::ArrowLeft),
        turn_right: arrows_free && keys.pressed(KeyCode::ArrowRight),
    };
    view.moving_keys = held.forward || held.back || held.left || held.right;
    view.want_run = held.run;
    view.strafe_input = (if held.right { 1.0 } else { 0.0 }) - (if held.left { 1.0 } else { 0.0 });
    if view.moving_keys || held.up || held.down || held.turn_left || held.turn_right {
        view.user_moved = true;
    }
    if view.user_moved || view.cam.top.is_some() {
        view.smooth_look = None;
    } else if let Some((tp, ty)) = view.smooth_look {
        view.cam.pitch = smooth(view.cam.pitch, tp, 0.08, dt);
        let mut done = (view.cam.pitch - tp).abs() < 0.08;
        if let Some(target_yaw) = ty {
            let d_yaw = super::views::angle_delta(view.cam.yaw, target_yaw);
            view.cam.yaw = bearing(view.cam.yaw + d_yaw * (1.0 - (-dt / 0.08).exp()));
            done = done && d_yaw.abs() < 0.12;
        }
        if done {
            view.cam.pitch = tp;
            if let Some(target_yaw) = ty {
                view.cam.yaw = target_yaw;
            }
            view.smooth_look = None;
        }
    }
    let k = |on: bool| if on { 1.0 } else { 0.0 };
    let target_yaw_vel = (k(held.turn_right) - k(held.turn_left)) * c.turn_speed / optical_zoom.max(1.0);
    view.yaw_vel = smooth(view.yaw_vel, target_yaw_vel, defs.camera.turn_smooth_s, dt);
    if view.yaw_vel.abs() > 1e-4 {
        view.cam.yaw = bearing(view.cam.yaw + view.yaw_vel * dt);
    }
    let swing = if view.mode == Mode::Third { view.boom.yaw } else { 0.0 };
    view.wish = move_wish(view.cam.yaw + swing, held);
    let play_on_foot = ctx.play.is_some() && view.mode != Mode::Fly && view.cam.top.is_none();
    if play_on_foot {
        let pressed = |a: &str| keys.just_pressed(key(s, a));
        let tap = Held {
            forward: pressed("forward") || (arrows_free && keys.just_pressed(KeyCode::ArrowUp)),
            back: pressed("back") || (arrows_free && keys.just_pressed(KeyCode::ArrowDown)),
            left: pressed("left"),
            right: pressed("right"),
            ..held
        };
        view.move_tap = if tap.forward || tap.back || tap.left || tap.right {
            let dir = move_wish(view.cam.yaw + swing, tap);
            (dir != [0.0, 0.0]).then_some((dir, held.run || pressed("run")))
        } else {
            previous_tap
        };
        view.vel = [0.0, 0.0, 0.0];
        view.step_clock = 0.0;
    } else {
        let mode = view.mode;
        let target_v = target_velocity(&view.cam, held, mode, c, &defs.camera);
        let tau = defs.camera.move_smooth_s;
        for (v, t) in view.vel.iter_mut().zip(target_v) {
            *v = smooth(*v, t, tau, dt);
        }
        let vel = view.vel;
        let prev = [view.cam.x, view.cam.y, view.cam.z];
        integrate(&mut view.cam, vel, mode, dt, &defs.camera, &map.0, ctx.walls.as_ref().map(|w| &w.0));
        let moved_horiz = (view.cam.x - prev[0]).hypot(view.cam.y - prev[1]);
        let moved_speed = if dt > 1e-6 { moved_horiz / dt } else { 0.0 };
        let moved_3d = if dt > 1e-6 { moved_horiz.hypot(view.cam.z - prev[2]) / dt } else { 0.0 };
        let on_foot = mode != Mode::Fly && view.cam.top.is_none();
        view.sprinting = (on_foot && held.run && moved_speed > c.walk_speed * 1.1)
            || (mode == Mode::Fly && view.cam.top.is_none() && held.run && moved_3d > c.fly_speed * 1.1);
        let gait = if view.sprinting { "run" } else { "walk" };
        let interval = defs.audio.step_interval_s.get(gait).copied().unwrap_or(0.45);
        if s.head_bob && on_foot && mode == Mode::Walk && moved_speed > 0.25 {
            let cadence_hz = 1.0 / interval.max(0.15);
            view.bob_phase = (view.bob_phase + dt * std::f64::consts::TAU * cadence_hz).rem_euclid(std::f64::consts::TAU);
            view.bob_amp = smooth(view.bob_amp, if view.sprinting { 0.024 } else { 0.016 }, 0.10, dt);
        } else {
            view.bob_amp = smooth(view.bob_amp, 0.0, 0.12, dt);
        }
        if audio::step_cadence(&mut view.step_clock, dt, interval, on_foot && moved_speed > 0.25) {
            view.step_side = !view.step_side;
            let pan = if view.step_side { 0.07 } else { -0.07 };
            let gain = defs.audio.step_gain.get(gait).copied().unwrap_or(0.5);
            let indoor = audio::is_indoor(&map.0, view.cam.eye(defs.camera.top_height));
            let pos2 = [view.cam.x, view.cam.y];
            let surface = map
                .0
                .surfaces
                .iter()
                .find(|sf| render_kit::plane::inside(&sf.rings, pos2))
                .map_or("", |sf| sf.kind.as_str());
            let cue = audio::step_cue(surface, indoor, sim::body::Mode::Ground, ctx.conditions.weather.wet);
            let pitch = if view.sprinting { 1.05 } else { 0.98 };
            sound.write(audio::Play::world_spatial(cue, gain, pan, false).with_pitch(pitch));
            if view.sprinting && mode == Mode::Walk {
                let roll = if view.step_side { 0.22 } else { -0.22 };
                view.kick(0.0, -0.18, roll, 0.0, -0.012);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn place(
    mut view: ResMut<View>,
    time: Res<Time<Real>>,
    defs: Res<Defs>,
    settings: Res<Settings>,
    lens: Res<Lens>,
    map: Res<TheMap>,
    walls: Option<Res<Walls>>,
    shown: Option<Res<crate::play::figures::Shown>>,
    play: Option<Res<crate::play::Play>>,
    zoom: Option<Res<super::zoom::Zoom>>,
    world_gen: Res<crate::WorldGen>,
    mut seen_gen: Local<u64>,
    mut last_proj: Local<Option<(Option<f64>, f64)>>,
    mut cams: Query<(&mut Transform, &mut Projection, Option<&mut bevy::anti_alias::taa::TemporalAntiAliasing>), (With<Camera3d>, Without<crate::ui::minimap::PlanCamera>)>,
) {
    if *seen_gen != world_gen.0 {
        *seen_gen = world_gen.0;
        *last_proj = None;
    }
    let e = &defs.camera;
    let z = zoom.map_or(1.0, |z| z.current);
    let dt = time.delta_secs_f64().min(0.1);
    let terrain = map.0.terrain.as_ref();
    let base_ground = |p| terrain.map_or(0.0, |t| t.at(p)) + shown.as_ref().map_or(0.0, |s| s.surface_lift(p));
    let ground = |p| {
        let g = base_ground(p);
        play.as_ref().and_then(|pl| pl.camera_roof_floor(p)).map_or(g, |rz| g.max(rz))
    };
    let solid = walls.as_ref().map(|w| &w.0);
    let is_top = view.cam.top.is_some();
    let mut snapped = std::mem::take(&mut view.snapped);
    let third = view.mode == Mode::Third && !is_top;
    let turn_rate = (view.yaw_vel + view.mouse_yaw_rate * 0.55) / defs.controls.turn_speed.max(1.0);
    let turn_k = turn_rate.clamp(-1.4, 1.4);
    let target_bank = if is_top {
        0.0
    } else if view.mode == Mode::Fly {
        let speed = view.vel[0].hypot(view.vel[1]);
        let move_k = (speed / defs.controls.fly_speed.max(1.0)).clamp(0.0, 1.4);
        (-view.strafe_input * 1.4 * move_k - turn_k * 1.75).clamp(-3.2, 3.2)
    } else if view.mode == Mode::Walk {
        let strafe_b = if view.moving_keys { -view.strafe_input * if view.sprinting { 0.85 } else { 0.50 } } else { 0.0 };
        let turn_b = -turn_k * if view.sprinting { 0.72 } else { 0.36 };
        (strafe_b + turn_b).clamp(-1.35, 1.35)
    } else if view.mode == Mode::Third {
        let strafe_b = if view.moving_keys { -view.strafe_input * if view.sprinting { 0.58 } else { 0.32 } } else { 0.0 };
        let turn_b = -turn_k * if view.sprinting { 0.52 } else { 0.25 };
        (strafe_b + turn_b).clamp(-0.95, 0.95)
    } else {
        0.0
    };
    let motion_scale = if settings.head_bob { 1.0 } else { 0.25 };
    let is_sneaking = view.sneaking && !is_top && view.mode != Mode::Fly;
    let is_sprinting = view.sprinting && !is_top;
    let (pitch_off, yaw_off, roll_off, fov_off, dip_off) =
        view.impulse.step(dt, target_bank, is_sneaking, is_sprinting, motion_scale);
    let anchor_cam = if let Some(a) = view.anchor {
        let mut c = view.cam.clone();
        c.x = a[0];
        c.y = a[1];
        c.z = a[2];
        c
    } else {
        view.cam.clone()
    };
    let burrow = if third { view.den_room.zip(view.body) } else { None };
    let was_burrow = view.burrow_cam;
    if burrow.is_some() != was_burrow {
        view.burrow_cam = burrow.is_some();
        view.veil = VEIL_PEAK;
        snapped = true;
        if was_burrow && burrow.is_none() {
            if let Some(yaw_deg) = view.exit_yaw_deg {
                view.cam.yaw = bearing(yaw_deg);
                view.cam.pitch = -26.0;
                view.boom = Boom::default();
                view.smooth_look = None;
            }
        }
    } else {
        view.veil = (view.veil - dt / VEIL_FADE_S).max(0.0);
    }
    if burrow.is_some() {
        view.boom = Boom::straight(BURROW_ARM_M);
        view.threat = None;
        view.threat_k = 0.0;
    } else if third {
        let head = anchor_cam.eye(e.top_height);
        let now_real = time.elapsed_secs_f64();
        let obstacles = play.as_ref().map_or_else(Vec::new, |p| p.camera_bodies([head[0], head[1]], 3.0, e.near + 0.1));
        let threats = play.as_ref().map_or_else(Vec::new, |p| p.camera_threats(e.frame_threat_m, now_real));
        let chosen = threats
            .iter()
            .find(|(id, _)| Some(*id) == view.threat)
            .or_else(|| threats.iter().min_by(|a, b| (a.1[0] - head[0]).hypot(a.1[1] - head[1]).total_cmp(&(b.1[0] - head[0]).hypot(b.1[1] - head[1]))))
            .copied();
        view.threat = chosen.map(|(id, _)| id);
        if let Some((_, tp)) = chosen {
            view.threat_yaw = threat_swing(view.cam.yaw, head, tp, e);
        }
        let threat_target = if chosen.is_some() { 1.0 } else { 0.0 };
        view.threat_k = if snapped { threat_target } else { smooth(view.threat_k, threat_target, e.frame_threat_s, dt) };
        let prefer = view.threat_yaw * view.threat_k;
        let zoom_eff = z * (1.0 + 0.12 * view.impulse.sneak) / (1.0 + 0.10 * view.impulse.sprint_arm) / (1.0 + e.frame_threat_pull * view.threat_k);
        let lift_want = foliage_lift(&anchor_cam, e, view.follow_scale, solid, view.boom.lift > FOLIAGE_HOLD_M * 0.1);
        let lift = if snapped { lift_want } else { smooth(view.boom.lift, lift_want, e.foliage_lift_s, dt) };
        let mut best = third_person_arm(&anchor_cam, e, Some(&ground), solid, zoom_eff, view.follow_scale, &obstacles, prefer, lift, view.boom);
        let reach_at = |y: f64, p: f64| third_person_reach(&anchor_cam, e, Some(&ground), solid, zoom_eff, view.follow_scale, &obstacles, y, p, lift);
        if let (Some((_, tp)), Some(p)) = (chosen, play.as_ref()) {
            let sees = |b: Boom| p.sight_clear(third_person_eye(&anchor_cam, e, b, view.follow_scale, Some(&ground), solid).0, tp);
            if !sees(best) {
                let min_arm = e.min_arm * view.follow_scale.clamp(0.25, 1.25);
                if let Some(lifted) = e.swing_pitch_deg.iter().map(|&p| Boom { arm: reach_at(best.yaw, p), yaw: best.yaw, pitch: p, lift }).find(|b| b.arm >= min_arm && sees(*b)) {
                    best = lifted;
                }
            }
        }
        let min_arm_eff = e.min_arm * view.follow_scale.clamp(0.25, 1.25);
        let eased = |tau: f64| (smooth(view.boom.yaw, best.yaw, tau, dt), smooth(view.boom.pitch, best.pitch, tau, dt));
        let (mut yaw, mut pitch) = if snapped { (best.yaw, best.pitch) } else { eased(e.swing_s) };
        let mut reach = reach_at(yaw, pitch);
        if !snapped && reach < view.boom.arm && reach < best.arm * BLOCKED_SHARE {
            (yaw, pitch) = if reach < min_arm_eff * 0.5 && best.arm >= min_arm_eff * 0.85 {
                (best.yaw, best.pitch)
            } else {
                eased(e.swing_s * BLOCKED_SWING_SHARE)
            };
            reach = reach_at(yaw, pitch);
        }
        let ease_tau = (e.arm_recover_s * 1.45).max(0.24);
        let arm = if snapped || reach < view.boom.arm { reach } else { smooth(view.boom.arm, reach, ease_tau, dt) };
        view.boom = Boom { arm, yaw, pitch, lift };
    } else {
        view.boom = Boom::default();
        view.threat = None;
        view.threat_k = 0.0;
    }
    let target_boost = if view.sprinting && !is_top {
        e.run_fov_boost * if view.mode == Mode::Fly { 0.85 } else { 1.0 }
    } else {
        0.0
    };
    view.fov_boost = smooth(view.fov_boost, target_boost, 0.14, dt);
    let subject = if third && burrow.is_none() { play.as_ref().and_then(|p| p.focus_subject()) } else { None };
    let (lens_want, aim) = match subject {
        Some(sp) => {
            let (eye, _) = third_person_eye(&anchor_cam, e, view.boom, view.follow_scale, Some(&ground), solid);
            let body = view.body.unwrap_or_else(|| anchor_cam.eye(e.top_height));
            let (l, a) = focus_lens(eye, body, sp, settings.fov.unwrap_or(lens.fov));
            (l, Some(a))
        }
        None => (1.0, None),
    };
    view.focus_lens = smooth(view.focus_lens, lens_want, FOCUS_EASE_S, dt);
    view.focus_k = smooth(view.focus_k, if aim.is_some() { 1.0 } else { 0.0 }, FOCUS_EASE_S, dt);
    if aim.is_some() {
        view.focus_aim = aim;
    } else if view.focus_k < 1e-3 {
        view.focus_aim = None;
        view.focus_k = 0.0;
        view.focus_lens = 1.0;
    }
    let fp_walk = view.mode == Mode::Walk && !is_top;
    let (fp_bob, fp_sway, fp_roll) = if fp_walk { gait_bob(view.bob_phase, view.bob_amp) } else { (0.0, 0.0, 0.0) };
    let (breath_y, breath_p) = if !is_top && view.mode != Mode::Fly {
        let (by, bp) = view.impulse.breath(motion_scale);
        if third { (by * 0.45, bp * 0.45) } else { (by, bp) }
    } else {
        (0.0, 0.0)
    };
    let sneak_drop = if third { -0.07 * view.follow_scale * view.impulse.sneak } else { 0.0 };
    let y_nudge = fp_bob + breath_y + sneak_drop + if !is_top && view.mode != Mode::Fly { dip_off } else { 0.0 };
    let base_fov = (settings.fov.unwrap_or(lens.fov) + view.fov_boost + if is_top { 0.0 } else { fov_off }).clamp(25.0, 120.0);
    let fov = base_fov / if third { view.focus_lens } else { z };
    let proj_key = (view.cam.top, fov);
    let proj_changed = last_proj.is_none_or(|(pt, pf)| {
        pt.map_or(view.cam.top.is_some(), |a| view.cam.top.is_none_or(|b| (a - b).abs() > 1e-4)) || (pf - fov).abs() > 1e-4
    });
    if proj_changed {
        *last_proj = Some(proj_key);
    }
    let total_pitch = pitch_off + breath_p;
    let total_roll = roll_off + fp_roll;
    let rot_off = if !is_top && (total_pitch.abs() > 1e-4 || yaw_off.abs() > 1e-4 || total_roll.abs() > 1e-4) {
        Some(Quat::from_euler(
            EulerRot::YXZ,
            (-yaw_off).to_radians() as f32,
            total_pitch.to_radians() as f32,
            total_roll.to_radians() as f32,
        ))
    } else {
        None
    };
    for (mut t, mut p, taa) in &mut cams {
        let mut tf = if let Some((room, body)) = burrow {
            burrow_at(&view.cam, &room, body, BURROW_ARM_M, view.body_reach, view.body_work)
        } else if third {
            third_person_at(&anchor_cam, e, view.boom, view.follow_scale, Some(&ground), solid)
        } else {
            view.cam.transform(e.top_height)
        };
        if y_nudge.abs() > 1e-5 {
            tf.translation.y += y_nudge as f32;
        }
        if fp_sway.abs() > 1e-5 {
            tf.translation += *tf.right() * fp_sway as f32;
        }
        if fp_walk {
            if let Some(w) = solid {
                let desired = from_bevy(tf.translation);
                let anchor = view.anchor.unwrap_or_else(|| view.cam.eye(e.top_height));
                let safe = w.push_out_safe(desired, e.near + 0.06, anchor);
                tf.translation = to_bevy(safe);
            }
        }
        if !is_top && burrow.is_none() {
            let mut eye = from_bevy(tf.translation);
            let min_z = ground([eye[0], eye[1]]) + e.clearance.max(0.34);
            if eye[2] < min_z {
                eye[2] = min_z;
            }
            if third {
                let origin = boom_origin(&anchor_cam, e, view.follow_scale, view.boom.lift);
                if let Some(w) = solid {
                    let r = sweep_radius(e);
                    let anchor = anchor_cam.eye(e.top_height);
                    let start = w.push_out_safe(origin, r, anchor);
                    eye = w.push_out_safe(eye, r, start);
                }
            }
            tf.translation = to_bevy(eye);
            if let Some(body) = view.body.filter(|_| third) {
                frame_body(&mut tf, to_bevy(body), base_fov);
            }
        }
        if let Some(m) = view.focus_aim.filter(|_| third && burrow.is_none() && view.focus_k > 1e-3) {
            let framed = Transform::from_translation(tf.translation).looking_at(to_bevy(m), Vec3::Y);
            tf.rotation = tf.rotation.slerp(framed.rotation, view.focus_k as f32);
        }
        if let Some(q) = rot_off {
            tf.rotation *= q;
        }
        *t = tf;
        if proj_changed {
            *p = view.cam.projection(fov, e.near, lens.far, e.top_height);
        }
        if snapped {
            if let Some(mut taa) = taa {
                taa.reset = true;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::views::{angle_delta, ease_glide};
    use crate::camera::zoom::{after, top_after};
    use crate::ui::hud::{clean_place_label, compass, format_hour, help_text, hint_entries, HintAction};
    use crate::ui::minimap;
    use crate::ui::settings::{action_label, key_label, slider_frac, Settings};

    #[test]
    fn framing_preserves_the_eye_and_keeps_space_below_the_player() {
        let mut camera = Transform::from_xyz(2.0, 1.0, 4.0).with_rotation(Quat::from_rotation_y(1.1));
        let eye = camera.translation;
        let rotation = camera.rotation;
        let body = eye + rotation * Vec3::new(0.0, -0.85, -1.2);
        frame_body(&mut camera, body, 70.0);
        let local = camera.rotation.inverse() * (body - eye);
        assert!(local.y.atan2(-local.z).to_degrees() > -18.0);
        assert_eq!(camera.translation, eye);
        let mut clear = Transform::IDENTITY;
        frame_body(&mut clear, Vec3::new(0.0, -0.3, -2.0), 70.0);
        assert_eq!(clear.rotation, Quat::IDENTITY);
    }

    #[test]
    fn focus_lens_keeps_the_badger_and_the_neighbour_in_frame() {
        let eye = [0.0, -2.4, 1.2];
        let me = [0.0, 0.0, 0.2];
        for subject in [[1.5, 3.5, 0.1], [-3.0, 2.0, 0.1], [0.4, 6.0, 0.15], [2.5, 0.5, 0.1]] {
            let (lens, aim) = focus_lens(eye, me, subject, 70.0);
            assert!((1.0..=FOCUS_LENS_MAX).contains(&lens));
            let half = (70.0f64 / lens).to_radians() * 0.5;
            let dir = |p: [f64; 3]| {
                let v = [p[0] - eye[0], p[1] - eye[1], p[2] - eye[2]];
                let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
                [v[0] / l, v[1] / l, v[2] / l]
            };
            let a = dir(aim);
            for p in [me, subject] {
                let d = dir(p);
                let off = (a[0] * d[0] + a[1] * d[1] + a[2] * d[2]).clamp(-1.0, 1.0).acos();
                assert!(off < half, "{p:?} sits {:.1} deg off centre in a {:.1} deg half view", off.to_degrees(), half.to_degrees());
            }
        }
        let (far, _) = focus_lens(eye, me, [0.3, 6.0, 0.15], 70.0);
        let (near, _) = focus_lens(eye, me, [-3.0, 1.0, 0.1], 70.0);
        assert!(far > near && far > 1.5, "a distant neighbour is brought closer ({far:.2} vs {near:.2})");
    }

    fn straight_reach(cam: &Cam, e: &CameraDef, ground: Option<&dyn Fn([f64; 2]) -> f64>, walls: Option<&Solids>, scale: f64) -> f64 {
        third_person_reach(cam, e, ground, walls, 1.0, scale, &[], 0.0, 0.0, 0.0)
    }

    fn test_defs() -> Defs {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        Defs::load().expect("render defs load")
    }

    #[test]
    fn diagonal_move_matches_cardinal_speed() {
        let defs = test_defs();
        let map = Map::default();
        let mut c_card = Cam::at(0.0, 0.0, 0.0, 0.0, defs.camera.eye);
        let mut c_diag = Cam::at(0.0, 0.0, 0.0, 0.0, defs.camera.eye);
        let v_card = target_velocity(&c_card, Held { forward: true, ..default() }, Mode::Walk, &defs.controls, &defs.camera);
        let v_diag = target_velocity(&c_diag, Held { forward: true, right: true, ..default() }, Mode::Walk, &defs.controls, &defs.camera);
        integrate(&mut c_card, v_card, Mode::Walk, 1.0, &defs.camera, &map, None);
        integrate(&mut c_diag, v_diag, Mode::Walk, 1.0, &defs.camera, &map, None);
        let d_card = c_card.x.hypot(c_card.y);
        let d_diag = c_diag.x.hypot(c_diag.y);
        assert!((d_card - defs.controls.walk_speed).abs() < 1e-6);
        assert!((d_diag - defs.controls.walk_speed).abs() < 1e-6);
    }

    #[test]
    fn third_person_arm_clamps_above_ground_and_top_speed_scales() {
        let defs = test_defs();
        let cam_up = Cam::at(0.0, 0.0, 0.0, 60.0, defs.camera.eye);
        let arm = straight_reach(&cam_up, &defs.camera, None, None, 1.0);
        assert!(arm < defs.camera.follow);
        let tf = third_person_at(&cam_up, &defs.camera, Boom::straight(arm), 1.0, None, None);
        assert!(tf.translation.y >= defs.camera.clearance as f32 - 1e-4);

        let raised = |_: [f64; 2]| 0.14;
        let shorter = straight_reach(&cam_up, &defs.camera, Some(&raised), None, 1.0);
        assert!(shorter < arm);
        let (eye, _) = third_person_eye(&cam_up, &defs.camera, Boom::straight(arm), 1.0, Some(&raised), None);
        assert!(eye[2] >= 0.14 + defs.camera.clearance);

        let cam_level = Cam::at(0.0, 0.0, 0.0, 0.0, 0.3);
        let arm_person = straight_reach(&cam_level, &defs.camera, None, None, 1.0);
        let arm_small = straight_reach(&cam_level, &defs.camera, None, None, 0.5);
        assert!((arm_small - arm_person * 0.5).abs() < 1e-6);

        let tf_clamped = third_person_at(&cam_up, &defs.camera, Boom::straight(defs.camera.follow), 1.0, None, None);
        let pivot = crate::camera::to_bevy([0.0, 0.0, defs.camera.eye + defs.camera.third_lift]);
        let to_pivot = (pivot - tf_clamped.translation).normalize();
        assert!(tf_clamped.forward().dot(to_pivot) > 0.99);

        let cam_vert = Cam::at(0.0, 0.0, 0.0, 89.0, 0.2);
        let tf_vert = third_person_at(&cam_vert, &defs.camera, Boom::straight(0.0), 1.0, None, None);
        assert!(tf_vert.rotation.is_finite() && tf_vert.translation.is_finite());

        let mut eave = render_kit::Mesh::default();
        eave.positions.extend_from_slice(&[
            [-2.0, -3.0, 1.92], [2.0, -3.0, 1.92], [2.0, -1.0, 1.92],
            [-2.0, -3.0, 1.92], [2.0, -1.0, 1.92], [-2.0, -1.0, 1.92],
        ]);
        eave.positions.extend_from_slice(&[
            [-2.0, -1.2, 1.90], [2.0, -1.2, 1.90], [2.0, -1.2, 2.50],
            [-2.0, -1.2, 1.90], [2.0, -1.2, 2.50], [-2.0, -1.2, 2.50],
        ]);
        let eave_solids = Solids::new(&[&eave], 4.0, None);
        let cam_eave = Cam::at(0.0, 0.0, 0.0, 0.0, defs.camera.eye);
        let arm_clear = straight_reach(&cam_eave, &defs.camera, None, None, 1.0);
        let arm_eave = straight_reach(&cam_eave, &defs.camera, None, Some(&eave_solids), 1.0);
        assert!(arm_eave < arm_clear * 0.5, "upper whisker should pull in clear of overhang: {arm_eave} vs {arm_clear}");

        let cam_xy = [10.0, -20.0];
        let off = [80.0, -60.0];
        let (old_s, new_s, win_h, yaw) = (200.0, 100.0, 400.0, 90.0);
        let next_xy = crate::camera::zoom::top_zoom_at(cam_xy, off, old_s, new_s, win_h, yaw);
        let y = yaw.to_radians();
        let world_under = |c: [f64; 2], span: f64| {
            let k = span / win_h;
            let (mx, my) = (off[0] * k, -off[1] * k);
            [c[0] + y.cos() * mx + y.sin() * my, c[1] - y.sin() * mx + y.cos() * my]
        };
        let wb = world_under(cam_xy, old_s);
        let wa = world_under(next_xy, new_s);
        assert!((wb[0] - wa[0]).abs() < 1e-6 && (wb[1] - wa[1]).abs() < 1e-6);

        let line_scroll = bevy::input::mouse::AccumulatedMouseScroll { unit: bevy::input::mouse::MouseScrollUnit::Line, delta: Vec2::new(0.0, 2.0) };
        let px_scroll = bevy::input::mouse::AccumulatedMouseScroll { unit: bevy::input::mouse::MouseScrollUnit::Pixel, delta: Vec2::new(0.0, 30.0) };
        assert!((crate::camera::zoom::scroll_steps(&line_scroll) - 2.0).abs() < 1e-6);
        assert!((crate::camera::zoom::scroll_steps(&px_scroll) - 0.5).abs() < 1e-6);

        let mut c_near = Cam::at(0.0, 0.0, 0.0, 0.0, defs.camera.eye);
        c_near.top = Some(defs.camera.top_span * 0.5);
        let mut c_far = Cam::at(0.0, 0.0, 0.0, 0.0, defs.camera.eye);
        c_far.top = Some(defs.camera.top_span * 2.0);
        let v_near = target_velocity(&c_near, Held { forward: true, ..default() }, Mode::Fly, &defs.controls, &defs.camera);
        let v_far = target_velocity(&c_far, Held { forward: true, ..default() }, Mode::Fly, &defs.controls, &defs.camera);
        assert!(v_far[1] > v_near[1] * 3.5);

        let c_low = Cam::at(0.0, 0.0, 0.0, 0.0, 2.0);
        let c_high = Cam::at(0.0, 0.0, 0.0, 0.0, 120.0);
        let v_low = target_velocity(&c_low, Held { forward: true, ..default() }, Mode::Fly, &defs.controls, &defs.camera);
        let v_high = target_velocity(&c_high, Held { forward: true, ..default() }, Mode::Fly, &defs.controls, &defs.camera);
        assert!(v_high[1] > v_low[1] * 2.0);
        let v_up = target_velocity(&c_low, Held { up: true, ..default() }, Mode::Fly, &defs.controls, &defs.camera);
        assert!(v_up[2] > 0.0 && v_up[2] < v_low[1]);
    }

    #[test]
    fn zoom_compensated_look_and_top_pan_math() {
        let defs = test_defs();
        let s = Settings::defaults(&defs).expect("defaults");
        let mut c1 = Cam::at(0.0, 0.0, 0.0, 0.0, defs.camera.eye);
        let mut c4 = c1;
        look(&mut c1, 20.0, -10.0, &defs.controls, &s, 1.0);
        look(&mut c4, 20.0, -10.0, &defs.controls, &s, 4.0);
        assert!((c1.yaw - c4.yaw * 4.0).abs() < 1e-6);
        assert!((c1.pitch - c4.pitch * 4.0).abs() < 1e-6);
        let mut c_top = Cam::at(0.0, 0.0, 0.0, -15.0, defs.camera.eye);
        c_top.top = Some(200.0);
        look(&mut c_top, 10.0, 25.0, &defs.controls, &s, 1.0);
        assert!(c_top.yaw > 0.0);
        assert_eq!(c_top.pitch, -15.0);
        let d0 = top_pan_delta(100.0, 50.0, 200.0, 400.0, 0.0);
        assert!((d0[0] + 50.0).abs() < 1e-6 && (d0[1] - 25.0).abs() < 1e-6);
        let d90 = top_pan_delta(0.0, 100.0, 200.0, 400.0, 90.0);
        assert!((d90[0] - 50.0).abs() < 1e-6 && d90[1].abs() < 1e-6);
        let mut c_spike = Cam::at(0.0, 0.0, 0.0, 0.0, defs.camera.eye);
        look(&mut c_spike, 5000.0, 0.0, &defs.controls, &s, 1.0);
        assert!(c_spike.yaw <= 250.0 * defs.controls.look + 1e-6);
    }

    #[test]
    fn viewpoint_glide_math_takes_shortest_arc() {
        assert!((angle_delta(350.0, 10.0) - 20.0).abs() < 1e-6);
        assert!((angle_delta(10.0, 350.0) + 20.0).abs() < 1e-6);
        assert_eq!(ease_glide(0.0), 0.0);
        assert_eq!(ease_glide(1.0), 1.0);
        assert!((ease_glide(0.5) - 0.5).abs() < 1e-6);
        assert!(ease_glide(0.1) < 0.1 && ease_glide(0.9) > 0.9);
    }

    #[test]
    fn smooth_zoom_and_top_span_work() {
        let defs = test_defs();
        let z = after(1.0, 1.0, &defs.camera.zoom);
        assert!(z > 1.0 && z <= defs.camera.zoom.range[1]);
        let s = top_after(defs.camera.top_span, 1.0, &defs.camera.zoom, defs.camera.top_span_range);
        assert!(s < defs.camera.top_span && s >= defs.camera.top_span_range[0]);
        let mid = smooth(0.0, 10.0, 0.1, 0.1);
        assert!(mid > 5.0 && mid < 10.0);
        assert_eq!(smooth(0.0, 10.0, 0.0, 0.1), 10.0);
    }

    #[test]
    fn settings_scroll_volume_conflicts_and_safe_reset() {
        let defs = test_defs();
        let mut s = Settings::defaults(&defs).expect("defaults");
        assert!(s.keys.contains_key("help"));
        assert!(s.keys.contains_key("hud"));
        assert!(s.keys.contains_key("greet"));
        assert_eq!(key_label(KeyCode::KeyW), "W");
        assert_eq!(key_label(KeyCode::ShiftLeft), "Left Shift");
        assert_eq!(key_label(KeyCode::Digit1), "1");
        assert_eq!(key_label(KeyCode::Minus), "-");
        assert_eq!(key_label(KeyCode::NumpadAdd), "Num +");
        assert_eq!(key_label(KeyCode::Numpad4), "Num 4");
        assert!((slider_frac(0.5, 0.0, 1.0) - 0.5).abs() < 1e-6);
        assert!(s.conflicts("forward").is_empty());
        assert_eq!(action_label("hud"), "Toggle HUD");
        assert_eq!(action_label("mode"), "Camera mode");
        assert_eq!(action_label("save"), "Quick save");
        let viewer_hints = hint_entries(&s, None);
        assert_eq!(viewer_hints.len(), 4);
        assert_eq!(viewer_hints[0].2, HintAction::Help);
        assert_eq!(viewer_hints[1].2, HintAction::Hud);
        s.keys.insert("back".into(), KeyCode::KeyW);
        assert!(s.conflicts("forward").iter().any(|c| c == "Move back"));
        let back_idx = s.ordered_keys().iter().position(|k| k == "back").unwrap();
        s.line = crate::ui::settings::LINES.len() + back_idx;
        assert!(s.reset_selected(&defs));
        assert_eq!(s.keys.get("back"), Some(&KeyCode::KeyS));
        assert!(!s.reset_selected(&defs));
        s.line = 4;
        assert!(s.change(1.0, false, &defs));
        assert!(s.fov.is_some());
        assert!(s.reset_selected(&defs));
        assert!(s.fov.is_none());
        assert!(!s.reset_selected(&defs));
        s.line = 0;
        s.volume = defs.ui.volume[0];
        assert!(!s.change(-1.0, false, &defs));
        assert!(s.reset_selected(&defs));
        assert_eq!(crate::ui::settings::section_before(0, &s.ordered_keys()), Some("AUDIO"));
        assert_eq!(crate::ui::settings::section_before(2, &s.ordered_keys()), Some("CAMERA & DISPLAY"));
        assert_eq!(crate::ui::settings::section_of(1, &s.ordered_keys()), "AUDIO");
        assert_eq!(crate::ui::settings::section_of(5, &s.ordered_keys()), "CAMERA & DISPLAY");
        assert_eq!(crate::ui::settings::section_of(crate::ui::settings::LINES.len() + 2, &s.ordered_keys()), "CONTROLS — MOVEMENT");

        assert!(s.head_bob);
        s.line = 8;
        assert!(s.change(1.0, true, &defs));
        assert!(!s.head_bob);
        assert!(s.reset_selected(&defs));
        assert!(s.head_bob);
        let ord = s.ordered_keys();
        let starts = crate::ui::settings::category_starts(&ord);
        for (cat_idx, &row_start) in starts.iter().enumerate() {
            assert_eq!(crate::ui::settings::category_of(row_start, &ord), cat_idx);
        }

        let n = s.rows(&defs).len();
        assert_eq!(n, s.row_count());
        assert_eq!(crate::ui::settings::section_before(n - 1, &s.ordered_keys()), Some("RESET"));
        s.line = n - 1;
        s.keep_visible(n, defs.ui.settings_visible);
        assert!(s.scroll + defs.ui.settings_visible >= n);
        let orig_vol = s.volume;
        let orig_amb = s.ambient_volume;
        s.line = 0;
        assert!(s.change(-1.0, false, &defs));
        assert!(s.volume < orig_vol);
        s.line = 1;
        assert!(s.change(-1.0, false, &defs));
        assert!(s.ambient_volume < orig_amb);
        s.line = n - 1;
        assert!(!s.change(-1.0, false, &defs));
        assert!(!s.change(1.0, false, &defs));
        assert!(s.volume < orig_vol);
        assert!(s.change(1.0, true, &defs));
        assert!(s.confirm_reset && s.volume < orig_vol);
        assert!(s.change(1.0, true, &defs));
        assert!(!s.confirm_reset);
        assert!((s.volume - orig_vol).abs() < 1e-9);
        assert!((s.ambient_volume - orig_amb).abs() < 1e-9);
    }

    #[test]
    fn compass_time_help_and_minimap_rect() {
        let defs = test_defs();
        let s = Settings::defaults(&defs).expect("defaults");
        assert_eq!(compass(0.0), "N");
        assert_eq!(compass(45.0), "NE");
        assert_eq!(compass(90.0), "E");
        assert_eq!(compass(180.0), "S");
        assert_eq!(compass(270.0), "W");
        assert_eq!(compass(359.0), "N");
        assert_eq!(format_hour(14.5), "14:30");
        assert_eq!(format_hour(0.0), "00:00");
        assert_eq!(crate::ui::format_date(2026, 172), "Jun 21");
        assert_eq!(crate::ui::title_case("ward 4"), "Ward 4");
        assert_eq!(crate::ui::title_case("red_squirrel"), "Red squirrel");
        let mut exp = crate::play::explore::Explored::new(250.0, 5.0);
        exp.see([245.0, 245.0], 25.0);
        let (ec, eside) = exp.bounds(25.0).expect("explored bounds");
        assert!(eside <= 500.0 + 1e-6);
        assert!(ec[0] + eside * 0.5 <= 250.0 + 1e-6 && ec[0] - eside * 0.5 >= -250.0 - 1e-6);
        assert!(ec[1] + eside * 0.5 <= 250.0 + 1e-6 && ec[1] - eside * 0.5 >= -250.0 - 1e-6);
        assert_eq!(clean_place_label("de_0045 (commercial_strip), Nordrhein-Westfalen, Germany"), "Nordrhein-Westfalen, Germany");
        assert_eq!(clean_place_label("Berlin, Germany"), "Berlin, Germany");
        let h_play = help_text(&s, true, true);
        assert!(h_play.contains("Greet"));
        assert!(h_play.contains("F2"));
        assert!(h_play.contains("F10"));
        assert!(h_play.contains("Tab"));
        assert!(!h_play.contains("Follow NPC"));
        assert!(!h_play.contains("free fly"));
        assert!(!h_play.contains("cutaway"));
        assert!(!h_play.contains("Reachability"));
        assert!(!h_play.contains("Skip time"));
        assert!(!h_play.contains("viewpoint"));
        assert!(h_play.contains("MMB"));
        let (sx, sy, sside) = minimap::rect(1280.0, 800.0, 1.0, false, false, &defs.ui);
        assert!((sx - (1280.0 - defs.ui.margin - defs.ui.minimap_px)).abs() < 1e-6);
        assert!((sy - defs.ui.margin).abs() < 1e-6);
        assert_eq!(sside, defs.ui.minimap_px);
        let (sx_scaled, _, sside_scaled) = minimap::rect(1280.0, 800.0, 1.5, false, false, &defs.ui);
        assert!((sx_scaled + sside_scaled + defs.ui.margin - (1280.0 / 1.5)).abs() < 1e-6);
        let (bx, by, bside) = minimap::rect(1280.0, 800.0, 1.0, true, false, &defs.ui);
        assert!(bside > sside);
        assert!(((bx + bside * 0.5) - 640.0).abs() < 1e-6);
        assert!(((by + bside * 0.5) - 400.0).abs() < 1e-6);
        let sw = minimap::sidebar_width(1280.0, 1.0);
        let (sbx, _, sbside) = minimap::rect(1280.0, 800.0, 1.0, true, true, &defs.ui);
        assert!(sbx >= defs.ui.margin + sw + defs.ui.margin - 1e-6);
        assert!(sbx + sbside <= 1280.0 - defs.ui.margin + 1e-6);
        let mut acc = 0.0;
        let mut last_att = -10.0;
        assert!(crate::play::overlay::classify_damage(0.0005, 1.0, &mut acc, &mut last_att).is_none());
        assert!(crate::play::overlay::classify_damage(0.10, 1.1, &mut acc, &mut last_att).is_some());
        let p = minimap::to_map([bx + bside * 0.5, by + bside * 0.5], (bx, by, bside), [12.0, -34.0, 2.0, bside]).unwrap();
        assert!((p[0] - 12.0).abs() < 1e-6 && (p[1] + 34.0).abs() < 1e-6);
        let arr = minimap::arrow_image(24);
        let bytes = arr.data.as_ref().expect("arrow pixel data");
        assert_eq!(bytes.len(), 24 * 24 * 4);
        let pixels = bytes.as_chunks::<4>().0;
        assert!(pixels.iter().any(|px| px[0] > 240 && px[3] == 255));
        assert!(pixels.iter().any(|px| px[0] < 30 && px[3] > 200));
        assert_eq!(minimap::nice_scale_m(55.0), 50.0);
        assert_eq!(minimap::nice_scale_m(110.0), 100.0);
        assert_eq!(minimap::nice_scale_m(5.0), 10.0);
        assert_eq!(crate::ui::hud::format_tris(35_230_516), "35.2M");
        assert_eq!(crate::ui::hud::format_tris(4_200), "4.2k");
        assert_eq!(crate::ui::hud::format_tris(500), "500");
        let mut far_cam = Cam::at(900.0, -900.0, 0.0, 0.0, 1.6);
        clamp_to_map(&mut far_cam, 250.0, false);
        assert_eq!((far_cam.x, far_cam.y), (310.0, -310.0));
        clamp_to_map(&mut far_cam, 250.0, true);
        assert_eq!((far_cam.x, far_cam.y), (250.0, -250.0));
        assert_eq!(crate::play::pause_items(false).first(), Some(&crate::play::PauseItem::Resume));
        assert_eq!(crate::play::pause_items(false).last(), Some(&crate::play::PauseItem::Quit));
        assert_eq!(crate::play::pause_items(true).first(), Some(&crate::play::PauseItem::Load));
        let mut s2 = Settings::defaults(&defs).expect("defaults");
        s2.line = 0;
        assert!(s2.set_slider_frac(0.5, &defs));
        assert!((s2.volume - 0.5).abs() < 1e-6);
        assert!(!s2.set_slider_frac(0.5, &defs));

        let mut imp = CameraImpulse::default();
        imp.kick(0.6, -2.0, 1.5, 2.0, -0.05);
        let (p1, _, r1, f1, d1) = imp.step(0.016, 1.0, false, true, 1.0);
        assert!(p1.is_finite() && r1.is_finite() && f1 > 0.0 && d1 < 0.0 && imp.sprint_arm > 0.0);
        for _ in 0..80 {
            imp.step(0.05, 0.0, true, false, 1.0);
        }
        assert!(imp.trauma == 0.0 && imp.sneak > 0.9);
        let (gb_v, gb_s, gb_r) = gait_bob(1.2, 0.02);
        assert!(gb_v.is_finite() && gb_s.is_finite() && gb_r.is_finite() && gb_v != 0.0);
        assert_eq!(gait_bob(1.2, 0.0), (0.0, 0.0, 0.0));
        assert_eq!(imp.breath(0.25), (0.0, 0.0));
        assert_eq!(crate::play::overlay::action_accent("swipe", &sim::act::Command::Swipe, "swipe"), crate::ui::COL_DANGER);
        assert_eq!(crate::play::overlay::action_accent("carry", &sim::act::Command::Carry, "steal from seat"), crate::ui::COL_DANGER);
        assert_eq!(crate::play::overlay::action_accent("use", &sim::act::Command::Eat, "eat"), crate::ui::COL_OK);
        let vig = crate::ui::vignette_image(32);
        let vbytes = vig.data.as_ref().expect("vignette data");
        assert_eq!(vbytes.len(), 32 * 32 * 4);
        assert_eq!(vbytes[(16 * 32 + 16) * 4 + 3], 0);
        assert!(vbytes[3] > 200);
        assert!(mode_pitch(Mode::Fly, false) > mode_pitch(Mode::Walk, false));
        assert!(mode_pitch(Mode::Walk, true) > mode_pitch(Mode::Fly, false));
    }

    #[test]
    fn third_person_boom_orbits_round_a_blocking_post_instead_of_collapsing() {
        let defs = test_defs();
        let e = &defs.camera;
        let mut post = render_kit::Mesh::default();
        for (y0, y1) in [(0.0, 0.0), (0.2, 0.2)] {
            post.positions.extend_from_slice(&[
                [-0.5, y0, 0.0], [0.5, y1, 0.0], [0.5, y1, 3.0],
                [-0.5, y0, 0.0], [0.5, y1, 3.0], [-0.5, y0, 3.0],
            ]);
        }
        let solids = Solids::new(&[&post], 4.0, None);
        let cam = Cam::at(0.0, -0.3, 180.0, 0.0, 0.4);
        assert!(straight_reach(&cam, e, None, Some(&solids), 1.0) < 0.2);
        let near = Cam::at(0.0, -1.0, 180.0, 0.0, 0.4);
        assert!(straight_reach(&near, e, None, Some(&solids), 1.0) < e.min_arm);
        let swung = third_person_arm(&near, e, None, Some(&solids), 1.0, 1.0, &[], 0.0, 0.0, Boom::default());
        assert!(swung.arm >= e.min_arm - 1e-6 && swung.yaw.abs() > 1.0 && swung.yaw.abs() < e.swing_max_deg, "post a metre back needs only a partial swing: {swung:?}");
        let boom = third_person_arm(&cam, e, None, Some(&solids), 1.0, 1.0, &[], 0.0, 0.0, Boom::default());
        assert!(boom.arm >= e.min_arm - 1e-6, "orbit should find a framing arm: {boom:?}");
        assert!(boom.yaw.abs() > 1.0 || boom.pitch > 1.0, "orbit should swing off the blocked line: {boom:?}");
        let (eye, _) = third_person_eye(&cam, e, boom, 1.0, None, Some(&solids));
        assert!(solids.ray([0.0, -0.3, eye[2]], eye).is_none_or(|t| t > 0.99), "orbited eye stays on the open side: {eye:?}");

        let again = third_person_arm(&cam, e, None, Some(&solids), 1.0, 1.0, &[], 0.0, 0.0, boom);
        assert!((again.yaw - boom.yaw).abs() < 0.5, "held swing is stable: {again:?} vs {boom:?}");

        let open = Cam::at(0.0, -30.0, 180.0, 0.0, 0.4);
        let free = third_person_arm(&open, e, None, Some(&solids), 1.0, 1.0, &[], 0.0, 0.0, boom);
        assert!(free.yaw.abs() < 0.5 && free.pitch.abs() < 0.5, "swing relaxes once clear: {free:?}");
    }

    #[test]
    fn inside_a_hedge_the_camera_stays_low_without_overhead_lift() {
        let defs = test_defs();
        let e = &defs.camera;
        assert_eq!(e.foliage_lift_m, 0.0);
        let (hx, hy, top) = (6.0f64, 0.45f64, 1.5f64);
        let soft = vec![crate::camera::collide::Soft::slab([0.0, 0.0], [1.0, 0.0], hx, hy, -0.1, top)];
        let solids = Solids::new(&[], 4.0, None).with_soft(soft, 4.0);
        let scale = 0.52;
        let ground = |_: [f64; 2]| 0.0;
        for yaw in [0.0, 90.0, 180.0, 300.0] {
            let cam = Cam::at(0.5, 0.1, yaw, -14.0, 0.685);
            let lift = foliage_lift(&cam, e, scale, Some(&solids), false);
            assert_eq!(lift, 0.0, "soft foliage must fade instead of lifting overhead for yaw {yaw}");
            let boom = third_person_arm(&cam, e, Some(&ground), Some(&solids), 1.0, scale, &[], 0.0, lift, Boom::default());
            let (eye, pivot) = third_person_eye(&cam, e, boom, scale, Some(&ground), Some(&solids));
            assert!(eye[2] < top, "eye {eye:?} stays at corridor height for yaw {yaw}");
            assert!(boom.arm >= e.min_arm * scale - 1e-6, "boom stays out at {boom:?}");
            let tf = third_person_at(&cam, e, boom, scale, Some(&ground), Some(&solids));
            let d = (crate::camera::to_bevy(pivot) - tf.translation).normalize();
            assert!(tf.forward().dot(d) > 0.9, "the animal must stay framed for yaw {yaw}");
            assert!(tf.forward().y > -0.55, "camera does not lock steeply overhead for yaw {yaw}");
        }
        let held = foliage_lift(&Cam::at(0.5, 0.6, 0.0, -14.0, 0.685), e, scale, Some(&solids), true);
        assert_eq!(held, 0.0);
        let open = foliage_lift(&Cam::at(0.5, -2.5, 0.0, -14.0, 0.685), e, scale, Some(&solids), false);
        assert_eq!(open, 0.0);
    }

    #[test]
    fn third_person_boom_stops_short_of_nearby_bodies() {
        let defs = test_defs();
        let e = &defs.camera;
        let cam = Cam::at(0.0, 0.0, 0.0, 0.0, 0.4);
        let pivot = third_person_pivot(&cam, e, 1.0);
        let body = ([0.0, -1.6, pivot[2]], 0.3 + e.near + 0.1);
        let reach = third_person_reach(&cam, e, None, None, 1.0, 1.0, &[body], 0.0, 0.0, 0.0);
        let (eye, _) = third_person_eye(&cam, e, Boom::straight(reach), 1.0, None, None);
        let gap = ((eye[0] - body.0[0]).powi(2) + (eye[1] - body.0[1]).powi(2) + (eye[2] - body.0[2]).powi(2)).sqrt();
        assert!(gap >= body.1 - 1e-6, "eye must stay outside the padded body sphere: gap {gap} r {}", body.1);
        assert!(reach < 1.6, "{reach}");
    }

    #[test]
    fn threat_framing_swings_so_player_and_threat_share_the_frame() {
        let defs = test_defs();
        let e = &defs.camera;
        let cam = Cam::at(0.0, 0.0, 0.0, 0.0, 0.4);
        let head = cam.eye(e.top_height);
        let threat = [5.0, 0.0, head[2]];
        let prefer = threat_swing(cam.yaw, head, threat, e);
        assert!(prefer > 30.0, "{prefer}");
        let boom = third_person_arm(&cam, e, None, None, 1.0 / (1.0 + e.frame_threat_pull), 1.0, &[], prefer, 0.0, Boom::default());
        let tf = third_person_at(&cam, e, boom, 1.0, None, None);
        let fwd = tf.forward();
        let half = 35f32.to_radians().cos();
        for p in [crate::camera::to_bevy(head), crate::camera::to_bevy(threat)] {
            let d = (p - tf.translation).normalize();
            assert!(fwd.dot(d) > half, "target {p:?} outside 70 deg frame from {:?}", tf.translation);
        }
    }

    #[test]
    fn burrow_camera_stays_inside_the_den_room_and_keeps_the_animal_in_frame() {
        let room = crate::play::below::DenRoom {
            c: [0.0, -2.2],
            f: [0.0, 1.0],
            z0: -1.25,
            w: 2.8,
            d: 2.4,
            h: 1.05,
            mouth: [0.0, 0.0, -0.5],
            throat: [0.0, -1.0, -1.25 + 0.44 * 0.85],
            r: 0.44,
        };
        let ground = 0.0;
        let check = |body: [f64; 3], yaw: f64| {
            let cam = Cam::at(body[0], body[1], yaw, -10.0, -1.0);
            let tf = burrow_at(&cam, &room, body, 1.05, 0.5, None);
            let eye = crate::camera::from_bevy(tf.translation);
            let inside = room.contains(eye, -0.12) || room.along(eye).1 <= room.r * 0.6;
            assert!(inside, "eye {eye:?} left the den for body {body:?} yaw {yaw}");
            assert!(eye[2] < ground - 0.2, "eye {eye:?} must stay under the lawn");
            let gap = ((eye[0] - body[0]).powi(2) + (eye[1] - body[1]).powi(2) + (eye[2] - body[2]).powi(2)).sqrt();
            assert!(gap >= 0.3, "eye pressed onto the animal: {gap:.2} body {body:?} yaw {yaw}");
            let d = (crate::camera::to_bevy(body) - tf.translation).normalize();
            assert!(tf.forward().dot(d) > 0.95, "animal must sit in the middle of the frame: body {body:?} yaw {yaw}");
        };
        for (bx, by, yaw) in [(0.0, -1.3, 0.0), (0.0, -1.3, 180.0), (1.2, -3.2, 90.0), (-1.25, -2.2, 270.0), (0.3, -1.8, 45.0)] {
            let body = [bx, by, -1.25 + 0.12];
            check(body, yaw);
            let eye = crate::camera::from_bevy(burrow_at(&Cam::at(bx, by, yaw, -10.0, -1.0), &room, body, 1.05, 0.5, None).translation);
            let flat = (eye[0] - bx).hypot(eye[1] - by);
            assert!(flat >= 0.7, "in the chamber the camera must stand back, got {flat:.2} m for body {body:?} yaw {yaw}");
        }
        for k in 1..=4 {
            let s = k as f64 / 5.0;
            let q = room.axis(s);
            for yaw in [0.0, 180.0, 90.0] {
                check([q[0], q[1], q[2] - room.r * 0.6], yaw);
            }
        }
    }

    #[test]
    fn in_a_cramped_earth_the_camera_looks_in_from_the_tunnel_throat() {
        let room = crate::play::below::DenRoom {
            c: [0.0, -1.5],
            f: [0.0, 1.0],
            z0: -1.3,
            w: 0.9,
            d: 1.05,
            h: 0.6,
            mouth: [0.0, 0.0, -0.58],
            throat: [0.0, -0.975, -1.3 + 0.252 * 1.08],
            r: 0.252,
        };
        for (bx, by, yaw) in [(0.0, -1.5, 0.0), (0.0, -1.5, 180.0), (0.3, -1.8, 90.0), (-0.3, -1.2, 270.0)] {
            let body = [bx, by, -1.3 + 0.15];
            let tf = burrow_at(&Cam::at(bx, by, yaw, -10.0, -1.0), &room, body, 1.05, 0.5, None);
            let eye = crate::camera::from_bevy(tf.translation);
            assert!(room.along(eye).1 <= room.r, "eye {eye:?} must sit in the tunnel for yaw {yaw}");
            assert!(eye[2] < -0.3, "eye {eye:?} must stay under the lawn");
            let gap = ((eye[0] - body[0]).powi(2) + (eye[1] - body[1]).powi(2) + (eye[2] - body[2]).powi(2)).sqrt();
            assert!((0.5..=1.2).contains(&gap), "eye {gap:.2} m from the badger for yaw {yaw}");
            let d = (crate::camera::to_bevy(body) - tf.translation).normalize();
            assert!(tf.forward().dot(d) > 0.95);
        }
    }

    #[test]
    fn in_a_one_metre_scrape_the_eye_never_sits_inside_the_badger() {
        let (h, r) = (0.55, 0.55 * 0.42);
        let room = crate::play::below::DenRoom {
            c: [0.0, -1.0],
            f: [0.0, 1.0],
            z0: -0.9,
            w: 1.0,
            d: 1.0,
            h,
            mouth: [0.0, -0.05, -0.6],
            throat: [0.0, -0.5, -0.9 + r * 1.08],
            r,
        };
        let (half_len, half_w, tall) = (0.5, 0.2, 0.35);
        for (bx, by) in [(0.0, -1.0), (0.0, -0.6), (0.2, -0.65), (-0.25, -1.2), (0.0, -1.3)] {
            for yaw in [0.0, 45.0, 90.0, 180.0, 270.0] {
                let cam = Cam::at(bx, by, yaw, -10.0, -1.0);
                let feet = room.z0 + 0.02;
                let body = [bx, by, feet + tall * 0.5];
                let tf = burrow_at(&cam, &room, body, 1.05, half_len, None);
                let eye = crate::camera::from_bevy(tf.translation);
                let fw = cam.forward();
                let fl = fw[0].hypot(fw[1]).max(1e-9);
                let (ax, ay) = (fw[0] / fl, fw[1] / fl);
                let (dx, dy) = (eye[0] - bx, eye[1] - by);
                let along = dx * ax + dy * ay;
                let side = -dx * ay + dy * ax;
                let pad = 0.08;
                let in_body = along.abs() <= half_len + pad && side.abs() <= half_w + pad && eye[2] >= feet - pad && eye[2] <= feet + tall + pad;
                assert!(!in_body, "eye {eye:?} inside the badger at {body:?} yaw {yaw}");
                let inside = room.contains(eye, 0.0) || room.along(eye).1 <= room.r;
                assert!(inside, "eye {eye:?} left the scrape for body {body:?} yaw {yaw}");
                let d = (crate::camera::to_bevy(body) - tf.translation).normalize();
                assert!(tf.forward().dot(d) > 0.95, "badger must stay framed at {body:?} yaw {yaw}");
            }
        }
    }

    #[test]
    fn walking_a_dug_bolt_hole_the_eye_stays_behind_the_badger() {
        let r = 0.23;
        let room = crate::play::below::DenRoom { c: [0.0, 1.2], f: [0.0, 1.0], z0: -1.0, w: (r + 0.12) * 2.0, d: 1.6, h: 0.55, mouth: [0.0, 4.0, -0.31], throat: [0.0, 2.0, -1.0 + r * 1.08], r };
        let mut seen = 0;
        for heading in [90.0f64, 270.0] {
            let fw = [heading.to_radians().cos(), heading.to_radians().sin()];
            for k in 0..=12 {
                let y = 1.25 + 2.15 * k as f64 / 12.0;
                let floor = if y <= 2.0 { room.z0 } else { room.z0 + (y - 2.0) / 2.0 * (-0.31 - r - room.z0 + 0.0) };
                let body = [0.0, y, floor + 0.17];
                let cam = Cam::at(0.0, y, 90.0 - heading, -10.0, -1.0);
                let f = cam.forward();
                if f[0] * fw[0] + f[1] * fw[1] < 0.5 {
                    continue;
                }
                let eye = crate::camera::from_bevy(burrow_at(&cam, &room, body, 1.05, 0.4, None).translation);
                let along = (eye[0] - body[0]) * fw[0] + (eye[1] - body[1]) * fw[1];
                assert!(along <= 0.06, "heading {heading} at y {y:.2}: the eye jumped in front of the badger ({along:.2} m ahead)");
                seen += 1;
            }
        }
        assert!(seen >= 20, "both walking directions were checked: {seen}");
    }

    #[test]
    fn a_digging_badger_is_framed_from_the_side_in_its_chamber() {
        for (w, d) in [(1.0, 1.05), (1.6, 1.8)] {
            let room = crate::play::below::DenRoom { c: [0.0, 0.0], f: [0.0, -1.0], z0: -1.0, w, d, h: 0.6, mouth: [0.0, -2.0, -0.3], throat: [0.0, -d * 0.5, -0.8], r: 0.25 };
            for face in [0.0f64, 90.0, 200.0] {
                let face_r = face.to_radians();
                let body = [0.0, 0.0, -0.85];
                let cam = Cam::at(0.0, 0.0, face + 180.0, -10.0, -0.8);
                let tf = burrow_at(&cam, &room, body, 1.05, 0.4, Some(face_r));
                let eye = crate::camera::from_bevy(tf.translation);
                let (dx, dy) = (eye[0] - body[0], eye[1] - body[1]);
                let off = dy.atan2(dx) - face_r;
                assert!(off.cos() > -0.3, "the dig is seen from the side or front, never from behind the rump: room {w}x{d} face {face} eye {eye:?}");
                assert!(room.contains(eye, -0.15), "the eye stays inside the chamber shell, never out in the soil: room {w}x{d} face {face} eye {eye:?}");
                let reach = (eye[0] - body[0]).hypot(eye[1] - body[1]);
                assert!(reach > 0.35, "the eye stands off the digging badger: room {w}x{d} face {face} reach {reach:.2}");
                if w > 1.5 {
                    assert!(reach > 0.55, "a lined chamber leaves room to stand back: face {face} reach {reach:.2}");
                }
                let d = (crate::camera::to_bevy(body) - tf.translation).normalize();
                assert!(tf.forward().dot(d) > 0.95, "the digging badger is framed: room {w}x{d} face {face}");
            }
        }
    }

    #[test]
    fn third_person_sphere_sweep_and_walk_near_plane_never_clip_thin_walls() {
        let defs = test_defs();
        let mut wall = render_kit::Mesh::default();
        wall.positions.extend_from_slice(&[
            [-3.0, 0.0, 0.0], [3.0, 0.0, 0.0], [3.0, 0.0, 3.0],
            [-3.0, 0.0, 0.0], [3.0, 0.0, 3.0], [-3.0, 0.0, 3.0],
            [-3.0, 0.215, 0.0], [3.0, 0.215, 0.0], [3.0, 0.215, 3.0],
            [-3.0, 0.215, 0.0], [3.0, 0.215, 3.0], [-3.0, 0.215, 3.0],
        ]);
        let solids = Solids::new(&[&wall], 4.0, None);
        let cam_flush = Cam::at(0.0, -0.15, 180.0, 0.0, 0.4);
        let boom_flush = third_person_arm(&cam_flush, &defs.camera, None, Some(&solids), 1.0, 1.0, &[], 0.0, 0.0, Boom::default());
        let (eye_flush, _) = third_person_eye(&cam_flush, &defs.camera, boom_flush, 1.0, None, Some(&solids));
        assert!(eye_flush[1] <= 0.0, "3rd-person eye must never tunnel past thin wall: {eye_flush:?}");

        let cam_back = Cam::at(0.0, -1.0, 180.0, 0.0, 0.4);
        let arm_back = straight_reach(&cam_back, &defs.camera, None, Some(&solids), 1.0);
        assert!((0.64..=0.72).contains(&arm_back), "arm should stop ~0.32m before wall: {arm_back}");
        let (eye_back, _) = third_person_eye(&cam_back, &defs.camera, Boom::straight(arm_back), 1.0, None, Some(&solids));
        assert!(eye_back[1] <= -0.16, "eye must stay on pivot side with near clearance: {eye_back:?}");

        let mut pipe = render_kit::Mesh::default();
        pipe.positions.extend_from_slice(&[
            [-0.04, 0.0, 0.0], [0.04, 0.0, 0.0], [0.04, 0.0, 0.08],
            [-0.04, 0.0, 0.0], [0.04, 0.0, 0.08], [-0.04, 0.0, 0.08],
        ]);
        let pipe_solids = Solids::new(&[&pipe], 4.0, None);
        let t_pipe = pipe_solids.sphere_sweep([0.0, -0.5, 0.04], [0.0, 0.5, 0.04], 0.10);
        assert!(t_pipe < 0.5, "small pipe segment must remain collidable: {t_pipe}");

        let anchor = [0.0, -0.05, 0.5];
        let safe = solids.push_out_safe([0.0, 0.05, 0.5], defs.camera.near + 0.06, anchor);
        assert!(safe[1] <= -(defs.camera.near + 0.06) + 1e-4, "walk eye must stay inside wall by near+0.06: {safe:?}");
    }

    #[test]
    fn level_push_out_slides_along_walls_and_ignores_ceilings_and_misses() {
        let mut wall = render_kit::Mesh::default();
        wall.positions.extend_from_slice(&[
            [0.0, -2.0, 0.0], [0.0, 2.0, 0.0], [0.0, 2.0, 3.0],
            [0.0, -2.0, 0.0], [0.0, 2.0, 3.0], [0.0, -2.0, 3.0],
        ]);
        wall.positions.extend_from_slice(&[
            [-5.0, -2.0, 1.8], [-1.0, -2.0, 1.8], [-1.0, 2.0, 1.8],
            [-5.0, -2.0, 1.8], [-1.0, 2.0, 1.8], [-5.0, 2.0, 1.8],
        ]);
        let solids = Solids::new(&[&wall], 4.0, None);
        let r = 0.25;
        let pushed = solids.push_out([-0.10, 0.0, 1.0], r, true);
        assert!((pushed[0] + r).abs() < 1e-5 && pushed[1].abs() < 1e-5 && (pushed[2] - 1.0).abs() < 1e-9);
        let under = solids.push_out([-3.0, 0.0, 1.60], r, true);
        assert!((under[0] + 3.0).abs() < 1e-6 && under[1].abs() < 1e-6);
        let miss = solids.push_out([-0.80, 0.0, 1.60], r, true);
        assert!((miss[0] + 0.80).abs() < 1e-6 && miss[1].abs() < 1e-6);
    }

    #[test]
    fn third_person_camera_stays_outside_parked_car_hull() {
        let defs = test_defs();
        let e = &defs.camera;
        let mut car = render_kit::Mesh::default();
        let (hx, hy, z0, z1) = (2.2f32, 0.9f32, 0.0f32, 1.5f32);
        let q = |m: &mut render_kit::Mesh, a: [f32; 3], b: [f32; 3], c: [f32; 3], d: [f32; 3]| {
            m.positions.extend_from_slice(&[a, b, c, a, c, d]);
        };
        let cs = [[-hx, -hy], [hx, -hy], [hx, hy], [-hx, hy]];
        for k in 0..4 {
            let (a, b) = (cs[k], cs[(k + 1) % 4]);
            q(&mut car, [a[0], a[1], z0], [b[0], b[1], z0], [b[0], b[1], z1], [a[0], a[1], z1]);
        }
        q(&mut car, [-hx, -hy, z1], [hx, -hy, z1], [hx, hy, z1], [-hx, hy, z1]);
        let solids = Solids::new(&[&car], 4.0, None);
        let cam = Cam::at(0.0, hy as f64 + 0.35, 0.0, 0.0, 0.35);
        let boom = third_person_arm(&cam, e, None, Some(&solids), 1.0, 0.75, &[], 0.0, 0.0, Boom::default());
        let (eye, _) = third_person_eye(&cam, e, boom, 0.75, None, Some(&solids));
        let inside_car = eye[0].abs() < hx as f64 + e.near && eye[1].abs() < hy as f64 + e.near && eye[2] < z1 as f64 + e.near;
        assert!(!inside_car, "eye must stay outside parked car with near clearance: {eye:?}");
    }

    #[test]
    fn video_next_slot_checks_dirs_and_mp4s() {
        let tmp = std::env::temp_dir().join(format!("mapview_vid_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(tmp.join("video-1")).unwrap();
        std::fs::write(tmp.join("video-2.mp4"), b"").unwrap();
        assert_eq!(crate::ui::video::next_video(&tmp), 3);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn compressed_third_person_arm_clamps_downward_pitch() {
        let defs = test_defs();
        let e = &defs.camera;
        let cam = Cam::at(0.0, 0.0, 0.0, -35.0, 0.65);
        let boom = Boom { arm: 0.12, yaw: 0.0, pitch: 24.0, lift: 0.0 };
        let tf = third_person_at(&cam, e, boom, 0.52, Some(&|_| 0.0), None);
        assert!(tf.forward().y >= -0.60, "compressed arm must not snap straight top-down: {:?}", tf.forward());
    }
}
