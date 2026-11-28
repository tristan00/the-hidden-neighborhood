use sim::map::{signed_area, Building, MapData, RoofFace, Vec2};

fn cross(a: Vec2, b: Vec2, c: Vec2) -> f32 { (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x) }

fn triangles(poly: &[Vec2]) -> Vec<Vec<Vec2>> {
    let mut p = Vec::new();
    for q in poly { if p.last().is_none_or(|v: &Vec2| (v.x - q.x).hypot(v.y - q.y) > 0.001) { p.push(*q); } }
    if p.len() > 2 && (p[0].x - p[p.len() - 1].x).hypot(p[0].y - p[p.len() - 1].y) < 0.001 { p.pop(); }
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

fn clip(poly: &[Vec2], a: Vec2, b: Vec2, sign: f32) -> Vec<Vec2> {
    let mut out = Vec::new();
    for i in 0..poly.len() {
        let (p, q) = (poly[i], poly[(i + 1) % poly.len()]);
        let (fp, fq) = (cross(a, b, p) * sign, cross(a, b, q) * sign);
        if fp >= 0.0 { out.push(p); }
        if (fp >= 0.0) != (fq >= 0.0) {
            let t = fp / (fp - fq);
            out.push(Vec2::new(p.x + (q.x - p.x) * t, p.y + (q.y - p.y) * t));
        }
    }
    out
}

fn subtract(poly: &[Vec2], mask: &[Vec2]) -> Vec<Vec<Vec2>> {
    let mut inside = poly.to_vec();
    let mut out = Vec::new();
    let sign = signed_area(mask).signum();
    for i in 0..mask.len() {
        let (a, b) = (mask[i], mask[(i + 1) % mask.len()]);
        let outside = clip(&inside, a, b, -sign);
        if signed_area(&outside).abs() > 0.001 { out.push(outside); }
        inside = clip(&inside, a, b, sign);
        if inside.len() < 3 { break; }
    }
    out
}

fn projection(face: &RoofFace) -> Vec<Vec2> { face.vertices.iter().map(|p| Vec2::new(p[0], p[1])).collect() }

fn uncovered(footprint: &[Vec2], faces: impl Iterator<Item = RoofFace>) -> Vec<Vec<Vec2>> {
    let mut pieces = triangles(footprint);
    for face in faces {
        for mask in triangles(&projection(&face)) {
            pieces = pieces.iter().flat_map(|p| subtract(p, &mask)).collect();
        }
    }
    pieces
}

fn boundary_height(faces: &[RoofFace], p: Vec2) -> Option<f32> {
    faces.iter().filter(|f| sim::map::dist_to_boundary(&projection(f), p) < 0.02).filter_map(|f| f.plane().map(|[x, y, z]| x * p.x + y * p.y + z)).max_by(f32::total_cmp)
}

pub fn coverage(b: &Building) -> (f32, f32, f32) {
    let area = signed_area(&b.footprint).abs();
    let missing: f32 = uncovered(&b.footprint, b.roof_faces.iter().cloned()).iter().map(|p| signed_area(p).abs()).sum();
    let remaining: f32 = uncovered(&b.footprint, b.roof_faces.iter().chain(&b.roof_completion).cloned()).iter().map(|p| signed_area(p).abs()).sum();
    (area, missing, remaining)
}

pub fn complete(map: &mut MapData) {
    for b in map.buildings.iter_mut().filter(|b| !b.roof_faces.is_empty()) {
        b.roof_completion.clear();
        let holes = uncovered(&b.footprint, b.roof_faces.iter().cloned());
        if holes.is_empty() { continue; }
        let mut reference = b.clone();
        reference.roof_faces.clear();
        reference.roof_completion.clear();
        let roof = sim::map::pitched_roof(&reference);
        let fallback = roof.map_or_else(|| triangles(&b.footprint), |r| r.faces().iter().flat_map(|f| triangles(f)).collect());
        let (lo, hi) = b.roof_faces.iter().flat_map(|f| &f.vertices).fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), v| (lo.min(v[2]), hi.max(v[2])));
        for hole in holes {
            let c = Vec2::new(hole.iter().map(|p| p.x).sum::<f32>() / hole.len() as f32, hole.iter().map(|p| p.y).sum::<f32>() / hole.len() as f32);
            let plane = b.roof_faces.iter().filter_map(|f| f.plane().map(|plane| (f, plane))).filter(|(f, plane)| {
                let distance = sim::map::dist_to_boundary(&projection(f), c);
                distance < 2.0 && hole.iter().all(|p| {
                    let z = plane[0] * p.x + plane[1] * p.y + plane[2];
                    z >= lo - 0.1 && z <= hi + 0.1 && boundary_height(&b.roof_faces, *p).is_none_or(|known| (known - z).abs() < 0.15)
                })
            }).min_by(|(a, _), (d, _)| sim::map::dist_to_boundary(&projection(a), c).total_cmp(&sim::map::dist_to_boundary(&projection(d), c))).map(|(_, p)| p);
            let pieces = if plane.is_some() { vec![hole] } else {
                fallback.iter().filter_map(|mask| {
                    let mut p = hole.clone();
                    let sign = signed_area(mask).signum();
                    for i in 0..mask.len() { p = clip(&p, mask[i], mask[(i + 1) % mask.len()], sign); }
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
    fn missing_roof_half_is_filled_without_overwriting_observations() {
        let mut map = sim::map::test_map();
        let mut b = Building::new(sim::map::BuildingKind::House, vec![Vec2::new(20.0, 20.0), Vec2::new(30.0, 20.0), Vec2::new(30.0, 30.0), Vec2::new(20.0, 30.0)], 5.0);
        b.roof.shape = sim::map::RoofShape::Gabled;
        b.roof.rise_m = 3.0;
        b.roof.ridge_dir = Vec2::new(1.0, 0.0);
        b.roof_faces = vec![RoofFace { vertices: vec![[20.0, 20.0, 5.0], [30.0, 20.0, 5.0], [30.0, 25.0, 8.0], [20.0, 25.0, 8.0]] }];
        let original = b.roof_faces.clone();
        map.buildings = vec![b];
        complete(&mut map);
        let b = &map.buildings[0];
        let (_, missing, remaining) = coverage(b);
        assert!((missing - 50.0).abs() < 0.01 && remaining < 0.01);
        assert_eq!(b.roof_faces, original);
        assert!((b.roof_completion.iter().map(|f| signed_area(&projection(f)).abs()).sum::<f32>() - 50.0).abs() < 0.01);
        assert!(b.roof_completion.iter().flat_map(|f| &f.vertices).all(|p| p[1] >= 25.0 - 0.001 && p[2] >= 4.5 && p[2] <= 8.1));
    }

    #[test]
    fn concave_footprint_triangulation_preserves_area() {
        let p = vec![Vec2::new(0.0, 0.0), Vec2::new(10.0, 0.0), Vec2::new(10.0, 4.0), Vec2::new(4.0, 4.0), Vec2::new(4.0, 10.0), Vec2::new(0.0, 10.0)];
        let t = triangles(&p);
        assert!((t.iter().map(|p| signed_area(p).abs()).sum::<f32>() - 64.0).abs() < 0.01);
        assert!(t.iter().all(|t| sim::map::point_in_polygon(Vec2::new(t.iter().map(|p| p.x).sum::<f32>() / 3.0, t.iter().map(|p| p.y).sum::<f32>() / 3.0), &p)));
    }
}
