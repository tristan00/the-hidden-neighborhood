//! Zoom (GAM303): the mouse wheel narrows the view on foot and in flight (the field of view divided
//! by the zoom), in third person brings the camera nearer the walker (its follow distance divided
//! by it), and in top view scales the orthographic span. Zoom eases smoothly toward its target.
//! Values in defs/render/camera.toml [zoom].

use super::controls::{smooth, View};
use crate::audio;
use crate::defs::Defs;
use crate::ui::hud::Help;
use crate::ui::minimap::Plan;
use crate::ui::settings::Settings;
use bevy::input::mouse::{AccumulatedMouseScroll, MouseScrollUnit};
use bevy::prelude::*;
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
}

impl Default for Zoom {
    fn default() -> Self {
        Zoom { current: 1.0, target: 1.0, top_target: None }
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
    help: Option<Res<Help>>,
    plan: Option<Res<Plan>>,
    play: Option<Res<crate::play::Play>>,
    windows: Query<&Window, With<PrimaryWindow>>,
    mut view: ResMut<View>,
    mut zoom: ResMut<Zoom>,
    mut sound: MessageWriter<audio::Play>,
) {
    let dt = time.delta_secs_f64();
    let zdef = &defs.camera.zoom;
    let focused = windows.single().is_ok_and(|w| w.focused);
    let modal = crate::ui::modal_open(&settings, help.as_deref())
        || plan.is_some_and(|p| p.big)
        || play.is_some_and(|p| p.blocking_overlay());
    if focused && !modal {
        if buttons.just_pressed(MouseButton::Middle) {
            if view.cam.top.is_some() {
                zoom.top_target = Some(defs.camera.top_span);
            } else {
                zoom.target = 1.0;
            }
            sound.write(audio::Play::ui("click"));
        }
        let steps = scroll_steps(&scroll);
        if steps != 0.0 {
            if let Some(span) = view.cam.top {
                let base = zoom.top_target.unwrap_or(span);
                zoom.top_target = Some(top_after(base, steps, zdef, defs.camera.top_span_range));
            } else {
                zoom.target = after(zoom.target, steps, zdef);
            }
        }
    }
    zoom.current = smooth(zoom.current, zoom.target, zdef.smooth_s, dt);
    match (view.cam.top, zoom.top_target) {
        (Some(span), Some(t)) => view.cam.top = Some(smooth(span, t, zdef.smooth_s, dt)),
        (None, Some(_)) => zoom.top_target = None,
        _ => {}
    }
}
