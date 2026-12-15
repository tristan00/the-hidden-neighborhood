//! The window's camera: look by dragging (left or right button, or double-click to capture the
//! mouse), move with the bound keys (defs/render/controls.toml, rebound in the settings), run,
//! turn with keys, cycle walk / third person / fly, climb and sink in flight, top view, and Esc
//! to dismiss open overlays, release the mouse, unpause or quit. The walker and the flyer are held
//! out of solid pieces; the third-person camera pulls in immediately in front of solids and eases
//! smoothly back out when clear. Only the camera moves; nothing is hidden.

use super::collide::Solids;
use super::{bearing, Cam, Mode};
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

/// exponential smoothing from `current` toward `target` with time constant `tau` (s) over `dt` (s)
pub fn smooth(current: f64, target: f64, tau: f64, dt: f64) -> f64 {
    if tau <= 0.0 || dt <= 0.0 {
        return target;
    }
    let a = 1.0 - (-dt / tau).exp();
    current + (target - current) * a
}

/// the keys that move the camera, as held this frame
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

/// the camera's state in the window
#[derive(Resource)]
pub struct View {
    pub cam: Cam,
    pub mode: Mode,
    pub captured: bool,
    /// timestamp and cursor position of the previous left press (separates real double-clicks from quick distant clicks)
    pub last_click: Option<(f64, Option<Vec2>)>,
    /// suppresses `short_click` on release of a double-click that toggled mouse capture
    pub toggled_capture: bool,
    /// discards a single frame of raw mouse delta after cursor grab transitions to prevent OS lock spikes
    pub ignore_motion: bool,
    /// smoothed third-person camera boom distance (m)
    pub arm: f64,
    /// third-person boom scale factor (1.0 for an adult person, scaled down for small animals)
    pub follow_scale: f64,
    /// accumulated pointer travel (px) during a left-button hold (separates click from drag)
    pub drag_px: f64,
    /// suppresses look-drag and short-click when a left-button press started on the minimap/big-map overlay
    pub drag_suppressed: bool,
    /// true on the single frame a short non-drag left click was released outside overlays
    pub short_click: bool,
    /// true when any directional movement key is held this frame (cancels click-to-move)
    pub moving_keys: bool,
    /// true when the user actively steered or looked this frame (cancels camera glides)
    pub user_moved: bool,
    /// horizontal movement wish in map coordinates (length 0..=1), read directly by play mode
    pub wish: [f64; 2],
    /// whether the run key is held this frame
    pub want_run: bool,
    /// whether the camera/player is genuinely sprinting (drives sprint FOV boost without false triggers)
    pub sprinting: bool,
    /// smoothed free-camera velocity (m/s) in map coordinates
    pub vel: [f64; 3],
    /// smoothed keyboard turn velocity (deg/s)
    pub yaw_vel: f64,
    /// smoothed dynamic sprint FOV boost (deg)
    pub fov_boost: f64,
    /// footstep cadence clock (s) for viewer-mode walking
    pub step_clock: f64,
    /// alternates left/right stereo footstep pan subtly
    pub step_side: bool,
    /// subtle first-person walk head-bob phase (rad) and smoothed vertical amplitude (m)
    pub bob_phase: f64,
    pub bob_amp: f64,
    /// damped vertical landing impact dip (m, <= 0) decaying smoothly back to 0
    pub land_dip: f64,
    /// set on discrete camera mode switches or snaps so TAA history resets cleanly without ghosting
    pub snapped: bool,
}

impl View {
    pub fn new(cam: Cam, _e: &CameraDef) -> View {
        View {
            cam,
            mode: Mode::Walk,
            captured: false,
            last_click: None,
            toggled_capture: false,
            ignore_motion: false,
            arm: 0.0,
            follow_scale: 1.0,
            drag_px: 0.0,
            drag_suppressed: false,
            short_click: false,
            moving_keys: false,
            user_moved: false,
            wish: [0.0, 0.0],
            want_run: false,
            sprinting: false,
            vel: [0.0, 0.0, 0.0],
            yaw_vel: 0.0,
            fov_boost: 0.0,
            step_clock: 0.0,
            step_side: false,
            bob_phase: 0.0,
            bob_amp: 0.0,
            land_dip: 0.0,
            snapped: false,
        }
    }
}

/// the solid pieces the camera keeps out of
#[derive(Resource)]
pub struct Walls(pub Solids);

/// mouse movement (pixels) turns the view, scaled by settings sensitivity, inversion, and optical zoom,
/// clamping pathological single-frame OS spikes so focus/grab transitions never whip the camera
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

/// map-coordinate camera displacement for a 1:1 grab-and-pan drag `(dx, dy)` px in orthographic top view
pub fn top_pan_delta(dx_px: f64, dy_px: f64, span: f64, win_h: f64, yaw_deg: f64) -> [f64; 2] {
    let m_per_px = span / win_h.max(1.0);
    let y = yaw_deg.to_radians();
    // right = [cos(yaw), -sin(yaw)], forward = [sin(yaw), cos(yaw)]
    let mx = -dx_px * m_per_px;
    let my = dy_px * m_per_px;
    [y.cos() * mx + y.sin() * my, -y.sin() * mx + y.cos() * my]
}

/// unit (or zero) horizontal movement direction in map coordinates for the held keys at `yaw` deg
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

/// target free-camera velocity (m/s) in map coordinates, scaling top-view pan speed by zoom span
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
    // scale vertical climb/sink gently so rooftop/street altitude framing feels poised in free-fly
    let vz = if on_foot || cam.top.is_some() { 0.0 } else { (k(held.up) - k(held.down)) * speed * 0.75 };
    [w[0] * speed, w[1] * speed, vz]
}

/// gently keeps free/top cameras within a generous margin of the loaded map so users never lose the scene
pub fn clamp_to_map(cam: &mut Cam, half_size: f64, on_foot: bool) {
    if half_size <= 0.0 {
        return;
    }
    let lim = if on_foot { half_size } else { half_size + 60.0 };
    cam.x = cam.x.clamp(-lim, lim);
    cam.y = cam.y.clamp(-lim, lim);
}

/// integrates camera position by `vel` (m/s) over `dt` (s) and keeps the camera out of solids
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
        // the walker is a column of spheres from the knee to the eye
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

/// target unobstructed third-person boom distance (m) behind the head along the view,
/// scaled by `follow_scale` and clamped against solid walls (center, lateral, and upper whisker rays) and terrain
pub fn third_person_arm(cam: &Cam, e: &CameraDef, terrain: Option<&Terrain>, walls: Option<&Solids>, zoom: f64, follow_scale: f64) -> f64 {
    let scale = follow_scale.clamp(0.25, 1.25);
    let head = cam.eye(e.top_height);
    let pivot = [head[0], head[1], head[2] + e.third_lift * scale];
    let f = cam.forward();
    let follow = e.follow * scale / zoom.max(f64::EPSILON);
    let y = cam.yaw.to_radians();
    let side = [y.cos() * e.clearance * 0.6, -y.sin() * e.clearance * 0.6];
    let up_off = e.clearance * 0.7;
    let mut share = 1.0f64;
    if let Some(w) = walls {
        for off in [
            [0.0, 0.0, 0.0],
            [-side[0], -side[1], 0.0],
            [side[0], side[1], 0.0],
            [0.0, 0.0, up_off],
        ] {
            let from = [pivot[0] + off[0], pivot[1] + off[1], pivot[2] + off[2]];
            let to = [from[0] - f[0] * follow, from[1] - f[1] * follow, from[2] - f[2] * follow];
            if let Some(t) = w.ray(from, to) {
                share = share.min((t - e.clearance / follow).max(0.0));
            }
        }
    }
    let mut arm = follow * share;
    // ground is non-solid in materials.toml, so clamp against terrain along the backward ray
    if arm > 0.0 {
        let ground_at = |x: f64, y: f64| terrain.map_or(0.0, |t| t.at([x, y]));
        const STEPS: usize = 8;
        let mut prev_d = 0.0;
        let mut prev_clear = pivot[2] - (ground_at(pivot[0], pivot[1]) + e.clearance);
        for i in 1..=STEPS {
            let d = arm * (i as f64 / STEPS as f64);
            let p = [pivot[0] - f[0] * d, pivot[1] - f[1] * d, pivot[2] - f[2] * d];
            let clear = p[2] - (ground_at(p[0], p[1]) + e.clearance);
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

/// third-person camera `(eye, pivot)` in map coordinates `arm` m behind the lifted pivot,
/// guarded against wall corners and terrain
pub fn third_person_eye(cam: &Cam, e: &CameraDef, arm: f64, follow_scale: f64, terrain: Option<&Terrain>, walls: Option<&Solids>) -> ([f64; 3], [f64; 3]) {
    let scale = follow_scale.clamp(0.25, 1.25);
    let head = cam.eye(e.top_height);
    let pivot = [head[0], head[1], head[2] + e.third_lift * scale];
    let f = cam.forward();
    let mut eye = [pivot[0] - f[0] * arm, pivot[1] - f[1] * arm, pivot[2] - f[2] * arm];
    if let Some(w) = walls {
        eye = w.push_out(eye, e.clearance, false);
    }
    let min_z = terrain.map_or(0.0, |t| t.at([eye[0], eye[1]])) + e.clearance;
    if eye[2] < min_z {
        eye[2] = min_z;
    }
    (eye, pivot)
}

/// the third-person camera positioned `arm` m behind the lifted pivot, guarded against wall corners and terrain
pub fn third_person_at(cam: &Cam, e: &CameraDef, arm: f64, follow_scale: f64, terrain: Option<&Terrain>, walls: Option<&Solids>) -> Transform {
    let (eye, pivot) = third_person_eye(cam, e, arm, follow_scale, terrain, walls);
    let f = cam.forward();
    let to_pivot = [pivot[0] - eye[0], pivot[1] - eye[1], pivot[2] - eye[2]];
    let horiz = to_pivot[0].hypot(to_pivot[1]);
    let dist = horiz.hypot(to_pivot[2]);
    // smoothly blend between pivot-aim and forward-aim as the boom pulls into tight walls/alleys
    let blend = ((dist - 0.15) / 0.50).clamp(0.0, 1.0);
    let blend = blend * blend * (3.0 - 2.0 * blend);
    let look_dir = if blend > 0.0 && horiz > 1e-3 && dist > 1e-4 {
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
    Transform::from_translation(super::to_bevy(eye)).looking_to(super::to_bevy(look_dir), Vec3::Y)
}

/// switches camera mode with seamless third-person / first-person handoff into free-fly
pub fn switch_mode(view: &mut View, next: Mode, defs: &Defs, terrain: Option<&Terrain>, solid: Option<&Solids>, in_play: bool) {
    let prev = view.mode;
    let was_top = view.cam.top.is_some();
    if was_top || (prev == Mode::Third && next != Mode::Fly) {
        view.snapped = true;
    }
    view.cam.top = None;
    view.mode = next;
    if next == Mode::Fly {
        let handoff_arm = if !was_top && prev == Mode::Third && view.arm > 0.05 {
            Some(view.arm)
        } else if !was_top && prev == Mode::Walk && in_play {
            Some((1.4 * view.follow_scale).max(0.65))
        } else {
            None
        };
        if let Some(arm) = handoff_arm {
            let (eye, _) = third_person_eye(&view.cam, &defs.camera, arm, view.follow_scale, terrain, solid);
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

/// the bound key of an action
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
}

#[derive(SystemParam)]
pub struct SteerUi<'w, 's> {
    hud_blocks: Query<'w, 's, (&'static ComputedNode, &'static UiGlobalTransform), With<HudBlock>>,
    big_close: Query<'w, 's, (&'static ComputedNode, &'static UiGlobalTransform), (With<BigMapClose>, Without<HudBlock>)>,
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
    view.short_click = false;
    view.moving_keys = false;
    view.user_moved = false;
    view.wish = [0.0, 0.0];
    view.want_run = false;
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
                view.captured = false;
            }
        } else {
            view.captured = false;
        }
        view.vel = [0.0, 0.0, 0.0];
        view.yaw_vel = 0.0;
        view.sprinting = false;
        view.drag_px = 0.0;
        view.drag_suppressed = false;
        view.toggled_capture = false;
        view.last_click = None;
        view.step_clock = 0.0;
    };
    if win_cursor.as_ref().is_some_and(|(w, _)| !w.focused) || settings.open || settings.closed_frame {
        release(&mut win_cursor, &mut view);
        return;
    }
    if ctx.help.as_ref().is_some_and(|h| h.0) {
        release(&mut win_cursor, &mut view);
        return;
    }
    if ctx.play.as_ref().is_some_and(|pl| pl.blocking_overlay()) {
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
    if big_map && view.captured {
        view.captured = false;
    }
    let s = &**settings;
    let terrain = map.0.terrain.as_ref();
    let solid = ctx.walls.as_ref().map(|w| &w.0);
    let in_play = ctx.play.is_some();
    if !big_map && keys.just_pressed(key(s, "mode")) {
        let next = match view.mode {
            Mode::Walk => Mode::Third,
            Mode::Third => Mode::Fly,
            Mode::Fly => Mode::Walk,
        };
        switch_mode(&mut view, next, defs, terrain, solid, in_play);
        sound.write(audio::Play::ui("click"));
    }
    if !big_map && keys.just_pressed(key(s, "fly")) {
        let next = if view.mode == Mode::Fly { Mode::Walk } else { Mode::Fly };
        switch_mode(&mut view, next, defs, terrain, solid, in_play);
        sound.write(audio::Play::ui("click"));
    }
    if !big_map && keys.just_pressed(key(s, "top")) {
        view.cam.top = if view.cam.top.is_some() { None } else { Some(defs.camera.top_span) };
        view.snapped = true;
        if view.cam.top.is_some() {
            view.captured = false;
        }
        sound.write(audio::Play::ui("click"));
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
                // viewer mode: clicking inside the big map glides the camera smoothly there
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
    // clicks or drags starting on any visible HUD card never drag the 3D camera or lock the mouse
    if !big_map
        && !map_clicked
        && !view.captured
        && (buttons.just_pressed(MouseButton::Left) || buttons.just_pressed(MouseButton::Right))
        && ui.hud_blocks.iter().any(|(cn, at)| cn.size.x > 0.0 && cn.size.y > 0.0 && node_hovered(phys_cursor, cn, at))
    {
        view.drag_suppressed = true;
    }
    let now = time.elapsed_secs_f64();
    if buttons.just_pressed(MouseButton::Left) && !big_map && !map_clicked && !view.drag_suppressed {
        view.drag_px = 0.0;
        view.toggled_capture = false;
        let click_pos = win_cursor.as_ref().and_then(|(w, _)| w.cursor_position());
        let is_double = view.last_click.is_some_and(|(t, pos)| {
            now - t <= c.double_click
                && match (pos, click_pos) {
                    (Some(a), Some(b)) if !view.captured => (b - a).length() as f64 <= c.drag_px * 2.0,
                    _ => true,
                }
        });
        if view.cam.top.is_none() && is_double {
            view.captured = !view.captured;
            view.ignore_motion = true;
            view.last_click = None;
            view.toggled_capture = true;
            sound.write(audio::Play::ui(if view.captured { "ui_open" } else { "ui_close" }));
        } else {
            view.last_click = Some((now, click_pos));
        }
    }
    if buttons.pressed(MouseButton::Left) && !big_map && !map_clicked && !view.drag_suppressed {
        view.drag_px += (motion.delta.x as f64).hypot(motion.delta.y as f64);
        if view.drag_px >= c.drag_px {
            // a look-drag is not a click: never let two quick drags trigger mouse capture
            view.last_click = None;
        }
    }
    if buttons.just_released(MouseButton::Left) {
        if !big_map && !map_clicked && !view.drag_suppressed && !view.captured && !view.toggled_capture && view.drag_px < c.drag_px {
            view.short_click = true;
        }
        view.drag_px = 0.0;
        view.toggled_capture = false;
    }
    if !buttons.pressed(MouseButton::Left) && !buttons.pressed(MouseButton::Right) {
        view.drag_suppressed = false;
    }
    if keys.just_pressed(KeyCode::Escape) {
        if let Some(p) = ctx.plan.as_mut().filter(|p| p.big) {
            p.big = false;
            sound.write(audio::Play::ui("ui_close"));
        } else if let Some(r) = ctx.reach.as_mut().filter(|r| r.on) {
            r.on = false;
            sound.write(audio::Play::ui("ui_close"));
        } else if view.captured {
            view.captured = false;
            view.ignore_motion = true;
            sound.write(audio::Play::ui("ui_close"));
        } else if let Some(pl) = ctx.play.as_mut() {
            pl.open_pause(ctx.notice.as_deref_mut());
            sound.write(audio::Play::ui("ui_open"));
            return;
        } else {
            exit.write(AppExit::Success);
        }
    }
    let grab = if view.captured { CursorGrabMode::Locked } else { CursorGrabMode::None };
    if let Some((_, cursor)) = win_cursor.as_mut() {
        if cursor.grab_mode != grab {
            cursor.grab_mode = grab;
            cursor.visible = !view.captured;
        }
    }
    if big_map {
        view.vel = [0.0, 0.0, 0.0];
        view.yaw_vel = 0.0;
        view.sprinting = false;
        return;
    }
    let skip_motion = std::mem::take(&mut view.ignore_motion);
    let optical_zoom = if view.mode == Mode::Third || view.cam.top.is_some() { 1.0 } else { ctx.zoom.as_ref().map_or(1.0, |z| z.current) };
    let left_drag = !view.drag_suppressed && buttons.pressed(MouseButton::Left) && view.drag_px >= c.drag_px;
    let right_drag = !view.drag_suppressed && buttons.pressed(MouseButton::Right);
    let delta = if skip_motion { Vec2::ZERO } else { motion.delta };
    if let Some(span) = view.cam.top {
        // top view: left-drag pans the map 1:1; right-drag rotates bearing without changing pitch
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
            look(&mut view.cam, delta.x as f64, delta.y as f64, c, s, optical_zoom);
        }
    }
    let p = |a: &str| keys.pressed(key(s, a));
    let held = Held { forward: p("forward"), back: p("back"), left: p("left"), right: p("right"), run: p("run"), up: p("up"), down: p("down"), turn_left: p("turn_left"), turn_right: p("turn_right") };
    view.moving_keys = held.forward || held.back || held.left || held.right;
    view.want_run = held.run;
    if view.moving_keys || held.up || held.down || held.turn_left || held.turn_right {
        view.user_moved = true;
    }
    let dt = time.delta_secs_f64().min(0.1);
    let k = |on: bool| if on { 1.0 } else { 0.0 };
    let target_yaw_vel = (k(held.turn_right) - k(held.turn_left)) * c.turn_speed / optical_zoom.max(1.0);
    view.yaw_vel = smooth(view.yaw_vel, target_yaw_vel, defs.camera.turn_smooth_s, dt);
    if view.yaw_vel.abs() > 1e-4 {
        view.cam.yaw = bearing(view.cam.yaw + view.yaw_vel * dt);
    }
    view.wish = move_wish(view.cam.yaw, held);
    // in play mode on foot, play::step is the single authoritative mover of the player and camera
    let play_on_foot = ctx.play.is_some() && view.mode != Mode::Fly && view.cam.top.is_none();
    if play_on_foot {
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
            sound.write(audio::Play::world_spatial(cue, gain, pan, false));
        }
    }
}

/// the engine's camera follows the view, with instant pull-in and smooth ease-out on the third-person boom,
/// subtle first-person walk bob, and clean TAA resets across discrete mode transitions (never touching PlanCamera)
#[allow(clippy::too_many_arguments)]
pub fn place(
    mut view: ResMut<View>,
    time: Res<Time<Real>>,
    defs: Res<Defs>,
    settings: Res<Settings>,
    lens: Res<Lens>,
    map: Res<TheMap>,
    walls: Option<Res<Walls>>,
    zoom: Option<Res<super::zoom::Zoom>>,
    mut last_proj: Local<Option<(Option<f64>, f64)>>,
    mut cams: Query<(&mut Transform, &mut Projection, Option<&mut bevy::anti_alias::taa::TemporalAntiAliasing>), (With<Camera3d>, Without<crate::ui::minimap::PlanCamera>)>,
) {
    let e = &defs.camera;
    let z = zoom.map_or(1.0, |z| z.current);
    let dt = time.delta_secs_f64().min(0.1);
    let terrain = map.0.terrain.as_ref();
    let solid = walls.as_ref().map(|w| &w.0);
    let is_top = view.cam.top.is_some();
    let snapped = std::mem::take(&mut view.snapped);
    let third = view.mode == Mode::Third && !is_top;
    if third {
        let target = third_person_arm(&view.cam, e, terrain, solid, z, view.follow_scale);
        view.arm = if snapped || target < view.arm { target } else { smooth(view.arm, target, e.arm_recover_s, dt) };
    } else {
        // resting arm at 0 ensures switching Walk -> Third glides smoothly out instead of snapping
        view.arm = 0.0;
    }
    let target_boost = if view.sprinting && !is_top {
        e.run_fov_boost * if view.mode == Mode::Fly { 0.85 } else { 1.0 }
    } else {
        0.0
    };
    view.fov_boost = smooth(view.fov_boost, target_boost, 0.14, dt);
    view.land_dip = smooth(view.land_dip, 0.0, 0.11, dt);
    if view.land_dip.abs() < 1e-4 {
        view.land_dip = 0.0;
    }
    let fp_walk = view.mode == Mode::Walk && !is_top;
    let fp_bob = if fp_walk { view.bob_amp * view.bob_phase.sin() } else { 0.0 };
    let fp_sway = if fp_walk { view.bob_amp * 0.35 * (view.bob_phase * 0.5).cos() } else { 0.0 };
    let y_nudge = fp_bob + if !is_top && view.mode != Mode::Fly { view.land_dip } else { 0.0 };
    let base_fov = (settings.fov.unwrap_or(lens.fov) + view.fov_boost).clamp(25.0, 120.0);
    let fov = base_fov / if third { 1.0 } else { z };
    let proj_key = (view.cam.top, fov);
    let proj_changed = last_proj.is_none_or(|(pt, pf)| {
        pt.map_or(view.cam.top.is_some(), |a| view.cam.top.is_none_or(|b| (a - b).abs() > 1e-4)) || (pf - fov).abs() > 1e-4
    });
    if proj_changed {
        *last_proj = Some(proj_key);
    }
    for (mut t, mut p, taa) in &mut cams {
        let mut tf = if third {
            third_person_at(&view.cam, e, view.arm, view.follow_scale, terrain, solid)
        } else {
            view.cam.transform(e.top_height)
        };
        if y_nudge.abs() > 1e-5 {
            tf.translation.y += y_nudge as f32;
        }
        if fp_sway.abs() > 1e-5 {
            tf.translation += *tf.right() * fp_sway as f32;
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
        // looking steeply upward from eye = 1.6 m: arm must shorten so eye stays above ground + clearance
        let cam_up = Cam::at(0.0, 0.0, 0.0, 60.0, defs.camera.eye);
        let arm = third_person_arm(&cam_up, &defs.camera, None, None, 1.0, 1.0);
        assert!(arm < defs.camera.follow);
        let tf = third_person_at(&cam_up, &defs.camera, arm, 1.0, None, None);
        assert!(tf.translation.y >= defs.camera.clearance as f32 - 1e-4);

        // small animal follow_scale pulls third-person boom proportionally closer
        let cam_level = Cam::at(0.0, 0.0, 0.0, 0.0, 0.3);
        let arm_person = third_person_arm(&cam_level, &defs.camera, None, None, 1.0, 1.0);
        let arm_small = third_person_arm(&cam_level, &defs.camera, None, None, 1.0, 0.5);
        assert!((arm_small - arm_person * 0.5).abs() < 1e-6);

        // displaced third-person eye aims back toward the lifted pivot instead of cutting the player off
        let tf_clamped = third_person_at(&cam_up, &defs.camera, defs.camera.follow, 1.0, None, None);
        let pivot = crate::camera::to_bevy([0.0, 0.0, defs.camera.eye + defs.camera.third_lift]);
        let to_pivot = (pivot - tf_clamped.translation).normalize();
        assert!(tf_clamped.forward().dot(to_pivot) > 0.99);

        // near-vertical look stays finite (no NaN rotation from parallel up vector)
        let cam_vert = Cam::at(0.0, 0.0, 0.0, 89.0, 0.2);
        let tf_vert = third_person_at(&cam_vert, &defs.camera, 0.0, 1.0, None, None);
        assert!(tf_vert.rotation.is_finite() && tf_vert.translation.is_finite());

        // upper whisker ray catches low roof eaves right above the pivot
        let mut eave = render_kit::Mesh::default();
        eave.positions.extend_from_slice(&[
            [-2.0, -3.0, 1.92], [2.0, -3.0, 1.92], [2.0, -1.0, 1.92],
            [-2.0, -3.0, 1.92], [2.0, -1.0, 1.92], [-2.0, -1.0, 1.92],
        ]);
        // vertical lip hanging down to z = 1.90 at y = -1.2 (above pivot 1.85, inside upper whisker 1.99)
        eave.positions.extend_from_slice(&[
            [-2.0, -1.2, 1.90], [2.0, -1.2, 1.90], [2.0, -1.2, 2.50],
            [-2.0, -1.2, 1.90], [2.0, -1.2, 2.50], [-2.0, -1.2, 2.50],
        ]);
        let eave_solids = Solids::new(&[&eave], 4.0, None);
        let cam_eave = Cam::at(0.0, 0.0, 0.0, 0.0, defs.camera.eye);
        let arm_clear = third_person_arm(&cam_eave, &defs.camera, None, None, 1.0, 1.0);
        let arm_eave = third_person_arm(&cam_eave, &defs.camera, None, Some(&eave_solids), 1.0, 1.0);
        assert!(arm_eave < arm_clear * 0.5, "upper whisker should pull in clear of overhang: {arm_eave} vs {arm_clear}");

        // top-view zoom-to-cursor keeps the map point under the cursor anchored regardless of bearing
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

        // unit-aware scroll scales lines proportionally and damps precision touchpad pixels
        let line_scroll = bevy::input::mouse::AccumulatedMouseScroll { unit: bevy::input::mouse::MouseScrollUnit::Line, delta: Vec2::new(0.0, 2.0) };
        let px_scroll = bevy::input::mouse::AccumulatedMouseScroll { unit: bevy::input::mouse::MouseScrollUnit::Pixel, delta: Vec2::new(0.0, 30.0) };
        assert!((crate::camera::zoom::scroll_steps(&line_scroll) - 2.0).abs() < 1e-6);
        assert!((crate::camera::zoom::scroll_steps(&px_scroll) - 0.5).abs() < 1e-6);

        // top-view pan speed scales with orthographic span
        let mut c_near = Cam::at(0.0, 0.0, 0.0, 0.0, defs.camera.eye);
        c_near.top = Some(defs.camera.top_span * 0.5);
        let mut c_far = Cam::at(0.0, 0.0, 0.0, 0.0, defs.camera.eye);
        c_far.top = Some(defs.camera.top_span * 2.0);
        let v_near = target_velocity(&c_near, Held { forward: true, ..default() }, Mode::Fly, &defs.controls, &defs.camera);
        let v_far = target_velocity(&c_far, Held { forward: true, ..default() }, Mode::Fly, &defs.controls, &defs.camera);
        assert!(v_far[1] > v_near[1] * 3.5);

        // free-fly speed scales smoothly upward with altitude above ground
        let c_low = Cam::at(0.0, 0.0, 0.0, 0.0, 2.0);
        let c_high = Cam::at(0.0, 0.0, 0.0, 0.0, 120.0);
        let v_low = target_velocity(&c_low, Held { forward: true, ..default() }, Mode::Fly, &defs.controls, &defs.camera);
        let v_high = target_velocity(&c_high, Held { forward: true, ..default() }, Mode::Fly, &defs.controls, &defs.camera);
        assert!(v_high[1] > v_low[1] * 2.0);
        // free-fly vertical climb/sink is gently damped relative to horizontal speed for precise rooftop framing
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
        // top view drag rotates yaw without altering pitch
        let mut c_top = Cam::at(0.0, 0.0, 0.0, -15.0, defs.camera.eye);
        c_top.top = Some(200.0);
        look(&mut c_top, 10.0, 25.0, &defs.controls, &s, 1.0);
        assert!(c_top.yaw > 0.0);
        assert_eq!(c_top.pitch, -15.0);
        // 1:1 grab-and-pan in top view (yaw = 0: drag right moves camera west, drag down moves camera north)
        let d0 = top_pan_delta(100.0, 50.0, 200.0, 400.0, 0.0);
        assert!((d0[0] + 50.0).abs() < 1e-6 && (d0[1] - 25.0).abs() < 1e-6);
        // rotated 90 deg east: dragging down moves camera east (+x)
        let d90 = top_pan_delta(0.0, 100.0, 200.0, 400.0, 90.0);
        assert!((d90[0] - 50.0).abs() < 1e-6 && d90[1].abs() < 1e-6);
        // pathological mouse lock spike is clamped so focus/grab transitions never whip the view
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
        // smoothstep S-curve eases gently at both endpoints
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
        // viewer hint entries are unified for rendering and clicks
        let viewer_hints = hint_entries(&s, None);
        assert_eq!(viewer_hints.len(), 4);
        assert_eq!(viewer_hints[0].2, HintAction::Help);
        assert_eq!(viewer_hints[1].2, HintAction::Hud);
        // create a conflict and verify detection + single-key reset
        s.keys.insert("back".into(), KeyCode::KeyW);
        assert!(s.conflicts("forward").iter().any(|c| c == "Move back"));
        let back_idx = s.ordered_keys().iter().position(|k| k == "back").unwrap();
        s.line = crate::ui::settings::LINES.len() + back_idx;
        assert!(s.reset_selected(&defs));
        assert_eq!(s.keys.get("back"), Some(&KeyCode::KeyS));
        assert!(!s.reset_selected(&defs));
        // Del/reset also restores numeric settings (e.g. FOV back to None) and scrolled section_of stays accurate
        s.line = 4; // field of view
        assert!(s.change(1.0, false, &defs));
        assert!(s.fov.is_some());
        assert!(s.reset_selected(&defs));
        assert!(s.fov.is_none());
        assert!(!s.reset_selected(&defs));
        // slider at its minimum bound reports no change instead of saving redundantly
        s.line = 0;
        s.volume = defs.ui.volume[0];
        assert!(!s.change(-1.0, false, &defs));
        assert!(s.reset_selected(&defs));
        assert_eq!(crate::ui::settings::section_before(0, &s.ordered_keys()), Some("AUDIO"));
        assert_eq!(crate::ui::settings::section_before(2, &s.ordered_keys()), Some("CAMERA & DISPLAY"));
        assert_eq!(crate::ui::settings::section_of(1, &s.ordered_keys()), "AUDIO");
        assert_eq!(crate::ui::settings::section_of(5, &s.ordered_keys()), "CAMERA & DISPLAY");
        assert_eq!(crate::ui::settings::section_of(crate::ui::settings::LINES.len() + 2, &s.ordered_keys()), "CONTROLS — MOVEMENT");

        // head_bob toggle at index 8 toggles and resets cleanly; category_of tracks sections accurately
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
        // adjust master & ambient volume down; ArrowLeft/ArrowRight on reset row must NOT wipe settings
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
        // first Enter arms confirmation without wiping; second Enter restores defaults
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
        assert_eq!(
            crate::play::overlay::format_feed_line("Sorrel (eurasian badger) recognizes kin"),
            "• Sorrel (Eurasian badger) recognizes kin"
        );
        assert_eq!(
            crate::play::overlay::format_feed_line("scent of pet_food drifts from the south-east (10 m)"),
            "• Scent of pet food drifts from the south-east (10 m)"
        );
        // explored bounds clamp strictly inside [-half, +half] so big map never shows black border gutters
        let mut exp = crate::play::explore::Explored::new(250.0, 5.0);
        exp.see([245.0, 245.0], 25.0);
        let (ec, eside) = exp.bounds(25.0).expect("explored bounds");
        assert!(eside <= 500.0 + 1e-6);
        assert!(ec[0] + eside * 0.5 <= 250.0 + 1e-6 && ec[0] - eside * 0.5 >= -250.0 - 1e-6);
        assert!(ec[1] + eside * 0.5 <= 250.0 + 1e-6 && ec[1] - eside * 0.5 >= -250.0 - 1e-6);
        assert_eq!(clean_place_label("de_0045 (commercial_strip), Nordrhein-Westfalen, Germany"), "Nordrhein-Westfalen, Germany");
        assert_eq!(clean_place_label("Berlin, Germany"), "Berlin, Germany");
        let h_play = help_text(&s, true);
        assert!(h_play.contains("greet"));
        assert!(h_play.contains("F2"));
        assert!(h_play.contains("F10"));
        assert!(h_play.contains("Shift+Tab"));
        assert!(h_play.contains("middle-click"));
        let (sx, sy, sside) = minimap::rect(1280.0, 800.0, 1.0, false, false, &defs.ui);
        assert!((sx - (1280.0 - defs.ui.margin - defs.ui.minimap_px)).abs() < 1e-6);
        assert!((sy - defs.ui.margin).abs() < 1e-6);
        assert_eq!(sside, defs.ui.minimap_px);
        // at 1.5x UiScale, minimap stays anchored inside the scaled window width (1280 / 1.5)
        let (sx_scaled, _, sside_scaled) = minimap::rect(1280.0, 800.0, 1.5, false, false, &defs.ui);
        assert!((sx_scaled + sside_scaled + defs.ui.margin - (1280.0 / 1.5)).abs() < 1e-6);
        let (bx, by, bside) = minimap::rect(1280.0, 800.0, 1.0, true, false, &defs.ui);
        assert!(bside > sside);
        assert!(((bx + bside * 0.5) - 640.0).abs() < 1e-6);
        assert!(((by + bside * 0.5) - 400.0).abs() < 1e-6);
        // big map with kingdoms sidebar reserves clean non-overlapping space on the left
        let sw = minimap::sidebar_width(1280.0, 1.0);
        let (sbx, _, sbside) = minimap::rect(1280.0, 800.0, 1.0, true, true, &defs.ui);
        assert!(sbx >= defs.ui.margin + sw + defs.ui.margin - 1e-6);
        assert!(sbx + sbside <= 1280.0 - defs.ui.margin + 1e-6);
        // acute damage triggers hurt flash immediately; tiny starvation ticks do not spam
        let mut acc = 0.0;
        let mut last_att = -10.0;
        assert!(crate::play::overlay::classify_damage(0.0005, 1.0, &mut acc, &mut last_att).is_none());
        assert!(crate::play::overlay::classify_damage(0.10, 1.1, &mut acc, &mut last_att).is_some());
        // big-map center maps cleanly to shown centre
        let p = minimap::to_map([bx + bside * 0.5, by + bside * 0.5], (bx, by, bside), [12.0, -34.0, 2.0, bside]).unwrap();
        assert!((p[0] - 12.0).abs() < 1e-6 && (p[1] + 34.0).abs() < 1e-6);
        // procedural minimap arrow is symmetric, non-empty, and has both bright fill and dark outline
        let arr = minimap::arrow_image(24);
        let bytes = arr.data.as_ref().expect("arrow pixel data");
        assert_eq!(bytes.len(), 24 * 24 * 4);
        let pixels = bytes.as_chunks::<4>().0;
        assert!(pixels.iter().any(|px| px[0] > 240 && px[3] == 255));
        assert!(pixels.iter().any(|px| px[0] < 30 && px[3] > 200));
        // scale bar picks clean cartographic steps, triangle formatter stays compact, and map clamping bounds cameras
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
        assert_eq!(
            crate::ui::format_species_parens("Greet kin Ivy (european hedgehog)"),
            "Greet kin Ivy (European hedgehog)"
        );
        // pause/death menu items and direct slider snapping
        assert_eq!(crate::play::pause_items(false).first(), Some(&crate::play::PauseItem::Resume));
        assert_eq!(crate::play::pause_items(false).last(), Some(&crate::play::PauseItem::Quit));
        assert_eq!(crate::play::pause_items(true).first(), Some(&crate::play::PauseItem::Load));
        let mut s2 = Settings::defaults(&defs).expect("defaults");
        s2.line = 0; // volume 0..1 step 0.05
        assert!(s2.set_slider_frac(0.5, &defs));
        assert!((s2.volume - 0.5).abs() < 1e-6);
        assert!(!s2.set_slider_frac(0.5, &defs));
    }

    #[test]
    fn level_push_out_slides_along_walls_and_ignores_ceilings_and_misses() {
        let mut wall = render_kit::Mesh::default();
        // vertical wall on x = 0.0, y in [-2, 2], z in [0, 3]
        wall.positions.extend_from_slice(&[
            [0.0, -2.0, 0.0], [0.0, 2.0, 0.0], [0.0, 2.0, 3.0],
            [0.0, -2.0, 0.0], [0.0, 2.0, 3.0], [0.0, -2.0, 3.0],
        ]);
        // horizontal ceiling slab at z = 1.80, x in [-5, -1], y in [-2, 2]
        wall.positions.extend_from_slice(&[
            [-5.0, -2.0, 1.8], [-1.0, -2.0, 1.8], [-1.0, 2.0, 1.8],
            [-5.0, -2.0, 1.8], [-1.0, 2.0, 1.8], [-5.0, 2.0, 1.8],
        ]);
        let solids = Solids::new(&[&wall], 4.0, None);
        let r = 0.25;
        // approaching the vertical wall from -x pushes smoothly back to -r without altering z
        let pushed = solids.push_out([-0.10, 0.0, 1.0], r, true);
        assert!((pushed[0] + r).abs() < 1e-5 && pushed[1].abs() < 1e-5 && (pushed[2] - 1.0).abs() < 1e-9);
        // grazing directly under the horizontal ceiling (dz = 0.20 < r) must NOT eject sideways
        let under = solids.push_out([-3.0, 0.0, 1.60], r, true);
        assert!((under[0] + 3.0).abs() < 1e-6 && under[1].abs() < 1e-6);
        // diagonally outside the ceiling's edge (3D dist = hypot(0.20, 0.20) = 0.283 > r = 0.25) must NOT push at all
        let miss = solids.push_out([-0.80, 0.0, 1.60], r, true);
        assert!((miss[0] + 0.80).abs() < 1e-6 && miss[1].abs() < 1e-6);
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
}
