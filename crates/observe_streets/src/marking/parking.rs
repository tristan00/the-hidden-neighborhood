use map::area::ObservedMarking;
use map::claims::matches;
use map::gx::{self, P};
use map::schema::SideParking;
use observe::world::World;
use geo::{Area, Contains};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
pub struct Def {
    area_kinds: Vec<String>,
    max_depth: f64,
    probe: f64,
    step: f64,
    end_skip: f64,
    share: f64,
    in_carriageway: String,
    line_width: f64,
    paint_share: f64,
    stall: Stall,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Stall {
    across: f64,
    along: f64,
    run: [f64; 2],
    bin: f64,
    min_len: f64,
    gap: f64,
    width: f64,
    max_area: f64,
}

pub fn run(w: &mut World, md: &super::Def, depth: &BTreeMap<String, f64>, rgb: &(dyn Fn(P) -> Option<[f64; 3]> + Sync), out: &mut Vec<ObservedMarking>) {
    let d = &md.parking;
    let areas: Vec<(Option<geo::Rect>, geo::MultiPolygon)> = d
        .area_kinds
        .iter()
        .flat_map(|k| w.facts.get(k).iter().filter_map(|c| c.area().cloned()).collect::<Vec<_>>())
        .map(|a| (geo::BoundingRect::bounding_rect(&a), a))
        .collect();
    let (par, ang) = (depth.get("parallel").copied().unwrap_or_default(), depth.get("diagonal").copied().unwrap_or_default());
    let split = (par + ang) / 2.0;
    let mut from_areas = 0;
    let lum = |q: P| rgb(q).map(|c| super::luma(&c));
    let mut edge_lines = 0;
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
            let Some(hw_s) = e.hw[s] else { continue };
            if w.area.streets[e.street].parking[s].is_none() && !areas.is_empty() {
                let mut deps = vec![];
                let mut inside = 0;
                let probe: Vec<f64> = (0..=(2.0 * d.max_depth / d.probe) as usize).map(|i| hw_s - d.max_depth + i as f64 * d.probe).collect();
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
                        inside += (*lo < hw_s) as usize;
                    }
                }
                if deps.len() as f64 >= d.share * (n + 1) as f64 {
                    deps.sort_by(|a, b| a.total_cmp(b));
                    let dep = deps[deps.len() / 2];
                    let orientation = if dep < split { "parallel" } else { "perpendicular" };
                    let position = if 2 * inside > deps.len() { "lane" } else { "street_side" };
                    w.area.streets[e.street].parking[s] = Some(SideParking { position: position.into(), orientation: orientation.into(), depth: dep });
                    w.area.streets[e.street].attr_sources.insert(format!("parking_{}", if s == 0 { "left" } else { "right" }), "parking_area".into());
                    from_areas += 1;
                }
            }
            let Some(pk) = w.area.streets[e.street].parking[s].clone() else { continue };
            if pk.depth <= 0.0 || !matches(Some(&pk.position), &d.in_carriageway) || pk.depth >= hw_s {
                continue;
            }
            let off = sg * (hw_s - pk.depth);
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
            if painted as f64 >= d.paint_share * (n + 1) as f64 {
                edge_lines += 1;
                out.push(ObservedMarking { kind: "parking_edge".into(), line: gx::line_of(&pts), width: Some(d.line_width), dash: None, color: Some("white".into()), source: "orthophoto".into(), attrs: BTreeMap::new() });
            }
        }
    }
    w.ledger.observe("street sides given parking by a mapped parking area along the kerb", from_areas);
    w.ledger.observe("parking-lane edge lines on paint the orthophoto shows", edge_lines);
    let park_stalls: Vec<Vec<ObservedMarking>> = {
        use rayon::prelude::*;
        let carriage = &w.net.carriage;
        let cov = w.cover.as_ref();
        let blds: Vec<(Option<geo::Rect>, &geo::MultiPolygon)> = w.bld.iter().map(|b| (geo::BoundingRect::bounding_rect(&b.poly), &b.poly)).collect();
        let non_paved = |c: &str| matches!(c, "grass" | "lawn" | "vegetation" | "tree" | "shrub" | "scrub" | "soil" | "sand" | "water" | "wetland" | "bare" | "sidewalk" | "footway");
        let is_asphalt = |q: P| {
            let pt = geo::Point(q);
            !carriage.contains(&pt) && cov.is_none_or(|cv| cv.at(q).is_none_or(|c| !non_paved(c)))
        };
        areas
            .par_iter()
            .map(|(bb, a)| {
                let mut local = vec![];
                if a.unsigned_area() > d.stall.max_area || !w.in_bounds(geo::Centroid::centroid(a).map(|c| c.0).unwrap_or_default()) {
                    return local;
                }
                let Some((c, axis, len, wid)) = gx::obb(a) else { return local };
                let near_road = gx::parts_near(carriage, a);
                let near_blds: Vec<&geo::MultiPolygon> = bb
                    .map(|r| {
                        blds.iter()
                            .filter(|(br, _)| br.is_some_and(|b| b.min().x <= r.max().x && b.max().x >= r.min().x && b.min().y <= r.max().y && b.max().y >= r.min().y))
                            .map(|(_, p)| *p)
                            .collect()
                    })
                    .unwrap_or_default();
                let across = gx::perp(axis);
                let mut runs: Vec<(f64, f64)> = vec![];
                let (ns, na) = ((wid / d.stall.across) as i64, (len / d.stall.along) as i64);
                let mut line: Vec<(f64, Option<f64>)> = Vec::with_capacity((2 * na + 1) as usize);
                let mut v: Vec<f64> = Vec::with_capacity((2 * na + 1) as usize);
                let mut total_in = 0usize;
                let mut paved_in = 0usize;
                for j in -ns..=ns {
                    let o = j as f64 * d.stall.across;
                    line.clear();
                    v.clear();
                    for i in -na..=na {
                        let s = i as f64 * d.stall.along;
                        let q = gx::add(gx::add(c, gx::mul(axis, s)), gx::mul(across, o));
                        let in_bb = bb.is_some_and(|r| q.x >= r.min().x && q.x <= r.max().x && q.y >= r.min().y && q.y <= r.max().y);
                        let pt = geo::Point(q);
                        let inside_a = in_bb && a.contains(&pt);
                        let mut l = None;
                        if inside_a {
                            total_in += 1;
                            if is_asphalt(q) && !near_road.contains(&pt) && !near_blds.iter().any(|bp| bp.contains(&pt)) {
                                paved_in += 1;
                                l = lum(q);
                            }
                        }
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
                if total_in == 0 || (paved_in as f64 / total_in as f64) < 0.40 {
                    return local;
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
                            let seg_len = os[k - 1] - os[start];
                            if seg_len >= d.stall.min_len && seg_len <= 6.8 {
                                let s = b as f64 * d.stall.bin;
                                let p0 = gx::add(gx::add(c, gx::mul(axis, s)), gx::mul(across, os[start]));
                                let p1 = gx::add(gx::add(c, gx::mul(axis, s)), gx::mul(across, os[k - 1]));
                                let steps = ((seg_len / 0.75).ceil() as usize).max(2);
                                let valid = (0..=steps).all(|t| {
                                    let f = t as f64 / steps as f64;
                                    let q = P { x: p0.x + (p1.x - p0.x) * f, y: p0.y + (p1.y - p0.y) * f };
                                    let pt = geo::Point(q);
                                    a.contains(&pt) && !near_road.contains(&pt) && !near_blds.iter().any(|bp| bp.contains(&pt))
                                });
                                if valid {
                                    local.push(ObservedMarking { kind: "stall".into(), line: vec![gx::round_pt(p0), gx::round_pt(p1)], width: Some(d.stall.width), dash: None, color: Some("white".into()), source: "orthophoto".into(), attrs: BTreeMap::new() });
                                }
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
    let mut car_streets = 0usize;
    let seg_car = seg_car_class(w);
    if let (Some(r), Some(car_cls)) = (w.raster("seg_ortho").cloned(), seg_car) {
        if let Some(band) = r.band("class") {
            for e in &w.net.edges {
                if e.shared {
                    continue;
                }
                let st = &mut w.area.streets[e.street];
                if st.parking[0].is_some() || st.parking[1].is_some() {
                    continue;
                }
                let total = gx::length(&e.pts);
                if total <= 2.0 * d.end_skip {
                    continue;
                }
                let n = ((total - 2.0 * d.end_skip) / d.step).ceil().max(1.0) as usize;
                let (mut hits, mut samples) = (0usize, 0usize);
                for s in 0..2 {
                    let Some(hw_s) = e.hw[s] else { continue };
                    let sg = if s == 0 { 1.0 } else { -1.0 };
                    for k in 0..=n {
                        let (p, t) = gx::along(&e.pts, d.end_skip + (total - 2.0 * d.end_skip) * k as f64 / n as f64);
                        let nn = gx::mul(gx::perp(t), sg);
                        for off in [hw_s - 1.5, hw_s - 0.5] {
                            if off <= 0.0 {
                                continue;
                            }
                            let q = gx::add(p, gx::mul(nn, off));
                            if let Some(v) = r.at(band, q) {
                                samples += 1;
                                if v.round() as usize == car_cls {
                                    hits += 1;
                                }
                            }
                        }
                    }
                }
                if samples >= 8 && (hits as f64 / samples as f64) >= 0.12 {
                    st.parking_regime = Some("parallel_unmarked".into());
                    st.attr_sources.insert("parking_regime".into(), "seg_ortho".into());
                    car_streets += 1;
                }
            }
        }
    }
    w.ledger.observe("streets with curbside parked cars seen in seg_ortho", car_streets);
    w.ledger.observe("stall lines in car parks read in the orthophoto", stalls);
    let edge_has_mark: std::collections::BTreeSet<[i64; 2]> = out
        .iter()
        .filter(|m| m.kind == "parking_edge" || m.kind == "stall")
        .flat_map(|m| m.line.iter().map(|p| [(p[0] / 5.0).round() as i64, (p[1] / 5.0).round() as i64]))
        .collect();
    for st in &mut w.area.streets {
        if st.parking_regime.is_some() {
            continue;
        }
        let has_mark = st.line.iter().any(|p| edge_has_mark.contains(&[(p[0] / 5.0).round() as i64, (p[1] / 5.0).round() as i64]));
        let regime = match (&st.parking[0], &st.parking[1]) {
            (Some(a), Some(b)) if a.position == "no" && b.position == "no" => Some("none"),
            (Some(p), _) | (_, Some(p)) if p.position == "no" && st.parking.iter().flatten().all(|x| x.position == "no") => Some("none"),
            (Some(p), _) | (_, Some(p)) if matches!(p.orientation.as_str(), "perpendicular" | "diagonal") => Some("angled_bay"),
            (Some(p), _) | (_, Some(p)) if p.orientation == "parallel" || !p.position.is_empty() => Some(if has_mark { "parallel_marked" } else { "parallel_unmarked" }),
            _ => None,
        };
        if let Some(r) = regime {
            st.parking_regime = Some(r.into());
        }
    }
}

fn seg_car_class(w: &World) -> Option<usize> {
    #[derive(serde::Deserialize)]
    struct L {
        layer: Vec<Lay>,
    }
    #[derive(serde::Deserialize)]
    struct Lay {
        name: String,
        #[serde(default)]
        classes: Vec<String>,
    }
    let _ = w;
    map::defs::load::<L>("concepts/aerial_cover")
        .ok()
        .and_then(|l| l.layer.into_iter().find(|x| x.name == "seg"))
        .and_then(|l| l.classes.iter().position(|c| c == "car"))
}
