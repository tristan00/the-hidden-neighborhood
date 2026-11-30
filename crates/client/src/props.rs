use std::f32::consts::{FRAC_PI_2, PI, TAU};

use bevy::prelude::*;
use sim::map::{land, FixtureDetail, Land, MapData, PropKind, Vec2 as MapVec2, DECK_SIZE, DECK_TOP};

use crate::engine::look;
use crate::fixtures::{self, say, INK, WHITE};
use crate::flora::leaves::LeafGeo;
use crate::flora::plant::{clump, Plant};
use crate::geom::{rgb, Geo};
use crate::kit::{arch, polygon, rounded, Kit};
use crate::paint::{candy, shade};
use crate::surface::Surface as S;

pub const STEEL: Color = Color::srgb(0.46, 0.48, 0.48);
pub const DARK: Color = Color::srgb(0.1, 0.105, 0.11);
pub const IRON: Color = Color::srgb(0.07, 0.075, 0.075);
pub const OAK: Color = Color::srgb(0.6, 0.42, 0.26);

pub fn pick<T: Copy>(items: &[T], h: u32) -> T {
    items[h as usize % items.len()]
}

pub fn wheelie(k: &mut Kit, tall: f32, col: Color, lid: Color) {
    let s = tall / 1.04;
    k.paint(col, S::Plastic, 0.5);
    for (y0, y1, w0, w1, d0, d1) in [(0.08, 0.9, 0.23, 0.28, 0.25, 0.33)] {
        let rings: Vec<crate::geom::Ring> = (0..=4).map(|i| { let t = i as f32 / 4.0; crate::geom::Ring::boxy(k.p(Vec3::new(0.0, y0 + (y1 - y0) * t, 0.0) * s), (w0 + (w1 - w0) * t) * s, (d0 + (d1 - d0) * t) * s, 9.0) }).collect();
        let up = k.q * Vec3::NEG_Z;
        k.g.loft(&rings, 28, up, &|_, _| col);
    }
    k.round(Vec3::new(0.0, 0.9, 0.0) * s, Vec3::new(0.62, 0.06, 0.72) * s, 0.02, Quat::IDENTITY);
    for x in [-0.14, 0.14] {
        k.turned(Vec3::new(x, 0.5, 0.31) * s, Vec3::new(0.03, 0.6, 0.02) * s, Quat::from_rotation_x(0.1));
    }
    k.paint(lid, S::Plastic, 0.45);
    k.round(Vec3::new(0.0, 0.965, 0.02) * s, Vec3::new(0.64, 0.07, 0.76) * s, 0.03, Quat::from_rotation_x(0.04));
    k.round(Vec3::new(0.0, 1.0, 0.0) * s, Vec3::new(0.46, 0.05, 0.5) * s, 0.02, Quat::from_rotation_x(0.04));
    k.paint(DARK, S::Plastic, 0.6);
    k.rod(Vec3::new(-0.24, 0.93, -0.41) * s, Vec3::new(0.24, 0.93, -0.41) * s, 0.016 * s);
    for x in [-0.24, 0.24] {
        k.rod(Vec3::new(x, 0.93, -0.41) * s, Vec3::new(x, 0.88, -0.33) * s, 0.018 * s);
        k.paint(DARK, S::Rubber, 0.0);
        k.turn(Vec3::new(x * 1.2, 0.1, -0.27) * s, Vec3::X, &[(0.0, -0.035 * s), (0.09 * s, -0.03 * s), (0.1 * s, -0.015 * s), (0.1 * s, 0.015 * s), (0.09 * s, 0.03 * s), (0.0, 0.035 * s)], 18);
        k.paint(DARK, S::Plastic, 0.6);
    }
    k.rod(Vec3::new(-0.28, 0.1, -0.27) * s, Vec3::new(0.28, 0.1, -0.27) * s, 0.014 * s);
    k.boxed(Vec3::new(0.0, 0.05, 0.2) * s, Vec3::new(0.4, 0.1, 0.08) * s);
}

pub fn dumpster(k: &mut Kit, size: Vec3, col: Color) {
    let (w, h, d) = (size.x * 0.5, size.y, size.z * 0.5);
    k.paint(col, S::Paint, 0.5);
    k.extrude(&[(-d, 0.14), (d * 0.72, 0.14), (d, h * 0.55), (d, h * 0.82), (-d, h * 0.96)], -w, w);
    k.paint(shade(col, 0.85), S::Paint, 0.5);
    k.boxed(Vec3::new(0.0, h * 0.82, d + 0.015), Vec3::new(size.x + 0.06, 0.1, 0.06));
    k.boxed(Vec3::new(0.0, h * 0.96, -d - 0.01), Vec3::new(size.x + 0.06, 0.09, 0.05));
    let ribs = (size.x / 0.55) as i32;
    for i in 0..=ribs {
        let x = -w + size.x * i as f32 / ribs as f32;
        k.boxed(Vec3::new(x, h * 0.66, d + 0.012), Vec3::new(0.05, h * 0.3, 0.035));
        k.turned(Vec3::new(x, h * 0.34, d * 0.87), Vec3::new(0.05, h * 0.46, 0.035), Quat::from_rotation_x((d * 0.28 / (h * 0.45)).atan()));
        k.boxed(Vec3::new(x, h * 0.55, -d - 0.012), Vec3::new(0.05, h * 0.8, 0.03));
    }
    for x in [-1.0, 1.0] {
        k.boxed(Vec3::new(x * (w + 0.06), h * 0.5, 0.0), Vec3::new(0.12, 0.2, size.z * 0.78));
        k.paint(DARK, S::Plain, 0.0);
        k.boxed(Vec3::new(x * (w + 0.06), h * 0.5, d * 0.79), Vec3::new(0.08, 0.14, 0.02));
        k.paint(shade(col, 0.85), S::Paint, 0.5);
    }
    let slope = (h * 0.14 / size.z).atan();
    k.paint(DARK, S::Plastic, 0.55);
    for x in [-0.5, 0.5] {
        k.round(Vec3::new(x * (w + 0.01), h * 0.915, 0.02), Vec3::new(w - 0.02, 0.045, size.z + 0.1), 0.018, Quat::from_rotation_x(slope));
        for j in [-0.3, 0.0, 0.3] {
            k.turned(Vec3::new(x * w + j * w * 0.7, h * 0.945, 0.02), Vec3::new(0.06, 0.03, size.z * 0.86), Quat::from_rotation_x(slope));
        }
    }
    for x in [-0.85, 0.85] {
        for z in [-0.7, 0.55] {
            k.paint(DARK, S::Rubber, 0.0);
            k.turn(Vec3::new(x * w, 0.08, z * d), Vec3::X, &[(0.0, -0.03), (0.08, -0.025), (0.08, 0.025), (0.0, 0.03)], 16);
            k.paint(STEEL, S::Galvanised, 0.0);
            k.boxed(Vec3::new(x * w, 0.12, z * d), Vec3::new(0.1, 0.05, 0.08));
        }
    }
    k.paint(candy(236, 230, 214), S::Paint, 0.5);
    k.boxed(Vec3::new(0.0, h * 0.67, d + 0.034), Vec3::new(0.5, 0.16, 0.01));
}

pub fn bench(k: &mut Kit) {
    for x in [-0.66f32, 0.66] {
        k.paint(IRON, S::Paint, 0.45);
        k.curve(Vec3::new(x, 0.0, 0.24), Vec3::new(x, 0.3, 0.14), Vec3::new(x, 0.42, 0.22), 0.022);
        k.curve(Vec3::new(x, 0.0, -0.26), Vec3::new(x, 0.26, -0.1), Vec3::new(x, 0.43, -0.16), 0.022);
        k.curve(Vec3::new(x, 0.42, -0.16), Vec3::new(x, 0.6, -0.2), Vec3::new(x, 0.88, -0.3), 0.02);
        k.rod(Vec3::new(x, 0.415, -0.17), Vec3::new(x, 0.415, 0.24), 0.022);
        k.curve(Vec3::new(x, 0.42, 0.22), Vec3::new(x, 0.68, 0.34), Vec3::new(x, 0.63, 0.02), 0.018);
        k.rod(Vec3::new(x, 0.63, 0.02), Vec3::new(x, 0.65, -0.21), 0.018);
        k.rod(Vec3::new(x, 0.18, 0.17), Vec3::new(x, 0.18, -0.17), 0.014);
        for z in [0.24, -0.26] {
            k.boxed(Vec3::new(x, 0.015, z), Vec3::new(0.08, 0.03, 0.1));
        }
    }
    for i in 0..5 {
        k.paint(shade(OAK, 0.92 + 0.04 * (i % 3) as f32), S::Timber, 0.9);
        k.round(Vec3::new(0.0, 0.45 - if i == 4 { 0.008 } else { 0.0 }, -0.16 + i as f32 * 0.092), Vec3::new(1.6, 0.034, 0.08), 0.01, Quat::IDENTITY);
    }
    for i in 0..4 {
        k.paint(shade(OAK, 0.9 + 0.05 * (i % 2) as f32), S::Timber, 0.9);
        let t = i as f32 / 3.0;
        k.round(Vec3::new(0.0, 0.54 + t * 0.3, -0.175 - t * 0.085), Vec3::new(1.6, 0.085, 0.03), 0.01, Quat::from_rotation_x(-0.27));
    }
}

pub fn lamp(k: &mut Kit, glow: &mut Geo, lamps: &mut Vec<Vec3>, height: f32, reach: f32, both: bool) {
    k.paint(candy(96, 102, 102), S::Paint, 0.5);
    k.turn(Vec3::ZERO, Vec3::Y, &[(0.2, 0.0), (0.2, 0.03), (0.13, 0.05), (0.12, 0.62), (0.095, 0.72), (0.085, 0.8), (0.05, height - 0.1)], 14);
    k.paint(candy(84, 90, 90), S::Paint, 0.5);
    k.boxed(Vec3::new(0.0, 0.36, 0.122), Vec3::new(0.11, 0.3, 0.02));
    for a in 0..4 {
        let d = Quat::from_rotation_y(a as f32 * FRAC_PI_2 + 0.78) * Vec3::X * 0.165;
        k.turn(d + Vec3::Y * 0.03, Vec3::Y, &[(0.018, 0.0), (0.018, 0.04), (0.0, 0.042)], 6);
    }
    for side in if both { &[-1.0f32, 1.0][..] } else { &[1.0][..] } {
        let tip = Vec3::new(side * reach, height + reach * 0.16, 0.0);
        k.paint(candy(96, 102, 102), S::Paint, 0.5);
        k.curve(Vec3::new(0.0, height - 0.2, 0.0), Vec3::new(side * reach * 0.25, height + reach * 0.16, 0.0), tip, 0.035);
        k.paint(candy(70, 74, 76), S::Paint, 0.45);
        k.round(tip + Vec3::new(side * 0.2, 0.0, 0.0), Vec3::new(0.62, 0.075, 0.26), 0.03, Quat::IDENTITY);
        k.round(tip + Vec3::new(side * 0.02, 0.05, 0.0), Vec3::new(0.24, 0.07, 0.18), 0.03, Quat::IDENTITY);
        let bulb = k.p(tip + Vec3::new(side * 0.26, -0.045, 0.0));
        glow.colour(look::WINDOW_GLOW.colour());
        glow.cuboid(bulb, Vec3::new(0.4, 0.02, 0.2), k.q.to_euler(EulerRot::YXZ).0);
        lamps.push(bulb);
    }
}

fn deck(k: &mut Kit, leaf: &mut LeafGeo) {
    let (w, d) = DECK_SIZE;
    for i in 0..(w / 0.145) as i32 {
        let x = -w * 0.5 + 0.0725 + i as f32 * 0.145;
        k.paint(shade(OAK, 0.8 + 0.1 * ((i * 7 % 5) as f32 / 5.0)), S::Timber, 0.1);
        k.boxed(Vec3::new(x, DECK_TOP - 0.018, 0.0), Vec3::new(0.137, 0.036, d));
    }
    k.paint(shade(OAK, 0.7), S::Timber, 0.9);
    for z in [-d * 0.5 + 0.02, d * 0.5 - 0.02] {
        k.boxed(Vec3::new(0.0, DECK_TOP - 0.13, z), Vec3::new(w, 0.18, 0.04));
    }
    for x in [-w * 0.5 + 0.02, w * 0.5 - 0.02] {
        k.boxed(Vec3::new(x, DECK_TOP - 0.13, 0.0), Vec3::new(0.04, 0.18, d));
        for z in [-d * 0.45, 0.0, d * 0.45] {
            k.boxed(Vec3::new(x * 0.95, DECK_TOP * 0.3, z), Vec3::new(0.09, DECK_TOP * 0.6, 0.09));
        }
    }
    rail(k, Vec3::new(-w * 0.5 + 0.05, DECK_TOP, d * 0.5 - 0.05), Vec3::new(w * 0.5 - 0.05, DECK_TOP, d * 0.5 - 0.05), 0.5, OAK);
    rail(k, Vec3::new(w * 0.5 - 0.05, DECK_TOP, d * 0.5 - 0.05), Vec3::new(w * 0.5 - 0.05, DECK_TOP, -d * 0.5 + 0.05), 0.5, OAK);
    let at = Vec3::new(-1.2, DECK_TOP, -0.8);
    pot(k, at, 0.2, 0.36, candy(172, 92, 62));
    let p = k.p(at + Vec3::Y * 0.32);
    clump(leaf, Plant::Daisy, p, 0.45, 1, 7);
}

pub fn rail(k: &mut Kit, a: Vec3, b: Vec3, h: f32, col: Color) {
    let (d, up) = (b - a, Vec3::Y);
    let len = d.length();
    let turn = Quat::from_rotation_y((-d.z).atan2(d.x));
    let n = (len / 1.4).ceil() as i32;
    k.paint(shade(col, 0.95), S::Timber, 0.1);
    for i in 0..=n {
        k.turned(a + d * (i as f32 / n as f32) + up * (h * 0.5 + 0.03), Vec3::new(0.085, h + 0.06, 0.085), turn);
    }
    let m = (len / 0.13) as i32;
    for i in 1..m {
        k.turned(a + d * (i as f32 / m as f32) + up * h * 0.52, Vec3::new(0.034, h * 0.88, 0.034), turn);
    }
    k.paint(col, S::Timber, 0.9);
    let mid = a + d * 0.5;
    k.turned(mid + up * (h + 0.02), Vec3::new(len + 0.08, 0.036, 0.12), turn);
    k.turned(mid + up * (h - 0.06), Vec3::new(len, 0.08, 0.036), turn);
    k.turned(mid + up * 0.09, Vec3::new(len, 0.08, 0.036), turn);
}

pub fn pot(k: &mut Kit, at: Vec3, r: f32, h: f32, col: Color) {
    k.paint(col, S::Plain, 0.0);
    k.turn(at, Vec3::Y, &[(r * 0.66, 0.0), (r * 0.7, h * 0.02), (r * 0.92, h * 0.78), (r * 1.06, h * 0.79), (r * 1.06, h * 0.98), (r * 1.02, h), (r * 0.92, h), (r * 0.9, h * 0.9)], 22);
    k.paint(candy(64, 46, 34), S::Soil, 0.0);
    k.turn(at + Vec3::Y * h * 0.86, Vec3::Y, &[(r * 0.9, 0.0), (r * 0.9, 0.012), (0.0, 0.03)], 14);
}

pub fn hydrant(k: &mut Kit, col: Color, cap: Color) {
    k.paint(shade(col, 0.82), S::Paint, 0.45);
    k.turn(Vec3::ZERO, Vec3::Y, &[(0.17, 0.0), (0.17, 0.045), (0.12, 0.05)], 20);
    for a in 0..8 {
        let d = Quat::from_rotation_y(a as f32 * TAU / 8.0) * Vec3::X * 0.145;
        k.turn(d + Vec3::Y * 0.045, Vec3::Y, &[(0.014, 0.0), (0.014, 0.025), (0.0, 0.026)], 6);
    }
    k.paint(col, S::Paint, 0.4);
    k.turn(Vec3::ZERO, Vec3::Y, &[(0.105, 0.05), (0.105, 0.24), (0.118, 0.26), (0.118, 0.3), (0.105, 0.32), (0.108, 0.54), (0.14, 0.555), (0.14, 0.585), (0.125, 0.6), (0.118, 0.64), (0.09, 0.7), (0.045, 0.735), (0.0, 0.74)], 24);
    for a in 0..8 {
        let d = Quat::from_rotation_y(a as f32 * TAU / 8.0 + 0.2) * Vec3::X * 0.125;
        k.turn(d + Vec3::Y * 0.585, Vec3::Y, &[(0.011, 0.0), (0.011, 0.02), (0.0, 0.021)], 6);
    }
    k.paint(cap, S::Paint, 0.4);
    k.turn(Vec3::Y * 0.735, Vec3::Y, &[(0.03, 0.0), (0.03, 0.05), (0.0, 0.052)], 5);
    for (dir, r, len) in [(Vec3::X, 0.052, 0.16), (-Vec3::X, 0.052, 0.16), (Vec3::Z, 0.075, 0.17)] {
        k.paint(col, S::Paint, 0.4);
        k.turn(Vec3::Y * 0.43 + dir * 0.06, dir, &[(r, 0.0), (r, len - 0.1)], 18);
        k.paint(cap, S::Paint, 0.4);
        k.turn(Vec3::Y * 0.43 + dir * len, dir, &[(r * 1.22, -0.035), (r * 1.22, 0.0), (r * 1.05, 0.022), (r * 0.36, 0.026), (r * 0.36, 0.05), (0.0, 0.051)], 18);
    }
    k.paint(STEEL, S::Galvanised, 0.0);
    k.curve(Vec3::new(0.1, 0.5, 0.06), Vec3::new(0.16, 0.36, 0.12), Vec3::new(0.06, 0.4, 0.16), 0.006);
}

fn mailbox(k: &mut Kit, col: Color) {
    k.paint(shade(OAK, 0.72), S::Timber, 0.1);
    k.boxed(Vec3::new(0.0, 0.5, 0.0), Vec3::new(0.1, 1.0, 0.1));
    k.paint(shade(OAK, 0.68), S::Timber, 0.9);
    k.boxed(Vec3::new(0.0, 1.0, 0.04), Vec3::new(0.13, 0.06, 0.48));
    k.taper(Vec3::new(0.0, 0.72, 0.04), Vec3::new(0.0, 0.96, 0.2), 0.03, 0.03, 4);
    let q = k.q;
    k.q = q * Quat::from_rotation_y(-FRAC_PI_2);
    k.paint(col, S::Paint, 0.35);
    let prof: Vec<(f32, f32)> = arch(0.19, 0.24, 12).into_iter().map(|(x, y)| (x, y + 1.03)).collect();
    k.extrude(&prof, -0.22, 0.27);
    k.paint(shade(col, 0.9), S::Paint, 0.35);
    let door: Vec<(f32, f32)> = arch(0.205, 0.25, 12).into_iter().map(|(x, y)| (x, y + 1.025)).collect();
    k.extrude(&door, 0.27, 0.285);
    k.paint(STEEL, S::Chrome, 0.3);
    k.boxed(Vec3::new(0.295, 1.23, 0.0), Vec3::new(0.02, 0.03, 0.03));
    k.paint(candy(196, 36, 36), S::Paint, 0.4);
    k.boxed(Vec3::new(0.02, 1.2, 0.108), Vec3::new(0.02, 0.2, 0.008));
    k.boxed(Vec3::new(-0.03, 1.285, 0.108), Vec3::new(0.1, 0.05, 0.008));
    k.q = q;
}

pub fn postbox(k: &mut Kit, land: Land) {
    match land {
        Land::Gb => {
            let red = candy(188, 22, 30);
            k.paint(DARK, S::Paint, 0.4);
            k.turn(Vec3::ZERO, Vec3::Y, &[(0.275, 0.0), (0.275, 0.2), (0.255, 0.22)], 28);
            k.paint(red, S::Paint, 0.3);
            k.turn(Vec3::ZERO, Vec3::Y, &[(0.25, 0.2), (0.25, 1.28), (0.285, 1.3), (0.295, 1.34), (0.285, 1.37), (0.26, 1.4), (0.22, 1.45), (0.1, 1.5), (0.0, 1.51)], 30);
            k.paint(DARK, S::Plain, 0.0);
            k.boxed(Vec3::new(0.0, 1.16, 0.246), Vec3::new(0.26, 0.045, 0.03));
            k.paint(shade(red, 0.9), S::Paint, 0.3);
            k.boxed(Vec3::new(0.0, 1.2, 0.25), Vec3::new(0.32, 0.025, 0.05));
            k.boxed(Vec3::new(0.0, 0.68, 0.24), Vec3::new(0.34, 0.72, 0.03));
            k.paint(candy(240, 238, 230), S::Paint, 0.5);
            k.boxed(Vec3::new(0.0, 0.96, 0.258), Vec3::new(0.16, 0.12, 0.01));
            k.paint(candy(214, 178, 60), S::Paint, 0.4);
            k.boxed(Vec3::new(0.0, 0.8, 0.258), Vec3::new(0.12, 0.08, 0.008));
        }
        Land::De => {
            let yellow = candy(250, 196, 0);
            k.paint(candy(70, 74, 78), S::Paint, 0.5);
            k.boxed(Vec3::new(0.0, 0.5, -0.04), Vec3::new(0.09, 1.0, 0.09));
            k.boxed(Vec3::new(0.0, 0.015, -0.04), Vec3::new(0.3, 0.03, 0.3));
            k.paint(yellow, S::Paint, 0.35);
            k.round(Vec3::new(0.0, 1.24, 0.0), Vec3::new(0.46, 0.54, 0.3), 0.025, Quat::IDENTITY);
            k.extrude(&[(-0.16, 1.5), (0.19, 1.5), (0.18, 1.53), (-0.14, 1.6)], -0.24, 0.24);
            k.paint(DARK, S::Plain, 0.0);
            k.boxed(Vec3::new(0.0, 1.4, 0.152), Vec3::new(0.34, 0.03, 0.01));
            k.paint(DARK, S::Paint, 0.4);
            k.ring(Vec3::new(-0.05, 1.2, 0.155), 0.05, 0.01, Vec3::Z);
            k.rod(Vec3::new(-0.05, 1.25, 0.155), Vec3::new(0.12, 1.22, 0.155), 0.012);
            k.paint(candy(244, 244, 240), S::Paint, 0.5);
            k.boxed(Vec3::new(0.0, 1.06, 0.152), Vec3::new(0.2, 0.12, 0.008));
        }
        _ => {
            let blue = candy(22, 52, 118);
            k.paint(blue, S::Paint, 0.35);
            for x in [-0.2, 0.2] {
                for z in [-0.2, 0.2] {
                    k.boxed(Vec3::new(x, 0.1, z), Vec3::new(0.06, 0.2, 0.06));
                }
            }
            k.round(Vec3::new(0.0, 0.68, 0.0), Vec3::new(0.52, 0.98, 0.52), 0.02, Quat::IDENTITY);
            let dome: Vec<(f32, f32)> = (0..=14).map(|i| { let a = i as f32 / 14.0 * PI; (a.cos() * 0.26, 1.16 + a.sin() * 0.26) }).collect();
            k.extrude(&dome, -0.26, 0.26);
            k.paint(shade(blue, 0.8), S::Paint, 0.35);
            k.turned(Vec3::new(0.0, 1.2, 0.235), Vec3::new(0.42, 0.22, 0.03), Quat::from_rotation_x(-0.35));
            k.paint(STEEL, S::Chrome, 0.3);
            k.turned(Vec3::new(0.0, 1.27, 0.262), Vec3::new(0.34, 0.025, 0.03), Quat::from_rotation_x(-0.35));
            k.paint(candy(240, 240, 238), S::Paint, 0.45);
            k.boxed(Vec3::new(0.0, 0.86, 0.262), Vec3::new(0.4, 0.14, 0.006));
            k.paint(candy(190, 30, 44), S::Paint, 0.45);
            k.boxed(Vec3::new(0.0, 0.76, 0.262), Vec3::new(0.4, 0.03, 0.006));
            k.paint(candy(240, 240, 238), S::Paint, 0.45);
            for x in [-0.262, 0.262] {
                k.boxed(Vec3::new(x, 0.86, 0.0), Vec3::new(0.006, 0.14, 0.36));
            }
        }
    }
}

pub fn pole(k: &mut Kit, st: &Street) {
    let h = st.height(9.0).clamp(3.0, 25.0);
    k.paint(candy(116, 96, 78), S::Timber, 0.1);
    k.taper(Vec3::Y * -0.05, Vec3::Y * h, 0.16, 0.11, 14);
    if land(st.country) == Land::Gb {
        k.paint(STEEL, S::Galvanised, 0.0);
        for i in 0..10 {
            let side = if i % 2 == 0 { 1.0 } else { -1.0 };
            k.rod(Vec3::new(0.0, 2.6 + i as f32 * 0.42, 0.0), Vec3::new(side * 0.3, 2.6 + i as f32 * 0.42, 0.0), 0.012);
        }
        k.paint(DARK, S::Plastic, 0.5);
        k.turn(Vec3::Y * (h - 0.5), Vec3::Y, &[(0.2, 0.0), (0.22, 0.02), (0.22, 0.1), (0.2, 0.12)], 16);
        k.round(Vec3::new(0.0, h - 0.95, 0.16), Vec3::new(0.18, 0.42, 0.14), 0.04, Quat::IDENTITY);
        for a in 0..8 {
            let d = Quat::from_rotation_y(a as f32 * TAU / 8.0) * Vec3::X;
            k.rod(d * 0.2 + Vec3::Y * (h - 0.44), d * 0.32 + Vec3::Y * (h - 0.44), 0.014);
        }
        return;
    }
    k.paint(candy(104, 88, 74), S::Timber, 0.9);
    k.boxed(Vec3::new(0.0, h - 0.6, 0.13), Vec3::new(2.3, 0.12, 0.1));
    for x in [-0.7f32, 0.7] {
        k.paint(STEEL, S::Galvanised, 0.0);
        k.turned(Vec3::new(x * 0.55, h - 0.86, 0.15), Vec3::new(0.92, 0.04, 0.012), Quat::from_rotation_z(x.signum() * 0.62));
    }
    for x in [-0.95, 0.0, 0.95] {
        let y = if x == 0.0 { h } else { h - 0.54 };
        k.paint(STEEL, S::Galvanised, 0.0);
        k.rod(Vec3::new(x, y, if x == 0.0 { 0.0 } else { 0.13 }), Vec3::new(x, y + 0.1, if x == 0.0 { 0.0 } else { 0.13 }), 0.015);
        k.paint(candy(120, 104, 92), S::Paint, 0.2);
        k.turn(Vec3::new(x, y + 0.08, if x == 0.0 { 0.0 } else { 0.13 }), Vec3::Y, &[(0.05, 0.0), (0.06, 0.03), (0.04, 0.05), (0.055, 0.08), (0.035, 0.1), (0.03, 0.14), (0.0, 0.15)], 12);
    }
    if st.seed.is_multiple_of(4) {
        k.paint(candy(120, 126, 126), S::Paint, 0.45);
        k.turn(Vec3::new(0.0, h - 2.6, 0.36), Vec3::Y, &[(0.18, 0.0), (0.21, 0.03), (0.21, 0.75), (0.19, 0.8), (0.12, 0.84), (0.0, 0.85)], 18);
        for x in [-0.1, 0.1] {
            k.paint(candy(150, 130, 116), S::Paint, 0.2);
            k.turn(Vec3::new(x, h - 1.76, 0.36), Vec3::Y, &[(0.04, 0.0), (0.03, 0.05), (0.04, 0.08), (0.02, 0.16), (0.0, 0.17)], 10);
        }
        k.paint(STEEL, S::Galvanised, 0.0);
        k.boxed(Vec3::new(0.0, h - 2.2, 0.16), Vec3::new(0.1, 0.4, 0.06));
    }
    k.paint(STEEL, S::Galvanised, 0.0);
    k.rod(Vec3::new(0.12, 0.0, 0.1), Vec3::new(0.1, 2.6, 0.08), 0.022);
}

pub fn post(k: &mut Kit, h: f32) {
    k.paint(STEEL, S::Galvanised, 0.0);
    k.taper(Vec3::Y * -0.05, Vec3::Y * h, 0.033, 0.033, 12);
    k.turn(Vec3::Y * h, Vec3::Y, &[(0.036, 0.0), (0.036, 0.012), (0.0, 0.02)], 12);
}

pub fn disc(k: &mut Kit, y: f32, z: f32, r: f32, col: Color, n: usize, start: f32) {
    k.paint(col, S::Paint, 0.45);
    k.plate(Vec3::new(0.0, y, z), &polygon(n, r, start), 0.012);
}

pub struct Street<'a> {
    pub map: &'a MapData,
    pub country: &'a str,
    pub detail: Option<&'a FixtureDetail>,
    pub pos: MapVec2,
    pub median: bool,
    pub seed: u32,
}

impl Street<'_> {
    pub fn height(&self, usual: f32) -> f32 {
        self.detail.and_then(|d| d.height_m).unwrap_or(usual)
    }

    pub fn model(&self) -> &str {
        self.detail.and_then(|d| d.model.as_deref()).unwrap_or("")
    }

    pub fn text(&self) -> &str {
        self.detail.and_then(|d| d.text.as_deref()).unwrap_or("")
    }
}

pub struct Marks<'a> {
    pub glow: &'a mut Geo,
    pub water: &'a mut Geo,
    pub glass: &'a mut Geo,
    pub leaf: &'a mut LeafGeo,
    pub lamps: &'a mut Vec<Vec3>,
    pub signs: &'a mut Vec<crate::signs::SignFace>,
}

pub fn stop_sign(k: &mut Kit, m: &mut Marks) {
    post(k, 2.7);
    disc(k, 2.32, 0.045, 0.415, candy(238, 238, 234), 8, PI / 8.0);
    disc(k, 2.32, 0.053, 0.388, candy(184, 26, 34), 8, PI / 8.0);
    disc(k, 2.32, 0.038, 0.415, candy(140, 144, 144), 8, PI / 8.0);
    say(k, m, Vec3::new(0.0, 2.32, 0.065), Quat::IDENTITY, (0.58, 0.24), "STOP", [184, 26, 34], WHITE);
}

pub fn give_way(k: &mut Kit, m: &mut Marks, st: &Street) {
    let word = match land(st.country) { Land::Us => "YIELD", Land::Gb => "GIVE WAY", _ => "" };
    post(k, 2.55);
    disc(k, 2.3, 0.045, 0.52, candy(190, 26, 34), 3, -FRAC_PI_2);
    disc(k, 2.3, 0.053, 0.34, candy(244, 244, 240), 3, -FRAC_PI_2);
    disc(k, 2.3, 0.038, 0.52, candy(140, 144, 144), 3, -FRAC_PI_2);
    if !word.is_empty() {
        say(k, m, Vec3::new(0.0, 2.4, 0.065), Quat::IDENTITY, (0.35, 0.13), word, WHITE, INK);
    }
}

pub fn speed_sign(k: &mut Kit, m: &mut Marks, st: &Street, zone: bool) {
    let height = st.height(2.3).clamp(1.2, 4.0);
    let american = land(st.country) == Land::Us;
    post(k, height + if zone || american { 0.5 } else { 0.35 });
    if zone || american {
        k.paint(candy(244, 244, 240), S::Paint, 0.45);
        k.plate(Vec3::new(0.0, height, 0.045), &rounded(0.62, 0.8, 0.05), 0.012);
        k.paint(candy(28, 28, 30), S::Paint, 0.45);
        for (x, y, w, h) in [(0.0, 0.375, 0.54, 0.012), (0.0, -0.375, 0.54, 0.012), (0.285, 0.0, 0.012, 0.68), (-0.285, 0.0, 0.012, 0.68)] {
            k.boxed(Vec3::new(x, height + y, 0.053), Vec3::new(w, h, 0.004));
        }
    }
    let mid = height - if zone { 0.07 } else if american { 0.14 } else { 0.0 };
    if !american {
        let r = if zone { 0.26 } else { 0.32 };
        disc(k, mid, 0.05, r, candy(196, 26, 34), 28, 0.0);
        disc(k, mid, 0.058, r * 0.78, candy(246, 246, 242), 28, 0.0);
    }
    let limit = st.detail.and_then(|d| d.speed_limit_kph).unwrap_or(if american { 40 } else { 50 });
    let number = if matches!(st.country, "US" | "GB") { (limit as f32 / 8.04672).round() as u16 * 5 } else { limit };
    let mut line = |y: f32, z: f32, w: f32, h: f32, text: &str| say(k, m, Vec3::new(0.0, y, z), Quat::IDENTITY, (w, h), text, WHITE, INK);
    line(mid, 0.072, if american { 0.48 } else { 0.28 }, if american { 0.42 } else { 0.24 }, &number.to_string());
    if zone {
        line(height + 0.29, 0.06, 0.5, 0.13, "ZONE");
    } else if american {
        line(height + 0.28, 0.06, 0.52, 0.16, "SPEED");
        line(height + 0.13, 0.06, 0.52, 0.16, "LIMIT");
    }
}

pub fn prop(k: &mut Kit, m: &mut Marks, kind: PropKind, st: &Street) {
    let region = st.map.region.as_str();
    let seed = st.seed;
    let fixture = match kind {
        PropKind::Bin => {
            let charcoal = candy(54, 57, 59);
            let col: Color = match region {
                "na_east" | "na_west" => pick(&[charcoal, charcoal, candy(38, 84, 148), candy(44, 92, 58)], seed >> 5),
                "uk_ireland" => pick(&[charcoal, charcoal, candy(44, 92, 58), candy(38, 84, 148), candy(96, 66, 48)], seed >> 5),
                _ => charcoal,
            };
            let lid = if region == "europe_central" { pick(&[candy(232, 180, 30), candy(40, 84, 150), candy(96, 66, 48), charcoal], seed >> 9) } else { shade(col, 0.85) };
            return wheelie(k, 1.04, col, lid);
        }
        PropKind::Dumpster => return dumpster(k, Vec3::new(3.0, 1.4, 1.4), pick(&[candy(48, 92, 62), candy(52, 82, 122), candy(92, 96, 92)], seed >> 5)),
        PropKind::Compost => return compost(k, 1.0, 0.8),
        PropKind::Deck => return deck(k, m.leaf),
        PropKind::Mailbox => return mailbox(k, pick(&[candy(44, 46, 48), candy(226, 226, 220), candy(44, 66, 104)], seed >> 4)),
        PropKind::StreetSign => return,
        k => match k.fixture() { Some(f) => f, None => return },
    };
    fixtures::fixture(k, m, fixture, st);
}

pub fn compost(k: &mut Kit, size: f32, h: f32) {
    let w = size * 0.5 - 0.04;
    for x in [-1.0f32, 1.0] {
        for z in [-1.0f32, 1.0] {
            k.paint(shade(OAK, 0.6), S::Timber, 0.1);
            k.boxed(Vec3::new(x * w, h * 0.5, z * w), Vec3::new(0.07, h, 0.07));
        }
    }
    let n = (h / 0.13) as i32;
    for i in 0..n {
        let y = 0.07 + i as f32 * (h - 0.1) / n as f32;
        for s in [-1.0f32, 1.0] {
            k.paint(shade(OAK, 0.62 + 0.06 * (i % 3) as f32), S::Timber, 0.9);
            if !(s > 0.0 && i >= n - 2) {
                k.boxed(Vec3::new(0.0, y, s * (w + 0.045)), Vec3::new(size, 0.095, 0.022));
            }
            k.boxed(Vec3::new(s * (w + 0.045), y, 0.0), Vec3::new(0.022, 0.095, size));
        }
    }
    k.paint(candy(86, 62, 44), S::Litter, 0.0);
    k.round(Vec3::new(0.0, h * 0.36, 0.0), Vec3::new(size - 0.06, h * 0.72, size - 0.06), 0.08, Quat::IDENTITY);
    k.paint(candy(96, 90, 52), S::Litter, 0.0);
    k.ball(Vec3::new(0.05, h * 0.7, -0.05), Vec3::new(size * 0.38, h * 0.16, size * 0.36));
}

pub fn planter(k: &mut Kit, size: f32, h: f32) {
    let rows = (h / 0.14).round().max(1.0);
    for i in 0..rows as i32 {
        let y = h * (i as f32 + 0.5) / rows;
        for s in [-1.0f32, 1.0] {
            k.paint(shade(OAK, 0.72 + 0.06 * (i % 2) as f32), S::Timber, 0.9);
            k.boxed(Vec3::new(0.0, y, s * size * 0.5), Vec3::new(size + 0.05, h / rows - 0.008, 0.05));
            k.boxed(Vec3::new(s * size * 0.5, y, 0.0), Vec3::new(0.05, h / rows - 0.008, size));
        }
    }
    k.paint(candy(70, 50, 38), S::Soil, 0.0);
    k.boxed(Vec3::Y * (h - 0.06), Vec3::new(size - 0.04, 0.06, size - 0.04));
}

pub fn chair(k: &mut Kit, w: f32, h: f32, look: u32) {
    let seat = h * 0.47;
    match look % 3 {
        0 => {
            for i in 0..6 {
                let x = w * ((i as f32 + 0.5) / 6.0 - 0.5);
                k.paint(shade(OAK, 0.95 + 0.04 * (i % 2) as f32), S::Timber, 0.1);
                k.boxed(Vec3::new(x, seat, 0.0), Vec3::new(w * 0.14, 0.024, w * 0.9));
                k.turned(Vec3::new(x, seat + (h - seat) * 0.52, -w * 0.5), Vec3::new(w * 0.14, h - seat, 0.022), Quat::from_rotation_x(-0.22));
            }
            k.paint(shade(OAK, 0.85), S::Timber, 0.1);
            for s in [-1.0f32, 1.0] {
                k.boxed(Vec3::new(s * w * 0.5, seat * 0.72, w * 0.4), Vec3::new(0.05, seat * 1.44, 0.05));
                k.turned(Vec3::new(s * w * 0.5, h * 0.5, -w * 0.47), Vec3::new(0.05, h, 0.05), Quat::from_rotation_x(-0.14));
                k.round(Vec3::new(s * w * 0.5, seat * 1.46, 0.0), Vec3::new(0.085, 0.03, w), 0.01, Quat::IDENTITY);
                k.boxed(Vec3::new(s * w * 0.5, seat * 0.9, 0.0), Vec3::new(0.03, 0.06, w * 0.8));
            }
        }
        1 => {
            let white = candy(226, 226, 220);
            k.paint(white, S::Plastic, 0.45);
            k.round(Vec3::new(0.0, seat, 0.02), Vec3::new(w * 0.92, 0.03, w * 0.9), 0.014, Quat::from_rotation_x(0.05));
            for i in 0..5 {
                let x = (i as f32 - 2.0) * w * 0.19;
                k.round(Vec3::new(x, seat + (h - seat) * 0.5, -w * 0.46 - x.abs() * -0.12), Vec3::new(w * 0.14, (h - seat) * (1.0 - x.abs() * 0.5), 0.016), 0.007, Quat::from_rotation_x(-0.24));
            }
            k.round(Vec3::new(0.0, h * 0.97, -w * 0.57), Vec3::new(w * 0.8, 0.09, 0.02), 0.009, Quat::from_rotation_x(-0.24));
            for s in [-1.0f32, 1.0] {
                for z in [-1.0f32, 1.0] {
                    k.taper(Vec3::new(s * w * 0.5, 0.0, z * w * 0.46), Vec3::new(s * w * 0.43, seat * if z > 0.0 { 1.45 } else { 1.0 }, z * w * 0.38), 0.022, 0.03, 8);
                }
                k.round(Vec3::new(s * w * 0.46, seat * 1.46, -0.02), Vec3::new(0.065, 0.024, w * 0.94), 0.011, Quat::IDENTITY);
            }
        }
        _ => {
            k.paint(candy(44, 50, 50), S::Paint, 0.4);
            for s in [-1.0f32, 1.0] {
                k.curve(Vec3::new(s * w * 0.48, 0.0, w * 0.45), Vec3::new(s * w * 0.48, seat * 1.2, w * 0.5), Vec3::new(s * w * 0.48, seat * 1.45, w * 0.2), 0.012);
                k.rod(Vec3::new(s * w * 0.48, seat * 1.45, w * 0.2), Vec3::new(s * w * 0.46, seat * 1.5, -w * 0.4), 0.012);
                k.curve(Vec3::new(s * w * 0.46, 0.0, -w * 0.5), Vec3::new(s * w * 0.44, seat, -w * 0.36), Vec3::new(s * w * 0.42, h, -w * 0.58), 0.012);
            }
            k.rod(Vec3::new(-w * 0.42, h, -w * 0.58), Vec3::new(w * 0.42, h, -w * 0.58), 0.012);
            k.ring(Vec3::Y * seat, w * 0.45, 0.012, Vec3::Y);
            for i in 0..9 {
                let x = (i as f32 - 4.0) * w * 0.1;
                let z = (0.2 * w * w - x * x).max(0.0).sqrt();
                k.rod(Vec3::new(x, seat, -z), Vec3::new(x, seat, z), 0.006);
                k.rod(Vec3::new(x, seat + 0.02, -w * 0.4), Vec3::new(x, h, -w * 0.58), 0.006);
            }
        }
    }
}

pub fn table(k: &mut Kit, r: f32, h: f32, look: u32) {
    if look.is_multiple_of(3) {
        for i in 0..9 {
            k.paint(shade(OAK, 0.94 + 0.04 * (i % 3) as f32), S::Timber, 0.9);
            k.boxed(Vec3::new(0.0, h - 0.016, (i as f32 - 4.0) * r * 0.2), Vec3::new(r * 1.9, 0.032, r * 0.185));
        }
        k.paint(shade(OAK, 0.82), S::Timber, 0.1);
        for x in [-0.8f32, 0.8] {
            for z in [-0.75f32, 0.75] {
                k.boxed(Vec3::new(x * r, h * 0.48, z * r), Vec3::new(0.07, h * 0.96, 0.07));
            }
            k.boxed(Vec3::new(x * r, h - 0.07, 0.0), Vec3::new(0.04, 0.08, r * 1.5));
        }
        for z in [-0.75f32, 0.75] {
            k.boxed(Vec3::new(0.0, h - 0.07, z * r), Vec3::new(r * 1.6, 0.08, 0.04));
        }
    } else {
        let col = if look % 3 == 1 { candy(226, 226, 220) } else { candy(44, 50, 50) };
        k.paint(col, S::Paint, 0.4);
        k.turn(Vec3::ZERO, Vec3::Y, &[(0.03, 0.1), (0.028, h - 0.05)], 12);
        for i in 0..4 {
            let d = Quat::from_rotation_y(i as f32 * FRAC_PI_2) * Vec3::X;
            k.curve(d * r * 0.62 + Vec3::Y * 0.02, d * r * 0.2 + Vec3::Y * 0.04, Vec3::Y * 0.26, 0.018);
        }
        k.turn(Vec3::Y * (h - 0.05), Vec3::Y, &[(r * 0.3, 0.0), (r * 0.94, 0.018), (r, 0.024), (r, 0.046), (r * 0.985, 0.052), (0.0, 0.052)], 36);
        k.paint(shade(col, 0.8), S::Paint, 0.35);
        k.ring(Vec3::Y * (h + 0.002), r * 0.72, 0.006, Vec3::Y);
    }
}

pub fn bbq(k: &mut Kit, r: f32, h: f32, gas: bool) {
    if gas {
        let w = r * 1.5;
        k.paint(candy(38, 40, 42), S::Paint, 0.4);
        k.boxed(Vec3::new(0.0, h * 0.34, 0.0), Vec3::new(w * 1.3, h * 0.56, r * 1.5));
        k.paint(STEEL, S::Chrome, 0.35);
        k.boxed(Vec3::new(0.0, h * 0.66, r * 0.8), Vec3::new(w * 1.3, 0.1, 0.06));
        for x in [-1.0f32, 1.0] {
            k.boxed(Vec3::new(x * (w * 0.65 + 0.16), h * 0.71, 0.0), Vec3::new(0.3, 0.03, r * 1.3));
        }
        k.boxed(Vec3::new(0.0, h * 0.68, 0.0), Vec3::new(w * 1.3, 0.1, r * 1.5));
        let lid: Vec<(f32, f32)> = (0..=10).map(|i| { let a = i as f32 / 10.0 * PI; (a.cos() * r * 0.76, h * 0.73 + a.sin() * h * 0.26) }).collect();
        k.paint(candy(34, 36, 38), S::Paint, 0.3);
        k.extrude(&lid, -w * 0.63, w * 0.63);
        k.paint(STEEL, S::Chrome, 0.25);
        k.rod(Vec3::new(-w * 0.45, h * 0.82, r * 0.86), Vec3::new(w * 0.45, h * 0.82, r * 0.86), 0.014);
        k.paint(DARK, S::Plastic, 0.4);
        for i in 0..3 {
            k.turn(Vec3::new((i as f32 - 1.0) * w * 0.35, h * 0.66, r * 0.83), Vec3::Z, &[(0.03, 0.0), (0.026, 0.03), (0.0, 0.032)], 12);
        }
        for x in [-0.55f32, 0.55] {
            k.paint(DARK, S::Rubber, 0.0);
            k.turn(Vec3::new(x * w, 0.06, -r * 0.5), Vec3::X, &[(0.0, -0.02), (0.06, -0.02), (0.06, 0.02), (0.0, 0.02)], 14);
            k.boxed(Vec3::new(x * w, 0.03, r * 0.5), Vec3::new(0.04, 0.06, 0.04));
        }
        return;
    }
    k.paint(STEEL, S::Chrome, 0.35);
    for i in 0..3 {
        let a = i as f32 * TAU / 3.0 + 0.5;
        let d = Vec3::new(a.cos(), 0.0, a.sin());
        k.rod(d * r * 0.95, d * r * 0.5 + Vec3::Y * h * 0.6, 0.014);
        if i < 2 {
            k.paint(DARK, S::Rubber, 0.0);
            k.turn(d * r * 0.95 + Vec3::Y * 0.07, d, &[(0.0, -0.015), (0.07, -0.015), (0.07, 0.015), (0.0, 0.015)], 16);
            k.paint(STEEL, S::Chrome, 0.35);
        }
    }
    k.turn(Vec3::Y * h * 0.3, Vec3::Y, &[(r * 0.45, 0.0), (r * 0.48, 0.012), (0.0, 0.014)], 18);
    k.paint(candy(20, 21, 23), S::Paint, 0.18);
    k.turn(Vec3::Y * h * 0.52, Vec3::Y, &[(0.0, 0.0), (r * 0.5, 0.02), (r * 0.86, h * 0.1), (r, h * 0.2), (r * 1.02, h * 0.215)], 28);
    k.turn(Vec3::Y * h * 0.735, Vec3::Y, &[(r * 1.03, 0.0), (r, h * 0.02), (r * 0.9, h * 0.11), (r * 0.6, h * 0.18), (r * 0.2, h * 0.21), (0.0, h * 0.213)], 28);
    k.paint(OAK, S::Timber, 0.9);
    k.round(Vec3::Y * h * 0.985, Vec3::new(0.16, 0.026, 0.03), 0.01, Quat::IDENTITY);
    k.paint(STEEL, S::Chrome, 0.35);
    for x in [-0.06, 0.06] {
        k.rod(Vec3::new(x, h * 0.94, 0.0), Vec3::new(x, h * 0.98, 0.0), 0.007);
    }
}

pub fn kennel(k: &mut Kit, w: f32, h: f32) {
    let (d, wall, eave) = (w * 1.25, 0.03, h * 0.64);
    let n = (eave / 0.11).ceil() as i32;
    for i in 0..n {
        let y = (i as f32 + 0.5) * eave / n as f32;
        let t = eave / n as f32 * 0.96;
        k.paint(shade(candy(150, 72, 52), 0.94 + 0.05 * (i % 3) as f32), S::Timber, 0.9);
        for s in [-1.0f32, 1.0] {
            k.boxed(Vec3::new(s * (w * 0.5 - wall * 0.5), y, 0.0), Vec3::new(wall, t, d));
        }
        k.boxed(Vec3::new(0.0, y, -d * 0.5 + wall * 0.5), Vec3::new(w, t, wall));
        if y > h * 0.48 {
            k.boxed(Vec3::new(0.0, y, d * 0.5 - wall * 0.5), Vec3::new(w, t, wall));
        } else {
            for s in [-1.0f32, 1.0] {
                k.boxed(Vec3::new(s * w * 0.365, y, d * 0.5 - wall * 0.5), Vec3::new(w * 0.27, t, wall));
            }
        }
    }
    k.paint(candy(150, 72, 52), S::Timber, 0.1);
    for z in [-d * 0.5 + wall * 0.5, d * 0.5 - wall * 0.5] {
        k.plate(Vec3::new(0.0, eave, z), &[(-w * 0.5, 0.0), (w * 0.5, 0.0), (0.0, h - eave - 0.03)], wall);
    }
    k.paint(candy(18, 14, 12), S::Plain, 0.0);
    k.boxed(Vec3::new(0.0, h * 0.26, d * 0.5 - 0.09), Vec3::new(w * 0.46, h * 0.5, 0.01));
    k.paint(candy(120, 90, 60), S::Timber, 0.9);
    k.boxed(Vec3::Y * 0.02, Vec3::new(w * 0.95, 0.04, d * 0.97));
    k.paint(candy(236, 232, 222), S::Paint, 0.5);
    for s in [-1.0f32, 1.0] {
        k.boxed(Vec3::new(s * w * 0.25, h * 0.25, d * 0.5 + 0.008), Vec3::new(0.05, h * 0.5, 0.024));
    }
    k.boxed(Vec3::new(0.0, h * 0.5, d * 0.5 + 0.008), Vec3::new(w * 0.5 + 0.1, 0.05, 0.028));
    let slope = ((h - eave) / (w * 0.5)).atan();
    let run = (w * 0.5).hypot(h - eave) + 0.1;
    k.paint(candy(86, 88, 92), S::Shingle, 0.0);
    for s in [-1.0f32, 1.0] {
        k.turned(Vec3::new(s * (run * 0.5 * slope.cos() - 0.005), h + 0.015 - run * 0.5 * slope.sin(), 0.0), Vec3::new(run, 0.035, d + 0.18), Quat::from_rotation_z(-s * slope));
    }
    k.paint(candy(220, 190, 120), S::Paint, 0.5);
    k.boxed(Vec3::new(0.0, h * 0.66, d * 0.5 + 0.01), Vec3::new(w * 0.34, 0.08, 0.012));
}

pub fn airer(k: &mut Kit, r: f32, h: f32) {
    k.paint(STEEL, S::Galvanised, 0.0);
    k.taper(Vec3::ZERO, Vec3::Y * h, 0.026, 0.022, 12);
    let hub = Vec3::Y * (h * 0.62);
    for i in 0..4 {
        let a = i as f32 * FRAC_PI_2 + 0.4;
        let tip = Vec3::new(a.cos() * r, h * 0.95, a.sin() * r);
        k.paint(STEEL, S::Galvanised, 0.0);
        k.rod(hub + Vec3::Y * 0.06, tip, 0.012);
        k.rod(Vec3::Y * h, hub * 0.4 + (Vec3::Y * 0.06 + tip) * 0.6, 0.004);
    }
    k.paint(candy(230, 232, 226), S::Plastic, 0.5);
    for ring in [0.35f32, 0.52, 0.69, 0.86, 1.0] {
        let pts: Vec<Vec3> = (0..=4).map(|i| { let a = i as f32 * FRAC_PI_2 + 0.4; hub + Vec3::Y * 0.06 + (Vec3::new(a.cos() * r, h * 0.95, a.sin() * r) - hub - Vec3::Y * 0.06) * ring }).collect();
        k.tube(&pts, 0.004, 4);
    }
    for (i, col) in [candy(230, 230, 226), candy(70, 108, 160), candy(196, 84, 74)].into_iter().enumerate() {
        let a = i as f32 * FRAC_PI_2 + 0.4;
        let (p, q) = (Vec3::new(a.cos() * r, h * 0.95, a.sin() * r), Vec3::new((a + FRAC_PI_2).cos() * r, h * 0.95, (a + FRAC_PI_2).sin() * r));
        let (c, yaw) = ((p + q) * 0.5, (-(q - p).z).atan2((q - p).x));
        k.paint(col, S::Fabric, 0.0);
        k.round(c - Vec3::Y * 0.3, Vec3::new(r * 0.75, 0.58, 0.012), 0.005, Quat::from_rotation_y(yaw));
    }
}

pub fn bowls(k: &mut Kit) {
    for (x, fill) in [(-0.12f32, rgb(150, 96, 56)), (0.12, rgb(96, 130, 150))] {
        k.paint(candy(190, 192, 196), S::Chrome, 0.25);
        k.turn(Vec3::new(x, 0.0, 0.0), Vec3::Y, &[(0.1, 0.0), (0.104, 0.012), (0.088, 0.06), (0.084, 0.064), (0.078, 0.06), (0.07, 0.03)], 22);
        k.paint(fill, if x < 0.0 { S::Gravel } else { S::Glass }, 0.05);
        k.turn(Vec3::new(x, 0.03, 0.0), Vec3::Y, &[(0.074, 0.0), (0.074, 0.012), (0.0, if x < 0.0 { 0.03 } else { 0.012 })], 18);
    }
}
