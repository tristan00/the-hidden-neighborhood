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
use map::schema::Map;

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
}

impl View {
    pub fn new(cam: Cam, e: &CameraDef) -> View {
        View { cam, mode: Mode::Walk, captured: false, last_click: None, arm: e.follow, drag_px: 0.0, short_click: false, moving_keys: false }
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

/// moves the camera for the keys held over `dt` seconds, kept out of the solids
#[allow(clippy::too_many_arguments)]
pub fn advance(cam: &mut Cam, held: Held, mode: Mode, dt: f64, c: &ControlsDef, e: &CameraDef, map: &Map, walls: Option<&Solids>) {
    let on_foot = mode != Mode::Fly && cam.top.is_none();
    let speed = match (on_foot, held.run) {
        (true, false) => c.walk_speed,
        (true, true) => c.run_speed,
        (false, false) => c.fly_speed,
        (false, true) => c.fly_run,
    };
    let k = |on: bool| if on { 1.0 } else { 0.0 };
    cam.yaw = bearing(cam.yaw + (k(held.turn_right) - k(held.turn_left)) * c.turn_speed * dt);
    let y = cam.yaw.to_radians();
    let (fw, rt) = ([y.sin(), y.cos()], [y.cos(), -y.sin()]);
    let (mut f, mut r) = (k(held.forward) - k(held.back), k(held.right) - k(held.left));
    let len = f.hypot(r);
    if len > 1.0 {
        f /= len;
        r /= len;
    }
    cam.x += (fw[0] * f + rt[0] * r) * speed * dt;
    cam.y += (fw[1] * f + rt[1] * r) * speed * dt;
    cam.ground = map.terrain.as_ref().map_or(0.0, |t| t.at([cam.x, cam.y]));
    if on_foot {
        if !cam.absolute {
            cam.z = e.eye;
        }
    } else {
        cam.z = (cam.z + (k(held.up) - k(held.down)) * speed * dt).max(e.near);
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

/// target unobstructed third-person boom distance (m) behind the head along the view
pub fn third_person_arm(cam: &Cam, e: &CameraDef, walls: Option<&Solids>, zoom: f64) -> f64 {
    let head = cam.eye(e.top_height);
    let f = cam.forward();
    let follow = e.follow / zoom;
    let back = [head[0] - f[0] * follow, head[1] - f[1] * follow, head[2] - f[2] * follow];
    let share = walls.and_then(|w| w.ray(head, back)).map_or(1.0, |t| (t - e.clearance / follow).max(0.0));
    follow * share
}

/// the third-person camera positioned `arm` m behind the walker's eye along the view
pub fn third_person_at(cam: &Cam, e: &CameraDef, arm: f64) -> Transform {
    let head = cam.eye(e.top_height);
    let f = cam.forward();
    let eye = [head[0] - f[0] * arm, head[1] - f[1] * arm, head[2] - f[2] * arm];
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
    mut play: Option<ResMut<crate::play::Play>>,
    mut view: ResMut<View>,
    mut window: Query<(&Window, &mut CursorOptions), With<PrimaryWindow>>,
    mut sound: MessageWriter<audio::Play>,
    mut exit: MessageWriter<AppExit>,
) {
    view.short_click = false;
    view.moving_keys = false;
    let Ok((win, mut cursor)) = window.single_mut() else { return };
    let c = &defs.controls;
    if !win.focused || settings.open || settings.closed_frame {
        if cursor.grab_mode != CursorGrabMode::None {
            cursor.grab_mode = CursorGrabMode::None;
            cursor.visible = true;
            view.captured = false;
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
    let big_map = plan.as_ref().is_some_and(|p| p.big);
    let now = time.elapsed_secs_f64();
    if buttons.just_pressed(MouseButton::Left) && !big_map {
        view.drag_px = 0.0;
        if view.last_click.is_some_and(|t| now - t <= c.double_click) {
            view.captured = !view.captured;
            view.last_click = None;
        } else {
            view.last_click = Some(now);
        }
    }
    if buttons.pressed(MouseButton::Left) && !big_map {
        view.drag_px += (motion.delta.x as f64).hypot(motion.delta.y as f64);
    }
    if buttons.just_released(MouseButton::Left) && !big_map && !view.captured && view.drag_px < c.drag_px {
        view.short_click = true;
    }
    if keys.just_pressed(KeyCode::Escape) {
        if let Some(h) = help.as_mut().filter(|h| h.0) {
            h.0 = false;
            sound.write(audio::Play::ui("click"));
        } else if let Some(p) = plan.as_mut().filter(|p| p.big) {
            p.big = false;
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
        look(&mut view.cam, d.x as f64, d.y as f64, c, s);
    }
    let p = |a: &str| keys.pressed(key(s, a));
    let held = Held { forward: p("forward"), back: p("back"), left: p("left"), right: p("right"), run: p("run"), up: p("up"), down: p("down"), turn_left: p("turn_left"), turn_right: p("turn_right") };
    view.moving_keys = held.forward || held.back || held.left || held.right;
    let mode = view.mode;
    advance(&mut view.cam, held, mode, time.delta_secs_f64(), c, &defs.camera, &map.0, walls.as_ref().map(|w| &w.0));
}

/// the engine's camera follows the view, with instant pull-in and smooth ease-out on the third-person boom
pub fn place(
    mut view: ResMut<View>,
    time: Res<Time<Real>>,
    defs: Res<Defs>,
    settings: Res<Settings>,
    lens: Res<Lens>,
    walls: Option<Res<Walls>>,
    zoom: Option<Res<super::zoom::Zoom>>,
    mut cams: Query<(&mut Transform, &mut Projection), With<Camera3d>>,
) {
    let e = &defs.camera;
    let z = zoom.map_or(1.0, |z| z.current);
    let dt = time.delta_secs_f64();
    let third = view.mode == Mode::Third && view.cam.top.is_none();
    if third {
        let target = third_person_arm(&view.cam, e, walls.as_ref().map(|w| &w.0), z);
        view.arm = if target < view.arm { target } else { smooth(view.arm, target, e.arm_recover_s, dt) };
    } else {
        view.arm = e.follow / z;
    }
    for (mut t, mut p) in &mut cams {
        *t = if third { third_person_at(&view.cam, e, view.arm) } else { view.cam.transform(e.top_height) };
        let fov = settings.fov.unwrap_or(lens.fov) / if third { 1.0 } else { z };
        *p = view.cam.projection(fov, e.near, lens.far, e.top_height);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::zoom::{after, top_after};
    use crate::ui::hud::{compass, help_text};
    use crate::ui::minimap;
    use crate::ui::settings::{key_label, Settings};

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
        advance(&mut c_card, Held { forward: true, ..default() }, Mode::Walk, 1.0, &defs.controls, &defs.camera, &map, None);
        advance(&mut c_diag, Held { forward: true, right: true, ..default() }, Mode::Walk, 1.0, &defs.controls, &defs.camera, &map, None);
        let d_card = c_card.x.hypot(c_card.y);
        let d_diag = c_diag.x.hypot(c_diag.y);
        assert!((d_card - defs.controls.walk_speed).abs() < 1e-6);
        assert!((d_diag - defs.controls.walk_speed).abs() < 1e-6);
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
    fn settings_scroll_volume_reset_and_labels() {
        let defs = test_defs();
        let mut s = Settings::defaults(&defs).expect("defaults");
        assert!(s.keys.contains_key("help"));
        assert!(s.keys.contains_key("greet"));
        assert_eq!(key_label(KeyCode::KeyW), "W");
        assert_eq!(key_label(KeyCode::ShiftLeft), "Left Shift");
        assert_eq!(key_label(KeyCode::Digit1), "1");
        let n = s.lines(&defs).len();
        s.line = n - 1;
        s.keep_visible(n, defs.ui.settings_visible);
        assert!(s.scroll + defs.ui.settings_visible >= n);
        // adjust volume down, then reset defaults via last row
        let orig_vol = s.volume;
        s.line = 0;
        s.change(-1.0, &defs);
        assert!(s.volume < orig_vol);
        s.line = n - 1;
        s.change(1.0, &defs);
        assert!((s.volume - orig_vol).abs() < 1e-9);
    }

    #[test]
    fn compass_help_and_minimap_rect() {
        let defs = test_defs();
        let s = Settings::defaults(&defs).expect("defaults");
        assert_eq!(compass(0.0), "N");
        assert_eq!(compass(45.0), "NE");
        assert_eq!(compass(90.0), "E");
        assert_eq!(compass(180.0), "S");
        assert_eq!(compass(270.0), "W");
        assert_eq!(compass(359.0), "N");
        let h_play = help_text(&s, true);
        assert!(h_play.contains("greet"));
        assert!(h_play.contains("F10"));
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
