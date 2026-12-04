use bevy::prelude::*;
use sim::map::{MapData, Vec2 as MapVec2};

use crate::camera::FollowCamera;
use crate::controls::Controls;
use crate::drive::{self, Driver};
use crate::engine;
use crate::Settings;

use super::{ProbeRun, SandboxPlayer, ScriptRun};

pub(super) const MIN_DISTANCE: f32 = 0.45;
pub(super) const MAX_DISTANCE: f32 = 40.0;
pub(super) const OVERHEAD_MAX_DISTANCE: f32 = 400.0;
pub(super) const OVERHEAD_DEFAULT_DISTANCE: f32 = 90.0;
pub(super) const MAX_PITCH: f32 = 1.3;
pub(super) const MIN_PITCH: f32 = -0.75;
pub(super) const OVERHEAD_PITCH: f32 = 1.5;
pub(super) const DEFAULT_PITCH: f32 = 0.22;

const FREE_SPEED: f32 = 6.0;
const FREE_START_BACK: f32 = 7.0;
const FREE_START_UP: f32 = 9.0;
const FP_EYE_SHARE: f32 = 0.85;
const FP_AHEAD_SHARE: f32 = 0.42;
const FP_CLIMB_PITCH: f32 = 0.75;
const FP_WIDER: f32 = 0.15;
const FP_TURN_RATE: f32 = 7.0;
const CHASE_TURN_RATE: f32 = 2.2;
const ASSIST_AFTER_S: f32 = 0.8;
const ASSIST_FROM_MS: f32 = 0.3;
const ASSIST_RATE: f32 = 0.6;
const PULL_MS: f32 = 3.0;
const HIDE_M: f32 = 0.3;
const CRAMPED_M: f32 = 1.2;
const CRAMPED_PITCH: f32 = 1.0;
const FREE_ROOF_CLEAR_M: f32 = 6.0;
const FREE_ROOF_RADIUS_M: f32 = 10.0;

#[derive(Resource, Default, Debug, Clone, Copy)]
pub struct CameraAudit {
    pub frames: u32,
    pub inside: u32,
    pub close: u32,
    pub in_scenery: u32,
    pub adjusted: u32,
}

#[derive(Resource)]
pub struct SandboxView {
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
    pub zoom: f32,
    pub recentring: bool,
    pub max_distance: f32,
    pub max_pitch: f32,
    pub eye: f32,
    pub mode: CamMode,
    pub ground_mode: CamMode,
    pub look_pitch: f32,
    pub debug: bool,
    pub jolt: f32,
}

impl SandboxView {
    pub fn free_cam(&self) -> bool {
        self.mode == CamMode::Free
    }

    pub fn set_mode(&mut self, mode: CamMode) {
        if mode != CamMode::Free {
            self.ground_mode = mode;
        }
        self.mode = mode;
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CamMode {
    #[default]
    Third,
    First,
    Free,
}

impl CamMode {
    pub fn parse(s: &str) -> Option<CamMode> {
        match s.to_ascii_lowercase().as_str() {
            "third" | "3rd" | "follow" => Some(CamMode::Third),
            "first" | "1st" | "fp" => Some(CamMode::First),
            "free" => Some(CamMode::Free),
            _ => None,
        }
    }

    pub fn next(self, playing: bool) -> CamMode {
        match self {
            CamMode::Third => CamMode::First,
            CamMode::First if !playing => CamMode::Free,
            CamMode::First => CamMode::Third,
            CamMode::Free => CamMode::Third,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            CamMode::Third => "third person",
            CamMode::First => "first person",
            CamMode::Free => "free camera",
        }
    }
}

pub fn follow_distance(size: f32) -> f32 {
    (size * 2.9).clamp(0.8, 4.5)
}

pub fn follow_eye(size: f32) -> f32 {
    (size * 0.55).clamp(0.14, 0.6)
}

fn cramped_factor(plain: f32, far: f32) -> f32 {
    let tight = (far * 0.75).min(CRAMPED_M);
    ((tight - plain) / (tight - HIDE_M.min(tight * 0.5)).max(0.1)).clamp(0.0, 1.0)
}

fn look_pitch(view_pitch: f32, chase_pitch: f32, orbit_pitch: f32) -> f32 {
    view_pitch.min(0.0) + (orbit_pitch - chase_pitch.min(0.0))
}

pub fn yaw_for_heading(h: MapVec2) -> f32 {
    (-h.x).atan2(h.y)
}

fn ease_angle(a: f32, b: f32, k: f32) -> f32 {
    let d = (b - a + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
    a + d * k
}

fn roofs_near(map: &MapData, p: MapVec2, r: f32) -> f32 {
    let roofs = map
        .buildings
        .iter()
        .filter(|b| {
            let (lo, hi) = sim::map::bbox(&b.footprint);
            p.x >= lo.x - r && p.x <= hi.x + r && p.y >= lo.y - r && p.y <= hi.y + r
        })
        .map(|b| b.base_m + b.height + b.roof.rise_m);
    let trees = map.trees.iter().filter_map(|t| {
        let at = map.props.get(t.prop as usize)?.pos;
        ((at.x - p.x).hypot(at.y - p.y) <= r + t.crown_radius_m).then_some(map.ground_height(at) + t.height_m)
    });
    roofs.chain(trees).fold(map.ground_height(p), f32::max)
}

fn free_start_pose(yaw: f32, animal: Vec3) -> Transform {
    let at = animal + Vec3::new(yaw.sin(), 0.0, yaw.cos()) * FREE_START_BACK + Vec3::Y * FREE_START_UP;
    Transform::from_translation(at).looking_at(animal, Vec3::Y)
}

#[derive(Resource, Default)]
pub(crate) struct Chase {
    mode: Option<CamMode>,
    pivot: Vec3,
    up: engine::chain::Spring,
    rise: f32,
    feet: f32,
    room: f32,
    pitch: f32,
    tight: f32,
    unlooked: f32,
    glide: f32,
    lift: engine::chain::Spring,
    widen: engine::chain::Spring,
    cut: Vec4,
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(super) fn camera(
    controls: Res<Controls>,
    time: Res<Time>,
    mut view: ResMut<SandboxView>,
    prefs: Res<crate::prefs::Prefs>,
    settings: Res<Settings>,
    driver: Res<Driver>,
    script: Option<Res<ScriptRun>>,
    dev: Option<Res<crate::devlevel::DevWorld>>,
    probe: Option<Res<ProbeRun>>,
    mut audit: ResMut<CameraAudit>,
    mut player: Query<(&Transform, &SandboxPlayer, &mut Visibility), Without<FollowCamera>>,
    mut cam: Query<(&mut Transform, &mut Projection), With<FollowCamera>>,
    mut surfaces: ResMut<Assets<crate::surface::SurfaceMaterial>>,
    mut chase: ResMut<Chase>,
) {
    let (Ok((p, sp, mut model_vis)), Ok((mut t, mut proj))) = (player.single_mut(), cam.single_mut()) else { return };
    let entered = chase.mode.replace(view.mode) != Some(view.mode);
    if let Some(pose) = crate::camera::fixed_pose(&settings, driver.world.map()) {
        *t = pose;
        model_vis.set_if_neq(Visibility::Hidden);
        if let Projection::Perspective(pp) = proj.as_mut() {
            pp.fov = settings.cam_fov.map_or(1.0, f32::to_radians);
        }
        if entered {
            println!("cam-trace fixed: cam ({:.2},{:.2},{:.2}) ground-relative eye {:.2}; vertical FOV {:.3}deg; actor-follow and collision correction disabled", t.translation.x, -t.translation.z, t.translation.y, settings.fixed_camera.unwrap().2, settings.cam_fov.unwrap_or(1.0f32.to_degrees()));
        }
        return;
    }
    let p = *p;
    let dt = time.delta_secs();
    let k = |rate: f32| 1.0 - (-rate * dt).exp();
    match view.mode {
        CamMode::Third if controls.zoom > 0.0 && view.distance <= MIN_DISTANCE * 1.1 => view.set_mode(CamMode::First),
        CamMode::First if controls.zoom < 0.0 => {
            view.set_mode(CamMode::Third);
            view.zoom = (MIN_DISTANCE + 0.8) / view.distance;
        }
        _ => {}
    }
    let want_vis = if view.mode == CamMode::First || view.mode == CamMode::Third && chase.room <= HIDE_M && !entered { Visibility::Hidden } else { Visibility::Inherited };
    model_vis.set_if_neq(want_vis);
    if let Projection::Perspective(pp) = proj.as_mut() {
        let fov = settings.cam_fov.map(f32::to_radians).unwrap_or(prefs.fov.to_radians() + if view.mode == CamMode::First { FP_WIDER } else { 0.0 });
        if pp.fov != fov {
            pp.fov = fov;
        }
    }
    let steered = script.as_ref().is_some_and(|s| !s.script.finished) || probe.as_ref().is_some_and(|p| !p.probe.finished()) || dev.as_ref().is_some_and(|d| d.script.as_ref().is_some_and(|s| !s.finished()));
    let heading_yaw = yaw_for_heading(sp.heading);
    let (feet, fresh) = (p.translation.y, entered || (p.translation - chase.pivot).length() > 4.0);
    if fresh {
        (chase.pivot, chase.up, chase.rise, chase.glide) = (p.translation, engine::chain::Spring { x: feet, v: 0.0 }, 0.0, 0.0);
    } else {
        chase.rise += ((feet - chase.feet) / dt.max(1e-4) - chase.rise).clamp(-4.0, 4.0) * k(5.0);
    }
    chase.feet = feet;
    chase.up.x += chase.rise * dt;
    let y = chase.up.to(feet, 10.0, dt);
    chase.pivot = chase.pivot.lerp(p.translation, k(24.0)).with_y(y);
    match view.mode {
        CamMode::Free => {
            if entered {
                let mut at = free_start_pose(view.yaw, p.translation).translation;
                at.y = at.y.max(roofs_near(driver.world.map(), MapVec2::new(at.x, -at.z), FREE_ROOF_RADIUS_M) + FREE_ROOF_CLEAR_M);
                *t = Transform::from_translation(at).looking_at(p.translation, Vec3::Y);
            }
            let (yaw, pitch, _) = t.rotation.to_euler(EulerRot::YXZ);
            t.rotation = Quat::from_euler(EulerRot::YXZ, yaw + controls.look.x, (pitch + controls.look.y).clamp(-1.5, 1.5), 0.0);
            let fast = if controls.run { 4.0 } else { 1.0 };
            let moved = t.rotation * Vec3::new(controls.wish.x, 0.0, -controls.wish.y) + Vec3::Y * (controls.jump_held as i32 - controls.sneak as i32) as f32;
            t.translation += moved * FREE_SPEED * fast * dt;
            t.translation.y = t.translation.y.max(0.1);
            return;
        }
        CamMode::First => {
            let climbing = matches!(driver.body.mode, sim::motion::Mode::Climbing { .. });
            if steered {
                view.yaw = ease_angle(view.yaw, heading_yaw, if entered { 1.0 } else { k(FP_TURN_RATE) });
                let want_pitch = if climbing { FP_CLIMB_PITCH } else { 0.0 };
                view.look_pitch += (want_pitch - view.look_pitch) * k(4.0);
            } else {
                view.yaw += controls.look.x;
                view.look_pitch = (view.look_pitch + controls.look.y).clamp(-1.3, 1.3);
            }
            let len = driver.me().traits.length_m();
            let body = chase.pivot + Vec3::Y * (driver.body.shape.height * FP_EYE_SHARE).clamp(0.09, 0.9);
            let ahead = Vec3::new(-view.yaw.sin(), 0.0, -view.yaw.cos());
            let room = drive::with_open(&driver.world, body, || drive::camera_room(&driver, body, ahead, len * FP_AHEAD_SHARE));
            t.translation = body + ahead * room.0;
            let j = view.jolt;
            let (jy, jp) = if j > 0.001 { ((time.elapsed_secs() * 52.0).sin() * 0.045 * j, (time.elapsed_secs() * 41.0).cos() * 0.055 * j) } else { (0.0, 0.0) };
            view.jolt = (j - dt * 4.5).max(0.0);
            t.rotation = Quat::from_euler(EulerRot::YXZ, view.yaw + jy, view.look_pitch + jp, jy * 0.8);
            audit.frames += 1;
            audit.inside += drive::with_open(&driver.world, body, || drive::inside_building(&driver.world, t.translation)) as u32;
            return;
        }
        CamMode::Third => {}
    }
    if steered && matches!(settings.script.as_deref(), Some("route" | "explore")) && sp.speed > 0.2 {
        view.yaw = ease_angle(view.yaw, heading_yaw, k(CHASE_TURN_RATE));
    }
    chase.unlooked = if controls.look == Vec2::ZERO && sp.speed > ASSIST_FROM_MS { chase.unlooked + dt } else { 0.0 };
    let astray = ease_angle(0.0, heading_yaw - view.yaw, 1.0);
    let glide = if prefs.follow && settings.cam_yaw.is_none() && !steered && chase.unlooked > ASSIST_AFTER_S { (1.2 * astray).clamp(-ASSIST_RATE, ASSIST_RATE) } else { 0.0 };
    chase.glide += (glide - chase.glide) * k(3.0);
    view.yaw += chase.glide * dt;
    view.recentring = (view.recentring || controls.recentre) && controls.look == Vec2::ZERO && astray.abs() > 0.02;
    if view.recentring {
        view.yaw = ease_angle(view.yaw, heading_yaw, k(9.0));
        view.pitch += (DEFAULT_PITCH - view.pitch) * k(9.0);
    }
    view.yaw += controls.look.x;
    view.pitch = (view.pitch - controls.look.y).clamp(MIN_PITCH, view.max_pitch);
    let base = if view.zoom > 0.0 { view.zoom } else { 1.0 };
    let goal = (view.distance * base * (1.0 - controls.zoom)).clamp(MIN_DISTANCE, view.max_distance);
    let eased = view.distance + (goal - view.distance) * k(12.0);
    view.zoom = goal / eased.max(MIN_DISTANCE);
    view.distance = eased;
    let hung = matches!(driver.body.mode, sim::motion::Mode::Climbing { .. });
    let afloat = driver.world.afloat(driver.traits(), driver.pos()).is_some();
    let lift = chase.lift.to(if hung { 0.5 * driver.traits().length_m() } else { 0.0 }, 4.0, dt);
    let widen = 1.0 + chase.widen.to(if hung || afloat { 0.3 } else { 0.0 }, 3.0, dt);
    let target = chase.pivot + Vec3::Y * (view.eye + lift);
    let far = view.distance * widen;
    let w = &driver.world;
    let in_drain = w.in_drain(driver.pos(), driver.body.pos.z);
    let need = if in_drain { 0.78f32.max(view.pitch) } else { drive::pitch_over_ground(w, target, Vec3::new(view.yaw.sin(), 0.0, view.yaw.cos()), far).max(view.pitch) };
    chase.pitch = if fresh { need } else { chase.pitch + (need - chase.pitch) * k(if need > chase.pitch { 12.0 } else { 3.0 }) }.max(view.pitch);
    let back = |yaw: f32, pitch: f32| Vec3::new(yaw.sin() * pitch.cos(), pitch.sin(), yaw.cos() * pitch.cos());
    let (pitch, hard, soft) = drive::with_open(w, target, || {
        let (_, plain) = drive::camera_room(&driver, target, back(view.yaw, chase.pitch), far);
        let cramped = cramped_factor(plain, far);
        chase.tight = if fresh { cramped } else { chase.tight + (cramped - chase.tight) * k(5.0) };
        let pitch = chase.pitch + (CRAMPED_PITCH - chase.pitch).max(0.0) * chase.tight;
        let (hard, mut soft) = drive::camera_room(&driver, target, back(view.yaw, pitch), far);
        for (turn, trust) in [(0.15, 0.7), (0.35, 0.4), (0.6, 0.2)] {
            for side in [-1.0, 1.0] {
                let (_, room) = drive::camera_room(&driver, target, back(view.yaw + side * turn, pitch), far);
                soft = soft.min(far + (room - far) * trust);
            }
        }
        (pitch, hard, soft)
    });
    let rate = if soft < chase.room { 8.0 } else { 2.5 };
    let eased = chase.room + ((soft - chase.room) * k(rate)).max(-PULL_MS * dt);
    chase.room = if fresh { hard } else { eased.min(hard) };
    let eye = |room: f32| target + back(view.yaw, pitch) * room;
    let veiled = drive::with_open(w, target, || {
        let clear = |r: f32| !drive::inside_scenery(&driver, eye(r), target);
        let out = (0..).map(|k| chase.room + 0.01 * k as f32).take_while(|r| *r <= soft.min(hard) + 1e-3);
        let closer = (1..).map(|k| chase.room - 0.01 * k as f32).take_while(|r| *r > 0.12);
        chase.room = out.chain(closer).find(|r| clear(*r)).unwrap_or(0.15f32.min(chase.room));
        drive::veiled(&driver, target, back(view.yaw, pitch), chase.room)
    });
    t.translation = eye(chase.room);
    let size = driver.traits().length_m();
    let cut = if veiled { Vec4::new((chase.room * 10.0).round() / 10.0, 0.9 * size, 0.8 * size, 0.0) } else { Vec4::ZERO };
    if chase.cut != cut {
        chase.cut = cut;
        for (_, m) in surfaces.iter_mut() {
            m.extension.cut = cut;
        }
    }
    let j = view.jolt;
    let (jy, jp) = if j > 0.001 { ((time.elapsed_secs() * 52.0).sin() * 0.03 * j, (time.elapsed_secs() * 41.0).cos() * 0.035 * j) } else { (0.0, 0.0) };
    view.jolt = (j - dt * 4.5).max(0.0);
    let look = look_pitch(view.pitch, chase.pitch, pitch);
    t.rotation = Quat::from_euler(EulerRot::YXZ, view.yaw + jy, -look + jp, jy * 0.6);
    audit.frames += 1;
    audit.adjusted += (chase.room < far - 0.02) as u32;
    let (inside, close) = drive::with_open(w, target, || (drive::inside_building(w, t.translation), drive::near_wall(w, t.translation, drive::CAM_CLEARANCE * 0.5)));
    audit.inside += inside as u32;
    audit.close += close as u32;
    audit.in_scenery += drive::inside_scenery(&driver, t.translation, target) as u32;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_animals_are_not_cramped_in_open_space() {
        for length_m in [0.15, 0.21, 0.22, 0.25, 0.26, 0.32, 0.40, 0.60, 0.68, 0.75] {
            let far = follow_distance(length_m);
            assert_eq!(cramped_factor(far, far), 0.0);
            assert!(cramped_factor(HIDE_M * 0.5, far) > 0.9);
        }
        assert_eq!(cramped_factor(MIN_DISTANCE, MIN_DISTANCE), 0.0);
    }

    #[test]
    fn small_animals_can_look_ahead_and_up_over_flat_ground() {
        let map = sim::map::test_map();
        let w = sim::motion::World3D::build(&map);
        let at = w.map().spawn;
        let g = w.map().ground_height(at);
        for length_m in [0.15, 0.22, 0.26, 0.40, 0.68] {
            let eye = follow_eye(length_m);
            let far = follow_distance(length_m);
            let target = Vec3::new(at.x, g + eye, -at.y);
            let need = drive::pitch_over_ground(&w, target, Vec3::Z, far);
            assert!(need <= 0.0, "len {length_m}: need {need}");
            let arm = need.max(MIN_PITCH);
            assert!((look_pitch(MIN_PITCH, arm, arm) - MIN_PITCH).abs() < 1e-5);
            assert!((look_pitch(DEFAULT_PITCH, DEFAULT_PITCH, DEFAULT_PITCH) - DEFAULT_PITCH).abs() < 1e-5);
        }
    }
}
