use super::hud::{compass, Help, HudVisible};
use super::settings::Settings;
use super::{
    card_border, scrim_bg, set_disp, set_text, spawn_icon, text_color, UiDef, UiFonts, COL_MUTED,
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
    pub span: f64,
    pub frames: u32,
    pub big: bool,
    pub opened_frame: bool,
    pub fit: Option<([f64; 2], f64)>,
    pub shown: [f64; 4],
}

#[derive(Component)]
pub struct PlanCamera;

#[derive(Component)]
pub struct Inset;

#[derive(Component)]
pub struct BigMapClose;

#[derive(Resource)]
pub struct MinimapHandles {
    scrim: Entity,
    inset: Entity,
    image: Entity,
    arrow: Entity,
    compass_wrap: Entity,
    close_btn: Entity,
    scale_pill: Entity,
    scale_bar: Entity,
    scale_text: Entity,
    big_hint: Entity,
    big_hint_text: Entity,
    big_legend: Entity,
    home_den_legend: Entity,
    home_den_label: Entity,
    rival_den_legend: Entity,
    vacant_den_legend: Entity,
    quest_legend: Entity,
    kingdom_legends: [Entity; 3],
}

fn radar_view(cam: [f64; 2], span: f64, minimap_span: f64) -> (f64, [f64; 2]) {
    let shown = minimap_span.min(span);
    let lim = ((span - shown) * 0.5).max(0.0);
    (shown, [cam[0].clamp(-lim, lim), cam[1].clamp(-lim, lim)])
}

pub fn nice_scale_m(target_m: f64) -> f64 {
    const STEPS: [f64; 8] = [10.0, 20.0, 25.0, 50.0, 100.0, 200.0, 250.0, 500.0];
    STEPS.iter().copied().rev().find(|&m| m <= target_m).unwrap_or(STEPS[0])
}

pub fn cursor_in_ui(win: &Window, ui_scale: f64) -> Option<[f64; 2]> {
    let s = ui_scale.max(0.25);
    let c = win.cursor_position()?;
    Some([c.x as f64 / s, c.y as f64 / s])
}

pub fn sidebar_width(win_w: f64, ui_scale: f64) -> f64 {
    let w = win_w / ui_scale.max(0.25);
    (w * 0.27).clamp(260.0, 340.0)
}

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

pub fn contains(cursor_ui: [f64; 2], r: (f64, f64, f64)) -> bool {
    (r.0..=r.0 + r.2).contains(&cursor_ui[0]) && (r.1..=r.1 + r.2).contains(&cursor_ui[1])
}

pub fn to_map(cursor_ui: [f64; 2], r: (f64, f64, f64), shown: [f64; 4]) -> Option<[f64; 2]> {
    let [cx, cy, k, _] = shown;
    if !contains(cursor_ui, r) || k <= 0.0 {
        return None;
    }
    let (u, v) = (cursor_ui[0] - r.0, cursor_ui[1] - r.1);
    Some([cx + (u - r.2 * 0.5) / k, cy - (v - r.2 * 0.5) / k])
}

pub fn to_image(x: f64, y: f64, span: f64, texels: f64) -> [f64; 2] {
    [(x / span + 0.5) * texels, (0.5 - y / span) * texels]
}

pub fn arrow_image(px: u32) -> Image {
    let n = px.max(8);
    let nf = n as f32;
    let inside_arrow = |u: f32, v: f32| -> bool {
        if !(-0.42..=0.38).contains(&v) {
            return false;
        }
        let half_w = ((v + 0.42) / 0.80) * 0.34;
        if u.abs() > half_w {
            return false;
        }
        if v > 0.16 {
            let notch_w = ((v - 0.16) / 0.22) * 0.26;
            if u.abs() < notch_w {
                return false;
            }
        }
        true
    };
    let mut data = vec![0u8; (n * n * 4) as usize];
    const SUB: u32 = 4;
    let inv_sub = 1.0 / SUB as f32;
    let inv_samples = 1.0 / (SUB * SUB) as f32;
    let mut cov = vec![0.0f32; (n * n) as usize];
    for j in 0..n {
        for i in 0..n {
            let mut hits = 0u32;
            for sj in 0..SUB {
                let v = ((j as f32 + (sj as f32 + 0.5) * inv_sub) / nf) * 2.0 - 1.0;
                for si in 0..SUB {
                    let u = ((i as f32 + (si as f32 + 0.5) * inv_sub) / nf) * 2.0 - 1.0;
                    if inside_arrow(u, v) {
                        hits += 1;
                    }
                }
            }
            cov[(j * n + i) as usize] = hits as f32 * inv_samples;
        }
    }
    for j in 0..n {
        let v = ((j as f32 + 0.5) / nf) * 2.0 - 1.0;
        for i in 0..n {
            let u = ((i as f32 + 0.5) / nf) * 2.0 - 1.0;
            let k = (j * n + i) as usize;
            let px_off = k * 4;
            let c = cov[k];
            let mut max_nb = c;
            for dj in -1i32..=1 {
                for di in -1i32..=1 {
                    let (ni, nj) = (i as i32 + di, j as i32 + dj);
                    if ni >= 0 && nj >= 0 && (ni as u32) < n && (nj as u32) < n {
                        max_nb = max_nb.max(cov[(nj as u32 * n + ni as u32) as usize]);
                    }
                }
            }
            let cone_a = if v < -0.04 {
                let r = u.hypot(v);
                let cone_w = (-v) * 0.68;
                if u.abs() < cone_w && r < 0.96 {
                    let radial = (1.0 - (r / 0.96)).clamp(0.0, 1.0).powf(1.35);
                    let ang = (1.0 - (u.abs() / cone_w.max(1e-4))).clamp(0.0, 1.0).powf(0.65);
                    (radial * ang * 0.44).clamp(0.0, 0.44)
                } else {
                    0.0
                }
            } else {
                0.0
            };
            if c >= 0.99 {
                data[px_off..px_off + 4].copy_from_slice(&[250, 250, 245, 255]);
            } else if max_nb > 0.05 {
                let border_a = (max_nb * 235.0).round().clamp(0.0, 235.0) / 255.0;
                let out_a = (c + border_a * (1.0 - c) + cone_a * (1.0 - c) * (1.0 - border_a)).clamp(0.0, 1.0);
                let mix_w = if out_a > 1e-4 { c / out_a } else { 0.0 };
                let r_c = (10.0 * (1.0 - mix_w) + 250.0 * mix_w) as u8;
                let g_c = (14.0 * (1.0 - mix_w) + 250.0 * mix_w) as u8;
                let b_c = (20.0 * (1.0 - mix_w) + 245.0 * mix_w) as u8;
                data[px_off..px_off + 4].copy_from_slice(&[r_c, g_c, b_c, (out_a * 255.0).round() as u8]);
            } else if cone_a > 0.005 {
                data[px_off..px_off + 4].copy_from_slice(&[146, 206, 255, (cone_a * 255.0).round() as u8]);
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
    let arrow_tex = images.add(arrow_image((d.arrow_px.round() as u32 * 4).max(48)));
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
        DespawnOnExit(crate::AppState::Playing),
    ));
    commands.insert_resource(Plan { span, frames: 0, big: false, opened_frame: false, fit: None, shown: [0.0; 4] });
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
            DespawnOnExit(crate::AppState::Playing),
        ))
        .id();
    let px = d.minimap_px as f32;
    let m = Val::Px(d.margin as f32);
    let b = UiRect::all(Val::Px(d.border_px as f32));
    let apx = Val::Px(d.arrow_px as f32);
    let badge_fs = (d.font_size * 0.78).max(11.0) as f32;
    let mut image_e = Entity::PLACEHOLDER;
    let mut arrow_e = Entity::PLACEHOLDER;
    let mut compass_wrap = Entity::PLACEHOLDER;
    let mut close_btn = Entity::PLACEHOLDER;
    let mut scale_pill = Entity::PLACEHOLDER;
    let mut scale_bar = Entity::PLACEHOLDER;
    let mut scale_text = Entity::PLACEHOLDER;
    let mut big_hint = Entity::PLACEHOLDER;
    let mut big_hint_text = Entity::PLACEHOLDER;
    let mut big_legend = Entity::PLACEHOLDER;
    let mut home_den_legend = Entity::PLACEHOLDER;
    let mut home_den_label = Entity::PLACEHOLDER;
    let mut rival_den_legend = Entity::PLACEHOLDER;
    let mut vacant_den_legend = Entity::PLACEHOLDER;
    let mut quest_legend = Entity::PLACEHOLDER;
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
                border: UiRect::ZERO,
                border_radius: BorderRadius::MAX,
                ..default()
            },
            BorderColor::all(Color::NONE),
            BackgroundColor(Color::srgba_u8(d.panel[0], d.panel[1], d.panel[2], 145)),
            GlobalZIndex(super::Z_HUD),
            super::HudBlock,
            Inset,
            DespawnOnExit(crate::AppState::Playing),
        ))
        .with_children(|c| {
            image_e = c
                .spawn((
                    ImageNode::new(image).with_color(Color::srgba_u8(232, 238, 246, 224)),
                    Node {
                        position_type: PositionType::Absolute,
                        left: Val::Px(0.0),
                        top: Val::Px(0.0),
                        width: Val::Px(px),
                        height: Val::Px(px),
                        border_radius: BorderRadius::MAX,
                        ..default()
                    },
                ))
                .id();
            arrow_e = c.spawn((ImageNode::new(arrow_tex), Node { position_type: PositionType::Absolute, width: apx, height: apx, ..default() }, UiTransform::IDENTITY, ZIndex(2))).id();
            compass_wrap = c
                .spawn((Node { position_type: PositionType::Absolute, left: Val::Px(0.0), right: Val::Px(0.0), top: Val::Px(5.0), justify_content: JustifyContent::Center, display: Display::None, ..default() }, ZIndex(3)))
                .with_children(|n| {
                    n.spawn((
                        Node {
                            flex_direction: FlexDirection::Row,
                            align_items: AlignItems::Center,
                            column_gap: Val::Px(3.0),
                            padding: UiRect::axes(Val::Px(6.0), Val::Px(1.5)),
                            border_radius: BorderRadius::all(Val::Px(RADIUS_PILL)),
                            ..default()
                        },
                        BackgroundColor(Color::srgba_u8(10, 14, 20, 210)),
                    ))
                    .with_children(|pill| {
                        spawn_icon(pill, &fonts, "compass", 11.0, text_color(d));
                        pill.spawn((Text::new("N"), fonts.font_bold(badge_fs), TextColor(text_color(d))));
                    });
                })
                .id();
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
            scale_pill = c
                .spawn((
                    Node {
                        position_type: PositionType::Absolute,
                        left: Val::Px(8.0),
                        top: Val::Px(8.0),
                        flex_direction: FlexDirection::Column,
                        align_items: AlignItems::FlexStart,
                        row_gap: Val::Px(2.0),
                        padding: UiRect::axes(Val::Px(6.0), Val::Px(3.0)),
                        border_radius: BorderRadius::all(Val::Px(RADIUS_PILL)),
                        display: Display::None,
                        ..default()
                    },
                    BackgroundColor(Color::srgba_u8(10, 14, 20, 205)),
                    ZIndex(3),
                ))
                .with_children(|sc| {
                    scale_text = sc.spawn((Text::new("50 m"), fonts.font_mono((badge_fs - 1.0).max(10.0)), TextColor(text_color(d)))).id();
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
                            ("den", rgb(pdef.cue_den_ally), "Kingdom den"),
                            ("shield", rgb(pdef.cue_den_rival), "Rival den"),
                            ("sword", rgb(pdef.cue_campaign_skirmish), "Party"),
                            ("crown", Color::srgb_u8(240, 216, 128), "Ruler"),
                            ("quest", Color::srgb_u8(255, 214, 72), "Quest"),
                            ("den", Color::srgb_u8(228, 174, 102), "Den"),
                            ("paw", Color::srgb_u8(230, 234, 240), "In sight"),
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
                                for (icon_name, col, lbl) in legend_items {
                                    let mut lbl_e = Entity::PLACEHOLDER;
                                    let row_e = leg
                                        .spawn(Node { flex_direction: FlexDirection::Row, align_items: AlignItems::Center, column_gap: Val::Px(5.0), ..default() })
                                        .with_children(|it| {
                                            it.spawn((
                                                Node {
                                                    width: Val::Px(18.0),
                                                    height: Val::Px(18.0),
                                                    justify_content: JustifyContent::Center,
                                                    align_items: AlignItems::Center,
                                                    border: UiRect::all(Val::Px(1.2)),
                                                    border_radius: BorderRadius::MAX,
                                                    ..default()
                                                },
                                                BackgroundColor(Color::srgba_u8(10, 14, 22, 232)),
                                                BorderColor::all(col),
                                            ))
                                            .with_children(|chip| {
                                                spawn_icon(chip, &fonts, icon_name, 11.0, col);
                                            });
                                            lbl_e = it.spawn((Text::new(lbl), fonts.font_regular(badge_fs), TextColor(COL_MUTED))).id();
                                        })
                                        .id();
                                    match lbl {
                                        "Kingdom den" => {
                                            home_den_legend = row_e;
                                            home_den_label = lbl_e;
                                        }
                                        "Rival den" => rival_den_legend = row_e,
                                        "Den" => vacant_den_legend = row_e,
                                        "Quest" => quest_legend = row_e,
                                        "Party" => kingdom_legends[0] = row_e,
                                        "Ruler" => kingdom_legends[1] = row_e,
                                        "In sight" => kingdom_legends[2] = row_e,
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
        compass_wrap,
        close_btn,
        scale_pill,
        scale_bar,
        scale_text,
        big_hint,
        big_hint_text,
        big_legend,
        home_den_legend,
        home_den_label,
        rival_den_legend,
        vacant_den_legend,
        quest_legend,
        kingdom_legends,
    });
}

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
    view: ResMut<'w, View>,
    windows: Query<'w, 's, &'static Window>,
    viewport: Option<Res<'w, super::ViewportSize>>,
    handles: Res<'w, MinimapHandles>,
}

#[allow(clippy::too_many_arguments)]
pub fn follow(
    mut ctx: FollowCtx,
    mut plan: ResMut<Plan>,
    mut nodes: Query<&mut Node>,
    mut z_indices: Query<&mut GlobalZIndex>,
    mut transforms: Query<&mut UiTransform>,
    mut texts: Query<&mut Text>,
    mut imgs: Query<&mut ImageNode>,
    mut borders: Query<&mut BorderColor>,
    mut bgs: Query<&mut BackgroundColor>,
    mut sound: MessageWriter<audio::Play>,
) {
    let keys = &ctx.keys;
    let settings = &ctx.settings;
    let help = ctx.help.as_deref();
    let hud_visible = ctx.hud_visible.as_deref();
    let play = ctx.play.as_deref();
    let map = &ctx.map;
    let defs = &ctx.defs;
    let handles = &ctx.handles;
    let modal = super::modal_open(settings, help) || play.is_some_and(|p| p.blocking_overlay());
    if !modal && settings.keys.get("map").is_some_and(|k| keys.just_pressed(*k)) {
        plan.big = !plan.big;
        if plan.big {
            ctx.view.captured = false;
            ctx.view.ignore_motion = true;
            ctx.view.modal_was_open = true;
        } else if play.is_some() && ctx.view.cam.top.is_none() && !play.is_some_and(|p| p.party_menu_open) && !ctx.view.alt_unlocked {
            ctx.view.captured = true;
            ctx.view.ignore_motion = true;
            ctx.view.modal_was_open = false;
        }
        sound.write(audio::Play::ui(if plan.big { "ui_open" } else { "ui_close" }));
    }
    let view = &ctx.view;
    let d: &UiDef = &defs.ui;
    let win = ctx.windows.iter().next();
    let (win_w, win_h) = win
        .map(|w| (w.width() as f64, w.height() as f64))
        .or_else(|| ctx.viewport.as_deref().map(|v| (v.0.x as f64, v.0.y as f64)))
        .unwrap_or((d.minimap_px + 2.0 * d.margin, d.minimap_px + 2.0 * d.margin));
    let has_sidebar = play.is_some_and(|p| p.has_sidebar());
    let r = rect(win_w, win_h, settings.ui_scale, plan.big, has_sidebar, d);
    let (box_left, box_top, side) = r;
    let (shown, centre) = match (plan.big, plan.fit) {
        (true, Some((c, m))) => (m, c),
        (true, None) => (plan.span, [0.0, 0.0]),
        _ => radar_view([view.cam.x, view.cam.y], plan.span, d.minimap_span),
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
    let want_border = if plan.big { UiRect::all(Val::Px(d.border_px as f32)) } else { UiRect::ZERO };
    let want_rad = if plan.big { BorderRadius::all(Val::Px(RADIUS_CARD)) } else { BorderRadius::MAX };
    if let Ok(mut n) = nodes.get_mut(handles.inset) {
        if n.display != want_disp || n.left != bl || n.top != bt || n.width != bs || n.height != bs || n.border != want_border || n.border_radius != want_rad {
            (n.display, n.left, n.top, n.width, n.height, n.border, n.border_radius) = (want_disp, bl, bt, bs, bs, want_border, want_rad);
        }
    }
    if plan.big {
        super::set_bc(&mut borders, handles.inset, Color::srgba_u8(d.border[0], d.border[1], d.border[2], 96));
        super::set_bg(&mut bgs, handles.inset, Color::srgba_u8(d.panel[0], d.panel[1], d.panel[2], (d.panel_alpha * u8::MAX as f64) as u8));
    } else {
        super::set_bc(&mut borders, handles.inset, Color::NONE);
        super::set_bg(&mut bgs, handles.inset, Color::srgba_u8(d.panel[0], d.panel[1], d.panel[2], 145));
    }
    if let Ok(mut gz) = z_indices.get_mut(handles.inset) {
        if *gz != want_z {
            *gz = want_z;
        }
    }
    if plan.big {
        let (il, it, iw) = (Val::Px(left as f32), Val::Px(top as f32), Val::Px(full as f32));
        if let Ok(mut n) = nodes.get_mut(handles.image) {
            if n.left != il || n.top != it || n.width != iw || n.height != iw || n.border_radius != BorderRadius::ZERO {
                (n.left, n.top, n.width, n.height, n.border_radius) = (il, it, iw, iw, BorderRadius::ZERO);
            }
        }
        if let Ok(mut im) = imgs.get_mut(handles.image) {
            if im.rect.is_some() {
                im.rect = None;
            }
            let c = Color::WHITE;
            if im.color != c {
                im.color = c;
            }
        }
    } else {
        let texels = d.minimap_texels as f64;
        let mid_tex = to_image(centre[0], centre[1], plan.span, texels);
        let half_tex = (shown / plan.span.max(1.0)) * 0.5 * texels;
        let cx0 = (mid_tex[0] - half_tex).clamp(0.0, (texels - 1.0).max(0.0));
        let cy0 = (mid_tex[1] - half_tex).clamp(0.0, (texels - 1.0).max(0.0));
        let cx1 = (mid_tex[0] + half_tex).clamp(cx0 + 1.0, texels.max(cx0 + 1.0));
        let cy1 = (mid_tex[1] + half_tex).clamp(cy0 + 1.0, texels.max(cy0 + 1.0));
        let (il, it, iw) = (Val::Px(0.0), Val::Px(0.0), Val::Px(side as f32));
        if let Ok(mut n) = nodes.get_mut(handles.image) {
            if n.left != il || n.top != it || n.width != iw || n.height != iw || n.border_radius != BorderRadius::MAX {
                (n.left, n.top, n.width, n.height, n.border_radius) = (il, it, iw, iw, BorderRadius::MAX);
            }
        }
        if let Ok(mut im) = imgs.get_mut(handles.image) {
            let want_rect = Some(Rect::new(cx0 as f32, cy0 as f32, cx1 as f32, cy1 as f32));
            if im.rect != want_rect {
                im.rect = want_rect;
            }
            let c = Color::srgba_u8(232, 238, 246, 224);
            if im.color != c {
                im.color = c;
            }
        }
    }
    let arrow_px = d.arrow_px * 1.9 * if plan.big { 1.35 } else { 1.0 };
    let half = arrow_px * 0.5;
    let mut ax = left + at[0];
    let mut ay = top + at[1];
    if !plan.big {
        let mid_px = side * 0.5;
        let dx = ax - mid_px;
        let dy = ay - mid_px;
        let r = dx.hypot(dy);
        let max_r = (mid_px - half - 2.0).max(0.0);
        if r > max_r && r > 1e-4 {
            let s = max_r / r;
            ax = mid_px + dx * s;
            ay = mid_px + dy * s;
        }
    }
    let (al, at_top, aw) = (Val::Px((ax - half) as f32), Val::Px((ay - half) as f32), Val::Px(arrow_px as f32));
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
    let show_hint = plan.big && !hide;
    set_disp(&mut nodes, handles.compass_wrap, if show_hint { Display::Flex } else { Display::None });
    set_disp(&mut nodes, handles.scale_pill, if show_hint { Display::Flex } else { Display::None });
    if show_hint {
        if let Ok(mut cw) = nodes.get_mut(handles.compass_wrap) {
            let (want_l, want_r, want_t, want_jc) = (Val::Auto, Val::Px(42.0), Val::Px(10.0), JustifyContent::FlexEnd);
            if cw.left != want_l || cw.right != want_r || cw.top != want_t || cw.justify_content != want_jc {
                (cw.left, cw.right, cw.top, cw.justify_content) = (want_l, want_r, want_t, want_jc);
            }
        }
        let scale_m = nice_scale_m(shown * 0.22);
        let bar_w = Val::Px((scale_m * k).clamp(18.0, side * 0.45).round() as f32);
        if let Ok(mut sp) = nodes.get_mut(handles.scale_pill) {
            let (want_top, want_bot, want_left) = (Val::Px(8.0), Val::Auto, Val::Px(8.0));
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
    }

    let map_key = settings.label("map");
    let has_kingdoms = play.is_some_and(|p| p.has_kingdoms());
    let has_known_dens = play.is_some_and(|p| p.has_known_dens());
    let observer = play.is_some_and(|p| p.is_observer());
    let show_legend = show_hint && play.is_some();
    set_disp(&mut nodes, handles.close_btn, if show_hint { Display::Flex } else { Display::None });
    set_disp(&mut nodes, handles.big_hint, if show_hint { Display::Flex } else { Display::None });
    set_disp(&mut nodes, handles.big_legend, if show_legend { Display::Flex } else { Display::None });
    let kingdom_disp = if show_legend && has_kingdoms { Display::Flex } else { Display::None };
    set_disp(&mut nodes, handles.home_den_legend, kingdom_disp);
    set_disp(&mut nodes, handles.rival_den_legend, if show_legend && has_kingdoms && !observer { Display::Flex } else { Display::None });
    set_disp(&mut nodes, handles.vacant_den_legend, if show_legend && has_known_dens { Display::Flex } else { Display::None });
    let has_quest = play.is_some_and(|p| p.has_active_quest());
    set_disp(&mut nodes, handles.quest_legend, if show_legend && has_quest { Display::Flex } else { Display::None });
    set_disp(&mut nodes, handles.kingdom_legends[0], kingdom_disp);
    set_disp(&mut nodes, handles.kingdom_legends[1], kingdom_disp);
    set_disp(&mut nodes, handles.kingdom_legends[2], if show_legend { Display::Flex } else { Display::None });
    if show_legend && has_kingdoms {
        set_text(&mut texts, handles.home_den_label, "Kingdom den");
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
        let hint_text = if let Some(pl) = play {
            let tac = if pl.can_command_party() { "Right-click / Shift+click orders party  ·  " } else { "" };
            format!("{hover_prefix}{tac}{map_key} / Esc / click outside closes")
        } else {
            format!("{hover_prefix}{map_key} / Esc / click outside closes")
        };
        set_text(&mut texts, handles.big_hint_text, &hint_text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn radar_view_clamps_centre_inside_map_edges_without_shrinking_circle() {
        let span = 500.0;
        let minimap_span = 110.0;
        let texels = 512.0;
        let (shown, centre) = radar_view([250.0, -250.0], span, minimap_span);
        assert_eq!(shown, minimap_span);
        assert_eq!(centre, [195.0, -195.0]);
        let mid_tex = to_image(centre[0], centre[1], span, texels);
        let half_tex = (shown / span) * 0.5 * texels;
        assert!(mid_tex[0] - half_tex >= -1e-6);
        assert!(mid_tex[0] + half_tex <= texels + 1e-6);
        assert!(mid_tex[1] - half_tex >= -1e-6);
        assert!(mid_tex[1] + half_tex <= texels + 1e-6);
    }
}
