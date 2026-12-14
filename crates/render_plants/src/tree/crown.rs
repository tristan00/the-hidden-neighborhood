//! A crown habit: a trunk from its root flare, limbs and whorls, and leaf cards in tufts over the
//! crown's envelope. Tufts are spread by the divergence angle round the crown and an R2 sequence
//! (Roberts 2018) in depth and turn, so a crown is the same every time it is drawn; each tree's
//! position turns its pattern so neighbours differ.

use super::{Def, Foliage, Habit};
use map::schema::Tree;
use render_kit::{scale, Builder, Paint, Pt, P3};
use std::f64::consts::{PI, TAU};

/// the envelope's radius as a share of half the crown at height share t
pub fn outline(h: &Habit, t: f64) -> f64 {
    let o = &h.outline;
    if t <= o[0][0] {
        return o[0][1];
    }
    for w in o.windows(2) {
        if t <= w[1][0] {
            let u = (t - w[0][0]) / (w[1][0] - w[0][0]);
            return w[0][1] + (w[1][1] - w[0][1]) * u;
        }
    }
    o[o.len() - 1][1]
}

/// the envelope's lateral area (m2): the outline's bands as frusta
pub fn area(h: &Habit, cr: f64, ch: f64) -> f64 {
    h.outline.windows(2).map(|w| PI * cr * (w[0][1] + w[1][1]) * ((cr * (w[1][1] - w[0][1])).powi(2) + (ch * (w[1][0] - w[0][0])).powi(2)).sqrt()).sum()
}

fn frac(x: f64) -> f64 {
    x - x.floor()
}

/// the trunk: a tapering round stem from the ground to `top`, its foot flared
pub fn trunk(b: &mut Builder, p: Pt, r: f64, top: f64, d: &Def, bark: &Paint) {
    let foot = r * (1.0 + d.flare[0]);
    b.revolve(p, foot, 0.0, top, &[[0.0, 1.0], [d.flare[1], 1.0 / (1.0 + d.flare[0])], [1.0, d.taper / (1.0 + d.flare[0])]], d.trunk_sides, bark);
}

/// the far level: the trunk and, in leaf, the crown's envelope in its mean colour, both with few
/// sides; out of leaf the trunk alone (a line)
pub fn far(b: &mut Builder, t: &Tree, h: &Habit, d: &Def, r: f64, bark: &Paint, f: &Foliage) {
    let (top, cr) = (t.height, t.crown / 2.0);
    let base = t.crown_base.clamp(0.0, top);
    let trunk_top = if h.leader || top - base <= 0.0 { top } else { base };
    b.revolve(t.p, r, 0.0, trunk_top, &[[0.0, 1.0], [1.0, d.taper]], d.lod_far_sides, bark);
    if top - base > 0.0 && cr > 0.0 && f.share > 0.0 {
        let shell: Vec<[f64; 2]> = h.outline.iter().map(|q| [q[0], q[1] * f.share.min(1.0)]).collect();
        b.revolve(t.p, cr, base, top, &shell, d.lod_far_sides, &Paint::new(&d.foliage(t), f.leaf));
    }
}

#[allow(clippy::too_many_arguments)]
pub fn tree(b: &mut Builder, t: &Tree, h: &Habit, d: &Def, r: f64, bark: &Paint, f: &Foliage, detail: super::Detail) {
    let mid = detail == super::Detail::Mid;
    let (leaves, leaf) = (f.leaf, f.share);
    let (top, cr) = (t.height, t.crown / 2.0);
    let base = t.crown_base.clamp(0.0, top);
    let ch = top - base;
    let trunk_top = if h.leader || ch <= 0.0 { top } else { base };
    trunk(b, t.p, r, trunk_top, d, bark);
    if ch <= 0.0 || cr <= 0.0 {
        return;
    }
    let phase = frac((t.p[0] + t.p[1]) * d.r2[0]) * TAU;
    let at = |a: f64, rad: f64, z: f64| -> P3 { [t.p[0] + rad * a.cos(), t.p[1] + rad * a.sin(), z] };
    // the trunk's radius at a height (as it tapers to its top)
    let stem = |z: f64| r * (1.0 - (1.0 - d.taper) * (z / trunk_top).clamp(0.0, 1.0));
    let fork: P3 = [t.p[0], t.p[1], base];
    let mut ends: Vec<P3> = vec![];
    for k in 0..h.limbs {
        let a = phase + TAU * k as f64 / h.limbs as f64;
        let e = at(a, cr * outline(h, h.limb_rise) * h.limb_reach, base + ch * h.limb_rise);
        b.tube(fork, e, stem(base) * h.limb_share, d.limb_sides, bark);
        ends.push(e);
    }
    if h.whorl > 0.0 && !mid {
        let mut z = base;
        let mut ring = 0.0;
        while z < top {
            let rad = cr * outline(h, (z - base) / ch);
            for j in 0..h.whorl_branches {
                let a = phase + TAU * j as f64 / h.whorl_branches as f64 + ring * d.golden_angle;
                let e = at(a, rad, z - h.droop * rad);
                b.tube([t.p[0], t.p[1], z], e, stem(z) * h.limb_share, d.limb_sides, bark);
                ends.push(e);
            }
            z += h.whorl;
            ring += 1.0;
        }
    }
    if (leaf >= 1.0 || mid && leaf > 0.0) && h.depth > 0.0 {
        // the crown's dense heart, shaded as its innermost tufts: no daylight through the middle
        let core: Vec<[f64; 2]> = h.outline.iter().map(|q| [q[0], q[1] * h.depth]).collect();
        b.revolve(t.p, cr, base, top, &core, d.crown_sides, &Paint::new("foliage", scale(leaves, h.shade)));
    }
    let all = (area(h, cr, ch) * h.tufts).clamp(h.tufts_min, h.tufts_max);
    // the mid level: fewer tufts of larger cards, the same leaf area
    let (n, grow) = if mid { ((all * d.lod_mid_tufts).ceil().max(1.0) as usize, d.lod_mid_tufts.recip().sqrt()) } else { (all as usize, 1.0) };
    for i in 0..n {
        let s = (i as f64 + 0.5) / n as f64;
        let a = phase + i as f64 * d.golden_angle;
        let (q1, q2) = (frac(i as f64 * d.r2[0]), frac(i as f64 * d.r2[1]));
        let depth = h.depth + (1.0 - h.depth) * q1;
        let lump = 1.0 + h.lumps * (h.lump_count * a).sin() * (PI * h.lump_count * s + phase).sin();
        let c = at(a, cr * outline(h, s) * lump * depth, base + s * ch);
        if leaf < 1.0 && !mid {
            // out of leaf: a twig to the tuft from the nearest limb's end, or the stem
            let from = ends.iter().copied().min_by(|x, y| dist(*x, c).total_cmp(&dist(*y, c))).unwrap_or([t.p[0], t.p[1], c[2].min(trunk_top)]);
            b.tube(from, c, d.twig, d.limb_sides, bark);
        }
        if q2 < leaf {
            // the colour patchy across the crown: by the tuft's turn in the R2 sequence
            let colour = f.colour(frac(i as f64 * d.r2[1] + d.r2[0]));
            cards(b, c, h, grow, a + q2 * TAU, &Paint::new(&d.foliage(t), scale(colour, h.shade + (1.0 - h.shade) * depth)));
        }
    }
}

fn dist(a: P3, b: P3) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// a tuft: cards crossed round its centre, turned by `yaw`; hanging cards drop from it
fn cards(b: &mut Builder, c: P3, h: &Habit, grow: f64, yaw: f64, paint: &Paint) {
    let (len, wid) = (h.card * grow, h.card * grow * h.card_width);
    for k in 0..h.cards {
        let a = yaw + PI * k as f64 / h.cards as f64;
        let across = [a.cos(), a.sin(), 0.0];
        let (u, v): (P3, P3) = if h.hang {
            (across, [0.0, 0.0, -1.0])
        } else {
            // each card tilted a different way between flat and upright
            let e = PI / 2.0 * (k as f64 + 0.5) / h.cards as f64;
            (across, [-a.sin() * e.cos(), a.cos() * e.cos(), e.sin()])
        };
        let (hu, hv) = if h.hang { (wid / 2.0, len) } else { (len / 2.0, wid / 2.0) };
        let off = if h.hang { 0.0 } else { -1.0 };
        let p = |su: f64, sv: f64| [c[0] + u[0] * su * hu + v[0] * sv * hv, c[1] + u[1] * su * hu + v[1] * sv * hv, c[2] + u[2] * su * hu + v[2] * sv * hv];
        b.quad(p(-1.0, off), p(1.0, off), p(1.0, 1.0), p(-1.0, 1.0), paint);
    }
}
