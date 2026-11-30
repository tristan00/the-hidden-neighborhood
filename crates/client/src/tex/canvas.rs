use super::noise::{hash, lerp, smooth};

#[derive(Clone, Copy)]
pub struct Px {
    pub h: f32,
    pub c: [f32; 3],
    pub r: f32,
    pub j: f32,
}

pub fn px(h: f32, tone: f32, r: f32) -> Px {
    Px { h, c: [tone; 3], r, j: 0.0 }
}

impl Px {
    pub fn hue(mut self, warm: f32) -> Px {
        self.c = [self.c[0] * (1.0 + warm), self.c[1], self.c[2] * (1.0 - warm)];
        self
    }

    pub fn joint(mut self, j: f32) -> Px {
        self.j = j;
        self
    }
}

pub struct Canvas {
    pub n: usize,
    pub size: [f32; 2],
    pub px: Vec<Px>,
}

pub struct Rng(pub u32);

impl Rng {
    pub fn f(&mut self) -> f32 {
        self.0 = self.0.wrapping_add(1);
        hash(self.0 as i32, 77, 5)
    }

    pub fn within(&mut self, a: f32, b: f32) -> f32 {
        lerp(a, b, self.f())
    }
}

impl Canvas {
    pub fn new(n: usize, size: [f32; 2]) -> Canvas {
        Canvas { n, size, px: vec![px(0.0, 1.0, 0.9); n * n] }
    }

    pub fn fill(&mut self, f: impl Fn(f32, f32) -> Px) {
        for y in 0..self.n {
            for x in 0..self.n {
                self.px[y * self.n + x] = f((x as f32 + 0.5) / self.n as f32, (y as f32 + 0.5) / self.n as f32);
            }
        }
    }

    pub fn stamp(&mut self, at: [f32; 2], reach: f32, f: impl Fn(f32, f32) -> Option<Px>) {
        let n = self.n as i32;
        let (sx, sy) = (self.n as f32 / self.size[0], self.n as f32 / self.size[1]);
        let (cx, cy) = (at[0] * sx, at[1] * sy);
        let (rx, ry) = ((reach * sx).ceil() as i32, (reach * sy).ceil() as i32);
        for y in cy as i32 - ry..=cy as i32 + ry {
            for x in cx as i32 - rx..=cx as i32 + rx {
                if let Some(p) = f((x as f32 + 0.5 - cx) / sx, (y as f32 + 0.5 - cy) / sy) {
                    let q = &mut self.px[(y.rem_euclid(n) * n + x.rem_euclid(n)) as usize];
                    if p.h >= q.h {
                        *q = p;
                    }
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn blade(&mut self, at: [f32; 2], angle: f32, len: f32, width: f32, bend: f32, base: f32, rise: f32, c: [f32; 3]) {
        let (s, cs) = angle.sin_cos();
        self.stamp(at, len, |x, y| {
            let (a, b) = (x * cs + y * s, -x * s + y * cs);
            let t = a / len;
            if !(0.0..1.0).contains(&t) {
                return None;
            }
            let w = width * (1.0 - t * t * 0.9) * 0.5;
            let off = b - bend * t * t * len;
            (off.abs() < w).then(|| {
                let k = 0.62 + 0.5 * t - 0.16 * smooth(0.6, 1.0, off.abs() / w);
                Px { h: base + rise * t + (1.0 - (off / w).powi(2)) * width * 0.25, c: c.map(|v| v * k), r: 0.75, j: 0.0 }
            })
        });
    }
}
