//! A ring of wall with its openings cut: each edge split into vertical strips wherever an opening
//! starts or ends; in each strip the wall is drawn between the openings over it, from the foot up
//! to the top (the eave, or the roof over a gable); each opening's reveal (its jambs, head and sill
//! faces) runs back into the wall to the depth the map gives. Below the ground floor the wall is the
//! plinth. Openings are placed by distance along the ring, so one on a run of nearly straight edges
//! (a curved wall) is cut from each edge it crosses.

use render_kit::{Builder, Paint, Pt};

/// an opening as the wall sees it: from s0 to s1 along the ring, from z0 to z1, `reveal` deep
pub struct Hole {
    pub s0: f64,
    pub s1: f64,
    pub z0: f64,
    pub z1: f64,
    pub reveal: f64,
}

/// how a ring of wall is drawn
pub struct Ring<'a> {
    /// the ring's points (open), with a point wherever the top bends
    pub pts: &'a [Pt],
    /// +1: out is right of the ring's direction; -1: left
    pub out_sign: f64,
    pub foot: f64,
    /// the ground floor: below it the wall is the plinth
    pub floor: f64,
    pub top: &'a dyn Fn(Pt) -> f64,
    pub wall: &'a Paint,
    pub plinth: &'a Paint,
}

fn at(a: Pt, ax: Pt, u: f64) -> Pt {
    [a[0] + ax[0] * u, a[1] + ax[1] * u]
}

pub fn draw(b: &mut Builder, r: &Ring, holes: &[Hole]) {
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
        let s_c = s_a + l;
        let here: Vec<&Hole> = holes.iter().filter(|h| h.s0 < s_c && h.s1 > s_a).collect();
        let mut cuts = vec![s_a, s_c];
        cuts.extend(here.iter().flat_map(|h| [h.s0, h.s1]).filter(|s| *s > s_a && *s < s_c));
        cuts.sort_by(|x, y| x.total_cmp(y));
        cuts.dedup();
        for w in cuts.windows(2) {
            let (u0, u1) = (w[0], w[1]);
            let (p, q) = (at(a, ax, u0 - s_a), at(a, ax, u1 - s_a));
            let (tp, tq) = ((r.top)(p), (r.top)(q));
            let mut over: Vec<&&Hole> = here.iter().filter(|h| h.s0 <= u0 && h.s1 >= u1).collect();
            over.sort_by(|x, y| x.z0.total_cmp(&y.z0));
            let mut z = r.foot;
            for h in over {
                band(b, r, p, q, z, h.z0.min(tp.min(tq)));
                z = z.max(h.z1);
            }
            // up to the top: square to the lower of its ends, then the slope under a gable
            let low = tp.min(tq);
            band(b, r, p, q, z, low);
            let z = z.max(low);
            if tp > z || tq > z {
                wall_quad(b, r.out_sign, [p[0], p[1], z.min(tp)], [q[0], q[1], z.min(tq)], [q[0], q[1], tq], [p[0], p[1], tp], r.wall);
            }
        }
        // the reveals: jambs where an opening ends on this edge, head and sill along its span here,
        // each wound so its normal points into the opening for accurate sky occlusion and shadow bias,
        // with subtle recess self-shadowing (head darkest under lintel, jambs shaded, sill catching sky)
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

/// a vertical wall face wound so its normal faces outward (`out_sign` > 0: right of p->q)
fn wall_quad(b: &mut Builder, out_sign: f64, p0: [f64; 3], q0: [f64; 3], q1: [f64; 3], p1: [f64; 3], paint: &Paint) {
    if out_sign < 0.0 {
        b.quad(q0, p0, p1, q1, paint);
    } else {
        b.quad(p0, q0, q1, p1, paint);
    }
}

/// solid wall from z0 to z1 between p and q: plinth below the floor, wall above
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
        draw(&mut b, &ring, &holes);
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
        // head reveal is shaded darker than exterior wall for recessed window depth
        let min_r = m.colours.iter().map(|c| c[0]).min().unwrap_or(255);
        assert!(min_r < 170, "expected darkened head/jamb reveal colours, got min_r={min_r}");
    }
}
