use crate::gx::P;
use crate::proj::{from_merc_x, from_merc_y, merc_x, merc_y, Proj};
use anyhow::Result;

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
    pub merc: [f64; 4],
    pub proj: Proj,
    pub shift: P,
}

impl Raster {
    pub fn band(&self, name: &str) -> Option<usize> {
        self.bands.iter().position(|b| b == name)
    }
    #[inline]
    pub fn px_x(&self, x: f64) -> f64 {
        let mx = merc_x(self.proj.inv_x(x - self.shift.x));
        (mx - self.merc[0]) / (self.merc[2] - self.merc[0]) * self.w as f64
    }
    #[inline]
    pub fn px_y(&self, y: f64) -> f64 {
        let my = merc_y(self.proj.inv_y(y - self.shift.y));
        (self.merc[3] - my) / (self.merc[3] - self.merc[1]) * self.h as f64
    }
    #[inline]
    pub fn px(&self, p: P) -> (f64, f64) {
        (self.px_x(p.x), self.px_y(p.y))
    }
    #[inline]
    pub fn col_x(&self, x: f64) -> Option<usize> {
        let fx = self.px_x(x);
        if fx < 0.0 {
            return None;
        }
        let ix = fx as usize;
        (ix < self.w).then_some(ix)
    }
    #[inline]
    pub fn row_y(&self, y: f64) -> Option<usize> {
        let fy = self.px_y(y);
        if fy < 0.0 {
            return None;
        }
        let iy = fy as usize;
        (iy < self.h).then_some(iy)
    }
    #[inline]
    pub fn index(&self, p: P) -> Option<(usize, usize)> {
        Some((self.col_x(p.x)?, self.row_y(p.y)?))
    }
    #[inline]
    pub fn at_px_x(&self, x: f64) -> f64 {
        let mx = self.merc[0] + (x + 0.5) / self.w as f64 * (self.merc[2] - self.merc[0]);
        self.proj.fwd_x(from_merc_x(mx)) + self.shift.x
    }
    #[inline]
    pub fn at_px_y(&self, y: f64) -> f64 {
        let my = self.merc[3] - (y + 0.5) / self.h as f64 * (self.merc[3] - self.merc[1]);
        self.proj.fwd_y(from_merc_y(my)) + self.shift.y
    }
    #[inline]
    pub fn at_px(&self, x: f64, y: f64) -> P {
        P { x: self.at_px_x(x), y: self.at_px_y(y) }
    }
    #[inline]
    pub fn get(&self, b: usize, x: usize, y: usize) -> f32 {
        self.data[b].get(y * self.w + x)
    }
    #[inline]
    pub fn at(&self, b: usize, p: P) -> Option<f32> {
        let (x, y) = self.index(p)?;
        Some(self.get(b, x, y))
    }
    pub fn pixel_m(&self) -> f64 {
        let k = self.proj.lat0.to_radians().cos();
        (self.merc[2] - self.merc[0]) / self.w as f64 * k
    }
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

pub fn validate_rgb_ortho(img: &Raster) -> std::result::Result<(), String> {
    if img.w == 0 || img.h == 0 {
        return Err("empty raster".into());
    }
    let (Some(ri), Some(gi), Some(bi)) = (img.band("red"), img.band("green"), img.band("blue")) else {
        return Err("missing red/green/blue bands".into());
    };
    let need = img.w * img.h;
    if img.data.get(ri).is_none_or(|b| b.len() < need)
        || img.data.get(gi).is_none_or(|b| b.len() < need)
        || img.data.get(bi).is_none_or(|b| b.len() < need)
    {
        return Err("truncated RGB raster bands".into());
    }
    let sx = (img.w / 64).max(1);
    let sy = (img.h / 64).max(1);
    let (mut total, mut valid, mut near_black, mut near_white, mut mono) = (0usize, 0usize, 0usize, 0usize, 0usize);
    let (mut sum, mut sum2) = (0.0f64, 0.0f64);
    let mut bins = [0usize; 128];
    let mut seen = [0u64; 512];
    for iy in (0..img.h).step_by(sy) {
        for ix in (0..img.w).step_by(sx) {
            total += 1;
            let r = img.get(ri, ix, iy) as f64;
            let g = img.get(gi, ix, iy) as f64;
            let b = img.get(bi, ix, iy) as f64;
            if !r.is_finite() || !g.is_finite() || !b.is_finite() {
                continue;
            }
            valid += 1;
            if r.max(g).max(b) < 8.0 {
                near_black += 1;
            }
            if r.min(g).min(b) > 248.0 {
                near_white += 1;
            }
            if (r - g).abs() + (g - b).abs() + (r - b).abs() < 3.0 {
                mono += 1;
            }
            let lum = (r + g + b) / 3.0;
            sum += lum;
            sum2 += lum * lum;
            let bin = (lum.clamp(0.0, 255.0) * 0.5).floor() as usize;
            bins[bin.min(127)] += 1;
            let qr = (r.clamp(0.0, 255.0) as usize) >> 3;
            let qg = (g.clamp(0.0, 255.0) as usize) >> 3;
            let qb = (b.clamp(0.0, 255.0) as usize) >> 3;
            let code = (qr << 10) | (qg << 5) | qb;
            seen[code >> 6] |= 1u64 << (code & 63);
        }
    }
    if valid == 0 || valid * 4 < total * 3 {
        return Err(format!("insufficient valid RGB pixels ({valid}/{total})"));
    }
    let vf = valid as f64;
    if near_black as f64 / vf > 0.55 {
        return Err(format!("excessive near-black pixels ({:.1}%)", near_black as f64 * 100.0 / vf));
    }
    if near_white as f64 / vf > 0.55 {
        return Err(format!("excessive near-white pixels ({:.1}%)", near_white as f64 * 100.0 / vf));
    }
    if mono as f64 / vf >= 0.85 {
        return Err(format!("monochrome RGB dominance ({:.1}%)", mono as f64 * 100.0 / vf));
    }
    let mean = sum / vf;
    let std = (sum2 / vf - mean * mean).max(0.0).sqrt();
    if std < 10.0 {
        return Err(format!("low luminance spread (std={std:.2})"));
    }
    let max_bin = bins.iter().copied().max().unwrap_or(0);
    if max_bin as f64 / vf >= 0.25 {
        return Err(format!("dominant luminance bin ({:.1}%)", max_bin as f64 * 100.0 / vf));
    }
    let unique_colors: usize = seen.iter().map(|w| w.count_ones() as usize).sum();
    if unique_colors <= 16 {
        return Err(format!("low quantized RGB cardinality ({unique_colors} colors)"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_rgb(w: usize, h: usize, px: impl Fn(usize, usize) -> [u8; 3]) -> Raster {
        let mut r = Vec::with_capacity(w * h);
        let mut g = Vec::with_capacity(w * h);
        let mut b = Vec::with_capacity(w * h);
        for y in 0..h {
            for x in 0..w {
                let [rv, gv, bv] = px(x, y);
                r.push(rv);
                g.push(gv);
                b.push(bv);
            }
        }
        Raster {
            source: "ortho".into(),
            bands: vec!["red".into(), "green".into(), "blue".into()],
            w,
            h,
            data: vec![Band::U8(r), Band::U8(g), Band::U8(b)],
            merc: [-50.0, -50.0, 50.0, 50.0],
            proj: Proj::new(0.0, 0.0),
            shift: P { x: 0.0, y: 0.0 },
        }
    }

    #[test]
    fn validate_rgb_ortho_accepts_natural_rgb() {
        let img = mk_rgb(64, 64, |x, y| [((x * 17 + y * 5) % 210 + 20) as u8, ((y * 23 + x * 3) % 195 + 25) as u8, (((x ^ y) * 19) % 180 + 15) as u8]);
        assert!(validate_rgb_ortho(&img).is_ok());
    }

    #[test]
    fn validate_rgb_ortho_rejects_non_finite_majority() {
        let n = 32 * 32;
        let mut r = vec![f32::NAN; n];
        let mut g = vec![f32::NAN; n];
        let mut b = vec![f32::NAN; n];
        for i in 0..n / 2 {
            r[i] = ((i * 17) % 200 + 20) as f32;
            g[i] = ((i * 29) % 200 + 20) as f32;
            b[i] = ((i * 43) % 200 + 20) as f32;
        }
        let img = Raster {
            source: "ortho".into(),
            bands: vec!["red".into(), "green".into(), "blue".into()],
            w: 32,
            h: 32,
            data: vec![Band::F32(r), Band::F32(g), Band::F32(b)],
            merc: [-50.0, -50.0, 50.0, 50.0],
            proj: Proj::new(0.0, 0.0),
            shift: P { x: 0.0, y: 0.0 },
        };
        assert!(validate_rgb_ortho(&img).is_err());
    }

    #[test]
    fn validate_rgb_ortho_rejects_near_black_and_near_white_masks() {
        let black_mask = mk_rgb(64, 64, |x, y| {
            if y < 40 {
                [2, 3, 1]
            } else {
                [((x * 17) % 200 + 20) as u8, ((y * 23) % 180 + 30) as u8, (((x + y) * 13) % 170 + 25) as u8]
            }
        });
        assert!(validate_rgb_ortho(&black_mask).is_err());

        let white_mask = mk_rgb(64, 64, |x, y| {
            if y < 40 {
                [252, 250, 254]
            } else {
                [((x * 17) % 200 + 20) as u8, ((y * 23) % 180 + 30) as u8, (((x + y) * 13) % 170 + 25) as u8]
            }
        });
        assert!(validate_rgb_ortho(&white_mask).is_err());
    }

    #[test]
    fn validate_rgb_ortho_rejects_monochrome_low_std_and_thematic() {
        let mono = mk_rgb(64, 64, |x, y| {
            let v = (((x * 7 + y * 13) % 200) + 20) as u8;
            [v, v, v]
        });
        assert!(validate_rgb_ortho(&mono).is_err());

        let low_std = mk_rgb(64, 64, |x, y| [120 + (x % 5) as u8, 128 + (y % 5) as u8, 114 + ((x ^ y) % 5) as u8]);
        assert!(validate_rgb_ortho(&low_std).is_err());

        let palette = [[200, 50, 50], [50, 200, 50], [50, 50, 200], [220, 200, 40], [40, 220, 200], [200, 40, 220]];
        let thematic = mk_rgb(64, 64, |x, y| palette[(x + y * 3) % palette.len()]);
        assert!(validate_rgb_ortho(&thematic).is_err());

        let dom_bin = mk_rgb(64, 64, |x, y| {
            if y < 20 {
                [128, 132, 124]
            } else {
                [((x * 19) % 200 + 20) as u8, ((y * 23) % 180 + 30) as u8, (((x ^ y) * 17) % 170 + 25) as u8]
            }
        });
        assert!(validate_rgb_ortho(&dom_bin).is_err());
    }
}
