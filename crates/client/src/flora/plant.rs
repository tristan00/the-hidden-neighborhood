use std::f32::consts::TAU;

use bevy::prelude::*;

use super::leaves::{Card, LeafGeo};
use super::sprig::Sprig;
use super::tree::{Key, TreeLook};
use super::Stand;
use crate::paint::candy;
use crate::tex::canvas::Rng;

pub const HEDGE: f32 = 0.7;

fn lin(r: u8, g: u8, b: u8) -> Vec3 {
    candy(r, g, b).to_linear().to_vec3()
}

fn unit(h: u32) -> f32 {
    (h % 1000) as f32 / 1000.0
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Plant {
    Daisy,
    Tulip,
    Salvia,
    Lavender,
    Herb,
    Hosta,
    Fern,
    Reed,
    Rose,
    Ivy,
}

pub fn fallen(l: &mut LeafGeo, at: Vec3, tint: Vec3, seed: u32) {
    let mut r = Rng(seed);
    let turn = Quat::from_rotation_y(r.f() * TAU) * Quat::from_rotation_x(r.within(-0.3, 0.3)) * Quat::from_rotation_z(r.within(-0.3, 0.3));
    let s = r.within(0.026, 0.052);
    let cell = [(seed >> 4 & 3) as f32 * 0.25, (seed >> 6 & 3) as f32 * 0.25];
    l.card(&Card { at: at + Vec3::Y * r.within(0.007, 0.015), u: turn * Vec3::X * s, v: turn * Vec3::Z * s, n: turn * Vec3::Y, sprig: Sprig::Fallen, petal: 0, tint: tint * r.within(0.7, 1.2), ao: 0.9, flex: 0.0 }, cell, 0.25);
}

pub fn creeper(l: &mut LeafGeo, at: Vec3, along: Vec3, seed: u32) {
    let mut r = Rng(seed);
    let out = -Vec3::Y.cross(along);
    let dir = (Vec3::NEG_Y * 0.7 + along * r.within(-0.8, 0.8) + out * r.within(0.15, 0.5)).normalize();
    let long = r.within(0.26, 0.4);
    let side = dir.cross(out).normalize_or(along);
    l.spray(&Card { at: at + out * r.within(0.0, 0.05) - dir * long * 0.4, u: side * long * 0.5, v: dir * long, n: out + Vec3::Y * 0.4, sprig: Sprig::Ivy, petal: 0, tint: lin(66, 98, 46) * r.within(0.7, 1.3), ao: r.within(0.6, 1.0), flex: 0.2 }, 0.3, 0.05);
}

pub fn trunk(l: &mut LeafGeo, s: &Stand, origin: Vec3, sides: usize) {
    let (root, foot) = (s.foot.x, s.foot.y);
    if root == 0.0 {
        return;
    }
    let (tint, sprig, tile) = s.key.look.bark();
    let mut r = Rng((s.yaw * 1000.0) as u32);
    let lobes = [3.0 + (r.f() * 3.0).floor(), 2.0 + (r.f() * 2.0).floor()];
    let turn = [r.f(), r.f()];
    let palm = s.key.look.palm();
    let lean = Vec3::new(r.within(-1.0, 1.0), 0.0, r.within(-1.0, 1.0)) * if palm { foot * 0.01 } else { root * 0.2 };
    let top = if palm { foot } else { foot + s.key.dims().0 * s.scale.y * 0.16 };
    let rows: &[f32] = if sides > 6 { &[-0.15, 0.0, 0.12, 0.26, 0.5, 0.9] } else { &[-0.15, 0.3] };
    let path: Vec<(Vec3, f32)> = rows.iter().copied().chain((1..=sides / 2).map(|i| 0.9 + (top - 0.9) * i as f32 / (sides / 2) as f32)).map(|y: f32| {
        let t = (y / top).clamp(0.0, 1.0);
        let slim = if palm { 1.15 - 0.4 * t } else { 1.04 - 0.26 * t - 0.2 * ((t - 0.75) / 0.25).max(0.0) };
        let bow = if palm { t * t - 1.0 } else { (t * 5.0).sin() * (1.0 - t) * 1.4 };
        (s.at - origin + Vec3::Y * (y - foot) + lean * bow, root * (slim + sim::map::trunk_flare(root, y)))
    }).collect();
    let swell = |i: usize, t: f32| {
        let flare = 0.1 * (-(path[i].0.y - path[0].0.y - 0.1).max(0.0) / (root * 1.6 + 0.1)).exp() + 0.025;
        1.0 + flare * (((t + turn[0]) * lobes[0] * TAU).sin() + 0.7 * ((t + turn[1]) * lobes[1] * TAU).sin())
    };
    let wood = Card { at: Vec3::ZERO, u: Vec3::ZERO, v: Vec3::ZERO, n: Vec3::Y, sprig, petal: 0, tint, ao: 0.9, flex: 0.0 };
    let start = l.mark();
    l.tube(&path, sides, &wood, tile, swell);
    let grime = if sprig == Sprig::White { Vec3::splat(0.3) } else { Vec3::new(0.6, 0.64, 0.56) };
    l.soil(start, path[0].0.y + 0.15, 0.2 + root, grime);
    if sides > 6 && foot > 2.6 && !palm {
        for _ in 0..(foot * 0.8) as usize {
            let (p, w) = path[(path.len() as f32 * r.within(0.6, 0.95)) as usize];
            let a = r.f() * TAU;
            let d = Vec3::new(a.cos(), r.within(0.1, 0.7), a.sin());
            let (long, thick) = (w * r.within(1.2, 2.6), w * r.within(0.12, 0.3));
            l.tube(&[(p + d * w * 0.5, thick * 1.5), (p + d * (w * 0.7 + long * 0.5), thick), (p + d * (w * 0.8 + long), thick * 0.5)], 6, &wood, tile, |_, _| 1.0);
        }
    }
}

pub fn clump(l: &mut LeafGeo, plant: Plant, at: Vec3, tall: f32, petal: u8, seed: u32) {
    let mut r = Rng(seed);
    let blooms = matches!(plant, Plant::Daisy | Plant::Lavender | Plant::Rose | Plant::Tulip | Plant::Salvia);
    let plant = if blooms && crate::season::now().leaves < 0.4 { Plant::Herb } else { plant };
    let (sprig, tint, wide, lean) = match plant {
        Plant::Daisy => (Sprig::Daisy, lin(84, 112, 56), 0.8, 0.28),
        Plant::Tulip => (Sprig::Tulip, lin(104, 132, 88), 0.7, 0.2),
        Plant::Salvia => (Sprig::Salvia, lin(88, 116, 60), 0.7, 0.2),
        Plant::Lavender => (Sprig::Lavender, lin(128, 142, 108), 0.8, 0.4),
        Plant::Herb => (Sprig::Herb, lin(74, 100, 54), 0.9, 0.35),
        Plant::Hosta => (Sprig::Hosta, lin(72, 102, 62), 1.1, 0.4),
        Plant::Fern => (Sprig::Fern, lin(84, 122, 54), 1.1, 0.5),
        Plant::Reed => (Sprig::Reed, lin(116, 138, 72), 0.7, 0.25),
        Plant::Rose => (Sprig::Rose, lin(76, 108, 52), 1.0, 0.3),
        Plant::Ivy => (Sprig::Ivy, lin(62, 94, 46), 1.2, 0.8),
    };
    let petal = match plant {
        Plant::Lavender => 4,
        Plant::Salvia => [4, 7, 2][petal as usize % 3],
        Plant::Tulip => [2, 3, 1, 6, 5][petal as usize % 5],
        _ => petal,
    };
    let turn = r.f() * TAU;
    let cards = if tall > 0.16 { 5 } else { 3 };
    for k in 0..cards {
        let a = turn + k as f32 * TAU / cards as f32 + r.within(-0.3, 0.3);
        let d = Vec3::new(a.cos(), 0.0, a.sin());
        let u = Vec3::new(-a.sin(), 0.0, a.cos()) * tall * wide * 0.5;
        let v = (Vec3::Y + d * lean * r.within(0.5, 1.4)) * tall * r.within(0.8, 1.1);
        l.standing(&Card { at: at + d * tall * wide * 0.08 - Vec3::Y * 0.015, u, v, n: Vec3::Y * 1.2 + d * 0.5, sprig, petal, tint: tint * r.within(0.8, 1.2), ao: 1.0, flex: 0.4 });
    }
}

pub fn bed(l: &mut LeafGeo, at: Vec3, front: f32, patch: u32, seed: u32, grown: f32, kitchen: bool) {
    let spring = crate::lighting::day_of_year() < 145.0;
    let kind = match (kitchen, front < 0.4) {
        (true, _) => [Plant::Herb, Plant::Herb, Plant::Daisy, Plant::Herb][patch as usize % 4],
        (_, true) => [if spring { Plant::Tulip } else { Plant::Daisy }, Plant::Lavender, Plant::Hosta, Plant::Daisy][patch as usize % 4],
        _ => [Plant::Salvia, Plant::Rose, Plant::Fern, Plant::Reed, Plant::Salvia][(patch >> 3) as usize % 5],
    };
    let tall = match kind { Plant::Reed | Plant::Rose => 0.78, Plant::Salvia => 0.62, Plant::Fern => 0.58, Plant::Lavender => 0.46, Plant::Tulip => 0.4, _ => 0.36 };
    let nudge = Vec3::new(unit(seed >> 7) - 0.5, 0.0, unit(seed >> 13) - 0.5) * 0.2;
    clump(l, kind, at + nudge, tall * (0.72 + 0.5 * unit(seed >> 3)) * grown, (patch >> 6) as u8 % 8, seed);
    for k in 0..3 {
        let h = seed.wrapping_mul(2654435761).rotate_left(k * 9);
        fallen(l, at + Vec3::new(unit(h) - 0.5, 0.0, unit(h >> 11) - 0.5) * 0.36, lin(84, 62, 46), h);
    }
}

pub fn hedge(stands: &mut Vec<Stand>, a: Vec3, b: Vec3, tall: f32, half: f32, seed: u32) {
    let run = b - a;
    let len = run.length();
    let look = [TreeLook::HedgePrivet, TreeLook::HedgeBox, TreeLook::HedgeLaurel, TreeLook::HedgeYew, TreeLook::HedgeBeech, TreeLook::HedgeHawthorn][(seed >> 4) as usize % 6];
    let season = crate::season::now();
    let leaves = match look {
        TreeLook::HedgeHawthorn => (season.leaves.max(0.25), season.autumn),
        TreeLook::HedgeBeech => (1.0, season.autumn.max(1.0 - season.leaves)),
        _ => (1.0, 0.0),
    };
    let n = (len / HEDGE).round().max(1.0);
    let yaw = (-run.z).atan2(run.x);
    for i in 0..n as u32 {
        let h = sim::map::vary(a.x + i as f32 * 1.3, a.z, seed);
        let key = Key::new(look, tall, tall * 0.28, leaves, h);
        let turn = if h >> 3 & 1 == 0 { 0.0 } else { std::f32::consts::PI };
        let scale = Vec3::new(len / n / HEDGE, tall * (0.92 + 0.12 * unit(h >> 7)) / key.dims().0, half / 0.56 * (0.94 + 0.12 * unit(h >> 14)));
        stands.push(Stand { key, at: a + run * ((i as f32 + 0.5) / n), yaw: yaw + turn, scale, foot: Vec2::ZERO, far: false });
    }
}
