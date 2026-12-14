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
                b.quad([p[0], p[1], z.min(tp)], [q[0], q[1], z.min(tq)], [q[0], q[1], tq], [p[0], p[1], tp], r.wall);
            }
        }
        // the reveals: jambs where an opening ends on this edge, head and sill along its span here
        for h in here.iter().filter(|h| h.reveal > 0.0) {
            let back = |p: Pt| [p[0] + inward[0] * h.reveal, p[1] + inward[1] * h.reveal];
            for s in [h.s0, h.s1].into_iter().filter(|s| *s >= s_a && *s <= s_c) {
                let p = at(a, ax, s - s_a);
                let k = back(p);
                b.quad([p[0], p[1], h.z0], [k[0], k[1], h.z0], [k[0], k[1], h.z1], [p[0], p[1], h.z1], r.wall);
            }
            let (p, q) = (at(a, ax, h.s0.max(s_a) - s_a), at(a, ax, h.s1.min(s_c) - s_a));
            let (pk, qk) = (back(p), back(q));
            for z in [h.z0, h.z1] {
                b.quad([p[0], p[1], z], [q[0], q[1], z], [qk[0], qk[1], z], [pk[0], pk[1], z], r.wall);
            }
        }
        s_a = s_c;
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
            b.quad([p[0], p[1], lo], [q[0], q[1], lo], [q[0], q[1], hi], [p[0], p[1], hi], paint);
        }
    }
}
