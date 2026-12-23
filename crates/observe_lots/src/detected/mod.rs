mod claims;
mod imagery;
mod lidar;
mod since;

use map::gx::{self, P};
use observe::world::World;
use anyhow::{bail, Result};
use geo::{Area, BooleanOps, BoundingRect, Contains, Intersects, MultiPolygon};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize, Clone)]
#[serde(tag = "how", rename_all = "snake_case", deny_unknown_fields)]
enum Detector {
    Claims(claims::Def),
    Colour(imagery::Colour),
    Class(imagery::Class),
    Raised(lidar::Raised),
    RaisedBed(imagery::RaisedBed),
}

pub(crate) fn is_dwelling_bld(class: Option<&str>, house_class: &str) -> bool {
    class.is_none_or(|c| c == house_class || !matches!(c, "commercial" | "industrial" | "civic" | "outbuilding"))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Merge {
    same: f64,
    in_building: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    merge: Merge,
    emit: BTreeMap<String, String>,
    detector: Vec<Detector>,
    #[serde(default)]
    since: Option<since::Since>,
}

#[derive(Clone, Debug)]
pub(crate) struct Found {
    pub kind: String,
    pub outline: MultiPolygon,
    pub c: P,
    pub u: P,
    pub height: f64,
    pub attrs: BTreeMap<String, String>,
    pub source: String,
}

pub(crate) struct Shape {
    pub area: f64,
    pub c: P,
    pub u: P,
    pub hl: f64,
    pub hw: f64,
    pub fill: f64,
}

pub(crate) fn shape(pts: &[P], cell: f64) -> Option<Shape> {
    let n = pts.len() as f64;
    if pts.is_empty() {
        return None;
    }
    let m = P { x: pts.iter().map(|p| p.x).sum::<f64>() / n, y: pts.iter().map(|p| p.y).sum::<f64>() / n };
    let (mut sxx, mut syy, mut sxy) = (0.0, 0.0, 0.0);
    for p in pts {
        let (dx, dy) = (p.x - m.x, p.y - m.y);
        sxx += dx * dx;
        syy += dy * dy;
        sxy += dx * dy;
    }
    let th = 0.5 * (2.0 * sxy).atan2(sxx - syy);
    let u = P { x: th.cos(), y: th.sin() };
    let v = gx::perp(u);
    let (mut a0, mut a1, mut b0, mut b1) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
    for p in pts {
        let d = gx::sub(*p, m);
        let (a, b) = (gx::dot(d, u), gx::dot(d, v));
        a0 = a0.min(a);
        a1 = a1.max(a);
        b0 = b0.min(b);
        b1 = b1.max(b);
    }
    let (hl, hw) = ((a1 - a0 + cell) * 0.5, (b1 - b0 + cell) * 0.5);
    let c = gx::add(m, gx::add(gx::mul(u, (a0 + a1) * 0.5), gx::mul(v, (b0 + b1) * 0.5)));
    let area = n * cell * cell;
    let (u, hl, hw) = if hw > hl { (v, hw, hl) } else { (u, hl, hw) };
    Some(Shape { area, c, u, hl, hw, fill: area / (2.0 * hl * 2.0 * hw) })
}

pub(crate) fn rect(s: &Shape) -> MultiPolygon {
    let v = gx::perp(s.u);
    let q = |a: f64, b: f64| gx::add(s.c, gx::add(gx::mul(s.u, a * s.hl), gx::mul(v, b * s.hw)));
    gx::mp(gx::poly(vec![q(-1.0, -1.0), q(1.0, -1.0), q(1.0, 1.0), q(-1.0, 1.0), q(-1.0, -1.0)]))
}

pub(super) fn share_in(a: &MultiPolygon, b: &MultiPolygon) -> f64 {
    let aa = a.unsigned_area();
    if aa <= 0.0 || !a.bounding_rect().zip(b.bounding_rect()).is_some_and(|(x, y)| x.intersects(&y)) {
        return 0.0;
    }
    a.intersection(b).unsigned_area() / aa
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("detected")?;
    use rayon::prelude::*;
    let results: Vec<(String, Result<Vec<Found>, String>)> = d
        .detector
        .par_iter()
        .map(|det| match det {
            Detector::Claims(c) => (format!("{} from tags and registers", c.kind), Ok(claims::find(w, c))),
            Detector::Colour(c) => (format!("{} by colour in the {}", c.kind, c.raster), imagery::colour(w, c)),
            Detector::Class(c) => (format!("{} by the {} class {}", c.kind, c.layer, c.class), imagery::class(w, c)),
            Detector::Raised(c) => (format!("{} by shape in the lidar's heights", c.kind), lidar::raised(w, c)),
            Detector::RaisedBed(c) => (format!("{} by dark rectangular bed contrast in the {}", c.kind, c.raster), imagery::raised_bed(w, c)),
        })
        .collect();
    let mut all: Vec<Found> = vec![];
    for (name, got) in results {
        match got {
            Ok(v) => {
                w.ledger.observe(&format!("detected {name}"), v.len());
                all.extend(v);
            }
            Err(e) => w.ledger.gap(&format!("detected {name}"), e),
        }
    }
    let fps: Vec<(MultiPolygon, geo::Rect)> = w.bld.iter().filter_map(|b| Some((b.poly.clone(), b.poly.bounding_rect()?))).collect();
    let mut kept: Vec<Found> = vec![];
    let (mut same, mut in_bld, mut agreed) = (0, 0, 0);
    for f in all {
        let Some(emit) = d.emit.get(&f.kind) else { bail!("defs/concepts/detected.toml: kind {} has no emit", f.kind) };
        let fr = f.outline.bounding_rect();
        if emit != "building" && fps.iter().filter(|(_, r)| fr.is_some_and(|x| x.intersects(r))).any(|(p, _)| share_in(&f.outline, p) >= d.merge.in_building) {
            in_bld += 1;
            continue;
        }
        if let Some(k) = kept.iter().position(|k| {
            let s = k.outline.unsigned_area().min(f.outline.unsigned_area());
            s > 0.0 && k.outline.bounding_rect().zip(fr).is_some_and(|(a, b)| a.intersects(&b)) && k.outline.intersection(&f.outline).unsigned_area() / s >= d.merge.same
        }) {
            same += 1;
            if kept[k].kind == f.kind && kept[k].source != f.source {
                agreed += 1;
                kept[k].attrs.insert("also_seen_in".into(), f.source.clone());
            }
            continue;
        }
        kept.push(f);
    }
    w.ledger.observe("detections left out as inside a building footprint", in_bld);
    w.ledger.observe("detections left out as an object an earlier detector found", same);
    w.ledger.observe("detections two detectors agree on", agreed);
    if let Some(s) = &d.since {
        since::tag(w, s, &mut kept);
    }
    write(w, &d, kept)
}

fn write(w: &mut World, d: &Def, kept: Vec<Found>) -> Result<()> {
    let bd: observe_buildings::building::Def = w.def("building")?;
    let mut by: BTreeMap<String, usize> = BTreeMap::new();
    for f in kept {
        let lot = w.lots.iter().position(|l| l.poly.contains(&geo::Point(f.c)));
        *by.entry(f.kind.clone()).or_default() += 1;
        if let Some(l) = lot {
            *w.lots[l].rec.facts.entry(f.kind.clone()).or_insert_with(|| "0".into()) = (w.lots[l].rec.facts.get(&f.kind).and_then(|n| n.parse::<usize>().ok()).unwrap_or(0) + 1).to_string();
        }
        let measured = !f.attrs.contains_key("seen_in");
        w.area.yard_objects.push(map::schema::YardObject {
            kind: f.kind.clone(),
            rings: gx::rings_of(&f.outline),
            height: f.height,
            surface: f.attrs.get("surface").cloned().unwrap_or_default(),
            colour: f.attrs.get("colour").cloned().unwrap_or_default(),
            lot,
            source: f.source.clone(),
            inferred: !measured,
            filled_by: String::new(),
            since: f.attrs.get("since").cloned().unwrap_or_default(),
        });
        match d.emit[&f.kind].as_str() {
            "surface" => {
                let dup_patio = f.kind == "patio"
                    && w.area
                        .surfaces
                        .iter()
                        .filter(|s| s.kind == "patio")
                        .any(|s| share_in(&f.outline, &gx::poly_of(&s.rings)) >= 0.5);
                if !dup_patio {
                    w.surface(&f.kind, &f.outline, lot, &f.source);
                }
            }
            "prop" => {
                let pt = geo::Point(f.c);
                let near_lamp = f.kind != "car"
                    && w.facts
                        .get("street_lamp")
                        .iter()
                        .chain(w.facts.get("power_pole"))
                        .filter_map(|c| c.point())
                        .any(|p| gx::dist(p, f.c) <= 1.5);
                if w.bld.iter().any(|b| b.poly.contains(&pt)) || (f.kind != "car" && w.net.carriage.contains(&pt)) || near_lamp {
                    continue;
                }
                let mut attrs = f.attrs.clone();
                let s = shape_of(&f);
                attrs.insert("length".into(), format!("{:.1}", 2.0 * s.0));
                attrs.insert("width".into(), format!("{:.1}", 2.0 * s.1));
                if f.kind == "car" && f.attrs.get("curbside").is_some_and(|v| v == "yes") {
                    if let Some((street_idx, _)) = w
                        .net
                        .edges
                        .iter()
                        .filter(|e| !e.bridge && !w.area.streets[e.street].context)
                        .filter_map(|e| {
                            let d = gx::dist(f.c, gx::line_closest(f.c, &e.pts).0);
                            let reach = e.hw[0].unwrap_or(0.0).max(e.hw[1].unwrap_or(0.0)) + 2.5;
                            (d <= reach).then_some((e.street, d))
                        })
                        .min_by(|a, b| a.1.total_cmp(&b.1))
                    {
                        let st = &mut w.area.streets[street_idx];
                        if st.parking_regime.is_none() {
                            st.parking_regime = Some("parallel_unmarked".into());
                            st.attr_sources.insert("parking_regime".into(), f.source.clone());
                        }
                    }
                }
                w.area.props.push(map::area::ObservedProp {
                    kind: f.kind.clone(),
                    p: gx::round_pt(f.c),
                    yaw: Some(f.u.x.atan2(f.u.y)),
                    height: Some(f.height),
                    text: None,
                    source: f.source.clone(),
                    attrs,
                });
            }
            "building" => {
                let mut attrs = BTreeMap::new();
                attrs.insert("type".into(), serde_json::json!(f.kind));
                attrs.insert("height".into(), serde_json::json!(f.height));
                let c = map::claims::Claim { source: f.source.clone(), unit: "detected".into(), fid: format!("{}_{:.0}_{:.0}", f.kind, f.c.x, f.c.y), kind: "building".into(), geom: map::claims::Geom::Area(f.outline.clone()), attrs, priority: 0, attrs_only: false };
                let Some(b) = observe_buildings::building::make(w, &bd, c) else { continue };
                let i = w.bld.len();
                w.bld.push(b);
                if let Some(l) = lot {
                    w.lots[l].rec.buildings.push(i);
                }
            }
            e => bail!("defs/concepts/detected.toml: emit {e} is not surface, prop or building"),
        }
    }
    for (k, n) in by {
        w.ledger.observe(&format!("yard objects drawn: {k}"), n);
    }
    Ok(())
}

fn shape_of(f: &Found) -> (f64, f64) {
    let v = gx::perp(f.u);
    let pts: Vec<P> = f.outline.0.iter().flat_map(|p| p.exterior().0.clone()).collect();
    let ext = |a: P| pts.iter().map(|p| gx::dot(gx::sub(*p, f.c), a).abs()).fold(0.0, f64::max);
    (ext(f.u), ext(v))
}
