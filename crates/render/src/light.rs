//! Sun, sky and fog (defs/render/light.toml): a sun casting shadows, an ambient term from the sky,
//! the sky's colour behind everything and fog fading into it with distance (none in the top view).
//! The values are the viewer's lighting model, a surface showing `ambient` of its colour in shade
//! and adding `diffuse` times the cosine to the sun in sunlight; they are turned into the engine's
//! light units for its default camera exposure.

use crate::cam::to_bevy;
use crate::defs::{Defs, LightDef};
use bevy::camera::Exposure;
use bevy::light::{CascadeShadowConfigBuilder, DirectionalLightShadowMap, GlobalAmbientLight};
use bevy::pbr::{DistanceFog, FogFalloff};
use bevy::prelude::*;

pub fn sky(l: &LightDef) -> Color {
    Color::srgb_u8(l.sky[0], l.sky[1], l.sky[2])
}

/// the engine's resources for the sky and the shadow map
pub fn resources(app: &mut App, l: &LightDef) {
    let exposure = Exposure::default().exposure();
    app.insert_resource(ClearColor(sky(l)))
        .insert_resource(DirectionalLightShadowMap { size: l.shadow_map as usize })
        .insert_resource(GlobalAmbientLight { color: Color::WHITE, brightness: (l.ambient / l.ambient_response) as f32 / exposure, ..default() });
}

/// fog for a view: linear from fog_start to fog_end, none in the top view (a fog of no opacity)
pub fn fog(l: &LightDef, top: bool) -> DistanceFog {
    let color = if top { Color::NONE } else { sky(l) };
    DistanceFog { color, falloff: FogFalloff::Linear { start: l.fog_start as f32, end: l.fog_end as f32 }, directional_light_color: Color::NONE, ..default() }
}

pub fn spawn_sun(mut commands: Commands, defs: Res<Defs>) {
    let l = &defs.light;
    // a face square to the sun shows `diffuse` of its colour: the engine's rough diffuse response
    // is close to Lambert's, 1/pi of the illuminance
    let illuminance = (l.diffuse * std::f64::consts::PI) as f32 / Exposure::default().exposure();
    let to_sun = to_bevy(l.sun).normalize();
    let up = if to_sun.cross(Vec3::Y).length_squared() > 0.0 { Vec3::Y } else { Vec3::Z };
    commands.spawn((
        DirectionalLight { illuminance, shadow_maps_enabled: true, shadow_normal_bias: l.shadow_offset as f32, ..default() },
        CascadeShadowConfigBuilder { num_cascades: l.cascades, first_cascade_far_bound: l.first_cascade as f32, maximum_distance: l.fog_end as f32, minimum_distance: defs.camera.near as f32, ..default() }.build(),
        Transform::default().looking_to(-to_sun, up),
    ));
}
