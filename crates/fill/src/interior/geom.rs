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
    if hi <= b[axis] || lo >= b[axis + 2] {
        return gx::empty();
    }
    if lo <= b[axis] && hi >= b[axis + 2] {
        return m.clone();
    }
    // open ends stop just past the floor: the overlay needs finite coordinates
    let (lo, hi) = (lo.max(b[axis] - 1.0), hi.min(b[axis + 2] + 1.0));
    if hi <= lo {
        return gx::empty();
    }
    let r = if axis == 0 { gx::rect_poly(lo, b[1] - 1.0, hi, b[3] + 1.0) } else { gx::rect_poly(b[0] - 1.0, lo, b[2] + 1.0, hi) };
    gx::clean(m.intersection(&gx::mp(r)))
}

/// exact area of a closed ring clipped to `coord[axis] <= cut` (Green's theorem in coordinates
/// shifted to `cut`, where closing segments along the cut line contribute zero)
fn ring_area_below(ring: &[Coord], axis: usize, cut: f64) -> f64 {
    let mut sum = 0.0;
    for w in ring.windows(2) {
        let (a, b) = (w[0], w[1]);
        let (va, vb) = if axis == 0 { (a.x - cut, b.x - cut) } else { (a.y - cut, b.y - cut) };
        if va >= 0.0 && vb >= 0.0 {
            continue;
        }
        let (p0, p1) = if va <= 0.0 && vb <= 0.0 {
            (a, b)
        } else {
            let t = va / (va - vb);
            let m = Coord { x: a.x + t * (b.x - a.x), y: a.y + t * (b.y - a.y) };
            if va < 0.0 { (a, m) } else { (m, b) }
        };
        let (x0, y0, x1, y1) = if axis == 0 {
            (p0.x - cut, p0.y, p1.x - cut, p1.y)
        } else {
            (p0.x, p0.y - cut, p1.x, p1.y - cut)
        };
        sum += x0 * y1 - x1 * y0;
    }
    (sum * 0.5).abs()
}

/// exact area of `m` with `coord[axis] <= cut`
pub fn area_below(m: &MultiPolygon, axis: usize, cut: f64) -> f64 {
    m.0.iter()
        .map(|p| {
            let ext = ring_area_below(&p.exterior().0, axis, cut);
            let holes: f64 = p.interiors().iter().map(|h| ring_area_below(&h.0, axis, cut)).sum();
            (ext - holes).max(0.0)
        })
        .sum()
}

/// where to cut across an axis so the part of `m` from its low end holds `target` of area
pub fn cut_at_area(m: &MultiPolygon, axis: usize, target: f64) -> f64 {
    let b = bbox(m);
    let (mut lo, mut hi) = (b[axis], b[axis + 2]);
    // bisection: the area below a cut grows with the cut; float halving ends it
    while hi - lo > gx::gd().eps_len {
        let mid = (lo + hi) / 2.0;
        if area_below(m, axis, mid) < target {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    (lo + hi) / 2.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use geo::{LineString, Polygon};

    #[test]
    fn area_below_matches_boolean_band_on_nonconvex_and_holed() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        // C-shaped polygon with a square hole inside one arm
        let ext = LineString(vec![
            Coord { x: 0.0, y: 0.0 },
            Coord { x: 10.0, y: 0.0 },
            Coord { x: 10.0, y: 3.0 },
            Coord { x: 3.0, y: 3.0 },
            Coord { x: 3.0, y: 7.0 },
            Coord { x: 10.0, y: 7.0 },
            Coord { x: 10.0, y: 10.0 },
            Coord { x: 0.0, y: 10.0 },
            Coord { x: 0.0, y: 0.0 },
        ]);
        let hole = LineString(vec![
            Coord { x: 1.0, y: 1.0 },
            Coord { x: 1.0, y: 2.0 },
            Coord { x: 2.0, y: 2.0 },
            Coord { x: 2.0, y: 1.0 },
            Coord { x: 1.0, y: 1.0 },
        ]);
        let mp = MultiPolygon(vec![Polygon::new(ext, vec![hole])]);
        for axis in 0..2 {
            for k in 1..20 {
                let cut = k as f64 * 0.5;
                let exact = area_below(&mp, axis, cut);
                let ref_a = area(&band(&mp, axis, -1.0, cut));
                assert!((exact - ref_a).abs() < 1e-6, "axis {axis} cut {cut}: {exact} vs {ref_a}");
            }
        }
    }
}
