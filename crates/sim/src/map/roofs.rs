use super::{bbox, dist_to_way, roof_height, Building, MapData, RoofLink, Vec2};
use area::geom::nearest_on_segment;
use area::grid::SpatialGrid;

const CELL_M: f32 = 8.0;
pub const MAX_ROOF_GAP_M: f32 = 4.5;
pub const MAX_ROOF_DZ_M: f32 = 3.0;
const MIN_ROOF_GAP_M: f32 = 0.3;
const SAME_CROSSING_M: f32 = 1.5;

pub fn nearest_on_boundary(poly: &[Vec2], p: Vec2) -> (Vec2, f32) {
    let mut best = (poly[0], f32::MAX);
    for i in 0..poly.len() {
        let q = nearest_on_segment(p, poly[i], poly[(i + 1) % poly.len()]);
        let d = p.dist(q);
        if d < best.1 {
            best = (q, d);
        }
    }
    best
}

fn boundary_samples(poly: &[Vec2], step: f32) -> Vec<Vec2> {
    let mut out = Vec::new();
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
        let n = (a.dist(b) / step).ceil().max(1.0) as usize;
        out.extend((0..n).map(|k| a.lerp(b, k as f32 / n as f32)));
    }
    out
}

pub fn derive_roof_links(map: &MapData) -> Vec<RoofLink> {
    let mut grid = SpatialGrid::<u32>::from_size(map.width, map.height, CELL_M);
    let pad = Vec2::new(MAX_ROOF_GAP_M, MAX_ROOF_GAP_M);
    let boxes: Vec<(Vec2, Vec2)> = map.buildings.iter().map(|b| bbox(&b.footprint)).collect();
    for (i, &(lo, hi)) in boxes.iter().enumerate() {
        grid.insert_rect(lo - pad, hi + pad, i as u32);
    }
    let mut pairs: Vec<(u32, u32)> = Vec::new();
    for c in &grid.cells {
        for (k, &a) in c.iter().enumerate() {
            for &b in &c[k + 1..] {
                pairs.push((a.min(b), a.max(b)));
            }
        }
    }
    pairs.sort_unstable();
    pairs.dedup();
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
            let same = |l: &RoofLink| {
                (l.from.dist(link.from) < SAME_CROSSING_M && l.to.dist(link.to) < SAME_CROSSING_M)
                    || (l.from.dist(link.to) < SAME_CROSSING_M && l.to.dist(link.from) < SAME_CROSSING_M)
            };
            if !out.iter().any(same) {
                out.push(link);
            }
        }
    }
    out
}

fn closest_link(map: &MapData, a: u32, pa: &Building, b: u32, pb: &Building) -> Option<RoofLink> {
    let best: Vec<(f32, Vec2, Vec2)> = boundary_samples(&pa.footprint, 0.5)
        .into_iter()
        .map(|s| {
            let (q, d) = nearest_on_boundary(&pb.footprint, s);
            (d, s, q)
        })
        .collect();
    let min_d = best.iter().map(|c| c.0).fold(f32::MAX, f32::min);
    if min_d > MAX_ROOF_GAP_M || min_d < MIN_ROOF_GAP_M {
        return None;
    }
    let ties: Vec<&(f32, Vec2, Vec2)> = best.iter().filter(|c| c.0 <= min_d + 0.05).collect();
    let n = ties.len() as f32;
    let mid = Vec2::new(ties.iter().map(|c| c.1.x).sum::<f32>() / n, ties.iter().map(|c| c.1.y).sum::<f32>() / n);
    let pick = ties.iter().min_by(|x, y| x.1.dist(mid).total_cmp(&y.1.dist(mid)))?;
    let (from, to) = (pick.1, pick.2);
    let dz = roof_height(pb, to) - roof_height(pa, from);
    let across = from.lerp(to, 0.5);
    if dz.abs() > MAX_ROOF_DZ_M || map.roads.iter().any(|r| dist_to_way(across, r) <= r.width * 0.5) {
        return None;
    }
    Some(RoofLink { a, b, from, to, gap_m: pick.0, dz })
}
