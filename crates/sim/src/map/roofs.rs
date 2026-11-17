//! Roof-to-roof jumps over alleys, derived from building footprints.

use super::{dist_to_way, roof_height, Building, MapData, RoofLink, Vec2};

/// Cell size of the pair-finding grid, metres.
const CELL_M: f32 = 8.0;
/// Widest alley a roof-to-roof jump is derived for, and the tallest step between the roofs.
pub const MAX_ROOF_GAP_M: f32 = 4.5;
pub const MAX_ROOF_DZ_M: f32 = 3.0;
/// Roofs closer than this touch: there is nothing to jump.
const MIN_ROOF_GAP_M: f32 = 0.3;
/// Two crossings with both ends this close are one crossing.
const SAME_CROSSING_M: f32 = 1.5;

fn dist(a: Vec2, b: Vec2) -> f32 {
    ((a.x - b.x).powi(2) + (a.y - b.y).powi(2)).sqrt()
}

/// Bounding box (low corner, high corner) of a non-empty point list.
pub fn bbox(pts: &[Vec2]) -> (Vec2, Vec2) {
    let (mut lo, mut hi) = (Vec2::new(f32::MAX, f32::MAX), Vec2::new(f32::MIN, f32::MIN));
    for p in pts {
        lo = Vec2::new(lo.x.min(p.x), lo.y.min(p.y));
        hi = Vec2::new(hi.x.max(p.x), hi.y.max(p.y));
    }
    (lo, hi)
}

/// Nearest point of the polygon's boundary to `p`: (point, distance).
pub fn nearest_on_boundary(poly: &[Vec2], p: Vec2) -> (Vec2, f32) {
    let mut best = (poly[0], f32::MAX);
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let l2 = dx * dx + dy * dy;
        let t = if l2 < 1e-9 { 0.0 } else { (((p.x - a.x) * dx + (p.y - a.y) * dy) / l2).clamp(0.0, 1.0) };
        let q = Vec2::new(a.x + dx * t, a.y + dy * t);
        let d = dist(p, q);
        if d < best.1 {
            best = (q, d);
        }
    }
    best
}

/// Points along the polygon boundary, at most `step` apart, corners included.
fn boundary_samples(poly: &[Vec2], step: f32) -> Vec<Vec2> {
    let mut out = Vec::new();
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
        let n = (dist(a, b) / step).ceil().max(1.0) as usize;
        for k in 0..n {
            let t = k as f32 / n as f32;
            out.push(Vec2::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t));
        }
    }
    out
}

fn grid_dim(extent: f32) -> usize {
    (extent / CELL_M).ceil().max(1.0) as usize + 1
}

fn cell_of(v: f32, n: usize) -> usize {
    ((v / CELL_M).floor().max(0.0) as usize).min(n - 1)
}

/// Roof-to-roof jumps over alleys, derived from the footprints. For each pair of buildings no more than
/// [`MAX_ROOF_GAP_M`] apart: the closest facing pair of boundary points (the middle of a run of equally close
/// ones), with `dz` from the roof heights there. No link crosses a carriageway of a road. Deterministic, in
/// building-pair order.
pub fn derive_roof_links(map: &MapData) -> Vec<RoofLink> {
    let (w, h) = (grid_dim(map.width), grid_dim(map.height));
    let mut cells: Vec<Vec<u32>> = vec![Vec::new(); w * h];
    for (i, b) in map.buildings.iter().enumerate() {
        let (lo, hi) = bbox(&b.footprint);
        let (x0, x1) = (cell_of(lo.x - MAX_ROOF_GAP_M, w), cell_of(hi.x + MAX_ROOF_GAP_M, w));
        let (y0, y1) = (cell_of(lo.y - MAX_ROOF_GAP_M, h), cell_of(hi.y + MAX_ROOF_GAP_M, h));
        for cy in y0..=y1 {
            for cx in x0..=x1 {
                cells[cy * w + cx].push(i as u32);
            }
        }
    }
    let mut pairs: Vec<(u32, u32)> = Vec::new();
    for c in &cells {
        for (k, &a) in c.iter().enumerate() {
            for &b in &c[k + 1..] {
                pairs.push((a.min(b), a.max(b)));
            }
        }
    }
    pairs.sort_unstable();
    pairs.dedup();
    let boxes: Vec<(Vec2, Vec2)> = map.buildings.iter().map(|b| bbox(&b.footprint)).collect();
    let mut out = Vec::new();
    for (a, b) in pairs {
        let (ba, bb) = (&boxes[a as usize], &boxes[b as usize]);
        let gx = (ba.0.x - bb.1.x).max(bb.0.x - ba.1.x).max(0.0);
        let gy = (ba.0.y - bb.1.y).max(bb.0.y - ba.1.y).max(0.0);
        if gx.hypot(gy) > MAX_ROOF_GAP_M {
            continue;
        }
        let (pa, pb) = (&map.buildings[a as usize], &map.buildings[b as usize]);
        if let Some(link) = closest_link(map, a, pa, b, pb) {
            // A cut-up building leaves a fan of slivers whose crossings are all the same alley: keep the first.
            let same = |l: &RoofLink| {
                (dist(l.from, link.from) < SAME_CROSSING_M && dist(l.to, link.to) < SAME_CROSSING_M)
                    || (dist(l.from, link.to) < SAME_CROSSING_M && dist(l.to, link.from) < SAME_CROSSING_M)
            };
            if !out.iter().any(same) {
                out.push(link);
            }
        }
    }
    out
}

fn closest_link(map: &MapData, a: u32, pa: &Building, b: u32, pb: &Building) -> Option<RoofLink> {
    let mut best: Vec<(f32, Vec2, Vec2)> = Vec::new();
    let mut min_d = f32::MAX;
    for s in boundary_samples(&pa.footprint, 0.5) {
        let (q, d) = nearest_on_boundary(&pb.footprint, s);
        min_d = min_d.min(d);
        best.push((d, s, q));
    }
    if min_d > MAX_ROOF_GAP_M || min_d < MIN_ROOF_GAP_M {
        return None;
    }
    let ties: Vec<&(f32, Vec2, Vec2)> = best.iter().filter(|c| c.0 <= min_d + 0.05).collect();
    let n = ties.len() as f32;
    let mid = Vec2::new(ties.iter().map(|c| c.1.x).sum::<f32>() / n, ties.iter().map(|c| c.1.y).sum::<f32>() / n);
    let pick = ties.iter().min_by(|x, y| dist(x.1, mid).total_cmp(&dist(y.1, mid)))?;
    let (from, to) = (pick.1, pick.2);
    let dz = roof_height(pb, to) - roof_height(pa, from);
    let across = Vec2::new((from.x + to.x) * 0.5, (from.y + to.y) * 0.5);
    if dz.abs() > MAX_ROOF_DZ_M || map.roads.iter().any(|r| dist_to_way(across, r) <= r.width * 0.5) {
        return None;
    }
    Some(RoofLink { a, b, from, to, gap_m: pick.0, dz })
}
