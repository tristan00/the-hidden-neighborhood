//! A barrier form's parts along a run (defs/render/barriers.toml [form]): a slab with its coping,
//! posts, rails, bars or pickets, a wire mesh, a hedge's rounded body or a road barrier's profile;
//! what is zero is not drawn.

use crate::barriers::Def;
use render_kit::plane::dir;
use render_kit::{Builder, Paint, Pt};
use serde::Deserialize;

#[derive(Deserialize, Default, Clone)]
#[serde(deny_unknown_fields, default)]
pub struct Form {
    /// a solid slab this thick from the foot to the top
    pub slab: f64,
    /// square posts this wide, this far apart (and at each end)
    pub post: f64,
    pub spacing: f64,
    /// horizontal rails at these shares of the height, this tall and as thick as `rail_depth`
    pub rails: Vec<f64>,
    pub rail: f64,
    pub rail_depth: f64,
    /// vertical bars or pickets this wide, with this gap between them; pointed pickets rise
    /// `point` over the top
    pub bar: f64,
    pub gap: f64,
    pub point: f64,
    /// how thick a bar or picket is across the line (0: as wide as `bar`, square)
    pub bar_depth: f64,
    /// a diamond wire mesh of this cell (drawn coarser than real fabric so it reads at a distance)
    /// with wires this wide
    pub mesh: f64,
    pub wire: f64,
    /// a coping on top of a slab: this much wider each side, this tall
    pub coping: [f64; 2],
    /// a rounded top: the corners cut this far (a hedge)
    pub round: f64,
    /// a cross-section profile across the line: (offset, share of the height) pairs, closed (a
    /// jersey barrier)
    pub profile: Vec<[f64; 2]>,
}

/// points at a pitch along a polyline (from its start, and its end): (point, direction)
fn every(run: &[Pt], pitch: f64, ends: bool, end_share: f64) -> Vec<(Pt, Pt)> {
    let mut out = vec![];
    let mut next = if ends { 0.0 } else { pitch / 2.0 };
    let mut along = 0.0;
    let mut last = None;
    for s in run.windows(2) {
        let Some((u, len)) = dir(s[0], s[1]) else { continue };
        while next <= along + len {
            let t = next - along;
            out.push(([s[0][0] + u[0] * t, s[0][1] + u[1] * t], u));
            next += pitch;
        }
        along += len;
        last = Some((s[1], u));
    }
    if let Some(l) = last.filter(|_| ends) {
        if out.last().is_none_or(|(p, _)| (p[0] - l.0[0]).hypot(p[1] - l.0[1]) > pitch * end_share) {
            out.push(l);
        }
    }
    out
}

/// a form's parts along a run, from z0 to z1 (a hedge as thick as `measured` where the map says)
#[allow(clippy::too_many_arguments)]
pub fn parts(b: &mut Builder, run: &[Pt], f: &Form, z0: f64, z1: f64, measured: Option<f64>, d: &Def, paint: &Paint) {
    if z1 <= z0 {
        return;
    }
    let h = z1 - z0;
    if f.profile.len() >= 3 {
        let prof: Vec<[f64; 2]> = f.profile.iter().map(|q| [q[0], z0 + q[1] * h]).collect();
        for s in run.windows(2) {
            b.extrude(s[0], s[1], &prof, paint);
        }
    }
    if f.slab > 0.0 {
        // a hedge is as thick as measured; a built slab as the def says
        let t = if f.round > 0.0 { measured.unwrap_or(f.slab) } else { f.slab };
        for s in run.windows(2) {
            if f.round > 0.0 {
                let r = f.round.min(t / 2.0).min(h / 2.0);
                let w = t / 2.0;
                b.extrude(s[0], s[1], &[[-w, z0], [w, z0], [w, z1 - r], [w - r, z1], [r - w, z1], [-w, z1 - r]], paint);
            } else if f.coping[1] > 0.0 && h > f.coping[1] {
                b.bar(s[0], s[1], t, z0, z1 - f.coping[1], paint);
                b.bar(s[0], s[1], t + 2.0 * f.coping[0], z1 - f.coping[1], z1, paint);
            } else {
                b.bar(s[0], s[1], t, z0, z1, paint);
            }
        }
    }
    if f.post > 0.0 && f.spacing > 0.0 {
        for (p, u) in every(run, f.spacing, true, d.end_post_share) {
            b.boxy(p, u, f.post, f.post, z0, z1, paint);
        }
    }
    for share in &f.rails {
        let zc = z0 + h * share;
        let (r0, r1) = ((zc - f.rail / 2.0).max(z0), (zc + f.rail / 2.0).min(z1));
        if r1 > r0 {
            for s in run.windows(2) {
                b.bar(s[0], s[1], f.rail_depth, r0, r1, paint);
            }
        }
    }
    if f.bar > 0.0 {
        let depth = if f.bar_depth > 0.0 { f.bar_depth } else { f.bar };
        for (p, u) in every(run, f.bar + f.gap, false, d.end_post_share) {
            b.boxy(p, u, f.bar, depth, z0, z1, paint);
            if f.point > 0.0 {
                let (a, e) = ([p[0] - u[0] * f.bar / 2.0, p[1] - u[1] * f.bar / 2.0], [p[0] + u[0] * f.bar / 2.0, p[1] + u[1] * f.bar / 2.0]);
                b.tri([a[0], a[1], z1], [e[0], e[1], z1], [p[0], p[1], z1 + f.point], paint);
            }
        }
    }
    if f.mesh > 0.0 && f.wire > 0.0 {
        for s in run.windows(2) {
            mesh(b, s[0], s[1], z0, z1, f.mesh, f.wire, paint);
        }
    }
}

/// a diamond wire mesh in the vertical plane of a segment: wires at +-45 degrees `cell` apart
#[allow(clippy::too_many_arguments)]
fn mesh(b: &mut Builder, a: Pt, e: Pt, z0: f64, z1: f64, cell: f64, wire: f64, paint: &Paint) {
    let Some((u, len)) = dir(a, e) else { return };
    let h = z1 - z0;
    let at = |s: f64, z: f64| [a[0] + u[0] * s, a[1] + u[1] * s, z0 + z];
    let half = wire / std::f64::consts::SQRT_2;
    let mut c = -h;
    while c < len {
        for up in [true, false] {
            // the wire s = c + z (up) or s = c + h - z (down), clipped to 0 <= s <= len
            let (za, zb) = if up { ((-c).max(0.0), (len - c).min(h)) } else { ((c + h - len).max(0.0), (c + h).min(h)) };
            if zb - za <= 0.0 {
                continue;
            }
            let s = |z: f64| if up { c + z } else { c + h - z };
            // a thin band: its two edges offset along the line by the wire's width
            b.quad(at(s(za) - half, za), at(s(za) + half, za), at(s(zb) + half, zb), at(s(zb) - half, zb), paint);
        }
        c += cell;
    }
}
