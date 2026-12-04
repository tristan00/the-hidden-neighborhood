use crate::lidar::Cloud;
use area::{Terrain, Vec2};

pub fn observed(cloud: &Cloud) -> Option<Terrain> {
    let spacing_m = 2.0;
    let width = (cloud.size as f32 / spacing_m).ceil() as u32 + 1;
    let mut samples = vec![Vec::new(); (width * width) as usize];
    for p in cloud.points.iter().filter(|p| p.class == 2 && p.z.is_finite()) {
        let (x, y) = ((p.x / spacing_m).round(), (p.y / spacing_m).round());
        if x >= 0.0 && y >= 0.0 && x < width as f32 && y < width as f32 {
            samples[y as usize * width as usize + x as usize].push(p.z);
        }
    }
    let elevations_m: Vec<_> = samples.iter_mut().map(|v| {
        if v.is_empty() { return None; }
        v.sort_unstable_by(f32::total_cmp);
        Some((v[v.len() / 2] * 100.0).round() / 100.0)
    }).collect();
    let mut seen: Vec<_> = elevations_m.iter().flatten().copied().collect();
    if seen.len() < 4 { return None; }
    seen.sort_unstable_by(f32::total_cmp);
    let center = width as usize / 2;
    let reference_m = elevations_m[center * width as usize + center].unwrap_or(seen[seen.len() / 2]);
    Some(Terrain { origin: Vec2::new(0.0, 0.0), spacing_m, width, height: width, elevations_m, reference_m })
}

pub fn trees_seen(cloud: &Cloud) -> bool {
    let side = (cloud.size / 5.0).ceil() as usize;
    let mut cells = vec![false; side * side];
    for p in cloud.points.iter().filter(|p| p.class != 2) {
        if p.x >= 0.0 && p.y >= 0.0 && p.x < cloud.size as f32 && p.y < cloud.size as f32 && p.z.is_finite() {
            cells[(p.y / 5.0) as usize * side + (p.x / 5.0) as usize] = true;
        }
    }
    cells.iter().filter(|v| **v).count() * 100 >= cells.len() * 95
}
