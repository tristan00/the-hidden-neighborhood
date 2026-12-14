//! Roof faces from fitted planes: each sample cell labelled with its plane; every footprint cell
//! inside the outline takes the label of the nearest labelled cell (the wall inset, stray and
//! unexplained cells go to their neighbours); each plane's cells become polygons (cell steps
//! simplified away, clipped to the outline) whose corners take the plane's height there. Faces
//! steeper than `max_slope` (a wall's returns caught by a plane) are left out.

use super::planes::Fit;
use crate::fit::z_at;
use map::grid::Mask;
use map::gx::{self, P};
use map::schema::RoofFace;
use serde::Deserialize;

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct FaceDef {
    /// cell steps smaller than this (m) are simplified away
    pub simplify: f64,
    /// faces smaller than this (m2) are left out
    pub min_area: f64,
    /// faces steeper than this (degrees) are walls, not roof
    pub max_slope: f64,
}

/// the faces of one roof: samples (x, y, height) `step` apart and their fit, over the outline
pub fn faces(pts: &[[f64; 3]], fit: &Fit, poly: &geo::MultiPolygon, step: f64, d: &FaceDef) -> Vec<RoofFace> {
    let Some(bb) = geo::BoundingRect::bounding_rect(poly) else { return vec![] };
    let (x0, y0) = ((bb.min().x / step).floor() * step - step, (bb.min().y / step).floor() * step - step);
    let nx = ((bb.max().x - x0) / step).ceil() as usize + 1;
    let ny = ((bb.max().y - y0) / step).ceil() as usize + 1;
    let at = |x: f64, y: f64| -> Option<usize> {
        let (i, j) = (((x - x0) / step).floor(), ((y - y0) / step).floor());
        (i >= 0.0 && j >= 0.0 && (i as usize) < nx && (j as usize) < ny).then(|| j as usize * nx + i as usize)
    };
    let mut label: Vec<Option<usize>> = vec![None; nx * ny];
    for (p, l) in pts.iter().zip(&fit.label) {
        if let (Some(k), Some(l)) = (at(p[0], p[1]), l) {
            if fit.planes[*l].slope <= d.max_slope {
                label[k] = Some(*l);
            }
        }
    }
    let mut inside = Mask::empty(nx, ny, x0, y0, step);
    inside.fill(poly, true);
    // labels spread out to every cell inside the outline, one ring of cells at a time
    loop {
        let mut next = label.clone();
        let mut grew = false;
        for k in 0..nx * ny {
            if label[k].is_some() || !inside.v[k] {
                continue;
            }
            let (i, j) = (k % nx, k / nx);
            let near = [(i.wrapping_sub(1), j), (i + 1, j), (i, j.wrapping_sub(1)), (i, j + 1)].into_iter().filter(|(a, b)| *a < nx && *b < ny).find_map(|(a, b)| label[b * nx + a]);
            if near.is_some() {
                next[k] = near;
                grew = true;
            }
        }
        label = next;
        if !grew {
            break;
        }
    }
    let dec = map::units::decimal_scale(gx::gd().decimals);
    let mut out = vec![];
    for (l, pl) in fit.planes.iter().enumerate() {
        if pl.slope > d.max_slope {
            continue;
        }
        let mut m = Mask::empty(nx, ny, x0, y0, step);
        for k in 0..nx * ny {
            m.v[k] = inside.v[k] && label[k] == Some(l);
        }
        let shape = gx::inter(&m.polys(d.simplify), poly);
        for pg in &shape.0 {
            if geo::Area::unsigned_area(pg) < d.min_area {
                continue;
            }
            let ring: Vec<[f64; 3]> = pg.exterior().0.iter().map(|c: &P| {
                let q = gx::round_pt(*c);
                [q[0], q[1], (z_at(&pl.c, c.x, c.y) * dec).round() / dec]
            }).collect();
            out.push(RoofFace { ring, source: "lidar".into(), inferred: false });
        }
    }
    out
}
