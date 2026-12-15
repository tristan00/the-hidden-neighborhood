//! Rasters in Web Mercator (images, canopy height, model outputs), read at local map points.

use crate::gx::P;
use crate::proj::{from_merc_x, from_merc_y, merc_x, merc_y, Proj};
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
    /// fractional pixel x of a local x (purely linear, no trig)
    #[inline]
    pub fn px_x(&self, x: f64) -> f64 {
        let mx = merc_x(self.proj.inv_x(x - self.shift.x));
        (mx - self.merc[0]) / (self.merc[2] - self.merc[0]) * self.w as f64
    }
    /// fractional pixel y of a local y
    #[inline]
    pub fn px_y(&self, y: f64) -> f64 {
        let my = merc_y(self.proj.inv_y(y - self.shift.y));
        (self.merc[3] - my) / (self.merc[3] - self.merc[1]) * self.h as f64
    }
    /// fractional pixel position of a local point (x right, y down)
    #[inline]
    pub fn px(&self, p: P) -> (f64, f64) {
        (self.px_x(p.x), self.px_y(p.y))
    }
    /// pixel column index of a local x, if inside the raster (no trig)
    #[inline]
    pub fn col_x(&self, x: f64) -> Option<usize> {
        let fx = self.px_x(x);
        if fx < 0.0 {
            return None;
        }
        let ix = fx as usize;
        (ix < self.w).then_some(ix)
    }
    /// pixel row index of a local y, if inside the raster (call once per scanline)
    #[inline]
    pub fn row_y(&self, y: f64) -> Option<usize> {
        let fy = self.px_y(y);
        if fy < 0.0 {
            return None;
        }
        let iy = fy as usize;
        (iy < self.h).then_some(iy)
    }
    /// pixel (col, row) index of a local point, if inside the raster
    #[inline]
    pub fn index(&self, p: P) -> Option<(usize, usize)> {
        Some((self.col_x(p.x)?, self.row_y(p.y)?))
    }
    /// local x of a pixel centre (purely linear, no trig)
    #[inline]
    pub fn at_px_x(&self, x: f64) -> f64 {
        let mx = self.merc[0] + (x + 0.5) / self.w as f64 * (self.merc[2] - self.merc[0]);
        self.proj.fwd_x(from_merc_x(mx)) + self.shift.x
    }
    /// local y of a pixel centre
    #[inline]
    pub fn at_px_y(&self, y: f64) -> f64 {
        let my = self.merc[3] - (y + 0.5) / self.h as f64 * (self.merc[3] - self.merc[1]);
        self.proj.fwd_y(from_merc_y(my)) + self.shift.y
    }
    /// local point of a pixel centre
    #[inline]
    pub fn at_px(&self, x: f64, y: f64) -> P {
        P { x: self.at_px_x(x), y: self.at_px_y(y) }
    }
    #[inline]
    pub fn get(&self, b: usize, x: usize, y: usize) -> f32 {
        self.data[b].get(y * self.w + x)
    }
    /// nearest-pixel value at a local point
    #[inline]
    pub fn at(&self, b: usize, p: P) -> Option<f32> {
        let (x, y) = self.index(p)?;
        Some(self.get(b, x, y))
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
