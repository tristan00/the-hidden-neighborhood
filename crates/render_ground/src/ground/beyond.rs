//! The land beyond the map square, as the map's backdrop states it (observe_land
//! terrain/backdrop.rs): its ground on the backdrop's grid, its buildings to their heights, its
//! trees as crowns, its roads at their widths, and past it the ground in rings to the horizon,
//! dropped by the earth's curvature as seen through the air. Where the map holds no backdrop
//! ground, the land beyond is flat at the map's lowest ground (terrain.rs).

use super::palette::Palette;
use map::land::{Backdrop, Horizon};
use map::schema::Terrain;
use render_kit::{Builder, Grid, Paint, Rgb};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    /// the earth's mean radius (m) and the refraction coefficient of the air near the ground
    pub earth_radius: f64,
    pub refraction: f64,
    /// the crown's share of a far tree's height
    pub crown_share: f64,
    /// a far road's lift over the ground (m), so the ground does not show through it
    pub road_lift: f64,
}

/// how far the ground at distance `d` (m) lies under the eye's level plane: d^2 / 2R, the radius
/// lengthened by refraction to R / (1 - k)
fn curve(d: &Def, dist: f64) -> f64 {
    dist * dist * (1.0 - d.refraction) / (2.0 * d.earth_radius)
}

fn grid(t: &Terrain) -> Grid {
    Grid { cell: t.cell, x0: t.x0, y0: t.y0, nx: t.nx, ny: t.ny, z: std::sync::Arc::from(t.z.as_slice()) }
}

/// natural multi-scale field, meadow, and woodland tonal variation shared by both the backdrop
/// terrain and distant horizon rings so the land past the map square never reads as a flat sheet
fn landscape_colour(base: Rgb, mid: [f64; 2]) -> Rgb {
    let n0 = (mid[0] * 0.0021 + 0.3).sin() * (mid[1] * 0.0019 + 0.7).cos();
    let n1 = (mid[0] * 0.00085 + mid[1] * 0.00115).sin() * 0.5 + 0.5;
    let n2 = ((mid[0] * 0.0037 - mid[1] * 0.0029).cos() * (mid[0] * 0.0014 + mid[1] * 0.0031).sin()) * 0.5 + 0.5;
    // medium-scale patchwork (~60-140 m) breaks up bare flat green right outside the map boundary
    let patch = ((mid[0] * 0.011 + 1.1).sin() * (mid[1] * 0.0095 - 0.6).cos()) * 0.5 + 0.5;
    let shade = 0.78 + 0.24 * (0.5 + 0.5 * n0) * (0.80 + 0.25 * n2) * (0.86 + 0.24 * patch);
    let warm_field = (n1 - 0.44).clamp(0.0, 0.56) * 0.26;
    let deep_wood = (0.44 - n1).clamp(0.0, 0.44) * 0.30 + (0.35 - patch).clamp(0.0, 0.35) * 0.22;
    [
        (base[0] as f64 * shade * (1.0 + warm_field * 0.85 - deep_wood * 0.55)).clamp(0.0, 255.0).round() as u8,
        (base[1] as f64 * shade * (1.0 + warm_field * 0.45 - deep_wood * 0.20)).clamp(0.0, 255.0).round() as u8,
        (base[2] as f64 * shade * (0.94 - warm_field * 0.35 - deep_wood * 0.35)).clamp(0.0, 255.0).round() as u8,
    ]
}

/// the backdrop's ground: each grid cell not wholly inside the map square, `drop` under its height,
/// shaded with smooth vertex normals and macro landscape variation so surrounding hills read seamlessly
fn ground(b: &mut Builder, t: &Terrain, g: &Grid, half: f64, drop: f64, paint: &Paint) {
    let z = |i: usize, j: usize| t.z[j * t.nx + i] as f64 - drop;
    let n = |x: f64, y: f64| g.normal([x, y]);
    for j in 0..t.ny.saturating_sub(1) {
        for i in 0..t.nx.saturating_sub(1) {
            let (x0, y0) = (t.x0 + i as f64 * t.cell, t.y0 + j as f64 * t.cell);
            let (x1, y1) = (x0 + t.cell, y0 + t.cell);
            if x0 >= -half && x1 <= half && y0 >= -half && y1 <= half {
                continue;
            }
            let mut qp = paint.clone();
            qp.colour = landscape_colour(paint.colour, [(x0 + x1) * 0.5, (y0 + y1) * 0.5]);
            b.quad_n(
                [x0, y0, z(i, j)],
                [x1, y0, z(i + 1, j)],
                [x1, y1, z(i + 1, j + 1)],
                [x0, y1, z(i, j + 1)],
                [n(x0, y0), n(x1, y0), n(x1, y1), n(x0, y1)],
                &qp,
            );
        }
    }
}

/// the rings to the horizon, a further `drop` under the backdrop so neither shows through the
/// other where they overlap: first a skirt from the edge of the square already drawn (`inner`, its
/// ground `edge`) out to the first ring, then each quad between rings not wholly inside the square,
/// shaded with smooth vertex normals averaged across adjacent quads so distant hills never facet
fn rings(b: &mut Builder, h: &Horizon, d: &Def, inner: f64, edge: &dyn Fn([f64; 2]) -> f64, drop: f64, paint: &Paint) {
    let bins = h.bins;
    let nr = h.rings.len();
    if bins == 0 || nr == 0 {
        return;
    }
    // row 0 is the inner square's rim; rows 1..=nr are horizon rings 0..nr
    let rows = nr + 1;
    let mut pts = vec![[0.0f64; 3]; rows * bins];
    for k in 0..bins {
        let [x, y, _] = h.node(0, k);
        let s = inner / x.abs().max(y.abs()).max(f64::EPSILON);
        let p = [x * s, y * s];
        pts[k] = [p[0], p[1], edge(p) - drop];
    }
    for r in 0..nr {
        let drop_r = curve(d, h.rings[r]) + drop;
        for k in 0..bins {
            let [x, y, z] = h.node(r, k);
            pts[(r + 1) * bins + k] = [x, y, z - drop_r];
        }
    }
    let idx = |row: usize, k: usize| row * bins + (k % bins);
    let inside = |p: [f64; 3]| p[0].abs() <= inner && p[1].abs() <= inner;
    let mut quads: Vec<[usize; 4]> = Vec::with_capacity(nr * bins);
    for k in 0..bins {
        quads.push([idx(0, k), idx(1, k), idx(1, k + 1), idx(0, k + 1)]);
    }
    for r in 0..nr.saturating_sub(1) {
        for k in 0..bins {
            let q = [idx(r + 1, k), idx(r + 2, k), idx(r + 2, k + 1), idx(r + 1, k + 1)];
            if q.iter().all(|&i| inside(pts[i])) {
                continue;
            }
            quads.push(q);
        }
    }
    let mut acc = vec![[0.0f64; 3]; pts.len()];
    let add_tri = |acc: &mut [[f64; 3]], ia: usize, ib: usize, ic: usize| {
        let (a, p, c) = (pts[ia], pts[ib], pts[ic]);
        let (u, v) = ([p[0] - a[0], p[1] - a[1], p[2] - a[2]], [c[0] - a[0], c[1] - a[1], c[2] - a[2]]);
        let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
        for i in [ia, ib, ic] {
            acc[i][0] += n[0];
            acc[i][1] += n[1];
            acc[i][2] += n[2];
        }
    };
    for &[ia, ib, ic, id] in &quads {
        add_tri(&mut acc, ia, ib, ic);
        add_tri(&mut acc, ia, ic, id);
    }
    let normals: Vec<[f64; 3]> = acc
        .into_iter()
        .map(|n| {
            let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
            if l > f64::EPSILON { [n[0] / l, n[1] / l, n[2] / l] } else { [0.0, 0.0, 1.0] }
        })
        .collect();
    for [ia, ib, ic, id] in quads {
        let mid = [
            (pts[ia][0] + pts[ib][0] + pts[ic][0] + pts[id][0]) * 0.25,
            (pts[ia][1] + pts[ib][1] + pts[ic][1] + pts[id][1]) * 0.25,
        ];
        let mut qp = paint.clone();
        qp.colour = landscape_colour(paint.colour, mid);
        b.quad_n(pts[ia], pts[ib], pts[ic], pts[id], [normals[ia], normals[ib], normals[ic], normals[id]], &qp);
    }
}

/// what the backdrop holds, drawn at the heights it states (relative to the map's datum); returns
/// the half-side of the square its ground covers, None where it states no ground
pub fn draw(b: &mut Builder, back: &Backdrop, pal: &Palette, d: &Def, outside: Rgb, half: f64, drop: f64) -> Option<f64> {
    let (building, tree) = (pal.building_default, pal.tree);
    let land = Paint::new("ground", outside);
    let g = back.terrain.as_ref().map(grid);
    // where the backdrop states no ground: the map's lowest, as the flat land beyond (terrain.rs)
    let base = b.ground().map_or(0.0, |g| g.lowest()) - drop;
    let at = |p: [f64; 2]| g.as_ref().map_or(base, |g| g.at(p));
    if let (Some(t), Some(gr)) = (&back.terrain, &g) {
        ground(b, t, gr, half, drop, &land);
    }
    let inner = back.terrain.as_ref().map(|_| back.reach);
    if let Some(h) = &back.horizon {
        rings(b, h, d, inner.unwrap_or(half), &|p| at(p) - drop, 2.0 * drop, &land);
    }
    for f in &back.buildings {
        let Some(outer) = f.rings.first() else { continue };
        let Some(p0) = outer.first() else { continue };
        let z0 = outer.iter().map(|p| at(*p)).fold(f64::INFINITY, f64::min);
        if z0.is_finite() {
            let h = ((p0[0] * 12.9898 + p0[1] * 78.233).sin() * 43758.5453).fract().abs();
            let gain = 0.88 + 0.24 * h;
            let col = [
                (building[0] as f64 * gain).clamp(0.0, 255.0).round() as u8,
                (building[1] as f64 * gain).clamp(0.0, 255.0).round() as u8,
                (building[2] as f64 * gain).clamp(0.0, 255.0).round() as u8,
            ];
            let poly: Vec<&Vec<[f64; 2]>> = f.rings.iter().collect();
            b.prism(&poly, z0, z0 + f.height, &Paint::new("wall/concrete", col));
        }
    }
    let bark = Paint::new("bark", [90, 72, 54]);
    for t in &back.trees {
        let base_z = at(t.p);
        let z0 = base_z + t.height * (1.0 - d.crown_share);
        let h0 = ((t.p[0] * 12.9898 + t.p[1] * 78.233).sin() * 43758.5453).fract().abs();
        let h1 = ((t.p[0] * 39.3468 + t.p[1] * 11.1353).sin() * 24634.6345).fract().abs();
        let gain = 0.84 + 0.30 * h0;
        let warm = 0.14 * (h1 - 0.5);
        let col = [
            ((tree[0] as f64 * 0.58 + 34.0) * (gain + warm)).clamp(0.0, 255.0).round() as u8,
            ((tree[1] as f64 * 0.64 + 18.0) * gain).clamp(0.0, 255.0).round() as u8,
            ((tree[2] as f64 * 0.56 + 22.0) * (gain - warm)).clamp(0.0, 255.0).round() as u8,
        ];
        // clamp narrow lidar crown widths to realistic woodland proportions so horizon trees never spike
        let crown_d = t.crown.max(t.height * 0.38);
        let crown_r = crown_d * 0.5;
        let crown_h = (t.height * d.crown_share).max(0.5);
        // ground each far tree with a slender trunk so backdrop woods never float above hills
        let trunk_r = (crown_d * 0.055).clamp(0.10, 0.35);
        b.cylinder(t.p, trunk_r, base_z - 0.15, z0 + crown_h * 0.32, 6, &bark);
        // crossed alpha-cutout foliage-sprig cards with smooth radial crown normals: fewer
        // triangles than revolved blobs and crisp leafy silhouettes matching foreground trees
        const CARD_UV: [[f32; 2]; 4] = [[0.0, 0.0], [0.5, 0.0], [0.5, 0.5], [0.0, 0.5]];
        let crown_mid = [t.p[0], t.p[1], z0 + crown_h * 0.45];
        let norm3 = |v: [f64; 3]| -> [f64; 3] {
            let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(f64::EPSILON);
            [v[0] / l, v[1] / l, v[2] / l]
        };
        let n_at = |pt: [f64; 3]| norm3([pt[0] - crown_mid[0], pt[1] - crown_mid[1], (pt[2] - crown_mid[2]) + crown_h * 0.28]);
        let ang0 = h0 * std::f64::consts::TAU;
        let leaf_paint = Paint::new("foliage/oval", col);
        for k in 0..3 {
            let a = ang0 + std::f64::consts::PI * k as f64 / 3.0;
            let (ca, sa) = (a.cos(), a.sin());
            let r = crown_r * 1.15;
            let p0 = [t.p[0] - ca * r, t.p[1] - sa * r, z0 - crown_h * 0.06];
            let p1 = [t.p[0] + ca * r, t.p[1] + sa * r, z0 - crown_h * 0.06];
            let p2 = [t.p[0] + ca * r, t.p[1] + sa * r, z0 + crown_h * 1.06];
            let p3 = [t.p[0] - ca * r, t.p[1] - sa * r, z0 + crown_h * 1.06];
            b.quad_n_uv(p0, p1, p2, p3, [n_at(p0), n_at(p1), n_at(p2), n_at(p3)], CARD_UV, &leaf_paint);
        }
        // horizontal mid-crown canopy card closes overhead silhouette from aerial views
        let cap_z = z0 + crown_h * 0.62;
        let cr_cap = crown_r * 1.05;
        let (c0, s0) = (ang0.cos() * cr_cap, ang0.sin() * cr_cap);
        let q0 = [t.p[0] - c0 + s0, t.p[1] - s0 - c0, cap_z];
        let q1 = [t.p[0] + c0 + s0, t.p[1] + s0 - c0, cap_z];
        let q2 = [t.p[0] + c0 - s0, t.p[1] + s0 + c0, cap_z];
        let q3 = [t.p[0] - c0 - s0, t.p[1] - s0 + c0, cap_z];
        let top_col = [
            (col[0] as f64 * 1.06).clamp(0.0, 255.0).round() as u8,
            (col[1] as f64 * 1.06).clamp(0.0, 255.0).round() as u8,
            (col[2] as f64 * 1.04).clamp(0.0, 255.0).round() as u8,
        ];
        b.quad_n_uv(q0, q1, q2, q3, [n_at(q0), n_at(q1), n_at(q2), n_at(q3)], CARD_UV, &Paint::new("foliage/oval", top_col));
    }
    let asphalt = Paint::new("asphalt", pal.surface.get("asphalt").copied().unwrap_or(outside));
    for r in &back.roads {
        for s in r.line.windows(2) {
            let z = (at(s[0]) + at(s[1])) / 2.0 + d.road_lift;
            b.ribbon(s[0], s[1], r.width, z, &asphalt);
        }
    }
    inner
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn horizon_rings_face_upward_and_smooth_slopes() {
        let mut z = vec![0.0; 16];
        z[9] = 120.0; // a hill peak on the outer ring
        let h = Horizon { rings: vec![400.0, 800.0], bins: 8, z, filled: vec![] };
        let d = Def { earth_radius: 6_371_008.8, refraction: 0.13, crown_share: 0.67, road_lift: 0.05 };
        let mut b = Builder::new(None);
        rings(&mut b, &h, &d, 250.0, &|_| 0.0, 0.05, &Paint::new("ground", [132, 132, 128]));
        let pieces = b.finish();
        assert!(!pieces.is_empty());
        let mut any_smooth = false;
        for p in &pieces {
            assert!(!p.mesh.normals.is_empty());
            for tri in p.mesh.normals.chunks_exact(3) {
                for n in tri {
                    assert!(n[2] > 0.0, "horizon normal must face upward, got {n:?}");
                }
                if tri[0] != tri[1] || tri[1] != tri[2] {
                    any_smooth = true;
                }
            }
        }
        assert!(any_smooth, "sloped horizon triangles should carry smooth interpolated vertex normals");
    }
}
