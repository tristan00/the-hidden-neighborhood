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
    pub range: [f64; 2],
    pub step: f64,
    pub smooth_s: f64,
}

#[derive(Resource)]
pub struct Zoom {
    pub current: f64,
    pub target: f64,
    pub top_target: Option<f64>,
    pub top_anchor: Option<[f64; 2]>,
}

impl Default for Zoom {
    fn default() -> Self {
        Zoom { current: 1.0, target: 1.0, top_target: None, top_anchor: None }
    }
}

const THIRD_ZOOM_MIN: f64 = 0.62;
const THIRD_ARM_FLOOR: f64 = 0.60;

pub fn third_range(follow: f64) -> [f64; 2] {
    [THIRD_ZOOM_MIN, (follow / THIRD_ARM_FLOOR).max(1.5)]
}

pub fn after(z: f64, steps: f64, d: &ZoomDef) -> f64 {
    (z * d.step.powf(steps)).clamp(d.range[0], d.range[1])
}

pub fn top_after(span: f64, steps: f64, d: &ZoomDef, range: [f64; 2]) -> f64 {
    (span / d.step.powf(steps)).clamp(range[0], range[1])
}

pub fn top_zoom_at(cam_xy: [f64; 2], cursor_offset_px: [f64; 2], old_span: f64, new_span: f64, win_h: f64, yaw_deg: f64) -> [f64; 2] {
    let dk = (old_span - new_span) / win_h.max(1.0);
    let y = yaw_deg.to_radians();
    let mx = cursor_offset_px[0] * dk;
    let my = -cursor_offset_px[1] * dk;
    [cam_xy[0] + y.cos() * mx + y.sin() * my, cam_xy[1] - y.sin() * mx + y.cos() * my]
}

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
    keys: Res<ButtonInput<KeyCode>>,
    scroll: Res<AccumulatedMouseScroll>,
    buttons: Res<ButtonInput<MouseButton>>,
    time: Res<Time<Real>>,
    defs: Res<Defs>,
    settings: Res<Settings>,
    map: Res<crate::TheMap>,
    walls: Option<Res<super::controls::Walls>>,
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
        || play.as_ref().is_some_and(|p| p.blocking_overlay() || p.party_menu_open || p.focus.active);
    if focused && !modal {
        if keys.just_pressed(KeyCode::Home) || buttons.just_pressed(MouseButton::Middle) {
            if view.cam.top.is_some() {
                let target_xy = play.as_ref().and_then(|p| p.player_at()).unwrap_or([0.0, 0.0]);
                view.cam.x = target_xy[0];
                view.cam.y = target_xy[1];
                view.cam.yaw = 0.0;
                view.cam.ground = map.0.terrain.as_ref().map_or(0.0, |ter| ter.at(target_xy));
                zoom.top_target = Some(defs.camera.top_span);
                zoom.top_anchor = None;
                sound.write(audio::Play::ui("click").with_pitch(1.08));
            } else {
                let target_pitch = if view.mode == super::Mode::Third { -12.0 } else { 0.0 };
                let mut changed = (view.cam.pitch - target_pitch).abs() > 0.5 || (zoom.target - 1.0).abs() > 1e-3;
                let mut target_yaw = None;
                zoom.target = 1.0;
                if let Some(heading_deg) = play.as_ref().and_then(|p| p.focus_yaw_deg()) {
                    if super::views::angle_delta(view.cam.yaw, heading_deg).abs() > 1.0 {
                        target_yaw = Some(heading_deg);
                        changed = true;
                    }
                }
                view.smooth_look = Some((target_pitch, target_yaw));
                if changed {
                    view.kick(0.0, 0.0, 0.0, 1.0, 0.0);
                    sound.write(audio::Play::ui("click").with_pitch(1.04));
                }
            }
        }
        let phys_cursor = win.and_then(|w| w.physical_cursor_position());
        let over_hud = !view.captured && hud_blocks.iter().any(|(cn, at)| cn.size.x > 0.0 && cn.size.y > 0.0 && node_hovered(phys_cursor, cn, at));
        let steps = if over_hud { 0.0 } else { scroll_steps(&scroll) };
        if steps != 0.0 {
            if let Some(span) = view.cam.top {
                let base = zoom.top_target.unwrap_or(span);
                let next = top_after(base, steps, zdef, defs.camera.top_span_range);
                if (next - base).abs() > 1e-2 {
                    let frac = 1.0 - ((next - defs.camera.top_span_range[0]) / (defs.camera.top_span_range[1] - defs.camera.top_span_range[0]).max(1.0)).clamp(0.0, 1.0);
                    sound.write(audio::Play::ui_soft("ui_tick", 0.28).with_pitch((0.85 + frac * 0.35) as f32));
                }
                zoom.top_target = Some(next);
                zoom.top_anchor = win
                    .filter(|_| !view.captured)
                    .and_then(|w| w.cursor_position().map(|c| [c.x as f64 - w.width() as f64 * 0.5, c.y as f64 - w.height() as f64 * 0.5]));
            } else if play.is_some() && view.mode != super::Mode::Fly {
                let terrain = map.0.terrain.as_ref();
                let solid = walls.as_ref().map(|w| &w.0);
                let scale = view.follow_scale.clamp(0.25, 1.25);
                if view.mode == super::Mode::Third {
                    let [min_third_z, max_third_z] = third_range(defs.camera.follow);
                    let next = (zoom.target * zdef.step.powf(steps)).max(min_third_z);
                    if steps > 0.0 && (defs.camera.follow * scale / next) <= 0.55 * scale {
                        super::controls::switch_mode(&mut view, super::Mode::Walk, &defs, terrain, solid, true);
                        zoom.target = 1.0;
                        zoom.current = 1.0;
                        sound.write(audio::Play::ui("click").with_pitch(super::controls::mode_pitch(super::Mode::Walk, false)));
                    } else {
                        let clamped = next.clamp(min_third_z, max_third_z);
                        if (clamped - zoom.target).abs() > 1e-3 {
                            sound.write(audio::Play::ui_soft("ui_tick", 0.26));
                        }
                        zoom.target = clamped;
                    }
                } else if steps < 0.0 && zoom.target <= 1.0 + 1e-3 {
                    super::controls::switch_mode(&mut view, super::Mode::Third, &defs, terrain, solid, true);
                    let enter_z = (defs.camera.follow / 1.15).clamp(1.0, (defs.camera.follow / 0.65).max(1.1));
                    zoom.target = enter_z;
                    zoom.current = enter_z;
                    sound.write(audio::Play::ui("click").with_pitch(super::controls::mode_pitch(super::Mode::Third, false)));
                } else {
                    let prev = zoom.target;
                    let next = after(prev, steps, zdef);
                    if (next - prev).abs() > 1e-3 {
                        let frac = ((next - zdef.range[0]) / (zdef.range[1] - zdef.range[0]).max(1e-3)).clamp(0.0, 1.0);
                        sound.write(audio::Play::ui_soft("ui_tick", 0.26).with_pitch((0.88 + frac * 0.32) as f32));
                    }
                    zoom.target = next;
                }
            } else {
                let prev = zoom.target;
                let next = after(prev, steps, zdef);
                if (next - prev).abs() > 1e-3 {
                    let frac = ((next - zdef.range[0]) / (zdef.range[1] - zdef.range[0]).max(1e-3)).clamp(0.0, 1.0);
                    sound.write(audio::Play::ui_soft("ui_tick", 0.26).with_pitch((0.88 + frac * 0.32) as f32));
                }
                zoom.target = next;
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
