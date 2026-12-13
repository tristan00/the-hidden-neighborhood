//! One pipeline: flat-shaded triangles lit by a sun and an ambient term, fading into the sky with
//! distance; what the sun does not reach (a shadow map over the whole mesh, seen from the sun)
//! gets the ambient term only. Reversed depth, multisampled, resolved into whatever target it is
//! given.

use crate::cam::M4;
use crate::mesh::{Mesh, V};
use wgpu::util::DeviceExt;

const SHADER: &str = r#"
struct U {
    vp: mat4x4<f32>,
    eye: vec4<f32>,
    sun: vec4<f32>,
    sky: vec4<f32>,
    // ambient, diffuse, fog start, fog end
    light: vec4<f32>,
    // world -> shadow map (x, y in -1..1, depth 0 nearest the sun)
    shadow: mat4x4<f32>,
    // shadow map texel (uv), normal offset (m)
    sh: vec4<f32>,
};
@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var smap: texture_depth_2d;
@group(0) @binding(2) var scmp: sampler_comparison;

struct VOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) rel: vec3<f32>,
    @location(1) n: vec3<f32>,
    @location(2) c: vec3<f32>,
};

@vertex
fn vs(@location(0) p: vec3<f32>, @location(1) n: vec3<f32>, @location(2) c: vec3<f32>) -> VOut {
    var o: VOut;
    let rel = p - u.eye.xyz;
    o.pos = u.vp * vec4<f32>(rel, 1.0);
    o.rel = rel;
    o.n = n;
    o.c = c;
    return o;
}

@fragment
fn fs(i: VOut) -> @location(0) vec4<f32> {
    var n = normalize(i.n);
    if (dot(n, i.rel) > 0.0) {
        n = -n;
    }
    // share of the sun reaching this point: 3x3 comparisons around it in the shadow map
    let lp = u.shadow * vec4<f32>(i.rel + u.eye.xyz + n * u.sh.y, 1.0);
    let uv = vec2<f32>(lp.x * 0.5 + 0.5, 0.5 - lp.y * 0.5);
    var sun = 0.0;
    for (var dy = -1; dy <= 1; dy++) {
        for (var dx = -1; dx <= 1; dx++) {
            sun += textureSampleCompareLevel(smap, scmp, uv + vec2<f32>(f32(dx), f32(dy)) * u.sh.x, lp.z);
        }
    }
    // outside the map the sun reaches everything
    let out = any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0));
    sun = select(sun / 9.0, 1.0, out);
    let lit = u.light.x + u.light.y * sun * max(dot(n, normalize(u.sun.xyz)), 0.0);
    let f = clamp((length(i.rel) - u.light.z) / (u.light.w - u.light.z), 0.0, 1.0);
    return vec4<f32>(mix(i.c * lit, u.sky.rgb, f), 1.0);
}
"#;

const SHADOW: &str = r#"
struct U {
    vp: mat4x4<f32>,
    eye: vec4<f32>,
    sun: vec4<f32>,
    sky: vec4<f32>,
    light: vec4<f32>,
    shadow: mat4x4<f32>,
    sh: vec4<f32>,
};
@group(0) @binding(0) var<uniform> u: U;

@vertex
fn vs(@location(0) p: vec3<f32>) -> @builtin(position) vec4<f32> {
    return u.shadow * vec4<f32>(p, 1.0);
}
"#;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Uniforms {
    pub vp: M4,
    pub eye: [f32; 4],
    pub sun: [f32; 4],
    pub sky: [f32; 4],
    pub light: [f32; 4],
    /// set by the renderer
    pub shadow: M4,
    pub sh: [f32; 4],
}

/// the sun's orthographic view of a box (world coords -> x, y in -1..1, depth 0..1 from the sun)
/// and the box's radius
fn sun_view(sun: [f32; 4], lo: [f32; 3], hi: [f32; 3]) -> (M4, f32) {
    let n = |v: [f32; 3]| {
        let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        [v[0] / l, v[1] / l, v[2] / l]
    };
    let cr = |a: [f32; 3], b: [f32; 3]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let s = n([sun[0], sun[1], sun[2]]);
    let f = [-s[0], -s[1], -s[2]];
    let up = if s[2].abs() < 0.99 { [0.0, 0.0, 1.0] } else { [0.0, 1.0, 0.0] };
    let rt = n(cr(f, up));
    let u = cr(rt, f);
    let c = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0, (lo[2] + hi[2]) / 2.0];
    let rad = dot([hi[0] - c[0], hi[1] - c[1], hi[2] - c[2]], [hi[0] - c[0], hi[1] - c[1], hi[2] - c[2]]).sqrt();
    let rows = [
        [rt[0] / rad, rt[1] / rad, rt[2] / rad, -dot(c, rt) / rad],
        [u[0] / rad, u[1] / rad, u[2] / rad, -dot(c, u) / rad],
        [f[0] / (2.0 * rad), f[1] / (2.0 * rad), f[2] / (2.0 * rad), (rad - dot(c, f)) / (2.0 * rad)],
        [0.0, 0.0, 0.0, 1.0],
    ];
    let mut m = [[0f32; 4]; 4];
    for (i, row) in rows.iter().enumerate() {
        for (j, v) in row.iter().enumerate() {
            m[j][i] = *v;
        }
    }
    (m, rad)
}

pub const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

pub struct Renderer {
    pipeline: wgpu::RenderPipeline,
    shadow_pipe: wgpu::RenderPipeline,
    shadow_bind: wgpu::BindGroup,
    shadow_view: wgpu::TextureView,
    shadow_size: u32,
    /// texels of normal offset against shadow acne
    shadow_offset: f32,
    /// the box of the mesh
    bounds: ([f32; 3], [f32; 3]),
    /// the sun the shadow map was drawn for
    drawn_for: Option<[f32; 4]>,
    ubuf: wgpu::Buffer,
    bind: wgpu::BindGroup,
    vbuf: wgpu::Buffer,
    count: u32,
    format: wgpu::TextureFormat,
    samples: u32,
    /// multisampled colour and depth for the current size
    targets: Option<((u32, u32), wgpu::TextureView, wgpu::TextureView)>,
}

impl Renderer {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat, samples: u32, shadow_size: u32, shadow_offset: f32, mesh: &Mesh) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("map"), source: wgpu::ShaderSource::Wgsl(SHADER.into()) });
        let ubuf = device.create_buffer(&wgpu::BufferDescriptor { label: Some("uniforms"), size: std::mem::size_of::<Uniforms>() as u64, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let ubind = wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[
                ubind,
                wgpu::BindGroupLayoutEntry { binding: 1, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Depth, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false }, count: None },
                wgpu::BindGroupLayoutEntry { binding: 2, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison), count: None },
            ],
        });
        let shadow_view = device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("shadow"),
                size: wgpu::Extent3d { width: shadow_size, height: shadow_size, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: DEPTH,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
                texture_binding_view_dimension: None,
            })
            .create_view(&Default::default());
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("shadow"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: ubuf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&shadow_view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&sampler) },
            ],
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: &[Some(&layout)], immediate_size: 0 });
        let slayout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: None, entries: &[ubind] });
        let shadow_bind = device.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout: &slayout, entries: &[wgpu::BindGroupEntry { binding: 0, resource: ubuf.as_entire_binding() }] });
        let spl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: &[Some(&slayout)], immediate_size: 0 });
        let smodule = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("shadow"), source: wgpu::ShaderSource::Wgsl(SHADOW.into()) });
        let sattrs = wgpu::vertex_attr_array![0 => Float32x3];
        let shadow_pipe = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("shadow"),
            layout: Some(&spl),
            vertex: wgpu::VertexState {
                module: &smodule,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<V>() as u64, step_mode: wgpu::VertexStepMode::Vertex, attributes: &sattrs })],
            },
            primitive: wgpu::PrimitiveState { cull_mode: None, ..Default::default() },
            depth_stencil: Some(wgpu::DepthStencilState { format: DEPTH, depth_write_enabled: Some(true), depth_compare: Some(wgpu::CompareFunction::Less), stencil: Default::default(), bias: Default::default() }),
            multisample: Default::default(),
            fragment: None,
            multiview_mask: None,
            cache: None,
        });
        // the shadow map covers the map square (and everything's height over it)
        let (mut lo, mut hi) = ([-mesh.half, -mesh.half, f32::MAX], [mesh.half, mesh.half, f32::MIN]);
        for v in &mesh.v {
            lo[2] = lo[2].min(v.p[2]);
            hi[2] = hi[2].max(v.p[2]);
        }
        let attrs = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x3];
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("map"),
            layout: Some(&pl),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<V>() as u64, step_mode: wgpu::VertexStepMode::Vertex, attributes: &attrs })],
            },
            primitive: wgpu::PrimitiveState { cull_mode: None, ..Default::default() },
            depth_stencil: Some(wgpu::DepthStencilState { format: DEPTH, depth_write_enabled: Some(true), depth_compare: Some(wgpu::CompareFunction::Greater), stencil: Default::default(), bias: Default::default() }),
            multisample: wgpu::MultisampleState { count: samples, ..Default::default() },
            fragment: Some(wgpu::FragmentState { module: &module, entry_point: Some("fs"), compilation_options: Default::default(), targets: &[Some(format.into())] }),
            multiview_mask: None,
            cache: None,
        });
        let vbuf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("map"), contents: bytemuck::cast_slice(&mesh.v), usage: wgpu::BufferUsages::VERTEX });
        Renderer { pipeline, shadow_pipe, shadow_bind, shadow_view, shadow_size, shadow_offset, bounds: (lo, hi), drawn_for: None, ubuf, bind, vbuf, count: mesh.v.len() as u32, format, samples, targets: None }
    }

    /// draws into `view` (`size` pixels)
    pub fn draw(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, view: &wgpu::TextureView, size: (u32, u32), u: &Uniforms) {
        if self.targets.as_ref().is_none_or(|t| t.0 != size) {
            let tex = |format, label| {
                device
                    .create_texture(&wgpu::TextureDescriptor {
                        label: Some(label),
                        size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
                        mip_level_count: 1,
                        sample_count: self.samples,
                        dimension: wgpu::TextureDimension::D2,
                        format,
                        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                        view_formats: &[],
                        texture_binding_view_dimension: None,
                    })
                    .create_view(&Default::default())
            };
            self.targets = Some((size, tex(self.format, "colour"), tex(DEPTH, "depth")));
        }
        let (_, colour, depth) = self.targets.as_ref().unwrap();
        let mut u = *u;
        let (shadow, rad) = sun_view(u.sun, self.bounds.0, self.bounds.1);
        u.shadow = shadow;
        u.sh = [1.0 / self.shadow_size as f32, self.shadow_offset * 2.0 * rad / self.shadow_size as f32, 0.0, 0.0];
        queue.write_buffer(&self.ubuf, 0, bytemuck::bytes_of(&u));
        let mut enc = device.create_command_encoder(&Default::default());
        if self.drawn_for != Some(u.sun) {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("shadow"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment { view: &self.shadow_view, depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }), stencil_ops: None }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.shadow_pipe);
            pass.set_bind_group(0, &self.shadow_bind, &[]);
            pass.set_vertex_buffer(0, self.vbuf.slice(..));
            pass.draw(0..self.count, 0..1);
            drop(pass);
            self.drawn_for = Some(u.sun);
        }
        {
            let multi = self.samples > 1;
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: if multi { colour } else { view },
                    depth_slice: None,
                    resolve_target: if multi { Some(view) } else { None },
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color { r: u.sky[0] as f64, g: u.sky[1] as f64, b: u.sky[2] as f64, a: 1.0 }), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment { view: depth, depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(0.0), store: wgpu::StoreOp::Discard }), stencil_ops: None }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.bind, &[]);
            pass.set_vertex_buffer(0, self.vbuf.slice(..));
            pass.draw(0..self.count, 0..1);
        }
        queue.submit([enc.finish()]);
    }
}

/// an adapter and device (for a window's surface, or none for files)
pub async fn device(instance: &wgpu::Instance, surface: Option<&wgpu::Surface<'_>>) -> anyhow::Result<(wgpu::Adapter, wgpu::Device, wgpu::Queue)> {
    let adapter = instance
        .request_adapter(&wgpu::RequestAdapterOptions { power_preference: wgpu::PowerPreference::HighPerformance, compatible_surface: surface, force_fallback_adapter: false, apply_limit_buckets: false })
        .await
        .map_err(|e| anyhow::anyhow!("no graphics adapter: {e}"))?;
    let (device, queue) = adapter
        .request_device(&wgpu::DeviceDescriptor { label: Some("mapview"), required_limits: adapter.limits(), ..Default::default() })
        .await
        .map_err(|e| anyhow::anyhow!("no graphics device: {e}"))?;
    Ok((adapter, device, queue))
}
