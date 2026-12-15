//! Kerbside parking read beyond the street's own tags, and its paint. A street side stating no
//! parking takes it from a mapped parking area along its kerb (a city street-surface layer): the
//! area's depth across the kerb tells how cars stand (shallower than halfway between a parallel and
//! an angled row: parallel). Else, cars the orthophoto's segmentation shows along most of the kerb
//! are evidence of a parking lane (inferred; the cars themselves are never put in the map: the
//! aerial's date is not the photos'). A parking lane's edge line runs along its inner edge,
//! observed where the orthophoto shows paint along it, else inferred. Inside mapped car parks,
//! stall lines are read in the orthophoto: thin bright lines across the rows, at one place along
//! the row over several scan lines.

use super::Def as MDef;
use map::claims::matches;
use map::gx::{self, P};
use map::schema::{Marking, SideParking};
use observe::world::World;
use geo::{Area, Contains};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    /// claim kinds of mapped parking areas
    area_kinds: Vec<String>,
    /// an area this far (m) across the kerb at most is a row of cars
    max_depth: f64,
    /// and probed across the kerb every this (m)
    probe: f64,
    /// read along a side in steps (m), clear of the junctions by `end_skip`
    step: f64,
    end_skip: f64,
    /// a side is parked where this share of it has an area along it, or cars seen in the segmentation
    share: f64,
    cars: Cars,
    /// positions inside the carriageway (from street.toml parking)
    in_carriageway: String,
    line_width: f64,
    /// paint seen on this share of the stations makes the edge line observed
    paint_share: f64,
    stall: Stall,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Cars {
    raster: String,
    band: String,
    classes: Vec<String>,
    car: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Stall {
    /// scan lines along the rows this far apart (m), samples along them every `along` (m)
    across: f64,
    along: f64,
    /// a stall line is a bright run this wide (m)
    run: [f64; 2],
    /// at one place along the row (within `bin` m) on scan lines spanning at least `min_len` m
    bin: f64,
    min_len: f64,
    /// scan lines farther apart than this (m) break a stall line
    gap: f64,
    width: f64,
    /// car parks larger than this (m^2) are not read (time)
    max_area: f64,
}

pub fn run(w: &mut World, md: &MDef, depth: &BTreeMap<String, f64>, rgb: &(dyn Fn(P) -> Option<[f64; 3]> + Sync), out: &mut Vec<Marking>) {
    let d = &md.parking;
    let areas: Vec<(Option<geo::Rect>, geo::MultiPolygon)> = d
        .area_kinds
        .iter()
        .flat_map(|k| w.facts.get(k).iter().filter_map(|c| c.area().cloned()).collect::<Vec<_>>())
        .map(|a| (geo::BoundingRect::bounding_rect(&a), a))
        .collect();
    let cars = w.raster(&d.cars.raster).and_then(|r| Some((r.clone(), r.band(&d.cars.band)?, d.cars.classes.iter().position(|c| *c == d.cars.car)? as f32)));
    // the depth halfway between a parallel and an angled row
    let (par, ang) = (depth.get("parallel").copied().unwrap_or_default(), depth.get("diagonal").copied().unwrap_or_default());
    let split = (par + ang) / 2.0;
    let (mut from_areas, mut from_cars) = (0, 0);
    let lum = |q: P| rgb(q).map(|c| super::luma(&c));
    let mut edge_lines = (0, 0);
    for ei in 0..w.net.edges.len() {
        let e = w.net.edges[ei].clone();
        let total = gx::length(&e.pts);
        if total <= 2.0 * d.end_skip || e.shared {
            continue;
        }
        let n = ((total - 2.0 * d.end_skip) / d.step).ceil().max(1.0) as usize;
        let at = |k: usize| gx::along(&e.pts, d.end_skip + (total - 2.0 * d.end_skip) * k as f64 / n as f64);
        for s in 0..2 {
            let sg = if s == 0 { 1.0 } else { -1.0 };
            if w.map.streets[e.street].parking[s].position.is_empty() {
                // a mapped area along the kerb: its depth across it at each station
                let mut deps = vec![];
                let mut inside = 0;
                if !areas.is_empty() {
                    let probe: Vec<f64> = (0..=(2.0 * d.max_depth / d.probe) as usize).map(|i| e.hw[s] - d.max_depth + i as f64 * d.probe).collect();
                    for k in 0..=n {
                        let (p, t) = at(k);
                        let nn = gx::mul(gx::perp(t), sg);
                        let hit: Vec<f64> = probe
                            .iter()
                            .copied()
                            .filter(|o| {
                                let q = gx::add(p, gx::mul(nn, *o));
                                areas.iter().any(|(bb, a)| bb.is_some_and(|r| q.x >= r.min().x && q.x <= r.max().x && q.y >= r.min().y && q.y <= r.max().y) && a.contains(&geo::Point(q)))
                            })
                            .collect();
                        if let (Some(lo), Some(hi)) = (hit.first(), hit.last()) {
                            deps.push(hi - lo);
                            inside += (*lo < e.hw[s]) as usize;
                        }
                    }
                }
                if deps.len() as f64 >= d.share * (n + 1) as f64 {
                    deps.sort_by(|a, b| a.total_cmp(b));
                    let dep = deps[deps.len() / 2];
                    let orientation = if dep < split { "parallel" } else { "perpendicular" };
                    let position = if 2 * inside > deps.len() { "lane" } else { "street_side" };
                    w.map.streets[e.street].parking[s] = SideParking { position: position.into(), orientation: orientation.into(), depth: dep };
                    from_areas += 1;
                } else if let Some((r, b, car)) = &cars {
                    // cars along the kerb in the segmentation
                    let seen = (0..=n).filter(|k| {
                        let (p, t) = at(*k);
                        let q = gx::add(p, gx::mul(gx::perp(t), sg * (e.hw[s] - par / 2.0)));
                        r.at(*b, q).is_some_and(|v| v == *car)
                    }).count();
                    if seen as f64 >= d.share * (n + 1) as f64 {
                        let st = &mut w.map.streets[e.street];
                        st.parking[s] = SideParking { position: "lane".into(), orientation: "parallel".into(), depth: par };
                        st.inferred.push(format!("parking_{}", if s == 0 { "left" } else { "right" }));
                        from_cars += 1;
                    }
                }
            }
            // the parking lane's edge line along its inner edge
            let pk = w.map.streets[e.street].parking[s].clone();
            if pk.depth <= 0.0 || !matches(Some(&pk.position), &d.in_carriageway) || pk.depth >= e.hw[s] {
                continue;
            }
            let off = sg * (e.hw[s] - pk.depth);
            let mut pts = vec![];
            let mut painted = 0;
            for k in 0..=n {
                let (p, t) = at(k);
                let q = gx::add(p, gx::mul(gx::perp(t), off));
                pts.push(q);
                let road = lum(gx::add(p, gx::mul(gx::perp(t), off - sg * pk.depth / 2.0)));
                let near = (0..=((2.0 * md.lines.run_width[1]) / md.lines.across) as usize).filter_map(|i| lum(gx::add(q, gx::mul(gx::perp(t), sg * (i as f64 * md.lines.across - md.lines.run_width[1]))))).fold(f64::MIN, f64::max);
                painted += road.is_some_and(|r| near >= r + md.lines.white_step) as usize;
            }
            let seen = painted as f64 >= d.paint_share * (n + 1) as f64;
            if seen { edge_lines.0 += 1 } else { edge_lines.1 += 1 }
            out.push(Marking { kind: "parking_edge".into(), line: gx::line_of(&pts), width: d.line_width, dash: [0.0, 0.0], color: "white".into(), inferred: !seen, filled_by: String::new(), attrs: BTreeMap::new() });
        }
    }
    w.ledger.observe("street sides given parking by a mapped parking area along the kerb", from_areas);
    w.ledger.infer("street sides given a parking lane by cars the segmentation shows along the kerb", from_cars);
    w.ledger.observe("parking-lane edge lines on paint the orthophoto shows", edge_lines.0);
    w.ledger.infer("parking-lane edge lines with no paint seen", edge_lines.1);
    // stall lines in car parks
    let park_stalls: Vec<Vec<Marking>> = {
        use rayon::prelude::*;
        areas
            .par_iter()
            .map(|(bb, a)| {
                let mut local = vec![];
                if a.unsigned_area() > d.stall.max_area || !w.in_bounds(geo::Centroid::centroid(a).map(|c| c.0).unwrap_or_default()) {
                    return local;
                }
                let Some((c, axis, len, wid)) = gx::obb(a) else { return local };
                let across = gx::perp(axis);
                let mut runs: Vec<(f64, f64)> = vec![];
                let (ns, na) = ((wid / d.stall.across) as i64, (len / d.stall.along) as i64);
                let mut line: Vec<(f64, Option<f64>)> = Vec::with_capacity((2 * na + 1) as usize);
                let mut v: Vec<f64> = Vec::with_capacity((2 * na + 1) as usize);
                for j in -ns..=ns {
                    let o = j as f64 * d.stall.across;
                    line.clear();
                    v.clear();
                    for i in -na..=na {
                        let s = i as f64 * d.stall.along;
                        let q = gx::add(gx::add(c, gx::mul(axis, s)), gx::mul(across, o));
                        let in_bb = bb.is_some_and(|r| q.x >= r.min().x && q.x <= r.max().x && q.y >= r.min().y && q.y <= r.max().y);
                        let l = if in_bb && a.contains(&geo::Point(q)) { lum(q) } else { None };
                        if let Some(val) = l {
                            v.push(val);
                        }
                        line.push((s, l));
                    }
                    if v.is_empty() {
                        continue;
                    }
                    let mid = v.len() / 2;
                    let (_, base, _) = v.select_nth_unstable_by(mid, |x, y| x.total_cmp(y));
                    let base = *base;
                    let mut i = 0;
                    while i < line.len() {
                        if line[i].1.is_some_and(|l| l >= base + md.lines.white_step) {
                            let k = (i..line.len()).take_while(|&k| line[k].1.is_some_and(|l| l >= base + md.lines.white_step)).count();
                            let wd = k as f64 * d.stall.along;
                            if wd >= d.stall.run[0] && wd <= d.stall.run[1] {
                                runs.push(((line[i].0 + line[i + k - 1].0) / 2.0, o));
                            }
                            i += k;
                        } else {
                            i += 1;
                        }
                    }
                }
                let mut bins: BTreeMap<i64, Vec<f64>> = BTreeMap::new();
                for (s, o) in runs {
                    bins.entry((s / d.stall.bin).round() as i64).or_default().push(o);
                }
                for (b, mut os) in bins {
                    os.sort_by(|x, y| x.total_cmp(y));
                    let mut start = 0;
                    for k in 1..=os.len() {
                        if k == os.len() || os[k] - os[k - 1] > d.stall.gap {
                            if os[k - 1] - os[start] >= d.stall.min_len {
                                let s = b as f64 * d.stall.bin;
                                let p0 = gx::add(gx::add(c, gx::mul(axis, s)), gx::mul(across, os[start]));
                                let p1 = gx::add(gx::add(c, gx::mul(axis, s)), gx::mul(across, os[k - 1]));
                                local.push(Marking { kind: "stall".into(), line: vec![gx::round_pt(p0), gx::round_pt(p1)], width: d.stall.width, dash: [0.0, 0.0], color: "white".into(), inferred: false, filled_by: String::new(), attrs: BTreeMap::new() });
                            }
                            start = k;
                        }
                    }
                }
                local
            })
            .collect()
    };
    let mut stalls = 0;
    for local in park_stalls {
        stalls += local.len();
        out.extend(local);
    }
    w.ledger.observe("stall lines in car parks read in the orthophoto", stalls);
}
