use gemm::Parallelism;
use rayon::prelude::*;

struct Conv {
    cin: usize,
    cout: usize,
    k: usize,
    stride: usize,
    w: Vec<f32>,
    b: Vec<f32>,
}

pub struct Net {
    convs: Vec<Conv>,
    inputs: usize,
}

struct Map {
    c: usize,
    h: usize,
    w: usize,
    v: Vec<f32>,
}

const BLOCKS: [(usize, usize); 4] = [(64, 3), (128, 4), (256, 6), (512, 3)];
const IM2COL_BUDGET: usize = 8_000_000;

fn shapes(inputs: usize, full: usize, dec: &[usize; 5], outputs: usize) -> Vec<(usize, usize, usize, usize)> {
    let mut s = vec![(inputs, full, 3, 1), (full, full, 3, 1), (inputs, 64, 7, 2)];
    let mut cin = 64;
    for (c, n) in BLOCKS {
        for i in 0..n {
            let stride = if i == 0 && c != 64 { 2 } else { 1 };
            s.push((cin, c, 3, stride));
            s.push((c, c, 3, 1));
            if stride == 2 {
                s.push((cin, c, 1, 2));
            }
            cin = c;
        }
    }
    for (d, skip) in dec.iter().zip([256, 128, 64, 64, full]) {
        s.push((cin + skip, *d, 3, 1));
        s.push((*d, *d, 3, 1));
        cin = *d;
    }
    s.push((cin, outputs, 1, 1));
    s
}

impl Net {
    pub fn parse(bytes: &[u8]) -> Result<Net, String> {
        let u = |i: usize| bytes.get(4 * i..4 * i + 4).map(|b| u32::from_le_bytes(b.try_into().unwrap()) as usize).ok_or("weights end early");
        let (inputs, full, outputs) = (u(0)?, u(1)?, u(2)?);
        let dec = [u(3)?, u(4)?, u(5)?, u(6)?, u(7)?];
        let mut at = 32;
        let mut convs = Vec::new();
        for (cin, cout, k, stride) in shapes(inputs, full, &dec, outputs) {
            let per = cin * k * k;
            let end = at + cout * (8 + per);
            let raw = bytes.get(at..end).ok_or("weights end early")?;
            let f = |i: usize| f32::from_le_bytes(raw[4 * i..4 * i + 4].try_into().unwrap());
            let scale: Vec<f32> = (0..cout).map(f).collect();
            let b = (cout..2 * cout).map(f).collect();
            let w = raw[8 * cout..].iter().enumerate().map(|(i, &q)| q as i8 as f32 * scale[i / per]).collect();
            convs.push(Conv { cin, cout, k, stride, w, b });
            at = end;
        }
        if at != bytes.len() {
            return Err(format!("{} of {} bytes of weights used", at, bytes.len()));
        }
        Ok(Net { convs, inputs })
    }

    pub fn run(&self, n: usize, input: &[u8], norm: impl Fn(usize, f32) -> f32 + Sync) -> Vec<f32> {
        let p = n.next_multiple_of(32);
        let mut x = Map { c: self.inputs, h: p, w: p, v: vec![0.0; self.inputs * p * p] };
        x.v.par_chunks_mut(p * p).enumerate().for_each(|(c, dst)| {
            let lut: [f32; 256] = std::array::from_fn(|v| norm(c, v as f32));
            dst.fill(lut[0]);
            for r in 0..n {
                let src_row = &input[(c * n + r) * n..(c * n + r) * n + n];
                let dst_row = &mut dst[r * p..r * p + n];
                for (d, &s) in dst_row.iter_mut().zip(src_row) {
                    *d = lut[s as usize];
                }
            }
        });
        let mut it = self.convs.iter();
        let mut next = || it.next().unwrap();
        let mut f0 = conv(&x, next());
        relu(&mut f0);
        f0 = conv(&f0, next());
        relu(&mut f0);
        let mut s = conv(&x, next());
        relu(&mut s);
        drop(x);
        let mut cur = maxpool3(&s);
        let mut skips = vec![f0, s];
        for (c, blocks) in BLOCKS {
            for i in 0..blocks {
                let down = i == 0 && c != 64;
                let mut y = conv(&cur, next());
                relu(&mut y);
                y = conv(&y, next());
                let short = if down { conv(&cur, next()) } else { cur };
                y.v.par_iter_mut().zip(short.v.par_iter()).for_each(|(a, &b)| {
                    *a = (*a + b).max(0.0);
                });
                cur = y;
            }
            if c != 512 {
                skips.push(Map { c: cur.c, h: cur.h, w: cur.w, v: cur.v.clone() });
            }
        }
        while let Some(skip) = skips.pop() {
            cur = conv(&up_cat(&cur, skip), next());
            relu(&mut cur);
            cur = conv(&cur, next());
            relu(&mut cur);
        }
        let o = conv(&cur, next());
        let mut out = vec![0.0; o.c * n * n];
        out.par_chunks_mut(n * n).enumerate().for_each(|(c, dst)| {
            for r in 0..n {
                dst[r * n..r * n + n].copy_from_slice(&o.v[(c * p + r) * p..(c * p + r) * p + n]);
            }
        });
        out
    }

    pub fn run_tiled(
        &self,
        n: usize,
        win: usize,
        overlap: usize,
        input: &[u8],
        norm: impl Fn(usize, f32) -> f32 + Sync,
        mut on_tile: impl FnMut(usize, usize, usize, usize, usize, &[f32]),
    ) {
        let win = win.min(n);
        let starts = window_starts(n, win, overlap);
        let mut part = vec![0u8; self.inputs * win * win];
        for &r0 in &starts {
            for &c0 in &starts {
                for p in 0..self.inputs {
                    for r in 0..win {
                        let dst = (p * win + r) * win;
                        let src = (p * n + r0 + r) * n + c0;
                        part[dst..dst + win].copy_from_slice(&input[src..src + win]);
                    }
                }
                let out = self.run(win, &part, &norm);
                let kr = if r0 == 0 { 0 } else { overlap / 2 };
                let kc = if c0 == 0 { 0 } else { overlap / 2 };
                on_tile(r0, c0, win, kr, kc, &out);
            }
        }
    }
}

fn window_starts(n: usize, win: usize, min_overlap: usize) -> Vec<usize> {
    if n <= win {
        return vec![0];
    }
    let span = n - win;
    let step_max = (win - min_overlap).max(1);
    let intervals = span.div_ceil(step_max);
    (0..=intervals).map(|i| i * span / intervals).collect()
}

fn relu(m: &mut Map) {
    m.v.par_iter_mut().for_each(|v| {
        if *v < 0.0 {
            *v = 0.0;
        }
    });
}

fn maxpool3(m: &Map) -> Map {
    let (h, w) = (m.h / 2, m.w / 2);
    let mut v = vec![0.0; m.c * h * w];
    v.par_chunks_mut(h * w).enumerate().for_each(|(c, dst)| {
        let src = &m.v[c * m.h * m.w..(c + 1) * m.h * m.w];
        for r in 0..h {
            let y0 = (2 * r).saturating_sub(1);
            let y1 = (2 * r + 2).min(m.h);
            for q in 0..w {
                let x0 = (2 * q).saturating_sub(1);
                let x1 = (2 * q + 2).min(m.w);
                let mut best = f32::MIN;
                for y in y0..y1 {
                    for x in x0..x1 {
                        best = best.max(src[y * m.w + x]);
                    }
                }
                dst[r * w + q] = best;
            }
        }
    });
    Map { c: m.c, h, w, v }
}

fn up_cat(m: &Map, skip: Map) -> Map {
    let (h, w) = (m.h * 2, m.w * 2);
    let up_len = m.c * h * w;
    let mut v = vec![0.0f32; up_len + skip.v.len()];
    v[..up_len].par_chunks_mut(h * w).enumerate().for_each(|(c, dst)| {
        let src = &m.v[c * m.h * m.w..(c + 1) * m.h * m.w];
        for r in 0..m.h {
            let srow = &src[r * m.w..(r + 1) * m.w];
            let (d0, d1) = dst[2 * r * w..(2 * r + 2) * w].split_at_mut(w);
            for (q, &val) in srow.iter().enumerate() {
                d0[2 * q] = val;
                d0[2 * q + 1] = val;
            }
            d1.copy_from_slice(d0);
        }
    });
    v[up_len..].copy_from_slice(&skip.v);
    Map { c: m.c + skip.c, h, w, v }
}

fn conv(m: &Map, l: &Conv) -> Map {
    assert_eq!(m.c, l.cin);
    let (h, w) = (m.h / l.stride, m.w / l.stride);
    let hw = h * w;
    let mut v = vec![0.0f32; l.cout * hw];
    v.par_chunks_mut(hw).enumerate().for_each(|(o, dst)| dst.fill(l.b[o]));
    let kk = l.k * l.k;
    let k_dim = l.cin * kk;
    if l.k == 1 && l.stride == 1 {
        unsafe {
            gemm::gemm(
                l.cout,
                hw,
                l.cin,
                v.as_mut_ptr(),
                1,
                hw as isize,
                true,
                l.w.as_ptr(),
                1,
                l.cin as isize,
                m.v.as_ptr(),
                1,
                hw as isize,
                1.0f32,
                1.0f32,
                false,
                false,
                false,
                Parallelism::Rayon(0),
            );
        }
        return Map { c: l.cout, h, w, v };
    }
    let pad = (l.k / 2) as isize;
    let strip_h = (IM2COL_BUDGET / (k_dim * w).max(1)).clamp(1, h);
    let mut col = vec![0.0f32; k_dim * strip_h * w];
    let mut r0 = 0;
    while r0 < h {
        let rh = (h - r0).min(strip_h);
        let n_strip = rh * w;
        let col_slice = &mut col[..k_dim * n_strip];
        col_slice.par_chunks_mut(kk * n_strip).enumerate().for_each(|(c, dst_c)| {
            let plane = &m.v[c * m.h * m.w..(c + 1) * m.h * m.w];
            for ky in 0..l.k {
                for kx in 0..l.k {
                    let k_row = &mut dst_c[(ky * l.k + kx) * n_strip..(ky * l.k + kx + 1) * n_strip];
                    for dr in 0..rh {
                        let iy = ((r0 + dr) * l.stride) as isize + ky as isize - pad;
                        let out_row = &mut k_row[dr * w..(dr + 1) * w];
                        if iy < 0 || iy >= m.h as isize {
                            out_row.fill(0.0);
                            continue;
                        }
                        let srow = &plane[iy as usize * m.w..(iy as usize + 1) * m.w];
                        if l.stride == 1 {
                            let shift = kx as isize - pad;
                            let (c_start, s_start, len) = if shift < 0 {
                                let off = (-shift) as usize;
                                out_row[..off.min(w)].fill(0.0);
                                (off.min(w), 0, w.saturating_sub(off))
                            } else {
                                let off = shift as usize;
                                let len = w.saturating_sub(off);
                                out_row[len..].fill(0.0);
                                (0, off, len)
                            };
                            out_row[c_start..c_start + len].copy_from_slice(&srow[s_start..s_start + len]);
                        } else {
                            for q in 0..w {
                                let ix = (q * l.stride) as isize + kx as isize - pad;
                                out_row[q] = if ix >= 0 && ix < m.w as isize { srow[ix as usize] } else { 0.0 };
                            }
                        }
                    }
                }
            }
        });
        unsafe {
            gemm::gemm(
                l.cout,
                n_strip,
                k_dim,
                v.as_mut_ptr().add(r0 * w),
                1,
                hw as isize,
                true,
                l.w.as_ptr(),
                1,
                k_dim as isize,
                col_slice.as_ptr(),
                1,
                n_strip as isize,
                1.0f32,
                1.0f32,
                false,
                false,
                false,
                Parallelism::Rayon(0),
            );
        }
        r0 += rh;
    }
    Map { c: l.cout, h, w, v }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conv_ref(m: &Map, l: &Conv) -> Map {
        let (h, w) = (m.h / l.stride, m.w / l.stride);
        let pad = (l.k / 2) as isize;
        let kk = l.k * l.k;
        let mut v = vec![0.0f32; l.cout * h * w];
        for o in 0..l.cout {
            for r in 0..h {
                for q in 0..w {
                    let mut sum = l.b[o];
                    for c in 0..l.cin {
                        for ky in 0..l.k {
                            let iy = (r * l.stride) as isize + ky as isize - pad;
                            if iy < 0 || iy >= m.h as isize {
                                continue;
                            }
                            for kx in 0..l.k {
                                let ix = (q * l.stride) as isize + kx as isize - pad;
                                if ix < 0 || ix >= m.w as isize {
                                    continue;
                                }
                                let sv = m.v[(c * m.h + iy as usize) * m.w + ix as usize];
                                let wv = l.w[(o * l.cin + c) * kk + ky * l.k + kx];
                                sum += sv * wv;
                            }
                        }
                    }
                    v[(o * h + r) * w + q] = sum;
                }
            }
        }
        Map { c: l.cout, h, w, v }
    }

    #[test]
    fn convolution_matches_hand_sums() {
        let m = Map { c: 1, h: 4, w: 4, v: (0..16).map(|v| v as f32).collect() };
        let l = |k: usize, stride: usize| Conv { cin: 1, cout: 1, k, stride, w: vec![1.0; k * k], b: vec![0.5] };
        assert_eq!(conv(&m, &l(3, 1)).v[..5], [10.5, 18.5, 24.5, 18.5, 27.5]);
        assert_eq!(conv(&m, &l(3, 2)).v, [10.5, 24.5, 51.5, 90.5]);
        assert_eq!(conv(&m, &l(1, 2)).v, [0.5, 2.5, 8.5, 10.5]);
        assert_eq!(maxpool3(&m).v, [5.0, 7.0, 13.0, 15.0]);
    }

    #[test]
    fn gemm_conv_matches_reference_across_shapes() {
        for (cin, cout, h, w, k, stride) in [(3, 8, 16, 16, 3, 1), (8, 12, 16, 16, 3, 2), (12, 6, 8, 8, 1, 1), (4, 8, 16, 16, 7, 2)] {
            let m = Map {
                c: cin,
                h,
                w,
                v: (0..cin * h * w).map(|i| ((i * 37 % 97) as f32 - 48.0) * 0.05).collect(),
            };
            let l = Conv {
                cin,
                cout,
                k,
                stride,
                w: (0..cout * cin * k * k).map(|i| ((i * 53 % 89) as f32 - 44.0) * 0.03).collect(),
                b: (0..cout).map(|i| i as f32 * 0.1 - 0.3).collect(),
            };
            let got = conv(&m, &l);
            let want = conv_ref(&m, &l);
            assert_eq!((got.c, got.h, got.w), (want.c, want.h, want.w));
            let max_diff = got.v.iter().zip(&want.v).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
            assert!(max_diff < 1e-4, "shape ({cin},{cout},{h},{w},{k},{stride}) diff {max_diff}");
        }
    }

    #[test]
    fn wrong_weight_length_is_an_error() {
        assert!(Net::parse(&[0; 12]).is_err());
        let mut head: Vec<u8> = [20u32, 16, 3, 192, 128, 64, 40, 24].iter().flat_map(|v| v.to_le_bytes()).collect();
        head.extend([0; 100]);
        assert!(Net::parse(&head).is_err());
    }
}
