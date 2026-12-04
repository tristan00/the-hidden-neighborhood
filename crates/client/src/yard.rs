use std::f32::consts::TAU;

use bevy::prelude::*;

use crate::kit::Kit;
use crate::paint::{candy, shade};
use crate::props::{DARK, OAK, STEEL};
use crate::surface::Surface as S;

fn v(x: f32, y: f32, z: f32) -> Vec3 {
    Vec3::new(x, y, z)
}

pub fn swings(k: &mut Kit, len: f32, wid: f32, h: f32) {
    let timber = candy(150, 108, 68);
    let (x0, x1) = (-len * 0.47, len * 0.1);
    for x in [x0, x1] {
        k.paint(timber, S::Timber, 0.1).taper(v(x, -0.05, -wid * 0.42), v(x, h, 0.0), 0.055, 0.055, 10).taper(v(x, -0.05, wid * 0.42), v(x, h, 0.0), 0.055, 0.055, 10)
            .paint(shade(timber, 0.9), S::Timber, 0.9).boxed(v(x, h * 0.42, 0.0), v(0.05, 0.09, wid * 0.5));
    }
    k.paint(timber, S::Timber, 0.9).rod(v(x0 - 0.12, h, 0.0), v(x1 + 0.1, h, 0.0), 0.06);
    for (i, seat) in [candy(36, 96, 170), candy(196, 52, 44)].into_iter().enumerate() {
        let x = x0 + (x1 - x0) * (0.3 + 0.42 * i as f32);
        k.paint(STEEL, S::Galvanised, 0.0);
        for s in [-0.2f32, 0.2] {
            for j in 0..((h - 0.5) / 0.07) as i32 {
                k.boxed(v(x + s, h - 0.085 - j as f32 * 0.07, 0.0), if j % 2 == 0 { v(0.018, 0.075, 0.006) } else { v(0.006, 0.075, 0.018) });
            }
        }
        k.paint(seat, S::Plastic, 0.45).round(v(x, 0.44, 0.0), v(0.48, 0.035, 0.18), 0.015, Quat::IDENTITY);
    }
    let (px, pw, deck, eave) = (len * 0.3, len * 0.28, h * 0.55, h * 1.1);
    k.paint(timber, S::Timber, 0.1);
    for x in [-1.0f32, 1.0] {
        for z in [-1.0f32, 1.0] {
            k.boxed(v(px + x * pw * 0.5, h * 0.55, z * wid * 0.34), v(0.09, h * 1.1, 0.09));
        }
    }
    k.paint(shade(timber, 1.05), S::Timber, 0.9)
        .slat_run(v(px, deck, -2.5 * wid * 0.115), Vec3::Z * (wid * 0.115), 6, v(pw + 0.1, 0.035, wid * 0.11), 0.0, Quat::IDENTITY, |_, _| {})
        .boxes(&[(v(px, deck + 0.45, -wid * 0.34), v(pw, 0.08, 0.04)), (v(px + pw * 0.5, deck + 0.45, 0.0), v(0.04, 0.08, wid * 0.68))])
        .slat_run(v(px + pw * 0.5, deck + 0.24, -2.0 * wid * 0.14), Vec3::Z * (wid * 0.14), 5, v(0.025, 0.42, 0.05), 0.0, Quat::IDENTITY, |_, _| {})
        .paint(candy(44, 120, 74), S::Fabric, 0.0);
    for s in [-1.0f32, 1.0] {
        k.turned(v(px, eave + 0.17, s * wid * 0.2), v(pw + 0.34, 0.025, wid * 0.52), Quat::from_rotation_x(s * 0.7));
    }
    k.paint(timber, S::Timber, 0.1).slat_run(v(px + pw * 0.5 + 0.06, deck * 0.15, 0.0), Vec3::Y * (deck * 0.25), 4, v(0.05, 0.04, wid * 0.4), 0.0, Quat::IDENTITY, |_, _| {})
        .paint(candy(236, 184, 40), S::Plastic, 0.35);
    let end = wid * 0.5 + 0.75;
    let pts: Vec<Vec3> = (0..=8).map(|i| { let t = i as f32 / 8.0; v(px, deck + 0.02 - (deck - 0.16) * (t * t * (3.0 - 2.0 * t)), wid * 0.34 + (end - wid * 0.34) * t) }).collect();
    for p in pts.windows(2) {
        let (mid, d) = ((p[0] + p[1]) * 0.5, p[1] - p[0]);
        let tilt = Quat::from_rotation_x((-d.y).atan2(d.z));
        k.turned(mid, v(0.42, 0.03, d.length() + 0.02), tilt)
            .turned(mid + v(-0.22, 0.07, 0.0), v(0.035, 0.15, d.length() + 0.02), tilt)
            .turned(mid + v(0.22, 0.07, 0.0), v(0.035, 0.15, d.length() + 0.02), tilt);
    }
}

pub fn trampoline(k: &mut Kit, r: f32, h: f32) {
    let p = |a: f32, rr: f32, y: f32| v(a.cos() * rr, y, a.sin() * rr);
    k.paint(STEEL, S::Galvanised, 0.0).ring(Vec3::Y * h, r * 0.97, 0.026, Vec3::Y);
    for i in 0..4 {
        let (a, spread) = (i as f32 * TAU / 4.0 + 0.5, 0.36);
        k.tube(&[p(a - spread, r * 0.97, h), p(a - spread, r * 0.97, 0.06), p(a - spread * 0.9, r * 0.97, 0.025), p(a + spread * 0.9, r * 0.97, 0.025), p(a + spread, r * 0.97, 0.06), p(a + spread, r * 0.97, h)], 0.022, 8);
        for s in [-spread, spread] {
            k.paint(DARK, S::Plastic, 0.5).tube(&[p(a + s, r * 0.999, h - 0.25), p(a + s, r * 0.999, h + 1.6)], 0.028, 8).paint(STEEL, S::Galvanised, 0.0);
        }
    }
    let up = k.q * Vec3::Y;
    for i in 0..40 {
        let (a, b) = (i as f32 / 40.0 * TAU, (i + 1) as f32 / 40.0 * TAU);
        let q = [p(a, r, h + 0.03), p(b, r, h + 0.03), p(b, r * 0.8, h + 0.02), p(a, r * 0.8, h + 0.02)].map(|w| k.p(w));
        let e = [p(a, r, h + 0.03), p(b, r, h + 0.03), p(b, r, h - 0.06), p(a, r, h - 0.06)].map(|w| k.p(w));
        let m = [p(a, r * 0.81, h), p(b, r * 0.81, h), Vec3::Y * (h - 0.03)].map(|w| k.p(w));
        k.paint(candy(28, 74, 140), S::Fabric, 0.0);
        k.g.quad(q[0], q[1], q[2], q[3], up);
        k.g.quad(q[0], q[1], q[2], q[3], -up);
        k.g.quad(e[0], e[1], e[2], e[3], k.q * p((a + b) * 0.5, 1.0, 0.0));
        k.paint(candy(16, 17, 18), S::Fabric, 0.0);
        k.g.tri(m[0], m[1], m[2], up);
        k.g.tri(m[0], m[1], m[2], -up);
    }
    k.paint(candy(240, 240, 236), S::Fabric, 0.0).turn(Vec3::Y * (h - 0.016), Vec3::Y, &[(0.3, 0.0), (0.0, 0.002)], 24)
        .paint(DARK, S::Plastic, 0.5).ring(Vec3::Y * (h + 1.58), r, 0.014, Vec3::Y).paint(candy(26, 28, 30), S::Fabric, 0.0);
    for i in 0..40 {
        let a = i as f32 * TAU / 40.0;
        k.tube(&[p(a, r * 0.98, h + 0.03), p(a, r * 0.995, h + 1.58)], 0.0035, 3);
    }
    for j in 1..8 {
        k.ring(Vec3::Y * (h + j as f32 * 0.19), r * 0.988, 0.003, Vec3::Y);
    }
    k.paint(STEEL, S::Galvanised, 0.0).rod(p(0.0, r + 0.32, 0.0) - Vec3::Z * 0.16, p(0.0, r, h) - Vec3::Z * 0.16, 0.014)
        .rod(p(0.0, r + 0.32, 0.0) + Vec3::Z * 0.16, p(0.0, r, h) + Vec3::Z * 0.16, 0.014)
        .slat_run(p(0.0, r + 0.24, h * 0.25), v(-0.08, h * 0.25, 0.0), 3, v(0.08, 0.02, 0.34), 0.0, Quat::IDENTITY, |_, _| {});
}

pub fn tub(k: &mut Kit, r: f32, h: f32) {
    for i in 0..32 {
        let a = i as f32 * TAU / 32.0;
        k.paint(shade(candy(128, 84, 56), 0.9 + 0.12 * ((i * 7 % 5) as f32 / 5.0)), S::Timber, 0.1)
            .turned(v(a.cos() * (r - 0.02), (h - 0.06) * 0.5, a.sin() * (r - 0.02)), v(0.035, h - 0.06, TAU * r / 32.0 * 0.97), Quat::from_rotation_y(-a));
    }
    k.paint(candy(206, 208, 206), S::Paint, 0.25)
        .turn(Vec3::Y * (h - 0.08), Vec3::Y, &[(r, 0.0), (r + 0.03, 0.02), (r + 0.03, 0.06), (r, 0.085), (r * 0.88, 0.085), (r * 0.84, 0.06), (r * 0.82, 0.0), (r * 0.8, -0.1)], 36)
        .paint(STEEL, S::Chrome, 0.3).ring(Vec3::Y * 0.18, r + 0.002, 0.012, Vec3::Y).ring(Vec3::Y * (h * 0.7), r + 0.002, 0.012, Vec3::Y)
        .paint(DARK, S::Plastic, 0.4);
    for i in 0..5 {
        let a = i as f32 * TAU / 5.0 + 0.3;
        k.round(v(a.cos() * r * 0.84, h - 0.015, a.sin() * r * 0.84), v(0.12, 0.06, 0.22), 0.025, Quat::from_rotation_y(-a));
    }
    k.paint(OAK, S::Timber, 0.9);
    for (j, y) in [0.16, 0.34].into_iter().enumerate() {
        let d = r + 0.34 - j as f32 * 0.2;
        k.boxed(v(0.0, y, d), v(0.7, 0.035, 0.26)).pair_x(0.32, y * 0.5, d, v(0.04, y, 0.24));
    }
}

pub fn woodpile(k: &mut Kit, len: f32, wid: f32, h: f32, seed: u32) {
    let d = 0.17;
    let (rows, cols) = ((h / (d * 0.87)).floor().max(1.0) as i32, (len / d).floor().max(1.0) as i32);
    for row in 0..rows {
        for col in 0..cols - row % 2 {
            let hash = sim::map::vary(row as f32, col as f32, seed);
            let u = (hash % 100) as f32 / 100.0;
            let (r, x, y, z) = (d * (0.42 + 0.08 * u), -len * 0.5 + d * (col as f32 + 0.5 + 0.5 * (row % 2) as f32), d * 0.5 + row as f32 * d * 0.87, wid * 0.5 - 0.03 * ((hash >> 8) % 3) as f32);
            k.paint(shade(candy(104, 80, 60), 0.75 + 0.4 * u), S::Bark, [0.1, 0.3, 0.5][(hash >> 5) as usize % 3])
                .taper(v(x, y, -z), v(x, y, z), r, r * 0.97, 9);
            for s in [-1.0f32, 1.0] {
                k.paint(shade(candy(206, 168, 116), 0.85 + 0.25 * u), S::Plain, 0.0).turn(v(x, y, s * (z + 0.001)), Vec3::Z * s, &[(r * 0.9, 0.0), (0.0, 0.004)], 9)
                    .paint(shade(candy(160, 118, 76), 0.9), S::Plain, 0.0).turn(v(x, y, s * (z + 0.004)), Vec3::Z * s, &[(r * 0.34, 0.0), (0.0, 0.002)], 7);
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
    let n = (len / 0.12).max(1.0) as usize;
    let step = len / n as f32;
    k.slat_run(v(-len * 0.5 + step * 0.5, deck - 0.018, 0.0), Vec3::X * step, n, v(step * 0.95, 0.036, wid + 0.06), 0.0, Quat::IDENTITY, |k, i| {
        k.paint(shade(candy(140, 136, 128), 0.94 + 0.06 * ((i * 5 % 3) as f32)), S::Timber, 0.1);
    })
    .paint(trim, S::Paint, 0.5).boxes(&[(v(0.0, deck - 0.08, wid * 0.5), v(len, 0.14, 0.035)), (v(0.0, deck - 0.08, -wid * 0.5), v(len, 0.14, 0.035))])
    .pair_x(len * 0.5, deck - 0.08, 0.0, v(0.035, 0.14, wid))
    .paint(candy(96, 92, 86), S::Brick, 0.2);
    let pier_h = (deck - 0.14).max(0.08);
    k.pair_x(0.45 * len, pier_h * 0.5, wid * 0.43, v(0.24, pier_h, 0.24))
        .pair_x(0.45 * len, pier_h * 0.5, -wid * 0.43, v(0.24, pier_h, 0.24));
    if len > 4.2 {
        k.boxed(v(0.0, pier_h * 0.5, wid * 0.43), v(0.24, pier_h, 0.24));
    }
    let open_riser = deck >= sim::map::PORCH_OPEN_VOID_M;
    for (out, h) in sim::map::porch_steps(deck) {
        k.paint(candy(150, 146, 138), S::Timber, 0.9).boxed(v(door, h - 0.02, wid * 0.5 + out), v(1.4, 0.04, 0.31));
        if !open_riser {
            k.paint(trim, S::Paint, 0.5).boxed(v(door, (h - 0.04) * 0.5, wid * 0.5 + out + 0.12), v(1.36, h - 0.04, 0.024));
        }
        k.paint(trim, S::Paint, 0.5);
        for s in [-0.69f32, 0.69] {
            k.slab(v(door + s, (h - 0.04) * 0.5, wid * 0.5 + out), v(0.035, h - 0.04, 0.28));
        }
    }
    for x in [-0.47f32, 0.47] {
        let c = v(x * len, 0.0, wid * 0.44);
        k.paint(trim, S::Paint, 0.5).boxed(c + Vec3::Y * (deck + 0.12), v(0.2, 0.24, 0.2))
            .turn(c + Vec3::Y * (deck + 0.24), Vec3::Y, &[(0.085, 0.0), (0.075, 0.1), (0.066, top - deck - 0.5), (0.09, top - deck - 0.44), (0.09, top - deck - 0.4)], 16)
            .boxed(c + Vec3::Y * (top - 0.1), v(0.2, 0.08, 0.2));
        let (a, b) = if x < 0.0 { (x * len + 0.09, door - 0.75) } else { (door + 0.75, x * len - 0.09) };
        if b - a > 0.3 {
            crate::props::rail(k, v(a, deck, wid * 0.44), v(b, deck, wid * 0.44), 0.85, trim);
        }
    }
    let rise = (wid * 0.2).min(0.45);
    k.paint(trim, S::Paint, 0.5).boxed(v(0.0, top + 0.05, wid * 0.44), v(len + 0.1, 0.22, 0.2)).pair_x(0.5 * len, top + 0.05, 0.0, v(0.14, 0.22, wid * 0.9))
        .paint(shade(trim, 0.95), S::Boards, 0.0).boxed(v(0.0, top + 0.15, 0.05), v(len + 0.2, 0.03, wid + 0.3))
        .paint(roof.0, roof.1, roof.2).turned(v(0.0, top + 0.2 + rise * 0.5, 0.06), v(len + 0.36, 0.04, wid.hypot(rise) + 0.36), Quat::from_rotation_x(rise.atan2(wid)))
        .paint(trim, S::Paint, 0.5);
    for s in [-1.0f32, 1.0] {
        let x = s * (len * 0.5 + 0.1);
        k.g.tri(k.p(v(x, top + 0.14, wid * 0.5 + 0.18)), k.p(v(x, top + 0.14, -wid * 0.5)), k.p(v(x, top + 0.18 + rise, -wid * 0.5)), k.q * (Vec3::X * s));
    }
}

pub fn over_ladder(k: &mut Kit, h: f32) {
    k.paint(STEEL, S::Chrome, 0.2);
    for x in [-0.22, 0.22] {
        k.tube(&[v(x, 0.0, 0.5), v(x, h + 0.1, 0.12), v(x, h + 0.5, 0.06), v(x, h + 0.5, -0.1), v(x, 0.15, -0.3)], 0.02, 8);
    }
    k.slat_run(v(0.0, (h + 0.1) * 0.2, 0.5 - 0.38 * 0.2), v(0.0, (h + 0.1) * 0.2, -0.38 * 0.2), 4, v(0.46, 0.03, 0.09), 0.0, Quat::IDENTITY, |_, _| {});
}

pub fn ladder(k: &mut Kit, at: Vec3, yaw: f32) {
    k.within(at, Quat::from_rotation_y(yaw), |k| {
        k.paint(STEEL, S::Chrome, 0.15);
        for x in [-0.24, 0.24] {
            k.tube(&[v(x, 0.0, 0.34), v(x, 0.55, 0.3), v(x, 0.68, 0.18), v(x, 0.68, 0.0), v(x, 0.55, -0.16), v(x, -0.1, -0.2)], 0.02, 10);
        }
        k.boxes(&[(v(0.0, 0.2, -0.19), v(0.48, 0.03, 0.08)), (v(0.0, -0.02, -0.19), v(0.48, 0.03, 0.08))]);
    });
}

pub fn pergola(k: &mut Kit, len: f32, wid: f32, h: f32) {
    let top = h.max(2.2);
    let (hx, hz) = ((len * 0.5 - 0.12).max(0.2), (wid * 0.5 - 0.12).max(0.2));
    let timber = shade(OAK, 0.88);
    k.paint(timber, S::Timber, 0.1);
    for x in [-hx, hx] {
        for z in [-hz, hz] {
            k.boxed(v(x, top * 0.5, z), v(0.12, top, 0.12));
        }
    }
    k.paint(shade(OAK, 0.95), S::Timber, 0.9);
    for z in [-hz, hz] {
        k.boxed(v(0.0, top - 0.09, z), v(len + 0.24, 0.14, 0.08));
    }
    let rafters = ((len / 0.45).round() as usize).clamp(3, 12);
    for i in 0..rafters {
        let f = if rafters == 1 { 0.0 } else { i as f32 / (rafters - 1) as f32 - 0.5 };
        k.boxed(v(f * len, top + 0.02, 0.0), v(0.055, 0.11, wid + 0.28));
    }
    let purlins = ((wid / 0.35).round() as usize).clamp(3, 10);
    for j in 0..purlins {
        let f = if purlins == 1 { 0.0 } else { j as f32 / (purlins - 1) as f32 - 0.5 };
        k.boxed(v(0.0, top + 0.09, f * wid), v(len + 0.16, 0.035, 0.045));
    }
}

pub fn trellis(k: &mut Kit, len: f32, wid: f32, h: f32) {
    let top = h.max(1.6);
    let (w, d) = (len.max(0.8), wid.clamp(0.04, 0.14));
    k.paint(shade(OAK, 0.85), S::Timber, 0.1)
        .pair_x(w * 0.5 - 0.03, top * 0.5, 0.0, v(0.06, top, d))
        .boxes(&[(v(0.0, top - 0.03, 0.0), v(w, 0.06, d)), (v(0.0, 0.08, 0.0), v(w, 0.05, d))]);
    let rows = ((top / 0.22).floor() as i32).max(3);
    k.paint(shade(OAK, 0.96), S::Timber, 0.9);
    for r in 1..rows {
        let y = r as f32 * top / rows as f32;
        k.boxed(v(0.0, y, 0.0), v(w - 0.08, 0.024, d * 0.7));
    }
    let cols = ((w / 0.24).floor() as i32).max(2);
    for c in 1..cols {
        let x = (c as f32 / cols as f32 - 0.5) * (w - 0.08);
        k.boxed(v(x, top * 0.5, 0.0), v(0.024, top - 0.12, d * 0.7));
    }
}

pub fn balcony(k: &mut Kit, len: f32, wid: f32, h: f32) {
    let y = h.max(sim::map::BALCONY_MIN_H_M);
    k.paint(candy(168, 166, 160), S::Concrete, 0.0)
        .boxed(v(0.0, y - 0.08, 0.0), v(len, 0.16, wid));
    k.paint(candy(62, 66, 72), S::Metal, 0.25);
    for sx in [-0.36f32, 0.36] {
        k.rod(v(sx * len, y - 0.55, -wid * 0.45), v(sx * len, y - 0.14, wid * 0.38), 0.035);
    }
    let rail_h = 0.98;
    let posts = ((len / 0.18).floor() as i32).clamp(4, 24);
    for i in 0..=posts {
        let x = (i as f32 / posts as f32 - 0.5) * (len - 0.08);
        k.boxed(v(x, y + rail_h * 0.5, wid * 0.46), v(0.022, rail_h, 0.022));
    }
    let side_p = ((wid / 0.18).floor() as i32).clamp(2, 10);
    for sx in [-1.0f32, 1.0] {
        for j in 0..=side_p {
            let z = (j as f32 / side_p as f32 - 0.5) * (wid - 0.08);
            k.boxed(v(sx * (len * 0.5 - 0.04), y + rail_h * 0.5, z), v(0.022, rail_h, 0.022));
        }
        k.boxed(v(sx * (len * 0.5 - 0.04), y + rail_h, 0.0), v(0.045, 0.045, wid));
    }
    k.boxed(v(0.0, y + rail_h, wid * 0.46), v(len, 0.045, 0.045))
        .boxed(v(0.0, y + 0.06, wid * 0.46), v(len, 0.03, 0.03));
}

pub fn fire_escape(k: &mut Kit, len: f32, wid: f32, h: f32) {
    let s = sim::map::fire_escape_spec(wid, h);
    let iron = candy(40, 44, 48);
    k.paint(iron, S::Metal, 0.35);
    for sx in [-0.46f32, 0.46] {
        for sz in [-0.42f32, 0.42] {
            k.boxed(v(sx * len, (s.top + s.rail_h) * 0.5, sz * wid), v(0.055, s.top + s.rail_h, 0.055));
        }
    }
    for lv in 1..=s.levels {
        let y = s.level_y(lv);
        k.boxed(v(0.0, y - 0.04, 0.0), v(len, 0.08, wid));
        let bars = ((len / 0.16).floor() as i32).clamp(4, 22);
        for i in 0..=bars {
            let x = (i as f32 / bars as f32 - 0.5) * (len - 0.08);
            k.boxed(v(x, y + s.rail_h * 0.5, wid * 0.44), v(0.018, s.rail_h, 0.018));
        }
        k.boxed(v(0.0, y + s.rail_h, wid * 0.44), v(len, 0.04, 0.04))
            .pair_x(len * 0.46, y + s.rail_h, 0.0, v(0.04, 0.04, wid));
        let y0 = s.flight_y0(lv);
        let (x0, x1) = s.flight_xs(len, lv);
        for sz in [-0.22f32, 0.22] {
            k.rod(v(x0, y0, sz * wid), v(x1, y, sz * wid), 0.025);
            k.rod(v(x0, y0 + 0.88, sz * wid), v(x1, y + 0.88, sz * wid), 0.018);
        }
        for st in 1..s.flight_steps {
            let t = st as f32 / s.flight_steps as f32;
            k.boxed(v(x0 + (x1 - x0) * t, y0 + (y - y0) * t, 0.0), v(0.22, 0.03, wid * 0.48));
        }
    }
    for sx in [-0.18f32, 0.18] {
        k.rod(v(sx, 0.15, s.ladder_z), v(sx, s.ladder_top, s.ladder_z), 0.018);
    }
    for r in 0..8 {
        k.boxed(v(0.0, 0.45 + r as f32 * 0.3, s.ladder_z), v(0.36, 0.02, 0.02));
    }
}

pub fn exterior_stairs(k: &mut Kit, len: f32, wid: f32, h: f32) {
    let s = sim::map::exterior_stairs_spec(len, wid, h);
    k.paint(shade(OAK, 0.88), S::Timber, 0.1)
        .boxed(v(len * 0.5 - s.land * 0.5, s.top - 0.05, 0.0), v(s.land, 0.1, wid))
        .boxed(v(len * 0.5 - 0.08, s.top * 0.5, wid * 0.42), v(0.09, s.top, 0.09))
        .boxed(v(len * 0.5 - 0.08, s.top * 0.5, -wid * 0.42), v(0.09, s.top, 0.09));
    k.paint(shade(OAK, 0.96), S::Timber, 0.9);
    for st in 0..s.steps {
        let t = (st as f32 + 0.5) / s.steps as f32;
        let x = -len * 0.5 + s.run * t;
        let y = s.top * (st as f32 + 1.0) / s.steps as f32;
        k.boxed(v(x, y - 0.02, 0.0), v(s.tread, 0.04, wid * 0.92));
    }
    k.paint(candy(54, 58, 62), S::Metal, 0.25);
    for sz in [-s.rail_z, s.rail_z] {
        k.rod(v(-len * 0.5, 0.08, sz), v(len * 0.5 - s.land, s.top, sz), 0.035)
            .rod(v(-len * 0.5, 0.98, sz), v(len * 0.5 - s.land, s.top + 0.9, sz), 0.022)
            .rod(v(len * 0.5 - s.land, s.top + 0.9, sz), v(len * 0.5, s.top + 0.9, sz), 0.022);
    }
}

pub fn loading_dock(k: &mut Kit, len: f32, wid: f32, h: f32) {
    let s = sim::map::loading_dock_spec(wid, h);
    k.paint(candy(156, 154, 148), S::Concrete, 0.0)
        .boxed(v(0.0, s.top * 0.5, 0.0), v(len, s.top, wid))
        .paint(candy(36, 38, 40), S::Rubber, 0.0);
    for sx in [-0.34f32, 0.0, 0.34] {
        k.boxed(v(sx * len, s.top - 0.18, wid * 0.5 + 0.045), v(0.28, 0.34, 0.09));
    }
    k.paint(candy(214, 166, 32), S::Paint, 0.35)
        .boxed(v(0.0, s.top + 0.015, wid * 0.5 - 0.05), v(len, 0.03, 0.1))
        .paint(STEEL, S::Galvanised, 0.0)
        .rod(v(-len * 0.48, s.top, wid * 0.45), v(-len * 0.48, s.top + s.rail_h, wid * 0.45), 0.025)
        .rod(v(-len * 0.48, s.top, -wid * 0.45), v(-len * 0.48, s.top + s.rail_h, -wid * 0.45), 0.025)
        .rod(v(-len * 0.48, s.top + s.rail_h, -wid * 0.45), v(-len * 0.48, s.top + s.rail_h, wid * 0.45), 0.025);
    for st in 0..s.steps {
        let sh = s.step_h(st);
        k.paint(candy(142, 140, 134), S::Concrete, 0.0)
            .boxed(v(s.step_x(len, st), sh * 0.5, 0.0), v(s.step_w, sh, s.step_d));
    }
}
