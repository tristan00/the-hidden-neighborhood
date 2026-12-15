//! fill/terrain: civil grading of coarse global DEMs (pixel_m > terrain.cell) under buildings and
//! non-bridge carriageways. Fine bare-earth LiDAR DTMs already resolve graded pads and road cuts
//! and are left untouched. On coarse DEMs, each building pad is levelled to its mean wall ground,
//! each non-bridge drivable carriageway is levelled across its width and grade-bounded along its
//! centreline (flatter through intersections so cross-streets stay within cross-fall bounds), and
//! the elevation delta is harmonically blended back to the original DEM over `blend_dist`.

use crate::Ctx;
use anyhow::Result;
use geo::{BoundingRect, Intersects, MultiPolygon};
use map::gx::{self, P};
use map::schema::{Map, Terrain};
use serde::Deserialize;
use std::collections::BTreeMap;

pub const NAME: &str = "terrain";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    pub max_grade: f64,
    pub junction_grade: f64,
    pub max_ground_slope: f64,
    pub node_snap: f64,
    pub blend_dist: f64,
    pub grade_iters: usize,
    pub blend_iters: usize,
}

impl Def {
    pub fn load() -> Result<Def> {
        map::defs::load("fill/terrain")
    }
}

pub fn run(c: &mut Ctx) -> Result<()> {
    let Some(pixel_m) = c.ledger.params.get("terrain.pixel_m").and_then(|p| p.value.as_f64()) else {
        return Ok(());
    };
    let Some(cell) = c.map.terrain.as_ref().map(|t| t.cell) else {
        return Ok(());
    };
    if pixel_m <= cell {
        return Ok(());
    }
    let d = Def::load()?;
    let graded = grade_map(c.map, &d);
    if graded > 0 {
        c.ledger.infer("terrain: coarse-DEM nodes graded for roads and building pads (fill/terrain)", graded);
    }
    Ok(())
}

/// sample a polyline every `step` m (both ends included)
fn along(l: &[P], step: f64) -> Vec<P> {
    let len = gx::length(l);
    if len <= 0.0 {
        return l.first().copied().into_iter().collect();
    }
    let n = (len / step).ceil().max(1.0) as usize;
    (0..=n).map(|i| gx::along(l, len * i as f64 / n as f64).0).collect()
}

/// mean ground elevation under a building's rings, sampled one terrain cell apart
fn building_mean_z(tr: &Terrain, rings: &[Vec<[f64; 2]>]) -> Option<f64> {
    let (mut sum, mut count) = (0.0, 0usize);
    for r in rings {
        let pts: Vec<P> = r.iter().map(|q| P { x: q[0], y: q[1] }).collect();
        for p in along(&pts, tr.cell) {
            sum += tr.at([p.x, p.y]);
            count += 1;
        }
    }
    (count > 0).then(|| sum / count as f64)
}

/// grade `map.terrain` in place for non-bridge drivable streets and building pads; returns count of
/// pinned terrain nodes modified
pub fn grade_map(map: &mut Map, d: &Def) -> usize {
    let Some(orig_tr) = map.terrain.clone() else {
        return 0;
    };
    let (nx, ny, cell, x0, y0) = (orig_tr.nx, orig_tr.ny, orig_tr.cell, orig_tr.x0, orig_tr.y0);
    let n_nodes = nx * ny;
    if n_nodes == 0 {
        return 0;
    }

    // bridge decks: roads underneath a bridge deck are excluded from bridge checks, and bridge
    // streets themselves do not carve terrain
    let decks = gx::union_all(
        &map.streets
            .iter()
            .filter(|s| s.bridge && !s.context && s.line.len() >= 2)
            .map(|s| {
                let l: Vec<P> = s.line.iter().map(|q| P { x: q[0], y: q[1] }).collect();
                gx::strip(&l, s.half[0], s.half[1])
            })
            .collect::<Vec<_>>(),
    );

    // 1. Build a unified road-network graph from non-bridge drivable streets so junctions agree
    let snap = d.node_snap.max(1e-3);
    let mut node_of: BTreeMap<(i64, i64), usize> = BTreeMap::new();
    let mut nodes: Vec<(P, f64)> = vec![];
    let mut edges: Vec<(usize, usize, f64, bool, usize)> = vec![]; // (u, v, len, is_junction_edge, street_idx)
    let mut street_chains: Vec<(usize, Vec<usize>)> = vec![]; // (street_idx, node_ids)
    let mut endpoint_deg: BTreeMap<usize, usize> = BTreeMap::new();

    let mut get_node = |p: P, z: f64| -> usize {
        let k = ((p.x / snap).round() as i64, (p.y / snap).round() as i64);
        if let Some(&id) = node_of.get(&k) {
            id
        } else {
            let id = nodes.len();
            nodes.push((p, z));
            node_of.insert(k, id);
            id
        }
    };

    for (si, s) in map.streets.iter().enumerate() {
        if s.bridge || s.context || s.lanes == 0 || s.line.len() < 2 {
            continue;
        }
        let pts: Vec<P> = s.line.iter().map(|q| P { x: q[0], y: q[1] }).collect();
        let sampled = along(&pts, cell);
        let mut chain: Vec<usize> = Vec::with_capacity(sampled.len());
        for p in sampled {
            let id = get_node(p, orig_tr.at([p.x, p.y]));
            if chain.last().copied() != Some(id) {
                chain.push(id);
            }
        }
        if chain.len() >= 2 {
            *endpoint_deg.entry(chain[0]).or_default() += 1;
            *endpoint_deg.entry(*chain.last().unwrap()).or_default() += 1;
            street_chains.push((si, chain));
        }
    }
    drop(get_node);
    for (si, chain) in &street_chains {
        for w in chain.windows(2) {
            let len = gx::dist(nodes[w[0]].0, nodes[w[1]].0);
            if len > 0.0 {
                edges.push((w[0], w[1], len, false, *si));
            }
        }
    }

    // identify junction nodes (degree >= 3, or shared endpoint of 2 streets meeting at an angle)
    let mut deg = vec![0usize; nodes.len()];
    let mut adj: Vec<Vec<usize>> = vec![vec![]; nodes.len()];
    for &(u, v, _, _, _) in &edges {
        deg[u] += 1;
        deg[v] += 1;
        adj[u].push(v);
        adj[v].push(u);
    }
    let mut is_junction = vec![false; nodes.len()];
    for (u, nbs) in adj.iter().enumerate() {
        if deg[u] >= 3 {
            is_junction[u] = true;
        } else if deg[u] == 2 && endpoint_deg.get(&u).copied().unwrap_or(0) >= 2 {
            let d0 = gx::norm(gx::sub(nodes[nbs[0]].0, nodes[u].0));
            let d1 = gx::norm(gx::sub(nodes[nbs[1]].0, nodes[u].0));
            // nearly straight continuation has dot ≈ -1; sharper turn (> 30 deg) is a corner/junction
            if gx::dot(d0, d1) > -0.866 {
                is_junction[u] = true;
            }
        }
    }
    // mark edges within intersection footprint of a junction OR whose carriageway runs close to
    // another street's carriageway (e.g. acute V-junctions) so overlapping roads share a flat grade
    let junction_pts: Vec<P> = is_junction.iter().enumerate().filter(|(_, &j)| j).map(|(u, _)| nodes[u].0).collect();
    let max_half = map.streets.iter().filter(|s| !s.bridge && !s.context && s.lanes > 0).map(|s| s.half[0].max(s.half[1])).fold(0.0f64, f64::max);
    let junc_r = (max_half * 2.0 + cell * 2.0).max(cell * 3.0);
    let mut node_in_junc = vec![false; nodes.len()];
    for (u, &(p, _)) in nodes.iter().enumerate() {
        if junction_pts.iter().any(|&jp| gx::dist(p, jp) <= junc_r) {
            node_in_junc[u] = true;
        }
    }
    let street_lines: Vec<(usize, f64, Vec<P>)> = street_chains
        .iter()
        .map(|(si, chain)| {
            let s = &map.streets[*si];
            (*si, s.half[0].max(s.half[1]), chain.iter().map(|&u| nodes[u].0).collect())
        })
        .collect();
    for e in &mut edges {
        if node_in_junc[e.0] || node_in_junc[e.1] {
            e.3 = true;
            continue;
        }
        let mid = gx::lerp(nodes[e.0].0, nodes[e.1].0, 0.5);
        let my_hw = map.streets[e.4].half[0].max(map.streets[e.4].half[1]);
        if street_lines.iter().any(|(osi, ohw, line)| *osi != e.4 && gx::line_dist(mid, line) <= my_hw + ohw + cell * 2.0) {
            e.3 = true;
        }
    }

    // project road-network elevations to satisfy longitudinal grade bounds (flatter at junctions)
    let mut node_z: Vec<f64> = nodes.iter().map(|(_, z)| *z).collect();
    for _ in 0..d.grade_iters {
        let mut max_viol = 0.0f64;
        for &(u, v, len, junc, _) in &edges {
            let lim = (if junc { d.junction_grade } else { d.max_grade }) * len;
            let dz = node_z[v] - node_z[u];
            let viol = dz.abs() - lim;
            if viol > 0.0 {
                max_viol = max_viol.max(viol);
                let shift = 0.5 * viol * dz.signum();
                node_z[u] += shift;
                node_z[v] -= shift;
            }
        }
        if max_viol < 1e-4 {
            break;
        }
    }

    // 2. Pin terrain nodes for graded carriageways: only the 4 corners of grid cells that actually
    // intersect the carriageway strip (exact support of bilinear `tr.at` on the carriageway, so
    // road pins never spill out into adjacent gardens)
    let mut road_sum = vec![0.0f64; n_nodes];
    let mut road_wt = vec![0.0f64; n_nodes];
    let half_cell_diag = cell * 0.5 * std::f64::consts::SQRT_2;
    for &(si, ref chain) in &street_chains {
        let s = &map.streets[si];
        let max_hw = s.half[0].max(s.half[1]);
        let pad = max_hw + half_cell_diag;
        for w in chain.windows(2) {
            let (a, b) = (nodes[w[0]].0, nodes[w[1]].0);
            let (za, zb) = (node_z[w[0]], node_z[w[1]]);
            let seg = gx::sub(b, a);
            let seg_len = gx::dist(a, b);
            if seg_len <= 0.0 {
                continue;
            }
            let dir = gx::mul(seg, 1.0 / seg_len);
            let i0 = (((a.x.min(b.x) - pad - x0) / cell).floor().max(0.0) as usize).min(nx.saturating_sub(2));
            let i1 = (((a.x.max(b.x) + pad - x0) / cell).ceil().max(0.0) as usize).min(nx.saturating_sub(1));
            let j0 = (((a.y.min(b.y) - pad - y0) / cell).floor().max(0.0) as usize).min(ny.saturating_sub(2));
            let j1 = (((a.y.max(b.y) + pad - y0) / cell).ceil().max(0.0) as usize).min(ny.saturating_sub(1));
            for j in j0..j1 {
                let cy = y0 + (j as f64 + 0.5) * cell;
                for i in i0..i1 {
                    let c = P { x: x0 + (i as f64 + 0.5) * cell, y: cy };
                    if !decks.0.is_empty() && geo::Contains::contains(&decks, &geo::Point(c)) {
                        continue;
                    }
                    let (qc, _) = gx::seg_closest(c, a, b);
                    let side_c = if gx::cross(dir, gx::sub(c, qc)) >= 0.0 { 0 } else { 1 };
                    if gx::dist(c, qc) > s.half[side_c] + half_cell_diag {
                        continue;
                    }
                    for (ci, cj) in [(i, j), (i + 1, j), (i, j + 1), (i + 1, j + 1)] {
                        let p = P { x: x0 + ci as f64 * cell, y: y0 + cj as f64 * cell };
                        let (q, t) = gx::seg_closest(p, a, b);
                        let z_here = za + (zb - za) * t;
                        let wt = 1.0 / (gx::dist(p, q) + 0.25);
                        let k = cj * nx + ci;
                        road_sum[k] += z_here * wt;
                        road_wt[k] += wt;
                    }
                }
            }
        }
    }

    // 3. Pin terrain nodes for building pads (all 4 corners of every cell touching a building).
    // Keep track of each building's own pad so adjacent pads / road-adjacent pads can be
    // height-harmonised if they would otherwise leave an unsupported cliff across a 1-2 cell gap.
    let mut road_pinned = vec![false; n_nodes];
    let mut pinned = vec![false; n_nodes];
    let mut target_z = vec![0.0f64; n_nodes];
    for k in 0..n_nodes {
        if road_wt[k] > 0.0 {
            road_pinned[k] = true;
            pinned[k] = true;
            target_z[k] = road_sum[k] / road_wt[k];
        }
    }
    struct Pad {
        nodes: Vec<usize>,
        z: f64,
    }
    let mut pads: Vec<Pad> = vec![];
    for b in &map.buildings {
        if b.rings.is_empty() || b.eave <= b.base {
            continue;
        }
        let Some(mean_z) = building_mean_z(&orig_tr, &b.rings) else {
            continue;
        };
        let poly: MultiPolygon = gx::poly_of(&b.rings);
        let Some(bb) = poly.bounding_rect() else {
            continue;
        };
        let i0 = (((bb.min().x - x0) / cell).floor().max(0.0) as usize).min(nx.saturating_sub(2));
        let i1 = (((bb.max().x - x0) / cell).ceil().max(0.0) as usize).min(nx.saturating_sub(1));
        let j0 = (((bb.min().y - y0) / cell).floor().max(0.0) as usize).min(ny.saturating_sub(2));
        let j1 = (((bb.max().y - y0) / cell).ceil().max(0.0) as usize).min(ny.saturating_sub(1));
        let mut bld_nodes: Vec<usize> = vec![];
        for j in j0..j1 {
            let cy0 = y0 + j as f64 * cell;
            let cy1 = cy0 + cell;
            for i in i0..i1 {
                let cx0 = x0 + i as f64 * cell;
                let cx1 = cx0 + cell;
                let cell_rect = geo::Rect::new(geo::coord! { x: cx0, y: cy0 }, geo::coord! { x: cx1, y: cy1 });
                if poly.intersects(&cell_rect) {
                    for (ci, cj) in [(i, j), (i + 1, j), (i, j + 1), (i + 1, j + 1)] {
                        bld_nodes.push(cj * nx + ci);
                    }
                }
            }
        }
        bld_nodes.sort_unstable();
        bld_nodes.dedup();
        if bld_nodes.is_empty() {
            continue;
        }
        let road_z: Vec<f64> = bld_nodes.iter().filter(|&&k| road_pinned[k]).map(|&k| target_z[k]).collect();
        let pad_z = if !road_z.is_empty() {
            road_z.iter().sum::<f64>() / road_z.len() as f64
        } else {
            mean_z
        };
        pads.push(Pad { nodes: bld_nodes, z: pad_z });
    }
    // Map each grid node to the pad owning it (when not road-pinned), then harmonise nearby pad
    // elevations within 2 cells of a road pin or another pad so no 2 m garden gap gets a cliff
    // steeper than `max_ground_slope`.
    let mut node_pad: Vec<Option<usize>> = vec![None; n_nodes];
    for (pi, pad) in pads.iter().enumerate() {
        for &k in &pad.nodes {
            if !road_pinned[k] && node_pad[k].is_none() {
                node_pad[k] = Some(pi);
            }
        }
    }
    let mut pad_road_links: Vec<(usize, f64, f64)> = vec![]; // (pad_idx, road_z, max_dz)
    let mut pad_pad_links: Vec<(usize, usize, f64)> = vec![]; // (pi, pj, max_dz)
    for (pi, pad) in pads.iter().enumerate() {
        for &k in &pad.nodes {
            let (i, j) = (k % nx, k / nx);
            for dj in -2..=2isize {
                for di in -2..=2isize {
                    if di == 0 && dj == 0 {
                        continue;
                    }
                    let (ni, nj) = (i as isize + di, j as isize + dj);
                    if ni < 0 || nj < 0 || ni as usize >= nx || nj as usize >= ny {
                        continue;
                    }
                    let nk = nj as usize * nx + ni as usize;
                    let max_dz = d.max_ground_slope * cell * ((di * di + dj * dj) as f64).sqrt();
                    if road_pinned[nk] {
                        pad_road_links.push((pi, target_z[nk], max_dz));
                    } else if let Some(pj) = node_pad[nk] {
                        if pi < pj {
                            pad_pad_links.push((pi, pj, max_dz));
                        }
                    }
                }
            }
        }
    }
    for _ in 0..80 {
        let mut max_viol = 0.0f64;
        for &(pi, rz, max_dz) in &pad_road_links {
            let diff = pads[pi].z - rz;
            let viol = diff.abs() - max_dz;
            if viol > 0.0 {
                max_viol = max_viol.max(viol);
                pads[pi].z -= viol * diff.signum();
            }
        }
        for &(pi, pj, max_dz) in &pad_pad_links {
            let diff = pads[pj].z - pads[pi].z;
            let viol = diff.abs() - max_dz;
            if viol > 0.0 {
                max_viol = max_viol.max(viol);
                let shift = 0.5 * viol * diff.signum();
                pads[pi].z += shift;
                pads[pj].z -= shift;
            }
        }
        if max_viol < 1e-4 {
            break;
        }
    }
    let mut bld_sum = vec![0.0f64; n_nodes];
    let mut bld_cnt = vec![0u32; n_nodes];
    for pad in &pads {
        for &k in &pad.nodes {
            bld_sum[k] += pad.z;
            bld_cnt[k] += 1;
        }
    }
    for k in 0..n_nodes {
        if !pinned[k] && bld_cnt[k] > 0 {
            pinned[k] = true;
            target_z[k] = bld_sum[k] / bld_cnt[k] as f64;
        }
    }

    let pinned_count = pinned.iter().filter(|&&p| p).count();
    if pinned_count == 0 {
        return 0;
    }

    // 4. Harmonic relaxation of elevation delta `dz = z - z_orig` on unpinned transition nodes
    // within `blend_dist` of pinned nodes; nodes beyond `blend_dist` stay at `dz = 0`
    let blend_steps = (d.blend_dist / cell).ceil().max(1.0) as u16;
    let mut dist_cells = vec![u16::MAX; n_nodes];
    let mut queue = std::collections::VecDeque::with_capacity(pinned_count * 2);
    for k in 0..n_nodes {
        if pinned[k] {
            dist_cells[k] = 0;
            queue.push_back(k);
        }
    }
    while let Some(k) = queue.pop_front() {
        let nd = dist_cells[k] + 1;
        if nd > blend_steps {
            continue;
        }
        let (i, j) = (k % nx, k / nx);
        for (ni, nj) in [(i.wrapping_sub(1), j), (i + 1, j), (i, j.wrapping_sub(1)), (i, j + 1)] {
            if ni < nx && nj < ny {
                let nk = nj * nx + ni;
                if dist_cells[nk] > nd {
                    dist_cells[nk] = nd;
                    queue.push_back(nk);
                }
            }
        }
    }

    let mut dz = vec![0.0f64; n_nodes];
    let mut free_nodes = Vec::new();
    for k in 0..n_nodes {
        if pinned[k] {
            dz[k] = target_z[k] - orig_tr.z[k] as f64;
        } else if dist_cells[k] < blend_steps {
            let (i, j) = (k % nx, k / nx);
            if i > 0 && j > 0 && i + 1 < nx && j + 1 < ny {
                free_nodes.push(k);
            }
        }
    }

    // Gauss-Seidel relaxation of Laplace's equation on free transition nodes
    for _ in 0..d.blend_iters {
        let mut max_change = 0.0f64;
        for &k in &free_nodes {
            let next = 0.25 * (dz[k - 1] + dz[k + 1] + dz[k - nx] + dz[k + nx]);
            let diff = (next - dz[k]).abs();
            if diff > max_change {
                max_change = diff;
            }
            dz[k] = next;
        }
        if max_change < 1e-4 {
            break;
        }
    }

    let mut z_final: Vec<f64> = (0..n_nodes).map(|k| orig_tr.z[k] as f64 + dz[k]).collect();
    // 5. Enforce maximum unsupported ground slope on unpinned transition nodes so grading a road
    // or building pad never creates an unsupported cliff in an adjacent yard or garden
    let lim = d.max_ground_slope * cell;
    for _ in 0..d.blend_iters {
        let mut max_viol = 0.0f64;
        for j in 0..ny {
            for i in 0..nx {
                let k = j * nx + i;
                for (ni, nj) in [(i + 1, j), (i, j + 1)] {
                    if ni >= nx || nj >= ny {
                        continue;
                    }
                    let nk = nj * nx + ni;
                    if pinned[k] && pinned[nk] {
                        continue;
                    }
                    let diff = z_final[nk] - z_final[k];
                    let viol = diff.abs() - lim;
                    if viol > 0.0 {
                        max_viol = max_viol.max(viol);
                        let s = diff.signum();
                        match (pinned[k], pinned[nk]) {
                            (true, false) => z_final[nk] -= viol * s,
                            (false, true) => z_final[k] += viol * s,
                            (false, false) => {
                                z_final[k] += 0.5 * viol * s;
                                z_final[nk] -= 0.5 * viol * s;
                            }
                            (true, true) => {}
                        }
                    }
                }
            }
        }
        if max_viol < 1e-4 {
            break;
        }
    }

    let tr = map.terrain.as_mut().expect("terrain checked above");
    for k in 0..n_nodes {
        tr.z[k] = z_final[k] as f32;
    }
    pinned_count
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::schema::{Building, Street};

    fn steep_map() -> Map {
        // 40m x 40m grid with steep 0.60 east-west slope (60% grade!)
        let cell = 2.0;
        let (nx, ny) = (21, 21);
        let (x0, y0) = (-20.0, -20.0);
        let mut z = Vec::with_capacity(nx * ny);
        for _j in 0..ny {
            for i in 0..nx {
                let x = x0 + i as f64 * cell;
                z.push((0.60 * x) as f32);
            }
        }
        let mut m = Map::default();
        m.meta.half_size = 20.0;
        m.terrain = Some(Terrain { cell, x0, y0, nx, ny, datum: 20.0, z, filled: vec![] });
        // north-south street along x = 0 (initially has 0.60 cross-fall!)
        let mut s_ns = Street::default();
        s_ns.id = 0;
        s_ns.lanes = 2;
        s_ns.half = [3.5, 3.5];
        s_ns.line = vec![[0.0, -18.0], [0.0, 0.0], [0.0, 18.0]];
        // east-west street meeting it at (0, 0) (initially has 0.60 longitudinal grade!)
        let mut s_ew = Street::default();
        s_ew.id = 1;
        s_ew.lanes = 2;
        s_ew.half = [3.5, 3.5];
        s_ew.line = vec![[0.0, 0.0], [18.0, 0.0]];
        m.streets = vec![s_ns, s_ew];
        // building sitting at x in [-16, -8], y in [-6, 6] (initially 4.8m span across walls!)
        let mut b = Building::default();
        b.id = 0;
        b.base = 0.0;
        b.eave = 6.0;
        b.levels = 2.0;
        b.rings = vec![vec![[-16.0, -6.0], [-8.0, -6.0], [-8.0, 6.0], [-16.0, 6.0], [-16.0, -6.0]]];
        m.buildings = vec![b];
        m
    }

    #[test]
    fn coarse_dem_grading_levels_buildings_and_bounds_street_slopes() {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let mut m = steep_map();
        let d = Def { max_grade: 0.28, junction_grade: 0.05, max_ground_slope: 0.85, node_snap: 0.5, blend_dist: 24.0, grade_iters: 1000, blend_iters: 200 };
        let graded = grade_map(&mut m, &d);
        assert!(graded > 0);
        let tr = m.terrain.as_ref().unwrap();

        // Building pad walls sit flat at mean elevation (~-7.2 m)
        let wall_zs: Vec<f64> = m.buildings[0].rings[0].iter().map(|p| tr.at(*p)).collect();
        let span = wall_zs.iter().cloned().fold(f64::NEG_INFINITY, f64::max) - wall_zs.iter().cloned().fold(f64::INFINITY, f64::min);
        assert!(span < 0.05, "expected flat building pad, got span {span:.3} m");

        // North-south street cross-fall stays within 0.12 everywhere
        for y in (-16..=16).step_by(2) {
            let cf = (tr.at([3.5, y as f64]) - tr.at([-3.5, y as f64])).abs() / 7.0;
            assert!(cf <= 0.12, "cross-fall at y={y} was {cf:.3}");
        }

        // East-west street longitudinal grade stays within 0.31 everywhere
        for x in (0..16).step_by(2) {
            let g = (tr.at([(x + 2) as f64, 0.0]) - tr.at([x as f64, 0.0])).abs() / 2.0;
            assert!(g <= 0.31, "grade at x={x} was {g:.3}");
        }
    }
}
