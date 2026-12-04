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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lidar::Point;

    #[test]
    fn terrain_exports_only_ground_and_preserves_holes() {
        let points = [(0.0, 0.0, 100.0, 2), (2.0, 0.0, 102.0, 2), (0.0, 2.0, 100.0, 2), (2.0, 2.0, 102.0, 2), (4.0, 4.0, 130.0, 6)].into_iter().map(|(x, y, z, class)| Point { x, y, z, class, ret: 1, nret: 1 }).collect();
        let cloud = Cloud { points, size: 6.0, work_unit: String::new(), year: 2020, date: String::new(), raw_points: 5, raster: false };
        let terrain = observed(&cloud).unwrap();
        assert_eq!(terrain.elevations_m[10], None);
        assert_eq!(terrain.elevations_m.iter().flatten().count(), 4);
        assert_eq!(terrain.elevations_m[1], Some(102.0));
    }

    #[test]
    fn trees_seen_ignores_bare_earth_only_clouds() {
        let mut ground_only = Vec::new();
        for y in 0..4 {
            for x in 0..4 {
                ground_only.push(Point { x: x as f32 * 5.0 + 1.0, y: y as f32 * 5.0 + 1.0, z: 10.0, class: 2, ret: 1, nret: 1 });
            }
        }
        let mut cloud = Cloud { points: ground_only, size: 20.0, work_unit: String::new(), year: 2022, date: String::new(), raw_points: 16, raster: true };
        assert!(!trees_seen(&cloud));
        for y in 0..4 {
            for x in 0..4 {
                cloud.points.push(Point { x: x as f32 * 5.0 + 1.0, y: y as f32 * 5.0 + 1.0, z: 15.0, class: 1, ret: 1, nret: 1 });
            }
        }
        assert!(trees_seen(&cloud));
    }
}
