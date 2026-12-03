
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
    let position = crate::geom::to_bevy(sim::map::Vec2::new(x, y), map.ground_height(sim::map::Vec2::new(x, y)) + eye);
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

#[cfg(test)]
mod fixed_camera_tests {
    use super::*;

    #[test]
    fn geographic_camera_keeps_ground_relative_pose_despite_obstructions() {
        let settings = crate::parse_args(["--sandbox", "--fixed-camera", "2,3,1.7", "--heading", "90", "--cam-pitch", "0", "--cam-fov", "33.4"].into_iter().map(str::to_owned)).unwrap();
        assert_eq!(settings.cam_fov, Some(33.4));
        let mut map = sim::map::test_map();
        map.terrain = Some(area::Terrain { origin: area::Vec2::new(0.0, 0.0), spacing_m: 10.0, width: 2, height: 2, elevations_m: vec![Some(12.0); 4], reference_m: 10.0 });
        map.buildings.push(sim::map::Building::new(sim::map::BuildingKind::House, vec![sim::map::Vec2::new(0.0, 0.0), sim::map::Vec2::new(8.0, 0.0), sim::map::Vec2::new(8.0, 8.0), sim::map::Vec2::new(0.0, 8.0)], 20.0));
        let pose = fixed_pose(&settings, &map).unwrap();
        assert!(pose.translation.distance(Vec3::new(2.0, 3.7, -3.0)) < 0.0001);
        assert!(pose.forward().dot(Vec3::X) > 0.999);
        let mut overhead = settings.clone();
        overhead.cam_pitch = Some(90.0);
        assert!(fixed_pose(&overhead, &map).unwrap().forward().dot(Vec3::NEG_Y) > 0.999);
    }
}
