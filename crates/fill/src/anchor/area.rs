//! Area and line anchors: `area` (a grid over surfaces of the listed kinds, or lots of the listed
//! uses: `kinds`, `uses` are `|`-separated), `water_edge` (along the banks, out of the water),
//! `tree` (each tree; `ground` tags the surface it stands in), `bridge` (along each deck's long
//! axis), `barrier` (along fences, walls and hedges).

use super::{Args, Host, Shape, Site, Sites};
use crate::common::{inside, line, p, ring_walk, scan_ring};
use map::gx::{self, P};
use map::schema::Map;

fn bbox_of(r: &[P]) -> (P, P) {
    r.iter().fold((r[0], r[0]), |(lo, hi), q| (P { x: lo.x.min(q.x), y: lo.y.min(q.y) }, P { x: hi.x.max(q.x), y: hi.y.max(q.y) }))
}

fn in_bb(q: P, lo: P, hi: P) -> bool {
    q.x >= lo.x && q.x <= hi.x && q.y >= lo.y && q.y <= hi.y
}

fn in_rings(q: P, outer: &[P], holes: &[(P, P, Vec<P>)]) -> bool {
    inside(q, outer) && !holes.iter().any(|(lo, hi, h)| in_bb(q, *lo, *hi) && inside(q, h))
}

type PolyRings = (P, P, Vec<P>, Vec<(P, P, Vec<P>)>);

fn poly_rings(rings: &[Vec<[f64; 2]>]) -> Option<PolyRings> {
    let r = line(rings.first()?);
    if r.len() < 3 {
        return None;
    }
    let (lo, hi) = bbox_of(&r);
    let holes = rings.iter().skip(1).map(|h| line(h)).filter(|h| h.len() >= 3).map(|h| {
        let (hlo, hhi) = bbox_of(&h);
        (hlo, hhi, h)
    }).collect();
    Some((lo, hi, r, holes))
}

fn grid(rings: &[Vec<[f64; 2]>], step: f64, inset: f64, mut f: impl FnMut(P)) {
    let Some((_, _, r, holes)) = poly_rings(rings) else { return };
    let seg_idx = (inset > 0.0 && (r.len() > 32 || !holes.is_empty())).then(|| {
        let mut idx = gx::SegIndex::new();
        idx.add_line(&r, 0);
        for (_, _, h) in &holes {
            idx.add_line(h, 0);
        }
        idx
    });
    scan_ring(&r, step, |q| {
        if holes.iter().any(|(lo, hi, h)| in_bb(q, *lo, *hi) && inside(q, h)) {
            return;
        }
        let clear = if inset <= 0.0 {
            true
        } else if let Some(idx) = &seg_idx {
            idx.near(q, inset).is_none_or(|(_, d, _)| d >= inset)
        } else {
            gx::line_dist(q, &r) >= inset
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
            let need_tags = a.need_tags || a.when.is_none();
            let check_other = |keys: &[&str]| a.when.is_some_and(|w| w.keys().any(|k| !keys.contains(&k.as_str())));
            let surf_extra = check_other(&["kind", "on_lot"]);
            let lot_extra = check_other(&["use"]);
            let h = m.meta.half_size;
            let in_map = |q: P| h <= 0.0 || (q.x.abs() <= h && q.y.abs() <= h);
            for (i, s) in m.surfaces.iter().enumerate().filter(|(_, s)| listed(a.s("kinds"), &s.kind)) {
                let on_lot = if s.lot.is_some() { "yes" } else { "no" };
                if !a.allows("kind", &s.kind) || !a.allows("on_lot", on_lot) || (surf_extra && a.when.is_some_and(|w| !super::selects(&Site::new(P { x: 0.0, y: 0.0 }, P { x: 0.0, y: 1.0 }, i, 0.0).tag("kind", s.kind.clone()).tag("on_lot", on_lot), w))) {
                    continue;
                }
                grid(&s.rings, step, a.offset, |q| {
                    if !in_map(q) {
                        return;
                    }
                    let mut site = Site::new(q, P { x: 0.0, y: 1.0 }, i, step * step);
                    if need_tags {
                        site = site.tag("kind", s.kind.clone()).tag("on_lot", on_lot);
                    }
                    list.push(site);
                });
            }
            let base = m.surfaces.len();
            for (i, l) in m.lots.iter().enumerate().filter(|(_, l)| listed(a.s("uses"), &l.land_use)) {
                if !a.allows("use", &l.land_use) || (lot_extra && a.when.is_some_and(|w| !super::selects(&Site::new(P { x: 0.0, y: 0.0 }, P { x: 0.0, y: 1.0 }, base + i, 0.0).tag("use", l.land_use.clone()), w))) {
                    continue;
                }
                grid(&l.rings, step, a.offset, |q| {
                    if !in_map(q) {
                        return;
                    }
                    let mut site = Site::new(q, P { x: 0.0, y: 1.0 }, base + i, step * step);
                    if need_tags {
                        site = site.tag("use", l.land_use.clone());
                    }
                    list.push(site);
                });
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
            let need_lot = a.need_tags || a.when.is_some_and(|w| w.contains_key("on_lot"));
            let need_ground = a.need_tags || a.when.is_some_and(|w| w.contains_key("ground"));
            let lot_rings: Vec<_> = if need_lot { m.lots.iter().filter_map(|l| poly_rings(&l.rings)).collect() } else { vec![] };
            let surf_rings: Vec<_> = if need_ground { m.surfaces.iter().filter_map(|s| poly_rings(&s.rings).map(|p| (p, s.kind.as_str()))).collect() } else { vec![] };
            for (i, t) in m.trees.iter().enumerate() {
                if !a.allows("leaf_cycle", &t.leaf_cycle) || !a.allows("leaf", &t.leaf) || !a.allows("genus", &t.genus) {
                    continue;
                }
                let q = p(t.p);
                let on_lot = need_lot && lot_rings.iter().any(|(lo, hi, r, h)| in_bb(q, *lo, *hi) && in_rings(q, r, h));
                let on_lot_str = if on_lot { "yes" } else { "no" };
                if need_lot && !a.allows("on_lot", on_lot_str) {
                    continue;
                }
                let ground = if need_ground {
                    surf_rings.iter().rev().find(|((lo, hi, r, h), _)| in_bb(q, *lo, *hi) && in_rings(q, r, h)).map(|(_, k)| *k).unwrap_or("")
                } else {
                    ""
                };
                if need_ground && !a.allows("ground", ground) {
                    continue;
                }
                let mut site = Site::new(q, P { x: 0.0, y: 1.0 }, i, 1.0);
                if a.need_tags || a.when.is_some() {
                    site = site
                        .tag("leaf_cycle", t.leaf_cycle.clone())
                        .tag("leaf", t.leaf.clone())
                        .tag("genus", t.genus.clone())
                        .tag("on_lot", on_lot_str)
                        .tag("crown", t.crown.to_string())
                        .tag("ground", ground);
                }
                list.push(site);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn area_grid_excludes_polygon_holes() {
        let outer = vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0], [0.0, 0.0]];
        let hole = vec![[3.0, 3.0], [7.0, 3.0], [7.0, 7.0], [3.0, 7.0], [3.0, 3.0]];
        let mut pts = vec![];
        grid(&[outer, hole], 1.0, 0.0, |q| pts.push(q));
        assert!(!pts.is_empty());
        assert!(pts.iter().all(|q| !(q.x > 3.0 && q.x < 7.0 && q.y > 3.0 && q.y < 7.0)), "grid emitted points inside hole");
    }
}
