use map::gx::P;
use map::raster::Raster;

pub struct LidarGrid {
    pub nx: usize,
    pub ny: usize,
    pub x0: f64,
    pub y0: f64,
    pub cell: f64,
    pub height: Vec<f32>,
    pub dsm: Vec<f32>,
    pub multi: Vec<f32>,
}

pub struct Bands<'a> {
    pub height: &'a str,
    pub dsm: &'a str,
    pub multi: &'a str,
}

impl LidarGrid {
    pub fn read(r: &Raster, b: &Bands, half: f64) -> Option<LidarGrid> {
        use rayon::prelude::*;
        let (hb, db, mb) = (r.band(b.height)?, r.band(b.dsm)?, r.band(b.multi)?);
        let cell = r.pixel_m();
        let n = (2.0 * half / cell).ceil() as usize;
        let (x0, y0) = (-half, -half);
        let xs: Vec<Option<usize>> = (0..n).map(|i| r.col_x(x0 + (i as f64 + 0.5) * cell)).collect();
        let mut height = vec![f32::NAN; n * n];
        let mut dsm = vec![f32::NAN; n * n];
        let mut multi = vec![f32::NAN; n * n];
        height
            .par_chunks_mut(n)
            .zip(dsm.par_chunks_mut(n))
            .zip(multi.par_chunks_mut(n))
            .enumerate()
            .for_each(|(j, ((hr, dr), mr))| {
                let Some(iy) = r.row_y(y0 + (j as f64 + 0.5) * cell) else { return };
                for i in 0..n {
                    let Some(ix) = xs[i] else { continue };
                    hr[i] = r.get(hb, ix, iy);
                    dr[i] = r.get(db, ix, iy);
                    mr[i] = r.get(mb, ix, iy);
                }
            });
        Some(LidarGrid { nx: n, ny: n, x0, y0, cell, height, dsm, multi })
    }
    pub fn centre(&self, i: usize, j: usize) -> P {
        P { x: self.x0 + (i as f64 + 0.5) * self.cell, y: self.y0 + (j as f64 + 0.5) * self.cell }
    }
    pub fn idx(&self, p: P) -> Option<usize> {
        let i = ((p.x - self.x0) / self.cell).floor();
        let j = ((p.y - self.y0) / self.cell).floor();
        (i >= 0.0 && j >= 0.0 && (i as usize) < self.nx && (j as usize) < self.ny).then(|| j as usize * self.nx + i as usize)
    }
    pub fn roughness(&self, k: usize) -> Option<f64> {
        let (i, j) = (k % self.nx, k / self.nx);
        if i == 0 || j == 0 || i + 1 >= self.nx || j + 1 >= self.ny {
            return None;
        }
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
        let ss = (2 * 3) as f64;
        let (gx, gy) = (sx / ss, sy / ss);
        let r2: f64 = (0..3).flat_map(|a| (0..3).map(move |b| (a, b))).map(|(a, b)| (z[a][b] - mean - gx * off(b) - gy * off(a)).powi(2)).sum();
        Some((r2 / cells).sqrt())
    }
}
