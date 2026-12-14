//! Rasters in Web Mercator (images, canopy height, model outputs), read at local map points.

use crate::gx::P;
use crate::proj::{from_merc, merc, Proj};
use anyhow::Result;

/// one band's samples, row-major
#[derive(Clone)]
pub enum Band {
    F32(Vec<f32>),
    U8(Vec<u8>),
}

impl Band {
    pub fn get(&self, i: usize) -> f32 {
        match self {
            Band::F32(v) => v[i],
            Band::U8(v) => v[i] as f32,
        }
    }
    pub fn len(&self) -> usize {
        match self {
            Band::F32(v) => v.len(),
            Band::U8(v) => v.len(),
        }
    }
    pub fn max(&self) -> f32 {
        (0..self.len()).map(|i| self.get(i)).filter(|x| !x.is_nan()).fold(f32::MIN, f32::max)
    }
}

#[derive(Clone)]
pub struct Raster {
    pub source: String,
    pub bands: Vec<String>,
    pub w: usize,
    pub h: usize,
    pub data: Vec<Band>,
    /// [west, south, east, north] in Web Mercator metres
    pub merc: [f64; 4],
    pub proj: Proj,
    /// registration shift applied when reading, local metres
    pub shift: P,
}

impl Raster {
    pub fn band(&self, name: &str) -> Option<usize> {
        self.bands.iter().position(|b| b == name)
    }
    /// fractional pixel position of a local point (x right, y down)
    pub fn px(&self, p: P) -> (f64, f64) {
        let q = P { x: p.x - self.shift.x, y: p.y - self.shift.y };
        let (lat, lon) = self.proj.inv(q);
        let (mx, my) = merc(lat, lon);
        let fx = (mx - self.merc[0]) / (self.merc[2] - self.merc[0]) * self.w as f64;
        let fy = (self.merc[3] - my) / (self.merc[3] - self.merc[1]) * self.h as f64;
        (fx, fy)
    }
    /// local point of a pixel centre
    pub fn at_px(&self, x: f64, y: f64) -> P {
        let mx = self.merc[0] + (x + 0.5) / self.w as f64 * (self.merc[2] - self.merc[0]);
        let my = self.merc[3] - (y + 0.5) / self.h as f64 * (self.merc[3] - self.merc[1]);
        let (lat, lon) = from_merc(mx, my);
        let q = self.proj.fwd(lat, lon);
        P { x: q.x + self.shift.x, y: q.y + self.shift.y }
    }
    pub fn get(&self, b: usize, x: usize, y: usize) -> f32 {
        self.data[b].get(y * self.w + x)
    }
    /// nearest-pixel value at a local point
    pub fn at(&self, b: usize, p: P) -> Option<f32> {
        let (fx, fy) = self.px(p);
        if fx < 0.0 || fy < 0.0 {
            return None;
        }
        let (x, y) = (fx as usize, fy as usize);
        (x < self.w && y < self.h).then(|| self.get(b, x, y))
    }
    /// ground size of a pixel, metres (Mercator scale corrected at the place)
    pub fn pixel_m(&self) -> f64 {
        let k = self.proj.lat0.to_radians().cos();
        (self.merc[2] - self.merc[0]) / self.w as f64 * k
    }
    /// write each band as an 8-bit PGM (values scaled to the band's max) plus a JSON georeference
    pub fn dump(&self, dir: &std::path::Path) -> Result<()> {
        for (bi, name) in self.bands.iter().enumerate() {
            let b = &self.data[bi];
            let mx = b.max().max(f32::EPSILON);
            let mut v = format!("P5\n{} {}\n255\n", self.w, self.h).into_bytes();
            let top = f32::from(u8::MAX);
            v.extend((0..b.len()).map(|i| (b.get(i) / mx * top).clamp(0.0, top) as u8));
            std::fs::write(dir.join(format!("{}_{}.pgm", self.source, name)), v)?;
        }
        let maxes: Vec<f32> = self.data.iter().map(|b| b.max()).collect();
        let j = serde_json::json!({"bands": self.bands, "max": maxes, "merc": self.merc, "w": self.w, "h": self.h, "lat0": self.proj.lat0, "lon0": self.proj.lon0, "shift": [self.shift.x, self.shift.y]});
        std::fs::write(dir.join(format!("{}.json", self.source)), serde_json::to_vec_pretty(&j)?)?;
        Ok(())
    }
}
