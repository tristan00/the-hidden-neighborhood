//! The style post pass: toon ramp, colour grade, grain and depth outlines, run once after tonemapping.
//!
//! A style describes it as plain data (`PostEffects`); `apply_style` turns that into the [`StylePost`] component
//! on the camera, which is extracted and uploaded as a uniform. The shader is `post.wgsl`. The pass needs the
//! depth buffer as a texture, so it runs only without MSAA (styles that use it turn MSAA off and FXAA on).

use bevy::anti_alias::fxaa::fxaa;
use bevy::asset::{embedded_asset, load_embedded_asset, AssetServer};
use bevy::core_pipeline::tonemapping::tonemapping;
use bevy::core_pipeline::{schedule::Core3d, Core3dSystems, FullscreenShader};
use bevy::prelude::*;
use bevy::render::diagnostic::RecordDiagnostics;
use bevy::render::extract_component::{
    ComponentUniforms, DynamicUniformIndex, ExtractComponent, ExtractComponentPlugin, UniformComponentPlugin,
};
use bevy::render::render_resource::binding_types::{sampler, texture_2d, uniform_buffer};
use bevy::render::render_resource::*;
use bevy::render::renderer::{RenderContext, RenderDevice, ViewQuery};
use bevy::render::view::{ExtractedView, Msaa, ViewDepthStencilTexture, ViewTarget};
use bevy::render::{GpuResourceAppExt, Render, RenderApp, RenderStartup, RenderSystems};
use bevy::shader::Shader;

/// Beyond this many metres a pixel is sky (the dome is 900 m away): no ramp, no outline.
pub const SKY_CUT_M: f32 = 500.0;

/// What the pass does this frame. Every field is a `Vec4` so the uniform layout is the same on every backend;
/// see the struct `Post` in `post.wgsl` for what each lane means.
#[derive(Component, Clone, Copy, Debug, Default, ExtractComponent, ShaderType)]
#[extract_app(RenderApp)]
pub struct StylePost {
    pub outline: Vec4,
    pub edge: Vec4,
    pub ramp: Vec4,
    pub shade: Vec4,
    pub light: Vec4,
    pub lift: Vec4,
    pub misc: Vec4,
}

pub struct StylePostPlugin;

impl Plugin for StylePostPlugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "post.wgsl");
        app.add_plugins((ExtractComponentPlugin::<StylePost>::default(), UniformComponentPlugin::<StylePost>::default()));
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else { return };
        render_app
            .init_gpu_resource::<SpecializedRenderPipelines<StylePostPipeline>>()
            .add_systems(RenderStartup, init_pipeline)
            .add_systems(Render, prepare_pipelines.in_set(RenderSystems::Prepare))
            .add_systems(Core3d, style_post.after(tonemapping).before(fxaa).in_set(Core3dSystems::PostProcess));
    }
}

#[derive(Resource)]
struct StylePostPipeline {
    layout: BindGroupLayoutDescriptor,
    sampler: Sampler,
    fullscreen: FullscreenShader,
    shader: Handle<Shader>,
}

fn init_pipeline(mut commands: Commands, device: Res<RenderDevice>, fullscreen: Res<FullscreenShader>, assets: Res<AssetServer>) {
    let layout = BindGroupLayoutDescriptor::new(
        "style_post_layout",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::FRAGMENT,
            (
                texture_2d(TextureSampleType::Float { filterable: true }),
                texture_2d(TextureSampleType::Float { filterable: false }),
                sampler(SamplerBindingType::Filtering),
                uniform_buffer::<StylePost>(true),
            ),
        ),
    );
    let sampler = device.create_sampler(&SamplerDescriptor {
        mag_filter: FilterMode::Linear,
        min_filter: FilterMode::Linear,
        ..default()
    });
    commands.insert_resource(StylePostPipeline {
        layout,
        sampler,
        fullscreen: fullscreen.clone(),
        shader: load_embedded_asset!(assets.as_ref(), "post.wgsl"),
    });
}

impl SpecializedRenderPipeline for StylePostPipeline {
    type Key = TextureFormat;

    fn specialize(&self, format: TextureFormat) -> RenderPipelineDescriptor {
        RenderPipelineDescriptor {
            label: Some("style_post_pipeline".into()),
            layout: vec![self.layout.clone()],
            vertex: self.fullscreen.to_vertex_state(),
            fragment: Some(FragmentState {
                shader: self.shader.clone(),
                targets: vec![Some(ColorTargetState { format, blend: None, write_mask: ColorWrites::ALL })],
                ..default()
            }),
            ..default()
        }
    }
}

#[derive(Component)]
struct StylePostPipelineId(CachedRenderPipelineId);

fn prepare_pipelines(
    mut commands: Commands,
    cache: Res<PipelineCache>,
    mut pipelines: ResMut<SpecializedRenderPipelines<StylePostPipeline>>,
    pipeline: Res<StylePostPipeline>,
    views: Query<(Entity, &ExtractedView), With<StylePost>>,
) {
    for (e, view) in &views {
        let id = pipelines.specialize(&cache, &pipeline, view.target_format);
        commands.entity(e).insert(StylePostPipelineId(id));
    }
}

fn style_post(
    view: ViewQuery<(&ViewTarget, &StylePostPipelineId, &ViewDepthStencilTexture, &DynamicUniformIndex<StylePost>, &StylePost, &Msaa)>,
    pipeline: Res<StylePostPipeline>,
    cache: Res<PipelineCache>,
    uniforms: Res<ComponentUniforms<StylePost>>,
    mut ctx: RenderContext,
) {
    let (target, id, depth, index, post, msaa) = view.into_inner();
    // Inactive (a style with no post effect) or multisampled depth: nothing to do, the image passes through.
    if post.misc.y < 0.5 || msaa.samples() != 1 {
        return;
    }
    let (Some(render_pipeline), Some(depth_view), Some(binding)) =
        (cache.get_render_pipeline(id.0), depth.attachment.depth_stencil_views().depth_only_view(), uniforms.uniforms().binding())
    else {
        return;
    };
    let write = target.post_process_write();
    let bind_group = ctx.render_device().create_bind_group(
        Some("style_post_bind_group"),
        &cache.get_bind_group_layout(&pipeline.layout),
        &BindGroupEntries::sequential((write.source, depth_view, &pipeline.sampler, binding.clone())),
    );
    let diagnostics = ctx.diagnostic_recorder();
    let diagnostics = diagnostics.as_deref();
    let mut pass = ctx.begin_tracked_render_pass(RenderPassDescriptor {
        label: Some("style_post"),
        color_attachments: &[Some(RenderPassColorAttachment {
            view: write.destination,
            depth_slice: None,
            resolve_target: None,
            ops: Operations { load: LoadOp::Clear(default()), store: StoreOp::Store },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    let span = diagnostics.pass_span(&mut pass, "style_post");
    pass.set_render_pipeline(render_pipeline);
    pass.set_bind_group(0, &bind_group, &[index.index()]);
    pass.draw(0..3, 0..1);
    span.end(&mut pass);
}
