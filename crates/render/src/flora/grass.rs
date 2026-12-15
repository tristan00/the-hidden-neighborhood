//! Grass blades (VEG83, GAM298): on the map's grass surfaces, blades grow in square patches round
//! the camera, denser in the inner rings; each blade stands on the ground's height, leaning with its
//! slope, lit by the ground's normal, darker at its foot (the ground occlusion of a sward), tinted
//! blade by blade; none grows on or by a building, a barrier, a prop or a trunk; blades are longer
//! along a lawn's edge (unmown). The player pushes the blades round it away (trampling). A patch is
//! drawn again when it changes ring or the player walks through it. Values in defs/render/flora.toml
//! [grass].

use crate::camera::controls::View;
use crate::defs::Defs;
use crate::material::Table;
use crate::TheMap;
use bevy::prelude::*;
use map::gx::GridMap;
use map::schema::{Map, Terrain};
use render_kit::plane::{inside, seg_dist};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct GrassDef {
    /// the material row the blades are drawn with
    pub material: String,
    /// patches (m) and rings round the camera: [outer radius (m), blades per m2, width scale]
    pub patch: f64,
    pub rings: Vec<[f64; 3]>,
    /// a blade's width and height (m), the tint's spread (share), the foot's sky share (occlusion)
    pub blade: [f64; 2],
    pub colour: [u8; 3],
    pub tint: f64,
    pub foot_sky: f64,
    /// kept clear of buildings, barriers, props and trunks (m)
    pub clear: f64,
    /// within this of a lawn's edge (m) blades are longer by this share
    pub edge: f64,
    pub edge_gain: f64,
    /// trampling: blades within this radius of the player (m) lean away by this share of their
    /// height; a patch is drawn again when the player has moved this far (m)
    pub trample: f64,
    pub push: f64,
    pub trample_step: f64,
}

/// the indices of the grass surfaces (kinds drawn with the grass material, defs/render/surfaces.toml)
fn lawns(map: &Map) -> Vec<usize> {
    let kinds = map::defs::raw("render/surfaces").ok();
    let is_grass = |k: &str| kinds.as_ref().and_then(|v| v.get("kind")).and_then(|t| t.get(k)).and_then(|r| r.get("material")).and_then(|m| m.as_str()) == Some("grass");
    map.surfaces.iter().enumerate().filter(|(_, s)| is_grass(&s.kind)).map(|(i, _)| i).collect()
}

type Box2 = [f64; 4];

fn bounds<'a>(pts: impl Iterator<Item = &'a [f64; 2]>) -> Box2 {
    pts.fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |b, p| [b[0].min(p[0]), b[1].min(p[1]), b[2].max(p[0]), b[3].max(p[1])])
}

fn meets(a: Box2, b: Box2) -> bool {
    a[0] <= b[2] && b[0] <= a[2] && a[1] <= b[3] && b[1] <= a[3]
}

/// what blades keep clear of near a patch: footprints, barrier segments, points with their radius
struct Near<'a> {
    footprints: Vec<&'a Vec<Vec<[f64; 2]>>>,
    lines: Vec<([f64; 2], [f64; 2])>,
    points: Vec<([f64; 2], f64)>,
}

impl Near<'_> {
    fn clear(&self, p: [f64; 2], c: f64) -> bool {
        !self.footprints.iter().any(|r| inside(r, p))
            && !self.lines.iter().any(|(a, b)| seg_dist(p, *a, *b) < c)
            && !self.points.iter().any(|(q, r)| {
                let (dx, dy, lim) = (q[0] - p[0], q[1] - p[1], c + r);
                dx * dx + dy * dy < lim * lim
            })
    }
}

/// static obstacle index built once per map so grass patch rebuilds and trampling never scan every
/// building, barrier, and prop linearly
pub struct Index {
    inv_cell: f64,
    lawns: Vec<(Box2, usize)>,
    lawn_cells: GridMap<(i64, i64), Vec<usize>>,
    buildings: GridMap<(i64, i64), Vec<usize>>,
    building_bb: Vec<Box2>,
    lines: Vec<(Box2, [f64; 2], [f64; 2])>,
    line_cells: GridMap<(i64, i64), Vec<usize>>,
    points: GridMap<(i64, i64), Vec<([f64; 2], f64)>>,
}

impl Index {
    fn new(map: &Map, cell: f64) -> Index {
        let inv_cell = 1.0 / cell.max(1.0);
        let at = |v: f64| (v * inv_cell).floor() as i64;
        let insert_box = |cells: &mut GridMap<(i64, i64), Vec<usize>>, b: Box2, idx: usize| {
            for j in at(b[1])..=at(b[3]) {
                for i in at(b[0])..=at(b[2]) {
                    cells.entry((i, j)).or_default().push(idx);
                }
            }
        };
        let lawns: Vec<(Box2, usize)> = lawns(map).into_iter().map(|i| (bounds(map.surfaces[i].rings.iter().flatten()), i)).collect();
        let mut lawn_cells = GridMap::default();
        for (li, &(b, _)) in lawns.iter().enumerate() {
            if b[0] <= b[2] {
                insert_box(&mut lawn_cells, b, li);
            }
        }
        let mut buildings = GridMap::default();
        let mut building_bb = Vec::with_capacity(map.buildings.len());
        for (i, x) in map.buildings.iter().enumerate() {
            let b = bounds(x.rings.iter().flatten());
            building_bb.push(b);
            if b[0] <= b[2] {
                insert_box(&mut buildings, b, i);
            }
        }
        let mut lines = vec![];
        let mut line_cells = GridMap::default();
        for br in &map.barriers {
            for w in br.line.windows(2) {
                let b = bounds([&w[0], &w[1]].into_iter());
                let idx = lines.len();
                lines.push((b, w[0], w[1]));
                insert_box(&mut line_cells, b, idx);
            }
        }
        let mut points: GridMap<(i64, i64), Vec<([f64; 2], f64)>> = GridMap::default();
        let mut add_pt = |p: [f64; 2], r: f64| {
            let b = [p[0] - r, p[1] - r, p[0] + r, p[1] + r];
            for j in at(b[1])..=at(b[3]) {
                for i in at(b[0])..=at(b[2]) {
                    points.entry((i, j)).or_default().push((p, r));
                }
            }
        };
        for q in &map.props {
            if matches!(q.kind.as_str(), "daisy" | "clover" | "leaf_litter" | "puddle") {
                continue;
            }
            add_pt(q.p, 0.0);
        }
        for t in &map.trees {
            add_pt(t.p, t.trunk / 2.0);
        }
        for t in &map.tunnels {
            for (_, p) in t.portal.iter().zip([t.line.first(), t.line.last()]).filter(|(open, _)| **open) {
                if let Some(p) = p {
                    add_pt(*p, t.width / 2.0);
                }
            }
        }
        Index { inv_cell, lawns, lawn_cells, buildings, building_bb, lines, line_cells, points }
    }

    fn has_lawn(&self, b: Box2) -> bool {
        let at = |v: f64| (v * self.inv_cell).floor() as i64;
        for j in at(b[1])..=at(b[3]) {
            for i in at(b[0])..=at(b[2]) {
                if let Some(ls) = self.lawn_cells.get(&(i, j)) {
                    if ls.iter().any(|&li| meets(self.lawns[li].0, b)) {
                        return true;
                    }
                }
            }
        }
        false
    }

    fn lawns_near(&self, b: Box2) -> Vec<usize> {
        let at = |v: f64| (v * self.inv_cell).floor() as i64;
        let (i0, i1, j0, j1) = (at(b[0]), at(b[2]), at(b[1]), at(b[3]));
        let mut out = Vec::new();
        for j in j0..=j1 {
            for i in i0..=i1 {
                if let Some(ls) = self.lawn_cells.get(&(i, j)) {
                    for &li in ls {
                        if meets(self.lawns[li].0, b) && !out.contains(&li) {
                            out.push(li);
                        }
                    }
                }
            }
        }
        out.sort_unstable();
        out
    }

    fn near<'a>(&self, map: &'a Map, b: Box2) -> Near<'a> {
        let at = |v: f64| (v * self.inv_cell).floor() as i64;
        let (i0, i1, j0, j1) = (at(b[0]), at(b[2]), at(b[1]), at(b[3]));
        let mut seen_b: GridMap<usize, ()> = GridMap::default();
        let mut footprints = vec![];
        let mut seen_l: GridMap<usize, ()> = GridMap::default();
        let mut lines = vec![];
        let mut pts = vec![];
        for j in j0..=j1 {
            for i in i0..=i1 {
                if let Some(bs) = self.buildings.get(&(i, j)) {
                    for &bi in bs {
                        if seen_b.insert(bi, ()).is_none() && meets(self.building_bb[bi], b) {
                            footprints.push(&map.buildings[bi].rings);
                        }
                    }
                }
                if let Some(ls) = self.line_cells.get(&(i, j)) {
                    for &li in ls {
                        if seen_l.insert(li, ()).is_none() && meets(self.lines[li].0, b) {
                            lines.push((self.lines[li].1, self.lines[li].2));
                        }
                    }
                }
                if let Some(ps) = self.points.get(&(i, j)) {
                    for &(q, r) in ps {
                        if meets([q[0] - r, q[1] - r, q[0] + r, q[1] + r], b) {
                            pts.push((q, r));
                        }
                    }
                }
            }
        }
        Near { footprints, lines, points: pts }
    }
}

/// exact terrain height and analytical gradient `(z, dz/dx, dz/dy)` in one cell lookup
/// (replaces 5 separate `Terrain::at` calls per grass blade)
#[inline]
fn terrain_height_and_grad(t: &Terrain, p: [f64; 2]) -> (f64, f64, f64) {
    let inv_cell = 1.0 / t.cell;
    let fx = ((p[0] - t.x0) * inv_cell).clamp(0.0, (t.nx - 1) as f64);
    let fy = ((p[1] - t.y0) * inv_cell).clamp(0.0, (t.ny - 1) as f64);
    let (i, j) = ((fx as usize).min(t.nx - 2), (fy as usize).min(t.ny - 2));
    let (u, v) = (fx - i as f64, fy - j as f64);
    let row0 = j * t.nx + i;
    let row1 = row0 + t.nx;
    let z00 = t.z[row0] as f64;
    let z10 = t.z[row0 + 1] as f64;
    let z01 = t.z[row1] as f64;
    let z11 = t.z[row1 + 1] as f64;
    if u >= v {
        let z = z00 + u * (z10 - z00) + v * (z11 - z10);
        (z, (z10 - z00) * inv_cell, (z11 - z10) * inv_cell)
    } else {
        let z = z00 + v * (z01 - z00) + u * (z11 - z01);
        (z, (z11 - z01) * inv_cell, (z01 - z00) * inv_cell)
    }
}

/// per-patch filtered lawn containment test, mathematically identical to `plane::inside` on `area`
enum PatchLawn {
    /// patch lies wholly inside the lawn (no lawn edge touches `area`)
    All,
    /// horizontal +X ray edges overlapping `area`'s Y-band with `max_x > area[0]`:
    /// `(ax, ay, by, (bx - ax) / (by - ay))`
    Edges(Vec<(f64, f64, f64, f64)>),
}

impl PatchLawn {
    fn from_rings(rings: &[Vec<[f64; 2]>], area: Box2) -> Option<PatchLawn> {
        let mut touches = false;
        for ring in rings {
            let n = ring.len();
            for i in 0..n {
                let (a, b) = (ring[i], ring[(i + 1) % n]);
                let sb = [a[0].min(b[0]), a[1].min(b[1]), a[0].max(b[0]), a[1].max(b[1])];
                if meets(sb, area) {
                    touches = true;
                    break;
                }
            }
            if touches {
                break;
            }
        }
        if !touches {
            let mid = [(area[0] + area[2]) * 0.5, (area[1] + area[3]) * 0.5];
            return inside(rings, mid).then_some(PatchLawn::All);
        }
        let mut edges = Vec::new();
        for ring in rings {
            let n = ring.len();
            for i in 0..n {
                let (a, b) = (ring[i], ring[(i + 1) % n]);
                if a[1] == b[1] {
                    continue;
                }
                let y_lo = a[1].min(b[1]);
                let y_hi = a[1].max(b[1]);
                if y_hi > area[1] && y_lo <= area[3] && a[0].max(b[0]) > area[0] {
                    edges.push((a[0], a[1], b[1], (b[0] - a[0]) / (b[1] - a[1])));
                }
            }
        }
        Some(PatchLawn::Edges(edges))
    }

    #[inline]
    fn contains(&self, p: [f64; 2]) -> bool {
        match self {
            PatchLawn::All => true,
            PatchLawn::Edges(edges) => {
                let mut c = false;
                for &(ax, ay, by, slope) in edges {
                    if (ay > p[1]) != (by > p[1]) && p[0] < ax + (p[1] - ay) * slope {
                        c = !c;
                    }
                }
                c
            }
        }
    }
}

/// the blades of one patch (its south-west corner and side), at a density and width scale, leaning
/// away from the player where it stands within the trampling radius
#[allow(clippy::too_many_arguments)]
pub fn patch(map: &Map, index: &Index, d: &GrassDef, at: [f64; 2], density: f64, wide: f64, player: Option<[f64; 2]>, hole: Option<([f64; 2], f64)>) -> (render_kit::Mesh, Vec<f32>) {
    let mut m = render_kit::Mesh::default();
    let mut sky = vec![];
    let area: Box2 = [at[0], at[1], at[0] + d.patch, at[1] + d.patch];
    let mut masks: Vec<PatchLawn> = Vec::new();
    let mut lawn_edges: Vec<Vec<([f64; 2], [f64; 2])>> = Vec::new();
    let edge_box: Box2 = [area[0] - d.edge, area[1] - d.edge, area[2] + d.edge, area[3] + d.edge];
    for li in index.lawns_near(area) {
        let (_, idx) = index.lawns[li];
        let rings = &map.surfaces[idx].rings;
        let Some(mask) = PatchLawn::from_rings(rings, area) else { continue };
        let edges: Vec<([f64; 2], [f64; 2])> = rings
            .iter()
            .flat_map(|r| r.windows(2))
            .filter_map(|w| {
                let sb = [w[0][0].min(w[1][0]), w[0][1].min(w[1][1]), w[0][0].max(w[1][0]), w[0][1].max(w[1][1])];
                meets(sb, edge_box).then_some((w[0], w[1]))
            })
            .collect();
        masks.push(mask);
        lawn_edges.push(edges);
    }
    if masks.is_empty() {
        return (m, sky);
    }
    let hole_r2 = hole.map(|(q, r)| (q, r * r));
    let grown = [area[0] - d.clear, area[1] - d.clear, area[2] + d.clear, area[3] + d.clear];
    let keep_off = index.near(map, grown);
    let step = density.max(f64::EPSILON).sqrt().recip();
    let n = (d.patch / step).ceil() as i64;
    let terrain = map.terrain.as_ref().filter(|t| t.nx >= 2 && t.ny >= 2);
    for j in 0..n {
        for i in 0..n {
            let base = [at[0] + i as f64 * step, at[1] + j as f64 * step];
            // a blade's draws come from its slot on the map, the same every time it is drawn
            let slot = ((base[0] / step).floor() as i64, (base[1] / step).floor() as i64);
            let mut r = sim::replay::rng::Rng::new((slot.0 as u64).rotate_left(u32::BITS) ^ slot.1 as u64);
            let p = [base[0] + r.f() * step, base[1] + r.f() * step];
            let (tall, turn, tone) = (r.f(), r.f(), r.f());
            let Some(li) = masks.iter().position(|x| x.contains(p)) else { continue };
            if !keep_off.clear(p, d.clear) || hole_r2.is_some_and(|(q, r2)| {
                let (dx, dy) = (q[0] - p[0], q[1] - p[1]);
                dx * dx + dy * dy < r2
            }) {
                continue;
            }
            let edge = lawn_edges[li].iter().map(|&(a, b)| seg_dist(p, a, b)).fold(f64::MAX, f64::min);
            let h = d.blade[1] * (1.0 + if edge < d.edge { d.edge_gain * (1.0 - edge / d.edge) } else { 0.0 }) * (1.0 + d.tint * (tall - 0.5));
            let (z, gx, gy) = terrain.map_or((0.0, 0.0, 0.0), |t| terrain_height_and_grad(t, p));
            let l = (gx * gx + gy * gy + 1.0).sqrt();
            let up = [-gx / l, -gy / l, 1.0 / l];
            let a = turn * std::f64::consts::TAU;
            let w = d.blade[0] * wide / 2.0;
            let side = [a.cos() * w, a.sin() * w];
            // trampled: the tip pushed away from the player
            let lean = player.map_or([0.0, 0.0], |q| {
                let (dx, dy) = (p[0] - q[0], p[1] - q[1]);
                let r = dx.hypot(dy);
                if r < d.trample && r > 0.0 {
                    let k = d.push * h * (1.0 - r / d.trample) / r;
                    [dx * k, dy * k]
                } else {
                    [0.0, 0.0]
                }
            });
            let f1 = [p[0] - side[0], p[1] - side[1], z];
            let f2 = [p[0] + side[0], p[1] + side[1], z];
            let tip = [p[0] + up[0] * h + lean[0], p[1] + up[1] * h + lean[1], z + up[2] * h];
            let k = 1.0 + d.tint * (tone - 0.5);
            let colour = d.colour.map(|c| (c as f64 * k).clamp(0.0, u8::MAX as f64) as u8);
            let before = m.positions.len();
            m.push_n(f1, f2, tip, Some([up; 3]), colour);
            if m.positions.len() > before {
                sky.extend([d.foot_sky as f32, d.foot_sky as f32, 1.0]);
            }
        }
    }
    (m, sky)
}

/// the patches shown: by patch cell, the ring they were drawn for, whether trampled, and their
/// reusable `(Entity, Handle<Mesh>)` (`None` for empty patches with no blades)
#[derive(Resource, Default)]
pub struct Sward {
    pub shown: BTreeMap<(i64, i64), (usize, Option<[i64; 2]>, Option<(Entity, Handle<Mesh>)>)>,
    last_state: Option<([i64; 2], Option<[i64; 2]>, Option<[i64; 2]>, bool)>,
}

const MAX_PATCHES_PER_FRAME: usize = 4;

#[allow(clippy::too_many_arguments)]
pub fn grow(
    mut commands: Commands,
    view: Res<View>,
    defs: Res<Defs>,
    map: Res<TheMap>,
    mut table: ResMut<Table>,
    play: Option<Res<crate::play::Play>>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<crate::material::World>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut sward: Local<Sward>,
    mut index: Local<Option<Index>>,
) {
    let d = &defs.flora.grass;
    let map = &map.0;
    // the lawns and obstacle index, built once
    let index = index.get_or_insert_with(|| Index::new(map, d.patch * 4.0));
    if index.lawns.is_empty() {
        return;
    }
    let row = defs.materials.row(&d.material).map(|(r, _)| r).unwrap_or_default();
    table.ensure([row], &defs.materials, &defs.weather, &mut images, &mut materials);
    let Some(material) = table.handles.get(row).cloned() else { return };
    let cam = [view.cam.x, view.cam.y];
    let player = play.as_ref().and_then(|p| p.player_at());
    // the hole over a body below the ground (play/below.rs) grows no grass
    let hole = play.as_ref().and_then(|p| crate::play::below::below(p, &defs.below)).filter(|b| b.2).map(|b| (b.0, defs.below.hole));
    let cam_q = [(cam[0] / d.trample_step).round() as i64, (cam[1] / d.trample_step).round() as i64];
    let player_q = player.map(|q| [(q[0] / d.trample_step).round() as i64, (q[1] / d.trample_step).round() as i64]);
    let hole_q = hole.map(|(q, _)| [(q[0] / d.trample_step).round() as i64, (q[1] / d.trample_step).round() as i64]);
    let state = (cam_q, player_q, hole_q, true);
    if sward.last_state == Some(state) {
        return;
    }
    let outer = d.rings.last().map_or(0.0, |r| r[0]);
    let n = (outer / d.patch).ceil() as i64;
    let (ci, cj) = ((cam[0] / d.patch).floor() as i64, (cam[1] / d.patch).floor() as i64);
    let mut keep: GridMap<(i64, i64), ()> = GridMap::default();
    let mut dirty: Vec<(f64, i64, i64, usize, Option<[i64; 2]>, Option<[f64; 2]>, Option<([f64; 2], f64)>)> = Vec::new();
    for j in cj - n..=cj + n {
        for i in ci - n..=ci + n {
            let at = [i as f64 * d.patch, j as f64 * d.patch];
            let mid = [at[0] + d.patch / 2.0, at[1] + d.patch / 2.0];
            let r = (mid[0] - cam[0]).hypot(mid[1] - cam[1]);
            let Some(ring) = d.rings.iter().position(|x| r <= x[0]) else { continue };
            // trampled: the player within the patch or its trampling reach, at its step
            let near = player.filter(|q| (q[0] - mid[0]).abs() <= d.patch / 2.0 + d.trample && (q[1] - mid[1]).abs() <= d.patch / 2.0 + d.trample);
            let dug = hole.filter(|(q, r)| (q[0] - mid[0]).abs() <= d.patch / 2.0 + r && (q[1] - mid[1]).abs() <= d.patch / 2.0 + r);
            let tramp = near.or(dug.map(|h| h.0)).map(|q| [(q[0] / d.trample_step).round() as i64, (q[1] / d.trample_step).round() as i64]);
            keep.insert((i, j), ());
            if let Some((was, t, _)) = sward.shown.get(&(i, j)) {
                if *was == ring && *t == tramp {
                    continue;
                }
            }
            let area: Box2 = [at[0], at[1], at[0] + d.patch, at[1] + d.patch];
            if !index.has_lawn(area) {
                if let Some((_, _, Some((e, _)))) = sward.shown.remove(&(i, j)) {
                    commands.entity(e).despawn();
                }
                sward.shown.insert((i, j), (ring, tramp, None));
                continue;
            }
            dirty.push((r, i, j, ring, tramp, near, dug));
        }
    }
    // evict out-of-range patches first so memory stays bounded immediately
    let gone: Vec<(i64, i64)> = sward.shown.keys().filter(|k| !keep.contains_key(k)).copied().collect();
    for k in gone {
        if let Some((_, _, Some((e, _)))) = sward.shown.remove(&k) {
            commands.entity(e).despawn();
        }
    }
    // build nearest dirty patches in parallel within a per-frame budget to eliminate frame hitches
    dirty.sort_by(|a, b| a.0.total_cmp(&b.0));
    let has_more = dirty.len() > MAX_PATCHES_PER_FRAME;
    let batch = &dirty[..dirty.len().min(MAX_PATCHES_PER_FRAME)];
    use rayon::prelude::*;
    let ready: Vec<(i64, i64, usize, Option<[i64; 2]>, Option<Mesh>)> = batch
        .par_iter()
        .map(|&(_, i, j, ring, tramp, near, dug)| {
            let at = [i as f64 * d.patch, j as f64 * d.patch];
            let [_, density, wide] = d.rings[ring];
            let (m, sky) = patch(map, index, d, at, density, wide, near, dug);
            let mesh = (!m.positions.is_empty()).then(|| crate::stream::dynamic_mesh(m, Some(&sky)));
            (i, j, ring, tramp, mesh)
        })
        .collect();
    for (i, j, ring, tramp, mesh) in ready {
        let existing = sward.shown.remove(&(i, j)).and_then(|(_, _, eh)| eh);
        let slot = match (existing, mesh) {
            (Some((e, h)), Some(m)) => {
                // reuse entity and mesh asset id in place on trample/ring changes
                let _ = meshes.insert(h.id(), m);
                Some((e, h))
            }
            (None, Some(m)) => {
                let h = meshes.add(m);
                let e = commands
                    .spawn((Mesh3d(h.clone()), MeshMaterial3d(material.clone()), Transform::default(), bevy::light::NotShadowCaster))
                    .id();
                Some((e, h))
            }
            (Some((e, _)), None) => {
                commands.entity(e).despawn();
                None
            }
            (None, None) => None,
        };
        sward.shown.insert((i, j), (ring, tramp, slot));
    }
    sward.last_state = (!has_more).then_some(state);
}
