use std::f32::consts::{PI, TAU};

use bevy::prelude::*;
use sim::map::{point_in_polygon, AreaKind};

use crate::fixtures::{hoop, say, INK, WHITE};
use crate::kit::{polygon, rounded, Kit};
use crate::paint::{candy, shade};
use crate::props::{disc, pick, Marks, Street, DARK, OAK, STEEL};
use crate::surface::Surface as S;

const RED: Color = Color::srgb(0.78, 0.16, 0.13);
const BLUE: Color = Color::srgb(0.1, 0.32, 0.62);
const YELLOW: Color = Color::srgb(0.95, 0.72, 0.1);
const GREEN: Color = Color::srgb(0.2, 0.52, 0.28);

fn v(x: f32, y: f32, z: f32) -> Vec3 {
    Vec3::new(x, y, z)
}

pub fn item(k: &mut Kit, m: &mut Marks, st: &Street, fitness: bool) {
    let model = sim::map::model_key(st.detail);
    let main = pick(&[RED, BLUE, GREEN, YELLOW], st.seed >> 4);
    match model.as_str() {
        "swing" => swing(k, main),
        "slide" => slide(k, main, st.seed),
        "seesaw" => seesaw(k, main),
        "springer" => springer(k, main),
        "roundabout" => carousel(k, main),
        "sandpit" => sandpit(k),
        "basketswing" => basket(k),
        "zipline" => zipline(k),
        "skateramp" => ramp(k),
        "goal" => goal(k),
        "basketballhoop" => {
            basketball(k);
            if st.map.areas.iter().any(|a| a.kind == AreaKind::Paved && point_in_polygon(st.pos, &a.polygon)) {
                key(k);
            }
        }
        "tabletennis" => table_tennis(k),
        "bandstand" => bandstand(k),
        "balancebeam" => beam(k),
        _ if fitness => gym(k, m, sim::map::gym_kind(&model, st.seed)),
        _ => climber(k, main),
    }
}

fn steel(k: &mut Kit) {
    k.paint(STEEL, S::Galvanised, 0.0);
}

fn chain(k: &mut Kit, a: Vec3, b: Vec3) {
    steel(k);
    let n = (a.distance(b) / 0.06) as i32;
    for i in 0..n {
        let p = a.lerp(b, (i as f32 + 0.5) / n as f32);
        k.ball(p, v(0.011, 0.034, if i % 2 == 0 { 0.011 } else { 0.018 }));
    }
}

fn frame(k: &mut Kit, w: f32, h: f32, c: Color) {
    k.paint(c, S::Paint, 0.35);
    for s in [-1.0f32, 1.0] {
        for z in [-1.0f32, 1.0] {
            k.rod(v(s * (w * 0.5 + 0.25), 0.0, z * 0.95), v(s * w * 0.5, h, 0.0), 0.055);
        }
        k.rod(v(s * (w * 0.5 + 0.12), h * 0.5, -0.47), v(s * (w * 0.5 + 0.12), h * 0.5, 0.47), 0.035);
    }
    k.rod(v(-w * 0.5 - 0.1, h, 0.0), v(w * 0.5 + 0.1, h, 0.0), 0.06);
}

fn swing(k: &mut Kit, c: Color) {
    frame(k, 3.4, 2.4, c);
    for (x, cradle) in [(-0.85f32, false), (0.85, true)] {
        let seat = v(x, 0.5, 0.0);
        for s in [-0.22f32, 0.22] {
            chain(k, v(x + s, 2.36, 0.0), seat + v(s, if cradle { 0.3 } else { 0.03 }, 0.0));
        }
        k.paint(DARK, S::Rubber, 0.0);
        if cradle {
            k.round(seat, v(0.4, 0.05, 0.3), 0.02, Quat::IDENTITY);
            for y in [0.14, 0.3] {
                k.ring(seat + Vec3::Y * y, 0.22, 0.026, Vec3::Y);
            }
            for a in 0..6 {
                let d = Quat::from_rotation_y(a as f32 * TAU / 6.0) * Vec3::X * 0.21;
                k.rod(seat + d * 0.8, seat + d + Vec3::Y * 0.3, 0.02);
            }
        } else {
            let sag: Vec<Vec3> = (0..=8).map(|i| { let t = i as f32 / 4.0 - 1.0; seat + v(t * 0.24, 0.05 * t * t, 0.0) }).collect();
            for z in [-0.08f32, -0.04, 0.0, 0.04, 0.08] {
                k.tube(&sag.iter().map(|p| *p + Vec3::Z * z).collect::<Vec<_>>(), 0.022, 6);
            }
        }
    }
}

fn chute(k: &mut Kit, pts: &[Vec3], w: f32) {
    for p in pts.windows(2) {
        let d = p[1] - p[0];
        let q = Quat::from_rotation_arc(Vec3::Z, d.normalize());
        let mid = (p[0] + p[1]) * 0.5;
        k.slope(mid, v(w, 0.02, d.length() + 0.01), q);
        for s in [-1.0f32, 1.0] {
            k.slope(mid + q * v(s * w * 0.5, 0.08, 0.0), v(0.025, 0.2, d.length() + 0.01), q);
        }
    }
}

fn slide(k: &mut Kit, c: Color, seed: u32) {
    let h = 1.5;
    k.paint(c, S::Paint, 0.35);
    for s in [-0.3f32, 0.3] {
        k.rod(v(s, 0.0, -1.5), v(s, h + 0.75, -1.0), 0.028);
        k.rod(v(s, 0.0, -0.45), v(s, h + 0.75, -0.45), 0.028);
        k.curve(v(s, h + 0.75, -1.0), v(s, h + 0.85, -0.7), v(s, h + 0.75, -0.45), 0.026);
        k.rod(v(s, h + 0.4, -1.1), v(s, h + 0.4, -0.45), 0.02);
        k.rod(v(s, h + 0.72, -0.45), v(s, h + 0.2, 0.0), 0.022);
        k.rod(v(s * 0.8, 0.0, 1.3), v(s * 0.76, 0.52, 1.3), 0.026);
    }
    for i in 1..7 {
        let t = i as f32 / 7.0;
        k.boxed(v(0.0, h * t, -1.5 + 0.34 * t), v(0.6, 0.035, 0.13));
    }
    k.boxed(v(0.0, h, -0.75), v(0.62, 0.04, 0.6));
    if seed & 1 == 0 { k.paint(STEEL, S::Chrome, 0.3) } else { k.paint(shade(c, 1.15), S::Plastic, 0.3) };
    chute(k, &[v(0.0, h, -0.5), v(0.0, h - 0.06, -0.3), v(0.0, h - 0.3, 0.05), v(0.0, 0.62, 1.15), v(0.0, 0.3, 1.65), v(0.0, 0.2, 2.0), v(0.0, 0.19, 2.35)], 0.46);
}

fn climber(k: &mut Kit, c: Color) {
    for (x, z) in [(-0.6f32, -0.6f32), (0.6, -0.6), (0.6, 0.6), (-0.6, 0.6)] {
        k.paint(shade(OAK, 0.82), S::Timber, 0.1);
        k.taper(v(x, 0.0, z), v(x, 2.75, z), 0.06, 0.06, 10);
    }
    for i in 0..9 {
        k.paint(shade(OAK, 0.8 + 0.05 * (i % 3) as f32), S::Timber, 0.9);
        k.boxed(v(0.0, 1.3, (i as f32 - 4.0) * 0.14), v(1.3, 0.035, 0.125));
    }
    k.paint(c, S::Paint, 0.35);
    for s in [-1.0f32, 1.0] {
        k.turned(v(0.0, 3.0, s * 0.45), v(1.6, 0.035, 1.15), Quat::from_rotation_x(s * 0.62));
    }
    k.paint(YELLOW, S::Plastic, 0.4);
    k.boxed(v(0.0, 1.62, -0.6), v(1.1, 0.5, 0.03));
    k.paint(RED, S::Plastic, 0.3);
    chute(k, &[v(0.0, 1.32, 0.55), v(0.0, 1.26, 0.75), v(0.0, 0.5, 1.8), v(0.0, 0.2, 2.2), v(0.0, 0.18, 2.6)], 0.48);
    steel(k);
    for s in [-0.28f32, 0.28] {
        k.rod(v(-0.66, 1.3, s), v(-1.5, 0.0, s), 0.022);
    }
    for i in 1..6 {
        let t = i as f32 / 6.0;
        k.rod(v(-0.66 - 0.84 * t, 1.3 - 1.3 * t, -0.28), v(-0.66 - 0.84 * t, 1.3 - 1.3 * t, 0.28), 0.016);
    }
    k.paint(BLUE, S::Paint, 0.35);
    for z in [-0.5f32, 0.5] {
        k.rod(v(0.6, 2.2, z), v(2.9, 2.2, z), 0.035);
        k.rod(v(2.9, 0.0, z), v(2.9, 2.2, z), 0.045);
    }
    for i in 0..8 {
        let x = 0.85 + i as f32 * 0.27;
        k.rod(v(x, 2.2, -0.5), v(x, 2.2, 0.5), 0.018);
    }
    k.paint(candy(196, 168, 120), S::Fabric, 0.0);
    for i in 0..6 {
        let t = i as f32 / 5.0;
        k.rod(v(2.9, 0.1 + t * 2.0, -0.5), v(2.9, 0.1 + t * 2.0, 0.5), 0.012);
        k.rod(v(2.9, 0.1, t - 0.5), v(2.9, 2.15, t - 0.5), 0.012);
    }
}

fn seesaw(k: &mut Kit, c: Color) {
    steel(k);
    for s in [-1.0f32, 1.0] {
        k.rod(v(0.0, 0.0, s * 0.28), v(0.0, 0.52, s * 0.1), 0.04);
    }
    k.rod(v(0.0, 0.5, -0.16), v(0.0, 0.5, 0.16), 0.05);
    k.within(v(0.0, 0.52, 0.0), Quat::from_rotation_z(0.16), |k| {
        k.paint(c, S::Paint, 0.35);
        k.round(Vec3::ZERO, v(3.0, 0.08, 0.16), 0.03, Quat::IDENTITY);
        for s in [-1.0f32, 1.0] {
            k.paint(DARK, S::Rubber, 0.0);
            k.round(v(s * 1.34, 0.07, 0.0), v(0.34, 0.05, 0.28), 0.02, Quat::IDENTITY);
            k.paint(YELLOW, S::Paint, 0.35);
            k.tube(&[v(s * 1.02, 0.0, -0.04), v(s * 1.0, 0.3, -0.2), v(s * 1.0, 0.36, 0.0), v(s * 1.0, 0.3, 0.2), v(s * 1.02, 0.0, 0.04)], 0.02, 8);
        }
    });
    k.paint(DARK, S::Rubber, 0.0);
    for s in [-1.0f32, 1.0] {
        k.turn(v(s * 1.4, 0.0, 0.0), Vec3::Z, &[(0.0, -0.1), (0.14, -0.1), (0.14, 0.1), (0.0, 0.1)], 14);
    }
}

fn springer(k: &mut Kit, c: Color) {
    steel(k);
    k.boxed(Vec3::Y * 0.02, v(0.4, 0.04, 0.4));
    k.paint(candy(60, 62, 64), S::Paint, 0.4);
    let coil: Vec<Vec3> = (0..=72).map(|i| { let t = i as f32 / 72.0; let a = t * TAU * 5.0; v(a.cos() * 0.11, 0.04 + t * 0.38, a.sin() * 0.11) }).collect();
    k.tube(&coil, 0.018, 7);
    k.boxed(Vec3::Y * 0.44, v(0.26, 0.04, 0.2));
    let body = [(-0.5, 0.5), (-0.42, 0.42), (0.3, 0.42), (0.36, 0.56), (0.4, 0.78), (0.52, 0.82), (0.66, 0.84), (0.68, 0.94), (0.56, 1.04), (0.44, 1.14), (0.36, 1.06), (0.24, 0.76), (0.1, 0.62), (-0.2, 0.62), (-0.36, 0.7), (-0.56, 0.66)];
    for z in [-0.1f32, 0.1] {
        k.paint(c, S::Paint, 0.35);
        k.plate(v(0.1, 0.6, z), &body.map(|(x, y)| (x - 0.1, y - 0.6)), 0.03);
        k.paint(candy(250, 250, 245), S::Paint, 0.35);
        k.plate(v(0.5, 0.98, z * 1.2), &polygon(12, 0.04, 0.0), 0.01);
        k.paint(candy(20, 20, 20), S::Paint, 0.35);
        k.plate(v(0.5, 0.98, z * 1.28), &polygon(10, 0.02, 0.0), 0.008);
    }
    k.paint(YELLOW, S::Plastic, 0.4);
    k.round(v(-0.06, 0.64, 0.0), v(0.36, 0.05, 0.3), 0.02, Quat::IDENTITY);
    k.round(v(-0.24, 0.74, 0.0), v(0.05, 0.2, 0.28), 0.02, Quat::IDENTITY);
    steel(k);
    k.rod(v(0.3, 0.9, -0.26), v(0.3, 0.9, 0.26), 0.018);
    k.rod(v(0.1, 0.5, -0.28), v(0.1, 0.5, 0.28), 0.018);
}

fn carousel(k: &mut Kit, c: Color) {
    k.paint(candy(150, 152, 154), S::Metal, 0.0);
    k.turn(Vec3::Y * 0.08, Vec3::Y, &[(1.0, 0.0), (1.02, 0.02), (1.02, 0.06), (0.98, 0.08), (0.0, 0.08)], 36);
    k.paint(c, S::Paint, 0.35);
    k.turn(Vec3::Y * 0.08, Vec3::Y, &[(1.022, 0.015), (1.028, 0.03), (1.022, 0.05)], 36);
    k.turn(Vec3::Y * 0.16, Vec3::Y, &[(0.09, 0.0), (0.06, 0.06), (0.05, 0.72), (0.0, 0.74)], 16);
    for a in 0..6 {
        k.paint(pick(&[RED, YELLOW, BLUE], a), S::Paint, 0.35);
        let d = Quat::from_rotation_y(a as f32 * TAU / 6.0) * Vec3::X;
        k.tube(&[d * 0.9 + Vec3::Y * 0.16, d * 0.92 + Vec3::Y * 0.72, d * 0.82 + Vec3::Y * 0.84, d * 0.05 + Vec3::Y * 0.86], 0.022, 8);
    }
    k.paint(DARK, S::Plain, 0.0);
    k.turn(Vec3::ZERO, Vec3::Y, &[(0.7, 0.0), (0.7, 0.08)], 24);
}

fn sandpit(k: &mut Kit) {
    for a in 0..6 {
        let q = Quat::from_rotation_y(a as f32 * TAU / 6.0);
        k.paint(shade(OAK, 0.72 + 0.05 * (a % 2) as f32), S::Timber, 0.9);
        k.turned(q * v(0.0, 0.1, 1.7), v(2.0, 0.2, 0.18), q);
        k.turned(q * v(0.0, 0.215, 1.68), v(2.02, 0.04, 0.32), q);
    }
    k.paint(candy(222, 196, 146), S::Sand, 0.0);
    k.turn(Vec3::ZERO, Vec3::Y, &[(1.86, 0.15), (1.2, 0.2), (0.5, 0.26), (0.0, 0.22)], 24);
    for (x, z, t) in [(0.6f32, 0.3f32, 1.4f32), (-0.2, -0.6, 1.1), (0.9, -0.5, 0.8)] {
        k.turn(v(x, 0.18, z), Vec3::Y, &[(0.34 * t, 0.0), (0.2 * t, 0.14 * t), (0.08 * t, 0.24 * t), (0.0, 0.25 * t)], 16);
    }
    k.paint(RED, S::Plastic, 0.4);
    k.turn(v(-0.4, 0.2, 0.5), Vec3::Y, &[(0.07, 0.0), (0.1, 0.18), (0.09, 0.18), (0.07, 0.1)], 16);
    k.curve(v(-0.5, 0.36, 0.5), v(-0.4, 0.56, 0.5), v(-0.3, 0.36, 0.5), 0.006);
    k.paint(BLUE, S::Plastic, 0.4);
    k.turned(v(0.1, 0.24, 0.8), v(0.3, 0.02, 0.03), Quat::from_rotation_y(0.6));
    k.turned(v(0.26, 0.24, 0.69), v(0.12, 0.02, 0.09), Quat::from_rotation_y(0.6));
}

fn basket(k: &mut Kit) {
    frame(k, 2.6, 2.6, shade(OAK, 0.8));
    let c = Vec3::Y * 0.55;
    k.paint(DARK, S::Rubber, 0.0);
    k.ring(c, 0.6, 0.05, Vec3::Y);
    k.paint(candy(196, 60, 46), S::Fabric, 0.0);
    for i in -4..=4 {
        let t = i as f32 * 0.13;
        let e = (0.36 - t * t).max(0.0).sqrt();
        k.curve(c + v(-e, 0.0, t), c + v(0.0, -0.16, t), c + v(e, 0.0, t), 0.01);
        k.curve(c + v(t, 0.0, -e), c + v(t, -0.16, 0.0), c + v(t, 0.0, e), 0.01);
    }
    for (x, z) in [(0.42f32, 0.42f32), (0.42, -0.42), (-0.42, 0.42), (-0.42, -0.42)] {
        chain(k, c + v(x, 0.0, z), v(x.signum() * 0.7, 2.55, 0.0));
    }
}

fn zipline(k: &mut Kit) {
    let (a, b) = (v(-6.0, 3.0, 0.0), v(6.0, 2.6, 0.0));
    for (e, h) in [(-6.0f32, 3.0f32), (6.0, 2.6)] {
        k.paint(shade(OAK, 0.75), S::Timber, 0.1);
        for z in [-1.0f32, 1.0] {
            k.taper(v(e, 0.0, z * 1.2), v(e, h + 0.1, 0.0), 0.13, 0.12, 10);
        }
        k.taper(v(e + e.signum() * 1.2, 0.0, 0.0), v(e, h, 0.0), 0.07, 0.07, 10);
    }
    k.paint(candy(90, 94, 96), S::Galvanised, 0.0);
    k.curve(a, (a + b) * 0.5 - Vec3::Y * 0.5, b, 0.028);
    let p = v(-2.4, 2.66, 0.0);
    k.paint(STEEL, S::Chrome, 0.35);
    k.boxed(p, v(0.3, 0.12, 0.08));
    chain(k, p, p - Vec3::Y * 1.9);
    k.paint(DARK, S::Rubber, 0.0);
    k.turn(p - Vec3::Y * 2.02, Vec3::Y, &[(0.0, 0.0), (0.15, 0.0), (0.16, 0.04), (0.05, 0.1), (0.04, 0.3), (0.0, 0.3)], 18);
    k.paint(shade(OAK, 0.8), S::Timber, 0.9);
    k.extrude(&[(-0.8, 0.0), (-0.8, 0.75), (0.8, 0.75), (0.8, 0.0)], -7.4, -6.2);
}

fn ramp(k: &mut Kit) {
    let (r, w, deck) = (1.8f32, 3.6f32, 0.9f32);
    let lip = 1.3f32;
    let end = (1.0 - lip / r).acos();
    for s in [-1.0f32, 1.0] {
        let q = if s > 0.0 { 0.0 } else { PI };
        k.within(Vec3::ZERO, Quat::from_rotation_y(q + PI * 0.5), |k| {
            let mut prof: Vec<(f32, f32)> = (0..=12).map(|i| { let a = end * i as f32 / 12.0; (1.4 + r * a.sin(), 0.02 + r * (1.0 - a.cos())) }).collect();
            let z = prof[12].0;
            prof.extend([(z + deck, lip + 0.02), (z + deck, 0.0), (1.4, 0.0)]);
            k.paint(candy(168, 164, 156), S::Concrete, 0.0);
            for p in prof.windows(2) {
                let [a, b, c, d] = [(-1.0, p[0]), (1.0, p[0]), (1.0, p[1]), (-1.0, p[1])].map(|(x, t)| k.p(v(x * w * 0.5, t.1, t.0)));
                let out = k.q * v(0.0, p[1].0 - p[0].0, p[0].1 - p[1].1);
                k.g.quad(a, b, c, d, out);
            }
            for x in [-w * 0.5, w * 0.5] {
                for i in 0..13 {
                    let (p, n) = (prof[i], prof[i + 1]);
                    let [a, b, c, d] = [v(x, 0.0, p.0), v(x, p.1, p.0), v(x, n.1, n.0), v(x, 0.0, n.0)].map(|t| k.p(t));
                    let out = k.q * Vec3::X * x;
                    k.g.quad(a, b, c, d, out);
                }
            }
            k.paint(STEEL, S::Chrome, 0.3);
            k.rod(v(-w * 0.5, lip + 0.03, z), v(w * 0.5, lip + 0.03, z), 0.03);
            k.paint(candy(60, 64, 68), S::Paint, 0.4);
            for y in [0.5, 1.0] {
                k.rod(v(-w * 0.5, lip + y, z + deck - 0.04), v(w * 0.5, lip + y, z + deck - 0.04), 0.022);
            }
            for x in [-0.5f32, -0.17, 0.17, 0.5] {
                k.rod(v(x * (w - 0.05), lip, z + deck - 0.04), v(x * (w - 0.05), lip + 1.0, z + deck - 0.04), 0.022);
            }
        });
    }
    k.paint(candy(168, 164, 156), S::Concrete, 0.0);
    k.slab(Vec3::Y * 0.01, v(2.9, 0.03, w));
}

fn net(k: &mut Kit, a: Vec3, b: Vec3, c: Vec3, d: Vec3, gap: f32) {
    k.paint(candy(236, 236, 232), S::Fabric, 0.0);
    let (nu, nv) = ((a.distance(b) / gap) as i32, (a.distance(d) / gap) as i32);
    for i in 0..=nu {
        let t = i as f32 / nu as f32;
        k.taper(a.lerp(b, t), d.lerp(c, t), 0.005, 0.005, 3);
    }
    for i in 0..=nv {
        let t = i as f32 / nv as f32;
        k.taper(a.lerp(d, t), b.lerp(c, t), 0.005, 0.005, 3);
    }
}

fn goal(k: &mut Kit) {
    let (w, h, d) = (5.0f32, 2.1f32, 1.4f32);
    k.paint(candy(244, 244, 242), S::Paint, 0.35);
    for s in [-1.0f32, 1.0] {
        k.rod(v(s * w * 0.5, 0.0, 0.0), v(s * w * 0.5, h, 0.0), 0.055);
        k.rod(v(s * w * 0.5, h, 0.0), v(s * w * 0.5, h - 0.1, -0.5), 0.02);
        k.rod(v(s * w * 0.5, h - 0.1, -0.5), v(s * w * 0.5, 0.03, -d), 0.02);
        k.rod(v(s * w * 0.5, 0.03, 0.0), v(s * w * 0.5, 0.03, -d), 0.025);
    }
    k.rod(v(-w * 0.5 - 0.05, h, 0.0), v(w * 0.5 + 0.05, h, 0.0), 0.055);
    k.rod(v(-w * 0.5, 0.03, -d), v(w * 0.5, 0.03, -d), 0.025);
    let x = w * 0.5;
    net(k, v(-x, h - 0.1, -0.5), v(x, h - 0.1, -0.5), v(x, 0.03, -d), v(-x, 0.03, -d), 0.16);
    net(k, v(-x, h, 0.0), v(x, h, 0.0), v(x, h - 0.1, -0.5), v(-x, h - 0.1, -0.5), 0.16);
    for s in [-x, x] {
        net(k, v(s, h - 0.05, -0.1), v(s, h - 0.12, -0.5), v(s, 0.03, -d), v(s, 0.03, -0.05), 0.16);
    }
}

fn basketball(k: &mut Kit) {
    k.paint(candy(60, 66, 72), S::Paint, 0.4);
    k.taper(v(0.0, 0.0, -1.1), v(0.0, 2.9, -1.1), 0.075, 0.07, 14);
    k.curve(v(0.0, 2.85, -1.1), v(0.0, 3.3, -1.1), v(0.0, 3.2, -0.1), 0.06);
    k.rod(v(0.0, 2.2, -1.1), v(0.0, 3.0, -0.12), 0.03);
    k.paint(candy(240, 240, 238), S::Paint, 0.35);
    k.plate(v(0.0, 3.4, 0.0), &rounded(1.8, 1.05, 0.12), 0.04);
    k.paint(RED, S::Paint, 0.35);
    for (x, y, w, h) in [(0.0, 3.42, 0.6, 0.04), (0.0, 3.0, 0.6, 0.04), (-0.28, 3.21, 0.04, 0.46), (0.28, 3.21, 0.04, 0.46), (0.0, 3.9, 1.62, 0.03), (0.0, 2.9, 1.62, 0.03), (-0.86, 3.4, 0.03, 0.82), (0.86, 3.4, 0.03, 0.82)] {
        k.boxed(v(x, y, 0.023), v(w, h, 0.008));
    }
    k.paint(candy(232, 92, 30), S::Paint, 0.35);
    k.ring(v(0.0, 3.05, 0.4), 0.23, 0.014, Vec3::Y);
    k.boxed(v(0.0, 3.05, 0.1), v(0.16, 0.06, 0.16));
    k.paint(candy(240, 240, 236), S::Fabric, 0.0);
    for i in 0..12 {
        let a = |t: f32| Quat::from_rotation_y((i as f32 + t) * TAU / 12.0) * Vec3::X;
        for s in [-1.0f32, 1.0] {
            k.tube(&[v(0.0, 3.05, 0.4) + a(0.0) * 0.23, v(0.0, 2.85, 0.4) + a(s * 0.6) * 0.17, v(0.0, 2.64, 0.4) + a(s * 1.2) * 0.14], 0.007, 4);
        }
    }
}

fn key(k: &mut Kit) {
    k.paint(candy(238, 238, 234), S::Plain, 0.0);
    let mut line = |a: Vec2, b: Vec2| {
        let d = b - a;
        k.slope(v((a.x + b.x) * 0.5, 0.035, (a.y + b.y) * 0.5), v(0.06, 0.01, d.length() + 0.06), Quat::from_rotation_y(d.x.atan2(d.y)));
    };
    for s in [-1.0f32, 1.0] {
        line(Vec2::new(s * 2.45, -1.2), Vec2::new(s * 2.45, 4.6));
        line(Vec2::new(s * 6.6, -1.2), Vec2::new(s * 6.6, 1.8));
        line(Vec2::new(0.0, -1.2), Vec2::new(s * 7.5, -1.2));
    }
    line(Vec2::new(-2.45, 4.6), Vec2::new(2.45, 4.6));
    for (c, r, from) in [(4.6f32, 1.8f32, 0.0f32), (0.4, 6.75, 0.21)] {
        let at = |i: i32| { let a = from + (PI - 2.0 * from) * i as f32 / 24.0; Vec2::new(a.cos() * r, c + a.sin() * r) };
        for i in 0..24 {
            line(at(i), at(i + 1));
        }
    }
}

fn table_tennis(k: &mut Kit) {
    k.paint(candy(150, 148, 142), S::Concrete, 0.0);
    for x in [-0.8f32, 0.8] {
        k.round(v(x, 0.35, 0.0), v(0.16, 0.7, 1.0), 0.02, Quat::IDENTITY);
    }
    k.paint(candy(40, 92, 74), S::Concrete, 0.2);
    k.round(v(0.0, 0.73, 0.0), v(2.74, 0.07, 1.525), 0.02, Quat::IDENTITY);
    k.paint(candy(240, 240, 236), S::Paint, 0.5);
    for z in [-0.75f32, 0.0, 0.75] {
        k.slab(v(0.0, 0.766, z), v(2.72, 0.004, 0.02));
    }
    for x in [-1.36f32, 1.36] {
        k.slab(v(x, 0.766, 0.0), v(0.02, 0.004, 1.52));
    }
    steel(k);
    k.boxed(v(0.0, 0.92, 0.0), v(0.02, 0.02, 1.7));
    for i in 0..22 {
        k.boxed(v(0.0, 0.845, i as f32 * 0.08 - 0.84), v(0.016, 0.15, 0.012));
    }
}

fn bandstand(k: &mut Kit) {
    let r = 3.2f32;
    k.paint(candy(176, 92, 66), S::Brick, 0.0);
    k.turn(Vec3::ZERO, Vec3::Y, &[(r + 0.2, 0.0), (r + 0.2, 0.8)], 8);
    k.paint(candy(190, 184, 172), S::Stone, 0.6);
    k.turn(Vec3::Y * 0.8, Vec3::Y, &[(r + 0.3, 0.0), (r + 0.3, 0.1), (0.0, 0.1)], 8);
    for i in 0..4 {
        k.boxed(v(0.0, 0.1 + i as f32 * 0.2, r + 0.95 - i as f32 * 0.3), v(1.6, 0.2 + i as f32 * 0.02, 0.34));
    }
    let iron = candy(34, 66, 52);
    for a in 0..8 {
        let at = |i: i32, rr: f32, y: f32| Quat::from_rotation_y(i as f32 * TAU / 8.0) * (Vec3::X * rr) + Vec3::Y * y;
        k.paint(iron, S::Paint, 0.4);
        k.turn(at(a, r, 0.9), Vec3::Y, &[(0.13, 0.0), (0.13, 0.1), (0.07, 0.16), (0.055, 2.3), (0.1, 2.4), (0.1, 2.46)], 12);
        let q = Quat::from_rotation_arc(Vec3::X, (at(a + 1, r, 0.0) - at(a, r, 0.0)).normalize());
        let mid = (at(a, r, 3.3) + at(a + 1, r, 3.3)) * 0.5;
        let len = at(a, r, 0.0).distance(at(a + 1, r, 0.0));
        k.turned(mid, v(len, 0.2, 0.12), q);
        for s in [0.0, 1.0] {
            let p = at(a, r, 3.22).lerp(at(a + 1, r, 3.22), s);
            let i = at(a, r, 3.22).lerp(at(a + 1, r, 3.22), (s - 0.5) * 0.5 + 0.5);
            k.curve(p - Vec3::Y * 0.6, p + (i - p) * 0.1, i, 0.025);
        }
        if a != 5 && a != 6 {
            for y in [1.0, 1.8] {
                k.rod(at(a, r, y), at(a + 1, r, y), 0.025);
            }
            for j in 1..18 {
                let p = at(a, r, 1.0).lerp(at(a + 1, r, 1.0), j as f32 / 18.0);
                k.rod(p, p + Vec3::Y * 0.8, 0.01);
            }
        }
        k.paint(candy(86, 100, 96), S::Metal, 0.0);
        let [e0, e1, t0, t1] = [at(a, r + 0.5, 3.35), at(a + 1, r + 0.5, 3.35), at(a, 0.6, 4.9), at(a + 1, 0.6, 4.9)].map(|p| k.p(p));
        let out = k.q * (at(a, 1.0, 0.0) + at(a + 1, 1.0, 0.0) + Vec3::Y);
        k.g.quad(e0, e1, t1, t0, out);
        k.g.quad(e0 - Vec3::Y * 0.02, e1 - Vec3::Y * 0.02, t1 - Vec3::Y * 0.02, t0 - Vec3::Y * 0.02, -out);
    }
    k.paint(candy(86, 100, 96), S::Metal, 0.0);
    k.turn(Vec3::Y * 4.85, Vec3::Y, &[(0.66, 0.0), (0.6, 0.35), (0.3, 0.7), (0.06, 0.8), (0.04, 1.3), (0.0, 1.35)], 8);
}

fn beam(k: &mut Kit) {
    k.paint(shade(OAK, 0.85), S::Timber, 0.9);
    k.round(v(0.0, 0.36, 0.0), v(2.8, 0.16, 0.16), 0.03, Quat::IDENTITY);
    k.paint(shade(OAK, 0.7), S::Timber, 0.1);
    for x in [-1.1f32, 1.1] {
        k.boxed(v(x, 0.16, 0.0), v(0.14, 0.32, 0.2));
    }
}

fn gym(k: &mut Kit, m: &mut Marks, kind: &str) {
    let paint = |k: &mut Kit| { k.paint(candy(50, 110, 70), S::Paint, 0.4); };
    let pad = |k: &mut Kit, c: Vec3, size: Vec3, q: Quat| { k.paint(DARK, S::Rubber, 0.0); k.round(c, size, 0.02, q); };
    match kind {
        "pullup" => {
            for (x, h) in [(-1.6f32, 2.4f32), (0.0, 2.4), (1.6, 1.7)] {
                paint(k);
                k.taper(v(x, 0.0, 0.0), v(x, h, 0.0), 0.055, 0.055, 12);
            }
            steel(k);
            k.rod(v(-1.6, 2.32, 0.0), v(0.0, 2.32, 0.0), 0.02);
            k.rod(v(0.0, 1.6, 0.0), v(1.6, 1.6, 0.0), 0.02);
        }
        "dip" => {
            for z in [-0.3f32, 0.3] {
                paint(k);
                hoop(k, v(0.0, 0.0, z), 1.8, 1.25, 0.03, Vec3::X);
            }
        }
        "situp" => {
            pad(k, v(0.0, 0.5, 0.0), v(1.3, 0.07, 0.4), Quat::from_rotation_z(0.18));
            paint(k);
            k.rod(v(-0.5, 0.0, 0.0), v(-0.5, 0.42, 0.0), 0.045);
            k.rod(v(0.5, 0.0, 0.0), v(0.5, 0.58, 0.0), 0.045);
            k.rod(v(0.6, 0.0, 0.0), v(0.78, 0.86, 0.0), 0.035);
            for (x, y) in [(0.74, 0.7), (0.82, 0.9)] {
                k.paint(DARK, S::Rubber, 0.0);
                k.rod(v(x, y, -0.28), v(x, y, 0.28), 0.055);
            }
        }
        "bike" => {
            paint(k);
            k.taper(v(-0.4, 0.0, 0.0), v(-0.44, 0.82, 0.0), 0.05, 0.045, 12);
            k.taper(v(0.5, 0.0, 0.0), v(0.5, 1.1, 0.0), 0.05, 0.045, 12);
            k.rod(v(-0.35, 0.2, 0.0), v(0.35, 0.2, 0.0), 0.05);
            k.turn(v(0.1, 0.4, 0.0), Vec3::Z, &[(0.0, -0.06), (0.26, -0.06), (0.28, -0.03), (0.28, 0.03), (0.26, 0.06), (0.0, 0.06)], 26);
            pad(k, v(-0.38, 0.86, 0.0), v(0.3, 0.09, 0.22), Quat::IDENTITY);
            steel(k);
            k.tube(&[v(0.32, 1.1, -0.28), v(0.46, 1.14, -0.2), v(0.5, 1.1, 0.0), v(0.46, 1.14, 0.2), v(0.32, 1.1, 0.28)], 0.02, 8);
            for s in [-1.0f32, 1.0] {
                k.rod(v(0.1, 0.36, s * 0.08), v(0.1 + s * 0.12, 0.36 - s * 0.12, s * 0.12), 0.015);
                pad(k, v(0.1 + s * 0.12, 0.36 - s * 0.12, s * 0.18), v(0.12, 0.03, 0.09), Quat::IDENTITY);
                steel(k);
            }
        }
        _ => {
            paint(k);
            k.taper(Vec3::ZERO, Vec3::Y * 1.45, 0.08, 0.07, 14);
            for s in [-1.0f32, 1.0] {
                steel(k);
                k.rod(v(0.0, 1.2, s * 0.1), v(s * 0.25 - 0.1, 0.24, s * 0.22), 0.026);
                k.rod(v(0.0, 1.2, s * 0.14), v(-s * 0.3 + 0.1, 1.66, s * 0.3), 0.024);
                pad(k, v(s * 0.25 - 0.1, 0.22, s * 0.22), v(0.42, 0.05, 0.17), Quat::IDENTITY);
                k.rod(v(-s * 0.3 + 0.1, 1.56, s * 0.28), v(-s * 0.3 + 0.1, 1.72, s * 0.32), 0.034);
            }
            paint(k);
            k.turn(Vec3::ZERO, Vec3::Y, &[(0.2, 0.0), (0.2, 0.03), (0.0, 0.04)], 18);
        }
    }
    k.within(v(-1.2, 0.0, 0.7), Quat::IDENTITY, |k| {
        paint(k);
        k.taper(Vec3::ZERO, Vec3::Y * 1.5, 0.04, 0.04, 10);
        disc(k, 1.52, 0.05, 0.22, candy(240, 240, 236), 24, 0.0);
        say(k, m, v(0.0, 1.52, 0.06), Quat::IDENTITY, (0.3, 0.1), "FITNESS", WHITE, INK);
    });
}
