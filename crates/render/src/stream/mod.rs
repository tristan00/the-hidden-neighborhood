//! The map in the engine: the pieces the area crates return, cut into square chunks
//! (defs/render/stream.toml), each chunk's triangles of one material row drawn as one mesh placed at
//! the chunk's centre (vertices near their origin keep f32 precision across the map). In the window
//! each chunk also has simplified tiers drawn by distance; offline frames draw full detail only.

pub mod interiors;
pub mod lod;
mod pack;
pub mod stats;

use crate::camera::to_bevy;
use crate::defs::Defs;
use crate::light::occlusion;
use crate::material::Table;
use anyhow::Result;
use bevy::camera::visibility::VisibilityRange;
use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use map::schema::Map;
use render_kit::{Grid, Mesh as Tris, Piece};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Tier {
    pub from: f64,
    pub cell: f64,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct StreamDef {
    pub chunk: f64,
    pub fade: f64,
    pub tiers: Vec<Tier>,
    pub draw_call_budget: usize,
    /// prop kinds drawn only when the render's weather is wet (puddles)
    pub wet_only: Vec<String>,
    pub percentile: f64,
    pub clip_luma: f64,
    pub luma: [f64; 3],
}

/// whether chunks get distance tiers (the window) or not (offline frames)
#[derive(Resource, Clone, Copy)]
pub struct Detail {
    pub tiers: bool,
}

/// everything the area crates draw for a map (the grass dry in the map's dry months, the walls
/// weathered to the render's year) and its game layer's dens where it has one, each piece's key
/// checked against the table
/// (`live`: the play layer draws the game's things in their state, so their props are left out
/// here)
/// (`trees`: the trees too; the window leaves them to flora, which streams them by detail)
/// (`wet`: the weather is wet, so the wet-only props, puddles, are drawn)
pub struct Draw {
    pub season: render_plants::Season,
    pub dry: bool,
    pub wet: bool,
    pub year: i64,
    pub live: bool,
    pub trees: bool,
}

pub fn pieces(map: &Map, game: Option<&map::game::GameLayer>, defs: &Defs, w: &Draw) -> Result<Vec<Piece>> {
    let Draw { season, dry, wet, year, live, trees } = *w;
    let ground = map.terrain.as_ref().map(|t| Grid { cell: t.cell, x0: t.x0, y0: t.y0, nx: t.nx, ny: t.ny, z: std::sync::Arc::from(t.z.as_slice()) });
    let g = ground.as_ref();
    let mut skip: std::collections::BTreeSet<usize> = game.filter(|_| live).map(|l| l.things.iter().filter_map(|t| render_things::prop_of(&t.from)).collect()).unwrap_or_default();
    if !wet {
        skip.extend(map.props.iter().enumerate().filter(|(_, p)| defs.stream.wet_only.contains(&p.kind)).map(|(i, _)| i));
    }
    let skip_ref = &skip;
    let (ground_res, buildings_res, plants_res, things_res, game_res) = std::thread::scope(|s| {
        let tg = s.spawn(move || render_ground::pieces_in(map, g, dry));
        let tb = s.spawn(move || if live { render_buildings::exterior_pieces_in(map, g, Some(year)) } else { render_buildings::pieces_in(map, g, Some(year)) });
        let tp = s.spawn(move || if trees { render_plants::pieces_in_season(map, g, season) } else { render_plants::shrub_pieces(map, g, season) });
        let tt = s.spawn(move || render_things::pieces_except(map, g, skip_ref));
        let tgm = game.map(|game| s.spawn(move || render_things::game_pieces(game, g)));
        (
            tg.join().expect("render_ground thread panicked"),
            tb.join().expect("render_buildings thread panicked"),
            tp.join().expect("render_plants thread panicked"),
            tt.join().expect("render_things thread panicked"),
            tgm.map(|h| h.join().expect("game_pieces thread panicked")),
        )
    });
    let mut all = ground_res?;
    all.extend(buildings_res?);
    all.extend(plants_res?);
    all.extend(things_res?);
    if let Some(res) = game_res {
        all.extend(res?);
    }
    for p in &all {
        defs.materials.row(&p.material)?;
    }
    Ok(all)
}

/// the half diagonal of the box holding every piece: the farthest anything can be seen
pub fn reach(pieces: &[Piece]) -> f64 {
    let (lo, hi) = pieces
        .iter()
        .filter_map(|p| p.mesh.bounds())
        .filter(|(a, b)| a.iter().all(|v| v.is_finite()) && b.iter().all(|v| v.is_finite()))
        .fold(([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]), |(lo, hi), (a, b)| {
            ([lo[0].min(a[0] as f64), lo[1].min(a[1] as f64), lo[2].min(a[2] as f64)], [hi[0].max(b[0] as f64), hi[1].max(b[1] as f64), hi[2].max(b[2] as f64)])
        });
    if !lo[0].is_finite() || !hi[0].is_finite() {
        return 1000.0;
    }
    ((hi[0] - lo[0]).powi(2) + (hi[1] - lo[1]).powi(2) + (hi[2] - lo[2]).powi(2)).sqrt()
}

/// one material row's triangles in one chunk, positions relative to `centre`, with the sky each
/// vertex sees
pub struct Chunk {
    pub row: String,
    pub centre: [f64; 3],
    pub tris: Tris,
    pub sky: Vec<f32>,
    /// whether this chunk participates in distance-based LOD tiers (false for merged whole-map rows)
    pub lod: bool,
}

/// merge all pieces of one material row into a single origin-centred chunk with baked sky occlusion
fn merge_row(row: String, mut items: Vec<Tris>, sky_map: &occlusion::SkyMap) -> Option<Chunk> {
    if items.is_empty() {
        return None;
    }
    let tris = if items.len() == 1 {
        items.pop().unwrap()
    } else {
        let n: usize = items.iter().map(|m| m.positions.len()).sum();
        let mut tris = Tris {
            positions: Vec::with_capacity(n),
            normals: Vec::with_capacity(n),
            uvs: Vec::with_capacity(n),
            colours: Vec::with_capacity(n),
            wear: Vec::with_capacity(n),
        };
        for m in items {
            tris.positions.extend_from_slice(&m.positions);
            tris.normals.extend_from_slice(&m.normals);
            tris.uvs.extend_from_slice(&m.uvs);
            tris.colours.extend_from_slice(&m.colours);
            tris.wear.extend_from_slice(&m.wear);
        }
        tris
    };
    let sky: Vec<f32> = tris.positions.iter().zip(&tris.normals).map(|(p, n)| sky_map.at(p, n)).collect();
    Some(Chunk { row, centre: [0.0; 3], tris, sky, lod: false })
}

/// the pieces cut into chunks by where each triangle's centroid falls; triangles of pieces drawn
/// with the same row share a chunk mesh. A triangle wider than a chunk (the land to the horizon)
/// goes to one chunk of its row at the centre, not one draw each. Without chunks (offline frames, which draw everything at
/// full detail) every row is one mesh: one draw call per material
pub fn chunks(pieces: Vec<Piece>, defs: &Defs, chunked: bool, half_bound: Option<f64>) -> Result<Vec<Chunk>> {
    use rayon::prelude::*;
    let mut row_names: Vec<String> = vec![];
    let mut row_idx_map: BTreeMap<String, usize> = BTreeMap::new();
    let mut row_ids: Vec<usize> = Vec::with_capacity(pieces.len());
    let mut solid: Vec<bool> = Vec::with_capacity(pieces.len());
    for p in &pieces {
        let (k, r) = defs.materials.row(&p.material)?;
        solid.push(r.solid);
        let id = match row_idx_map.get(k) {
            Some(&id) => id,
            None => {
                let id = row_names.len();
                row_names.push(k.to_string());
                row_idx_map.insert(k.to_string(), id);
                id
            }
        };
        row_ids.push(id);
    }
    let sky_map = {
        let meshes: Vec<&Tris> = pieces.iter().map(|p| &p.mesh).collect();
        occlusion::bake_map(&meshes, &solid, &defs.light.occlusion, half_bound)
    };
    let n_rows = row_names.len();
    let mut by_row: Vec<Vec<Tris>> = (0..n_rows).map(|_| Vec::new()).collect();
    for (p, row_id) in pieces.into_iter().zip(row_ids) {
        if !p.mesh.is_empty() {
            by_row[row_id].push(p.mesh);
        }
    }
    if !chunked {
        // offline frames: one chunk per material row at the origin; single-piece rows move without
        // copying vertices and multi-piece rows free each piece immediately after appending
        let out: Vec<Chunk> = row_names
            .into_par_iter()
            .zip(by_row.into_par_iter())
            .filter_map(|(row, items)| merge_row(row, items, &sky_map))
            .collect();
        return Ok(out);
    }
    // live window: merge sparse material rows into one draw call at the origin (avoiding hundreds
    // of tiny spatial chunks and redundant LOD meshes), use 2x cells for medium rows, and full
    // `defs.stream.chunk` cells for dense rows so live chunks stay well within `draw_call_budget`
    const MERGE_ROW_TRIS: usize = 48_000;
    const FINE_ROW_TRIS: usize = 250_000;
    let base_size = defs.stream.chunk;
    let per_row: Vec<Vec<Chunk>> = by_row
        .into_par_iter()
        .enumerate()
        .map(|(row_id, items)| {
            let row_tris: usize = items.iter().map(|m| m.triangles()).sum();
            if row_tris <= MERGE_ROW_TRIS {
                return merge_row(row_names[row_id].clone(), items, &sky_map).into_iter().collect();
            }
            let size = if row_tris > FINE_ROW_TRIS { base_size } else { base_size * 2.0 };
            let inv_size = 1.0 / size;
            let mut map: map::gx::GridMap<(i64, i64), usize> = map::gx::GridMap::default();
            let mut list: Vec<((i64, i64), Chunk)> = Vec::new();
            let mut last_key: (i64, i64) = (i64::MAX, i64::MAX);
            let mut last_idx: usize = 0;
            for m in items {
                for t in 0..m.triangles() {
                    let v0 = 3 * t;
                    let p0 = m.positions[v0];
                    let p1 = m.positions[v0 + 1];
                    let p2 = m.positions[v0 + 2];
                    let cx = (p0[0] as f64 + p1[0] as f64 + p2[0] as f64) * (1.0 / 3.0);
                    let cy = (p0[1] as f64 + p1[1] as f64 + p2[1] as f64) * (1.0 / 3.0);
                    let wide = ((p0[0] - p1[0]).abs() as f64 > size)
                        || ((p0[1] - p1[1]).abs() as f64 > size)
                        || ((p1[0] - p2[0]).abs() as f64 > size)
                        || ((p1[1] - p2[1]).abs() as f64 > size)
                        || ((p2[0] - p0[0]).abs() as f64 > size)
                        || ((p2[1] - p0[1]).abs() as f64 > size);
                    let cell = if !wide { ((cx * inv_size).floor() as i64, (cy * inv_size).floor() as i64) } else { (i64::MIN, i64::MIN) };
                    let idx = if cell == last_key {
                        last_idx
                    } else {
                        let i = *map.entry(cell).or_insert_with(|| {
                            let centre = if cell.0 != i64::MIN { [(cell.0 as f64 + 0.5) * size, (cell.1 as f64 + 0.5) * size, 0.0] } else { [0.0; 3] };
                            let idx = list.len();
                            list.push((cell, Chunk { row: row_names[row_id].clone(), centre, tris: Tris::default(), sky: vec![], lod: true }));
                            idx
                        });
                        last_key = cell;
                        last_idx = i;
                        i
                    };
                    let ch = &mut list[idx].1;
                    let centre = ch.centre;
                    for k in v0..v0 + 3 {
                        let q = m.positions[k];
                        let nrm = m.normals[k];
                        ch.tris.positions.push([(q[0] as f64 - centre[0]) as f32, (q[1] as f64 - centre[1]) as f32, q[2]]);
                        ch.tris.normals.push(nrm);
                        ch.tris.uvs.push(m.uvs[k]);
                        ch.tris.colours.push(m.colours[k]);
                        ch.tris.wear.push(m.wear[k]);
                        ch.sky.push(sky_map.at(&q, &nrm));
                    }
                }
            }
            list.sort_by_key(|(cell, _)| *cell);
            list.into_iter().map(|(_, ch)| ch).collect()
        })
        .collect();
    Ok(per_row.into_iter().flatten().collect())
}

/// 256-entry sRGB u8 -> linear f32 lookup table (replaces millions of per-vertex powf calls)
fn srgb_lut() -> &'static [f32; 256] {
    static LUT: std::sync::OnceLock<[f32; 256]> = std::sync::OnceLock::new();
    LUT.get_or_init(|| std::array::from_fn(|i| LinearRgba::from(Color::srgb_u8(i as u8, 0, 0)).red))
}

#[inline]
fn tri_tangents(p: &[[f32; 3]], uv: &[[f32; 2]], ns: &[[f32; 3]], out: &mut [[f32; 4]]) {
    let (e1, e2) = (Vec3::from(p[1]) - Vec3::from(p[0]), Vec3::from(p[2]) - Vec3::from(p[0]));
    let (d1, d2) = (Vec2::from(uv[1]) - Vec2::from(uv[0]), Vec2::from(uv[2]) - Vec2::from(uv[0]));
    let det = d1.x * d2.y - d2.x * d1.y;
    let has_det = det.abs() > f32::EPSILON;
    let (raw_t, raw_b) = if has_det { ((e1 * d2.y - e2 * d1.y) / det, (e2 * d1.x - e1 * d2.x) / det) } else { (Vec3::ZERO, Vec3::ZERO) };
    for (dst, n) in out.iter_mut().zip(ns) {
        let n = Vec3::from(*n).normalize_or(Vec3::Z);
        let (tan, bit) = if has_det { (raw_t, raw_b) } else { (n.any_orthonormal_vector(), n.cross(n.any_orthonormal_vector())) };
        let tan = (tan - n * n.dot(tan)).normalize_or(n.any_orthonormal_vector());
        let w = if n.cross(tan).dot(bit) < 0.0 { -1.0 } else { 1.0 };
        // to_bevy([x, y, z]) == [x, z, -y]
        *dst = [tan.x, tan.z, -tan.y, w];
    }
}

/// per-vertex tangents along the texture's u, orthogonalised to each vertex's normal
fn tangents(m: &Tris) -> Vec<[f32; 4]> {
    let n = m.positions.len();
    let mut out = vec![[0.0f32; 4]; n];
    if n >= 65_536 {
        use rayon::prelude::*;
        out.par_chunks_mut(3 * 4096)
            .zip(m.positions.par_chunks(3 * 4096))
            .zip(m.uvs.par_chunks(3 * 4096))
            .zip(m.normals.par_chunks(3 * 4096))
            .for_each(|(((dst, ps), uvs), ns)| {
                for t in 0..(ps.len() / 3) {
                    let s = 3 * t;
                    tri_tangents(&ps[s..s + 3], &uvs[s..s + 3], &ns[s..s + 3], &mut dst[s..s + 3]);
                }
            });
    } else {
        for t in 0..m.triangles() {
            let s = 3 * t;
            tri_tangents(&m.positions[s..s + 3], &m.uvs[s..s + 3], &m.normals[s..s + 3], &mut out[s..s + 3]);
        }
    }
    out
}

fn vertices_with(mut m: Tris, sky: Option<&[f32]>, default_sky: f32) -> pack::Vertices {
    let lut = srgb_lut();
    let tg = tangents(&m);
    // to_bevy([x, y, z]) == [x, z, -y], applied in place so positions/normals/uvs/wear aren't cloned
    let to_bevy_in_place = |v: &mut [f32; 3]| {
        let [x, y, z] = *v;
        *v = [x, z, -y];
    };
    let rgb = |c: &[u8; 3], a: f32| [lut[c[0] as usize], lut[c[1] as usize], lut[c[2] as usize], a];
    let colours = if m.positions.len() >= 65_536 {
        use rayon::prelude::*;
        m.positions.par_iter_mut().for_each(to_bevy_in_place);
        m.normals.par_iter_mut().for_each(to_bevy_in_place);
        match sky {
            Some(s) => m.colours.par_iter().zip(s.par_iter()).map(|(c, &a)| rgb(c, a)).collect(),
            None => m.colours.par_iter().map(|c| rgb(c, default_sky)).collect(),
        }
    } else {
        m.positions.iter_mut().for_each(to_bevy_in_place);
        m.normals.iter_mut().for_each(to_bevy_in_place);
        match sky {
            Some(s) => m.colours.iter().zip(s).map(|(c, &a)| rgb(c, a)).collect(),
            None => m.colours.iter().map(|c| rgb(c, default_sky)).collect(),
        }
    };
    pack::Vertices { positions: m.positions, normals: m.normals, uvs: m.uvs, tangents: tg, colours, wear: m.wear }
}

/// a chunk's triangles as an engine mesh: positions and vectors in the engine's axes, the colour
/// linear with the sky seen in its alpha (`None` treats every vertex's sky as 1.0), a wall's wear
/// and foot in the second uv set; packed for the GPU (pack.rs). The CPU copy is dropped once
/// uploaded (RENDER_WORLD only)
pub fn mesh(m: Tris, sky: Option<&[f32]>) -> Mesh {
    let v = vertices_with(m, sky, 1.0);
    let packed = pack::indexed(&v);
    drop(v);
    packed.compressed()
}

/// packed GPU mesh with a constant sky-occlusion alpha (avoids allocating a per-vertex sky buffer)
pub fn mesh_sky(m: Tris, sky: f32) -> Mesh {
    let v = vertices_with(m, None, sky);
    let packed = pack::indexed(&v);
    drop(v);
    packed.compressed()
}

/// fast GPU mesh for dynamic / frequently rebuilt geometry (animated figures, traffic, grass
/// patches, below-ground cutouts): avoids per-frame vertex-dedup hashing and mesh compression
pub fn dynamic_mesh(m: Tris, sky: Option<&[f32]>) -> Mesh {
    pack::dynamic(vertices_with(m, sky, 1.0))
}

/// the chunks built before the engine starts
#[derive(Resource)]
pub struct Chunks(pub Vec<Chunk>);

/// cap per-mesh triangles during GPU packing so mega-chunks parallelize vertex dedup and Bevy's
/// single-threaded mesh compression across all cores while keeping peak RAM and draw calls bounded
const MAX_CHUNK_TRIS: usize = 131_072;

/// tiny chunks gain nothing from multi-tier LOD meshes and extra ECS entities
const MIN_LOD_TRIS: usize = 512;

/// split any chunk exceeding `MAX_CHUNK_TRIS` into balanced slices via in-place `split_off`
fn split_chunk(mut c: Chunk, out: &mut Vec<Chunk>) {
    let max_v = MAX_CHUNK_TRIS * 3;
    if c.tris.positions.len() <= max_v {
        out.push(c);
        return;
    }
    let start = out.len();
    while c.tris.positions.len() > max_v {
        let at = c.tris.positions.len() - max_v;
        let tris = Tris {
            positions: c.tris.positions.split_off(at),
            normals: c.tris.normals.split_off(at),
            uvs: c.tris.uvs.split_off(at),
            colours: c.tris.colours.split_off(at),
            wear: c.tris.wear.split_off(at),
        };
        let sky = c.sky.split_off(at);
        out.push(Chunk { row: c.row.clone(), centre: c.centre, tris, sky, lod: c.lod });
    }
    out.push(c);
    out[start..].reverse();
}

pub fn spawn(
    mut commands: Commands,
    mut chunks: ResMut<Chunks>,
    defs: Res<Defs>,
    detail: Res<Detail>,
    map: Res<crate::TheMap>,
    table: Res<Table>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut stats: ResMut<stats::Stats>,
) {
    use rayon::prelude::*;
    let s = &defs.stream;
    let use_tiers = detail.tiers && !s.tiers.is_empty();
    let raw = std::mem::take(&mut chunks.0);
    let mut list = Vec::with_capacity(raw.len());
    for c in raw {
        split_chunk(c, &mut list);
    }
    commands.remove_resource::<Chunks>();
    // maximum distance a camera inside the map square can sit from a chunk
    let half = map.0.meta.half_size;
    // process chunks in bounded parallel batches sized to the thread pool so CPU triangle/sky/LOD
    // intermediates are freed batch by batch instead of peaking across all chunks simultaneously
    let batch_chunks = rayon::current_num_threads().clamp(8, 24);
    let mut rest = list;
    while !rest.is_empty() {
        let take = rest.len().min(batch_chunks);
        let batch: Vec<Chunk> = rest.drain(..take).collect();
        let built: Vec<(String, [f64; 3], usize, Vec<(Mesh, Option<VisibilityRange>)>)> = batch
            .into_par_iter()
            .map(|c| {
                let Chunk { row, centre, tris, sky, lod } = c;
                let tri_count = tris.triangles();
                let is_backdrop = lod && centre == [0.0; 3] && half > 0.0;
                // actual max distance from any camera inside the playable square to this chunk
                let chunk_max_dist = if half > 0.0 {
                    (centre[0].abs() + half).hypot(centre[1].abs() + half) + 80.0
                } else {
                    f64::INFINITY
                };
                let tier_this = use_tiers && lod && tri_count > MIN_LOD_TRIS;
                let mut entries = Vec::with_capacity(1 + if tier_this { s.tiers.len() } else { 0 });
                if !tier_this {
                    entries.push((mesh(tris, Some(&sky)), None));
                } else {
                    let fade = s.fade as f32;
                    let mut kept_tiers: Vec<(f32, Mesh)> = Vec::with_capacity(s.tiers.len());
                    let mut prev_tris = tri_count;
                    for t in &s.tiers {
                        if !is_backdrop && t.from > chunk_max_dist {
                            continue;
                        }
                        let (m, tsky) = lod::cluster(&tris, &sky, t.cell);
                        let m_tris = m.triangles();
                        if m_tris == 0 || m_tris * 100 > prev_tris * 85 {
                            continue;
                        }
                        prev_tris = m_tris;
                        kept_tiers.push((t.from as f32, mesh(m, Some(&tsky))));
                    }
                    if kept_tiers.is_empty() {
                        entries.push((mesh(tris, Some(&sky)), None));
                    } else {
                        let first_from = kept_tiers[0].0;
                        entries.push((mesh(tris, Some(&sky)), Some(VisibilityRange { start_margin: 0.0..0.0, end_margin: first_from..first_from + fade, use_aabb: false })));
                        let mut it = kept_tiers.into_iter().peekable();
                        while let Some((from, m)) = it.next() {
                            let end = it.peek().map_or(f32::INFINITY, |n| n.0);
                            entries.push((m, Some(VisibilityRange { start_margin: from..from + fade, end_margin: end..end + fade, use_aabb: false })));
                        }
                    }
                }
                (row, centre, tri_count, entries)
            })
            .collect();
        for (row, centre, tris, entries) in built {
            let place = Transform::from_translation(to_bevy(centre));
            let material = MeshMaterial3d(table.handles[&row].clone());
            let casts = defs.materials.row(&row).map_or(true, |(_, r)| r.cast_shadows);
            stats.add(tris);
            for (m, range) in entries {
                let mut entity = match range {
                    Some(r) => commands.spawn((Mesh3d(meshes.add(m)), material.clone(), place, r)),
                    None => commands.spawn((Mesh3d(meshes.add(m)), material.clone(), place)),
                };
                if !casts {
                    entity.insert(NotShadowCaster);
                }
            }
        }
    }
}
