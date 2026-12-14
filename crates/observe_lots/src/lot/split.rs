//! Terrace unit lots (LOT34): a parcel holding a row of homes whose footprints share walls (each
//! unit's own outline is observed, so are the party walls between them) is split per unit, the land
//! going to the nearest footprint: behind and before a row of aligned units that is the party wall
//! carried straight across the garden. Nothing is split without observed party walls.

use map::gx::{self, P};
use geo::{BooleanOps, BoundingRect, Intersects, MultiPolygon};

/// the homes (indices into `fps`) in chains of footprints that touch: rows sharing party walls
pub(super) fn rows(fps: &[MultiPolygon], touch: f64) -> Vec<Vec<usize>> {
    let n = fps.len();
    let grown: Vec<MultiPolygon> = fps.iter().map(|f| geo::Buffer::buffer(f, touch)).collect();
    let mut up: Vec<usize> = (0..n).collect();
    fn root(up: &mut [usize], mut i: usize) -> usize {
        while up[i] != i {
            up[i] = up[up[i]];
            i = up[i];
        }
        i
    }
    for a in 0..n {
        for b in a + 1..n {
            // a party wall: the grown outlines overlap along a length, not at a corner
            let shared = grown[a].intersection(&fps[b]);
            if !shared.0.is_empty() && geo::Area::unsigned_area(&shared) > touch * touch {
                let (ra, rb) = (root(&mut up, a), root(&mut up, b));
                up[ra] = rb;
            }
        }
    }
    let mut groups: std::collections::BTreeMap<usize, Vec<usize>> = std::collections::BTreeMap::new();
    for i in 0..n {
        let r = root(&mut up, i);
        groups.entry(r).or_default().push(i);
    }
    groups.into_values().filter(|g| g.len() > 1).collect()
}

/// a lot split by nearest footprint: one piece per footprint (the piece holding it), cells of
/// `cell` m; pieces under `min_area` stay with their neighbours (None: no split)
pub(super) fn by_footprint(lot: &MultiPolygon, fps: &[MultiPolygon], cell: f64, min_area: f64) -> Option<Vec<MultiPolygon>> {
    let r = lot.bounding_rect()?;
    let mut idx = gx::SegIndex::new();
    for (k, f) in fps.iter().enumerate() {
        idx.add_mp(f, k);
    }
    let (nx, ny) = (((r.max().x - r.min().x) / cell).ceil() as usize, ((r.max().y - r.min().y) / cell).ceil() as usize);
    let (x0, y0) = (r.min().x, r.min().y);
    let reach = (r.width() + r.height()).max(cell);
    let mut label = vec![usize::MAX; nx * ny];
    for j in 0..ny {
        for i in 0..nx {
            let p = P { x: x0 + (i as f64 + 0.5) * cell, y: y0 + (j as f64 + 0.5) * cell };
            // inside a footprint: that footprint's
            let inside = fps.iter().position(|f| geo::Contains::contains(f, &geo::Point(p)));
            label[j * nx + i] = inside.or_else(|| idx.near(p, reach).map(|x| x.2)).unwrap_or(usize::MAX);
        }
    }
    let mut out = vec![];
    for (k, f) in fps.iter().enumerate() {
        let cellr = gx::grid_region(nx, ny, x0, y0, cell, |i, j| label[j * nx + i] == k);
        let mut a = gx::inter(&gx::union_all(&[cellr, f.clone()]), lot);
        a.0.retain(|p| p.intersects(f));
        if geo::Area::unsigned_area(&a) < min_area {
            return None;
        }
        out.push(a);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use geo::Area;

    #[test]
    fn a_row_of_three_splits_along_its_party_walls() {
        // three 6 m units on a 18 x 30 m parcel, fronts at y = 5
        let lot = gx::mp(gx::rect_poly(0.0, 0.0, 18.0, 30.0));
        let fps: Vec<MultiPolygon> = (0..3).map(|k| gx::mp(gx::rect_poly(k as f64 * 6.0, 5.0, (k + 1) as f64 * 6.0, 15.0))).collect();
        assert_eq!(rows(&fps, 0.2), vec![vec![0, 1, 2]]);
        let parts = by_footprint(&lot, &fps, 0.5, 20.0).unwrap();
        assert_eq!(parts.len(), 3);
        for (k, p) in parts.iter().enumerate() {
            assert!((p.unsigned_area() - 180.0).abs() < 12.0, "{k}: {}", p.unsigned_area());
        }
        // detached houses do not make a row
        let apart: Vec<MultiPolygon> = (0..2).map(|k| gx::mp(gx::rect_poly(k as f64 * 9.0, 5.0, k as f64 * 9.0 + 6.0, 15.0))).collect();
        assert!(rows(&apart, 0.2).is_empty());
    }
}
