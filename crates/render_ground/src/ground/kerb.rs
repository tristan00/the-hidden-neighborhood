use anyhow::Result;
use map::schema::{Curb, Map};
use render_kit::plane::{bbox, dir, inside, seg_dist};
use render_kit::{Builder, Paint, Pt, Rgb};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Def {
    width: f64,
    chamfer: f64,
    join: f64,
    flare: f64,
    colour: Rgb,
}

pub(super) struct CurbSpan {
    pub(super) pts: Vec<(Pt, f64)>,
    pub(super) bb: [f64; 4],
}

fn height_at(s: f64, len: f64, h: f64, ends: [Option<f64>; 2], flare: f64) -> f64 {
    let mut z = h;
    for (k, low) in ends.iter().enumerate() {
        if let Some(lo) = low {
            let from = if k == 0 { s } else { len - s };
            if from < flare {
                z = z.min(lo + (h - lo) * from / flare);
            }
        }
    }
    z
}

fn simplify_line(pts: &[Pt], tol: f64) -> Vec<Pt> {
    if pts.len() <= 2 {
        return pts.to_vec();
    }
    let tol2 = tol * tol;
    let mut keep = vec![false; pts.len()];
    keep[0] = true;
    keep[pts.len() - 1] = true;
    let mut stack = vec![(0usize, pts.len() - 1)];
    while let Some((lo, hi)) = stack.pop() {
        if hi <= lo + 1 {
            continue;
        }
        let (a, b) = (pts[lo], pts[hi]);
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let l2 = dx * dx + dy * dy;
        let mut best_i = lo;
        let mut best_d2 = 0.0f64;
        for (i, &p) in pts.iter().enumerate().take(hi).skip(lo + 1) {
            let t = if l2 > 1e-12 { (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l2).clamp(0.0, 1.0) } else { 0.0 };
            let (qx, qy) = (a[0] + dx * t, a[1] + dy * t);
            let d2 = (p[0] - qx) * (p[0] - qx) + (p[1] - qy) * (p[1] - qy);
            if d2 > best_d2 {
                best_d2 = d2;
                best_i = i;
            }
        }
        if best_d2 > tol2 {
            keep[best_i] = true;
            stack.push((lo, best_i));
            stack.push((best_i, hi));
        }
    }
    pts.iter().zip(keep).filter_map(|(&p, k)| k.then_some(p)).collect()
}

fn gutter_grit(b: &mut Builder, map: &Map, base: f64, width: f64) {
    let roads: Vec<_> = map.surfaces.iter()
        .filter(|s| s.kind == "asphalt" && s.lift <= 0.0 && !s.rings.is_empty())
        .map(|s| (bbox(&s.rings), &s.rings))
        .collect();
    if roads.is_empty() {
        return;
    }
    let drains: Vec<_> = map.props.iter().filter(|p| p.kind == "storm_inlet").map(|p| p.p).collect();
    let tones = [[105, 92, 75], [145, 138, 125], [83, 78, 72], [169, 153, 132], [118, 112, 99]];
    let paints = tones.map(|rgb| Paint::new("gravel", rgb));
    for curb in map.curbs.iter().filter(|c| !c.lowered && c.height > 0.05) {
        for pair in curb.line.windows(2) {
            let Some((u, len)) = dir(pair[0], pair[1]) else { continue };
            let mut state = pair[0][0].to_bits().rotate_left(21) ^ pair[0][1].to_bits() ^ 0x6c35_7719;
            let mut rand = || {
                state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                (state >> 32) as f64 / 4294967296.0
            };
            let mut along = 0.13 + 0.65 * rand();
            while along < len - 0.12 {
                let anchor = along;
                along += 0.30 + 1.34 * rand();
                for sign in [-1.0, 1.0] {
                    let at = |a: f64, d: f64| {
                        let offset = sign * (width * 0.5 + d);
                        [pair[0][0] + a * u[0] - offset * u[1], pair[0][1] + a * u[1] + offset * u[0]]
                    };
                    let p = at(anchor, 0.068);
                    if !roads.iter().any(|(bb, rings)| {
                        p[0] >= bb[0] && p[1] >= bb[1] && p[0] <= bb[2] && p[1] <= bb[3] && inside(rings, p)
                    }) {
                        continue;
                    }
                    if drains.iter().any(|q| (q[0] - p[0]).powi(2) + (q[1] - p[1]).powi(2) < 0.31) {
                        continue;
                    }
                    for _ in 0..(2 + (rand() * 6.0) as usize) {
                        let q = at(anchor + 0.22 * (rand() - 0.5), 0.018 + 0.14 * rand().powi(2));
                        let radius = 0.003 + 0.011 * rand().powi(2);
                        let angle = std::f64::consts::TAU * rand();
                        let apex = [q[0] + radius * 0.17, q[1], base + radius * (0.29 + 0.49 * rand())];
                        let paint = &paints[(rand() * paints.len() as f64) as usize];
                        let ring = std::array::from_fn::<_, 5, _>(|i| {
                            let (sin, cos) = (angle + i as f64 * std::f64::consts::TAU / 5.0).sin_cos();
                            let r = radius * (0.68 + 0.53 * rand());
                            [q[0] + cos * r, q[1] + sin * r, base - 0.0006]
                        });
                        for i in 0..5 {
                            b.tri(ring[i], ring[(i + 1) % 5], apex, paint);
                        }
                    }
                }
            }
        }
    }
}

pub(super) fn curb_spans(map: &Map) -> Result<Vec<CurbSpan>> {
    let d: Def = map::defs::load("render/curbs")?;
    let near = |p: Pt, q: Pt| (p[0] - q[0]).hypot(p[1] - q[1]) <= d.join;
    let lowered: Vec<&Curb> = map.curbs.iter().filter(|c| c.lowered).collect();
    let drives: Vec<(&[Vec<Pt>], [f64; 4])> = map
        .surfaces
        .iter()
        .filter(|s| s.kind == "driveway" && !s.rings.is_empty())
        .map(|s| (s.rings.as_slice(), bbox(&s.rings)))
        .collect();
    let on_driveway = |p: Pt| -> bool {
        let pad = 0.35;
        drives.iter().any(|(rings, bb)| {
            p[0] >= bb[0] - pad
                && p[0] <= bb[2] + pad
                && p[1] >= bb[1] - pad
                && p[1] <= bb[3] + pad
                && (inside(rings, p) || rings.iter().any(|r| r.windows(2).any(|w| seg_dist(p, w[0], w[1]) <= pad)))
        })
    };
    let mut out = Vec::with_capacity(map.curbs.len());
    for c in &map.curbs {
        let line = simplify_line(&c.line, 0.02);
        let (Some(first), Some(last)) = (line.first(), line.last()) else { continue };
        let meets = |p: Pt| if c.lowered { None } else { lowered.iter().find(|l| l.line.first().is_some_and(|q| near(p, *q)) || l.line.last().is_some_and(|q| near(p, *q))).map(|l| l.height) };
        let ends = [meets(*first), meets(*last)];
        let len: f64 = line.windows(2).filter_map(|s| dir(s[0], s[1])).map(|x| x.1).sum();
        let mut pts: Vec<(Pt, f64)> = Vec::with_capacity(line.len() + 2);
        let mut along = 0.0;
        let drive_step = 0.45;
        for (si, s) in line.windows(2).enumerate() {
            let Some((u, l)) = dir(s[0], s[1]) else { continue };
            let mut cuts = vec![0.0, l];
            for x in [d.flare - along, len - d.flare - along] {
                if x > 1e-4 && x < l - 1e-4 {
                    cuts.push(x);
                }
            }
            if !drives.is_empty() && l > drive_step {
                let n = (l / drive_step).ceil() as usize;
                for k in 1..n {
                    cuts.push(l * k as f64 / n as f64);
                }
            }
            cuts.sort_by(f64::total_cmp);
            cuts.dedup_by(|a, b| (*a - *b).abs() < 1e-4);
            for (ci, &w) in cuts.iter().enumerate() {
                if si > 0 && ci == 0 {
                    continue;
                }
                let p = [s[0][0] + u[0] * w, s[0][1] + u[1] * w];
                let h = height_at(along + w, len, c.height, ends, d.flare);
                let h = if on_driveway(p) { h.min(0.015) } else { h };
                pts.push((p, h));
            }
            along += l;
        }
        if !c.lowered && !drives.is_empty() && pts.len() >= 2 {
            let mut dist_from_low = vec![f64::INFINITY; pts.len()];
            for i in 0..pts.len() {
                if pts[i].1 <= 0.02 {
                    dist_from_low[i] = 0.0;
                } else if i > 0 {
                    let step_d = (pts[i].0[0] - pts[i - 1].0[0]).hypot(pts[i].0[1] - pts[i - 1].0[1]);
                    dist_from_low[i] = dist_from_low[i].min(dist_from_low[i - 1] + step_d);
                }
            }
            for i in (0..pts.len()).rev() {
                if i + 1 < pts.len() {
                    let step_d = (pts[i + 1].0[0] - pts[i].0[0]).hypot(pts[i + 1].0[1] - pts[i].0[1]);
                    dist_from_low[i] = dist_from_low[i].min(dist_from_low[i + 1] + step_d);
                }
                if dist_from_low[i] < d.flare {
                    let lo = 0.015;
                    pts[i].1 = pts[i].1.min(lo + (c.height - lo) * dist_from_low[i] / d.flare);
                }
            }
        }
        if pts.len() < 2 {
            continue;
        }
        let bb = pts.iter().fold([f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY], |b, (p, _)| {
            [b[0].min(p[0]), b[1].min(p[1]), b[2].max(p[0]), b[3].max(p[1])]
        });
        out.push(CurbSpan { pts, bb });
    }
    Ok(out)
}

pub fn draw(b: &mut Builder, map: &Map) -> Result<()> {
    let d: Def = map::defs::load("render/curbs")?;
    let paint = Paint::new("curb", d.colour);
    let road_base = super::surface::road_base_z();
    gutter_grit(b, map, road_base, d.width);
    let terrain = b.ground().cloned();
    for span in curb_spans(map)? {
        let pts = span.pts;
        let seg_n: Vec<Pt> = pts
            .windows(2)
            .map(|w| dir(w[0].0, w[1].0).map_or([0.0, 1.0], |(u, _)| [-u[1], u[0]]))
            .collect();
        let mut verts: Vec<Pt> = Vec::with_capacity(pts.len());
        for i in 0..pts.len() {
            let n = if i == 0 {
                seg_n[0]
            } else if i + 1 == pts.len() {
                seg_n[seg_n.len() - 1]
            } else {
                let (n0, n1) = (seg_n[i - 1], seg_n[i]);
                let sx = n0[0] + n1[0];
                let sy = n0[1] + n1[1];
                let sl = sx.hypot(sy);
                if sl > 1e-5 {
                    let b_n = [sx / sl, sy / sl];
                    let cos_a = (b_n[0] * n0[0] + b_n[1] * n0[1]).max(0.62);
                    [b_n[0] / cos_a, b_n[1] / cos_a]
                } else {
                    n0
                }
            };
            verts.push(n);
        }
        let mut distance = 0.0;
        for i in 0..pts.len() - 1 {
            let a = pts[i].0;
            let Some((u, length)) = dir(a, pts[i + 1].0) else { continue };
            b.project_uv("curb", |b| {
                stone_miter(b, a, pts[i + 1].0, verts[i], verts[i + 1], super::surface::curb_top_z(pts[i].1), super::surface::curb_top_z(pts[i + 1].1), i == 0, i + 2 == pts.len(), &d, &paint);
            }, |p, n| {
                let (x, y) = (p[0] as f64 - a[0], p[1] as f64 - a[1]);
                let along = distance + x * u[0] + y * u[1];
                let across = if n[2].abs() > 0.5 {
                    y * u[0] - x * u[1]
                } else {
                    p[2] as f64 - terrain.as_ref().map_or(0.0, |g| g.at([p[0] as f64, p[1] as f64])) - road_base
                };
                [along as f32, across as f32]
            });
            distance += length;
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn stone_miter(b: &mut Builder, a: Pt, e: Pt, na: Pt, ne: Pt, ha: f64, he: f64, cap_start: bool, cap_end: bool, d: &Def, paint: &Paint) {
    let w = d.width / 2.0;
    let at = |p: Pt, n: Pt, off: f64, z: f64| [p[0] + n[0] * off, p[1] + n[1] * off, z];
    let section = |p: Pt, n: Pt, h: f64| -> [[f64; 3]; 6] {
        let c = d.chamfer.min(h / 2.0);
        [at(p, n, -w, 0.0), at(p, n, w, 0.0), at(p, n, w, h - c), at(p, n, w - c, h), at(p, n, c - w, h), at(p, n, -w, h - c)]
    };
    let (sa, se) = (section(a, na, ha), section(e, ne, he));
    let k = sa.len();
    for i in 1..k {
        let j = (i + 1) % k;
        b.quad(sa[i], sa[j], se[j], se[i], paint);
    }
    if cap_start {
        for i in 1..k - 1 {
            b.tri(sa[0], sa[i + 1], sa[i], paint);
        }
    }
    if cap_end {
        for i in 1..k - 1 {
            b.tri(se[0], se[i], se[i + 1], paint);
        }
    }
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
fn stone(b: &mut Builder, a: Pt, e: Pt, ha: f64, he: f64, cap_start: bool, cap_end: bool, d: &Def, paint: &Paint) {
    let Some((u, _)) = dir(a, e) else { return };
    let n = [-u[1], u[0]];
    stone_miter(b, a, e, n, n, ha, he, cap_start, cap_end, d, paint);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grit_is_stable_and_follows_the_asphalt_side() {
        let mut map = Map::default();
        map.curbs.push(Curb { line: vec![[0.0, 0.0], [8.0, 0.0]], height: 0.14, lowered: false, inferred: false, filled_by: String::new() });
        map.surfaces.push(map::schema::Surface {
            kind: "asphalt".into(),
            rings: vec![vec![[0.0, 0.0], [8.0, 0.0], [8.0, -1.0], [0.0, -1.0]]],
            ..Default::default()
        });
        let draw = |map: &Map| {
            let mut b = Builder::new(None);
            gutter_grit(&mut b, map, 0.09, 0.15);
            b.finish()
        };
        let first = draw(&map);
        let points = &first[0].mesh.positions;
        assert_eq!(points, &draw(&map)[0].mesh.positions);
        assert!(points.iter().all(|p| (-0.26..-0.075).contains(&p[1]) && (0.089..0.102).contains(&p[2])));
        map.curbs[0].lowered = true;
        assert!(draw(&map).is_empty());
    }

    #[test]
    fn kerb_stone_normals_face_outward() {
        let mut b = Builder::new(None);
        let d = Def { width: 0.15, chamfer: 0.02, join: 0.5, flare: 0.5, colour: [180, 180, 180] };
        let paint = Paint::new("curb", d.colour);
        stone(&mut b, [0.0, 0.0], [2.0, 0.0], 0.15, 0.15, true, true, &d, &paint);
        let m = &b.finish()[0].mesh;
        let center = [1.0f32, 0.0, 0.075];
        for (ps, ns) in m.positions.chunks_exact(3).zip(m.normals.chunks_exact(3)) {
            let mid = [(ps[0][0] + ps[1][0] + ps[2][0]) / 3.0, (ps[0][1] + ps[1][1] + ps[2][1]) / 3.0, (ps[0][2] + ps[1][2] + ps[2][2]) / 3.0];
            let out = [mid[0] - center[0], mid[1] - center[1], mid[2] - center[2]];
            let dot = out[0] * ns[0][0] + out[1] * ns[0][1] + out[2] * ns[0][2];
            assert!(dot > 0.0, "kerb face normal {:?} at {:?} should point outward", ns[0], mid);
        }
    }
}
