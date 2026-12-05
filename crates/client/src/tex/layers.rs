use std::f32::consts::{PI, TAU};

use super::canvas::{px, Canvas, Px, Rng};
use super::noise::{cells, fbm, hash, lerp, smooth, value};

struct Unit {
    edge: f32,
    id: f32,
    id2: f32,
    fx: f32,
    fy: f32,
}

fn bond(u: f32, v: f32, cols: i32, rows: i32, size: [f32; 2], shift: f32, seed: u32) -> Unit {
    let y = v * rows as f32;
    let row = y.floor() as i32;
    let x = u * cols as f32 + shift * (row % 2) as f32;
    let col = x.floor() as i32;
    let (fx, fy) = (x - col as f32, y - row as f32);
    let (w, h) = (size[0] / cols as f32, size[1] / rows as f32);
    let col = col.rem_euclid(cols);
    Unit { edge: (fx.min(1.0 - fx) * w).min(fy.min(1.0 - fy) * h), id: hash(col, row, seed), id2: hash(col, row, seed + 1), fx, fy }
}

fn brick_face(u: f32, v: f32, k: &Unit, mortar: f32, spread: f32) -> Px {
    let ragged = (fbm(u, v, 60, 60, 2, 11) - 0.5) * 0.004;
    let inside = smooth(mortar * 0.35, mortar * 0.72, k.edge + ragged);
    let grain = fbm(u, v, 90, 90, 3, 12);
    let mid = fbm(u, v, 24, 24, 3, 14);
    let burnt = smooth(0.8, 0.95, k.id2);
    let tone = (1.0 + (k.id - 0.5) * spread) * lerp(1.0, 0.68, burnt) * (0.82 + 0.26 * grain + 0.12 * mid);
    let worn = smooth(0.6, 0.8, fbm(u, v, 7, 7, 3, 13)) * 0.09;
    px(inside * (0.021 + 0.0045 * grain + 0.0055 * mid + k.id2 * 0.0045), tone + worn, 0.9 - 0.06 * k.id).hue((k.id2 - 0.5) * 0.18).joint((1.0 - inside).min(0.95 + 0.05 * grain))
}

pub fn brick(u: f32, v: f32) -> Px {
    brick_face(u, v, &bond(u, v, 8, 24, [1.8, 1.8], 0.5, 1), 0.014, 0.44)
}

pub fn flemish(u: f32, v: f32) -> Px {
    let (w, rows, cols) = (2.025, 24, 6);
    let y = v * rows as f32;
    let row = y.floor() as i32;
    let x = u * cols as f32 + 0.5 * (row % 2) as f32;
    let col = x.floor() as i32;
    let (f, cell) = (x - col as f32, w / cols as f32);
    let cut = 2.0 / 3.0;
    let header = f > cut;
    let (a, b) = if header { (f - cut, 1.0 - f) } else { (f, cut - f) };
    let fy = y - row as f32;
    let col = col.rem_euclid(cols);
    let id = hash(col, row, 3 + header as u32);
    let k = Unit { edge: (a.min(b) * cell).min(fy.min(1.0 - fy) * 0.075), id: id - if header { 0.18 } else { 0.0 }, id2: hash(col, row, 7 + header as u32), fx: f, fy };
    brick_face(u, v, &k, 0.013, 0.46)
}

pub fn render(u: f32, v: f32) -> Px {
    let trowel = fbm(u, v, 5, 9, 3, 21);
    let mid = fbm(u, v, 22, 26, 3, 24);
    let grain = fbm(u, v, 110, 110, 3, 22);
    let patch = fbm(u, v, 3, 3, 3, 23);
    px(trowel * 0.013 + mid * 0.007 + grain * 0.0055, 0.89 + trowel * 0.11 + (mid - 0.5) * 0.08 + (patch - 0.5) * 0.09 + (grain - 0.5) * 0.11, 0.92)
}

pub fn weatherboard(u: f32, v: f32) -> Px {
    let rows = 8;
    let y = v * rows as f32;
    let row = y.floor() as i32;
    let f = y - row as f32;
    let seam_at = hash(row, 3, 31);
    let s = (u - seam_at).rem_euclid(1.0);
    let seam = 1.0 - smooth(0.0008, 0.0026, s.min(1.0 - s));
    let grain = fbm(u, v, 6, 260, 3, 32);
    let wave = fbm(u, v, 14, 32, 3, 34);
    let under = 1.0 - smooth(0.0, 0.16, 1.0 - f);
    let lip = smooth(0.0, 0.06, f);
    px(0.038 * (1.0 - f) * lip - seam * 0.011 + (grain - 0.5) * 0.0032 + (wave - 0.5) * 0.0024, (0.96 + (hash(row, 9, 33) - 0.5) * 0.09 + (grain - 0.5) * 0.08) * lerp(1.0, 0.45, under) * lerp(0.76, 1.0, smooth(0.0, 0.035, f)), 0.60 + grain * 0.14).joint(seam * 0.3)
}

pub fn rubble(u: f32, v: f32) -> Px {
    let wob = [(fbm(u, v, 9, 9, 2, 41) - 0.5) * 0.03, (fbm(u, v, 9, 9, 2, 42) - 0.5) * 0.02];
    let (u2, v2) = (u + wob[0], (v + wob[1]).rem_euclid(1.0));
    const CUTS: [f32; 8] = [0.0, 0.15, 0.27, 0.43, 0.55, 0.7, 0.83, 1.0];
    let row = (0..7).find(|&i| v2 < CUTS[i + 1]).unwrap_or(6);
    let (a, b) = (CUTS[row], CUTS[row + 1]);
    let cols = 5 + (hash(row as i32, 1, 43) * 4.0) as i32;
    let x = u2 * cols as f32 + hash(row as i32, 2, 44);
    let col = x.floor() as i32;
    let split = hash(col.rem_euclid(cols), row as i32, 45) > 0.72;
    let m = lerp(a, b, 0.48);
    let (y0, y1, part) = match (split, v2 > m) {
        (false, _) => (a, b, 0),
        (true, true) => (m, b, 1),
        (true, false) => (a, m, 0),
    };
    let fx = x - col as f32;
    let edge = (fx.min(1.0 - fx) * 2.4 / cols as f32).min((v2 - y0).min(y1 - v2) * 1.8);
    let inside = smooth(0.006, 0.02, edge);
    let col = col.rem_euclid(cols);
    let id = hash(col, row as i32 * 2 + part, 46);
    let face = fbm(u, v, 14, 14, 4, 47);
    let grain = fbm(u, v, 90, 90, 2, 48);
    px(inside * (0.012 + smooth(0.0, 0.07, edge) * 0.012 + face * 0.014) + grain * 0.0015, (1.0 + (id - 0.5) * 0.3) * (0.8 + face * 0.28 + (grain - 0.5) * 0.18), 0.9).hue((hash(col, row as i32 + part, 49) - 0.5) * 0.12).joint(1.0 - inside)
}

pub fn ashlar(u: f32, v: f32) -> Px {
    let k = bond(u, v, 4, 6, [2.4, 1.8], 0.5, 51);
    let inside = smooth(0.002, 0.006, k.edge + (fbm(u, v, 40, 40, 2, 52) - 0.5) * 0.002);
    let g = fbm(u, v, 80, 80, 3, 53);
    let soft = fbm(u, v, 6, 10, 3, 54);
    let mid = fbm(u, v, 20, 24, 3, 55);
    px(inside * (0.016 + mid * 0.006 + k.id2 * 0.003) + g * 0.0038, (1.0 + (k.id - 0.5) * 0.16) * (0.88 + soft * 0.14 + (mid - 0.5) * 0.08 + (g - 0.5) * 0.1), 0.86).hue((k.id2 - 0.5) * 0.06).joint((1.0 - inside) * 0.8)
}

fn pores(u: f32, v: f32, f: i32, seed: u32) -> f32 {
    let c = cells(u, v, f, f, 0.9, seed);
    if c.id > 0.8 { 1.0 - smooth(0.05, 0.22, c.near) } else { 0.0 }
}

pub fn concrete(u: f32, v: f32) -> Px {
    let stain = fbm(u, v, 4, 4, 5, 61);
    let mid = fbm(u, v, 24, 24, 3, 64);
    let g = fbm(u, v, 160, 160, 2, 62);
    let hole = pores(u, v, 90, 63);
    px(stain * 0.0075 + mid * 0.0055 + g * 0.0026 - hole * 0.0065, 0.82 + stain * 0.26 + (mid - 0.5) * 0.09 + (g - 0.5) * 0.16 - hole * 0.28, 0.9)
}

pub fn shingle(u: f32, v: f32) -> Px {
    let k = bond(u, v, 6, 14, [1.98, 1.96], 0.5, 71);
    let thick = k.id2 > 0.55;
    let notch = 1.0 - smooth(0.012, 0.03, k.fx.min(1.0 - k.fx));
    let g = hash((u * 1024.0) as i32, (v * 1024.0) as i32, 73);
    let speck = fbm(u, v, 200, 200, 2, 74);
    let shadow = 1.0 - smooth(0.0, if thick { 0.2 } else { 0.12 }, 1.0 - k.fy);
    px(0.006 * (1.0 - k.fy) + (1.0 - notch) * 0.003 + if thick { 0.003 } else { 0.0 }, (0.94 + (k.id - 0.5) * 0.26 + (g - 0.5) * 0.3 + (speck - 0.5) * 0.18) * lerp(1.0, 0.55, shadow) * lerp(1.0, 0.7, notch), 0.96).hue((speck - 0.5) * 0.12)
}

pub fn slate(u: f32, v: f32) -> Px {
    let k = bond(u, v, 8, 10, [2.0, 2.0], 0.5, 81);
    let chip = fbm(u, v, 40, 40, 2, 82) * 0.05;
    let slot = 1.0 - smooth(0.0015, 0.004, k.fx.min(1.0 - k.fx) * 0.25);
    let shadow = 1.0 - smooth(0.0, 0.1 + chip, 1.0 - k.fy);
    let cleft = fbm(u, v, 24, 50, 4, 83);
    px(0.007 * (1.0 - k.fy) + cleft * 0.0016 - slot * 0.005 + k.id2 * 0.002, (0.97 + (k.id - 0.5) * 0.26 + (cleft - 0.5) * 0.12) * lerp(1.0, 0.5, shadow), 0.52 + cleft * 0.2).hue((k.id2 - 0.5) * 0.1).joint(slot * 0.8)
}

pub fn pantile(u: f32, v: f32) -> Px {
    let (x, y) = (u * 8.0, v * 6.0);
    let (col, row) = (x.floor() as i32, y.floor() as i32);
    let (fx, fy) = (x - col as f32, y - row as f32);
    let roll = if fx < 0.62 { (PI * fx / 0.62).sin() } else { -0.55 * (PI * (fx - 0.62) / 0.38).sin() };
    let g = fbm(u, v, 70, 70, 3, 92);
    let lichen = smooth(0.62, 0.72, fbm(u, v, 11, 11, 4, 93));
    let shadow = 1.0 - smooth(0.0, 0.1, 1.0 - fy);
    px(0.03 * roll + 0.016 * (1.0 - fy) + g * 0.0015, (0.94 + (hash(col, row, 91) - 0.5) * 0.26 + (g - 0.5) * 0.16 + roll * 0.06) * lerp(1.0, 0.5, shadow) * lerp(1.0, 0.82, lichen), 0.78).hue((hash(col, row, 94) - 0.5) * 0.12 - lichen * 0.05)
}

pub fn seamed(u: f32, v: f32) -> Px {
    let x = u * 8.0;
    let f = x - x.floor();
    let rib = 1.0 - smooth(0.0, 0.07, (f - 0.5).abs() * 0.5 - 0.012);
    let lap = 1.0 - smooth(0.0, 0.012, v.min(1.0 - v));
    let g = fbm(u, v, 6, 12, 4, 101);
    px(rib * 0.036 - lap * 0.008 + (g - 0.5) * 0.002, (0.88 + rib * 0.18 - lap * 0.24) + (g - 0.5) * 0.12, 0.36 + g * 0.16)
}

pub fn membrane(u: f32, v: f32) -> Px {
    let x = u * 2.0;
    let lap = 1.0 - smooth(0.0, 0.004, (x - x.floor() - 0.02).abs());
    let g = fbm(u, v, 4, 4, 4, 111);
    let s = hash((u * 1024.0) as i32, (v * 1024.0) as i32, 112);
    px(g * 0.01 + lap * 0.004, 0.88 + g * 0.2 + (s - 0.5) * 0.14 - lap * 0.12, 0.95)
}

pub fn asphalt(u: f32, v: f32) -> Px {
    let a = cells(u, v, 150, 150, 0.9, 121);
    let b = cells(u, v, 260, 260, 0.9, 122);
    let stone = 1.0 - smooth(0.28, 0.55, a.near);
    let fine = 1.0 - smooth(0.25, 0.6, b.near);
    let worn = fbm(u, v, 4, 4, 4, 123);
    let light = stone * smooth(0.45, 1.0, a.id) * 0.5 + fine * (b.id - 0.45) * 0.28;
    px(stone * 0.0028 + fine * 0.0012 + worn * 0.002, 0.84 + (worn - 0.5) * 0.22 + light, 0.86 - stone * 0.1).hue((a.id - 0.5) * 0.06 * stone)
}

pub fn flags(u: f32, v: f32) -> Px {
    let k = bond(u, v, 3, 4, [2.7, 2.4], 0.5, 131);
    let inside = smooth(0.002, 0.007, k.edge);
    let g = fbm(u, v, 90, 90, 3, 132);
    let st = fbm(u, v, 5, 5, 4, 133);
    let hole = pores(u, v, 110, 134);
    px(inside * (0.006 + k.id2 * 0.002) + g * 0.001 - hole * 0.0015, (1.0 + (k.id - 0.5) * 0.12) * (0.88 + st * 0.18 + (g - 0.5) * 0.1 - hole * 0.14), 0.84).hue((k.id2 - 0.5) * 0.04).joint(1.0 - inside)
}

pub fn sidewalk(u: f32, v: f32) -> Px {
    let k = bond(u, v, 2, 2, [3.0, 3.0], 0.0, 141);
    let groove = smooth(0.002, 0.01, k.edge);
    let rim = smooth(0.04, 0.055, k.edge);
    let broom = fbm(u, v, 8, 420, 2, 142);
    let st = fbm(u, v, 5, 5, 5, 143);
    let g = fbm(u, v, 200, 200, 2, 144);
    px(groove * 0.008 + rim * broom * 0.0014 + g * 0.0006, (1.0 + (k.id - 0.5) * 0.08) * (0.87 + st * 0.2 + (g - 0.5) * 0.1 + rim * (broom - 0.5) * 0.07), 0.9).joint((1.0 - groove) * 0.85)
}

pub fn pavers(u: f32, v: f32) -> Px {
    let k = bond(u, v, 8, 8, [2.4, 2.4], 0.0, 151);
    let inside = smooth(0.002, 0.006, k.edge);
    let g = fbm(u, v, 110, 110, 2, 152);
    let st = fbm(u, v, 6, 6, 4, 153);
    px(inside * (0.005 + k.id2 * 0.002) + g * 0.001, (1.0 + (k.id - 0.5) * 0.14) * (0.9 + st * 0.14 + (g - 0.5) * 0.14), 0.86).joint(1.0 - inside)
}

fn domed(u: f32, v: f32, k: &Unit, r: f32, spread: f32, seed: u32) -> Px {
    let e = k.edge + (fbm(u, v, 60, 60, 2, seed) - 0.5) * 0.01;
    let inside = smooth(0.003, 0.011, e);
    let dome = smooth(0.0, r, e);
    let g = fbm(u, v, 100, 100, 3, seed + 1);
    px(inside * (0.006 + dome * 0.012 + k.id2 * 0.003) + g * 0.0016, (1.0 + (k.id - 0.5) * spread) * (0.84 + g * 0.26), 0.8 - dome * 0.12).hue((k.id2 - 0.5) * 0.1).joint(1.0 - inside)
}

fn wander(u: f32, v: f32, f: i32, seed: u32) -> (f32, f32) {
    (u + (fbm(u, v, f, f, 2, seed) - 0.5) * 0.02, (v + (fbm(u, v, f, f, 2, seed + 1) - 0.5) * 0.02).rem_euclid(1.0))
}

pub fn setts(u: f32, v: f32) -> Px {
    let (a, b) = wander(u, v, 12, 161);
    domed(u, v, &bond(a, b, 10, 16, [1.8, 1.76], 0.5, 163), 0.045, 0.36, 164)
}

pub fn mosaic(u: f32, v: f32) -> Px {
    let (a, b) = wander(u, v, 14, 171);
    domed(u, v, &bond(a, b, 24, 24, [1.6, 1.6], 0.5, 173), 0.02, 0.4, 174)
}

pub fn herringbone(u: f32, v: f32) -> Px {
    let n = 16;
    let (x, y) = (u * n as f32, v * n as f32);
    let (i, j) = (x.floor() as i32, y.floor() as i32);
    let (fx, fy) = (x - i as f32, y - j as f32);
    let (oi, oj, lx, ly, w, h) = match (i - j).rem_euclid(4) {
        0 => (i, j, fx, fy, 2.0, 1.0),
        1 => (i - 1, j, fx + 1.0, fy, 2.0, 1.0),
        2 => (i, j - 1, fx, fy + 1.0, 1.0, 2.0),
        _ => (i, j, fx, fy, 1.0, 2.0),
    };
    let (oi, oj) = (oi.rem_euclid(n), oj.rem_euclid(n));
    let k = Unit { edge: lx.min(w - lx).min(ly.min(h - ly)) * 0.1, id: hash(oi, oj, 181), id2: hash(oi, oj, 182), fx: 0.0, fy: 0.0 };
    brick_face(u, v, &k, 0.005, 0.3)
}

pub fn gravel(u: f32, v: f32) -> Px {
    let a = cells(u, v, 64, 64, 1.0, 191);
    let b = cells(u, v, 130, 130, 1.0, 192);
    let dome = if a.id > 0.35 { 1.0 - smooth(0.1, 0.52, a.near) } else { 0.0 };
    let small = 1.0 - smooth(0.1, 0.55, b.near);
    let g = fbm(u, v, 160, 160, 2, 193);
    let id = if dome > 0.12 { a.id } else { b.id };
    px(dome * 0.01 + small * 0.005, (0.62 + id * 0.5) * (0.6 + 0.4 * dome.max(small * 0.85)) * (0.9 + g * 0.2), 0.88).hue((hash((id * 999.0) as i32, 1, 194) - 0.5) * 0.14)
}

pub fn soil(u: f32, v: f32) -> Px {
    let n = fbm(u, v, 10, 10, 6, 201);
    let a = cells(u, v, 46, 46, 1.0, 202);
    let stone = if a.id > 0.9 { 1.0 - smooth(0.1, 0.4, a.near) } else { 0.0 };
    let c = 1.0 - smooth(0.2, 0.7, cells(u, v, 120, 120, 1.0, 203).near);
    px(n * 0.03 + stone * 0.008 + c * 0.004, 0.62 + n * 0.5 + stone * 0.4 + (c - 0.5) * 0.18, 0.97).hue(0.03 - stone * 0.05)
}

pub fn sand(u: f32, v: f32) -> Px {
    let n = fbm(u, v, 7, 7, 4, 211);
    let g = hash((u * 1024.0) as i32, (v * 1024.0) as i32, 212);
    let dimple = cells(u, v, 22, 22, 1.0, 213);
    px(n * 0.02 + smooth(0.0, 0.5, dimple.near) * 0.006, 0.88 + n * 0.16 + (g - 0.5) * 0.16, 0.95)
}

pub fn boards(u: f32, v: f32) -> Px {
    let x = u * 12.0;
    let i = x.floor() as i32;
    let f = x - i as f32;
    let gap = 1.0 - smooth(0.02, 0.05, f.min(1.0 - f));
    let wave = fbm(u, v, 24, 4, 3, 221 + i as u32);
    let ring = ((f * 4.0 + i as f32 * 3.7 + wave * 4.0) * TAU).sin() * 0.5 + 0.5;
    let fine = fbm(u, v, 220, 8, 3, 222);
    let knot_at = [0.3 + 0.4 * hash(i, 1, 223), hash(i, 2, 224)];
    let (kx, ky) = ((f - knot_at[0]) * 0.1, ((v - knot_at[1] + 0.5).rem_euclid(1.0) - 0.5) * 1.8);
    let knot = if hash(i, 3, 225) > 0.45 { 1.0 - smooth(0.004, 0.011, kx.hypot(ky * 0.7)) } else { 0.0 };
    px((1.0 - gap) * 0.006 + fine * 0.0012 - ring * 0.0005, (0.92 + (hash(i, 5, 226) - 0.5) * 0.22) * (0.86 + fine * 0.2 + ring * 0.07) * lerp(1.0, 0.5, knot), 0.84).hue((hash(i, 6, 227) - 0.5) * 0.07).joint(gap)
}

pub fn timber(u: f32, v: f32) -> Px {
    let wave = fbm(u, v, 5, 2, 4, 231);
    let ring = ((u * 22.0 + wave * 6.0) * TAU).sin() * 0.5 + 0.5;
    let fine = fbm(u, v, 180, 6, 3, 232);
    let check = smooth(0.74, 0.8, fbm(u, v, 60, 3, 3, 233));
    px(fine * 0.001 - check * 0.002, 0.88 + fine * 0.16 + ring * 0.08 - check * 0.3, 0.8)
}

pub fn foliage(u: f32, v: f32) -> Px {
    let a = cells(u, v, 30, 30, 1.0, 241);
    let n = fbm(u, v, 5, 5, 4, 242);
    px((1.0 - a.near) * 0.03 + n * 0.04, 0.5 + n * 0.5 + (a.id - 0.5) * 0.5, 0.8)
}

pub fn bark_ridged(u: f32, v: f32) -> Px {
    let w = (fbm(u, v, 9, 9, 4, 251) - 0.5) * 0.07;
    let a = cells(u + w, v + w, 34, 9, 1.0, 252);
    let b = cells(u + w * 1.5, v, 80, 22, 1.0, 255);
    let plate = smooth(0.0, 0.5, a.edge) * (0.6 + 0.4 * smooth(0.0, 0.45, b.edge));
    let g = fbm(u, v, 70, 30, 5, 253);
    let moss = smooth(0.58, 0.75, fbm(u, v, 5, 5, 5, 254));
    px(plate * 0.018 + g * 0.009, 0.58 + plate * 0.28 + (a.id - 0.5) * 0.12 + (g - 0.5) * 0.6, 0.95).hue(0.02 - moss * 0.09)
}

pub fn bark_smooth(u: f32, v: f32) -> Px {
    let g = fbm(u, v, 6, 12, 5, 261);
    let lent = cells(u, v, 18, 44, 1.0, 262);
    let mark = if lent.id > 0.72 { 1.0 - smooth(0.1, 0.35, lent.off[1].abs() + lent.off[0].abs() * 0.35) } else { 0.0 };
    px(g * 0.004 - mark * 0.002, 0.82 + g * 0.32 - mark * 0.22, 0.85)
}

pub fn bark_plated(u: f32, v: f32) -> Px {
    let w = (fbm(u, v, 9, 9, 4, 271) - 0.5) * 0.07;
    let a = cells(u + w, v + w, 20, 11, 1.0, 272);
    let b = cells(u + w, v - w, 54, 40, 1.0, 274);
    let plate = smooth(0.0, 0.4, a.edge) * (0.65 + 0.35 * smooth(0.0, 0.4, b.edge));
    let flake = fbm(u, v, 40, 70, 5, 273);
    px(plate * 0.016 + flake * 0.009, 0.6 + plate * 0.28 + (a.id - 0.5) * 0.16 + (b.id - 0.5) * 0.16 + (flake - 0.5) * 0.5, 0.92).hue(0.06 * plate + (a.id - 0.5) * 0.1)
}

pub fn bark_birch(u: f32, v: f32) -> Px {
    let a = cells(u, v, 7, 34, 1.0, 281);
    let line = if a.id > 0.55 { 1.0 - smooth(0.12, 0.3, a.off[1].abs() + (a.off[0].abs() - 0.35).max(0.0)) } else { 0.0 };
    let scar = cells(u, v, 3, 5, 0.9, 282);
    let dark = if scar.id > 0.5 { 1.0 - smooth(0.06, 0.26, scar.near + (fbm(u, v, 30, 30, 2, 283) - 0.5) * 0.14) } else { 0.0 };
    let g = fbm(u, v, 8, 16, 4, 284);
    px(g * 0.002 + dark * 0.004 - line * 0.001, lerp(0.9 + g * 0.16, 0.16, (line * 0.75).max(dark)), 0.75)
}

pub fn bark_plane(u: f32, v: f32) -> Px {
    let w = (fbm(u, v, 6, 6, 3, 291) - 0.5) * 0.2;
    let a = cells(u + w, v + w, 8, 9, 1.0, 292);
    let t = [0.7, 0.86, 1.0, 1.22][(a.id * 3.99) as usize];
    let e = smooth(0.0, 0.06, a.edge);
    let g = fbm(u, v, 40, 40, 2, 293);
    px(t * 0.003 + e * 0.001, t * (0.92 + g * 0.16), 0.8).hue(if a.id > 0.7 { 0.06 } else { -0.03 })
}

pub fn granite(u: f32, v: f32) -> Px {
    let a = cells(u, v, 170, 170, 1.0, 301);
    let joint = 1.0 - smooth(0.0015, 0.004, u.min(1.0 - u) * 1.8);
    let st = fbm(u, v, 4, 4, 4, 302);
    px(a.id * 0.0008 - joint * 0.004, 0.82 + st * 0.12 + (a.id - 0.5) * 0.34, 0.75).joint(joint * 0.8)
}

pub fn floorboards(u: f32, v: f32) -> Px {
    let x = u * 14.0;
    let i = x.floor() as i32;
    let f = x - i as f32;
    let y = v + hash(i, 1, 311);
    let j = y.floor();
    let end = (y - j).min(1.0 - y + j) * 1.9;
    let inside = smooth(0.0007, 0.0022, (f.min(1.0 - f) * 0.11).min(end));
    let wave = fbm(u, v, 14, 3, 3, 312);
    let ring = ((f * 5.0 + wave * 5.0) * TAU).sin() * 0.5 + 0.5;
    let fine = fbm(u, v, 260, 9, 3, 313);
    px(inside * 0.002, (0.96 + (hash(i, 1, 314) - 0.5) * 0.24) * (0.88 + fine * 0.16 + ring * 0.07), 0.42 + fine * 0.14).hue((hash(i, 2, 315) - 0.5) * 0.08).joint(1.0 - inside)
}

pub fn carpet(u: f32, v: f32) -> Px {
    let a = cells(u, v, 190, 190, 1.0, 321);
    let n = fbm(u, v, 5, 5, 3, 322);
    px((1.0 - a.near) * 0.005, 0.88 + n * 0.1 + (a.id - 0.5) * 0.18, 1.0)
}

pub fn ceramic(u: f32, v: f32) -> Px {
    let k = bond(u, v, 8, 8, [1.2, 1.2], 0.0, 331);
    let inside = smooth(0.001, 0.003, k.edge);
    let g = fbm(u, v, 8, 8, 3, 332);
    px(inside * 0.002, 0.98 + (k.id - 0.5) * 0.06 + (g - 0.5) * 0.03, lerp(0.8, 0.2, inside)).joint(1.0 - inside)
}

pub fn plain(u: f32, v: f32) -> Px {
    let n = fbm(u, v, 6, 6, 4, 341);
    let mid = fbm(u, v, 28, 28, 3, 343);
    let g = fbm(u, v, 160, 160, 2, 342);
    px(n * 0.0026 + mid * 0.0016 + g * 0.001, 0.95 + n * 0.07 + (mid - 0.5) * 0.04 + (g - 0.5) * 0.05, 0.88)
}

pub fn paint(u: f32, v: f32) -> Px {
    let brush = fbm(u, v, 8, 12, 3, 345);
    let stipple = fbm(u, v, 130, 130, 2, 346);
    let fleck = fbm(u, v, 34, 34, 2, 347);
    px(brush * 0.002 + fleck * 0.0012 + stipple * 0.0009, 0.96 + (brush - 0.5) * 0.07 + (fleck - 0.5) * 0.04 + (stipple - 0.5) * 0.05, 0.5 + (stipple - 0.5) * 0.22 + (fleck - 0.5) * 0.14)
}

pub fn galvanised(u: f32, v: f32) -> Px {
    let w = (fbm(u, v, 20, 20, 2, 351) - 0.5) * 0.03;
    let a = cells(u + w, v + w, 46, 46, 1.0, 352);
    let st = fbm(u, v, 5, 5, 4, 353);
    px(0.0, 0.84 + (a.id - 0.5) * 0.2 + st * 0.2, 0.42 + a.id * 0.2)
}

pub fn rubber(u: f32, v: f32) -> Px {
    let a = cells(u, v, 170, 170, 1.0, 361);
    let fleck = smooth(0.86, 0.9, a.id) * (1.0 - smooth(0.3, 0.5, a.near));
    px((1.0 - a.near) * 0.003, 0.9 + (a.id - 0.5) * 0.16 + fleck * 0.8, 0.95)
}

pub fn fabric(u: f32, v: f32) -> Px {
    let (x, y) = (u * 220.0, v * 220.0);
    let weave = ((x * PI).sin().abs() * (y * PI).cos().abs()).sqrt();
    let n = fbm(u, v, 6, 6, 3, 371);
    px(weave * 0.001 + n * 0.003, 0.88 + weave * 0.1 + n * 0.08, 0.95)
}

pub fn grass(c: &mut Canvas) {
    let size = c.size;
    c.fill(|u, v| {
        let n = fbm(u, v, 9, 9, 5, 381);
        px(n * 0.006, 0.45 + n * 0.22, 1.0).hue(0.12)
    });
    let mut r = Rng(1000);
    for _ in 0..70000 {
        let at = [r.f() * size[0], r.f() * size[1]];
        let patch = fbm(at[0] / size[0], at[1] / size[1], 7, 7, 3, 382);
        let k = r.within(0.75, 1.25) * (0.85 + patch * 0.3);
        let dry = if r.f() > 0.93 { 0.5 } else { 0.0 };
        let hue = r.within(-0.06, 0.08);
        let (turn, len, width, bend, base, rise) = (r.f() * TAU, r.within(0.02, 0.05), r.within(0.0022, 0.004), r.within(-0.4, 0.4), r.f() * 0.012, r.within(0.002, 0.012));
        c.blade(at, turn, len, width, bend, base, rise, [k * (1.0 + hue + dry * 0.6), k * (1.0 + dry * 0.1), k * (1.0 - hue - dry * 0.2)]);
    }
}

pub fn chips(c: &mut Canvas) {
    let size = c.size;
    c.fill(|u, v| {
        let n = fbm(u, v, 9, 9, 5, 391);
        px(n * 0.01, 0.3 + n * 0.2, 1.0)
    });
    let mut r = Rng(2000);
    for _ in 0..9000 {
        let (a, l, w) = (r.f() * TAU, r.within(0.012, 0.04), r.within(0.005, 0.013));
        let (s, cs) = a.sin_cos();
        let (tone, base, tilt, warm) = (r.within(0.6, 1.3), r.f() * 0.03, r.within(-0.3, 0.3), r.within(-0.08, 0.1));
        c.stamp([r.f() * size[0], r.f() * size[1]], l, |x, y| {
            let (p, q) = (x * cs + y * s, -x * s + y * cs);
            (p.abs() < l * 0.5 && q.abs() < w * 0.5).then(|| px(base + p * tilt + (1.0 - (q / w * 2.0).powi(2)) * 0.002, tone * (0.85 + 0.15 * hash((q * 1500.0) as i32, 1, 392)), 0.95).hue(warm))
        });
    }
}

pub fn litter(c: &mut Canvas) {
    let size = c.size;
    c.fill(|u, v| {
        let n = fbm(u, v, 9, 9, 6, 401);
        px(n * 0.012, 0.35 + n * 0.35, 1.0)
    });
    let mut r = Rng(3000);
    for _ in 0..5200 {
        let (a, l) = (r.f() * TAU, r.within(0.03, 0.075));
        let (s, cs) = a.sin_cos();
        let w = l * r.within(0.3, 0.5);
        let (tone, base, tilt, warm) = (r.within(0.55, 1.35), r.f() * 0.02, r.within(-0.25, 0.25), r.within(-0.06, 0.16));
        c.stamp([r.f() * size[0], r.f() * size[1]], l, |x, y| {
            let (p, q) = ((x * cs + y * s) / l + 0.5, -x * s + y * cs);
            if !(0.0..1.0).contains(&p) {
                return None;
            }
            let half = w * (p * PI).sin().powf(0.8);
            (q.abs() < half).then(|| {
                let vein = smooth(0.0, 0.0016, (q.abs() - 0.0004).abs());
                px(base + p * tilt * l * 0.5 + (q / w).powi(2) * 0.006, tone * (0.72 + vein * 0.12 + 0.2 * value(p * 5.0, q.abs() * 90.0, 99, 99, 402)), 0.9).hue(warm)
            })
        });
    }
    for _ in 0..260 {
        let k = r.within(0.4, 0.8);
        let (at, turn, len, bend) = ([r.f() * size[0], r.f() * size[1]], r.f() * TAU, r.within(0.06, 0.22), r.within(-0.2, 0.2));
        c.blade(at, turn, len, 0.006, bend, 0.022, 0.004, [k; 3]);
    }
}
