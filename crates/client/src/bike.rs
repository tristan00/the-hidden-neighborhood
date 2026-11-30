use std::f32::consts::{PI, TAU};

use bevy::prelude::*;

use sim::map::Land;
use crate::kit::Kit;
use crate::paint::{candy, shade};
use crate::props::{DARK, STEEL};
use crate::surface::Surface as S;

struct Frame {
    wheel: f32,
    tyre: f32,
    base: f32,
    bracket: (f32, f32),
    saddle: f32,
    grip: f32,
    reach: f32,
    sweep: f32,
    low: bool,
    guards: bool,
    rack: bool,
    crate_box: bool,
    basket: bool,
    spokes: usize,
    drop: bool,
    case: bool,
}

const CITY: Frame = Frame { wheel: 0.345, tyre: 0.019, base: 1.06, bracket: (-0.44, 0.29), saddle: 0.94, grip: 1.04, reach: 0.0, sweep: 0.2, low: false, guards: true, rack: true, crate_box: false, basket: false, spokes: 18, drop: false, case: false };
const DUTCH: Frame = Frame { base: 1.14, bracket: (-0.5, 0.29), grip: 1.13, sweep: 0.3, low: true, case: true, ..CITY };
const HYBRID: Frame = Frame { base: 1.05, guards: false, rack: false, sweep: 0.05, reach: 0.06, grip: 1.0, tyre: 0.018, ..CITY };
const ROAD: Frame = Frame { base: 0.99, bracket: (-0.41, 0.27), guards: false, rack: false, tyre: 0.013, grip: 0.95, reach: 0.1, sweep: 0.0, drop: true, ..CITY };
const CHILD: Frame = Frame { wheel: 0.225, tyre: 0.022, base: 0.76, bracket: (-0.32, 0.22), saddle: 0.62, grip: 0.76, reach: 0.0, sweep: 0.1, low: true, guards: true, rack: false, spokes: 12, ..CITY };

pub fn pick(land: Land, seed: u32) -> impl FnOnce(&mut Kit) {
    let kinds: [&Frame; 6] = match land {
        Land::Nl => [&DUTCH, &DUTCH, &DUTCH, &CITY, &CHILD, &HYBRID],
        Land::Us => [&HYBRID, &HYBRID, &ROAD, &CITY, &CHILD, &HYBRID],
        _ => [&HYBRID, &CITY, &CITY, &DUTCH, &ROAD, &CHILD],
    };
    let f = kinds[(seed >> 3) as usize % 6];
    let paints = [candy(22, 23, 25), candy(22, 23, 25), candy(30, 58, 104), candy(120, 22, 28), candy(44, 74, 58), candy(150, 152, 154), candy(190, 182, 160), candy(70, 112, 128)];
    let col = paints[(seed >> 7) as usize % paints.len()];
    let extra = Frame { crate_box: f.rack && seed >> 11 & 3 == 0, basket: f.rack && seed >> 11 & 3 == 1, ..*f };
    let turned = ((seed >> 13 & 7) as f32 - 3.5) * 0.09;
    move |k: &mut Kit| bicycle(k, &extra, col, turned)
}

fn wheel(k: &mut Kit, c: Vec3, f: &Frame) {
    let r = f.wheel - f.tyre;
    let tyre: Vec<(f32, f32)> = (0..=6).map(|i| { let a = -0.7 + (PI + 1.4) * i as f32 / 6.0; (r + a.sin() * f.tyre, -a.cos() * f.tyre) }).collect();
    k.paint(candy(21, 21, 22), S::Rubber, 0.0);
    k.turn(c, Vec3::Z, &tyre, 30);
    k.paint(candy(150, 152, 154), S::Chrome, 0.3);
    let half = f.tyre * 0.62;
    k.turn(c, Vec3::Z, &[(r + 0.002, half), (r - 0.022, half * 0.8), (r - 0.026, 0.0), (r - 0.022, half * -0.8), (r + 0.002, -half)], 30);
    k.paint(candy(190, 192, 194), S::Chrome, 0.35);
    for i in 0..f.spokes * 2 {
        let a = i as f32 / (f.spokes * 2) as f32 * TAU;
        let side = if i % 2 == 0 { 1.0 } else { -1.0 };
        let b = a + if i / 2 % 2 == 0 { 0.6 } else { -0.6 };
        let hub = Vec3::new(b.cos() * 0.022, b.sin() * 0.022, side * 0.032);
        k.taper(c + hub, c + Vec3::new(a.cos(), a.sin(), 0.0) * (r - 0.02), 0.0017, 0.0017, 3);
    }
    k.paint(STEEL, S::Chrome, 0.3);
    k.turn(c, Vec3::Z, &[(0.008, -0.065), (0.012, -0.05), (0.026, -0.035), (0.026, -0.031), (0.014, -0.028), (0.014, 0.028), (0.026, 0.031), (0.026, 0.035), (0.012, 0.05), (0.008, 0.065)], 10);
}

fn arc(c: Vec3, r: f32, from: f32, to: f32, n: usize, z: f32) -> Vec<Vec3> {
    (0..=n).map(|i| { let a = from + (to - from) * i as f32 / n as f32; c + Vec3::new(a.cos() * r, a.sin() * r, z) }).collect()
}

fn guard(k: &mut Kit, c: Vec3, r: f32, from: f32, to: f32) {
    let rows: Vec<Vec<Vec3>> = [-0.027f32, -0.02, 0.0, 0.02, 0.027].iter().map(|z| arc(c, r - z.abs() * 0.45, from, to, 20, *z)).collect();
    for w in rows.windows(2) {
        for i in 0..20 {
            let [a, b, d, e] = [w[0][i], w[0][i + 1], w[1][i + 1], w[1][i]].map(|v| k.p(v));
            let out = k.q * ((w[0][i] + w[1][i + 1]) * 0.5 - c).normalize();
            k.g.quad(a, b, d, e, out);
            k.g.quad(a, b, d, e, -out);
        }
    }
}

fn bicycle(k: &mut Kit, f: &Frame, col: Color, turned: f32) {
    let v = |x: f32, y: f32| Vec3::new(x, y, 0.0);
    let s = f.base / 1.06;
    let (rear, bb) = (v(-f.base * 0.5, f.wheel), v(f.base * 0.5 + f.bracket.0 - 0.17, f.bracket.1));
    let seat = v(bb.x - 0.17 * s, f.saddle - 0.17 * s);
    let front = v(f.base * 0.5, f.wheel);
    let axis = Vec3::new(-0.34, 1.0, 0.0).normalize();
    let head = front + axis * (f.wheel + 0.085) - Vec3::X * 0.045;
    let top = head + axis * 0.14 * s.max(0.8);
    let stem = v(top.x - 0.34 * (f.grip - 0.04 - top.y), f.grip - 0.04);
    wheel(k, rear, f);
    k.paint(col, S::Paint, 0.16);
    let tube = |k: &mut Kit, a: Vec3, b: Vec3, r: f32| { k.taper(a, b, r, r, 9); };
    if f.low {
        let dip = v(bb.x + 0.04, bb.y + 0.1);
        let down = |t: f32| { let u = 1.0 - t; top * (u * u * u) + v(top.x - 0.12 * s, top.y - 0.28 * s) * (3.0 * u * u * t) + (dip + Vec3::X * 0.2 * s) * (3.0 * u * t * t) + v(bb.x - 0.04, bb.y + 0.14) * (t * t * t) };
        k.tube(&(0..=10).map(|i| down(i as f32 / 10.0)).collect::<Vec<_>>(), 0.014, 8);
        tube(k, head, bb, 0.017);
    } else {
        tube(k, top - axis * 0.025, seat - Vec3::new(-0.01, 0.03, 0.0), 0.0145);
        tube(k, head + axis * 0.02, bb, 0.0165);
    }
    tube(k, bb, seat, 0.0155);
    tube(k, head - axis * 0.005, top, 0.019);
    for z in [-1.0f32, 1.0] {
        let drop = rear + Vec3::Z * 0.06 * z;
        k.taper(seat - Vec3::Y * 0.03 + Vec3::Z * 0.016 * z, drop, 0.008, 0.0065, 6);
        k.taper(bb + Vec3::Z * 0.025 * z, drop, 0.011, 0.008, 6);
    }
    k.turn(bb, Vec3::Z, &[(0.021, -0.036), (0.021, 0.036)], 10);
    let pedal = |k: &mut Kit, a: f32, z: f32| {
        let d = Vec3::new(a.cos(), a.sin(), 0.0) * 0.168 * s.max(0.65);
        k.paint(candy(150, 152, 154), S::Chrome, 0.3);
        k.taper(bb + Vec3::Z * z * 0.06, bb + d + Vec3::Z * z * 0.072, 0.011, 0.008, 6);
        k.paint(candy(22, 22, 24), S::Plastic, 0.6);
        k.round(bb + d + Vec3::Z * z * 0.125, Vec3::new(0.085, 0.02, 0.08), 0.006, Quat::IDENTITY);
    };
    pedal(k, -0.7, 1.0);
    pedal(k, -0.7 + PI, -1.0);
    let ring = 0.088 * s.max(0.75);
    let line = Vec3::Z * 0.046;
    if f.case {
        k.paint(candy(18, 18, 20), S::Plastic, 0.35);
        let (dx, r0, r1) = ((bb.x - rear.x), ring + 0.028, 0.062);
        let n = 12;
        let mut rim: Vec<Vec3> = (0..=n).map(|i| { let a = -PI * 0.5 + PI * i as f32 / n as f32; bb + Vec3::new(a.cos(), a.sin(), 0.0) * r0 }).collect();
        rim.extend((0..=n).map(|i| { let a = PI * 0.5 + PI * i as f32 / n as f32; bb - Vec3::new(dx, bb.y - rear.y, 0.0) + Vec3::new(a.cos(), a.sin(), 0.0) * r1 }));
        let mid = rim.iter().copied().sum::<Vec3>() / rim.len() as f32;
        for i in 0..rim.len() {
            let (a, b) = (rim[i], rim[(i + 1) % rim.len()]);
            for z in [0.028f32, 0.064] {
                let [p, q, c] = [a, b, mid].map(|p| k.p(p + Vec3::Z * z));
                let out = k.q * (Vec3::Z * (z - 0.046));
                k.g.tri(p, q, c, out);
            }
            let quad = [a + Vec3::Z * 0.028, b + Vec3::Z * 0.028, b + Vec3::Z * 0.064, a + Vec3::Z * 0.064].map(|p| k.p(p));
            let out = k.q * ((a + b) * 0.5 - mid);
            k.g.quad(quad[0], quad[1], quad[2], quad[3], out);
        }
    } else {
        k.paint(candy(56, 56, 58), S::Chrome, 0.4);
        k.turn(bb + line, Vec3::Z, &[(ring, -0.002), (ring, 0.002), (ring - 0.014, 0.003), (ring - 0.014, -0.002)], 24);
        for i in 0..5 {
            let a = i as f32 * TAU / 5.0;
            k.taper(bb + line, bb + line + Vec3::new(a.cos(), a.sin(), 0.0) * (ring - 0.008), 0.009, 0.006, 4);
        }
        k.turn(rear + line, Vec3::Z, &[(0.042, -0.004), (0.042, 0.004), (0.0, 0.005)], 16);
        k.turn(rear + line - Vec3::Z * 0.012, Vec3::Z, &[(0.056, -0.006), (0.052, 0.006)], 16);
        k.paint(candy(62, 54, 44), S::Chrome, 0.5);
        for (from, to) in [(Vec3::Y * ring, Vec3::Y * 0.042), (Vec3::Y * -ring, Vec3::Y * -0.042)] {
            k.taper(bb + line + from, rear + line + to, 0.0045, 0.0045, 4);
        }
        k.tube(&arc(bb, ring, -PI * 0.5, PI * 0.5, 8, 0.046), 0.0045, 4);
    }
    k.paint(candy(170, 172, 174), S::Chrome, 0.2);
    let post = seat + Vec3::new(-0.055, 0.15, 0.0) * s.max(0.7);
    k.taper(seat, post, 0.0125, 0.0125, 8);
    k.paint(candy(24, 23, 22), S::Fabric, 0.0);
    let wide = if f.drop { 0.062 } else { 0.092 };
    let saddle: Vec<(f32, f32, f32)> = vec![(0.15, 0.012, 0.012), (0.12, 0.02, 0.02), (0.02, wide * 0.42, 0.026), (-0.07, wide, 0.03), (-0.11, wide * 0.85, 0.026), (-0.125, wide * 0.4, 0.012)];
    let at = |(x, w, h): (f32, f32, f32), j: usize| { let a = j as f32 / 8.0 * PI; post + Vec3::new(x * 0.95, 0.02 + a.sin() * h, a.cos() * w) };
    for w in saddle.windows(2) {
        for j in 0..8 {
            let [a, b, c, d] = [at(w[0], j), at(w[1], j), at(w[1], j + 1), at(w[0], j + 1)];
            let out = k.q * ((a + c) * 0.5 - post);
            let quad = [a, b, c, d].map(|p| k.p(p));
            k.g.quad(quad[0], quad[1], quad[2], quad[3], out);
        }
        let quad = [at(w[0], 0), at(w[1], 0), at(w[1], 8), at(w[0], 8)].map(|p| k.p(p));
        let out = k.q * -Vec3::Y;
        k.g.quad(quad[0], quad[1], quad[2], quad[3], out);
    }
    let pivot = head;
    let spin = Quat::from_axis_angle(axis, turned);
    let (qa, qb) = (k.q, k.at);
    (k.at, k.q) = (k.p(pivot), k.q * spin);
    let o = |p: Vec3| p - pivot;
    wheel(k, o(front), f);
    k.paint(if f.drop || !f.guards { shade(col, 0.6) } else { col }, S::Paint, 0.16);
    for z in [-1.0f32, 1.0] {
        let side = Vec3::Z * 0.05 * z;
        k.tube(&[o(head - axis * 0.01) + side * 0.5, o(head - axis * 0.06) + side, o(front + axis * 0.1) + side, o(front) + side], 0.0105, 7);
    }
    k.rod(o(head - axis * 0.012) - Vec3::Z * 0.03, o(head - axis * 0.012) + Vec3::Z * 0.03, 0.014);
    k.paint(candy(160, 162, 164), S::Chrome, 0.22);
    k.taper(o(top), o(stem), 0.0125, 0.0125, 8);
    let bar = o(stem) + Vec3::X * f.reach;
    k.taper(o(stem), bar, 0.014, 0.014, 8);
    let wide = if f.drop { 0.21 } else { 0.29 } * s.max(0.75);
    for z in [-1.0f32, 1.0] {
        let p = |x: f32, y: f32, w: f32| bar + Vec3::new(x, y, w * z);
        k.paint(if f.drop { candy(24, 24, 26) } else { candy(160, 162, 164) }, if f.drop { S::Fabric } else { S::Chrome }, 0.22);
        let path = if f.drop {
            vec![p(0.0, 0.0, 0.0), p(0.0, 0.0, wide * 0.9), p(0.03, 0.0, wide), p(0.085, -0.01, wide), p(0.1, -0.06, wide), p(0.07, -0.115, wide), p(0.0, -0.125, wide)]
        } else {
            vec![p(0.0, 0.0, 0.0), p(f.sweep * 0.2, 0.02, wide * 0.35), p(f.sweep * 0.15, 0.035, wide * 0.7), p(-f.sweep * 0.35, 0.035, wide * 0.95), p(-f.sweep * 0.9, 0.03, wide)]
        };
        k.tube(&path, 0.0115, 8);
        let n = path.len();
        let (end, dir) = (path[n - 1], (path[n - 1] - path[n - 2]).normalize());
        k.paint(candy(26, 25, 24), S::Rubber, 0.0);
        if !f.drop {
            k.taper(end - dir * 0.11, end + dir * 0.005, 0.0165, 0.0165, 8);
        }
        k.paint(candy(40, 41, 43), S::Chrome, 0.35);
        let grip = end - dir * 0.13;
        k.tube(&[grip, grip + Vec3::new(0.035, -0.02, 0.0), grip + Vec3::new(0.035, -0.025, 0.0) + dir * 0.1], 0.005, 5);
        let hose = [grip, grip + Vec3::new(0.1, -0.05, -0.1 * z), o(head) + Vec3::new(0.05, 0.02, 0.02 * z)];
        k.paint(candy(16, 16, 17), S::Rubber, 0.0);
        k.curve(hose[0], hose[1], hose[2], 0.0028);
    }
    if f.guards {
        k.paint(if f.case { candy(18, 18, 20) } else { col }, S::Paint, 0.2);
        guard(k, o(front), f.wheel + 0.016, 0.75, PI + 0.15);
        k.paint(candy(190, 194, 196), S::Chrome, 0.1);
        let lamp = o(head) + Vec3::new(0.075, 0.03, 0.0);
        k.turn(lamp, Vec3::X, &[(0.012, -0.035), (0.032, -0.01), (0.034, 0.012), (0.0, 0.014)], 14);
    }
    if f.basket {
        k.paint(candy(128, 96, 58), S::Timber, 0.3);
        let c = o(head) + Vec3::new(0.2, 0.18, 0.0);
        let corner = |x: f32, z: f32, y: f32| c + Vec3::new(x * (0.13 + 0.03 * y), y * 0.2 - 0.1, z * (0.17 + 0.04 * y));
        for y in [0.0f32, 0.33, 0.66, 1.0] {
            let ring: Vec<Vec3> = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0)].iter().map(|&(x, z)| corner(x, z, y)).collect();
            for w in ring.windows(2) {
                k.taper(w[0], w[1], 0.007, 0.007, 4);
            }
        }
        for i in 0..24 {
            let t = (i % 6) as f32 / 3.0 - 1.0;
            let (x, z) = match i / 6 { 0 => (t, -1.0), 1 => (1.0, t), 2 => (-t, 1.0), _ => (-1.0, -t) };
            k.taper(corner(x, z, 0.0), corner(x, z, 1.0), 0.005, 0.005, 4);
        }
        k.boxed(c - Vec3::Y * 0.1, Vec3::new(0.26, 0.01, 0.34));
    }
    (k.q, k.at) = (qa, qb);
    if f.guards {
        k.paint(if f.case { candy(18, 18, 20) } else { col }, S::Paint, 0.2);
        guard(k, rear, f.wheel + 0.016, 0.35, PI + 0.5);
        k.paint(candy(150, 10, 14), S::Glass, 0.08);
        let a: f32 = PI - 0.15;
        k.round(rear + Vec3::new(a.cos(), a.sin(), 0.0) * (f.wheel + 0.03), Vec3::new(0.02, 0.05, 0.04), 0.008, Quat::IDENTITY);
    }
    if f.rack {
        k.paint(candy(30, 30, 32), S::Paint, 0.3);
        let y = f.wheel * 2.0 + 0.06;
        let (a, b) = (seat.x - 0.06, rear.x - 0.16);
        for z in [-1.0f32, -0.35, 0.35, 1.0] {
            k.tube(&[v(a, y) + Vec3::Z * 0.06 * z, v(b, y) + Vec3::Z * 0.06 * z], 0.006, 5);
        }
        for x in [a, (a + b) * 0.5, b] {
            k.rod(v(x, y) - Vec3::Z * 0.062, v(x, y) + Vec3::Z * 0.062, 0.006);
        }
        for z in [-0.066f32, 0.066] {
            for x in [0.02, -0.12] {
                k.taper(v(rear.x + x, y) + Vec3::Z * z, rear + Vec3::Z * z, 0.005, 0.005, 5);
            }
        }
        if f.crate_box {
            let c = v((a + b) * 0.5 - 0.02, y + 0.13);
            k.paint([candy(34, 64, 120), candy(30, 92, 60), candy(40, 40, 42)][(col.to_linear().red * 997.0) as usize % 3], S::Plastic, 0.6);
            for (p, d) in [(Vec3::X * 0.2, Vec3::new(0.012, 0.24, 0.3)), (Vec3::X * -0.2, Vec3::new(0.012, 0.24, 0.3)), (Vec3::Z * 0.15, Vec3::new(0.4, 0.24, 0.012)), (Vec3::Z * -0.15, Vec3::new(0.4, 0.24, 0.012)), (Vec3::Y * -0.115, Vec3::new(0.4, 0.012, 0.3)), (Vec3::Y * 0.11, Vec3::new(0.42, 0.02, 0.32))] {
                if p.y > 0.0 { continue }
                k.boxed(c + p, d);
            }
            for z in [-0.155f32, 0.155] {
                k.rod(c + Vec3::new(-0.2, 0.115, z), c + Vec3::new(0.2, 0.115, z), 0.012);
            }
        }
    }
    k.paint(DARK, S::Chrome, 0.4);
    k.taper(bb + Vec3::new(-0.06, -0.01, -0.04), v(bb.x - 0.2 * s, 0.012) - Vec3::Z * 0.1, 0.0075, 0.0065, 5);
}
