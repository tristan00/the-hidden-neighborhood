
pub const BOTTOM_FRACTION: f64 = 0.4;
pub const DARK_LUMA: f64 = 12.0;
pub const MAX_DARK_SHARE: f64 = 0.25;
pub const FLAT_RANGE: f64 = 4.0;
pub const MIN_LOCAL_VARIANCE: f64 = 1.0;

#[derive(Debug, Clone, PartialEq)]
pub struct Score {
    pub dark_share: f64,
    pub flat_share: f64,
    pub local_variance: f64,
    pub width: usize,
    pub height: usize,
}

impl Score {
    pub fn passes(&self) -> bool {
        self.dark_share <= MAX_DARK_SHARE && self.local_variance >= MIN_LOCAL_VARIANCE
    }
}

pub fn score_luma(luma: &[f64], w: usize, h: usize) -> Result<Score, String> {
    if w == 0 || h == 0 || luma.len() != w * h {
        return Err(format!("bad dimensions {w}x{h} for {} samples", luma.len()));
    }
    let y0 = ((h as f64) * (1.0 - BOTTOM_FRACTION)).floor() as usize;
    if w < 3 || h - y0 < 3 {
        return Err(format!("image {w}x{h} too small to score (bottom region needs >=3x3)"));
    }
    let (mut dark, mut flat, mut var_sum, mut n) = (0usize, 0usize, 0.0f64, 0usize);
    for y in y0..h {
        for x in 0..w {
            let (xa, xb) = (x.saturating_sub(1), (x + 1).min(w - 1));
            let (ya, yb) = (y.saturating_sub(1).max(y0), (y + 1).min(h - 1));
            let (mut mn, mut mx, mut s, mut s2, mut c) = (f64::MAX, f64::MIN, 0.0, 0.0, 0.0);
            for yy in ya..=yb {
                for xx in xa..=xb {
                    let v = luma[yy * w + xx];
                    mn = mn.min(v);
                    mx = mx.max(v);
                    s += v;
                    s2 += v * v;
                    c += 1.0;
                }
            }
            let mean = s / c;
            var_sum += (s2 / c - mean * mean).max(0.0);
            if luma[y * w + x] < DARK_LUMA {
                dark += 1;
            }
            if mx - mn < FLAT_RANGE {
                flat += 1;
            }
            n += 1;
        }
    }
    let n_f = n as f64;
    Ok(Score {
        dark_share: dark as f64 / n_f,
        flat_share: flat as f64 / n_f,
        local_variance: var_sum / n_f,
        width: w,
        height: h,
    })
}

pub fn score_png(bytes: &[u8]) -> Result<Score, String> {
    let mut dec = png::Decoder::new(std::io::Cursor::new(bytes));
    dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = dec.read_info().map_err(|e| format!("png: {e}"))?;
    let mut buf = vec![0; reader.output_buffer_size().ok_or("png: size overflow")?];
    let info = reader.next_frame(&mut buf).map_err(|e| format!("png: {e}"))?;
    let (w, h) = (info.width as usize, info.height as usize);
    let ch = info.color_type.samples();
    if info.bit_depth != png::BitDepth::Eight {
        return Err(format!("unsupported bit depth {:?}", info.bit_depth));
    }
    let mut luma = Vec::with_capacity(w * h);
    for px in buf[..info.buffer_size()].chunks_exact(ch) {
        let (r, g, b, a) = match info.color_type {
            png::ColorType::Grayscale => (px[0], px[0], px[0], 255),
            png::ColorType::GrayscaleAlpha => (px[0], px[0], px[0], px[1]),
            png::ColorType::Rgb => (px[0], px[1], px[2], 255),
            png::ColorType::Rgba => (px[0], px[1], px[2], px[3]),
            png::ColorType::Indexed => return Err("indexed not expanded".into()),
        };
        let l = 0.2126 * r as f64 + 0.7152 * g as f64 + 0.0722 * b as f64;
        luma.push(l * a as f64 / 255.0);
    }
    score_luma(&luma, w, h)
}

pub fn score_file(path: &std::path::Path) -> Result<Score, String> {
    let b = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    score_png(&b).map_err(|e| format!("{}: {e}", path.display()))
}
