pub mod plan;

/// even-odd scanline fill of rings given in pixel coordinates; calls `set` for every pixel whose
/// centre is inside, within a `w` x `h` image
pub fn scan_fill(rs: &[Vec<(f64, f64)>], w: i64, h: i64, mut set: impl FnMut(i64, i64)) {
    let ymin = rs.iter().flatten().map(|p| p.1).fold(f64::MAX, f64::min).floor().max(0.0) as i64;
    let ymax = rs.iter().flatten().map(|p| p.1).fold(f64::MIN, f64::max).ceil().min(h as f64) as i64;
    let mut xs = vec![];
    for y in ymin..ymax {
        let yc = y as f64 + 0.5;
        xs.clear();
        for r in rs {
            for s in r.windows(2) {
                let (a, b) = (s[0], s[1]);
                if (a.1 <= yc) != (b.1 <= yc) {
                    xs.push(a.0 + (yc - a.1) / (b.1 - a.1) * (b.0 - a.0));
                }
            }
        }
        xs.sort_by(|a, b| a.total_cmp(b));
        for pair in xs.chunks(2) {
            if pair.len() < 2 {
                continue;
            }
            let x0 = (pair[0] - 0.5).ceil().max(0.0) as i64;
            let x1 = (pair[1] - 0.5).floor().min((w - 1) as f64) as i64;
            for x in x0..=x1 {
                set(x, y);
            }
        }
    }
}
