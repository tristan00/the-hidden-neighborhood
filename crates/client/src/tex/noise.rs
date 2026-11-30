pub fn hash(x: i32, y: i32, seed: u32) -> f32 {
    let mut h = (x as u32).wrapping_mul(1597334677) ^ (y as u32).wrapping_mul(3812015801) ^ seed.wrapping_mul(2654435761);
    h = (h ^ (h >> 15)).wrapping_mul(2246822519);
    h = (h ^ (h >> 13)).wrapping_mul(3266489917);
    (h ^ (h >> 16)) as f32 / u32::MAX as f32
}

pub fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

pub fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

pub fn value(x: f32, y: f32, px: i32, py: i32, seed: u32) -> f32 {
    let (i, j) = (x.floor(), y.floor());
    let (fx, fy) = (x - i, y - j);
    let (ux, uy) = (fx * fx * (3.0 - 2.0 * fx), fy * fy * (3.0 - 2.0 * fy));
    let h = |dx: i32, dy: i32| hash((i as i32 + dx).rem_euclid(px), (j as i32 + dy).rem_euclid(py), seed);
    lerp(lerp(h(0, 0), h(1, 0), ux), lerp(h(0, 1), h(1, 1), ux), uy)
}

pub fn fbm(u: f32, v: f32, fx: i32, fy: i32, octaves: u32, seed: u32) -> f32 {
    let (mut s, mut a, mut n) = (0.0, 0.5, 0.0);
    for o in 0..octaves {
        let k = 1 << o;
        s += a * value(u * (fx * k) as f32, v * (fy * k) as f32, fx * k, fy * k, seed + o * 17);
        n += a;
        a *= 0.5;
    }
    s / n
}

pub struct Cell {
    pub near: f32,
    pub edge: f32,
    pub id: f32,
    pub off: [f32; 2],
}

pub fn cells(u: f32, v: f32, fx: i32, fy: i32, jitter: f32, seed: u32) -> Cell {
    let (x, y) = (u * fx as f32, v * fy as f32);
    let (i, j) = (x.floor() as i32, y.floor() as i32);
    let mut c = Cell { near: 9.0, edge: 9.0, id: 0.0, off: [0.0; 2] };
    for dy in -1..=1 {
        for dx in -1..=1 {
            let (a, b) = ((i + dx).rem_euclid(fx), (j + dy).rem_euclid(fy));
            let q = [(i + dx) as f32 + 0.5 + (hash(a, b, seed) - 0.5) * jitter - x, (j + dy) as f32 + 0.5 + (hash(a, b, seed + 1) - 0.5) * jitter - y];
            let d = q[0].hypot(q[1]);
            if d < c.near {
                c = Cell { near: d, edge: c.near, id: hash(a, b, seed + 2), off: q };
            } else {
                c.edge = c.edge.min(d);
            }
        }
    }
    c.edge -= c.near;
    c
}
