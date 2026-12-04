use area::geom::{dist_seg, Vec2};
use std::collections::{HashMap, HashSet};

pub fn components(w: usize, h: usize, on: &[bool], zone: Option<&[u32]>, eight: bool, min_px: usize) -> Vec<Vec<usize>> {
    let mut seen = vec![false; w * h];
    let mut out = Vec::new();
    let mut stack = Vec::new();
    let dirs: &[(isize, isize)] = if eight {
        &[(-1, -1), (0, -1), (1, -1), (-1, 0), (1, 0), (-1, 1), (0, 1), (1, 1)]
    } else {
        &[(0, -1), (1, 0), (0, 1), (-1, 0)]
    };
    for s in 0..w * h {
        if seen[s] || !on[s] {
            continue;
        }
        let z = zone.map(|zs| zs[s]);
        seen[s] = true;
        stack.push(s);
        let mut px = Vec::new();
        while let Some(i) = stack.pop() {
            px.push(i);
            let (c, r) = ((i % w) as isize, (i / w) as isize);
            for &(dx, dy) in dirs {
                let (cc, rr) = (c + dx, r + dy);
                if cc < 0 || rr < 0 || cc as usize >= w || rr as usize >= h {
                    continue;
                }
                let j = rr as usize * w + cc as usize;
                if !seen[j] && on[j] && zone.is_none_or(|zs| zs[j] == z.unwrap()) {
                    seen[j] = true;
                    stack.push(j);
                }
            }
        }
        if px.len() >= min_px {
            px.sort_unstable();
            out.push(px);
        }
    }
    out
}

pub fn components_sparse(cells: &[(i32, i32)]) -> Vec<usize> {
    if cells.is_empty() {
        return Vec::new();
    }
    let (mut x0, mut y0, mut x1, mut y1) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
    for &(x, y) in cells {
        x0 = x0.min(x);
        y0 = y0.min(y);
        x1 = x1.max(x);
        y1 = y1.max(y);
    }
    let (w, h) = ((x1 - x0 + 1) as usize, (y1 - y0 + 1) as usize);
    let mut on = vec![false; w * h];
    for &(x, y) in cells {
        on[(y - y0) as usize * w + (x - x0) as usize] = true;
    }
    components(w, h, &on, None, false, 1).into_iter().map(|c| c.len()).collect()
}

pub fn trace_loops(w: usize, px: &[usize]) -> Vec<Vec<(i32, i32)>> {
    let set: HashSet<usize> = px.iter().copied().collect();
    let has = |c: i32, r: i32| c >= 0 && r >= 0 && (c as usize) < w && set.contains(&(r as usize * w + c as usize));
    let mut next: HashMap<(i32, i32), Vec<(i32, i32)>> = HashMap::new();
    for &i in px {
        let (c, r) = ((i % w) as i32, (i / w) as i32);
        for (out, a, b) in [
            ((c, r - 1), (c, r), (c + 1, r)),
            ((c + 1, r), (c + 1, r), (c + 1, r + 1)),
            ((c, r + 1), (c + 1, r + 1), (c, r + 1)),
            ((c - 1, r), (c, r + 1), (c, r)),
        ] {
            if !has(out.0, out.1) {
                next.entry(a).or_default().push(b);
            }
        }
    }
    let mut starts: Vec<(i32, i32)> = next.keys().copied().collect();
    starts.sort_unstable();
    let mut out = Vec::new();
    let cap = 4 * px.len() + 8;
    for s in starts {
        while let Some(first) = next.get_mut(&s).and_then(Vec::pop) {
            let mut ring = vec![s];
            let mut cur = first;
            while cur != s && ring.len() <= cap {
                ring.push(cur);
                let Some(q) = next.get_mut(&cur).and_then(Vec::pop) else { break };
                cur = q;
            }
            out.push(ring);
        }
    }
    out
}

pub fn dilate_box_xy(m: &[bool], w: usize, h: usize, kx: usize, ky: usize) -> Vec<bool> {
    if (kx == 0 && ky == 0) || w == 0 || h == 0 {
        return m.to_vec();
    }
    let tmp = if kx == 0 {
        m.to_vec()
    } else {
        let mut t = vec![false; w * h];
        for r in 0..h {
            let row = &m[r * w..(r + 1) * w];
            let mut cnt = (0..kx.min(w)).filter(|&c| row[c]).count() as i32;
            for c in 0..w {
                if c + kx < w {
                    cnt += row[c + kx] as i32;
                }
                if c > kx {
                    cnt -= row[c - kx - 1] as i32;
                }
                t[r * w + c] = cnt > 0;
            }
        }
        t
    };
    if ky == 0 {
        return tmp;
    }
    let mut out = vec![false; w * h];
    for c in 0..w {
        let mut cnt = (0..ky.min(h)).filter(|&r| tmp[r * w + c]).count() as i32;
        for r in 0..h {
            if r + ky < h {
                cnt += tmp[(r + ky) * w + c] as i32;
            }
            if r > ky {
                cnt -= tmp[(r - ky - 1) * w + c] as i32;
            }
            out[r * w + c] = cnt > 0;
        }
    }
    out
}

pub fn dilate_box(m: &[bool], w: usize, h: usize, k: usize) -> Vec<bool> {
    dilate_box_xy(m, w, h, k, k)
}

pub fn erode_box_xy(m: &[bool], w: usize, h: usize, kx: usize, ky: usize) -> Vec<bool> {
    let inv: Vec<bool> = m.iter().map(|&v| !v).collect();
    dilate_box_xy(&inv, w, h, kx, ky).into_iter().map(|v| !v).collect()
}

pub fn open_box_xy(m: &[bool], w: usize, h: usize, kx: usize, ky: usize) -> Vec<bool> {
    dilate_box_xy(&erode_box_xy(m, w, h, kx, ky), w, h, kx, ky)
}

pub fn close_box_xy(m: &[bool], w: usize, h: usize, kx: usize, ky: usize) -> Vec<bool> {
    erode_box_xy(&dilate_box_xy(m, w, h, kx, ky), w, h, kx, ky)
}

pub fn open_box(m: &[bool], w: usize, h: usize, k: usize) -> Vec<bool> {
    open_box_xy(m, w, h, k, k)
}

pub fn close_box(m: &[bool], w: usize, h: usize, k: usize) -> Vec<bool> {
    close_box_xy(m, w, h, k, k)
}

pub fn fill_poly<T: Copy>(w: usize, h: usize, mpp_x: f32, mpp_y: f32, size_y: f32, y_down: bool, ring: &[Vec2], out: &mut [T], v: T) {
    if ring.len() < 3 {
        return;
    }
    let (lo, hi) = ring.iter().fold((f32::MAX, f32::MIN), |(a, b), p| (a.min(p.y), b.max(p.y)));
    let (r0, r1) = if y_down {
        (((size_y - hi) / mpp_y).floor().max(0.0) as usize, (((size_y - lo) / mpp_y).ceil().max(0.0) as usize).min(h))
    } else {
        ((lo / mpp_y).floor().max(0.0) as usize, ((hi / mpp_y).ceil().max(0.0) as usize).min(h))
    };
    let mut xs = Vec::new();
    for r in r0..r1 {
        let y = if y_down { size_y - (r as f32 + 0.5) * mpp_y } else { (r as f32 + 0.5) * mpp_y };
        xs.clear();
        for i in 0..ring.len() {
            let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
            if (a.y > y) != (b.y > y) {
                xs.push(a.x + (b.x - a.x) * (y - a.y) / (b.y - a.y));
            }
        }
        xs.sort_by(f32::total_cmp);
        for span in xs.as_chunks::<2>().0 {
            let at = |x: f32| ((x / mpp_x - 0.5).ceil().max(0.0) as usize).min(w);
            let (c0, c1) = (at(span[0]), at(span[1]));
            if c0 < c1 {
                out[r * w + c0..r * w + c1].fill(v);
            }
        }
    }
}

pub fn fill_way<T: Copy>(w: usize, h: usize, mpp_x: f32, mpp_y: f32, size_y: f32, y_down: bool, pts: &[Vec2], half: f32, out: &mut [T], v: T) {
    for seg in pts.windows(2) {
        let (a, b) = (seg[0], seg[1]);
        let c0 = ((a.x.min(b.x) - half) / mpp_x - 0.5).floor().max(0.0) as usize;
        let c1 = (((a.x.max(b.x) + half) / mpp_x + 0.5).ceil().max(0.0) as usize).min(w);
        let (r0, r1) = if y_down {
            (
                ((size_y - a.y.max(b.y) - half) / mpp_y - 0.5).floor().max(0.0) as usize,
                (((size_y - a.y.min(b.y) + half) / mpp_y + 0.5).ceil().max(0.0) as usize).min(h),
            )
        } else {
            (
                ((a.y.min(b.y) - half) / mpp_y - 0.5).floor().max(0.0) as usize,
                (((a.y.max(b.y) + half) / mpp_y + 0.5).ceil().max(0.0) as usize).min(h),
            )
        };
        for r in r0..r1 {
            let y = if y_down { size_y - (r as f32 + 0.5) * mpp_y } else { (r as f32 + 0.5) * mpp_y };
            for c in c0..c1 {
                let p = Vec2::new((c as f32 + 0.5) * mpp_x, y);
                if dist_seg(p, a, b) <= half {
                    out[r * w + c] = v;
                }
            }
        }
    }
}

pub fn sample_u8_add(src: &[u8], w: usize, h: usize, ch: usize, fx: f64, fy: f64, acc: &mut [f32]) {
    let fx = fx.clamp(0.0, (w - 1) as f64);
    let fy = fy.clamp(0.0, (h - 1) as f64);
    let (x0, y0) = (fx.floor() as usize, fy.floor() as usize);
    let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
    let (tx, ty) = ((fx - x0 as f64) as f32, (fy - y0 as f64) as f32);
    for (x, y, wt) in [(x0, y0, (1.0 - tx) * (1.0 - ty)), (x1, y0, tx * (1.0 - ty)), (x0, y1, (1.0 - tx) * ty), (x1, y1, tx * ty)] {
        let base = (y * w + x) * ch;
        for k in 0..ch {
            acc[k] += wt * src[base + k] as f32;
        }
    }
}

pub fn sample_u8(src: &[u8], w: usize, h: usize, ch: usize, fx: f64, fy: f64, dst: &mut [u8]) {
    let mut acc = [0.0f32; 4];
    sample_u8_add(src, w, h, ch, fx, fy, &mut acc[..ch]);
    for k in 0..ch {
        dst[k] = acc[k].round().clamp(0.0, 255.0) as u8;
    }
}

pub fn resample_u8(src: &[u8], w: usize, h: usize, ch: usize, out_w: usize, out_h: usize) -> Vec<u8> {
    if (w, h) == (out_w, out_h) {
        return src.to_vec();
    }
    let mut out = vec![0u8; out_w * out_h * ch];
    for r in 0..out_h {
        let fy = (r as f64 + 0.5) * h as f64 / out_h as f64 - 0.5;
        for c in 0..out_w {
            let fx = (c as f64 + 0.5) * w as f64 / out_w as f64 - 0.5;
            let dst = (r * out_w + c) * ch;
            sample_u8(src, w, h, ch, fx, fy, &mut out[dst..dst + ch]);
        }
    }
    out
}

pub fn sample_f32(v: &[f32], w: usize, h: usize, fx: f32, fy: f32) -> f32 {
    let fx = fx.clamp(0.0, (w - 1) as f32);
    let fy = fy.clamp(0.0, (h - 1) as f32);
    let (x0, y0) = (fx.floor() as usize, fy.floor() as usize);
    let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
    let (tx, ty) = (fx - x0 as f32, fy - y0 as f32);
    let (mut s, mut wsum) = (0.0f32, 0.0f32);
    for (x, y, wgt) in [(x0, y0, (1.0 - tx) * (1.0 - ty)), (x1, y0, tx * (1.0 - ty)), (x0, y1, (1.0 - tx) * ty), (x1, y1, tx * ty)] {
        let val = v[y * w + x];
        if val.is_finite() && wgt > 0.0 {
            s += val * wgt;
            wsum += wgt;
        }
    }
    if wsum > 1e-6 {
        s / wsum
    } else {
        v[(fy.round() as usize).min(h - 1) * w + (fx.round() as usize).min(w - 1)]
    }
}
