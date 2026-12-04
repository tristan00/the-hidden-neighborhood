use std::f32::consts::{FRAC_PI_2, PI, TAU};

use bevy::prelude::*;
use sim::map::{land, FixtureDetail, Land, MapData, PropKind, Vec2 as MapVec2};

use crate::engine::look;
use crate::fixtures::{self, say, INK, WHITE};
use crate::flora::leaves::LeafGeo;
use crate::geom::{rgb, Geo};
use crate::kit::{arch, polygon, rounded, Kit};
use crate::paint::{candy, shade};
use crate::surface::Surface as S;

pub const STEEL: Color = Color::srgb(0.46, 0.48, 0.48);
pub const DARK: Color = Color::srgb(0.1, 0.105, 0.11);
pub const IRON: Color = Color::srgb(0.07, 0.075, 0.075);
pub const OAK: Color = Color::srgb(0.6, 0.42, 0.26);

pub use crate::geom::pick;

fn v(x: f32, y: f32, z: f32) -> Vec3 {
    Vec3::new(x, y, z)
}

pub fn wheelie(k: &mut Kit, tall: f32, col: Color, lid: Color, open: bool) {
    let s = tall / 1.04;
    let rings: Vec<crate::geom::Ring> = (0..=4).map(|i| { let t = i as f32 / 4.0; crate::geom::Ring::boxy(k.p(v(0.0, 0.08 + 0.82 * t, 0.0) * s), (0.23 + 0.05 * t) * s, (0.25 + 0.08 * t) * s, 9.0) }).collect();
    let up = k.q * Vec3::NEG_Z;
    k.paint(col, S::Plastic, 0.5).g.loft(&rings, 28, up, &|_, _| col);
    k.round(v(0.0, 0.9, 0.0) * s, v(0.62, 0.06, 0.72) * s, 0.02, Quat::IDENTITY);
    for x in [-0.14, 0.14] {
        k.turned(v(x, 0.5, 0.31) * s, v(0.03, 0.6, 0.02) * s, Quat::from_rotation_x(0.1));
    }
    let hinge = v(0.0, 0.94, -0.36) * s;
    let lid_rot = if open { Quat::from_rotation_x(-1.85) } else { Quat::from_rotation_x(0.04) };
    let put_lid = |off: Vec3| if open { hinge + lid_rot * (off * s - hinge) } else { off * s };
    k.paint(lid, S::Plastic, 0.45)
        .round(put_lid(v(0.0, 0.965, 0.02)), v(0.64, 0.07, 0.76) * s, 0.03, lid_rot)
        .round(put_lid(v(0.0, 1.0, 0.0)), v(0.46, 0.05, 0.5) * s, 0.02, lid_rot)
        .paint(DARK, S::Plastic, 0.6).rod(v(-0.24, 0.93, -0.41) * s, v(0.24, 0.93, -0.41) * s, 0.016 * s);
    for x in [-0.24, 0.24] {
        k.rod(v(x, 0.93, -0.41) * s, v(x, 0.88, -0.33) * s, 0.018 * s)
            .paint(DARK, S::Rubber, 0.0)
            .turn(v(x * 1.2, 0.1, -0.27) * s, Vec3::X, &[(0.0, -0.035 * s), (0.09 * s, -0.03 * s), (0.1 * s, -0.015 * s), (0.1 * s, 0.015 * s), (0.09 * s, 0.03 * s), (0.0, 0.035 * s)], 18)
            .paint(DARK, S::Plastic, 0.6);
    }
    k.rod(v(-0.28, 0.1, -0.27) * s, v(0.28, 0.1, -0.27) * s, 0.014 * s).boxed(v(0.0, 0.05, 0.2) * s, v(0.4, 0.1, 0.08) * s);
}

pub fn dumpster(k: &mut Kit, size: Vec3, col: Color) {
    let (w, h, d) = (size.x * 0.5, size.y, size.z * 0.5);
    k.paint(col, S::Paint, 0.5).extrude(&[(-d, 0.14), (d * 0.72, 0.14), (d, h * 0.55), (d, h * 0.82), (-d, h * 0.96)], -w, w)
        .paint(shade(col, 0.85), S::Paint, 0.5)
        .boxes(&[(v(0.0, h * 0.82, d + 0.015), v(size.x + 0.06, 0.1, 0.06)), (v(0.0, h * 0.96, -d - 0.01), v(size.x + 0.06, 0.09, 0.05))]);
    let ribs = (size.x / 0.55) as i32;
    for i in 0..=ribs {
        let x = -w + size.x * i as f32 / ribs as f32;
        k.boxed(v(x, h * 0.66, d + 0.012), v(0.05, h * 0.3, 0.035))
            .turned(v(x, h * 0.34, d * 0.87), v(0.05, h * 0.46, 0.035), Quat::from_rotation_x((d * 0.28 / (h * 0.45)).atan()))
            .boxed(v(x, h * 0.55, -d - 0.012), v(0.05, h * 0.8, 0.03));
    }
    k.pair_x(w + 0.06, h * 0.5, 0.0, v(0.12, 0.2, size.z * 0.78))
        .paint(DARK, S::Plain, 0.0).pair_x(w + 0.06, h * 0.5, d * 0.79, v(0.08, 0.14, 0.02));
    let slope = (h * 0.14 / size.z).atan();
    k.paint(DARK, S::Plastic, 0.55);
    for x in [-0.5, 0.5] {
        k.round(v(x * (w + 0.01), h * 0.915, 0.02), v(w - 0.02, 0.045, size.z + 0.1), 0.018, Quat::from_rotation_x(slope));
        for j in [-0.3, 0.0, 0.3] {
            k.turned(v(x * w + j * w * 0.7, h * 0.945, 0.02), v(0.06, 0.03, size.z * 0.86), Quat::from_rotation_x(slope));
        }
    }
    for x in [-0.85, 0.85] {
        for z in [-0.7, 0.55] {
            k.paint(DARK, S::Rubber, 0.0).turn(v(x * w, 0.08, z * d), Vec3::X, &[(0.0, -0.03), (0.08, -0.025), (0.08, 0.025), (0.0, 0.03)], 16)
                .paint(STEEL, S::Galvanised, 0.0).boxed(v(x * w, 0.12, z * d), v(0.1, 0.05, 0.08));
        }
    }
    k.paint(candy(236, 230, 214), S::Paint, 0.5).boxed(v(0.0, h * 0.67, d + 0.034), v(0.5, 0.16, 0.01));
}

pub fn bench(k: &mut Kit) {
    k.paint(IRON, S::Paint, 0.45);
    for x in [-0.66f32, 0.66] {
        k.curve(v(x, 0.0, 0.24), v(x, 0.3, 0.14), v(x, 0.42, 0.22), 0.022)
            .curve(v(x, 0.0, -0.26), v(x, 0.26, -0.1), v(x, 0.43, -0.16), 0.022)
            .curve(v(x, 0.42, -0.16), v(x, 0.6, -0.2), v(x, 0.88, -0.3), 0.02)
            .rod(v(x, 0.415, -0.17), v(x, 0.415, 0.24), 0.022)
            .curve(v(x, 0.42, 0.22), v(x, 0.68, 0.34), v(x, 0.63, 0.02), 0.018)
            .rod(v(x, 0.63, 0.02), v(x, 0.65, -0.21), 0.018)
            .rod(v(x, 0.18, 0.17), v(x, 0.18, -0.17), 0.014)
            .boxes(&[(v(x, 0.015, 0.24), v(0.08, 0.03, 0.1)), (v(x, 0.015, -0.26), v(0.08, 0.03, 0.1))]);
    }
    for i in 0..5 {
        k.paint(shade(OAK, 0.92 + 0.04 * (i % 3) as f32), S::Timber, 0.9)
            .round(v(0.0, 0.45 - if i == 4 { 0.008 } else { 0.0 }, -0.16 + i as f32 * 0.092), v(1.6, 0.034, 0.08), 0.01, Quat::IDENTITY);
    }
    k.slat_run(v(0.0, 0.54, -0.175), v(0.0, 0.1, -0.085 / 3.0), 4, v(1.6, 0.085, 0.03), 0.01, Quat::from_rotation_x(-0.27), |k, i| {
        k.paint(shade(OAK, 0.9 + 0.05 * (i % 2) as f32), S::Timber, 0.9);
    });
}

pub fn lamp(k: &mut Kit, glow: &mut Geo, lamps: &mut Vec<Vec3>, height: f32, reach: f32, both: bool) {
    k.paint(candy(96, 102, 102), S::Paint, 0.5)
        .turn(Vec3::ZERO, Vec3::Y, &[(0.2, 0.0), (0.2, 0.03), (0.13, 0.05), (0.12, 0.62), (0.095, 0.72), (0.085, 0.8), (0.05, height - 0.1)], 14)
        .paint(candy(84, 90, 90), S::Paint, 0.5).boxed(v(0.0, 0.36, 0.122), v(0.11, 0.3, 0.02));
    for a in 0..4 {
        let d = Quat::from_rotation_y(a as f32 * FRAC_PI_2 + 0.78) * Vec3::X * 0.165;
        k.turn(d + Vec3::Y * 0.03, Vec3::Y, &[(0.018, 0.0), (0.018, 0.04), (0.0, 0.042)], 6);
    }
    for &side in if both { &[-1.0f32, 1.0][..] } else { &[1.0][..] } {
        let tip = v(side * reach, height + reach * 0.16, 0.0);
        k.paint(candy(96, 102, 102), S::Paint, 0.5).curve(v(0.0, height - 0.2, 0.0), v(side * reach * 0.25, height + reach * 0.16, 0.0), tip, 0.035)
            .paint(candy(70, 74, 76), S::Paint, 0.45)
            .round(tip + v(side * 0.2, 0.0, 0.0), v(0.62, 0.075, 0.26), 0.03, Quat::IDENTITY)
            .round(tip + v(side * 0.02, 0.05, 0.0), v(0.24, 0.07, 0.18), 0.03, Quat::IDENTITY);
        let bulb = k.p(tip + v(side * 0.26, -0.045, 0.0));
        glow.colour(look::WINDOW_GLOW.colour());
        glow.cuboid(bulb, v(0.4, 0.02, 0.2), k.yaw());
        lamps.push(bulb);
    }
}

pub fn deck_frame(k: &mut Kit, w: f32, d: f32, top: f32, tone: Color) {
    let n = (w / 0.145).round().max(1.0) as usize;
    let pitch = w / n as f32;
    k.slat_run(v(-w * 0.5 + pitch * 0.5, top - 0.018, 0.0), Vec3::X * pitch, n, v(pitch - 0.008, 0.036, d), 0.0, Quat::IDENTITY, |k, i| {
        k.paint(shade(tone, 0.8 + 0.1 * ((i * 7 % 5) as f32 / 5.0)), S::Timber, 0.1);
    })
    .paint(shade(tone, 0.7), S::Timber, 0.9)
    .boxes(&[(v(0.0, top - 0.09, -d * 0.5 + 0.02), v(w, 0.14, 0.04)), (v(0.0, top - 0.09, d * 0.5 - 0.02), v(w, 0.14, 0.04))])
    .pair_x(w * 0.5 - 0.02, top - 0.09, 0.0, v(0.04, 0.14, d));
    for z in [-d * 0.45, 0.0, d * 0.45] {
        k.pair_x((w * 0.5 - 0.02) * 0.95, (top - 0.14).max(0.06) * 0.5, z, v(0.09, (top - 0.14).max(0.06), 0.09));
    }
}

pub fn rail(k: &mut Kit, a: Vec3, b: Vec3, h: f32, col: Color) {
    let d = b - a;
    let (len, turn) = (d.length(), Quat::from_rotation_y((-d.z).atan2(d.x)));
    let (n, m) = ((len / 1.4).ceil() as usize, (len / 0.13) as usize);
    k.paint(shade(col, 0.95), S::Timber, 0.1)
        .slat_run(a + Vec3::Y * (h * 0.5 + 0.03), d / n.max(1) as f32, n + 1, v(0.085, h + 0.06, 0.085), 0.0, turn, |_, _| {});
    if m > 1 {
        k.slat_run(a + d / m as f32 + Vec3::Y * (h * 0.52), d / m as f32, m - 1, v(0.034, h * 0.88, 0.034), 0.0, turn, |_, _| {});
    }
    let mid = a + d * 0.5;
    k.paint(col, S::Timber, 0.9)
        .turned(mid + Vec3::Y * (h + 0.02), v(len + 0.08, 0.036, 0.12), turn)
        .turned(mid + Vec3::Y * (h - 0.06), v(len, 0.08, 0.036), turn)
        .turned(mid + Vec3::Y * 0.09, v(len, 0.08, 0.036), turn);
}

pub fn pot(k: &mut Kit, at: Vec3, r: f32, h: f32, col: Color) {
    k.paint(col, S::Plain, 0.0)
        .turn(at, Vec3::Y, &[(r * 0.66, 0.0), (r * 0.7, h * 0.02), (r * 0.92, h * 0.78), (r * 1.06, h * 0.79), (r * 1.06, h * 0.98), (r * 1.02, h), (r * 0.92, h), (r * 0.9, h * 0.9)], 22)
        .paint(candy(64, 46, 34), S::Soil, 0.0).turn(at + Vec3::Y * h * 0.86, Vec3::Y, &[(r * 0.9, 0.0), (r * 0.9, 0.012), (0.0, 0.03)], 14);
}

pub fn hydrant(k: &mut Kit, col: Color, cap: Color) {
    k.paint(shade(col, 0.82), S::Paint, 0.45).turn(Vec3::ZERO, Vec3::Y, &[(0.17, 0.0), (0.17, 0.045), (0.12, 0.05)], 20);
    for a in 0..8 {
        k.turn(Quat::from_rotation_y(a as f32 * TAU / 8.0) * Vec3::X * 0.145 + Vec3::Y * 0.045, Vec3::Y, &[(0.014, 0.0), (0.014, 0.025), (0.0, 0.026)], 6);
    }
    k.paint(col, S::Paint, 0.4)
        .turn(Vec3::ZERO, Vec3::Y, &[(0.105, 0.05), (0.105, 0.24), (0.118, 0.26), (0.118, 0.3), (0.105, 0.32), (0.108, 0.54), (0.14, 0.555), (0.14, 0.585), (0.125, 0.6), (0.118, 0.64), (0.09, 0.7), (0.045, 0.735), (0.0, 0.74)], 24);
    for a in 0..8 {
        k.turn(Quat::from_rotation_y(a as f32 * TAU / 8.0 + 0.2) * Vec3::X * 0.125 + Vec3::Y * 0.585, Vec3::Y, &[(0.011, 0.0), (0.011, 0.02), (0.0, 0.021)], 6);
    }
    k.paint(cap, S::Paint, 0.4).turn(Vec3::Y * 0.735, Vec3::Y, &[(0.03, 0.0), (0.03, 0.05), (0.0, 0.052)], 5);
    for (dir, r, len) in [(Vec3::X, 0.052, 0.16), (-Vec3::X, 0.052, 0.16), (Vec3::Z, 0.075, 0.17)] {
        k.paint(col, S::Paint, 0.4).turn(Vec3::Y * 0.43 + dir * 0.06, dir, &[(r, 0.0), (r, len - 0.1)], 18)
            .paint(cap, S::Paint, 0.4).turn(Vec3::Y * 0.43 + dir * len, dir, &[(r * 1.22, -0.035), (r * 1.22, 0.0), (r * 1.05, 0.022), (r * 0.36, 0.026), (r * 0.36, 0.05), (0.0, 0.051)], 18);
    }
    k.paint(STEEL, S::Galvanised, 0.0).curve(v(0.1, 0.5, 0.06), v(0.16, 0.36, 0.12), v(0.06, 0.4, 0.16), 0.006);
}

fn mailbox(k: &mut Kit, col: Color) {
    k.paint(shade(OAK, 0.72), S::Timber, 0.1).boxed(v(0.0, 0.5, 0.0), v(0.1, 1.0, 0.1))
        .paint(shade(OAK, 0.68), S::Timber, 0.9).boxed(v(0.0, 1.0, 0.04), v(0.13, 0.06, 0.48))
        .taper(v(0.0, 0.72, 0.04), v(0.0, 0.96, 0.2), 0.03, 0.03, 4)
        .within(Vec3::ZERO, Quat::from_rotation_y(-FRAC_PI_2), |k| {
            let prof: Vec<(f32, f32)> = arch(0.19, 0.24, 12).into_iter().map(|(x, y)| (x, y + 1.03)).collect();
            let door: Vec<(f32, f32)> = arch(0.205, 0.25, 12).into_iter().map(|(x, y)| (x, y + 1.025)).collect();
            k.paint(col, S::Paint, 0.35).extrude(&prof, -0.22, 0.27)
                .paint(shade(col, 0.9), S::Paint, 0.35).extrude(&door, 0.27, 0.285)
                .paint(STEEL, S::Chrome, 0.3).boxed(v(0.295, 1.23, 0.0), v(0.02, 0.03, 0.03))
                .paint(candy(196, 36, 36), S::Paint, 0.4).boxes(&[(v(0.02, 1.2, 0.108), v(0.02, 0.2, 0.008)), (v(-0.03, 1.285, 0.108), v(0.1, 0.05, 0.008))]);
        });
}

pub fn postbox(k: &mut Kit, land: Land) {
    match land {
        Land::Gb => {
            let red = candy(188, 22, 30);
            k.paint(DARK, S::Paint, 0.4).turn(Vec3::ZERO, Vec3::Y, &[(0.275, 0.0), (0.275, 0.2), (0.255, 0.22)], 28)
                .paint(red, S::Paint, 0.3).turn(Vec3::ZERO, Vec3::Y, &[(0.25, 0.2), (0.25, 1.28), (0.285, 1.3), (0.295, 1.34), (0.285, 1.37), (0.26, 1.4), (0.22, 1.45), (0.1, 1.5), (0.0, 1.51)], 30)
                .paint(DARK, S::Plain, 0.0).boxed(v(0.0, 1.16, 0.246), v(0.26, 0.045, 0.03))
                .paint(shade(red, 0.9), S::Paint, 0.3).boxes(&[(v(0.0, 1.2, 0.25), v(0.32, 0.025, 0.05)), (v(0.0, 0.68, 0.24), v(0.34, 0.72, 0.03))])
                .paint(candy(240, 238, 230), S::Paint, 0.5).boxed(v(0.0, 0.96, 0.258), v(0.16, 0.12, 0.01))
                .paint(candy(214, 178, 60), S::Paint, 0.4).boxed(v(0.0, 0.8, 0.258), v(0.12, 0.08, 0.008));
        }
        Land::De => {
            k.paint(candy(70, 74, 78), S::Paint, 0.5).flanged_post(Vec3::Z * -0.04, 1.0, Vec2::splat(0.09), Vec2::splat(0.3), 0.03)
                .paint(candy(250, 196, 0), S::Paint, 0.35).round(v(0.0, 1.24, 0.0), v(0.46, 0.54, 0.3), 0.025, Quat::IDENTITY)
                .extrude(&[(-0.16, 1.5), (0.19, 1.5), (0.18, 1.53), (-0.14, 1.6)], -0.24, 0.24)
                .paint(DARK, S::Plain, 0.0).boxed(v(0.0, 1.4, 0.152), v(0.34, 0.03, 0.01))
                .paint(DARK, S::Paint, 0.4).ring(v(-0.05, 1.2, 0.155), 0.05, 0.01, Vec3::Z).rod(v(-0.05, 1.25, 0.155), v(0.12, 1.22, 0.155), 0.012)
                .paint(candy(244, 244, 240), S::Paint, 0.5).boxed(v(0.0, 1.06, 0.152), v(0.2, 0.12, 0.008));
        }
        _ => {
            let blue = candy(22, 52, 118);
            k.paint(blue, S::Paint, 0.35).pair_x(0.2, 0.1, -0.2, v(0.06, 0.2, 0.06)).pair_x(0.2, 0.1, 0.2, v(0.06, 0.2, 0.06))
                .round(v(0.0, 0.68, 0.0), v(0.52, 0.98, 0.52), 0.02, Quat::IDENTITY).dome_extrude(1.16, 0.26, 0.26, 14, -0.26, 0.26)
                .paint(shade(blue, 0.8), S::Paint, 0.35).turned(v(0.0, 1.2, 0.235), v(0.42, 0.22, 0.03), Quat::from_rotation_x(-0.35))
                .paint(STEEL, S::Chrome, 0.3).turned(v(0.0, 1.27, 0.262), v(0.34, 0.025, 0.03), Quat::from_rotation_x(-0.35))
                .paint(candy(240, 240, 238), S::Paint, 0.45).boxed(v(0.0, 0.86, 0.262), v(0.4, 0.14, 0.006))
                .pair_x(0.262, 0.86, 0.0, v(0.006, 0.14, 0.36))
                .paint(candy(190, 30, 44), S::Paint, 0.45).boxed(v(0.0, 0.76, 0.262), v(0.4, 0.03, 0.006));
        }
    }
}

pub fn pole(k: &mut Kit, st: &Street) {
    let h = st.height(9.0).clamp(3.0, 25.0);
    k.paint(candy(116, 96, 78), S::Timber, 0.1).taper(Vec3::Y * -0.05, Vec3::Y * h, 0.16, 0.11, 14);
    if land(st.country) == Land::Gb {
        k.paint(STEEL, S::Galvanised, 0.0);
        for i in 0..10 {
            let side = if i % 2 == 0 { 1.0 } else { -1.0 };
            k.rod(v(0.0, 2.6 + i as f32 * 0.42, 0.0), v(side * 0.3, 2.6 + i as f32 * 0.42, 0.0), 0.012);
        }
        k.paint(DARK, S::Plastic, 0.5).turn(Vec3::Y * (h - 0.5), Vec3::Y, &[(0.2, 0.0), (0.22, 0.02), (0.22, 0.1), (0.2, 0.12)], 16)
            .round(v(0.0, h - 0.95, 0.16), v(0.18, 0.42, 0.14), 0.04, Quat::IDENTITY);
        for a in 0..8 {
            let d = Quat::from_rotation_y(a as f32 * TAU / 8.0) * Vec3::X;
            k.rod(d * 0.2 + Vec3::Y * (h - 0.44), d * 0.32 + Vec3::Y * (h - 0.44), 0.014);
        }
        return;
    }
    k.paint(candy(104, 88, 74), S::Timber, 0.9).boxed(v(0.0, h - 0.6, 0.13), v(2.3, 0.12, 0.1)).paint(STEEL, S::Galvanised, 0.0);
    for x in [-0.7f32, 0.7] {
        k.turned(v(x * 0.55, h - 0.86, 0.15), v(0.92, 0.04, 0.012), Quat::from_rotation_z(x.signum() * 0.62));
    }
    for x in [-0.95f32, 0.0, 0.95] {
        let (y, z) = if x == 0.0 { (h, 0.0) } else { (h - 0.54, 0.13) };
        k.paint(STEEL, S::Galvanised, 0.0).rod(v(x, y, z), v(x, y + 0.1, z), 0.015)
            .paint(candy(120, 104, 92), S::Paint, 0.2).turn(v(x, y + 0.08, z), Vec3::Y, &[(0.05, 0.0), (0.06, 0.03), (0.04, 0.05), (0.055, 0.08), (0.035, 0.1), (0.03, 0.14), (0.0, 0.15)], 12);
    }
    if st.seed.is_multiple_of(4) {
        k.paint(candy(120, 126, 126), S::Paint, 0.45).turn(v(0.0, h - 2.6, 0.36), Vec3::Y, &[(0.18, 0.0), (0.21, 0.03), (0.21, 0.75), (0.19, 0.8), (0.12, 0.84), (0.0, 0.85)], 18)
            .paint(candy(150, 130, 116), S::Paint, 0.2);
        for x in [-0.1, 0.1] {
            k.turn(v(x, h - 1.76, 0.36), Vec3::Y, &[(0.04, 0.0), (0.03, 0.05), (0.04, 0.08), (0.02, 0.16), (0.0, 0.17)], 10);
        }
        k.paint(STEEL, S::Galvanised, 0.0).boxed(v(0.0, h - 2.2, 0.16), v(0.1, 0.4, 0.06));
    }
    k.paint(STEEL, S::Galvanised, 0.0).rod(v(0.12, 0.0, 0.1), v(0.1, 2.6, 0.08), 0.022);
}

pub fn post(k: &mut Kit, h: f32) {
    k.paint(STEEL, S::Galvanised, 0.0).taper(Vec3::Y * -0.05, Vec3::Y * h, 0.033, 0.033, 12)
        .turn(Vec3::Y * h, Vec3::Y, &[(0.036, 0.0), (0.036, 0.012), (0.0, 0.02)], 12);
}

pub fn disc(k: &mut Kit, y: f32, z: f32, r: f32, col: Color, n: usize, start: f32) {
    k.paint(col, S::Paint, 0.45).plate(v(0.0, y, z), &polygon(n, r, start), 0.012);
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
    for (z, r, c) in [(0.045, 0.415, candy(238, 238, 234)), (0.053, 0.388, candy(184, 26, 34)), (0.038, 0.415, candy(140, 144, 144))] {
        disc(k, 2.32, z, r, c, 8, PI / 8.0);
    }
    say(k, m, v(0.0, 2.32, 0.065), Quat::IDENTITY, (0.58, 0.24), "STOP", [184, 26, 34], WHITE);
}

pub fn give_way(k: &mut Kit, m: &mut Marks, st: &Street) {
    let word = match land(st.country) { Land::Us => "YIELD", Land::Gb => "GIVE WAY", _ => "" };
    post(k, 2.55);
    for (z, r, c) in [(0.045, 0.52, candy(190, 26, 34)), (0.053, 0.34, candy(244, 244, 240)), (0.038, 0.52, candy(140, 144, 144))] {
        disc(k, 2.3, z, r, c, 3, -FRAC_PI_2);
    }
    if !word.is_empty() {
        say(k, m, v(0.0, 2.4, 0.065), Quat::IDENTITY, (0.35, 0.13), word, WHITE, INK);
    }
}

pub fn speed_sign(k: &mut Kit, m: &mut Marks, st: &Street, zone: bool) {
    let height = st.height(2.3).clamp(1.2, 4.0);
    let american = land(st.country) == Land::Us;
    post(k, height + if zone || american { 0.5 } else { 0.35 });
    if zone || american {
        k.paint(candy(244, 244, 240), S::Paint, 0.45).plate(v(0.0, height, 0.045), &rounded(0.62, 0.8, 0.05), 0.012)
            .paint(candy(28, 28, 30), S::Paint, 0.45)
            .boxes(&[(v(0.0, height + 0.375, 0.053), v(0.54, 0.012, 0.004)), (v(0.0, height - 0.375, 0.053), v(0.54, 0.012, 0.004))])
            .pair_x(0.285, height, 0.053, v(0.012, 0.68, 0.004));
    }
    let mid = height - if zone { 0.07 } else if american { 0.14 } else { 0.0 };
    if !american {
        let r = if zone { 0.26 } else { 0.32 };
        disc(k, mid, 0.05, r, candy(196, 26, 34), 28, 0.0);
        disc(k, mid, 0.058, r * 0.78, candy(246, 246, 242), 28, 0.0);
    }
    let limit = st.detail.and_then(|d| d.speed_limit_kph).unwrap_or(if american { 40 } else { 50 });
    let number = if matches!(st.country, "US" | "GB") { (limit as f32 / 8.04672).round() as u16 * 5 } else { limit };
    let mut line = |y: f32, z: f32, w: f32, h: f32, text: &str| say(k, m, v(0.0, y, z), Quat::IDENTITY, (w, h), text, WHITE, INK);
    line(mid, 0.072, if american { 0.48 } else { 0.28 }, if american { 0.42 } else { 0.24 }, &number.to_string());
    if zone {
        line(height + 0.29, 0.06, 0.5, 0.13, "ZONE");
    } else if american {
        line(height + 0.28, 0.06, 0.52, 0.16, "SPEED");
        line(height + 0.13, 0.06, 0.52, 0.16, "LIMIT");
    }
}

pub fn prop(k: &mut Kit, m: &mut Marks, kind: PropKind, st: &Street) {
    let (region, seed) = (st.map.region.as_str(), st.seed);
    let fixture = match kind {
        PropKind::Bin => {
            let charcoal = candy(54, 57, 59);
            let col: Color = match region {
                "na_east" | "na_west" => pick(&[charcoal, charcoal, candy(38, 84, 148), candy(44, 92, 58)], seed >> 5),
                "uk_ireland" => pick(&[charcoal, charcoal, candy(44, 92, 58), candy(38, 84, 148), candy(96, 66, 48)], seed >> 5),
                _ => charcoal,
            };
            let lid = if region == "europe_central" { pick(&[candy(232, 180, 30), candy(40, 84, 150), candy(96, 66, 48), charcoal], seed >> 9) } else { shade(col, 0.85) };
            return wheelie(k, 1.04, col, lid, false);
        }
        PropKind::Dumpster => return dumpster(k, v(3.0, 1.4, 1.4), pick(&[candy(48, 92, 62), candy(52, 82, 122), candy(92, 96, 92)], seed >> 5)),
        PropKind::Compost => return compost(k, 1.0, 0.8),
        PropKind::Mailbox => return mailbox(k, pick(&[candy(44, 46, 48), candy(226, 226, 220), candy(44, 66, 104)], seed >> 4)),
        PropKind::GreaseTrap => return grease_trap(k),
        PropKind::PalletStack => return pallet_stack(k, seed),
        PropKind::CrateStack => return crate_stack(k, seed),
        PropKind::ExhaustVent => return exhaust_vent(k),
        PropKind::FallenLog => return fallen_log(k, seed),
        PropKind::RockPile => return rock_pile(k, seed),
        PropKind::Burrow => return burrow(k),
        PropKind::StreetSign => return,
        k => match k.fixture() { Some(f) => f, None => return },
    };
    fixtures::fixture(k, m, fixture, st);
}

pub fn compost(k: &mut Kit, size: f32, h: f32) {
    let w = size * 0.5 - 0.04;
    k.paint(shade(OAK, 0.6), S::Timber, 0.1).pair_x(w, h * 0.5, -w, v(0.07, h, 0.07)).pair_x(w, h * 0.5, w, v(0.07, h, 0.07));
    let n = (h / 0.13) as i32;
    for i in 0..n {
        let y = 0.07 + i as f32 * (h - 0.1) / n as f32;
        k.paint(shade(OAK, 0.62 + 0.06 * (i % 3) as f32), S::Timber, 0.9)
            .pair_x(w + 0.045, y, 0.0, v(0.022, 0.095, size))
            .boxed(v(0.0, y, -(w + 0.045)), v(size, 0.095, 0.022));
        if i < n - 2 {
            k.boxed(v(0.0, y, w + 0.045), v(size, 0.095, 0.022));
        }
    }
    k.paint(candy(86, 62, 44), S::Litter, 0.0).round(v(0.0, h * 0.36, 0.0), v(size - 0.06, h * 0.72, size - 0.06), 0.08, Quat::IDENTITY)
        .paint(candy(96, 90, 52), S::Litter, 0.0).ball(v(0.05, h * 0.7, -0.05), v(size * 0.38, h * 0.16, size * 0.36));
}

pub fn planter(k: &mut Kit, size: f32, h: f32) {
    let rows = (h / 0.14).round().max(1.0);
    for i in 0..rows as i32 {
        let y = h * (i as f32 + 0.5) / rows;
        k.paint(shade(OAK, 0.72 + 0.06 * (i % 2) as f32), S::Timber, 0.9)
            .pair_x(size * 0.5, y, 0.0, v(0.05, h / rows - 0.008, size))
            .boxes(&[(v(0.0, y, -size * 0.5), v(size + 0.05, h / rows - 0.008, 0.05)), (v(0.0, y, size * 0.5), v(size + 0.05, h / rows - 0.008, 0.05))]);
    }
    k.paint(candy(70, 50, 38), S::Soil, 0.0).boxed(Vec3::Y * (h - 0.06), v(size - 0.04, 0.06, size - 0.04));
}

pub fn chair(k: &mut Kit, w: f32, h: f32, look: u32) {
    let seat = h * 0.47;
    match look % 3 {
        0 => {
            for i in 0..6 {
                let x = w * ((i as f32 + 0.5) / 6.0 - 0.5);
                k.paint(shade(OAK, 0.95 + 0.04 * (i % 2) as f32), S::Timber, 0.1)
                    .boxed(v(x, seat, 0.0), v(w * 0.14, 0.024, w * 0.9))
                    .turned(v(x, seat + (h - seat) * 0.52, -w * 0.5), v(w * 0.14, h - seat, 0.022), Quat::from_rotation_x(-0.22));
            }
            k.paint(shade(OAK, 0.85), S::Timber, 0.1)
                .pair_x(w * 0.5, seat * 0.72, w * 0.4, v(0.05, seat * 1.44, 0.05))
                .pair_x(w * 0.5, seat * 0.9, 0.0, v(0.03, 0.06, w * 0.8));
            for s in [-1.0f32, 1.0] {
                k.turned(v(s * w * 0.5, h * 0.5, -w * 0.47), v(0.05, h, 0.05), Quat::from_rotation_x(-0.14))
                    .round(v(s * w * 0.5, seat * 1.46, 0.0), v(0.085, 0.03, w), 0.01, Quat::IDENTITY);
            }
        }
        1 => {
            k.paint(candy(226, 226, 220), S::Plastic, 0.45)
                .round(v(0.0, seat, 0.02), v(w * 0.92, 0.03, w * 0.9), 0.014, Quat::from_rotation_x(0.05))
                .round(v(0.0, h * 0.97, -w * 0.57), v(w * 0.8, 0.09, 0.02), 0.009, Quat::from_rotation_x(-0.24));
            for i in 0..5 {
                let x = (i as f32 - 2.0) * w * 0.19;
                k.round(v(x, seat + (h - seat) * 0.5, -w * 0.46 + x.abs() * 0.12), v(w * 0.14, (h - seat) * (1.0 - x.abs() * 0.5), 0.016), 0.007, Quat::from_rotation_x(-0.24));
            }
            for s in [-1.0f32, 1.0] {
                for z in [-1.0f32, 1.0] {
                    k.taper(v(s * w * 0.5, 0.0, z * w * 0.46), v(s * w * 0.43, seat * if z > 0.0 { 1.45 } else { 1.0 }, z * w * 0.38), 0.022, 0.03, 8);
                }
                k.round(v(s * w * 0.46, seat * 1.46, -0.02), v(0.065, 0.024, w * 0.94), 0.011, Quat::IDENTITY);
            }
        }
        _ => {
            k.paint(candy(44, 50, 50), S::Paint, 0.4);
            for s in [-1.0f32, 1.0] {
                k.curve(v(s * w * 0.48, 0.0, w * 0.45), v(s * w * 0.48, seat * 1.2, w * 0.5), v(s * w * 0.48, seat * 1.45, w * 0.2), 0.012)
                    .rod(v(s * w * 0.48, seat * 1.45, w * 0.2), v(s * w * 0.46, seat * 1.5, -w * 0.4), 0.012)
                    .curve(v(s * w * 0.46, 0.0, -w * 0.5), v(s * w * 0.44, seat, -w * 0.36), v(s * w * 0.42, h, -w * 0.58), 0.012);
            }
            k.rod(v(-w * 0.42, h, -w * 0.58), v(w * 0.42, h, -w * 0.58), 0.012).ring(Vec3::Y * seat, w * 0.45, 0.012, Vec3::Y);
            for i in 0..9 {
                let x = (i as f32 - 4.0) * w * 0.1;
                let z = (0.2 * w * w - x * x).max(0.0).sqrt();
                k.rod(v(x, seat, -z), v(x, seat, z), 0.006).rod(v(x, seat + 0.02, -w * 0.4), v(x, h, -w * 0.58), 0.006);
            }
        }
    }
}

pub fn table(k: &mut Kit, r: f32, h: f32, look: u32) {
    if look.is_multiple_of(3) {
        k.slat_run(v(0.0, h - 0.016, -4.0 * r * 0.2), Vec3::Z * (r * 0.2), 9, v(r * 1.9, 0.032, r * 0.185), 0.0, Quat::IDENTITY, |k, i| {
            k.paint(shade(OAK, 0.94 + 0.04 * (i % 3) as f32), S::Timber, 0.9);
        })
        .paint(shade(OAK, 0.82), S::Timber, 0.1)
        .pair_x(0.8 * r, h * 0.48, -0.75 * r, v(0.07, h * 0.96, 0.07))
        .pair_x(0.8 * r, h * 0.48, 0.75 * r, v(0.07, h * 0.96, 0.07))
        .pair_x(0.8 * r, h - 0.07, 0.0, v(0.04, 0.08, r * 1.5))
        .boxes(&[(v(0.0, h - 0.07, -0.75 * r), v(r * 1.6, 0.08, 0.04)), (v(0.0, h - 0.07, 0.75 * r), v(r * 1.6, 0.08, 0.04))]);
    } else {
        let col = if look % 3 == 1 { candy(226, 226, 220) } else { candy(44, 50, 50) };
        k.paint(col, S::Paint, 0.4).turn(Vec3::ZERO, Vec3::Y, &[(0.03, 0.1), (0.028, h - 0.05)], 12);
        for i in 0..4 {
            let d = Quat::from_rotation_y(i as f32 * FRAC_PI_2) * Vec3::X;
            k.curve(d * r * 0.62 + Vec3::Y * 0.02, d * r * 0.2 + Vec3::Y * 0.04, Vec3::Y * 0.26, 0.018);
        }
        k.turn(Vec3::Y * (h - 0.05), Vec3::Y, &[(r * 0.3, 0.0), (r * 0.94, 0.018), (r, 0.024), (r, 0.046), (r * 0.985, 0.052), (0.0, 0.052)], 36)
            .paint(shade(col, 0.8), S::Paint, 0.35).ring(Vec3::Y * (h + 0.002), r * 0.72, 0.006, Vec3::Y);
    }
}

pub fn bbq(k: &mut Kit, r: f32, h: f32, gas: bool) {
    if gas {
        let w = r * 1.5;
        k.paint(candy(38, 40, 42), S::Paint, 0.4).boxed(v(0.0, h * 0.34, 0.0), v(w * 1.3, h * 0.56, r * 1.5))
            .paint(STEEL, S::Chrome, 0.35).boxes(&[(v(0.0, h * 0.66, r * 0.8), v(w * 1.3, 0.1, 0.06)), (v(0.0, h * 0.68, 0.0), v(w * 1.3, 0.1, r * 1.5))])
            .pair_x(w * 0.65 + 0.16, h * 0.71, 0.0, v(0.3, 0.03, r * 1.3))
            .paint(candy(34, 36, 38), S::Paint, 0.3).dome_extrude(h * 0.73, r * 0.76, h * 0.26, 10, -w * 0.63, w * 0.63)
            .paint(STEEL, S::Chrome, 0.25).rod(v(-w * 0.45, h * 0.82, r * 0.86), v(w * 0.45, h * 0.82, r * 0.86), 0.014)
            .paint(DARK, S::Plastic, 0.4);
        for i in 0..3 {
            k.turn(v((i as f32 - 1.0) * w * 0.35, h * 0.66, r * 0.83), Vec3::Z, &[(0.03, 0.0), (0.026, 0.03), (0.0, 0.032)], 12);
        }
        k.paint(DARK, S::Rubber, 0.0);
        for x in [-0.55f32, 0.55] {
            k.turn(v(x * w, 0.06, -r * 0.5), Vec3::X, &[(0.0, -0.02), (0.06, -0.02), (0.06, 0.02), (0.0, 0.02)], 14)
                .boxed(v(x * w, 0.03, r * 0.5), v(0.04, 0.06, 0.04));
        }
        return;
    }
    k.paint(STEEL, S::Chrome, 0.35);
    for i in 0..3 {
        let a = i as f32 * TAU / 3.0 + 0.5;
        let d = v(a.cos(), 0.0, a.sin());
        k.rod(d * r * 0.95, d * r * 0.5 + Vec3::Y * h * 0.6, 0.014);
        if i < 2 {
            k.paint(DARK, S::Rubber, 0.0).turn(d * r * 0.95 + Vec3::Y * 0.07, d, &[(0.0, -0.015), (0.07, -0.015), (0.07, 0.015), (0.0, 0.015)], 16)
                .paint(STEEL, S::Chrome, 0.35);
        }
    }
    k.turn(Vec3::Y * h * 0.3, Vec3::Y, &[(r * 0.45, 0.0), (r * 0.48, 0.012), (0.0, 0.014)], 18)
        .paint(candy(20, 21, 23), S::Paint, 0.18)
        .turn(Vec3::Y * h * 0.52, Vec3::Y, &[(0.0, 0.0), (r * 0.5, 0.02), (r * 0.86, h * 0.1), (r, h * 0.2), (r * 1.02, h * 0.215)], 28)
        .turn(Vec3::Y * h * 0.735, Vec3::Y, &[(r * 1.03, 0.0), (r, h * 0.02), (r * 0.9, h * 0.11), (r * 0.6, h * 0.18), (r * 0.2, h * 0.21), (0.0, h * 0.213)], 28)
        .paint(OAK, S::Timber, 0.9).round(Vec3::Y * h * 0.985, v(0.16, 0.026, 0.03), 0.01, Quat::IDENTITY)
        .paint(STEEL, S::Chrome, 0.35).rod(v(-0.06, h * 0.94, 0.0), v(-0.06, h * 0.98, 0.0), 0.007).rod(v(0.06, h * 0.94, 0.0), v(0.06, h * 0.98, 0.0), 0.007);
}

pub fn kennel(k: &mut Kit, w: f32, h: f32) {
    let (d, wall, eave) = (w * 1.25, 0.03, h * 0.64);
    let n = (eave / 0.11).ceil() as i32;
    for i in 0..n {
        let (y, t) = ((i as f32 + 0.5) * eave / n as f32, eave / n as f32 * 0.96);
        k.paint(shade(candy(150, 72, 52), 0.94 + 0.05 * (i % 3) as f32), S::Timber, 0.9)
            .pair_x(w * 0.5 - wall * 0.5, y, 0.0, v(wall, t, d))
            .boxed(v(0.0, y, -d * 0.5 + wall * 0.5), v(w, t, wall));
        if y > h * 0.48 { k.boxed(v(0.0, y, d * 0.5 - wall * 0.5), v(w, t, wall)); } else { k.pair_x(w * 0.365, y, d * 0.5 - wall * 0.5, v(w * 0.27, t, wall)); }
    }
    k.paint(candy(150, 72, 52), S::Timber, 0.1);
    for z in [-d * 0.5 + wall * 0.5, d * 0.5 - wall * 0.5] {
        k.plate(v(0.0, eave, z), &[(-w * 0.5, 0.0), (w * 0.5, 0.0), (0.0, h - eave - 0.03)], wall);
    }
    k.paint(candy(18, 14, 12), S::Plain, 0.0).boxed(v(0.0, h * 0.26, d * 0.5 - 0.09), v(w * 0.46, h * 0.5, 0.01))
        .paint(candy(120, 90, 60), S::Timber, 0.9).boxed(Vec3::Y * 0.02, v(w * 0.95, 0.04, d * 0.97))
        .paint(candy(236, 232, 222), S::Paint, 0.5).pair_x(w * 0.25, h * 0.25, d * 0.5 + 0.008, v(0.05, h * 0.5, 0.024))
        .boxed(v(0.0, h * 0.5, d * 0.5 + 0.008), v(w * 0.5 + 0.1, 0.05, 0.028))
        .paint(candy(86, 88, 92), S::Shingle, 0.0);
    let (slope, run) = (((h - eave) / (w * 0.5)).atan(), (w * 0.5).hypot(h - eave) + 0.1);
    for s in [-1.0f32, 1.0] {
        k.turned(v(s * (run * 0.5 * slope.cos() - 0.005), h + 0.015 - run * 0.5 * slope.sin(), 0.0), v(run, 0.035, d + 0.18), Quat::from_rotation_z(-s * slope));
    }
    k.paint(candy(220, 190, 120), S::Paint, 0.5).boxed(v(0.0, h * 0.66, d * 0.5 + 0.01), v(w * 0.34, 0.08, 0.012));
}

pub fn airer(k: &mut Kit, r: f32, h: f32) {
    let hub = Vec3::Y * (h * 0.62);
    k.paint(STEEL, S::Galvanised, 0.0).taper(Vec3::ZERO, Vec3::Y * h, 0.026, 0.022, 12);
    for i in 0..4 {
        let a = i as f32 * FRAC_PI_2 + 0.4;
        let tip = v(a.cos() * r, h * 0.95, a.sin() * r);
        k.rod(hub + Vec3::Y * 0.06, tip, 0.012).rod(Vec3::Y * h, hub * 0.4 + (Vec3::Y * 0.06 + tip) * 0.6, 0.004);
    }
    k.paint(candy(230, 232, 226), S::Plastic, 0.5);
    for ring in [0.35f32, 0.52, 0.69, 0.86, 1.0] {
        let pts: Vec<Vec3> = (0..=4).map(|i| { let a = i as f32 * FRAC_PI_2 + 0.4; hub + Vec3::Y * 0.06 + (v(a.cos() * r, h * 0.95, a.sin() * r) - hub - Vec3::Y * 0.06) * ring }).collect();
        k.tube(&pts, 0.004, 4);
    }
    for (i, col) in [candy(230, 230, 226), candy(70, 108, 160), candy(196, 84, 74)].into_iter().enumerate() {
        let a = i as f32 * FRAC_PI_2 + 0.4;
        let (p, q) = (v(a.cos() * r, h * 0.95, a.sin() * r), v((a + FRAC_PI_2).cos() * r, h * 0.95, (a + FRAC_PI_2).sin() * r));
        k.paint(col, S::Fabric, 0.0).round((p + q) * 0.5 - Vec3::Y * 0.3, v(r * 0.75, 0.58, 0.012), 0.005, Quat::from_rotation_y((-(q - p).z).atan2((q - p).x)));
    }
}

pub fn bowls(k: &mut Kit) {
    for (x, fill) in [(-0.12f32, rgb(150, 96, 56)), (0.12, rgb(96, 130, 150))] {
        k.paint(candy(190, 192, 196), S::Chrome, 0.25)
            .turn(v(x, 0.0, 0.0), Vec3::Y, &[(0.1, 0.0), (0.104, 0.012), (0.088, 0.06), (0.084, 0.064), (0.078, 0.06), (0.07, 0.03)], 22)
            .paint(fill, if x < 0.0 { S::Gravel } else { S::Glass }, 0.05)
            .turn(v(x, 0.03, 0.0), Vec3::Y, &[(0.074, 0.0), (0.074, 0.012), (0.0, if x < 0.0 { 0.03 } else { 0.012 })], 18);
    }
}

pub fn grease_trap(k: &mut Kit) {
    k.paint(candy(94, 98, 102), S::Metal, 0.35)
        .boxed(v(0.0, 0.42, 0.0), v(1.06, 0.84, 0.84))
        .paint(candy(62, 66, 70), S::Metal, 0.2)
        .boxed(v(0.0, 0.86, 0.0), v(1.12, 0.06, 0.90))
        .pair_x(0.46, 0.90, 0.36, v(0.06, 0.05, 0.06))
        .pair_x(0.46, 0.90, -0.36, v(0.06, 0.05, 0.06))
        .paint(candy(44, 38, 30), S::Glass, 0.1)
        .boxed(v(0.0, 0.895, 0.0), v(0.75, 0.01, 0.55))
        .paint(STEEL, S::Galvanised, 0.0)
        .rod(v(-0.53, 0.62, 0.0), v(-0.72, 0.62, 0.0), 0.04)
        .rod(v(0.53, 0.28, 0.0), v(0.72, 0.28, 0.0), 0.04);
}

pub fn pallet_stack(k: &mut Kit, seed: u32) {
    let tiers = 4 + (seed % 3) as i32;
    for t in 0..tiers {
        let y = t as f32 * 0.15;
        let twist = ((sim::map::vary(t as f32, 1.0, seed) % 11) as f32 - 5.0) * 0.012;
        k.within(v(0.0, y, 0.0), Quat::from_rotation_y(twist), |k| {
            k.paint(shade(OAK, 0.82 + 0.05 * (t % 3) as f32), S::Timber, 0.9);
            for sx in [-0.52f32, 0.0, 0.52] {
                for sz in [-0.42f32, 0.0, 0.42] {
                    k.boxed(v(sx, 0.055, sz), v(0.11, 0.09, 0.11));
                }
            }
            for i in 0..6 {
                let z = (i as f32 / 5.0 - 0.5) * 0.92;
                k.boxed(v(0.0, 0.12, z), v(1.2, 0.026, 0.11));
            }
            for sz in [-0.42f32, 0.0, 0.42] {
                k.boxed(v(0.0, 0.012, sz), v(1.2, 0.022, 0.10));
            }
        });
    }
}

pub fn crate_stack(k: &mut Kit, seed: u32) {
    let cols = [candy(46, 98, 152), candy(182, 62, 46), candy(54, 128, 72), candy(166, 126, 74)];
    for (idx, (x, y, z)) in [(-0.28f32, 0.18, -0.22), (0.28, 0.18, -0.22), (-0.26, 0.18, 0.24), (0.26, 0.18, 0.24), (-0.26, 0.54, -0.18), (0.24, 0.54, 0.16), (0.0, 0.90, -0.02)].into_iter().enumerate() {
        let col = cols[(seed as usize + idx) % cols.len()];
        k.paint(col, if idx % 3 == 0 { S::Timber } else { S::Plastic }, 0.35)
            .boxed(v(x, y, z), v(0.48, 0.34, 0.40))
            .paint(shade(col, 0.72), S::Plain, 0.0)
            .boxed(v(x, y + 0.16, z), v(0.40, 0.04, 0.32));
    }
}

pub fn exhaust_vent(k: &mut Kit) {
    k.paint(STEEL, S::Galvanised, 0.1)
        .boxed(v(0.0, 0.45, 0.0), v(0.86, 0.88, 0.68))
        .taper(v(0.0, 0.88, -0.1), v(0.0, 2.2, -0.1), 0.20, 0.18, 10)
        .paint(candy(54, 58, 62), S::Metal, 0.2);
    for i in 0..5 {
        k.boxed(v(0.0, 0.18 + i as f32 * 0.13, 0.35), v(0.70, 0.04, 0.03));
    }
}

pub fn fallen_log(k: &mut Kit, seed: u32) {
    let len = 2.2 + (seed % 7) as f32 * 0.18;
    let r = 0.22 + (seed % 4) as f32 * 0.025;
    k.paint(candy(92, 72, 54), S::Bark, 0.2)
        .taper(v(-len * 0.5, r * 0.82, 0.0), v(len * 0.5, r * 0.76, 0.0), r, r * 0.84, 12)
        .taper(v(-len * 0.12, r * 0.95, 0.04), v(len * 0.08, r * 1.55, 0.28), r * 0.35, r * 0.16, 8)
        .paint(candy(168, 134, 92), S::Plain, 0.0)
        .turn(v(-len * 0.5, r * 0.82, 0.0), -Vec3::X, &[(r * 0.88, 0.0), (0.0, 0.01)], 10)
        .paint(candy(24, 18, 14), S::Plain, 0.0)
        .turn(v(len * 0.5, r * 0.76, 0.0), Vec3::X, &[(r * 0.55, 0.0), (0.0, 0.01)], 10)
        .paint(candy(72, 106, 52), S::Litter, 0.0)
        .ball(v(-len * 0.18, r * 1.48, -0.04), v(0.45, 0.08, 0.22));
}

pub fn rock_pile(k: &mut Kit, seed: u32) {
    let stones = [
        (v(0.0, 0.24, 0.0), v(0.55, 0.36, 0.48)),
        (v(-0.42, 0.18, 0.24), v(0.42, 0.28, 0.38)),
        (v(0.40, 0.20, 0.22), v(0.44, 0.30, 0.36)),
        (v(0.18, 0.18, -0.36), v(0.48, 0.28, 0.34)),
        (v(-0.28, 0.16, -0.30), v(0.38, 0.24, 0.34)),
        (v(-0.08, 0.46, 0.05), v(0.36, 0.24, 0.30)),
    ];
    for (i, (p, sz)) in stones.into_iter().enumerate() {
        let tone = 0.82 + 0.12 * ((seed + i as u32 * 5) % 4) as f32;
        k.paint(shade(candy(126, 124, 118), tone), S::Concrete, 0.0).ball(p, sz);
    }
}

pub fn burrow(k: &mut Kit) {
    k.paint(candy(98, 76, 54), S::Soil, 0.0)
        .ball(v(0.0, 0.12, -0.12), v(0.68, 0.24, 0.58))
        .paint(candy(18, 14, 12), S::Plain, 0.0)
        .turn(v(0.0, 0.12, 0.22), Vec3::Z, &[(0.19, 0.0), (0.16, 0.04), (0.0, 0.05)], 14)
        .paint(candy(74, 96, 48), S::Litter, 0.0)
        .ball(v(-0.28, 0.20, -0.18), v(0.28, 0.10, 0.24));
}

pub fn bird_feeder(k: &mut Kit, h: f32) {
    let top = h.clamp(1.2, 1.9);
    k.paint(candy(54, 56, 58), S::Metal, 0.25)
        .taper(Vec3::ZERO, Vec3::Y * (top - 0.34), 0.022, 0.022, 10)
        .paint(OAK, S::Timber, 0.9)
        .boxed(v(0.0, top - 0.32, 0.0), v(0.34, 0.03, 0.34))
        .paint(candy(206, 186, 122), S::Gravel, 0.0)
        .taper(v(0.0, top - 0.30, 0.0), v(0.0, top - 0.08, 0.0), 0.075, 0.075, 12)
        .paint(candy(56, 98, 66), S::Paint, 0.35)
        .turn(v(0.0, top - 0.08, 0.0), Vec3::Y, &[(0.22, 0.0), (0.15, 0.06), (0.0, 0.12)], 12);
    for sx in [-0.14f32, 0.14] {
        k.paint(OAK, S::Timber, 0.9).rod(v(sx, top - 0.26, 0.0), v(sx * 1.4, top - 0.26, 0.0), 0.009);
    }
}

pub fn bird_bath(k: &mut Kit, h: f32) {
    let top = h.clamp(0.55, 0.95);
    k.paint(candy(184, 180, 172), S::Concrete, 0.0)
        .turn(Vec3::ZERO, Vec3::Y, &[(0.22, 0.0), (0.18, 0.07), (0.09, 0.14), (0.075, top - 0.14), (0.12, top - 0.09), (0.34, top - 0.03), (0.35, top), (0.31, top), (0.26, top - 0.05), (0.0, top - 0.06)], 24)
        .paint(candy(74, 148, 174), S::Glass, 0.08)
        .turn(v(0.0, top - 0.035, 0.0), Vec3::Y, &[(0.28, 0.0), (0.0, 0.005)], 20);
}

pub fn food_caddy(k: &mut Kit, open: bool) {
    let green = candy(42, 108, 64);
    k.paint(green, S::Plastic, 0.4)
        .round(v(0.0, 0.16, 0.0), v(0.32, 0.30, 0.28), 0.02, Quat::IDENTITY)
        .paint(shade(green, 0.85), S::Plastic, 0.4)
        .turned(
            if open { v(0.0, 0.42, -0.14) } else { v(0.0, 0.32, 0.0) },
            v(0.34, 0.04, 0.30),
            if open { Quat::from_rotation_x(-1.15) } else { Quat::IDENTITY },
        )
        .paint(DARK, S::Plastic, 0.5)
        .rod(v(-0.17, 0.24, 0.0), v(-0.17, 0.36, 0.08), 0.01)
        .rod(v(0.17, 0.24, 0.0), v(0.17, 0.36, 0.08), 0.01)
        .rod(v(-0.17, 0.36, 0.08), v(0.17, 0.36, 0.08), 0.01);
}

pub fn compost_tumbler(k: &mut Kit, open: bool) {
    k.paint(DARK, S::Metal, 0.3);
    for sx in [-0.42f32, 0.42] {
        k.rod(v(sx, 0.0, -0.34), v(sx, 0.72, 0.0), 0.022)
            .rod(v(sx, 0.0, 0.34), v(sx, 0.72, 0.0), 0.022);
    }
    k.rod(v(-0.46, 0.72, 0.0), v(0.46, 0.72, 0.0), 0.025)
        .paint(candy(40, 44, 46), S::Plastic, 0.45)
        .turn(v(-0.36, 0.72, 0.0), Vec3::X, &[(0.0, 0.0), (0.34, 0.02), (0.36, 0.36), (0.34, 0.70), (0.0, 0.72)], 18);
    if open {
        k.paint(candy(78, 58, 40), S::Litter, 0.0).boxed(v(0.0, 1.04, 0.14), v(0.32, 0.06, 0.22));
    }
}

pub fn chicken_coop(k: &mut Kit) {
    let wood = candy(164, 114, 72);
    k.paint(shade(wood, 0.85), S::Timber, 0.1);
    for sx in [-0.72f32, 0.72] {
        for sz in [-0.48f32, 0.48] {
            k.boxed(v(sx, 0.45, sz), v(0.07, 0.90, 0.07));
        }
    }
    k.paint(wood, S::Timber, 0.9)
        .boxed(v(-0.28, 0.76, 0.0), v(0.88, 0.62, 0.96))
        .boxed(v(-0.80, 0.64, 0.0), v(0.28, 0.34, 0.64))
        .paint(candy(82, 86, 90), S::Shingle, 0.0)
        .turned(v(-0.28, 1.15, 0.0), v(1.06, 0.05, 1.12), Quat::from_rotation_x(0.14))
        .paint(shade(wood, 0.9), S::Timber, 0.9)
        .turned(v(0.28, 0.24, 0.0), v(0.46, 0.03, 0.24), Quat::from_rotation_z(-0.55))
        .paint(STEEL, S::Galvanised, 0.0);
    for i in 0..5 {
        let x = 0.18 + i as f32 * 0.13;
        k.rod(v(x, 0.0, 0.48), v(x, 0.86, 0.48), 0.008)
            .rod(v(x, 0.0, -0.48), v(x, 0.86, -0.48), 0.008);
    }
    k.rod(v(0.16, 0.86, 0.48), v(0.72, 0.86, 0.48), 0.015)
        .rod(v(0.16, 0.86, -0.48), v(0.72, 0.86, -0.48), 0.015);
}

pub fn wheelbarrow(k: &mut Kit) {
    k.paint(candy(44, 104, 62), S::Metal, 0.35)
        .boxed(v(0.05, 0.44, 0.0), v(0.68, 0.26, 0.52))
        .paint(DARK, S::Rubber, 0.0)
        .turn(v(0.46, 0.18, 0.0), Vec3::Z, &[(0.0, -0.045), (0.18, -0.045), (0.18, 0.045), (0.0, 0.045)], 16)
        .paint(OAK, S::Timber, 0.9);
    for sz in [-0.22f32, 0.22] {
        k.rod(v(-0.52, 0.46, sz), v(0.46, 0.18, sz * 0.45), 0.022)
            .rod(v(-0.22, 0.0, sz), v(-0.18, 0.34, sz), 0.018);
    }
}

pub fn garden_bike(k: &mut Kit, look: u32) {
    let frame = [candy(182, 46, 42), candy(42, 92, 154), candy(52, 128, 76), candy(218, 168, 36)][(look % 4) as usize];
    k.paint(DARK, S::Rubber, 0.0);
    for sx in [-0.52f32, 0.52] {
        k.ring(v(sx, 0.33, 0.0), 0.32, 0.028, Vec3::Z);
    }
    k.paint(frame, S::Metal, 0.3)
        .rod(v(-0.52, 0.33, 0.0), v(-0.08, 0.35, 0.0), 0.018)
        .rod(v(-0.08, 0.35, 0.0), v(0.42, 0.72, 0.0), 0.018)
        .rod(v(-0.08, 0.35, 0.0), v(-0.16, 0.78, 0.0), 0.018)
        .rod(v(-0.16, 0.72, 0.0), v(0.42, 0.72, 0.0), 0.018)
        .rod(v(0.52, 0.33, 0.0), v(0.40, 0.86, 0.0), 0.018)
        .paint(DARK, S::Plastic, 0.4)
        .boxed(v(-0.18, 0.82, 0.0), v(0.22, 0.06, 0.12))
        .rod(v(0.40, 0.86, -0.24), v(0.40, 0.86, 0.24), 0.015);
}

pub fn garden_hose(k: &mut Kit) {
    k.paint(DARK, S::Metal, 0.3)
        .boxed(v(0.0, 0.20, 0.0), v(0.32, 0.40, 0.26))
        .paint(candy(44, 136, 72), S::Plastic, 0.35);
    for i in 0..4 {
        k.ring(v(0.0, 0.22, 0.0), 0.16 + i as f32 * 0.022, 0.014, Vec3::X);
    }
}

pub fn patio_umbrella(k: &mut Kit, h: f32, look: u32) {
    let top = h.clamp(2.0, 2.5);
    let col = [candy(186, 56, 48), candy(46, 98, 146), candy(52, 118, 74), candy(224, 212, 184)][(look % 4) as usize];
    k.paint(candy(86, 86, 88), S::Concrete, 0.0)
        .turn(Vec3::ZERO, Vec3::Y, &[(0.26, 0.0), (0.24, 0.08), (0.05, 0.10)], 16)
        .paint(STEEL, S::Galvanised, 0.1)
        .taper(v(0.0, 0.08, 0.0), v(0.0, top, 0.0), 0.024, 0.022, 10)
        .paint(col, S::Fabric, 0.0)
        .turn(v(0.0, top - 0.32, 0.0), Vec3::Y, &[(1.15, 0.0), (0.78, 0.22), (0.0, 0.36)], 10);
}
