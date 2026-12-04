
use crate::scene::{Scene, Vec2};

#[derive(Clone, Debug)]
pub struct SideRun {
    pub a: Vec2,
    pub b: Vec2,
    pub barrier: Option<(f32, bool)>,
}

pub fn lot_sides(m: &Scene, g: Option<&crate::lidar::Grids>) -> Vec<Vec<SideRun>> {
    m.lots
        .iter()
        .map(|lot| {
            let n = lot.outline.len();
            let mut out = Vec::new();
            for i in 0..n {
                let (a, b) = (lot.outline[i], lot.outline[(i + 1) % n]);
                if (b.x - a.x).hypot(b.y - a.y) < 0.05 {
                    continue;
                }
                match g {
                    Some(g) if g.density >= 6.0 && !g.raster => {
                        let len = (b.x - a.x).hypot(b.y - a.y);
                        let t_of = |p: Vec2| ((p.x - a.x) * (b.x - a.x) + (p.y - a.y) * (b.y - a.y)) / (len * len);
                        let mut t = 0.0;
                        let at = |t: f32| Vec2::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t);
                        for (p, q, h, hedge) in covered_runs(g, a, b) {
                            let (tp, tq) = (t_of(p), t_of(q));
                            if tp - t > 0.01 {
                                out.push(SideRun { a: at(t), b: p, barrier: None });
                            }
                            out.push(SideRun { a: p, b: q, barrier: Some((h, hedge)) });
                            t = tq;
                        }
                        if 1.0 - t > 0.01 {
                            out.push(SideRun { a: at(t), b, barrier: None });
                        }
                    }
                    Some(g) => {
                        let seen = lidar_line(g, a, b).map(|l| (l.height, !l.thin || l.hedge));
                        out.push(SideRun { a, b, barrier: seen });
                    }
                    None => out.push(SideRun { a, b, barrier: None }),
                }
            }
            out
        })
        .collect()
}

#[derive(Clone, Copy, Debug)]
pub struct LidarLine {
    pub thin: bool,
    pub height: f32,
    pub hedge: bool,
}

pub fn lidar_line(g: &crate::lidar::Grids, a: Vec2, b: Vec2) -> Option<LidarLine> {
    if g.density < 2.0 || g.raster {
        return None;
    }
    let len = (b.x - a.x).hypot(b.y - a.y);
    let n = (len / 0.5).ceil().max(1.0) as usize;
    let (nx, ny) = (-(b.y - a.y) / len.max(1e-6), (b.x - a.x) / len.max(1e-6));
    let band = |h: f32| (0.9..=2.8).contains(&h);
    let (mut on, mut side, mut hs) = (0usize, 0usize, Vec::new());
    for k in 0..=n {
        let t = k as f32 / n as f32;
        let (x, y) = (a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t);
        let here = [-0.25f32, 0.0, 0.25]
            .iter()
            .filter_map(|&o| g.band_top_at(x + nx * o, y + ny * o))
            .filter(|h| band(*h))
            .fold(None, |m: Option<f32>, h| Some(m.map_or(h, |m| m.max(h))));
        if let Some(h) = here {
            on += 1;
            hs.push(h);
        }
        side += [-1.25f32, 1.25].iter().filter(|&&o| g.band_top_at(x + nx * o, y + ny * o).is_some_and(band)).count();
    }
    let share = on as f32 / (n + 1) as f32;
    if share < 0.33 {
        return None;
    }
    hs.sort_by(|p, q| p.total_cmp(q));
    let side_share = side as f32 / (2 * (n + 1)) as f32;
    let hedge = g.veg_share_along(a, b, 0.6).is_some_and(|v| v >= 0.5);
    Some(LidarLine { thin: share > side_share, height: hs[hs.len() / 2], hedge })
}

pub fn covered_runs(g: &crate::lidar::Grids, a: Vec2, b: Vec2) -> Vec<(Vec2, Vec2, f32, bool)> {
    let len = (b.x - a.x).hypot(b.y - a.y);
    if len < 2.0 {
        return Vec::new();
    }
    let n = (len / 0.5).ceil().max(1.0) as usize;
    let (nx, ny) = (-(b.y - a.y) / len, (b.x - a.x) / len);
    let at = |t: f32| Vec2::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t);
    let height: Vec<Option<f32>> = (0..=n)
        .map(|k| {
            let p = at(k as f32 / n as f32);
            [-0.25f32, 0.0, 0.25]
                .iter()
                .filter_map(|&o| g.band_top_at(p.x + nx * o, p.y + ny * o))
                .filter(|h| (0.9..=2.8).contains(h))
                .fold(None, |m: Option<f32>, h| Some(m.map_or(h, |m| m.max(h))))
        })
        .collect();
    let mut out = Vec::new();
    let mut k = 0;
    while k <= n {
        if height[k].is_none() {
            k += 1;
            continue;
        }
        let start = k;
        let mut end = k;
        let mut j = k + 1;
        while j <= n {
            if height[j].is_some() {
                end = j;
            } else if j - end > 2 {
                break;
            }
            j += 1;
        }
        let (t0, t1) = (start as f32 / n as f32, end as f32 / n as f32);
        if (t1 - t0) * len >= 2.0 {
            let mut hs: Vec<f32> = height[start..=end].iter().flatten().copied().collect();
            hs.sort_by(|x, y| x.total_cmp(y));
            let (p, q) = (at(t0), at(t1));
            let hedge = match g.veg_share_along(p, q, 0.6) {
                Some(v) => v >= 0.5,
                None => lidar_line(g, p, q).is_some_and(|l| !l.thin),
            };
            out.push((p, q, hs[hs.len() / 2], hedge));
        }
        k = end + 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fence_under_tall_canopy_uses_band_top_not_ndsm() {
        let mut pts = Vec::new();
        for x in 0..40 {
            for y in 0..40 {
                let (px, py) = (x as f32 * 0.5 + 0.25, y as f32 * 0.5 + 0.25);
                pts.push(crate::lidar::Point { x: px, y: py, z: 100.0, class: 2, ret: 2, nret: 2 });
                pts.push(crate::lidar::Point { x: px, y: py, z: 112.0, class: 5, ret: 1, nret: 2 });
                if (py - 10.0).abs() <= 0.3 && (4.0..=16.0).contains(&px) {
                    pts.push(crate::lidar::Point { x: px, y: py, z: 101.8, class: 1, ret: 2, nret: 2 });
                }
            }
        }
        let cloud = crate::lidar::Cloud { raw_points: pts.len() as u64, points: pts, size: 20.0, work_unit: String::new(), year: 2022, date: String::new(), raster: false };
        let g = crate::lidar::Grids::new(&cloud);
        let line = lidar_line(&g, Vec2::new(4.0, 10.0), Vec2::new(16.0, 10.0)).expect("fence detected under canopy");
        assert!(line.thin && (line.height - 1.8).abs() < 0.2, "{line:?}");
        let runs = covered_runs(&g, Vec2::new(4.0, 10.0), Vec2::new(16.0, 10.0));
        assert_eq!(runs.len(), 1);
        assert!((runs[0].2 - 1.8).abs() < 0.2);
    }
}

