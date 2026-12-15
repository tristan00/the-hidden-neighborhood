//! Zoom (GAM303): the mouse wheel narrows the view on foot and in flight (the field of view divided
//! by the zoom), in third person brings the camera nearer the walker (its follow distance divided
//! by it), and in top view scales the orthographic span. Zoom eases smoothly toward its target.
//! Values in defs/render/camera.toml [zoom].

use super::controls::{smooth, View};
use crate::audio;
use crate::defs::Defs;
use crate::ui::hud::Help;
use crate::ui::minimap::Plan;
use crate::ui::settings::{node_hovered, Settings};
use crate::ui::HudBlock;
use bevy::input::mouse::{AccumulatedMouseScroll, MouseScrollUnit};
use bevy::prelude::*;
use bevy::ui::UiGlobalTransform;
use bevy::window::PrimaryWindow;
use serde::Deserialize;

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct ZoomDef {
    /// least and most zoom, the factor one wheel step changes it by, and smoothing time constant (s)
    pub range: [f64; 2],
    pub step: f64,
    pub smooth_s: f64,
}

#[derive(Resource)]
pub struct Zoom {
    pub current: f64,
    pub target: f64,
    pub top_target: Option<f64>,
    /// latched cursor offset from window centre (px) while easing top-view zoom, so moving the mouse mid-ease does not drift the anchor
    pub top_anchor: Option<[f64; 2]>,
}

impl Default for Zoom {
    fn default() -> Self {
        Zoom { current: 1.0, target: 1.0, top_target: None, top_anchor: None }
    }
}

/// the zoom after `steps` wheel steps (up zooms in)
pub fn after(z: f64, steps: f64, d: &ZoomDef) -> f64 {
    (z * d.step.powf(steps)).clamp(d.range[0], d.range[1])
}

/// the top-view orthographic span after `steps` wheel steps (up zooms in -> smaller span)
pub fn top_after(span: f64, steps: f64, d: &ZoomDef, range: [f64; 2]) -> f64 {
    (span / d.step.powf(steps)).clamp(range[0], range[1])
}

/// top-view camera centre after zooming from `old_span` to `new_span` while keeping the map point
/// under `cursor_offset_px` (screen px from window centre, +x right, +y down) anchored on screen
pub fn top_zoom_at(cam_xy: [f64; 2], cursor_offset_px: [f64; 2], old_span: f64, new_span: f64, win_h: f64, yaw_deg: f64) -> [f64; 2] {
    let dk = (old_span - new_span) / win_h.max(1.0);
    let y = yaw_deg.to_radians();
    // right = [cos(yaw), -sin(yaw)], forward = [sin(yaw), cos(yaw)]
    let mx = cursor_offset_px[0] * dk;
    let my = -cursor_offset_px[1] * dk;
    [cam_xy[0] + y.cos() * mx + y.sin() * my, cam_xy[1] - y.sin() * mx + y.cos() * my]
}

/// converts raw accumulated scroll into proportional zoom steps for both notched wheels and precision touchpads
pub fn scroll_steps(scroll: &AccumulatedMouseScroll) -> f64 {
    if scroll.delta.y == 0.0 {
        return 0.0;
    }
    let raw = match scroll.unit {
        MouseScrollUnit::Line => scroll.delta.y as f64,
        MouseScrollUnit::Pixel => scroll.delta.y as f64 / 60.0,
    };
    raw.clamp(-4.0, 4.0)
}

#[allow(clippy::too_many_arguments)]
pub fn wheel(
    scroll: Res<AccumulatedMouseScroll>,
    buttons: Res<ButtonInput<MouseButton>>,
    time: Res<Time<Real>>,
    defs: Res<Defs>,
    settings: Res<Settings>,
    map: Res<crate::TheMap>,
    help: Option<Res<Help>>,
    plan: Option<Res<Plan>>,
    play: Option<Res<crate::play::Play>>,
    windows: Query<&Window, With<PrimaryWindow>>,
    hud_blocks: Query<(&ComputedNode, &UiGlobalTransform), With<HudBlock>>,
    mut view: ResMut<View>,
    mut zoom: ResMut<Zoom>,
    mut sound: MessageWriter<audio::Play>,
) {
    let dt = time.delta_secs_f64().min(0.1);
    let zdef = &defs.camera.zoom;
    let win = windows.single().ok();
    let focused = win.is_some_and(|w| w.focused);
    let modal = crate::ui::modal_open(&settings, help.as_deref())
        || plan.is_some_and(|p| p.big)
        || play.is_some_and(|p| p.blocking_overlay());
    if focused && !modal {
        if buttons.just_pressed(MouseButton::Middle) {
            let mut changed = false;
            if let Some(span) = view.cam.top {
                if (span - defs.camera.top_span).abs() > 1e-2 || view.cam.yaw.abs() > 1e-2 {
                    zoom.top_target = Some(defs.camera.top_span);
                    zoom.top_anchor = None;
                    view.cam.yaw = 0.0;
                    changed = true;
                }
            } else if (zoom.target - 1.0).abs() > 1e-3 {
                zoom.target = 1.0;
                changed = true;
            }
            if changed {
                sound.write(audio::Play::ui("click"));
            }
        }
        let phys_cursor = win.and_then(|w| w.physical_cursor_position());
        let over_hud = !view.captured && hud_blocks.iter().any(|(cn, at)| cn.size.x > 0.0 && cn.size.y > 0.0 && node_hovered(phys_cursor, cn, at));
        let steps = if over_hud { 0.0 } else { scroll_steps(&scroll) };
        if steps != 0.0 {
            if let Some(span) = view.cam.top {
                let base = zoom.top_target.unwrap_or(span);
                zoom.top_target = Some(top_after(base, steps, zdef, defs.camera.top_span_range));
                zoom.top_anchor = win
                    .filter(|_| !view.captured)
                    .and_then(|w| w.cursor_position().map(|c| [c.x as f64 - w.width() as f64 * 0.5, c.y as f64 - w.height() as f64 * 0.5]));
            } else {
                zoom.target = after(zoom.target, steps, zdef);
            }
        }
    }
    zoom.current = smooth(zoom.current, zoom.target, zdef.smooth_s, dt);
    match (view.cam.top, zoom.top_target) {
        (Some(span), Some(t)) => {
            let smoothed = smooth(span, t, zdef.smooth_s, dt);
            let done = (smoothed - t).abs() < 1e-3;
            let next = if done { t } else { smoothed };
            if let (Some(w), Some(off)) = (win.filter(|_| !view.captured && (next - span).abs() > 1e-6), zoom.top_anchor) {
                let [nx, ny] = top_zoom_at([view.cam.x, view.cam.y], off, span, next, w.height() as f64, view.cam.yaw);
                (view.cam.x, view.cam.y) = (nx, ny);
                super::controls::clamp_to_map(&mut view.cam, map.0.meta.half_size, false);
                view.cam.ground = map.0.terrain.as_ref().map_or(0.0, |ter| ter.at([view.cam.x, view.cam.y]));
            }
            view.cam.top = Some(next);
            if done {
                zoom.top_target = None;
                zoom.top_anchor = None;
            }
        }
        (None, Some(_)) => {
            zoom.top_target = None;
            zoom.top_anchor = None;
        }
        _ => {}
    }
}
