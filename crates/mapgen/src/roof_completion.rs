use sim::map::{centroid, signed_area, MapData, RoofFace, Vec2};

fn cross(a: Vec2, b: Vec2, c: Vec2) -> f32 { (b - a).cross(c - a) }

fn triangles(poly: &[Vec2]) -> Vec<Vec<Vec2>> {
    let mut p = Vec::new();
    for q in poly { if p.last().is_none_or(|v: &Vec2| v.dist(*q) > 0.001) { p.push(*q); } }
    if p.len() > 2 && p[0].dist(p[p.len() - 1]) < 0.001 { p.pop(); }
    let mut out = Vec::new();
    while p.len() >= 3 {
        let sign = signed_area(&p).signum();
        let Some(i) = (0..p.len()).find(|&i| {
            let (a, b, c) = (p[(i + p.len() - 1) % p.len()], p[i], p[(i + 1) % p.len()]);
            cross(a, b, c) * sign > 0.00001 && p.iter().enumerate().all(|(j, q)| j == i || j == (i + 1) % p.len() || j == (i + p.len() - 1) % p.len()
                || cross(a, b, *q) * sign < -0.00001 || cross(b, c, *q) * sign < -0.00001 || cross(c, a, *q) * sign < -0.00001)
        }) else {
            if let Some(i) = (0..p.len()).find(|&i| cross(p[(i + p.len() - 1) % p.len()], p[i], p[(i + 1) % p.len()]).abs() < 0.0001) { p.remove(i); continue; }
            break;
        };
        out.push(vec![p[(i + p.len() - 1) % p.len()], p[i], p[(i + 1) % p.len()]]);
        p.remove(i);
    }
    out
}

fn subtract_into(poly: Vec<Vec2>, mask: &[Vec2], m_lo: Vec2, m_hi: Vec2, sign: f32, dst: &mut Vec<Vec<Vec2>>) {
    let (p_lo, p_hi) = sim::map::bbox(&poly);
    if p_hi.x <= m_lo.x || m_hi.x <= p_lo.x || p_hi.y <= m_lo.y || m_hi.y <= p_lo.y {
        dst.push(poly);
        return;
    }
    let mut inside = poly.clone();
    let start = dst.len();
    for i in 0..mask.len() {
        let (a, b) = (mask[i], mask[(i + 1) % mask.len()]);
        let n = (b - a).perp() * sign;
        let outside = area::geom::clip_half_plane(&inside, a, -n);
        if signed_area(&outside).abs() > 0.001 { dst.push(outside); }
        inside = area::geom::clip_half_plane(&inside, a, n);
        if inside.len() < 3 {
            dst.truncate(start);
            dst.push(poly);
            return;
        }
    }
    if signed_area(&inside).abs() <= 1e-4 && dst.len() > start {
        dst.truncate(start);
        dst.push(poly);
    }
}

fn projection(face: &RoofFace) -> Vec<Vec2> { face.vertices.iter().map(|p| Vec2::new(p[0], p[1])).collect() }

fn subtract_mask(pieces: &mut Vec<Vec<Vec2>>, next: &mut Vec<Vec<Vec2>>, mask: &[Vec2]) {
    let area_m = signed_area(mask);
    if area_m.abs() <= 1e-6 { return; }
    let (m_lo, m_hi) = sim::map::bbox(mask);
    let sign = area_m.signum();
    next.clear();
    for p in pieces.drain(..) {
        subtract_into(p, mask, m_lo, m_hi, sign, next);
    }
    std::mem::swap(pieces, next);
}

fn uncovered(footprint: &[Vec2], holes: &[Vec<Vec2>], faces: &[RoofFace]) -> Vec<Vec<Vec2>> {
    let mut pieces = triangles(footprint);
    let mut next = Vec::new();
    for mask in holes.iter().flat_map(|h| triangles(h)).chain(faces.iter().flat_map(|f| triangles(&projection(f)))) {
        if pieces.is_empty() { return pieces; }
        subtract_mask(&mut pieces, &mut next, &mask);
    }
    pieces
}

fn boundary_height(faces: &[RoofFace], p: Vec2) -> Option<f32> {
    faces.iter().filter(|f| sim::map::dist_to_boundary(&projection(f), p) < 0.02).filter_map(|f| f.plane().map(|[x, y, z]| x * p.x + y * p.y + z)).max_by(f32::total_cmp)
}

pub fn complete(map: &mut MapData) {
    for b in map.buildings.iter_mut().filter(|b| !b.roof_faces.is_empty()) {
        b.roof_completion.clear();
        let holes = uncovered(&b.footprint, &b.holes, &b.roof_faces);
        if holes.is_empty() { continue; }
        let mut reference = b.clone();
        reference.roof_faces.clear();
        reference.roof_completion.clear();
        let roof = sim::map::pitched_roof(&reference);
        let fallback = roof.map_or_else(|| triangles(&b.footprint), |r| r.faces().iter().flat_map(|f| triangles(f)).collect());
        let (lo, hi) = b.roof_faces.iter().flat_map(|f| &f.vertices).fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), v| (lo.min(v[2]), hi.max(v[2])));
        for hole in holes {
            let c = centroid(&hole);
            let plane = b.roof_faces.iter().filter_map(|f| f.plane().map(|plane| (f, plane))).filter(|(f, plane)| {
                let distance = sim::map::dist_to_boundary(&projection(f), c);
                distance < 2.0 && hole.iter().all(|p| {
                    let z = plane[0] * p.x + plane[1] * p.y + plane[2];
                    z >= lo - 0.1 && z <= hi + 0.1 && boundary_height(&b.roof_faces, *p).is_none_or(|known| (known - z).abs() < 0.15)
                })
            }).min_by(|(a, _), (d, _)| sim::map::dist_to_boundary(&projection(a), c).total_cmp(&sim::map::dist_to_boundary(&projection(d), c))).map(|(_, p)| p);
            let pieces = if plane.is_some() { vec![hole] } else {
                fallback.iter().filter_map(|mask| {
                    let p = area::geom::clip_convex(&hole, mask);
                    (signed_area(&p).abs() > 0.001).then_some(p)
                }).collect()
            };
            for piece in pieces {
                for triangle in triangles(&piece) {
                    let vertices = triangle.iter().map(|p| {
                        let z = plane.map_or_else(|| boundary_height(&b.roof_faces, *p).unwrap_or_else(|| roof.map_or(b.height, |r| r.height_at(*p) - b.base_m)), |[x, y, z]| x * p.x + y * p.y + z);
                        [p.x, p.y, z]
                    }).collect();
                    b.roof_completion.push(RoofFace { vertices });
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn concave_footprint_triangulation_preserves_area() {
        let p = vec![Vec2::new(0.0, 0.0), Vec2::new(10.0, 0.0), Vec2::new(10.0, 4.0), Vec2::new(4.0, 4.0), Vec2::new(4.0, 10.0), Vec2::new(0.0, 10.0)];
        let t = triangles(&p);
        assert!((t.iter().map(|p| signed_area(p).abs()).sum::<f32>() - 64.0).abs() < 0.01);
        assert!(t.iter().all(|t| sim::map::point_in_polygon(Vec2::new(t.iter().map(|p| p.x).sum::<f32>() / 3.0, t.iter().map(|p| p.y).sum::<f32>() / 3.0), &p)));
    }
}
