use crate::wall::{self, Occlusion, Ring};
use map::schema::Building;
use render_kit::{Builder, Paint, Pt, Rgb};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    pub post: f64,
    pub post_spacing: f64,
    pub post_colour: Rgb,
    pub pier: f64,
    pub pier_spacing: f64,
    pub glass_types: Vec<String>,
    pub dwarf: f64,
    pub bay: f64,
    pub bar: f64,
    pub dwarf_colour: Rgb,
    pub bar_colour: Rgb,
    pub parking_types: Vec<String>,
    pub spandrel: f64,
    pub column: f64,
    pub column_spacing: f64,
    pub deck_colour: Rgb,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Walled,
    Open,
    Glass,
    Decks(usize),
}

impl Kind {
    pub fn of(bl: &Building, d: &Def) -> Kind {
        if bl.open {
            Kind::Open
        } else if d.glass_types.contains(&bl.kind) {
            Kind::Glass
        } else if d.parking_types.contains(&bl.kind) && bl.levels >= 1.0 {
            Kind::Decks(bl.levels.round() as usize)
        } else {
            Kind::Walled
        }
    }
}

fn edge_out(a: Pt, c: Pt, out_sign: f64) -> Option<Pt> {
    let l = (c[0] - a[0]).hypot(c[1] - a[1]);
    (l > 1e-4).then(|| [(c[1] - a[1]) / l * out_sign, -(c[0] - a[0]) / l * out_sign])
}

fn stations(r: &Ring, step: f64, box_w: f64, occ: Option<&Occlusion>, z0: f64, z1: f64) -> Vec<Pt> {
    let mut out = Vec::new();
    let sep = box_w + 0.04;
    for i in 0..r.pts.len() {
        let (a, c) = (r.pts[i], r.pts[(i + 1) % r.pts.len()]);
        let Some(normal) = edge_out(a, c, r.out_sign) else { continue };
        for (sa, sc) in wall::unoccluded_spans(occ, a, c, normal, z0, z1) {
            let l = (sc[0] - sa[0]).hypot(sc[1] - sa[1]);
            let n = (l / step).ceil().max(1.0) as usize;
            for k in 0..=n {
                let t = k as f64 / n as f64;
                let p = [sa[0] + (sc[0] - sa[0]) * t, sa[1] + (sc[1] - sa[1]) * t];
                if !out.iter().any(|q: &Pt| (p[0] - q[0]).abs().max((p[1] - q[1]).abs()) <= sep) {
                    out.push(p);
                }
            }
        }
    }
    out
}

pub fn posts(b: &mut Builder, r: &Ring, d: &Def, occ: Option<&Occlusion>) {
    let paint = Paint::new("frame", d.post_colour);
    for p in stations(r, d.post_spacing, d.post, occ, r.foot, r.floor + 0.5) {
        b.boxy(p, [1.0, 0.0], d.post, d.post, r.foot, (r.top)(p), &paint);
    }
}

pub fn piers(b: &mut Builder, r: &Ring, d: &Def, paint: &Paint, occ: Option<&Occlusion>) {
    if r.floor <= r.foot {
        return;
    }
    let cap_h = 0.09f64.min((r.floor - r.foot) * 0.35);
    let wall_top = (r.floor - cap_h).max(r.foot);
    let trim = Paint::new("trim", render_kit::scale(paint.colour, 1.12));
    for i in 0..r.pts.len() {
        let (a, c) = (r.pts[i], r.pts[(i + 1) % r.pts.len()]);
        let Some(normal) = edge_out(a, c, r.out_sign) else { continue };
        for (sa, sc) in wall::unoccluded_spans(occ, a, c, normal, r.foot, r.floor) {
            if wall_top > r.foot {
                if r.out_sign < 0.0 {
                    b.quad([sc[0], sc[1], r.foot], [sa[0], sa[1], r.foot], [sa[0], sa[1], wall_top], [sc[0], sc[1], wall_top], paint);
                } else {
                    b.quad([sa[0], sa[1], r.foot], [sc[0], sc[1], r.foot], [sc[0], sc[1], wall_top], [sa[0], sa[1], wall_top], paint);
                }
            }
            b.bar(sa, sc, 0.14, wall_top, r.floor, &trim);
        }
    }
    let pilaster = (d.pier * 1.15).max(0.28);
    for p in stations(r, d.pier_spacing.max(2.6), pilaster, occ, r.foot, wall_top) {
        b.boxy(p, [1.0, 0.0], pilaster, pilaster, r.foot, wall_top, paint);
    }
}

pub fn bars(b: &mut Builder, r: &Ring, d: &Def, occ: Option<&Occlusion>) {
    let paint = Paint::new("frame", d.bar_colour);
    for p in stations(r, d.bay, d.bar, occ, r.floor, r.floor + d.bar) {
        b.boxy(p, [1.0, 0.0], d.bar, d.bar, r.floor, (r.top)(p), &paint);
    }
    for i in 0..r.pts.len() {
        let (a, c) = (r.pts[i], r.pts[(i + 1) % r.pts.len()]);
        let Some(normal) = edge_out(a, c, r.out_sign) else { continue };
        for (sa, sc) in wall::unoccluded_spans(occ, a, c, normal, r.floor, r.floor + d.bar) {
            b.bar(sa, sc, d.bar, r.floor, r.floor + d.bar, &paint);
        }
    }
}

pub fn decks(b: &mut Builder, r: &Ring, d: &Def, storeys: usize, wall: &Paint, occ: Option<&Occlusion>) {
    let column = Paint::new("concrete", d.deck_colour);
    for p in stations(r, d.column_spacing, d.column, occ, r.foot, r.floor + 0.5) {
        b.boxy(p, [1.0, 0.0], d.column, d.column, r.foot, (r.top)(p), &column);
    }
    for i in 0..r.pts.len() {
        let (a, c) = (r.pts[i], r.pts[(i + 1) % r.pts.len()]);
        let Some(normal) = edge_out(a, c, r.out_sign) else { continue };
        for k in 0..storeys {
            let z = level(r, a, storeys, k);
            for (sa, sc) in wall::unoccluded_spans(occ, a, c, normal, z, z + d.spandrel) {
                b.bar(sa, sc, d.column / 2.0, z, z + d.spandrel, wall);
            }
        }
    }
}

pub fn level(r: &Ring, p: Pt, storeys: usize, k: usize) -> f64 {
    r.floor + ((r.top)(p) - r.floor) * k as f64 / storeys.max(1) as f64
}
