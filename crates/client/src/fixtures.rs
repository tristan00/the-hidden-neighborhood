use std::f32::consts::{FRAC_1_SQRT_2, FRAC_PI_2, FRAC_PI_4, PI, TAU};

use area::FixtureKind as F;
use bevy::prelude::*;
use sim::map::{DrivingSide, CABINET_SIZE};

use crate::engine::look;
use crate::flora::plant::{clump, Plant};
use crate::kit::{polygon, rounded, Kit};
use crate::paint::{candy, shade};
use crate::props::{self, disc, pick, post, Marks, Street, DARK, OAK, STEEL};
use crate::signs::{ink_for, SignFace};
use crate::surface::Surface as S;

pub type Rgb = [u8; 3];
pub const WHITE: Rgb = [244, 244, 240];
pub const INK: Rgb = [24, 24, 26];
pub const RED: Rgb = [192, 28, 36];
pub const BLUE: Rgb = [24, 74, 152];
const YELLOW: Rgb = [246, 196, 22];

pub fn col([r, g, b]: Rgb) -> Color {
    candy(r, g, b)
}

fn v(x: f32, y: f32, z: f32) -> Vec3 {
    Vec3::new(x, y, z)
}

const FLAT: Quat = Quat::from_xyzw(-FRAC_1_SQRT_2, 0.0, 0.0, FRAC_1_SQRT_2);
const FRONT: Quat = Quat::IDENTITY;
const BACK: Quat = Quat::from_xyzw(0.0, 1.0, 0.0, 0.0);
const CLEAR: Color = Color::srgba(0.72, 0.84, 0.86, 0.22);

#[allow(clippy::too_many_arguments)]
pub fn say_caps(k: &Kit, m: &mut Marks, c: Vec3, q: Quat, size: (f32, f32), text: &str, bg: Rgb, fg: Rgb, caps: bool) {
    let at = |x: f32, y: f32| k.p(c + q * v(x * size.0 * 0.5, y * size.1 * 0.5, 0.0));
    m.signs.push(SignFace { corners: [at(-1.0, -1.0), at(1.0, -1.0), at(1.0, 1.0), at(-1.0, 1.0)], normal: k.q * (q * Vec3::Z), text: text.into(), bg, fg, serif: false, caps });
}

#[allow(clippy::too_many_arguments)]
pub fn say(k: &Kit, m: &mut Marks, c: Vec3, q: Quat, size: (f32, f32), text: &str, bg: Rgb, fg: Rgb) {
    say_caps(k, m, c, q, size, text, bg, fg, false);
}

fn board(k: &mut Kit, m: &mut Marks, c: Vec3, size: (f32, f32), text: &str, bg: Rgb, fg: Rgb) {
    k.paint(col(bg), S::Paint, 0.45).sign_board(c, size.0, size.1, 0.016);
    for (z, q) in [(0.011, FRONT), (-0.011, BACK)] {
        say(k, m, c + Vec3::Z * z, q, (size.0 * 0.86, size.1 * 0.8), text, bg, fg);
    }
}

#[allow(clippy::too_many_arguments)]
pub fn street_plate(k: &mut Kit, m: &mut Marks, c: Vec3, w: f32, h: f32, bg: Rgb, fg: Rgb, text: &str, low: bool, both: bool, caps: bool) {
    if low {
        k.paint(candy(40, 42, 42), S::Paint, 0.4).pair_x(w * 0.5 + 0.025, c.y - 0.35, -0.02, v(0.05, c.y + 0.12, 0.05));
    }
    k.paint(col(fg), S::Paint, 0.4).boxed(c, v(w + 0.04, h + 0.04, 0.018));
    k.paint(col(bg), S::Paint, 0.4).boxed(c, v(w, h, 0.024));
    for &(z, q) in if both { &[(0.014, FRONT), (-0.014, BACK)][..] } else { &[(0.014, FRONT)][..] } {
        say_caps(k, m, c + Vec3::Z * z, q, (w, h), text, bg, fg, caps);
    }
}

pub fn pane(m: &mut Marks, k: &Kit, c: Vec3, u: Vec3, v: Vec3, tint: Color) {
    m.glass.colour(tint);
    let p = |x: f32, y: f32| k.p(c + u * x + v * y);
    m.glass.quad(p(-1.0, -1.0), p(1.0, -1.0), p(1.0, 1.0), p(-1.0, 1.0), k.q * u.cross(v));
}

fn light(k: &Kit, m: &mut Marks, c: Vec3, size: Vec3) {
    m.glow.colour(look::WINDOW_GLOW.colour());
    let at = k.p(c);
    m.glow.cuboid(at, size, k.yaw());
    m.lamps.push(at);
}

fn streetlight(k: &mut Kit, m: &mut Marks, st: &Street) {
    let tall = st.height(6.5).clamp(2.0, 20.0);
    match st.model() {
        "gas" | "gaslight" => gas_lamp(k, m, tall.min(4.2)),
        _ if tall < 4.6 => post_top(k, m, tall),
        _ => props::lamp(k, m.glow, m.lamps, tall, 1.1, st.median),
    }
}

fn gas_lamp(k: &mut Kit, m: &mut Marks, tall: f32) {
    let h = tall - 0.75;
    k.paint(candy(28, 44, 36), S::Paint, 0.45)
        .turn(Vec3::ZERO, Vec3::Y, &[(0.17, 0.0), (0.17, 0.12), (0.14, 0.16), (0.11, 0.6), (0.13, 0.64), (0.13, 0.7), (0.08, 0.76), (0.055, 1.2), (0.06, 1.24), (0.045, 1.3), (0.035, h - 0.05), (0.06, h), (0.03, h + 0.04)], 16)
        .rod(v(-0.32, h - 0.32, 0.0), v(0.32, h - 0.32, 0.0), 0.015);
    for s in [-1.0f32, 1.0] {
        k.ball(v(s * 0.32, h - 0.32, 0.0), Vec3::splat(0.028))
            .curve(v(s * 0.03, h, 0.0), v(s * 0.18, h + 0.02, 0.0), v(s * 0.12, h + 0.14, 0.0), 0.012);
    }
    for a in 0..4 {
        let d = Quat::from_rotation_y(a as f32 * FRAC_PI_2 + FRAC_PI_4) * Vec3::X;
        k.rod(d * 0.17 + Vec3::Y * (h + 0.1), d * 0.28 + Vec3::Y * (h + 0.52), 0.012);
        let n = Quat::from_rotation_y(a as f32 * FRAC_PI_2) * Vec3::X;
        pane(m, k, n * 0.16 + Vec3::Y * (h + 0.31), v(-n.z, 0.0, n.x) * 0.15, Vec3::Y * 0.2 + n * 0.035, Color::srgba(0.95, 0.93, 0.82, 0.35));
    }
    k.frustum(Vec3::Y * (h + 0.07), &[(0.1, 0.1, 0.0), (0.13, 0.13, 0.02), (0.13, 0.13, 0.05)])
        .frustum(Vec3::Y * (h + 0.5), &[(0.22, 0.22, 0.0), (0.22, 0.22, 0.03), (0.1, 0.1, 0.14), (0.1, 0.1, 0.19), (0.12, 0.12, 0.2), (0.03, 0.03, 0.26)])
        .ball(Vec3::Y * (h + 0.79), Vec3::splat(0.035));
    light(k, m, Vec3::Y * (h + 0.3), v(0.08, 0.16, 0.08));
}

fn post_top(k: &mut Kit, m: &mut Marks, tall: f32) {
    k.paint(candy(86, 92, 92), S::Paint, 0.5)
        .turn(Vec3::ZERO, Vec3::Y, &[(0.09, 0.0), (0.09, 0.9), (0.06, 0.95), (0.045, tall - 0.45)], 14)
        .paint(candy(52, 56, 58), S::Paint, 0.45)
        .turn(Vec3::Y * (tall - 0.45), Vec3::Y, &[(0.07, 0.0), (0.11, 0.05), (0.11, 0.08)], 18);
    for a in 0..3 {
        let d = Quat::from_rotation_y(a as f32 * TAU / 3.0) * Vec3::X * 0.13;
        k.rod(d * 0.8 + Vec3::Y * (tall - 0.4), d * 1.5 + Vec3::Y * (tall - 0.06), 0.01);
    }
    k.turn(Vec3::Y * (tall - 0.08), Vec3::Y, &[(0.08, -0.02), (0.3, 0.0), (0.3, 0.02), (0.12, 0.08), (0.0, 0.1)], 22);
    for a in 0..8 {
        let n = Quat::from_rotation_y(a as f32 * FRAC_PI_4) * Vec3::X;
        pane(m, k, n * 0.13 + Vec3::Y * (tall - 0.23), v(-n.z, 0.0, n.x) * 0.056, Vec3::Y * 0.14 + n * 0.02, Color::srgba(0.95, 0.95, 0.9, 0.35));
    }
    light(k, m, Vec3::Y * (tall - 0.14), v(0.14, 0.04, 0.14));
}

fn hydrant(k: &mut Kit) {
    props::hydrant(k, candy(188, 34, 32), candy(206, 208, 206));
}

fn sign_post(k: &mut Kit, m: &mut Marks, st: &Street, kind: F) {
    let (text, model) = (st.text(), st.model());
    let (tm, tt) = (model.to_ascii_lowercase(), text.to_ascii_lowercase());
    let has = |needle: &str| tm.contains(needle) || tt.contains(needle);
    let walk = kind == F::Crossing || has("crossing") || has("pedestrian");
    post(k, 2.6);
    let back = |k: &mut Kit, pts: &[(f32, f32)], y: f32| {
        k.paint(candy(140, 144, 144), S::Galvanised, 0.0).plate(v(0.0, y, 0.037), pts, 0.006);
    };
    if has("oneway") || has("one_way") || has("one way") {
        let shape = rounded(0.92, 0.34, 0.03);
        back(k, &shape, 2.25);
        k.paint(col(BLUE), S::Paint, 0.4).plate(v(0.0, 2.25, 0.048), &shape, 0.01)
            .paint(col(WHITE), S::Paint, 0.4)
            .boxed(v(-0.08, 2.25, 0.056), v(0.54, 0.1, 0.006))
            .plate(v(0.24, 2.25, 0.056), &polygon(3, 0.13, 0.0), 0.006);
        say_caps(k, m, v(-0.06, 2.25, 0.062), FRONT, (0.5, 0.11), "ONE WAY", WHITE, INK, true);
        return;
    }
    if has("no_entry") || has("do_not_enter") {
        back(k, &polygon(28, 0.32, 0.0), 2.25);
        disc(k, 2.25, 0.046, 0.32, col(RED), 28, 0.0);
        k.paint(col(WHITE), S::Paint, 0.42).boxed(v(0.0, 2.25, 0.058), v(0.46, 0.11, 0.008));
        return;
    }
    if has("no_parking") {
        back(k, &polygon(28, 0.31, 0.0), 2.25);
        disc(k, 2.25, 0.046, 0.31, col(RED), 28, 0.0);
        disc(k, 2.25, 0.052, 0.23, col(BLUE), 28, 0.0);
        k.paint(col(RED), S::Paint, 0.42).turned(v(0.0, 2.25, 0.061), v(0.48, 0.058, 0.008), Quat::from_rotation_z(-FRAC_PI_4));
        return;
    }
    if has("parking") {
        let shape = rounded(0.56, 0.56, 0.04);
        back(k, &shape, 2.25);
        k.paint(col(BLUE), S::Paint, 0.42).plate(v(0.0, 2.25, 0.048), &shape, 0.01);
        say_caps(k, m, v(0.0, 2.25, 0.056), FRONT, (0.44, 0.44), "P", BLUE, WHITE, true);
        return;
    }
    if has("priority") {
        let outer = polygon(4, 0.38, 0.0);
        back(k, &outer, 2.25);
        k.paint(col(WHITE), S::Paint, 0.42).plate(v(0.0, 2.25, 0.047), &outer, 0.01)
            .paint(col(INK), S::Paint, 0.42).plate(v(0.0, 2.25, 0.053), &polygon(4, 0.31, 0.0), 0.006)
            .paint(col(YELLOW), S::Paint, 0.42).plate(v(0.0, 2.25, 0.058), &polygon(4, 0.28, 0.0), 0.006);
        return;
    }
    if has("cycle") || has("bike") {
        back(k, &polygon(28, 0.3, 0.0), 2.25);
        disc(k, 2.25, 0.046, 0.3, col(WHITE), 28, 0.0);
        disc(k, 2.25, 0.052, 0.275, col(BLUE), 28, 0.0);
        k.paint(col(WHITE), S::Paint, 0.42)
            .ring(v(-0.12, 2.19, 0.06), 0.075, 0.014, Vec3::Z)
            .ring(v(0.12, 2.19, 0.06), 0.075, 0.014, Vec3::Z)
            .rod(v(-0.12, 2.19, 0.06), v(-0.02, 2.29, 0.06), 0.014)
            .rod(v(-0.02, 2.29, 0.06), v(0.09, 2.29, 0.06), 0.014)
            .rod(v(0.12, 2.19, 0.06), v(0.06, 2.33, 0.06), 0.014)
            .rod(v(-0.12, 2.19, 0.06), v(0.01, 2.19, 0.06), 0.014)
            .rod(v(0.01, 2.19, 0.06), v(0.08, 2.29, 0.06), 0.014);
        return;
    }
    let warn = !walk && (model.starts_with('W') || has("warn") || has("caution") || has("school") || (text.is_empty() && st.seed & 1 == 0));
    if walk {
        back(k, &rounded(0.62, 0.62, 0.05), 2.2);
        k.paint(col(BLUE), S::Paint, 0.45).plate(v(0.0, 2.2, 0.048), &rounded(0.62, 0.62, 0.05), 0.01);
        disc(k, 2.13, 0.056, 0.3, col(WHITE), 3, FRAC_PI_2);
        walker(k, v(0.0, 2.12, 0.064), 0.26);
    } else if warn {
        back(k, &polygon(3, 0.42, FRAC_PI_2), 2.2);
        disc(k, 2.2, 0.046, 0.42, col(RED), 3, FRAC_PI_2);
        disc(k, 2.2, 0.053, 0.31, col(WHITE), 3, FRAC_PI_2);
        k.paint(col(INK), S::Paint, 0.4).boxes(&[(v(0.0, 2.24, 0.062), v(0.05, 0.17, 0.006)), (v(0.0, 2.09, 0.062), v(0.05, 0.05, 0.006))]);
    } else {
        let (rim, mid) = pick(&[(RED, WHITE), (RED, BLUE), (BLUE, BLUE)], st.seed >> 3);
        back(k, &polygon(28, 0.3, 0.0), 2.25);
        disc(k, 2.25, 0.046, 0.3, col(rim), 28, 0.0);
        disc(k, 2.25, 0.052, if rim == mid { 0.28 } else { 0.22 }, col(mid), 28, 0.0);
        if rim == BLUE {
            k.paint(col(WHITE), S::Paint, 0.45).boxed(v(0.0, 2.2, 0.061), v(0.06, 0.24, 0.006)).plate(v(0.0, 2.35, 0.061), &polygon(3, 0.11, FRAC_PI_2), 0.006);
        } else if mid == BLUE {
            k.paint(col(RED), S::Paint, 0.45).turned(v(0.0, 2.25, 0.061), v(0.46, 0.055, 0.006), Quat::from_rotation_z(-FRAC_PI_4));
        }
        if !text.is_empty() {
            board(k, m, v(0.0, 1.78, 0.05), (0.56, 0.22), text, WHITE, INK);
        }
    }
}

pub fn walker(k: &mut Kit, c: Vec3, h: f32) {
    k.paint(col(INK), S::Paint, 0.45).plate(c + Vec3::Y * h * 0.4, &polygon(14, h * 0.1, 0.0), 0.005);
    for (a, b, w) in [((0.0, 0.27), (-0.02, -0.04), 0.14), ((-0.02, -0.02), (-0.2, -0.46), 0.09), ((0.0, -0.02), (0.17, -0.46), 0.09), ((0.02, 0.22), (-0.2, -0.02), 0.065), ((0.0, 0.22), (0.2, 0.02), 0.065)] {
        let (p, q) = (Vec2::from(a) * h, Vec2::from(b) * h);
        let d = q - p;
        k.turned(c + ((p + q) * 0.5).extend(0.0), v(w * h, d.length() + w * h * 0.4, 0.005), Quat::from_rotation_z(-d.x.atan2(d.y)));
    }
}

fn name_sign(k: &mut Kit, m: &mut Marks, st: &Street) {
    let text = st.text();
    let w = (0.32 + 0.075 * text.chars().count() as f32).clamp(0.7, 1.8);
    post(k, 2.5);
    board(k, m, v(w * 0.5 - 0.03, 2.61, 0.0), (w, 0.18), text, BLUE, WHITE);
}

fn tactile(k: &mut Kit, w: f32, d: f32, y: f32) {
    k.paint(candy(206, 186, 144), S::Concrete, 0.3).slab(Vec3::Y * (y - 0.012), v(w, 0.03, d));
    let gap = 0.066;
    let (nx, nz) = ((w / gap) as i32 - 1, (d / gap) as i32 - 1);
    for (i, j) in (0..nx).flat_map(|i| (0..nz).map(move |j| (i, j))) {
        k.turn(v((i as f32 - (nx - 1) as f32 * 0.5) * gap, y + 0.002, (j as f32 - (nz - 1) as f32 * 0.5) * gap), Vec3::Y, &[(0.018, 0.0), (0.012, 0.007), (0.0, 0.008)], 6);
    }
}

fn kerb_ramp(k: &mut Kit) {
    let (w, d, h) = (1.3f32, 1.1f32, 0.1f32);
    k.paint(candy(176, 172, 164), S::Concrete, 0.0)
        .extrude(&[(-d * 0.5, 0.0), (-d * 0.5, h), (d * 0.5, 0.015), (d * 0.5, 0.0)], -w * 0.5, w * 0.5);
    for s in [-1.0f32, 1.0] {
        let (x0, x1) = (s * w * 0.5, s * (w * 0.5 + 0.5));
        let [a, b, c, e, f, g] = [(x0, 0.016, 0.5), (x0, h, -0.5), (x1, h, -0.5), (x1, h, 0.5), (x1, 0.0, 0.5), (x0, 0.0, 0.5)].map(|(x, y, z)| k.p(v(x, y, z * d)));
        k.g.tri(a, b, e, Vec3::Y);
        k.g.tri(b, c, e, Vec3::Y);
        k.g.quad(a, e, f, g, k.q * Vec3::Z);
    }
    k.within(v(0.0, 0.05, 0.1), Quat::from_rotation_x((h - 0.015).atan2(d)), |k| tactile(k, w - 0.1, 0.62, 0.012));
}

fn calming(k: &mut Kit, st: &Street) {
    let w = st.map.roads.iter().map(|r| (sim::map::dist_to_way(st.pos, r), r.width)).filter(|r| r.0 < 6.0).min_by(|a, b| a.0.total_cmp(&b.0)).map_or(5.5, |r| r.1);
    let arrows = |k: &mut Kit, z: f32, y: f32, t: f32| {
        k.paint(candy(224, 222, 214), S::Asphalt, 0.3);
        for (x, s) in [(-0.25f32, 1.0f32), (-0.25, -1.0), (0.25, 1.0), (0.25, -1.0)] {
            k.within(v(x * w, y + 0.004, s * z), Quat::from_rotation_x(s * t - FRAC_PI_2), |k| {
                k.plate(Vec3::ZERO, &[(-w * 0.1, -s * 0.55), (w * 0.1, -s * 0.55), (0.0, s * 0.55)], 0.006);
            });
        }
    };
    match st.model() {
        "cushion" => for x in [-0.25f32, 0.25] {
            k.paint(candy(140, 62, 50), S::BrickPaving, 0.0).frustum(Vec3::X * x * w, &[(0.85, 1.2, 0.0), (0.55, 0.75, 0.075)])
                .paint(candy(226, 224, 218), S::Asphalt, 0.3);
            for s in [-1.0f32, 1.0] {
                k.slope(v(x * w, 0.042, s * 0.98), v(0.3, 0.006, 0.36), Quat::from_rotation_x(s * 0.165));
            }
        },
        "table" => {
            k.paint(candy(150, 84, 64), S::BrickPaving, 0.0).extrude(&[(-4.1, 0.0), (-3.2, 0.09), (3.2, 0.09), (4.1, 0.0)], -w * 0.5, w * 0.5);
            arrows(k, 3.65, 0.052, 0.1);
        }
        "bump" => for i in 0..(w / 0.5) as i32 {
            let x = i as f32 * 0.5 - w * 0.5;
            k.paint(if i % 2 == 0 { candy(34, 34, 34) } else { col(YELLOW) }, S::Rubber, 0.0)
                .extrude(&[(-0.21, 0.0), (-0.15, 0.04), (-0.05, 0.06), (0.05, 0.06), (0.15, 0.04), (0.21, 0.0)], x, x + 0.5);
        },
        _ => {
            let prof: Vec<(f32, f32)> = (0..=10).map(|i| { let t = i as f32 / 10.0; (1.85 * (2.0 * t - 1.0), 0.095 * (PI * t).sin()) }).collect();
            k.paint(candy(58, 57, 58), S::Asphalt, 0.0).extrude(&prof, -w * 0.5, w * 0.5);
            arrows(k, 1.2, 0.06, 0.11);
        }
    }
}

fn bollard(k: &mut Kit) {
    k.paint(candy(52, 56, 60), S::Paint, 0.4)
        .turn(Vec3::ZERO, Vec3::Y, &[(0.085, 0.0), (0.085, 0.92), (0.07, 0.98), (0.0, 1.0)], 20)
        .paint(col(WHITE), S::Paint, 0.4).turn(Vec3::Y * 0.78, Vec3::Y, &[(0.088, 0.0), (0.088, 0.07)], 20);
}

fn gate(k: &mut Kit, st: &Street) {
    if st.model() == "kissing_gate" {
        let hoop: Vec<Vec3> = (0..=12).map(|i| { let a = PI * i as f32 / 12.0; v(a.cos() * 0.75, 0.0, -a.sin() * 0.75) }).collect();
        k.paint(STEEL, S::Galvanised, 0.0);
        for y in [0.2, 0.55, 0.9, 1.2] {
            k.tube(&hoop.iter().map(|p| *p + Vec3::Y * y).collect::<Vec<_>>(), 0.02, 8);
        }
        for i in [0, 4, 8, 12] {
            k.rod(hoop[i], hoop[i] + Vec3::Y * 1.2, 0.028);
        }
        k.paint(candy(96, 66, 44), S::Timber, 0.9)
            .slat_run(v(0.0, 0.2, -0.16), Vec3::Y * 0.245, 5, v(0.03, 0.09, 1.0), 0.0, FRONT, |_, _| {})
            .boxes(&[(v(0.0, 0.675, 0.34), v(0.09, 1.35, 0.09)), (v(0.0, 0.62, -0.64), v(0.09, 1.24, 0.09))])
            .pair_x(0.95, 0.66, 0.0, v(0.11, 1.32, 0.11));
        return;
    }
    let w = 2.6;
    let (c, s) = if st.seed & 1 == 0 { (shade(OAK, 0.72), S::Timber) } else { (candy(52, 78, 60), S::Paint) };
    let d = Vec2::new(w - 0.1, 0.92);
    k.paint(c, s, 0.1).pair_x(w * 0.5 + 0.1, 0.68, 0.0, v(0.16, 1.36, 0.16))
        .boxes(&[(v(-w * 0.5 + 0.06, 0.66, 0.0), v(0.08, 1.2, 0.07)), (v(w * 0.5 - 0.06, 0.62, 0.0), v(0.08, 1.06, 0.07))])
        .paint(c, s, 0.9).slat_run(v(0.0, 0.18, 0.0), Vec3::Y * 0.23, 5, v(w - 0.06, 0.08, 0.03), 0.0, FRONT, |_, _| {})
        .turned(v(0.0, 0.64, 0.03), v(d.length(), 0.08, 0.028), Quat::from_rotation_z((d.y / d.x).atan()))
        .paint(STEEL, S::Galvanised, 0.0)
        .boxes(&[(v(-w * 0.5 - 0.02, 0.3, 0.04), v(0.3, 0.04, 0.02)), (v(-w * 0.5 - 0.02, 1.1, 0.04), v(0.3, 0.04, 0.02)), (v(w * 0.5 + 0.01, 1.0, 0.05), v(0.16, 0.03, 0.02))]);
}

fn lift_gate(k: &mut Kit) {
    k.paint(candy(240, 190, 40), S::Paint, 0.4).round(v(0.0, 0.55, 0.0), v(0.36, 1.1, 0.3), 0.03, FRONT)
        .paint(DARK, S::Plastic, 0.5).round(v(0.0, 1.13, 0.0), v(0.4, 0.08, 0.34), 0.02, FRONT).boxed(v(0.0, 0.7, 0.152), v(0.18, 0.26, 0.01))
        .slat_run(v(0.1, 0.92, 0.2), Vec3::X * 0.4, 10, v(0.4, 0.11, 0.05), 0.0, FRONT, |k, i| { k.paint(col(if i % 2 == 0 { WHITE } else { RED }), S::Paint, 0.4); })
        .paint(STEEL, S::Galvanised, 0.0).boxed(v(4.0, 0.45, 0.2), v(0.08, 0.9, 0.08))
        .turn(v(0.0, 0.92, 0.15), Vec3::Z, &[(0.09, 0.0), (0.09, 0.08), (0.0, 0.085)], 18);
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
        hoop(k, v(x, 0.0, z), 1.2, 1.05, 0.026, Vec3::X);
        k.rod(v(x - 0.6, 0.55, z), v(x + 0.6, 0.55, z), 0.022).paint(col(RED), S::Paint, 0.4);
        for d in [-0.3f32, 0.0, 0.3] {
            k.rod(v(x + d - 0.07, 1.05, z), v(x + d + 0.07, 1.05, z), 0.03);
        }
    }
}

fn near_shelter(st: &Street) -> bool {
    st.map.props.iter().any(|p| p.kind.fixture() == Some(F::Shelter) && p.pos.dist(st.pos) < 0.8)
}

fn stop_post(k: &mut Kit, m: &mut Marks, st: &Street, tram: bool) {
    let name = st.text();
    let has_shelter = near_shelter(st);
    let draw_pole = |k: &mut Kit, m: &mut Marks| {
        post(k, 2.85);
        let badge = if tram { [30, 96, 74] } else { BLUE };
        board(k, m, v(0.0, 2.54, 0.05), (0.48, 0.48), if tram { "TRAM" } else { "BUS" }, badge, WHITE);
        if !name.is_empty() {
            board(k, m, v(0.0, 2.18, 0.05), (0.68, 0.17), name, WHITE, INK);
        }
        k.paint(candy(60, 64, 66), S::Paint, 0.4).boxed(v(0.0, 1.4, 0.06), v(0.34, 0.5, 0.05))
            .paint(col(WHITE), S::Paint, 0.35).boxed(v(0.0, 1.4, 0.087), v(0.29, 0.44, 0.006))
            .paint(candy(120, 120, 120), S::Paint, 0.4)
            .slat_run(v(0.0, 1.57, 0.091), Vec3::Y * -0.04, 9, v(0.24, 0.012, 0.002), 0.0, FRONT, |_, _| {});
    };
    if has_shelter {
        k.within(v(2.08, 0.0, 0.3), FRONT, |k| draw_pole(k, m));
    } else if st.model().eq_ignore_ascii_case("shelter") {
        shelter(k, m, st);
        k.within(v(2.08, 0.0, 0.3), FRONT, |k| draw_pole(k, m));
    } else {
        draw_pole(k, m);
    }
}

fn shelter(k: &mut Kit, m: &mut Marks, st: &Street) {
    let (w, d, h) = (3.6f32, 1.4f32, 2.35f32);
    let half = (w - 0.1) * 0.5;
    let frame = candy(92, 96, 100);
    k.paint(frame, S::Paint, 0.4)
        .pair_x(half, h * 0.5, -d * 0.5, v(0.08, h, 0.08)).boxed(v(0.0, h * 0.5, -d * 0.5), v(0.08, h, 0.08))
        .pair_x(half, h * 0.5, d * 0.32, v(0.06, h, 0.06)).pair_x(half, h - 0.08, -0.1, v(0.06, 0.1, d * 0.85))
        .boxes(&[(v(0.0, 0.28, -d * 0.5), v(w, 0.06, 0.05)), (v(0.0, h - 0.1, -d * 0.5), v(w, 0.06, 0.05))])
        .round(v(0.0, h + 0.05, 0.05), v(w + 0.3, 0.12, d + 0.4), 0.04, FRONT)
        .round(v(half, 1.28, -0.1), v(0.14, 1.9, 1.1), 0.03, FRONT);
    for x in [-0.5f32, 0.5] {
        pane(m, k, v(x * half, 1.28, -d * 0.5), Vec3::X * (w * 0.23), Vec3::Y * 0.95, CLEAR);
    }
    pane(m, k, v(-half, 1.28, -0.1), Vec3::NEG_Z * 0.5, Vec3::Y * 0.95, CLEAR);
    k.paint(pick(&[candy(214, 96, 60), candy(60, 130, 170), candy(230, 190, 70)], st.seed), S::Paint, 0.25)
        .boxed(v(half - 0.074, 1.3, -0.1), v(0.006, 1.7, 0.98))
        .paint(candy(244, 240, 230), S::Paint, 0.25)
        .boxes(&[(v(half - 0.078, 1.75, -0.1), v(0.006, 0.24, 0.7)), (v(half - 0.078, 0.8, -0.1), v(0.006, 0.1, 0.5))])
        .paint(STEEL, S::Chrome, 0.4).round(v(-0.3, 0.5, -d * 0.5 + 0.28), v(w * 0.6, 0.05, 0.34), 0.02, FRONT);
    for x in [-0.9f32, 0.3] {
        k.rod(v(x, 0.0, -d * 0.5 + 0.28), v(x, 0.5, -d * 0.5 + 0.28), 0.025);
    }
    if !st.text().is_empty() {
        say(k, m, v(0.0, h + 0.05, d * 0.5 + 0.256), FRONT, (1.6, 0.1), st.text(), [38, 40, 44], WHITE);
    }
}

pub fn bench(k: &mut Kit) {
    props::bench(k);
}

fn picnic(k: &mut Kit) {
    k.slat_run(v(0.0, 0.75, -0.3125), Vec3::Z * 0.125, 6, v(1.8, 0.04, 0.115), 0.008, FRONT, |k, i| { k.paint(shade(OAK, 0.78 + 0.05 * (i % 3) as f32), S::Timber, 0.9); })
        .paint(shade(OAK, 0.76), S::Timber, 0.9);
    for s in [-1.0f32, 1.0] {
        k.slat_run(v(0.0, 0.45, s * 0.66), Vec3::Z * (s * 0.14), 2, v(1.8, 0.04, 0.13), 0.008, FRONT, |_, _| {});
    }
    k.paint(shade(OAK, 0.68), S::Timber, 0.1)
        .pair_x(0.62, 0.4, 0.0, v(0.045, 0.1, 1.56)).pair_x(0.62, 0.69, 0.0, v(0.045, 0.1, 0.7));
    for x in [-0.62f32, 0.62] {
        for s in [-1.0f32, 1.0] {
            k.turned(v(x + 0.045, 0.37, s * 0.47), v(0.045, 0.85, 0.1), Quat::from_rotation_x(-s * 0.5));
        }
    }
}

fn waste_bin(k: &mut Kit, m: &mut Marks, st: &Street) {
    if st.model() == "container" {
        return underground(k, m, "WASTE", [84, 90, 92]);
    }
    let off = if near_shelter(st) { v(-2.08, 0.0, 0.28) } else { Vec3::ZERO };
    k.within(off, FRONT, |k| {
        k.paint(candy(54, 60, 62), S::Paint, 0.4).round(v(0.0, 0.62, 0.0), v(0.46, 1.16, 0.46), 0.05, FRONT)
            .paint(STEEL, S::Chrome, 0.4).round(v(0.0, 1.22, 0.0), v(0.48, 0.06, 0.48), 0.02, FRONT)
            .paint(DARK, S::Metal, 0.2).plate(v(0.0, 0.95, 0.232), &rounded(0.3, 0.16, 0.07), 0.012)
            .paint(DARK, S::Paint, 0.5).boxed(v(0.0, 0.03, 0.0), v(0.4, 0.06, 0.4));
    });
}

fn underground(k: &mut Kit, m: &mut Marks, word: &str, bg: Rgb) {
    k.paint(STEEL, S::Galvanised, 0.0).boxed(v(0.0, 0.012, 0.0), v(1.7, 0.03, 1.7))
        .paint(col(bg), S::Paint, 0.4).round(v(0.0, 0.65, 0.0), v(0.68, 1.26, 0.62), 0.04, FRONT)
        .paint(STEEL, S::Chrome, 0.45).dome_extrude(1.26, 0.31, 0.26, 12, -0.34, 0.34)
        .paint(DARK, S::Paint, 0.4).boxed(v(0.0, 1.42, 0.22), v(0.44, 0.04, 0.06))
        .paint(col(WHITE), S::Paint, 0.4).boxed(v(0.0, 0.68, 0.312), v(0.3, 0.24, 0.006));
    say(k, m, v(0.0, 0.95, 0.314), FRONT, (0.5, 0.14), word, bg, WHITE);
}

fn recycling(k: &mut Kit, m: &mut Marks) {
    let set: &[(&str, Rgb)] = &[("GLASS", [40, 112, 66]), ("PAPER", [30, 92, 160]), ("PLASTIC", [220, 146, 28])];
    for (i, (word, bg)) in set.iter().enumerate() {
        k.within(Vec3::X * (i as f32 - 1.0) * 1.5, FRONT, |k| bottle_bank(k, m, word, *bg));
    }
}

fn bottle_bank(k: &mut Kit, m: &mut Marks, word: &str, bg: Rgb) {
    let c = col(bg);
    k.paint(c, S::Plastic, 0.45).turn(Vec3::ZERO, Vec3::Y, &[(0.5, 0.0), (0.56, 0.04), (0.66, 0.5), (0.66, 0.95), (0.6, 1.25), (0.44, 1.48), (0.22, 1.6), (0.0, 1.63)], 30)
        .paint(shade(c, 0.6), S::Plastic, 0.5).turn(Vec3::Y * 0.46, Vec3::Y, &[(0.665, 0.0), (0.675, 0.02), (0.665, 0.04)], 30)
        .paint(STEEL, S::Galvanised, 0.0).ring(Vec3::Y * 1.7, 0.09, 0.016, Vec3::Z);
    for (s, q) in [(1.0f32, FRONT), (-1.0, BACK)] {
        k.paint(DARK, S::Rubber, 0.0).turn(v(0.0, 1.14, s * 0.55), Vec3::Z * s, &[(0.13, 0.0), (0.13, 0.1), (0.1, 0.1), (0.1, 0.02), (0.0, 0.02)], 18);
        say(k, m, v(0.0, 0.74, s * 0.667), q, (0.26, 0.1), word, bg, ink_for(bg));
    }
}

fn grit_bin(k: &mut Kit, m: &mut Marks) {
    k.paint(candy(244, 192, 20), S::Plastic, 0.5).round(v(0.0, 0.34, 0.0), v(0.95, 0.66, 0.62), 0.05, FRONT)
        .extrude(&[(-0.31, 0.62), (-0.31, 0.78), (0.31, 0.66), (0.31, 0.62)], -0.46, 0.46)
        .paint(candy(228, 176, 14), S::Plastic, 0.5).round(v(0.0, 0.76, 0.02), v(1.04, 0.06, 0.74), 0.025, Quat::from_rotation_x(0.19))
        .pair_x(0.3, 0.34, 0.316, v(0.07, 0.5, 0.02));
    say(k, m, v(0.0, 0.42, 0.316), FRONT, (0.46, 0.2), "GRIT", [244, 192, 20], INK);
}

fn post_box(k: &mut Kit, m: &mut Marks) {
    props::postbox(k);
    say(k, m, v(0.0, 0.86, 0.267), FRONT, (0.38, 0.12), "POST", WHITE, [22, 52, 118]);
}

fn kiosk_glass(k: &mut Kit, m: &mut Marks) {
    for x in [-1.0f32, 1.0] {
        for z in [-1.0f32, 1.0] {
            k.boxed(v(x * 0.45, 1.1, z * 0.45), v(0.06, 2.2, 0.06));
        }
        k.boxed(v(x * 0.45, 0.2, 0.0), v(0.04, 0.2, 0.88));
        pane(m, k, v(x * 0.45, 1.2, 0.0), Vec3::Z * 0.42, Vec3::Y * 0.9, CLEAR);
        pane(m, k, v(0.0, 1.2, x * 0.45), Vec3::X * 0.42, Vec3::Y * 0.9, CLEAR);
    }
    k.boxed(v(0.0, 0.03, 0.0), v(0.96, 0.06, 0.96));
}

fn payphone(k: &mut Kit, c: Vec3) {
    k.paint(candy(60, 64, 68), S::Paint, 0.35).round(c, v(0.34, 0.56, 0.16), 0.02, FRONT).paint(STEEL, S::Chrome, 0.3);
    for i in 0..12 {
        k.boxed(c + v(0.02 + (i % 3) as f32 * 0.05, 0.11 - (i / 3) as f32 * 0.05, 0.084), v(0.036, 0.034, 0.01));
    }
    k.boxed(c + v(0.06, -0.17, 0.084), v(0.12, 0.08, 0.01)).paint(Color::BLACK, S::Plastic, 0.4)
        .tube(&[v(-0.1, 0.19, 0.11), v(-0.1, 0.15, 0.14), v(-0.1, -0.07, 0.14), v(-0.1, -0.11, 0.11)].map(|p| c + p), 0.026, 8)
        .curve(c + v(-0.1, -0.11, 0.11), c + v(-0.1, -0.45, 0.17), c + v(0.0, -0.25, 0.07), 0.01);
}

fn phone_box(k: &mut Kit, m: &mut Marks) {
    let bg: Rgb = [30, 60, 130];
    k.paint(candy(170, 174, 176), S::Paint, 0.4);
    kiosk_glass(k, m);
    k.paint(col(bg), S::Paint, 0.35).round(Vec3::Y * 2.28, v(1.02, 0.26, 1.02), 0.05, FRONT);
    for (z, q) in [(0.512, FRONT), (-0.512, BACK)] {
        say(k, m, v(0.0, 2.28, z), q, (0.8, 0.16), "PHONE", bg, WHITE);
    }
    payphone(k, v(0.0, 1.3, -0.34));
}

fn cycle_stand(k: &mut Kit, st: &Street) {
    if st.model() == "locker" {
        for i in 0..4 {
            let x = (i as f32 - 1.5) * 0.82;
            k.paint(candy(96, 112, 110), S::Paint, 0.4).boxed(v(x, 0.65, 0.0), v(0.8, 1.3, 1.95))
                .paint(candy(120, 136, 132), S::Paint, 0.4).boxed(v(x, 0.65, 0.98), v(0.7, 1.18, 0.02))
                .paint(DARK, S::Paint, 0.4).boxed(v(x + 0.26, 0.7, 1.0), v(0.05, 0.14, 0.03))
                .slat_run(v(x, 1.1, 0.994), Vec3::Y * -0.04, 4, v(0.3, 0.014, 0.006), 0.0, FRONT, |_, _| {});
        }
        return;
    }
    let row = |i: u32| (i as f32 - 1.5) * 0.9;
    k.paint(STEEL, S::Galvanised, 0.0);
    for i in 0..4 {
        hoop(k, Vec3::Z * row(i), 0.78, 0.82, 0.026, Vec3::X);
        k.rod(v(-0.38, 0.4, row(i)), v(0.38, 0.4, row(i)), 0.014);
        for x in [-0.39, 0.39] {
            k.turn(v(x, 0.0, row(i)), Vec3::Y, &[(0.07, 0.0), (0.07, 0.012), (0.0, 0.014)], 12);
        }
    }
    for i in 0..2 + st.seed % 2 {
        let seed = sim::map::vary(st.pos.x + i as f32, st.pos.y, st.seed);
        let flip = if seed >> 5 & 1 == 0 { 0.0 } else { PI };
        k.within(v(0.06, 0.0, row(i) + 0.14), Quat::from_rotation_y(flip) * Quat::from_rotation_x(0.04), crate::bike::pick(seed));
    }
}

fn column(k: &mut Kit, c: Color, w: f32, h: f32, d: f32) {
    k.paint(c, S::Paint, 0.4).round(v(0.0, h * 0.5, 0.0), v(w, h, d), w.min(d) * 0.18, FRONT)
        .paint(DARK, S::Paint, 0.5).boxed(Vec3::Y * 0.02, v(w + 0.06, 0.04, d + 0.06));
}

fn charger(k: &mut Kit, m: &mut Marks) {
    column(k, candy(232, 234, 232), 0.36, 1.55, 0.26);
    k.paint(candy(40, 150, 90), S::Paint, 0.4).boxed(v(0.0, 1.44, 0.0), v(0.37, 0.12, 0.27))
        .paint(candy(16, 20, 24), S::Glass, 0.1).boxed(v(0.0, 1.22, 0.132), v(0.22, 0.16, 0.006));
    m.glow.colour(candy(90, 230, 140));
    m.glow.cuboid(k.p(v(0.0, 1.24, 0.137)), v(0.12, 0.02, 0.004), k.yaw());
    say(k, m, v(0.0, 1.06, 0.133), FRONT, (0.24, 0.08), "EV", [40, 150, 90], WHITE);
    k.paint(DARK, S::Plastic, 0.4);
    for x in [-0.09f32, 0.09] {
        k.turn(v(x, 0.86, 0.12), Vec3::Z, &[(0.055, 0.0), (0.055, 0.04), (0.04, 0.04), (0.04, 0.02), (0.0, 0.02)], 16);
    }
    k.paint(candy(20, 20, 22), S::Rubber, 0.0)
        .tube(&[v(0.09, 0.84, 0.24), v(0.12, 0.7, 0.26), v(0.14, 0.4, 0.2), v(0.2, 0.2, 0.14), v(0.24, 0.4, 0.06), v(0.2, 0.86, 0.06)], 0.016, 8)
        .paint(candy(40, 150, 90), S::Plastic, 0.4).rod(v(0.09, 0.86, 0.14), v(0.09, 0.84, 0.25), 0.035);
}

fn ticket(k: &mut Kit, m: &mut Marks, st: &Street) {
    column(k, pick(&[candy(40, 62, 88), candy(70, 74, 78)], st.seed), 0.34, 1.5, 0.28);
    k.paint(STEEL, S::Galvanised, 0.0).rod(Vec3::Y * 1.5, Vec3::Y * 1.95, 0.025)
        .paint(candy(26, 34, 66), S::Glass, 0.1).turned(Vec3::Y * 1.97, v(0.36, 0.02, 0.3), Quat::from_rotation_x(0.5));
    board(k, m, v(0.0, 1.72, 0.04), (0.3, 0.3), "P", BLUE, WHITE);
    k.paint(candy(150, 170, 150), S::Glass, 0.1).boxed(v(0.0, 1.28, 0.142), v(0.2, 0.1, 0.006)).paint(STEEL, S::Chrome, 0.3);
    for i in 0..9 {
        k.boxed(v((i % 3) as f32 * 0.05 - 0.09, 1.16 - (i / 3) as f32 * 0.05, 0.143), v(0.036, 0.036, 0.01));
    }
    k.boxed(v(0.1, 1.12, 0.143), v(0.02, 0.07, 0.008)).paint(DARK, S::Metal, 0.2).boxed(v(0.0, 0.84, 0.142), v(0.18, 0.1, 0.01));
    say(k, m, v(0.0, 0.6, 0.143), FRONT, (0.24, 0.09), "PAY HERE", WHITE, INK);
}

fn vending(k: &mut Kit, m: &mut Marks, st: &Street) {
    k.paint(candy(170, 26, 34), S::Paint, 0.35).round(v(0.0, 0.93, 0.0), v(1.0, 1.86, 0.84), 0.04, FRONT)
        .paint(candy(26, 28, 32), S::Glass, 0.15).boxed(v(-0.12, 1.05, 0.422), v(0.66, 1.2, 0.01));
    let cans = [candy(200, 40, 44), candy(40, 110, 180), candy(60, 150, 70), candy(230, 150, 40), candy(236, 236, 230)];
    for r in 0..5 {
        k.slat_run(v(-0.37, 0.58 + r as f32 * 0.23, 0.43), Vec3::X * 0.1, 6, v(0.065, 0.15, 0.012), 0.0, FRONT, |k, c| {
            k.paint(pick(&cans, st.seed >> ((r * 6 + c) % 20)), S::Paint, 0.25);
        })
        .paint(STEEL, S::Chrome, 0.3).boxed(v(-0.12, 0.49 + r as f32 * 0.23, 0.43), v(0.64, 0.012, 0.012));
    }
    k.paint(DARK, S::Plastic, 0.4).boxes(&[(v(0.35, 1.2, 0.424), v(0.16, 0.5, 0.012)), (v(-0.12, 0.27, 0.424), v(0.5, 0.18, 0.012))]);
    say(k, m, v(0.0, 1.76, 0.424), FRONT, (0.86, 0.13), "DRINKS", [170, 26, 34], WHITE);
}

fn meter(k: &mut Kit) {
    k.paint(STEEL, S::Galvanised, 0.0).taper(Vec3::ZERO, Vec3::Y * 1.08, 0.032, 0.032, 14)
        .turn(Vec3::ZERO, Vec3::Y, &[(0.07, 0.0), (0.07, 0.03), (0.034, 0.05)], 14)
        .paint(candy(72, 78, 82), S::Paint, 0.35).round(Vec3::Y * 1.2, v(0.17, 0.26, 0.13), 0.03, FRONT)
        .dome_extrude(1.32, 0.065, 0.1, 10, -0.085, 0.085)
        .paint(candy(150, 172, 150), S::Glass, 0.1).boxed(v(0.0, 1.34, 0.062), v(0.12, 0.07, 0.01))
        .paint(STEEL, S::Chrome, 0.3).boxes(&[(v(0.03, 1.22, 0.068), v(0.012, 0.045, 0.008)), (v(-0.03, 1.2, 0.068), v(0.05, 0.02, 0.008))])
        .turn(v(0.0, 1.12, 0.06), Vec3::Z, &[(0.03, 0.0), (0.03, 0.015), (0.0, 0.018)], 14);
}

fn drinking(k: &mut Kit) {
    k.paint(candy(150, 152, 150), S::Concrete, 0.4)
        .turn(Vec3::ZERO, Vec3::Y, &[(0.24, 0.0), (0.24, 0.06), (0.15, 0.1), (0.12, 0.45), (0.15, 0.72), (0.3, 0.82), (0.32, 0.9), (0.29, 0.92), (0.25, 0.87), (0.1, 0.83), (0.0, 0.83)], 28)
        .paint(STEEL, S::Chrome, 0.25).turn(Vec3::Y * 0.84, Vec3::Y, &[(0.24, 0.02), (0.08, 0.0), (0.0, 0.0)], 22)
        .curve(v(0.0, 0.84, -0.18), v(0.0, 1.06, -0.2), v(0.0, 1.0, -0.04), 0.016)
        .turn(v(0.22, 0.92, 0.0), Vec3::Y, &[(0.025, 0.0), (0.03, 0.03), (0.0, 0.035)], 12)
        .paint(Color::srgb(0.75, 0.87, 0.92), S::Glass, 0.05).curve(v(0.0, 1.0, -0.04), v(0.0, 1.02, 0.04), v(0.0, 0.85, 0.08), 0.009);
}

fn fountain(k: &mut Kit, m: &mut Marks) {
    k.paint(candy(196, 188, 172), S::Stone, 0.6)
        .turn(Vec3::ZERO, Vec3::Y, &[(2.2, 0.0), (2.2, 0.12), (2.0, 0.16), (2.0, 0.42), (2.14, 0.46), (2.14, 0.54), (1.8, 0.54), (1.8, 0.3)], 40)
        .turn(Vec3::ZERO, Vec3::Y, &[(0.42, 0.3), (0.42, 0.5), (0.2, 0.62), (0.16, 1.0), (0.26, 1.16), (0.8, 1.28), (0.9, 1.36), (0.9, 1.42), (0.8, 1.42), (0.5, 1.34)], 30)
        .turn(Vec3::ZERO, Vec3::Y, &[(0.2, 1.34), (0.12, 1.5), (0.1, 1.8), (0.16, 1.88), (0.42, 1.95), (0.46, 2.0), (0.4, 2.02), (0.1, 1.98), (0.07, 2.1), (0.11, 2.2), (0.05, 2.32), (0.0, 2.36)], 24);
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
        k.boxed(Vec3::Y * (y0 + y1) * 0.5, v(w * s, y1 - y0, w * s));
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
        let pts: Vec<(Vec3, f32)> = (0..=24).map(|i| { let t = i as f32 / 24.0; let a = t * TAU * 1.25; (k.p(v(a.cos() * 0.34 * (1.0 - t * 0.5), 0.62 + t * 1.8, a.sin() * 0.34 * (1.0 - t * 0.5))), 0.16 - 0.12 * t) }).collect();
        k.g.tube(&pts, 14);
        k.ball(Vec3::Y * 2.5, Vec3::splat(0.16));
    }
}

fn memorial(k: &mut Kit, m: &mut Marks, st: &Street) {
    match st.model() {
        "stolperstein" => {
            k.paint(candy(216, 170, 72), S::Chrome, 0.35).round(Vec3::Y * 0.004, v(0.1, 0.014, 0.1), 0.004, FRONT);
            for (i, t) in ["HIER WOHNTE", st.text(), "JG. 1891", "DEPORTIERT"].into_iter().enumerate() {
                say(k, m, v(0.0, 0.0125, i as f32 * 0.02 - 0.03), FLAT, (0.084, 0.017), t, [196, 152, 62], [50, 38, 16]);
            }
        }
        "war_memorial" | "cross" => {
            k.paint(candy(190, 184, 170), S::Stone, 0.6);
            for (i, s) in [2.2f32, 1.6, 1.1].into_iter().enumerate() {
                k.boxed(Vec3::Y * (0.11 + i as f32 * 0.22), v(s, 0.22, s));
            }
            k.frustum(Vec3::Y * 0.66, &[(0.36, 0.36, 0.0), (0.33, 0.33, 0.9), (0.26, 0.26, 1.0)])
                .frustum(Vec3::Y * 1.66, &[(0.2, 0.2, 0.0), (0.14, 0.14, 1.7)])
                .boxes(&[(Vec3::Y * 3.4, v(1.1, 0.28, 0.26)), (Vec3::Y * 3.5, v(0.28, 1.2, 0.262))]);
            for (i, t) in ["1914 - 1918", "LEST WE FORGET", "1939 - 1945"].into_iter().enumerate() {
                say(k, m, v(0.0, 1.42 - i as f32 * 0.22, 0.352), Quat::from_rotation_x(-0.03), (0.56, 0.13), t, [176, 170, 156], [60, 56, 50]);
            }
        }
        _ => {
            plinth(k, 0.7, 1.2);
            k.paint(candy(70, 62, 46), S::Paint, 0.35).turn(Vec3::Y * 1.2, Vec3::Y, &[(0.16, 0.0), (0.12, 0.06), (0.13, 0.1)], 18)
                .ball(v(0.0, 1.4, 0.0), v(0.3, 0.2, 0.17));
            for x in [-1.0f32, 1.0] {
                for (c, r) in [(v(x * 0.2, 1.44, 0.0), v(0.13, 0.12, 0.13)), (v(x * 0.125, 1.8, -0.01), v(0.02, 0.045, 0.03)), (v(x * 0.05, 1.825, 0.125), v(0.026, 0.012, 0.016)), (v(x * 0.07, 1.76, 0.09), v(0.045, 0.06, 0.045))] {
                    k.ball(c, r);
                }
            }
            k.turned(v(0.0, 1.42, 0.15), v(0.14, 0.2, 0.03), Quat::from_rotation_z(0.785)).taper(Vec3::Y * 1.5, Vec3::Y * 1.68, 0.085, 0.075, 14);
            for (y, z, r) in [(1.79, 0.0, (0.115, 0.15, 0.135)), (1.88, -0.03, (0.125, 0.085, 0.14)), (1.855, 0.1, (0.1, 0.025, 0.04)), (1.79, 0.15, (0.02, 0.04, 0.03)), (1.71, 0.1, (0.06, 0.045, 0.06)), (1.735, 0.135, (0.04, 0.01, 0.014))] {
                k.ball(v(0.0, y, z), Vec3::from(r));
            }
            k.paint(candy(150, 120, 60), S::Chrome, 0.4).boxed(v(0.0, 0.72, 0.354), v(0.46, 0.3, 0.012));
            say(k, m, v(0.0, 0.74, 0.362), FRONT, (0.4, 0.12), if st.text().is_empty() { "IN MEMORIAM" } else { st.text() }, [120, 96, 48], WHITE);
        }
    }
}

fn flagpole(k: &mut Kit, st: &Street) {
    let h = st.height(8.0).clamp(4.0, 20.0);
    k.paint(candy(232, 232, 228), S::Paint, 0.35)
        .turn(Vec3::ZERO, Vec3::Y, &[(0.16, 0.0), (0.16, 0.08), (0.07, 0.12), (0.06, 1.0), (0.035, h)], 16)
        .paint(candy(220, 180, 70), S::Chrome, 0.3).ball(Vec3::Y * (h + 0.07), Vec3::splat(0.08));
    let at = |u: f32, y: f32| v(0.05 + u * 1.8, h - 0.15 - y * 1.15 - 0.12 * u * u, (u * 8.0 + y * 0.9).sin() * 0.11 * u);
    let mut cloth = |c: Rgb, u: (f32, f32), y: (f32, f32), lift: f32| {
        k.paint(col(c), S::Fabric, 0.0);
        let n = (((u.1 - u.0) * 16.0).ceil() as i32).max(1);
        for i in 0..n {
            let (a, b) = (u.0 + (u.1 - u.0) * i as f32 / n as f32, u.0 + (u.1 - u.0) * (i + 1) as f32 / n as f32);
            for s in [1.0f32, -1.0] {
                let [p0, p1, p2, p3] = [at(a, y.0), at(b, y.0), at(b, y.1), at(a, y.1)].map(|p| k.p(p + Vec3::Z * s * (0.003 + lift)));
                k.g.quad(p0, p1, p2, p3, k.q * Vec3::Z * s);
            }
        }
    };
    let banner = pick(&[[44, 78, 128], [46, 102, 74], [148, 52, 54], [216, 176, 56]], st.seed);
    cloth(banner, (0.0, 1.0), (0.0, 1.0), 0.0);
}

fn info_board(k: &mut Kit, m: &mut Marks, st: &Street) {
    if matches!(st.model(), "guidepost" | "wegwijzer") {
        k.paint(shade(OAK, 0.6), S::Timber, 0.1).boxed(Vec3::Y * 1.2, v(0.11, 2.4, 0.11));
        for (i, (t, word)) in [(0.2f32, "Park"), (-1.9, "Centre"), (1.2, "River")].into_iter().enumerate() {
            k.within(Vec3::ZERO, Quat::from_rotation_y(t), |k| {
                let c = v(0.52, 2.22 - i as f32 * 0.24, 0.0);
                k.paint(col(WHITE), S::Paint, 0.45).plate(c, &[(-0.46, -0.08), (0.36, -0.08), (0.48, 0.0), (0.36, 0.08), (-0.46, 0.08)], 0.03);
                for (z, r) in [(0.018, FRONT), (-0.018, BACK)] {
                    say(k, m, c + v(-0.08, 0.0, z), r, (0.6, 0.13), word, WHITE, INK);
                }
            });
        }
        return;
    }
    let sheet: Rgb = [232, 226, 202];
    k.paint(shade(OAK, 0.62), S::Timber, 0.1).pair_x(0.68, 1.05, 0.0, v(0.12, 2.1, 0.12)).boxed(v(0.0, 1.4, 0.0), v(1.3, 0.96, 0.06))
        .paint(candy(96, 70, 50), S::Shingle, 0.0);
    for s in [-1.0f32, 1.0] {
        k.turned(v(0.0, 2.2, s * 0.17), v(1.8, 0.04, 0.44), Quat::from_rotation_x(s * 0.6));
    }
    k.paint(col(sheet), S::Paint, 0.35).boxed(v(0.0, 1.4, 0.034), v(1.2, 0.86, 0.006))
        .paint(candy(126, 168, 104), S::Paint, 0.35).boxed(v(-0.22, 1.36, 0.04), v(0.66, 0.66, 0.004))
        .paint(candy(96, 150, 190), S::Paint, 0.35).plate(v(-0.3, 1.3, 0.043), &polygon(12, 0.15, 0.2), 0.004)
        .paint(candy(236, 206, 120), S::Paint, 0.35)
        .turned(v(-0.2, 1.4, 0.043), v(0.5, 0.03, 0.004), Quat::from_rotation_z(0.5))
        .turned(v(-0.2, 1.36, 0.043), v(0.03, 0.58, 0.004), Quat::from_rotation_z(0.3))
        .paint(candy(100, 96, 90), S::Paint, 0.35);
    for i in 0..8 {
        k.boxed(v(0.36, 1.62 - i as f32 * 0.07, 0.04), v(0.34 - 0.04 * (i % 3) as f32, 0.02, 0.003));
    }
    say(k, m, v(0.0, 1.76, 0.042), FRONT, (0.9, 0.09), "MAP", sheet, INK);
}

fn billboard(k: &mut Kit, m: &mut Marks, st: &Street) {
    let w = st.detail.and_then(|d| d.size).map_or(3.8, |s| s.x.clamp(2.4, 7.6));
    let top = st.height(3.6).clamp(2.8, 7.2);
    let bh = (top * 0.56).clamp(1.6, 2.9);
    let y0 = (top - bh).max(1.0);
    let cy = y0 + bh * 0.5;
    let col_x = w * 0.34;
    k.paint(candy(142, 140, 134), S::Concrete, 0.0)
        .pair_x(col_x, 0.06, 0.0, v(0.36, 0.12, 0.36))
        .paint(STEEL, S::Galvanised, 0.0)
        .pair_x(col_x, top * 0.5 - 0.04, -0.02, v(0.13, top - 0.08, 0.13))
        .boxes(&[
            (v(0.0, y0 + 0.12, -0.09), v(w * 0.92, 0.08, 0.07)),
            (v(0.0, top - 0.12, -0.09), v(w * 0.92, 0.08, 0.07)),
            (v(0.0, cy, -0.09), v(w * 0.92, 0.06, 0.06)),
        ])
        .rod(v(-col_x, y0 + 0.12, -0.09), v(0.0, top - 0.12, -0.09), 0.022)
        .rod(v(col_x, y0 + 0.12, -0.09), v(0.0, top - 0.12, -0.09), 0.022);
    k.paint(candy(38, 42, 46), S::Metal, 0.25)
        .boxes(&[
            (v(0.0, top + 0.04, 0.04), v(w + 0.16, 0.1, 0.18)),
            (v(0.0, y0 - 0.04, 0.04), v(w + 0.16, 0.1, 0.18)),
        ])
        .pair_x(w * 0.5 + 0.04, cy, 0.04, v(0.1, bh + 0.16, 0.18));
    let lamps = if w > 4.6 { 3 } else { 2 };
    for i in 0..lamps {
        let lx = if lamps == 2 { (i as f32 * 2.0 - 1.0) * w * 0.26 } else { (i as f32 - 1.0) * w * 0.32 };
        k.paint(STEEL, S::Galvanised, 0.0).rod(v(lx, top + 0.05, 0.05), v(lx, top + 0.16, 0.52), 0.018)
            .paint(DARK, S::Metal, 0.3).boxed(v(lx, top + 0.13, 0.54), v(0.22, 0.07, 0.12));
    }
    let palettes: &[(Rgb, Rgb, Rgb)] = &[
        ([34, 58, 94], [222, 168, 52], WHITE),
        ([146, 44, 48], [238, 224, 194], WHITE),
        ([40, 92, 68], [232, 198, 84], WHITE),
        ([236, 232, 222], [186, 56, 48], INK),
        ([48, 52, 60], [72, 152, 174], WHITE),
    ];
    let (bg, acc, fg) = pick(palettes, st.seed);
    let label = if !st.text().is_empty() {
        st.text()
    } else {
        pick(&["CITY ARTS", "MARKET", "METRO", "GALLERY", "COFFEE", "STUDIO"], st.seed >> 5)
    };
    k.paint(candy(148, 152, 156), S::Galvanised, 0.0).boxed(v(0.0, cy, -0.02), v(w, bh, 0.04))
        .paint(col(bg), S::Paint, 0.34).boxed(v(0.0, cy, 0.05), v(w, bh, 0.03))
        .paint(col(acc), S::Paint, 0.34)
        .boxes(&[
            (v(-w * 0.33, cy, 0.068), v(w * 0.26, bh * 0.82, 0.012)),
            (v(w * 0.14, y0 + bh * 0.18, 0.068), v(w * 0.62, bh * 0.14, 0.012)),
        ]);
    say_caps(k, m, v(w * 0.14, cy + bh * 0.08, 0.072), FRONT, (w * 0.62, bh * 0.42), label, bg, fg, true);
}

fn hazard(k: &mut Kit, c: Vec3, r: f32) {
    k.paint(candy(246, 200, 30), S::Paint, 0.4).plate(c, &polygon(3, r, FRAC_PI_2), 0.006)
        .paint(DARK, S::Paint, 0.4).turned(c + Vec3::Z * 0.005, v(r * 0.16, r * 0.8, 0.004), Quat::from_rotation_z(0.3));
}

fn cabinet(k: &mut Kit) {
    let (w, h, d) = CABINET_SIZE;
    let c = candy(144, 150, 142);
    k.louvered_cabinet(w, h, d, 0.1, 0.06, c, candy(130, 128, 122), &[(h * 0.86, 6, -0.03, w * 0.3, 0.006), (0.3, 6, -0.03, w * 0.3, 0.006)])
        .paint(shade(c, 0.9), S::Paint, 0.5)
        .extrude(&[(-d * 0.5 - 0.03, h + 0.05), (-d * 0.5 - 0.03, h + 0.1), (d * 0.5 + 0.03, h + 0.08), (d * 0.5 + 0.03, h + 0.05)], -w * 0.5 - 0.03, w * 0.5 + 0.03)
        .paint(shade(c, 1.08), S::Paint, 0.5).pair_x(w * 0.25, h * 0.5 + 0.06, d * 0.5 + 0.008, v(w * 0.46, h - 0.12, 0.016))
        .paint(STEEL, S::Chrome, 0.4).boxed(v(0.04, h * 0.55, d * 0.5 + 0.026), v(0.025, 0.12, 0.024));
    hazard(k, v(-w * 0.25, h * 0.6, d * 0.5 + 0.02), 0.07);
}

fn transformer(k: &mut Kit) {
    let c = candy(172, 174, 166);
    k.louvered_cabinet(2.5, 2.1, 2.1, 0.18, 0.2, c, candy(146, 144, 138), &[(0.4, 12, 0.05, 0.8, 0.02)])
        .paint(shade(c, 0.75), S::Metal, 0.0).boxed(Vec3::Y * 2.22, v(2.8, 0.14, 2.4))
        .paint(shade(c, 0.88), S::Paint, 0.5).pair_x(0.6, 1.1, 1.06, v(1.1, 1.9, 0.03))
        .paint(STEEL, S::Chrome, 0.4).boxed(v(0.0, 1.1, 1.09), v(0.06, 0.2, 0.04));
    for x in [-0.6f32, 0.6] {
        hazard(k, v(x, 1.55, 1.08), 0.15);
    }
}

fn mast(k: &mut Kit, st: &Street) {
    let h = st.height(18.0).clamp(6.0, 40.0);
    k.paint(candy(150, 156, 160), S::Galvanised, 0.0).turn(Vec3::ZERO, Vec3::Y, &[(0.5, 0.0), (0.5, 0.06), (0.32, 0.1), (0.14, h)], 18);
    for a in 0..3 {
        k.within(Vec3::ZERO, Quat::from_rotation_y(a as f32 * TAU / 3.0), |k| {
            k.paint(candy(228, 230, 230), S::Plastic, 0.5).boxed(v(0.0, h - 1.3, 0.62), v(0.3, 2.2, 0.14))
                .paint(STEEL, S::Galvanised, 0.0).rod(Vec3::Y * (h - 0.5), v(0.0, h - 0.5, 0.6), 0.03).rod(Vec3::Y * (h - 2.0), v(0.0, h - 2.0, 0.6), 0.03);
        });
    }
    k.paint(candy(228, 230, 230), S::Plastic, 0.5).turn(v(0.0, h - 3.6, 0.2), Vec3::Z, &[(0.1, 0.0), (0.32, 0.12), (0.32, 0.16), (0.0, 0.2)], 22)
        .paint(candy(200, 204, 200), S::Paint, 0.5).boxed(v(1.1, 0.8, 0.0), v(0.9, 1.6, 0.7));
}

fn camera(k: &mut Kit) {
    k.paint(candy(80, 84, 86), S::Paint, 0.45)
        .turn(Vec3::ZERO, Vec3::Y, &[(0.12, 0.0), (0.12, 0.8), (0.07, 0.86), (0.05, 4.6)], 16)
        .rod(Vec3::Y * 4.5, v(0.0, 4.62, 0.5), 0.025).rod(v(0.0, 4.56, 0.0), v(0.0, 4.56, -0.2), 0.02)
        .paint(candy(232, 234, 234), S::Plastic, 0.4)
        .turned(v(0.0, 4.52, 0.62), v(0.15, 0.15, 0.4), Quat::from_rotation_x(0.22))
        .turned(v(0.0, 4.62, 0.65), v(0.19, 0.02, 0.5), Quat::from_rotation_x(0.22))
        .turn(v(0.0, 4.4, -0.2), Vec3::Y, &[(0.13, 0.0), (0.13, 0.1), (0.05, 0.14)], 18)
        .paint(candy(12, 12, 14), S::Glass, 0.05)
        .turn(v(0.0, 4.478, 0.81), v(0.0, -0.22, 1.0), &[(0.055, 0.0), (0.05, 0.02), (0.0, 0.03)], 16)
        .ball(v(0.0, 4.4, -0.2), Vec3::splat(0.115))
        .paint(candy(244, 196, 30), S::Paint, 0.4).plate(v(0.0, 2.2, 0.08), &rounded(0.3, 0.4, 0.02), 0.01)
        .paint(DARK, S::Paint, 0.4).boxed(v(-0.02, 2.24, 0.088), v(0.14, 0.08, 0.004)).plate(v(0.08, 2.24, 0.088), &polygon(3, 0.05, PI), 0.004);
}

fn defibrillator(k: &mut Kit, m: &mut Marks) {
    let (yellow, green): (Rgb, Rgb) = ([246, 200, 20], [30, 150, 80]);
    k.paint(candy(60, 64, 66), S::Paint, 0.45).flanged_post(Vec3::Z * -0.12, 1.7, Vec2::new(0.1, 0.08), Vec2::new(0.34, 0.3), 0.03)
        .paint(col(yellow), S::Paint, 0.35).round(v(0.0, 1.38, 0.0), v(0.44, 0.5, 0.2), 0.03, FRONT)
        .paint(col(green), S::Paint, 0.4).boxed(v(0.0, 1.77, -0.06), v(0.44, 0.26, 0.02))
        .paint(col(WHITE), S::Paint, 0.4).ball(v(-0.055, 1.8, -0.05), v(0.06, 0.055, 0.012)).ball(v(0.055, 1.8, -0.05), v(0.06, 0.055, 0.012))
        .plate(v(0.0, 1.75, -0.045), &polygon(3, 0.105, -FRAC_PI_2), 0.01)
        .paint(col(green), S::Paint, 0.4).turned(v(0.0, 1.78, -0.036), v(0.02, 0.1, 0.006), Quat::from_rotation_z(0.5))
        .paint(STEEL, S::Chrome, 0.3).boxed(v(0.16, 1.4, 0.106), v(0.03, 0.1, 0.02));
    say(k, m, v(0.0, 1.42, 0.102), FRONT, (0.3, 0.16), "AED", yellow, [20, 110, 56]);
    say(k, m, v(0.0, 1.25, 0.102), FRONT, (0.34, 0.07), "DEFIBRILLATOR", yellow, INK);
}

fn manhole(k: &mut Kit) {
    k.paint(candy(62, 60, 58), S::Galvanised, 0.0)
        .turn(Vec3::ZERO, Vec3::Y, &[(0.39, 0.0), (0.39, 0.012), (0.345, 0.012), (0.34, 0.004)], 36)
        .paint(candy(80, 76, 72), S::Galvanised, 0.0)
        .turn(Vec3::ZERO, Vec3::Y, &[(0.332, 0.0), (0.332, 0.011), (0.0, 0.011)], 36)
        .paint(candy(58, 56, 54), S::Galvanised, 0.0);
    for (x, z) in (0..81).map(|i| ((i % 9 - 4) as f32 * 0.066, (i / 9 - 4) as f32 * 0.066)) {
        if (0.1..0.29).contains(&x.hypot(z)) {
            k.boxed(v(x, 0.014, z), v(0.042, 0.007, 0.042));
        }
    }
    k.paint(DARK, S::Metal, 0.2).ring(Vec3::Y * 0.012, 0.09, 0.006, Vec3::Y)
        .pair_x(0.31, 0.012, 0.0, v(0.03, 0.004, 0.05));
}

fn planter(k: &mut Kit, m: &mut Marks, st: &Street) {
    if st.seed & 1 == 0 {
        k.paint(candy(172, 168, 158), S::Concrete, 0.2)
            .turn(Vec3::ZERO, Vec3::Y, &[(0.4, 0.0), (0.44, 0.04), (0.58, 0.5), (0.62, 0.52), (0.62, 0.6), (0.54, 0.6), (0.52, 0.52)], 32)
            .paint(candy(70, 50, 38), S::Soil, 0.0).turn(Vec3::Y * 0.5, Vec3::Y, &[(0.53, 0.0), (0.0, 0.04)], 20);
    } else {
        props::planter(k, 1.1, 0.56);
    }
    for i in 0..11u32 {
        let d = Quat::from_rotation_y(i as f32 * 2.4) * Vec3::X * (0.1 * i as f32).sqrt() * 0.42;
        let kind = [Plant::Daisy, Plant::Lavender, Plant::Rose, Plant::Herb][((st.seed >> 2) + i) as usize & 3];
        clump(m.leaf, kind, k.p(d + Vec3::Y * 0.5), 0.34 + 0.1 * (i % 3) as f32, 1 + (i % 4) as u8, st.seed ^ (i * 77));
    }
}

fn toilets(k: &mut Kit, m: &mut Marks) {
    let (w, d, h) = (3.4f32, 2.4f32, 2.7f32);
    k.paint(candy(150, 148, 142), S::Concrete, 0.0).boxed(Vec3::Y * 0.05, v(w + 0.2, 0.12, d + 0.2))
        .paint(candy(106, 120, 110), S::Boards, 0.0).boxed(Vec3::Y * (h * 0.5 + 0.1), v(w, h, d))
        .paint(candy(60, 64, 66), S::Metal, 0.0).round(Vec3::Y * (h + 0.17), v(w + 0.5, 0.14, d + 0.5), 0.04, FRONT)
        .paint(candy(58, 64, 66), S::Paint, 0.45).pair_x(0.85, 1.17, d * 0.5 + 0.015, v(1.05, 2.15, 0.04))
        .paint(candy(190, 194, 190), S::Paint, 0.4).pair_x(0.85, 1.15, d * 0.5 + 0.03, v(0.95, 2.05, 0.03));
    for x in [-0.85f32, 0.85] {
        k.paint(STEEL, S::Chrome, 0.3).boxed(v(x + 0.38, 1.1, d * 0.5 + 0.06), v(0.03, 0.18, 0.03));
        board(k, m, v(x, 1.7, d * 0.5 + 0.055), (0.28, 0.28), if x < 0.0 { "M" } else { "F" }, BLUE, WHITE);
    }
    board(k, m, v(0.0, 2.48, d * 0.5 + 0.02), (1.3, 0.3), "WC", BLUE, WHITE);
}

fn signal_head(k: &mut Kit, m: &mut Marks, c: Vec3, green: bool) {
    let case = candy(26, 28, 30);
    k.paint(candy(18, 20, 22), S::Paint, 0.45).boxed(c - Vec3::Z * 0.08, v(0.46, 1.14, 0.025))
        .paint(case, S::Paint, 0.45).round(c + Vec3::Z * 0.02, v(0.34, 1.02, 0.2), 0.04, FRONT);
    let lenses = if green {
        [candy(56, 16, 14), candy(58, 40, 14), candy(36, 232, 92)]
    } else {
        [candy(255, 48, 40), candy(58, 40, 14), candy(8, 34, 20)]
    };
    let lit = if green { 2 } else { 0 };
    for (j, lens) in lenses.into_iter().enumerate() {
        let o = c + v(0.0, 0.32 - j as f32 * 0.32, 0.12);
        let vis: Vec<Vec3> = (0..=10).map(|i| { let a = PI * i as f32 / 10.0; o + v(a.cos() * 0.122, a.sin() * 0.122, 0.1) }).collect();
        k.paint(candy(16, 17, 18), S::Paint, 0.5).turn(o - Vec3::Z * 0.02, Vec3::Z, &[(0.125, 0.0), (0.125, 0.09), (0.11, 0.09), (0.11, 0.02)], 20)
            .tube(&vis, 0.014, 5).paint(lens, S::Glass, 0.15).turn(o, Vec3::Z, &[(0.112, 0.0), (0.075, 0.025), (0.0, 0.035)], 20);
        if j == lit {
            m.glow.colour(if green { candy(52, 244, 112) } else { candy(255, 60, 50) });
            m.glow.cuboid(k.p(o + Vec3::Z * 0.03), v(0.11, 0.11, 0.012), k.yaw());
        }
    }
}

fn signals(k: &mut Kit, m: &mut Marks, st: &Street) {
    let green = st.seed & 1 == 1;
    let road = st.map.nearest_road_segment(st.pos).map(|(ri, _, _, _)| &st.map.roads[ri]);
    let mast_arm = road.is_some_and(|w| w.width >= 8.5 || matches!(w.class, Some(sim::map::StreetClass::Arterial | sim::map::StreetClass::Collector)));
    let top = if mast_arm { 5.65 } else { 3.6 };
    k.paint(STEEL, S::Galvanised, 0.0)
        .turn(Vec3::ZERO, Vec3::Y, &[(0.17, 0.0), (0.17, 0.1), (0.11, 0.16), (0.075, 0.45), (0.06, top), (0.0, top + 0.03)], 16);
    signal_head(k, m, v(0.0, 2.75, 0.2), green);
    if mast_arm {
        let side = st.map.nearest_road_segment(st.pos).map_or(1.0f32, |(_, _, q, _)| {
            let d = q - st.pos;
            let local = k.q.inverse() * Vec3::new(d.x, 0.0, -d.y);
            if local.x < 0.0 { -1.0 } else { 1.0 }
        });
        let reach = road.map_or(3.0, |w| (w.width * 0.36).clamp(2.4, 3.8));
        k.paint(STEEL, S::Galvanised, 0.0)
            .taper(v(0.0, 5.25, 0.0), v(side * reach, 5.45, 0.0), 0.065, 0.04, 10);
        signal_head(k, m, v(side * (reach - 0.35), 4.75, 0.14), green);
    }
    k.paint(col(INK), S::Paint, 0.5).round(v(-0.2, 2.2, 0.0), v(0.18, 0.5, 0.2), 0.03, FRONT);
    for (y, c) in [(2.32, candy(230, 40, 36)), (2.1, candy(24, 90, 50))] {
        k.paint(c, S::Glass, 0.2).boxed(v(-0.294, y, 0.0), v(0.012, 0.14, 0.1));
    }
    k.paint(candy(234, 190, 34), S::Paint, 0.4).round(v(0.0, 1.1, 0.12), v(0.13, 0.22, 0.09), 0.02, FRONT)
        .paint(STEEL, S::Chrome, 0.3).turn(v(0.0, 1.08, 0.165), Vec3::Z, &[(0.032, 0.0), (0.026, 0.012), (0.0, 0.014)], 14);
}

fn mini_roundabout(k: &mut Kit, hand: f32) {
    k.paint(candy(224, 222, 214), S::Asphalt, 0.3).turn(Vec3::ZERO, Vec3::Y, &[(1.3, 0.0), (1.3, 0.008), (1.0, 0.05), (0.5, 0.085), (0.0, 0.095)], 40);
    for a in 0..3 {
        let q = Quat::from_rotation_y(a as f32 * TAU / 3.0);
        let on = |t: f32| q * v(t.cos() * 1.85, 0.008, t.sin() * 1.85);
        for i in 0..9 {
            let t = hand * (0.1 + i as f32 * 0.085);
            k.slope(on(t), v(0.16, 0.008, 0.2), q * Quat::from_rotation_y(-t));
        }
        let tip = hand * 0.94;
        k.within(on(tip), q * Quat::from_rotation_y(-tip) * Quat::from_rotation_x(hand * FRAC_PI_2), |k| {
            k.plate(Vec3::ZERO, &polygon(3, 0.28, FRAC_PI_2), 0.008);
        });
    }
}

pub fn fixture(k: &mut Kit, m: &mut Marks, kind: F, st: &Street) {
    if matches!(kind, F::Manhole | F::MiniRoundabout | F::TrafficCalming | F::UnmarkedCrossing) || st.model() == "stolperstein" {
        k.at.y -= 0.004;
    }
    match kind {
        F::StreetLight => streetlight(k, m, st),
        F::Hydrant => hydrant(k),
        F::StopSign => props::stop_sign(k, m),
        F::GiveWay => props::give_way(k),
        F::SpeedLimit | F::SpeedZone => props::speed_sign(k, m, st, kind == F::SpeedZone),
        F::TrafficSignals => signals(k, m, st),
        F::UtilityPole => props::pole(k, st),
        F::Crossing | F::TrafficSign => sign_post(k, m, st, kind),
        F::UnmarkedCrossing => tactile(k, 1.6, 0.8, 0.012),
        F::StreetNameSign => name_sign(k, m, st),
        F::KerbRamp => kerb_ramp(k),
        F::TrafficCalming => calming(k, st),
        F::TurningCircle => {}
        F::MiniRoundabout => mini_roundabout(k, if st.map.driving_side == DrivingSide::Left { 1.0 } else { -1.0 }),
        F::Bollard => bollard(k),
        F::Gate => gate(k, st),
        F::LiftGate => lift_gate(k),
        F::CycleBarrier => cycle_barrier(k),
        F::BusStop | F::TramStop => stop_post(k, m, st, kind == F::TramStop),
        F::Shelter => shelter(k, m, st),
        F::Bench => if !near_shelter(st) { bench(k); },
        F::PicnicTable => picnic(k),
        F::WasteBin => waste_bin(k, m, st),
        F::Recycling => recycling(k, m),
        F::GritBin => grit_bin(k, m),
        F::PostBox => post_box(k, m),
        F::PhoneBox => phone_box(k, m),
        F::CycleStand => cycle_stand(k, st),
        F::ChargingPoint => charger(k, m),
        F::TicketMachine => ticket(k, m, st),
        F::VendingMachine => vending(k, m, st),
        F::ParkingMeter => meter(k),
        F::DrinkingFountain => drinking(k),
        F::Fountain => fountain(k, m),
        F::Artwork => artwork(k, st),
        F::Memorial => memorial(k, m, st),
        F::Flagpole => flagpole(k, st),
        F::InformationBoard => info_board(k, m, st),
        F::Billboard => billboard(k, m, st),
        F::Cabinet => cabinet(k),
        F::Transformer => transformer(k),
        F::Mast => mast(k, st),
        F::Camera => camera(k),
        F::Defibrillator => defibrillator(k, m),
        F::Manhole => manhole(k),
        F::Drain => {}
        F::Planter => planter(k, m, st),
        F::PlayEquipment | F::FitnessEquipment => crate::playground::item(k, m, st, kind == F::FitnessEquipment),
        F::Toilets => toilets(k, m),
        F::Pole => post(k, st.height(5.0).clamp(1.5, 12.0)),
    }
}
