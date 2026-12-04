
use bevy::pbr::{DistanceFog, FogFalloff};
use bevy::anti_alias::contrast_adaptive_sharpening::ContrastAdaptiveSharpening;
use bevy::anti_alias::taa::TemporalAntiAliasing;
use bevy::core_pipeline::tonemapping::Tonemapping;
use bevy::light::ShadowFilteringMethod;
use bevy::pbr::ScreenSpaceAmbientOcclusion;
use bevy::post_process::bloom::Bloom;
use bevy::prelude::*;
use bevy::render::view::{ColorGrading, ColorGradingGlobal, Msaa};

use crate::Settings;

#[derive(Component)]
pub struct FollowCamera;

pub fn fixed_pose(settings: &Settings, map: &sim::map::MapData) -> Option<Transform> {
    let (x, y, eye) = settings.fixed_camera?;
    let (heading, pitch) = (settings.heading.to_radians(), settings.cam_pitch.unwrap_or(0.0).to_radians());
    let z = if settings.fixed_abs_z { eye } else { map.walking_height(sim::map::Vec2::new(x, y)) + eye };
    let position = crate::geom::to_bevy(sim::map::Vec2::new(x, y), z);
    let forward = Vec3::new(heading.sin() * pitch.cos(), -pitch.sin(), -heading.cos() * pitch.cos());
    let up = Vec3::new(heading.sin() * pitch.sin(), pitch.cos(), -heading.cos() * pitch.sin());
    Some(Transform::from_translation(position).looking_to(forward, up))
}

pub(crate) fn spawn_camera(mut commands: Commands, settings: Res<Settings>) {
    commands.spawn((
        Camera3d {
            depth_texture_usages: (bevy::render::render_resource::TextureUsages::RENDER_ATTACHMENT | bevy::render::render_resource::TextureUsages::TEXTURE_BINDING).into(),
            ..default()
        },
        Projection::Perspective(PerspectiveProjection { fov: settings.cam_fov.map_or(1.0, f32::to_radians), near: 0.02, ..default() }),
        Transform::from_xyz(100.0, 1.0, -50.0),
        DistanceFog {
            color: Color::srgb(0.03, 0.04, 0.095),
            falloff: FogFalloff::from_visibility_squared(260.0),
            ..default()
        },
        Bloom { intensity: 0.06, ..Bloom::NATURAL },
        Tonemapping::AcesFitted,
        ColorGrading { global: ColorGradingGlobal { post_saturation: 0.98, ..default() }, ..default() },
        Msaa::Off,
        TemporalAntiAliasing::default(),
        ContrastAdaptiveSharpening { enabled: true, sharpening_strength: 0.35, ..default() },
        ShadowFilteringMethod::Temporal,
        ScreenSpaceAmbientOcclusion { radius: 0.9, ..default() },
        bevy::pbr::ContactShadows { linear_steps: 12, thickness: 0.12, length: 0.28 },
        FollowCamera,
    ));
}
