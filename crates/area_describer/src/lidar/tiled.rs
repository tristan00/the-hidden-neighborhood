use super::{budget_for, canonical, decode_las_each, gps_date, thin_to, Cloud, Point, BUFFER_M};
use crate::build::Projection;
use crate::crs::Affine;

pub fn asprs_standard(c: u8) -> Option<u8> {
    match c {
        7 | 18 => None,
        1..=6 | 9 | 17 => Some(c),
        26 => Some(2),
        _ => Some(1),
    }
}

pub fn asprs_ground_only(c: u8) -> Option<u8> {
    match c {
        7 | 18 => None,
        2 | 26 => Some(2),
        9 | 17 => Some(c),
        _ => Some(1),
    }
}

pub struct CloudBuilder {
    aff: Affine,
    size: f64,
    span: (f64, f64, f64, f64),
    points: Vec<Point>,
    t_lo: f64,
    t_hi: f64,
    adjusted: bool,
}

impl CloudBuilder {
    pub fn new(proj: &Projection, grid: impl Fn(f64, f64) -> (f64, f64)) -> Result<Self, String> {
        let aff = Affine::with(proj, grid);
        let span = aff.span(proj.size, BUFFER_M);
        if ![span.0, span.1, span.2, span.3].iter().all(|v| v.is_finite()) {
            return Err("point-cloud coordinate transform failed".into());
        }
        Ok(Self { aff, size: proj.size, span, points: Vec::new(), t_lo: f64::MAX, t_hi: f64::MIN, adjusted: true })
    }

    pub fn span(&self) -> (f64, f64, f64, f64) {
        self.span
    }

    pub fn push_las(&mut self, bytes: &[u8], filter: fn(u8) -> Option<u8>) -> Result<usize, String> {
        self.adjusted &= bytes.get(6).is_some_and(|g| g & 1 == 1);
        let (e0, n0, e1, n1) = self.span;
        let (lo, hi) = (-BUFFER_M, self.size + BUFFER_M);
        let before = self.points.len();
        decode_las_each(bytes, &mut |r| {
            if r.x < e0 || r.x > e1 || r.y < n0 || r.y > n1 || !r.z.is_finite() {
                return;
            }
            let Some(class) = filter(r.class) else { return };
            let (x, y) = self.aff.to_map(r.x, r.y);
            if x < lo || x > hi || y < lo || y > hi {
                return;
            }
            if r.gps > 0.0 {
                self.t_lo = self.t_lo.min(r.gps);
                self.t_hi = self.t_hi.max(r.gps);
            }
            self.points.push(Point { x: x as f32, y: y as f32, z: r.z as f32, class, ret: r.ret.max(1), nret: r.nret.max(r.ret).max(1) });
        })?;
        Ok(self.points.len() - before)
    }

    pub fn finish_full(mut self, work_unit: &str, fallback_year: u32, date_override: Option<String>, empty_err: &str) -> Result<Cloud, String> {
        if self.points.is_empty() {
            return Err(empty_err.into());
        }
        let date = date_override.unwrap_or_else(|| {
            if self.adjusted && self.t_lo < self.t_hi {
                let (a, z) = (gps_date(self.t_lo), gps_date(self.t_hi));
                if a == z { a } else { format!("{a}/{z}") }
            } else {
                String::new()
            }
        });
        let year = date.get(..4).and_then(|y| y.parse().ok()).unwrap_or(fallback_year);
        let raw_points = self.points.len() as u64;
        canonical(&mut self.points);
        Ok(Cloud { points: self.points, size: self.size, work_unit: work_unit.into(), year, date, raw_points, raster: false })
    }

    pub fn finish(self, work_unit: &str, fallback_year: u32, date_override: Option<String>, empty_err: &str) -> Result<Cloud, String> {
        let size = self.size;
        let full = self.finish_full(work_unit, fallback_year, date_override, empty_err)?;
        Ok(thin_to(&full, budget_for(size)))
    }
}
