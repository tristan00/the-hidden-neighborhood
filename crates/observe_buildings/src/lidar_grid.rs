//! The lidar read onto a local square grid over the place (one read per cell instead of one per
//! query): height over the ground, the surface's elevation, the share of multi-return pulses, and
//! for each cell how well a plane fits the surface around it. A building's roof is standing, planar
//! and gives few multi-return pulses; a crown is rough and gives many; a wall's top or a fence is
//! too thin to survive an opening of the mask.

use map::gx::P;
use map::raster::Raster;

pub struct LidarGrid {
    pub nx: usize,
    pub ny: usize,
    pub x0: f64,
    pub y0: f64,
    pub cell: f64,
    /// height over the ground, surface elevation, multi-return share (NaN where the raster has none)
    pub height: Vec<f32>,
    pub dsm: Vec<f32>,
    pub multi: Vec<f32>,
}

/// the bands read
pub struct Bands<'a> {
    pub height: &'a str,
    pub dsm: &'a str,
    pub multi: &'a str,
}

impl LidarGrid {
    /// the raster over the square of half side `half`, at the raster's own pixel size
    pub fn read(r: &Raster, b: &Bands, half: f64) -> Option<LidarGrid> {
        let (hb, db, mb) = (r.band(b.height)?, r.band(b.dsm)?, r.band(b.multi)?);
        let cell = r.pixel_m();
        let n = (2.0 * half / cell).ceil() as usize;
        let (x0, y0) = (-half, -half);
        let mut g = LidarGrid { nx: n, ny: n, x0, y0, cell, height: vec![f32::NAN; n * n], dsm: vec![f32::NAN; n * n], multi: vec![f32::NAN; n * n] };
        for j in 0..n {
            for i in 0..n {
                let p = g.centre(i, j);
                let k = j * n + i;
                if let (Some(h), Some(d), Some(m)) = (r.at(hb, p), r.at(db, p), r.at(mb, p)) {
                    g.height[k] = h;
                    g.dsm[k] = d;
                    g.multi[k] = m;
                }
            }
        }
        Some(g)
    }
    pub fn centre(&self, i: usize, j: usize) -> P {
        P { x: self.x0 + (i as f64 + 0.5) * self.cell, y: self.y0 + (j as f64 + 0.5) * self.cell }
    }
    /// the cell holding a point
    pub fn idx(&self, p: P) -> Option<usize> {
        let i = ((p.x - self.x0) / self.cell).floor();
        let j = ((p.y - self.y0) / self.cell).floor();
        (i >= 0.0 && j >= 0.0 && (i as usize) < self.nx && (j as usize) < self.ny).then(|| j as usize * self.nx + i as usize)
    }
    /// RMS residual of the least-squares plane through the surface at a cell and its eight
    /// neighbours; None at the edge or where a value is missing
    pub fn roughness(&self, k: usize) -> Option<f64> {
        let (i, j) = (k % self.nx, k / self.nx);
        if i == 0 || j == 0 || i + 1 >= self.nx || j + 1 >= self.ny {
            return None;
        }
        // on the 3x3 stencil the plane's slopes are the x and y moments over their sums of squares
        let mut z = [[0f64; 3]; 3];
        for (a, row) in z.iter_mut().enumerate() {
            for (b, v) in row.iter_mut().enumerate() {
                let x = self.dsm[(j + a - 1) * self.nx + i + b - 1];
                if x.is_nan() {
                    return None;
                }
                *v = x as f64;
            }
        }
        let cells = (3 * 3) as f64;
        let mean = z.iter().flatten().sum::<f64>() / cells;
        let off = |t: usize| t as f64 - 1.0;
        let sx: f64 = (0..3).flat_map(|a| (0..3).map(move |b| (a, b))).map(|(a, b)| off(b) * z[a][b]).sum();
        let sy: f64 = (0..3).flat_map(|a| (0..3).map(move |b| (a, b))).map(|(a, b)| off(a) * z[a][b]).sum();
        // each offset's square sums to 6 over the stencil (three rows of -1, 0, 1)
        let ss = (2 * 3) as f64;
        let (gx, gy) = (sx / ss, sy / ss);
        let r2: f64 = (0..3).flat_map(|a| (0..3).map(move |b| (a, b))).map(|(a, b)| (z[a][b] - mean - gx * off(b) - gy * off(a)).powi(2)).sum();
        Some((r2 / cells).sqrt())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid(f: impl Fn(usize, usize) -> f32) -> LidarGrid {
        let n = 5;
        let mut g = LidarGrid { nx: n, ny: n, x0: 0.0, y0: 0.0, cell: 0.5, height: vec![3.0; n * n], dsm: vec![0.0; n * n], multi: vec![0.0; n * n] };
        for j in 0..n {
            for i in 0..n {
                g.dsm[j * n + i] = f(i, j);
            }
        }
        g
    }

    #[test]
    fn a_sloping_plane_is_smooth_a_step_is_rough() {
        let g = grid(|i, j| 10.0 + 0.3 * i as f32 + 0.2 * j as f32);
        assert!(g.roughness(2 * 5 + 2).unwrap() < 1e-5);
        let g = grid(|i, _| if i < 2 { 10.0 } else { 13.0 });
        assert!(g.roughness(2 * 5 + 2).unwrap() > 0.5);
        assert!(g.roughness(0).is_none());
    }
}
