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
    let ground = map.terrain.as_ref().map(|t| Grid { cell: t.cell, x0: t.x0, y0: t.y0, nx: t.nx, ny: t.ny, z: t.z.clone() });
    let g = ground.as_ref();
    let mut all = render_ground::pieces_in(map, g, dry)?;
    all.extend(render_buildings::pieces_in(map, g, Some(year))?);
    all.extend(if trees { render_plants::pieces_in_season(map, g, season)? } else { render_plants::shrub_pieces(map, g, season)? });
    let mut skip: std::collections::BTreeSet<usize> = game.filter(|_| live).map(|l| l.things.iter().filter_map(|t| render_things::prop_of(&t.from)).collect()).unwrap_or_default();
    if !wet {
        skip.extend(map.props.iter().enumerate().filter(|(_, p)| defs.stream.wet_only.contains(&p.kind)).map(|(i, _)| i));
    }
    all.extend(render_things::pieces_except(map, g, &skip)?);
    if let Some(game) = game {
        all.extend(render_things::game_pieces(game, g)?);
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
    let rows: Vec<String> = pieces.iter().map(|p| defs.materials.row(&p.material).map(|(k, _)| k.to_string())).collect::<Result<_>>()?;
    let solid: Vec<bool> = rows.iter().map(|r| defs.materials.material[r].solid).collect();
    let meshes: Vec<&Tris> = pieces.iter().map(|p| &p.mesh).collect();
    let sky = occlusion::bake(&meshes, &solid, &defs.light.occlusion);
    let size = defs.stream.chunk;
    let mut out: BTreeMap<(String, i64, i64), Chunk> = BTreeMap::new();
    for ((p, row), sky) in pieces.iter().zip(&rows).zip(&sky) {
        let m = &p.mesh;
        for t in 0..m.triangles() {
            let v = [3 * t, 3 * t + 1, 3 * t + 2];
            let c: Vec<f64> = (0..2).map(|k| v.iter().map(|&i| m.positions[i][k] as f64).sum::<f64>() / v.len() as f64).collect();
            let wide = v.iter().any(|&a| v.iter().any(|&b| (0..2).any(|k| (m.positions[a][k] - m.positions[b][k]).abs() as f64 > size)));
            let (i, j) = if chunked && !wide { ((c[0] / size).floor() as i64, (c[1] / size).floor() as i64) } else { (i64::MIN, i64::MIN) };
            let centre = if i != i64::MIN { [(i as f64 + 0.5) * size, (j as f64 + 0.5) * size, 0.0] } else { [0.0; 3] };
            let ch = out.entry((row.clone(), i, j)).or_insert_with(|| Chunk { row: row.clone(), centre, tris: Tris::default(), sky: vec![] });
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

/// per-triangle tangents along the texture's u, with the sign that makes the bitangent run along v
fn tangents(m: &Tris) -> Vec<[f32; 4]> {
    let mut out = Vec::with_capacity(m.positions.len());
    for t in 0..m.triangles() {
        let (p, uv, n) = (&m.positions[3 * t..3 * t + 3], &m.uvs[3 * t..3 * t + 3], m.normals[3 * t]);
        let n = Vec3::from(n);
        let (e1, e2) = (Vec3::from(p[1]) - Vec3::from(p[0]), Vec3::from(p[2]) - Vec3::from(p[0]));
        let (d1, d2) = (Vec2::from(uv[1]) - Vec2::from(uv[0]), Vec2::from(uv[2]) - Vec2::from(uv[0]));
        let det = d1.x * d2.y - d2.x * d1.y;
        let (tan, bit) = if det.abs() > f32::EPSILON { ((e1 * d2.y - e2 * d1.y) / det, (e2 * d1.x - e1 * d2.x) / det) } else { (n.any_orthonormal_vector(), n.cross(n.any_orthonormal_vector())) };
        let tan = (tan - n * n.dot(tan)).normalize_or(n.any_orthonormal_vector());
        let w = if n.cross(tan).dot(bit) < 0.0 { -1.0 } else { 1.0 };
        let tb = to_bevy([tan.x as f64, tan.y as f64, tan.z as f64]);
        out.extend([[tb.x, tb.y, tb.z, w]; 3]);
    }
    out
}

/// a chunk's triangles as an engine mesh: positions and vectors in the engine's axes, the colour
/// linear with the sky seen in its alpha, a wall's wear and foot in the second uv set; packed for
/// the GPU (pack.rs). The CPU copy is dropped once uploaded (RENDER_WORLD only)
pub fn mesh(m: &Tris, sky: &[f32]) -> Mesh {
    let at = |v: &[f32; 3]| to_bevy([v[0] as f64, v[1] as f64, v[2] as f64]).to_array();
    let colours: Vec<[f32; 4]> = m.colours.iter().zip(sky).map(|(c, s)| LinearRgba::from(Color::srgb_u8(c[0], c[1], c[2])).with_alpha(*s).to_f32_array()).collect();
    let v = pack::Vertices { positions: m.positions.iter().map(at).collect(), normals: m.normals.iter().map(at).collect(), uvs: m.uvs.clone(), tangents: tangents(m), colours, wear: m.wear.clone() };
    pack::indexed(&v).compressed()
}

/// the chunks built before the engine starts
#[derive(Resource)]
pub struct Chunks(pub Vec<Chunk>);

pub fn spawn(mut commands: Commands, chunks: Res<Chunks>, defs: Res<Defs>, detail: Res<Detail>, table: Res<Table>, mut meshes: ResMut<Assets<Mesh>>, mut stats: ResMut<stats::Stats>) {
    let s = &defs.stream;
    for c in &chunks.0 {
        let place = Transform::from_translation(to_bevy(c.centre));
        let material = MeshMaterial3d(table.handles[&c.row].clone());
        stats.add(c.tris.triangles());
        if !detail.tiers || s.tiers.is_empty() {
            commands.spawn((Mesh3d(meshes.add(mesh(&c.tris, &c.sky))), material, place));
            continue;
        }
        let near = s.tiers[0].from as f32;
        let fade = s.fade as f32;
        commands.spawn((Mesh3d(meshes.add(mesh(&c.tris, &c.sky))), material.clone(), place, VisibilityRange { start_margin: 0.0..0.0, end_margin: near..near + fade, use_aabb: false }));
        for (k, t) in s.tiers.iter().enumerate() {
            let (m, sky) = lod::cluster(&c.tris, &c.sky, t.cell);
            if m.is_empty() {
                continue;
            }
            let from = t.from as f32;
            let end = s.tiers.get(k + 1).map_or(f32::INFINITY, |n| n.from as f32);
            commands.spawn((Mesh3d(meshes.add(mesh(&m, &sky))), material.clone(), place, VisibilityRange { start_margin: from..from + fade, end_margin: end..end + fade, use_aabb: false }));
        }
    }
}
