use std::collections::HashMap;
use std::sync::LazyLock;

use bevy::prelude::*;

use super::pelt::*;
use super::quad::*;
use super::sdf::Part;

static MAMMALS: LazyLock<HashMap<String, Quad>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../../assets/data/creatures/mammals.json")).expect("mammals.json")
});

pub fn spec(id: &str) -> Option<Quad> {
    let mut q = MAMMALS.get(id)?.clone();
    q.coat = match id {
        "raccoon" => raccoon_coat,
        "red_fox" => fox_coat,
        "brown_rat" => rat_coat,
        "virginia_opossum" => opossum_coat,
        "brushtail_possum" => brushtail_coat,
        "stone_marten" => marten_coat,
        "grey_squirrel" => squirrel_coat,
        "striped_skunk" => skunk_coat,
        "european_hedgehog" => hedgehog_coat,
        "eurasian_badger" => badger_coat,
        "common_ringtail_possum" => ringtail_coat,
        "labrador" => labrador_coat,
        "terrier" => terrier_coat,
        "tabby cat" => tabby_coat,
        "black cat" => black_cat_coat,
        _ => return None,
    };
    let rump = q.torso.last().unwrap();
    let length = rump[0] + rump[3].min((rump[1] - rump[2]) * 0.5) - (q.head[1] + q.nose.at[1] - q.nose.r[2]);
    Some(q.scaled(1.0 / length))
}

fn grizzle(l: &Look, base: u32, pale: u32, dark: u32, share: f32) -> Pelt {
    let pick = step(-0.12, 0.12, noise(l.p * 330.0) + share);
    Pelt { base: hex(base), tip: hex(dark).lerp(hex(pale), pick), bare: 0.0 }
}

fn raccoon_coat(l: &Look) -> Pelt {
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
}

fn fox_coat(l: &Look) -> Pelt {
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
        let tear = oval(Vec2::new(z + 0.122, y - 0.004 + (z + 0.122) * -0.22), Vec2::ZERO, Vec2::new(0.034, 0.0065), 0.5) * step(0.006, 0.014, x);
        h = h.mix(pelt(0x2a1b13, 0x3d281b), tear * 0.9);
        h = h.mix(pelt(0x7a4222, 0x94562c), step(0.012, 0.004, x) * step(-0.09, -0.14, z) * step(-0.03, -0.015, y) * 0.5);
        c = c.mix(h, f);
    }
    c
}

fn rat_coat(l: &Look) -> Pelt {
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
}

fn opossum_coat(l: &Look) -> Pelt {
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
}

fn brushtail_coat(l: &Look) -> Pelt {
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
}

fn marten_coat(l: &Look) -> Pelt {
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
}

fn squirrel_coat(l: &Look) -> Pelt {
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
}

fn skunk_coat(l: &Look) -> Pelt {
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
}

fn hedgehog_coat(l: &Look) -> Pelt {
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
}

fn badger_coat(l: &Look) -> Pelt {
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
}

fn ringtail_coat(l: &Look) -> Pelt {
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
}

fn labrador_coat(l: &Look) -> Pelt {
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
}

fn terrier_coat(l: &Look) -> Pelt {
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
}

fn tabby_coat(l: &Look) -> Pelt {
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

fn black_cat_coat(l: &Look) -> Pelt {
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
}

pub fn spiny(l: &Look) -> f32 {
    let torso = l.is(Part::Torso) + l.is(Part::Neck) + l.is(Part::Head);
    let front = -0.235 - 0.02 * noise(l.p * 60.0) - 0.04 * step(0.3, 0.9, l.up);
    step(0.5, 0.75, torso) * step(0.135, 0.16, l.p.y + noise(l.p * 26.0) * 0.016 + (l.p.z + 0.13).min(0.0) * 0.7) * step(front - 0.02, front + 0.01, l.p.z + noise(l.p * 70.0) * 0.02)
}
