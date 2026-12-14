//! The minimap: the map's top view, rendered once at start by an orthographic camera into an image
//! (the same pieces, materials and light as the 3D view), shown in an inset of the window's
//! corner holding `minimap_span` m around the camera, north up, with an arrow for the camera's
//! bearing. The map key shows the whole map instead, fitted to the window's height.

use super::settings::Settings;
use super::UiDef;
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
    commands
        .spawn((Node { position_type: PositionType::Absolute, right: m, top: m, width: Val::Px(px), height: Val::Px(px), overflow: Overflow::clip(), ..default() }, super::hud::panel(d), Inset))
        .with_children(|c| {
            c.spawn((ImageNode::new(image), Node { position_type: PositionType::Absolute, ..default() }, InsetImage));
            c.spawn((super::hud::text(d, "^"), Node { position_type: PositionType::Absolute, ..default() }, UiTransform::IDENTITY, Arrow));
        });
}

/// the plan camera stops once the image has settled
pub fn settle(mut plan: ResMut<Plan>, defs: Res<Defs>, mut cams: Query<&mut Camera, With<PlanCamera>>) {
    plan.frames += 1;
    if plan.frames > defs.window.settle_frames {
        for mut c in &mut cams {
            c.is_active = false;
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn follow(
    keys: Res<ButtonInput<KeyCode>>,
    settings: Res<Settings>,
    defs: Res<Defs>,
    view: Res<View>,
    windows: Query<&Window>,
    mut plan: ResMut<Plan>,
    mut inset: Query<&mut Node, (With<Inset>, Without<InsetImage>, Without<Arrow>)>,
    mut image: Query<&mut Node, (With<InsetImage>, Without<Inset>, Without<Arrow>)>,
    mut arrow: Query<(&mut Node, &mut UiTransform), (With<Arrow>, Without<Inset>, Without<InsetImage>)>,
) {
    if settings.keys.get("map").is_some_and(|k| keys.just_pressed(*k)) {
        plan.big = !plan.big;
    }
    let d: &UiDef = &defs.ui;
    let win_h = windows.iter().next().map_or(d.minimap_px, |w| w.height() as f64 - 2.0 * d.margin);
    // the inset's side (px), the metres it shows and the map point at its centre: the camera's
    // surroundings, the whole map, or on the big map what a play run has explored
    let (side, shown, centre) = match (plan.big, plan.fit) {
        (true, Some((c, m))) => (win_h, m, c),
        (true, None) => (win_h, plan.span, [0.0, 0.0]),
        _ => (d.minimap_px, d.minimap_span, [view.cam.x, view.cam.y]),
    };
    let k = side / shown;
    plan.shown = [centre[0], centre[1], k, side];
    let full = plan.span * k;
    let at = to_image(view.cam.x, view.cam.y, plan.span, full);
    let mid = to_image(centre[0], centre[1], plan.span, full);
    let (left, top) = (side * 0.5 - mid[0], side * 0.5 - mid[1]);
    for mut n in &mut inset {
        (n.width, n.height) = (Val::Px(side as f32), Val::Px(side as f32));
    }
    for mut n in &mut image {
        (n.left, n.top, n.width, n.height) = (Val::Px(left as f32), Val::Px(top as f32), Val::Px(full as f32), Val::Px(full as f32));
    }
    let half = d.arrow_px * 0.5;
    for (mut n, mut t) in &mut arrow {
        (n.left, n.top) = (Val::Px((left + at[0] - half) as f32), Val::Px((top + at[1] - half) as f32));
        t.rotation = Rot2::degrees(view.cam.yaw as f32);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn map_points_land_north_up() {
        // the map's origin is the image's centre; north is up, east is right
        assert_eq!(to_image(0.0, 0.0, 500.0, 2048.0), [1024.0, 1024.0]);
        let ne = to_image(250.0, 250.0, 500.0, 2048.0);
        assert_eq!(ne, [2048.0, 0.0]);
    }
}
