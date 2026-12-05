use bevy::asset::{embedded_asset, embedded_path, AssetPath, RenderAssetUsages};
use bevy::image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor};
use bevy::mesh::{AttributeQuantization, Indices, MeshAttributeCompressionFlags, MeshCompressionArgs, PrimitiveTopology};
use bevy::pbr::{ExtendedMaterial, MaterialExtension};
use bevy::prelude::*;
use bevy::render::render_resource::{AsBindGroup, TextureFormat};
use bevy::shader::ShaderRef;

use super::sprig::{self, Sprig};

#[derive(Clone, Copy)]
pub struct Card {
    pub at: Vec3,
    pub u: Vec3,
    pub v: Vec3,
    pub n: Vec3,
    pub sprig: Sprig,
    pub petal: u8,
    pub tint: Vec3,
    pub ao: f32,
    pub flex: f32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Lod {
    Always,
    Near,
    Mid,
    Far,
    Plot,
}

#[derive(Default, Clone)]
pub struct LeafGeo {
    pub pos: Vec<[f32; 3]>,
    norm: Vec<[f32; 3]>,
    col: Vec<[f32; 4]>,
    uv: Vec<[f32; 2]>,
    tag: Vec<[f32; 2]>,
    idx: Vec<u32>,
}

impl LeafGeo {
    pub fn is_empty(&self) -> bool {
        self.idx.is_empty()
    }

    pub fn triangles(&self) -> usize {
        self.idx.len() / 3
    }

    pub fn tris_since(&self, start: usize, wires: bool) -> impl Iterator<Item = [Vec3; 3]> + '_ {
        let kept = move |t: &&[u32]| t[0] as usize >= start && wires == (self.tag[t[0] as usize][0] % 64.0 == Sprig::Wire as u8 as f32);
        self.idx.chunks_exact(3).filter(kept).map(|t| [t[0], t[1], t[2]].map(|i| Vec3::from(self.pos[i as usize])))
    }

    pub fn mark(&self) -> usize {
        self.pos.len()
    }

    pub fn shift_from(&mut self, start: usize, h: impl Fn(Vec3) -> f32) {
        for p in &mut self.pos[start..] {
            p[1] += h(Vec3::from(*p));
        }
    }

    pub fn vertex(&mut self, p: Vec3, uv: [f32; 2], c: &Card, flex: f32, ao: f32) -> u32 {
        self.pos.push(p.to_array());
        self.norm.push(c.n.normalize_or(Vec3::Y).to_array());
        self.col.push([c.tint.x, c.tint.y, c.tint.z, ao]);
        self.uv.push(uv);
        self.tag.push([c.sprig as u8 as f32 + 64.0 * c.petal as f32, flex.clamp(0.0, 0.98)]);
        self.pos.len() as u32 - 1
    }

    pub fn faces(&mut self, v: [u32; 4]) {
        self.idx.extend([v[0], v[1], v[2], v[0], v[2], v[3]]);
    }

    pub fn card(&mut self, c: &Card, corner: [f32; 2], side: f32) {
        let v = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|(x, y): (f32, f32)| self.vertex(c.at + c.u * x + c.v * y, [corner[0] + side * (x * 0.5 + 0.5), corner[1] + side * (0.5 - y * 0.5)], c, c.flex, c.ao));
        self.faces(v);
    }

    pub fn standing(&mut self, c: &Card) {
        let v = [(-1.0, 0.0), (1.0, 0.0), (1.0, 1.0), (-1.0, 1.0)].map(|(x, y): (f32, f32)| self.vertex(c.at + c.u * x + c.v * y, [x * 0.5 + 0.5, 1.0 - y], c, c.flex * y, c.ao * (0.45 + 0.55 * y)));
        self.faces(v);
    }

    pub fn spray(&mut self, c: &Card, fold: f32, droop: f32) {
        let lift = c.u.cross(c.v).normalize_or(Vec3::Y) * c.u.length() * fold;
        let v = [(-1.0, 0.0), (0.0, 0.0), (1.0, 0.0), (-1.0, 1.0), (0.0, 1.0), (1.0, 1.0)].map(|(x, y): (f32, f32)| {
            let p = c.at + c.u * x + c.v * y + lift * (x.abs() - 0.5) - Vec3::Y * droop * y * c.v.length();
            self.vertex(p, [x * 0.5 + 0.5, 1.0 - y], c, c.flex * (0.6 + 0.4 * y), c.ao * (0.8 + 0.2 * y))
        });
        self.faces([v[0], v[1], v[4], v[3]]);
        self.faces([v[1], v[2], v[5], v[4]]);
    }

    pub fn puff(&mut self, c: &Card, size: f32) {
        let v = [(0.0, 1.0), (1.0, 1.0), (1.0, 0.0), (0.0, 0.0)].map(|(x, y): (f32, f32)| self.vertex(c.at, [x, y], c, c.flex, c.ao));
        for i in v {
            self.tag[i as usize][1] += (size * 50.0).round().max(1.0);
        }
        self.faces(v);
    }

    pub fn tube(&mut self, path: &[(Vec3, f32)], sides: usize, c: &Card, tile: f32, lumps: impl Fn(usize, f32) -> f32) {
        let base = self.pos.len() as u32;
        let around = (path[0].1 * std::f32::consts::TAU / tile).round().max(1.0);
        let mut along = 0.0;
        let mut side = Vec3::X;
        for (i, &(p, r)) in path.iter().enumerate() {
            let (a, b) = (path[i.saturating_sub(1)].0, path[(i + 1).min(path.len() - 1)].0);
            along += p.distance(a);
            let dir = (b - a).normalize_or(Vec3::Y);
            side = (side - dir * side.dot(dir)).normalize_or(dir.any_orthonormal_vector());
            let up = dir.cross(side);
            for k in 0..=sides {
                let t = k as f32 / sides as f32;
                let (s, co) = (t * std::f32::consts::TAU).sin_cos();
                let out = side * co + up * s;
                self.vertex(p + out * r * lumps(i, t % 1.0), [t * around, -along / tile], &Card { n: out, ..*c }, c.flex, c.ao);
            }
        }
        let w = sides as u32 + 1;
        for i in 0..path.len() as u32 - 1 {
            for k in 0..sides as u32 {
                let a = base + i * w + k;
                self.faces([a, a + 1, a + w + 1, a + w]);
            }
        }
    }

    pub fn soil(&mut self, start: usize, foot: f32, reach: f32, tint: Vec3) {
        for (p, c) in self.pos[start..].iter().zip(&mut self.col[start..]) {
            let k = (-(p[1] - foot).max(0.0) / reach).exp();
            for (c, t) in c.iter_mut().zip(tint.to_array()) {
                *c *= 1.0 + (t - 1.0) * k;
            }
        }
    }

    pub fn ribbon(&mut self, c: &Card, rows: &[(Vec3, Vec3)], sag: f32) {
        let base = self.pos.len() as u32;
        for (i, (mid, half)) in rows.iter().enumerate() {
            let t = i as f32 / (rows.len() - 1) as f32;
            for x in [-1.0f32, 0.0, 1.0] {
                self.vertex(*mid + *half * x + Vec3::Y * half.length() * sag * (1.0 - x.abs()), [x * 0.5 + 0.5, 1.0 - t], c, c.flex * t, c.ao);
            }
        }
        for i in 0..rows.len() as u32 - 1 {
            for j in 0..2 {
                let a = base + i * 3 + j;
                self.faces([a, a + 1, a + 4, a + 3]);
            }
        }
    }

    pub fn plant(&mut self, other: &LeafGeo, pose: &Transform, tone: Vec3) {
        let base = self.pos.len() as u32;
        let grow = pose.scale.element_product().cbrt();
        self.pos.extend(other.pos.iter().map(|p| pose.transform_point(Vec3::from(*p)).to_array()));
        self.norm.extend(other.norm.iter().map(|n| (pose.rotation * Vec3::from(*n)).to_array()));
        self.col.extend(other.col.iter().map(|c| [c[0] * tone.x, c[1] * tone.y, c[2] * tone.z, c[3]]));
        self.uv.extend_from_slice(&other.uv);
        self.tag.extend(other.tag.iter().map(|t| [t[0], t[1].fract() + (t[1].trunc() * grow).round()]));
        self.idx.extend(other.idx.iter().map(|i| i + base));
    }

    pub fn append(&mut self, other: &LeafGeo, pose: &Transform) {
        self.plant(other, pose, Vec3::ONE);
    }

    pub fn into_mesh(self) -> Mesh {
        self.into_lod(Lod::Always)
    }

    pub fn into_lod(self, lod: Lod) -> Mesh {
        let code = 512.0 * lod as u8 as f32;
        let mut mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
            .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, self.pos)
            .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, self.norm)
            .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, self.col.into_iter().map(|c| [c[0].sqrt(), c[1].sqrt(), c[2].sqrt(), c[3]].map(|v| v.min(1.0))).collect::<Vec<_>>())
            .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, self.uv)
            .with_inserted_attribute(Mesh::ATTRIBUTE_UV_1, self.tag.into_iter().map(|t| [t[0] + code, t[1]]).collect::<Vec<_>>())
            .with_inserted_indices(Indices::U32(self.idx));
        let tight = MeshAttributeCompressionFlags::COMPRESS_NORMAL | MeshAttributeCompressionFlags::COMPRESS_UV0 | MeshAttributeCompressionFlags::COMPRESS_UV1;
        mesh.compress_mesh(&MeshCompressionArgs { compress_indices: true, quantize_attributes: vec![(Mesh::ATTRIBUTE_COLOR.id, AttributeQuantization::Unorm8)].into(), compress_attributes: tight }).expect("a leaf mesh");
        mesh
    }
}

#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
pub struct LeafExt {
    #[uniform(100)]
    pub wind: Vec4,
    #[texture(101, dimension = "2d_array")]
    #[sampler(102)]
    pub tone: Handle<Image>,
    #[texture(103, dimension = "2d_array")]
    pub detail: Handle<Image>,
    #[uniform(104)]
    pub reach: Vec4,
}

impl MaterialExtension for LeafExt {
    fn vertex_shader() -> ShaderRef {
        ShaderRef::Path(AssetPath::from_path_buf(embedded_path!("leaf.wesl")).with_source("embedded"))
    }

    fn fragment_shader() -> ShaderRef {
        Self::vertex_shader()
    }

    fn prepass_vertex_shader() -> ShaderRef {
        Self::vertex_shader()
    }

    fn prepass_fragment_shader() -> ShaderRef {
        Self::vertex_shader()
    }
}

pub type LeafMaterial = ExtendedMaterial<StandardMaterial, LeafExt>;

#[derive(Resource)]
pub struct LeafMat(pub Handle<LeafMaterial>);

pub struct LeafPlugin;

impl Plugin for LeafPlugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "leaf.wesl");
        app.add_plugins(MaterialPlugin::<LeafMaterial>::default())
            .init_resource::<LeafMat>()
            .add_systems(Update, super::tend.run_if(in_state(crate::screen::AppPhase::World)).run_if(resource_exists::<super::Grove>).run_if(resource_exists::<super::TendState>));
    }
}

pub fn painted() -> &'static (Vec<u8>, Vec<u8>) {
    static PAINTED: std::sync::OnceLock<(Vec<u8>, Vec<u8>)> = std::sync::OnceLock::new();
    PAINTED.get_or_init(sprig::painted)
}

impl FromWorld for LeafMat {
    fn from_world(world: &mut World) -> LeafMat {
        let (tone, detail) = painted().clone();
        let wrap = ImageSampler::Descriptor(ImageSamplerDescriptor { address_mode_u: ImageAddressMode::Repeat, address_mode_v: ImageAddressMode::Repeat, mag_filter: ImageFilterMode::Linear, min_filter: ImageFilterMode::Linear, mipmap_filter: ImageFilterMode::Linear, anisotropy_clamp: 8, ..default() });
        let mut images = world.resource_mut::<Assets<Image>>();
        let mut add = |n, data, format| {
            let mut im = crate::tex::array(n, data, sprig::COUNT, format);
            im.sampler = wrap.clone();
            images.add(im)
        };
        let extension = LeafExt { wind: Vec4::new(0.8, 0.6, 1.0, 0.0), tone: add(sprig::N, tone, TextureFormat::Rgba8UnormSrgb), detail: add(sprig::N / 2, detail, TextureFormat::Rgba8Unorm), reach: Vec4::ZERO };
        let base = StandardMaterial { alpha_mode: AlphaMode::Mask(0.5), cull_mode: None, double_sided: true, reflectance: 0.35, diffuse_transmission: 0.24, ..default() };
        LeafMat(world.resource_mut::<Assets<LeafMaterial>>().add(ExtendedMaterial { base, extension }))
    }
}
