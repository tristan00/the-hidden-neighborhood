//! The minimap: the map's top view, rendered once at start by an orthographic camera into an image
//! (the same pieces, materials and light as the 3D view), shown in a rounded top-right inset
//! holding `minimap_span` m around the camera, north up, with a high-contrast bearing arrow.
//! Pressing the map key (or clicking the inset) expands the whole map over a dark scrim, leaving
//! clean non-overlapping room on the left when the living-kingdoms sidebar is shown.

use super::hud::{compass, Help, HudVisible};
use super::settings::Settings;
use super::{
    card_border, panel_bg, scrim_bg, set_disp, set_text, text_color, UiDef, UiFonts, COL_MUTED,
    RADIUS_CARD, RADIUS_PILL,
};
use crate::audio;
use crate::camera::controls::View;
use crate::camera::{bearing, to_bevy};
use crate::defs::Defs;
use crate::TheMap;
use bevy::asset::RenderAssetUsages;
use bevy::camera::{RenderTarget, ScalingMode};
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat, TextureUsages};
use render_kit::plane::line_near;

#[derive(Resource)]
pub struct Plan {
    /// metres the image covers (square, centred on the map's origin)
    pub span: f64,
    /// frames the plan camera has drawn
    pub frames: u32,
    pub big: bool,
    /// true on the single frame clicking the small minimap opened `big` (prevents same-frame click-to-walk)
    pub opened_frame: bool,
    /// the big map's fit, where a play run has explored some of the map: centre and side (m)
    pub fit: Option<([f64; 2], f64)>,
    /// what the inset shows: the map point at its centre, px per metre and its side (px)
    pub shown: [f64; 4],
}

#[derive(Component)]
pub struct PlanCamera;

#[derive(Component)]
pub struct Inset;

/// clickable top-right `×` close button shown inside the expanded map
#[derive(Component)]
pub struct BigMapClose;

/// direct entity handles for minimap/big-map UI nodes spawned at startup
#[derive(Resource)]
pub struct MinimapHandles {
    scrim: Entity,
    inset: Entity,
    image: Entity,
    arrow: Entity,
    close_btn: Entity,
    scale_pill: Entity,
    scale_bar: Entity,
    scale_text: Entity,
    mini_hint: Entity,
    mini_hint_text: Entity,
    big_hint: Entity,
    big_hint_text: Entity,
    big_legend: Entity,
    goal_legend: Entity,
    follow_legend: Entity,
    home_seat_legend: Entity,
    home_seat_label: Entity,
    rival_seat_legend: Entity,
    kingdom_legends: [Entity; 3],
}

/// picks a clean cartographic scale-bar distance (m) not exceeding `target_m`
pub fn nice_scale_m(target_m: f64) -> f64 {
    const STEPS: [f64; 8] = [10.0, 20.0, 25.0, 50.0, 100.0, 200.0, 250.0, 500.0];
    STEPS.iter().copied().rev().find(|&m| m <= target_m).unwrap_or(STEPS[0])
}

/// cursor position converted into UI-scaled logical pixels (matching `Val::Px` under `UiScale`)
pub fn cursor_in_ui(win: &Window, ui_scale: f64) -> Option<[f64; 2]> {
    let s = ui_scale.max(0.25);
    let c = win.cursor_position()?;
    Some([c.x as f64 / s, c.y as f64 / s])
}

/// width (UI px) reserved for the big-map kingdom sidebar when kingdoms are present
pub fn sidebar_width(win_w: f64, ui_scale: f64) -> f64 {
    let w = win_w / ui_scale.max(0.25);
    (w * 0.27).clamp(260.0, 340.0)
}

/// UI-space rectangle `(left, top, side)` (Val::Px units) of the minimap or big map
pub fn rect(win_w: f64, win_h: f64, ui_scale: f64, big: bool, sidebar: bool, d: &UiDef) -> (f64, f64, f64) {
    let s = ui_scale.max(0.25);
    let (w, h) = (win_w / s, win_h / s);
    if big {
        let x0 = if sidebar { d.margin + sidebar_width(win_w, ui_scale) + d.margin } else { d.margin };
        let avail_w = (w - x0 - d.margin).max(d.minimap_px.min(w));
        let avail_h = (h - 2.0 * d.margin).max(d.minimap_px.min(h));
        let side = avail_w.min(avail_h);
        (x0 + (avail_w - side) * 0.5, (h - side) * 0.5, side)
    } else {
        (w - d.margin - d.minimap_px, d.margin, d.minimap_px)
    }
}

/// whether a UI-space cursor position falls inside `r = (left, top, side)`
pub fn contains(cursor_ui: [f64; 2], r: (f64, f64, f64)) -> bool {
    (r.0..=r.0 + r.2).contains(&cursor_ui[0]) && (r.1..=r.1 + r.2).contains(&cursor_ui[1])
}

/// converts a UI-space cursor position inside `rect` to map coordinates `[x, y]`
pub fn to_map(cursor_ui: [f64; 2], r: (f64, f64, f64), shown: [f64; 4]) -> Option<[f64; 2]> {
    let [cx, cy, k, _] = shown;
    if !contains(cursor_ui, r) || k <= 0.0 {
        return None;
    }
    let (u, v) = (cursor_ui[0] - r.0, cursor_ui[1] - r.1);
    Some([cx + (u - r.2 * 0.5) / k, cy - (v - r.2 * 0.5) / k])
}

/// where a map point falls in the plan image (pixels from its top-left corner)
pub fn to_image(x: f64, y: f64, span: f64, texels: f64) -> [f64; 2] {
    [(x / span + 0.5) * texels, (0.5 - y / span) * texels]
}

/// crisp centred north-pointing chevron with a dark outline for high contrast over any map surface
pub fn arrow_image(px: u32) -> Image {
    let n = px.max(8);
    let nf = n as f32;
    let inside_arrow = |u: f32, v: f32| -> bool {
        if !(-0.78..=0.68).contains(&v) {
            return false;
        }
        let half_w = ((v + 0.78) / 1.46) * 0.62;
        if u.abs() > half_w {
            return false;
        }
        if v > 0.28 {
            let notch_w = ((v - 0.28) / 0.40) * 0.48;
            if u.abs() < notch_w {
                return false;
            }
        }
        true
    };
    let mut mask = vec![false; (n * n) as usize];
    for j in 0..n {
        for i in 0..n {
            let u = ((i as f32 + 0.5) / nf) * 2.0 - 1.0;
            let v = ((j as f32 + 0.5) / nf) * 2.0 - 1.0;
            mask[(j * n + i) as usize] = inside_arrow(u, v);
        }
    }
    let mut data = vec![0u8; (n * n * 4) as usize];
    for j in 0..n {
        for i in 0..n {
            let k = (j * n + i) as usize;
            let px_off = k * 4;
            if mask[k] {
                data[px_off..px_off + 4].copy_from_slice(&[250, 250, 245, 255]);
            } else {
                let mut border = false;
                for dj in -1i32..=1 {
                    for di in -1i32..=1 {
                        let (ni, nj) = (i as i32 + di, j as i32 + dj);
                        if ni >= 0 && nj >= 0 && (ni as u32) < n && (nj as u32) < n && mask[(nj as u32 * n + ni as u32) as usize] {
                            border = true;
                        }
                    }
                }
                if border {
                    data[px_off..px_off + 4].copy_from_slice(&[10, 12, 16, 235]);
                }
            }
        }
    }
    Image::new(
        Extent3d { width: n, height: n, depth_or_array_layers: 1 },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    )
}

pub fn spawn(mut commands: Commands, defs: Res<Defs>, fonts: Res<UiFonts>, map: Res<TheMap>, mut images: ResMut<Assets<Image>>) {
    let d = &defs.ui;
    let n = d.minimap_texels;
    let mut img = Image::new_target_texture(n, n, TextureFormat::Rgba8UnormSrgb, None);
    img.texture_descriptor.usage |= TextureUsages::TEXTURE_BINDING;
    let image = images.add(img);
    let arrow_tex = images.add(arrow_image((d.arrow_px.round() as u32 * 2).max(24)));
    let span = map.0.meta.half_size * 2.0;
    let cam = &defs.camera;
    commands.spawn((
        Camera { order: -1, ..default() },
        Camera3d::default(),
        RenderTarget::Image(image.clone().into()),
        Projection::Orthographic(OrthographicProjection {
            scaling_mode: ScalingMode::FixedVertical { viewport_height: span as f32 },
            near: cam.near as f32,
            far: (cam.top_height * 2.0) as f32,
            ..OrthographicProjection::default_3d()
        }),
        Transform::from_translation(to_bevy([0.0, 0.0, cam.top_height])).looking_to(Vec3::NEG_Y, Vec3::NEG_Z),
        crate::light::plan_camera(&defs.light),
        PlanCamera,
    ));
    commands.insert_resource(Plan { span, frames: 0, big: false, opened_frame: false, fit: None, shown: [0.0; 4] });
    // dark backdrop scrim shown behind the expanded map and kingdom sidebar
    let scrim = commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                right: Val::Px(0.0),
                top: Val::Px(0.0),
                bottom: Val::Px(0.0),
                display: Display::None,
                ..default()
            },
            scrim_bg(),
            GlobalZIndex(super::Z_BIG_MAP_SCRIM),
            Pickable::IGNORE,
        ))
        .id();
    let px = d.minimap_px as f32;
    let m = Val::Px(d.margin as f32);
    let b = UiRect::all(Val::Px(d.border_px as f32));
    let apx = Val::Px(d.arrow_px as f32);
    let badge_fs = (d.font_size * 0.78).max(11.0) as f32;
    let mut image_e = Entity::PLACEHOLDER;
    let mut arrow_e = Entity::PLACEHOLDER;
    let mut close_btn = Entity::PLACEHOLDER;
    let mut scale_pill = Entity::PLACEHOLDER;
    let mut scale_bar = Entity::PLACEHOLDER;
    let mut scale_text = Entity::PLACEHOLDER;
    let mut mini_hint = Entity::PLACEHOLDER;
    let mut mini_hint_text = Entity::PLACEHOLDER;
    let mut big_hint = Entity::PLACEHOLDER;
    let mut big_hint_text = Entity::PLACEHOLDER;
    let mut big_legend = Entity::PLACEHOLDER;
    let mut goal_legend = Entity::PLACEHOLDER;
    let mut follow_legend = Entity::PLACEHOLDER;
    let mut home_seat_legend = Entity::PLACEHOLDER;
    let mut home_seat_label = Entity::PLACEHOLDER;
    let mut rival_seat_legend = Entity::PLACEHOLDER;
    let mut kingdom_legends = [Entity::PLACEHOLDER; 3];
    let pdef = &defs.play;
    let inset = commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: m,
                top: m,
                width: Val::Px(px),
                height: Val::Px(px),
                overflow: Overflow::clip(),
                border: b,
                border_radius: BorderRadius::all(Val::Px(RADIUS_CARD)),
                ..default()
            },
            card_border(d),
            panel_bg(d),
            GlobalZIndex(super::Z_HUD),
            super::HudBlock,
            Inset,
        ))
        .with_children(|c| {
            image_e = c.spawn((ImageNode::new(image), Node { position_type: PositionType::Absolute, ..default() })).id();
            arrow_e = c.spawn((ImageNode::new(arrow_tex), Node { position_type: PositionType::Absolute, width: apx, height: apx, ..default() }, UiTransform::IDENTITY, ZIndex(2))).id();
            c.spawn((Node { position_type: PositionType::Absolute, left: Val::Px(0.0), right: Val::Px(0.0), top: Val::Px(5.0), justify_content: JustifyContent::Center, ..default() }, ZIndex(3)))
                .with_children(|n| {
                    n.spawn((
                        Node { padding: UiRect::axes(Val::Px(6.0), Val::Px(1.0)), border_radius: BorderRadius::all(Val::Px(RADIUS_PILL)), ..default() },
                        BackgroundColor(Color::srgba_u8(10, 14, 20, 210)),
                    ))
                    .with_children(|pill| {
                        pill.spawn((Text::new("N"), fonts.font_bold(badge_fs), TextColor(text_color(d))));
                    });
                });
            // top-right × close button shown when the map is expanded (matches Settings/Controls/Reachability)
            close_btn = c
                .spawn((
                    Node {
                        position_type: PositionType::Absolute,
                        right: Val::Px(8.0),
                        top: Val::Px(8.0),
                        display: Display::None,
                        ..default()
                    },
                    ZIndex(4),
                ))
                .with_children(|wrap| {
                    super::spawn_close_btn(wrap, &fonts, d.font_size as f32, BigMapClose);
                })
                .id();
            // dynamic distance scale bar
            scale_pill = c
                .spawn((
                    Node {
                        position_type: PositionType::Absolute,
                        left: Val::Px(6.0),
                        bottom: Val::Px(6.0),
                        flex_direction: FlexDirection::Column,
                        align_items: AlignItems::FlexStart,
                        row_gap: Val::Px(2.0),
                        padding: UiRect::axes(Val::Px(6.0), Val::Px(3.0)),
                        border_radius: BorderRadius::all(Val::Px(RADIUS_PILL)),
                        ..default()
                    },
                    BackgroundColor(Color::srgba_u8(10, 14, 20, 205)),
                    ZIndex(3),
                ))
                .with_children(|sc| {
                    scale_text = sc.spawn((Text::new("50 m"), fonts.font_bold((badge_fs - 1.0).max(10.0)), TextColor(text_color(d)))).id();
                    scale_bar = sc
                        .spawn((
                            Node {
                                width: Val::Px(48.0),
                                height: Val::Px(3.0),
                                border: UiRect::horizontal(Val::Px(1.5)),
                                ..default()
                            },
                            BackgroundColor(text_color(d)),
                            BorderColor::all(text_color(d)),
                        ))
                        .id();
                })
                .id();
            mini_hint = c
                .spawn((
                    Node {
                        position_type: PositionType::Absolute,
                        right: Val::Px(6.0),
                        bottom: Val::Px(6.0),
                        padding: UiRect::axes(Val::Px(6.0), Val::Px(2.0)),
                        border_radius: BorderRadius::all(Val::Px(RADIUS_PILL)),
                        ..default()
                    },
                    BackgroundColor(Color::srgba_u8(10, 14, 20, 200)),
                    ZIndex(3),
                ))
                .with_children(|h| {
                    mini_hint_text = h.spawn((Text::new("M"), fonts.font_bold(badge_fs), TextColor(COL_MUTED))).id();
                })
                .id();
            big_hint = c
                .spawn((
                    Node {
                        position_type: PositionType::Absolute,
                        left: Val::Px(8.0),
                        right: Val::Px(8.0),
                        bottom: Val::Px(8.0),
                        justify_content: JustifyContent::Center,
                        display: Display::None,
                        ..default()
                    },
                    ZIndex(3),
                ))
                .with_children(|h| {
                    h.spawn((
                        Node {
                            flex_direction: FlexDirection::Column,
                            align_items: AlignItems::Center,
                            row_gap: Val::Px(5.0),
                            padding: UiRect::axes(Val::Px(14.0), Val::Px(7.0)),
                            border: b,
                            border_radius: BorderRadius::all(Val::Px(6.0)),
                            ..default()
                        },
                        card_border(d),
                        BackgroundColor(Color::srgba_u8(10, 14, 22, 236)),
                    ))
                    .with_children(|pill| {
                        big_hint_text = pill.spawn((Text::new(""), fonts.font_regular((d.font_size * 0.88) as f32), TextColor(text_color(d)))).id();
                        let rgb = |c: [u8; 3]| Color::srgb_u8(c[0], c[1], c[2]);
                        let legend_items = [
                            (pdef.icon_goal.as_str(), rgb(pdef.cue_dropped), "Goal"),
                            (pdef.icon_follow.as_str(), Color::srgb_u8(110, 210, 255), "Followed"),
                            (pdef.icon_seat.as_str(), rgb(pdef.cue_seat_ally), "Home seat"),
                            (pdef.icon_rival_seat.as_str(), rgb(pdef.cue_seat_rival), "Rival seat"),
                            (pdef.icon_contested.as_str(), rgb(pdef.cue_seat_contested), "Contested"),
                            ("^", Color::srgb_u8(240, 216, 128), "Ruler"),
                            ("●", Color::srgb_u8(110, 214, 134), "Wildlife"),
                        ];
                        big_legend = pill
                            .spawn(Node {
                                flex_direction: FlexDirection::Row,
                                flex_wrap: FlexWrap::Wrap,
                                justify_content: JustifyContent::Center,
                                column_gap: Val::Px(12.0),
                                row_gap: Val::Px(3.0),
                                ..default()
                            })
                            .with_children(|leg| {
                                for (sym, col, lbl) in legend_items {
                                    let mut lbl_e = Entity::PLACEHOLDER;
                                    let row_e = leg
                                        .spawn(Node { flex_direction: FlexDirection::Row, align_items: AlignItems::Center, column_gap: Val::Px(4.0), ..default() })
                                        .with_children(|it| {
                                            it.spawn((Text::new(sym), fonts.font_bold(badge_fs), TextColor(col)));
                                            lbl_e = it.spawn((Text::new(lbl), fonts.font_regular(badge_fs), TextColor(COL_MUTED))).id();
                                        })
                                        .id();
                                    match lbl {
                                        "Goal" => goal_legend = row_e,
                                        "Followed" => follow_legend = row_e,
                                        "Home seat" => {
                                            home_seat_legend = row_e;
                                            home_seat_label = lbl_e;
                                        }
                                        "Rival seat" => rival_seat_legend = row_e,
                                        "Contested" => kingdom_legends[0] = row_e,
                                        "Ruler" => kingdom_legends[1] = row_e,
                                        "Wildlife" => kingdom_legends[2] = row_e,
                                        _ => {}
                                    }
                                }
                            })
                            .id();
                    });
                })
                .id();
        })
        .id();
    commands.insert_resource(MinimapHandles {
        scrim,
        inset,
        image: image_e,
        arrow: arrow_e,
        close_btn,
        scale_pill,
        scale_bar,
        scale_text,
        mini_hint,
        mini_hint_text,
        big_hint,
        big_hint_text,
        big_legend,
        goal_legend,
        follow_legend,
        home_seat_legend,
        home_seat_label,
        rival_seat_legend,
        kingdom_legends,
    });
}

/// the plan camera is despawned once the minimap image has settled, freeing its GPU targets
pub fn settle(
    mut commands: Commands,
    mut plan: ResMut<Plan>,
    defs: Res<Defs>,
    ready: Option<Res<crate::shots::PipelinesReady>>,
    cams: Query<Entity, With<PlanCamera>>,
) {
    if cams.is_empty() {
        return;
    }
    if ready.is_some_and(|r| !r.0.load(std::sync::atomic::Ordering::Relaxed)) {
        return;
    }
    plan.frames += 1;
    if plan.frames > defs.window.settle_frames {
        for e in &cams {
            commands.entity(e).despawn();
        }
    }
}

#[derive(SystemParam)]
pub struct FollowCtx<'w, 's> {
    keys: Res<'w, ButtonInput<KeyCode>>,
    settings: Res<'w, Settings>,
    help: Option<Res<'w, Help>>,
    hud_visible: Option<Res<'w, HudVisible>>,
    play: Option<Res<'w, crate::play::Play>>,
    map: Res<'w, TheMap>,
    defs: Res<'w, Defs>,
    view: Res<'w, View>,
    windows: Query<'w, 's, &'static Window>,
    viewport: Option<Res<'w, super::ViewportSize>>,
    handles: Res<'w, MinimapHandles>,
}

#[allow(clippy::too_many_arguments)]
pub fn follow(
    ctx: FollowCtx,
    mut plan: ResMut<Plan>,
    mut nodes: Query<&mut Node>,
    mut z_indices: Query<&mut GlobalZIndex>,
    mut transforms: Query<&mut UiTransform>,
    mut texts: Query<&mut Text>,
    mut sound: MessageWriter<audio::Play>,
) {
    let keys = &ctx.keys;
    let settings = &ctx.settings;
    let help = ctx.help.as_deref();
    let hud_visible = ctx.hud_visible.as_deref();
    let play = ctx.play.as_deref();
    let map = &ctx.map;
    let defs = &ctx.defs;
    let view = &ctx.view;
    let handles = &ctx.handles;
    let modal = super::modal_open(settings, help) || play.is_some_and(|p| p.blocking_overlay());
    if !modal && settings.keys.get("map").is_some_and(|k| keys.just_pressed(*k)) {
        plan.big = !plan.big;
        sound.write(audio::Play::ui(if plan.big { "ui_open" } else { "ui_close" }));
    }
    let d: &UiDef = &defs.ui;
    let win = ctx.windows.iter().next();
    let (win_w, win_h) = win
        .map(|w| (w.width() as f64, w.height() as f64))
        .or_else(|| ctx.viewport.as_deref().map(|v| (v.0.x as f64, v.0.y as f64)))
        .unwrap_or((d.minimap_px + 2.0 * d.margin, d.minimap_px + 2.0 * d.margin));
    let has_sidebar = play.is_some_and(|p| p.has_kingdoms());
    let r = rect(win_w, win_h, settings.ui_scale, plan.big, has_sidebar, d);
    let (box_left, box_top, side) = r;
    let (shown, centre) = match (plan.big, plan.fit) {
        (true, Some((c, m))) => (m, c),
        (true, None) => (plan.span, [0.0, 0.0]),
        _ => (d.minimap_span, [view.cam.x, view.cam.y]),
    };
    let k = side / shown;
    plan.shown = [centre[0], centre[1], k, side];
    let full = plan.span * k;
    let at = to_image(view.cam.x, view.cam.y, plan.span, full);
    let mid = to_image(centre[0], centre[1], plan.span, full);
    let (left, top) = (side * 0.5 - mid[0], side * 0.5 - mid[1]);
    let hud_on = hud_visible.is_none_or(|h| h.0);
    let hide = modal || (!plan.big && !hud_on);
    let want_disp = if hide { Display::None } else { Display::Flex };
    let want_z = GlobalZIndex(if plan.big { super::Z_BIG_MAP } else { super::Z_HUD });
    let scrim_disp = if plan.big && !modal { Display::Flex } else { Display::None };
    if let Ok(mut n) = nodes.get_mut(handles.scrim) {
        if n.display != scrim_disp {
            n.display = scrim_disp;
        }
    }
    let (bl, bt, bs) = (Val::Px(box_left as f32), Val::Px(box_top as f32), Val::Px(side as f32));
    if let Ok(mut n) = nodes.get_mut(handles.inset) {
        if n.display != want_disp || n.left != bl || n.top != bt || n.width != bs || n.height != bs {
            (n.display, n.left, n.top, n.width, n.height) = (want_disp, bl, bt, bs, bs);
        }
    }
    if let Ok(mut gz) = z_indices.get_mut(handles.inset) {
        if *gz != want_z {
            *gz = want_z;
        }
    }
    let (il, it, iw) = (Val::Px(left as f32), Val::Px(top as f32), Val::Px(full as f32));
    if let Ok(mut n) = nodes.get_mut(handles.image) {
        if n.left != il || n.top != it || n.width != iw || n.height != iw {
            (n.left, n.top, n.width, n.height) = (il, it, iw, iw);
        }
    }
    let arrow_px = d.arrow_px * if plan.big { 1.4 } else { 1.0 };
    let half = arrow_px * 0.5;
    let (al, at_top, aw) = (Val::Px((left + at[0] - half) as f32), Val::Px((top + at[1] - half) as f32), Val::Px(arrow_px as f32));
    if let Ok(mut n) = nodes.get_mut(handles.arrow) {
        if n.left != al || n.top != at_top || n.width != aw || n.height != aw {
            (n.left, n.top, n.width, n.height) = (al, at_top, aw, aw);
        }
    }
    let rot = Rot2::degrees(view.cam.yaw as f32);
    if let Ok(mut t) = transforms.get_mut(handles.arrow) {
        if t.rotation != rot {
            t.rotation = rot;
        }
    }
    // update dynamic cartographic scale bar (bottom-left on small minimap, top-left on expanded map)
    let scale_m = nice_scale_m(shown * if plan.big { 0.22 } else { 0.34 });
    let bar_w = Val::Px((scale_m * k).clamp(18.0, side * 0.45).round() as f32);
    if let Ok(mut sp) = nodes.get_mut(handles.scale_pill) {
        let (want_top, want_bot) = if plan.big { (Val::Px(8.0), Val::Auto) } else { (Val::Auto, Val::Px(6.0)) };
        let want_left = Val::Px(if plan.big { 8.0 } else { 6.0 });
        if sp.top != want_top || sp.bottom != want_bot || sp.left != want_left {
            (sp.top, sp.bottom, sp.left) = (want_top, want_bot, want_left);
        }
    }
    if let Ok(mut sb) = nodes.get_mut(handles.scale_bar) {
        if sb.width != bar_w {
            sb.width = bar_w;
        }
    }
    set_text(&mut texts, handles.scale_text, &format!("{scale_m:.0} m"));

    let mini_disp = if !plan.big && !hide { Display::Flex } else { Display::None };
    let map_key = settings.label("map");
    set_disp(&mut nodes, handles.mini_hint, mini_disp);
    set_text(&mut texts, handles.mini_hint_text, &map_key);
    let show_hint = plan.big && !hide;
    let has_kingdoms = play.is_some_and(|p| p.has_kingdoms());
    let has_goal = play.is_some_and(|p| p.has_goal());
    let is_following = play.is_some_and(|p| p.is_following());
    let observer = play.is_some_and(|p| p.is_observer());
    let show_legend = show_hint && play.is_some() && (has_kingdoms || has_goal || is_following);
    set_disp(&mut nodes, handles.close_btn, if show_hint { Display::Flex } else { Display::None });
    set_disp(&mut nodes, handles.big_hint, if show_hint { Display::Flex } else { Display::None });
    set_disp(&mut nodes, handles.big_legend, if show_legend { Display::Flex } else { Display::None });
    set_disp(&mut nodes, handles.goal_legend, if show_legend && (has_kingdoms || has_goal) { Display::Flex } else { Display::None });
    set_disp(&mut nodes, handles.follow_legend, if show_legend && (has_kingdoms || is_following) { Display::Flex } else { Display::None });
    let kingdom_disp = if show_legend && has_kingdoms { Display::Flex } else { Display::None };
    set_disp(&mut nodes, handles.home_seat_legend, kingdom_disp);
    set_disp(&mut nodes, handles.rival_seat_legend, if show_legend && has_kingdoms && !observer { Display::Flex } else { Display::None });
    for e in handles.kingdom_legends {
        set_disp(&mut nodes, e, kingdom_disp);
    }
    if show_legend && has_kingdoms {
        set_text(&mut texts, handles.home_seat_label, if observer { "Seat" } else { "Home seat" });
    }
    if show_hint {
        let hover_prefix = win
            .and_then(|w| cursor_in_ui(w, settings.ui_scale))
            .and_then(|c| to_map(c, r, plan.shown))
            .map(|p| {
                let (dx, dy) = (p[0] - view.cam.x, p[1] - view.cam.y);
                let dist = dx.hypot(dy);
                let dir = compass(bearing(dx.atan2(dy).to_degrees()));
                let street = map
                    .0
                    .streets
                    .iter()
                    .filter(|s| !s.name.is_empty())
                    .filter_map(|s| line_near(&s.line, p).map(|(d, _, _)| (d, s.name.as_str())))
                    .min_by(|a, b| a.0.total_cmp(&b.0))
                    .filter(|(d, _)| *d <= 45.0)
                    .map(|(_, n)| format!("{n}  ·  "))
                    .unwrap_or_default();
                format!("{street}{dist:.0} m {dir}  ·  ")
            })
            .unwrap_or_default();
        let hint_text = if play.is_some() {
            let verb = if view.mode == crate::camera::Mode::Fly { "Click map to fly there" } else { "Click map to walk" };
            format!("{hover_prefix}{verb}  ·  {map_key} / Esc / click outside closes")
        } else {
            format!("{hover_prefix}Click map to glide there  ·  {map_key} / Esc / click outside closes")
        };
        set_text(&mut texts, handles.big_hint_text, &hint_text);
    }
}
