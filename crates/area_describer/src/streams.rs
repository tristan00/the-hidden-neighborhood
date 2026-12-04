use area::geom::{centroid, dist_to_boundary, dist_to_line};
use area::{Terrain, Vec2};

use crate::authority::SourceKind;
use crate::scene::{Area, AreaKind, Scene, YardKind};

const STEP_M: f32 = 2.0;
const SEEK_M: f32 = 8.0;
const SIDE_STEP_M: f32 = 0.5;
const DEPTH_M: f32 = 0.15;
const PIECE: usize = 18;
const SMOOTH: usize = 3;
const POOL_HOUSE_M: f32 = 45.0;
const POOL_WATER_M: f32 = 12.0;

fn smooth(v: &[f32], r: usize) -> Vec<f32> {
    (0..v.len())
        .map(|i| {
            let w = &v[i.saturating_sub(r)..(i + r + 1).min(v.len())];
            w.iter().sum::<f32>() / w.len() as f32
        })
        .collect()
}

fn resample(line: &[Vec2]) -> Vec<Vec2> {
    let mut out = vec![line[0]];
    for w in line.windows(2) {
        let n = ((w[1].x - w[0].x).hypot(w[1].y - w[0].y) / STEP_M).ceil().max(1.0) as usize;
        out.extend((1..=n).map(|k| {
            let t = k as f32 / n as f32;
            Vec2::new(w[0].x + (w[1].x - w[0].x) * t, w[0].y + (w[1].y - w[0].y) * t)
        }));
    }
    out
}

fn normals(p: &[Vec2]) -> Vec<Vec2> {
    (0..p.len())
        .map(|i| {
            let (a, b) = (p[i.saturating_sub(2)], p[(i + 2).min(p.len() - 1)]);
            let l = (b.x - a.x).hypot(b.y - a.y).max(1e-3);
            Vec2::new(-(b.y - a.y) / l, (b.x - a.x) / l)
        })
        .collect()
}

fn shore(line: &[Vec2], width: f32, terrain: Option<&Terrain>) -> Vec<(Vec2, Vec2)> {
    let mut mid = resample(line);
    let n = normals(&mid);
    let at = |p: Vec2, n: Vec2, o: f32| Vec2::new(p.x + n.x * o, p.y + n.y * o);
    let z = |p: Vec2| terrain.and_then(|t| t.sample(p));
    let steps = (SEEK_M / SIDE_STEP_M) as i32;
    let lowest = |(p, n): (&Vec2, &Vec2)| {
        let cost = |o: f32| z(at(*p, *n, o)).map(|z| z + 0.01 * o.abs());
        (-steps..=steps).map(|k| k as f32 * SIDE_STEP_M).filter_map(|o| Some((o, cost(o)?))).min_by(|a, b| a.1.total_cmp(&b.1)).map_or(0.0, |b| b.0)
    };
    let offsets: Vec<f32> = mid.iter().zip(&n).map(lowest).collect();
    for ((p, n), o) in mid.iter_mut().zip(&n).zip(smooth(&smooth(&offsets, SMOOTH), SMOOTH)) {
        *p = at(*p, *n, o);
    }
    let n = normals(&mid);
    let max_o = (width * 2.0 / SIDE_STEP_M) as i32;
    let raw_bed: Vec<Option<f32>> = mid.iter().enumerate().map(|(i, p)| {
        z(*p).or_else(|| {
            let mut best: Option<f32> = None;
            for k in 1..=max_o {
                let o = k as f32 * SIDE_STEP_M;
                for side in [-1.0, 1.0] {
                    if let Some(v) = z(at(*p, n[i], side * o)) {
                        best = Some(best.map_or(v, |b| b.min(v)));
                    }
                }
                if best.is_some() {
                    break;
                }
            }
            best
        })
    }).collect();
    let valid: Vec<(usize, f32)> = raw_bed.iter().enumerate().filter_map(|(i, v)| Some((i, (*v)?))).collect();
    let level: Option<Vec<f32>> = (!valid.is_empty()).then(|| {
        let bed: Vec<f32> = (0..mid.len()).map(|i| {
            if let Some(v) = raw_bed[i] {
                return v;
            }
            let pos = valid.partition_point(|&(k, _)| k < i);
            match (pos.checked_sub(1).and_then(|p| valid.get(p)), valid.get(pos)) {
                (Some(&(i0, z0)), Some(&(i1, z1))) => z0 + (z1 - z0) * (i - i0) as f32 / (i1 - i0) as f32,
                (Some(&(_, z0)), None) => z0,
                (None, Some(&(_, z1))) => z1,
                (None, None) => unreachable!(),
            }
        }).collect();
        smooth(&bed, SMOOTH).into_iter().map(|v| v + DEPTH_M).collect()
    });
    let reach = |i: usize, side: f32| {
        let seen = match &level {
            Some(lv) => (1..=max_o)
                .map(|k| k as f32 * SIDE_STEP_M)
                .find(|o| z(at(mid[i], n[i], side * o)).is_some_and(|v| v > lv[i]))
                .unwrap_or(width),
            None => width * 0.5,
        };
        let ripple = 1.0 + 0.12 * (i as f32 * 1.7 + side).sin() + 0.1 * (i as f32 * 0.61 - side * 2.0).sin();
        (seen * ripple).max(width * 0.3)
    };
    let sides = [1.0, -1.0].map(|s| smooth(&smooth(&(0..mid.len()).map(|i| reach(i, s)).collect::<Vec<_>>(), 2), 1));
    (0..mid.len()).map(|i| (at(mid[i], n[i], sides[0][i]), at(mid[i], n[i], -sides[1][i]))).collect()
}

pub fn lay(m: &mut Scene, terrain: Option<&Terrain>) {
    let courses = std::mem::take(&mut m.watercourses);
    m.areas.retain(|a| !courses.iter().any(|w| w.quads.contains(&a.polygon)));
    let lines: Vec<(&Vec<Vec2>, f32)> = courses.iter().flat_map(|w| w.lines.iter().map(|l| (l, w.width))).filter(|l| l.0.len() >= 2).collect();
    for (line, width) in &lines {
        for piece in shore(line, *width, terrain).chunks(PIECE).scan(None, |last, c| {
            let piece: Vec<(Vec2, Vec2)> = last.iter().chain(c).copied().collect();
            *last = c.last().copied();
            Some(piece)
        }) {
            if piece.len() >= 2 {
                let polygon = piece.iter().map(|p| p.0).chain(piece.iter().rev().map(|p| p.1)).map(|p| Vec2::new(p.x.clamp(0.0, m.width), p.y.clamp(0.0, m.height))).collect();
                m.areas.push(Area::new(AreaKind::Water, polygon));
            }
        }
    }
    let wet = |p: Vec2| lines.iter().any(|(l, _)| dist_to_line(p, l) < POOL_WATER_M);
    let housed = |p: Vec2| m.buildings.iter().any(|b| !b.kind.is_outbuilding() && dist_to_boundary(&b.footprint, p) < POOL_HOUSE_M);
    let stray: Vec<Vec<Vec2>> = m
        .yard_objects
        .iter()
        .filter(|y| matches!(y.kind, YardKind::Pool | YardKind::HotTub) && y.source == SourceKind::FineModel)
        .filter(|y| wet(centroid(&y.outline)) || !housed(centroid(&y.outline)))
        .map(|y| y.outline.clone())
        .collect();
    m.yard_objects.retain(|y| !stray.contains(&y.outline));
    m.areas.retain(|a| a.kind != AreaKind::Water || !stray.contains(&a.polygon));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn valley() -> Terrain {
        let side = 31;
        let elevations_m = (0..side * side).map(|i| Some(100.0 + (((i / side) as f32 * 2.0 - 34.0).abs() * 0.4).min(3.0))).collect();
        Terrain { origin: Vec2::new(0.0, 0.0), spacing_m: 2.0, width: side as u32, height: side as u32, elevations_m, reference_m: 100.0 }
    }

    #[test]
    fn a_stream_moves_into_the_channel_and_stops_at_its_banks() {
        let banks = shore(&[Vec2::new(4.0, 30.0), Vec2::new(56.0, 30.0)], 2.5, Some(&valley()));
        for (a, b) in &banks[4..banks.len() - 4] {
            assert!(((a.y + b.y) * 0.5 - 34.0).abs() < 1.2, "{a:?} {b:?}");
            assert!((a.y - b.y).abs() < 4.0);
        }
    }

    #[test]
    fn without_terrain_it_keeps_its_mapped_line() {
        let banks = shore(&[Vec2::new(0.0, 30.0), Vec2::new(60.0, 30.0)], 2.0, None);
        assert!(banks.iter().all(|(a, b)| ((a.y + b.y) * 0.5 - 30.0).abs() < 0.6 && (a.y - b.y).abs() > 1.0));
    }

    #[test]
    fn nodata_channel_holes_do_not_collapse_inland_or_blow_out_below_sea_level() {
        for base in [100.0f32, -5.0f32] {
            let side = 31;
            let elevations_m = (0..side * side).map(|i| {
                let y = (i / side) as f32 * 2.0;
                if (y - 30.0).abs() < 1.5 { None } else { Some(base + ((y - 30.0).abs() * 0.4).min(3.0)) }
            }).collect();
            let t = Terrain { origin: Vec2::new(0.0, 0.0), spacing_m: 2.0, width: side as u32, height: side as u32, elevations_m, reference_m: base };
            let banks = shore(&[Vec2::new(4.0, 30.0), Vec2::new(56.0, 30.0)], 3.0, Some(&t));
            for (a, b) in &banks[4..banks.len() - 4] {
                let w = (a.y - b.y).abs();
                assert!((2.0..=7.0).contains(&w), "base={base} width={w}");
            }
        }
    }
}
