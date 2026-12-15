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
use crate::ui::minimap::Plan;
use crate::ui::settings::Settings;
use crate::{Lens, TheMap};
use bevy::app::AppExit;
use bevy::input::mouse::AccumulatedMouseMotion;
use bevy::prelude::*;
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
    pub last_click: Option<f64>,
    /// smoothed third-person camera boom distance (m)
    pub arm: f64,
    /// accumulated pointer travel (px) during a left-button hold (separates click from drag)
    pub drag_px: f64,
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
    /// smoothed free-camera velocity (m/s) in map coordinates
    pub vel: [f64; 3],
}

impl View {
    pub fn new(cam: Cam, e: &CameraDef) -> View {
        View {
            cam,
            mode: Mode::Walk,
            captured: false,
            last_click: None,
            arm: e.follow,
            drag_px: 0.0,
            short_click: false,
            moving_keys: false,
            user_moved: false,
            wish: [0.0, 0.0],
            want_run: false,
            vel: [0.0, 0.0, 0.0],
        }
    }
}

/// the solid pieces the camera keeps out of
#[derive(Resource)]
pub struct Walls(pub Solids);

/// mouse movement (pixels) turns the view, by the settings' sensitivity and inversion
pub fn look(cam: &mut Cam, dx: f64, dy: f64, c: &ControlsDef, s: &Settings) {
    let k = c.look * s.sensitivity;
    let dy = if s.invert_y { -dy } else { dy };
    cam.yaw = bearing(cam.yaw + dx * k);
    cam.pitch = (cam.pitch - dy * k).clamp(-c.max_pitch, c.max_pitch);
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
        _ => base,
    };
    let w = move_wish(cam.yaw, held);
    let k = |on: bool| if on { 1.0 } else { 0.0 };
    let vz = if on_foot || cam.top.is_some() { 0.0 } else { (k(held.up) - k(held.down)) * speed };
    [w[0] * speed, w[1] * speed, vz]
}

/// integrates camera position by `vel` (m/s) over `dt` (s) and keeps the camera out of solids
fn integrate(cam: &mut Cam, vel: [f64; 3], mode: Mode, dt: f64, e: &CameraDef, map: &Map, walls: Option<&Solids>) {
    let on_foot = mode != Mode::Fly && cam.top.is_none();
    cam.x += vel[0] * dt;
    cam.y += vel[1] * dt;
    cam.ground = map.terrain.as_ref().map_or(0.0, |t| t.at([cam.x, cam.y]));
    if on_foot {
        if !cam.absolute {
            cam.z = e.eye;
        }
    } else if cam.top.is_none() {
        cam.z = (cam.z + vel[2] * dt).max(e.near);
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
/// clamped against both solid walls and terrain ground so looking up never clips underground
pub fn third_person_arm(cam: &Cam, e: &CameraDef, terrain: Option<&Terrain>, walls: Option<&Solids>, zoom: f64) -> f64 {
    let head = cam.eye(e.top_height);
    let f = cam.forward();
    let follow = e.follow / zoom;
    let back = [head[0] - f[0] * follow, head[1] - f[1] * follow, head[2] - f[2] * follow];
    let share = walls.and_then(|w| w.ray(head, back)).map_or(1.0, |t| (t - e.clearance / follow).max(0.0));
    let mut arm = follow * share;
    // ground is non-solid in materials.toml, so clamp against terrain along the backward ray
    if arm > 0.0 {
        let ground_at = |x: f64, y: f64| terrain.map_or(0.0, |t| t.at([x, y]));
        const STEPS: usize = 8;
        let mut prev_d = 0.0;
        let mut prev_clear = head[2] - (ground_at(head[0], head[1]) + e.clearance);
        for i in 1..=STEPS {
            let d = arm * (i as f64 / STEPS as f64);
            let p = [head[0] - f[0] * d, head[1] - f[1] * d, head[2] - f[2] * d];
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

/// the third-person camera positioned `arm` m behind the walker's eye along the view
pub fn third_person_at(cam: &Cam, e: &CameraDef, arm: f64, terrain: Option<&Terrain>) -> Transform {
    let head = cam.eye(e.top_height);
    let f = cam.forward();
    let mut eye = [head[0] - f[0] * arm, head[1] - f[1] * arm, head[2] - f[2] * arm];
    let min_z = terrain.map_or(0.0, |t| t.at([eye[0], eye[1]])) + e.clearance;
    if eye[2] < min_z {
        eye[2] = min_z;
    }
    Transform::from_translation(super::to_bevy(eye)).looking_to(super::to_bevy(f), Vec3::Y)
}

/// the bound key of an action
fn key(s: &Settings, action: &str) -> KeyCode {
    s.keys.get(action).copied().unwrap_or(KeyCode::Unidentified(bevy::input::keyboard::NativeKeyCode::Unidentified))
}

#[allow(clippy::too_many_arguments)]
pub fn steer(
    keys: Res<ButtonInput<KeyCode>>,
    buttons: Res<ButtonInput<MouseButton>>,
    motion: Res<AccumulatedMouseMotion>,
    time: Res<Time<Real>>,
    defs: Res<Defs>,
    settings: Res<Settings>,
    map: Res<TheMap>,
    walls: Option<Res<Walls>>,
    mut plan: Option<ResMut<Plan>>,
    mut help: Option<ResMut<Help>>,
    mut reach: Option<ResMut<crate::play::reach::Overlay>>,
    mut play: Option<ResMut<crate::play::Play>>,
    mut view: ResMut<View>,
    mut window: Query<(&Window, &mut CursorOptions), With<PrimaryWindow>>,
    mut sound: MessageWriter<audio::Play>,
    mut exit: MessageWriter<AppExit>,
) {
    view.short_click = false;
    view.moving_keys = false;
    view.user_moved = false;
    view.wish = [0.0, 0.0];
    view.want_run = false;
    let Ok((win, mut cursor)) = window.single_mut() else { return };
    let c = &defs.controls;
    let release = |cursor: &mut CursorOptions, view: &mut View| {
        if cursor.grab_mode != CursorGrabMode::None {
            cursor.grab_mode = CursorGrabMode::None;
            cursor.visible = true;
            view.captured = false;
        }
        view.vel = [0.0, 0.0, 0.0];
    };
    if !win.focused || settings.open || settings.closed_frame {
        release(&mut cursor, &mut view);
        return;
    }
    if let Some(h) = help.as_mut().filter(|h| h.0) {
        release(&mut cursor, &mut view);
        if keys.just_pressed(KeyCode::Escape) {
            h.0 = false;
            sound.write(audio::Play::ui("click"));
        }
        return;
    }
    let s = &settings;
    let to_fly = |view: &mut View, near: f64| {
        if view.cam.absolute {
            view.cam.z = (view.cam.z - view.cam.ground).max(near);
            view.cam.absolute = false;
        }
    };
    if keys.just_pressed(key(s, "mode")) {
        view.mode = match view.mode {
            Mode::Walk => Mode::Third,
            Mode::Third => Mode::Fly,
            Mode::Fly => Mode::Walk,
        };
        if view.mode == Mode::Fly {
            to_fly(&mut view, defs.camera.near);
        }
        sound.write(audio::Play::ui("click"));
    }
    if keys.just_pressed(key(s, "fly")) {
        view.mode = if view.mode == Mode::Fly { Mode::Walk } else { Mode::Fly };
        if view.mode == Mode::Fly {
            to_fly(&mut view, defs.camera.near);
        }
        sound.write(audio::Play::ui("click"));
    }
    if keys.just_pressed(key(s, "top")) {
        view.cam.top = if view.cam.top.is_some() { None } else { Some(defs.camera.top_span) };
        sound.write(audio::Play::ui("click"));
    }
    let mut big_map = plan.as_ref().is_some_and(|p| p.big);
    let cursor_pos = win.cursor_position();
    let mut map_clicked = false;
    if buttons.just_pressed(MouseButton::Left) && !view.captured {
        if let Some(pos) = cursor_pos {
            let (rx, ry, rside) = crate::ui::minimap::rect(win.width() as f64, win.height() as f64, big_map, &defs.ui);
            let inside = (rx..=rx + rside).contains(&(pos.x as f64)) && (ry..=ry + rside).contains(&(pos.y as f64));
            if !big_map && inside {
                if let Some(p) = plan.as_mut() {
                    p.big = true;
                    big_map = true;
                    map_clicked = true;
                    sound.write(audio::Play::ui("click"));
                }
            } else if big_map && !inside {
                if let Some(p) = plan.as_mut() {
                    p.big = false;
                    big_map = false;
                    map_clicked = true;
                    sound.write(audio::Play::ui("click"));
                }
            }
        }
    }
    let now = time.elapsed_secs_f64();
    if buttons.just_pressed(MouseButton::Left) && !big_map && !map_clicked {
        view.drag_px = 0.0;
        if view.last_click.is_some_and(|t| now - t <= c.double_click) {
            view.captured = !view.captured;
            view.last_click = None;
        } else {
            view.last_click = Some(now);
        }
    }
    if buttons.pressed(MouseButton::Left) && !big_map && !map_clicked {
        view.drag_px += (motion.delta.x as f64).hypot(motion.delta.y as f64);
    }
    if buttons.just_released(MouseButton::Left) && !big_map && !map_clicked && !view.captured && view.drag_px < c.drag_px {
        view.short_click = true;
    }
    if keys.just_pressed(KeyCode::Escape) {
        if let Some(p) = plan.as_mut().filter(|p| p.big) {
            p.big = false;
            sound.write(audio::Play::ui("click"));
        } else if let Some(r) = reach.as_mut().filter(|r| r.on) {
            r.on = false;
            sound.write(audio::Play::ui("click"));
        } else if view.captured {
            view.captured = false;
        } else if let Some(pl) = play.as_mut().filter(|pl| pl.paused) {
            pl.paused = false;
            sound.write(audio::Play::ui("click"));
        } else {
            exit.write(AppExit::Success);
        }
    }
    let grab = if view.captured { CursorGrabMode::Locked } else { CursorGrabMode::None };
    if cursor.grab_mode != grab {
        cursor.grab_mode = grab;
        cursor.visible = !view.captured;
    }
    let dragging = !big_map && (buttons.pressed(MouseButton::Right) || (buttons.pressed(MouseButton::Left) && view.drag_px >= c.drag_px));
    if dragging || view.captured {
        let d = motion.delta;
        if d != Vec2::ZERO {
            view.user_moved = true;
        }
        look(&mut view.cam, d.x as f64, d.y as f64, c, s);
    }
    let p = |a: &str| keys.pressed(key(s, a));
    let held = Held { forward: p("forward"), back: p("back"), left: p("left"), right: p("right"), run: p("run"), up: p("up"), down: p("down"), turn_left: p("turn_left"), turn_right: p("turn_right") };
    view.moving_keys = held.forward || held.back || held.left || held.right;
    view.want_run = held.run;
    if view.moving_keys || held.up || held.down || held.turn_left || held.turn_right {
        view.user_moved = true;
    }
    let dt = time.delta_secs_f64();
    let k = |on: bool| if on { 1.0 } else { 0.0 };
    view.cam.yaw = bearing(view.cam.yaw + (k(held.turn_right) - k(held.turn_left)) * c.turn_speed * dt);
    view.wish = move_wish(view.cam.yaw, held);
    // in play mode on foot, play::step is the single authoritative mover of the player and camera
    let play_on_foot = play.is_some() && view.mode != Mode::Fly && view.cam.top.is_none();
    if play_on_foot {
        view.vel = [0.0, 0.0, 0.0];
    } else {
        let mode = view.mode;
        let target_v = target_velocity(&view.cam, held, mode, c, &defs.camera);
        let tau = defs.camera.move_smooth_s;
        for (v, t) in view.vel.iter_mut().zip(target_v) {
            *v = smooth(*v, t, tau, dt);
        }
        let vel = view.vel;
        integrate(&mut view.cam, vel, mode, dt, &defs.camera, &map.0, walls.as_ref().map(|w| &w.0));
    }
}

/// the engine's camera follows the view, with instant pull-in and smooth ease-out on the third-person boom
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
    mut cams: Query<(&mut Transform, &mut Projection), With<Camera3d>>,
) {
    let e = &defs.camera;
    let z = zoom.map_or(1.0, |z| z.current);
    let dt = time.delta_secs_f64();
    let terrain = map.0.terrain.as_ref();
    let third = view.mode == Mode::Third && view.cam.top.is_none();
    if third {
        let target = third_person_arm(&view.cam, e, terrain, walls.as_ref().map(|w| &w.0), z);
        view.arm = if target < view.arm { target } else { smooth(view.arm, target, e.arm_recover_s, dt) };
    } else {
        view.arm = e.follow / z;
    }
    for (mut t, mut p) in &mut cams {
        *t = if third { third_person_at(&view.cam, e, view.arm, terrain) } else { view.cam.transform(e.top_height) };
        let fov = settings.fov.unwrap_or(lens.fov) / if third { 1.0 } else { z };
        *p = view.cam.projection(fov, e.near, lens.far, e.top_height);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::views::{angle_delta, ease_out};
    use crate::camera::zoom::{after, top_after};
    use crate::ui::hud::{compass, format_hour, help_text};
    use crate::ui::minimap;
    use crate::ui::settings::{gauge, key_label, Settings};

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
        let arm = third_person_arm(&cam_up, &defs.camera, None, None, 1.0);
        assert!(arm < defs.camera.follow);
        let tf = third_person_at(&cam_up, &defs.camera, arm, None);
        assert!(tf.translation.y >= defs.camera.clearance as f32 - 1e-4);

        // top-view pan speed scales with orthographic span
        let mut c_near = Cam::at(0.0, 0.0, 0.0, 0.0, defs.camera.eye);
        c_near.top = Some(defs.camera.top_span * 0.5);
        let mut c_far = Cam::at(0.0, 0.0, 0.0, 0.0, defs.camera.eye);
        c_far.top = Some(defs.camera.top_span * 2.0);
        let v_near = target_velocity(&c_near, Held { forward: true, ..default() }, Mode::Fly, &defs.controls, &defs.camera);
        let v_far = target_velocity(&c_far, Held { forward: true, ..default() }, Mode::Fly, &defs.controls, &defs.camera);
        assert!(v_far[1] > v_near[1] * 3.5);
    }

    #[test]
    fn viewpoint_glide_math_takes_shortest_arc() {
        assert!((angle_delta(350.0, 10.0) - 20.0).abs() < 1e-6);
        assert!((angle_delta(10.0, 350.0) + 20.0).abs() < 1e-6);
        assert_eq!(ease_out(0.0), 0.0);
        assert_eq!(ease_out(1.0), 1.0);
        assert!(ease_out(0.5) > 0.5);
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
        assert!(s.keys.contains_key("greet"));
        assert_eq!(key_label(KeyCode::KeyW), "W");
        assert_eq!(key_label(KeyCode::ShiftLeft), "Left Shift");
        assert_eq!(key_label(KeyCode::Digit1), "1");
        assert_eq!(gauge(0.5, 0.0, 1.0), "[#####-----]");
        assert!(s.conflicts("forward").is_empty());
        // create a conflict and verify detection + single-key reset
        s.keys.insert("back".into(), KeyCode::KeyW);
        assert!(s.conflicts("forward").iter().any(|c| c == "back"));
        let back_idx = s.ordered_keys().iter().position(|k| k == "back").unwrap();
        s.line = 7 + back_idx;
        assert!(s.reset_selected_key(&defs));
        assert_eq!(s.keys.get("back"), Some(&KeyCode::KeyS));

        let n = s.lines(&defs).len();
        s.line = n - 1;
        s.keep_visible(n, defs.ui.settings_visible);
        assert!(s.scroll + defs.ui.settings_visible >= n);
        // adjust volume down; ArrowLeft on reset row must NOT wipe settings, Enter/ArrowRight does
        let orig_vol = s.volume;
        s.line = 0;
        assert!(s.change(-1.0, &defs));
        assert!(s.volume < orig_vol);
        s.line = n - 1;
        assert!(!s.change(-1.0, &defs));
        assert!(s.volume < orig_vol);
        assert!(s.change(1.0, &defs));
        assert!((s.volume - orig_vol).abs() < 1e-9);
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
        let h_play = help_text(&s, true);
        assert!(h_play.contains("greet"));
        assert!(h_play.contains("F10"));
        assert!(h_play.contains("middle-click"));
        let (sx, sy, sside) = minimap::rect(1280.0, 800.0, false, &defs.ui);
        assert!((sx - (1280.0 - defs.ui.margin - defs.ui.minimap_px)).abs() < 1e-6);
        assert!((sy - defs.ui.margin).abs() < 1e-6);
        assert_eq!(sside, defs.ui.minimap_px);
        let (bx, by, bside) = minimap::rect(1280.0, 800.0, true, &defs.ui);
        assert!(bside > sside);
        assert!(((bx + bside * 0.5) - 640.0).abs() < 1e-6);
        assert!(((by + bside * 0.5) - 400.0).abs() < 1e-6);
    }
}
