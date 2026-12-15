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

/// even-odd scanline fill of a `MultiPolygon` over an `nx` x `ny` grid with origin `(x0, y0)`
/// and cell size `cell`; calls `set(i, j)` for every cell whose centre lies inside
pub fn scan_mp(m: &geo::MultiPolygon, x0: f64, y0: f64, cell: f64, nx: usize, ny: usize, mut set: impl FnMut(usize, usize)) {
    if nx == 0 || ny == 0 || m.0.is_empty() {
        return;
    }
    let mut xs: Vec<f64> = Vec::new();
    for p in &m.0 {
        let mut ymin = f64::MAX;
        let mut ymax = f64::MIN;
        for q in &p.exterior().0 {
            ymin = ymin.min(q.y);
            ymax = ymax.max(q.y);
        }
        let j0 = (((ymin - y0) / cell - 0.5).ceil().max(0.0)) as usize;
        let j1 = ((((ymax - y0) / cell - 0.5).floor()) as i64).min(ny as i64 - 1);
        if j1 < 0 || j0 > j1 as usize {
            continue;
        }
        for j in j0..=(j1 as usize) {
            let yc = y0 + (j as f64 + 0.5) * cell;
            xs.clear();
            for r in std::iter::once(&p.exterior().0).chain(p.interiors().iter().map(|h| &h.0)) {
                for s in r.windows(2) {
                    if (s[0].y <= yc) != (s[1].y <= yc) {
                        xs.push(s[0].x + (yc - s[0].y) / (s[1].y - s[0].y) * (s[1].x - s[0].x));
                    }
                }
            }
            xs.sort_by(|a, b| a.total_cmp(b));
            for pr in xs.chunks(2) {
                if pr.len() < 2 {
                    continue;
                }
                let i0 = (((pr[0] - x0) / cell - 0.5).ceil().max(0.0)) as usize;
                let i1 = ((((pr[1] - x0) / cell - 0.5).floor()) as i64).min(nx as i64 - 1);
                if i1 < 0 || i0 > i1 as usize {
                    continue;
                }
                for i in i0..=(i1 as usize) {
                    set(i, j);
                }
            }
        }
    }
}
