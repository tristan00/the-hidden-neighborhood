//! A building drawn: walls from the lowest ground to the eave, its roof form, its windows on every
//! facade, and a building drawn as its mapped parts.

use super::roof::{grow, Planes};
use super::{open_ring, triangulate, Mesh};
use crate::cfg::{lin, pick, Cfg};
use crate::map::{polygons, signed_area, Building, Door, Pt};

/// walls from the base (lowered by `foot` to reach the lowest ground) up to the roof; a flat roof
/// at the eave, or the form the map states (defs/viewer.toml [building.roof_form]) rising from the
/// eave to the ridge over the footprint's bounding rectangle along roof_dir (gable walls rise with it)
pub(super) fn building(m: &mut Mesh, b: &Building, cfg: &Cfg, foot: f64) {
    let wall = lin(match b.wall_colour[..] {
        [r, g, bl] => [r, g, bl],
        _ => *pick(&cfg.building.wall, &b.wall_material),
    });
    let roof = lin(match b.roof_colour[..] {
        [r, g, bl] => [r, g, bl],
        _ => *pick(&cfg.building.roof, &b.roof_material),
    });
    let rise = b.ridge - b.eave;
    let form = pick(&cfg.building.roof_form, &b.roof);
    for poly in polygons(&b.rings) {
        if form.kind == "flat" || rise <= 0.0 {
            for ring in &poly {
                m.walls(open_ring(ring), b.base + foot, &|_| b.eave, wall);
            }
            m.cap(&poly, &|_| b.eave, roof);
            continue;
        }
        let planes = Planes::of(b, form, &poly, cfg);
        // roof: the footprint (grown by the overhang where the form has eaves; past the walls the
        // planes keep falling), its triangles split wherever the planes meet so each piece is planar
        let grown = if form.eaves { grow(open_ring(poly[0]), cfg.building.overhang) } else { poly[0].clone() };
        let mut roof_poly: Vec<&Vec<Pt>> = vec![&grown];
        roof_poly.extend(poly[1..].iter().copied());
        let (pts, tris) = triangulate(&roof_poly);
        let mut pieces = vec![];
        for tri in tris.chunks(3) {
            planes.pieces([pts[tri[0] as usize], pts[tri[1] as usize], pts[tri[2] as usize]], &mut pieces);
        }
        // walls up to the roof, with a point wherever an edge passes under a line where two of its
        // planes meet (gable walls rise with it)
        let walls: Vec<Vec<Pt>> = poly
            .iter()
            .map(|ring| {
                let r = open_ring(ring);
                let mut pts: Vec<Pt> = vec![];
                for i in 0..r.len() {
                    let (a, c) = (r[i], r[(i + 1) % r.len()]);
                    pts.push(a);
                    planes.edge(a, c, &mut pts);
                }
                pts
            })
            .collect();
        // the top reaches the ridge the map states, wherever the footprint lets the planes rise
        // (a courtyard's wings, or an outline the rectangle's middle misses, stop short of 1):
        // the highest of the roof's corners over the walls and within them
        let rings: Vec<Vec<Pt>> = poly.iter().map(|r| r.to_vec()).collect();
        let within = pieces.iter().flatten().filter(|p| crate::map::inside(&rings, **p));
        let top = walls.iter().flatten().chain(within).map(|p| planes.share(*p)).fold(f64::NEG_INFINITY, f64::max);
        let top = if top > 0.0 { top } else { 1.0 };
        let z = |p: Pt| b.eave + rise * planes.share(p) / top;
        for [a, c, e] in pieces {
            m.tri([a[0], a[1], z(a)], [c[0], c[1], z(c)], [e[0], e[1], z(e)], roof);
        }
        for pts in &walls {
            m.walls(pts, b.base + foot, &z, wall);
        }
    }
    for dr in &b.doors {
        let ax = [-dr.dir[1], dr.dir[0]];
        let c = [dr.p[0] + dr.dir[0] * (cfg.building.door_out + cfg.building.door_depth / 2.0), dr.p[1] + dr.dir[1] * (cfg.building.door_out + cfg.building.door_depth / 2.0)];
        m.boxy(c, ax, dr.width, cfg.building.door_depth, b.base, b.base + dr.height, lin(cfg.building.door));
        if dr.kind == "shop" {
            let s = &cfg.building.shop;
            for side in [-1.0, 1.0] {
                let off = side * (dr.width + s.window_width) / 2.0;
                let wc = [c[0] + ax[0] * off, c[1] + ax[1] * off];
                m.boxy(wc, ax, s.window_width, cfg.building.door_depth, b.base + s.sill, b.base + s.head, lin(s.window));
            }
            let out = cfg.building.door_out + s.sign_depth / 2.0;
            let sc = [dr.p[0] + dr.dir[0] * out, dr.p[1] + dr.dir[1] * out];
            let top = b.base + dr.height.max(s.head) + s.sign_gap;
            m.boxy(sc, ax, dr.width + 2.0 * s.window_width, s.sign_depth, top, top + s.sign_height, lin(s.sign));
        }
    }
}

/// windows on every facade (a run of wall turning gently) of every ring, outlines and courtyards
/// alike, each facing away from the building's floor: each storey a row, the run cut into equal
/// bays no narrower than `bay`, a window centred in each; none on a wall another building (or
/// another part of this one) stands against at the window's height (tested just outside it, at the
/// window's head), none where a door is. The
/// ground storey of a run holding a shop door is shop windows along its length instead.
pub(super) fn windows(m: &mut Mesh, b: &Building, cfg: &Cfg, other: &dyn Fn(Pt, f64) -> bool) {
    let w = &cfg.building.window;
    let sh = &cfg.building.shop;
    let levels = b.levels.round().max(1.0);
    let storey = (b.eave - b.base) / levels;
    if storey <= 0.0 {
        return;
    }
    let (col, shop_col) = (lin(w.colour), lin(sh.window));
    for poly in polygons(&b.rings) {
        for (h, ring) in poly.iter().enumerate() {
            let r = open_ring(ring);
            let n = r.len();
            if n < 2 {
                continue;
            }
            // outward: right of the edges of an outline turning counter-clockwise, and of a
            // courtyard's ring turning clockwise
            let out_sign = if (signed_area(r) >= 0.0) == (h == 0) { 1.0 } else { -1.0 };
            // facades: runs of edges turning less than `run_turn` at each corner (a curved wall is one)
            let dir = |i: usize| {
                let (a, c) = (r[i % n], r[(i + 1) % n]);
                let l = ((c[0] - a[0]).powi(2) + (c[1] - a[1]).powi(2)).sqrt();
                (if l > 0.0 { [(c[0] - a[0]) / l, (c[1] - a[1]) / l] } else { [0.0, 0.0] }, l)
            };
            let turn = |i: usize| {
                let (u, v) = (dir(i + n - 1).0, dir(i).0);
                (u[0] * v[1] - u[1] * v[0]).atan2(u[0] * v[0] + u[1] * v[1]).abs().to_degrees()
            };
            let corners: Vec<usize> = (0..n).filter(|&i| turn(i) >= w.run_turn).collect();
            let starts = if corners.is_empty() { vec![0] } else { corners.clone() };
            for (k, &s0) in starts.iter().enumerate() {
                let s1 = if corners.is_empty() { s0 + n } else if k + 1 < starts.len() { starts[k + 1] } else { starts[0] + n };
                let edges: Vec<usize> = (s0..s1).collect();
                let len: f64 = edges.iter().map(|&e| dir(e).1).sum();
                // the point a distance along the run, its edge's direction and the outward normal
                let point = |mut along: f64| {
                    for &e in &edges {
                        let (ax, l) = dir(e);
                        if along <= l || e == *edges.last().unwrap() {
                            let (a, t0) = (r[e % n], along.min(l));
                            return ([a[0] + ax[0] * t0, a[1] + ax[1] * t0], ax, [ax[1] * out_sign, -ax[0] * out_sign]);
                        }
                        along -= l;
                    }
                    (r[s0 % n], [0.0, 0.0], [0.0, 0.0])
                };
                let on_run = |d: &crate::map::Door| edges.iter().any(|&e| seg_dist(d.p, r[e % n], r[(e + 1) % n]) < w.party_test);
                let shopfront = b.doors.iter().any(|d| d.kind == "shop" && on_run(d));
                // a row: bays at least `bay_min` wide, windows `width(bay)` wide, from sill to head
                // over the floor of each storey in `ls`
                let mut row = |bay_min: f64, width: &dyn Fn(f64) -> f64, ls: std::ops::Range<usize>, sill: f64, head: f64, colour: [f32; 3]| {
                    let n_bays = (len / bay_min).floor();
                    if n_bays < 1.0 {
                        return;
                    }
                    let bay = len / n_bays;
                    let width = width(bay);
                    for q in 0..n_bays as usize {
                        let (p, ax, out) = point((q as f64 + 0.5) * bay);
                        let party = [p[0] + out[0] * w.party_test, p[1] + out[1] * w.party_test];
                        // a door on the wall here: near the window's line, overlapping its span (a
                        // shop door with the shop windows drawn beside it)
                        let door_here = |d: &crate::map::Door| {
                            let (dx, dy) = (d.p[0] - p[0], d.p[1] - p[1]);
                            let (t, off) = (dx * ax[0] + dy * ax[1], (dx * out[0] + dy * out[1]).abs());
                            let beside = if d.kind == "shop" { sh.window_width } else { 0.0 };
                            off < w.party_test && t.abs() < d.width / 2.0 + beside + width / 2.0 + w.door_clear
                        };
                        for l in ls.clone() {
                            if l == 0 && b.doors.iter().any(door_here) {
                                continue;
                            }
                            let floor = b.base + l as f64 * storey;
                            let (z0, z1) = (floor + sill.min(storey * w.max_share), floor + head.min(storey * (1.0 - (1.0 - w.max_share) / 2.0)));
                            if z1 <= z0 || other(party, z1) {
                                continue;
                            }
                            let c = [p[0] + out[0] * (w.out + w.depth / 2.0), p[1] + out[1] * (w.out + w.depth / 2.0)];
                            m.boxy(c, ax, width, w.depth, z0, z1, colour);
                        }
                    }
                };
                let first = if shopfront { 1 } else { 0 };
                row(w.bay, &|bay| w.width.min(bay * w.max_share), first..levels as usize, w.sill, w.head, col);
                if shopfront {
                    row(sh.window_width + sh.pier, &|bay| bay - sh.pier, 0..1, sh.sill, sh.head, shop_col);
                }
            }
        }
    }
}

/// distance from a point to a segment
pub(super) fn seg_dist(p: Pt, a: Pt, c: Pt) -> f64 {
    let d = [c[0] - a[0], c[1] - a[1]];
    let l2 = d[0] * d[0] + d[1] * d[1];
    let u = if l2 > 0.0 { (((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1]) / l2).clamp(0.0, 1.0) } else { 0.0 };
    ((p[0] - a[0] - d[0] * u).powi(2) + (p[1] - a[1] - d[1] * u).powi(2)).sqrt()
}

/// a building drawn as its mapped parts (its own outline is not drawn): each part through the same
/// wall, roof-form and window routines as a building, its walls reaching the lowest ground only when
/// it stands on the ground; each door on the ground-standing part whose wall is nearest it; no window
/// where another part stands against the wall at its height
pub(super) fn parts(m: &mut Mesh, b: &Building, cfg: &Cfg, foot: f64, other: &dyn Fn(Pt) -> bool) {
    let ring_dist = |p: Pt, rings: &[Vec<Pt>]| rings.iter().flat_map(|r| r.windows(2)).map(|s| seg_dist(p, s[0], s[1])).fold(f64::INFINITY, f64::min);
    let grounded = |k: usize| b.parts[k].base <= b.base;
    let door_of: Vec<Option<usize>> = b.doors.iter().map(|d| (0..b.parts.len()).filter(|&k| grounded(k)).min_by(|&x, &y| ring_dist(d.p, &b.parts[x].rings).total_cmp(&ring_dist(d.p, &b.parts[y].rings)))).collect();
    for (k, pt) in b.parts.iter().enumerate() {
        let doors: Vec<Door> = b.doors.iter().zip(&door_of).filter(|(_, o)| **o == Some(k)).map(|(d, _)| Door { p: d.p, dir: d.dir, width: d.width, height: d.height, kind: d.kind.clone() }).collect();
        let pb = Building {
            rings: pt.rings.clone(),
            base: pt.base,
            eave: pt.eave,
            ridge: pt.ridge,
            levels: pt.levels,
            roof: pt.roof.clone(),
            roof_dir: pt.roof_dir,
            roof_material: pt.roof_material.clone(),
            roof_colour: pt.roof_colour.clone(),
            wall_material: pt.wall_material.clone(),
            wall_colour: pt.wall_colour.clone(),
            shop: b.shop && !doors.is_empty(),
            doors,
            parts: vec![],
        };
        building(m, &pb, cfg, if grounded(k) { foot } else { 0.0 });
        // another part against this one's wall at a window's height (its floor below the window's
        // head, its eave above the storey's floor), or another polygon of this part
        let beside = |p: Pt, z: f64| {
            crate::map::inside(&pt.rings, p) || b.parts.iter().enumerate().any(|(j, o)| j != k && o.base < z && o.eave > z - cfg.building.window.head && crate::map::inside(&o.rings, p))
        };
        windows(m, &pb, cfg, &|p, z| other(p) || beside(p, z));
    }
}
