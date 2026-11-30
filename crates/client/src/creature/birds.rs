use bevy::prelude::*;

use super::bird::*;
use super::eye::{Eye, Pupil};
use super::pelt::*;
use super::quad::lump;
use super::sdf::Part;

const PERCHING: &[(f32, f32)] = &[(-0.5, 0.82), (0.0, 1.0), (0.5, 0.82), (3.1416, 0.66)];
const WEBBED: &[(f32, f32)] = &[(-0.55, 0.92), (0.0, 1.0), (0.55, 0.92), (3.1416, 0.10)];
const YOKED: &[(f32, f32)] = &[(-0.34, 1.0), (0.30, 0.88), (2.75, 0.9), (3.5, 0.75)];

pub fn spec(id: &str) -> Option<Bird> {
    Some(match id {
        "rock_pigeon" => pigeon(),
        "american_crow" => crow(),
        "carrion_crow" => carrion(),
        "herring_gull" => gull(),
        "ring_billed_gull" => ring_billed(),
        "silver_gull" => silver_gull(),
        "eurasian_magpie" => magpie(),
        "black_billed_magpie" => black_billed(),
        "australian_magpie" => butcher(),
        "australian_white_ibis" => ibis(),
        "common_myna" => myna(),
        "sulphur_crested_cockatoo" => cockatoo(),
        "house_sparrow" => sparrow(),
        "european_starling" => starling(),
        _ => return None,
    })
}

fn pelt(base: u32, tip: u32) -> Pelt {
    Pelt { base: hex(base), tip: hex(tip), bare: 0.0 }
}

fn edged(q: &Quill, web: u32, edge: u32) -> Vec3 {
    hex(web).lerp(hex(edge), step(0.72, 0.95, q.v.abs().max((q.s - 0.75) * 4.0)))
}

fn tipped(q: &Quill, from: f32) -> f32 {
    step(from - 0.02, from + 0.02, q.s + 0.05 * (q.v * q.v - 0.3))
}

fn toes(len: f32, kind: &'static [(f32, f32)]) -> Vec<(f32, f32)> {
    kind.iter().map(|(a, l)| (*a, l * len)).collect()
}

fn pigeon() -> Bird {
    Bird {
        head: [0.575, -0.235],
        neck: vec![[-0.232, 0.565, 0.046, 0.046], [-0.224, 0.51, 0.058, 0.06], [-0.195, 0.45, 0.088, 0.096], [-0.15, 0.39, 0.118, 0.128]],
        torso: trunk(20.0, [0.335, 0.0], &[[-0.205, 0.0, 0.07, 0.08], [-0.14, -0.005, 0.125, 0.135], [-0.03, -0.005, 0.15, 0.15], [0.08, 0.0, 0.138, 0.128], [0.18, 0.01, 0.105, 0.09], [0.27, 0.02, 0.06, 0.052]]),
        skull: vec![[-0.066, -0.012, 0.021, 0.02], [-0.042, 0.0, 0.038, 0.038], [-0.008, 0.008, 0.047, 0.047], [0.022, 0.0, 0.043, 0.045]],
        blobs: vec![],
        eye: Eye { at: [0.03, 0.008, -0.026], yaw: 1.42, pitch: 0.1, r: 0.0145, open: 1.35, slant: 0.0, sink: 0.72, iris: 0xd8661c, pupil: Pupil::Round(0.42), rim: 0x77706f },
        ring: None,
        bill: Bill {
            at: [-0.016, -0.077],
            len: 0.064,
            w: 0.0125,
            h: 0.0145,
            low: 0.0085,
            bend: 0.18,
            taper: 2.6,
            hook: 0.4,
            tip: 0.3,
            gony: 0.0,
            reach: 0.955,
            scoop: None,
            upper_col: [0x2c2828, 0x3a3534],
            lower_col: [0x2c2828, 0x3a3534],
            fade: [0.35, 0.95],
            mark: None,
            nare: Some([0.33, 0.14, 0.07, 0.06]),
            bristle: None,
            cere: Some((0.44, 0.0075, 0xe9e4dc)),
        },
        wing: Wing { from: -0.15, tip: [0.45, 0.0], low: [-0.42, -0.1], width: 0.046, primaries: 0.24, span: 0.92, chord: 0.33, round: 1.35 },
        tail: Tail { at: [0.272, 0.2], len: 0.3, width: 0.16, spread: 0.07, pitch: -0.24, graded: 0.05, blunt: 0.12 },
        leg: Leg { hip: [0.055, 0.28, 0.02], heel: [0.115, 0.07], foot: 0.0, thigh: [0.06, 0.046, 0.02], boot: 0.9, r: 0.0115, toes: toes(0.088, PERCHING), toe_r: 0.0105, claw: 0.018, col: 0xb8505a, claw_col: 0x1c1817, web: false },
        crest: None,
        lace: None,
        patch: None,
        trim: None,
        speckle: None,
        fur: [0.014, 0.0235, 0.028],
        plume: 0.014,
        coat: |l| {
            let mut c = pelt(0x7c838e, 0x8a919b).mix(pelt(0x868d98, 0x979ea8), step(0.2, 0.8, -l.up));
            c = c.mix(pelt(0x9aa1a9, 0xaab0b7), step(0.12, 0.2, l.along)).mix(pelt(0x676e79, 0x747b86), step(0.24, 0.3, l.along));
            let n = l.rough(16.0, 0.10);
            let neck = step(0.24, 0.44, l.throat + n) * (1.0 - l.face());
            let sheen = step(0.44, 0.74, l.throat + n + noise(l.p * 70.0) * 0.12 - l.s.n.x.abs() * 0.12);
            let gloss = pelt(0x574563, 0x83618c).mix(pelt(0x2f5a50, 0x5f9c84), sheen);
            c = c.mix(gloss, neck * step(1.02, 0.86, l.throat));
            c.mix(pelt(0x505763, 0x5d6471), step(0.84, 0.98, l.throat).max(l.face()))
        },
        quill: |q| {
            let black = hex(0x1b1c22);
            let slope = |k: f32| if q.open { 0.0 } else { k * (q.v + 0.7) };
            let bar = |at: f32, half: f32, s: f32| {
                let half = half * if q.open { step(0.0, 0.35, q.u + 0.05 * q.v) } else { 1.0 };
                band(at - half, at + half, 0.015, s) * step(0.0, 0.01, half)
            };
            match q.row {
                _ if q.under && q.row != Row::Tail => hex(0xe4e6e9).lerp(hex(0xa4a9b0), if q.row == Row::Primary { step(0.6, 0.95, q.s) } else { 0.0 }),
                Row::Primary if q.open => hex(0x7a818b).lerp(hex(0x33363d), step(0.5, 0.85, q.s) * (1.0 - 0.45 * q.u)),
                Row::Primary => hex(0x565b65).lerp(hex(0x2c2f36), step(0.5, 0.9, q.s)),
                Row::Secondary => hex(0x7a818b).lerp(hex(0x33363d), step(0.45, 0.0, q.u) * step(0.5, 0.85, q.s) * if q.open { 0.5 } else { 0.0 }).lerp(black, bar(0.825 + slope(0.035), 0.075, q.s)),
                Row::Tertial => hex(0x7a818b).lerp(black, bar(if q.open { 0.825 } else { 0.70 + 0.127 * q.u }, 0.075, q.s)),
                Row::Greater => hex(0x7d848e).lerp(black, bar(0.78 + slope(0.11), 0.12, q.s)),
                Row::Tail => hex(0x4d535e).lerp(hex(0x16171b), band(0.76, 0.96, 0.015, q.s)).lerp(hex(0xd5d8da), if q.u > 0.95 && q.v > 0.4 { step(0.75, 0.7, q.s) * 0.7 } else { 0.0 }),
                _ => edged(q, 0x7d848e, 0x838a94),
            }
        },
    }
}

fn crow() -> Bird {
    Bird {
        head: [0.56, -0.245],
        neck: vec![[-0.24, 0.55, 0.052, 0.054], [-0.23, 0.505, 0.064, 0.07], [-0.2, 0.46, 0.084, 0.094], [-0.15, 0.42, 0.102, 0.112]],
        torso: trunk(22.0, [0.385, 0.0], &[[-0.21, 0.01, 0.065, 0.075], [-0.14, 0.0, 0.108, 0.118], [-0.02, -0.005, 0.128, 0.13], [0.09, 0.0, 0.112, 0.11], [0.19, 0.01, 0.082, 0.076], [0.275, 0.018, 0.046, 0.042]]),
        skull: vec![[-0.07, -0.012, 0.026, 0.026], [-0.045, 0.0, 0.043, 0.041], [-0.008, 0.008, 0.051, 0.05], [0.028, 0.0, 0.048, 0.049]],
        eye: Eye { at: [0.034, 0.008, -0.04], yaw: 1.25, pitch: 0.12, r: 0.0125, open: 1.25, slant: 0.0, sink: 0.72, iris: 0x2a1a11, pupil: Pupil::Round(0.6), rim: 0x0c0c0f },
        bill: Bill { at: [-0.012, -0.084], len: 0.116, w: 0.0195, h: 0.025, low: 0.0148, bend: 0.1, taper: 2.5, hook: 0.22, tip: 0.1, upper_col: [0x131315, 0x1b1b1e], lower_col: [0x131315, 0x1b1b1e], nare: Some([0.3, 0.2, 0.04, 0.1]), bristle: Some((0.36, 0x15151b)), cere: None, ..pigeon().bill },
        wing: Wing { from: -0.15, tip: [0.50, -0.008], low: [-0.45, -0.1], width: 0.044, primaries: 0.26, span: 0.94, chord: 0.37, round: 1.75 },
        tail: Tail { at: [0.312, 0.2], len: 0.36, width: 0.15, spread: 0.07, pitch: -0.3, graded: 0.1, blunt: 0.16 },
        leg: Leg { hip: [0.052, 0.33, 0.02], heel: [0.155, 0.075], foot: -0.005, thigh: [0.06, 0.044, 0.02], r: 0.0122, toes: toes(0.092, PERCHING), toe_r: 0.0112, claw: 0.026, col: 0x1c1b1d, claw_col: 0x101012, ..pigeon().leg },
        coat: |l| pelt(0x131318, 0x1c1c23).mix(pelt(0x17161f, 0x221f2d), step(0.1, 0.8, l.up) * 0.8),
        quill: |q| corvid(q, 0x15151b, 0x1d1b26),
        ..pigeon()
    }
}

fn corvid(q: &Quill, web: u32, sheen: u32) -> Vec3 {
    hex(web).lerp(hex(sheen), step(0.7, 1.0, q.v.abs().max((q.s - 0.75) * 4.0)) * if q.under { 0.0 } else { 1.0 }) * if q.row == Row::Tail { 0.7 } else { 1.0 }
}

fn carrion() -> Bird {
    Bird {
        head: [0.525, -0.265],
        neck: vec![[-0.258, 0.518, 0.054, 0.054], [-0.245, 0.48, 0.066, 0.07], [-0.21, 0.445, 0.086, 0.094], [-0.155, 0.415, 0.104, 0.112]],
        torso: trunk(14.0, [0.39, 0.0], &[[-0.21, 0.012, 0.068, 0.076], [-0.14, 0.0, 0.114, 0.122], [-0.02, -0.005, 0.136, 0.136], [0.09, 0.0, 0.12, 0.116], [0.19, 0.01, 0.088, 0.08], [0.275, 0.018, 0.048, 0.044]]),
        skull: vec![[-0.074, -0.014, 0.029, 0.028], [-0.046, -0.002, 0.046, 0.042], [-0.008, 0.004, 0.054, 0.048], [0.034, 0.0, 0.051, 0.049]],
        bill: Bill { at: [-0.014, -0.09], len: 0.12, w: 0.021, h: 0.026, low: 0.0148, bend: 0.1, taper: 3.0, hook: 0.3, bristle: Some((0.38, 0x141518)), ..crow().bill },
        wing: Wing { tip: [0.51, -0.012], ..crow().wing },
        tail: Tail { at: [0.348, 0.205], len: 0.35, pitch: -0.2, graded: 0.03, blunt: 0.12, ..crow().tail },
        leg: Leg { thigh: [0.068, 0.056, 0.027], boot: 0.96, ..crow().leg },
        coat: |l| pelt(0x131517, 0x1c1f21).mix(pelt(0x131b1c, 0x1a2424), step(0.1, 0.8, l.up) * 0.8),
        quill: |q| corvid(q, 0x141618, 0x1a2222),
        ..crow()
    }
}

fn gull() -> Bird {
    Bird {
        head: [0.58, -0.25],
        neck: vec![[-0.245, 0.57, 0.045, 0.047], [-0.235, 0.52, 0.054, 0.058], [-0.205, 0.465, 0.076, 0.086], [-0.15, 0.41, 0.104, 0.118]],
        torso: trunk(6.0, [0.37, 0.0], &[[-0.22, 0.015, 0.068, 0.085], [-0.14, 0.0, 0.112, 0.135], [-0.02, -0.015, 0.134, 0.15], [0.10, -0.002, 0.118, 0.12], [0.20, 0.015, 0.08, 0.078], [0.28, 0.025, 0.046, 0.042]]),
        skull: vec![[-0.074, -0.014, 0.026, 0.024], [-0.048, -0.003, 0.04, 0.036], [-0.008, 0.002, 0.048, 0.043], [0.03, 0.0, 0.046, 0.045]],
        eye: Eye { at: [0.032, 0.01, -0.03], yaw: 1.28, pitch: 0.12, r: 0.0105, open: 1.15, slant: 0.12, sink: 0.72, iris: 0xf0e7b0, pupil: Pupil::Round(0.34), rim: 0xd9cfae },
        ring: Some((0xc98a2c, 0.86)),
        bill: Bill { at: [-0.014, -0.088], len: 0.12, w: 0.0165, h: 0.0215, low: 0.015, bend: 0.0, taper: 4.6, hook: 0.5, tip: 0.2, gony: 0.34, upper_col: [0xd9a832, 0xe3b742], lower_col: [0xd9a832, 0xe3b742], mark: Some((0.66, 0.82, 0xc2301c, false)), nare: Some([0.42, 0.2, 0.09, 0.06]), cere: None, ..pigeon().bill },
        wing: Wing { from: -0.15, tip: [0.53, 0.007], low: [-0.4, -0.05], width: 0.038, primaries: 0.3, span: 1.07, chord: 0.28, round: 1.12 },
        tail: Tail { at: [0.365, 0.2], len: 0.235, width: 0.15, spread: 0.06, pitch: -0.06, graded: 0.02, blunt: 0.1 },
        leg: Leg { hip: [0.052, 0.29, 0.01], heel: [0.145, 0.06], foot: -0.01, thigh: [0.05, 0.034, 0.0145], boot: 0.84, r: 0.0105, toes: toes(0.1, WEBBED), toe_r: 0.0088, claw: 0.011, col: 0xd69f9b, claw_col: 0x2a2423, web: true },
        fur: [0.012, 0.0235, 0.026],
        plume: 0.013,
        coat: |l| gull_coat(l, 0x8f9aa6),
        quill: |q| gull_quill(q, 0x8f9aa6, 0.02, false),
        ..pigeon()
    }
}

fn gull_coat(l: &Spot, mantle: u32) -> Pelt {
    let back = step(0.35, 0.6, l.up) * band(-0.16, 0.13, 0.02, l.along) * step(0.30, 0.2, l.throat) * (1.0 - l.face());
    pelt(0xdededd, 0xf3f3f2).to(hex(mantle), back)
}

fn gull_quill(q: &Quill, mantle: u32, mirror: f32, silver: bool) -> Vec3 {
    let (white, black, grey) = (hex(0xf1f1f0), hex(0x16171a), hex(mantle));
    let wide = q.s + 0.05 * (q.v * q.v - 0.3);
    let fold = if q.open { 1.0 } else { 1.16 - 0.27 * step(0.45, 0.85, q.u) };
    let patch = |lo: f32, hi: f32, to: f32| if q.open { band(lo, hi, 0.012, wide) * step(to + 0.03, to, q.u) } else { 0.0 };
    match q.row {
        Row::Primary if silver => {
            let dark = if q.open { step(-0.015, 0.015, wide - 0.40 - 0.42 * q.u) * step(0.72, 0.68, q.u) } else { 1.0 };
            white.lerp(grey, step(0.45, 0.8, q.u)).lerp(black, dark).lerp(white, patch(0.62, 0.84, 0.14).max(step(0.94, 0.96, wide)))
        }
        Row::Primary => {
            let dark = if q.open { step(-0.02, 0.02, wide - 0.30 - 0.85 * q.u) } else { 1.0 };
            grey.lerp(white, if q.under { 0.6 } else { 0.0 }).lerp(black, dark).lerp(white, step(0.95, 0.97, wide).max(patch(0.72, 0.82, mirror)))
        }
        Row::Tail => white,
        _ if q.under => hex(0xe6e7e8),
        Row::Cover if silver => grey.lerp(white, step(1.0, 0.55, q.u - 0.12 * q.t + 0.15 * q.s)),
        Row::Secondary => grey.lerp(white, tipped(q, if q.open { 0.88 } else { 0.97 })) * fold,
        Row::Tertial => grey.lerp(white, tipped(q, if q.open { 0.9 } else { 0.97 })) * if q.open { 1.0 } else { 0.94 },
        Row::Scapular => (grey * 0.88).lerp(white, step(0.955, 0.97, q.t)),
        _ => grey * fold,
    }
}

fn ring_billed() -> Bird {
    Bird {
        head: [0.575, -0.235],
        neck: vec![[-0.232, 0.566, 0.043, 0.045], [-0.222, 0.516, 0.052, 0.056], [-0.192, 0.462, 0.072, 0.082], [-0.145, 0.412, 0.098, 0.11]],
        torso: trunk(10.0, [0.375, 0.0], &[[-0.21, 0.01, 0.062, 0.075], [-0.14, 0.0, 0.102, 0.118], [-0.02, -0.008, 0.122, 0.13], [0.10, 0.0, 0.106, 0.106], [0.20, 0.012, 0.072, 0.07], [0.28, 0.02, 0.042, 0.038]]),
        skull: vec![[-0.06, -0.012, 0.022, 0.022], [-0.04, 0.0, 0.038, 0.037], [-0.006, 0.008, 0.045, 0.045], [0.024, 0.0, 0.042, 0.043]],
        eye: Eye { at: [0.03, 0.01, -0.026], r: 0.011, open: 1.25, slant: 0.0, iris: 0xf3e9a4, rim: 0xe2dcd4, ..gull().eye },
        ring: Some((0xc2341c, 0.84)),
        bill: Bill { at: [-0.014, -0.073], len: 0.094, w: 0.013, h: 0.0155, low: 0.0112, taper: 4.2, hook: 0.42, tip: 0.16, gony: 0.62, reach: 0.955, mark: Some((0.64, 0.8, 0x141313, true)), ..gull().bill },
        wing: Wing { tip: [0.545, 0.002], span: 1.1, chord: 0.26, round: 1.08, primaries: 0.32, ..gull().wing },
        tail: Tail { at: [0.345, 0.2], pitch: -0.14, ..gull().tail },
        leg: Leg { hip: [0.048, 0.3, 0.01], heel: [0.16, 0.06], r: 0.0088, toes: toes(0.088, WEBBED), toe_r: 0.0078, col: 0xd2b23c, ..gull().leg },
        coat: |l| gull_coat(l, 0xacb5be),
        quill: |q| gull_quill(q, 0xabb4bd, 0.04, false),
        ..gull()
    }
}

fn silver_gull() -> Bird {
    Bird {
        head: [0.585, -0.22],
        neck: vec![[-0.216, 0.576, 0.04, 0.042], [-0.206, 0.525, 0.048, 0.052], [-0.178, 0.465, 0.066, 0.075], [-0.135, 0.41, 0.088, 0.1]],
        torso: trunk(4.0, [0.375, 0.0], &[[-0.2, 0.008, 0.055, 0.068], [-0.13, 0.0, 0.09, 0.104], [-0.02, -0.006, 0.108, 0.114], [0.10, 0.0, 0.094, 0.094], [0.20, 0.01, 0.064, 0.062], [0.27, 0.016, 0.038, 0.034]]),
        skull: vec![[-0.054, -0.012, 0.02, 0.02], [-0.036, 0.0, 0.036, 0.037], [-0.004, 0.009, 0.043, 0.045], [0.022, 0.0, 0.04, 0.042]],
        eye: Eye { at: [0.028, 0.01, -0.022], r: 0.011, open: 1.25, slant: 0.0, iris: 0xf2f0ea, rim: 0xe0d8d4, ..gull().eye },
        ring: Some((0xb3301f, 0.84)),
        bill: Bill { at: [-0.014, -0.066], len: 0.084, w: 0.0105, h: 0.0118, low: 0.0085, bend: 0.06, taper: 2.8, hook: 0.2, gony: 0.16, upper_col: [0xb8301f, 0x9a2618], lower_col: [0xb8301f, 0x9a2618], mark: None, nare: Some([0.4, 0.22, 0.09, 0.07]), ..gull().bill },
        wing: Wing { from: -0.14, tip: [0.585, 0.004], span: 1.05, chord: 0.27, round: 1.12, primaries: 0.34, low: [-0.35, 0.0], ..gull().wing },
        tail: Tail { at: [0.37, 0.2], len: 0.22, width: 0.13, pitch: -0.03, ..gull().tail },
        leg: Leg { hip: [0.042, 0.3, 0.01], heel: [0.165, 0.055], thigh: [0.042, 0.028, 0.0115], r: 0.0076, toes: toes(0.088, WEBBED), toe_r: 0.0074, col: 0xb5382a, ..gull().leg },
        coat: |l| gull_coat(l, 0xbcc3ca),
        quill: |q| gull_quill(q, 0xbcc3ca, 0.0, true),
        ..gull()
    }
}

fn magpie() -> Bird {
    Bird {
        head: [0.44, -0.225],
        neck: vec![[-0.222, 0.432, 0.041, 0.042], [-0.213, 0.398, 0.051, 0.055], [-0.188, 0.368, 0.066, 0.074], [-0.148, 0.34, 0.082, 0.09]],
        torso: trunk(22.0, [0.305, -0.05], &[[-0.16, 0.008, 0.052, 0.06], [-0.11, 0.0, 0.084, 0.092], [-0.02, -0.004, 0.1, 0.102], [0.07, 0.0, 0.088, 0.086], [0.15, 0.008, 0.062, 0.058], [0.21, 0.014, 0.036, 0.032]]),
        skull: vec![[-0.054, -0.008, 0.021, 0.02], [-0.035, 0.0, 0.034, 0.033], [-0.006, 0.006, 0.041, 0.039], [0.022, 0.0, 0.038, 0.038]],
        eye: Eye { at: [0.026, 0.006, -0.028], r: 0.0105, ..crow().eye },
        bill: Bill { at: [-0.01, -0.066], len: 0.072, w: 0.0135, h: 0.0165, low: 0.0095, bend: 0.14, taper: 2.4, hook: 0.16, bristle: Some((0.38, 0x15161a)), ..crow().bill },
        wing: Wing { from: -0.165, tip: [0.265, -0.012], low: [-0.45, -0.2], width: 0.036, primaries: 0.24, span: 0.56, chord: 0.26, round: 2.1 },
        tail: Tail { at: [0.25, 0.1], len: 0.5, width: 0.105, spread: 0.05, pitch: -0.17, graded: 0.5, blunt: 0.1 },
        leg: Leg { hip: [0.042, 0.265, -0.03], heel: [0.13, 0.02], foot: -0.045, thigh: [0.046, 0.035, 0.0155], r: 0.0095, toes: toes(0.066, PERCHING), toe_r: 0.0086, claw: 0.018, ..crow().leg },
        fur: [0.011, 0.0235, 0.022],
        plume: 0.011,
        trim: Some(|l| {
            let edge = (l.along + 0.092 - 0.075 * l.up).abs().min((l.along - 0.121).abs());
            0.35 + 0.65 * step(0.02, 0.06, edge).min(step(0.1, 0.25, (l.s.is(Part::Leg) - 0.75).abs()))
        }),
        coat: |l| pied_coat(l, 0.0),
        quill: |q| pied_quill(q, hex(0x16344f), hex(0x123a2c)),
        ..crow()
    }
}

fn pied_coat(l: &Spot, hem: f32) -> Pelt {
    let n = l.rough(40.0, 0.002);
    let belly = step(0.0, 0.002, l.along + 0.092 + hem - 0.075 * l.up + n) * step(0.122, 0.12, l.along + n) * step(0.16, 0.12, l.up + n * 5.0);
    pelt(0x16171b, 0x22242b).mix(pelt(0xdededc, 0xf3f3f1), belly * step(0.8, 0.7, l.s.is(Part::Leg)))
}

fn pied_quill(q: &Quill, blue: Vec3, green: Vec3) -> Vec3 {
    let (white, black) = (hex(0xefefed), hex(0x15161a));
    let sheen = if q.under { 0.1 } else { 0.8 + 0.2 * step(-0.8, 0.6, q.v) };
    match q.row {
        Row::Scapular => {
            let oval = ((q.u - 0.40) / 0.31).powi(2) + ((q.t - 0.48) / 0.42).powi(2);
            black.lerp(white, step(1.05, 0.95, oval))
        }
        Row::Primary => black.lerp(green * 0.7, sheen * 0.6).lerp(white, step(-0.35, -0.2, q.v) * band(0.12, 0.84 - 0.4 * step(0.7, 1.0, q.u), 0.02, q.s) * if q.open { 1.0 } else { 0.0 }),
        Row::Secondary | Row::Tertial | Row::Greater | Row::Cover if q.open => black.lerp(blue * 0.85, step(-1.0, -0.65, q.v) * step(0.3, -0.35, q.v) * if q.under { 0.1 } else { 0.9 }),
        Row::Secondary => black.lerp(blue * 1.3, sheen),
        Row::Tertial | Row::Greater => black.lerp(blue, sheen),
        Row::Cover => black.lerp(blue, sheen * 0.7),
        Row::Tail => {
            let end = hex(0x1f1832).lerp(hex(0x102a36), step(0.93, 0.96, q.s));
            black.lerp(green.lerp(hex(0x2c331c), 0.3 * step(0.1, 0.7, q.s) * q.v.abs()).lerp(end, step(0.79, 0.83, q.s)), 0.25 + 0.75 * sheen)
        }
        _ => black,
    }
}

fn black_billed() -> Bird {
    Bird {
        head: [0.425, -0.222],
        neck: vec![[-0.218, 0.418, 0.039, 0.041], [-0.21, 0.385, 0.049, 0.053], [-0.185, 0.356, 0.063, 0.071], [-0.145, 0.33, 0.078, 0.086]],
        torso: trunk(15.0, [0.302, -0.05], &[[-0.155, 0.008, 0.05, 0.058], [-0.105, 0.0, 0.08, 0.088], [-0.02, -0.004, 0.095, 0.097], [0.065, 0.0, 0.083, 0.082], [0.14, 0.008, 0.058, 0.055], [0.2, 0.014, 0.034, 0.03]]),
        wing: Wing { tip: [0.215, -0.012], span: 0.52, round: 2.3, ..magpie().wing },
        tail: Tail { at: [0.262, 0.09], len: 0.54, graded: 0.54, pitch: -0.11, ..magpie().tail },
        leg: Leg { heel: [0.138, 0.02], ..magpie().leg },
        ring: Some((0x3c3e44, 0.9)),
        coat: |l| pied_coat(l, 0.0),
        quill: |q| pied_quill(q, hex(0x14484a), hex(0x14261a)),
        ..magpie()
    }
}

fn butcher() -> Bird {
    Bird {
        head: [0.6, -0.21],
        neck: vec![[-0.205, 0.59, 0.05, 0.052], [-0.195, 0.545, 0.065, 0.07], [-0.165, 0.495, 0.088, 0.098], [-0.12, 0.45, 0.106, 0.116]],
        torso: trunk(32.0, [0.375, 0.01], &[[-0.21, 0.01, 0.07, 0.08], [-0.14, 0.0, 0.115, 0.125], [-0.02, -0.005, 0.134, 0.14], [0.09, 0.0, 0.116, 0.116], [0.18, 0.01, 0.084, 0.08], [0.25, 0.015, 0.05, 0.046]]),
        skull: vec![[-0.07, -0.01, 0.025, 0.025], [-0.045, 0.0, 0.042, 0.04], [-0.008, 0.005, 0.051, 0.047], [0.03, 0.0, 0.048, 0.047]],
        eye: Eye { iris: 0xa8482a, pupil: Pupil::Round(0.45), ..crow().eye },
        bill: Bill { at: [-0.01, -0.084], len: 0.126, w: 0.0185, h: 0.021, low: 0.0145, bend: 0.0, taper: 2.4, hook: 0.35, tip: 0.1, upper_col: [0xb4c0cc, 0x1c1d20], lower_col: [0xb4c0cc, 0x2a2b2f], fade: [0.72, 0.84], nare: Some([0.34, 0.16, 0.06, 0.05]), bristle: None, ..crow().bill },
        wing: Wing { from: -0.115, tip: [0.42, -0.005], low: [-0.45, -0.1], width: 0.046, primaries: 0.26, span: 0.83, chord: 0.35, round: 1.5 },
        tail: Tail { at: [0.278, 0.165], len: 0.3, width: 0.16, spread: 0.07, pitch: -0.36, graded: 0.03, blunt: 0.1 },
        leg: Leg { hip: [0.052, 0.33, 0.025], heel: [0.18, 0.08], foot: -0.005, ..crow().leg },
        coat: |l| {
            let n = l.rough(34.0, 0.02);
            let nape = step(-0.003, 0.003, l.h.z - 0.012 + 0.25 * n) * step(0.44, 0.46, l.throat + n) * step(1.45, 1.35, l.throat) * step(0.10, 0.14, l.s.n.z + l.s.n.y * 0.3) * step(0.046, 0.042, l.h.y + n * 0.3);
            let rump = step(0.195, 0.205, l.along + n * 0.1) * step(-0.1, 0.1, l.up);
            let vent = step(0.15, 0.17, l.along + n * 0.3) * (1.0 - l.leg());
            pelt(0x15161a, 0x212228).mix(pelt(0xe2e2e0, 0xf4f4f2), nape.max(rump).max(vent))
        },
        quill: |q| {
            let (black, white) = (hex(0x16171b).lerp(hex(0x1c2128), step(-0.8, 0.8, q.v)), hex(0xefefed));
            let panel = |from: f32| {
                let from = if q.open { from + 0.17 * (2.0 - q.t) - 0.10 + 0.10 * q.s } else { from };
                black.lerp(white, if q.open { step(from - 0.02, from + 0.02, q.u + 0.03 * q.v) } else { step(from - 0.001, from + 0.001, q.u) })
            };
            match q.row {
                Row::Lesser if !q.open && q.t > 1.5 => black,
                Row::Lesser => panel(if q.open { 0.02 } else { 0.2 }),
                Row::Median => panel(if q.open { 0.10 } else { 0.24 }),
                Row::Greater => panel(if q.open { 0.17 } else { 0.36 }),
                Row::Scapular => edged(q, 0x15161a, 0x1c1e24),
                Row::Tail => white.lerp(hex(0x131417), step(0.70, 0.73, q.s)),
                _ if q.under && matches!(q.row, Row::Primary | Row::Secondary) => hex(0x3a3b40),
                _ => black,
            }
        },
        ..crow()
    }
}

fn ibis() -> Bird {
    Bird {
        head: [0.72, -0.17],
        neck: vec![[-0.166, 0.712, 0.025, 0.027], [-0.138, 0.684, 0.0225, 0.025], [-0.117, 0.642, 0.0225, 0.025], [-0.115, 0.596, 0.026, 0.028], [-0.13, 0.552, 0.032, 0.037], [-0.135, 0.508, 0.046, 0.056], [-0.1, 0.46, 0.075, 0.09]],
        torso: trunk(18.0, [0.42, 0.04], &[[-0.19, 0.01, 0.06, 0.07], [-0.12, 0.0, 0.098, 0.108], [-0.01, -0.005, 0.116, 0.122], [0.09, 0.0, 0.102, 0.104], [0.17, 0.01, 0.072, 0.068], [0.24, 0.015, 0.042, 0.038]]),
        skull: vec![[-0.05, -0.008, 0.016, 0.017], [-0.032, 0.0, 0.025, 0.025], [-0.004, 0.004, 0.032, 0.031], [0.022, -0.004, 0.028, 0.029]],
        eye: Eye { at: [0.02, 0.006, -0.022], yaw: 1.3, pitch: 0.1, r: 0.0085, open: 1.2, slant: 0.0, sink: 0.72, iris: 0x4a2a1c, pupil: Pupil::Round(0.5), rim: 0x1c1917 },
        bill: Bill { at: [-0.008, -0.058], len: 0.255, w: 0.0115, h: 0.0115, low: 0.0095, bend: 1.0, taper: 1.3, hook: 0.0, tip: 0.42, reach: 1.0, upper_col: [0x2c2825, 0x191715], lower_col: [0x2c2825, 0x191715], nare: Some([0.07, 0.25, 0.025, 0.1]), cere: None, ..pigeon().bill },
        wing: Wing { from: -0.105, tip: [0.37, -0.012], low: [-0.45, -0.15], width: 0.04, primaries: 0.18, span: 0.76, chord: 0.31, round: 1.6 },
        tail: Tail { at: [0.372, 0.22], len: 0.15, width: 0.12, spread: 0.08, pitch: -0.22, graded: 0.03, blunt: 0.14 },
        leg: Leg { hip: [0.048, 0.37, 0.04], heel: [0.185, 0.075], foot: 0.0, thigh: [0.05, 0.034, 0.0145], boot: 0.55, r: 0.0112, toes: toes(0.115, PERCHING), toe_r: 0.0088, claw: 0.014, col: 0x6a4644, claw_col: 0x1c1816, web: false },
        lace: Some(0x17140f),
        fur: [0.0, 0.0, 0.028],
        plume: 0.012,
        coat: |l| {
            let bare = step(0.36, 0.37, l.throat + l.rough(60.0, 0.008)).max(l.face()) * if l.along < -0.02 { 1.0 } else { 0.0 };
            let scale = noise(l.p * 220.0) * 0.5 + noise(l.p * Vec3::new(90.0, 320.0, 160.0)) * 0.3;
            let bar = step(0.75, 0.95, (l.throat * 26.0).sin()) * step(0.2, 0.6, l.s.n.z) * step(0.5, 0.6, l.throat);
            let skin = hex(0x1a1716).lerp(hex(0x332d2b), 0.4 + 0.5 * scale).lerp(hex(0x9a5a58), bar * 0.6);
            let dirt = noise(l.p * 7.0) * 0.5 + 0.5;
            pelt(0xd8d4c9, 0xefece4).mix(pelt(0xcabfa9, 0xe2dac8), step(0.55, 0.95, dirt) * 0.5).mix(Pelt::skin(skin), bare)
        },
        quill: |q| match q.row {
            Row::Primary => hex(0xe9e6dd).lerp(hex(0x14120f), if q.open { tipped(q, 0.86) } else { 0.0 }),
            Row::Tertial if q.open => hex(0x1a1714),
            Row::Scapular => hex(0xeae7df),
            _ => edged(q, 0xe3dfd5, 0xece9e1),
        },
        ..pigeon()
    }
}

fn myna() -> Bird {
    Bird {
        head: [0.63, -0.185],
        neck: vec![[-0.18, 0.622, 0.052, 0.054], [-0.172, 0.575, 0.067, 0.071], [-0.146, 0.525, 0.09, 0.1], [-0.1, 0.48, 0.108, 0.118]],
        torso: trunk(38.0, [0.4, 0.02], &[[-0.2, 0.01, 0.075, 0.082], [-0.13, 0.0, 0.115, 0.125], [-0.02, -0.005, 0.132, 0.138], [0.08, 0.0, 0.12, 0.118], [0.17, 0.01, 0.088, 0.082], [0.24, 0.015, 0.052, 0.046]]),
        skull: vec![[-0.066, -0.01, 0.024, 0.024], [-0.044, 0.0, 0.043, 0.041], [-0.008, 0.008, 0.052, 0.049], [0.028, 0.0, 0.048, 0.049]],
        eye: Eye { at: [0.033, 0.008, -0.036], r: 0.0135, iris: 0x8a5a3a, pupil: Pupil::Round(0.45), rim: 0x141212, ..crow().eye },
        ring: Some((0xe0ab1f, 0.95)),
        bill: Bill { at: [-0.012, -0.08], len: 0.08, w: 0.0165, h: 0.0185, low: 0.0125, bend: 0.2, taper: 2.3, hook: 0.1, tip: 0.1, upper_col: [0xd9a41c, 0xe2b232], lower_col: [0xd9a41c, 0xe2b232], nare: Some([0.28, 0.22, 0.05, 0.09]), bristle: None, ..crow().bill },
        wing: Wing { from: -0.09, tip: [0.36, -0.008], low: [-0.45, -0.1], width: 0.046, primaries: 0.24, span: 0.82, chord: 0.36, round: 1.7 },
        tail: Tail { at: [0.288, 0.16], len: 0.3, width: 0.15, spread: 0.08, pitch: -0.52, graded: 0.14, blunt: 0.18 },
        leg: Leg { hip: [0.052, 0.34, 0.03], heel: [0.172, 0.085], foot: 0.0, r: 0.0112, toes: toes(0.098, PERCHING), toe_r: 0.01, claw: 0.024, col: 0xd0a02c, claw_col: 0x6b5a2a, ..crow().leg },
        coat: |l| {
            let n = l.rough(26.0, 0.03);
            let brown = pelt(0x4a372c, 0x5e483a).mix(pelt(0x75523f, 0x916a54), step(0.0, 0.7, -l.up));
            let mut c = brown.mix(pelt(0x2a2524, 0x3a3432), step(-0.05, 0.4, l.throat + n));
            c = c.mix(pelt(0x100f10, 0x1a1919), step(0.36, 0.62, l.throat + n));
            c = c.mix(pelt(0xdcd6cc, 0xefeae2), step(0.15, 0.18, l.along + n * 0.4) * step(0.1, 0.4, -l.up) * (1.0 - l.leg()));
            c
        },
        patch: Some(0xe0ab1f),
        quill: |q| {
            let (dark, white) = (hex(0x1d1613), hex(0xece7de));
            match q.row {
                Row::Primary => white.lerp(dark, step(0.0, 0.03, q.s - if q.open { 0.62 } else { 0.2 })),
                Row::Cover if q.u < 0.96 => white,
                Row::Tail => dark.lerp(white, step(0.0, 0.04, q.s - 0.92 + 0.16 * q.u)),
                _ if q.under => hex(0x6b5a4c),
                Row::Secondary if !q.open && q.u < 0.3 => hex(0x2a1e17).lerp(white, band(0.5, 0.76, 0.015, q.s)),
                Row::Secondary if q.open => dark.lerp(hex(0x231913), step(0.0, 0.4, q.u)),
                Row::Secondary | Row::Greater | Row::Tertial => edged(q, 0x271b15, 0x30231b).lerp(hex(0x33261d), step(0.0, 0.4, q.u)),
                _ => edged(q, 0x3d2c22, 0x483529),
            }
        },
        ..crow()
    }
}

fn cockatoo() -> Bird {
    Bird {
        head: [0.565, -0.175],
        neck: vec![[-0.167, 0.552, 0.062, 0.064], [-0.16, 0.502, 0.077, 0.082], [-0.137, 0.452, 0.096, 0.104], [-0.1, 0.405, 0.11, 0.118]],
        torso: trunk(38.0, [0.31, 0.01], &[[-0.2, 0.01, 0.078, 0.085], [-0.13, 0.0, 0.118, 0.124], [-0.02, -0.005, 0.134, 0.136], [0.08, 0.0, 0.122, 0.118], [0.17, 0.01, 0.09, 0.086], [0.24, 0.015, 0.054, 0.05]]),
        skull: vec![[-0.064, -0.004, 0.034, 0.038], [-0.045, 0.004, 0.052, 0.054], [-0.008, 0.012, 0.064, 0.063], [0.03, 0.0, 0.06, 0.061]],
        blobs: vec![lump(Part::Head, HEAD, [0.034, -0.044, -0.042], [0.025, 0.032, 0.034], 0.025).fur(0.018, 0.35)],
        eye: Eye { at: [0.04, 0.014, -0.034], yaw: 1.25, pitch: 0.1, r: 0.0125, open: 1.3, slant: 0.0, sink: 0.55, iris: 0x1c1310, pupil: Pupil::Round(0.65), rim: 0xd6d9dd },
        ring: Some((0xd3dae2, 1.02)),
        bill: Bill { at: [0.004, -0.078], len: 0.086, w: 0.029, h: 0.046, low: 0.036, bend: 1.9, taper: 1.9, hook: 0.0, tip: 0.07, reach: 0.64, scoop: Some(0.5), upper_col: [0x2a2a2c, 0x3a3a3c], lower_col: [0x2a2a2c, 0x343436], nare: Some([0.12, 0.34, 0.05, 0.1]), cere: Some((0.22, 0.003, 0x3c3c40)), ..pigeon().bill },
        wing: Wing { from: -0.1, tip: [0.38, -0.012], low: [-0.45, -0.15], width: 0.05, primaries: 0.22, span: 0.96, chord: 0.38, round: 1.8 },
        tail: Tail { at: [0.195, 0.15], len: 0.3, width: 0.17, spread: 0.07, pitch: -0.42, graded: 0.05, blunt: 0.2 },
        leg: Leg { hip: [0.056, 0.24, 0.015], heel: [0.078, 0.055], foot: -0.005, thigh: [0.07, 0.056, 0.027], boot: 0.86, r: 0.0165, toes: toes(0.085, YOKED), toe_r: 0.0145, claw: 0.026, col: 0x55504e, claw_col: 0x24211f, web: false },
        crest: Some(0.17),
        fur: [0.015, 0.0235, 0.03],
        plume: 0.016,
        coat: |l| {
            let ear = oval(Vec2::new(l.h.z - 0.008, l.h.y + 0.012), Vec2::ZERO, Vec2::new(0.032, 0.024), 0.7) * l.face();
            pelt(0xe6e4de, 0xf6f5f1).mix(pelt(0xf6d78c, 0xfbe4a6), ear * 0.9)
        },
        quill: |q| {
            let wash = match q.row {
                Row::Tail if q.under => 0.5,
                Row::Primary | Row::Secondary if q.under => 0.42 * step(-0.2, 0.5, q.v) * step(1.0, 0.7, q.s),
                _ => 0.0,
            };
            hex(0xf0eee8).lerp(hex(0xfbd27c), wash)
        },
        ..pigeon()
    }
}

fn streaks(x: f32, along: f32) -> f32 {
    let wander = noise(Vec3::new(x * 30.0, along * 26.0, 7.0)) * step(0.0, 0.03, x.abs());
    step(0.35, 0.6, (x.abs() * 135.0 + wander * 0.9 - 0.9).sin() - 0.35 * noise(Vec3::new(x * 60.0, along * 60.0, 2.0)))
}

fn sparrow() -> Bird {
    Bird {
        head: [0.545, -0.19],
        neck: vec![[-0.185, 0.535, 0.064, 0.066], [-0.178, 0.495, 0.084, 0.088], [-0.155, 0.45, 0.108, 0.116], [-0.115, 0.405, 0.128, 0.136]],
        torso: trunk(25.0, [0.345, 0.0], &[[-0.19, 0.01, 0.085, 0.09], [-0.12, 0.0, 0.135, 0.14], [-0.01, -0.005, 0.152, 0.155], [0.09, 0.0, 0.135, 0.13], [0.18, 0.01, 0.096, 0.088], [0.26, 0.018, 0.052, 0.048]]),
        skull: vec![[-0.068, -0.014, 0.034, 0.032], [-0.046, 0.0, 0.055, 0.051], [-0.006, 0.006, 0.066, 0.059], [0.036, 0.0, 0.062, 0.059]],
        eye: Eye { at: [0.044, 0.008, -0.034], yaw: 1.25, pitch: 0.1, r: 0.0142, open: 1.2, slant: 0.0, sink: 0.72, iris: 0x1c120c, pupil: Pupil::Round(0.7), rim: 0x1c1613 },
        bill: Bill { at: [-0.016, -0.084], len: 0.062, w: 0.024, h: 0.0265, low: 0.0165, bend: 0.16, taper: 2.1, hook: 0.0, tip: 0.05, reach: 0.95, upper_col: [0x1c1a1a, 0x262323], lower_col: [0x1f1d1d, 0x282525], nare: Some([0.2, 0.28, 0.035, 0.05]), bristle: None, ..crow().bill },
        wing: Wing { from: -0.13, tip: [0.40, -0.004], low: [-0.38, -0.05], width: 0.052, primaries: 0.2, span: 0.69, chord: 0.34, round: 1.6 },
        tail: Tail { at: [0.272, 0.18], len: 0.33, width: 0.13, spread: 0.06, pitch: -0.16, graded: -0.05, blunt: 0.14 },
        leg: Leg { hip: [0.052, 0.28, 0.02], heel: [0.135, 0.075], foot: -0.005, thigh: [0.058, 0.044, 0.018], r: 0.0092, toes: toes(0.095, PERCHING), toe_r: 0.0088, claw: 0.026, col: 0x9a6a58, claw_col: 0x5c4438, ..crow().leg },
        fur: [0.017, 0.0235, 0.028],
        plume: 0.017,
        coat: |l| {
            let n = l.rough(34.0, 0.006);
            let mut c = pelt(0x8a847b, 0x9a948b).mix(pelt(0x958f86, 0xa8a299), step(0.0, 0.7, -l.up));
            let back = step(0.2, 0.45, l.up + n * 8.0) * step(0.75, 0.6, l.throat);
            let streak = streaks(l.p.x, l.along);
            c = c.mix(pelt(0x5a3b25, 0x704a30).mix(pelt(0x1a130f, 0x2a1f18), streak), back * step(0.17, 0.13, l.along));
            c = c.mix(pelt(0x3f372f, 0x4c433a), back * step(0.13, 0.17, l.along));
            let (x, y, z) = (l.h.x.abs(), l.h.y + n, l.h.z + n);
            let black = pelt(0x131010, 0x1e1a18);
            let head = step(0.56, 0.72, l.throat).max(l.face());
            let crown = step(0.018, 0.024, y);
            let mut h = pelt(0x8f8982, 0xa19b94);
            let chestnut = step(-0.026, -0.018, z) * step(0.0, 0.008, y - 0.006 + (z - 0.02).max(0.0) * 1.1) * step(0.15, 0.12, z);
            h = h.mix(pelt(0x4f2d1a, 0x673f27), chestnut);
            h = h.mix(pelt(0x625e58, 0x716d67), crown * step(0.046, 0.040, x - 0.016 * step(-0.01, -0.03, z)) * step(0.045, 0.035, z));
            h = h.mix(black, band(-0.008, 0.009, 0.004, y - 0.002) * step(-0.022, -0.028, z) * step(0.012, 0.018, x));
            c = c.mix(h, head);
            let low = ((0.95 - l.throat) / 0.75).clamp(0.0, 1.0);
            let wide = (0.022 + 0.066 * low) * (1.0 - ((low - 0.5) / 0.5).max(0.0).powi(2)).max(0.0).sqrt() + 0.004 * noise(l.p * 90.0);
            let bib = step(0.006, -0.006, x + n - wide) * step(0.14, 0.18, l.throat) * step(-0.012, -0.02, y) * step(0.1, -0.15, l.s.n.z);
            c.mix(black, bib)
        },
        quill: |q| {
            let (dark, rufous, buff) = (hex(0x2a1e16), hex(0x70462c), hex(0x836546));
            let rim = step(0.75, 1.0, q.v.abs().max((q.s - 0.8) * 5.0));
            match q.row {
                _ if q.under && q.row != Row::Tail => hex(0xa39a8e),
                Row::Lesser => hex(0x5c3620).lerp(hex(0x6b4129), q.s),
                Row::Median => hex(0x3a281c).lerp(hex(0xe6e0d3), if q.open { tipped(q, 0.9) * band(0.16, 0.8, 0.09, q.u) } else { tipped(q, 0.8) * band(0.18, 0.66, 0.06, q.u + 0.1 * q.seed) }),
                Row::Greater | Row::Tertial => dark.lerp(rufous, rim),
                Row::Scapular => hex(0x6b472d).lerp(hex(0x1a120d), streaks(q.lane, q.t * 0.22)),
                Row::Tail => dark.lerp(hex(0x4a3a28), rim * 0.5),
                Row::Cover => dark.lerp(buff, 0.12),
                _ => dark.lerp(buff, rim * if q.open { 0.3 } else { 0.7 }),
            }
        },
        ..crow()
    }
}

fn starling() -> Bird {
    Bird {
        head: [0.575, -0.2],
        neck: vec![[-0.195, 0.565, 0.049, 0.05], [-0.187, 0.522, 0.063, 0.067], [-0.161, 0.477, 0.086, 0.096], [-0.115, 0.435, 0.108, 0.118]],
        torso: trunk(30.0, [0.36, 0.01], &[[-0.2, 0.01, 0.07, 0.078], [-0.13, 0.0, 0.115, 0.125], [-0.02, -0.005, 0.138, 0.142], [0.08, 0.0, 0.122, 0.12], [0.17, 0.01, 0.086, 0.082], [0.24, 0.015, 0.05, 0.046]]),
        skull: vec![[-0.074, -0.012, 0.022, 0.021], [-0.048, -0.002, 0.04, 0.035], [-0.008, 0.004, 0.051, 0.044], [0.03, 0.0, 0.048, 0.047]],
        eye: Eye { at: [0.032, 0.006, -0.036], r: 0.0122, iris: 0x1c110b, pupil: Pupil::Round(0.65), rim: 0x0f0e10, ..crow().eye },
        bill: Bill { at: [-0.014, -0.09], len: 0.12, w: 0.0135, h: 0.0145, low: 0.0095, bend: 0.06, hook: 0.0, taper: 1.7, tip: 0.16, upper_col: [0xcfa52c, 0xdcba4c], lower_col: [0x6a747e, 0xdcba4c], fade: [0.2, 0.3], nare: Some([0.2, 0.22, 0.03, 0.08]), bristle: None, ..crow().bill },
        wing: Wing { from: -0.11, tip: [0.40, 0.001], low: [-0.42, -0.1], width: 0.044, primaries: 0.28, span: 0.86, chord: 0.31, round: 1.12 },
        tail: Tail { at: [0.272, 0.165], len: 0.235, width: 0.125, spread: 0.07, pitch: -0.3, graded: -0.02, blunt: 0.1 },
        leg: Leg { hip: [0.052, 0.3, 0.03], heel: [0.15, 0.08], foot: 0.0, thigh: [0.056, 0.04, 0.017], r: 0.009, toes: toes(0.092, PERCHING), toe_r: 0.0088, claw: 0.02, col: 0x946455, claw_col: 0x3a2c26, ..crow().leg },
        fur: [0.014, 0.0235, 0.026],
        plume: 0.013,
        coat: |l| {
            let sheen = noise(l.p * 6.0) + l.s.n.x.abs() * 0.6;
            let base = hex(0x0f1517).lerp(hex(0x12302a), step(-0.2, 0.5, sheen)).lerp(hex(0x1d1830), step(0.15, 0.45, l.throat) * 0.7);
            Pelt::plain(base)
        },
        speckle: Some((0xc9b990, |l| 8000.0 * (1.0 - l.leg()) * (1.0 - 0.8 * step(0.0, 0.9, l.throat)) * (1.0 - 0.7 * l.face()))),
        quill: |q| {
            let dark = hex(0x14181a).lerp(hex(0x173530), if matches!(q.row, Row::Lesser | Row::Median | Row::Scapular) { 0.75 } else { 0.2 });
            let rim = step(0.86, 0.98, q.v.abs().max((q.s - 0.90) * 9.8)) * 0.75;
            let size = 0.8 + 0.3 * q.seed;
            let chevron = step(1.0 - 0.14 * size, 1.0 - 0.10 * size, q.s + 0.10 * q.v.abs()) * step(0.5 * size, 0.4 * size, q.v.abs()) * step(-0.45, -0.4, q.seed);
            match q.row {
                _ if q.under && q.row != Row::Tail => hex(0x3f3d3a).lerp(hex(0x8a7a5e), rim * 0.6),
                Row::Lesser => dark.lerp(hex(0xcdb88f), chevron * 0.7),
                Row::Scapular | Row::Median => dark.lerp(hex(0xcdb88f), chevron),
                Row::Greater | Row::Cover if q.open => dark,
                Row::Tail => dark.lerp(hex(0x9a7c54), step(0.95, 0.98, q.s) * 0.8),
                _ => dark.lerp(hex(0xa5855a), rim * 0.85),
            }
        },
        ..crow()
    }
}
