use std::f32::consts::{FRAC_1_SQRT_2, FRAC_PI_2, FRAC_PI_4, PI, TAU};

use area::FixtureKind as F;
use bevy::prelude::*;
use sim::map::{cabinet_size, land, Land};

use crate::engine::look;
use crate::flora::plant::{clump, Plant};
use crate::kit::{polygon, rounded, Kit};
use crate::paint::{candy, shade};
use crate::props::{self, disc, pick, post, Marks, Street, DARK, IRON, OAK, STEEL};
use crate::signs::{ink_for, SignFace};
use crate::surface::Surface as S;

pub type Rgb = [u8; 3];
pub const WHITE: Rgb = [244, 244, 240];
pub const INK: Rgb = [24, 24, 26];
pub const RED: Rgb = [192, 28, 36];
pub const BLUE: Rgb = [24, 74, 152];
const GREEN: Rgb = [18, 104, 66];
const YELLOW: Rgb = [246, 196, 22];

pub fn col([r, g, b]: Rgb) -> Color {
    candy(r, g, b)
}

const FLAT: Quat = Quat::from_xyzw(-FRAC_1_SQRT_2, 0.0, 0.0, FRAC_1_SQRT_2);
const FRONT: Quat = Quat::IDENTITY;
const BACK: Quat = Quat::from_xyzw(0.0, 1.0, 0.0, 0.0);

#[allow(clippy::too_many_arguments)]
pub fn say(k: &Kit, m: &mut Marks, c: Vec3, q: Quat, size: (f32, f32), text: &str, bg: Rgb, fg: Rgb) {
    let at = |x: f32, y: f32| k.p(c + q * Vec3::new(x * size.0 * 0.5, y * size.1 * 0.5, 0.0));
    m.signs.push(SignFace { corners: [at(-1.0, -1.0), at(1.0, -1.0), at(1.0, 1.0), at(-1.0, 1.0)], normal: k.q * (q * Vec3::Z), text: text.into(), bg, fg, serif: false, caps: false });
}

fn board(k: &mut Kit, m: &mut Marks, c: Vec3, size: (f32, f32), text: &str, bg: Rgb, fg: Rgb) {
    k.paint(col(bg), S::Paint, 0.45);
    k.plate(c, &rounded(size.0, size.1, size.1.min(size.0) * 0.12), 0.016);
    for (z, q) in [(0.011, FRONT), (-0.011, BACK)] {
        say(k, m, c + Vec3::Z * z, q, (size.0 * 0.86, size.1 * 0.8), text, bg, fg);
    }
}

pub fn pane(m: &mut Marks, k: &Kit, c: Vec3, u: Vec3, v: Vec3, tint: Color) {
    m.glass.colour(tint);
    let p = |x: f32, y: f32| k.p(c + u * x + v * y);
    let out = k.q * u.cross(v);
    m.glass.quad(p(-1.0, -1.0), p(1.0, -1.0), p(1.0, 1.0), p(-1.0, 1.0), out);
}

const CLEAR: Color = Color::srgba(0.72, 0.84, 0.86, 0.22);

fn light(k: &Kit, m: &mut Marks, c: Vec3, size: Vec3) {
    m.glow.colour(look::WINDOW_GLOW.colour());
    let at = k.p(c);
    m.glow.cuboid(at, size, k.yaw());
    m.lamps.push(at);
}

fn streetlight(k: &mut Kit, m: &mut Marks, st: &Street) {
    let us = land(st.country) == Land::Us;
    let tall = st.height(if us { 7.0 } else { 6.0 }).clamp(2.0, 20.0);
    match st.model() {
        "gas" | "gaslight" => gas_lamp(k, m, tall.min(4.2)),
        _ if tall < 4.6 && land(st.country) == Land::Gb => gas_lamp(k, m, tall),
        _ if tall < 4.6 => post_top(k, m, tall),
        _ => props::lamp(k, m.glow, m.lamps, tall, if us { 1.5 } else { 0.75 }, st.median),
    }
}

fn gas_lamp(k: &mut Kit, m: &mut Marks, tall: f32) {
    let h = tall - 0.75;
    k.paint(candy(28, 44, 36), S::Paint, 0.45);
    k.turn(Vec3::ZERO, Vec3::Y, &[(0.17, 0.0), (0.17, 0.12), (0.14, 0.16), (0.11, 0.6), (0.13, 0.64), (0.13, 0.7), (0.08, 0.76), (0.055, 1.2), (0.06, 1.24), (0.045, 1.3), (0.035, h - 0.05), (0.06, h), (0.03, h + 0.04)], 16);
    k.rod(Vec3::new(-0.32, h - 0.32, 0.0), Vec3::new(0.32, h - 0.32, 0.0), 0.015);
    for s in [-1.0f32, 1.0] {
        k.ball(Vec3::new(s * 0.32, h - 0.32, 0.0), Vec3::splat(0.028));
        k.curve(Vec3::new(s * 0.03, h, 0.0), Vec3::new(s * 0.18, h + 0.02, 0.0), Vec3::new(s * 0.12, h + 0.14, 0.0), 0.012);
    }
    for a in 0..4 {
        let d = Quat::from_rotation_y(a as f32 * FRAC_PI_2 + FRAC_PI_4) * Vec3::X;
        k.rod(d * 0.17 + Vec3::Y * (h + 0.1), d * 0.28 + Vec3::Y * (h + 0.52), 0.012);
        let n = Quat::from_rotation_y(a as f32 * FRAC_PI_2) * Vec3::X;
        pane(m, k, n * 0.16 + Vec3::Y * (h + 0.31), Vec3::new(-n.z, 0.0, n.x) * 0.15, Vec3::Y * 0.2 + n * 0.035, Color::srgba(0.95, 0.93, 0.82, 0.35));
    }
    k.frustum(Vec3::Y * (h + 0.07), &[(0.1, 0.1, 0.0), (0.13, 0.13, 0.02), (0.13, 0.13, 0.05)]);
    k.frustum(Vec3::Y * (h + 0.5), &[(0.22, 0.22, 0.0), (0.22, 0.22, 0.03), (0.1, 0.1, 0.14), (0.1, 0.1, 0.19), (0.12, 0.12, 0.2), (0.03, 0.03, 0.26)]);
    k.ball(Vec3::Y * (h + 0.79), Vec3::splat(0.035));
    light(k, m, Vec3::Y * (h + 0.3), Vec3::new(0.08, 0.16, 0.08));
}

fn post_top(k: &mut Kit, m: &mut Marks, tall: f32) {
    k.paint(candy(86, 92, 92), S::Paint, 0.5);
    k.turn(Vec3::ZERO, Vec3::Y, &[(0.09, 0.0), (0.09, 0.9), (0.06, 0.95), (0.045, tall - 0.45)], 14);
    k.paint(candy(52, 56, 58), S::Paint, 0.45);
    k.turn(Vec3::Y * (tall - 0.45), Vec3::Y, &[(0.07, 0.0), (0.11, 0.05), (0.11, 0.08)], 18);
    for a in 0..3 {
        let d = Quat::from_rotation_y(a as f32 * TAU / 3.0) * Vec3::X * 0.13;
        k.rod(d * 0.8 + Vec3::Y * (tall - 0.4), d * 1.5 + Vec3::Y * (tall - 0.06), 0.01);
    }
    k.turn(Vec3::Y * (tall - 0.08), Vec3::Y, &[(0.08, -0.02), (0.3, 0.0), (0.3, 0.02), (0.12, 0.08), (0.0, 0.1)], 22);
    for a in 0..8 {
        let n = Quat::from_rotation_y(a as f32 * FRAC_PI_4) * Vec3::X;
        pane(m, k, n * 0.13 + Vec3::Y * (tall - 0.23), Vec3::new(-n.z, 0.0, n.x) * 0.056, Vec3::Y * 0.14 + n * 0.02, Color::srgba(0.95, 0.95, 0.9, 0.35));
    }
    light(k, m, Vec3::Y * (tall - 0.14), Vec3::new(0.14, 0.04, 0.14));
}

fn hydrant(k: &mut Kit, m: &mut Marks, st: &Street) {
    match land(st.country) {
        Land::Us => {
            let (c, cap) = if st.map.region == "na_west" { (candy(232, 190, 50), candy(236, 236, 230)) } else { (candy(188, 34, 32), candy(206, 208, 206)) };
            props::hydrant(k, c, cap);
        }
        Land::Fr => {
            k.paint(candy(196, 26, 30), S::Paint, 0.35);
            k.turn(Vec3::ZERO, Vec3::Y, &[(0.16, 0.0), (0.16, 0.06), (0.13, 0.08), (0.13, 0.78), (0.17, 0.8), (0.17, 0.9), (0.14, 0.96), (0.06, 1.0), (0.0, 1.01)], 24);
            k.paint(STEEL, S::Chrome, 0.35);
            k.turn(Vec3::new(0.0, 0.5, 0.1), Vec3::Z, &[(0.08, 0.0), (0.08, 0.1), (0.06, 0.12), (0.0, 0.13)], 18);
            for x in [-1.0f32, 1.0] {
                k.turn(Vec3::new(x * 0.1, 0.52, 0.0), Vec3::X * x, &[(0.05, 0.0), (0.05, 0.1), (0.035, 0.12), (0.0, 0.13)], 16);
            }
            say(k, m, Vec3::new(0.0, 0.7, 0.136), FRONT, (0.14, 0.08), "BI 100", WHITE, INK);
        }
        l => {
            k.paint(IRON, S::Galvanised, 0.0);
            k.boxed(Vec3::new(0.0, 0.006, 0.45), Vec3::new(0.4, 0.016, 0.28));
            let (bg, fg) = match l { Land::Gb => (YELLOW, INK), Land::Nl => ([30, 80, 160], WHITE), _ => (WHITE, INK) };
            k.paint(candy(120, 122, 118), S::Concrete, 0.0);
            k.boxed(Vec3::new(0.0, 0.4, 0.0), Vec3::new(0.12, 0.8, 0.1));
            k.paint(if l == Land::De { col(RED) } else { col(bg) }, S::Paint, 0.4);
            k.plate(Vec3::new(0.0, 0.7, 0.056), &rounded(0.29, 0.32, 0.02), 0.012);
            say(k, m, Vec3::new(0.0, 0.76, 0.064), FRONT, (0.25, 0.14), if l == Land::De { "H 100" } else { "H" }, bg, fg);
            say(k, m, Vec3::new(0.0, 0.63, 0.064), FRONT, (0.25, 0.1), if l == Land::Gb { "100  2" } else { "2,4" }, bg, fg);
        }
    }
}

fn sign_post(k: &mut Kit, m: &mut Marks, st: &Street, kind: F) {
    let (text, model, walk) = (st.text(), st.model(), kind == F::Crossing);
    post(k, 2.6);
    let back = |k: &mut Kit, pts: &[(f32, f32)], y: f32| {
        k.paint(candy(140, 144, 144), S::Paint, 0.45);
        k.plate(Vec3::new(0.0, y, 0.037), pts, 0.006);
    };
    let warn = walk || model.starts_with('W') || (text.is_empty() && st.seed & 1 == 0);
    if land(st.country) == Land::Us {
        if warn {
            back(k, &polygon(4, 0.54, 0.0), 2.15);
            let amber: Rgb = if walk { [202, 226, 30] } else { [244, 184, 20] };
            disc(k, 2.15, 0.046, 0.54, col(INK), 4, 0.0);
            disc(k, 2.15, 0.052, 0.5, col(amber), 4, 0.0);
            if text.is_empty() {
                walker(k, Vec3::new(0.0, 2.13, 0.062), 0.46);
            } else {
                say(k, m, Vec3::new(0.0, 2.15, 0.062), FRONT, (0.56, 0.2), text, amber, INK);
            }
            return;
        }
        let low = text.to_lowercase();
        let fg = if low.contains("hour") { GREEN } else if low.contains("no ") || low.contains("tow") || low.contains("parking") { RED } else { INK };
        let words: Vec<&str> = if text.is_empty() { vec!["NO", "PARKING"] } else { text.split_whitespace().take(8).collect() };
        let h = 0.16 * words.len().div_ceil(2) as f32 + 0.12;
        back(k, &rounded(0.46, h, 0.04), 2.1);
        for (z, w, c) in [(0.045, 0.46, fg), (0.05, 0.44, WHITE)] {
            k.paint(col(c), S::Paint, 0.45);
            k.plate(Vec3::new(0.0, 2.1, z), &rounded(w, h - 0.46 + w, 0.04), 0.008);
        }
        for (i, row) in words.chunks(2).enumerate() {
            say(k, m, Vec3::new(0.0, 2.1 + h * 0.5 - 0.14 - i as f32 * 0.16, 0.06), FRONT, (0.39, 0.14), &row.join(" "), WHITE, fg);
        }
        return;
    }
    if walk {
        back(k, &rounded(0.62, 0.62, 0.05), 2.2);
        k.paint(col(BLUE), S::Paint, 0.45);
        k.plate(Vec3::new(0.0, 2.2, 0.048), &rounded(0.62, 0.62, 0.05), 0.01);
        disc(k, 2.13, 0.056, 0.3, col(WHITE), 3, FRAC_PI_2);
        walker(k, Vec3::new(0.0, 2.12, 0.064), 0.26);
    } else if warn {
        back(k, &polygon(3, 0.42, FRAC_PI_2), 2.2);
        disc(k, 2.2, 0.046, 0.42, col(RED), 3, FRAC_PI_2);
        disc(k, 2.2, 0.053, 0.31, col(WHITE), 3, FRAC_PI_2);
        k.paint(col(INK), S::Paint, 0.4);
        k.boxed(Vec3::new(0.0, 2.24, 0.062), Vec3::new(0.05, 0.17, 0.006));
        k.boxed(Vec3::new(0.0, 2.09, 0.062), Vec3::new(0.05, 0.05, 0.006));
    } else {
        let (rim, mid) = pick(&[(RED, WHITE), (RED, BLUE), (BLUE, BLUE)], st.seed >> 3);
        back(k, &polygon(28, 0.3, 0.0), 2.25);
        disc(k, 2.25, 0.046, 0.3, col(rim), 28, 0.0);
        disc(k, 2.25, 0.052, if rim == mid { 0.28 } else { 0.22 }, col(mid), 28, 0.0);
        if rim == BLUE {
            k.paint(col(WHITE), S::Paint, 0.45);
            k.boxed(Vec3::new(0.0, 2.2, 0.061), Vec3::new(0.06, 0.24, 0.006));
            k.plate(Vec3::new(0.0, 2.35, 0.061), &polygon(3, 0.11, FRAC_PI_2), 0.006);
        } else if mid == BLUE {
            k.paint(col(RED), S::Paint, 0.45);
            k.turned(Vec3::new(0.0, 2.25, 0.061), Vec3::new(0.46, 0.055, 0.006), Quat::from_rotation_z(-FRAC_PI_4));
        }
        if !text.is_empty() {
            board(k, m, Vec3::new(0.0, 1.78, 0.05), (0.5, 0.2), text, WHITE, INK);
        }
    }
}

pub fn walker(k: &mut Kit, c: Vec3, h: f32) {
    k.paint(col(INK), S::Paint, 0.45);
    k.plate(c + Vec3::Y * h * 0.4, &polygon(14, h * 0.1, 0.0), 0.005);
    for (a, b, w) in [((0.0, 0.27), (-0.02, -0.04), 0.14), ((-0.02, -0.02), (-0.2, -0.46), 0.09), ((0.0, -0.02), (0.17, -0.46), 0.09), ((0.02, 0.22), (-0.2, -0.02), 0.065), ((0.0, 0.22), (0.2, 0.02), 0.065)] {
        let (p, q) = (Vec2::from(a) * h, Vec2::from(b) * h);
        let d = q - p;
        k.turned(c + ((p + q) * 0.5).extend(0.0), Vec3::new(w * h, d.length() + w * h * 0.4, 0.005), Quat::from_rotation_z(-d.x.atan2(d.y)));
    }
}

fn beacon(k: &mut Kit, m: &mut Marks) {
    for i in 0..9 {
        k.paint(if i % 2 == 0 { col(INK) } else { col(WHITE) }, S::Paint, 0.4);
        k.turn(Vec3::Y * (i as f32 * 0.33), Vec3::Y, &[(0.052, 0.0), (0.052, 0.33)], 16);
    }
    k.paint(col(INK), S::Paint, 0.4);
    k.turn(Vec3::Y * 2.97, Vec3::Y, &[(0.06, 0.0), (0.08, 0.06), (0.04, 0.08)], 16);
    k.paint(candy(250, 150, 20), S::Plastic, 0.3);
    k.ball(Vec3::Y * 3.2, Vec3::splat(0.17));
    m.glow.colour(candy(255, 160, 40));
    let at = k.p(Vec3::Y * 3.2);
    m.glow.blob_smooth(at, Vec3::splat(0.15), 8, 12);
}

fn name_sign(k: &mut Kit, m: &mut Marks, st: &Street) {
    let text = st.text();
    let w = (0.32 + 0.075 * text.chars().count() as f32).clamp(0.7, 1.8);
    let l = land(st.country);
    if l == Land::Gb {
        k.paint(candy(40, 42, 42), S::Paint, 0.4);
        for x in [-0.4f32, 0.4] {
            k.boxed(Vec3::new(x * w, 0.4, -0.02), Vec3::new(0.06, 0.8, 0.06));
        }
        k.paint(col(INK), S::Paint, 0.4);
        k.boxed(Vec3::new(0.0, 0.72, 0.02), Vec3::new(w, 0.24, 0.02));
        say(k, m, Vec3::new(0.0, 0.72, 0.032), FRONT, (w - 0.04, 0.2), &text.to_uppercase(), WHITE, INK);
        return;
    }
    let (bg, fg) = match l { Land::Us => (GREEN, WHITE), Land::De => (WHITE, INK), _ => (BLUE, WHITE) };
    post(k, 2.5);
    board(k, m, Vec3::new(if l == Land::Us { 0.0 } else { w * 0.5 - 0.03 }, 2.61, 0.0), (w, 0.18), text, bg, fg);
}

fn tactile(k: &mut Kit, l: Land, w: f32, d: f32, y: f32) {
    let c = match l { Land::Us => candy(214, 160, 30), Land::Gb => candy(202, 176, 128), _ => candy(226, 224, 216) };
    k.paint(c, S::Concrete, 0.3);
    k.slab(Vec3::Y * (y - 0.012), Vec3::new(w, 0.03, d));
    if matches!(l, Land::Us | Land::Gb) {
        let gap = 0.066;
        let (nx, nz) = ((w / gap) as i32 - 1, (d / gap) as i32 - 1);
        for (i, j) in (0..nx).flat_map(|i| (0..nz).map(move |j| (i, j))) {
            k.turn(Vec3::new((i as f32 - (nx - 1) as f32 * 0.5) * gap, y + 0.002, (j as f32 - (nz - 1) as f32 * 0.5) * gap), Vec3::Y, &[(0.018, 0.0), (0.012, 0.007), (0.0, 0.008)], 6);
        }
    } else {
        let n = (w / 0.06) as i32;
        for i in 0..n {
            k.boxed(Vec3::new((i as f32 + 0.5) * 0.06 - w * 0.5, y + 0.004, 0.0), Vec3::new(0.026, 0.008, d - 0.03));
        }
    }
}

fn kerb_ramp(k: &mut Kit, l: Land) {
    let (w, d, h) = (1.3f32, 1.1f32, 0.1f32);
    k.paint(candy(176, 172, 164), S::Concrete, 0.0);
    k.extrude(&[(-d * 0.5, 0.0), (-d * 0.5, h), (d * 0.5, 0.015), (d * 0.5, 0.0)], -w * 0.5, w * 0.5);
    for s in [-1.0f32, 1.0] {
        let (x0, x1) = (s * w * 0.5, s * (w * 0.5 + 0.5));
        let [a, b, c, e, f, g] = [(x0, 0.016, 0.5), (x0, h, -0.5), (x1, h, -0.5), (x1, h, 0.5), (x1, 0.0, 0.5), (x0, 0.0, 0.5)].map(|(x, y, z)| k.p(Vec3::new(x, y, z * d)));
        k.g.tri(a, b, e, Vec3::Y);
        k.g.tri(b, c, e, Vec3::Y);
        let out = k.q * Vec3::Z;
        k.g.quad(a, e, f, g, out);
    }
    k.within(Vec3::new(0.0, 0.05, 0.1), Quat::from_rotation_x((h - 0.015).atan2(d)), |k| tactile(k, l, w - 0.1, 0.62, 0.012));
}

fn calming(k: &mut Kit, st: &Street) {
    let w = st.map.roads.iter().map(|r| (sim::map::dist_to_way(st.pos, r), r.width)).filter(|r| r.0 < 6.0).min_by(|a, b| a.0.total_cmp(&b.0)).map_or(5.5, |r| r.1);
    let arrows = |k: &mut Kit, z: f32, y: f32, t: f32| {
        k.paint(candy(232, 232, 226), S::Plain, 0.0);
        for (x, s) in [(-0.25f32, 1.0f32), (-0.25, -1.0), (0.25, 1.0), (0.25, -1.0)] {
            k.within(Vec3::new(x * w, y + 0.004, s * z), Quat::from_rotation_x(s * t - FRAC_PI_2), |k| {
                let tip = -s * 0.55;
                k.plate(Vec3::ZERO, &[(-w * 0.1, tip), (w * 0.1, tip), (0.0, -tip)], 0.006);
            });
        }
    };
    match st.model() {
        "cushion" => {
            for x in [-0.25f32, 0.25] {
                k.paint(candy(140, 62, 50), S::BrickPaving, 0.0);
                k.frustum(Vec3::X * x * w, &[(0.85, 1.2, 0.0), (0.55, 0.75, 0.075)]);
                k.paint(candy(236, 236, 230), S::Plain, 0.0);
                for s in [-1.0f32, 1.0] {
                    k.slope(Vec3::new(x * w, 0.042, s * 0.98), Vec3::new(0.3, 0.006, 0.36), Quat::from_rotation_x(s * 0.165));
                }
            }
        }
        "table" => {
            k.paint(candy(150, 84, 64), S::BrickPaving, 0.0);
            let d = 3.2;
            k.extrude(&[(-d - 0.9, 0.0), (-d, 0.09), (d, 0.09), (d + 0.9, 0.0)], -w * 0.5, w * 0.5);
            arrows(k, d + 0.45, 0.052, 0.1);
        }
        "bump" => {
            for i in 0..(w / 0.5) as i32 {
                k.paint(if i % 2 == 0 { candy(34, 34, 34) } else { col(YELLOW) }, S::Rubber, 0.0);
                let x = i as f32 * 0.5 - w * 0.5;
                k.extrude(&[(-0.21, 0.0), (-0.15, 0.04), (-0.05, 0.06), (0.05, 0.06), (0.15, 0.04), (0.21, 0.0)], x, x + 0.5);
            }
        }
        _ => {
            k.paint(candy(58, 57, 58), S::Asphalt, 0.0);
            let prof: Vec<(f32, f32)> = (0..=10).map(|i| { let t = i as f32 / 10.0; (1.85 * (2.0 * t - 1.0), 0.095 * (PI * t).sin()) }).collect();
            k.extrude(&prof, -w * 0.5, w * 0.5);
            arrows(k, 1.2, 0.06, 0.11);
        }
    }
}

fn bollard(k: &mut Kit, st: &Street) {
    match land(st.country) {
        Land::Us => {
            k.paint(candy(240, 190, 30), S::Paint, 0.5);
            k.turn(Vec3::ZERO, Vec3::Y, &[(0.085, 0.0), (0.085, 0.95), (0.07, 1.0), (0.0, 1.03)], 20);
        }
        Land::Gb => {
            k.paint(col(INK), S::Paint, 0.35);
            k.turn(Vec3::ZERO, Vec3::Y, &[(0.13, 0.0), (0.13, 0.12), (0.1, 0.16), (0.085, 0.72), (0.11, 0.76), (0.11, 0.8), (0.075, 0.84), (0.1, 0.9), (0.06, 0.98), (0.0, 1.0)], 20);
            k.paint(candy(214, 172, 70), S::Paint, 0.35);
            k.turn(Vec3::Y * 0.765, Vec3::Y, &[(0.114, 0.0), (0.114, 0.03)], 20);
        }
        Land::Fr => {
            k.paint(candy(42, 58, 50), S::Paint, 0.4);
            k.turn(Vec3::ZERO, Vec3::Y, &[(0.07, 0.0), (0.07, 0.08), (0.045, 0.1), (0.04, 0.95), (0.06, 0.98), (0.04, 1.0)], 18);
            k.ball(Vec3::Y * 1.07, Vec3::splat(0.075));
        }
        l => {
            let (a, b) = if l == Land::Nl { ([120, 34, 30], WHITE) } else { (WHITE, RED) };
            for i in 0..5 {
                k.paint(col(if i % 2 == 0 { a } else { b }), S::Paint, 0.4);
                k.turn(Vec3::Y * (i as f32 * 0.19), Vec3::Y, &[(0.055, 0.0), (0.055, 0.19)], 18);
            }
            k.paint(col(b), S::Paint, 0.4);
            k.turn(Vec3::Y * 0.95, Vec3::Y, &[(0.055, 0.0), (0.04, 0.03), (0.0, 0.04)], 18);
        }
    }
}

fn gate(k: &mut Kit, st: &Street) {
    if st.model() == "kissing_gate" {
        k.paint(STEEL, S::Galvanised, 0.0);
        let hoop: Vec<Vec3> = (0..=12).map(|i| { let a = PI * i as f32 / 12.0; Vec3::new(a.cos() * 0.75, 0.0, -a.sin() * 0.75) }).collect();
        for y in [0.2, 0.55, 0.9, 1.2] {
            k.tube(&hoop.iter().map(|p| *p + Vec3::Y * y).collect::<Vec<_>>(), 0.02, 8);
        }
        for i in [0, 4, 8, 12] {
            k.rod(hoop[i], hoop[i] + Vec3::Y * 1.2, 0.028);
        }
        k.paint(candy(96, 66, 44), S::Timber, 0.9);
        for y in [0.2, 0.45, 0.7, 0.95, 1.18] {
            k.boxed(Vec3::new(0.0, y, -0.16), Vec3::new(0.03, 0.09, 1.0));
        }
        for (z, h) in [(0.34, 1.35), (-0.64, 1.24)] {
            k.boxed(Vec3::new(0.0, h * 0.5, z), Vec3::new(0.09, h, 0.09));
        }
        for x in [-0.95f32, 0.95] {
            k.boxed(Vec3::new(x, 0.66, 0.0), Vec3::new(0.11, 1.32, 0.11));
        }
        return;
    }
    let gb = land(st.country) == Land::Gb;
    let w = if gb { 3.0 } else { 2.4 };
    let (c, s) = if gb || st.seed & 1 == 0 { (shade(OAK, 0.72), S::Timber) } else { (candy(52, 78, 60), S::Paint) };
    k.paint(c, s, 0.1);
    for x in [-1.0f32, 1.0] {
        k.boxed(Vec3::new(x * (w * 0.5 + 0.1), 0.68, 0.0), Vec3::new(0.16, 1.36, 0.16));
    }
    k.boxed(Vec3::new(-w * 0.5 + 0.06, 0.66, 0.0), Vec3::new(0.08, 1.2, 0.07));
    k.boxed(Vec3::new(w * 0.5 - 0.06, 0.62, 0.0), Vec3::new(0.08, 1.06, 0.07));
    k.paint(c, s, 0.9);
    for y in [0.18, 0.38, 0.6, 0.84, 1.1] {
        k.boxed(Vec3::new(0.0, y, 0.0), Vec3::new(w - 0.06, 0.08, 0.03));
    }
    let d = Vec2::new(w - 0.1, 0.92);
    k.turned(Vec3::new(0.0, 0.64, 0.03), Vec3::new(d.length(), 0.08, 0.028), Quat::from_rotation_z((d.y / d.x).atan()));
    k.paint(STEEL, S::Galvanised, 0.0);
    for y in [0.3, 1.1] {
        k.boxed(Vec3::new(-w * 0.5 - 0.02, y, 0.04), Vec3::new(0.3, 0.04, 0.02));
    }
    k.boxed(Vec3::new(w * 0.5 + 0.01, 1.0, 0.05), Vec3::new(0.16, 0.03, 0.02));
}

fn lift_gate(k: &mut Kit) {
    k.paint(candy(240, 190, 40), S::Paint, 0.4);
    k.round(Vec3::new(0.0, 0.55, 0.0), Vec3::new(0.36, 1.1, 0.3), 0.03, FRONT);
    k.paint(DARK, S::Plastic, 0.5);
    k.round(Vec3::new(0.0, 1.13, 0.0), Vec3::new(0.4, 0.08, 0.34), 0.02, FRONT);
    k.boxed(Vec3::new(0.0, 0.7, 0.152), Vec3::new(0.18, 0.26, 0.01));
    for i in 0..10 {
        k.paint(col(if i % 2 == 0 { WHITE } else { RED }), S::Paint, 0.4);
        k.boxed(Vec3::new(0.1 + 0.4 * i as f32, 0.92, 0.2), Vec3::new(0.4, 0.11, 0.05));
    }
    k.paint(STEEL, S::Galvanised, 0.0);
    k.boxed(Vec3::new(4.0, 0.45, 0.2), Vec3::new(0.08, 0.9, 0.08));
    k.turn(Vec3::new(0.0, 0.92, 0.15), Vec3::Z, &[(0.09, 0.0), (0.09, 0.08), (0.0, 0.085)], 18);
}

pub fn hoop(k: &mut Kit, c: Vec3, w: f32, h: f32, r: f32, axis: Vec3) {
    let b = (w * 0.28).min(0.16);
    let mut pts = vec![c - axis * w * 0.5];
    for s in [-1.0f32, 1.0] {
        for i in 0..=5 {
            let a = if s < 0.0 { PI } else { FRAC_PI_2 } - i as f32 / 5.0 * FRAC_PI_2;
            pts.push(c + axis * (s * (w * 0.5 - b) + a.cos() * b) + Vec3::Y * (h - b + a.sin() * b));
        }
    }
    pts.push(c + axis * w * 0.5);
    k.tube(&pts, r, 10);
}

fn cycle_barrier(k: &mut Kit) {
    for (x, z) in [(-0.6, -0.75), (0.6, 0.75)] {
        k.paint(STEEL, S::Galvanised, 0.0);
        hoop(k, Vec3::new(x, 0.0, z), 1.2, 1.05, 0.026, Vec3::X);
        k.rod(Vec3::new(x - 0.6, 0.55, z), Vec3::new(x + 0.6, 0.55, z), 0.022);
        k.paint(col(RED), S::Paint, 0.4);
        for d in [-0.3f32, 0.0, 0.3] {
            k.rod(Vec3::new(x + d - 0.07, 1.05, z), Vec3::new(x + d + 0.07, 1.05, z), 0.03);
        }
    }
}

fn stop_post(k: &mut Kit, m: &mut Marks, st: &Street, tram: bool) {
    let name = st.text();
    let l = land(st.country);
    match l {
        Land::De => {
            post(k, 2.75);
            for z in [0.05, -0.05] {
                disc(k, 2.45, z, 0.25, candy(20, 120, 70), 28, 0.0);
                disc(k, 2.45, z * 1.1, 0.21, col(YELLOW), 28, 0.0);
            }
            for (z, q) in [(0.064, FRONT), (-0.064, BACK)] {
                say(k, m, Vec3::new(0.0, 2.45, z), q, (0.17, 0.24), "H", YELLOW, [10, 104, 58]);
            }
            board(k, m, Vec3::new(0.0, 2.08, 0.05), (0.62, 0.18), if name.is_empty() { if tram { "Tram" } else { "Bus" } } else { name }, YELLOW, INK);
        }
        Land::Gb => {
            post(k, 2.9);
            board(k, m, Vec3::new(0.26, 2.6, 0.0), (0.46, 0.16), if tram { "TRAM" } else { "BUS STOP" }, RED, WHITE);
            k.paint(col(WHITE), S::Paint, 0.4);
            k.plate(Vec3::new(0.26, 2.38, 0.0), &rounded(0.46, 0.28, 0.03), 0.016);
            for (z, q) in [(0.012, FRONT), (-0.012, BACK)] {
                say(k, m, Vec3::new(0.26, 2.43, z), q, (0.4, 0.09), if name.is_empty() { "Towards town" } else { name }, WHITE, INK);
                say(k, m, Vec3::new(0.26, 2.31, z), q, (0.3, 0.1), pick(&["3  12", "24", "X7", "108"], st.seed), WHITE, RED);
            }
        }
        Land::Nl => {
            k.paint(candy(246, 198, 24), S::Paint, 0.4);
            k.taper(Vec3::ZERO, Vec3::Y * 2.8, 0.045, 0.045, 14);
            board(k, m, Vec3::new(0.0, 2.55, 0.06), (0.46, 0.46), if tram { "Tram" } else { "Bus" }, BLUE, WHITE);
            board(k, m, Vec3::new(0.0, 2.2, 0.06), (0.62, 0.16), name, WHITE, BLUE);
        }
        Land::Fr => {
            k.paint(candy(66, 74, 78), S::Paint, 0.4);
            k.boxed(Vec3::new(0.0, 1.3, 0.0), Vec3::new(0.36, 2.6, 0.1));
            board(k, m, Vec3::new(0.0, 2.36, 0.07), (0.32, 0.32), if tram { "T" } else { "BUS" }, [0, 130, 120], WHITE);
            board(k, m, Vec3::new(0.0, 2.1, 0.07), (0.34, 0.1), name, WHITE, INK);
        }
        Land::Us => {
            post(k, 2.9);
            board(k, m, Vec3::new(0.0, 2.45, 0.05), (0.42, 0.66), "", BLUE, WHITE);
            say(k, m, Vec3::new(0.0, 2.68, 0.063), FRONT, (0.36, 0.16), if tram { "RAIL" } else { "BUS" }, BLUE, WHITE);
            say(k, m, Vec3::new(0.0, 2.22, 0.063), FRONT, (0.36, 0.14), pick(&["6", "28", "43", "K"], st.seed), BLUE, WHITE);
            if tram { say(k, m, Vec3::new(0.0, 2.45, 0.063), FRONT, (0.3, 0.26), "T", BLUE, WHITE) } else { bus_icon(k, Vec3::new(0.0, 2.45, 0.066), 0.2) }
            return;
        }
    }
    k.paint(candy(60, 64, 66), S::Paint, 0.4);
    k.boxed(Vec3::new(0.0, 1.4, 0.06), Vec3::new(0.34, 0.5, 0.05));
    k.paint(col(WHITE), S::Paint, 0.35);
    k.boxed(Vec3::new(0.0, 1.4, 0.087), Vec3::new(0.29, 0.44, 0.006));
    k.paint(candy(120, 120, 120), S::Paint, 0.4);
    for i in 0..9 {
        k.boxed(Vec3::new(0.0, 1.57 - i as f32 * 0.04, 0.091), Vec3::new(0.24, 0.012, 0.002));
    }
}

fn bus_icon(k: &mut Kit, c: Vec3, s: f32) {
    k.paint(col(WHITE), S::Paint, 0.45);
    k.plate(c, &rounded(s, s * 0.95, s * 0.12), 0.004);
    for x in [-0.3f32, 0.3] {
        k.boxed(c + Vec3::new(x * s, -s * 0.52, 0.0), Vec3::new(s * 0.18, s * 0.14, 0.004));
    }
    k.paint(col(BLUE), S::Paint, 0.45);
    k.plate(c + Vec3::new(0.0, s * 0.12, 0.004), &rounded(s * 0.8, s * 0.36, s * 0.05), 0.004);
    for x in [-0.28f32, 0.28] {
        k.plate(c + Vec3::new(x * s, -s * 0.28, 0.004), &polygon(12, s * 0.08, 0.0), 0.004);
    }
}

fn shelter(k: &mut Kit, m: &mut Marks, st: &Street) {
    let (w, d, h) = (3.6f32, 1.4f32, 2.35f32);
    let half = (w - 0.1) * 0.5;
    let frame = match land(st.country) { Land::Gb => candy(40, 44, 48), Land::Us => candy(34, 60, 52), _ => candy(120, 126, 130) };
    k.paint(frame, S::Paint, 0.4);
    for x in [-half, 0.0, half] {
        k.boxed(Vec3::new(x, h * 0.5, -d * 0.5), Vec3::new(0.08, h, 0.08));
    }
    for x in [-half, half] {
        k.boxed(Vec3::new(x, h * 0.5, d * 0.32), Vec3::new(0.06, h, 0.06));
        k.boxed(Vec3::new(x, h - 0.08, -0.1), Vec3::new(0.06, 0.1, d * 0.85));
    }
    for y in [0.28, h - 0.1] {
        k.boxed(Vec3::new(0.0, y, -d * 0.5), Vec3::new(w, 0.06, 0.05));
    }
    k.round(Vec3::new(0.0, h + 0.05, 0.05), Vec3::new(w + 0.3, 0.12, d + 0.4), 0.04, FRONT);
    for x in [-0.5f32, 0.5] {
        pane(m, k, Vec3::new(x * half, 1.28, -d * 0.5), Vec3::X * (w * 0.23), Vec3::Y * 0.95, CLEAR);
    }
    pane(m, k, Vec3::new(-half, 1.28, -0.1), Vec3::NEG_Z * 0.5, Vec3::Y * 0.95, CLEAR);
    k.round(Vec3::new(half, 1.28, -0.1), Vec3::new(0.14, 1.9, 1.1), 0.03, FRONT);
    k.paint(pick(&[candy(214, 96, 60), candy(60, 130, 170), candy(230, 190, 70)], st.seed), S::Paint, 0.25);
    k.boxed(Vec3::new(half - 0.074, 1.3, -0.1), Vec3::new(0.006, 1.7, 0.98));
    k.paint(candy(244, 240, 230), S::Paint, 0.25);
    k.boxed(Vec3::new(half - 0.078, 1.75, -0.1), Vec3::new(0.006, 0.24, 0.7));
    k.boxed(Vec3::new(half - 0.078, 0.8, -0.1), Vec3::new(0.006, 0.1, 0.5));
    k.paint(STEEL, S::Chrome, 0.4);
    k.round(Vec3::new(-0.3, 0.5, -d * 0.5 + 0.28), Vec3::new(w * 0.6, 0.05, 0.34), 0.02, FRONT);
    for x in [-0.9f32, 0.3] {
        k.rod(Vec3::new(x, 0.0, -d * 0.5 + 0.28), Vec3::new(x, 0.5, -d * 0.5 + 0.28), 0.025);
    }
    if !st.text().is_empty() {
        say(k, m, Vec3::new(0.0, h + 0.05, d * 0.5 + 0.256), FRONT, (1.6, 0.1), st.text(), [38, 40, 44], WHITE);
    }
}

pub fn bench(k: &mut Kit, st: &Street) {
    match land(st.country) {
        Land::Fr => {
            k.paint(candy(30, 66, 48), S::Paint, 0.45);
            for x in [-0.95f32, 0.95] {
                k.curve(Vec3::new(x, 0.0, 0.3), Vec3::new(x, 0.3, 0.06), Vec3::new(x, 0.44, 0.34), 0.028);
                k.curve(Vec3::new(x, 0.0, -0.3), Vec3::new(x, 0.3, -0.06), Vec3::new(x, 0.44, -0.34), 0.028);
                k.rod(Vec3::new(x, 0.42, 0.34), Vec3::new(x, 0.42, -0.34), 0.026);
                k.rod(Vec3::new(x, 0.42, 0.0), Vec3::new(x, 0.9, 0.0), 0.028);
            }
            for s in [-1.0f32, 1.0] {
                for i in 0..3 {
                    k.round(Vec3::new(0.0, 0.46, s * (0.1 + i as f32 * 0.11)), Vec3::new(2.2, 0.035, 0.095), 0.01, FRONT);
                }
                for i in 0..2 {
                    k.round(Vec3::new(0.0, 0.66 + i as f32 * 0.17, s * 0.045), Vec3::new(2.2, 0.12, 0.03), 0.01, FRONT);
                }
            }
        }
        Land::Us => {
            k.paint(candy(34, 58, 46), S::Paint, 0.45);
            for x in [-0.8f32, 0.0, 0.8] {
                k.tube(&[Vec3::new(x, 0.0, 0.2), Vec3::new(x, 0.42, 0.24), Vec3::new(x, 0.42, -0.14), Vec3::new(x, 0.86, -0.3)], 0.026, 8);
                k.rod(Vec3::new(x, 0.42, -0.14), Vec3::new(x, 0.0, -0.3), 0.026);
            }
            for x in [-0.84f32, 0.84] {
                k.curve(Vec3::new(x, 0.42, 0.22), Vec3::new(x, 0.74, 0.28), Vec3::new(x, 0.64, -0.2), 0.02);
            }
            for i in 0..13 {
                let pts = [(0.4, 0.26), (0.455, 0.2), (0.45, -0.12), (0.87, -0.29)].map(|(y, z)| Vec3::new(i as f32 * 0.13 - 0.78, y, z));
                for p in pts.windows(2) {
                    let v = p[1] - p[0];
                    k.turned((p[0] + p[1]) * 0.5, Vec3::new(0.085, 0.012, v.length() + 0.01), Quat::from_rotation_arc(Vec3::Z, v.normalize()));
                }
            }
        }
        Land::De | Land::Nl => {
            k.paint(candy(148, 146, 140), S::Concrete, 0.0);
            for x in [-0.62f32, 0.62] {
                k.round(Vec3::new(x, 0.21, 0.0), Vec3::new(0.14, 0.42, 0.44), 0.03, FRONT);
                k.turned(Vec3::new(x, 0.62, -0.26), Vec3::new(0.05, 0.56, 0.06), Quat::from_rotation_x(-0.2));
            }
            for i in 0..4 {
                k.paint(shade(OAK, 0.8 + 0.05 * (i % 3) as f32), S::Timber, 0.9);
                k.round(Vec3::new(0.0, 0.44, -0.15 + i as f32 * 0.12), Vec3::new(1.8, 0.045, 0.1), 0.012, FRONT);
            }
            for i in 0..3 {
                k.paint(shade(OAK, 0.82), S::Timber, 0.9);
                k.round(Vec3::new(0.0, 0.58 + i as f32 * 0.14, -0.22 - i as f32 * 0.028), Vec3::new(1.8, 0.1, 0.04), 0.012, Quat::from_rotation_x(-0.2));
            }
        }
        Land::Gb => props::bench(k),
    }
}

fn picnic(k: &mut Kit) {
    for i in 0..6 {
        k.paint(shade(OAK, 0.78 + 0.05 * (i % 3) as f32), S::Timber, 0.9);
        k.round(Vec3::new(0.0, 0.75, (i as f32 - 2.5) * 0.125), Vec3::new(1.8, 0.04, 0.115), 0.008, FRONT);
    }
    for s in [-1.0f32, 1.0] {
        for i in 0..2 {
            k.paint(shade(OAK, 0.76), S::Timber, 0.9);
            k.round(Vec3::new(0.0, 0.45, s * (0.66 + i as f32 * 0.14)), Vec3::new(1.8, 0.04, 0.13), 0.008, FRONT);
        }
    }
    k.paint(shade(OAK, 0.68), S::Timber, 0.1);
    for x in [-0.62f32, 0.62] {
        k.boxed(Vec3::new(x, 0.4, 0.0), Vec3::new(0.045, 0.1, 1.56));
        k.boxed(Vec3::new(x, 0.69, 0.0), Vec3::new(0.045, 0.1, 0.7));
        for s in [-1.0f32, 1.0] {
            k.turned(Vec3::new(x + 0.045, 0.37, s * 0.47), Vec3::new(0.045, 0.85, 0.1), Quat::from_rotation_x(-s * 0.5));
        }
    }
}

fn waste_bin(k: &mut Kit, m: &mut Marks, st: &Street) {
    if st.model() == "container" {
        let word = match land(st.country) { Land::Nl => "REST", Land::De => "RESTMÜLL", Land::Fr => "ORDURES", _ => "WASTE" };
        return underground(k, m, word, [84, 90, 92]);
    }
    match land(st.country) {
        Land::Gb => {
            k.paint(candy(20, 24, 24), S::Paint, 0.35);
            k.turn(Vec3::ZERO, Vec3::Y, &[(0.24, 0.0), (0.27, 0.04), (0.27, 0.12), (0.255, 0.16), (0.255, 0.82), (0.275, 0.84), (0.275, 0.9)], 28);
            k.turn(Vec3::Y * 1.14, Vec3::Y, &[(0.275, 0.0), (0.285, 0.04), (0.24, 0.12), (0.12, 0.18), (0.0, 0.2)], 28);
            for a in 0..4 {
                let q = Quat::from_rotation_y(a as f32 * FRAC_PI_2 + FRAC_PI_4);
                k.turned(q * Vec3::X * 0.25 + Vec3::Y * 1.02, Vec3::new(0.05, 0.26, 0.1), q);
            }
            k.paint(Color::BLACK, S::Plain, 0.0);
            k.turn(Vec3::Y * 0.9, Vec3::Y, &[(0.2, 0.0), (0.2, 0.24)], 18);
            k.paint(candy(214, 172, 70), S::Paint, 0.35);
            for y in [0.2, 0.78] {
                k.turn(Vec3::Y * y, Vec3::Y, &[(0.259, 0.0), (0.259, 0.018)], 28);
            }
            say(k, m, Vec3::new(0.0, 0.56, 0.262), FRONT, (0.26, 0.11), "LITTER", [20, 24, 24], [222, 186, 90]);
        }
        Land::Us => {
            k.paint(candy(30, 34, 34), S::Paint, 0.4);
            for i in 0..26 {
                let d = Quat::from_rotation_y(i as f32 * TAU / 26.0) * Vec3::X;
                k.tube(&[d * 0.25 + Vec3::Y * 0.05, d * 0.27 + Vec3::Y * 0.5, d * 0.31 + Vec3::Y * 0.88], 0.012, 5);
            }
            for (y, r) in [(0.06, 0.255), (0.46, 0.272), (0.88, 0.315)] {
                k.ring(Vec3::Y * y, r, 0.018, Vec3::Y);
            }
            k.turn(Vec3::Y * 0.9, Vec3::Y, &[(0.33, 0.0), (0.33, 0.03), (0.24, 0.14), (0.14, 0.17), (0.13, 0.12)], 26);
            k.paint(candy(16, 18, 18), S::Plastic, 0.6);
            k.turn(Vec3::Y * 0.06, Vec3::Y, &[(0.0, 0.0), (0.21, 0.0), (0.25, 0.84)], 24);
        }
        Land::De => {
            post(k, 1.25);
            k.paint(candy(240, 118, 22), S::Plastic, 0.4);
            k.round(Vec3::new(0.0, 0.8, 0.2), Vec3::new(0.4, 0.7, 0.3), 0.06, Quat::from_rotation_x(0.04));
            k.round(Vec3::new(0.0, 1.17, 0.18), Vec3::new(0.42, 0.06, 0.34), 0.028, Quat::from_rotation_x(0.16));
            k.paint(Color::BLACK, S::Plain, 0.0);
            k.boxed(Vec3::new(0.0, 1.05, 0.345), Vec3::new(0.28, 0.1, 0.02));
            k.paint(col(WHITE), S::Paint, 0.4);
            k.boxed(Vec3::new(0.0, 0.78, 0.352), Vec3::new(0.24, 0.16, 0.01));
        }
        Land::Nl => {
            k.paint(candy(62, 70, 68), S::Paint, 0.4);
            k.round(Vec3::new(0.0, 0.62, 0.0), Vec3::new(0.46, 1.16, 0.46), 0.05, FRONT);
            k.paint(STEEL, S::Chrome, 0.4);
            k.round(Vec3::new(0.0, 1.22, 0.0), Vec3::new(0.48, 0.06, 0.48), 0.02, FRONT);
            k.paint(Color::BLACK, S::Plain, 0.0);
            k.plate(Vec3::new(0.0, 0.95, 0.232), &rounded(0.3, 0.16, 0.07), 0.012);
            k.paint(candy(130, 190, 60), S::Paint, 0.4);
            k.boxed(Vec3::new(0.0, 0.55, 0.232), Vec3::new(0.2, 0.2, 0.008));
            k.paint(DARK, S::Paint, 0.5);
            k.boxed(Vec3::new(0.0, 0.03, 0.0), Vec3::new(0.4, 0.06, 0.4));
        }
        Land::Fr => {
            k.paint(candy(44, 70, 58), S::Paint, 0.4);
            k.taper(Vec3::new(0.0, 0.0, -0.22), Vec3::new(0.0, 1.15, -0.22), 0.035, 0.035, 12);
            k.boxed(Vec3::new(0.0, 1.02, -0.11), Vec3::new(0.05, 0.04, 0.24));
            k.ring(Vec3::Y * 1.02, 0.24, 0.022, Vec3::Y);
            k.turn(Vec3::Y * 1.2, Vec3::Y, &[(0.27, 0.0), (0.27, 0.02), (0.1, 0.07), (0.0, 0.08)], 22);
            k.rod(Vec3::new(0.0, 1.0, -0.22), Vec3::new(0.0, 1.22, -0.2), 0.03);
            k.paint(candy(124, 170, 128), S::Plastic, 0.3);
            k.turn(Vec3::Y * 0.2, Vec3::Y, &[(0.0, 0.0), (0.12, 0.02), (0.2, 0.12), (0.21, 0.4), (0.23, 0.7), (0.245, 0.81)], 14);
        }
    }
}

fn underground(k: &mut Kit, m: &mut Marks, word: &str, bg: Rgb) {
    k.paint(STEEL, S::Galvanised, 0.0);
    k.boxed(Vec3::new(0.0, 0.012, 0.0), Vec3::new(1.7, 0.03, 1.7));
    k.paint(col(bg), S::Paint, 0.4);
    k.round(Vec3::new(0.0, 0.65, 0.0), Vec3::new(0.68, 1.26, 0.62), 0.04, FRONT);
    k.paint(STEEL, S::Chrome, 0.45);
    let drum: Vec<(f32, f32)> = (0..=12).map(|i| { let a = i as f32 / 12.0 * PI; (a.cos() * 0.31, 1.26 + a.sin() * 0.26) }).collect();
    k.extrude(&drum, -0.34, 0.34);
    k.paint(DARK, S::Paint, 0.4);
    k.boxed(Vec3::new(0.0, 1.42, 0.22), Vec3::new(0.44, 0.04, 0.06));
    say(k, m, Vec3::new(0.0, 0.95, 0.314), FRONT, (0.5, 0.14), word, bg, WHITE);
    k.paint(col(WHITE), S::Paint, 0.4);
    k.boxed(Vec3::new(0.0, 0.68, 0.312), Vec3::new(0.3, 0.24, 0.006));
}

fn recycling(k: &mut Kit, m: &mut Marks, st: &Street) {
    let l = land(st.country);
    let set: &[(&str, Rgb)] = match l {
        Land::Nl => &[("GLAS", [196, 178, 30]), ("PAPIER", [30, 92, 160]), ("PLASTIC", [226, 116, 20])],
        Land::Us => &[("RECYCLE", [28, 92, 160]), ("COMPOST", [44, 110, 62])],
        Land::Gb => &[("GREEN GLASS", [40, 112, 66]), ("BROWN GLASS", [120, 78, 48]), ("CLEAR GLASS", [224, 226, 222])],
        Land::Fr => &[("VERRE", [40, 112, 66]), ("PAPIERS", [40, 90, 160])],
        Land::De => &[("GRÜNGLAS", [52, 120, 64]), ("BRAUNGLAS", [122, 80, 48]), ("WEISSGLAS", [226, 228, 224])],
    };
    let gap = match l { Land::Us => 0.8, Land::Nl => 1.9, _ => 1.5 };
    for (i, (word, bg)) in set.iter().enumerate() {
        k.within(Vec3::X * (i as f32 - (set.len() - 1) as f32 * 0.5) * gap, FRONT, |k| match l {
            Land::Nl => underground(k, m, word, *bg),
            Land::Us => {
                props::wheelie(k, 1.08, col(*bg), shade(col(*bg), 0.9));
                say(k, m, Vec3::new(0.0, 0.66, 0.325), Quat::from_rotation_x(-0.09), (0.27, 0.085), word, *bg, WHITE);
            }
            _ => bottle_bank(k, m, word, *bg),
        });
    }
}

fn bottle_bank(k: &mut Kit, m: &mut Marks, word: &str, bg: Rgb) {
    let c = col(bg);
    k.paint(c, S::Plastic, 0.45);
    k.turn(Vec3::ZERO, Vec3::Y, &[(0.5, 0.0), (0.56, 0.04), (0.66, 0.5), (0.66, 0.95), (0.6, 1.25), (0.44, 1.48), (0.22, 1.6), (0.0, 1.63)], 30);
    k.paint(shade(c, 0.6), S::Plastic, 0.5);
    k.turn(Vec3::Y * 0.46, Vec3::Y, &[(0.665, 0.0), (0.675, 0.02), (0.665, 0.04)], 30);
    k.paint(STEEL, S::Galvanised, 0.0);
    k.ring(Vec3::Y * 1.7, 0.09, 0.016, Vec3::Z);
    for (s, q) in [(1.0f32, FRONT), (-1.0, BACK)] {
        k.paint(DARK, S::Rubber, 0.0);
        k.turn(Vec3::new(0.0, 1.14, s * 0.55), Vec3::Z * s, &[(0.13, 0.0), (0.13, 0.1), (0.1, 0.1), (0.1, 0.02), (0.0, 0.02)], 18);
        say(k, m, Vec3::new(0.0, 0.74, s * 0.667), q, (0.26, 0.1), word, bg, ink_for(bg));
    }
}

fn grit_bin(k: &mut Kit, m: &mut Marks) {
    k.paint(candy(244, 192, 20), S::Plastic, 0.5);
    k.round(Vec3::new(0.0, 0.34, 0.0), Vec3::new(0.95, 0.66, 0.62), 0.05, FRONT);
    k.extrude(&[(-0.31, 0.62), (-0.31, 0.78), (0.31, 0.66), (0.31, 0.62)], -0.46, 0.46);
    k.paint(candy(228, 176, 14), S::Plastic, 0.5);
    k.round(Vec3::new(0.0, 0.76, 0.02), Vec3::new(1.04, 0.06, 0.74), 0.025, Quat::from_rotation_x(0.19));
    for x in [-0.3, 0.3] {
        k.boxed(Vec3::new(x, 0.34, 0.316), Vec3::new(0.07, 0.5, 0.02));
    }
    say(k, m, Vec3::new(0.0, 0.42, 0.316), FRONT, (0.46, 0.2), "GRIT", [244, 192, 20], INK);
}

fn post_box(k: &mut Kit, m: &mut Marks, st: &Street) {
    match land(st.country) {
        Land::Nl => {
            k.paint(candy(60, 64, 66), S::Paint, 0.45);
            k.boxed(Vec3::new(0.0, 0.28, 0.0), Vec3::new(0.2, 0.56, 0.2));
            k.paint(candy(240, 120, 20), S::Paint, 0.35);
            k.round(Vec3::new(0.0, 0.98, 0.0), Vec3::new(0.82, 0.86, 0.44), 0.05, FRONT);
            k.paint(DARK, S::Plain, 0.0);
            for x in [-0.2, 0.2] {
                k.boxed(Vec3::new(x, 1.24, 0.222), Vec3::new(0.3, 0.035, 0.008));
            }
            say(k, m, Vec3::new(0.0, 1.06, 0.223), FRONT, (0.46, 0.12), "post", [240, 120, 20], WHITE);
            k.paint(col(WHITE), S::Paint, 0.4);
            k.boxed(Vec3::new(0.0, 0.84, 0.222), Vec3::new(0.56, 0.16, 0.006));
        }
        Land::Fr => {
            let yellow: Rgb = [250, 200, 16];
            k.paint(candy(50, 60, 90), S::Paint, 0.4);
            k.boxed(Vec3::new(0.0, 0.3, 0.0), Vec3::new(0.12, 0.6, 0.12));
            k.boxed(Vec3::new(0.0, 0.015, 0.0), Vec3::new(0.4, 0.03, 0.32));
            k.paint(col(yellow), S::Paint, 0.35);
            k.round(Vec3::new(0.0, 1.02, 0.0), Vec3::new(0.6, 0.88, 0.36), 0.04, FRONT);
            k.paint(DARK, S::Plain, 0.0);
            k.boxed(Vec3::new(0.0, 1.26, 0.182), Vec3::new(0.44, 0.04, 0.008));
            say(k, m, Vec3::new(0.0, 1.12, 0.183), FRONT, (0.4, 0.12), "LA POSTE", yellow, [30, 50, 120]);
            k.paint(col(WHITE), S::Paint, 0.4);
            k.boxed(Vec3::new(0.0, 0.9, 0.182), Vec3::new(0.3, 0.2, 0.006));
        }
        l => {
            props::postbox(k, l);
            let (c, size, word, bg, fg) = match l {
                Land::Gb => (Vec3::new(0.0, 1.06, 0.258), (0.2, 0.07), "ROYAL MAIL", [176, 20, 28], [240, 220, 150]),
                Land::De => (Vec3::new(0.0, 1.06, 0.158), (0.2, 0.1), "POST", WHITE, INK),
                _ => (Vec3::new(0.0, 0.86, 0.267), (0.38, 0.12), "U.S. MAIL", WHITE, [22, 52, 118]),
            };
            say(k, m, c, FRONT, size, word, bg, fg);
        }
    }
}

fn kiosk_glass(k: &mut Kit, m: &mut Marks) {
    for x in [-1.0f32, 1.0] {
        for z in [-1.0f32, 1.0] {
            k.boxed(Vec3::new(x * 0.45, 1.1, z * 0.45), Vec3::new(0.06, 2.2, 0.06));
        }
        k.boxed(Vec3::new(x * 0.45, 0.2, 0.0), Vec3::new(0.04, 0.2, 0.88));
        pane(m, k, Vec3::new(x * 0.45, 1.2, 0.0), Vec3::Z * 0.42, Vec3::Y * 0.9, CLEAR);
        pane(m, k, Vec3::new(0.0, 1.2, x * 0.45), Vec3::X * 0.42, Vec3::Y * 0.9, CLEAR);
    }
    k.boxed(Vec3::new(0.0, 0.03, 0.0), Vec3::new(0.96, 0.06, 0.96));
}

fn payphone(k: &mut Kit, c: Vec3) {
    k.paint(candy(60, 64, 68), S::Paint, 0.35);
    k.round(c, Vec3::new(0.34, 0.56, 0.16), 0.02, FRONT);
    k.paint(STEEL, S::Chrome, 0.3);
    for i in 0..12 {
        k.boxed(c + Vec3::new(0.02 + (i % 3) as f32 * 0.05, 0.11 - (i / 3) as f32 * 0.05, 0.084), Vec3::new(0.036, 0.034, 0.01));
    }
    k.boxed(c + Vec3::new(0.06, -0.17, 0.084), Vec3::new(0.12, 0.08, 0.01));
    k.paint(Color::BLACK, S::Plastic, 0.4);
    k.tube(&[Vec3::new(-0.1, 0.19, 0.11), Vec3::new(-0.1, 0.15, 0.14), Vec3::new(-0.1, -0.07, 0.14), Vec3::new(-0.1, -0.11, 0.11)].map(|v| c + v), 0.026, 8);
    k.curve(c + Vec3::new(-0.1, -0.11, 0.11), c + Vec3::new(-0.1, -0.45, 0.17), c + Vec3::new(0.0, -0.25, 0.07), 0.01);
}

fn phone_box(k: &mut Kit, m: &mut Marks, st: &Street) {
    match land(st.country) {
        Land::Gb => {
            let red = candy(190, 20, 28);
            k.paint(shade(red, 0.8), S::Paint, 0.35);
            k.boxed(Vec3::Y * 0.06, Vec3::new(0.94, 0.12, 0.94));
            k.paint(red, S::Paint, 0.3);
            for (x, z) in [(-0.4, -0.4), (0.4, -0.4), (0.4, 0.4), (-0.4, 0.4)] {
                k.boxed(Vec3::new(x, 1.12, z), Vec3::new(0.1, 2.0, 0.1));
            }
            k.boxed(Vec3::Y * 2.13, Vec3::new(0.96, 0.08, 0.96));
            k.boxed(Vec3::Y * 2.26, Vec3::new(0.86, 0.2, 0.86));
            let mut arc = vec![(-0.44, 0.0), (0.44, 0.0)];
            arc.extend((0..=10).map(|i| { let t = 1.0 - i as f32 / 5.0; (t * 0.44, 0.06 + 0.1 * (1.0 - t * t)) }));
            for a in 0..4 {
                k.within(Vec3::ZERO, Quat::from_rotation_y(a as f32 * FRAC_PI_2), |k| {
                    k.paint(red, S::Paint, 0.3);
                    k.boxed(Vec3::new(0.0, 0.32, 0.41), Vec3::new(0.72, 0.42, 0.05));
                    k.boxed(Vec3::new(0.0, 2.06, 0.41), Vec3::new(0.72, 0.08, 0.05));
                    if a == 2 {
                        k.boxed(Vec3::new(0.0, 1.25, 0.41), Vec3::new(0.72, 1.6, 0.05));
                    } else {
                        for i in 1..8 {
                            k.boxed(Vec3::new(0.0, 0.53 + i as f32 * 0.187, 0.415), Vec3::new(0.7, 0.022, 0.03));
                        }
                        for x in [-0.22, 0.22] {
                            k.boxed(Vec3::new(x, 1.28, 0.415), Vec3::new(0.022, 1.52, 0.03));
                        }
                        pane(m, k, Vec3::new(0.0, 1.28, 0.4), Vec3::X * 0.35, Vec3::Y * 0.76, Color::srgba(0.8, 0.86, 0.86, 0.3));
                    }
                    k.plate(Vec3::new(0.0, 2.36, 0.4), &arc, 0.06);
                    say(k, m, Vec3::new(0.0, 2.26, 0.434), FRONT, (0.66, 0.12), "TELEPHONE", [240, 238, 230], INK);
                });
            }
            k.paint(red, S::Paint, 0.3);
            k.turn(Vec3::Y * 2.36, Vec3::Y, &[(0.5, 0.0), (0.47, 0.06), (0.38, 0.13), (0.22, 0.18), (0.0, 0.2)], 20);
            payphone(k, Vec3::new(0.0, 1.35, -0.3));
        }
        Land::Us => {
            k.paint(STEEL, S::Chrome, 0.4);
            k.boxed(Vec3::new(0.0, 0.015, 0.0), Vec3::new(0.3, 0.03, 0.3));
            k.boxed(Vec3::new(0.0, 0.6, 0.0), Vec3::new(0.16, 1.2, 0.12));
            k.paint(candy(30, 66, 140), S::Paint, 0.4);
            k.boxed(Vec3::new(0.0, 1.5, -0.1), Vec3::new(0.72, 0.8, 0.05));
            for s in [-1.0f32, 1.0] {
                k.boxed(Vec3::new(s * 0.36, 1.5, 0.08), Vec3::new(0.04, 0.8, 0.4));
            }
            k.boxed(Vec3::new(0.0, 1.92, 0.08), Vec3::new(0.76, 0.18, 0.44));
            say(k, m, Vec3::new(0.0, 1.92, 0.304), FRONT, (0.66, 0.14), "PHONE", [30, 66, 140], WHITE);
            payphone(k, Vec3::new(0.0, 1.45, 0.02));
        }
        l => {
            let (word, bg): (&str, Rgb) = match l { Land::De => ("Telefon", [226, 0, 116]), Land::Nl => ("telefoon", [20, 120, 70]), _ => ("TELEPHONE", [30, 60, 130]) };
            k.paint(candy(170, 174, 176), S::Paint, 0.4);
            kiosk_glass(k, m);
            k.paint(col(bg), S::Paint, 0.35);
            k.round(Vec3::Y * 2.28, Vec3::new(1.02, 0.26, 1.02), 0.05, FRONT);
            for (z, q) in [(0.512, FRONT), (-0.512, BACK)] {
                say(k, m, Vec3::new(0.0, 2.28, z), q, (0.8, 0.16), word, bg, WHITE);
            }
            payphone(k, Vec3::new(0.0, 1.3, -0.34));
        }
    }
}

fn cycle_stand(k: &mut Kit, st: &Street) {
    if st.model() == "locker" {
        for i in 0..4 {
            let x = (i as f32 - 1.5) * 0.82;
            k.paint(candy(96, 112, 110), S::Paint, 0.4);
            k.boxed(Vec3::new(x, 0.65, 0.0), Vec3::new(0.8, 1.3, 1.95));
            k.paint(candy(120, 136, 132), S::Paint, 0.4);
            k.boxed(Vec3::new(x, 0.65, 0.98), Vec3::new(0.7, 1.18, 0.02));
            k.paint(DARK, S::Paint, 0.4);
            k.boxed(Vec3::new(x + 0.26, 0.7, 1.0), Vec3::new(0.05, 0.14, 0.03));
            for j in 0..4 {
                k.boxed(Vec3::new(x, 1.1 - j as f32 * 0.04, 0.994), Vec3::new(0.3, 0.014, 0.006));
            }
        }
        return;
    }
    let us = land(st.country) == Land::Us;
    let row = |i: u32| (i as f32 - 1.5) * 0.9;
    k.paint(STEEL, S::Galvanised, 0.0);
    if us {
        let pts: Vec<Vec3> = (0..=40).map(|j| { let t = j as f32 / 40.0; Vec3::new(t * 1.8 - 0.9, 0.45 - 0.4 * (t * TAU * 2.5).cos(), 0.0) }).collect();
        k.rod(Vec3::new(-0.9, 0.0, 0.0), pts[0], 0.03);
        k.rod(Vec3::new(0.9, 0.0, 0.0), Vec3::new(0.9, 0.86, 0.0), 0.03);
        k.tube(&pts, 0.03, 10);
    } else {
        for i in 0..4 {
            hoop(k, Vec3::Z * row(i), 0.78, 0.82, 0.026, Vec3::X);
            k.rod(Vec3::new(-0.38, 0.4, row(i)), Vec3::new(0.38, 0.4, row(i)), 0.014);
            for x in [-0.39, 0.39] {
                k.turn(Vec3::new(x, 0.0, row(i)), Vec3::Y, &[(0.07, 0.0), (0.07, 0.012), (0.0, 0.014)], 12);
            }
        }
    }
    for i in 0..if us { 1 } else { 2 + st.seed % 2 } {
        let seed = sim::map::vary(st.pos.x + i as f32, st.pos.y, st.seed);
        let flip = if seed >> 5 & 1 == 0 { 0.0 } else { std::f32::consts::PI };
        k.within(Vec3::new(0.06, 0.0, if us { 0.14 } else { row(i) + 0.14 }), Quat::from_rotation_y(flip) * Quat::from_rotation_x(0.04), crate::bike::pick(land(st.country), seed));
    }
}

fn column(k: &mut Kit, c: Color, w: f32, h: f32, d: f32) {
    k.paint(c, S::Paint, 0.4);
    k.round(Vec3::new(0.0, h * 0.5, 0.0), Vec3::new(w, h, d), w.min(d) * 0.18, FRONT);
    k.paint(DARK, S::Paint, 0.5);
    k.boxed(Vec3::Y * 0.02, Vec3::new(w + 0.06, 0.04, d + 0.06));
}

fn charger(k: &mut Kit, m: &mut Marks) {
    column(k, candy(232, 234, 232), 0.36, 1.55, 0.26);
    k.paint(candy(40, 150, 90), S::Paint, 0.4);
    k.boxed(Vec3::new(0.0, 1.44, 0.0), Vec3::new(0.37, 0.12, 0.27));
    k.paint(candy(16, 20, 24), S::Glass, 0.1);
    k.boxed(Vec3::new(0.0, 1.22, 0.132), Vec3::new(0.22, 0.16, 0.006));
    m.glow.colour(candy(90, 230, 140));
    let at = k.p(Vec3::new(0.0, 1.24, 0.137));
    m.glow.cuboid(at, Vec3::new(0.12, 0.02, 0.004), k.yaw());
    say(k, m, Vec3::new(0.0, 1.06, 0.133), FRONT, (0.24, 0.08), "EV", [40, 150, 90], WHITE);
    k.paint(DARK, S::Plastic, 0.4);
    for x in [-0.09f32, 0.09] {
        k.turn(Vec3::new(x, 0.86, 0.12), Vec3::Z, &[(0.055, 0.0), (0.055, 0.04), (0.04, 0.04), (0.04, 0.02), (0.0, 0.02)], 16);
    }
    k.paint(candy(20, 20, 22), S::Rubber, 0.0);
    k.tube(&[Vec3::new(0.09, 0.84, 0.24), Vec3::new(0.12, 0.7, 0.26), Vec3::new(0.14, 0.4, 0.2), Vec3::new(0.2, 0.2, 0.14), Vec3::new(0.24, 0.4, 0.06), Vec3::new(0.2, 0.86, 0.06)], 0.016, 8);
    k.paint(candy(40, 150, 90), S::Plastic, 0.4);
    k.rod(Vec3::new(0.09, 0.86, 0.14), Vec3::new(0.09, 0.84, 0.25), 0.035);
}

fn ticket(k: &mut Kit, m: &mut Marks, st: &Street) {
    column(k, pick(&[candy(40, 62, 88), candy(70, 74, 78)], st.seed), 0.34, 1.5, 0.28);
    k.paint(STEEL, S::Galvanised, 0.0);
    k.rod(Vec3::Y * 1.5, Vec3::Y * 1.95, 0.025);
    k.paint(candy(26, 34, 66), S::Glass, 0.1);
    k.turned(Vec3::Y * 1.97, Vec3::new(0.36, 0.02, 0.3), Quat::from_rotation_x(0.5));
    board(k, m, Vec3::new(0.0, 1.72, 0.04), (0.3, 0.3), "P", BLUE, WHITE);
    k.paint(candy(150, 170, 150), S::Glass, 0.1);
    k.boxed(Vec3::new(0.0, 1.28, 0.142), Vec3::new(0.2, 0.1, 0.006));
    k.paint(STEEL, S::Chrome, 0.3);
    for i in 0..9 {
        k.boxed(Vec3::new((i % 3) as f32 * 0.05 - 0.09, 1.16 - (i / 3) as f32 * 0.05, 0.143), Vec3::new(0.036, 0.036, 0.01));
    }
    k.boxed(Vec3::new(0.1, 1.12, 0.143), Vec3::new(0.02, 0.07, 0.008));
    k.paint(DARK, S::Plain, 0.0);
    k.boxed(Vec3::new(0.0, 0.84, 0.142), Vec3::new(0.18, 0.1, 0.01));
    say(k, m, Vec3::new(0.0, 0.6, 0.143), FRONT, (0.24, 0.09), match land(st.country) { Land::De => "PARKSCHEIN", Land::Fr => "HORODATEUR", Land::Nl => "PARKEREN", _ => "PAY HERE" }, WHITE, INK);
}

fn vending(k: &mut Kit, m: &mut Marks, st: &Street) {
    if land(st.country) == Land::De {
        k.paint(STEEL, S::Galvanised, 0.0);
        for x in [-0.24, 0.24] {
            k.boxed(Vec3::new(x, 0.75, -0.06), Vec3::new(0.06, 1.5, 0.06));
        }
        k.paint(candy(176, 30, 34), S::Paint, 0.35);
        k.round(Vec3::new(0.0, 1.22, 0.06), Vec3::new(0.78, 0.86, 0.24), 0.03, FRONT);
        say(k, m, Vec3::new(0.0, 1.58, 0.182), FRONT, (0.66, 0.1), "ZIGARETTEN", [176, 30, 34], WHITE);
        for i in 0..6 {
            let x = i as f32 * 0.115 - 0.288;
            k.paint(pick(&[candy(230, 226, 214), candy(220, 190, 60), candy(40, 70, 130), candy(190, 190, 190)], st.seed >> i), S::Paint, 0.3);
            k.boxed(Vec3::new(x, 1.4, 0.184), Vec3::new(0.09, 0.16, 0.012));
            k.paint(STEEL, S::Chrome, 0.3);
            k.boxed(Vec3::new(x, 1.02, 0.19), Vec3::new(0.09, 0.07, 0.03));
        }
        k.paint(DARK, S::Plain, 0.0);
        k.boxed(Vec3::new(0.22, 1.2, 0.184), Vec3::new(0.14, 0.12, 0.01));
        return;
    }
    k.paint(candy(170, 26, 34), S::Paint, 0.35);
    k.round(Vec3::new(0.0, 0.93, 0.0), Vec3::new(1.0, 1.86, 0.84), 0.04, FRONT);
    k.paint(candy(26, 28, 32), S::Glass, 0.15);
    k.boxed(Vec3::new(-0.12, 1.05, 0.422), Vec3::new(0.66, 1.2, 0.01));
    for r in 0..5 {
        for c in 0..6 {
            k.paint(pick(&[candy(200, 40, 44), candy(40, 110, 180), candy(60, 150, 70), candy(230, 150, 40), candy(236, 236, 230)], st.seed >> ((r * 6 + c) % 20)), S::Paint, 0.25);
            k.boxed(Vec3::new(c as f32 * 0.1 - 0.37, 0.58 + r as f32 * 0.23, 0.43), Vec3::new(0.065, 0.15, 0.012));
        }
        k.paint(STEEL, S::Chrome, 0.3);
        k.boxed(Vec3::new(-0.12, 0.49 + r as f32 * 0.23, 0.43), Vec3::new(0.64, 0.012, 0.012));
    }
    k.paint(DARK, S::Plastic, 0.4);
    k.boxed(Vec3::new(0.35, 1.2, 0.424), Vec3::new(0.16, 0.5, 0.012));
    k.boxed(Vec3::new(-0.12, 0.27, 0.424), Vec3::new(0.5, 0.18, 0.012));
    say(k, m, Vec3::new(0.0, 1.76, 0.424), FRONT, (0.86, 0.13), "COLD DRINKS", [170, 26, 34], WHITE);
}

fn meter(k: &mut Kit) {
    k.paint(STEEL, S::Galvanised, 0.0);
    k.taper(Vec3::ZERO, Vec3::Y * 1.08, 0.032, 0.032, 14);
    k.turn(Vec3::ZERO, Vec3::Y, &[(0.07, 0.0), (0.07, 0.03), (0.034, 0.05)], 14);
    k.paint(candy(72, 78, 82), S::Paint, 0.35);
    k.round(Vec3::Y * 1.2, Vec3::new(0.17, 0.26, 0.13), 0.03, FRONT);
    let dome: Vec<(f32, f32)> = (0..=10).map(|i| { let a = i as f32 / 10.0 * PI; (a.cos() * 0.065, 1.32 + a.sin() * 0.1) }).collect();
    k.extrude(&dome, -0.085, 0.085);
    k.paint(candy(150, 172, 150), S::Glass, 0.1);
    k.boxed(Vec3::new(0.0, 1.34, 0.062), Vec3::new(0.12, 0.07, 0.01));
    k.paint(STEEL, S::Chrome, 0.3);
    k.boxed(Vec3::new(0.03, 1.22, 0.068), Vec3::new(0.012, 0.045, 0.008));
    k.boxed(Vec3::new(-0.03, 1.2, 0.068), Vec3::new(0.05, 0.02, 0.008));
    k.turn(Vec3::new(0.0, 1.12, 0.06), Vec3::Z, &[(0.03, 0.0), (0.03, 0.015), (0.0, 0.018)], 14);
}

fn drinking(k: &mut Kit, st: &Street) {
    if land(st.country) == Land::Fr { k.paint(candy(34, 66, 52), S::Paint, 0.4) } else { k.paint(candy(150, 152, 150), S::Concrete, 0.4) };
    k.turn(Vec3::ZERO, Vec3::Y, &[(0.24, 0.0), (0.24, 0.06), (0.15, 0.1), (0.12, 0.45), (0.15, 0.72), (0.3, 0.82), (0.32, 0.9), (0.29, 0.92), (0.25, 0.87), (0.1, 0.83), (0.0, 0.83)], 28);
    k.paint(STEEL, S::Chrome, 0.25);
    k.turn(Vec3::Y * 0.84, Vec3::Y, &[(0.24, 0.02), (0.08, 0.0), (0.0, 0.0)], 22);
    k.curve(Vec3::new(0.0, 0.84, -0.18), Vec3::new(0.0, 1.06, -0.2), Vec3::new(0.0, 1.0, -0.04), 0.016);
    k.turn(Vec3::new(0.22, 0.92, 0.0), Vec3::Y, &[(0.025, 0.0), (0.03, 0.03), (0.0, 0.035)], 12);
    k.paint(Color::srgb(0.75, 0.87, 0.92), S::Glass, 0.05);
    k.curve(Vec3::new(0.0, 1.0, -0.04), Vec3::new(0.0, 1.02, 0.04), Vec3::new(0.0, 0.85, 0.08), 0.009);
}

fn fountain(k: &mut Kit, m: &mut Marks) {
    k.paint(candy(196, 188, 172), S::Stone, 0.6);
    k.turn(Vec3::ZERO, Vec3::Y, &[(2.2, 0.0), (2.2, 0.12), (2.0, 0.16), (2.0, 0.42), (2.14, 0.46), (2.14, 0.54), (1.8, 0.54), (1.8, 0.3)], 40);
    k.turn(Vec3::ZERO, Vec3::Y, &[(0.42, 0.3), (0.42, 0.5), (0.2, 0.62), (0.16, 1.0), (0.26, 1.16), (0.8, 1.28), (0.9, 1.36), (0.9, 1.42), (0.8, 1.42), (0.5, 1.34)], 30);
    k.turn(Vec3::ZERO, Vec3::Y, &[(0.2, 1.34), (0.12, 1.5), (0.1, 1.8), (0.16, 1.88), (0.42, 1.95), (0.46, 2.0), (0.4, 2.02), (0.1, 1.98), (0.07, 2.1), (0.11, 2.2), (0.05, 2.32), (0.0, 2.36)], 24);
    m.water.colour(crate::paint::water());
    for (r, y) in [(1.82, 0.42), (0.82, 1.39), (0.4, 1.995)] {
        let c = k.p(Vec3::Y * y);
        for i in 0..28 {
            let p = |j: i32| c + Quat::from_rotation_y(j as f32 * TAU / 28.0) * Vec3::X * r;
            m.water.tri(c, p(i), p(i + 1), Vec3::Y);
        }
    }
    m.glass.colour(Color::srgba(0.86, 0.93, 0.96, 0.5));
    for i in 0..10 {
        let d = k.q * (Quat::from_rotation_y(i as f32 * TAU / 10.0) * Vec3::X);
        for (r0, y0, r1, y1) in [(0.44, 1.98, 0.66, 1.4), (0.88, 1.4, 1.22, 0.42)] {
            let pts: Vec<(Vec3, f32)> = (0..=6).map(|j| { let t = j as f32 / 6.0; (k.at + d * (r0 + (r1 - r0) * t) + Vec3::Y * (y0 + (y1 - y0) * t * t), 0.012 + 0.012 * t) }).collect();
            m.glass.tube(&pts, 5);
        }
    }
    let up: Vec<(Vec3, f32)> = (0..=5).map(|j| (k.p(Vec3::Y * (2.34 + j as f32 * 0.08)), 0.022 - j as f32 * 0.003)).collect();
    m.glass.tube(&up, 6);
}

fn plinth(k: &mut Kit, w: f32, h: f32) {
    k.paint(candy(168, 166, 160), S::Stone, 0.6);
    for (y0, y1, s) in [(0.0, 0.14, 1.3), (0.14, 0.2, 1.14), (0.2, h - 0.1, 1.0), (h - 0.1, h, 1.16)] {
        k.boxed(Vec3::Y * (y0 + y1) * 0.5, Vec3::new(w * s, y1 - y0, w * s));
    }
}

fn artwork(k: &mut Kit, st: &Street) {
    plinth(k, 0.9, 0.6);
    if st.seed & 1 == 0 {
        k.paint(candy(138, 74, 44), S::Galvanised, 0.0);
        for (r, t, tilt) in [(0.75, 0.09, 0.3), (0.52, 0.08, -0.5), (0.3, 0.07, 0.9)] {
            k.ring(Vec3::Y * 1.4, r, t, Quat::from_rotation_y(tilt * 1.6) * Vec3::Z);
        }
        k.ball(Vec3::Y * 1.4, Vec3::splat(0.17));
    } else {
        k.paint(candy(62, 74, 64), S::Paint, 0.4);
        let pts: Vec<(Vec3, f32)> = (0..=24).map(|i| { let t = i as f32 / 24.0; let a = t * TAU * 1.25; (k.p(Vec3::new(a.cos() * 0.34 * (1.0 - t * 0.5), 0.62 + t * 1.8, a.sin() * 0.34 * (1.0 - t * 0.5))), 0.16 - 0.12 * t) }).collect();
        k.g.tube(&pts, 14);
        k.ball(Vec3::Y * 2.5, Vec3::splat(0.16));
    }
}

fn memorial(k: &mut Kit, m: &mut Marks, st: &Street) {
    match st.model() {
        "stolperstein" => {
            k.paint(candy(216, 170, 72), S::Chrome, 0.35);
            k.round(Vec3::Y * 0.004, Vec3::new(0.1, 0.014, 0.1), 0.004, FRONT);
            for (i, t) in ["HIER WOHNTE", st.text(), "JG. 1891", "DEPORTIERT"].into_iter().enumerate() {
                say(k, m, Vec3::new(0.0, 0.0125, i as f32 * 0.02 - 0.03), FLAT, (0.084, 0.017), t, [196, 152, 62], [50, 38, 16]);
            }
        }
        "war_memorial" | "cross" => {
            k.paint(candy(190, 184, 170), S::Stone, 0.6);
            for (i, s) in [2.2f32, 1.6, 1.1].into_iter().enumerate() {
                k.boxed(Vec3::Y * (0.11 + i as f32 * 0.22), Vec3::new(s, 0.22, s));
            }
            k.frustum(Vec3::Y * 0.66, &[(0.36, 0.36, 0.0), (0.33, 0.33, 0.9), (0.26, 0.26, 1.0)]);
            k.frustum(Vec3::Y * 1.66, &[(0.2, 0.2, 0.0), (0.14, 0.14, 1.7)]);
            k.boxed(Vec3::Y * 3.4, Vec3::new(1.1, 0.28, 0.26));
            k.boxed(Vec3::Y * 3.5, Vec3::new(0.28, 1.2, 0.262));
            for (i, t) in ["1914 - 1918", "LEST WE FORGET", "1939 - 1945"].into_iter().enumerate() {
                say(k, m, Vec3::new(0.0, 1.42 - i as f32 * 0.22, 0.352), Quat::from_rotation_x(-0.03), (0.56, 0.13), t, [176, 170, 156], [60, 56, 50]);
            }
        }
        _ => {
            plinth(k, 0.7, 1.2);
            k.paint(candy(70, 62, 46), S::Paint, 0.35);
            k.turn(Vec3::Y * 1.2, Vec3::Y, &[(0.16, 0.0), (0.12, 0.06), (0.13, 0.1)], 18);
            k.ball(Vec3::new(0.0, 1.4, 0.0), Vec3::new(0.3, 0.2, 0.17));
            for x in [-1.0f32, 1.0] {
                k.ball(Vec3::new(x * 0.2, 1.44, 0.0), Vec3::new(0.13, 0.12, 0.13));
                k.ball(Vec3::new(x * 0.125, 1.8, -0.01), Vec3::new(0.02, 0.045, 0.03));
                k.ball(Vec3::new(x * 0.05, 1.825, 0.125), Vec3::new(0.026, 0.012, 0.016));
                k.ball(Vec3::new(x * 0.07, 1.76, 0.09), Vec3::new(0.045, 0.06, 0.045));
            }
            k.turned(Vec3::new(0.0, 1.42, 0.15), Vec3::new(0.14, 0.2, 0.03), Quat::from_rotation_z(0.785));
            k.taper(Vec3::Y * 1.5, Vec3::Y * 1.68, 0.085, 0.075, 14);
            for (y, z, r) in [(1.79, 0.0, (0.115, 0.15, 0.135)), (1.88, -0.03, (0.125, 0.085, 0.14)), (1.855, 0.1, (0.1, 0.025, 0.04)), (1.79, 0.15, (0.02, 0.04, 0.03)), (1.71, 0.1, (0.06, 0.045, 0.06)), (1.735, 0.135, (0.04, 0.01, 0.014))] {
                k.ball(Vec3::new(0.0, y, z), Vec3::from(r));
            }
            k.paint(candy(150, 120, 60), S::Chrome, 0.4);
            k.boxed(Vec3::new(0.0, 0.72, 0.354), Vec3::new(0.46, 0.3, 0.012));
            say(k, m, Vec3::new(0.0, 0.74, 0.362), FRONT, (0.4, 0.12), if st.text().is_empty() { "IN MEMORIAM" } else { st.text() }, [120, 96, 48], WHITE);
        }
    }
}

fn flagpole(k: &mut Kit, st: &Street) {
    let h = st.height(8.0).clamp(4.0, 20.0);
    k.paint(candy(232, 232, 228), S::Paint, 0.35);
    k.turn(Vec3::ZERO, Vec3::Y, &[(0.16, 0.0), (0.16, 0.08), (0.07, 0.12), (0.06, 1.0), (0.035, h)], 16);
    k.paint(candy(220, 180, 70), S::Chrome, 0.3);
    k.ball(Vec3::Y * (h + 0.07), Vec3::splat(0.08));
    let at = |u: f32, v: f32| Vec3::new(0.05 + u * 1.8, h - 0.15 - v * 1.15 - 0.12 * u * u, (u * 8.0 + v * 0.9).sin() * 0.11 * u);
    let mut cloth = |c: Rgb, u: (f32, f32), v: (f32, f32), lift: f32| {
        k.paint(col(c), S::Fabric, 0.0);
        let n = (((u.1 - u.0) * 16.0).ceil() as i32).max(1);
        for i in 0..n {
            let (a, b) = (u.0 + (u.1 - u.0) * i as f32 / n as f32, u.0 + (u.1 - u.0) * (i + 1) as f32 / n as f32);
            for s in [1.0f32, -1.0] {
                let o = Vec3::Z * s * (0.003 + lift);
                let [p0, p1, p2, p3] = [at(a, v.0), at(b, v.0), at(b, v.1), at(a, v.1)].map(|p| k.p(p + o));
                let out = k.q * Vec3::Z * s;
                k.g.quad(p0, p1, p2, p3, out);
            }
        }
    };
    let full = (0.0, 1.0);
    match st.country {
        "US" => {
            for i in 0..13 {
                cloth(if i % 2 == 0 { [178, 34, 52] } else { WHITE }, full, (i as f32 / 13.0, (i + 1) as f32 / 13.0), 0.0);
            }
            cloth([50, 54, 110], (0.0, 0.4), (0.0, 7.0 / 13.0), 0.003);
            for i in 0..20 {
                let (u, v) = (0.05 + (i % 5) as f32 * 0.075, 0.07 + (i / 5) as f32 * 0.13);
                cloth(WHITE, (u - 0.014, u + 0.014), (v - 0.022, v + 0.022), 0.006);
            }
        }
        "GB" | "AU" | "NZ" => {
            cloth([12, 40, 110], full, full, 0.0);
            for i in 0..22 {
                let u = i as f32 / 22.0;
                for (c, f, l) in [(WHITE, 0.1, 0.003), (RED, 0.035, 0.0045)] {
                    for v in [u, 1.0 - u] {
                        cloth(c, (u, u + 1.0 / 22.0), ((v - f).max(0.0), (v + f).min(1.0)), l);
                    }
                }
            }
            for (c, f, l) in [(WHITE, 0.17, 0.006), (RED, 0.1, 0.009)] {
                cloth(c, full, (0.5 - f, 0.5 + f), l);
                cloth(c, (0.5 - f * 0.65, 0.5 + f * 0.65), full, l);
            }
        }
        "FR" => {
            for (i, c) in [[0, 85, 164], WHITE, [239, 65, 53]].into_iter().enumerate() {
                cloth(c, (i as f32 / 3.0, (i + 1) as f32 / 3.0), full, 0.0);
            }
        }
        c => {
            let bands = if c == "NL" { [[174, 28, 40], WHITE, [33, 70, 139]] } else { [[20, 20, 20], [221, 20, 30], [255, 206, 20]] };
            for (i, c) in bands.into_iter().enumerate() {
                cloth(c, full, (i as f32 / 3.0, (i + 1) as f32 / 3.0), 0.0);
            }
        }
    }
}

fn info_board(k: &mut Kit, m: &mut Marks, st: &Street) {
    let l = land(st.country);
    if matches!(st.model(), "guidepost" | "wegwijzer") {
        let (bg, fg) = match l { Land::Nl => (WHITE, RED), Land::De => (YELLOW, INK), Land::Gb => ([40, 84, 56], WHITE), Land::Us => ([92, 62, 40], WHITE), Land::Fr => (WHITE, INK) };
        if l == Land::Nl { k.paint(col(WHITE), S::Paint, 0.4) } else { k.paint(shade(OAK, 0.6), S::Timber, 0.1) };
        k.boxed(Vec3::Y * 1.2, Vec3::new(0.11, 2.4, 0.11));
        for (i, (t, word)) in [(0.2f32, "Park"), (-1.9, "Centre"), (1.2, "River")].into_iter().enumerate() {
            k.within(Vec3::ZERO, Quat::from_rotation_y(t), |k| {
                let c = Vec3::new(0.52, 2.22 - i as f32 * 0.24, 0.0);
                k.paint(col(bg), S::Paint, 0.45);
                k.plate(c, &[(-0.46, -0.08), (0.36, -0.08), (0.48, 0.0), (0.36, 0.08), (-0.46, 0.08)], 0.03);
                for (z, r) in [(0.018, FRONT), (-0.018, BACK)] {
                    say(k, m, c + Vec3::new(-0.08, 0.0, z), r, (0.6, 0.13), word, bg, fg);
                }
            });
        }
        return;
    }
    k.paint(shade(OAK, 0.62), S::Timber, 0.1);
    for x in [-0.68, 0.68] {
        k.boxed(Vec3::new(x, 1.05, 0.0), Vec3::new(0.12, 2.1, 0.12));
    }
    k.boxed(Vec3::new(0.0, 1.4, 0.0), Vec3::new(1.3, 0.96, 0.06));
    k.paint(candy(96, 70, 50), S::Shingle, 0.0);
    for s in [-1.0f32, 1.0] {
        k.turned(Vec3::new(0.0, 2.2, s * 0.17), Vec3::new(1.8, 0.04, 0.44), Quat::from_rotation_x(s * 0.6));
    }
    let sheet: Rgb = [232, 226, 202];
    k.paint(col(sheet), S::Paint, 0.35);
    k.boxed(Vec3::new(0.0, 1.4, 0.034), Vec3::new(1.2, 0.86, 0.006));
    k.paint(candy(126, 168, 104), S::Paint, 0.35);
    k.boxed(Vec3::new(-0.22, 1.36, 0.04), Vec3::new(0.66, 0.66, 0.004));
    k.paint(candy(96, 150, 190), S::Paint, 0.35);
    k.plate(Vec3::new(-0.3, 1.3, 0.043), &polygon(12, 0.15, 0.2), 0.004);
    k.paint(candy(236, 206, 120), S::Paint, 0.35);
    k.turned(Vec3::new(-0.2, 1.4, 0.043), Vec3::new(0.5, 0.03, 0.004), Quat::from_rotation_z(0.5));
    k.turned(Vec3::new(-0.2, 1.36, 0.043), Vec3::new(0.03, 0.58, 0.004), Quat::from_rotation_z(0.3));
    say(k, m, Vec3::new(0.0, 1.76, 0.042), FRONT, (0.9, 0.09), match l { Land::De => "STADTPLAN", Land::Nl => "PLATTEGROND", Land::Fr => "PLAN DU QUARTIER", _ => "PARK MAP" }, sheet, INK);
    k.paint(candy(100, 96, 90), S::Paint, 0.35);
    for i in 0..8 {
        k.boxed(Vec3::new(0.36, 1.62 - i as f32 * 0.07, 0.04), Vec3::new(0.34 - 0.04 * (i % 3) as f32, 0.02, 0.003));
    }
}

fn hazard(k: &mut Kit, c: Vec3, r: f32) {
    k.paint(candy(246, 200, 30), S::Paint, 0.4);
    k.plate(c, &polygon(3, r, FRAC_PI_2), 0.006);
    k.paint(DARK, S::Paint, 0.4);
    k.turned(c + Vec3::Z * 0.005, Vec3::new(r * 0.16, r * 0.8, 0.004), Quat::from_rotation_z(0.3));
}

fn cabinet(k: &mut Kit, st: &Street) {
    let l = land(st.country);
    let (w, h, d) = cabinet_size(l);
    let c = match l {
        Land::Us => candy(150, 160, 140),
        Land::Gb => candy(40, 76, 58),
        Land::Nl => candy(126, 132, 122),
        _ => candy(168, 168, 156),
    };
    k.paint(candy(130, 128, 122), S::Concrete, 0.0);
    k.boxed(Vec3::Y * 0.04, Vec3::new(w + 0.06, 0.1, d + 0.06));
    k.paint(c, S::Paint, 0.5);
    k.boxed(Vec3::Y * (h * 0.5 + 0.06), Vec3::new(w, h, d));
    k.paint(shade(c, 0.9), S::Paint, 0.5);
    k.extrude(&[(-d * 0.5 - 0.03, h + 0.05), (-d * 0.5 - 0.03, h + 0.1), (d * 0.5 + 0.03, h + 0.08), (d * 0.5 + 0.03, h + 0.05)], -w * 0.5 - 0.03, w * 0.5 + 0.03);
    for s in [-1.0f32, 1.0] {
        k.paint(shade(c, 1.08), S::Paint, 0.5);
        k.boxed(Vec3::new(s * w * 0.25, h * 0.5 + 0.06, d * 0.5 + 0.008), Vec3::new(w * 0.46, h - 0.12, 0.016));
        k.paint(shade(c, 0.55), S::Paint, 0.5);
        for i in 0..6 {
            for y in [h * 0.86, 0.3] {
                k.boxed(Vec3::new(s * w * 0.25, y - i as f32 * 0.03, d * 0.5 + 0.018), Vec3::new(w * 0.3, 0.012, 0.006));
            }
        }
    }
    k.paint(STEEL, S::Chrome, 0.4);
    k.boxed(Vec3::new(0.04, h * 0.55, d * 0.5 + 0.026), Vec3::new(0.025, 0.12, 0.024));
    hazard(k, Vec3::new(-w * 0.25, h * 0.6, d * 0.5 + 0.02), 0.07);
}

fn transformer(k: &mut Kit, st: &Street) {
    if land(st.country) == Land::Us {
        let c = candy(62, 92, 68);
        k.paint(candy(170, 168, 160), S::Concrete, 0.0);
        k.boxed(Vec3::Y * 0.06, Vec3::new(1.7, 0.14, 1.6));
        k.paint(c, S::Paint, 0.5);
        k.round(Vec3::new(0.0, 0.68, -0.25), Vec3::new(1.4, 1.1, 0.8), 0.04, FRONT);
        k.extrude(&[(0.15, 0.13), (0.15, 1.2), (0.62, 1.02), (0.62, 0.13)], -0.7, 0.7);
        k.paint(shade(c, 0.8), S::Paint, 0.5);
        k.boxed(Vec3::new(0.0, 0.58, 0.625), Vec3::new(0.02, 0.86, 0.012));
        for i in 0..9 {
            k.boxed(Vec3::new(i as f32 * 0.14 - 0.56, 0.66, -0.67), Vec3::new(0.03, 0.8, 0.1));
        }
        hazard(k, Vec3::new(-0.35, 0.7, 0.632), 0.13);
        k.paint(STEEL, S::Chrome, 0.4);
        k.boxed(Vec3::new(0.06, 0.6, 0.64), Vec3::new(0.06, 0.1, 0.04));
        return;
    }
    let c = if land(st.country) == Land::Gb { candy(52, 84, 64) } else { candy(188, 186, 172) };
    k.paint(candy(146, 144, 138), S::Concrete, 0.0);
    k.boxed(Vec3::Y * 0.08, Vec3::new(2.7, 0.18, 2.3));
    k.paint(c, S::Paint, 0.6);
    k.boxed(Vec3::Y * 1.12, Vec3::new(2.5, 2.1, 2.1));
    k.paint(shade(c, 0.75), S::Metal, 0.0);
    k.boxed(Vec3::Y * 2.22, Vec3::new(2.8, 0.14, 2.4));
    for x in [-0.6f32, 0.6] {
        k.paint(shade(c, 0.88), S::Paint, 0.5);
        k.boxed(Vec3::new(x, 1.1, 1.06), Vec3::new(1.1, 1.9, 0.03));
        k.paint(shade(c, 0.5), S::Paint, 0.5);
        for i in 0..12 {
            k.boxed(Vec3::new(x, 0.4 + i as f32 * 0.05, 1.08), Vec3::new(0.8, 0.02, 0.02));
        }
        hazard(k, Vec3::new(x, 1.55, 1.08), 0.15);
    }
    k.paint(STEEL, S::Chrome, 0.4);
    k.boxed(Vec3::new(0.0, 1.1, 1.09), Vec3::new(0.06, 0.2, 0.04));
}

fn mast(k: &mut Kit, st: &Street) {
    let h = st.height(18.0).clamp(6.0, 40.0);
    k.paint(candy(150, 156, 160), S::Galvanised, 0.0);
    k.turn(Vec3::ZERO, Vec3::Y, &[(0.5, 0.0), (0.5, 0.06), (0.32, 0.1), (0.14, h)], 18);
    for a in 0..3 {
        k.within(Vec3::ZERO, Quat::from_rotation_y(a as f32 * TAU / 3.0), |k| {
            k.paint(candy(228, 230, 230), S::Plastic, 0.5);
            k.boxed(Vec3::new(0.0, h - 1.3, 0.62), Vec3::new(0.3, 2.2, 0.14));
            k.paint(STEEL, S::Galvanised, 0.0);
            for y in [h - 0.5, h - 2.0] {
                k.rod(Vec3::Y * y, Vec3::new(0.0, y, 0.6), 0.03);
            }
        });
    }
    k.paint(candy(228, 230, 230), S::Plastic, 0.5);
    k.turn(Vec3::new(0.0, h - 3.6, 0.2), Vec3::Z, &[(0.1, 0.0), (0.32, 0.12), (0.32, 0.16), (0.0, 0.2)], 22);
    k.paint(candy(200, 204, 200), S::Paint, 0.5);
    k.boxed(Vec3::new(1.1, 0.8, 0.0), Vec3::new(0.9, 1.6, 0.7));
}

fn camera(k: &mut Kit) {
    let grey = candy(80, 84, 86);
    k.paint(grey, S::Paint, 0.45);
    k.turn(Vec3::ZERO, Vec3::Y, &[(0.12, 0.0), (0.12, 0.8), (0.07, 0.86), (0.05, 4.6)], 16);
    k.rod(Vec3::Y * 4.5, Vec3::new(0.0, 4.62, 0.5), 0.025);
    k.rod(Vec3::new(0.0, 4.56, 0.0), Vec3::new(0.0, 4.56, -0.2), 0.02);
    k.paint(candy(232, 234, 234), S::Plastic, 0.4);
    k.turned(Vec3::new(0.0, 4.52, 0.62), Vec3::new(0.15, 0.15, 0.4), Quat::from_rotation_x(0.22));
    k.turned(Vec3::new(0.0, 4.62, 0.65), Vec3::new(0.19, 0.02, 0.5), Quat::from_rotation_x(0.22));
    k.turn(Vec3::new(0.0, 4.4, -0.2), Vec3::Y, &[(0.13, 0.0), (0.13, 0.1), (0.05, 0.14)], 18);
    k.paint(candy(12, 12, 14), S::Glass, 0.05);
    k.turn(Vec3::new(0.0, 4.478, 0.81), Vec3::new(0.0, -0.22, 1.0), &[(0.055, 0.0), (0.05, 0.02), (0.0, 0.03)], 16);
    k.ball(Vec3::new(0.0, 4.4, -0.2), Vec3::splat(0.115));
    k.paint(candy(244, 196, 30), S::Paint, 0.4);
    k.plate(Vec3::new(0.0, 2.2, 0.08), &rounded(0.3, 0.4, 0.02), 0.01);
    k.paint(DARK, S::Paint, 0.4);
    k.boxed(Vec3::new(-0.02, 2.24, 0.088), Vec3::new(0.14, 0.08, 0.004));
    k.plate(Vec3::new(0.08, 2.24, 0.088), &polygon(3, 0.05, PI), 0.004);
}

fn defibrillator(k: &mut Kit, m: &mut Marks) {
    let (yellow, green): (Rgb, Rgb) = ([246, 200, 20], [30, 150, 80]);
    k.paint(candy(60, 64, 66), S::Paint, 0.45);
    k.boxed(Vec3::new(0.0, 0.85, -0.12), Vec3::new(0.1, 1.7, 0.08));
    k.boxed(Vec3::new(0.0, 0.015, -0.12), Vec3::new(0.34, 0.03, 0.3));
    k.paint(col(yellow), S::Paint, 0.35);
    k.round(Vec3::new(0.0, 1.38, 0.0), Vec3::new(0.44, 0.5, 0.2), 0.03, FRONT);
    k.paint(col(green), S::Paint, 0.4);
    k.boxed(Vec3::new(0.0, 1.77, -0.06), Vec3::new(0.44, 0.26, 0.02));
    k.paint(col(WHITE), S::Paint, 0.4);
    for x in [-0.055, 0.055] {
        k.ball(Vec3::new(x, 1.8, -0.05), Vec3::new(0.06, 0.055, 0.012));
    }
    k.plate(Vec3::new(0.0, 1.75, -0.045), &polygon(3, 0.105, -FRAC_PI_2), 0.01);
    k.paint(col(green), S::Paint, 0.4);
    k.turned(Vec3::new(0.0, 1.78, -0.036), Vec3::new(0.02, 0.1, 0.006), Quat::from_rotation_z(0.5));
    say(k, m, Vec3::new(0.0, 1.42, 0.102), FRONT, (0.3, 0.16), "AED", yellow, [20, 110, 56]);
    say(k, m, Vec3::new(0.0, 1.25, 0.102), FRONT, (0.34, 0.07), "DEFIBRILLATOR", yellow, INK);
    k.paint(STEEL, S::Chrome, 0.3);
    k.boxed(Vec3::new(0.16, 1.4, 0.106), Vec3::new(0.03, 0.1, 0.02));
}

fn manhole(k: &mut Kit, st: &Street) {
    let (rim, lid, nub) = (candy(62, 60, 58), candy(80, 76, 72), candy(58, 56, 54));
    let square = land(st.country) == Land::Gb && st.seed & 1 == 0;
    k.paint(rim, S::Galvanised, 0.0);
    if square { k.boxed(Vec3::Y * 0.004, Vec3::new(0.76, 0.02, 0.62)) } else { k.turn(Vec3::ZERO, Vec3::Y, &[(0.39, 0.0), (0.39, 0.012), (0.345, 0.012), (0.34, 0.004)], 36) };
    k.paint(lid, S::Galvanised, 0.0);
    if square { k.boxed(Vec3::Y * 0.009, Vec3::new(0.67, 0.016, 0.54)) } else { k.turn(Vec3::ZERO, Vec3::Y, &[(0.332, 0.0), (0.332, 0.011), (0.0, 0.011)], 36) };
    k.paint(nub, S::Galvanised, 0.0);
    for (x, z) in (0..81).map(|i| ((i % 9 - 4) as f32 * 0.066, (i / 9 - 4) as f32 * 0.066)) {
        if if square { z.abs() < 0.22 } else { (0.1..0.29).contains(&x.hypot(z)) } {
            k.boxed(Vec3::new(x, 0.014, z), Vec3::new(0.042, 0.007, 0.042));
        }
    }
    k.paint(Color::BLACK, S::Plain, 0.0);
    if square { k.boxed(Vec3::Y * 0.015, Vec3::new(0.008, 0.006, 0.54)) } else { k.ring(Vec3::Y * 0.012, 0.09, 0.006, Vec3::Y) };
    for s in [-1.0f32, 1.0] {
        k.boxed(Vec3::new(s * 0.31, 0.012, 0.0), Vec3::new(0.03, 0.004, 0.05));
    }
}

fn drain(k: &mut Kit, st: &Street) {
    let (w, d) = if land(st.country) == Land::Us { (0.9f32, 0.5f32) } else { (0.46, 0.46) };
    k.paint(IRON, S::Galvanised, 0.0);
    k.boxed(Vec3::Y * 0.012, Vec3::new(w, 0.024, d));
    k.paint(Color::BLACK, S::Plain, 0.0);
    k.boxed(Vec3::Y * 0.0225, Vec3::new(w - 0.1, 0.006, d - 0.1));
    k.paint(candy(64, 62, 60), S::Galvanised, 0.0);
    let n = ((w - 0.1) / 0.06) as i32;
    for i in 0..n {
        k.boxed(Vec3::new((i as f32 + 0.5) * (w - 0.1) / n as f32 - (w - 0.1) * 0.5, 0.029, 0.0), Vec3::new(0.026, 0.014, d - 0.08));
    }
    k.boxed(Vec3::Y * 0.029, Vec3::new(w - 0.08, 0.014, 0.03));
}

fn planter(k: &mut Kit, m: &mut Marks, st: &Street) {
    if st.seed & 1 == 0 {
        k.paint(candy(172, 168, 158), S::Concrete, 0.2);
        k.turn(Vec3::ZERO, Vec3::Y, &[(0.4, 0.0), (0.44, 0.04), (0.58, 0.5), (0.62, 0.52), (0.62, 0.6), (0.54, 0.6), (0.52, 0.52)], 32);
        k.paint(candy(70, 50, 38), S::Soil, 0.0);
        k.turn(Vec3::Y * 0.5, Vec3::Y, &[(0.53, 0.0), (0.0, 0.04)], 20);
    } else {
        props::planter(k, 1.1, 0.56);
    }
    for i in 0..11u32 {
        let d = Quat::from_rotation_y(i as f32 * 2.4) * Vec3::X * (0.1 * i as f32).sqrt() * 0.42;
        let p = k.p(d + Vec3::Y * 0.5);
        let kind = [Plant::Daisy, Plant::Lavender, Plant::Rose, Plant::Herb][((st.seed >> 2) + i) as usize & 3];
        clump(m.leaf, kind, p, 0.34 + 0.1 * (i % 3) as f32, 1 + (i % 4) as u8, st.seed ^ (i * 77));
    }
}

fn toilets(k: &mut Kit, m: &mut Marks, st: &Street) {
    let (w, d, h) = (3.4f32, 2.4f32, 2.7f32);
    k.paint(candy(150, 148, 142), S::Concrete, 0.0);
    k.boxed(Vec3::Y * 0.05, Vec3::new(w + 0.2, 0.12, d + 0.2));
    k.paint(if land(st.country) == Land::Fr { candy(118, 126, 122) } else { candy(96, 116, 100) }, S::Boards, 0.0);
    k.boxed(Vec3::Y * (h * 0.5 + 0.1), Vec3::new(w, h, d));
    k.paint(candy(60, 64, 66), S::Metal, 0.0);
    k.round(Vec3::Y * (h + 0.17), Vec3::new(w + 0.5, 0.14, d + 0.5), 0.04, FRONT);
    for x in [-0.85f32, 0.85] {
        k.paint(candy(58, 64, 66), S::Paint, 0.45);
        k.boxed(Vec3::new(x, 1.17, d * 0.5 + 0.015), Vec3::new(1.05, 2.15, 0.04));
        k.paint(candy(190, 194, 190), S::Paint, 0.4);
        k.boxed(Vec3::new(x, 1.15, d * 0.5 + 0.03), Vec3::new(0.95, 2.05, 0.03));
        k.paint(STEEL, S::Chrome, 0.3);
        k.boxed(Vec3::new(x + 0.38, 1.1, d * 0.5 + 0.06), Vec3::new(0.03, 0.18, 0.03));
        board(k, m, Vec3::new(x, 1.7, d * 0.5 + 0.055), (0.28, 0.28), if x < 0.0 { "M" } else { "F" }, BLUE, WHITE);
    }
    board(k, m, Vec3::new(0.0, 2.48, d * 0.5 + 0.02), (1.3, 0.3), match land(st.country) { Land::Us => "RESTROOMS", Land::Gb => "TOILETS", Land::Fr => "TOILETTES", _ => "WC" }, BLUE, WHITE);
}

fn signals(k: &mut Kit, m: &mut Marks, st: &Street) {
    let l = land(st.country);
    let us = l == Land::Us;
    let case = match l { Land::Us => candy(214, 168, 30), Land::De => candy(24, 48, 40), _ => candy(20, 21, 22) };
    k.paint(match l { Land::Us => STEEL, Land::Gb => candy(34, 36, 38), _ => candy(120, 126, 126) }, S::Paint, 0.45);
    let top = if us { 5.6 } else { 3.5 };
    k.turn(Vec3::ZERO, Vec3::Y, &[(0.16, 0.0), (0.16, 0.1), (0.1, 0.16), (if us { 0.09 } else { 0.06 }, 0.4), (0.055, top), (0.0, top + 0.03)], 16);
    let mut heads = vec![(Vec3::new(0.0, 2.75, 0.2), false)];
    if us {
        k.curve(Vec3::new(0.0, top - 0.4, 0.0), Vec3::new(1.2, top + 0.35, 0.0), Vec3::new(4.4, top + 0.3, 0.0), 0.05);
        heads.extend([(Vec3::new(2.4, top - 0.45, 0.14), true), (Vec3::new(4.2, top - 0.4, 0.14), true)]);
    }
    for (c, hung) in heads {
        k.paint(case, S::Paint, 0.45);
        k.round(c + Vec3::Z * 0.02, Vec3::new(0.34, 1.02, 0.2), 0.04, FRONT);
        if hung {
            k.rod(c + Vec3::new(0.0, 0.5, -0.1), c + Vec3::new(0.0, 0.72, -0.14), 0.025);
        }
        if l == Land::Gb || hung {
            k.paint(col(if hung { INK } else { WHITE }), S::Paint, 0.45);
            k.plate(c - Vec3::Z * 0.06, &rounded(0.62, 1.26, 0.06), 0.012);
            k.paint(col(INK), S::Paint, 0.45);
            k.plate(c - Vec3::Z * 0.05, &rounded(0.56, 1.2, 0.05), 0.012);
        }
        for (j, lens) in [candy(255, 48, 40), candy(58, 40, 14), candy(8, 34, 20)].into_iter().enumerate() {
            let o = c + Vec3::new(0.0, 0.32 - j as f32 * 0.32, 0.12);
            k.paint(candy(16, 17, 18), S::Paint, 0.5);
            k.turn(o - Vec3::Z * 0.02, Vec3::Z, &[(0.125, 0.0), (0.125, 0.09), (0.11, 0.09), (0.11, 0.02)], 20);
            let vis: Vec<Vec3> = (0..=10).map(|i| { let a = PI * i as f32 / 10.0; o + Vec3::new(a.cos() * 0.122, a.sin() * 0.122, 0.1) }).collect();
            k.tube(&vis, 0.014, 5);
            k.paint(lens, S::Glass, 0.15);
            k.turn(o, Vec3::Z, &[(0.112, 0.0), (0.075, 0.025), (0.0, 0.035)], 20);
            if j == 0 {
                m.glow.colour(candy(255, 60, 50));
                let at = k.p(o + Vec3::Z * 0.03);
                m.glow.cuboid(at, Vec3::new(0.11, 0.11, 0.012), k.yaw());
            }
        }
    }
    k.paint(col(INK), S::Paint, 0.5);
    k.round(Vec3::new(-0.2, 2.2, 0.0), Vec3::new(0.18, 0.5, 0.2), 0.03, FRONT);
    for (y, c) in [(2.32, candy(230, 40, 36)), (2.1, candy(24, 90, 50))] {
        k.paint(c, S::Glass, 0.2);
        k.boxed(Vec3::new(-0.294, y, 0.0), Vec3::new(0.012, 0.14, 0.1));
    }
    k.paint(candy(234, 190, 34), S::Paint, 0.4);
    k.round(Vec3::new(0.0, 1.1, 0.12), Vec3::new(0.13, 0.22, 0.09), 0.02, FRONT);
    k.paint(STEEL, S::Chrome, 0.3);
    k.turn(Vec3::new(0.0, 1.08, 0.165), Vec3::Z, &[(0.032, 0.0), (0.026, 0.012), (0.0, 0.014)], 14);
}

fn mini_roundabout(k: &mut Kit, hand: f32) {
    k.paint(candy(234, 234, 228), S::Plain, 0.0);
    k.turn(Vec3::ZERO, Vec3::Y, &[(1.3, 0.0), (1.3, 0.008), (1.0, 0.05), (0.5, 0.085), (0.0, 0.095)], 40);
    for a in 0..3 {
        let q = Quat::from_rotation_y(a as f32 * TAU / 3.0);
        let on = |t: f32| q * Vec3::new(t.cos() * 1.85, 0.008, t.sin() * 1.85);
        for i in 0..9 {
            let t = hand * (0.1 + i as f32 * 0.085);
            k.slope(on(t), Vec3::new(0.16, 0.008, 0.2), q * Quat::from_rotation_y(-t));
        }
        let tip = hand * 0.94;
        k.within(on(tip), q * Quat::from_rotation_y(-tip) * Quat::from_rotation_x(hand * FRAC_PI_2), |k| {
            k.plate(Vec3::ZERO, &polygon(3, 0.28, FRAC_PI_2), 0.008);
        });
    }
}

pub fn fixture(k: &mut Kit, m: &mut Marks, kind: F, st: &Street) {
    let l = land(st.country);
    let flush = matches!(kind, F::Manhole | F::MiniRoundabout | F::TrafficCalming | F::UnmarkedCrossing | F::Drain) || st.model() == "stolperstein";
    if flush {
        k.at.y -= if kind == F::Drain { 0.026 } else { 0.004 };
    }
    match kind {
        F::StreetLight => streetlight(k, m, st),
        F::Hydrant => hydrant(k, m, st),
        F::StopSign => props::stop_sign(k, m),
        F::GiveWay => props::give_way(k, m, st),
        F::SpeedLimit | F::SpeedZone => props::speed_sign(k, m, st, kind == F::SpeedZone),
        F::TrafficSignals => signals(k, m, st),
        F::UtilityPole => props::pole(k, st),
        F::Crossing if l == Land::Gb => beacon(k, m),
        F::Crossing | F::TrafficSign => sign_post(k, m, st, kind),
        F::UnmarkedCrossing => tactile(k, l, 1.6, 0.8, 0.012),
        F::StreetNameSign => name_sign(k, m, st),
        F::KerbRamp => kerb_ramp(k, l),
        F::TrafficCalming => calming(k, st),
        F::TurningCircle => {}
        F::MiniRoundabout => mini_roundabout(k, if l == Land::Gb { 1.0 } else { -1.0 }),
        F::Bollard => bollard(k, st),
        F::Gate => gate(k, st),
        F::LiftGate => lift_gate(k),
        F::CycleBarrier => cycle_barrier(k),
        F::BusStop | F::TramStop => stop_post(k, m, st, kind == F::TramStop),
        F::Shelter => shelter(k, m, st),
        F::Bench => bench(k, st),
        F::PicnicTable => picnic(k),
        F::WasteBin => waste_bin(k, m, st),
        F::Recycling => recycling(k, m, st),
        F::GritBin => grit_bin(k, m),
        F::PostBox => post_box(k, m, st),
        F::PhoneBox => phone_box(k, m, st),
        F::CycleStand => cycle_stand(k, st),
        F::ChargingPoint => charger(k, m),
        F::TicketMachine => ticket(k, m, st),
        F::VendingMachine => vending(k, m, st),
        F::ParkingMeter => meter(k),
        F::DrinkingFountain => drinking(k, st),
        F::Fountain => fountain(k, m),
        F::Artwork => artwork(k, st),
        F::Memorial => memorial(k, m, st),
        F::Flagpole => flagpole(k, st),
        F::InformationBoard => info_board(k, m, st),
        F::Cabinet => cabinet(k, st),
        F::Transformer => transformer(k, st),
        F::Mast => mast(k, st),
        F::Camera => camera(k),
        F::Defibrillator => defibrillator(k, m),
        F::Manhole => manhole(k, st),
        F::Drain => drain(k, st),
        F::Planter => planter(k, m, st),
        F::PlayEquipment | F::FitnessEquipment => crate::playground::item(k, m, st, kind == F::FitnessEquipment),
        F::Toilets => toilets(k, m, st),
        F::Pole => post(k, st.height(5.0).clamp(1.5, 12.0)),
    }
}
