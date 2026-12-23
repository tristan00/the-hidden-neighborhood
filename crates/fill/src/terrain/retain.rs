use super::{building_mean_z, continuity_bounds, effective_step_limit, Def};
use crate::check::Check;
use map::gx::{self, P};
use map::schema::{Barrier, Map};
use std::collections::{BTreeMap, HashSet};

pub fn masonry_wall_material(map: &Map) -> &'static str {
    let f = &map.meta.fabric;
    if matches!(f.wall_regime.as_deref(), Some("stone" | "masonry" | "brick_stone"))
        || f.era_regime.as_deref() == Some("pre_1940")
        || matches!(f.climate_biome.as_deref(), Some("arid" | "mediterranean"))
    {
        "stone"
    } else if matches!(f.wall_regime.as_deref(), Some("brick" | "terracotta")) {
        "brick"
    } else {
        "concrete"
    }
}

pub(super) fn synthesize_steep_retaining_walls(map: &mut Map, d: &Def) -> (usize, usize) {
    let mat = masonry_wall_material(map);
    let mut fixed_mats = 0usize;
    for b in &mut map.barriers {
        if b.kind != "retaining_wall" {
            continue;
        }
        if b.form.is_empty() || b.form == "unknown" || b.form == "panel" {
            b.form = "wall".into();
        }
        let obs_mat = b.source == "observed" || b.attr_src.get("material").map(String::as_str) == Some("observed");
        if b.material.is_empty() || b.material == "unknown" || (b.material == "wood" && !obs_mat) {
            b.material = mat.into();
            b.attr_src.insert("material".into(), "fill/terrain".into());
            fixed_mats += 1;
        }
    }

    let Some(orig) = map.terrain.clone() else {
        return (0, fixed_mats);
    };
    let half = map.meta.half_size;
    let cell = orig.cell.max(0.5);
    let step = cell.clamp(1.5, 3.0);
    let min_drop = 1.1;
    let min_slope = (effective_step_limit(d, cell) / cell * 0.90).max(0.60);
    let min_len = 3.0;
    let check = Check::new(map);

    let street_bands: Vec<(Vec<P>, f64, f64)> = map
        .streets
        .iter()
        .filter(|s| !s.bridge && !s.context && s.line.len() >= 2)
        .map(|s| {
            let l: Vec<P> = s.line.iter().map(|q| P { x: q[0], y: q[1] }).collect();
            let w0 = s.half[0] + if s.sidewalk[0] > 0.0 { s.verge[0] + s.sidewalk[0] } else { 0.0 };
            let w1 = s.half[1] + if s.sidewalk[1] > 0.0 { s.verge[1] + s.sidewalk[1] } else { 0.0 };
            (l, w0, w1)
        })
        .collect();
    let rail_lines: Vec<(Vec<P>, f64)> = map
        .rails
        .iter()
        .filter(|r| !r.in_street && r.line.len() >= 2)
        .map(|r| (r.line.iter().map(|q| P { x: q[0], y: q[1] }).collect(), r.gauge.max(1.0) * 0.5 + 1.4))
        .collect();
    let decks = gx::union_all(
        &map
            .bridges
            .iter()
            .filter(|br| !br.rings.is_empty())
            .map(|br| gx::poly_of(&br.rings))
            .collect::<Vec<_>>(),
    );
    let mut existing_walls: Vec<Vec<P>> = map
        .barriers
        .iter()
        .filter(|b| b.kind == "retaining_wall" && b.line.len() >= 2)
        .map(|b| b.line.iter().map(|q| P { x: q[0], y: q[1] }).collect())
        .collect();

    let node_ok = |q: P, existing: &[Vec<P>]| -> bool {
        if q.x.abs() >= half - 0.8 || q.y.abs() >= half - 0.8 {
            return false;
        }
        if !decks.0.is_empty() && geo::Contains::contains(&decks, &geo::Point(q)) {
            return false;
        }
        if check.fault_with(q, 0.45, false).is_some() {
            return false;
        }
        if street_bands.iter().any(|(sl, w0, w1)| gx::line_dist(q, sl) < w0.max(*w1) + 0.45) {
            return false;
        }
        if rail_lines.iter().any(|(rl, hw)| gx::line_dist(q, rl) < hw + 0.4) {
            return false;
        }
        if existing.iter().any(|wl| gx::line_dist(q, wl) < cell * 1.5) {
            return false;
        }
        true
    };

    let mut added: Vec<(Vec<P>, &'static str)> = vec![];

    let mut push_runs = |samples: Vec<Option<(P, bool)>>, existing: &mut Vec<Vec<P>>| {
        let mut cur: Vec<(P, bool)> = vec![];
        let mut flush = |run: &mut Vec<(P, bool)>, ex: &mut Vec<Vec<P>>| {
            if run.len() >= 2 {
                let pts: Vec<P> = run.iter().map(|x| x.0).collect();
                if gx::length(&pts) >= min_len {
                    let hl_votes: isize = run.iter().map(|x| if x.1 { 1 } else { -1 }).sum();
                    let high_side = if hl_votes >= 0 { "left" } else { "right" };
                    ex.push(pts.clone());
                    added.push((pts, high_side));
                }
            }
            run.clear();
        };
        for item in samples {
            match item {
                Some(pair) if node_ok(pair.0, existing) => {
                    if let Some(&(prev, _)) = cur.last() {
                        if gx::dist(prev, pair.0) > step * 1.8 {
                            flush(&mut cur, existing);
                        }
                    }
                    cur.push(pair);
                }
                _ => flush(&mut cur, existing),
            }
        }
        flush(&mut cur, existing);
    };

    for b in &map.buildings {
        if b.rings.is_empty() || b.eave <= b.base {
            continue;
        }
        let Some(pad_z) = building_mean_z(&orig, &b.rings) else {
            continue;
        };
        let outer: Vec<P> = b.rings[0].iter().map(|q| P { x: q[0], y: q[1] }).collect();
        if outer.len() < 4 {
            continue;
        }
        let signed = outer.windows(2).map(|w| w[0].x * w[1].y - w[1].x * w[0].y).sum::<f64>();
        let out_sign = if signed >= 0.0 { -1.0 } else { 1.0 };
        let wall_off = 1.6;
        let far_off = 1.6 + cell.max(2.0);
        for w in outer.windows(2) {
            let dseg = gx::sub(w[1], w[0]);
            let slen = gx::len(dseg);
            if slen < min_len {
                continue;
            }
            let u = gx::mul(dseg, 1.0 / slen);
            let n_out = gx::mul(gx::perp(u), out_sign);
            let n_pts = (slen / step).ceil().max(2.0) as usize;
            let mut run_samples = Vec::with_capacity(n_pts + 1);
            for k in 0..=n_pts {
                let p = gx::lerp(w[0], w[1], k as f64 / n_pts as f64);
                let qw = gx::add(p, gx::mul(n_out, wall_off));
                let qf = gx::add(p, gx::mul(n_out, far_off));
                let z_out = orig.at([qf.x, qf.y]);
                let dz = z_out - pad_z;
                let span = (far_off - 0.4).max(1.0);
                if dz.abs() >= min_drop && dz.abs() / span > min_slope {
                    let high_is_left = if out_sign > 0.0 { dz >= 0.0 } else { dz < 0.0 };
                    run_samples.push(Some((qw, high_is_left)));
                } else {
                    run_samples.push(None);
                }
            }
            push_runs(run_samples, &mut existing_walls);
        }
    }

    for s in &map.streets {
        if s.bridge || s.context || s.lanes == 0 || s.line.len() < 2 {
            continue;
        }
        let spts: Vec<P> = s.line.iter().map(|q| P { x: q[0], y: q[1] }).collect();
        let slen = gx::length(&spts);
        if slen < min_len {
            continue;
        }
        for side in 0..2usize {
            let reach = s.half[side] + if s.sidewalk[side] > 0.0 { s.verge[side] + s.sidewalk[side] } else { 0.0 };
            let wall_off = reach + 0.9;
            let far_off = reach + 0.9 + cell.max(2.0);
            let sign = if side == 0 { 1.0 } else { -1.0 };
            let n_pts = (slen / step).ceil().max(2.0) as usize;
            let mut run_samples = Vec::with_capacity(n_pts + 1);
            for k in 0..=n_pts {
                let (p, u) = gx::along(&spts, slen * k as f64 / n_pts as f64);
                let n = gx::mul(gx::perp(u), sign);
                let qw = gx::add(p, gx::mul(n, wall_off));
                let qf = gx::add(p, gx::mul(n, far_off));
                let qr = gx::add(p, gx::mul(n, reach));
                let dz = orig.at([qf.x, qf.y]) - orig.at([qr.x, qr.y]);
                let span = (far_off - reach).max(1.0);
                if dz.abs() >= min_drop && dz.abs() / span > min_slope {
                    let high_is_left = if sign > 0.0 { dz >= 0.0 } else { dz < 0.0 };
                    run_samples.push(Some((qw, high_is_left)));
                } else {
                    run_samples.push(None);
                }
            }
            push_runs(run_samples, &mut existing_walls);
        }
    }

    for r in &map.rails {
        if r.in_street || r.line.len() < 2 {
            continue;
        }
        let rpts: Vec<P> = r.line.iter().map(|q| P { x: q[0], y: q[1] }).collect();
        let rlen = gx::length(&rpts);
        if rlen < min_len {
            continue;
        }
        let wall_off = (r.gauge.max(1.0) * 0.5 + 1.8).max(2.5);
        let far_off = wall_off + cell.max(2.0);
        for side in 0..2usize {
            let sign = if side == 0 { 1.0 } else { -1.0 };
            let n_pts = (rlen / step).ceil().max(2.0) as usize;
            let mut run_samples = Vec::with_capacity(n_pts + 1);
            for k in 0..=n_pts {
                let (p, u) = gx::along(&rpts, rlen * k as f64 / n_pts as f64);
                let n = gx::mul(gx::perp(u), sign);
                let qw = gx::add(p, gx::mul(n, wall_off));
                let qf = gx::add(p, gx::mul(n, far_off));
                let dz = orig.at([qf.x, qf.y]) - orig.at([p.x, p.y]);
                if dz.abs() >= min_drop && dz.abs() / far_off > min_slope {
                    let high_is_left = if sign > 0.0 { dz >= 0.0 } else { dz < 0.0 };
                    run_samples.push(Some((qw, high_is_left)));
                } else {
                    run_samples.push(None);
                }
            }
            push_runs(run_samples, &mut existing_walls);
        }
    }

    let synth_count = added.len();
    for (pts, high_side) in added {
        let mut attrs = BTreeMap::new();
        attrs.insert("high_side".into(), high_side.into());
        let mut attr_src = BTreeMap::new();
        attr_src.insert("form".into(), "fill/terrain".into());
        attr_src.insert("material".into(), "fill/terrain".into());
        map.barriers.push(Barrier {
            kind: "retaining_wall".into(),
            line: pts.into_iter().map(|p| [p.x, p.y]).collect(),
            height: 1.5,
            thickness: Some(0.35),
            material: mat.into(),
            form: "wall".into(),
            attrs,
            attr_src,
            source: "fill".into(),
            inferred: true,
            filled_by: "terrain".into(),
            ..Barrier::default()
        });
    }
    (synth_count, fixed_mats)
}

pub(super) fn segs_intersect(a: P, b: P, c: P, d: P) -> bool {
    let cross = |p: P, q: P, r: P| (q.x - p.x) * (r.y - p.y) - (q.y - p.y) * (r.x - p.x);
    let d1 = cross(c, d, a);
    let d2 = cross(c, d, b);
    let d3 = cross(a, b, c);
    let d4 = cross(a, b, d);
    if ((d1 > 0.0 && d2 < 0.0) || (d1 < 0.0 && d2 > 0.0)) && ((d3 > 0.0 && d4 < 0.0) || (d3 < 0.0 && d4 > 0.0)) {
        return true;
    }
    let mid = P { x: 0.5 * (a.x + b.x), y: 0.5 * (a.y + b.y) };
    gx::seg_dist(mid, c, d) <= 0.25 * gx::dist(a, b)
}

pub(super) fn edge_key(a: usize, b: usize) -> (usize, usize) {
    if a < b { (a, b) } else { (b, a) }
}

pub(super) fn retaining_wall_cuts(map: &Map) -> HashSet<(usize, usize)> {
    let Some(tr) = map.terrain.as_ref() else {
        return HashSet::new();
    };
    let (nx, ny, cell, x0, y0) = (tr.nx, tr.ny, tr.cell, tr.x0, tr.y0);
    let mut wall_cuts = HashSet::new();
    if nx < 2 || ny < 2 {
        return wall_cuts;
    }
    for b in &map.barriers {
        if b.kind != "retaining_wall" || b.line.len() < 2 {
            continue;
        }
        let line: Vec<P> = b.line.iter().map(|q| P { x: q[0], y: q[1] }).collect();
        for w in line.windows(2) {
            let (a, c) = (w[0], w[1]);
            if gx::dist(a, c) <= 1e-4 {
                continue;
            }
            let pad = cell * 1.5;
            let i0 = (((a.x.min(c.x) - pad - x0) / cell).floor().max(0.0) as usize).min(nx.saturating_sub(1));
            let i1 = (((a.x.max(c.x) + pad - x0) / cell).ceil().max(0.0) as usize).min(nx.saturating_sub(1));
            let j0 = (((a.y.min(c.y) - pad - y0) / cell).floor().max(0.0) as usize).min(ny.saturating_sub(1));
            let j1 = (((a.y.max(c.y) + pad - y0) / cell).ceil().max(0.0) as usize).min(ny.saturating_sub(1));
            for j in j0..=j1 {
                for i in i0..=i1 {
                    let k = j * nx + i;
                    let p = P { x: x0 + i as f64 * cell, y: y0 + j as f64 * cell };
                    if i + 1 < nx {
                        let pk = P { x: p.x + cell, y: p.y };
                        if segs_intersect(p, pk, a, c) {
                            wall_cuts.insert(edge_key(k, k + 1));
                        }
                    }
                    if j + 1 < ny {
                        let pk = P { x: p.x, y: p.y + cell };
                        if segs_intersect(p, pk, a, c) {
                            wall_cuts.insert(edge_key(k, k + nx));
                        }
                    }
                }
            }
        }
    }
    wall_cuts
}

pub(super) fn filter_dem_spikes(map: &mut Map, lim: f64, wall_pinned: &[bool], wall_cuts: &HashSet<(usize, usize)>) -> usize {
    let Some(tr) = map.terrain.as_mut() else {
        return 0;
    };
    let (nx, ny) = (tr.nx, tr.ny);
    let n_nodes = nx * ny;
    if n_nodes == 0 {
        return 0;
    }
    let mut fixed = 0usize;
    for _ in 0..5 {
        let prev = tr.z.clone();
        let mut changed = false;
        for j in 0..ny {
            for i in 0..nx {
                let k = j * nx + i;
                if wall_pinned.get(k).copied().unwrap_or(false) {
                    continue;
                }
                let mut nbs = [0.0f64; 8];
                let mut cnt = 0usize;
                for dj in -1..=1isize {
                    for di in -1..=1isize {
                        if di == 0 && dj == 0 {
                            continue;
                        }
                        let (ni, nj) = (i as isize + di, j as isize + dj);
                        if ni < 0 || nj < 0 || ni as usize >= nx || nj as usize >= ny {
                            continue;
                        }
                        let nk = nj as usize * nx + ni as usize;
                        if (di == 0 || dj == 0) && wall_cuts.contains(&edge_key(k, nk)) {
                            continue;
                        }
                        let v = prev[nk] as f64;
                        if v.is_finite() {
                            nbs[cnt] = v;
                            cnt += 1;
                        }
                    }
                }
                if cnt < 3 {
                    continue;
                }
                nbs[..cnt].sort_by(f64::total_cmp);
                let nb_min = nbs[0];
                let nb_max = nbs[cnt - 1];
                let nb_med = nbs[cnt / 2];
                let cur = prev[k] as f64;
                let support = nbs[..cnt].iter().filter(|&&v| (v - nb_med).abs() <= lim).count();
                let is_extremum = cur > nb_max + lim * 0.55 || cur < nb_min - lim * 0.55;
                let is_outlier = (cur - nb_med).abs() > lim && support * 2 >= cnt;
                if is_extremum || is_outlier {
                    tr.z[k] = nb_med as f32;
                    fixed += 1;
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }
    fixed
}

pub(super) fn terrace_retaining_walls(map: &mut Map) -> (usize, Vec<bool>, HashSet<(usize, usize)>) {
    let Some(orig) = map.terrain.clone() else {
        return (0, vec![], HashSet::new());
    };
    let (nx, ny, cell, x0, y0) = (orig.nx, orig.ny, orig.cell, orig.x0, orig.y0);
    let n_nodes = nx * ny;
    let sample_off = (cell * 0.9).clamp(1.0, 2.0);
    let mut walls: Vec<(Vec<P>, bool)> = Vec::new();
    for b in &mut map.barriers {
        if b.kind != "retaining_wall" || b.line.len() < 2 {
            continue;
        }
        let line: Vec<P> = b.line.iter().map(|q| P { x: q[0], y: q[1] }).collect();
        let high_left = match b.attrs.get("high_side").map(String::as_str) {
            Some("left") => true,
            Some("right") => false,
            _ => {
                let mut diff_sum = 0.0f64;
                let mut len_sum = 0.0f64;
                for w in line.windows(2) {
                    let d_seg = gx::sub(w[1], w[0]);
                    let l = gx::len(d_seg);
                    if l <= 1e-4 {
                        continue;
                    }
                    let u = gx::mul(d_seg, 1.0 / l);
                    let n_left = P { x: -u.y, y: u.x };
                    let mid = gx::lerp(w[0], w[1], 0.5);
                    let zl = orig.at([mid.x + n_left.x * sample_off, mid.y + n_left.y * sample_off]);
                    let zr = orig.at([mid.x - n_left.x * sample_off, mid.y - n_left.y * sample_off]);
                    diff_sum += (zl - zr) * l;
                    len_sum += l;
                }
                if len_sum <= 0.0 || (diff_sum / len_sum).abs() < 0.10 {
                    continue;
                }
                let hl = diff_sum >= 0.0;
                b.attrs.insert("high_side".into(), if hl { "left" } else { "right" }.into());
                hl
            }
        };
        walls.push((line, high_left));
    }
    if walls.is_empty() {
        return (0, vec![false; n_nodes], HashSet::new());
    }
    let (_, max_reach) = continuity_bounds();
    let reach = (cell * 2.0).clamp(2.0, max_reach);
    let mut wall_pinned = vec![false; n_nodes];
    let wall_cuts = retaining_wall_cuts(map);
    let mut updated = 0usize;
    let tr = map.terrain.as_mut().expect("terrain checked above");
    for j in 0..ny {
        let y = y0 + j as f64 * cell;
        for i in 0..nx {
            let x = x0 + i as f64 * cell;
            let p = P { x, y };
            let mut best: Option<(f64, f64, f64, f64)> = None;
            for (line, high_left) in &walls {
                for w in line.windows(2) {
                    let (a, c) = (w[0], w[1]);
                    let d_seg = gx::sub(c, a);
                    let l = gx::len(d_seg);
                    if l <= 1e-4 {
                        continue;
                    }
                    let u = gx::mul(d_seg, 1.0 / l);
                    let t = (gx::dot(gx::sub(p, a), u) / l).clamp(0.0, 1.0);
                    let q = gx::lerp(a, c, t);
                    let n = if *high_left { P { x: -u.y, y: u.x } } else { P { x: u.y, y: -u.x } };
                    let delta = gx::sub(p, q);
                    let dist = gx::len(delta);
                    if dist <= reach && best.is_none_or(|b| dist < b.0) {
                        let sd = gx::dot(delta, n);
                        let z_hi = orig.at([q.x + n.x * sample_off, q.y + n.y * sample_off]);
                        let z_lo = orig.at([q.x - n.x * sample_off, q.y - n.y * sample_off]);
                        if z_hi > z_lo + 0.15 {
                            best = Some((dist, sd, z_hi, z_lo));
                        }
                    }
                }
            }
            if let Some((dist, sd, z_hi, z_lo)) = best {
                let k = j * nx + i;
                wall_pinned[k] = true;
                let cur = orig.z[k] as f64;
                let w = ((reach - dist) / reach).clamp(0.0, 1.0);
                let target = if sd >= 0.0 {
                    cur.max(cur + (z_hi - cur) * w)
                } else {
                    cur.min(cur + (z_lo - cur) * w)
                };
                if (target - cur).abs() > 0.02 {
                    tr.z[k] = target as f32;
                    updated += 1;
                }
            }
        }
    }
    (updated, wall_pinned, wall_cuts)
}

