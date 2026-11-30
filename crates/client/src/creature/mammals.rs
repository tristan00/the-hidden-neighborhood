use bevy::prelude::*;

use super::eye::Pupil;
use super::fur::{Fleece, Guard};
use super::limb::{digits, Limb, Paw, Toe};
use super::orb::Orb;
use super::pelt::*;
use super::quad::*;
use super::sdf::Part;

const COAT: Fleece = Fleece { cover: 2.0, width: 0.0033, rough: 0.28, clump: 0.5, shade: 0.09, sag: 0.0, guard: None };
const SLEEK: Fleece = Fleece { cover: 1.4, width: 0.0038, rough: 0.16, clump: 0.25, shade: 0.06, sag: 0.0, guard: None };

pub fn spec(id: &str) -> Option<Quad> {
    let q = match id {
        "raccoon" => raccoon(),
        "red_fox" => low(fox(), 0.05),
        "brown_rat" => rat(),
        "virginia_opossum" => opossum(),
        "brushtail_possum" => brushtail(),
        "stone_marten" => low(marten(), 0.085),
        "grey_squirrel" => squirrel(),
        "striped_skunk" => skunk(),
        "european_hedgehog" => hedgehog(),
        "eurasian_badger" => badger(),
        "common_ringtail_possum" => low(ringtail(), 0.035),
        "labrador" => low(labrador(), 0.055),
        "terrier" => low(terrier(), 0.035),
        "tabby cat" => low(tabby_cat(), 0.085),
        "black cat" => low(black_cat(), 0.085),
        _ => return None,
    };
    let rump = q.torso.last().unwrap();
    let length = rump[0] + rump[3].min((rump[1] - rump[2]) * 0.5) - (q.head[1] + q.nose.at[1] - q.nose.r[2]);
    Some(q.scaled(1.0 / length))
}

fn pelt(base: u32, tip: u32) -> Pelt {
    Pelt { base: hex(base), tip: hex(tip), bare: 0.0 }
}

fn grizzle(l: &Look, base: u32, pale: u32, dark: u32, share: f32) -> Pelt {
    let pick = step(-0.12, 0.12, noise(l.p * 330.0) + share);
    Pelt { base: hex(base), tip: hex(dark).lerp(hex(pale), pick), bare: 0.0 }
}

fn guard(cover: f32, len: f32, width: f32, lift: f32) -> Option<Guard> {
    Some(Guard { cover, len, width, lift })
}

const FORE: [[f32; 2]; 10] = [[0.9, 1.15], [1.0, 1.15], [0.9, 1.02], [0.78, 0.9], [0.72, 0.82], [0.66, 0.75], [0.54, 0.6], [0.47, 0.48], [0.46, 0.34], [0.48, 0.25]];
const HIND: [[f32; 2]; 10] = [[0.85, 1.35], [0.92, 1.45], [0.86, 1.25], [0.76, 0.98], [0.7, 0.82], [0.62, 0.76], [0.48, 0.52], [0.4, 0.44], [0.41, 0.32], [0.44, 0.23]];

struct Pose {
    hip: [f32; 3],
    x: f32,
    l1: f32,
    bend: f32,
    back: f32,
    l3: f32,
    slope: f32,
}

impl Pose {
    fn limb(&self, dir: f32, paw: Paw) -> Limb {
        let [x, y, z] = self.hip;
        let knee = [y - self.l1 * self.bend.cos(), z + dir * self.l1 * self.bend.sin()];
        let ankle = [paw.r + self.l3 * self.slope.cos(), if dir > 0.0 { knee[1] + self.back } else { z + self.back }];
        let l2 = (knee[0] - ankle[0]).hypot(knee[1] - ankle[1]);
        Limb { hip: [x, y, z], stand: [self.x, ankle[1] - self.l3 * self.slope.sin()], l: [self.l1, l2, self.l3], slope: self.slope, root: [0.0; 3], r: [[0.0; 2]; 10], mass: [0.0; 6], point: 0.0, paw }
    }
}

fn arm(p: Pose, w: f32, paw: Paw) -> Limb {
    Limb { root: [-w * 0.35, w * 1.5, w * 0.6], r: FORE.map(|r| r.map(|v| v * w)), mass: [w * 0.82, w * 1.5, w * 1.15, 0.3, 0.0, w * 0.2], point: w * 0.3, ..p.limb(1.0, paw) }
}

fn haunch(p: Pose, w: f32, paw: Paw) -> Limb {
    Limb { root: [-w * 0.45, w * 0.2, 0.0], r: HIND.map(|r| r.map(|v| v * w)), mass: [w * 0.72, w * 1.75, w * 1.3, 0.4, w * 0.2, w * 0.2], point: w * if p.slope > 1.0 { 0.17 } else { 0.28 }, ..p.limb(-1.0, paw) }
}

fn low(mut q: Quad, d: f32) -> Quad {
    q.head[0] -= d;
    for s in q.neck.iter_mut().chain(&mut q.torso) {
        s[1] -= d;
        s[2] -= d;
    }
    let root = q.tail[0][1];
    q.tail.iter_mut().for_each(|t| t[1] *= 1.0 - d / root);
    q.blobs.iter_mut().filter(|b| ![HEAD, JAW].contains(&b.bone)).for_each(|b| b.p[1] -= d);
    for l in [&mut q.fore, &mut q.hind] {
        let k = 1.0 - d / l.hip[1];
        l.l = l.l.map(|v| v * k);
        l.stand[1] = l.hip[2] + (l.stand[1] - l.hip[2]) * k;
        l.hip[1] -= d;
    }
    q.drop += d;
    q
}

fn toe(x: f32, z: f32, yaw: f32, len: f32, r: f32, claw: f32) -> Toe {
    Toe { at: [x, z], yaw, len, r, claw }
}

fn raccoon() -> Quad {
    let hand = Paw {
        r: 0.0105,
        width: 0.024,
        toes: vec![toe(-0.028, -0.014, -0.62, 0.044, 0.0078, 0.011), toe(-0.016, 0.004, -0.22, 0.064, 0.0082, 0.014), toe(0.0, 0.008, 0.0, 0.07, 0.0084, 0.014), toe(0.015, 0.005, 0.2, 0.066, 0.0082, 0.014), toe(0.028, -0.008, 0.5, 0.052, 0.0078, 0.012)],
        heel: 0.016,
        web: 0.0,
        claw_col: 0x2a2522,
        pad: 0x1d1917,
        skin: Some(0x3c3530),
    };
    let sole = Paw { toes: vec![toe(-0.028, -0.012, -0.34, 0.04, 0.0086, 0.014), toe(-0.014, 0.004, -0.12, 0.052, 0.009, 0.016), toe(0.0, 0.008, 0.0, 0.056, 0.0092, 0.016), toe(0.014, 0.004, 0.12, 0.052, 0.009, 0.016), toe(0.028, -0.01, 0.34, 0.042, 0.0086, 0.014)], heel: 0.026, ..hand.clone() };
    Quad {
        head: [0.375, -0.285],
        tilt: -0.14,
        neck: vec![[-0.262, 0.44, 0.318, 0.074], [-0.225, 0.448, 0.272, 0.086], [-0.17, 0.45, 0.205, 0.104]],
        torso: vec![[-0.17, 0.45, 0.205, 0.104], [-0.08, 0.458, 0.165, 0.132], [0.05, 0.488, 0.148, 0.15], [0.17, 0.515, 0.152, 0.155], [0.27, 0.505, 0.172, 0.142], [0.35, 0.452, 0.205, 0.118], [0.4, 0.385, 0.265, 0.07]],
        skull: vec![[-0.17, -0.008, -0.042, 0.018], [-0.145, 0.005, -0.05, 0.029], [-0.115, 0.018, -0.055, 0.041], [-0.092, 0.046, -0.058, 0.062], [-0.06, 0.07, -0.062, 0.088], [-0.02, 0.083, -0.064, 0.104], [0.025, 0.077, -0.06, 0.1], [0.06, 0.058, -0.052, 0.08]],
        jaw: vec![[-0.148, -0.05, -0.066, 0.015], [-0.1, -0.052, -0.075, 0.029], [-0.03, -0.042, -0.07, 0.05]],
        blobs: vec![lump(Part::Head, HEAD, [0.076, -0.022, -0.02], [0.04, 0.046, 0.05], 0.03).fur(0.032, 0.4), lump(Part::Head, HEAD, [0.019, -0.034, -0.14], [0.019, 0.017, 0.028], 0.014)],
        eye: Orb { at: [0.05, 0.022, -0.075], yaw: 0.66, pitch: 0.1, r: 0.0135, wide: 1.1, open: 0.7, slant: 0.22, sink: 0.8, iris: 0x2a1a10, pupil: Pupil::Round(0.5), rim: 0x2e241d },
        nose: Nose { at: [-0.022, -0.177], r: [0.0165, 0.0125, 0.0125], col: 0x2b2624, nostril: 1.0 },
        mouth: Mouth { front: [-0.05, -0.166], corner: [0.042, -0.052, -0.09], dip: 0.002, w: 0.0016, col: 0x1a1412 },
        ear: Ear {
            base: [0.076, 0.06, 0.012],
            path: vec![[0.0, -0.016, 0.0], [0.007, 0.012, 0.0], [0.012, 0.03, 0.002], [0.014, 0.045, 0.004]],
            wide: vec![0.026, 0.029, 0.025, 0.014],
            thick: 0.013,
            face: [0.35, 0.1, -1.0],
            hollow: 0.76,
            outer: [0x2b2725, 0x4a443d],
            inner: 0x54473f,
            rim: 0xd3ccbe,
            hair: Some(0xcfc7b8),
            fur: [0.014, 0.01],
            k: 0.014,
        },
        whiskers: Whiskers { at: [0.03, -0.03, -0.14], span: [0.018, 0.026], len: 0.095, col: 0xd9d4ca },
        fore: arm(Pose { hip: [0.086, 0.3, -0.165], x: 0.078, l1: 0.14, bend: 0.7, back: 0.0, l3: 0.052, slope: 1.0 }, 0.05, hand),
        hind: haunch(Pose { hip: [0.096, 0.3, 0.2], x: 0.108, l1: 0.145, bend: 0.75, back: 0.085, l3: 0.1, slope: 1.5 }, 0.06, sole),
        tail: vec![[0.0, 0.4, 0.36, 0.046], [0.0, 0.375, 0.44, 0.052], [0.0, 0.32, 0.53, 0.056], [0.0, 0.265, 0.62, 0.058], [0.0, 0.225, 0.71, 0.054], [0.0, 0.21, 0.79, 0.044], [0.0, 0.213, 0.85, 0.022]],
        tail_flat: 1.0,
        wag: 0.6,
        fur: FurMap { nose: 0.007, head: 0.026, neck: 0.04, body: 0.048, thigh: 0.036, foot: 0.012, tail: [0.044, 0.05], lift: 0.28, tail_lift: 0.45 },
        blend: 0.024,
        fleece: Fleece { guard: guard(0.28, 1.35, 1.1, 0.08), ..COAT },
        spines: None,
        head_scale: 1.0,
        unit: 1.0,
        drop: 0.0,
        coat: |l| {
            let (x, y, z) = (l.h.x.abs(), l.h.y + l.rough(55.0, 0.004), l.h.z + l.rough(47.0, 0.004));
            let up = l.up + l.rough(13.0, 0.18);
            let mut c = grizzle(l, 0x5a5044, 0xa89b85, 0x4a4138, 0.3).mix(grizzle(l, 0x3c352e, 0x94897a, 0x241f1b, 0.1), step(0.1, 0.7, up));
            c = c.mix(grizzle(l, 0x2e2824, 0x746a5f, 0x1c1816, 0.0), step(0.8, 0.98, up) * 0.8);
            c = c.mix(pelt(0x857a69, 0xb9ac95), step(-0.35, -0.85, up));
            c = c.mix(grizzle(l, 0x4c443c, 0x8a7f70, 0x2a2420, 0.1), l.leg(0.45, 0.9));
            c = c.mix(pelt(0x463e37, 0x6a6057), l.is(Part::Foot));
            let t = l.at(Part::Tail) + l.rough(60.0, 0.005);
            let ring = (t.powf(0.9) * 6.4 + 0.3).fract();
            let dark = band(0.48, 0.92, 0.1, ring).max(step(0.9, 0.95, t)) * step(0.08, 0.14, t);
            let tail = grizzle(l, 0x8f8470, 0xc0b49c, 0x8a7d68, 0.3).mix(pelt(0x191513, 0x241e1a), dark);
            c = c.mix(tail, step(0.15, 0.5, l.is(Part::Tail)));
            let f = l.face();
            if f > 0.0 {
                let pale = pelt(0xcfc8ba, 0xeeeae0);
                let mut h = grizzle(l, 0x4a423a, 0x9c917f, 0x241f1b, 0.1);
                h = h.mix(pale, step(0.0, -0.03, y) * step(-0.02, -0.07, z));
                h = h.mix(pale, step(-0.1, -0.12, z));
                h = h.mix(pale, step(-0.035, -0.055, y) * step(0.02, -0.02, z));
                let (fuzz, t) = (l.rough(130.0, 0.2), step(-0.08, 0.02, z));
                let (mid, half) = if z < -0.08 {
                    let t = step(-0.12, -0.08, z);
                    (0.006 + 0.016 * t, 0.012 + 0.016 * t)
                } else {
                    (0.022 - 0.07 * (z + 0.08) / 0.1, 0.028 - 0.02 * t * t)
                };
                let off = (y - mid).abs() / half + fuzz + step(-0.112, -0.128, z) * 2.0 + step(-0.02, 0.015, z) * 1.6;
                h = h.mix(pale, step(1.9, 1.2, off) * step(0.0, -0.03, z) * step(0.012, 0.024, x));
                let join = step(0.06, 0.038, x + l.rough(110.0, 0.004)) * band(-0.108, -0.078, 0.008, z) * step(0.004, 0.018, y) * step(0.054, 0.042, y);
                h = h.mix(pelt(0x110e0c, 0x211b17), step(1.2, 0.8, off).max(join));
                h = h.mix(pelt(0x3a332d, 0x4f463e), oval(Vec2::new(z + 0.13, y + 0.004), Vec2::ZERO, Vec2::new(0.03, 0.012), 0.6) * step(0.012, 0.02, x) * 0.55);
                h = h.mix(pelt(0x1b1715, 0x2c2622), (1.0 - step(0.005, 0.012, x + l.rough(110.0, 0.002))) * step(0.0, 0.012, y + 0.02 + (z + 0.12).max(-0.02) * 0.2) * band(-0.2, 0.02, 0.03, z));
                c = c.mix(h, f);
            }
            c
        },
    }
}

fn fox() -> Quad {
    let paw = Paw { r: 0.0098, width: 0.0122, toes: digits(4, 0.0136, 0.07, 0.044, 0.0074, 0.009), heel: 0.0, web: 0.55, claw_col: 0x2a2420, pad: 0x1a1614, skin: None };
    Quad {
        head: [0.55, -0.285],
        tilt: -0.1,
        neck: vec![[-0.268, 0.602, 0.492, 0.062], [-0.235, 0.588, 0.43, 0.078], [-0.185, 0.556, 0.36, 0.084]],
        torso: vec![[-0.185, 0.556, 0.36, 0.084], [-0.1, 0.556, 0.308, 0.092], [0.02, 0.56, 0.315, 0.092], [0.13, 0.56, 0.35, 0.084], [0.24, 0.546, 0.385, 0.08], [0.33, 0.5, 0.4, 0.058]],
        skull: vec![[-0.198, -0.02, -0.044, 0.0125], [-0.17, -0.01, -0.047, 0.0185], [-0.13, 0.003, -0.047, 0.026], [-0.1, 0.018, -0.05, 0.037], [-0.072, 0.04, -0.052, 0.053], [-0.035, 0.051, -0.052, 0.066], [0.005, 0.051, -0.05, 0.068], [0.04, 0.04, -0.045, 0.054]],
        jaw: vec![[-0.172, -0.048, -0.058, 0.0085], [-0.11, -0.048, -0.064, 0.017], [-0.04, -0.036, -0.058, 0.042]],
        blobs: vec![
            lump(Part::Head, HEAD, [0.054, -0.018, -0.008], [0.03, 0.036, 0.048], 0.03).fur(0.042, 0.35),
            lump(Part::Head, HEAD, [0.012, -0.032, -0.165], [0.012, 0.012, 0.03], 0.01),
            lump(Part::Torso, CHEST, [0.0, 0.42, -0.175], [0.054, 0.085, 0.05], 0.08).fur(0.055, 0.22),
        ],
        eye: Orb { at: [0.034, 0.018, -0.086], yaw: 0.52, pitch: 0.1, r: 0.0125, wide: 1.15, open: 0.6, slant: 0.34, sink: 0.82, iris: 0x9a6224, pupil: Pupil::Slit, rim: 0x14100e },
        nose: Nose { at: [-0.026, -0.206], r: [0.0135, 0.0108, 0.0115], col: 0x282322, nostril: 1.0 },
        mouth: Mouth { front: [-0.045, -0.2], corner: [0.034, -0.044, -0.105], dip: 0.001, w: 0.0014, col: 0x151110 },
        ear: Ear {
            base: [0.042, 0.04, 0.002],
            path: vec![[0.0, -0.018, 0.0], [0.008, 0.022, 0.0], [0.016, 0.05, 0.002], [0.023, 0.075, 0.006]],
            wide: vec![0.029, 0.033, 0.024, 0.007],
            thick: 0.013,
            face: [0.62, 0.0, -1.0],
            hollow: 0.8,
            outer: [0x6b3a1c, 0x15110f],
            inner: 0x8a7058,
            rim: 0xc9b69c,
            hair: Some(0xe8dcc6),
            fur: [0.012, 0.007],
            k: 0.014,
        },
        whiskers: Whiskers { at: [0.018, -0.03, -0.17], span: [0.014, 0.03], len: 0.075, col: 0x2a2420 },
        fore: arm(Pose { hip: [0.064, 0.385, -0.215], x: 0.056, l1: 0.14, bend: 0.68, back: 0.0, l3: 0.086, slope: 0.12 }, 0.036, paw.clone()),
        hind: haunch(Pose { hip: [0.068, 0.425, 0.242], x: 0.058, l1: 0.16, bend: 0.48, back: 0.052, l3: 0.135, slope: 0.1 }, 0.044, paw),
        tail: vec![[0.0, 0.48, 0.3, 0.03], [0.0, 0.455, 0.38, 0.03], [0.0, 0.395, 0.47, 0.038], [0.0, 0.31, 0.57, 0.052], [0.0, 0.23, 0.69, 0.06], [0.0, 0.18, 0.81, 0.046], [0.0, 0.17, 0.91, 0.01]],
        tail_flat: 1.0,
        wag: 0.6,
        fur: FurMap { nose: 0.006, head: 0.02, neck: 0.06, body: 0.042, thigh: 0.034, foot: 0.0045, tail: [0.045, 0.068], lift: 0.22, tail_lift: 0.35 },
        blend: 0.02,
        fleece: Fleece { guard: guard(0.2, 1.3, 1.1, 0.06), ..COAT },
        spines: None,
        head_scale: 1.0,
        unit: 1.0,
        drop: 0.0,
        coat: |l| {
            let (x, y, z) = (l.h.x.abs(), l.h.y + l.rough(60.0, 0.003), l.h.z + l.rough(50.0, 0.003));
            let up = l.up + l.rough(16.0, 0.16);
            let mut c = grizzle(l, 0x80492a, 0xb27a4a, 0x9c5f32, 0.2);
            c = c.mix(grizzle(l, 0x7a4426, 0xa96a3a, 0x5c3018, 0.1), step(-0.1, 0.6, up));
            c = c.mix(grizzle(l, 0x5e3018, 0x9a5a30, 0x3a2012, -0.1), step(0.7, 0.98, up) * 0.8);
            let belly = step(-0.35, -0.8, up) * (1.0 - l.is(Part::Leg));
            c = c.mix(grizzle(l, 0x9a9084, 0xd9d1c3, 0xb0a596, 0.4), belly);
            let throat = step(-0.17, -0.215, l.p.z + l.rough(40.0, 0.012)) * step(0.5, 0.44, l.p.y + l.rough(30.0, 0.02)) * step(0.085, 0.04, l.p.x.abs() + l.rough(35.0, 0.012));
            c = c.mix(pelt(0xaaa194, 0xe4ddd0), throat * (1.0 - l.is(Part::Leg)));
            let front = step(0.1, 0.6, -l.s.n.z + l.rough(40.0, 0.2));
            let hind = step(0.05, 0.12, l.p.z);
            let sock = (l.leg(0.6, 0.78) * (1.0 - hind)).max(l.leg(0.5, 0.75) * front * hind).max(l.leg(0.8, 0.92)).max(l.is(Part::Foot));
            c = c.mix(pelt(0x1a1411, 0x2e251f), sock.min(1.0) * 0.95);
            c = c.mix(pelt(0x1a1512, 0x2e2721), l.is(Part::Foot));
            let t = l.at(Part::Tail) + l.rough(50.0, 0.02);
            let mut tail = grizzle(l, 0x7a4c2e, 0xa8784e, 0x3a2820, 0.1);
            tail = tail.mix(pelt(0x2a1c15, 0x40291c), oval(Vec2::new(t, l.up), Vec2::new(0.2, 1.0), Vec2::new(0.06, 0.4), 0.5) * 0.8);
            tail = tail.mix(pelt(0xd0c9bc, 0xf0ebe2), step(0.7, 0.8, t + l.rough(60.0, 0.04)));
            c = c.mix(tail, step(0.2, 0.6, l.is(Part::Tail)));
            let f = l.face();
            if f > 0.0 {
                let mut h = grizzle(l, 0x8a4c26, 0xbf7a44, 0x6b3a1c, 0.2);
                let cheek = step(0.004, -0.014, y + 0.02 + (z + 0.11) * 0.3 - x * 0.12);
                h = h.mix(pelt(0xc3bcb0, 0xece6db), cheek);
                let tear = oval(Vec2::new(z + 0.122 , y - 0.004 + (z + 0.122) * -0.22), Vec2::ZERO, Vec2::new(0.034, 0.0065), 0.5) * step(0.006, 0.014, x);
                h = h.mix(pelt(0x2a1b13, 0x3d281b), tear * 0.9);
                h = h.mix(pelt(0x7a4222, 0x94562c), step(0.012, 0.004, x) * step(-0.09, -0.14, z) * step(-0.03, -0.015, y) * 0.5);
                c = c.mix(h, f);
            }
            c
        },
    }
}

fn rat() -> Quad {
    let hand = Paw { r: 0.0062, width: 0.011, toes: vec![toe(-0.013, -0.004, -0.42, 0.026, 0.0052, 0.007), toe(-0.0045, 0.003, -0.1, 0.034, 0.0054, 0.007), toe(0.0045, 0.003, 0.1, 0.034, 0.0054, 0.007), toe(0.013, -0.005, 0.45, 0.025, 0.0052, 0.007)], heel: 0.009, web: 0.0, claw_col: 0xb7a89c, pad: 0xb08e82, skin: Some(0xb0968a) };
    let sole = Paw {
        r: 0.007,
        width: 0.014,
        toes: vec![toe(-0.016, -0.012, -0.5, 0.026, 0.0056, 0.007), toe(-0.0085, 0.004, -0.12, 0.05, 0.006, 0.008), toe(0.0, 0.006, 0.0, 0.054, 0.006, 0.008), toe(0.0085, 0.004, 0.12, 0.05, 0.006, 0.008), toe(0.016, -0.014, 0.55, 0.024, 0.0056, 0.007)],
        heel: 0.014,
        ..hand.clone()
    };
    Quad {
        head: [0.2, -0.225],
        tilt: -0.1,
        neck: vec![[-0.215, 0.272, 0.13, 0.08], [-0.18, 0.285, 0.112, 0.088], [-0.12, 0.3, 0.095, 0.097]],
        torso: vec![[-0.12, 0.3, 0.095, 0.097], [0.0, 0.325, 0.082, 0.118], [0.13, 0.345, 0.076, 0.134], [0.25, 0.33, 0.08, 0.13], [0.34, 0.28, 0.1, 0.1], [0.39, 0.225, 0.115, 0.06]],
        skull: vec![[-0.19, 0.002, -0.044, 0.0155], [-0.172, 0.015, -0.054, 0.0255], [-0.135, 0.031, -0.064, 0.039], [-0.09, 0.044, -0.065, 0.054], [-0.04, 0.058, -0.067, 0.067], [0.01, 0.064, -0.066, 0.075], [0.035, 0.06, -0.06, 0.076]],
        jaw: vec![[-0.16, -0.058, -0.07, 0.011], [-0.11, -0.06, -0.08, 0.024], [-0.04, -0.05, -0.074, 0.046]],
        blobs: vec![lump(Part::Head, HEAD, [0.0145, -0.028, -0.18], [0.015, 0.017, 0.022], 0.014), lump(Part::Head, HEAD, [0.045, -0.02, -0.08], [0.032, 0.036, 0.05], 0.03).fur(0.018, 0.2)],
        eye: Orb { at: [0.044, 0.026, -0.1], yaw: 1.05, pitch: 0.28, r: 0.0125, wide: 1.0, open: 0.92, slant: -0.12, sink: 0.52, iris: 0x120b08, pupil: Pupil::Round(0.8), rim: 0x241a15 },
        nose: Nose { at: [-0.016, -0.194], r: [0.0088, 0.0078, 0.0075], col: 0x7c5f57, nostril: 1.1 },
        mouth: Mouth { front: [-0.046, -0.192], corner: [0.018, -0.056, -0.155], dip: 0.0, w: 0.0013, col: 0x5c3f38 },
        ear: Ear {
            base: [0.056, 0.046, 0.006],
            path: vec![[0.0, -0.012, 0.0], [0.01, 0.012, 0.006], [0.018, 0.03, 0.012], [0.022, 0.044, 0.016]],
            wide: vec![0.016, 0.026, 0.026, 0.013],
            thick: 0.0085,
            face: [0.8, 0.1, -0.75],
            hollow: 0.82,
            outer: [0x7a665a, 0x8a7468],
            inner: 0x8f7268,
            rim: 0x8a7266,
            hair: None,
            fur: [0.005, 0.003],
            k: 0.008,
        },
        whiskers: Whiskers { at: [0.026, -0.028, -0.172], span: [0.022, 0.026], len: 0.15, col: 0x4a423c },
        fore: arm(Pose { hip: [0.066, 0.16, -0.115], x: 0.06, l1: 0.07, bend: 0.75, back: 0.0, l3: 0.036, slope: 0.95 }, 0.033, hand),
        hind: haunch(Pose { hip: [0.084, 0.18, 0.21], x: 0.086, l1: 0.1, bend: 0.95, back: 0.06, l3: 0.125, slope: 1.52 }, 0.054, sole),
        tail: vec![[0.0, 0.17, 0.35, 0.055], [0.0, 0.12, 0.43, 0.034], [0.0, 0.07, 0.54, 0.024], [0.015, 0.034, 0.7, 0.018], [-0.02, 0.018, 0.88, 0.014], [0.015, 0.014, 1.05, 0.0105], [0.03, 0.012, 1.2, 0.0035]],
        tail_flat: 1.0,
        wag: 0.25,
        fur: FurMap { nose: 0.008, head: 0.022, neck: 0.03, body: 0.036, thigh: 0.026, foot: 0.006, tail: [0.026, 0.004], lift: 0.22, tail_lift: 0.06 },
        blend: 0.022,
        fleece: Fleece { guard: guard(0.22, 1.5, 0.9, 0.06), width: 0.0026, ..COAT },
        spines: None,
        head_scale: 1.0,
        unit: 1.0,
        drop: 0.0,
        coat: |l| {
            let up = l.up + l.rough(18.0, 0.12);
            let mut c = grizzle(l, 0x52443a, 0x88725a, 0x4a3d32, 0.2).mix(grizzle(l, 0x40352c, 0x766250, 0x2e2620, 0.05), step(0.2, 0.9, up));
            c = c.mix(pelt(0x8a8076, 0xb0a698), step(-0.3, -0.75, up));
            c = c.mix(grizzle(l, 0x6a5b4e, 0x9c8976, 0x5e5044, 0.2), l.leg(0.2, 0.7));
            c = c.mix(pelt(0x8a786c, 0xb5a497), l.leg(0.72, 0.9).max(l.is(Part::Foot)));
            let t = l.at(Part::Tail);
            let scale = 0.9 + 0.1 * (t * 300.0).sin();
            let bald = Pelt::skin(hex(0x4c403a).lerp(hex(0x94796e), step(0.2, -0.5, l.up)) * scale);
            c = c.mix(bald, step(0.3, 0.6, l.is(Part::Tail)) * step(0.06, 0.18, t + l.rough(60.0, 0.03)));
            let f = l.face();
            if f > 0.0 {
                let mut h = grizzle(l, 0x50433a, 0x806a56, 0x463a30, 0.1);
                h = h.mix(pelt(0x8a8076, 0xaaa092), step(-0.026, -0.05, l.h.y + l.rough(60.0, 0.005)));
                h = h.mix(pelt(0x6a594c, 0x8a7766), step(-0.15, -0.19, l.h.z) * 0.6);
                c = c.mix(h, f);
            }
            c
        },
    }
}

fn opossum() -> Quad {
    let hand = Paw { r: 0.0085, width: 0.018, toes: (0..5).map(|i| { let u = i as f32 / 2.0 - 1.0; toe(u * 0.022, -u * u * 0.008, u * 0.85, 0.05 - 0.008 * u * u, 0.0066, 0.011) }).collect(), heel: 0.012, web: 0.0, claw_col: 0xc9bfb2, pad: 0xa27c76, skin: Some(0xa5837c) };
    let sole = Paw { toes: vec![toe(-0.02, -0.03, -1.55, 0.042, 0.0084, 0.0), toe(-0.012, 0.004, -0.2, 0.046, 0.0068, 0.011), toe(0.0, 0.008, 0.0, 0.05, 0.0068, 0.011), toe(0.011, 0.005, 0.2, 0.048, 0.0068, 0.011), toe(0.022, -0.004, 0.42, 0.042, 0.0066, 0.01)], heel: 0.02, ..hand.clone() };
    Quad {
        head: [0.285, -0.27],
        tilt: -0.08,
        neck: vec![[-0.25, 0.352, 0.22, 0.076], [-0.21, 0.358, 0.19, 0.09], [-0.16, 0.372, 0.155, 0.108]],
        torso: vec![[-0.16, 0.372, 0.155, 0.108], [-0.04, 0.39, 0.125, 0.134], [0.1, 0.41, 0.112, 0.15], [0.24, 0.402, 0.118, 0.145], [0.34, 0.345, 0.15, 0.105], [0.39, 0.29, 0.18, 0.06]],
        skull: vec![[-0.234, -0.03, -0.052, 0.0115], [-0.205, -0.018, -0.056, 0.02], [-0.16, -0.002, -0.056, 0.03], [-0.11, 0.022, -0.056, 0.045], [-0.06, 0.044, -0.056, 0.061], [-0.01, 0.062, -0.056, 0.072], [0.035, 0.06, -0.058, 0.072]],
        jaw: vec![[-0.196, -0.054, -0.066, 0.0095], [-0.13, -0.054, -0.072, 0.021], [-0.05, -0.042, -0.068, 0.044]],
        blobs: vec![lump(Part::Head, HEAD, [0.052, -0.018, -0.02], [0.034, 0.042, 0.05], 0.03).fur(0.04, 0.3), lump(Part::Head, HEAD, [0.012, -0.038, -0.2], [0.012, 0.011, 0.03], 0.012)],
        eye: Orb { at: [0.038, 0.018, -0.1], yaw: 0.85, pitch: 0.25, r: 0.0118, wide: 1.05, open: 0.84, slant: 0.12, sink: 0.62, iris: 0x0d0907, pupil: Pupil::Round(0.8), rim: 0x15100e },
        nose: Nose { at: [-0.036, -0.24], r: [0.0128, 0.0104, 0.0108], col: 0x80635c, nostril: 1.1 },
        mouth: Mouth { front: [-0.054, -0.226], corner: [0.046, -0.044, -0.09], dip: 0.006, w: 0.0013, col: 0x2c201e },
        ear: Ear {
            base: [0.054, 0.04, 0.016],
            path: vec![[0.0, -0.012, 0.0], [0.013, 0.014, 0.002], [0.022, 0.034, 0.004], [0.026, 0.05, 0.006]],
            wide: vec![0.016, 0.028, 0.029, 0.016],
            thick: 0.0085,
            face: [0.5, 0.0, -1.0],
            hollow: 0.82,
            outer: [0x15110f, 0x2a2220],
            inner: 0x241d1b,
            rim: 0x8a706a,
            hair: None,
            fur: [0.004, 0.0],
            k: 0.008,
        },
        whiskers: Whiskers { at: [0.02, -0.036, -0.2], span: [0.014, 0.04], len: 0.085, col: 0x3a3230 },
        fore: arm(Pose { hip: [0.082, 0.24, -0.155], x: 0.078, l1: 0.11, bend: 0.7, back: 0.0, l3: 0.045, slope: 1.0 }, 0.042, hand),
        hind: haunch(Pose { hip: [0.094, 0.24, 0.2], x: 0.09, l1: 0.125, bend: 0.8, back: 0.075, l3: 0.085, slope: 1.5 }, 0.054, sole),
        tail: vec![[0.0, 0.25, 0.34, 0.062], [0.0, 0.205, 0.43, 0.044], [0.0, 0.14, 0.55, 0.032], [0.02, 0.085, 0.69, 0.025], [0.05, 0.05, 0.83, 0.019], [0.08, 0.045, 0.95, 0.013], [0.07, 0.07, 1.03, 0.006]],
        tail_flat: 1.0,
        wag: 0.25,
        fur: FurMap { nose: 0.007, head: 0.026, neck: 0.044, body: 0.05, thigh: 0.034, foot: 0.01, tail: [0.045, 0.0], lift: 0.22, tail_lift: 0.1 },
        blend: 0.024,
        fleece: Fleece { cover: 2.1, width: 0.003, rough: 0.45, clump: 0.7, shade: 0.08, sag: 0.0, guard: guard(0.34, 1.75, 1.2, 0.1) },
        spines: None,
        head_scale: 1.0,
        unit: 1.0,
        drop: 0.0,
        coat: |l| {
            let up = l.up + l.rough(14.0, 0.14);
            let mut c = pelt(0xa8a196, 0x57514b).mix(pelt(0x8a847a, 0x46413c), step(0.2, 0.9, up));
            let pale = step(0.05, 0.3, noise(l.p * 300.0));
            c.tip = c.tip.lerp(hex(0xcfc8bb), pale * 0.55);
            c = c.mix(pelt(0xb5ad9f, 0xd2cabb), step(-0.3, -0.8, up));
            c = c.mix(pelt(0x221c1a, 0x38302c), l.leg(0.3, 0.66));
            c = c.mix(pelt(0x2a2321, 0x332b28), l.is(Part::Foot));
            let t = l.at(Part::Tail) + l.rough(40.0, 0.02);
            let scale = 0.92 + 0.08 * (l.at(Part::Tail) * 260.0).sin();
            let naked = Pelt::skin(hex(0x29221f).lerp(hex(0xa88e84), step(0.27, 0.4, t + l.rough(90.0, 0.05))) * scale);
            c = c.mix(naked, step(0.3, 0.6, l.is(Part::Tail)) * step(0.08, 0.17, t));
            let f = l.face();
            if f > 0.0 {
                let (x, y, z) = (l.h.x.abs(), l.h.y + l.rough(60.0, 0.004), l.h.z + l.rough(60.0, 0.004));
                let mut h = pelt(0xbdb6a9, 0xe8e2d7);
                let crown = step(0.05, 0.0, x - 0.006 - (z + 0.14).max(0.0) * 0.32) * step(0.004, 0.02, y - (z + 0.1).min(0.0) * -0.2) * step(-0.14, -0.06, z);
                h = h.mix(pelt(0x4c4641, 0x6e665e), crown * 0.75);
                let patch = oval(Vec2::new(z + 0.112, y - 0.01 - (z + 0.1) * 0.25), Vec2::ZERO, Vec2::new(0.036, 0.015), 0.5) * step(0.014, 0.024, x);
                h = h.mix(pelt(0x2e2825, 0x463e39), patch * 0.85);
                c = c.mix(h, f);
            }
            c
        },
    }
}

fn brushtail() -> Quad {
    let hand = Paw { r: 0.0095, width: 0.021, toes: vec![toe(-0.024, -0.016, -0.95, 0.04, 0.0082, 0.018), toe(-0.016, -0.004, -0.55, 0.046, 0.0084, 0.019), toe(0.004, 0.006, 0.12, 0.052, 0.0086, 0.02), toe(0.015, 0.003, 0.3, 0.05, 0.0084, 0.019), toe(0.026, -0.008, 0.55, 0.044, 0.0082, 0.018)], heel: 0.014, web: 0.0, claw_col: 0x2c2522, pad: 0x7a5c56, skin: Some(0x6a5a52) };
    let sole = Paw { toes: vec![toe(-0.02, -0.04, -1.5, 0.042, 0.0105, 0.0), toe(-0.012, 0.002, -0.16, 0.036, 0.0062, 0.012), toe(-0.003, 0.003, -0.13, 0.037, 0.0062, 0.012), toe(0.01, 0.007, 0.08, 0.054, 0.009, 0.02), toe(0.024, -0.002, 0.3, 0.046, 0.0084, 0.018)], heel: 0.02, ..hand.clone() };
    Quad {
        head: [0.315, -0.255],
        tilt: -0.06,
        neck: vec![[-0.235, 0.382, 0.252, 0.074], [-0.2, 0.388, 0.222, 0.088], [-0.15, 0.4, 0.185, 0.104]],
        torso: vec![[-0.15, 0.4, 0.185, 0.104], [-0.04, 0.415, 0.15, 0.126], [0.09, 0.44, 0.135, 0.144], [0.22, 0.445, 0.135, 0.146], [0.32, 0.395, 0.165, 0.115], [0.375, 0.335, 0.2, 0.07]],
        skull: vec![[-0.156, -0.018, -0.05, 0.018], [-0.134, -0.001, -0.056, 0.029], [-0.104, 0.02, -0.058, 0.043], [-0.074, 0.044, -0.058, 0.06], [-0.042, 0.06, -0.058, 0.077], [0.0, 0.07, -0.058, 0.085], [0.036, 0.062, -0.055, 0.076]],
        jaw: vec![[-0.146, -0.05, -0.066, 0.012], [-0.085, -0.053, -0.073, 0.023], [-0.03, -0.044, -0.068, 0.048]],
        blobs: vec![lump(Part::Head, HEAD, [0.058, -0.018, -0.015], [0.036, 0.042, 0.048], 0.03).fur(0.034, 0.3), lump(Part::Head, HEAD, [0.0165, -0.033, -0.134], [0.0185, 0.017, 0.024], 0.012)],
        eye: Orb { at: [0.041, 0.02, -0.072], yaw: 0.66, pitch: 0.22, r: 0.0126, wide: 1.06, open: 0.84, slant: 0.16, sink: 0.72, iris: 0x2a180e, pupil: Pupil::Slit, rim: 0x18110e },
        nose: Nose { at: [-0.03, -0.162], r: [0.0128, 0.0102, 0.0105], col: 0x7c5f58, nostril: 1.0 },
        mouth: Mouth { front: [-0.052, -0.154], corner: [0.022, -0.046, -0.106], dip: 0.002, w: 0.0009, col: 0x2e211f },
        ear: Ear {
            base: [0.054, 0.056, 0.012],
            path: vec![[0.0, -0.018, 0.0], [0.016, 0.016, 0.002], [0.031, 0.042, 0.004], [0.042, 0.064, 0.008]],
            wide: vec![0.025, 0.032, 0.029, 0.013],
            thick: 0.011,
            face: [0.5, 0.0, -1.0],
            hollow: 0.8,
            outer: [0x5c564f, 0x6e675f],
            inner: 0x9a7d72,
            rim: 0x8f8378,
            hair: None,
            fur: [0.01, 0.006],
            k: 0.012,
        },
        whiskers: Whiskers { at: [0.024, -0.03, -0.134], span: [0.018, 0.024], len: 0.1, col: 0x2c2624 },
        fore: arm(Pose { hip: [0.082, 0.26, -0.15], x: 0.076, l1: 0.118, bend: 0.7, back: 0.0, l3: 0.05, slope: 0.95 }, 0.043, hand),
        hind: haunch(Pose { hip: [0.096, 0.265, 0.185], x: 0.09, l1: 0.135, bend: 0.8, back: 0.07, l3: 0.085, slope: 1.5 }, 0.06, sole),
        tail: vec![[0.0, 0.31, 0.32, 0.066], [0.0, 0.27, 0.42, 0.054], [0.0, 0.21, 0.53, 0.05], [0.0, 0.155, 0.66, 0.051], [0.0, 0.12, 0.79, 0.048], [0.0, 0.112, 0.9, 0.038], [0.0, 0.12, 0.97, 0.016]],
        tail_flat: 1.0,
        wag: 0.6,
        fur: FurMap { nose: 0.007, head: 0.022, neck: 0.036, body: 0.044, thigh: 0.034, foot: 0.01, tail: [0.045, 0.062], lift: 0.28, tail_lift: 0.42 },
        blend: 0.024,
        fleece: Fleece { clump: 0.6, guard: guard(0.22, 1.3, 1.0, 0.06), ..COAT },
        spines: None,
        head_scale: 1.0,
        unit: 1.0,
        drop: 0.0,
        coat: |l| {
            let up = l.up + l.rough(16.0, 0.14);
            let mut c = grizzle(l, 0x645d55, 0xa0978c, 0x5a524a, 0.25).mix(grizzle(l, 0x524b44, 0x928980, 0x46403a, 0.1), step(0.2, 0.9, up));
            let shoulder = oval(Vec2::new(l.p.z + 0.1, l.p.y - 0.3), Vec2::ZERO, Vec2::new(0.16, 0.14), 0.7) * step(-0.2, 0.4, up);
            c = c.mix(grizzle(l, 0x6a4e38, 0xa4805e, 0x4a3626, 0.1), shoulder * 0.45);
            c = c.mix(pelt(0xa8947a, 0xd8c6aa), step(-0.5, -0.95, up + l.rough(20.0, 0.1)) * (1.0 - l.leg(0.3, 0.5)));
            c = c.mix(grizzle(l, 0x5a5149, 0x7a7067, 0x544c45, 0.0), l.leg(0.3, 0.85).max(l.is(Part::Foot)));
            let gland = step(0.028, 0.0, l.p.x.abs() + l.rough(50.0, 0.01)) * step(-0.11, -0.18, l.p.z) * band(0.18, 0.26, 0.07, l.p.y + l.rough(30.0, 0.02));
            c = c.mix(pelt(0x7c5436, 0xa37750), gland * 0.6);
            let t = l.at(Part::Tail) + l.rough(30.0, 0.03);
            let mut tail = pelt(0x1c1714, 0x2e2723).mix(pelt(0x241e1b, 0x3a322d), step(0.3, 0.9, up));
            tail = tail.mix(Pelt::skin(hex(0x6b5750)), step(0.72, 0.8, t) * step(-0.82, -0.93, l.up));
            c = c.mix(tail, step(0.2, 0.7, l.is(Part::Tail)) * step(0.0, 0.36, t));
            let f = l.face();
            if f > 0.0 {
                let (x, y, z) = (l.h.x.abs(), l.h.y + l.rough(60.0, 0.004), l.h.z + l.rough(60.0, 0.004));
                let mut h = grizzle(l, 0x615a53, 0xa8a095, 0x46403a, 0.2);
                h = h.mix(pelt(0xb3a288, 0xd8c8ac), step(-0.026, -0.046, y));
                h = h.mix(pelt(0x3c3530, 0x57504a), oval(Vec2::new(z + 0.125, y + 0.018), Vec2::ZERO, Vec2::new(0.04, 0.018), 0.6) * 0.8);
                h = h.mix(pelt(0x46403a, 0x645c54), oval(Vec2::new(z + 0.095, y - 0.006), Vec2::ZERO, Vec2::new(0.034, 0.016), 0.6) * step(0.014, 0.024, x) * 0.7);
                c = c.mix(h, f);
            }
            c
        },
    }
}

fn marten() -> Quad {
    let paw = Paw { r: 0.0115, width: 0.0185, toes: digits(5, 0.018, 0.14, 0.034, 0.0088, 0.008), heel: 0.0, web: 0.6, claw_col: 0x8a8076, pad: 0x4c3d36, skin: None };
    Quad {
        head: [0.315, -0.315],
        tilt: -0.06,
        neck: vec![[-0.295, 0.375, 0.272, 0.054], [-0.255, 0.378, 0.245, 0.064], [-0.2, 0.378, 0.205, 0.08]],
        torso: vec![[-0.2, 0.378, 0.205, 0.08], [-0.08, 0.375, 0.185, 0.09], [0.07, 0.39, 0.195, 0.088], [0.2, 0.408, 0.195, 0.094], [0.3, 0.395, 0.205, 0.086], [0.37, 0.355, 0.235, 0.058]],
        skull: vec![[-0.148, -0.006, -0.038, 0.015], [-0.128, 0.002, -0.044, 0.0175], [-0.1, 0.012, -0.046, 0.0245], [-0.074, 0.027, -0.048, 0.037], [-0.038, 0.04, -0.05, 0.057], [0.004, 0.046, -0.05, 0.063], [0.036, 0.042, -0.048, 0.059]],
        jaw: vec![[-0.126, -0.044, -0.056, 0.01], [-0.088, -0.045, -0.061, 0.018], [-0.03, -0.038, -0.056, 0.036]],
        blobs: vec![lump(Part::Head, HEAD, [0.042, -0.016, -0.006], [0.024, 0.032, 0.044], 0.025).fur(0.018, 0.08), lump(Part::Head, HEAD, [0.014, -0.026, -0.122], [0.0145, 0.014, 0.024], 0.012)],
        eye: Orb { at: [0.028, 0.011, -0.08], yaw: 0.5, pitch: 0.16, r: 0.0118, wide: 1.06, open: 0.78, slant: 0.16, sink: 0.7, iris: 0x1c110b, pupil: Pupil::Round(0.65), rim: 0x120d0b },
        nose: Nose { at: [-0.014, -0.153], r: [0.0122, 0.0098, 0.0105], col: 0x5a4641, nostril: 1.0 },
        mouth: Mouth { front: [-0.038, -0.145], corner: [0.02, -0.042, -0.1], dip: 0.001, w: 0.0013, col: 0x241916 },
        ear: Ear {
            base: [0.045, 0.036, 0.014],
            path: vec![[0.0, -0.014, 0.0], [0.009, 0.01, 0.0], [0.014, 0.024, 0.002], [0.016, 0.035, 0.004]],
            wide: vec![0.025, 0.029, 0.026, 0.015],
            thick: 0.011,
            face: [0.4, 0.1, -1.0],
            hollow: 0.74,
            outer: [0x3a2c22, 0x5c4a3c],
            inner: 0x5c4a40,
            rim: 0xcabfae,
            hair: Some(0xb5a894),
            fur: [0.012, 0.009],
            k: 0.014,
        },
        whiskers: Whiskers { at: [0.026, -0.024, -0.122], span: [0.015, 0.024], len: 0.08, col: 0x2c221c },
        fore: arm(Pose { hip: [0.07, 0.268, -0.185], x: 0.066, l1: 0.11, bend: 0.7, back: 0.0, l3: 0.045, slope: 0.6 }, 0.037, paw.clone()),
        hind: haunch(Pose { hip: [0.066, 0.28, 0.235], x: 0.068, l1: 0.13, bend: 0.75, back: 0.07, l3: 0.075, slope: 1.2 }, 0.042, paw),
        tail: vec![[0.0, 0.345, 0.325, 0.036], [0.0, 0.32, 0.41, 0.036], [0.0, 0.27, 0.49, 0.04], [0.0, 0.22, 0.585, 0.043], [0.0, 0.19, 0.68, 0.042], [0.0, 0.18, 0.77, 0.032], [0.0, 0.182, 0.83, 0.012]],
        tail_flat: 1.0,
        wag: 0.6,
        fur: FurMap { nose: 0.006, head: 0.014, neck: 0.024, body: 0.042, thigh: 0.03, foot: 0.01, tail: [0.045, 0.068], lift: 0.26, tail_lift: 0.42 },
        blend: 0.022,
        fleece: Fleece { clump: 0.65, guard: guard(0.32, 1.35, 1.0, 0.06), ..COAT },
        spines: None,
        head_scale: 1.0,
        unit: 1.0,
        drop: 0.0,
        coat: |l| {
            let up = l.up + l.rough(16.0, 0.14);
            let mut c = grizzle(l, 0x8a7c6a, 0x6b5338, 0x4c3826, 0.0).mix(grizzle(l, 0x705f4c, 0x5c4630, 0x382819, -0.1), step(0.1, 0.8, up));
            let show = step(0.15, 0.6, noise(l.p * 60.0) * 0.6 + noise(l.p * 21.0) * 0.6);
            c = c.mix(pelt(0x9a8b76, 0x8c7656), show * 0.35);
            let low = l.leg(0.3, 0.62).max(l.is(Part::Foot));
            c = c.mix(pelt(0x2c221b, 0x3d3026), low);
            c = c.mix(pelt(0x3a2e25, 0x2c231c), step(0.2, 0.6, l.is(Part::Tail)) * step(0.05, 0.3, l.at(Part::Tail)));
            let (x, n) = (l.p.x.abs(), l.rough(45.0, 0.01));
            let throat = step(0.012, -0.012, l.p.y - 0.325 + (l.p.z + 0.28) * 0.75 + x * 0.3 + n) * step(-0.13, -0.16, l.p.z + n) * (1.0 - l.is(Part::Leg)) * step(0.1, 0.14, l.p.y);
            let lobe = step(0.1, 0.15, l.p.y + n) * step(0.5, 0.36, l.at(Part::Leg)) * l.is(Part::Leg) * step(0.4, 0.8, l.is(Part::Leg)) * step(0.2, -0.3, l.s.n.x * l.p.x.signum()) * step(-0.12, -0.16, l.p.z);
            let wedge = step(0.026, 0.012, x + n * 0.6 - (0.235 - l.p.y).max(0.0) * 0.16) * step(0.255, 0.225, l.p.y + n);
            c = c.mix(pelt(0xbfb7a9, 0xeae5da), throat.max(lobe) * (1.0 - wedge) * (1.0 - l.is(Part::Head)));
            let f = l.face();
            if f > 0.0 {
                let mut h = grizzle(l, 0x7a6c5c, 0x665644, 0x4a3c2f, 0.1);
                h = h.mix(pelt(0xbfb7a9, 0xe4ded2), step(-0.05, -0.06, l.h.y + l.rough(70.0, 0.004)));
                h = h.mix(pelt(0x54463a, 0x4a3c30), step(-0.08, -0.125, l.h.z) * step(-0.03, -0.01, l.h.y) * 0.6);
                c = c.mix(h, f);
            }
            c
        },
    }
}

fn squirrel() -> Quad {
    let hand = Paw { r: 0.0072, width: 0.013, toes: vec![toe(-0.0155, -0.006, -0.35, 0.036, 0.0062, 0.013), toe(-0.0055, 0.004, -0.08, 0.044, 0.0064, 0.014), toe(0.0055, 0.004, 0.08, 0.044, 0.0064, 0.014), toe(0.0155, -0.006, 0.35, 0.036, 0.0062, 0.013)], heel: 0.009, web: 0.0, claw_col: 0x2c2521, pad: 0x6a5448, skin: None };
    let sole = Paw { toes: vec![toe(-0.017, -0.014, -0.28, 0.036, 0.0064, 0.013), toe(-0.0085, 0.003, -0.08, 0.05, 0.0068, 0.014), toe(0.0, 0.005, 0.0, 0.052, 0.0068, 0.014), toe(0.0085, 0.003, 0.08, 0.05, 0.0068, 0.014), toe(0.017, -0.014, 0.28, 0.037, 0.0064, 0.013)], heel: 0.02, ..hand.clone() };
    Quad {
        head: [0.27, -0.195],
        tilt: -0.1,
        neck: vec![[-0.178, 0.332, 0.222, 0.066], [-0.15, 0.336, 0.196, 0.074], [-0.11, 0.338, 0.165, 0.084]],
        torso: vec![[-0.11, 0.338, 0.165, 0.084], [0.0, 0.35, 0.14, 0.098], [0.12, 0.38, 0.115, 0.116], [0.23, 0.375, 0.1, 0.12], [0.315, 0.31, 0.105, 0.094], [0.365, 0.245, 0.125, 0.055]],
        skull: vec![[-0.128, 0.0, -0.044, 0.019], [-0.114, 0.014, -0.054, 0.031], [-0.09, 0.034, -0.06, 0.045], [-0.06, 0.056, -0.063, 0.058], [-0.02, 0.07, -0.064, 0.07], [0.018, 0.064, -0.06, 0.068]],
        jaw: vec![[-0.105, -0.052, -0.068, 0.014], [-0.075, -0.054, -0.077, 0.027], [-0.03, -0.046, -0.07, 0.042]],
        blobs: vec![lump(Part::Head, HEAD, [0.019, -0.03, -0.11], [0.019, 0.019, 0.021], 0.012), lump(Part::Head, HEAD, [0.046, -0.024, -0.05], [0.028, 0.032, 0.034], 0.025).fur(0.02, 0.2)],
        eye: Orb { at: [0.044, 0.02, -0.066], yaw: 1.05, pitch: 0.18, r: 0.0148, wide: 1.05, open: 0.82, slant: 0.1, sink: 0.68, iris: 0x160d08, pupil: Pupil::Round(0.72), rim: 0x17100c },
        nose: Nose { at: [-0.014, -0.134], r: [0.0105, 0.009, 0.0085], col: 0x3a2c27, nostril: 1.0 },
        mouth: Mouth { front: [-0.042, -0.123], corner: [0.024, -0.054, -0.09], dip: 0.002, w: 0.0013, col: 0x2a1f1a },
        ear: Ear {
            base: [0.046, 0.054, 0.004],
            path: vec![[0.0, -0.014, 0.0], [0.007, 0.02, 0.003], [0.012, 0.04, 0.007], [0.015, 0.055, 0.01]],
            wide: vec![0.019, 0.023, 0.019, 0.007],
            thick: 0.0095,
            face: [0.75, 0.0, -0.8],
            hollow: 0.76,
            outer: [0x6e604f, 0x857766],
            inner: 0x7a6656,
            rim: 0xb5a893,
            hair: Some(0xb0a28c),
            fur: [0.012, 0.009],
            k: 0.01,
        },
        whiskers: Whiskers { at: [0.026, -0.028, -0.108], span: [0.016, 0.02], len: 0.1, col: 0x2a221e },
        fore: arm(Pose { hip: [0.07, 0.215, -0.105], x: 0.064, l1: 0.094, bend: 0.75, back: 0.0, l3: 0.04, slope: 0.9 }, 0.034, hand),
        hind: haunch(Pose { hip: [0.09, 0.2, 0.2], x: 0.085, l1: 0.125, bend: 1.0, back: 0.05, l3: 0.115, slope: 1.32 }, 0.056, sole),
        tail: vec![[0.0, 0.24, 0.31, 0.04], [0.0, 0.235, 0.4, 0.026], [0.0, 0.285, 0.475, 0.02], [0.0, 0.37, 0.505, 0.018], [0.0, 0.455, 0.495, 0.016], [0.0, 0.535, 0.48, 0.014], [0.0, 0.61, 0.49, 0.011], [0.0, 0.668, 0.52, 0.006]],
        tail_flat: 2.2,
        wag: 0.6,
        fur: FurMap { nose: 0.007, head: 0.02, neck: 0.026, body: 0.034, thigh: 0.026, foot: 0.009, tail: [0.08, 0.17], lift: 0.22, tail_lift: 0.46 },
        blend: 0.022,
        fleece: Fleece { cover: 2.3, guard: guard(0.2, 1.25, 1.0, 0.04), width: 0.0027, ..COAT },
        spines: None,
        head_scale: 1.0,
        unit: 1.0,
        drop: 0.0,
        coat: |l| {
            let up = l.up + l.rough(18.0, 0.1);
            let mut c = grizzle(l, 0x6a655c, 0xaca599, 0x6a655c, 0.2).mix(grizzle(l, 0x5c574f, 0xa39c90, 0x59544c, 0.15), step(0.3, 0.95, up));
            c = c.mix(grizzle(l, 0x6e5a44, 0x9c8264, 0x4a3d30, 0.1), band(-0.45, -0.2, 0.12, up) * 0.5 * (1.0 - l.is(Part::Leg)));
            let white = (step(-0.55, -0.85, up) * (1.0 - l.is(Part::Leg)) * step(0.3, 0.2, l.p.z)).max(step(-0.07, -0.1, l.p.z) * step(0.055, 0.03, l.p.x.abs() + l.rough(50.0, 0.008)) * step(0.27, 0.22, l.p.y));
            let inner = step(-0.3, -0.75, l.s.n.x * l.p.x.signum()) * l.is(Part::Leg) * step(0.6, 0.4, l.at(Part::Leg));
            c = c.mix(pelt(0xc6c0b6, 0xebe7e0), white.max(inner) * (1.0 - l.is(Part::Tail)));
            c = c.mix(grizzle(l, 0x62503e, 0x8a7258, 0x62503e, 0.1), l.leg(0.75, 0.95).max(l.is(Part::Foot)) * 0.75);
            let edge = step(-0.25, 0.25, noise(l.p * 260.0));
            let pale = step(-0.1, 0.3, noise(l.p * 190.0));
            let tail = Pelt { base: hex(0x7c6c58).lerp(hex(0x4a433c), edge), tip: hex(0x9a9186).lerp(hex(0xe6e2da), 0.45 + 0.55 * pale), bare: 0.0 };
            c = c.mix(tail, step(0.3, 0.7, l.is(Part::Tail)) * step(0.0, 0.2, l.at(Part::Tail)));
            let f = l.face();
            if f > 0.0 {
                let (y, z) = (l.h.y + l.rough(60.0, 0.003), l.h.z + l.rough(60.0, 0.003));
                let mut h = grizzle(l, 0x5c5146, 0x978a7a, 0x665a4c, 0.15).mix(grizzle(l, 0x6a543e, 0x927858, 0x6a543e, 0.1), step(-0.05, -0.1, z) * 0.6);
                h = h.mix(pelt(0xc6c0b6, 0xe9e4dc), step(-0.036, -0.05, y));
                let ring = ((z + 0.066) / 0.025).hypot((y - 0.021) / 0.022);
                h = h.mix(pelt(0xa8997f, 0xcabda6), band(0.82, 1.02, 0.1, ring) * 0.7);
                c = c.mix(h, f);
            }
            c
        },
    }
}

fn skunk() -> Quad {
    let hand = Paw { r: 0.01, width: 0.021, toes: digits(5, 0.021, 0.16, 0.03, 0.0086, 0.03), heel: 0.014, web: 0.0, claw_col: 0x6a6056, pad: 0x1c1715, skin: None };
    let sole = Paw { toes: digits(5, 0.02, 0.2, 0.034, 0.0082, 0.012), heel: 0.02, ..hand.clone() };
    Quad {
        head: [0.245, -0.275],
        tilt: -0.08,
        neck: vec![[-0.25, 0.318, 0.188, 0.07], [-0.21, 0.328, 0.164, 0.086], [-0.16, 0.345, 0.135, 0.104]],
        torso: vec![[-0.16, 0.345, 0.135, 0.104], [-0.04, 0.37, 0.105, 0.132], [0.1, 0.405, 0.09, 0.152], [0.23, 0.41, 0.092, 0.15], [0.33, 0.355, 0.125, 0.112], [0.385, 0.295, 0.165, 0.066]],
        skull: vec![[-0.14, -0.02, -0.05, 0.0165], [-0.124, -0.007, -0.053, 0.026], [-0.098, 0.014, -0.054, 0.037], [-0.07, 0.034, -0.053, 0.05], [-0.034, 0.05, -0.054, 0.063], [0.006, 0.055, -0.054, 0.07], [0.036, 0.048, -0.052, 0.066]],
        jaw: vec![[-0.122, -0.052, -0.064, 0.0125], [-0.088, -0.05, -0.069, 0.025], [-0.03, -0.042, -0.064, 0.043]],
        blobs: vec![lump(Part::Head, HEAD, [0.048, -0.016, -0.01], [0.032, 0.036, 0.046], 0.025).fur(0.03, 0.3), lump(Part::Head, HEAD, [0.0155, -0.03, -0.124], [0.0165, 0.014, 0.024], 0.012)],
        eye: Orb { at: [0.034, 0.014, -0.07], yaw: 0.8, pitch: 0.18, r: 0.0102, wide: 1.06, open: 0.8, slant: 0.12, sink: 0.64, iris: 0x1e120b, pupil: Pupil::Round(0.6), rim: 0x2e2723 },
        nose: Nose { at: [-0.034, -0.146], r: [0.0118, 0.0098, 0.01], col: 0x2e2724, nostril: 1.1 },
        mouth: Mouth { front: [-0.044, -0.144], corner: [0.032, -0.046, -0.084], dip: 0.0, w: 0.0013, col: 0x3a2f2a },
        ear: Ear {
            base: [0.05, 0.034, 0.01],
            path: vec![[0.0, -0.012, 0.0], [0.007, 0.008, 0.0], [0.01, 0.018, 0.001], [0.012, 0.026, 0.002]],
            wide: vec![0.018, 0.02, 0.018, 0.011],
            thick: 0.0095,
            face: [0.45, 0.1, -1.0],
            hollow: 0.7,
            outer: [0x241f1d, 0x332c29],
            inner: 0x3c322d,
            rim: 0x3a332f,
            hair: Some(0x3a322e),
            fur: [0.012, 0.009],
            k: 0.012,
        },
        whiskers: Whiskers { at: [0.024, -0.028, -0.124], span: [0.014, 0.022], len: 0.06, col: 0x1a1614 },
        fore: arm(Pose { hip: [0.08, 0.2, -0.15], x: 0.076, l1: 0.085, bend: 0.7, back: 0.0, l3: 0.04, slope: 0.9 }, 0.043, hand),
        hind: haunch(Pose { hip: [0.092, 0.205, 0.205], x: 0.086, l1: 0.108, bend: 0.8, back: 0.06, l3: 0.07, slope: 1.45 }, 0.056, sole),
        tail: vec![[0.0, 0.285, 0.325, 0.05], [0.0, 0.31, 0.43, 0.034], [0.0, 0.37, 0.52, 0.03], [0.0, 0.43, 0.61, 0.026], [0.0, 0.472, 0.7, 0.026], [0.0, 0.465, 0.79, 0.024], [0.0, 0.425, 0.86, 0.02], [0.0, 0.37, 0.905, 0.014]],
        tail_flat: 1.2,
        wag: 0.6,
        fur: FurMap { nose: 0.007, head: 0.022, neck: 0.044, body: 0.075, thigh: 0.05, foot: 0.014, tail: [0.105, 0.13], lift: 0.2, tail_lift: 0.16 },
        blend: 0.026,
        fleece: Fleece { cover: 2.1, clump: 0.7, rough: 0.3, width: 0.0036, shade: 0.12, sag: 0.45, guard: guard(0.25, 1.25, 1.0, 0.06) },
        spines: None,
        head_scale: 1.0,
        unit: 1.0,
        drop: 0.0,
        coat: |l| {
            let up = l.up + l.rough(14.0, 0.1);
            let black = pelt(0x1f1a18, 0x3a322e).mix(pelt(0x2a2422, 0x4c433e), step(0.1, 0.9, up));
            let white = pelt(0xc6c0b5, 0xefeae2);
            let mut c = black;
            let x = l.p.x.abs() + l.rough(36.0, 0.012);
            let torso = (l.is(Part::Torso) + l.is(Part::Neck)).min(1.0);
            let nape = step(-0.15, -0.18, l.p.z) * step(0.046, 0.026, x) * step(0.1, 0.4, up);
            let gap = 0.004 + (l.p.z + 0.17).max(0.0) * 0.17 - (l.p.z - 0.2).max(0.0) * 0.5;
            let split = band(gap, gap + 0.034 + (l.p.z + 0.17).max(0.0) * 0.02, 0.012, x) * step(0.0, 0.25, up + (l.p.z - 0.24).max(0.0) * 4.0) * step(-0.19, -0.15, l.p.z) * step(0.25, 0.285, l.p.y);
            c = c.mix(white, torso * nape.max(split));
            let t = l.at(Part::Tail) + l.rough(20.0, 0.04);
            let streak = step(0.15, 0.55, l.s.n.x.abs() + l.rough(60.0, 0.3) + (-l.s.n.y * 1.4).max(0.0) + step(0.2, 0.05, t) * l.s.n.y.max(0.0)) * step(1.0, 0.75, t);
            c = c.mix(black.mix(white, streak.max(step(0.86, 0.96, t))), step(0.25, 0.6, l.is(Part::Tail)));
            let f = l.face();
            if f > 0.0 {
                let hx = l.h.x.abs() + l.rough(80.0, 0.002);
                let blaze = step(0.0075, 0.004, hx) * step(0.0, 0.014, l.h.y + (l.h.z + 0.06).min(0.0) * 0.3) * step(-0.1, -0.085, l.h.z);
                let cap = step(0.0, 0.025, l.h.z) * step(0.034, 0.018, hx) * step(0.02, 0.036, l.h.y);
                let face = pelt(0x221d1a, 0x3a322d).mix(pelt(0x322b27, 0x463c36), step(-0.09, -0.13, l.h.z) * 0.7);
                c = c.mix(face.mix(white, blaze.max(cap)), f);
            }
            c
        },
    }
}

fn hedgehog() -> Quad {
    let hand = Paw { r: 0.0085, width: 0.018, toes: digits(5, 0.018, 0.4, 0.028, 0.0066, 0.014), heel: 0.01, web: 0.0, claw_col: 0x4a3f36, pad: 0x3a302a, skin: Some(0x4a3d33) };
    let sole = Paw { toes: vec![toe(-0.018, -0.012, -0.35, 0.022, 0.0064, 0.011), toe(-0.009, 0.002, -0.12, 0.034, 0.0068, 0.015), toe(0.0, 0.005, 0.0, 0.036, 0.0068, 0.015), toe(0.009, 0.002, 0.12, 0.034, 0.0068, 0.015), toe(0.018, -0.012, 0.4, 0.024, 0.0064, 0.011)], heel: 0.014, ..hand.clone() };
    Quad {
        head: [0.165, -0.235],
        tilt: -0.1,
        neck: vec![[-0.215, 0.26, 0.095, 0.092], [-0.185, 0.285, 0.085, 0.112], [-0.14, 0.315, 0.075, 0.14]],
        torso: vec![[-0.14, 0.315, 0.075, 0.14], [-0.02, 0.375, 0.062, 0.188], [0.12, 0.4, 0.058, 0.208], [0.26, 0.375, 0.062, 0.19], [0.36, 0.305, 0.085, 0.135], [0.41, 0.23, 0.11, 0.075]],
        skull: vec![[-0.184, -0.026, -0.048, 0.0135], [-0.16, -0.014, -0.054, 0.023], [-0.125, 0.004, -0.058, 0.037], [-0.085, 0.028, -0.06, 0.056], [-0.045, 0.05, -0.062, 0.075], [0.0, 0.07, -0.066, 0.09], [0.03, 0.078, -0.068, 0.096]],
        jaw: vec![[-0.152, -0.052, -0.064, 0.011], [-0.1, -0.052, -0.072, 0.026], [-0.035, -0.046, -0.07, 0.05]],
        blobs: vec![lump(Part::Head, HEAD, [0.0155, -0.036, -0.158], [0.0155, 0.0135, 0.024], 0.012)],
        eye: Orb { at: [0.044, 0.006, -0.1], yaw: 0.8, pitch: 0.16, r: 0.0108, wide: 1.04, open: 0.82, slant: 0.1, sink: 0.62, iris: 0x0c0807, pupil: Pupil::Round(0.8), rim: 0x1a120e },
        nose: Nose { at: [-0.034, -0.19], r: [0.0118, 0.01, 0.0105], col: 0x292422, nostril: 1.0 },
        mouth: Mouth { front: [-0.05, -0.18], corner: [0.032, -0.05, -0.105], dip: 0.001, w: 0.0013, col: 0x201713 },
        ear: Ear {
            base: [0.07, 0.03, -0.02],
            path: vec![[0.0, -0.012, 0.0], [0.007, 0.006, 0.0], [0.01, 0.016, 0.002], [0.011, 0.024, 0.003]],
            wide: vec![0.016, 0.019, 0.018, 0.011],
            thick: 0.0085,
            face: [0.6, 0.0, -1.0],
            hollow: 0.72,
            outer: [0x5c4636, 0x6b5340],
            inner: 0x4c3a2e,
            rim: 0x6e5642,
            hair: None,
            fur: [0.014, 0.01],
            k: 0.01,
        },
        whiskers: Whiskers { at: [0.022, -0.034, -0.156], span: [0.014, 0.024], len: 0.075, col: 0x3a2d24 },
        fore: arm(Pose { hip: [0.1, 0.14, -0.135], x: 0.105, l1: 0.06, bend: 0.8, back: 0.0, l3: 0.03, slope: 1.0 }, 0.038, hand),
        hind: haunch(Pose { hip: [0.11, 0.145, 0.21], x: 0.115, l1: 0.08, bend: 0.9, back: 0.04, l3: 0.05, slope: 1.45 }, 0.044, sole),
        tail: vec![[0.0, 0.17, 0.39, 0.016], [0.0, 0.15, 0.42, 0.013], [0.0, 0.135, 0.445, 0.009], [0.0, 0.128, 0.46, 0.005]],
        tail_flat: 1.0,
        wag: 0.6,
        fur: FurMap { nose: 0.008, head: 0.03, neck: 0.05, body: 0.07, thigh: 0.04, foot: 0.012, tail: [0.012, 0.01], lift: 0.18, tail_lift: 0.2 },
        blend: 0.024,
        fleece: Fleece { rough: 0.4, clump: 0.6, width: 0.005, cover: 2.0, ..COAT },
        spines: Some([0x3a2c22, 0xd0bd9c]),
        head_scale: 1.0,
        unit: 1.0,
        drop: 0.0,
        coat: |l| {
            let mut c = grizzle(l, 0x6b5844, 0xb09a7c, 0x54442f, 0.2).mix(pelt(0x352a20, 0x463829), spiny(l));
            c = c.mix(pelt(0x4a3a2d, 0x6e5840), l.leg(0.5, 0.9));
            c = c.mix(pelt(0x3a2c22, 0x54422f), l.is(Part::Foot));
            let f = l.face();
            if f > 0.0 {
                let (y, z) = (l.h.y + l.rough(60.0, 0.004), l.h.z + l.rough(50.0, 0.006));
                let mut h = grizzle(l, 0x6b5139, 0xa58c6a, 0x4a3828, 0.2);
                h = h.mix(pelt(0x3a2a20, 0x54402f), oval(Vec2::new(z + 0.12, y - 0.002), Vec2::ZERO, Vec2::new(0.05, 0.02), 0.6) * 0.6);
                h = h.mix(pelt(0x46352a, 0x604a38), step(-0.11, -0.16, z) * 0.7);
                h = h.mix(grizzle(l, 0x7a6248, 0xc0a884, 0x6b543c, 0.3), step(0.02, 0.045, y - z * 0.1) * 0.7);
                c = c.mix(h, f);
            }
            c
        },
    }
}

fn badger() -> Quad {
    let hand = Paw { r: 0.0125, width: 0.03, toes: (0..5).map(|i| { let u = i as f32 / 2.0 - 1.0; toe(u * 0.026, -u * u * 0.01, u * 0.06, 0.03, 0.0105, 0.04) }).collect(), heel: 0.016, web: 0.0, claw_col: 0x5c5046, pad: 0x1c1715, skin: None };
    let sole = Paw { r: 0.0115, width: 0.025, toes: digits(5, 0.023, 0.12, 0.032, 0.0096, 0.018), heel: 0.024, ..hand.clone() };
    Quad {
        head: [0.225, -0.27],
        tilt: -0.1,
        neck: vec![[-0.24, 0.318, 0.15, 0.088], [-0.195, 0.342, 0.128, 0.108], [-0.14, 0.362, 0.112, 0.126]],
        torso: vec![[-0.14, 0.362, 0.112, 0.126], [-0.02, 0.385, 0.098, 0.15], [0.12, 0.41, 0.09, 0.168], [0.25, 0.41, 0.092, 0.166], [0.34, 0.37, 0.115, 0.132], [0.4, 0.315, 0.155, 0.085]],
        skull: vec![[-0.196, -0.012, -0.05, 0.022], [-0.172, 0.0, -0.056, 0.034], [-0.135, 0.012, -0.06, 0.044], [-0.1, 0.026, -0.062, 0.056], [-0.06, 0.05, -0.066, 0.074], [-0.012, 0.072, -0.07, 0.09], [0.035, 0.076, -0.072, 0.092]],
        jaw: vec![[-0.168, -0.054, -0.07, 0.018], [-0.11, -0.056, -0.08, 0.034], [-0.04, -0.05, -0.08, 0.058]],
        blobs: vec![lump(Part::Head, HEAD, [0.06, -0.02, -0.01], [0.038, 0.046, 0.055], 0.03).fur(0.03, 0.25), lump(Part::Head, HEAD, [0.021, -0.034, -0.165], [0.02, 0.018, 0.028], 0.014)],
        eye: Orb { at: [0.036, 0.008, -0.1], yaw: 0.8, pitch: 0.2, r: 0.0098, wide: 1.06, open: 0.8, slant: 0.14, sink: 0.64, iris: 0x1a100a, pupil: Pupil::Round(0.55), rim: 0x3a322d },
        nose: Nose { at: [-0.024, -0.202], r: [0.0155, 0.012, 0.0115], col: 0x2c2725, nostril: 1.15 },
        mouth: Mouth { front: [-0.052, -0.192], corner: [0.044, -0.056, -0.11], dip: 0.0, w: 0.0016, col: 0x1c1613 },
        ear: Ear {
            base: [0.074, 0.032, 0.03],
            path: vec![[0.0, -0.014, 0.0], [0.012, 0.01, 0.0], [0.018, 0.023, 0.001], [0.021, 0.034, 0.002]],
            wide: vec![0.02, 0.024, 0.0225, 0.014],
            thick: 0.013,
            face: [0.8, 0.0, -0.8],
            hollow: 0.5,
            outer: [0x15110f, 0xcac3b7],
            inner: 0x14100e,
            rim: 0x1c1816,
            hair: None,
            fur: [0.0, 0.0],
            k: 0.014,
        },
        whiskers: Whiskers { at: [0.03, -0.034, -0.165], span: [0.018, 0.03], len: 0.06, col: 0x3a3430 },
        fore: arm(Pose { hip: [0.098, 0.2, -0.145], x: 0.092, l1: 0.085, bend: 0.7, back: 0.0, l3: 0.042, slope: 0.85 }, 0.052, hand),
        hind: haunch(Pose { hip: [0.108, 0.21, 0.215], x: 0.1, l1: 0.105, bend: 0.8, back: 0.06, l3: 0.068, slope: 1.45 }, 0.064, sole),
        tail: vec![[0.0, 0.31, 0.35, 0.056], [0.0, 0.282, 0.42, 0.046], [0.0, 0.245, 0.485, 0.04], [0.0, 0.205, 0.54, 0.032], [0.0, 0.175, 0.575, 0.018]],
        tail_flat: 1.0,
        wag: 0.6,
        fur: FurMap { nose: 0.007, head: 0.02, neck: 0.045, body: 0.07, thigh: 0.046, foot: 0.014, tail: [0.06, 0.06], lift: 0.18, tail_lift: 0.2 },
        blend: 0.026,
        fleece: Fleece { cover: 2.1, width: 0.0038, rough: 0.3, clump: 0.6, shade: 0.1, sag: 0.0, guard: guard(0.25, 1.25, 1.0, 0.02) },
        spines: None,
        head_scale: 1.0,
        unit: 1.0,
        drop: 0.0,
        coat: |l| {
            let down = l.rough(16.0, 0.14) - l.up;
            let mut c = grizzle(l, 0x7c766e, 0xa69f94, 0x35302c, 0.02).mix(grizzle(l, 0x67615a, 0x948d83, 0x24201d, -0.1), step(0.1, 0.9, l.up));
            c = c.mix(pelt(0x1c1816, 0x2e2825), step(0.45, 0.75, down));
            c = c.mix(pelt(0x171412, 0x2a2421), l.leg(0.34, 0.66).max(l.is(Part::Foot)));
            c = c.mix(pelt(0xa8a196, 0xd0c9be), step(0.2, 0.8, l.is(Part::Tail)) * step(0.1, 0.6, l.at(Part::Tail)) * 0.9);
            let throat = step(-0.13, -0.17, l.p.z) * step(0.22, 0.17, l.p.y + l.rough(26.0, 0.012)) * (1.0 - l.face());
            c = c.mix(pelt(0x1c1816, 0x2e2825), throat);
            let (hx, hy, hz) = (l.h.x.abs() + l.rough(90.0, 0.0035), l.h.y + l.rough(70.0, 0.004), l.h.z);
            let white = pelt(0xc9c3b8, 0xefeae1);
            let black = pelt(0x15110f, 0x2a2420);
            let crown = 0.009 + 0.016 * step(-0.2, 0.06, hz);
            let side = step(crown - 0.003, crown + 0.003, hx) * step(-0.012, 0.002, hy + 0.012 + (hz + 0.1) * 0.05) * step(-0.185, -0.165, hz);
            let mut h = white.mix(black, side);
            h = h.mix(black, step(-0.046, -0.06, hy) * step(-0.17, -0.15, hz));
            let mask = l.face().max(step(0.12, 0.06, hz + l.rough(40.0, 0.02)) * step(-0.02, 0.0, hz) * l.is(Part::Neck) * step(-0.03, 0.0, hy));
            c.mix(h, mask.min(1.0))
        },
    }
}

fn ringtail() -> Quad {
    let mut q = brushtail();
    q.head = [0.3, -0.235];
    q.neck = vec![[-0.215, 0.36, 0.238, 0.074], [-0.185, 0.362, 0.215, 0.082], [-0.14, 0.37, 0.18, 0.094]];
    q.torso = vec![[-0.14, 0.37, 0.18, 0.096], [-0.04, 0.385, 0.15, 0.118], [0.06, 0.41, 0.136, 0.136], [0.155, 0.41, 0.138, 0.136], [0.235, 0.36, 0.164, 0.106], [0.285, 0.305, 0.198, 0.066]];
    q.skull = vec![[-0.114, -0.015, -0.044, 0.0155], [-0.098, 0.001, -0.05, 0.025], [-0.079, 0.02, -0.054, 0.037], [-0.057, 0.044, -0.057, 0.057], [-0.03, 0.066, -0.061, 0.083], [0.006, 0.077, -0.063, 0.093], [0.04, 0.067, -0.058, 0.084]];
    q.jaw = vec![[-0.102, -0.046, -0.062, 0.0125], [-0.07, -0.047, -0.069, 0.0245], [-0.025, -0.044, -0.066, 0.046]];
    q.blobs = vec![lump(Part::Head, HEAD, [0.053, -0.018, -0.008], [0.032, 0.038, 0.044], 0.03).fur(0.026, 0.25), lump(Part::Head, HEAD, [0.0155, -0.03, -0.1], [0.017, 0.0155, 0.021], 0.011)];
    q.eye = Orb { at: [0.041, 0.016, -0.062], yaw: 0.58, pitch: 0.18, r: 0.0138, wide: 1.06, open: 0.84, slant: 0.14, sink: 0.8, iris: 0x2a180e, pupil: Pupil::Round(0.62), rim: 0x3a2c24 };
    q.nose = Nose { at: [-0.02, -0.115], r: [0.0108, 0.009, 0.0092], col: 0x7a5c55, nostril: 1.0 };
    q.mouth = Mouth { front: [-0.046, -0.106], corner: [0.016, -0.041, -0.076], dip: 0.0015, w: 0.0009, col: 0x2e211f };
    q.ear = Ear {
        base: [0.06, 0.046, 0.016],
        path: vec![[0.0, -0.014, 0.0], [0.011, 0.012, 0.0], [0.018, 0.029, 0.002], [0.021, 0.042, 0.004]],
        wide: vec![0.023, 0.028, 0.026, 0.015],
        thick: 0.0095,
        outer: [0x8a7a6c, 0xe2dbcf],
        inner: 0x94766a,
        rim: 0xb5a594,
        ..q.ear
    };
    q.whiskers = Whiskers { at: [0.024, -0.028, -0.1], span: [0.016, 0.02], len: 0.1, col: 0x2c2624 };
    q.fore = arm(Pose { hip: [0.074, 0.245, -0.14], x: 0.07, l1: 0.106, bend: 0.7, back: 0.0, l3: 0.045, slope: 0.95 }, 0.037, Paw { claw_col: 0x3a302a, skin: Some(0x7a6458), pad: 0x8a7066, r: 0.0088, width: 0.019, ..q.fore.paw.clone() });
    q.hind = haunch(Pose { hip: [0.086, 0.245, 0.135], x: 0.08, l1: 0.12, bend: 0.85, back: 0.06, l3: 0.078, slope: 1.5 }, 0.052, Paw { skin: Some(0x7a6458), pad: 0x8a7066, r: 0.0088, width: 0.019, ..q.hind.paw.clone() });
    for t in q.fore.paw.toes.iter_mut().chain(&mut q.hind.paw.toes) {
        *t = Toe { r: t.r * 0.88, len: t.len * 0.88, claw: t.claw * 0.65, at: t.at.map(|v| v * 0.9), ..*t };
    }
    q.tail = vec![[0.0, 0.27, 0.26, 0.05], [0.0, 0.235, 0.35, 0.034], [0.0, 0.165, 0.47, 0.027], [0.0, 0.09, 0.58, 0.0235], [0.02, 0.045, 0.7, 0.0195], [0.045, 0.034, 0.81, 0.016], [0.075, 0.06, 0.88, 0.013], [0.085, 0.1, 0.875, 0.0105], [0.08, 0.115, 0.835, 0.0085], [0.072, 0.095, 0.808, 0.0065], [0.068, 0.07, 0.82, 0.0045]];
    q.fur = FurMap { nose: 0.006, head: 0.019, neck: 0.036, body: 0.038, thigh: 0.028, foot: 0.008, tail: [0.026, 0.009], lift: 0.22, tail_lift: 0.12 };
    q.coat = |l| {
        let up = l.up + l.rough(16.0, 0.14);
        let mut c = grizzle(l, 0x57493f, 0x9c8b7c, 0x3a302a, 0.2).mix(grizzle(l, 0x463b34, 0x857566, 0x2a231f, 0.0), step(0.2, 0.9, up));
        let warm = (l.leg(0.1, 0.8) + l.is(Part::Foot)).min(1.0).max(band(-0.4, 0.15, 0.3, up) * l.is(Part::Torso) * 0.5);
        c = c.mix(grizzle(l, 0x62503f, 0x8f7762, 0x46382c, 0.1), warm * 0.8);
        let belly = step(-0.55, -1.0, up + l.rough(24.0, 0.2)) * (1.0 - (l.is(Part::Leg) * 2.0).min(1.0));
        c = c.mix(pelt(0xb5ab9c, 0xe2dbce), belly);
        let t = l.at(Part::Tail) + l.rough(50.0, 0.02);
        let tail = grizzle(l, 0x4c3c30, 0x7a624e, 0x33281f, 0.0).mix(pelt(0xc9c2b6, 0xf0ebe2), step(0.5, 0.62, t + l.rough(90.0, 0.03)));
        c = c.mix(tail, step(0.3, 0.7, l.is(Part::Tail)) * step(0.05, 0.2, t));
        let (x, y, z) = (l.h.x.abs(), l.h.y + l.rough(70.0, 0.004), l.h.z + l.rough(70.0, 0.004));
        let behind = oval(Vec2::new(z - 0.04, y - 0.03), Vec2::ZERO, Vec2::new(0.024, 0.028), 0.6) * step(0.045, 0.06, x) * (1.0 - l.is(Part::Ear));
        c = c.mix(pelt(0xc0b6a7, 0xe9e2d6), behind * (l.face() + l.is(Part::Neck)).min(1.0));
        let f = l.face() * (1.0 - behind);
        if f > 0.0 {
            let mut h = grizzle(l, 0x665244, 0x9a8371, 0x463830, 0.15);
            h = h.mix(pelt(0xb5ab9c, 0xe0d8cb), step(-0.026, -0.044, y));
            h = h.mix(pelt(0xb5ab9c, 0xe6dfd3), oval(Vec2::new(z + 0.045, y + 0.017), Vec2::ZERO, Vec2::new(0.026, 0.009), 0.7) * step(0.03, 0.04, x) * 0.85);
            h = h.mix(pelt(0x4c3c31, 0x66523f), step(0.02, 0.008, x) * step(0.0, 0.02, y + (z + 0.08).min(0.0) * 0.4) * 0.5);
            c = c.mix(h, f);
        }
        c
    };
    q
}

fn labrador() -> Quad {
    let paw = Paw { r: 0.0145, width: 0.021, toes: digits(4, 0.0165, 0.05, 0.036, 0.0128, 0.008), heel: 0.0, web: 0.9, claw_col: 0x2c2520, pad: 0x1c1716, skin: None };
    let fore = Limb {
        r: [[0.044, 0.05], [0.048, 0.052], [0.041, 0.043], [0.038, 0.04], [0.036, 0.042], [0.033, 0.041], [0.026, 0.0295], [0.0275, 0.0305], [0.0222, 0.0235], [0.0245, 0.019]],
        mass: [0.032, 0.085, 0.04, 0.4, 0.006, 0.004],
        point: 0.0155,
        ..arm(Pose { hip: [0.084, 0.435, -0.15], x: 0.08, l1: 0.165, bend: 0.58, back: 0.0, l3: 0.092, slope: 0.2 }, 0.05, paw.clone())
    };
    let hind = Limb {
        r: [[0.05, 0.078], [0.054, 0.082], [0.049, 0.07], [0.044, 0.057], [0.038, 0.05], [0.033, 0.045], [0.021, 0.029], [0.02, 0.0255], [0.0192, 0.0228], [0.025, 0.019]],
        mass: [0.036, 0.12, 0.064, 0.45, 0.004, 0.008],
        point: 0.0165,
        ..haunch(Pose { hip: [0.082, 0.47, 0.235], x: 0.076, l1: 0.185, bend: 0.42, back: 0.06, l3: 0.152, slope: 0.05 }, 0.06, paw)
    };
    Quad {
        head: [0.635, -0.275],
        tilt: -0.12,
        neck: vec![[-0.285, 0.697, 0.58, 0.073], [-0.245, 0.684, 0.535, 0.08], [-0.185, 0.634, 0.475, 0.09]],
        torso: vec![[-0.185, 0.634, 0.475, 0.09], [-0.1, 0.612, 0.335, 0.112], [0.02, 0.592, 0.298, 0.126], [0.14, 0.585, 0.335, 0.114], [0.25, 0.583, 0.395, 0.1], [0.34, 0.562, 0.435, 0.078]],
        skull: vec![[-0.246, -0.014, -0.056, 0.028], [-0.222, -0.003, -0.064, 0.035], [-0.172, 0.004, -0.073, 0.041], [-0.108, 0.007, -0.076, 0.048], [-0.08, 0.035, -0.071, 0.058], [-0.046, 0.057, -0.066, 0.075], [-0.006, 0.058, -0.06, 0.077], [0.02, 0.045, -0.052, 0.072]],
        jaw: vec![[-0.25, -0.05, -0.073, 0.021], [-0.13, -0.066, -0.09, 0.032], [-0.035, -0.054, -0.08, 0.05]],
        blobs: vec![
            lump(Part::Head, HEAD, [0.027, -0.058, -0.178], [0.018, 0.03, 0.046], 0.014),
            lump(Part::Head, HEAD, [0.0, 0.043, 0.016], [0.018, 0.01, 0.022], 0.03),
            lump(Part::Head, HEAD, [0.056, -0.01, -0.02], [0.026, 0.044, 0.044], 0.03).fur(0.014, 0.1),
            lump(Part::Torso, CHEST, [0.0, 0.45, -0.15], [0.06, 0.07, 0.045], 0.06).fur(0.018, 0.1),
        ],
        eye: Orb { at: [0.041, 0.018, -0.076], yaw: 0.66, pitch: 0.06, r: 0.0122, wide: 1.12, open: 0.68, slant: 0.06, sink: 0.66, iris: 0x4a2c14, pupil: Pupil::Round(0.42), rim: 0x1e1512 },
        nose: Nose { at: [-0.018, -0.26], r: [0.0205, 0.0165, 0.0135], col: 0x2b2626, nostril: 1.0 },
        mouth: Mouth { front: [-0.056, -0.246], corner: [0.042, -0.06, -0.094], dip: 0.012, w: 0.0015, col: 0x241a17 },
        ear: Ear {
            base: [0.064, 0.044, 0.012],
            path: vec![[-0.012, -0.002, 0.0], [0.01, 0.004, -0.004], [0.022, -0.016, -0.011], [0.025, -0.054, -0.022], [0.02, -0.09, -0.034], [0.015, -0.108, -0.041]],
            wide: vec![0.018, 0.032, 0.037, 0.031, 0.017, 0.004],
            thick: 0.0085,
            face: [0.97, 0.12, -0.2],
            hollow: 0.0,
            outer: [0xb89460, 0xae8854],
            inner: 0,
            rim: 0,
            hair: None,
            fur: [0.006, 0.009],
            k: 0.008,
        },
        whiskers: Whiskers { at: [0.034, -0.045, -0.185], span: [0.016, 0.03], len: 0.02, col: 0xb89a70 },
        fore,
        hind,
        tail: vec![[0.0, 0.53, 0.31, 0.036], [0.0, 0.51, 0.375, 0.037], [0.0, 0.45, 0.435, 0.034], [0.0, 0.375, 0.48, 0.029], [0.0, 0.305, 0.52, 0.022], [0.0, 0.27, 0.555, 0.013]],
        tail_flat: 0.95,
        wag: 0.6,
        fur: FurMap { nose: 0.006, head: 0.01, neck: 0.018, body: 0.02, thigh: 0.017, foot: 0.008, tail: [0.02, 0.016], lift: 0.14, tail_lift: 0.14 },
        blend: 0.022,
        fleece: SLEEK,
        spines: None,
        head_scale: 1.0,
        unit: 1.0,
        drop: 0.0,
        coat: |l| {
            let up = l.up + l.rough(14.0, 0.1);
            let mut c = pelt(0xb08a58, 0xd0ae7c).mix(pelt(0x9c7848, 0xbe9a66), step(0.2, 0.9, up));
            c = c.mix(pelt(0xbe9a66, 0xdab988), step(-0.2, -1.0, up + l.rough(18.0, 0.25)) * 0.8);
            c = c.mix(pelt(0xbc9c6c, 0xd6b98c), l.leg(0.4, 0.85).max(l.is(Part::Foot)) * 0.6);
            let f = l.face();
            if f > 0.0 {
                let mut h = pelt(0xb08c5a, 0xcaa878);
                h = h.mix(pelt(0xc2a67c, 0xd6bf9a), step(0.0, -0.05, l.h.y + l.rough(30.0, 0.01)) * 0.7);
                h = h.mix(pelt(0x8f6c40, 0xa78250), step(0.006, 0.0, l.h.x.abs()) * step(0.03, 0.05, l.h.y) * 0.4);
                h = h.mix(pelt(0x94724a, 0xa8865a), oval(Vec2::new(l.h.z + 0.1, l.h.y - 0.004), Vec2::ZERO, Vec2::new(0.02, 0.012), 0.8) * 0.4);
                c = c.mix(h, f);
            }
            c
        },
    }
}

fn terrier() -> Quad {
    let mut q = labrador();
    let thin = |l: Limb, k: f32| Limb { r: std::array::from_fn(|i| l.r[i].map(|v| v * if i < 5 { k } else { k * 1.12 })), mass: [l.mass[0] * k, l.mass[1] * 0.95, l.mass[2] * k, l.mass[3], l.mass[4], l.mass[5]], point: l.point * 0.9, ..l };
    let paw = Paw { r: 0.013, width: 0.018, toes: digits(4, 0.0145, 0.05, 0.032, 0.0112, 0.008), ..q.fore.paw.clone() };
    q.head = [0.615, -0.262];
    q.tilt = -0.1;
    q.blend = 0.034;
    q.neck = vec![[-0.27, 0.665, 0.555, 0.066], [-0.23, 0.652, 0.515, 0.072], [-0.17, 0.605, 0.455, 0.082]];
    q.torso = vec![[-0.17, 0.605, 0.455, 0.082], [-0.09, 0.58, 0.318, 0.106], [0.03, 0.57, 0.292, 0.114], [0.1, 0.572, 0.33, 0.1], [0.17, 0.576, 0.4, 0.086], [0.23, 0.574, 0.425, 0.076], [0.285, 0.556, 0.445, 0.056]];
    q.skull = vec![[-0.226, -0.016, -0.046, 0.021], [-0.2, -0.006, -0.055, 0.0285], [-0.152, 0.001, -0.063, 0.036], [-0.098, 0.004, -0.066, 0.045], [-0.074, 0.028, -0.062, 0.057], [-0.044, 0.042, -0.062, 0.071], [-0.006, 0.042, -0.056, 0.071], [0.02, 0.036, -0.05, 0.066]];
    q.jaw = vec![[-0.218, -0.042, -0.063, 0.0185], [-0.12, -0.058, -0.083, 0.029], [-0.035, -0.046, -0.076, 0.05]];
    q.blobs = vec![
        lump(Part::Head, HEAD, [0.022, -0.046, -0.17], [0.018, 0.02, 0.038], 0.012),
        lump(Part::Head, HEAD, [0.054, -0.02, -0.036], [0.025, 0.036, 0.04], 0.025).fur(0.014, 0.12),
        lump(Part::Torso, CHEST, [0.0, 0.43, -0.135], [0.052, 0.065, 0.04], 0.05).fur(0.018, 0.12),
    ];
    q.eye = Orb { at: [0.038, 0.014, -0.072], yaw: 0.66, pitch: 0.06, r: 0.0125, wide: 1.1, open: 0.7, slant: 0.1, sink: 0.66, iris: 0x2c1a0e, pupil: Pupil::Round(0.5), rim: 0x18120f };
    q.nose = Nose { at: [-0.02, -0.238], r: [0.0178, 0.0142, 0.0125], col: 0x2b2626, nostril: 1.0 };
    q.mouth = Mouth { front: [-0.043, -0.224], corner: [0.042, -0.058, -0.092], dip: 0.008, w: 0.0014, col: 0x241a17 };
    q.ear = Ear {
        base: [0.05, 0.036, 0.006],
        path: vec![[-0.012, -0.006, 0.004], [0.004, 0.008, 0.001], [0.016, 0.01, -0.01], [0.027, -0.008, -0.03], [0.028, -0.03, -0.045]],
        wide: vec![0.025, 0.028, 0.029, 0.022, 0.007],
        thick: 0.008,
        face: [0.72, 0.5, -0.35],
        outer: [0x8a5530, 0x6e4024],
        fur: [0.004, 0.005],
        ..q.ear
    };
    let pose = |dir: f32, p: Pose, l: Limb| { let b = p.limb(dir, paw.clone()); thin(Limb { hip: b.hip, stand: b.stand, l: b.l, slope: b.slope, paw: b.paw, ..l }, 0.87) };
    q.fore = pose(1.0, Pose { hip: [0.076, 0.415, -0.142], x: 0.07, l1: 0.155, bend: 0.58, back: 0.0, l3: 0.088, slope: 0.14 }, q.fore);
    q.hind = pose(-1.0, Pose { hip: [0.07, 0.46, 0.205], x: 0.066, l1: 0.175, bend: 0.42, back: 0.055, l3: 0.142, slope: 0.05 }, q.hind);
    q.tail = vec![[0.0, 0.553, 0.262, 0.028], [0.0, 0.604, 0.304, 0.026], [0.0, 0.667, 0.33, 0.024], [0.0, 0.732, 0.34, 0.019], [0.0, 0.777, 0.34, 0.011]];
    q.fur = FurMap { nose: 0.007, head: 0.011, neck: 0.018, body: 0.02, thigh: 0.017, foot: 0.008, tail: [0.018, 0.016], lift: 0.16, tail_lift: 0.16 };
    q.coat = |l| {
        let mut c = pelt(0xdacbae, 0xf4e7ca).mix(pelt(0xdccfb6, 0xf4e9d2), step(0.0, 0.8, l.up));
        let edge = l.rough(8.0, 0.07) + l.rough(22.0, 0.03) + l.rough(60.0, 0.006);
        let saddle = oval(Vec2::new(l.p.z - 0.09 + (l.p.y - 0.5) * 0.4, l.p.y - 0.525), Vec2::ZERO, Vec2::new(0.1 + edge, 0.07 + edge * 0.8), 0.06) * step(0.3, 0.6, l.is(Part::Torso));
        c = c.mix(pelt(0x1c1714, 0x33291f), saddle);
        c = c.mix(pelt(0x7a4a28, 0x9c663c), step(0.0, 0.04, l.at(Part::Tail)) * step(0.4, 0.3, l.at(Part::Tail) + l.rough(60.0, 0.03)) * step(0.3, 0.7, l.is(Part::Tail)));
        let f = l.face();
        if f > 0.0 {
            let (x, y, z) = (l.h.x.abs() + l.rough(90.0, 0.004), l.h.y + l.rough(90.0, 0.005), l.h.z + l.rough(40.0, 0.012) + l.rough(120.0, 0.005));
            let mut h = pelt(0xcac2b5, 0xeae4da);
            let tan = step(-0.122, -0.1, z + y * 0.35) * step(0.011, 0.019, x + (z + 0.05).max(0.0) * 0.25) * step(-0.062, -0.042, y);
            h = h.mix(pelt(0x7c4c2a, 0xa3703f), tan);
            h = h.mix(pelt(0x3c281a, 0x5c3f28), tan * step(0.0, 0.03, y) * step(-0.07, -0.02, z) * 0.55);
            c = c.mix(h, f);
        }
        let nape = step(0.034, 0.026, l.h.z + l.rough(40.0, 0.02) + l.rough(130.0, 0.012)) * step(0.1, 0.3, l.is(Part::Neck)) * step(0.018, 0.024, l.h.x.abs() + l.rough(60.0, 0.008)) * step(-0.024, -0.016, l.h.y + l.rough(70.0, 0.01));
        c.mix(pelt(0x7c4c2a, 0xa3703f), nape.max(step(0.02, 0.12, l.is(Part::Ear))))
    };
    q
}

fn cat() -> Quad {
    let paw = Paw { r: 0.0112, width: 0.015, toes: digits(4, 0.0128, 0.06, 0.027, 0.0098, 0.0), heel: 0.0, web: 0.75, claw_col: 0, pad: 0x7a5650, skin: None };
    let fore = Limb {
        r: [[0.035, 0.038], [0.038, 0.039], [0.034, 0.036], [0.0285, 0.035], [0.0262, 0.032], [0.0245, 0.029], [0.0195, 0.0215], [0.0192, 0.02], [0.0182, 0.0172], [0.0195, 0.0145]],
        mass: [0.029, 0.066, 0.036, 0.5, 0.004, 0.003],
        point: 0.0115,
        root: [-0.012, 0.075, 0.02],
        ..arm(Pose { hip: [0.064, 0.365, -0.115], x: 0.06, l1: 0.135, bend: 0.58, back: 0.0, l3: 0.07, slope: 0.1 }, 0.04, paw.clone())
    };
    let hind = Limb {
        r: [[0.046, 0.07], [0.05, 0.076], [0.045, 0.066], [0.037, 0.052], [0.031, 0.042], [0.027, 0.037], [0.018, 0.0225], [0.0168, 0.02], [0.016, 0.0168], [0.019, 0.0145]],
        mass: [0.036, 0.1, 0.066, 0.42, 0.012, 0.01],
        point: 0.0135,
        ..haunch(Pose { hip: [0.068, 0.4, 0.228], x: 0.06, l1: 0.15, bend: 0.5, back: 0.05, l3: 0.115, slope: 0.12 }, 0.05, paw)
    };
    Quad {
        head: [0.515, -0.24],
        tilt: 0.0,
        neck: vec![[-0.232, 0.57, 0.455, 0.07], [-0.2, 0.56, 0.42, 0.072], [-0.15, 0.538, 0.372, 0.078]],
        torso: vec![[-0.15, 0.538, 0.372, 0.078], [-0.085, 0.53, 0.32, 0.094], [0.03, 0.515, 0.295, 0.106], [0.12, 0.518, 0.285, 0.106], [0.19, 0.525, 0.31, 0.1], [0.26, 0.526, 0.365, 0.088], [0.34, 0.505, 0.405, 0.07]],
        skull: vec![[-0.114, -0.016, -0.046, 0.0175], [-0.1, -0.01, -0.052, 0.0275], [-0.082, 0.0, -0.055, 0.0395], [-0.066, 0.02, -0.056, 0.056], [-0.048, 0.044, -0.058, 0.068], [-0.024, 0.061, -0.058, 0.0765], [0.004, 0.064, -0.058, 0.08], [0.03, 0.054, -0.054, 0.072]],
        jaw: vec![[-0.11, -0.052, -0.068, 0.0155], [-0.074, -0.052, -0.074, 0.029], [-0.02, -0.044, -0.068, 0.05]],
        blobs: vec![
            lump(Part::Head, HEAD, [0.0155, -0.041, -0.104], [0.0195, 0.0165, 0.019], 0.012),
            lump(Part::Mouth, JAW, [0.0, -0.063, -0.108], [0.0135, 0.011, 0.0135], 0.01),
            lump(Part::Head, HEAD, [0.0, -0.016, -0.098], [0.0125, 0.012, 0.024], 0.014),
            lump(Part::Head, HEAD, [0.054, -0.022, -0.02], [0.033, 0.039, 0.042], 0.025).fur(0.024, 0.28),
        ],
        eye: Orb { at: [0.033, 0.012, -0.068], yaw: 0.58, pitch: 0.1, r: 0.0165, wide: 1.14, open: 0.72, slant: 0.24, sink: 0.9, iris: 0x7d7a4c, pupil: Pupil::Slit, rim: 0x1c1512 },
        nose: Nose { at: [-0.023, -0.1255], r: [0.0118, 0.0084, 0.0048], col: 0x7d5850, nostril: 0.8 },
        mouth: Mouth { front: [-0.047, -0.12], corner: [0.023, -0.052, -0.093], dip: 0.005, w: 0.0012, col: 0x2e211d },
        ear: Ear {
            base: [0.047, 0.052, 0.0],
            path: vec![[-0.004, -0.014, 0.0], [0.004, 0.016, 0.0], [0.012, 0.04, 0.002], [0.019, 0.062, 0.005]],
            wide: vec![0.034, 0.0345, 0.0225, 0.005],
            thick: 0.015,
            face: [0.66, 0.0, -1.0],
            hollow: 0.66,
            outer: [0x6b5844, 0x46382b],
            inner: 0xa07a6e,
            rim: 0x7a6652,
            hair: Some(0xc8b89e),
            fur: [0.008, 0.005],
            k: 0.012,
        },
        whiskers: Whiskers { at: [0.029, -0.038, -0.1], span: [0.017, 0.018], len: 0.11, col: 0xc9c4ba },
        fore,
        hind,
        tail: vec![[0.0, 0.475, 0.315, 0.032], [0.0, 0.46, 0.39, 0.029], [0.0, 0.39, 0.49, 0.027], [0.0, 0.3, 0.585, 0.026], [0.0, 0.245, 0.69, 0.025], [0.0, 0.245, 0.79, 0.024], [0.0, 0.285, 0.87, 0.022], [0.0, 0.315, 0.9, 0.012]],
        tail_flat: 1.0,
        wag: 0.6,
        fur: FurMap { nose: 0.006, head: 0.014, neck: 0.024, body: 0.026, thigh: 0.02, foot: 0.009, tail: [0.026, 0.024], lift: 0.18, tail_lift: 0.3 },
        blend: 0.02,
        fleece: Fleece { width: 0.0024, cover: 1.15, ..SLEEK },
        spines: None,
        head_scale: 1.0,
        unit: 1.0,
        drop: 0.0,
        coat: tabby,
    }
}

fn tabby_cat() -> Quad {
    cat()
}

fn tabby(l: &Look) -> Pelt {
    let ground = grizzle(l, 0x7a6650, 0xb39b7c, 0x6b5844, 0.2);
    let dark = pelt(0x2a2019, 0x453527);
    let up = l.up + l.rough(16.0, 0.1);
    let warp = noise(l.p * Vec3::new(9.0, 7.0, 9.0)) * 1.3 + noise(l.p * 21.0) * 0.5;
    let mut c = ground.mix(grizzle(l, 0x665440, 0x9c846a, 0x4a3c2e, 0.0), step(0.3, 0.9, up));
    let down = step(-0.6, -1.0, up) * step(0.3, 0.2, l.p.z);
    c = c.mix(grizzle(l, 0xa8967c, 0xcfbfa6, 0x94826a, 0.3), down * 0.85);
    let trunk = l.is(Part::Torso).max(l.is(Part::Neck) * 0.9);
    let phase = l.p.z * 78.0 + warp * 2.6 + (l.p.y - 0.42) * (14.0 + 26.0 * (l.p.z - 0.05));
    let wide = -0.2 + 0.55 * noise(l.p * Vec3::new(5.0, 11.0, 13.0)) - 0.5 * step(0.2, -0.6, (l.p.z * 39.0).sin()) + (l.p.y - 0.42) * 2.0;
    let broken = step(-0.3, 0.1, noise(l.p * Vec3::new(14.0, 26.0, 9.0)) + (l.p.y - 0.36) * 2.4);
    let stripe = step(0.0, 0.55, phase.sin() + wide) * broken * (1.0 - down);
    let spots = step(0.05, 0.3, noise(l.p * 30.0)) * step(-0.2, -0.55, up) * step(0.2, 0.12, l.p.z) * 0.85;
    c = c.mix(dark, trunk * (stripe * 0.88).max(spots));
    c = c.mix(dark, step(0.02, 0.01, l.p.x.abs() + l.rough(40.0, 0.006)) * step(0.5, 0.8, up) * l.is(Part::Torso) * 0.9);
    let s = l.at(Part::Leg);
    let fore = step(0.0, -0.02, l.p.z);
    let limb = (1.0 - fore * step(0.31, 0.325, l.p.y)) * step(0.2 + 0.4 * step(0.32, 0.38, l.p.y), 0.7 + 0.3 * step(0.32, 0.38, l.p.y), (l.p.y * 88.0 + warp * 1.8 + l.p.z * 22.0 * step(0.2, 0.34, l.p.y)).sin() + 0.25 * noise(l.p * 12.0)) * step(0.48, 0.4, l.p.y) * step(0.97, 0.9, s);
    let inner = step(-0.2, -0.7, l.s.n.x * l.p.x.signum());
    c = c.mix(dark, l.is(Part::Leg) * limb * (1.0 - inner * 0.6) * 0.82);
    c = c.mix(grizzle(l, 0x8a745c, 0xb39c80, 0x7a6650, 0.2), l.is(Part::Foot));
    let rings = step(0.0, 0.45, (l.at(Part::Tail) * 56.0 + warp).sin() + 0.1).max(step(0.86, 0.92, l.at(Part::Tail)));
    c = c.mix(dark, rings * step(0.3, 0.7, l.is(Part::Tail)) * 0.9);
    let ring = l.p.z + (l.p.y - 0.42) * 0.5 + l.rough(30.0, 0.012);
    let throat = band(-0.2, -0.193, 0.006, ring).max(band(-0.174, -0.168, 0.006, ring)) * step(-0.2, 0.2, noise(l.p * 34.0)) * l.is(Part::Neck).max(l.is(Part::Torso)) * step(0.52, 0.46, l.p.y);
    c = c.mix(dark, throat * 0.75);
    let f = l.face();
    if f > 0.0 {
        let n = l.rough(90.0, 0.002);
        let (x, y, z) = (l.h.x.abs() + n, l.h.y + n, l.h.z);
        let mut h = grizzle(l, 0x7a6650, 0xae967a, 0x665440, 0.2);
        h = h.mix(pelt(0xb0a08a, 0xd6cab4), step(-0.03, -0.046, y).max(oval(Vec2::new(z + 0.1, y + 0.042), Vec2::ZERO, Vec2::new(0.024, 0.016), 0.6)));
        let ring = ((x - 0.036) / 0.026).hypot((y - 0.012) / 0.024);
        h = h.mix(pelt(0xa8957c, 0xc9b89c), band(0.82, 1.25, 0.15, ring) * step(-0.03, -0.05, z) * 0.8);
        let line = |d: f32, w: f32| step(w, w * 0.45, d.abs());
        let tops = line(y - 0.044 - x * 0.72, 0.0062) * band(-0.004, 0.0295, 0.0015, x);
        let sides = line(x - 0.028 - (0.064 - y) * 0.3, 0.0055) * band(0.03, 0.067, 0.002, y);
        let crown = [0.011, 0.026, 0.044].iter().map(|c| line(x - c - (z + 0.03).max(0.0) * 0.12, 0.004)).fold(0.0, f32::max) * step(-0.04, -0.025, z) * step(0.04, 0.05, y);
        h = h.mix(dark, (tops.max(sides) * step(0.0, -0.02, z)).max(crown * step(-0.02, 0.0, z)) * 0.95);
        let mascara = line(y - 0.009 + (z + 0.07) * 0.5, 0.0046) * step(-0.078, -0.07, z) * step(0.046, 0.051, x);
        let second = line(y + 0.018 + (z + 0.062) * 0.3, 0.0038) * step(-0.07, -0.055, z) * step(0.045, 0.053, x);
        let tear = line(x - 0.0165 + (y + 0.0) * 0.1, 0.0026) * band(-0.024, 0.004, 0.004, y) * step(-0.075, -0.085, z);
        h = h.mix(dark, mascara.max(second).max(tear * 0.8) * 0.88);
        let dots = [-0.032, -0.04, -0.048].iter().map(|r| line(y - r, 0.0018)).fold(0.0, f32::max) * band(0.018, 0.034, 0.003, x) * step(-0.092, -0.1, z) * step(0.0, 0.4, (z * 700.0).sin());
        h = h.mix(dark, dots * 0.55);
        c = c.mix(h, f);
    }
    c
}

fn black_cat() -> Quad {
    let mut q = cat();
    q.eye = Orb { iris: 0x8f7c2c, rim: 0x1a1716, open: 0.72, ..q.eye };
    q.nose.col = 0x3a3336;
    q.mouth.col = 0x141214;
    q.ear = Ear { outer: [0x212123, 0x2e2e31], inner: 0x4c4547, rim: 0x2e2e31, hair: Some(0x46464a), ..q.ear };
    q.whiskers.col = 0x57565a;
    q.fore.paw.pad = 0x1c1816;
    q.hind.paw.pad = 0x1c1816;
    q.fleece.shade = 0.07;
    q.coat = |l| {
        let up = l.up + l.rough(12.0, 0.1);
        let side = l.s.n.z;
        let mut c = pelt(0x29231f, 0x423a33).mix(pelt(0x1e1c1b, 0x312e2d), step(0.1, 0.7, up));
        c = c.mix(pelt(0x29231f, 0x413932), step(0.1, -0.7, up) * 0.8);
        c = c.mix(pelt(0x29241f, 0x423a33), step(0.2, 0.9, side) * step(0.4, 0.0, up) * 0.4);
        let muscle = noise(l.p * Vec3::new(10.0, 12.0, 14.0));
        c.tip *= 1.0 + 0.16 * muscle;
        if l.face() > 0.0 {
            c = c.mix(pelt(0x3a3531, 0x4e4842), step(-0.09, -0.1, l.h.z) * band(-0.058, -0.04, 0.006, l.h.y) * l.face() * 0.8);
        }
        c
    };
    q
}

pub fn spiny(l: &Look) -> f32 {
    let torso = l.is(Part::Torso) + l.is(Part::Neck) + l.is(Part::Head);
    let front = -0.235 - 0.02 * noise(l.p * 60.0) - 0.04 * step(0.3, 0.9, l.up);
    step(0.5, 0.75, torso) * step(0.135, 0.16, l.p.y + noise(l.p * 26.0) * 0.016 + (l.p.z + 0.13).min(0.0) * 0.7) * step(front - 0.02, front + 0.01, l.p.z + noise(l.p * 70.0) * 0.02)
}
