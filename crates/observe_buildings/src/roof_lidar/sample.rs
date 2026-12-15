//! The lidar under and around one footprint: roof samples (the surface's elevation, crown cells
//! left out, as heights over the building's ground) and the ground observed around its walls (cells
//! holding ground-class returns in a ring outside them; under the roof the terrain model is only
//! filled in from the nearest ground).

use map::gx::P;
use map::raster::Raster;
use observe::world::World;
use serde::Deserialize;

/// the lidar raster and the bands read
#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Bands {
    pub raster: String,
    /// the highest return's elevation
    pub dsm: String,
    /// the ground's elevation (filled from the nearest ground return where none fell)
    pub dtm: String,
    /// ground-class returns per cell: where the ground is seen
    pub ground: String,
    /// share of returns from multi-return pulses: crowns have many, a roof few
    pub veg: String,
    pub veg_min: f64,
}

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct SampleDef {
    /// roof samples this far (m) inside the walls (the wall's own returns and eaves stay out), this
    /// far apart
    pub inset: f64,
    pub step: f64,
    /// a roof is measured with at least this many samples
    pub min_samples: usize,
    /// the ground ring: from this far to this far (m) outside the walls
    pub ground_ring: [f64; 2],
    /// the ground is observed with at least this many ring cells holding ground returns
    pub ground_min: usize,
    /// samples lower than this (m) over the ground are not roof (a footprint reaching past its
    /// building, a court)
    pub min_height: f64,
    /// a roof is told from its samples only when they cover this share of the inset footprint
    /// (crowns over the rest hide which way it slopes)
    pub min_cover: f64,
}

pub struct Lidar {
    r: Raster,
    dsm: usize,
    dtm: usize,
    ground: usize,
    veg: usize,
    veg_min: f64,
}

/// one footprint's roof samples and ground
pub struct Roof {
    /// x, y, height over `ground`
    pub pts: Vec<[f64; 3]>,
    /// the ground's elevation over the raster's datum
    pub ground: f64,
    /// the ground was seen around the walls (else the terrain model under the footprint)
    pub observed: bool,
    /// the share of the inset footprint's cells holding a roof sample
    pub cover: f64,
}

impl Lidar {
    /// the place's lidar with the bands named; Err says why there is none
    pub fn of(w: &World, b: &Bands) -> std::result::Result<Lidar, String> {
        let r = w.raster(&b.raster).ok_or_else(|| format!("no {} raster here", b.raster))?;
        let band = |n: &str| r.band(n).ok_or_else(|| format!("{} has no {n} band", b.raster));
        Ok(Lidar { dsm: band(&b.dsm)?, dtm: band(&b.dtm)?, ground: band(&b.ground)?, veg: band(&b.veg)?, veg_min: b.veg_min, r: r.clone() })
    }
    /// the surface's elevation at a point, None in a crown or outside the raster
    pub fn surface(&self, p: P) -> Option<f64> {
        let v = self.r.at(self.veg, p)? as f64;
        let z = self.r.at(self.dsm, p)? as f64;
        (v < self.veg_min && z.is_finite()).then_some(z)
    }
    /// the surface's elevation whatever covers it (crowns included)
    pub fn top(&self, p: P) -> Option<f64> {
        self.r.at(self.dsm, p).map(|z| z as f64).filter(|z| z.is_finite())
    }
    /// the share of multi-return pulses at a point
    pub fn multi(&self, p: P) -> Option<f64> {
        self.r.at(self.veg, p).map(|v| v as f64)
    }
    /// the ground's elevation where ground returns fell in the cell
    pub fn seen_ground(&self, p: P) -> Option<f64> {
        let n = self.r.at(self.ground, p)?;
        (n > 0.0).then(|| self.r.at(self.dtm, p).map(|z| z as f64)).flatten().filter(|z| z.is_finite())
    }
    pub fn dtm(&self, p: P) -> Option<f64> {
        self.r.at(self.dtm, p).map(|z| z as f64).filter(|z| z.is_finite())
    }
    /// the ground a footprint stands on: the median ground seen in the ring around its walls, else
    /// the median terrain model under it
    pub fn ground_of(&self, poly: &geo::MultiPolygon, d: &SampleDef) -> Option<(f64, bool)> {
        let ring = map::gx::minus(&geo::Buffer::buffer(poly, d.ground_ring[1]), &geo::Buffer::buffer(poly, d.ground_ring[0]));
        let mut seen: Vec<f64> = grid(&ring, d.step).into_iter().filter_map(|p| self.seen_ground(p)).collect();
        if seen.len() >= d.ground_min {
            return Some((quantile(&mut seen, 0.5), true));
        }
        let mut under: Vec<f64> = grid(poly, d.step).into_iter().filter_map(|p| self.dtm(p)).collect();
        (!under.is_empty()).then(|| (quantile(&mut under, 0.5), false))
    }
    /// the roof samples of an outline, as heights over its ground; None with too few
    pub fn roof(&self, poly: &geo::MultiPolygon, d: &SampleDef) -> Option<Roof> {
        let (ground, observed) = self.ground_of(poly, d)?;
        let inner = geo::Buffer::buffer(poly, -d.inset);
        let cells = grid(&inner, d.step);
        let pts: Vec<[f64; 3]> = cells.iter().filter_map(|p| self.surface(*p).map(|z| [p.x, p.y, z - ground])).filter(|q| q[2] >= d.min_height).collect();
        let cover = pts.len() as f64 / cells.len().max(1) as f64;
        (pts.len() >= d.min_samples).then_some(Roof { pts, ground, observed, cover })
    }
}

/// points `step` apart (on a grid aligned to the step) inside a polygon
pub fn grid(poly: &geo::MultiPolygon, step: f64) -> Vec<P> {
    let Some(bb) = geo::BoundingRect::bounding_rect(poly) else { return vec![] };
    let x0 = (bb.min().x / step).floor() * step;
    let y0 = (bb.min().y / step).floor() * step;
    let nx = (((bb.max().x - x0) / step).ceil().max(0.0)) as usize;
    let ny = (((bb.max().y - y0) / step).ceil().max(0.0)) as usize;
    let mut out = vec![];
    map::scan::scan_mp(poly, x0, y0, step, nx, ny, |i, j| {
        let p = P { x: x0 + (i as f64 + 0.5) * step, y: y0 + (j as f64 + 0.5) * step };
        if p.x < bb.max().x && p.y < bb.max().y {
            out.push(p);
        }
    });
    out
}

/// the q quantile (0 to 1) of the values (sorted in place); NaN for none
pub fn quantile(v: &mut [f64], q: f64) -> f64 {
    if v.is_empty() {
        return f64::NAN;
    }
    v.sort_by(|a, b| a.total_cmp(b));
    v[((v.len() - 1) as f64 * q).round() as usize]
}
