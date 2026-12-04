use std::collections::HashMap;

use bevy::asset::{embedded_asset, embedded_path, AssetPath, RenderAssetUsages};
use bevy::image::ImageSampler;
use bevy::light::NotShadowCaster;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::pbr::{ExtendedMaterial, MaterialExtension};
use bevy::prelude::*;
use bevy::render::render_resource::{AsBindGroup, Extent3d, TextureDimension, TextureFormat};
use bevy::shader::ShaderRef;
use sim::map::{AreaKind, MapData, PropKind, Vec2 as MapVec2, YardKind};

use crate::camera::FollowCamera;
use crate::geom::Geo;
use crate::sandbox::SandboxPlayer;
use crate::surface::Surface;
use crate::tex::canvas::Rng;
use crate::world_mesh::StaticWorld;

const N: usize = 4096;
const TILE: f32 = 4.0;
const HUES: usize = 64;
const RINGS: [Ring; 3] = [Ring { from: 0.0, to: 11.0, tile: 4, blades: 25000, rows: 3 }, Ring { from: 5.0, to: 26.0, tile: 8, blades: 20000, rows: 2 }, Ring { from: 15.0, to: 80.0, tile: 24, blades: 26000, rows: 1 }];

struct Ring {
    from: f32,
    to: f32,
    tile: i32,
    blades: usize,
    rows: usize,
}

#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
pub struct GrassExt {
    #[uniform(100)]
    place: Vec4,
    #[uniform(101)]
    ground: Vec4,
    #[uniform(102)]
    player: Vec4,
    #[uniform(103)]
    hues: [Vec4; HUES],
    #[texture(104, visibility(vertex, fragment))]
    lawn: Handle<Image>,
    #[texture(105, sample_type = "float", filterable = false, visibility(vertex, fragment))]
    height: Handle<Image>,
    #[uniform(106)]
    pub drain_cut: Vec4,
}

impl MaterialExtension for GrassExt {
    fn vertex_shader() -> ShaderRef {
        ShaderRef::Path(AssetPath::from_path_buf(embedded_path!("grass.wesl")).with_source("embedded"))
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

pub type GrassMaterial = ExtendedMaterial<StandardMaterial, GrassExt>;

#[derive(Resource)]
pub(crate) struct Meadow {
    blades: [Handle<Mesh>; 3],
    pub mat: Handle<GrassMaterial>,
    grown: Vec<bool>,
    wide: usize,
    ground: Vec<f32>,
    tiles: HashMap<(usize, i32, i32), Entity>,
    at: Vec3,
}

pub struct GrassPlugin;

impl Plugin for GrassPlugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "grass.wesl");
        app.add_plugins(MaterialPlugin::<GrassMaterial>::default())
            .add_systems(Update, (grow, tread).run_if(in_state(crate::screen::AppPhase::World)).run_if(resource_exists::<Meadow>));
    }
}

#[derive(Clone, Copy)]
struct Cover {
    y: f32,
    hue: u8,
    len: u8,
}

struct Field<'a> {
    map: &'a MapData,
    k: f32,
    px: Vec<Cover>,
    hues: Vec<Vec4>,
}

impl Field<'_> {
    fn each(&mut self, lo: Vec2, hi: Vec2, mut f: impl FnMut(MapVec2, &mut Cover)) {
        let clip = |v: f32| (v * self.k).clamp(0.0, (N - 1) as f32) as usize;
        if hi.x < 0.0 || hi.y < 0.0 || lo.x > self.map.width || lo.y > self.map.height {
            return;
        }
        for y in clip(lo.y)..=clip(hi.y) {
            for x in clip(lo.x)..=clip(hi.x) {
                f(MapVec2::new((x as f32 + 0.5) / self.k, (y as f32 + 0.5) / self.k), &mut self.px[y * N + x]);
            }
        }
    }

    fn hue(&mut self, c: [f32; 4]) -> u8 {
        let c = Vec4::from_array(c);
        if let Some(i) = self.hues.iter().position(|h| h.distance(c) < 0.004) {
            return i as u8;
        }
        if self.hues.len() < HUES {
            self.hues.push(c);
            return self.hues.len() as u8 - 1;
        }
        (0..HUES).min_by(|&a, &b| self.hues[a].distance(c).total_cmp(&self.hues[b].distance(c))).unwrap_or(0) as u8
    }

    fn lay(&mut self, g: &Geo, solid: bool) {
        let map = self.map;
        for (p, c, kind) in g.faces() {
            let [a, b, d] = p.map(|v| Vec2::new(v.x, -v.z));
            let area = (b - a).perp_dot(d - a);
            if area.abs() < 1e-7 {
                continue;
            }
            let hue = if kind == Surface::Grass as u8 as f32 { Some(self.hue(c)) } else { None };
            let pad = if solid { 0.04 } else { 0.0 };
            self.each(a.min(b).min(d) - pad, a.max(b).max(d) + pad, |q, cover| {
                let q2 = Vec2::new(q.x, q.y);
                let w = [(d - b).perp_dot(q2 - b) / area, (a - d).perp_dot(q2 - d) / area, (b - a).perp_dot(q2 - a) / area];
                if w.iter().any(|w| *w < -0.001 - pad) {
                    return;
                }
                let y = p[0].y * w[0] + p[1].y * w[1] + p[2].y * w[2];
                let off = y - map.terrain_height(q);
                if (-0.25..0.4).contains(&off) && y >= cover.y - 0.0005 {
                    *cover = Cover { y, hue: hue.unwrap_or(0), len: if hue.is_some() { 48 } else { 0 } };
                }
            });
        }
    }

    fn clear(&mut self, poly: &[MapVec2], pad: f32) {
        let (lo, hi) = sim::map::bbox(poly);
        self.each(Vec2::new(lo.x - pad, lo.y - pad), Vec2::new(hi.x + pad, hi.y + pad), |q, c| {
            if c.len > 0 && (sim::map::point_in_polygon(q, poly) || sim::map::dist_to_boundary(poly, q) < pad) {
                c.len = 0;
            }
        });
    }

    fn ring(&mut self, p: MapVec2, clear: f32, reach: f32, len: u8) {
        let r = clear.max(reach);
        self.each(Vec2::new(p.x - r, p.y - r), Vec2::new(p.x + r, p.y + r), |q, c| {
            let d = (q.x - p.x).hypot(q.y - p.y);
            if d < clear {
                c.len = 0;
            } else if c.len > 0 && d < reach {
                c.len = c.len.max(len);
            }
        });
    }

    fn line(&mut self, a: MapVec2, b: MapVec2, clear: f32, reach: f32, len: u8) {
        self.each(Vec2::new(a.x.min(b.x) - reach, a.y.min(b.y) - reach), Vec2::new(a.x.max(b.x) + reach, a.y.max(b.y) + reach), |q, c| {
            let d = sim::map::dist_seg(q, a, b);
            if d < clear {
                c.len = 0;
            } else if c.len > 0 && d < reach {
                c.len = c.len.max(len);
            }
        });
    }
}

fn blades(ring: usize) -> Mesh {
    let Ring { tile, blades: count, rows, .. } = RINGS[ring];
    let (size, code) = (tile as f32, ring as f32 * 2.0);
    let mut r = Rng(count as u32);
    let side = (count as f32).sqrt().ceil() as usize;
    let (mut pos, mut uv, mut tag, mut idx) = (Vec::new(), Vec::new(), Vec::new(), Vec::<u32>::new());
    for i in 0..count {
        let (cx, cz) = ((i * 7919 % (side * side)) % side, (i * 7919 % (side * side)) / side);
        let at = [(cx as f32 + r.f()) / side as f32 * size, r.within(-2.5, 2.5), (cz as f32 + r.f()) / side as f32 * -size];
        let t = [r.f(), r.f()];
        let base = pos.len() as u32;
        for j in 0..rows {
            for s in [-1.0f32, 1.0] {
                pos.push(at);
                uv.push([s, code + j as f32 / rows as f32]);
                tag.push(t);
            }
        }
        pos.push(at);
        uv.push([0.0, code + 1.0]);
        tag.push(t);
        for j in 0..rows as u32 {
            let a = base + j * 2;
            if j + 1 < rows as u32 {
                idx.extend([a, a + 1, a + 3, a, a + 3, a + 2]);
            } else {
                idx.extend([a, a + 1, a + 2]);
            }
        }
    }
    for i in 0..[1300, 1100, 0][ring] {
        let at = [r.f() * size, r.within(-2.5, 2.5), -r.f() * size];
        let kind = match i % 12 { 0 | 1 => 2.0, 2 => 3.0, _ => 4.0 };
        let t = [kind + r.f() * 0.98, r.f()];
        let (base, rim) = (pos.len() as u32, if kind == 4.0 { 6 } else { 14 });
        for k in 0..=rim {
            let a = k as f32 / rim as f32 * std::f32::consts::TAU;
            let reach = if k == rim { 0.0 } else if k % 2 == 0 { 1.0 } else if kind == 4.0 { 0.35 } else { 0.78 };
            pos.push(at);
            uv.push([a.cos() * reach, a.sin() * reach]);
            tag.push(t);
        }
        for k in 0..rim {
            idx.extend([base + rim, base + k, base + (k + 1) % rim]);
        }
    }
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0.0, 1.0, 0.0]; pos.len()])
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, pos)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uv)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_1, tag)
        .with_inserted_indices(Indices::U32(idx))
}

fn picture(w: usize, h: usize, data: Vec<u8>, format: TextureFormat) -> Image {
    let mut im = Image::new(Extent3d { width: w as u32, height: h as u32, depth_or_array_layers: 1 }, TextureDimension::D2, data, format, RenderAssetUsages::RENDER_WORLD);
    im.sampler = ImageSampler::nearest();
    im
}

pub struct Sown {
    extension: GrassExt,
    lawn: Image,
    height: Image,
    grown: Vec<bool>,
    wide: usize,
    ground: Vec<f32>,
}

pub fn sow(map: &MapData, world: &StaticWorld) -> Option<Sown> {
    let season = crate::season::now();
    if season.snow > 0.5 {
        return None;
    }
    let k = N as f32 / map.width.max(map.height);
    let mut f = Field { map, k, px: vec![Cover { y: f32::MIN, hue: 0, len: 0 }; N * N], hues: Vec::new() };
    f.lay(&world.ground, false);
    for l in world.chunks.values() {
        f.lay(&l.flat, false);
    }
    for l in world.chunks.values() {
        f.lay(&l.water, true);
        f.lay(&l.solid, true);
    }
    for a in map.areas.iter().filter(|a| a.kind == AreaKind::Field) {
        let (lo, hi) = sim::map::bbox(&a.polygon);
        f.each(Vec2::new(lo.x, lo.y), Vec2::new(hi.x, hi.y), |q, c| {
            if c.len > 0 && sim::map::point_in_polygon(q, &a.polygon) {
                c.len = 130;
            }
        });
    }
    for lot in &map.lots {
        let (lo, hi) = sim::map::bbox(&lot.outline);
        let len = 38 + (sim::map::vary(lo.x, hi.y, 77) % 5) as u8 * 11;
        f.each(Vec2::new(lo.x, lo.y), Vec2::new(hi.x, hi.y), |q, c| {
            if c.len > 0 && c.len < 100 && sim::map::point_in_polygon(q, &lot.outline) {
                c.len = len;
            }
        });
    }
    for b in &map.buildings {
        f.clear(&b.footprint, 0.06);
        for i in 0..b.footprint.len() {
            f.line(b.footprint[i], b.footprint[(i + 1) % b.footprint.len()], 0.06, 0.2, 105);
        }
    }
    for y in map.yard_objects.iter().filter(|y| !matches!(y.kind, YardKind::Trampoline | YardKind::PlaySet | YardKind::Shrub | YardKind::Patio | YardKind::Driveway | YardKind::GardenBed)) {
        f.clear(&y.outline, 0.02);
    }
    for fence in &map.fences {
        let hedge = fence.material == sim::map::FenceMaterial::Hedge;
        for s in fence.points.windows(2) {
            f.line(s[0], s[1], if hedge { 0.2 } else { 0.03 }, 0.16, 110);
        }
    }
    for t in &map.trees {
        let (p, r) = (map.props[t.prop as usize].pos, t.crown_radius_m * 0.55);
        f.each(Vec2::new(p.x - r, p.y - r), Vec2::new(p.x + r, p.y + r), |q, c| {
            if (30..100).contains(&c.len) && (q.x - p.x).hypot(q.y - p.y) < r {
                c.len = 30;
            }
        });
    }
    for p in &map.props {
        match p.kind {
            PropKind::Tree => f.ring(p.pos, 0.2, 0.55, 100),
            PropKind::Hedge => {}
            _ => f.ring(p.pos, 0.05, 0.3, 100),
        }
    }
    for n in &map.drain_nodes {
        if let Some((c, u, hl, hw, _)) = n.excavation_box(map) {
            let r = u.perp();
            let rect = [c - u * hl - r * hw, c + u * hl - r * hw, c + u * hl + r * hw, c - u * hl + r * hw];
            f.clear(&rect, 0.08);
        }
    }
    for u in &map.underpasses {
        let (dir, _) = u.frame();
        let perp = dir.perp();
        let hw = u.half_width_m + 0.72;
        let rect = [u.a - perp * hw, u.b - perp * hw, u.b + perp * hw, u.a + perp * hw];
        f.clear(&rect, 0.05);
    }
    let mut data = Vec::with_capacity(N * N * 4);
    let wide = (map.width / TILE).ceil() as usize + 1;
    let tall = (map.height / TILE).ceil() as usize + 1;
    let mut grown = vec![false; wide * tall];
    for (i, c) in f.px.iter().enumerate() {
        let q = MapVec2::new(((i % N) as f32 + 0.5) / k, ((i / N) as f32 + 0.5) / k);
        if c.len > 0 {
            grown[(q.y / TILE) as usize * wide + (q.x / TILE) as usize] = true;
        }
        let off = if c.len > 0 { c.y - map.terrain_height(q) } else { 0.0 };
        data.extend([c.hue, c.len, (off.clamp(0.0, 0.5) * 510.0) as u8, 255]);
    }
    let (ground, spacing, origin, w, h) = match &map.terrain {
        Some(t) => ((0..(t.width * t.height) as usize).map(|i| map.terrain_height(MapVec2::new(t.origin.x + (i % t.width as usize) as f32 * t.spacing_m, t.origin.y + (i / t.width as usize) as f32 * t.spacing_m))).collect(), t.spacing_m, t.origin, t.width as usize, t.height as usize),
        None => (vec![0.0f32; 4], map.width.max(map.height) * 2.0, area::Vec2::new(0.0, 0.0), 2, 2),
    };
    let heights = picture(w, h, ground.iter().flat_map(|v: &f32| v.to_le_bytes()).collect(), TextureFormat::R32Float);
    let mut hues = [Vec4::ZERO; HUES];
    hues[..f.hues.len()].copy_from_slice(&f.hues);
    let extension = GrassExt {
        place: Vec4::new(k, map.width, map.height, (season.leaves - season.autumn - season.dormant).clamp(0.0, 1.0)),
        ground: Vec4::new(origin.x, origin.y, spacing, 0.0),
        player: Vec4::splat(-1e4),
        hues,
        lawn: Handle::default(),
        height: Handle::default(),
        drain_cut: Vec4::ZERO,
    };
    let centres = (0..wide * tall).map(|i| map.terrain_height(MapVec2::new(((i % wide) as f32 + 0.5) * TILE, ((i / wide) as f32 + 0.5) * TILE))).collect();
    println!("grass: {} tiles of {} grown, {} tints", grown.iter().filter(|g| **g).count(), grown.len(), f.hues.len());
    Some(Sown { extension, lawn: picture(N, N, data, TextureFormat::Rgba8Unorm), height: heights, grown, wide, ground: centres })
}

pub fn spawn(commands: &mut Commands, meshes: &mut Assets<Mesh>, images: &mut Assets<Image>, mats: &mut Assets<GrassMaterial>, sown: Sown) {
    let Sown { mut extension, lawn, height, grown, wide, ground } = sown;
    (extension.lawn, extension.height) = (images.add(lawn), images.add(height));
    let base = StandardMaterial { cull_mode: None, double_sided: true, perceptual_roughness: 0.7, reflectance: 0.25, diffuse_transmission: 0.35, ..default() };
    commands.insert_resource(Meadow { blades: [0, 1, 2].map(|k| meshes.add(blades(k))), mat: mats.add(ExtendedMaterial { base, extension }), grown, wide, ground, tiles: HashMap::new(), at: Vec3::MAX });
}

fn grow(mut commands: Commands, mut m: ResMut<Meadow>, cam: Query<&GlobalTransform, With<FollowCamera>>) {
    let Ok(cam) = cam.single() else { return };
    let p = cam.translation();
    if m.at.distance(p) < 1.0 {
        return;
    }
    m.at = p;
    let rows = (m.grown.len() / m.wide) as i32;
    let mut tiles = std::mem::take(&mut m.tiles);
    let off = |r: usize, x: i32, y: i32| {
        let size = RINGS[r].tile as f32;
        let d = Vec2::new(p.x, -p.z) - Vec2::new(x as f32 + 0.5, y as f32 + 0.5) * size;
        ((d.abs() - size * 0.5).max(Vec2::ZERO).length(), (d.abs() + size * 0.5).length())
    };
    tiles.retain(|&(r, x, y), e| {
        let (near, far) = off(r, x, y);
        let keep = near < RINGS[r].to + 2.0 && far > RINGS[r].from - 2.0;
        if !keep {
            commands.entity(*e).despawn();
        }
        keep
    });
    for (r, ring) in RINGS.iter().enumerate() {
        let (size, span) = (ring.tile as f32, ring.tile / TILE as i32);
        let (cx, cy) = ((p.x / size).floor() as i32, (-p.z / size).floor() as i32);
        let reach = (ring.to / size) as i32 + 1;
        for (x, y) in (cy - reach..=cy + reach).flat_map(|y| (cx - reach..=cx + reach).map(move |x| (x, y))) {
            let (near, far) = off(r, x, y);
            if near > ring.to || far < ring.from || tiles.contains_key(&(r, x, y)) {
                continue;
            }
            let plots = (y * span..(y + 1) * span).flat_map(|v| (x * span..(x + 1) * span).map(move |u| (u, v))).filter(|&(u, v)| u >= 0 && v >= 0 && (u as usize) < m.wide && v < rows).map(|(u, v)| v as usize * m.wide + u as usize);
            let Some(i) = plots.filter(|i| m.grown[*i]).last() else { continue };
            let at = Vec3::new(x as f32 * size, m.ground[i], -(y as f32) * size);
            tiles.insert((r, x, y), commands.spawn((Mesh3d(m.blades[r].clone()), MeshMaterial3d(m.mat.clone()), Transform::from_translation(at), NotShadowCaster)).id());
        }
    }
    m.tiles = tiles;
}

fn tread(m: Res<Meadow>, mut mats: ResMut<Assets<GrassMaterial>>, player: Query<&Transform, With<SandboxPlayer>>) {
    let Ok(p) = player.single() else { return };
    let at = p.translation.extend(0.3);
    if mats.get(&m.mat).is_some_and(|g| g.extension.player.distance(at) > 0.01) {
        if let Some(mut g) = mats.get_mut(&m.mat) {
            g.extension.player = at;
        }
    }
}
