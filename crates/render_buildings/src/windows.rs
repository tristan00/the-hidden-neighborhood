//! Windows on every facade (a run of wall turning gently) of every ring, outlines and courtyards
//! alike, each facing away from the building's floor: each storey a row, the run cut into equal
//! bays no narrower than `bay`, a window centred in each; none on a wall another building (or
//! another part of this one) stands against at the window's height (tested just outside it, at the
//! window's head), none where a door is. The ground storey of a run holding a shop door is shop
//! windows along its length instead (defs/render/windows.toml, shopfronts.toml). No source maps
//! windows: this is the renderer's way of showing storeys.

use crate::Defs;
use map::schema::{Building, Door};
use render_kit::plane::{open_ring, polygons, seg_dist, signed_area};
use render_kit::{Builder, Paint, Pt, Rgb};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    pub colour: Rgb,
    /// a wall is cut into bays at least this wide (m), a window in each
    pub bay: f64,
    /// a facade runs on round corners turning less than this (degrees)
    pub run_turn: f64,
    pub width: f64,
    /// sill and head over the storey's floor (m)
    pub sill: f64,
    pub head: f64,
    /// a window is at most this share of its bay's width and of its storey's height
    pub max_share: f64,
    pub depth: f64,
    pub out: f64,
    /// how far outside a wall another building is looked for, and a door near the wall's line (m)
    pub party_test: f64,
    /// clearance between a window and a door beside it (m)
    pub door_clear: f64,
}

/// a row of windows: bays at least `bay_min` wide, windows `width(bay)` wide, from sill to head
/// over the floor of each storey in `levels`
struct Row<'a> {
    bay_min: f64,
    width: &'a dyn Fn(f64) -> f64,
    levels: std::ops::Range<usize>,
    sill: f64,
    head: f64,
    paint: Paint,
}

/// a facade: the edges of a ring from one corner to the next, and which way is out
struct Run<'a> {
    r: &'a [Pt],
    edges: Vec<usize>,
    out_sign: f64,
}

impl Run<'_> {
    fn dir(&self, i: usize) -> (Pt, f64) {
        let n = self.r.len();
        let (a, c) = (self.r[i % n], self.r[(i + 1) % n]);
        let l = ((c[0] - a[0]).powi(2) + (c[1] - a[1]).powi(2)).sqrt();
        (if l > 0.0 { [(c[0] - a[0]) / l, (c[1] - a[1]) / l] } else { [0.0, 0.0] }, l)
    }
    fn len(&self) -> f64 {
        self.edges.iter().map(|&e| self.dir(e).1).sum()
    }
    /// the point a distance along the run, its edge's direction and the outward normal
    fn point(&self, mut along: f64) -> (Pt, Pt, Pt) {
        let n = self.r.len();
        for &e in &self.edges {
            let (ax, l) = self.dir(e);
            if along <= l || Some(&e) == self.edges.last() {
                let (a, t0) = (self.r[e % n], along.min(l));
                return ([a[0] + ax[0] * t0, a[1] + ax[1] * t0], ax, [ax[1] * self.out_sign, -ax[0] * self.out_sign]);
            }
            along -= l;
        }
        (self.r[self.edges[0] % n], [0.0, 0.0], [0.0, 0.0])
    }
    fn holds(&self, d: &Door, near: f64) -> bool {
        let n = self.r.len();
        self.edges.iter().any(|&e| seg_dist(d.p, self.r[e % n], self.r[(e + 1) % n]) < near)
    }
}

pub fn draw(b: &mut Builder, bl: &Building, d: &Defs, other: &dyn Fn(Pt, f64) -> bool) {
    let (w, sh) = (&d.windows, &d.shop);
    let levels = bl.levels.round().max(1.0);
    let storey = (bl.eave - bl.base) / levels;
    if storey <= 0.0 {
        return;
    }
    for poly in polygons(&bl.rings) {
        for (h, ring) in poly.iter().enumerate() {
            let r = open_ring(ring);
            let n = r.len();
            if n < 2 {
                continue;
            }
            // outward: right of the edges of an outline turning counter-clockwise, and of a
            // courtyard's ring turning clockwise
            let out_sign = if (signed_area(r) >= 0.0) == (h == 0) { 1.0 } else { -1.0 };
            let whole = Run { r, edges: vec![], out_sign };
            // facades: runs of edges turning less than `run_turn` at each corner (a curved wall is one)
            let turn = |i: usize| {
                let (u, v) = (whole.dir(i + n - 1).0, whole.dir(i).0);
                (u[0] * v[1] - u[1] * v[0]).atan2(u[0] * v[0] + u[1] * v[1]).abs().to_degrees()
            };
            let corners: Vec<usize> = (0..n).filter(|&i| turn(i) >= w.run_turn).collect();
            let starts = if corners.is_empty() { vec![0] } else { corners.clone() };
            for (k, &s0) in starts.iter().enumerate() {
                let s1 = if corners.is_empty() { s0 + n } else if k + 1 < starts.len() { starts[k + 1] } else { starts[0] + n };
                let run = Run { r, edges: (s0..s1).collect(), out_sign };
                let shopfront = bl.doors.iter().any(|dr| dr.kind == "shop" && run.holds(dr, w.party_test));
                let first = if shopfront { 1 } else { 0 };
                let upper = Row { bay_min: w.bay, width: &|bay| w.width.min(bay * w.max_share), levels: first..levels as usize, sill: w.sill, head: w.head, paint: Paint::new("window", w.colour) };
                row(b, bl, d, &run, storey, &upper, other);
                if shopfront {
                    let shop = Row { bay_min: sh.window_width + sh.pier, width: &|bay| bay - sh.pier, levels: 0..1, sill: sh.sill, head: sh.head, paint: Paint::new("window", sh.window) };
                    row(b, bl, d, &run, storey, &shop, other);
                }
            }
        }
    }
}

fn row(b: &mut Builder, bl: &Building, d: &Defs, run: &Run, storey: f64, row: &Row, other: &dyn Fn(Pt, f64) -> bool) {
    let (w, sh) = (&d.windows, &d.shop);
    let len = run.len();
    let n_bays = (len / row.bay_min).floor();
    if n_bays < 1.0 {
        return;
    }
    let bay = len / n_bays;
    let width = (row.width)(bay);
    for q in 0..n_bays as usize {
        let (p, ax, out) = run.point((q as f64 + 0.5) * bay);
        let party = [p[0] + out[0] * w.party_test, p[1] + out[1] * w.party_test];
        // a door on the wall here: near the window's line, overlapping its span (a shop door with
        // the shop windows drawn beside it)
        let door_here = |dr: &Door| {
            let (dx, dy) = (dr.p[0] - p[0], dr.p[1] - p[1]);
            let (t, off) = (dx * ax[0] + dy * ax[1], (dx * out[0] + dy * out[1]).abs());
            let beside = if dr.kind == "shop" { sh.window_width } else { 0.0 };
            off < w.party_test && t.abs() < dr.width / 2.0 + beside + width / 2.0 + w.door_clear
        };
        for l in row.levels.clone() {
            if l == 0 && bl.doors.iter().any(door_here) {
                continue;
            }
            let floor = bl.base + l as f64 * storey;
            let (z0, z1) = (floor + row.sill.min(storey * w.max_share), floor + row.head.min(storey * (1.0 - (1.0 - w.max_share) / 2.0)));
            if z1 <= z0 || other(party, z1) {
                continue;
            }
            let c = [p[0] + out[0] * (w.out + w.depth / 2.0), p[1] + out[1] * (w.out + w.depth / 2.0)];
            b.boxy(c, ax, width, w.depth, z0, z1, &row.paint);
        }
    }
}
