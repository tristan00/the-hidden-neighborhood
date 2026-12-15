//! The map in the engine: the pieces the area crates return, cut into square chunks
//! (defs/render/stream.toml), each chunk's triangles of one material row drawn as one mesh placed at
//! the chunk's centre (vertices near their origin keep f32 precision across the map). In the window
//! each chunk also has simplified tiers drawn by distance; offline frames draw full detail only.

pub mod lod;
mod pack;
pub mod stats;

use crate::camera::to_bevy;
use crate::defs::Defs;
use crate::light::occlusion;
use crate::material::Table;
use anyhow::Result;
use bevy::camera::visibility::VisibilityRange;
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
        let tb = s.spawn(move || render_buildings::pieces_in(map, g, Some(year)));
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
    let (lo, hi) = pieces.iter().filter_map(|p| p.mesh.bounds()).fold(([f32::MAX; 3], [f32::MIN; 3]), |(lo, hi), (a, b)| ([lo[0].min(a[0]), lo[1].min(a[1]), lo[2].min(a[2])], [hi[0].max(b[0]), hi[1].max(b[1]), hi[2].max(b[2])]));
    ((hi[0] - lo[0]).powi(2) + (hi[1] - lo[1]).powi(2) + (hi[2] - lo[2]).powi(2)).sqrt() as f64
}

/// one material row's triangles in one chunk, positions relative to `centre`, with the sky each
/// vertex sees
pub struct Chunk {
    pub row: String,
    pub centre: [f64; 3],
    pub tris: Tris,
    pub sky: Vec<f32>,
}

/// the pieces cut into chunks by where each triangle's centroid falls; triangles of pieces drawn
/// with the same row share a chunk mesh. A triangle wider than a chunk (the land to the horizon)
/// goes to one chunk of its row at the centre, not one draw each. Without chunks (offline frames, which draw everything at
/// full detail) every row is one mesh: one draw call per material
pub fn chunks(pieces: &[Piece], defs: &Defs, chunked: bool) -> Result<Vec<Chunk>> {
    let mut row_names: Vec<String> = vec![];
    let mut row_idx_map: BTreeMap<String, usize> = BTreeMap::new();
    let mut row_ids: Vec<usize> = Vec::with_capacity(pieces.len());
    let mut solid: Vec<bool> = Vec::with_capacity(pieces.len());
    for p in pieces {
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
    let meshes: Vec<&Tris> = pieces.iter().map(|p| &p.mesh).collect();
    let sky = occlusion::bake(&meshes, &solid, &defs.light.occlusion);
    let size = defs.stream.chunk;
    let mut out: BTreeMap<(usize, i64, i64), Chunk> = BTreeMap::new();
    for ((p, &row_id), sky) in pieces.iter().zip(&row_ids).zip(&sky) {
        let m = &p.mesh;
        for t in 0..m.triangles() {
            let v = [3 * t, 3 * t + 1, 3 * t + 2];
            let p0 = m.positions[v[0]];
            let p1 = m.positions[v[1]];
            let p2 = m.positions[v[2]];
            let cx = (p0[0] as f64 + p1[0] as f64 + p2[0] as f64) / 3.0;
            let cy = (p0[1] as f64 + p1[1] as f64 + p2[1] as f64) / 3.0;
            let wide = ((p0[0] - p1[0]).abs() as f64 > size)
                || ((p0[1] - p1[1]).abs() as f64 > size)
                || ((p1[0] - p2[0]).abs() as f64 > size)
                || ((p1[1] - p2[1]).abs() as f64 > size)
                || ((p2[0] - p0[0]).abs() as f64 > size)
                || ((p2[1] - p0[1]).abs() as f64 > size);
            let (i, j) = if chunked && !wide { ((cx / size).floor() as i64, (cy / size).floor() as i64) } else { (i64::MIN, i64::MIN) };
            let centre = if i != i64::MIN { [(i as f64 + 0.5) * size, (j as f64 + 0.5) * size, 0.0] } else { [0.0; 3] };
            let ch = out.entry((row_id, i, j)).or_insert_with(|| Chunk { row: row_names[row_id].clone(), centre, tris: Tris::default(), sky: vec![] });
            for &k in &v {
                let q = m.positions[k];
                ch.tris.positions.push([(q[0] as f64 - centre[0]) as f32, (q[1] as f64 - centre[1]) as f32, q[2]]);
                ch.tris.normals.push(m.normals[k]);
                ch.tris.uvs.push(m.uvs[k]);
                ch.tris.colours.push(m.colours[k]);
                ch.tris.wear.push(m.wear[k]);
                ch.sky.push(sky[k]);
            }
        }
    }
    Ok(out.into_values().collect())
}

/// per-vertex tangents along the texture's u, orthogonalised to each vertex's normal
fn tangents(m: &Tris) -> Vec<[f32; 4]> {
    let mut out = Vec::with_capacity(m.positions.len());
    for t in 0..m.triangles() {
        let (p, uv, ns) = (&m.positions[3 * t..3 * t + 3], &m.uvs[3 * t..3 * t + 3], &m.normals[3 * t..3 * t + 3]);
        let (e1, e2) = (Vec3::from(p[1]) - Vec3::from(p[0]), Vec3::from(p[2]) - Vec3::from(p[0]));
        let (d1, d2) = (Vec2::from(uv[1]) - Vec2::from(uv[0]), Vec2::from(uv[2]) - Vec2::from(uv[0]));
        let det = d1.x * d2.y - d2.x * d1.y;
        let (raw_t, raw_b) = if det.abs() > f32::EPSILON { ((e1 * d2.y - e2 * d1.y) / det, (e2 * d1.x - e1 * d2.x) / det) } else { (Vec3::ZERO, Vec3::ZERO) };
        for n in ns {
            let n = Vec3::from(*n).normalize_or(Vec3::Z);
            let (tan, bit) = if det.abs() > f32::EPSILON { (raw_t, raw_b) } else { (n.any_orthonormal_vector(), n.cross(n.any_orthonormal_vector())) };
            let tan = (tan - n * n.dot(tan)).normalize_or(n.any_orthonormal_vector());
            let w = if n.cross(tan).dot(bit) < 0.0 { -1.0 } else { 1.0 };
            let tb = to_bevy([tan.x as f64, tan.y as f64, tan.z as f64]);
            out.push([tb.x, tb.y, tb.z, w]);
        }
    }
    out
}

fn vertices(m: &Tris, sky: Option<&[f32]>) -> pack::Vertices {
    let at = |v: &[f32; 3]| to_bevy([v[0] as f64, v[1] as f64, v[2] as f64]).to_array();
    let colours: Vec<[f32; 4]> = match sky {
        Some(s) => m.colours.iter().zip(s).map(|(c, a)| LinearRgba::from(Color::srgb_u8(c[0], c[1], c[2])).with_alpha(*a).to_f32_array()).collect(),
        None => m.colours.iter().map(|c| LinearRgba::from(Color::srgb_u8(c[0], c[1], c[2])).with_alpha(1.0).to_f32_array()).collect(),
    };
    pack::Vertices { positions: m.positions.iter().map(at).collect(), normals: m.normals.iter().map(at).collect(), uvs: m.uvs.clone(), tangents: tangents(m), colours, wear: m.wear.clone() }
}

/// a chunk's triangles as an engine mesh: positions and vectors in the engine's axes, the colour
/// linear with the sky seen in its alpha (`None` treats every vertex's sky as 1.0), a wall's wear
/// and foot in the second uv set; packed for the GPU (pack.rs). The CPU copy is dropped once
/// uploaded (RENDER_WORLD only)
pub fn mesh(m: &Tris, sky: Option<&[f32]>) -> Mesh {
    pack::indexed(&vertices(m, sky)).compressed()
}

/// fast GPU mesh for dynamic / frequently rebuilt geometry (animated figures, traffic, grass
/// patches, below-ground cutouts): avoids per-frame vertex-dedup hashing and mesh compression
pub fn dynamic_mesh(m: &Tris, sky: Option<&[f32]>) -> Mesh {
    pack::dynamic(vertices(m, sky))
}

/// the chunks built before the engine starts
#[derive(Resource)]
pub struct Chunks(pub Vec<Chunk>);

pub fn spawn(mut commands: Commands, mut chunks: ResMut<Chunks>, defs: Res<Defs>, detail: Res<Detail>, table: Res<Table>, mut meshes: ResMut<Assets<Mesh>>, mut stats: ResMut<stats::Stats>) {
    use rayon::prelude::*;
    let s = &defs.stream;
    let use_tiers = detail.tiers && !s.tiers.is_empty();
    let list = std::mem::take(&mut chunks.0);
    // build and compress every chunk's GPU meshes (and distance tiers) in parallel, then drop the
    // CPU Chunk resource so its triangle/sky buffers are freed right after upload
    let built: Vec<(String, [f64; 3], usize, Vec<(Mesh, Option<VisibilityRange>)>)> = list
        .par_iter()
        .map(|c| {
            let mut entries = Vec::with_capacity(1 + if use_tiers { s.tiers.len() } else { 0 });
            if !use_tiers {
                entries.push((mesh(&c.tris, Some(&c.sky)), None));
            } else {
                let near = s.tiers[0].from as f32;
                let fade = s.fade as f32;
                entries.push((mesh(&c.tris, Some(&c.sky)), Some(VisibilityRange { start_margin: 0.0..0.0, end_margin: near..near + fade, use_aabb: false })));
                for (k, t) in s.tiers.iter().enumerate() {
                    let (m, sky) = lod::cluster(&c.tris, &c.sky, t.cell);
                    if m.is_empty() {
                        continue;
                    }
                    let from = t.from as f32;
                    let end = s.tiers.get(k + 1).map_or(f32::INFINITY, |n| n.from as f32);
                    entries.push((mesh(&m, Some(&sky)), Some(VisibilityRange { start_margin: from..from + fade, end_margin: end..end + fade, use_aabb: false })));
                }
            }
            (c.row.clone(), c.centre, c.tris.triangles(), entries)
        })
        .collect();
    drop(list);
    commands.remove_resource::<Chunks>();
    for (row, centre, tris, entries) in built {
        let place = Transform::from_translation(to_bevy(centre));
        let material = MeshMaterial3d(table.handles[&row].clone());
        stats.add(tris);
        for (m, range) in entries {
            match range {
                Some(r) => commands.spawn((Mesh3d(meshes.add(m)), material.clone(), place, r)),
                None => commands.spawn((Mesh3d(meshes.add(m)), material.clone(), place)),
            };
        }
    }
}
