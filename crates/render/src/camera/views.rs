//! Named viewpoints (VIS-175, VIS-178) and route markers (GAM313): places worth looking at, found
//! in the map and its game layer: a gate in a barrier (gap), a way through narrower than a person
//! (hole), a drainpipe climbed (pipe), a jump between roofs (roof_gap), a back garden, a street, a
//! shop front, and each furnished room from inside. A viewpoint is a target and an eye standing off
//! from it at its kind's distance and height, facing it; a room's eye stands inside the room, clear
//! of its walls, at the distance range from its tallest piece of furniture. The view key steps
//! through them (the camera flies there); the markers key draws a marker over each target.
//! Values in defs/render/camera.toml [views].

use super::controls::View;
use super::Mode;
use crate::defs::Defs;
use crate::ui::settings::Settings;
use bevy::prelude::*;
use map::game::GameLayer;
use map::schema::Map;
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct ViewsDef {
    /// per kind: the eye's distance from the target and its height over the target (m)
    pub stand_off: BTreeMap<String, [f64; 2]>,
    /// route links narrower than this (m) are holes
    pub hole_width: f64,
    /// a room's eye: distance range from the anchor, clearance from the walls, height, step (m)
    pub room: [f64; 2],
    pub room_clear: f64,
    pub room_eye: f64,
    pub room_step: f64,
    /// bearings tried on each ring round the anchor
    pub room_bearings: usize,
    /// the markers' colour (sRGB 0-1)
    pub marker_colour: [f32; 3],
    /// a marker's radius and height over its target (m)
    pub marker: [f64; 2],
}

#[derive(Clone, Debug)]
pub struct Viewpoint {
    pub name: String,
    pub target: [f64; 3],
    pub eye: [f64; 3],
}

#[derive(Clone, Copy, Debug)]
pub struct Glide {
    pub from: [f64; 5],
    pub to: [f64; 5],
    pub elapsed: f64,
    pub duration: f64,
    pub keep_absolute: bool,
}

/// shortest signed angular delta (degrees, -180..=180) from `a` to `b`
pub fn angle_delta(a: f64, b: f64) -> f64 {
    (b - a + 180.0).rem_euclid(360.0) - 180.0
}

/// smoothstep S-curve interpolation factor for progress `u` in 0..=1 (zero velocity at both ends)
pub fn ease_glide(u: f64) -> f64 {
    let t = u.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[derive(Resource, Default)]
pub struct Views {
    pub list: Vec<Viewpoint>,
    at: Option<usize>,
    markers: bool,
    glide: Option<Glide>,
}

impl Views {
    pub fn new(list: Vec<Viewpoint>) -> Views {
        Views { list, at: None, markers: false, glide: None }
    }

    pub fn show_markers(&self) -> bool {
        self.markers
    }

    /// smoothly glides the camera from its current pose to `[x, y, z, yaw, pitch]`
    pub fn start_glide(&mut self, view: &mut View, to: [f64; 5], dur: f64, top_height: f64, absolute: bool) {
        let start = if absolute { view.cam.eye(top_height) } else { [view.cam.x, view.cam.y, view.cam.z] };
        view.cam.absolute = absolute;
        view.cam.top = None;
        view.vel = [0.0, 0.0, 0.0];
        if dur <= 0.0 {
            (view.cam.x, view.cam.y, view.cam.z, view.cam.yaw, view.cam.pitch) = (to[0], to[1], to[2], to[3], to[4]);
            self.glide = None;
        } else {
            self.glide = Some(Glide {
                from: [start[0], start[1], start[2], view.cam.yaw, view.cam.pitch],
                to,
                elapsed: 0.0,
                duration: dur,
                keep_absolute: absolute,
            });
        }
    }
}

fn ground(map: &Map, p: [f64; 2]) -> f64 {
    map.terrain.as_ref().map_or(0.0, |t| t.at(p))
}

/// an eye standing off from a target along `away` (a unit plan direction)
fn stand(d: &ViewsDef, kind: &str, target: [f64; 3], away: [f64; 2]) -> Option<[f64; 3]> {
    let [dist, up] = *d.stand_off.get(kind)?;
    Some([target[0] + away[0] * dist, target[1] + away[1] * dist, target[2] + up])
}

fn unit(v: [f64; 2]) -> [f64; 2] {
    let l = v[0].hypot(v[1]);
    if l > 0.0 {
        [v[0] / l, v[1] / l]
    } else {
        [1.0, 0.0]
    }
}

/// the point `s` m along a line
fn along(line: &[[f64; 2]], s: f64) -> Option<([f64; 2], [f64; 2])> {
    let mut left = s;
    for w in line.windows(2) {
        let l = (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]);
        if left <= l && l > 0.0 {
            let u = [(w[1][0] - w[0][0]) / l, (w[1][1] - w[0][1]) / l];
            return Some(([w[0][0] + u[0] * left, w[0][1] + u[1] * left], u));
        }
        left -= l;
    }
    None
}

pub fn find(map: &Map, layer: Option<&GameLayer>, d: &ViewsDef) -> Vec<Viewpoint> {
    let mut out = vec![];
    let mut push = |name: String, kind: &str, target: [f64; 3], away: [f64; 2]| {
        if let Some(eye) = stand(d, kind, target, unit(away)) {
            out.push(Viewpoint { name, target, eye });
        }
    };
    for (i, b) in map.barriers.iter().enumerate() {
        for g in &b.gates {
            if let Some((p, u)) = along(&b.line, (g.from + g.to) / 2.0) {
                push(format!("gap {i}"), "gap", [p[0], p[1], ground(map, p)], [-u[1], u[0]]);
            }
        }
    }
    if let Some(l) = layer {
        let nodes = &l.route.nodes;
        for (i, k) in l.route.links.iter().enumerate() {
            let (Some(a), Some(b)) = (nodes.get(k.a), nodes.get(k.b)) else { continue };
            let mid = [(a.p[0] + b.p[0]) / 2.0, (a.p[1] + b.p[1]) / 2.0];
            let across = [-(b.p[1] - a.p[1]), b.p[0] - a.p[0]];
            let z = (a.z + b.z) / 2.0;
            if k.kind == "climb_pipe" {
                push(format!("pipe {i}"), "pipe", [a.p[0], a.p[1], a.z.max(b.z)], across);
            } else if k.kind == "jump" && a.kind == "roof" && b.kind == "roof" {
                push(format!("roof gap {i}"), "roof_gap", [mid[0], mid[1], z], across);
            } else if k.width > 0.0 && k.width < d.hole_width {
                push(format!("hole {i}"), "hole", [mid[0], mid[1], z], across);
            }
        }
    }
    for (i, lot) in map.lots.iter().enumerate() {
        let (Some(h), Some(ring)) = (lot.house, lot.rings.first()) else { continue };
        let Some(house) = map.buildings.get(h) else { continue };
        let c = centroid(ring);
        let hc = house.rings.first().map(|r| centroid(r)).unwrap_or(c);
        // the garden: the lot's middle away from the house, looked at from the house's side
        push(format!("garden {i}"), "garden", [c[0], c[1], ground(map, c)], [hc[0] - c[0], hc[1] - c[1]]);
    }
    for (i, s) in map.streets.iter().enumerate() {
        let len: f64 = s.line.windows(2).map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1])).sum();
        if let Some((p, u)) = along(&s.line, len / 2.0) {
            push(format!("street {}", if s.name.is_empty() { i.to_string() } else { s.name.clone() }), "street", [p[0], p[1], ground(map, p)], [-u[0], -u[1]]);
        }
    }
    for b in map.buildings.iter().filter(|b| !b.business.is_empty()) {
        let Some(o) = b.openings.iter().find(|o| o.kind == "shopfront" || o.kind == "door") else { continue };
        let Some(r) = b.rings.get(o.ring) else { continue };
        let (Some(a), Some(c)) = (r.get(o.edge), r.get(o.edge + 1)) else { continue };
        let u = unit([c[0] - a[0], c[1] - a[1]]);
        let p = [a[0] + u[0] * o.along, a[1] + u[1] * o.along];
        // outward: the edge's normal pointing away from the footprint's middle
        let c = centroid(r);
        let n = [-u[1], u[0]];
        let out_dir = if n[0] * (p[0] - c[0]) + n[1] * (p[1] - c[1]) >= 0.0 { n } else { [-n[0], -n[1]] };
        push(format!("shop {}", b.business[0].name), "shop", [p[0], p[1], b.base + o.sill + o.height / 2.0], out_dir);
    }
    for it in &map.interiors {
        let Some(bl) = map.buildings.get(it.building) else { continue };
        for (li, lvl) in it.levels.iter().enumerate() {
            for (ri, room) in lvl.rooms.iter().enumerate() {
                if let Some(v) = room_view(d, bl.base + lvl.z, room, &lvl.furniture) {
                    out.push(Viewpoint { name: format!("room {} {} {li}.{ri}", it.building, room.kind), ..v });
                }
            }
        }
    }
    out
}

fn centroid(r: &[[f64; 2]]) -> [f64; 2] {
    let n = r.len().max(1) as f64;
    let s = r.iter().fold([0.0, 0.0], |a, p| [a[0] + p[0], a[1] + p[1]]);
    [s[0] / n, s[1] / n]
}

/// a room seen from inside: the eye on a ring round the tallest piece in it, within the distance
/// range, inside the room and clear of its walls, the farthest such
fn room_view(d: &ViewsDef, z: f64, room: &map::layers::Room, furniture: &[map::schema::Prop]) -> Option<Viewpoint> {
    let anchor = furniture.iter().filter(|f| render_kit::plane::inside(&room.rings, f.p)).max_by(|a, b| a.height.total_cmp(&b.height))?;
    let clear = |p: [f64; 2]| {
        render_kit::plane::inside(&room.rings, p) && room.rings.iter().all(|r| r.windows(2).all(|w| render_kit::plane::seg_dist(p, w[0], w[1]) >= d.room_clear))
    };
    let mut best: Option<([f64; 2], f64)> = None;
    let mut r = d.room[0];
    while r <= d.room[1] {
        for k in 0..d.room_bearings {
            let a = k as f64 * std::f64::consts::TAU / d.room_bearings as f64;
            let p = [anchor.p[0] + r * a.cos(), anchor.p[1] + r * a.sin()];
            if clear(p) && best.is_none_or(|b| r > b.1) {
                best = Some((p, r));
            }
        }
        r += d.room_step;
    }
    let (p, _) = best?;
    Some(Viewpoint { name: String::new(), target: [anchor.p[0], anchor.p[1], z + anchor.height / 2.0], eye: [p[0], p[1], z + d.room_eye] })
}

/// the view key: glides smoothly to the next (or Shift+view: previous) viewpoint and faces its target;
/// the markers key shows or hides the markers
#[allow(clippy::too_many_arguments)]
pub fn keys(
    keys: Res<ButtonInput<KeyCode>>,
    settings: Res<Settings>,
    help: Option<Res<crate::ui::hud::Help>>,
    plan: Option<Res<crate::ui::minimap::Plan>>,
    play: Option<Res<crate::play::Play>>,
    defs: Res<Defs>,
    time: Res<Time<Real>>,
    mut views: ResMut<Views>,
    mut view: ResMut<View>,
    mut notice: ResMut<crate::ui::hud::Notice>,
    mut sound: MessageWriter<crate::audio::Play>,
) {
    if crate::ui::modal_open(&settings, help.as_deref())
        || plan.is_some_and(|p| p.big)
        || play.is_some_and(|p| p.blocking_overlay())
    {
        return;
    }
    let pressed = |a: &str| settings.keys.get(a).is_some_and(|k| keys.just_pressed(*k));
    if pressed("markers") {
        views.markers = !views.markers;
        sound.write(crate::audio::Play::ui(if views.markers { "ui_open" } else { "ui_close" }));
    }
    if !pressed("view") || views.list.is_empty() {
        return;
    }
    let shift = keys.pressed(KeyCode::ShiftLeft) || keys.pressed(KeyCode::ShiftRight);
    let n = views.list.len();
    let i = match (views.at, shift) {
        (None, false) => 0,
        (None, true) => n - 1,
        (Some(cur), false) => (cur + 1) % n,
        (Some(cur), true) => (cur + n - 1) % n,
    };
    views.at = Some(i);
    let v = views.list[i].clone();
    *notice = crate::ui::hud::Notice { text: format!("{} ({} of {})", v.name, i + 1, n), until: time.elapsed_secs_f64() + defs.ui.notice_s };
    sound.write(crate::audio::Play::ui("click"));
    let (dx, dy, dz) = (v.target[0] - v.eye[0], v.target[1] - v.eye[1], v.target[2] - v.eye[2]);
    let to_yaw = dx.atan2(dy).to_degrees().rem_euclid(map::units::DEG_TURN);
    let to_pitch = dz.atan2(dx.hypot(dy)).to_degrees().clamp(-defs.controls.max_pitch, defs.controls.max_pitch);
    view.mode = Mode::Fly;
    views.start_glide(&mut view, [v.eye[0], v.eye[1], v.eye[2], to_yaw, to_pitch], defs.camera.glide_s, defs.camera.top_height, true);
}

/// advances an active camera glide; cancelled immediately if the user steers or looks
pub fn glide(time: Res<Time<Real>>, map: Res<crate::TheMap>, mut views: ResMut<Views>, mut view: ResMut<View>) {
    let Some(mut g) = views.glide else { return };
    if view.user_moved || view.cam.top.is_some() {
        views.glide = None;
        return;
    }
    g.elapsed += time.delta_secs_f64().min(0.1);
    let u = (g.elapsed / g.duration.max(f64::EPSILON)).clamp(0.0, 1.0);
    let e = ease_glide(u);
    view.cam.x = g.from[0] + (g.to[0] - g.from[0]) * e;
    view.cam.y = g.from[1] + (g.to[1] - g.from[1]) * e;
    view.cam.z = g.from[2] + (g.to[2] - g.from[2]) * e;
    view.cam.yaw = super::bearing(g.from[3] + angle_delta(g.from[3], g.to[3]) * e);
    view.cam.pitch = g.from[4] + (g.to[4] - g.from[4]) * e;
    view.cam.ground = map.0.terrain.as_ref().map_or(0.0, |t| t.at([view.cam.x, view.cam.y]));
    view.cam.absolute = g.keep_absolute;
    views.glide = (u < 1.0).then_some(g);
}

pub fn markers(views: Res<Views>, defs: Res<Defs>, mut gizmos: Gizmos) {
    if !views.markers {
        return;
    }
    let [r, up] = defs.camera.views.marker;
    for v in &views.list {
        // the map's x east, y north, z up as the engine's x, -z, y (camera/mod.rs)
        let p = Vec3::new(v.target[0] as f32, (v.target[2] + up) as f32, -v.target[1] as f32);
        let c = defs.camera.views.marker_colour;
        gizmos.sphere(Isometry3d::from_translation(p), r as f32, Color::srgb(c[0], c[1], c[2]));
    }
}
