//! The aerial land cover grid: per cell over the map, the class the imagery and models show (tree,
//! grass, paved, bare, water, ...) and the numeric layers it was classed from. Made by the
//! `aerial_cover` concept; read by concepts in every area.

use map::gx::P;
use geo::{BoundingRect, Contains, MultiPolygon};
use std::collections::BTreeMap;

/// the cover grid
#[derive(Clone)]
pub struct Cover {
    pub cell: f64,
    pub nx: usize,
    pub ny: usize,
    pub x0: f64,
    pub y0: f64,
    pub names: Vec<String>,
    pub class: Vec<u8>,
    /// the class each cell has with the crown classes passed over: what a leaf-off image shows
    /// under bare crowns (VEG80)
    pub under: Vec<u8>,
    /// numeric layers by name (NaN where absent)
    pub layers: BTreeMap<String, Vec<f32>>,
}

impl Cover {
    fn idx(&self, p: P) -> Option<usize> {
        let i = ((p.x - self.x0) / self.cell).floor();
        let j = ((p.y - self.y0) / self.cell).floor();
        (i >= 0.0 && j >= 0.0 && (i as usize) < self.nx && (j as usize) < self.ny).then(|| j as usize * self.nx + i as usize)
    }
    pub fn centre(&self, i: usize, j: usize) -> P {
        P { x: self.x0 + (i as f64 + 0.5) * self.cell, y: self.y0 + (j as f64 + 0.5) * self.cell }
    }
    pub fn at(&self, p: P) -> Option<&str> {
        self.idx(p).map(|k| self.names[self.class[k] as usize].as_str())
    }
    pub fn layer(&self, name: &str, p: P) -> Option<f32> {
        let v = self.layers.get(name)?[self.idx(p)?];
        (!v.is_nan()).then_some(v)
    }
    pub fn id(&self, name: &str) -> Option<u8> {
        self.names.iter().position(|n| n == name).map(|k| k as u8)
    }
    /// shares of each class over the cells whose centres lie in `m`, and the number of cells
    pub fn shares(&self, m: &MultiPolygon) -> (BTreeMap<String, f64>, usize) {
        let mut n = vec![0usize; self.names.len()];
        let mut tot = 0;
        let Some(r) = m.bounding_rect() else { return (BTreeMap::new(), 0) };
        let i0 = (((r.min().x - self.x0) / self.cell).floor().max(0.0) as usize).min(self.nx);
        let i1 = (((r.max().x - self.x0) / self.cell).ceil().max(0.0) as usize).min(self.nx);
        let j0 = (((r.min().y - self.y0) / self.cell).floor().max(0.0) as usize).min(self.ny);
        let j1 = (((r.max().y - self.y0) / self.cell).ceil().max(0.0) as usize).min(self.ny);
        for j in j0..j1 {
            for i in i0..i1 {
                if m.contains(&geo::Point(self.centre(i, j))) {
                    n[self.class[j * self.nx + i] as usize] += 1;
                    tot += 1;
                }
            }
        }
        (self.names.iter().cloned().zip(n.iter().map(|&k| if tot > 0 { k as f64 / tot as f64 } else { 0.0 })).collect(), tot)
    }
    /// a mask of the given classes over a window (aligned to the cover's cells), padded by `pad` m
    pub fn mask(&self, classes: &[&str], m: &MultiPolygon, pad: f64) -> map::grid::Mask {
        let ids: Vec<u8> = classes.iter().filter_map(|c| self.id(c)).collect();
        let r = m.bounding_rect().unwrap_or(geo::Rect::new(geo::coord! {x: 0.0, y: 0.0}, geo::coord! {x: 0.0, y: 0.0}));
        let i0 = (((r.min().x - pad - self.x0) / self.cell).floor().max(0.0) as usize).min(self.nx);
        let i1 = (((r.max().x + pad - self.x0) / self.cell).ceil().max(0.0) as usize).min(self.nx);
        let j0 = (((r.min().y - pad - self.y0) / self.cell).floor().max(0.0) as usize).min(self.ny);
        let j1 = (((r.max().y + pad - self.y0) / self.cell).ceil().max(0.0) as usize).min(self.ny);
        let (nx, ny) = (i1.saturating_sub(i0), j1.saturating_sub(j0));
        let mut k = map::grid::Mask::empty(nx, ny, self.x0 + i0 as f64 * self.cell, self.y0 + j0 as f64 * self.cell, self.cell);
        for j in 0..ny {
            for i in 0..nx {
                k.v[j * nx + i] = ids.contains(&self.class[(j0 + j) * self.nx + i0 + i]);
            }
        }
        k
    }
}
