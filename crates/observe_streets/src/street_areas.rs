//! What sources map on and beside the carriageway as areas and crossings of lines, read by
//! `street_surface`: mapped carriageway areas (`area:highway`) drawn in their own stated surface;
//! traffic islands a source maps as areas, and the median between the two carriageways of a
//! divided road, standing on the curb; continuous footways (a separately mapped sidewalk running
//! across a side street's mouth with no crossing mapped there: the sidewalk carries on at its own
//! level); and the paving between the sidewalk and the walls of shopfronts where the imagery shows
//! it paved or hidden (never where it shows plants).

use map::claims::matches;
use map::gx::{self, P};
use observe::world::World;
use geo::{Area, MultiPolygon};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Areas {
    /// mapped carriageway areas: claim kind, the types that are carriageway, and those that are islands
    pub area_kind: String,
    pub carriage_types: String,
    pub island_types: String,
    /// divided roads: one-way pieces of the same name whose lines are at most this far apart (m)
    pub median_max: f64,
    /// medians narrower than this (m) are a painted gap, not a raised island
    pub median_min: f64,
    /// separately mapped sidewalks crossing classes of these side streets, and crossings within
    /// `crossing_reach` (m) of where they cross
    pub sidewalk_kind: String,
    pub side_classes: String,
    pub crossing_kinds: Vec<String>,
    pub crossing_reach: f64,
    pub sidewalk_width: f64,
    /// shopfronts: building kinds, the most gap (m) paved to the wall, the cover classes that pave
    /// or hide it, and those that are plants
    pub shop_kinds: String,
    pub shop_gap: f64,
    pub shop_step: f64,
    pub paved_cover: String,
    pub plants_cover: String,
}

/// (kind, area) of mapped carriageway areas stating a surface, through `kind_of`
pub fn area_surfaces(w: &World, a: &Areas, carriage: &MultiPolygon, kind_of: &dyn Fn(&str) -> Option<String>) -> Vec<(String, MultiPolygon)> {
    w.facts.get(&a.area_kind).iter().filter(|c| matches(c.s("type"), &a.carriage_types)).filter_map(|c| {
        let k = kind_of(c.s("surface")?)?;
        let m = gx::clean(gx::inter(c.area()?, carriage));
        (!m.0.is_empty()).then_some((k, m))
    }).collect()
}

/// mapped traffic islands and the medians between the carriageways of divided roads
pub fn islands(w: &World, a: &Areas) -> (Vec<MultiPolygon>, usize, usize) {
    let mapped: Vec<MultiPolygon> = w.facts.get(&a.area_kind).iter().filter(|c| matches(c.s("type"), &a.island_types)).filter_map(|c| c.area().cloned()).collect();
    let n_mapped = mapped.len();
    let mut out = mapped;
    let edges = &w.net.edges;
    let mut medians = 0;
    for (i, e) in edges.iter().enumerate() {
        let st = &w.map.streets[e.street];
        if !st.oneway || st.name.is_empty() || e.shared {
            continue;
        }
        let mid = gx::along(&e.pts, gx::length(&e.pts) / 2.0).0;
        for f in edges.iter().skip(i + 1) {
            let sf = &w.map.streets[f.street];
            if !sf.oneway || sf.name != st.name || f.shared {
                continue;
            }
            let (q, _, k) = gx::line_closest(mid, &f.pts);
            let gap = gx::dist(mid, q);
            if gap > a.median_max {
                continue;
            }
            // the side of e that faces f, and of f that faces e
            let (_, te) = gx::along(&e.pts, gx::length(&e.pts) / 2.0);
            let se = if gx::cross(te, gx::sub(q, mid)) > 0.0 { 0 } else { 1 };
            let tf = gx::sub(f.pts[(k + 1).min(f.pts.len() - 1)], f.pts[k]);
            let sf_ = if gx::cross(tf, gx::sub(mid, q)) > 0.0 { 0 } else { 1 };
            if gap - e.hw[se] - f.hw[sf_] < a.median_min {
                continue;
            }
            let side = |l: &[P], s: usize, from: f64, to: f64| if s == 0 { gx::strip(l, to, -from) } else { gx::strip(l, -from, to) };
            let m = gx::inter(&side(&e.pts, se, e.hw[se], gap), &side(&f.pts, sf_, f.hw[sf_], gap));
            let m = gx::clean(gx::minus(&m, &gx::parts_near(&w.net.carriage, &m)));
            if m.unsigned_area() > 0.0 {
                out.push(m);
                medians += 1;
            }
        }
    }
    (out, n_mapped, medians)
}

/// sidewalk pieces carried across side streets' mouths
pub fn continuous(w: &World, a: &Areas) -> MultiPolygon {
    use rayon::prelude::*;
    let crossings: Vec<P> = a.crossing_kinds.iter().flat_map(|k| w.facts.get(k).iter()).filter_map(|c| c.point().or_else(|| c.line().map(|l| gx::along(l, gx::length(l) / 2.0).0))).collect();
    let side: Vec<MultiPolygon> = w.net.edges.iter().filter(|e| matches(Some(&w.map.streets[e.street].class), &a.side_classes)).map(|e| gx::strip(&e.pts, e.hw[0], e.hw[1])).collect();
    let side = gx::inter(&gx::union_all(&side), &w.net.carriage);
    let out: Vec<MultiPolygon> = w
        .facts
        .get(&a.sidewalk_kind)
        .par_iter()
        .flat_map_iter(|c| {
            let mut local = vec![];
            let Some(l) = c.line() else { return local };
            let width = c.f("width").unwrap_or(a.sidewalk_width);
            let strip = gx::strip(l, width / 2.0, width / 2.0);
            let near_side = gx::parts_near(&side, &strip);
            if near_side.0.is_empty() {
                return local;
            }
            let over = gx::clean(gx::inter(&strip, &near_side));
            for p in over.0 {
                let centre = geo::Centroid::centroid(&p).map(|c| c.0);
                if centre.is_some_and(|q| !crossings.iter().any(|x| gx::dist(*x, q) <= a.crossing_reach)) {
                    local.push(MultiPolygon::new(vec![p]));
                }
            }
            local
        })
        .collect();
    gx::clean(gx::union_all(&out))
}

/// the gap between a sidewalk's outer edge and the shopfront walls behind it, where paved or hidden
pub fn shopfront(w: &World, a: &Areas) -> MultiPolygon {
    use rayon::prelude::*;
    let mut idx = gx::SegIndex::new();
    for (i, b) in w.bld.iter().enumerate() {
        if matches(Some(&b.b.kind), &a.shop_kinds) {
            idx.add_mp(&b.poly, i);
        }
    }
    let out: Vec<MultiPolygon> = w
        .net
        .edges
        .par_iter()
        .flat_map_iter(|e| {
            let mut local = vec![];
            let total = gx::length(&e.pts);
            let n = (total / a.shop_step).ceil().max(1.0) as usize;
            for s in 0..2 {
                if e.walk[s] <= 0.0 {
                    continue;
                }
                let sg = if s == 0 { 1.0 } else { -1.0 };
                for k in 0..n {
                    let (p0, t) = gx::along(&e.pts, total * k as f64 / n as f64);
                    let p1 = gx::along(&e.pts, total * (k + 1) as f64 / n as f64).0;
                    let ray = gx::mul(gx::perp(t), sg);
                    let from = gx::add(p0, gx::mul(ray, e.outer(s)));
                    let Some((g, _)) = idx.ray(from, ray, a.shop_gap) else { continue };
                    if g <= 0.0 {
                        continue;
                    }
                    let piece = if s == 0 { gx::strip(&[p0, p1], e.outer(s) + g, -e.outer(s)) } else { gx::strip(&[p0, p1], -e.outer(s), e.outer(s) + g) };
                    let piece = gx::minus(&piece, &gx::parts_near(&w.net.outer, &piece));
                    if piece.0.is_empty() {
                        continue;
                    }
                    let (shares, cells) = w.cover.as_ref().map(|c| c.shares(&piece)).unwrap_or_default();
                    let share = |pat: &str| shares.iter().filter(|(c, _)| matches(Some(c), pat)).map(|(_, v)| v).sum::<f64>();
                    if cells > 0 && share(&a.paved_cover) > share(&a.plants_cover) {
                        local.push(piece);
                    }
                }
            }
            local
        })
        .collect();
    if out.is_empty() {
        return MultiPolygon(vec![]);
    }
    let merged = gx::union_all(&out);
    let blds = gx::union_all(&w.bld.iter().map(|b| b.poly.clone()).collect::<Vec<_>>());
    gx::clean(gx::minus(&merged, &gx::parts_near(&blds, &merged)))
}
