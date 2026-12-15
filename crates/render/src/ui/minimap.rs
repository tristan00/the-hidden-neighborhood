//! The minimap: the map's top view, rendered once at start by an orthographic camera into an image
//! (the same pieces, materials and light as the 3D view), shown in an inset of the window's
//! corner holding `minimap_span` m around the camera, north up, with an arrow for the camera's
//! bearing. The map key shows the whole map instead, fitted to the window's height.

use super::hud::Help;
use super::settings::Settings;
use super::UiDef;
use crate::audio;
use crate::camera::controls::View;
use crate::camera::to_bevy;
use crate::defs::Defs;
use crate::TheMap;
use bevy::camera::{RenderTarget, ScalingMode};
use bevy::prelude::*;
use bevy::render::render_resource::{TextureFormat, TextureUsages};

#[derive(Resource)]
pub struct Plan {
    /// metres the image covers (square, centred on the map's origin)
    pub span: f64,
    /// frames the plan camera has drawn
    pub frames: u32,
    pub big: bool,
    /// the big map's fit, where a play run has explored some of the map: centre and side (m)
    pub fit: Option<([f64; 2], f64)>,
    /// what the inset shows: the map point at its centre, px per metre and its side (px)
    pub shown: [f64; 4],
}

#[derive(Component)]
pub struct PlanCamera;

#[derive(Component)]
pub struct Inset;

#[derive(Component)]
pub struct InsetImage;

#[derive(Component)]
pub struct Arrow;

#[derive(Component)]
pub struct BigHint;

/// screen rectangle `(left, top, side)` (logical px) of the minimap or centered big map
pub fn rect(win_w: f64, win_h: f64, big: bool, d: &UiDef) -> (f64, f64, f64) {
    if big {
        let side = (win_h - 2.0 * d.margin).min(win_w - 2.0 * d.margin).max(d.minimap_px);
        ((win_w - side) * 0.5, (win_h - side) * 0.5, side)
    } else {
        (win_w - d.margin - d.minimap_px, d.margin, d.minimap_px)
    }
}

/// where a map point falls in the plan image (pixels from its top-left corner)
pub fn to_image(x: f64, y: f64, span: f64, texels: f64) -> [f64; 2] {
    [(x / span + 0.5) * texels, (0.5 - y / span) * texels]
}

pub fn spawn(mut commands: Commands, defs: Res<Defs>, map: Res<TheMap>, mut images: ResMut<Assets<Image>>) {
    let d = &defs.ui;
    let n = d.minimap_texels;
    let mut img = Image::new_target_texture(n, n, TextureFormat::Rgba8UnormSrgb, None);
    img.texture_descriptor.usage |= TextureUsages::TEXTURE_BINDING;
    let image = images.add(img);
    let span = map.0.meta.half_size * 2.0;
    let cam = &defs.camera;
    commands.spawn((
        Camera { order: -1, ..default() },
        Camera3d::default(),
        RenderTarget::Image(image.clone().into()),
        Projection::Orthographic(OrthographicProjection { scaling_mode: ScalingMode::FixedVertical { viewport_height: span as f32 }, near: cam.near as f32, far: (cam.top_height * 2.0) as f32, ..OrthographicProjection::default_3d() }),
        Transform::from_translation(to_bevy([0.0, 0.0, cam.top_height])).looking_to(Vec3::NEG_Y, Vec3::NEG_Z),
        crate::light::camera(&defs.light),
        PlanCamera,
    ));
    commands.insert_resource(Plan { span, frames: 0, big: false, fit: None, shown: [0.0; 4] });
    let px = d.minimap_px as f32;
    let m = Val::Px(d.margin as f32);
    let b = UiRect::all(Val::Px(d.border_px as f32));
    let apx = Val::Px(d.arrow_px as f32);
    commands
        .spawn((Node { position_type: PositionType::Absolute, left: m, top: m, width: Val::Px(px), height: Val::Px(px), overflow: Overflow::clip(), border: b, ..default() }, BorderColor::all(super::hud::border(d)), super::hud::panel(d), Inset))
        .with_children(|c| {
            c.spawn((ImageNode::new(image), Node { position_type: PositionType::Absolute, ..default() }, InsetImage));
            c.spawn((Node { position_type: PositionType::Absolute, width: apx, height: apx, justify_content: JustifyContent::Center, align_items: AlignItems::Center, ..default() }, UiTransform::IDENTITY, Arrow)).with_children(|a| {
                a.spawn(super::hud::text(d, "^"));
            });
            c.spawn(Node { position_type: PositionType::Absolute, left: Val::Px(0.0), right: Val::Px(0.0), top: Val::Px(2.0), justify_content: JustifyContent::Center, ..default() }).with_children(|n| {
                n.spawn((super::hud::text(d, "N"), Node { padding: UiRect::horizontal(Val::Px(4.0)), ..default() }, super::hud::panel(d)));
            });
            c.spawn((Node { position_type: PositionType::Absolute, left: Val::Px(0.0), right: Val::Px(0.0), bottom: Val::Px(4.0), justify_content: JustifyContent::Center, display: Display::None, ..default() }, BigHint)).with_children(|h| {
                h.spawn((super::hud::text(d, ""), Node { padding: UiRect::axes(Val::Px(8.0), Val::Px(3.0)), ..default() }, super::hud::panel(d)));
            });
        });
}

/// the plan camera is despawned once the minimap image has settled, freeing its GPU targets
pub fn settle(mut commands: Commands, mut plan: ResMut<Plan>, defs: Res<Defs>, cams: Query<Entity, With<PlanCamera>>) {
    if cams.is_empty() {
        return;
    }
    plan.frames += 1;
    if plan.frames > defs.window.settle_frames {
        for e in &cams {
            commands.entity(e).despawn();
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn follow(
    keys: Res<ButtonInput<KeyCode>>,
    settings: Res<Settings>,
    help: Option<Res<Help>>,
    play: Option<Res<crate::play::Play>>,
    defs: Res<Defs>,
    view: Res<View>,
    windows: Query<&Window>,
    mut plan: ResMut<Plan>,
    mut inset: Query<&mut Node, (With<Inset>, Without<InsetImage>, Without<Arrow>, Without<BigHint>)>,
    mut image: Query<&mut Node, (With<InsetImage>, Without<Inset>, Without<Arrow>, Without<BigHint>)>,
    mut arrow: Query<(&mut Node, &mut UiTransform), (With<Arrow>, Without<Inset>, Without<InsetImage>, Without<BigHint>)>,
    mut hint: Query<(&mut Node, &Children), (With<BigHint>, Without<Inset>, Without<InsetImage>, Without<Arrow>)>,
    mut texts: Query<&mut Text>,
    mut sound: MessageWriter<audio::Play>,
) {
    let modal = settings.open || help.is_some_and(|h| h.0);
    if !modal && settings.keys.get("map").is_some_and(|k| keys.just_pressed(*k)) {
        plan.big = !plan.big;
        sound.write(audio::Play::ui("click"));
    }
    let d: &UiDef = &defs.ui;
    let (win_w, win_h) = windows.iter().next().map_or((d.minimap_px + 2.0 * d.margin, d.minimap_px + 2.0 * d.margin), |w| (w.width() as f64, w.height() as f64));
    let (box_left, box_top, side) = rect(win_w, win_h, plan.big, d);
    // the metres it shows and the map point at its centre: the camera's surroundings, the whole
    // map, or on the big map what a play run has explored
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
    let hide_big = plan.big && modal;
    for mut n in &mut inset {
        n.display = if hide_big { Display::None } else { Display::Flex };
        (n.left, n.top, n.width, n.height) = (Val::Px(box_left as f32), Val::Px(box_top as f32), Val::Px(side as f32), Val::Px(side as f32));
    }
    for mut n in &mut image {
        (n.left, n.top, n.width, n.height) = (Val::Px(left as f32), Val::Px(top as f32), Val::Px(full as f32), Val::Px(full as f32));
    }
    let half = d.arrow_px * 0.5;
    for (mut n, mut t) in &mut arrow {
        (n.left, n.top) = (Val::Px((left + at[0] - half) as f32), Val::Px((top + at[1] - half) as f32));
        t.rotation = Rot2::degrees(view.cam.yaw as f32);
    }
    let hint_text = if play.is_some() {
        let p = &defs.play;
        format!("click map to walk · {} goal · {} followed · {} seat · {} rival · {} contested · {} viewpoint · {} or Esc closes", p.icon_goal, p.icon_follow, p.icon_seat, p.icon_rival_seat, p.icon_contested, p.icon_view, settings.label("map"))
    } else {
        format!("{} or Esc or click outside closes", settings.label("map"))
    };
    for (mut n, children) in &mut hint {
        n.display = if plan.big && !hide_big { Display::Flex } else { Display::None };
        for c in children.iter() {
            if let Ok(mut t) = texts.get_mut(c) {
                if t.0 != hint_text {
                    t.0 = hint_text.clone();
                }
            }
        }
    }
}
