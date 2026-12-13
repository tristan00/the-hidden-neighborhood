//! Barriers drawn by their form (defs/viewer.toml [barrier.form]): a slab with its coping, posts,
//! rails, bars or pickets, a wire mesh, a hedge's rounded body or a road barrier's profile, over a
//! plinth where the map has one; coloured by material. Gate spans are drawn in the gate colour. A
//! form the map leaves unknown, or one the def does not list, is a plain bar as thick as its kind.

use super::Mesh;
use crate::cfg::{lin, pick, Cfg, BarrierForm, Palette};
use crate::map::{Barrier, Map, Pt};

pub fn draw(m: &mut Mesh, map: &Map, cfg: &Cfg, pal: &Palette) {
    for b in &map.barriers {
        one(m, b, cfg, pal);
    }
}

fn one(m: &mut Mesh, b: &Barrier, cfg: &Cfg, pal: &Palette) {
    let col = lin(*pick(&cfg.barrier.material, &b.material));
    let wid = *pick(&cfg.barrier.thickness, &b.kind);
    let (runs, gates) = split(b);
    for (a, e) in gates {
        m.bar(a, e, wid, 0.0, b.height, lin(pal.gate));
    }
    let plinth = b.base.as_ref().filter(|x| x.height > 0.0 && x.height < b.height);
    let z0 = plinth.map_or(0.0, |x| x.height);
    for run in &runs {
        if let (Some(x), Some(f)) = (plinth, cfg.barrier.form.get("plinth")) {
            parts(m, run, f, 0.0, x.height, None, lin(*pick(&cfg.barrier.material, &x.material)));
        }
        match cfg.barrier.form.get(&b.form) {
            Some(f) => parts(m, run, f, z0, b.height, b.thickness, col),
            None => {
                for s in run.windows(2) {
                    m.bar(s[0], s[1], wid, z0, b.height, col);
                }
            }
        }
    }
}

/// the line cut at its gates: the runs between them, and the gate spans
fn split(b: &Barrier) -> (Vec<Vec<Pt>>, Vec<(Pt, Pt)>) {
    let (mut runs, mut gates) = (vec![], vec![]);
    let mut cur: Vec<Pt> = vec![];
    let mut along = 0.0;
    for s in b.line.windows(2) {
        let (a, e) = (s[0], s[1]);
        let len = ((e[0] - a[0]).powi(2) + (e[1] - a[1]).powi(2)).sqrt();
        if len <= 0.0 {
            continue;
        }
        let mut cuts = vec![0.0, len];
        for g in &b.gates {
            for x in [g.from - along, g.to - along] {
                if x > 0.0 && x < len {
                    cuts.push(x);
                }
            }
        }
        cuts.sort_by(|x, y| x.total_cmp(y));
        let p = |u: f64| [a[0] + (e[0] - a[0]) * u / len, a[1] + (e[1] - a[1]) * u / len];
        for w in cuts.windows(2) {
            let mid = along + (w[0] + w[1]) / 2.0;
            if b.gates.iter().any(|g| mid >= g.from && mid <= g.to) {
                if cur.len() >= 2 {
                    runs.push(std::mem::take(&mut cur));
                }
                cur.clear();
                gates.push((p(w[0]), p(w[1])));
            } else {
                if cur.is_empty() {
                    cur.push(p(w[0]));
                }
                cur.push(p(w[1]));
            }
        }
        along += len;
    }
    if cur.len() >= 2 {
        runs.push(cur);
    }
    (runs, gates)
}

/// unit direction and length of a segment
fn dir(a: Pt, e: Pt) -> Option<(Pt, f64)> {
    let len = ((e[0] - a[0]).powi(2) + (e[1] - a[1]).powi(2)).sqrt();
    (len > 0.0).then(|| ([(e[0] - a[0]) / len, (e[1] - a[1]) / len], len))
}

/// points at a pitch along a polyline (from its start, and its end): (point, direction)
fn every(run: &[Pt], pitch: f64, ends: bool) -> Vec<(Pt, Pt)> {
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
        if out.last().is_none_or(|(p, _)| (p[0] - l.0[0]).hypot(p[1] - l.0[1]) > pitch * 0.25) {
            out.push(l);
        }
    }
    out
}

/// a form's parts along a run, from z0 to z1
fn parts(m: &mut Mesh, run: &[Pt], f: &BarrierForm, z0: f64, z1: f64, measured: Option<f64>, col: [f32; 3]) {
    if z1 <= z0 {
        return;
    }
    let h = z1 - z0;
    if f.profile.len() >= 3 {
        let prof: Vec<[f64; 2]> = f.profile.iter().map(|q| [q[0], z0 + q[1] * h]).collect();
        for s in run.windows(2) {
            extrude(m, s[0], s[1], &prof, col);
        }
    }
    if f.slab > 0.0 {
        // a hedge is as thick as measured; a built slab as the def says
        let t = if f.round > 0.0 { measured.unwrap_or(f.slab) } else { f.slab };
        for s in run.windows(2) {
            if f.round > 0.0 {
                let r = f.round.min(t / 2.0).min(h / 2.0);
                let w = t / 2.0;
                extrude(m, s[0], s[1], &[[-w, z0], [w, z0], [w, z1 - r], [w - r, z1], [r - w, z1], [-w, z1 - r]], col);
            } else if f.coping[1] > 0.0 && h > f.coping[1] {
                m.bar(s[0], s[1], t, z0, z1 - f.coping[1], col);
                m.bar(s[0], s[1], t + 2.0 * f.coping[0], z1 - f.coping[1], z1, col);
            } else {
                m.bar(s[0], s[1], t, z0, z1, col);
            }
        }
    }
    if f.post > 0.0 && f.spacing > 0.0 {
        for (p, u) in every(run, f.spacing, true) {
            m.boxy(p, u, f.post, f.post, z0, z1, col);
        }
    }
    for share in &f.rails {
        let zc = z0 + h * share;
        let (r0, r1) = ((zc - f.rail / 2.0).max(z0), (zc + f.rail / 2.0).min(z1));
        if r1 > r0 {
            for s in run.windows(2) {
                m.bar(s[0], s[1], f.rail_depth, r0, r1, col);
            }
        }
    }
    if f.bar > 0.0 {
        let depth = if f.bar_depth > 0.0 { f.bar_depth } else { f.bar };
        for (p, u) in every(run, f.bar + f.gap, false) {
            m.boxy(p, u, f.bar, depth, z0, z1, col);
            if f.point > 0.0 {
                let (a, e) = ([p[0] - u[0] * f.bar / 2.0, p[1] - u[1] * f.bar / 2.0], [p[0] + u[0] * f.bar / 2.0, p[1] + u[1] * f.bar / 2.0]);
                m.tri([a[0], a[1], z1], [e[0], e[1], z1], [p[0], p[1], z1 + f.point], col);
            }
        }
    }
    if f.mesh > 0.0 && f.wire > 0.0 {
        for s in run.windows(2) {
            mesh(m, s[0], s[1], z0, z1, f.mesh, f.wire, col);
        }
    }
}

/// a profile across the line ((offset to the left, z) pairs, convex) drawn along a segment
fn extrude(m: &mut Mesh, a: Pt, e: Pt, prof: &[[f64; 2]], col: [f32; 3]) {
    let Some((u, _)) = dir(a, e) else { return };
    let n = [-u[1], u[0]];
    let at = |p: Pt, q: [f64; 2]| [p[0] + n[0] * q[0], p[1] + n[1] * q[0], q[1]];
    let k = prof.len();
    for i in 0..k {
        let (q0, q1) = (prof[i], prof[(i + 1) % k]);
        m.quad(at(a, q0), at(e, q0), at(e, q1), at(a, q1), col);
    }
    for i in 1..k - 1 {
        m.tri(at(a, prof[0]), at(a, prof[i]), at(a, prof[i + 1]), col);
        m.tri(at(e, prof[0]), at(e, prof[i + 1]), at(e, prof[i]), col);
    }
}

/// a diamond wire mesh in the vertical plane of a segment: wires at +-45 degrees `cell` apart
fn mesh(m: &mut Mesh, a: Pt, e: Pt, z0: f64, z1: f64, cell: f64, wire: f64, col: [f32; 3]) {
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
            m.quad(at(s(za) - half, za), at(s(za) + half, za), at(s(zb) + half, zb), at(s(zb) - half, zb), col);
        }
        c += cell;
    }
}
