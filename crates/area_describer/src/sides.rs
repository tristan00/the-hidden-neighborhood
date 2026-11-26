//! What stands on each lot line, as the point cloud measures it, and how much of the line the photo shows under
//! trees: the lot sides of the description ([`area::Side`]). A dense cloud (6+ returns per square metre) is read run
//! by run along each edge; a sparser one says, per edge, whether a fence-height line stands on it.

use crate::detect::{ClassMap, Px};
use crate::scene::{Scene, Vec2};

/// One run of a lot's boundary: its two ends, what stands on it (kind hedge?, height), and the share of it under
/// tree cover in the photo.
#[derive(Clone, Debug)]
pub struct SideRun {
    pub a: Vec2,
    pub b: Vec2,
    /// (height m, hedge) of what stands on the run, `None` where nothing was seen.
    pub barrier: Option<(f32, bool)>,
    pub canopy: Option<f32>,
}

/// The sides of every lot of `m`, in lot order: each edge, split into runs where a dense cloud shows a barrier.
pub fn lot_sides(m: &Scene, g: Option<&crate::lidar::Grids>, classes: Option<&ClassMap>) -> Vec<Vec<SideRun>> {
    let canopy = |a: Vec2, b: Vec2| classes.map(|c| c.share_along(a, b, 0.8, &[Px::Canopy, Px::Shadow]) as f32);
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
                        // Runs where something stands, and the open stretches between them.
                        let len = (b.x - a.x).hypot(b.y - a.y);
                        let t_of = |p: Vec2| ((p.x - a.x) * (b.x - a.x) + (p.y - a.y) * (b.y - a.y)) / (len * len);
                        let mut t = 0.0;
                        let at = |t: f32| Vec2::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t);
                        for (p, q, h, hedge) in covered_runs(g, a, b) {
                            let (tp, tq) = (t_of(p), t_of(q));
                            if tp - t > 0.01 {
                                out.push(SideRun { a: at(t), b: p, barrier: None, canopy: canopy(at(t), p) });
                            }
                            out.push(SideRun { a: p, b: q, barrier: Some((h, hedge)), canopy: canopy(p, q) });
                            t = tq;
                        }
                        if 1.0 - t > 0.01 {
                            out.push(SideRun { a: at(t), b, barrier: None, canopy: canopy(at(t), b) });
                        }
                    }
                    Some(g) => {
                        let seen = lidar_line(g, a, b).map(|l| (l.height, !l.thin || l.hedge));
                        out.push(SideRun { a, b, barrier: seen, canopy: canopy(a, b) });
                    }
                    None => out.push(SideRun { a, b, barrier: None, canopy: canopy(a, b) }),
                }
            }
            out
        })
        .collect()
}

/// What a dense enough cloud shows along a lot line.
#[derive(Clone, Copy, Debug)]
pub struct LidarLine {
    /// A thin line (returns on the line, few 1.25 m to either side): a fence or wall, not a shrub mass.
    pub thin: bool,
    /// Median height of the fence-height returns on the line.
    pub height: f32,
    /// The survey classes most of the line's returns vegetation: a hedge (`Grids::veg_classed` surveys only).
    pub hedge: bool,
}

/// Fence-height returns (0.9-2.8 m) on at least a third of the line: what stands there. `None` where the line shows
/// nothing, or the cloud is too sparse (under 2 returns per square metre) to say.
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
        // The surface at fence height, over a cell that holds returns at that height (not a terrace step or a
        // retaining wall the terrain model smooths: Bern's sloping gardens gave "hedges" with no return near them).
        let stands = |px: f32, py: f32| g.cell_of(px, py).is_some_and(|c| g.band_n[c] > 0);
        let here = [-0.25f32, 0.0, 0.25]
            .iter()
            .filter(|&&o| stands(x + nx * o, y + ny * o))
            .filter_map(|&o| g.ndsm_at(x + nx * o, y + ny * o))
            .filter(|h| band(*h))
            .fold(None, |m: Option<f32>, h| Some(m.map_or(h, |m| m.max(h))));
        if let Some(h) = here {
            on += 1;
            hs.push(h);
        }
        side += [-1.25f32, 1.25].iter().filter(|&&o| g.ndsm_at(x + nx * o, y + ny * o).is_some_and(band)).count();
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

/// The stretches of segment a-b (2 m or more, gaps under 1 m bridged) where the cloud shows something standing at
/// fence height on the line (returns 0.6-2.8 m up in the cell, the surface 0.9-2.8 m up within 0.25 m), each with its
/// median height and whether it is a hedge (vegetation by class where the survey classes it, else a wide mass).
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
                .filter_map(|&o| g.cell_of(p.x + nx * o, p.y + ny * o).filter(|&c| g.band_n[c] > 0))
                .map(|c| g.ndsm[c])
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
            // Vegetation by class where the survey classes it, else a mass as wide beside the line as on it.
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

