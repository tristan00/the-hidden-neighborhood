//! What stands on a roof, measured in the lidar: samples standing above the roof's faces (their
//! lower envelope; a flat roof's surface) by a unit's height range, joined into blobs; a blob of a
//! unit's size away from the roof's edge is a rooftop object at its measured place and size. On a
//! flat roof it is a rooftop unit (plant, ventilation, a lift housing); on a pitched roof a blob of
//! a dormer's size is a dormer (facing the way the slope under it falls), a smaller one a chimney.

use super::planes::Pl;
use super::sample::quantile;
use crate::fit::z_at;
use map::grid::Mask;
use map::gx::{self, P};
use map::layers::Element;
use serde::Deserialize;

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct ObjectDef {
    /// a sample this far (m) above the roof stands on it
    pub above: [f64; 2],
    /// a blob's plan area (m2)
    pub area: [f64; 2],
    /// its centre at least this far (m) inside the walls
    pub edge: f64,
    /// on a pitched roof, blobs at least this large (m2) are dormers
    pub dormer_area: f64,
    /// maximum residential chimney [width, depth, height] (m)
    #[serde(default = "default_chimney_max")]
    pub chimney_max: [f64; 3],
    /// maximum raw lidar blob horizontal span (m) that can be classified as a chimney
    #[serde(default = "default_chimney_max_span")]
    pub chimney_max_span: f64,
    /// a blob's height is this quantile of its samples' rise
    pub height_q: f64,
}

fn default_chimney_max() -> [f64; 3] {
    [1.1, 0.9, 1.4]
}
fn default_chimney_max_span() -> f64 {
    2.2
}

/// the objects on one roof: its samples (x, y, height over the ground) `step` apart, the planes
/// of its faces (`level` when flat), the outline
pub fn objects(pts: &[[f64; 3]], faces: &[&Pl], flat: bool, poly: &geo::MultiPolygon, step: f64, d: &ObjectDef) -> Vec<Element> {
    if faces.is_empty() {
        return vec![];
    }
    let env = |x: f64, y: f64| faces.iter().map(|p| z_at(&p.c, x, y)).fold(f64::INFINITY, f64::min);
    let Some(bb) = geo::BoundingRect::bounding_rect(poly) else { return vec![] };
    let (x0, y0) = ((bb.min().x / step).floor() * step - step, (bb.min().y / step).floor() * step - step);
    let nx = ((bb.max().x - x0) / step).ceil() as usize + 1;
    let ny = ((bb.max().y - y0) / step).ceil() as usize + 1;
    let mut m = Mask::empty(nx, ny, x0, y0, step);
    let mut rise = vec![0f64; nx * ny];
    for p in pts {
        let r = p[2] - env(p[0], p[1]);
        let (i, j) = (((p[0] - x0) / step).floor() as usize, ((p[1] - y0) / step).floor() as usize);
        if i < nx && j < ny && r >= d.above[0] && r <= d.above[1] {
            m.v[j * nx + i] = true;
            rise[j * nx + i] = r;
        }
    }
    let inner = geo::Buffer::buffer(poly, -d.edge);
    let mut out = vec![];
    for cells in m.parts() {
        let area = cells.len() as f64 * step * step;
        if area < d.area[0] || area > d.area[1] {
            continue;
        }
        let cs: Vec<P> = cells.iter().map(|k| P { x: x0 + ((k % nx) as f64 + 0.5) * step, y: y0 + ((k / nx) as f64 + 0.5) * step }).collect();
        let c = P { x: cs.iter().map(|p| p.x).sum::<f64>() / cs.len() as f64, y: cs.iter().map(|p| p.y).sum::<f64>() / cs.len() as f64 };
        if !geo::Contains::contains(&inner, &geo::Point(c)) {
            continue;
        }
        // facing: the way the face under it falls (a flat roof's objects face north, as they lie)
        let under = faces.iter().min_by(|a, b| z_at(&a.c, c.x, c.y).total_cmp(&z_at(&b.c, c.x, c.y)));
        let dir = match under.filter(|_| !flat) {
            Some(p) => {
                let az = p.az.to_radians();
                P { x: az.sin(), y: az.cos() }
            }
            None => P { x: 0.0, y: 1.0 },
        };
        let t = gx::perp(dir);
        let span = |u: P| {
            let v: Vec<f64> = cs.iter().map(|p| gx::dot(gx::sub(*p, c), u)).collect();
            v.iter().cloned().fold(f64::NEG_INFINITY, f64::max) - v.iter().cloned().fold(f64::INFINITY, f64::min) + step
        };
        let mut rs: Vec<f64> = cells.iter().map(|k| rise[*k]).collect();
        let h = quantile(&mut rs, d.height_q);
        let (w, depth) = (span(t), span(dir));
        let (kind, size) = if flat {
            ("rooftop_unit", [w, depth, h])
        } else if area >= d.dormer_area {
            ("dormer", [w, depth, h])
        } else if w.max(depth) > d.chimney_max_span {
            if area >= 1.8 {
                ("dormer", [w, depth, h])
            } else {
                continue;
            }
        } else {
            ("chimney", [w.min(d.chimney_max[0]), depth.min(d.chimney_max[1]), h.min(d.chimney_max[2])])
        };
        out.push(Element {
            kind: kind.into(),
            p: gx::round_pt(c),
            dir: [dir.x, dir.y],
            z: env(c.x, c.y),
            size,
            source: "lidar".into(),
            ..Default::default()
        });
    }
    out
}
