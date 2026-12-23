use super::{effective_weather, Conditions, Lighting};
use bevy::asset::{embedded_asset, embedded_path, AssetPath, RenderAssetUsages};
use bevy::camera::visibility::NoFrustumCulling;
use bevy::light::{NotShadowCaster, NotShadowReceiver};
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use bevy::render::render_resource::{AsBindGroup, RenderPipelineDescriptor, ShaderType, SpecializedMeshPipelineError};
use bevy::shader::ShaderRef;

#[derive(ShaderType, Clone, Copy, Debug, Default, Reflect, PartialEq)]
pub struct Fall {
    pub shape: Vec4,
    pub drift: Vec4,
    pub tint: Vec4,
    pub reach: Vec4,
}

#[derive(Asset, AsBindGroup, Reflect, Clone, Debug, Default)]
pub struct Falling {
    #[uniform(0)]
    pub fall: Fall,
}

impl Material for Falling {
    fn vertex_shader() -> ShaderRef {
        ShaderRef::Path(AssetPath::from_path_buf(embedded_path!("precip.wesl")).with_source("embedded"))
    }

    fn fragment_shader() -> ShaderRef {
        Self::vertex_shader()
    }

    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Blend
    }

    fn enable_prepass() -> bool {
        false
    }

    fn enable_shadows() -> bool {
        false
    }

    fn specialize(
        _: &bevy::pbr::MaterialPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        layout: &bevy::mesh::MeshVertexBufferLayoutRef,
        _: bevy::pbr::MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        descriptor.primitive.cull_mode = None;
        descriptor.vertex.buffers = vec![layout.0.get_layout(&[
            Mesh::ATTRIBUTE_POSITION.at_shader_location(0),
            Mesh::ATTRIBUTE_NORMAL.at_shader_location(1),
            Mesh::ATTRIBUTE_UV_0.at_shader_location(2),
        ])?];
        Ok(())
    }
}

#[derive(Component)]
pub struct Curtain;

const PIECES: u32 = 5200;

fn halton(mut i: u32, base: u32) -> f32 {
    let (mut f, mut r) = (1.0, 0.0);
    while i > 0 {
        f /= base as f32;
        r += f * (i % base) as f32;
        i /= base;
    }
    r
}

fn curtain() -> Mesh {
    let (mut p, mut n, mut uv, mut index) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for k in 0..PIECES {
        let at = [halton(k + 1, 2), halton(k + 1, 3), halton(k + 1, 5)];
        let mix = [halton(k + 1, 7), halton(k + 1, 11), halton(k + 1, 13)];
        for corner in [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0f32]] {
            p.push(at);
            n.push(mix);
            uv.push(corner);
        }
        index.extend([0, 1, 2, 0, 2, 3].map(|c| k * 4 + c));
    }
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, p)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, n)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uv)
        .with_inserted_indices(Indices::U32(index))
}

pub fn fall(rain: f64, snow: f64, wind: f64, lux: f64) -> Option<Fall> {
    let glow = (lux.max(0.35) / std::f64::consts::PI) as f32;
    let gust = wind as f32;
    if snow > 0.05 {
        return Some(Fall {
            shape: Vec4::new(0.011, 0.0, 0.22, 0.0016),
            drift: Vec4::new(gust * 0.16, -1.15, gust * 0.09, 0.0),
            tint: Vec4::new(glow * 0.95, glow * 0.97, glow, 0.95 * snow.min(1.0) as f32),
            reach: Vec4::new(17.0, 10.0, 17.0, 0.0),
        });
    }
    (rain > 0.75).then(|| Fall {
        shape: Vec4::new(0.0026, 0.46, 0.0, 0.0011),
        drift: Vec4::new(gust * 0.24, -8.2, gust * 0.13, 0.0),
        tint: Vec4::new(glow * 0.80, glow * 0.86, glow * 0.95, 0.62 * rain.min(1.0) as f32),
        reach: Vec4::new(17.0, 11.0, 17.0, 0.0),
    })
}

fn spawn(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>, mut materials: ResMut<Assets<Falling>>) {
    commands.spawn((
        Mesh3d(meshes.add(curtain())),
        MeshMaterial3d(materials.add(Falling::default())),
        Transform::default(),
        Visibility::Hidden,
        NoFrustumCulling,
        NotShadowCaster,
        NotShadowReceiver,
        Curtain,
        DespawnOnExit(crate::AppState::Playing),
    ));
}

fn follow(
    conditions: Res<Conditions>,
    now: Res<Lighting>,
    map: Res<crate::TheMap>,
    play: Option<Res<crate::play::Play>>,
    mut materials: ResMut<Assets<Falling>>,
    mut curtains: Query<(&MeshMaterial3d<Falling>, &mut Visibility), With<Curtain>>,
) {
    let w = effective_weather(&conditions, &map.0);
    let sheltered = play.as_deref().is_some_and(crate::play::Play::indoor);
    let want = if sheltered { None } else { fall(w.wet * w.cloud, w.snow, w.wind, now.daylight_lux) };
    for (mat, mut seen) in &mut curtains {
        let shown = if want.is_some() { Visibility::Inherited } else { Visibility::Hidden };
        if *seen != shown {
            *seen = shown;
        }
        let Some(fall) = want else { continue };
        if materials.get(&mat.0).is_some_and(|m| m.fall != fall) {
            if let Some(mut m) = materials.get_mut(&mat.0) {
                m.fall = fall;
            }
        }
    }
}

pub fn plugin(app: &mut App, staged: bool) {
    embedded_asset!(app, "precip.wesl");
    app.add_plugins(MaterialPlugin::<Falling>::default());
    let ready = follow.after(super::follow).run_if(resource_exists::<Conditions>);
    if staged {
        app.add_systems(OnEnter(crate::AppState::Playing), spawn).add_systems(PostUpdate, ready.run_if(in_state(crate::AppState::Playing)));
    } else {
        app.add_systems(Startup, spawn).add_systems(PostUpdate, ready);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_wet_or_snowy_skies_drop_anything() {
        assert!(fall(0.0, 0.0, 3.0, 1000.0).is_none());
        assert!(fall(0.5, 0.0, 1.0, 1000.0).is_none());
        let rain = fall(1.0, 0.0, 6.0, 1000.0).unwrap();
        let snow = fall(0.0, 1.0, 4.0, 1000.0).unwrap();
        assert!(rain.drift.y < 4.0 * snow.drift.y);
        assert!(rain.shape.z == 0.0 && snow.shape.z > 0.0);
    }
}
