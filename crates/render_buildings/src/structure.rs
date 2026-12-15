use crate::wall::Ring;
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

fn stations(pts: &[Pt], step: f64) -> Vec<Pt> {
    let mut out = vec![];
    for i in 0..pts.len() {
        let (a, c) = (pts[i], pts[(i + 1) % pts.len()]);
        let l = ((c[0] - a[0]).powi(2) + (c[1] - a[1]).powi(2)).sqrt();
        let n = (l / step).ceil().max(1.0) as usize;
        for k in 0..n {
            let t = k as f64 / n as f64;
            out.push([a[0] + (c[0] - a[0]) * t, a[1] + (c[1] - a[1]) * t]);
        }
    }
    out
}

pub fn posts(b: &mut Builder, r: &Ring, d: &Def) {
    let paint = Paint::new("frame", d.post_colour);
    for p in stations(r.pts, d.post_spacing) {
        b.boxy(p, [1.0, 0.0], d.post, d.post, r.foot, (r.top)(p), &paint);
    }
}

pub fn piers(b: &mut Builder, r: &Ring, d: &Def, paint: &Paint) {
    for p in stations(r.pts, d.pier_spacing) {
        b.boxy(p, [1.0, 0.0], d.pier, d.pier, r.foot, r.floor, paint);
    }
    for i in 0..r.pts.len() {
        let (a, c) = (r.pts[i], r.pts[(i + 1) % r.pts.len()]);
        b.bar(a, c, d.pier, r.floor - d.pier, r.floor, paint);
    }
}

pub fn bars(b: &mut Builder, r: &Ring, d: &Def) {
    let paint = Paint::new("frame", d.bar_colour);
    for p in stations(r.pts, d.bay) {
        b.boxy(p, [1.0, 0.0], d.bar, d.bar, r.floor, (r.top)(p), &paint);
    }
    for i in 0..r.pts.len() {
        let (a, c) = (r.pts[i], r.pts[(i + 1) % r.pts.len()]);
        b.bar(a, c, d.bar, r.floor, r.floor + d.bar, &paint);
    }
}

pub fn decks(b: &mut Builder, r: &Ring, d: &Def, storeys: usize, wall: &Paint) {
    let column = Paint::new("concrete", d.deck_colour);
    for p in stations(r.pts, d.column_spacing) {
        b.boxy(p, [1.0, 0.0], d.column, d.column, r.foot, (r.top)(p), &column);
    }
    for i in 0..r.pts.len() {
        let (a, c) = (r.pts[i], r.pts[(i + 1) % r.pts.len()]);
        for k in 0..storeys {
            let z = level(r, a, storeys, k);
            b.bar(a, c, d.column / 2.0, z, z + d.spandrel, wall);
        }
    }
}

pub fn level(r: &Ring, p: Pt, storeys: usize, k: usize) -> f64 {
    r.floor + ((r.top)(p) - r.floor) * k as f64 / storeys.max(1) as f64
}
