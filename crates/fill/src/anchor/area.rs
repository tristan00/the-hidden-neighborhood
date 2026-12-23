use super::{Args, Host, Shape, Site, Sites};
use crate::common::{inside, line, p, ring_area, ring_walk, scan_ring};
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

fn poly_rings(rings: &[Vec<[f64; 2]>]) -> Vec<PolyRings> {
    let mut out: Vec<(PolyRings, f64)> = vec![];
    for ring in rings {
        let r = line(ring);
        if r.len() < 3 {
            continue;
        }
        let (lo, hi) = bbox_of(&r);
        let a = ring_area(&r);
        if let Some(((plo, phi, pouter, pholes), parea)) = out.last_mut() {
            if in_bb(r[0], *plo, *phi) && inside(r[0], pouter) && a < *parea {
                pholes.push((lo, hi, r));
                continue;
            }
        }
        out.push(((lo, hi, r, vec![]), a));
    }
    out.into_iter().map(|(p, _)| p).collect()
}

fn grid(rings: &[Vec<[f64; 2]>], step: f64, inset: f64, mut f: impl FnMut(P)) {
    for (_, _, r, holes) in poly_rings(rings) {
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
            let want = a.s("kind").unwrap_or("water");
            let mut water_polys: Vec<geo::MultiPolygon> = m
                .surfaces
                .iter()
                .filter(|s| s.kind == want)
                .map(|s| gx::poly_of(&s.rings))
                .collect();
            if want == "water" {
                water_polys.extend(m.water.iter().map(|w| gx::poly_of(&w.rings)));
            }
            let merged = gx::union_all(&water_polys);
            let water_boxes = gx::PolyBoxes::of(&merged);
            let bridges = gx::union_all(&m.bridges.iter().map(|b| gx::poly_of(&b.rings)).collect::<Vec<_>>());
            let mut bridge_edges = gx::SegIndex::new();
            bridge_edges.add_mp(&bridges, 0);
            let bridge_boxes = gx::PolyBoxes::of(&bridges);
            let mut road_edges = gx::SegIndex::new();
            for (si, st) in m.streets.iter().enumerate() {
                if !st.line.is_empty() {
                    road_edges.add_line(&line(&st.line), si);
                }
            }
            for (i, poly) in merged.0.iter().enumerate() {
                for r in std::iter::once(poly.exterior()).chain(poly.interiors().iter()) {
                    let pts: Vec<P> = r.0.clone();
                    for (q, raw_n, _, _) in ring_walk(&pts, step, step * 0.5) {
                        let out_pos = gx::add(q, gx::mul(raw_n, 0.35));
                        let out_neg = gx::sub(q, gx::mul(raw_n, 0.35));
                        let n = if !water_boxes.contains_pt(out_pos) {
                            raw_n
                        } else if !water_boxes.contains_pt(out_neg) {
                            gx::mul(raw_n, -1.0)
                        } else {
                            continue;
                        };
                        let at = gx::add(q, gx::mul(n, a.offset));
                        if water_boxes.contains_pt(at)
                            || bridge_boxes.contains_pt(at)
                            || bridge_edges.near(at, 2.5).is_some()
                            || road_edges.near(at, 10.0).is_some_and(|(_, d, si)| d < m.streets[si].half[0].max(m.streets[si].half[1]) + 2.0)
                        {
                            continue;
                        }
                        list.push(Site::new(at, n, i, step));
                    }
                }
            }
            Shape::Line
        }
        "tree" => {
            let need_lot = a.need_tags || a.when.is_some_and(|w| w.contains_key("on_lot"));
            let need_ground = a.need_tags || a.when.is_some_and(|w| w.contains_key("ground"));
            let lot_rings: Vec<_> = if need_lot { m.lots.iter().flat_map(|l| poly_rings(&l.rings)).collect() } else { vec![] };
            let surf_rings: Vec<_> = if need_ground { m.surfaces.iter().flat_map(|s| poly_rings(&s.rings).into_iter().map(move |p| (p, s.kind.as_str()))).collect() } else { vec![] };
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
        "island" => {
            for (i, s) in m.surfaces.iter().enumerate().filter(|(_, s)| s.kind == "island") {
                for r in &s.rings {
                    let poly = gx::poly_of(&vec![r.clone()]);
                    let Some((ctr, u, hl, hw)) = gx::obb(&poly) else { continue };
                    let road_dir = crate::common::nearest_street(m, ctr).map(|(si, _, _, _)| {
                        let sl = line(&m.streets[si].line);
                        let (_, _, k) = gx::line_closest(ctr, &sl);
                        gx::norm(gx::sub(sl[(k + 1).min(sl.len() - 1)], sl[k]))
                    });
                    let (ax, len) = if hl >= hw { (u, hl * 2.0) } else { (gx::perp(u), hw * 2.0) };
                    let face = road_dir.unwrap_or(ax);
                    if len >= 4.2 {
                        let off = len * 0.5 - 0.9;
                        list.push(Site::new(gx::add(ctr, gx::mul(ax, off)), face, i, 1.0));
                        list.push(Site::new(gx::sub(ctr, gx::mul(ax, off)), gx::mul(face, -1.0), i, 1.0));
                    } else {
                        list.push(Site::new(ctr, face, i, 1.0));
                    }
                }
            }
            Shape::Point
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

    #[test]
    fn poly_rings_splits_disjoint_outers_and_keeps_holes() {
        let a = vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0], [0.0, 0.0]];
        let a_hole = vec![[3.0, 3.0], [7.0, 3.0], [7.0, 7.0], [3.0, 7.0], [3.0, 3.0]];
        let b = vec![[20.0, 0.0], [30.0, 0.0], [30.0, 10.0], [20.0, 10.0], [20.0, 0.0]];
        let polys = poly_rings(&[a, a_hole, b]);
        assert_eq!(polys.len(), 2);
        assert_eq!(polys[0].3.len(), 1);
        assert_eq!(polys[1].3.len(), 0);
        let mut pts = vec![];
        grid(&[vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0], [0.0, 0.0]], vec![[20.0, 0.0], [30.0, 0.0], [30.0, 10.0], [20.0, 10.0], [20.0, 0.0]]], 2.0, 0.0, |q| pts.push(q));
        assert!(pts.iter().any(|q| q.x > 1.0 && q.x < 9.0));
        assert!(pts.iter().any(|q| q.x > 21.0 && q.x < 29.0));
    }
}
