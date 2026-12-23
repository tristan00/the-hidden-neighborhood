use crate::occlude::Neighbours;
use render_kit::{Builder, Paint, Pt};

pub struct Hole {
    pub s0: f64,
    pub s1: f64,
    pub z0: f64,
    pub z1: f64,
    pub reveal: f64,
}

pub struct Occlusion<'a> {
    pub bi: usize,
    pub part: Option<usize>,
    pub eave: f64,
    pub ground: f64,
    pub neighbours: &'a Neighbours,
}

pub struct Ring<'a> {
    pub pts: &'a [Pt],
    pub out_sign: f64,
    pub foot: f64,
    pub floor: f64,
    pub top: &'a dyn Fn(Pt) -> f64,
    pub wall: &'a Paint,
    pub plinth: &'a Paint,
}

fn at(a: Pt, ax: Pt, u: f64) -> Pt {
    [a[0] + ax[0] * u, a[1] + ax[1] * u]
}

pub fn unoccluded_spans(occ: Option<&Occlusion>, a: Pt, c: Pt, out: Pt, z0: f64, z1: f64) -> Vec<(Pt, Pt)> {
    let Some(o) = occ else {
        return vec![(a, c)];
    };
    let len = (c[0] - a[0]).hypot(c[1] - a[1]);
    if len <= 1e-4 {
        return vec![];
    }
    let ax = [(c[0] - a[0]) / len, (c[1] - a[1]) / len];
    let edge_occ = o.neighbours.edge_occlusions(o.bi, o.part, o.ground + o.eave, a, c, out, o.ground + z0, o.ground + z1);
    if edge_occ.is_empty() {
        return vec![(a, c)];
    }
    let wz0 = o.ground + z0;
    let wz1 = o.ground + z1;
    let mut spans = Vec::new();
    let mut cur = 0.0;
    for (o0, o1, bzs) in edge_occ {
        if bzs.iter().any(|&(bz0, bz1)| bz0 <= wz0 + 0.02 && bz1 >= wz1 - 0.02) {
            if o0 > cur + 0.05 {
                spans.push((cur, o0));
            }
            cur = cur.max(o1);
        }
    }
    if len > cur + 0.05 {
        spans.push((cur, len));
    }
    spans.into_iter().map(|(s0, s1)| (at(a, ax, s0), at(a, ax, s1))).collect()
}

pub fn draw(b: &mut Builder, r: &Ring, holes: &[Hole], occ: Option<&Occlusion>) {
    let n = r.pts.len();
    let mut s_a = 0.0;
    for i in 0..n {
        let (a, c) = (r.pts[i], r.pts[(i + 1) % n]);
        let l = ((c[0] - a[0]).powi(2) + (c[1] - a[1]).powi(2)).sqrt();
        if l <= 0.0 {
            continue;
        }
        let ax = [(c[0] - a[0]) / l, (c[1] - a[1]) / l];
        let inward = [-ax[1] * r.out_sign, ax[0] * r.out_sign];
        let out = [-inward[0], -inward[1]];
        let s_c = s_a + l;
        let here: Vec<&Hole> = holes.iter().filter(|h| h.s0 < s_c && h.s1 > s_a).collect();
        let max_top = (r.top)(a).max((r.top)(c)).max((r.top)(at(a, ax, l * 0.5)));
        let edge_occ = occ
            .map(|o| {
                o.neighbours.edge_occlusions(
                    o.bi,
                    o.part,
                    o.ground + o.eave,
                    a,
                    c,
                    out,
                    o.ground + r.foot,
                    o.ground + max_top,
                )
            })
            .unwrap_or_default();
        let mut cuts = vec![s_a, s_c];
        cuts.extend(here.iter().flat_map(|h| [h.s0, h.s1]).filter(|s| *s > s_a && *s < s_c));
        for (o0, o1, _) in &edge_occ {
            if *o0 > 0.0 && *o0 < l {
                cuts.push(s_a + *o0);
            }
            if *o1 > 0.0 && *o1 < l {
                cuts.push(s_a + *o1);
            }
        }
        cuts.sort_by(|x, y| x.total_cmp(y));
        cuts.dedup_by(|x, y| (*x - *y).abs() <= 1e-4);
        for w in cuts.windows(2) {
            let (u0, u1) = (w[0], w[1]);
            if u1 - u0 <= 1e-4 {
                continue;
            }
            let (p, q) = (at(a, ax, u0 - s_a), at(a, ax, u1 - s_a));
            let (tp, tq) = ((r.top)(p), (r.top)(q));
            let mid_local = (u0 + u1) * 0.5 - s_a;
            let over: Vec<&&Hole> = here.iter().filter(|h| h.s0 <= u0 + 1e-4 && h.s1 >= u1 - 1e-4).collect();
            let mut skips: Vec<(f64, f64)> = over.iter().map(|h| (h.z0, h.z1)).collect();
            if let Some(o) = occ {
                for (o0, o1, bzs) in &edge_occ {
                    if mid_local >= *o0 && mid_local <= *o1 {
                        for &(bz0, bz1) in bzs {
                            skips.push((bz0 - o.ground, bz1 - o.ground));
                        }
                    }
                }
            }
            skips.sort_by(|x, y| x.0.total_cmp(&y.0));
            let mut z = r.foot;
            for (sz0, sz1) in skips {
                band(b, r, p, q, z, sz0.min(tp.min(tq)));
                z = z.max(sz1);
            }
            let low = tp.min(tq);
            band(b, r, p, q, z, low);
            let z = z.max(low);
            if tp > z + 1e-4 && tq > z + 1e-4 {
                wall_quad(b, r.out_sign, [p[0], p[1], z], [q[0], q[1], z], [q[0], q[1], tq], [p[0], p[1], tp], r.wall);
            } else if tq > z + 1e-4 && tp <= z + 1e-4 {
                let f = ((z - tp) / (tq - tp)).clamp(0.0, 1.0);
                let m = [p[0] + (q[0] - p[0]) * f, p[1] + (q[1] - p[1]) * f];
                wall_quad(b, r.out_sign, [m[0], m[1], z], [q[0], q[1], z], [q[0], q[1], tq], [m[0], m[1], z], r.wall);
            } else if tp > z + 1e-4 && tq <= z + 1e-4 {
                let f = ((tp - z) / (tp - tq)).clamp(0.0, 1.0);
                let m = [p[0] + (q[0] - p[0]) * f, p[1] + (q[1] - p[1]) * f];
                wall_quad(b, r.out_sign, [p[0], p[1], z], [m[0], m[1], z], [m[0], m[1], z], [p[0], p[1], tp], r.wall);
            }
        }
        let reveal_paint = |factor: f64| {
            let mut p = r.wall.clone();
            p.colour = render_kit::scale(r.wall.colour, factor);
            p
        };
        let jamb_paint = reveal_paint(0.86);
        let head_paint = reveal_paint(0.78);
        let sill_paint = reveal_paint(0.94);
        for h in here.iter().filter(|h| h.reveal > 0.0) {
            let back = |p: Pt| [p[0] + inward[0] * h.reveal, p[1] + inward[1] * h.reveal];
            for (s, is_start) in [(h.s0, true), (h.s1, false)] {
                if s >= s_a && s <= s_c {
                    let p = at(a, ax, s - s_a);
                    let k = back(p);
                    let flip = (r.out_sign < 0.0) ^ !is_start;
                    if flip {
                        b.quad([k[0], k[1], h.z0], [p[0], p[1], h.z0], [p[0], p[1], h.z1], [k[0], k[1], h.z1], &jamb_paint);
                    } else {
                        b.quad([p[0], p[1], h.z0], [k[0], k[1], h.z0], [k[0], k[1], h.z1], [p[0], p[1], h.z1], &jamb_paint);
                    }
                }
            }
            let (p, q) = (at(a, ax, h.s0.max(s_a) - s_a), at(a, ax, h.s1.min(s_c) - s_a));
            let (pk, qk) = (back(p), back(q));
            for (z, is_sill) in [(h.z0, true), (h.z1, false)] {
                let paint = if is_sill { &sill_paint } else { &head_paint };
                let flip = (r.out_sign < 0.0) ^ !is_sill;
                if flip {
                    b.quad([q[0], q[1], z], [p[0], p[1], z], [pk[0], pk[1], z], [qk[0], qk[1], z], paint);
                } else {
                    b.quad([p[0], p[1], z], [q[0], q[1], z], [qk[0], qk[1], z], [pk[0], pk[1], z], paint);
                }
            }
        }
        s_a = s_c;
    }
}

fn wall_quad(b: &mut Builder, out_sign: f64, p0: [f64; 3], q0: [f64; 3], q1: [f64; 3], p1: [f64; 3], paint: &Paint) {
    if out_sign < 0.0 {
        b.quad(q0, p0, p1, q1, paint);
    } else {
        b.quad(p0, q0, q1, p1, paint);
    }
}

fn band(b: &mut Builder, r: &Ring, p: Pt, q: Pt, z0: f64, z1: f64) {
    if z1 <= z0 {
        return;
    }
    let mid = r.floor.clamp(z0, z1);
    for (lo, hi, paint) in [(z0, mid, r.plinth), (mid, z1, r.wall)] {
        if hi > lo {
            wall_quad(b, r.out_sign, [p[0], p[1], lo], [q[0], q[1], lo], [q[0], q[1], hi], [p[0], p[1], hi], paint);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opening_reveals_face_into_opening() {
        let mut b = Builder::new(None);
        let wall = Paint::new("wall", [200, 200, 200]);
        let plinth = Paint::new("plinth", [150, 150, 150]);
        let pts = [[0.0, 0.0], [6.0, 0.0], [6.0, 6.0], [0.0, 6.0]];
        let ring = Ring { pts: &pts, out_sign: 1.0, foot: 0.0, floor: 0.0, top: &|_| 3.0, wall: &wall, plinth: &plinth };
        let holes = [Hole { s0: 2.0, s1: 4.0, z0: 1.0, z1: 2.0, reveal: 0.2 }];
        draw(&mut b, &ring, &holes, None);
        let m = &b.finish()[0].mesh;
        let center = [3.0f32, 0.1, 1.5];
        let mut reveals = 0;
        for (ps, ns) in m.positions.chunks_exact(3).zip(m.normals.chunks_exact(3)) {
            let mid = [(ps[0][0] + ps[1][0] + ps[2][0]) / 3.0, (ps[0][1] + ps[1][1] + ps[2][1]) / 3.0, (ps[0][2] + ps[1][2] + ps[2][2]) / 3.0];
            if mid[1] > 0.01 && mid[1] < 0.25 && mid[0] >= 1.9 && mid[0] <= 4.1 {
                let to_center = [center[0] - mid[0], center[1] - mid[1], center[2] - mid[2]];
                let dot = to_center[0] * ns[0][0] + to_center[1] * ns[0][1] + to_center[2] * ns[0][2];
                assert!(dot > 0.0, "reveal normal {:?} at {:?} should point into opening", ns[0], mid);
                reveals += 1;
            }
        }
        assert_eq!(reveals, 8, "expected 4 reveal quads (8 triangles)");
        let min_r = m.colours.iter().map(|c| c[0]).min().unwrap_or(255);
        assert!(min_r < 170, "expected darkened head/jamb reveal colours, got min_r={min_r}");
    }
}
