//! The map's integrity, checked before it is written: every coordinate finite, every ring with at
//! least a triangle's corners, every height and level count non-negative and finite. A map that
//! fails is not written: the failures name the objects.

use crate::schema::Map;

/// fewest corners a ring has to enclose anything
const RING_CORNERS: usize = 3;

fn bad_pts<'a>(pts: impl IntoIterator<Item = &'a [f64; 2]>) -> bool {
    pts.into_iter().any(|p| !p[0].is_finite() || !p[1].is_finite())
}

fn bad_rings(rings: &[Vec<[f64; 2]>]) -> bool {
    rings.iter().any(|r| r.len() < RING_CORNERS || bad_pts(r))
}

fn bad_value(v: f64) -> bool {
    !v.is_finite() || v < 0.0
}

/// what is wrong with the map, one line per object; empty when it may be written
pub fn check(m: &Map) -> Vec<String> {
    let mut out = vec![];
    for (i, b) in m.buildings.iter().enumerate() {
        if bad_rings(&b.rings) {
            out.push(format!("building {i} ({}): a ring with a non-finite coordinate or under {RING_CORNERS} corners", b.id));
        }
        if bad_value(b.eave) || bad_value(b.ridge) || bad_value(b.levels) {
            out.push(format!("building {i} ({}): eave {}, ridge {} or levels {} negative or not finite", b.id, b.eave, b.ridge, b.levels));
        }
    }
    for (i, l) in m.lots.iter().enumerate() {
        if bad_rings(&l.rings) {
            out.push(format!("lot {i}: a ring with a non-finite coordinate or under {RING_CORNERS} corners"));
        }
    }
    for (i, s) in m.surfaces.iter().enumerate() {
        if bad_rings(&s.rings) {
            out.push(format!("surface {i} ({}): a ring with a non-finite coordinate or under {RING_CORNERS} corners", s.kind));
        }
    }
    for (i, s) in m.streets.iter().enumerate() {
        if bad_pts(&s.line) {
            out.push(format!("street {i}: a non-finite coordinate"));
        }
    }
    for (i, b) in m.barriers.iter().enumerate() {
        if bad_pts(&b.line) || bad_value(b.height) {
            out.push(format!("barrier {i} ({}): a non-finite coordinate, or height {} negative or not finite", b.kind, b.height));
        }
    }
    for (i, t) in m.trees.iter().enumerate() {
        if bad_pts([&t.p]) || bad_value(t.height) {
            out.push(format!("tree {i}: a non-finite position, or height {} negative or not finite", t.height));
        }
    }
    out
}
