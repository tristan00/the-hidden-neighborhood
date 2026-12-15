//! Barriers a source draws as polygons (a wall's footprint, a hedge's outline): their centreline
//! (LOT61). The polygon is rasterised finely enough that its narrowest width spans several cells,
//! thinned to its medial axis, and the longest path through it simplified; the barrier's thickness
//! is its area over that length. A polygon too large for that is an error of the source, reported.

use super::def::Areas;
use observe::trace;
use map::grid::Mask;
use map::gx::{self, P};
use geo::{Area, BoundingRect, MultiPolygon};

/// (centreline, thickness) of a barrier polygon, or why it has none
pub(super) fn centreline(d: &Areas, m: &MultiPolygon, max_thickness: f64) -> Result<Option<(Vec<P>, f64)>, String> {
    let area = m.unsigned_area();
    let Some(r) = m.bounding_rect() else { return Ok(None) };
    let Some((_, _, hl, hw)) = gx::obb(m) else { return Ok(None) };
    if hl <= 0.0 || hw <= 0.0 {
        return Ok(None);
    }
    // the mean width spans `cells_across` cells
    let width = area / (2.0 * hl);
    if width > max_thickness {
        return Ok(None);
    }
    let cell = (width / d.cells_across).max(d.min_cell);
    let (nx, ny) = (((r.width() / cell).ceil() as usize) + 2, ((r.height() / cell).ceil() as usize) + 2);
    if (nx * ny) as f64 > d.max_cells {
        return Err(format!("a barrier polygon {:.0} x {:.0} m at ({:.0}, {:.0}) is too large to be one barrier", r.width(), r.height(), r.min().x, r.min().y));
    }
    let mut k = Mask::empty(nx, ny, r.min().x - cell, r.min().y - cell, cell);
    k.fill(m, true);
    let lines = trace::longest(&trace::thin(&k));
    let Some(best) = lines.into_iter().max_by(|a, b| gx::length(a).total_cmp(&gx::length(b))) else { return Ok(None) };
    let line = trace::simplify(&best, d.simplify.max(cell));
    let len = gx::length(&line);
    if len < d.min_len || area / len > max_thickness {
        return Ok(None);
    }
    Ok(Some((line, area / len)))
}
