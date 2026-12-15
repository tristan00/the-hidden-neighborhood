use map::gx::P;
use map::raster::Raster;
use observe::world::World;
use serde::Deserialize;

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Bands {
    pub raster: String,
    pub dsm: String,
    pub dtm: String,
    pub ground: String,
    pub veg: String,
    pub veg_min: f64,
}

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct SampleDef {
    pub inset: f64,
    pub step: f64,
    pub min_samples: usize,
    pub ground_ring: [f64; 2],
    pub ground_min: usize,
    pub min_height: f64,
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

pub struct Roof {
    pub pts: Vec<[f64; 3]>,
    pub ground: f64,
    pub observed: bool,
    pub cover: f64,
}

impl Lidar {
    pub fn of(w: &World, b: &Bands) -> std::result::Result<Lidar, String> {
        let r = w.raster(&b.raster).ok_or_else(|| format!("no {} raster here", b.raster))?;
        let band = |n: &str| r.band(n).ok_or_else(|| format!("{} has no {n} band", b.raster));
        Ok(Lidar { dsm: band(&b.dsm)?, dtm: band(&b.dtm)?, ground: band(&b.ground)?, veg: band(&b.veg)?, veg_min: b.veg_min, r: r.clone() })
    }
    pub fn surface(&self, p: P) -> Option<f64> {
        let v = self.r.at(self.veg, p)? as f64;
        let z = self.r.at(self.dsm, p)? as f64;
        (v < self.veg_min && z.is_finite()).then_some(z)
    }
    pub fn top(&self, p: P) -> Option<f64> {
        self.r.at(self.dsm, p).map(|z| z as f64).filter(|z| z.is_finite())
    }
    pub fn multi(&self, p: P) -> Option<f64> {
        self.r.at(self.veg, p).map(|v| v as f64)
    }
    pub fn seen_ground(&self, p: P) -> Option<f64> {
        let n = self.r.at(self.ground, p)?;
        (n > 0.0).then(|| self.r.at(self.dtm, p).map(|z| z as f64)).flatten().filter(|z| z.is_finite())
    }
    pub fn dtm(&self, p: P) -> Option<f64> {
        self.r.at(self.dtm, p).map(|z| z as f64).filter(|z| z.is_finite())
    }
    pub fn ground_of(&self, poly: &geo::MultiPolygon, d: &SampleDef) -> Option<(f64, bool)> {
        let ring = map::gx::minus(&geo::Buffer::buffer(poly, d.ground_ring[1]), &geo::Buffer::buffer(poly, d.ground_ring[0]));
        let mut seen: Vec<f64> = grid(&ring, d.step).into_iter().filter_map(|p| self.seen_ground(p)).collect();
        if seen.len() >= d.ground_min {
            return Some((quantile(&mut seen, 0.5), true));
        }
        let mut under: Vec<f64> = grid(poly, d.step).into_iter().filter_map(|p| self.dtm(p)).collect();
        (!under.is_empty()).then(|| (quantile(&mut under, 0.5), false))
    }
    pub fn roof(&self, poly: &geo::MultiPolygon, d: &SampleDef, ground: f64, observed: bool) -> Option<Roof> {
        let inner = geo::Buffer::buffer(poly, -d.inset);
        let cells = grid(&inner, d.step);
        let pts: Vec<[f64; 3]> = cells.iter().filter_map(|p| self.surface(*p).map(|z| [p.x, p.y, z - ground])).filter(|q| q[2] >= d.min_height).collect();
        let cover = pts.len() as f64 / cells.len().max(1) as f64;
        (pts.len() >= d.min_samples).then_some(Roof { pts, ground, observed, cover })
    }
}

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

pub fn quantile(v: &mut [f64], q: f64) -> f64 {
    if v.is_empty() {
        return f64::NAN;
    }
    v.sort_by(|a, b| a.total_cmp(b));
    v[((v.len() - 1) as f64 * q).round() as usize]
}
