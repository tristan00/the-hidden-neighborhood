const LOWBIAS32: (u32, u32, u32, u32, u32) = (16, 0x7feb_352d, 15, 0x846c_a68b, 16);

fn mix(mut x: u32) -> u32 {
    let (a, m1, b, m2, c) = LOWBIAS32;
    x ^= x >> a;
    x = x.wrapping_mul(m1);
    x ^= x >> b;
    x = x.wrapping_mul(m2);
    x ^ (x >> c)
}

pub fn hash(x: i32, y: i32, seed: u32) -> f32 {
    (mix(x as u32 ^ mix(y as u32 ^ mix(seed))) as f64 / u32::MAX as f64) as f32
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

pub fn smooth(a: f32, b: f32, x: f32) -> f32 {
    if b <= a {
        return if x >= a { 1.0 } else { 0.0 };
    }
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (2.0 * (1.0 - t) + 1.0)
}

pub fn value(x: f32, y: f32, px: i32, py: i32, seed: u32) -> f32 {
    let (i, j) = (x.floor(), y.floor());
    let (u, v) = (smooth(0.0, 1.0, x - i), smooth(0.0, 1.0, y - j));
    let h = |dx: i32, dy: i32| hash((i as i32 + dx).rem_euclid(px.max(1)), (j as i32 + dy).rem_euclid(py.max(1)), seed);
    lerp(lerp(h(0, 0), h(1, 0), u), lerp(h(0, 1), h(1, 1), u), v)
}

pub fn fbm(u: f32, v: f32, fx: i32, fy: i32, octaves: u32, seed: u32) -> f32 {
    let (mut sum, mut weight, mut total) = (0.0, 1.0, 0.0);
    for o in 0..octaves {
        let k = 1 << o;
        sum += weight * value(u * (fx * k) as f32, v * (fy * k) as f32, fx * k, fy * k, seed.wrapping_add(o));
        total += weight;
        weight *= 0.5;
    }
    if total > 0.0 {
        sum / total
    } else {
        0.0
    }
}

pub struct Cell {
    pub near: f32,
    pub edge: f32,
    pub id: f32,
}

pub fn cells(u: f32, v: f32, fx: i32, fy: i32, jitter: f32, seed: u32) -> Cell {
    let (x, y) = (u * fx as f32, v * fy as f32);
    let (i, j) = (x.floor() as i32, y.floor() as i32);
    let (mut near, mut second, mut id) = (f32::MAX, f32::MAX, 0.0);
    for dy in -1..=1 {
        for dx in -1..=1 {
            let (a, b) = ((i + dx).rem_euclid(fx.max(1)), (j + dy).rem_euclid(fy.max(1)));
            let sx = (i + dx) as f32 + 0.5 + (hash(a, b, seed) - 0.5) * jitter - x;
            let sy = (j + dy) as f32 + 0.5 + (hash(a, b, seed.wrapping_add(1)) - 0.5) * jitter - y;
            let d = sx.hypot(sy);
            if d < near {
                second = near;
                near = d;
                id = hash(a, b, seed.wrapping_add(2));
            } else if d < second {
                second = d;
            }
        }
    }
    Cell { near, edge: (second - near) * 0.5, id }
}
