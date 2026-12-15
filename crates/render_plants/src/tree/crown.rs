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

/// the far level: the trunk and, in leaf, crossed foliage-sprig cards matching near crowns'
/// leafy silhouettes with radial normals (fewer triangles than a revolved shell and no balloon blobs)
pub fn far(b: &mut Builder, t: &Tree, h: &Habit, d: &Def, r: f64, bark: &Paint, f: &Foliage) {
    let (top, cr) = (t.height, t.crown / 2.0);
    let base = t.crown_base.clamp(0.0, top);
    let ch = top - base;
    let trunk_top = if h.leader || ch <= 0.0 { top } else { base + ch * 0.25 };
    b.revolve(t.p, r, 0.0, trunk_top, &[[0.0, 1.0], [1.0, d.taper]], d.lod_far_sides, bark);
    if ch > 0.0 && cr > 0.0 && f.share > 0.0 {
        const CARD_UV: [[f32; 2]; 4] = [[0.0, 0.0], [0.5, 0.0], [0.5, 0.5], [0.0, 0.5]];
        let crown_mid: P3 = [t.p[0], t.p[1], base + ch * 0.45];
        let n_at = |pt: P3| norm3([pt[0] - crown_mid[0], pt[1] - crown_mid[1], (pt[2] - crown_mid[2]) + ch * 0.25]);
        let phase = frac((t.p[0] + t.p[1]) * d.r2[0]) * TAU;
        let rr = cr * f.share.min(1.0) * 1.12;
        let paint = Paint::new(&d.foliage(t), f.leaf);
        for k in 0..3 {
            let a = phase + PI * k as f64 / 3.0;
            let (ca, sa) = (a.cos(), a.sin());
            let p0 = [t.p[0] - ca * rr, t.p[1] - sa * rr, base];
            let p1 = [t.p[0] + ca * rr, t.p[1] + sa * rr, base];
            let p2 = [t.p[0] + ca * rr, t.p[1] + sa * rr, top];
            let p3 = [t.p[0] - ca * rr, t.p[1] - sa * rr, top];
            b.quad_n_uv(p0, p1, p2, p3, [n_at(p0), n_at(p1), n_at(p2), n_at(p3)], CARD_UV, &paint);
        }
        let cz = base + ch * 0.58;
        let (c0, s0) = (phase.cos() * rr, phase.sin() * rr);
        let q0 = [t.p[0] - c0 + s0, t.p[1] - s0 - c0, cz];
        let q1 = [t.p[0] + c0 + s0, t.p[1] + s0 - c0, cz];
        let q2 = [t.p[0] + c0 - s0, t.p[1] + s0 + c0, cz];
        let q3 = [t.p[0] - c0 - s0, t.p[1] - s0 + c0, cz];
        b.quad_n_uv(q0, q1, q2, q3, [n_at(q0), n_at(q1), n_at(q2), n_at(q3)], CARD_UV, &paint);
    }
}

#[allow(clippy::too_many_arguments)]
pub fn tree(b: &mut Builder, t: &Tree, h: &Habit, d: &Def, r: f64, bark: &Paint, f: &Foliage, detail: super::Detail) {
    let mid = detail == super::Detail::Mid;
    let (leaves, leaf) = (f.leaf, f.share);
    let (top, cr) = (t.height, t.crown / 2.0);
    // keep tall crowns from collapsing into thin pancake caps when lidar sets crown_base near top
    let raw_base = t.crown_base.clamp(0.0, top);
    let base = if top > 3.0 && cr > 0.35 && (top - raw_base) < top * 0.30 { top * 0.66 } else { raw_base };
    let ch = top - base;
    let trunk_r = r.max((top * 0.015).min(0.24));
    let trunk_top = if h.leader || ch <= 0.0 { top } else { base + ch * 0.14 };
    trunk(b, t.p, trunk_r, trunk_top, d, bark);
    if ch <= 0.0 || cr <= 0.0 {
        return;
    }
    let phase = frac((t.p[0] + t.p[1]) * d.r2[0]) * TAU;
    let at = |a: f64, rad: f64, z: f64| -> P3 { [t.p[0] + rad * a.cos(), t.p[1] + rad * a.sin(), z] };
    // the trunk's radius at a height (as it tapers to its top)
    let stem = |z: f64| trunk_r * (1.0 - (1.0 - d.taper) * (z / trunk_top.max(f64::EPSILON)).clamp(0.0, 1.0));
    // start main scaffold limbs slightly below the crown base so woody branching reads under the canopy
    let fork_z = (base - trunk_r * 1.1).max(base * 0.84);
    let fork: P3 = [t.p[0], t.p[1], fork_z];
    let mut ends: Vec<P3> = vec![];
    for k in 0..h.limbs {
        let a = phase + TAU * k as f64 / h.limbs as f64;
        let limb_r = stem(fork_z) * (h.limb_share * 1.12).min(0.68);
        let e = at(a, cr * outline(h, h.limb_rise) * h.limb_reach, base + ch * h.limb_rise);
        b.tube(fork, e, limb_r, d.limb_sides, bark);
        ends.push(e);
        // forked secondary sub-branches on near trees give crowns realistic woody structure underneath
        if !mid {
            let sub_rise = (h.limb_rise + 0.24).min(0.86);
            let sub_reach = (h.limb_reach + 0.22).min(0.88);
            for side in [-0.42f64, 0.42f64] {
                let sa = a + side;
                let se = at(sa, cr * outline(h, sub_rise) * sub_reach, base + ch * sub_rise);
                b.tube(e, se, (limb_r * 0.56).max(d.twig), d.limb_sides, bark);
                ends.push(se);
            }
        }
    }
    if h.whorl > 0.0 && !mid {
        let mut z = base;
        let mut ring = 0.0;
        while z < top {
            // keep conifer whorl branches tucked inside the needle envelope so bare limbs support
            // foliage organically rather than poking out past the crown silhouette
            let rad = cr * outline(h, (z - base) / ch) * 0.68;
            for j in 0..h.whorl_branches {
                let a = phase + TAU * j as f64 / h.whorl_branches as f64 + ring * d.golden_angle;
                let e = at(a, rad, z - h.droop * rad);
                b.tube([t.p[0], t.p[1], z], e, stem(z) * h.limb_share * 0.80, d.limb_sides, bark);
                ends.push(e);
            }
            z += h.whorl;
            ring += 1.0;
        }
    }
    // solid inner heart only for distant Mid LOD or unstated habits with no leaf tufts;
    // Near crowns are built entirely from layered leaf-card clusters so no smooth egg shows through
    if (mid && leaf > 0.0 || h.tufts <= 0.0 && leaf >= 1.0) && h.depth > 0.0 {
        let inner = if h.tufts > 0.0 { h.depth * 0.85 } else { h.depth };
        let core: Vec<[f64; 2]> = h.outline.iter().map(|q| [q[0], q[1] * inner]).collect();
        b.revolve(t.p, cr, base, top, &core, d.crown_sides.max(12), &Paint::new("foliage", scale(leaves, h.shade.max(0.68))));
    }
    let raw_tufts = area(h, cr, ch) * h.tufts;
    let all = raw_tufts.clamp(h.tufts_min, h.tufts_max);
    // when a large crown hits the tuft cap, scale card size by sqrt(raw / capped) to preserve cover
    let cap_grow = if raw_tufts > all && all > 0.0 { (raw_tufts / all).sqrt() } else { 1.0 };
    // near cards are fuller to close the crown volume lushly from street and aerial views alike;
    // the mid level uses fewer tufts of larger cards for the same leaf area
    let (n, grow) = if mid { ((all * d.lod_mid_tufts).ceil().max(1.0) as usize, cap_grow * d.lod_mid_tufts.recip().sqrt() * 1.15) } else { (all as usize, cap_grow * 1.62) };
    let crown_mid: P3 = [t.p[0], t.p[1], base + ch * 0.45];
    let inner_depth = if mid { h.depth } else { h.depth * 0.35 };
    for i in 0..n {
        let s = (i as f64 + 0.5) / n as f64;
        let a = phase + i as f64 * d.golden_angle;
        let (q1, q2) = (frac(i as f64 * d.r2[0]), frac(i as f64 * d.r2[1]));
        let depth = inner_depth + (1.0 - inner_depth) * q1;
        let lump = 1.0 + h.lumps * (h.lump_count * a).sin() * (PI * h.lump_count * s + phase).sin();
        // gently dome wide-spread crowns toward their center and break up flat top planes into
        // organic leafy boughs so wide short canopies never read as flat horizontal discs
        let flat_dome = ((cr * 2.0 / ch.max(0.5)) - 1.2).clamp(0.0, 2.0) * 0.14 * (1.0 - depth * depth) * (0.35 + 0.65 * s);
        let bough_z = (q1 - 0.5) * ch * 0.10;
        let c = at(a, cr * outline(h, s) * lump * depth, base + (s + flat_dome) * ch + bough_z);
        if leaf < 1.0 && !mid {
            // out of leaf: a twig to the tuft from the nearest limb's end, or the stem
            let from = ends.iter().copied().min_by(|x, y| dist(*x, c).total_cmp(&dist(*y, c))).unwrap_or([t.p[0], t.p[1], c[2].min(trunk_top)]);
            b.tube(from, c, d.twig, d.limb_sides, bark);
        }
        if q2 < leaf {
            // patchy colour across the crown with sunlit-top to shaded-interior depth gradient
            let colour = f.colour(frac(i as f64 * d.r2[1] + d.r2[0]));
            let inner_shade = h.shade.max(0.58);
            let tone = (inner_shade + (1.0 - inner_shade) * depth) * (0.82 + 0.32 * s) * (0.90 + 0.20 * q1);
            let max_card = (cr.min(ch * 0.85) * 1.55).max(0.58);
            let size_var = 0.84 + 0.32 * q1;
            let card_scale = grow * size_var * (h.card.min(max_card) / h.card.max(f64::EPSILON));
            cards(b, c, crown_mid, ch, h, card_scale, a + q2 * TAU, i, &Paint::new(&d.foliage(t), scale(colour, tone)));
        }
    }
}

fn dist(a: P3, b: P3) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

fn norm3(v: P3) -> P3 {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(f64::EPSILON);
    [v[0] / l, v[1] / l, v[2] / l]
}

/// a tuft: cards crossed round its centre, turned by `yaw`, carrying smooth radial crown normals
/// blended with each card's own facing so canopies shade volumetrically without harsh X-seams
#[allow(clippy::too_many_arguments)]
fn cards(b: &mut Builder, c: P3, crown_mid: P3, ch: f64, h: &Habit, grow: f64, yaw: f64, seed: usize, paint: &Paint) {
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
        let face_n = norm3([u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]]);
        let (hu, hv) = if h.hang { (wid / 2.0, len) } else { (len / 2.0, wid / 2.0) };
        let off = if h.hang { 0.0 } else { -1.0 };
        let p = |su: f64, sv: f64| [c[0] + u[0] * su * hu + v[0] * sv * hv, c[1] + u[1] * su * hu + v[1] * sv * hv, c[2] + u[2] * su * hu + v[2] * sv * hv];
        let n_at = |pt: P3| -> P3 {
            let rad = norm3([pt[0] - crown_mid[0], pt[1] - crown_mid[1], (pt[2] - crown_mid[2]) + ch * 0.22]);
            let sign = if face_n[0] * rad[0] + face_n[1] * rad[1] + face_n[2] * rad[2] >= 0.0 { 1.0 } else { -1.0 };
            norm3([rad[0] * 0.8 + face_n[0] * sign * 0.2, rad[1] * 0.8 + face_n[1] * sign * 0.2, rad[2] * 0.8 + face_n[2] * sign * 0.2])
        };
        let (p0, p1, p2, p3) = (p(-1.0, off), p(1.0, off), p(1.0, 1.0), p(-1.0, 1.0));
        b.quad_n_uv(p0, p1, p2, p3, [n_at(p0), n_at(p1), n_at(p2), n_at(p3)], crate::sprig_uv(seed.wrapping_mul(3) + k), paint);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn near_crown_omits_opaque_core_and_uses_radial_card_normals() {
        let mut b = Builder::new(None);
        let h = Habit {
            kind: "crown".into(),
            outline: vec![[0.0, 0.0], [0.5, 1.0], [1.0, 0.0]],
            limbs: 4,
            limb_reach: 0.6,
            limb_rise: 0.5,
            limb_share: 0.4,
            tufts: 1.0,
            tufts_min: 10.0,
            tufts_max: 50.0,
            cards: 2,
            card: 1.0,
            card_width: 0.6,
            depth: 0.55,
            shade: 0.55,
            ..Default::default()
        };
        let d = Def {
            trunk_sides: 8,
            limb_sides: 4,
            crown_sides: 8,
            trunk_unstated: 0.12,
            flare: [0.4, 0.06],
            taper: 0.6,
            twig: 0.015,
            golden_angle: 2.399963229728653,
            r2: [0.7548776662466927, 0.5698402909980532],
            leaf: Default::default(),
            autumn: Default::default(),
            blossom: Default::default(),
            bark: Default::default(),
            genus: Default::default(),
            leaf_shape: [("broadleaved".into(), "oval".into())].into_iter().collect(),
            unstated: "unstated".into(),
            lod_mid_tufts: 0.25,
            lod_far_sides: 5,
            habit: Default::default(),
        };
        let t = Tree { p: [0.0, 0.0], height: 10.0, crown: 6.0, crown_base: 2.5, leaf: "broadleaved".into(), species: String::new(), genus: String::new(), leaf_cycle: String::new(), trunk: 0.3, form: "round".into(), form_from: String::new(), profile: vec![], source: String::new(), inferred: false, filled_by: String::new() };
        let bark = Paint::new("bark", [95, 75, 55]);
        let fol = Foliage { share: 1.0, leaf: [62, 105, 42], turned: None };
        tree(&mut b, &t, &h, &d, 0.15, &bark, &fol, super::super::Detail::Near);
        let pieces = b.finish();
        // no solid opaque "foliage" egg on Detail::Near; only "bark" and cut-out "foliage/oval"
        assert!(pieces.iter().all(|p| p.material != "foliage"));
        let leaves = pieces.iter().find(|p| p.material == "foliage/oval").expect("leaf cards");
        // smooth radial normals differ across corners of a leaf card
        assert_ne!(leaves.mesh.normals[0], leaves.mesh.normals[1]);
    }
}
