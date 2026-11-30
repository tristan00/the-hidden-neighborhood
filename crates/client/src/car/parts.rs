use std::f32::consts::{PI, TAU};

use bevy::prelude::*;

use super::hull::Detail;
use crate::kit::{rounded, Kit};
use crate::paint::candy;
use crate::props::DARK;
use crate::surface::Surface as S;

pub fn pod(k: &mut Kit, c: Vec3, r: Vec3, q: Quat, square: f32, (rings, sides): (usize, usize)) {
    let pow = |v: f32, e: f32| v.signum() * v.abs().powf(e);
    let e = 2.0 / square;
    let ids: Vec<Vec<u32>> = (0..=rings).map(|i| {
        let a = PI * i as f32 / rings as f32;
        (0..sides).map(|j| {
            let b = TAU * j as f32 / sides as f32;
            let v = Vec3::new(pow(a.sin(), e) * pow(b.cos(), e), pow(a.cos(), e), pow(a.sin(), e) * pow(b.sin(), e));
            let n = Vec3::new(pow(a.sin(), 2.0 - e) * pow(b.cos(), 2.0 - e), pow(a.cos(), 2.0 - e), pow(a.sin(), 2.0 - e) * pow(b.sin(), 2.0 - e)) / r;
            let (p, n) = (k.p(c + q * (v * r)), k.q * (q * n.normalize_or(Vec3::Y)));
            k.g.point(p, n)
        }).collect()
    }).collect();
    for i in 0..rings {
        for j in 0..sides {
            let l = (j + 1) % sides;
            k.g.quad_ids([ids[i][j], ids[i][l], ids[i + 1][l], ids[i + 1][j]]);
        }
    }
}

const ALLOY: Color = Color::srgb(0.6, 0.61, 0.625);

pub fn wheel(k: &mut Kit, c: Vec3, side: f32, r: f32, wide: f32, design: u8, shade: u32, detail: Detail) {
    let axis = Vec3::Z * side;
    let at = |y: f32| c + axis * y;
    let rr = r * if design == 3 { 0.64 } else { 0.7 };
    let bright = if design == 3 { candy(104, 107, 111) } else { [ALLOY, candy(112, 115, 119), candy(70, 72, 75), ALLOY][shade as usize % 4] };
    let deep = if shade % 4 == 3 { candy(34, 35, 37) } else { bright };
    k.paint(candy(17, 17, 18), S::Rubber, 0.0);
    if detail == Detail::Low {
        k.turn(at(-wide), axis, &[(r, 0.0), (r, wide), (rr, wide + 0.001)], 8);
        k.paint(bright, S::Plain, 0.0);
        k.turn(c, axis, &[(rr, 0.002), (0.0, -0.032)], 8);
        return;
    }
    let full = detail == Detail::Full;
    let sides = if full { 32 } else { 12 };
    let wall = r - rr;
    if full {
        let mut tread = vec![(rr, 0.004 - wide), (r - 0.018, 0.004 - wide), (r, 0.03 - wide)];
        for y in [-0.66 * wide, -0.34 * wide] {
            tread.extend([(r, y - 0.006), (r - 0.007, y), (r, y + 0.006)]);
        }
        tread.extend([(r, -0.03), (r - 0.018, -0.004), (r - wall * 0.45, 0.005), (rr + wall * 0.28, 0.003), (rr + 0.006, -0.006)]);
        k.turn(c, axis, &tread, sides);
        k.paint(candy(10, 10, 11), S::Plain, 0.0);
        for i in 0..32 {
            let a = i as f32 / 32.0 * TAU;
            let u = Vec3::new(a.cos(), a.sin(), 0.0);
            let t = Vec3::new(-a.sin(), a.cos(), 0.0) * 0.004;
            let (p, q) = (c + u * (r + 0.001) - axis * 0.032, c + u * (r - 0.016) + axis * -0.001);
            let out = k.q * (u + axis);
            let [a, b, d, e] = [p - t, p + t, q + t, q - t].map(|v| k.p(v));
            k.g.quad(a, b, d, e, out);
        }
    } else {
        k.turn(c, axis, &[(r - 0.02, 0.0 - wide), (r, 0.03 - wide), (r, -0.03), (r - 0.018, -0.004), (rr + 0.006, -0.006)], sides);
    }
    k.paint(candy(22, 23, 24), S::Plain, 0.0);
    k.turn(at(-wide * 0.72), axis, &[(rr, 0.0), (0.0, 0.002)], sides);
    if design == 3 {
        k.turn(c, axis, &[(rr + 0.006, -0.006), (rr - 0.012, -0.012), (rr - 0.02, -0.02)], sides);
        k.paint(bright, S::Paint, 0.3);
        k.turn(c, axis, &[(rr - 0.006, -0.02), (rr - 0.012, -0.008), (rr * 0.8, 0.004), (rr * 0.45, 0.006), (rr * 0.24, 0.0), (0.0, 0.0)], sides);
        k.paint(candy(16, 16, 17), S::Plain, 0.0);
        for i in 0..if full { 9 } else { 0 } {
            let a = (i as f32 + 0.5) / 9.0 * TAU;
            pod(k, at(0.004) + Vec3::new(a.cos(), a.sin(), 0.0) * rr * 0.72, Vec3::new(rr * 0.17, rr * 0.07, 0.004), Quat::from_rotation_z(a), 2.6, (4, 8));
        }
        pod(k, at(0.002), Vec3::new(rr * 0.15, rr * 0.15, 0.005), Quat::IDENTITY, 2.0, (4, 10));
        return;
    }
    k.paint(bright, S::Chrome, 0.36);
    let rim = [(rr + 0.007, -0.003), (rr - 0.004, -0.0035), (rr - 0.012, -0.012), (rr - 0.02, -0.05), (rr - 0.024, -0.14)];
    k.turn(c, axis, &rim[if full { 0 } else { 2 }..], sides);
    if full {
        k.paint(candy(112, 110, 108), S::Chrome, 0.45);
        k.turn(at(-0.085), axis, &[(rr * 0.8, -0.02), (rr * 0.8, 0.0), (rr * 0.45, 0.001)], 20);
        k.paint(candy(60, 61, 63), S::Plastic, 0.5);
        k.turn(at(-0.085), axis, &[(rr * 0.45, 0.0), (rr * 0.4, 0.02), (0.0, 0.022)], 10);
        k.round(at(-0.08) + Vec3::new(rr * 0.6, rr * 0.22, 0.0), Vec3::new(rr * 0.28, rr * 0.5, 0.07), 0.015, Quat::IDENTITY);
    }
    let (n, width, twist, pair): (usize, f32, f32, f32) = match design {
        0 => (10, 0.085, 0.0, 0.16),
        1 => (10, 0.1, 0.0, 0.0),
        2 => (5, 0.24, 0.0, 0.0),
        4 => (9, 0.13, 0.42, 0.0),
        5 => (6, 0.2, 0.0, 0.0),
        _ => (14, 0.07, 0.0, 0.12),
    };
    let steps = if full { 3 } else { 1 };
    for i in 0..n {
        let lean = if pair > 0.0 { pair * (i % 2) as f32 * 2.0 - pair } else { 0.0 };
        let base = 0.31 + if pair > 0.0 { (i / 2 * 2) as f32 } else { i as f32 } / n as f32 * TAU + lean;
        let station = |t: f32| {
            let a = base + twist * t * t - 0.35 * lean * (1.0 - t);
            let (u, v) = (Vec3::new(a.cos(), a.sin(), 0.0), Vec3::new(-a.sin(), a.cos(), 0.0));
            let half = rr * width * 0.5 * if width >= 0.2 { 0.85 + 0.7 * (t - 0.45).abs() } else { 1.15 - 0.2 * t };
            let z = -0.01 - 0.026 * (1.0 - t).powi(2);
            [(-half, z - 0.034), (-half, z - 0.007), (-half * 0.72, z), (half * 0.72, z), (half, z - 0.007), (half, z - 0.034)].map(|(h, z)| c + u * rr * (0.16 + 0.81 * t) + v * h + axis * z)
        };
        for s in 0..steps {
            let (a, b) = (station(s as f32 / steps as f32), station((s + 1) as f32 / steps as f32));
            let mid = (a[2] + a[3] + b[2] + b[3]) * 0.25 - axis * 0.02;
            for e in if full { 0..5 } else { 1..4 } {
                k.paint(if e == 2 { bright } else { deep }, if shade % 4 == 2 { S::Paint } else { S::Chrome }, if e == 2 { 0.3 } else { 0.42 });
                let out = k.q * ((a[e] + a[e + 1] + b[e] + b[e + 1]) * 0.25 - mid);
                let [p0, p1, p2, p3] = [a[e], a[e + 1], b[e + 1], b[e]].map(|v| k.p(v));
                k.g.quad(p0, p1, p2, p3, out);
            }
        }
    }
    k.paint(deep, S::Chrome, 0.4);
    k.turn(at(-0.06), axis, &[(rr * 0.27, 0.0), (rr * 0.27, 0.024), (rr * 0.22, 0.03), (rr * 0.15, 0.03), (rr * 0.14, 0.038)], if full { 16 } else { 8 });
    if full {
        k.paint(DARK, S::Plastic, 0.35);
        k.turn(at(-0.06), axis, &[(rr * 0.14, 0.036), (rr * 0.12, 0.042), (0.0, 0.042)], 12);
        k.paint(candy(120, 122, 124), S::Chrome, 0.35);
        for i in 0..5 {
            let a = i as f32 / 5.0 * TAU + 0.31 + PI / 5.0;
            k.turn(at(-0.036) + Vec3::new(a.cos(), a.sin(), 0.0) * rr * 0.21, axis, &[(0.011, 0.0), (0.01, 0.012), (0.0, 0.013)], 6);
        }
    }
}

const GLYPHS: [&str; 36] = [
    "103041453616050110", "052620", "0516364544010040", "05163645443313 334241301001", "30360242", "460603334241301001", "4536160501103041423303", "064610", "133342413010010213 1304051636454433", "0110304145361605041343",
    "002640 1232", "000636454433 033342413000", "4536160501103041", "00062645412000", "46060040 0333", "460600 0333", "45361605011030414323", "0006 4046 0343", "2026", "4641301001", "0006 4602 1340", "060040", "0006234640", "00064046",
    "103041453616050110", "00063645443303", "103041453616050110 2240", "00063645443303 2340", "453616050413334241301001", "0646 2026", "060110304146", "062046", "0610243046", "0046 0640", "062346 2320", "06460040",
];

pub fn letters(k: &mut Kit, c: Vec3, text: &str, high: f32, ink: Color) {
    let (u, pitch, half) = (high / 6.0, high * 0.82, high * 0.062);
    let mut x = -(text.chars().map(|c| if c.is_ascii_alphanumeric() { pitch } else { pitch * 0.6 }).sum::<f32>()) * 0.5;
    k.paint(ink, S::Plastic, 0.5);
    for ch in text.chars() {
        let Some(g) = ch.to_digit(36) else {
            if ch == '-' {
                k.slab(c + Vec3::new(x + pitch * 0.3, 0.0, 0.0), Vec3::new(high * 0.2, half * 2.0, 0.0012));
            }
            x += pitch * 0.6;
            continue;
        };
        let x0 = x + (pitch - 4.0 * u * 0.95) * 0.5;
        for line in GLYPHS[g as usize].split(' ') {
            let pts: Vec<Vec3> = line.as_bytes().chunks(2).map(|b| c + Vec3::new(x0 + (b[0] - b'0') as f32 * u * 0.95, (b[1] - b'0') as f32 * u - high * 0.5, 0.003)).collect();
            for w in pts.windows(2) {
                let d = (w[1] - w[0]).normalize_or(Vec3::X) * half;
                let n = Vec3::new(-d.y, d.x, 0.0);
                let out = k.q * Vec3::Z;
                let [a, b, e, f] = [w[0] - d + n, w[1] + d + n, w[1] + d - n, w[0] - d - n].map(|v| k.p(v));
                k.g.quad(a, b, e, f, out);
            }
        }
        x += pitch;
    }
}

pub fn plate(k: &mut Kit, c: Vec3, n: Vec3, size: Vec2, ground: Color, bands: [Option<Color>; 2], text: &str, ink: Color) {
    let across = Vec3::Y.cross(n).normalize_or(Vec3::Z);
    let q = Quat::from_mat3(&Mat3::from_cols(across, n.cross(across), n));
    k.within(c, q, |k| {
        k.paint(candy(20, 20, 21), S::Plastic, 0.6);
        k.plate(Vec3::Z * -0.004, &rounded(size.x + 0.016, size.y + 0.016, 0.012), 0.012);
        k.paint(ground, S::Plastic, 0.4);
        k.plate(Vec3::ZERO, &rounded(size.x, size.y, 0.008), 0.008);
        let face = 0.0046;
        let mut shift = 0.0;
        for (s, band) in [-1.0f32, 1.0].into_iter().zip(bands) {
            let Some(col) = band else { continue };
            k.paint(col, S::Plastic, 0.4);
            k.slab(Vec3::new(s * (size.x * 0.5 - 0.024), 0.0, face - 0.0004), Vec3::new(0.04, size.y - 0.008, 0.0012));
            shift -= s * 0.022;
        }
        let wide = text.chars().map(|c| if c.is_ascii_alphanumeric() { 0.82 } else { 0.49 }).sum::<f32>();
        let room = size.x - 0.05 - bands.iter().flatten().count() as f32 * 0.05;
        letters(k, Vec3::new(shift, 0.0, face), text, (size.y * 0.66).min(room / wide), ink);
    });
}

pub fn seat(k: &mut Kit, c: Vec3, wide: f32, tall: f32, cloth: Color, bench: bool) {
    let grid = (5, 10);
    k.paint(cloth, S::Fabric, 0.0);
    pod(k, c, Vec3::new(0.27, 0.085, wide * 0.5), Quat::from_rotation_z(0.12), 4.0, grid);
    let lean = Quat::from_rotation_z(0.32);
    let back = c + Vec3::new(-0.3, 0.33 * tall, 0.0);
    pod(k, back, Vec3::new(0.075, 0.34 * tall, wide * 0.5), lean, 4.0, grid);
    if !bench {
        for s in [-1.0, 1.0] {
            pod(k, back + Vec3::new(0.06, -0.04, s * wide * 0.42), Vec3::new(0.07, 0.24, wide * 0.1), lean, 3.0, (5, 8));
        }
    }
    let head = back + Vec3::new(-0.14, 0.43 * tall, 0.0);
    pod(k, head, Vec3::new(0.05, 0.1, wide.min(0.5) * 0.26), lean, 3.2, grid);
    k.paint(candy(120, 122, 124), S::Chrome, 0.3);
    for s in [-0.06, 0.06] {
        k.taper(head + Vec3::Z * s, back + Vec3::new(-0.1, 0.3 * tall, s), 0.006, 0.006, 4);
    }
}
