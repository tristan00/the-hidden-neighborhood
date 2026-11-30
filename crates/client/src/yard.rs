use std::f32::consts::TAU;

use bevy::prelude::*;

use crate::kit::Kit;
use crate::paint::{candy, shade};
use crate::props::{DARK, OAK, STEEL};
use crate::surface::Surface as S;

pub fn swings(k: &mut Kit, len: f32, wid: f32, h: f32) {
    let timber = candy(150, 108, 68);
    let (x0, x1) = (-len * 0.47, len * 0.1);
    for x in [x0, x1] {
        k.paint(timber, S::Timber, 0.1);
        for z in [-1.0f32, 1.0] {
            k.taper(Vec3::new(x, -0.05, z * wid * 0.42), Vec3::new(x, h, 0.0), 0.055, 0.055, 10);
        }
        k.paint(shade(timber, 0.9), S::Timber, 0.9);
        k.boxed(Vec3::new(x, h * 0.42, 0.0), Vec3::new(0.05, 0.09, wid * 0.5));
    }
    k.paint(timber, S::Timber, 0.9);
    k.rod(Vec3::new(x0 - 0.12, h, 0.0), Vec3::new(x1 + 0.1, h, 0.0), 0.06);
    for (i, seat) in [candy(36, 96, 170), candy(196, 52, 44)].into_iter().enumerate() {
        let x = x0 + (x1 - x0) * (0.3 + 0.42 * i as f32);
        k.paint(STEEL, S::Galvanised, 0.0);
        for s in [-0.2f32, 0.2] {
            let links = ((h - 0.5) / 0.07) as i32;
            for j in 0..links {
                let y = h - 0.05 - j as f32 * 0.07;
                k.turned(Vec3::new(x + s, y - 0.035, 0.0), if j % 2 == 0 { Vec3::new(0.018, 0.075, 0.006) } else { Vec3::new(0.006, 0.075, 0.018) }, Quat::IDENTITY);
            }
        }
        k.paint(seat, S::Plastic, 0.45);
        k.round(Vec3::new(x, 0.44, 0.0), Vec3::new(0.48, 0.035, 0.18), 0.015, Quat::IDENTITY);
    }
    let (px, pw, deck) = (len * 0.3, len * 0.28, h * 0.55);
    for x in [-1.0f32, 1.0] {
        for z in [-1.0f32, 1.0] {
            k.paint(timber, S::Timber, 0.1);
            k.boxed(Vec3::new(px + x * pw * 0.5, h * 0.55, z * wid * 0.34), Vec3::new(0.09, h * 1.1, 0.09));
        }
    }
    k.paint(shade(timber, 1.05), S::Timber, 0.9);
    for i in 0..6 {
        k.boxed(Vec3::new(px, deck, (i as f32 - 2.5) * wid * 0.115), Vec3::new(pw + 0.1, 0.035, wid * 0.11));
    }
    k.boxed(Vec3::new(px, deck + 0.45, -wid * 0.34), Vec3::new(pw, 0.08, 0.04));
    k.boxed(Vec3::new(px + pw * 0.5, deck + 0.45, 0.0), Vec3::new(0.04, 0.08, wid * 0.68));
    for i in 0..5 {
        k.boxed(Vec3::new(px + pw * 0.5, deck + 0.24, (i as f32 - 2.0) * wid * 0.14), Vec3::new(0.025, 0.42, 0.05));
    }
    let eave = h * 1.1;
    k.paint(candy(44, 120, 74), S::Fabric, 0.0);
    for s in [-1.0f32, 1.0] {
        k.turned(Vec3::new(px, eave + 0.17, s * wid * 0.2), Vec3::new(pw + 0.34, 0.025, wid * 0.52), Quat::from_rotation_x(s * 0.7));
    }
    k.paint(timber, S::Timber, 0.1);
    for i in 0..4 {
        k.boxed(Vec3::new(px + pw * 0.5 + 0.06, deck * (i as f32 + 0.6) / 4.0, 0.0), Vec3::new(0.05, 0.04, wid * 0.4));
    }
    let yellow = candy(236, 184, 40);
    k.paint(yellow, S::Plastic, 0.35);
    let end = wid * 0.5 + 0.75;
    let pts: Vec<Vec3> = (0..=8).map(|i| { let t = i as f32 / 8.0; Vec3::new(px, deck + 0.02 - (deck - 0.16) * (t * t * (3.0 - 2.0 * t)), wid * 0.34 + (end - wid * 0.34) * t) }).collect();
    for p in pts.windows(2) {
        let (mid, d) = ((p[0] + p[1]) * 0.5, p[1] - p[0]);
        let tilt = Quat::from_rotation_x((-d.y).atan2(d.z));
        k.turned(mid, Vec3::new(0.42, 0.03, d.length() + 0.02), tilt);
        for x in [-0.22, 0.22] {
            k.turned(mid + Vec3::new(x, 0.07, 0.0), Vec3::new(0.035, 0.15, d.length() + 0.02), tilt);
        }
    }
}

pub fn trampoline(k: &mut Kit, r: f32, h: f32) {
    k.paint(STEEL, S::Galvanised, 0.0);
    k.ring(Vec3::Y * h, r * 0.97, 0.026, Vec3::Y);
    for i in 0..4 {
        let a = i as f32 * TAU / 4.0 + 0.5;
        let spread = 0.36;
        let p = |a: f32, y: f32| Vec3::new(a.cos() * r * 0.97, y, a.sin() * r * 0.97);
        k.tube(&[p(a - spread, h), p(a - spread, 0.06), p(a - spread * 0.9, 0.025), p(a + spread * 0.9, 0.025), p(a + spread, 0.06), p(a + spread, h)], 0.022, 8);
        for s in [-spread, spread] {
            k.paint(DARK, S::Plastic, 0.5);
            k.tube(&[p(a + s, h - 0.25) * Vec3::new(1.03, 1.0, 1.03), p(a + s, h + 1.6) * Vec3::new(1.03, 1.0, 1.03)], 0.028, 8);
            k.paint(STEEL, S::Galvanised, 0.0);
        }
    }
    let n = 40;
    let p = |a: f32, r: f32, y: f32| Vec3::new(a.cos() * r, y, a.sin() * r);
    for i in 0..n {
        let (a, b) = (i as f32 / n as f32 * TAU, (i + 1) as f32 / n as f32 * TAU);
        k.paint(candy(28, 74, 140), S::Fabric, 0.0);
        let up = k.q * Vec3::Y;
        let q = [p(a, r, h + 0.03), p(b, r, h + 0.03), p(b, r * 0.8, h + 0.02), p(a, r * 0.8, h + 0.02)].map(|v| k.p(v));
        k.g.quad(q[0], q[1], q[2], q[3], up);
        k.g.quad(q[0], q[1], q[2], q[3], -up);
        let out = k.q * p((a + b) * 0.5, 1.0, 0.0);
        let e = [p(a, r, h + 0.03), p(b, r, h + 0.03), p(b, r, h - 0.06), p(a, r, h - 0.06)].map(|v| k.p(v));
        k.g.quad(e[0], e[1], e[2], e[3], out);
        k.paint(candy(16, 17, 18), S::Fabric, 0.0);
        let m = [p(a, r * 0.81, h), p(b, r * 0.81, h), Vec3::Y * (h - 0.03)].map(|v| k.p(v));
        k.g.tri(m[0], m[1], m[2], up);
        k.g.tri(m[0], m[1], m[2], -up);
    }
    k.paint(candy(240, 240, 236), S::Fabric, 0.0);
    k.turn(Vec3::Y * (h - 0.016), Vec3::Y, &[(0.3, 0.0), (0.0, 0.002)], 24);
    k.paint(DARK, S::Plastic, 0.5);
    k.ring(Vec3::Y * (h + 1.58), r, 0.014, Vec3::Y);
    for i in 0..40 {
        let a = i as f32 * TAU / 40.0;
        k.paint(candy(26, 28, 30), S::Fabric, 0.0);
        k.tube(&[p(a, r * 0.98, h + 0.03), p(a, r * 0.995, h + 1.58)], 0.0035, 3);
    }
    for j in 1..8 {
        k.ring(Vec3::Y * (h + j as f32 * 0.19), r * 0.988, 0.003, Vec3::Y);
    }
    k.paint(STEEL, S::Galvanised, 0.0);
    let a = 0.0f32;
    for s in [-0.16, 0.16] {
        k.rod(p(a, r + 0.32, 0.0) + Vec3::Z * s, p(a, r, h) + Vec3::Z * s, 0.014);
    }
    for i in 1..4 {
        let t = i as f32 / 4.0;
        k.boxed(p(a, r + 0.32 * (1.0 - t), h * t), Vec3::new(0.08, 0.02, 0.34));
    }
}

pub fn tub(k: &mut Kit, r: f32, h: f32) {
    let n = 32;
    for i in 0..n {
        let a = i as f32 * TAU / n as f32;
        k.paint(shade(candy(128, 84, 56), 0.9 + 0.12 * ((i * 7 % 5) as f32 / 5.0)), S::Timber, 0.1);
        k.turned(Vec3::new(a.cos() * (r - 0.02), (h - 0.06) * 0.5, a.sin() * (r - 0.02)), Vec3::new(0.035, h - 0.06, TAU * r / n as f32 * 0.97), Quat::from_rotation_y(-a));
    }
    k.paint(candy(206, 208, 206), S::Paint, 0.25);
    k.turn(Vec3::Y * (h - 0.08), Vec3::Y, &[(r, 0.0), (r + 0.03, 0.02), (r + 0.03, 0.06), (r, 0.085), (r * 0.88, 0.085), (r * 0.84, 0.06), (r * 0.82, 0.0), (r * 0.8, -0.1)], 36);
    k.paint(STEEL, S::Chrome, 0.3);
    for y in [0.18, h * 0.7] {
        k.ring(Vec3::Y * y, r + 0.002, 0.012, Vec3::Y);
    }
    k.paint(DARK, S::Plastic, 0.4);
    for i in 0..5 {
        let a = i as f32 * TAU / 5.0 + 0.3;
        k.round(Vec3::new(a.cos() * r * 0.84, h - 0.015, a.sin() * r * 0.84), Vec3::new(0.12, 0.06, 0.22), 0.025, Quat::from_rotation_y(-a));
    }
    k.paint(OAK, S::Timber, 0.9);
    for (j, y) in [0.16, 0.34].into_iter().enumerate() {
        let d = r + 0.34 - j as f32 * 0.2;
        k.boxed(Vec3::new(0.0, y, d), Vec3::new(0.7, 0.035, 0.26));
        for x in [-0.32, 0.32] {
            k.boxed(Vec3::new(x, y * 0.5, d), Vec3::new(0.04, y, 0.24));
        }
    }
}

pub fn woodpile(k: &mut Kit, len: f32, wid: f32, h: f32, seed: u32) {
    let d = 0.17;
    let rows = (h / (d * 0.87)).floor().max(1.0) as i32;
    let cols = (len / d).floor().max(1.0) as i32;
    for row in 0..rows {
        for col in 0..cols - row % 2 {
            let hash = sim::map::vary(row as f32, col as f32, seed);
            let u = (hash % 100) as f32 / 100.0;
            let r = d * (0.42 + 0.08 * u);
            let x = -len * 0.5 + d * (col as f32 + 0.5 + 0.5 * (row % 2) as f32);
            let y = d * 0.5 + row as f32 * d * 0.87;
            let z = wid * 0.5 - 0.03 * ((hash >> 8) % 3) as f32;
            k.paint(shade(candy(104, 80, 60), 0.75 + 0.4 * u), S::Bark, [0.1, 0.3, 0.5][(hash >> 5) as usize % 3]);
            k.taper(Vec3::new(x, y, -z), Vec3::new(x, y, z), r, r * 0.97, 9);
            k.paint(shade(candy(206, 168, 116), 0.85 + 0.25 * u), S::Plain, 0.0);
            for s in [-1.0f32, 1.0] {
                k.turn(Vec3::new(x, y, s * (z + 0.001)), Vec3::Z * s, &[(r * 0.9, 0.0), (0.0, 0.004)], 9);
            }
            k.paint(shade(candy(160, 118, 76), 0.9), S::Plain, 0.0);
            for s in [-1.0f32, 1.0] {
                k.turn(Vec3::new(x, y, s * (z + 0.004)), Vec3::Z * s, &[(r * 0.34, 0.0), (0.0, 0.002)], 7);
            }
        }
    }
}

pub struct Porch {
    pub len: f32,
    pub wid: f32,
    pub deck: f32,
    pub top: f32,
    pub door: f32,
    pub trim: Color,
    pub roof: (Color, S, f32),
}

pub fn porch(k: &mut Kit, p: &Porch) {
    let &Porch { len, wid, deck, top, door, trim, roof } = p;
    let n = (len / 0.12) as i32;
    for i in 0..n {
        k.paint(shade(candy(140, 136, 128), 0.94 + 0.06 * ((i * 5 % 3) as f32)), S::Timber, 0.1);
        k.boxed(Vec3::new(-len * 0.5 + len * (i as f32 + 0.5) / n as f32, deck - 0.018, 0.0), Vec3::new(len / n as f32 * 0.95, 0.036, wid + 0.06));
    }
    k.paint(trim, S::Paint, 0.5);
    k.boxed(Vec3::new(0.0, deck - 0.11, wid * 0.5), Vec3::new(len, 0.15, 0.035));
    k.paint(candy(96, 92, 86), S::Brick, 0.2);
    for x in [-0.44f32, 0.0, 0.44] {
        k.boxed(Vec3::new(x * len, (deck - 0.18) * 0.5, wid * 0.42), Vec3::new(0.36, deck - 0.18, 0.36));
    }
    k.paint(shade(trim, 0.6), S::Timber, 0.1);
    let m = (len / 0.09) as i32;
    for i in 0..m {
        k.slab(Vec3::new(len * ((i as f32 + 0.5) / m as f32 - 0.5), (deck - 0.18) * 0.5, wid * 0.46), Vec3::new(0.06, deck - 0.18, 0.02));
    }
    let m = (wid / 0.09) as i32;
    for (s, i) in [-1.0f32, 1.0].into_iter().flat_map(|s| (0..m).map(move |i| (s, i))) {
        k.slab(Vec3::new(s * len * 0.48, (deck - 0.18) * 0.5, wid * ((i as f32 + 0.5) / m as f32 - 0.5)), Vec3::new(0.02, deck - 0.18, 0.06));
    }
    k.paint(trim, S::Paint, 0.5);
    for s in [-1.0f32, 1.0] {
        k.boxed(Vec3::new(s * len * 0.5, deck - 0.11, 0.0), Vec3::new(0.035, 0.15, wid));
    }
    k.boxed(Vec3::new(0.0, deck - 0.11, -wid * 0.5), Vec3::new(len, 0.15, 0.035));
    for (out, h) in sim::map::porch_steps(deck) {
        k.paint(candy(150, 146, 138), S::Timber, 0.9);
        k.boxed(Vec3::new(door, h - 0.018, wid * 0.5 + out), Vec3::new(1.4, 0.036, 0.31));
        k.paint(trim, S::Paint, 0.5);
        for s in [-0.69f32, 0.69] {
            k.slab(Vec3::new(door + s, (h - 0.036) * 0.5, wid * 0.5 + out), Vec3::new(0.03, h - 0.036, 0.28));
        }
        k.boxed(Vec3::new(door, (h - 0.036) * 0.5, wid * 0.5 + out + 0.12), Vec3::new(1.36, h - 0.036, 0.024));
    }
    k.paint(trim, S::Paint, 0.5);
    for x in [-0.47f32, 0.47] {
        let c = Vec3::new(x * len, 0.0, wid * 0.44);
        k.boxed(c + Vec3::Y * (deck + 0.12), Vec3::new(0.2, 0.24, 0.2));
        k.turn(c + Vec3::Y * (deck + 0.24), Vec3::Y, &[(0.085, 0.0), (0.075, 0.1), (0.066, top - deck - 0.5), (0.09, top - deck - 0.44), (0.09, top - deck - 0.4)], 16);
        k.boxed(c + Vec3::Y * (top - 0.1), Vec3::new(0.2, 0.08, 0.2));
        let (a, b) = if x < 0.0 { (x * len + 0.09, door - 0.75) } else { (door + 0.75, x * len - 0.09) };
        if b - a > 0.3 {
            crate::props::rail(k, Vec3::new(a, deck, wid * 0.44), Vec3::new(b, deck, wid * 0.44), 0.85, trim);
        }
        k.paint(trim, S::Paint, 0.5);
    }
    k.boxed(Vec3::new(0.0, top + 0.05, wid * 0.44), Vec3::new(len + 0.1, 0.22, 0.2));
    for x in [-0.5f32, 0.5] {
        k.boxed(Vec3::new(x * len, top + 0.05, 0.0), Vec3::new(0.14, 0.22, wid * 0.9));
    }
    k.paint(shade(trim, 0.95), S::Boards, 0.0);
    k.boxed(Vec3::new(0.0, top + 0.15, 0.05), Vec3::new(len + 0.2, 0.03, wid + 0.3));
    let rise = (wid * 0.2).min(0.45);
    k.paint(roof.0, roof.1, roof.2);
    let tilt = rise.atan2(wid);
    k.turned(Vec3::new(0.0, top + 0.2 + rise * 0.5, 0.06), Vec3::new(len + 0.36, 0.04, wid.hypot(rise) + 0.36), Quat::from_rotation_x(tilt));
    k.paint(trim, S::Paint, 0.5);
    for s in [-1.0f32, 1.0] {
        let x = s * (len * 0.5 + 0.1);
        let (a, b, c) = (k.p(Vec3::new(x, top + 0.14, wid * 0.5 + 0.18)), k.p(Vec3::new(x, top + 0.14, -wid * 0.5)), k.p(Vec3::new(x, top + 0.18 + rise, -wid * 0.5)));
        let out = k.q * (Vec3::X * s);
        k.g.tri(a, b, c, out);
    }
}

pub fn over_ladder(k: &mut Kit, h: f32) {
    k.paint(STEEL, S::Chrome, 0.2);
    for x in [-0.22, 0.22] {
        k.tube(&[Vec3::new(x, 0.0, 0.5), Vec3::new(x, h + 0.1, 0.12), Vec3::new(x, h + 0.5, 0.06), Vec3::new(x, h + 0.5, -0.1), Vec3::new(x, 0.15, -0.3)], 0.02, 8);
    }
    for i in 1..5 {
        let t = i as f32 / 5.0;
        k.boxed(Vec3::new(0.0, (h + 0.1) * t, 0.5 - 0.38 * t), Vec3::new(0.46, 0.03, 0.09));
    }
}

pub fn ladder(k: &mut Kit, at: Vec3, yaw: f32) {
    let q = k.q;
    let origin = k.at;
    k.at = k.p(at);
    k.q = q * Quat::from_rotation_y(yaw);
    k.paint(STEEL, S::Chrome, 0.15);
    for x in [-0.24, 0.24] {
        k.tube(&[Vec3::new(x, 0.0, 0.34), Vec3::new(x, 0.55, 0.3), Vec3::new(x, 0.68, 0.18), Vec3::new(x, 0.68, 0.0), Vec3::new(x, 0.55, -0.16), Vec3::new(x, -0.1, -0.2)], 0.02, 10);
    }
    for y in [0.2, -0.02] {
        k.boxed(Vec3::new(0.0, y, -0.19), Vec3::new(0.48, 0.03, 0.08));
    }
    (k.q, k.at) = (q, origin);
}
