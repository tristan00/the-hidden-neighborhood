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
const BLOCK: usize = 64;
const BN: usize = N / BLOCK;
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

#[derive(Clone, Copy)]
struct Tri {
    a: Vec2,
    b: Vec2,
    d: Vec2,
    py: [f32; 3],
    inv_area: f32,
    thresh: f32,
    x0: usize,
    x1: usize,
    y0: usize,
    y1: usize,
    hue: u8,
    len: u8,
}

fn add_hue(hues: &mut Vec<Vec4>, c: [f32; 4]) -> u8 {
    let c = Vec4::from_array(c);
    if let Some(i) = hues.iter().position(|h| h.distance(c) < 0.004) {
        return i as u8;
    }
    if hues.len() < HUES {
        hues.push(c);
        return hues.len() as u8 - 1;
    }
    (0..HUES).min_by(|&a, &b| hues[a].distance(c).total_cmp(&hues[b].distance(c))).unwrap_or(0) as u8
}

#[allow(clippy::too_many_arguments)]
fn collect_geo(
    g: &Geo,
    solid: bool,
    map: &MapData,
    k: f32,
    block_min: &[f32],
    block_max: &[f32],
    band_rows: usize,
    num_bands: usize,
) -> (Vec<Vec4>, Vec<Vec<Tri>>) {
    let mut hues = Vec::new();
    let mut bands: Vec<Vec<Tri>> = (0..num_bands).map(|_| Vec::new()).collect();
    let clip = |v: f32| (v * k).clamp(0.0, (N - 1) as f32) as usize;
    let grass_kind = Surface::Grass as u8 as f32;
    let pad = if solid { 0.04 } else { 0.0 };
    let thresh = -0.001 - pad;
    let margin_k = 2.0 * (0.001 + pad);
    let has_terrain = !block_min.is_empty();
    for (p, c, kind) in g.faces() {
        let [a, b, d] = p.map(|v| Vec2::new(v.x, -v.z));
        let area = (b - a).perp_dot(d - a);
        if area.abs() < 1e-7 {
            continue;
        }
        let lo = a.min(b).min(d) - pad;
        let hi = a.max(b).max(d) + pad;
        if hi.x < 0.0 || hi.y < 0.0 || lo.x > map.width || lo.y > map.height {
            continue;
        }
        let (x0, x1) = (clip(lo.x), clip(hi.x));
        let (y0, y1) = (clip(lo.y), clip(hi.y));
        let tri_min_y = p[0].y.min(p[1].y).min(p[2].y);
        let tri_max_y = p[0].y.max(p[1].y).max(p[2].y);
        let y_margin = (tri_max_y - tri_min_y) * margin_k;
        let (terr_min, terr_max) = if has_terrain {
            let (bx0, bx1, by0, by1) = (x0 / BLOCK, x1 / BLOCK, y0 / BLOCK, y1 / BLOCK);
            if bx0 == bx1 && by0 == by1 {
                let bi = by0 * BN + bx0;
                (block_min[bi], block_max[bi])
            } else {
                let (mut lo_h, mut hi_h) = (f32::INFINITY, f32::NEG_INFINITY);
                for by in by0..=by1 {
                    let row = by * BN;
                    for bx in bx0..=bx1 {
                        lo_h = lo_h.min(block_min[row + bx]);
                        hi_h = hi_h.max(block_max[row + bx]);
                    }
                }
                (lo_h, hi_h)
            }
        } else {
            (0.0, 0.0)
        };
        if tri_max_y + y_margin < terr_min - 0.25 || tri_min_y - y_margin >= terr_max + 0.4 {
            continue;
        }
        let (hue, len) = if kind == grass_kind { (add_hue(&mut hues, c), 48) } else { (0, 0) };
        let tri = Tri { a, b, d, py: [p[0].y, p[1].y, p[2].y], inv_area: 1.0 / area, thresh, x0, x1, y0, y1, hue, len };
        for band in (y0 / band_rows)..=(y1 / band_rows) {
            bands[band].push(tri);
        }
    }
    (hues, bands)
}

struct Band<'a> {
    map: &'a MapData,
    k: f32,
    inv_k: f32,
    row0: usize,
    row1: usize,
    px: Vec<Cover>,
}

impl Band<'_> {
    fn overlaps_y(&self, lo_y: f32, hi_y: f32) -> bool {
        if hi_y < 0.0 || lo_y > self.map.height {
            return false;
        }
        let clip = |v: f32| (v * self.k).clamp(0.0, (N - 1) as f32) as usize;
        clip(hi_y) >= self.row0 && clip(lo_y) < self.row1
    }

    fn each(&mut self, lo: Vec2, hi: Vec2, mut f: impl FnMut(MapVec2, &mut Cover)) {
        if hi.x < 0.0 || hi.y < 0.0 || lo.x > self.map.width || lo.y > self.map.height {
            return;
        }
        let clip = |v: f32| (v * self.k).clamp(0.0, (N - 1) as f32) as usize;
        let (y0, y1) = (clip(lo.y), clip(hi.y));
        if y1 < self.row0 || y0 >= self.row1 {
            return;
        }
        let (x0, x1) = (clip(lo.x), clip(hi.x));
        for y in y0.max(self.row0)..=y1.min(self.row1 - 1) {
            let qy = (y as f32 + 0.5) * self.inv_k;
            let row = (y - self.row0) * N;
            for x in x0..=x1 {
                f(MapVec2::new((x as f32 + 0.5) * self.inv_k, qy), &mut self.px[row + x]);
            }
        }
    }

    fn clear(&mut self, poly: &[MapVec2], lo: MapVec2, hi: MapVec2, pad: f32) {
        self.each(Vec2::new(lo.x - pad, lo.y - pad), Vec2::new(hi.x + pad, hi.y + pad), |q, c| {
            if c.len > 0 && (sim::map::point_in_polygon(q, poly) || sim::map::dist_to_boundary(poly, q) < pad) {
                c.len = 0;
            }
        });
    }

    fn ring(&mut self, p: MapVec2, clear: f32, reach: f32, len: u8) {
        let r = clear.max(reach);
        let (clear2, reach2) = (clear * clear, reach * reach);
        self.each(Vec2::new(p.x - r, p.y - r), Vec2::new(p.x + r, p.y + r), |q, c| {
            let (dx, dy) = (q.x - p.x, q.y - p.y);
            let d2 = dx * dx + dy * dy;
            if d2 < clear2 {
                c.len = 0;
            } else if c.len > 0 && d2 < reach2 {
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

fn raster_band(px: &mut [Cover], terr: &[f32], tris: &[Tri], remap: &[u8; HUES], row0: usize, row1: usize, inv_k: f32) {
    let has_terr = !terr.is_empty();
    for tri in tris {
        let hue = if tri.len > 0 { remap[tri.hue as usize] } else { 0 };
        let (e0, e1, e2) = (tri.d - tri.b, tri.a - tri.d, tri.b - tri.a);
        let (dw0, dw1, dw2) = (-e0.y * inv_k * tri.inv_area, -e1.y * inv_k * tri.inv_area, -e2.y * inv_k * tri.inv_area);
        let qx0 = (tri.x0 as f32 + 0.5) * inv_k;
        let span = tri.x1 - tri.x0;
        let py0 = tri.y0.max(row0);
        let py1 = tri.y1.min(row1 - 1);
        for py in py0..=py1 {
            let qy = (py as f32 + 0.5) * inv_k;
            let w0_0 = (e0.x * (qy - tri.b.y) - e0.y * (qx0 - tri.b.x)) * tri.inv_area;
            let w1_0 = (e1.x * (qy - tri.d.y) - e1.y * (qx0 - tri.d.x)) * tri.inv_area;
            let w2_0 = (e2.x * (qy - tri.a.y) - e2.y * (qx0 - tri.a.x)) * tri.inv_area;
            let (mut t_lo, mut t_hi, mut empty) = (0.0_f32, span as f32, false);
            for (base, slope) in [(w0_0, dw0), (w1_0, dw1), (w2_0, dw2)] {
                if slope > 1e-12 {
                    t_lo = t_lo.max((tri.thresh - base) / slope);
                } else if slope < -1e-12 {
                    t_hi = t_hi.min((tri.thresh - base) / slope);
                } else if base < tri.thresh {
                    empty = true;
                    break;
                }
            }
            if empty || t_lo > t_hi {
                continue;
            }
            let ix0 = (t_lo.floor().max(0.0) as usize).min(span);
            let ix1 = (t_hi.ceil().max(0.0) as usize).min(span);
            let row_off = (py - row0) * N + tri.x0;
            for dx in ix0..=ix1 {
                let df = dx as f32;
                let w0 = w0_0 + df * dw0;
                let w1 = w1_0 + df * dw1;
                let w2 = w2_0 + df * dw2;
                if w0 < tri.thresh || w1 < tri.thresh || w2 < tri.thresh {
                    continue;
                }
                let y = tri.py[0] * w0 + tri.py[1] * w1 + tri.py[2] * w2;
                let idx = row_off + dx;
                let th = if has_terr { terr[idx] } else { 0.0 };
                let off = y - th;
                if (-0.25..0.4).contains(&off) && y >= px[idx].y - 0.0005 {
                    px[idx] = Cover { y, hue, len: tri.len };
                }
            }
        }
    }
}

fn terrain_grid(map: &MapData, inv_k: f32) -> (Vec<f32>, Vec<f32>, Vec<f32>) {
    if map.terrain.is_none() {
        return (Vec::new(), Vec::new(), Vec::new());
    }
    let mut terr = vec![0.0_f32; N * N];
    let mut bmin = vec![f32::INFINITY; BN * BN];
    let mut bmax = vec![f32::NEG_INFINITY; BN * BN];
    let threads = std::thread::available_parallelism().map_or(1, |v| v.get()).min(BN);
    let band_blocks = BN.div_ceil(threads);
    std::thread::scope(|s| {
        for (bi, ((t_chunk, lo_chunk), hi_chunk)) in terr
            .chunks_mut(band_blocks * BLOCK * N)
            .zip(bmin.chunks_mut(band_blocks * BN))
            .zip(bmax.chunks_mut(band_blocks * BN))
            .enumerate()
        {
            let by0 = bi * band_blocks;
            s.spawn(move || {
                let nb = lo_chunk.len() / BN;
                for lby in 0..nb {
                    let by = by0 + lby;
                    for dy in 0..BLOCK {
                        let py = by * BLOCK + dy;
                        let qy = (py as f32 + 0.5) * inv_k;
                        let row = (lby * BLOCK + dy) * N;
                        for bx in 0..BN {
                            let mut lo = f32::INFINITY;
                            let mut hi = f32::NEG_INFINITY;
                            let x0 = bx * BLOCK;
                            for dx in 0..BLOCK {
                                let x = x0 + dx;
                                let h = map.terrain_height(MapVec2::new((x as f32 + 0.5) * inv_k, qy));
                                t_chunk[row + x] = h;
                                lo = lo.min(h);
                                hi = hi.max(h);
                            }
                            let bi = lby * BN + bx;
                            lo_chunk[bi] = lo_chunk[bi].min(lo);
                            hi_chunk[bi] = hi_chunk[bi].max(hi);
                        }
                    }
                }
            });
        }
    });
    (terr, bmin, bmax)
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
    let inv_k = 1.0 / k;
    let (terr, block_min, block_max) = terrain_grid(map, inv_k);
    let threads = std::thread::available_parallelism().map_or(1, |v| v.get()).min(BN);
    let band_rows = N.div_ceil(threads);
    let num_bands = N.div_ceil(band_rows);
    let mut sources: Vec<(&Geo, bool)> = Vec::with_capacity(1 + world.chunks.len() * 3);
    if !world.ground.is_empty() {
        sources.push((&world.ground, false));
    }
    for l in world.chunks.values() {
        if !l.flat.is_empty() {
            sources.push((&l.flat, false));
        }
    }
    for l in world.chunks.values() {
        if !l.water.is_empty() {
            sources.push((&l.water, true));
        }
        if !l.solid.is_empty() {
            sources.push((&l.solid, true));
        }
    }
    let mut order: Vec<usize> = (0..sources.len()).collect();
    order.sort_by(|&a, &b| sources[b].0.triangles().cmp(&sources[a].0.triangles()));
    let next = std::sync::atomic::AtomicUsize::new(0);
    let workers = threads.min(sources.len().max(1));
    let mut collected: Vec<(usize, Vec<Vec4>, Vec<Vec<Tri>>)> = std::thread::scope(|s| {
        let jobs: Vec<_> = (0..workers)
            .map(|_| {
                let (sources, order, block_min, block_max, next) = (&sources, &order, &block_min, &block_max, &next);
                s.spawn(move || {
                    let mut mine = Vec::new();
                    while let Some(&si) = order.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
                        let (g, solid) = sources[si];
                        let (lh, lb) = collect_geo(g, solid, map, k, block_min, block_max, band_rows, num_bands);
                        mine.push((si, lh, lb));
                    }
                    mine
                })
            })
            .collect();
        jobs.into_iter().flat_map(|j| j.join().unwrap()).collect()
    });
    collected.sort_by_key(|p| p.0);
    let mut hue_list = Vec::new();
    let mut remaps: Vec<[u8; HUES]> = Vec::with_capacity(collected.len());
    let mut tri_parts: Vec<Vec<Vec<Tri>>> = Vec::with_capacity(collected.len());
    for (_, lh, lb) in collected {
        let mut r = [0u8; HUES];
        for (i, c) in lh.into_iter().enumerate() {
            r[i] = add_hue(&mut hue_list, c.to_array());
        }
        remaps.push(r);
        tri_parts.push(lb);
    }
    let fields: Vec<(&[MapVec2], MapVec2, MapVec2)> = map.areas.iter().filter(|a| a.kind == AreaKind::Field).map(|a| {
        let (lo, hi) = sim::map::bbox(&a.polygon);
        (a.polygon.as_slice(), lo, hi)
    }).collect();
    let lots: Vec<(&[MapVec2], MapVec2, MapVec2, u8)> = map.lots.iter().map(|lot| {
        let (lo, hi) = sim::map::bbox(&lot.outline);
        let len = 38 + (sim::map::vary(lo.x, hi.y, 77) % 5) as u8 * 11;
        (lot.outline.as_slice(), lo, hi, len)
    }).collect();
    let buildings: Vec<(&[MapVec2], MapVec2, MapVec2)> = map.buildings.iter().map(|b| {
        let (lo, hi) = sim::map::bbox(&b.footprint);
        (b.footprint.as_slice(), lo, hi)
    }).collect();
    let yards: Vec<(&[MapVec2], MapVec2, MapVec2)> = map.yard_objects.iter()
        .filter(|y| !matches!(y.kind, YardKind::Trampoline | YardKind::PlaySet | YardKind::Shrub | YardKind::Patio | YardKind::Driveway | YardKind::GardenBed))
        .map(|y| {
            let (lo, hi) = sim::map::bbox(&y.outline);
            (y.outline.as_slice(), lo, hi)
        })
        .collect();
    let fences: Vec<(&[MapVec2], f32, f32, bool)> = map.fences.iter().map(|f| {
        let (lo, hi) = sim::map::bbox(&f.points);
        (f.points.as_slice(), lo.y, hi.y, f.material == sim::map::FenceMaterial::Hedge)
    }).collect();
    let drains: Vec<([MapVec2; 4], MapVec2, MapVec2)> = map.drain_nodes.iter().filter_map(|n| {
        let (c, u, hl, hw, _) = n.excavation_box(map)?;
        let r = u.perp();
        let rect = [c - u * hl - r * hw, c + u * hl - r * hw, c + u * hl + r * hw, c - u * hl + r * hw];
        let (lo, hi) = sim::map::bbox(&rect);
        Some((rect, lo, hi))
    }).collect();
    let underpasses: Vec<([MapVec2; 4], MapVec2, MapVec2)> = map.underpasses.iter().map(|u| {
        let (dir, _) = u.frame();
        let perp = dir.perp();
        let hw = u.half_width_m + 0.72;
        let rect = [u.a - perp * hw, u.b - perp * hw, u.b + perp * hw, u.a + perp * hw];
        let (lo, hi) = sim::map::bbox(&rect);
        (rect, lo, hi)
    }).collect();
    let has_terr = !terr.is_empty();
    let mut data = vec![0u8; N * N * 4];
    let wide = (map.width / TILE).ceil() as usize + 1;
    let tall = (map.height / TILE).ceil() as usize + 1;
    let mut grown = vec![false; wide * tall];
    let inv_tile = 1.0 / TILE;
    let local_grown: Vec<Vec<bool>> = std::thread::scope(|s| {
        let jobs: Vec<_> = data
            .chunks_mut(band_rows * N * 4)
            .enumerate()
            .map(|(bi, out_band)| {
                let row0 = bi * band_rows;
                let row1 = (row0 + band_rows).min(N);
                let terr_band: &[f32] = if has_terr { &terr[row0 * N..row1 * N] } else { &[] };
                let (tri_parts, remaps) = (&tri_parts, &remaps);
                let (fields, lots, buildings, yards, fences, drains, underpasses) = (&fields, &lots, &buildings, &yards, &fences, &drains, &underpasses);
                s.spawn(move || {
                    let mut band = Band { map, k, inv_k, row0, row1, px: vec![Cover { y: f32::MIN, hue: 0, len: 0 }; (row1 - row0) * N] };
                    for (part, remap) in tri_parts.iter().zip(remaps) {
                        if !part[bi].is_empty() {
                            raster_band(&mut band.px, terr_band, &part[bi], remap, row0, row1, inv_k);
                        }
                    }
                    for &(poly, lo, hi) in fields {
                        band.each(Vec2::new(lo.x, lo.y), Vec2::new(hi.x, hi.y), |q, c| {
                            if c.len > 0 && sim::map::point_in_polygon(q, poly) {
                                c.len = 130;
                            }
                        });
                    }
                    for &(poly, lo, hi, len) in lots {
                        band.each(Vec2::new(lo.x, lo.y), Vec2::new(hi.x, hi.y), |q, c| {
                            if c.len > 0 && c.len < 100 && sim::map::point_in_polygon(q, poly) {
                                c.len = len;
                            }
                        });
                    }
                    for &(poly, lo, hi) in buildings {
                        if band.overlaps_y(lo.y - 0.2, hi.y + 0.2) {
                            band.clear(poly, lo, hi, 0.06);
                            for i in 0..poly.len() {
                                band.line(poly[i], poly[(i + 1) % poly.len()], 0.06, 0.2, 105);
                            }
                        }
                    }
                    for &(poly, lo, hi) in yards {
                        band.clear(poly, lo, hi, 0.02);
                    }
                    for &(pts, lo_y, hi_y, hedge) in fences {
                        if band.overlaps_y(lo_y - 0.16, hi_y + 0.16) {
                            for seg in pts.windows(2) {
                                band.line(seg[0], seg[1], if hedge { 0.2 } else { 0.03 }, 0.16, 110);
                            }
                        }
                    }
                    for t in &map.trees {
                        let (p, r) = (map.props[t.prop as usize].pos, t.crown_radius_m * 0.55);
                        let r2 = r * r;
                        band.each(Vec2::new(p.x - r, p.y - r), Vec2::new(p.x + r, p.y + r), |q, c| {
                            let (dx, dy) = (q.x - p.x, q.y - p.y);
                            if (30..100).contains(&c.len) && dx * dx + dy * dy < r2 {
                                c.len = 30;
                            }
                        });
                    }
                    for p in &map.props {
                        match p.kind {
                            PropKind::Tree => band.ring(p.pos, 0.2, 0.55, 100),
                            PropKind::Hedge => {}
                            _ => band.ring(p.pos, 0.05, 0.3, 100),
                        }
                    }
                    for &(ref rect, lo, hi) in drains {
                        band.clear(rect, lo, hi, 0.08);
                    }
                    for &(ref rect, lo, hi) in underpasses {
                        band.clear(rect, lo, hi, 0.05);
                    }
                    let mut lg = vec![false; wide * tall];
                    for (local_row, (px_row, out_row)) in band.px.chunks(N).zip(out_band.chunks_mut(N * 4)).enumerate() {
                        let py = row0 + local_row;
                        let ty = (((py as f32 + 0.5) * inv_k) * inv_tile) as usize;
                        let t_off = local_row * N;
                        for x in 0..N {
                            let c = px_row[x];
                            let o = x * 4;
                            let off = if c.len > 0 {
                                let tx = (((x as f32 + 0.5) * inv_k) * inv_tile) as usize;
                                lg[ty * wide + tx] = true;
                                let th = if has_terr { terr_band[t_off + x] } else { 0.0 };
                                ((c.y - th).clamp(0.0, 0.5) * 510.0) as u8
                            } else {
                                0
                            };
                            out_row[o..o + 4].copy_from_slice(&[c.hue, c.len, off, 255]);
                        }
                    }
                    lg
                })
            })
            .collect();
        jobs.into_iter().map(|j| j.join().unwrap()).collect()
    });
    drop(tri_parts);
    for lg in local_grown {
        for (dst, src) in grown.iter_mut().zip(lg) {
            *dst |= src;
        }
    }
    let (ground, spacing, origin, w, h) = match &map.terrain {
        Some(t) => ((0..(t.width * t.height) as usize).map(|i| map.terrain_height(MapVec2::new(t.origin.x + (i % t.width as usize) as f32 * t.spacing_m, t.origin.y + (i / t.width as usize) as f32 * t.spacing_m))).collect(), t.spacing_m, t.origin, t.width as usize, t.height as usize),
        None => (vec![0.0f32; 4], map.width.max(map.height) * 2.0, area::Vec2::new(0.0, 0.0), 2, 2),
    };
    let heights = picture(w, h, ground.iter().flat_map(|v: &f32| v.to_le_bytes()).collect(), TextureFormat::R32Float);
    let mut hues = [Vec4::ZERO; HUES];
    hues[..hue_list.len()].copy_from_slice(&hue_list);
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
    println!("grass: {} tiles of {} grown, {} tints", grown.iter().filter(|g| **g).count(), grown.len(), hue_list.len());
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
