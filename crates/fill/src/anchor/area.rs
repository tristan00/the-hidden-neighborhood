//! Area and line anchors: `area` (a grid over surfaces of the listed kinds, or lots of the listed
//! uses: `kinds`, `uses` are `|`-separated), `water_edge` (along the banks, out of the water),
//! `tree` (each tree; `ground` tags the surface it stands in), `bridge` (along each deck's long
//! axis), `barrier` (along fences, walls and hedges).

use super::{Args, Host, Shape, Site, Sites};
use crate::common::{inside, line, p, ring_walk, scan_ring};
use map::gx::{self, P};
use map::schema::Map;

fn grid(r: &[P], step: f64, inset: f64, mut f: impl FnMut(P)) {
    let seg_idx = (inset > 0.0 && r.len() > 32).then(|| {
        let mut idx = gx::SegIndex::new();
        idx.add_line(r, 0);
        idx
    });
    scan_ring(r, step, |q| {
        let clear = if inset <= 0.0 {
            true
        } else if let Some(idx) = &seg_idx {
            idx.near(q, inset).is_none_or(|(_, d, _)| d >= inset)
        } else {
            gx::line_dist(q, r) >= inset
        };
        if clear {
            f(q);
        }
    });
}

fn listed(list: Option<&str>, v: &str) -> bool {
    list.is_some_and(|l| l.split('|').any(|x| x == v || (x.ends_with('*') && v.starts_with(x.trim_end_matches('*')))))
}

pub fn sites(m: &Map, a: &Args) -> Option<Sites> {
    let mut list = vec![];
    let step = a.step.max(gx::gd().eps_len);
    let shape = match a.name {
        "area" => {
            for (i, s) in m.surfaces.iter().enumerate().filter(|(_, s)| listed(a.s("kinds"), &s.kind)) {
                if let Some(r) = s.rings.first() {
                    let on_lot = if s.lot.is_some() { "yes" } else { "no" };
                    grid(&line(r), step, a.offset, |q| list.push(Site::new(q, P { x: 0.0, y: 1.0 }, i, step * step).tag("kind", s.kind.clone()).tag("on_lot", on_lot)));
                }
            }
            let base = m.surfaces.len();
            for (i, l) in m.lots.iter().enumerate().filter(|(_, l)| listed(a.s("uses"), &l.land_use)) {
                if let Some(r) = l.rings.first() {
                    grid(&line(r), step, a.offset, |q| list.push(Site::new(q, P { x: 0.0, y: 1.0 }, base + i, step * step).tag("use", l.land_use.clone())));
                }
            }
            Shape::Area
        }
        "water_edge" => {
            for (i, s) in m.surfaces.iter().enumerate().filter(|(_, s)| s.kind == a.s("kind").unwrap_or("water")) {
                for r in &s.rings {
                    for (q, n, _, _) in ring_walk(&line(r), step, step * 0.5) {
                        // banks face away from the water: the ring's outward normal
                        list.push(Site::new(gx::add(q, gx::mul(n, a.offset)), n, i, step));
                    }
                }
            }
            Shape::Line
        }
        "tree" => {
            let bbox = |r: &[P]| r.iter().fold((r[0], r[0]), |(lo, hi), q| (P { x: lo.x.min(q.x), y: lo.y.min(q.y) }, P { x: hi.x.max(q.x), y: hi.y.max(q.y) }));
            let in_bb = |q: P, lo: P, hi: P| q.x >= lo.x && q.x <= hi.x && q.y >= lo.y && q.y <= hi.y;
            let lot_rings: Vec<(P, P, Vec<P>)> = m
                .lots
                .iter()
                .filter_map(|l| l.rings.first().map(|r| line(r)))
                .filter(|r| !r.is_empty())
                .map(|r| {
                    let (lo, hi) = bbox(&r);
                    (lo, hi, r)
                })
                .collect();
            let surf_rings: Vec<(P, P, Vec<P>, &str)> = m
                .surfaces
                .iter()
                .filter_map(|s| s.rings.first().map(|r| (line(r), s.kind.as_str())))
                .filter(|(r, _)| !r.is_empty())
                .map(|(r, k)| {
                    let (lo, hi) = bbox(&r);
                    (lo, hi, r, k)
                })
                .collect();
            for (i, t) in m.trees.iter().enumerate() {
                let q = p(t.p);
                let on_lot = lot_rings.iter().any(|(lo, hi, r)| in_bb(q, *lo, *hi) && inside(q, r));
                let ground = surf_rings.iter().rev().find(|(lo, hi, r, _)| in_bb(q, *lo, *hi) && inside(q, r)).map(|(_, _, _, k)| (*k).to_string()).unwrap_or_default();
                list.push(
                    Site::new(q, P { x: 0.0, y: 1.0 }, i, 1.0)
                        .tag("leaf_cycle", t.leaf_cycle.clone())
                        .tag("leaf", t.leaf.clone())
                        .tag("genus", t.genus.clone())
                        .tag("on_lot", if on_lot { "yes" } else { "no" })
                        .tag("crown", t.crown.to_string())
                        .tag("ground", ground),
                );
            }
            Shape::Point
        }
        "bridge" => {
            // along each deck's long axis
            for (i, b) in m.bridges.iter().enumerate() {
                let Some((c, u, hl, hw)) = gx::obb(&gx::poly_of(&b.rings)) else { continue };
                let mut s = -hl + step * 0.5;
                while s < hl {
                    list.push(Site::new(gx::add(c, gx::mul(u, s)), gx::perp(u), i, step).tag("width", (hw * 2.0).to_string()).tag("kind", b.kind.clone()));
                    s += step;
                }
            }
            Shape::Line
        }
        "barrier" => {
            for (i, b) in m.barriers.iter().enumerate() {
                let l = line(&b.line);
                let len = gx::length(&l);
                let mut s = step * 0.5;
                while s < len {
                    let (q, u) = gx::along(&l, s);
                    let mut site = Site::new(q, gx::perp(u), i, step)
                        .tag("kind", b.kind.clone())
                        .tag("form", b.form.clone())
                        .tag("material", b.material.clone())
                        .tag("filled", if b.filled_by.is_empty() { "no" } else { "yes" });
                    site.host = Host::Barrier { barrier: i, along: s };
                    list.push(site);
                    s += step;
                }
            }
            Shape::Line
        }
        _ => return None,
    };
    Some(Sites { shape, list })
}
