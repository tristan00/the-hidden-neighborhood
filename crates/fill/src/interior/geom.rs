//! Plane geometry for plans: a frame aligned to a building (its front door's wall, else its longest
//! wall), and bands and cuts of floors along the frame's axes.

use geo::{Area, BooleanOps, BoundingRect, Coord, MapCoords, MultiPolygon};
use map::gx;
use map::schema::{Building, Pt};

/// a plan frame: `u` along the front wall, `v` into the building, both unit vectors
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pub o: Pt,
    pub u: Pt,
    pub v: Pt,
}

impl Frame {
    /// the frame of a building: along the outer wall its first door is in (v pointing in, away from
    /// the door's outward normal), else along its longest wall (v pointing to its centre)
    pub fn of(b: &Building) -> Option<Frame> {
        let ring = b.rings.first()?;
        let n = ring.len().max(1) as f64;
        let ctr = ring.iter().fold([0.0, 0.0], |s, p| [s[0] + p[0] / n, s[1] + p[1] / n]);
        let edges = ring.windows(2).map(|w| (w[0], w[1])).filter(|(a, c)| dist(*a, *c) > 0.0);
        let (a, c, inward) = match b.doors.first() {
            Some(d) => {
                let q = gx::P { x: d.p[0], y: d.p[1] };
                let at = |e: &(Pt, Pt)| gx::seg_dist(q, gx::P { x: e.0[0], y: e.0[1] }, gx::P { x: e.1[0], y: e.1[1] });
                let (a, c) = edges.min_by(|x, y| at(x).total_cmp(&at(y)))?;
                (a, c, [-d.dir[0], -d.dir[1]])
            }
            None => {
                let (a, c) = edges.max_by(|x, y| dist(x.0, x.1).total_cmp(&dist(y.0, y.1)))?;
                (a, c, [ctr[0] - a[0], ctr[1] - a[1]])
            }
        };
        let u = norm([c[0] - a[0], c[1] - a[1]])?;
        let mut v = [-u[1], u[0]];
        if v[0] * inward[0] + v[1] * inward[1] < 0.0 {
            v = [-v[0], -v[1]];
        }
        Some(Frame { o: a, u: [v[1], -v[0]], v })
    }

    pub fn local(&self, p: Pt) -> Pt {
        let d = [p[0] - self.o[0], p[1] - self.o[1]];
        [d[0] * self.u[0] + d[1] * self.u[1], d[0] * self.v[0] + d[1] * self.v[1]]
    }

    pub fn world(&self, p: Pt) -> Pt {
        [self.o[0] + p[0] * self.u[0] + p[1] * self.v[0], self.o[1] + p[0] * self.u[1] + p[1] * self.v[1]]
    }

    pub fn to_local(&self, m: &MultiPolygon) -> MultiPolygon {
        m.map_coords(|c| {
            let q = self.local([c.x, c.y]);
            Coord { x: q[0], y: q[1] }
        })
    }

    pub fn to_world(&self, m: &MultiPolygon) -> MultiPolygon {
        m.map_coords(|c| {
            let q = self.world([c.x, c.y]);
            Coord { x: q[0], y: q[1] }
        })
    }
}

pub fn dist(a: Pt, b: Pt) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt()
}

pub fn norm(a: Pt) -> Option<Pt> {
    let l = (a[0] * a[0] + a[1] * a[1]).sqrt();
    (l > 0.0).then(|| [a[0] / l, a[1] / l])
}

pub fn area(m: &MultiPolygon) -> f64 {
    m.unsigned_area()
}

/// [x0, y0, x1, y1]; zero for nothing
pub fn bbox(m: &MultiPolygon) -> [f64; 4] {
    m.bounding_rect().map_or([0.0; 4], |r| [r.min().x, r.min().y, r.max().x, r.max().y])
}

/// the part of `m` between `lo` and `hi` along an axis (0: x, 1: y)
pub fn band(m: &MultiPolygon, axis: usize, lo: f64, hi: f64) -> MultiPolygon {
    if hi <= lo || m.0.is_empty() {
        return gx::empty();
    }
    let b = bbox(m);
    // open ends stop just past the floor: the overlay needs finite coordinates
    let (lo, hi) = (lo.max(b[axis] - 1.0), hi.min(b[axis + 2] + 1.0));
    if hi <= lo {
        return gx::empty();
    }
    let r = if axis == 0 { gx::rect_poly(lo, b[1] - 1.0, hi, b[3] + 1.0) } else { gx::rect_poly(b[0] - 1.0, lo, b[2] + 1.0, hi) };
    gx::clean(m.intersection(&gx::mp(r)))
}

/// where to cut across an axis so the part of `m` from its low end holds `target` of area
pub fn cut_at_area(m: &MultiPolygon, axis: usize, target: f64) -> f64 {
    let b = bbox(m);
    let (mut lo, mut hi) = (b[axis], b[axis + 2]);
    let lo0 = lo;
    // bisection: the area below a cut grows with the cut; float halving ends it
    while hi - lo > gx::gd().eps_len {
        let mid = (lo + hi) / 2.0;
        if area(&band(m, axis, lo0 - 1.0, mid)) < target {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    (lo + hi) / 2.0
}
