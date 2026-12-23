use super::retain::{edge_key, segs_intersect, synthesize_steep_retaining_walls, terrace_retaining_walls};
use super::{along, building_mean_z, effective_step_limit, Def};
use geo::{BoundingRect, Intersects, MultiPolygon};
use map::gx::{self, P};
use map::schema::Map;
use std::collections::BTreeMap;

pub(super) fn grade_and_retain(synthesize: bool, map: &mut Map, d: &Def) -> (usize, usize, usize, usize) {
    let Some(orig_tr) = map.terrain.clone() else {
        return (0, 0, 0, 0);
    };
    let (nx, ny, cell, x0, y0) = (orig_tr.nx, orig_tr.ny, orig_tr.cell, orig_tr.x0, orig_tr.y0);
    let n_nodes = nx * ny;
    if n_nodes == 0 {
        return (0, 0, 0, 0);
    }
    let lim = effective_step_limit(d, cell);

    let mut deck_polys: Vec<MultiPolygon> = map
        .streets
        .iter()
        .filter(|s| s.bridge && !s.context && s.line.len() >= 2)
        .map(|s| {
            let l: Vec<P> = s.line.iter().map(|q| P { x: q[0], y: q[1] }).collect();
            gx::strip(&l, s.half[0], s.half[1])
        })
        .collect();
    for br in &map.bridges {
        if !br.rings.is_empty() {
            deck_polys.push(gx::poly_of(&br.rings));
        }
    }
    let decks = gx::union_all(&deck_polys);

    let snap = d.node_snap.max(1e-3);
    let mut node_of: BTreeMap<(i64, i64), usize> = BTreeMap::new();
    let mut nodes: Vec<(P, f64)> = vec![];
    let mut edges: Vec<(usize, usize, f64, bool, usize)> = vec![];
    let mut street_chains: Vec<(usize, Vec<usize>)> = vec![];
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
            if gx::dot(d0, d1) > -0.866 {
                is_junction[u] = true;
            }
        }
    }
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

    let rail_decks: Vec<_> = map.bridges.iter().filter(|b| b.kind == "rail" && b.line.len() >= 2)
        .map(|b| (gx::poly_of(&b.rings), crate::common::line(&b.line))).collect();
    let mut rail_nodes: Vec<(P, f64)> = Vec::new();
    let mut rail_node_of: BTreeMap<(i64, i64), usize> = BTreeMap::new();
    let mut rail_chains: Vec<(f64, Vec<usize>)> = Vec::new();
    let mut rail_edges: Vec<(usize, usize, f64)> = Vec::new();
    for r in &map.rails {
        if r.in_street || r.line.len() < 2 {
            continue;
        }
        let pts: Vec<P> = r.line.iter().map(|q| P { x: q[0], y: q[1] }).collect();
        let sampled = along(&pts, cell);
        let half_w = (r.gauge.max(1.0) * 0.5 + 1.15).clamp(1.6, 2.5);
        let mut run: Vec<usize> = Vec::new();
        for (i, &p) in sampled.iter().enumerate() {
            let u = gx::norm(gx::sub(sampled[(i + 1).min(sampled.len() - 1)], sampled[i.saturating_sub(1)]));
            let on_bridge = rail_decks.iter().any(|(deck, axis)| {
                if !geo::Contains::contains(deck, &geo::Point(p)) {
                    return false;
                }
                let (_, _, j) = gx::line_closest(p, axis);
                let v = gx::norm(gx::sub(axis[j + 1], axis[j]));
                map::schema::Bridge::follows_track([u.x, u.y], [v.x, v.y])
            });
            if on_bridge {
                if run.len() >= 2 {
                    rail_chains.push((half_w, std::mem::take(&mut run)));
                } else {
                    run.clear();
                }
                continue;
            }
            let k = ((p.x / snap).round() as i64, (p.y / snap).round() as i64);
            let id = if let Some(&id) = rail_node_of.get(&k) {
                id
            } else {
                let id = rail_nodes.len();
                rail_nodes.push((p, orig_tr.at([p.x, p.y])));
                rail_node_of.insert(k, id);
                id
            };
            if run.last().copied() != Some(id) {
                run.push(id);
            }
        }
        if run.len() >= 2 {
            rail_chains.push((half_w, run));
        }
    }
    for (_, chain) in &rail_chains {
        for w in chain.windows(2) {
            let len = gx::dist(rail_nodes[w[0]].0, rail_nodes[w[1]].0);
            if len > 0.0 {
                rail_edges.push((w[0], w[1], len));
            }
        }
    }
    let rail_grade = d.max_grade.min(0.08);
    let mut rail_z: Vec<f64> = rail_nodes.iter().map(|(_, z)| *z).collect();
    for _ in 0..d.grade_iters {
        let mut max_viol = 0.0f64;
        for &(u, v, len) in &rail_edges {
            let lim = rail_grade * len;
            let dz = rail_z[v] - rail_z[u];
            let viol = dz.abs() - lim;
            if viol > 0.0 {
                max_viol = max_viol.max(viol);
                let shift = 0.5 * viol * dz.signum();
                rail_z[u] += shift;
                rail_z[v] -= shift;
            }
        }
        if max_viol < 1e-4 {
            break;
        }
    }

    let mut road_sum = vec![0.0f64; n_nodes];
    let mut road_wt = vec![0.0f64; n_nodes];
    let half_cell_diag = cell * 0.5 * std::f64::consts::SQRT_2;
    for &(si, ref chain) in &street_chains {
        let s = &map.streets[si];
        let side_reach = |side: usize| -> f64 {
            s.half[side] + if s.sidewalk[side] > 0.0 { s.verge[side] + s.sidewalk[side] } else { 0.0 }
        };
        let max_hw = side_reach(0).max(side_reach(1));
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
                    if gx::dist(c, qc) > side_reach(side_c) + half_cell_diag {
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

    let mut rail_sum = vec![0.0f64; n_nodes];
    let mut rail_wt = vec![0.0f64; n_nodes];
    for &(half_w, ref chain) in &rail_chains {
        let pad = half_w + half_cell_diag;
        for w in chain.windows(2) {
            let (a, b) = (rail_nodes[w[0]].0, rail_nodes[w[1]].0);
            let (za, zb) = (rail_z[w[0]], rail_z[w[1]]);
            if gx::dist(a, b) <= 0.0 {
                continue;
            }
            let i0 = (((a.x.min(b.x) - pad - x0) / cell).floor().max(0.0) as usize).min(nx.saturating_sub(2));
            let i1 = (((a.x.max(b.x) + pad - x0) / cell).ceil().max(0.0) as usize).min(nx.saturating_sub(1));
            let j0 = (((a.y.min(b.y) - pad - y0) / cell).floor().max(0.0) as usize).min(ny.saturating_sub(2));
            let j1 = (((a.y.max(b.y) + pad - y0) / cell).ceil().max(0.0) as usize).min(ny.saturating_sub(1));
            for j in j0..j1 {
                let cy = y0 + (j as f64 + 0.5) * cell;
                for i in i0..i1 {
                    let c = P { x: x0 + (i as f64 + 0.5) * cell, y: cy };
                    let (qc, _) = gx::seg_closest(c, a, b);
                    if gx::dist(c, qc) > half_w + half_cell_diag {
                        continue;
                    }
                    for (ci, cj) in [(i, j), (i + 1, j), (i, j + 1), (i + 1, j + 1)] {
                        let p = P { x: x0 + ci as f64 * cell, y: y0 + cj as f64 * cell };
                        let (q, t) = gx::seg_closest(p, a, b);
                        let z_here = za + (zb - za) * t;
                        let wt = 1.0 / (gx::dist(p, q) + 0.25);
                        let k = cj * nx + ci;
                        rail_sum[k] += z_here * wt;
                        rail_wt[k] += wt;
                    }
                }
            }
        }
    }

    let mut road_pinned = vec![false; n_nodes];
    let mut pinned = vec![false; n_nodes];
    let mut target_z = vec![0.0f64; n_nodes];
    for k in 0..n_nodes {
        if road_wt[k] > 0.0 {
            road_pinned[k] = true;
            pinned[k] = true;
            target_z[k] = road_sum[k] / road_wt[k];
        } else if rail_wt[k] > 0.0 {
            road_pinned[k] = true;
            pinned[k] = true;
            target_z[k] = rail_sum[k] / rail_wt[k];
        }
    }

    let mut abut_sum = vec![0.0f64; n_nodes];
    let mut abut_wt = vec![0.0f64; n_nodes];
    for br in &map.bridges {
        if br.line.len() < 2 {
            continue;
        }
        let bpts: Vec<P> = br.line.iter().map(|q| P { x: q[0], y: q[1] }).collect();
        let hw = br
            .rings
            .iter()
            .flatten()
            .map(|q| gx::line_dist(P { x: q[0], y: q[1] }, &bpts))
            .fold(0.0f64, f64::max)
            .clamp(2.5, 10.0);
        let apron_len = (cell * 2.5).clamp(5.0, 10.0);
        let ends = [
            (bpts[0], bpts[1], br.deck.first().copied().unwrap_or(0.0)),
            (bpts[bpts.len() - 1], bpts[bpts.len() - 2], br.deck.last().copied().unwrap_or(0.0)),
        ];
        for (end_p, inner_p, end_deck) in ends {
            let dir_out = gx::norm(gx::sub(end_p, inner_p));
            if gx::len(dir_out) <= 1e-4 {
                continue;
            }
            let mut abut_z = None;
            let mut best_d = cell * 1.5;
            for (_, chain) in &street_chains {
                let Some((&u0, &u1)) = chain.first().zip(chain.get(1)) else { continue };
                let Some((&v1, &v0)) = chain.get(chain.len() - 2).zip(chain.last()) else { continue };
                for (ep, np) in [(u0, u1), (v0, v1)] {
                    let d_end = gx::dist(nodes[ep].0, end_p);
                    if d_end < best_d {
                        let u_st = gx::norm(gx::sub(nodes[np].0, nodes[ep].0));
                        if gx::dot(u_st, dir_out).abs() >= 0.55 {
                            best_d = d_end;
                            abut_z = Some(node_z[ep]);
                        }
                    }
                }
            }
            if abut_z.is_none() {
                for mult in [1.0, 2.0, 0.5] {
                    let probe = gx::add(end_p, gx::mul(dir_out, cell * mult));
                    let ci = ((probe.x - x0) / cell).round().clamp(0.0, (nx - 1) as f64) as usize;
                    let cj = ((probe.y - y0) / cell).round().clamp(0.0, (ny - 1) as f64) as usize;
                    let k = cj * nx + ci;
                    if road_pinned[k] {
                        abut_z = Some(target_z[k]);
                        break;
                    }
                }
            }
            let az = abut_z.unwrap_or_else(|| orig_tr.at([end_p.x, end_p.y]) + end_deck.clamp(-0.5, 0.8));
            let lat_lim = hw + cell * 1.25;
            let i0 = (((end_p.x - apron_len - lat_lim - x0) / cell).floor().max(0.0) as usize).min(nx.saturating_sub(1));
            let i1 = (((end_p.x + apron_len + lat_lim - x0) / cell).ceil().max(0.0) as usize).min(nx.saturating_sub(1));
            let j0 = (((end_p.y - apron_len - lat_lim - y0) / cell).floor().max(0.0) as usize).min(ny.saturating_sub(1));
            let j1 = (((end_p.y + apron_len + lat_lim - y0) / cell).ceil().max(0.0) as usize).min(ny.saturating_sub(1));
            for j in j0..=j1 {
                for i in i0..=i1 {
                    let k = j * nx + i;
                    if pinned[k] {
                        continue;
                    }
                    let p = P { x: x0 + i as f64 * cell, y: y0 + j as f64 * cell };
                    if !decks.0.is_empty() && geo::Contains::contains(&decks, &geo::Point(p)) {
                        continue;
                    }
                    let rel = gx::sub(p, end_p);
                    let s = gx::dot(rel, dir_out);
                    let lat = gx::cross(dir_out, rel).abs();
                    if s >= -cell * 0.25 && s <= cell * 1.25 && lat <= hw + 0.5 {
                        let w = 1.0 / (lat + 0.5);
                        abut_sum[k] += az * w;
                        abut_wt[k] += w;
                    }
                }
            }
        }
    }
    for k in 0..n_nodes {
        if !pinned[k] && abut_wt[k] > 0.0 {
            road_pinned[k] = true;
            pinned[k] = true;
            target_z[k] = abut_sum[k] / abut_wt[k];
        }
    }
    let wall_segs: Vec<(P, P)> = map
        .barriers
        .iter()
        .filter(|b| b.kind == "retaining_wall" && b.line.len() >= 2)
        .flat_map(|b| b.line.windows(2).map(|w| (P { x: w[0][0], y: w[0][1] }, P { x: w[1][0], y: w[1][1] })))
        .collect();
    let link_crosses_wall = |k: usize, nk: usize| -> bool {
        if wall_segs.is_empty() {
            return false;
        }
        let pk = P { x: x0 + (k % nx) as f64 * cell, y: y0 + (k / nx) as f64 * cell };
        let pnk = P { x: x0 + (nk % nx) as f64 * cell, y: y0 + (nk / nx) as f64 * cell };
        wall_segs.iter().any(|&(a, b)| segs_intersect(pk, pnk, a, b))
    };
    struct Pad {
        measured: bool,
        nodes: Vec<usize>,
        z: f64,
        mean_z: f64,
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
        let (mut z_lo, mut z_hi) = (f64::INFINITY, f64::NEG_INFINITY);
        for &k in &bld_nodes {
            let v = orig_tr.z[k] as f64;
            z_lo = z_lo.min(v);
            z_hi = z_hi.max(v);
        }
        if z_hi - z_lo > 8.0 {
            continue;
        }
        let road_z: Vec<f64> = bld_nodes.iter().filter(|&&k| road_pinned[k]).map(|&k| target_z[k]).collect();
        let measured = b.ground.filter(|z| {
            let mut support = 0;
            let mut samples = 0;
            for ring in &b.rings {
                for p in along(&crate::common::line(ring), cell) {
                    if p.x < x0 || p.y < y0 || p.x > x0 + (nx - 1) as f64 * cell || p.y > y0 + (ny - 1) as f64 * cell {
                        continue;
                    }
                    samples += 1;
                    support += usize::from((orig_tr.at([p.x, p.y]) - z).abs() <= 0.75);
                }
            }
            samples > 0 && support * 3 >= samples
        });
        let pad_z = if let Some(z) = measured {
            z
        } else if !road_z.is_empty() {
            road_z.iter().sum::<f64>() / road_z.len() as f64
        } else {
            mean_z
        };
        pads.push(Pad { measured: measured.is_some(), nodes: bld_nodes, z: pad_z, mean_z });
    }
    let mut node_pad: Vec<Option<usize>> = vec![None; n_nodes];
    for (pi, pad) in pads.iter().enumerate() {
        for &k in &pad.nodes {
            if !road_pinned[k] && node_pad[k].is_none() {
                node_pad[k] = Some(pi);
            }
        }
    }
    let mut pad_road_links: Vec<(usize, f64, f64)> = vec![];
    let mut pad_pad_links: Vec<(usize, usize, f64)> = vec![];
    let pad_reach = (6.0 / cell).ceil().max(2.0) as isize;
    for (pi, pad) in pads.iter().enumerate() {
        for &k in &pad.nodes {
            let (i, j) = (k % nx, k / nx);
            for dj in -pad_reach..=pad_reach {
                for di in -pad_reach..=pad_reach {
                    if di == 0 && dj == 0 {
                        continue;
                    }
                    let (ni, nj) = (i as isize + di, j as isize + dj);
                    if ni < 0 || nj < 0 || ni as usize >= nx || nj as usize >= ny {
                        continue;
                    }
                    let nk = nj as usize * nx + ni as usize;
                    let max_dz = lim * ((di * di + dj * dj) as f64).sqrt();
                    if road_pinned[nk] {
                        if !pad.measured && !link_crosses_wall(k, nk) {
                            pad_road_links.push((pi, target_z[nk], max_dz));
                        }
                    } else if let Some(pj) = node_pad[nk] {
                        if pi < pj && !(pad.measured && pads[pj].measured) && !link_crosses_wall(k, nk) {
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
                let shift = viol * diff.signum();
                let share = if pads[pi].measured { 0.0 } else if pads[pj].measured { 1.0 } else { 0.5 };
                pads[pi].z = (pads[pi].z + share * shift).clamp(pads[pi].mean_z - 4.0, pads[pi].mean_z + 4.0);
                pads[pj].z = (pads[pj].z - (1.0 - share) * shift).clamp(pads[pj].mean_z - 4.0, pads[pj].mean_z + 4.0);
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

    if let Some(tr) = map.terrain.as_mut() {
        for k in 0..n_nodes {
            if pinned[k] {
                tr.z[k] = target_z[k] as f32;
            }
        }
    }
    let (synth_walls, fixed_mats) = if synthesize {
        synthesize_steep_retaining_walls(map, d)
    } else {
        (0, 0)
    };
    let (terraced, wall_pinned, wall_cuts) = terrace_retaining_walls(map);
    if let Some(tr) = map.terrain.as_ref() {
        for k in 0..n_nodes {
            if wall_pinned.get(k).copied().unwrap_or(false) && !road_pinned[k] && node_pad[k].is_none() {
                pinned[k] = true;
                target_z[k] = tr.z[k] as f64;
            }
        }
    }

    let pinned_count = pinned.iter().filter(|&&p| p).count();
    if pinned_count == 0 {
        return (0, synth_walls, fixed_mats, terraced);
    }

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
                if !wall_cuts.contains(&edge_key(k, nk)) && dist_cells[nk] > nd {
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
            free_nodes.push(k);
        }
    }

    for _ in 0..d.blend_iters {
        let mut max_change = 0.0f64;
        for &k in &free_nodes {
            let (i, j) = (k % nx, k / nx);
            let mut sum = 0.0f64;
            let mut cnt = 0usize;
            for (ni, nj) in [(i.wrapping_sub(1), j), (i + 1, j), (i, j.wrapping_sub(1)), (i, j + 1)] {
                if ni < nx && nj < ny {
                    let nb = nj * nx + ni;
                    if !wall_cuts.contains(&edge_key(k, nb)) {
                        sum += dz[nb];
                        cnt += 1;
                    }
                }
            }
            if cnt == 0 {
                continue;
            }
            let next = sum / cnt as f64;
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
    let mut approach = vec![false; n_nodes];
    for door in map.buildings.iter().flat_map(|b| &b.doors) {
        let p = gx::add(crate::common::p(door.p), crate::common::p(door.dir));
        let radius = (4.0 / cell).ceil() as isize;
        let x = ((p.x - x0) / cell).round() as isize;
        let y = ((p.y - y0) / cell).round() as isize;
        for j in (y - radius).max(0)..=(y + radius).min(ny as isize - 1) {
            for i in (x - radius).max(0)..=(x + radius).min(nx as isize - 1) {
                if (i - x).pow(2) + (j - y).pow(2) <= radius.pow(2) {
                    approach[j as usize * nx + i as usize] = true;
                }
            }
        }
    }
    let mobility: Vec<f64> = (0..n_nodes).map(|k| {
        if road_pinned[k] || wall_pinned.get(k).copied().unwrap_or(false) || node_pad[k].is_some() {
            0.0
        } else {
            1.0
        }
    }).collect();
    for _ in 0..d.blend_iters.max(800) {
        let mut max_viol = 0.0f64;
        for j in 0..ny {
            for i in 0..nx {
                let k = j * nx + i;
                for (ni, nj) in [(i + 1, j), (i, j + 1)] {
                    if ni >= nx || nj >= ny {
                        continue;
                    }
                    let nk = nj * nx + ni;
                    if wall_cuts.contains(&edge_key(k, nk)) {
                        continue;
                    }
                    let diff = z_final[nk] - z_final[k];
                    let bound = if approach[k] || approach[nk] { lim.min(cell * d.max_grade) } else { lim };
                    let viol = diff.abs() - bound;
                    if viol > 0.0 {
                        max_viol = max_viol.max(viol);
                        let m_sum = mobility[k] + mobility[nk];
                        if m_sum > 0.0 {
                            let shift = viol * diff.signum() / m_sum;
                            z_final[k] += mobility[k] * shift;
                            z_final[nk] -= mobility[nk] * shift;
                        } else if road_pinned[k] && !road_pinned[nk] {
                            z_final[nk] -= viol * diff.signum();
                        } else if road_pinned[nk] && !road_pinned[k] {
                            z_final[k] += viol * diff.signum();
                        } else {
                            let shift = 0.5 * viol * diff.signum();
                            z_final[k] += shift;
                            z_final[nk] -= shift;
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
    (pinned_count, synth_walls, fixed_mats, terraced)
}
