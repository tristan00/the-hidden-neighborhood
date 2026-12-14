//! The window's camera: look by dragging (or double-click to capture the mouse), move with the
//! bound keys (defs/render/controls.toml, rebound in the settings), run, turn with keys, cycle
//! walk / third person / fly, climb and sink in flight, top view, Esc to release the mouse or quit.
//! The walker and the flyer are held out of solid pieces; the third-person camera is pulled in in
//! front of them. Only the camera moves; nothing is hidden.

use super::collide::Solids;
use super::{bearing, Cam, Mode};
use crate::defs::{CameraDef, ControlsDef, Defs};
use crate::ui::settings::Settings;
use crate::{Lens, TheMap};
use bevy::app::AppExit;
use bevy::input::mouse::AccumulatedMouseMotion;
use bevy::prelude::*;
use bevy::window::{CursorGrabMode, CursorOptions, PrimaryWindow};
use map::schema::Map;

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
    let (f, r) = (k(held.forward) - k(held.back), k(held.right) - k(held.left));
    cam.x += (fw[0] * f + rt[0] * r) * speed * dt;
    cam.y += (fw[1] * f + rt[1] * r) * speed * dt;
    cam.ground = map.terrain.as_ref().map_or(0.0, |t| t.at([cam.x, cam.y]));
    if on_foot {
        cam.z = e.eye;
        cam.absolute = false;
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

/// the third-person camera: `follow` m behind the walker's eye along the view, pulled in to
/// `clearance` m in front of the first solid between them
pub fn third_person(cam: &Cam, e: &CameraDef, walls: Option<&Solids>, zoom: f64) -> Transform {
    let head = [cam.x, cam.y, cam.ground + e.eye];
    let f = cam.forward();
    let follow = e.follow / zoom;
    let back = [head[0] - f[0] * follow, head[1] - f[1] * follow, head[2] - f[2] * follow];
    let share = walls.and_then(|w| w.ray(head, back)).map_or(1.0, |t| (t - e.clearance / follow).max(0.0));
    let eye = [head[0] + (back[0] - head[0]) * share, head[1] + (back[1] - head[1]) * share, head[2] + (back[2] - head[2]) * share];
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
    mut view: ResMut<View>,
    mut window: Query<(&Window, &mut CursorOptions), With<PrimaryWindow>>,
    mut exit: MessageWriter<AppExit>,
) {
    let Ok((win, mut cursor)) = window.single_mut() else { return };
    let c = &defs.controls;
    if !win.focused || settings.open {
        return;
    }
    let s = &settings;
    if keys.just_pressed(key(s, "mode")) {
        view.mode = match view.mode {
            Mode::Walk => Mode::Third,
            Mode::Third => Mode::Fly,
            Mode::Fly => Mode::Walk,
        };
    }
    if keys.just_pressed(key(s, "fly")) {
        view.mode = if view.mode == Mode::Fly { Mode::Walk } else { Mode::Fly };
    }
    if keys.just_pressed(key(s, "top")) {
        view.cam.top = if view.cam.top.is_some() { None } else { Some(defs.camera.top_span) };
    }
    let now = time.elapsed_secs_f64();
    if buttons.just_pressed(MouseButton::Left) {
        if view.last_click.is_some_and(|t| now - t <= c.double_click) {
            view.captured = !view.captured;
            view.last_click = None;
        } else {
            view.last_click = Some(now);
        }
    }
    if keys.just_pressed(KeyCode::Escape) {
        if view.captured {
            view.captured = false;
        } else {
            exit.write(AppExit::Success);
        }
    }
    let grab = if view.captured { CursorGrabMode::Locked } else { CursorGrabMode::None };
    if cursor.grab_mode != grab {
        cursor.grab_mode = grab;
        cursor.visible = !view.captured;
    }
    if buttons.pressed(MouseButton::Left) || view.captured {
        let d = motion.delta;
        look(&mut view.cam, d.x as f64, d.y as f64, c, s);
    }
    let p = |a: &str| keys.pressed(key(s, a));
    let held = Held { forward: p("forward"), back: p("back"), left: p("left"), right: p("right"), run: p("run"), up: p("up"), down: p("down"), turn_left: p("turn_left"), turn_right: p("turn_right") };
    let mode = view.mode;
    advance(&mut view.cam, held, mode, time.delta_secs_f64(), c, &defs.camera, &map.0, walls.as_ref().map(|w| &w.0));
}

/// the engine's camera follows the view
pub fn place(view: Res<View>, defs: Res<Defs>, settings: Res<Settings>, lens: Res<Lens>, walls: Option<Res<Walls>>, zoom: Option<Res<super::zoom::Zoom>>, mut cams: Query<(&mut Transform, &mut Projection), With<Camera3d>>) {
    let e = &defs.camera;
    let z = zoom.map_or(1.0, |z| z.0);
    for (mut t, mut p) in &mut cams {
        let third = view.mode == Mode::Third && view.cam.top.is_none();
        *t = if third { third_person(&view.cam, e, walls.as_ref().map(|w| &w.0), z) } else { view.cam.transform(e.top_height) };
        let fov = settings.fov.unwrap_or(lens.fov) / if third { 1.0 } else { z };
        *p = view.cam.projection(fov, e.near, lens.far, e.top_height);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use render_kit::{Builder, Paint};

    #[test]
    fn keys_move_along_the_view_and_walls_stop_the_walker() {
        map::defs::init(&map::defs::test_root());
        let d = Defs::load().unwrap();
        let (c, e) = (&d.controls, &d.camera);
        let s = Settings::defaults(&d).unwrap();
        let map = Map::default();
        let mut cam = Cam::at(0.0, 0.0, 0.0, 0.0, 0.0);
        // walking north (yaw 0) for 2 s at walking speed
        advance(&mut cam, Held { forward: true, ..Default::default() }, Mode::Walk, 2.0, c, e, &map, None);
        assert!((cam.y - 2.0 * c.walk_speed).abs() < 1e-9 && cam.x.abs() < 1e-9);
        assert_eq!(cam.z, e.eye);
        // running east after turning right by mouse; inverted, the mouse turns the pitch the other way
        look(&mut cam, 90.0 / c.look, 0.0, c, &s);
        assert!((cam.yaw - 90.0).abs() < 1e-9);
        advance(&mut cam, Held { forward: true, run: true, ..Default::default() }, Mode::Walk, 1.0, c, e, &map, None);
        assert!((cam.x - c.run_speed).abs() < 1e-9);
        let inv = Settings { invert_y: true, ..s.clone() };
        let (mut a, mut b) = (cam, cam);
        look(&mut a, 0.0, 10.0, c, &s);
        look(&mut b, 0.0, 10.0, c, &inv);
        assert!(a.pitch < cam.pitch && b.pitch > cam.pitch);
        // the turn keys turn
        advance(&mut cam, Held { turn_left: true, ..Default::default() }, Mode::Walk, 1.0, c, e, &map, None);
        assert!((cam.yaw - bearing(90.0 - c.turn_speed)).abs() < 1e-9);
        // flying: up climbs, down sinks, never below the near plane
        advance(&mut cam, Held { up: true, ..Default::default() }, Mode::Fly, 1.0, c, e, &map, None);
        assert!((cam.z - (e.eye + c.fly_speed)).abs() < 1e-9);
        advance(&mut cam, Held { down: true, ..Default::default() }, Mode::Fly, 100.0, c, e, &map, None);
        assert_eq!(cam.z, e.near);
        look(&mut cam, 0.0, -1e6, c, &s);
        assert_eq!(cam.pitch, c.max_pitch);
        // a wall 2 m north: walking into it for 10 s stops a body radius short
        let mut b = Builder::new(None);
        b.quad([-10.0, 2.0, 0.0], [10.0, 2.0, 0.0], [10.0, 2.0, 6.0], [-10.0, 2.0, 6.0], &Paint::new("wall", [1, 1, 1]));
        let walls = Solids::new(&[&b.finish().remove(0).mesh], d.stream.chunk);
        let mut w = Cam::at(0.0, 0.0, 0.0, 0.0, 0.0);
        for _ in 0..100 {
            advance(&mut w, Held { forward: true, ..Default::default() }, Mode::Walk, 0.1, c, e, &map, Some(&walls));
        }
        assert!(w.y <= 2.0 - e.body_radius + 1e-6 && w.y > 1.0, "{}", w.y);
        // the third-person camera stands behind the walker, in front of the wall behind it
        let mut back = Cam::at(0.0, 0.0, 180.0, 0.0, 0.0);
        back.y = 2.0 - e.follow * 0.5;
        let t = third_person(&back, e, Some(&walls), 1.0);
        assert!(-t.translation.z < 2.0, "{t:?}");
    }
}
