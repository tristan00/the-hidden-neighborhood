use std::collections::HashMap;
use std::sync::LazyLock;

use bevy::prelude::*;

use super::bird::*;
use super::pelt::*;
use super::sdf::Part;

static BIRDS: LazyLock<HashMap<String, Bird>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../../assets/data/creatures/birds.json")).expect("birds.json")
});

pub fn spec(id: &str) -> Option<Bird> {
    let mut b = BIRDS.get(id)?.clone();
    match id {
        "rock_pigeon" => (b.coat, b.quill) = (pigeon_coat, pigeon_quill),
        "american_crow" => {
            b.coat = |l| pelt(0x131318, 0x1c1c23).mix(pelt(0x17161f, 0x221f2d), step(0.1, 0.8, l.up) * 0.8);
            b.quill = |q| corvid(q, 0x15151b, 0x1d1b26);
        }
        "carrion_crow" => {
            b.coat = |l| pelt(0x131517, 0x1c1f21).mix(pelt(0x131b1c, 0x1a2424), step(0.1, 0.8, l.up) * 0.8);
            b.quill = |q| corvid(q, 0x141618, 0x1a2222);
        }
        "herring_gull" => {
            b.coat = |l| gull_coat(l, 0x8f9aa6);
            b.quill = |q| gull_quill(q, 0x8f9aa6, 0.02, false);
        }
        "ring_billed_gull" => {
            b.coat = |l| gull_coat(l, 0xacb5be);
            b.quill = |q| gull_quill(q, 0xabb4bd, 0.04, false);
        }
        "silver_gull" => {
            b.coat = |l| gull_coat(l, 0xbcc3ca);
            b.quill = |q| gull_quill(q, 0xbcc3ca, 0.0, true);
        }
        "eurasian_magpie" => {
            b.trim = Some(pied_trim);
            b.coat = pied_coat;
            b.quill = |q| pied_quill(q, hex(0x16344f), hex(0x123a2c));
        }
        "black_billed_magpie" => {
            b.trim = Some(pied_trim);
            b.coat = pied_coat;
            b.quill = |q| pied_quill(q, hex(0x14484a), hex(0x14261a));
        }
        "australian_magpie" => (b.coat, b.quill) = (butcher_coat, butcher_quill),
        "australian_white_ibis" => (b.coat, b.quill) = (ibis_coat, ibis_quill),
        "common_myna" => (b.coat, b.quill) = (myna_coat, myna_quill),
        "sulphur_crested_cockatoo" => (b.coat, b.quill) = (cockatoo_coat, cockatoo_quill),
        "house_sparrow" => (b.coat, b.quill) = (sparrow_coat, sparrow_quill),
        "european_starling" => {
            b.coat = starling_coat;
            b.speckle = Some((0xc9b990, |l| 8000.0 * (1.0 - l.leg()) * (1.0 - 0.8 * step(0.0, 0.9, l.throat)) * (1.0 - 0.7 * l.face())));
            b.quill = starling_quill;
        }
        _ => return None,
    }
    Some(b)
}

fn edged(q: &Quill, web: u32, edge: u32) -> Vec3 {
    hex(web).lerp(hex(edge), step(0.72, 0.95, q.v.abs().max((q.s - 0.75) * 4.0)))
}

fn tipped(q: &Quill, from: f32) -> f32 {
    step(from - 0.02, from + 0.02, q.s + 0.05 * (q.v * q.v - 0.3))
}

fn corvid(q: &Quill, web: u32, sheen: u32) -> Vec3 {
    hex(web).lerp(hex(sheen), step(0.7, 1.0, q.v.abs().max((q.s - 0.75) * 4.0)) * if q.under { 0.0 } else { 1.0 }) * if q.row == Row::Tail { 0.7 } else { 1.0 }
}

fn pigeon_coat(l: &Spot) -> Pelt {
    let mut c = pelt(0x7c838e, 0x8a919b).mix(pelt(0x868d98, 0x979ea8), step(0.2, 0.8, -l.up));
    c = c.mix(pelt(0x9aa1a9, 0xaab0b7), step(0.12, 0.2, l.along)).mix(pelt(0x676e79, 0x747b86), step(0.24, 0.3, l.along));
    let n = l.rough(16.0, 0.10);
    let neck = step(0.24, 0.44, l.throat + n) * (1.0 - l.face());
    let sheen = step(0.44, 0.74, l.throat + n + noise(l.p * 70.0) * 0.12 - l.s.n.x.abs() * 0.12);
    let gloss = pelt(0x574563, 0x83618c).mix(pelt(0x2f5a50, 0x5f9c84), sheen);
    c = c.mix(gloss, neck * step(1.02, 0.86, l.throat));
    c.mix(pelt(0x505763, 0x5d6471), step(0.84, 0.98, l.throat).max(l.face()))
}

fn pigeon_quill(q: &Quill) -> Vec3 {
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

fn pied_trim(l: &Spot) -> f32 {
    let edge = (l.along + 0.092 - 0.075 * l.up).abs().min((l.along - 0.121).abs());
    0.35 + 0.65 * step(0.02, 0.06, edge).min(step(0.1, 0.25, (l.s.is(Part::Leg) - 0.75).abs()))
}

fn pied_coat(l: &Spot) -> Pelt {
    let n = l.rough(40.0, 0.002);
    let belly = step(0.0, 0.002, l.along + 0.092 - 0.075 * l.up + n) * step(0.122, 0.12, l.along + n) * step(0.16, 0.12, l.up + n * 5.0);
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

fn butcher_coat(l: &Spot) -> Pelt {
    let n = l.rough(34.0, 0.02);
    let nape = step(-0.003, 0.003, l.h.z - 0.012 + 0.25 * n) * step(0.44, 0.46, l.throat + n) * step(1.45, 1.35, l.throat) * step(0.10, 0.14, l.s.n.z + l.s.n.y * 0.3) * step(0.046, 0.042, l.h.y + n * 0.3);
    let rump = step(0.195, 0.205, l.along + n * 0.1) * step(-0.1, 0.1, l.up);
    let vent = step(0.15, 0.17, l.along + n * 0.3) * (1.0 - l.leg());
    pelt(0x15161a, 0x212228).mix(pelt(0xe2e2e0, 0xf4f4f2), nape.max(rump).max(vent))
}

fn butcher_quill(q: &Quill) -> Vec3 {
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
}

fn ibis_coat(l: &Spot) -> Pelt {
    let bare = step(0.36, 0.37, l.throat + l.rough(60.0, 0.008)).max(l.face()) * if l.along < -0.02 { 1.0 } else { 0.0 };
    let scale = noise(l.p * 220.0) * 0.5 + noise(l.p * Vec3::new(90.0, 320.0, 160.0)) * 0.3;
    let bar = step(0.75, 0.95, (l.throat * 26.0).sin()) * step(0.2, 0.6, l.s.n.z) * step(0.5, 0.6, l.throat);
    let skin = hex(0x1a1716).lerp(hex(0x332d2b), 0.4 + 0.5 * scale).lerp(hex(0x9a5a58), bar * 0.6);
    let dirt = noise(l.p * 7.0) * 0.5 + 0.5;
    pelt(0xd8d4c9, 0xefece4).mix(pelt(0xcabfa9, 0xe2dac8), step(0.55, 0.95, dirt) * 0.5).mix(Pelt::skin(skin), bare)
}

fn ibis_quill(q: &Quill) -> Vec3 {
    match q.row {
        Row::Primary => hex(0xe9e6dd).lerp(hex(0x14120f), if q.open { tipped(q, 0.86) } else { 0.0 }),
        Row::Tertial if q.open => hex(0x1a1714),
        Row::Scapular => hex(0xeae7df),
        _ => edged(q, 0xe3dfd5, 0xece9e1),
    }
}

fn myna_coat(l: &Spot) -> Pelt {
    let n = l.rough(26.0, 0.03);
    let brown = pelt(0x4a372c, 0x5e483a).mix(pelt(0x75523f, 0x916a54), step(0.0, 0.7, -l.up));
    let mut c = brown.mix(pelt(0x2a2524, 0x3a3432), step(-0.05, 0.4, l.throat + n));
    c = c.mix(pelt(0x100f10, 0x1a1919), step(0.36, 0.62, l.throat + n));
    c.mix(pelt(0xdcd6cc, 0xefeae2), step(0.15, 0.18, l.along + n * 0.4) * step(0.1, 0.4, -l.up) * (1.0 - l.leg()))
}

fn myna_quill(q: &Quill) -> Vec3 {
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
}

fn cockatoo_coat(l: &Spot) -> Pelt {
    let ear = oval(Vec2::new(l.h.z - 0.008, l.h.y + 0.012), Vec2::ZERO, Vec2::new(0.032, 0.024), 0.7) * l.face();
    pelt(0xe6e4de, 0xf6f5f1).mix(pelt(0xf6d78c, 0xfbe4a6), ear * 0.9)
}

fn cockatoo_quill(q: &Quill) -> Vec3 {
    let wash = match q.row {
        Row::Tail if q.under => 0.5,
        Row::Primary | Row::Secondary if q.under => 0.42 * step(-0.2, 0.5, q.v) * step(1.0, 0.7, q.s),
        _ => 0.0,
    };
    hex(0xf0eee8).lerp(hex(0xfbd27c), wash)
}

fn streaks(x: f32, along: f32) -> f32 {
    let wander = noise(Vec3::new(x * 30.0, along * 26.0, 7.0)) * step(0.0, 0.03, x.abs());
    step(0.35, 0.6, (x.abs() * 135.0 + wander * 0.9 - 0.9).sin() - 0.35 * noise(Vec3::new(x * 60.0, along * 60.0, 2.0)))
}

fn sparrow_coat(l: &Spot) -> Pelt {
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
}

fn sparrow_quill(q: &Quill) -> Vec3 {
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
}

fn starling_coat(l: &Spot) -> Pelt {
    let sheen = noise(l.p * 6.0) + l.s.n.x.abs() * 0.6;
    let base = hex(0x0f1517).lerp(hex(0x12302a), step(-0.2, 0.5, sheen)).lerp(hex(0x1d1830), step(0.15, 0.45, l.throat) * 0.7);
    Pelt::plain(base)
}

fn starling_quill(q: &Quill) -> Vec3 {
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
}
