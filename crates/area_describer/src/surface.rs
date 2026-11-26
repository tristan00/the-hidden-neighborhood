//! The ground surface network (`tools/property/describer_surface.py`): a small U-Net over
//! [`models::surface_input`](crate::models::surface_input) (the registered photo and the map's masks on a 0.4 m grid)
//! giving per cell P(paved, pervious, water, bare). Batch norm is folded into the convolutions. It runs on the CPU in
//! 512-cell tiles with 64-cell margins, zero outside the square, exactly as it was validated in Python.

use crate::json::{self, Json};
use crate::models::SURF_IN;
use std::sync::OnceLock;

type Layer = (usize, usize, usize, Vec<f32>, Vec<f32>); // (cin, cout, k, weights cout x cin x k x k, bias)

pub struct SurfaceNet {
    widths: Vec<usize>,
    layers: Vec<Layer>,
}

pub fn surface_net() -> Option<&'static SurfaceNet> {
    static M: OnceLock<Option<SurfaceNet>> = OnceLock::new();
    M.get_or_init(|| {
        let meta = include_str!("../models/surface.json");
        let bin: &[u8] = include_bytes!("../models/surface.bin");
        if meta.trim() == "{}" || bin.is_empty() || std::env::var_os("AREA_DESCRIBER_NO_MODELS").is_some_and(|v| !v.is_empty()) {
            return None;
        }
        match parse(meta, bin) {
            Ok(n) => Some(n),
            Err(e) => {
                eprintln!("area_describer: surface model: {e}; not used");
                None
            }
        }
    })
    .as_ref()
}

fn parse(meta: &str, bin: &[u8]) -> Result<SurfaceNet, String> {
    let j = json::parse(meta)?;
    let widths: Vec<usize> = j.get("widths").and_then(Json::as_arr).ok_or("no widths")?.iter().filter_map(Json::as_f64).map(|v| v as usize).collect();
    let floats: Vec<f32> = bin.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
    let mut at = 0usize;
    let mut layers = Vec::new();
    for l in j.get("layers").and_then(Json::as_arr).ok_or("no layers")? {
        let g = |k: &str| l.get(k).and_then(Json::as_f64).map(|v| v as usize).ok_or(format!("layer without {k}"));
        let (cin, cout, k) = (g("cin")?, g("cout")?, g("k")?);
        let nw = cout * cin * k * k;
        if at + nw + cout > floats.len() {
            return Err("weights end early".into());
        }
        layers.push((cin, cout, k, floats[at..at + nw].to_vec(), floats[at + nw..at + nw + cout].to_vec()));
        at += nw + cout;
    }
    if widths.len() < 2 || at != floats.len() || layers.len() != 4 * (widths.len() - 1) + 2 + 1 || layers[0].0 != SURF_IN {
        return Err(format!("{} layers, {} of {} weights used", layers.len(), at, floats.len()));
    }
    Ok(SurfaceNet { widths, layers })
}

fn conv(x: &[f32], s: usize, layer: &Layer, relu: bool) -> Vec<f32> {
    let (cin, cout, k, w, b) = layer;
    let n = s * s;
    let mut out = vec![0f32; cout * n];
    if *k == 1 {
        for o in 0..*cout {
            let dst = &mut out[o * n..(o + 1) * n];
            dst.fill(b[o]);
            for c in 0..*cin {
                let wv = w[o * cin + c];
                for (d, v) in dst.iter_mut().zip(&x[c * n..(c + 1) * n]) {
                    *d += wv * v;
                }
            }
        }
        return out;
    }
    let sp = s + 2;
    let mut pad = vec![0f32; cin * sp * sp];
    for c in 0..*cin {
        for y in 0..s {
            let o = c * sp * sp + (y + 1) * sp + 1;
            pad[o..o + s].copy_from_slice(&x[c * n + y * s..c * n + y * s + s]);
        }
    }
    for o in 0..*cout {
        let dst = &mut out[o * n..(o + 1) * n];
        dst.fill(b[o]);
        for c in 0..*cin {
            let src = &pad[c * sp * sp..(c + 1) * sp * sp];
            for ky in 0..3 {
                for kx in 0..3 {
                    let wv = w[((o * cin + c) * 3 + ky) * 3 + kx];
                    for y in 0..s {
                        let row = &src[(y + ky) * sp + kx..(y + ky) * sp + kx + s];
                        for (d, v) in dst[y * s..y * s + s].iter_mut().zip(row) {
                            *d += wv * v;
                        }
                    }
                }
            }
        }
        if relu {
            for d in dst.iter_mut() {
                *d = d.max(0.0);
            }
        }
    }
    out
}

fn maxpool2(x: &[f32], c: usize, s: usize) -> Vec<f32> {
    let h = s / 2;
    let mut out = vec![0f32; c * h * h];
    for k in 0..c {
        for y in 0..h {
            for xx in 0..h {
                let i = k * s * s + 2 * y * s + 2 * xx;
                out[k * h * h + y * h + xx] = x[i].max(x[i + 1]).max(x[i + s]).max(x[i + s + 1]);
            }
        }
    }
    out
}

fn up2(x: &[f32], c: usize, s: usize) -> Vec<f32> {
    let t = s * 2;
    let mut out = vec![0f32; c * t * t];
    for k in 0..c {
        for y in 0..t {
            for xx in 0..t {
                out[k * t * t + y * t + xx] = x[k * s * s + (y / 2) * s + xx / 2];
            }
        }
    }
    out
}

impl SurfaceNet {
    /// Logits (classes x s x s) of one s x s tile (s divisible by 2^(levels-1)).
    fn tile(&self, x: Vec<f32>, s: usize) -> Vec<f32> {
        let lv = self.widths.len();
        let mut skips: Vec<(Vec<f32>, usize)> = Vec::new();
        let mut cur: Vec<f32> = x.iter().map(|v| v / 255.0 - 0.5).collect();
        let mut sz = s;
        let mut li = 0;
        for i in 0..lv {
            if i > 0 {
                cur = maxpool2(&cur, self.widths[i - 1], sz);
                sz /= 2;
            }
            cur = conv(&cur, sz, &self.layers[li], true);
            cur = conv(&cur, sz, &self.layers[li + 1], true);
            li += 2;
            skips.push((cur.clone(), sz));
        }
        for i in (1..lv).rev() {
            let mut u = up2(&cur, self.widths[i], sz);
            let (skip, ssz) = &skips[i - 1];
            sz = *ssz;
            u.extend_from_slice(skip);
            cur = conv(&u, sz, &self.layers[li], true);
            cur = conv(&cur, sz, &self.layers[li + 1], true);
            li += 2;
        }
        conv(&cur, sz, &self.layers[li], false)
    }

    pub fn classes(&self) -> usize {
        self.layers.last().map_or(0, |l| l.1)
    }

    /// Class probabilities over the whole input grid (`SURF_IN` x n x n planes of u8): classes x n x n.
    pub fn run(&self, n: usize, input: &[u8]) -> Vec<f32> {
        const CORE: usize = 384;
        const M: usize = 64;
        const T: usize = CORE + 2 * M;
        let nc = self.classes();
        let starts: Vec<(usize, usize)> = (0..n).step_by(CORE).flat_map(|r| (0..n).step_by(CORE).map(move |c| (r, c))).collect();
        let threads = std::thread::available_parallelism().map_or(4, |v| v.get()).min(starts.len().max(1));
        let next = std::sync::atomic::AtomicUsize::new(0);
        let results: std::sync::Mutex<Vec<(usize, usize, Vec<f32>)>> = std::sync::Mutex::new(Vec::new());
        std::thread::scope(|sc| {
            for _ in 0..threads {
                sc.spawn(|| loop {
                    let k = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let Some(&(r0, c0)) = starts.get(k) else { break };
                    let mut x = vec![0f32; SURF_IN * T * T];
                    for p in 0..SURF_IN {
                        for ty in 0..T {
                            let r = r0 as i64 - M as i64 + ty as i64;
                            if r < 0 || r >= n as i64 {
                                continue;
                            }
                            for tx in 0..T {
                                let c = c0 as i64 - M as i64 + tx as i64;
                                if c >= 0 && c < n as i64 {
                                    x[p * T * T + ty * T + tx] = input[p * n * n + r as usize * n + c as usize] as f32;
                                }
                            }
                        }
                    }
                    let o = self.tile(x, T);
                    results.lock().unwrap().push((r0, c0, o));
                });
            }
        });
        let mut out = vec![0f32; nc * n * n];
        for (r0, c0, o) in results.into_inner().unwrap() {
            for y in 0..CORE.min(n - r0) {
                for xx in 0..CORE.min(n - c0) {
                    let ti = (y + M) * T + xx + M;
                    let m = (0..nc).map(|k| o[k * T * T + ti]).fold(f32::MIN, f32::max);
                    let s: f32 = (0..nc).map(|k| (o[k * T * T + ti] - m).exp()).sum();
                    for k in 0..nc {
                        out[k * n * n + (r0 + y) * n + c0 + xx] = (o[k * T * T + ti] - m).exp() / s;
                    }
                }
            }
        }
        out
    }
}
