//! Held-out verification: for each holdout in `defs/verify.toml`, the place is rebuilt with one
//! source's claims of one kind withheld (from the facts, and that kind from the evidence inside the
//! square, so no measured value can see it). What the builder made is compared with what was
//! withheld. The builder never reads this.
//!
//! Comparisons: `points` (share of withheld points with a map object of the layer within reach),
//! `lines` (share of withheld line length within reach of a map line of the layer), `lines_on`
//! (share of withheld line length lying on map surfaces of given kinds), `buildings` (footprint
//! area found, and how much of the map buildings on withheld footprints lies on them), `heights`
//! (a holdout of attributes: the claims stay, their stated heights are withheld and compared with
//! the map building on each footprint).

use crate::core::build;
use crate::core::world::Place;
use crate::core::claims::{matches, Claim};
use crate::core::gx::{self, P};
use crate::core::ledger::Ledger;
use crate::core::map::Map;
use anyhow::Result;
use geo::{Area, BooleanOps, Contains, Distance, Euclidean, Intersects, MultiPolygon};
use serde::Deserialize;
use std::collections::BTreeMap;
use serde_json::{json, Value};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    holdout: Vec<Holdout>,
    /// spacing (m) of samples along withheld lines
    sample: f64,
}

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
struct Holdout {
    name: String,
    source: String,
    kind: String,
    compare: String,
    /// for points / lines: the map layer ("trees", "props", "barriers"); for lines_on: surface kinds
    #[serde(default)]
    layer: String,
    /// props kinds compared (points on the props layer)
    #[serde(default)]
    kinds: String,
    #[serde(default)]
    reach: f64,
    /// attribute names withheld (the claims themselves stay); empty withholds whole claims
    #[serde(default)]
    attrs: String,
}

pub fn run(place: Place, out: &std::path::Path) -> Result<()> {
    let d: Def = crate::core::defs::load("verify")?;
    let half = place.half;
    let inside = |p: P| p.x.abs() <= half && p.y.abs() <= half;
    // the sources are fetched once (from the cache when they are there); each holdout rebuilds from a copy
    let bd: build::BuildDef = crate::core::defs::load("build")?;
    let proj = crate::core::proj::Proj::new(place.lat, place.lon);
    let fetched = crate::sources::fetch_all(&crate::core::defs::root().join("sources"), &proj, half + bd.margin, &mut Ledger::default())?;
    use rayon::prelude::*;
    // the map with every source, for the same comparisons: what each one gives when nothing is
    // withheld (a comparison that scores low even then measures the comparison, not the builder)
    let given = build::assemble(place.clone(), fetched.clone(), Ledger::default())?.map;
    let compare = |h: &Holdout, withheld: &[Claim], map: &Map| -> Result<Value> {
        Ok(match h.compare.as_str() {
            "points" => points(h, withheld, map, &inside),
            "lines" => lines(h, withheld, map, d.sample),
            "lines_on" => lines_on(h, withheld, map, d.sample),
            "buildings" => buildings(withheld, map, half),
            "heights" => heights(withheld, map),
            "roofs" => roofs(h, withheld, map),
            "businesses" => businesses(h, withheld, map, &inside),
            other => anyhow::bail!("defs/verify.toml: holdout {} has unknown compare {other}", h.name),
        })
    };
    let results: Vec<Value> = d.holdout.par_iter().map(|h| -> Result<Value> {
        let t = std::time::Instant::now();
        let take = |c: &Claim| c.source == h.source && matches(Some(&c.kind), &h.kind);
        let stated = |c: &Claim| h.attrs.is_empty() || c.attrs.keys().any(|k| matches(Some(k), &h.attrs));
        let withheld: Vec<Claim> = fetched.facts.iter().filter(|c| take(c) && stated(c) && claim_inside(c, half)).cloned().collect();
        let r = if withheld.is_empty() {
            json!({"holdout": h.name, "withheld": 0, "result": "nothing to withhold here"})
        } else {
            let mut f = fetched.clone();
            if h.attrs.is_empty() {
                f.facts.retain(|c| !take(c));
                // the same kind is not measured from evidence inside the square either
                f.evidence.retain(|c| !(matches(Some(&c.kind), &h.kind) && claim_inside(c, half)));
            } else {
                for c in f.facts.iter_mut().filter(|c| take(c)) {
                    c.attrs.retain(|k, _| !matches(Some(k), &h.attrs));
                }
            }
            let map = build::assemble(place.clone(), f, Ledger::default())?.map;
            // each holdout's map is kept beside the result, to look at what was missed
            let dir = out.join("verify");
            std::fs::create_dir_all(&dir)?;
            std::fs::write(dir.join(format!("{}.json", h.name.replace(' ', "_"))), serde_json::to_vec(&map)?)?;
            // and what was withheld, as local geometry
            let wg: Vec<Value> = withheld
                .iter()
                .map(|c| match &c.geom {
                    crate::core::claims::Geom::Point(p) => json!({"fid": c.fid, "point": [p.x, p.y]}),
                    crate::core::claims::Geom::Line(l) => json!({"fid": c.fid, "line": l.iter().map(|q| [q.x, q.y]).collect::<Vec<_>>()}),
                    crate::core::claims::Geom::Area(a) => json!({"fid": c.fid, "rings": gx::rings_of(a)}),
                })
                .collect();
            std::fs::write(dir.join(format!("{}.withheld.json", h.name.replace(' ', "_"))), serde_json::to_vec(&wg)?)?;
            let mut r = compare(h, &withheld, &map)?;
            r["when_given"] = compare(h, &withheld, &given)?;
            if let Some(o) = r["when_given"].as_object_mut() {
                o.remove("compare");
            }
            r["holdout"] = json!(h.name);
            r["withheld"] = json!(withheld.len());
            r
        };
        let mut r = r;
        r["seconds"] = json!((t.elapsed().as_secs_f64() * 10.0).round() / 10.0);
        eprintln!("{}", r);
        Ok(r)
    }).collect::<Result<Vec<_>>>()?;
    std::fs::write(out.join("verify.json"), serde_json::to_vec_pretty(&results)?)?;
    eprintln!("-> {}", out.join("verify.json").display());
    Ok(())
}

fn claim_inside(c: &Claim, half: f64) -> bool {
    let sq = gx::mp(gx::poly(vec![P { x: -half, y: -half }, P { x: half, y: -half }, P { x: half, y: half }, P { x: -half, y: half }, P { x: -half, y: -half }]));
    if let Some(p) = c.point() {
        return p.x.abs() <= half && p.y.abs() <= half;
    }
    if let Some(l) = c.line() {
        return geo::LineString::new(l.clone()).intersects(&sq);
    }
    if let Some(a) = c.area() {
        return a.intersects(&sq);
    }
    false
}

fn round(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

fn points(h: &Holdout, withheld: &[Claim], map: &Map, inside: &dyn Fn(P) -> bool) -> Value {
    let ours: Vec<P> = match h.layer.as_str() {
        "trees" => map.trees.iter().map(|t| P { x: t.p[0], y: t.p[1] }).collect(),
        "props" => map.props.iter().filter(|p| matches(Some(&p.kind), &h.kinds)).map(|p| P { x: p.p[0], y: p.p[1] }).collect(),
        _ => vec![],
    };
    let pts: Vec<P> = withheld.iter().filter_map(|c| c.point()).filter(|p| inside(*p)).collect();
    let mut dists: Vec<f64> = vec![];
    for p in &pts {
        if let Some(d) = ours.iter().map(|q| gx::dist(*p, *q)).min_by(|a, b| a.total_cmp(b)) {
            if d <= h.reach {
                dists.push(d);
            }
        }
    }
    dists.sort_by(|a, b| a.total_cmp(b));
    json!({
        "compare": format!("withheld points with a map {} within {} m", h.layer, h.reach),
        "found": round(dists.len() as f64 / pts.len().max(1) as f64),
        "median_offset_m": dists.get(dists.len() / 2).map(|d| round(*d)),
        "map_objects": ours.len(),
    })
}

/// withheld business points against map buildings that hold a business
fn businesses(h: &Holdout, withheld: &[Claim], map: &Map, inside: &dyn Fn(P) -> bool) -> Value {
    use geo::Distance;
    let with: Vec<geo::MultiPolygon> = map.buildings.iter().filter(|b| !b.business.is_empty()).map(|b| gx::poly_of(&b.rings)).collect();
    let pts: Vec<P> = withheld.iter().filter_map(|c| c.point()).filter(|p| inside(*p)).collect();
    let found = pts.iter().filter(|p| with.iter().any(|b| geo::Euclidean.distance(&geo::Point(**p), b) <= h.reach)).count();
    json!({
        "compare": format!("withheld business points within {} m of a map building holding a business", h.reach),
        "found": round(found as f64 / pts.len().max(1) as f64),
        "map_objects": with.len(),
    })
}

/// samples every `step` m along withheld lines (clipped to nothing: lines leaving the square count
/// only their samples inside it)
fn samples(withheld: &[Claim], step: f64, half: f64) -> Vec<P> {
    let mut out = vec![];
    for c in withheld {
        let Some(l) = c.line() else { continue };
        let len = gx::length(l);
        let n = (len / step).ceil().max(1.0) as usize;
        for k in 0..n {
            let (p, _) = gx::along(l, len * (k as f64 + 0.5) / n as f64);
            if p.x.abs() <= half && p.y.abs() <= half {
                out.push(p);
            }
        }
    }
    out
}

fn lines(h: &Holdout, withheld: &[Claim], map: &Map, step: f64) -> Value {
    let half = map.meta.half_size;
    let ours: Vec<geo::LineString> = match h.layer.as_str() {
        "barriers" => map.barriers.iter().map(|b| geo::LineString::new(b.line.iter().map(|q| P { x: q[0], y: q[1] }).collect())).collect(),
        _ => vec![],
    };
    let s = samples(withheld, step, half);
    let near = s.iter().filter(|p| ours.iter().any(|l| Euclidean.distance(&geo::Point(**p), l) <= h.reach)).count();
    // precision: map line length near a withheld line, by the map line's source
    let theirs: Vec<geo::LineString> = withheld.iter().filter_map(|c| c.line().map(|l| geo::LineString::new(l.clone()))).collect();
    let mut by: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    if h.layer == "barriers" {
        for b in &map.barriers {
            let pts: Vec<P> = b.line.iter().map(|q| P { x: q[0], y: q[1] }).collect();
            let c = Claim { source: String::new(), unit: String::new(), fid: String::new(), kind: String::new(), geom: crate::core::claims::Geom::Line(pts), attrs: BTreeMap::new(), priority: 0, attrs_only: false };
            for p in samples(std::slice::from_ref(&c), step, half) {
                let e = by.entry(b.source.clone()).or_default();
                e.1 += 1;
                if theirs.iter().any(|l| Euclidean.distance(&geo::Point(p), l) <= h.reach) {
                    e.0 += 1;
                }
            }
        }
    }
    let precise: BTreeMap<String, Value> = by.iter().map(|(k, (n, t))| (k.clone(), json!({"precise": round(*n as f64 / (*t).max(1) as f64), "map_m": round(*t as f64 * step)}))).collect();
    json!({
        "compare": format!("withheld length within {} m of a map {} line (found); map length within {} m of a withheld line, by source (precise)", h.reach, h.layer, h.reach),
        "found": round(near as f64 / s.len().max(1) as f64),
        "withheld_m": round(s.len() as f64 * step),
        "map_lines": ours.len(),
        "by_source": precise,
    })
}

fn lines_on(h: &Holdout, withheld: &[Claim], map: &Map, step: f64) -> Value {
    let half = map.meta.half_size;
    let on = gx::union_all(&map.surfaces.iter().filter(|s| matches(Some(&s.kind), &h.layer)).map(|s| gx::poly_of(&s.rings)).collect::<Vec<_>>());
    let grown = if h.reach > 0.0 { geo::Buffer::buffer(&on, h.reach) } else { on };
    let s = samples(withheld, step, half);
    let hit = s.iter().filter(|p| grown.contains(&geo::Point(**p))).count();
    // what the map has where a withheld line is missed (last surface drawn there wins)
    let polys: Vec<(String, MultiPolygon)> = map.surfaces.iter().map(|x| (x.kind.clone(), gx::poly_of(&x.rings))).collect();
    let mut missed: BTreeMap<String, usize> = BTreeMap::new();
    for p in s.iter().filter(|p| !grown.contains(&geo::Point(**p))) {
        let k = polys.iter().rev().find(|(_, m)| m.contains(&geo::Point(*p))).map(|(k, _)| k.clone()).unwrap_or_else(|| "nothing".into());
        *missed.entry(k).or_default() += 1;
    }
    json!({
        "compare": format!("withheld length lying on map surfaces {} (within {} m)", h.layer, h.reach),
        "found": round(hit as f64 / s.len().max(1) as f64),
        "withheld_m": round(s.len() as f64 * step),
        "missed_m_on": missed.iter().map(|(k, n)| (k.clone(), json!(round(*n as f64 * step)))).collect::<serde_json::Map<String, Value>>(),
    })
}

fn buildings(withheld: &[Claim], map: &Map, half: f64) -> Value {
    let sq = gx::mp(gx::poly(vec![P { x: -half, y: -half }, P { x: half, y: -half }, P { x: half, y: half }, P { x: -half, y: half }, P { x: -half, y: -half }]));
    let theirs: Vec<MultiPolygon> = withheld.iter().filter_map(|c| c.area().map(|a| gx::clean(a.intersection(&sq)))).filter(|a| !a.0.is_empty()).collect();
    let ours: Vec<MultiPolygon> = map.buildings.iter().map(|b| gx::clean(gx::poly_of(&b.rings).intersection(&sq))).collect();
    let their_all = gx::union_all(&theirs);
    let our_all = gx::union_all(&ours);
    // a withheld source may cover only part of the place: precision is measured on the map
    // buildings that stand on a withheld footprint
    let on: Vec<MultiPolygon> = ours.iter().filter(|o| o.intersects(&their_all)).cloned().collect();
    let on_all = gx::union_all(&on);
    json!({
        "compare": "footprint area: withheld covered by map buildings (found); area of the map buildings on withheld footprints that lies on them (precise)",
        "found": round(their_all.intersection(&our_all).unsigned_area() / their_all.unsigned_area().max(f64::MIN_POSITIVE)),
        "precise": round(on_all.intersection(&their_all).unsigned_area() / on_all.unsigned_area().max(f64::MIN_POSITIVE)),
        "map_buildings": ours.len(),
        "map_buildings_on_withheld": on.len(),
    })
}

/// each stated roof shape against the roof of the map building covering most of its footprint:
/// the same shape, and the same kind (sloped or flat, `kinds` naming the sloped shapes)
fn roofs(h: &Holdout, withheld: &[Claim], map: &Map) -> Value {
    let ours: Vec<(MultiPolygon, &str)> = map.buildings.iter().map(|b| (gx::poly_of(&b.rings), b.roof.as_str())).collect();
    let (mut n, mut exact, mut kind) = (0usize, 0usize, 0usize);
    let mut confusion: BTreeMap<String, usize> = BTreeMap::new();
    for c in withheld {
        let (Some(a), Some(stated)) = (c.area(), c.s("roof_shape")) else { continue };
        let best = ours.iter().map(|(o, r)| (a.intersection(o).unsigned_area(), *r)).max_by(|x, y| x.0.total_cmp(&y.0));
        let Some((_, ours)) = best.filter(|b| b.0 > 0.5 * a.unsigned_area()) else { continue };
        n += 1;
        exact += (ours == stated) as usize;
        kind += (matches(Some(ours), &h.kinds) == matches(Some(stated), &h.kinds)) as usize;
        *confusion.entry(format!("{stated} -> {ours}")).or_default() += 1;
    }
    json!({
        "compare": "stated roof shape against the map roof on the same footprint: same shape (exact), same sloped/flat (kind)",
        "compared": n,
        "exact": round(exact as f64 / n.max(1) as f64),
        "kind": round(kind as f64 / n.max(1) as f64),
        "stated_to_map": confusion,
    })
}

fn heights(withheld: &[Claim], map: &Map) -> Value {
    let ours: Vec<(MultiPolygon, f64, f64)> = map.buildings.iter().map(|b| (gx::poly_of(&b.rings), b.ridge - b.base, b.levels)).collect();
    // each stated height (and storeys) against the map building covering most of its footprint
    let mut errs: Vec<f64> = vec![];
    let mut signed: Vec<f64> = vec![];
    let mut storeys: Vec<f64> = vec![];
    let mut storey_diff: BTreeMap<String, usize> = BTreeMap::new();
    for c in withheld {
        let Some(a) = c.area() else { continue };
        let best = ours.iter().map(|(o, top, lv)| (a.intersection(o).unsigned_area(), *top, *lv)).max_by(|x, y| x.0.total_cmp(&y.0));
        let Some((ov, top, lv)) = best.filter(|b| b.0 > 0.5 * a.unsigned_area()) else { continue };
        let _ = ov;
        if let Some(h) = c.f("height") {
            errs.push((top - h).abs());
            signed.push(top - h);
        }
        if let Some(l) = c.f("levels") {
            storeys.push((lv - l).abs());
            *storey_diff.entry(format!("{:+}", (lv - l).round() as i64)).or_default() += 1;
        }
    }
    errs.sort_by(|a, b| a.total_cmp(b));
    signed.sort_by(|a, b| a.total_cmp(b));
    let q = |v: &[f64], f: f64| v.get(((v.len() as f64 - 1.0) * f).round() as usize).map(|e| round(*e));
    json!({
        "compare": "stated height against the map building top (ridge above base) on the same footprint",
        "compared": errs.len(),
        "median_abs_error_m": q(&errs, 0.5),
        "p90_abs_error_m": q(&errs, 0.9),
        "median_signed_error_m": q(&signed, 0.5),
        "storeys_compared": storeys.len(),
        "storeys_exact": round(storeys.iter().filter(|e| **e < 0.5).count() as f64 / storeys.len().max(1) as f64),
        "storeys_within_one": round(storeys.iter().filter(|e| **e < 1.5).count() as f64 / storeys.len().max(1) as f64),
        "storeys_map_minus_stated": storey_diff,
    })
}
