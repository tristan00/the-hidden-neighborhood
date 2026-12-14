//! The window: look by dragging (or double-click to capture the mouse), WASD to move, Shift to run,
//! F walk/fly, Space and C up and down while flying, T top view, Esc to release the mouse or quit.
//! The title names the street and lot under the camera (defs/render/controls.toml).

use crate::cam::{bearing, Cam};
use crate::defs::{CameraDef, ControlsDef, Defs};
use crate::{Lens, TheMap};
use bevy::app::AppExit;
use bevy::input::mouse::AccumulatedMouseMotion;
use bevy::prelude::*;
use bevy::window::{CursorGrabMode, CursorOptions, PrimaryWindow};
use map::schema::Map;
use render_kit::plane::{inside, line_near};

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
}

/// the camera's state in the window
#[derive(Resource)]
pub struct View {
    pub cam: Cam,
    pub walk: bool,
    pub captured: bool,
    pub last_click: Option<f64>,
    pub title: String,
}

/// mouse movement (pixels) turns the view
pub fn look(cam: &mut Cam, dx: f64, dy: f64, c: &ControlsDef) {
    cam.yaw = bearing(cam.yaw + dx * c.look);
    cam.pitch = (cam.pitch - dy * c.look).clamp(-c.max_pitch, c.max_pitch);
}

/// moves the camera for the keys held over `dt` seconds
pub fn advance(cam: &mut Cam, held: Held, walk: bool, dt: f64, c: &ControlsDef, eye: &CameraDef, map: &Map) {
    let speed = match (walk && cam.top.is_none(), held.run) {
        (true, false) => c.walk_speed,
        (true, true) => c.run_speed,
        (false, false) => c.fly_speed,
        (false, true) => c.fly_run,
    };
    let y = cam.yaw.to_radians();
    let (fw, rt) = ([y.sin(), y.cos()], [y.cos(), -y.sin()]);
    let k = |on: bool| if on { 1.0 } else { 0.0 };
    let (f, r) = (k(held.forward) - k(held.back), k(held.right) - k(held.left));
    cam.x += (fw[0] * f + rt[0] * r) * speed * dt;
    cam.y += (fw[1] * f + rt[1] * r) * speed * dt;
    cam.ground = map.terrain.as_ref().map_or(0.0, |t| t.at([cam.x, cam.y]));
    if walk {
        cam.z = eye.eye;
    } else {
        cam.z = (cam.z + (k(held.up) - k(held.down)) * speed * dt).max(eye.near);
    }
}

/// the window's title: the map, the street nearest the camera, the lot it stands on, the mode
pub fn title(map: &Map, cam: &Cam, walk: bool) -> String {
    let p = [cam.x, cam.y];
    let street = map.streets.iter().filter(|s| !s.name.is_empty()).filter_map(|s| line_near(&s.line, p).map(|(d, _, _)| (d, &s.name))).min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, n)| n.clone()).unwrap_or_default();
    let lot = map.lots.iter().find(|l| inside(&l.rings, p)).map(|l| format!(" · lot {} {}", l.id, l.land_use.trim())).unwrap_or_default();
    let mode = if cam.top.is_some() { "top" } else if walk { "walk" } else { "fly" };
    format!("{} · {street}{lot} · {mode}", map.meta.label)
}

#[allow(clippy::too_many_arguments)]
pub fn steer(
    keys: Res<ButtonInput<KeyCode>>,
    buttons: Res<ButtonInput<MouseButton>>,
    motion: Res<AccumulatedMouseMotion>,
    time: Res<Time<Real>>,
    defs: Res<Defs>,
    map: Res<TheMap>,
    mut view: ResMut<View>,
    mut window: Query<(&mut Window, &mut CursorOptions), With<PrimaryWindow>>,
    mut exit: MessageWriter<AppExit>,
) {
    let Ok((mut win, mut cursor)) = window.single_mut() else { return };
    let c = &defs.controls;
    if !win.focused {
        return;
    }
    if keys.just_pressed(KeyCode::KeyF) {
        view.walk = !view.walk;
    }
    if keys.just_pressed(KeyCode::KeyT) {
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
        look(&mut view.cam, d.x as f64, d.y as f64, c);
    }
    let held = Held {
        forward: keys.pressed(KeyCode::KeyW),
        back: keys.pressed(KeyCode::KeyS),
        left: keys.pressed(KeyCode::KeyA),
        right: keys.pressed(KeyCode::KeyD),
        run: keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]),
        up: keys.pressed(KeyCode::Space),
        down: keys.pressed(KeyCode::KeyC),
    };
    let walk = view.walk;
    advance(&mut view.cam, held, walk, time.delta_secs_f64(), c, &defs.camera, &map.0);
    let t = title(&map.0, &view.cam, walk);
    if t != view.title {
        win.title.clone_from(&t);
        view.title = t;
    }
}

/// the engine's camera follows the view
pub fn place(view: Res<View>, defs: Res<Defs>, lens: Res<Lens>, mut cams: Query<(&mut Transform, &mut Projection, &mut bevy::pbr::DistanceFog), With<Camera3d>>) {
    for (mut t, mut p, mut fog) in &mut cams {
        *t = view.cam.transform(defs.camera.top_height);
        *p = view.cam.projection(lens.fov, defs.camera.near, lens.far, defs.camera.top_height);
        *fog = crate::light::fog(&defs.light, view.cam.top.is_some());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::schema::{Lot, Street};

    #[test]
    fn keys_move_along_the_view_and_title_names_the_place() {
        map::defs::init(&map::defs::test_root());
        let d = Defs::load().unwrap();
        let (c, e) = (&d.controls, &d.camera);
        let mut map = Map::default();
        map.meta.label = "test".into();
        map.streets.push(Street { name: "Test Street".into(), class: "residential".into(), line: vec![[-50.0, 0.0], [50.0, 0.0]], ..Default::default() });
        map.lots.push(Lot { id: 7, rings: vec![vec![[0.0, 5.0], [20.0, 5.0], [20.0, 25.0], [0.0, 25.0], [0.0, 5.0]]], land_use: "HOUSE".into(), ..Default::default() });
        let mut cam = Cam::at(0.0, 0.0, 0.0, 0.0, 0.0);
        // walking north (yaw 0) for 2 s at walking speed
        advance(&mut cam, Held { forward: true, ..Default::default() }, true, 2.0, c, e, &map);
        assert!((cam.y - 2.0 * c.walk_speed).abs() < 1e-9 && cam.x.abs() < 1e-9);
        assert_eq!(cam.z, e.eye);
        // running east after turning right by mouse
        look(&mut cam, 90.0 / c.look, 0.0, c);
        assert!((cam.yaw - 90.0).abs() < 1e-9);
        advance(&mut cam, Held { forward: true, run: true, ..Default::default() }, true, 1.0, c, e, &map);
        assert!((cam.x - c.run_speed).abs() < 1e-9);
        // into the lot: the title names the street and the lot
        cam.y = 10.0;
        let t = title(&map, &cam, true);
        assert!(t.contains("Test Street") && t.contains("lot 7 HOUSE") && t.contains("walk"), "{t}");
        // flying: Space climbs, C descends, never below the near plane
        advance(&mut cam, Held { up: true, ..Default::default() }, false, 1.0, c, e, &map);
        assert!((cam.z - (e.eye + c.fly_speed)).abs() < 1e-9);
        advance(&mut cam, Held { down: true, ..Default::default() }, false, 100.0, c, e, &map);
        assert_eq!(cam.z, e.near);
        // looking up stops at the pitch limit
        look(&mut cam, 0.0, -1e6, c);
        assert_eq!(cam.pitch, c.max_pitch);
    }
}
