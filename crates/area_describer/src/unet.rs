use std::sync::atomic::{AtomicUsize, Ordering};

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

    pub fn run(&self, n: usize, input: &[u8], norm: impl Fn(usize, f32) -> f32) -> Vec<f32> {
        let p = n.next_multiple_of(32);
        let mut x = Map { c: self.inputs, h: p, w: p, v: vec![0.0; self.inputs * p * p] };
        for c in 0..self.inputs {
            let lut: Vec<f32> = (0..256).map(|v| norm(c, v as f32)).collect();
            x.v[c * p * p..(c + 1) * p * p].fill(lut[0]);
            for r in 0..n {
                for q in 0..n {
                    x.v[(c * p + r) * p + q] = lut[input[(c * n + r) * n + q] as usize];
                }
            }
        }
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
                for (a, b) in y.v.iter_mut().zip(&short.v) {
                    *a += b;
                }
                relu(&mut y);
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
        for c in 0..o.c {
            for r in 0..n {
                out[(c * n + r) * n..(c * n + r) * n + n].copy_from_slice(&o.v[(c * p + r) * p..(c * p + r) * p + n]);
            }
        }
        out
    }
}

fn relu(m: &mut Map) {
    for v in &mut m.v {
        *v = v.max(0.0);
    }
}

fn maxpool3(m: &Map) -> Map {
    let (h, w) = (m.h / 2, m.w / 2);
    let mut v = vec![0.0; m.c * h * w];
    for c in 0..m.c {
        for r in 0..h {
            for q in 0..w {
                let mut best = f32::MIN;
                for y in (2 * r).saturating_sub(1)..(2 * r + 2).min(m.h) {
                    for x in (2 * q).saturating_sub(1)..(2 * q + 2).min(m.w) {
                        best = best.max(m.v[(c * m.h + y) * m.w + x]);
                    }
                }
                v[(c * h + r) * w + q] = best;
            }
        }
    }
    Map { c: m.c, h, w, v }
}

fn up_cat(m: &Map, skip: Map) -> Map {
    let (h, w) = (m.h * 2, m.w * 2);
    let mut v = Vec::with_capacity((m.c + skip.c) * h * w);
    for c in 0..m.c {
        for r in 0..h {
            let row = &m.v[(c * m.h + r / 2) * m.w..(c * m.h + r / 2 + 1) * m.w];
            for &x in row {
                v.push(x);
                v.push(x);
            }
        }
    }
    v.extend_from_slice(&skip.v);
    Map { c: m.c + skip.c, h, w, v }
}

fn conv(m: &Map, l: &Conv) -> Map {
    assert_eq!(m.c, l.cin);
    let (h, w) = (m.h / l.stride, m.w / l.stride);
    let mut v = vec![0.0f32; l.cout * h * w];
    let pad = l.k / 2;
    let (ph, pw) = (m.h + 2 * pad, m.w + 2 * pad);
    let src: std::borrow::Cow<[f32]> = if pad == 0 {
        (&m.v).into()
    } else {
        let mut s = vec![0.0f32; m.c * ph * pw];
        for c in 0..m.c {
            for r in 0..m.h {
                let o = (c * ph + r + pad) * pw + pad;
                s[o..o + m.w].copy_from_slice(&m.v[(c * m.h + r) * m.w..(c * m.h + r + 1) * m.w]);
            }
        }
        s.into()
    };
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).min(l.cout);
    let next = AtomicUsize::new(0);
    let slots: Vec<std::sync::Mutex<&mut [f32]>> = v.chunks_mut(h * w).map(std::sync::Mutex::new).collect();
    std::thread::scope(|sc| {
        for _ in 0..threads {
            sc.spawn(|| loop {
                let o = next.fetch_add(1, Ordering::Relaxed);
                let Some(slot) = slots.get(o) else { break };
                channel(&mut slot.lock().unwrap(), &src, (ph, pw), (h, w), l, o);
            });
        }
    });
    drop(slots);
    Map { c: l.cout, h, w, v }
}

fn channel(dst: &mut [f32], src: &[f32], (ph, pw): (usize, usize), (h, w): (usize, usize), l: &Conv, o: usize) {
    dst.fill(l.b[o]);
    let kk = l.k * l.k;
    let weights = &l.w[o * l.cin * kk..(o + 1) * l.cin * kk];
    for r in 0..h {
        let d = &mut dst[r * w..(r + 1) * w];
        for c in 0..l.cin {
            let k = &weights[c * kk..(c + 1) * kk];
            let plane = &src[c * ph * pw..(c + 1) * ph * pw];
            let at = |y: usize| &plane[(r * l.stride + y) * pw..(r * l.stride + y + 1) * pw];
            match (l.k, l.stride) {
                (3, 1) => {
                    let k: &[f32; 9] = k.try_into().unwrap();
                    let (a, b, e) = (&at(0)[..w + 2], &at(1)[..w + 2], &at(2)[..w + 2]);
                    let win = a.array_windows::<3>().zip(b.array_windows::<3>()).zip(e.array_windows::<3>());
                    for (d, ((a, b), e)) in d.iter_mut().zip(win) {
                        *d += a[0] * k[0] + a[1] * k[1] + a[2] * k[2] + b[0] * k[3] + b[1] * k[4] + b[2] * k[5] + e[0] * k[6] + e[1] * k[7] + e[2] * k[8];
                    }
                }
                (1, 1) => {
                    for (d, s) in d.iter_mut().zip(at(0)) {
                        *d += s * k[0];
                    }
                }
                _ => {
                    for y in 0..l.k {
                        let row = at(y);
                        for (x, d) in d.iter_mut().enumerate() {
                            let s = &row[x * l.stride..x * l.stride + l.k];
                            let mut t = 0.0;
                            for (a, b) in s.iter().zip(&k[y * l.k..(y + 1) * l.k]) {
                                t += a * b;
                            }
                            *d += t;
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn wrong_weight_length_is_an_error() {
        assert!(Net::parse(&[0; 12]).is_err());
        let mut head: Vec<u8> = [20u32, 16, 3, 192, 128, 64, 40, 24].iter().flat_map(|v| v.to_le_bytes()).collect();
        head.extend([0; 100]);
        assert!(Net::parse(&head).is_err());
    }
}
