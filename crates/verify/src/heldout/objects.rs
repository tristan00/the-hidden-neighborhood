//! Held-out objects: points (trees, props, businesses), lines (barriers, sidewalks), footprints and
//! yard objects. Each comparison gives how much of what was withheld the map found and how much of
//! what the map drew lies on something withheld (false finds counted), and the same for a trivial
//! layout beside it: points spread evenly at the map's own count, every lot line a fence, every
//! block one building, one object per lot, lines laid at random over the map's surfaces.

use super::matching;
use super::stats::{median, opt, ratio, share};
use super::{inside, round, square, Def, Holdout};
use anyhow::Result;
use geo::{Area, BooleanOps, Contains, Distance, Euclidean, InteriorPoint, Intersects, MultiPolygon};
use map::claims::{matches, Claim};
use map::gx::{self, P};
use observe::world::World;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;

fn pt(q: &[f64; 2]) -> P {
    P { x: q[0], y: q[1] }
}

/// withheld points found by map points within `reach` (with the median offset of those found), and
/// map points with a withheld one within `reach`
fn point_scores(theirs: &[P], ours: &[P], reach: f64) -> Value {
    let near = |p: &P, set: &[P]| set.iter().map(|q| gx::dist(*p, *q)).min_by(|a, b| a.total_cmp(b)).filter(|d| *d <= reach);
    let found: Vec<f64> = theirs.iter().filter_map(|p| near(p, ours)).collect();
    let right = ours.iter().filter(|p| near(p, theirs).is_some()).count();
    json!({
        "found": share(found.len(), theirs.len()),
        "right": share(right, ours.len()),
        "median_offset_m": opt(median(&found)),
        "map_objects": ours.len(),
    })
}

/// `n` points evenly over the square (rows of a square lattice)
pub(crate) fn grid(n: usize, half: f64) -> Vec<P> {
    let k = (n as f64).sqrt().ceil().max(1.0) as usize;
    let s = 2.0 * half / k as f64;
    (0..n).map(|i| P { x: -half + s * ((i % k) as f64 + 0.5), y: -half + s * ((i / k) as f64 + 0.5) }).collect()
}

/// `n` points evenly along the map's kerbs (each street's edges), inside the square
fn kerbs(w: &World, n: usize) -> Vec<P> {
    let sides: Vec<(Vec<P>, f64)> = w.map.streets.iter().flat_map(|s| {
        let l: Vec<P> = s.line.iter().map(pt).collect();
        [(l.clone(), s.half[0]), (l, -s.half[1])]
    }).collect();
    let total: f64 = sides.iter().map(|(l, _)| gx::length(l)).sum();
    if n == 0 || total <= 0.0 {
        return vec![];
    }
    let step = total / n as f64;
    let mut out = vec![];
    let mut at = step / 2.0;
    for (l, off) in &sides {
        let len = gx::length(l);
        while at < len {
            let (p, d) = gx::along(l, at);
            out.push(gx::add(p, gx::mul(gx::perp(d), *off)));
            at += step;
        }
        at -= len;
    }
    out.into_iter().filter(|p| inside(*p, w.half)).collect()
}

pub(crate) fn points(h: &Holdout, withheld: &[Claim], w: &World) -> Value {
    let map = &w.map;
    let ours: Vec<P> = match h.layer.as_str() {
        "trees" => map.trees.iter().map(|t| pt(&t.p)).collect(),
        "props" => map.props.iter().filter(|p| matches(Some(&p.kind), &h.kinds)).map(|p| pt(&p.p)).collect(),
        _ => vec![],
    };
    let ours: Vec<P> = ours.into_iter().filter(|p| inside(*p, w.half)).collect();
    let theirs: Vec<P> = withheld.iter().filter_map(|c| c.point()).filter(|p| inside(*p, w.half)).collect();
    let base = match h.baseline.as_str() {
        "kerbs" => kerbs(w, ours.len()),
        _ => grid(ours.len(), w.half),
    };
    let mut r = point_scores(&theirs, &ours, h.reach);
    r["compare"] = json!(format!("withheld points with a map {} within {} m (found); map ones with a withheld one within it (right)", h.layer, h.reach));
    r["baseline"] = point_scores(&theirs, &base, h.reach);
    r["baseline"]["what"] = json!(format!("as many points as the map has, evenly along the {}", if h.baseline == "kerbs" { "kerbs" } else { "square" }));
    r
}

/// withheld business points against map buildings that hold a business, beside every map
/// building holding one
pub(crate) fn businesses(h: &Holdout, withheld: &[Claim], w: &World) -> Value {
    let polys = |all: bool| -> Vec<MultiPolygon> { w.map.buildings.iter().filter(|b| all || !b.business.is_empty()).map(|b| gx::poly_of(&b.rings)).collect() };
    let pts: Vec<P> = withheld.iter().filter_map(|c| c.point()).filter(|p| inside(*p, w.half)).collect();
    let found = |bs: &[MultiPolygon]| pts.iter().filter(|p| bs.iter().any(|b| Euclidean.distance(&geo::Point(**p), b) <= h.reach)).count();
    let (with, all) = (polys(false), polys(true));
    json!({
        "compare": format!("withheld business points within {} m of a map building holding a business", h.reach),
        "found": share(found(&with), pts.len()),
        "map_objects": with.len(),
        "baseline": {"what": "every map building holds a business", "found": share(found(&all), pts.len()), "map_objects": all.len()},
    })
}

/// samples every `step` m along lines, those inside the square
pub(crate) fn samples(lines: &[Vec<P>], step: f64, half: f64) -> Vec<P> {
    lines.iter().flat_map(|l| matching::along(l, step)).map(|(p, _)| p).filter(|p| inside(*p, half)).collect()
}

/// withheld length within `reach` of `ours` (found) and length of `ours` within `reach` of withheld
/// lines (right)
fn line_scores(theirs: &[Vec<P>], ours: &[Vec<P>], reach: f64, step: f64, half: f64) -> (Value, Value, f64) {
    let index = |ls: &[Vec<P>]| {
        let mut i = gx::SegIndex::new();
        for (k, l) in ls.iter().enumerate() {
            i.add_line(l, k);
        }
        i
    };
    let (ti, oi) = (index(theirs), index(ours));
    let s = samples(theirs, step, half);
    let found = s.iter().filter(|p| oi.near(**p, reach).is_some()).count();
    let o = samples(ours, step, half);
    let right = o.iter().filter(|p| ti.near(**p, reach).is_some()).count();
    (share(found, s.len()), share(right, o.len()), o.len() as f64 * step)
}

pub(crate) fn lines(h: &Holdout, withheld: &[Claim], w: &World, step: f64) -> Value {
    let half = w.half;
    let theirs: Vec<Vec<P>> = withheld.iter().filter_map(|c| c.line().cloned()).collect();
    let ours: Vec<(String, Vec<P>)> = match h.layer.as_str() {
        "barriers" => w.map.barriers.iter().map(|b| (b.source.clone(), b.line.iter().map(pt).collect())).collect(),
        _ => vec![],
    };
    let all: Vec<Vec<P>> = ours.iter().map(|x| x.1.clone()).collect();
    let (found, right, map_m) = line_scores(&theirs, &all, h.reach, step, half);
    let mut by: BTreeMap<String, Vec<Vec<P>>> = BTreeMap::new();
    for (s, l) in ours {
        by.entry(s).or_default().push(l);
    }
    let by_source: BTreeMap<String, Value> = by.iter().map(|(k, ls)| {
        let (_, r, m) = line_scores(&theirs, ls, h.reach, step, half);
        (k.clone(), json!({"right": r, "map_m": round(m)}))
    }).collect();
    // every lot line a fence
    let lot_lines: Vec<Vec<P>> = w.lots.iter().flat_map(|l| matching::rings(&l.poly)).collect();
    let (bf, br, bm) = line_scores(&theirs, &lot_lines, h.reach, step, half);
    json!({
        "compare": format!("withheld length within {} m of a map {} line (found); map length within {} m of a withheld line (right), also by the map line's source", h.reach, h.layer, h.reach),
        "found": found,
        "right": right,
        "withheld_m": round(samples(&theirs, step, half).len() as f64 * step),
        "map_m": round(map_m),
        "by_source": by_source,
        "baseline": {"what": "every lot line a barrier", "found": bf, "right": br, "map_m": round(bm)},
    })
}

pub(crate) fn lines_on(h: &Holdout, withheld: &[Claim], w: &World, step: f64) -> Value {
    let map = &w.map;
    let half = w.half;
    let on = gx::union_all(&map.surfaces.iter().filter(|s| matches(Some(&s.kind), &h.layer)).map(|s| gx::poly_of(&s.rings)).collect::<Vec<_>>());
    let grown = if h.reach > 0.0 { geo::Buffer::buffer(&on, h.reach) } else { on };
    let theirs: Vec<Vec<P>> = withheld.iter().filter_map(|c| c.line().cloned()).collect();
    let s = samples(&theirs, step, half);
    let hit = s.iter().filter(|p| grown.contains(&geo::Point(**p))).count();
    // what the map has where a withheld line is missed (last surface drawn there wins)
    let polys: Vec<(String, MultiPolygon)> = map.surfaces.iter().map(|x| (x.kind.clone(), gx::poly_of(&x.rings))).collect();
    let mut missed: BTreeMap<String, usize> = BTreeMap::new();
    for p in s.iter().filter(|p| !grown.contains(&geo::Point(**p))) {
        let k = polys.iter().rev().find(|(_, m)| m.contains(&geo::Point(*p))).map(|(k, _)| k.clone()).unwrap_or_else(|| "nothing".into());
        *missed.entry(k).or_default() += 1;
    }
    let sq = square(half);
    json!({
        "compare": format!("withheld length lying on map surfaces {} (within {} m)", h.layer, h.reach),
        "found": share(hit, s.len()),
        "withheld_m": round(s.len() as f64 * step),
        "missed_m_on": missed.iter().map(|(k, n)| (k.clone(), json!(round(*n as f64 * step)))).collect::<serde_json::Map<String, Value>>(),
        "baseline": {"what": "lines laid at random: the share of the square those surfaces cover", "found": ratio(grown.intersection(&sq).unsigned_area(), sq.unsigned_area())},
    })
}

/// footprint area found and precise, and the objects matched one to one
fn footprint_scores(d: &Def, theirs: &[MultiPolygon], ours: &[MultiPolygon]) -> Value {
    let their_all = gx::union_all(theirs);
    // a withheld source may cover only part of the place: precision is measured on the map
    // buildings that stand on a withheld footprint
    let on: Vec<MultiPolygon> = ours.iter().filter(|o| o.intersects(&their_all)).cloned().collect();
    let on_all = gx::union_all(&on);
    let our_all = gx::union_all(ours);
    let mut r = json!({
        "found": ratio(their_all.intersection(&our_all).unsigned_area(), their_all.unsigned_area()),
        "precise": ratio(on_all.intersection(&their_all).unsigned_area(), on_all.unsigned_area()),
        "map_objects": ours.len(),
        "map_objects_on_withheld": on.len(),
    });
    r["objects"] = matching::areas(theirs, &on, d).out(d);
    r
}

pub(crate) fn buildings(d: &Def, withheld: &[Claim], w: &World) -> Value {
    let sq = square(w.half);
    let clip = |m: &MultiPolygon| gx::clean(m.intersection(&sq));
    let theirs: Vec<MultiPolygon> = withheld.iter().filter_map(|c| c.area().map(clip)).filter(|a| !a.0.is_empty()).collect();
    let ours: Vec<MultiPolygon> = w.map.buildings.iter().map(|b| clip(&gx::poly_of(&b.rings))).filter(|a| !a.0.is_empty()).collect();
    let blocks: Vec<MultiPolygon> = w.blocks.0.iter().map(|p| clip(&gx::mp(p.clone()))).filter(|a| !a.0.is_empty()).collect();
    let mut r = footprint_scores(d, &theirs, &ours);
    r["compare"] = json!("footprint area: withheld covered by map buildings (found); area of the map buildings on withheld footprints that lies on them (precise); objects matched one to one");
    r["baseline"] = footprint_scores(d, &theirs, &blocks);
    r["baseline"]["what"] = json!("every block one building");
    r
}

/// one type of yard object: withheld areas of `kind` (attributes matching `where`) against map
/// objects of `map_kinds` on the `layer` ("surfaces": surface kinds, "buildings": building classes)
#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub(crate) struct ObjType {
    pub(crate) name: String,
    pub(crate) kind: String,
    #[serde(default)]
    pub(crate) r#where: BTreeMap<String, String>,
    pub(crate) layer: String,
    pub(crate) map_kinds: String,
    /// smaller objects (m2) on either side are not compared
    pub(crate) min_area: f64,
}

/// yard objects of each type matched one to one, their union's area IoU, and objects per lot
pub(crate) fn yard(d: &Def, h: &Holdout, withheld: &[Claim], w: &World) -> Result<Value> {
    let lots: Vec<&MultiPolygon> = w.lots.iter().map(|l| &l.poly).filter(|m| m.interior_point().is_some_and(|p| inside(p.0, w.half))).collect();
    let per_lot = |n: usize| ratio(n as f64, lots.len() as f64);
    let centred = |m: &MultiPolygon, min: f64| m.unsigned_area() >= min && m.interior_point().is_some_and(|p| inside(p.0, w.half));
    let mut out = serde_json::Map::new();
    for t in &h.objects {
        let theirs: Vec<MultiPolygon> = withheld
            .iter()
            .filter(|c| matches(Some(&c.kind), &t.kind) && t.r#where.iter().all(|(k, p)| matches(c.s(k), p)))
            .filter_map(|c| c.area().cloned())
            .filter(|m| centred(m, t.min_area))
            .collect();
        let ours: Vec<MultiPolygon> = match t.layer.as_str() {
            "surfaces" => w.map.surfaces.iter().filter(|s| matches(Some(&s.kind), &t.map_kinds)).map(|s| gx::poly_of(&s.rings)).collect(),
            "buildings" => w.map.buildings.iter().filter(|b| matches(Some(&b.class), &t.map_kinds)).map(|b| gx::poly_of(&b.rings)).collect(),
            other => anyhow::bail!("defs/verify.toml: holdout {}: objects {}: layer {other} is not surfaces or buildings", h.name, t.name),
        };
        let ours: Vec<MultiPolygon> = ours.into_iter().filter(|m| centred(m, t.min_area)).collect();
        if theirs.is_empty() {
            out.insert(t.name.clone(), json!({"result": "no truth here", "map_per_lot": per_lot(ours.len())}));
            continue;
        }
        // the trivial layout: one object of the median withheld size at each lot's interior point
        let size = median(&theirs.iter().map(|m| m.unsigned_area()).collect::<Vec<_>>()).unwrap_or(0.0);
        let r = size.sqrt() / 2.0;
        let base: Vec<MultiPolygon> = lots.iter().filter_map(|l| l.interior_point()).map(|p| gx::mp(gx::rect_poly(p.x() - r, p.y() - r, p.x() + r, p.y() + r))).collect();
        let iou = |a: &[MultiPolygon], b: &[MultiPolygon]| {
            let (ua, ub) = (gx::union_all(a), gx::union_all(b));
            ratio(ua.intersection(&ub).unsigned_area(), ua.union(&ub).unsigned_area())
        };
        let mut m = matching::areas(&theirs, &ours, d).out(d);
        m["area_iou"] = iou(&theirs, &ours);
        m["withheld_per_lot"] = per_lot(theirs.len());
        m["map_per_lot"] = per_lot(ours.len());
        let mut b = matching::areas(&theirs, &base, d).out(d);
        b["area_iou"] = iou(&theirs, &base);
        b["what"] = json!("one object of the median withheld size at each lot's interior point");
        m["baseline"] = b;
        out.insert(t.name.clone(), m);
    }
    Ok(json!({
        "compare": "withheld yard objects of each type against the map's (at least each type's minimum area): matched one to one, found and right where the other side covers a share of them, area IoU of all of them, objects per lot",
        "lots": lots.len(),
        "by_type": out,
    }))
}

#[cfg(test)]
mod t {
    use super::*;

    #[test]
    fn point_baselines_spread_the_maps_count() {
        map::defs::init(&map::defs::test_root());
        let g = grid(10, 50.0);
        assert_eq!(g.len(), 10);
        assert!(g.iter().all(|p| inside(*p, 50.0)));
        let theirs = vec![P { x: 0.0, y: 0.0 }, P { x: 40.0, y: 40.0 }];
        let r = point_scores(&theirs, &[P { x: 1.0, y: 0.0 }, P { x: -30.0, y: 0.0 }], 3.0);
        assert_eq!(r["found"], json!(0.5));
        assert_eq!(r["right"], json!(0.5));
        assert_eq!(r["median_offset_m"], json!(1.0));
    }

    #[test]
    fn line_scores_count_both_ways() {
        map::defs::init(&map::defs::test_root());
        let theirs = vec![vec![P { x: 0.0, y: 0.0 }, P { x: 10.0, y: 0.0 }]];
        let ours = vec![vec![P { x: 0.0, y: 1.0 }, P { x: 5.0, y: 1.0 }], vec![P { x: 0.0, y: 20.0 }, P { x: 5.0, y: 20.0 }]];
        let (f, r, m) = line_scores(&theirs, &ours, 1.5, 1.0, 100.0);
        // the withheld sample at x 5.5 is 1.1 m from the end of the first map line
        assert_eq!(f, json!(0.6));
        assert_eq!(r, json!(0.5));
        assert_eq!(m, 10.0);
    }
}
