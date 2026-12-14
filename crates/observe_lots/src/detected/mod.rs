//! Detected: what lies in lots that no outline source maps as a building or a lot line, found by
//! one table of detectors (`defs/concepts/detected.toml`): tagged and registered objects
//! (`claims`), pools and hot tubs by their colour in the orthophoto (`imagery`), parked cars by the
//! segmentation's car class (`imagery`), decks, sheds and trampolines by their shape in the lidar's
//! heights (`lidar`). Each detector measures its features (colour, vegetation index, height and its
//! spread, the lidar's return density against the ring around, the distance to a house, the share on
//! a carriageway) and the table's bounds decide. Detections are merged in table order (an earlier
//! detector's object wins an overlap; a footprint vetoes all but sheds) and drawn as what they are:
//! pools, hot tubs, decks and parking bays as surfaces, sheds as buildings (outbuildings measured by
//! the lidar), cars and trampolines as props at their outline's centre and heading. Cars are only ever
//! the cars the imagery shows, where it shows them, recorded with the imagery they were seen in.

mod claims;
mod imagery;
mod lidar;
mod since;

use map::gx::{self, P};
use map::schema::Prop;
use observe::world::World;
use anyhow::{bail, Result};
use geo::{Area, BooleanOps, BoundingRect, Contains, Intersects, MultiPolygon};
use serde::Deserialize;
use std::collections::BTreeMap;

/// one detector of the table
#[derive(Deserialize, Clone)]
#[serde(tag = "how", rename_all = "snake_case", deny_unknown_fields)]
enum Detector {
    Claims(claims::Def),
    Colour(imagery::Colour),
    Class(imagery::Class),
    Raised(lidar::Raised),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Merge {
    /// a detection overlapping an earlier one by this share of the smaller is the same object
    same: f64,
    /// a detection this much inside a building footprint is part of the building
    in_building: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    merge: Merge,
    /// how each kind is drawn: surface, prop or building
    emit: BTreeMap<String, String>,
    detector: Vec<Detector>,
    /// the year a kind first shows, read from a class layer (since.rs)
    #[serde(default)]
    since: Option<since::Since>,
}

/// one detection
#[derive(Clone, Debug)]
pub(crate) struct Found {
    pub kind: String,
    pub outline: MultiPolygon,
    pub c: P,
    /// long axis
    pub u: P,
    pub height: f64,
    pub attrs: BTreeMap<String, String>,
    pub source: String,
}

/// a piece of cells: area, oriented box (centre, long axis, half length, half width), fill
pub(crate) struct Shape {
    pub area: f64,
    pub c: P,
    pub u: P,
    pub hl: f64,
    pub hw: f64,
    pub fill: f64,
}

/// the shape of a piece from its cells' centres (cell size `cell`)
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

/// the oriented box of a shape as a polygon
pub(crate) fn rect(s: &Shape) -> MultiPolygon {
    let v = gx::perp(s.u);
    let q = |a: f64, b: f64| gx::add(s.c, gx::add(gx::mul(s.u, a * s.hl), gx::mul(v, b * s.hw)));
    gx::mp(gx::poly(vec![q(-1.0, -1.0), q(1.0, -1.0), q(1.0, 1.0), q(-1.0, 1.0), q(-1.0, -1.0)]))
}

/// the share of `a` inside `b`
fn share_in(a: &MultiPolygon, b: &MultiPolygon) -> f64 {
    let aa = a.unsigned_area();
    if aa <= 0.0 || !a.bounding_rect().zip(b.bounding_rect()).is_some_and(|(x, y)| x.intersects(&y)) {
        return 0.0;
    }
    a.intersection(b).unsigned_area() / aa
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("detected")?;
    let mut all: Vec<Found> = vec![];
    for det in &d.detector {
        let (name, got) = match det {
            Detector::Claims(c) => (format!("{} from tags and registers", c.kind), Ok(claims::find(w, c))),
            Detector::Colour(c) => (format!("{} by colour in the {}", c.kind, c.raster), imagery::colour(w, c)),
            Detector::Class(c) => (format!("{} by the {} class {}", c.kind, c.layer, c.class), imagery::class(w, c)),
            Detector::Raised(c) => (format!("{} by shape in the lidar's heights", c.kind), lidar::raised(w, c)),
        };
        match got {
            Ok(v) => {
                w.ledger.observe(&format!("detected {name}"), v.len());
                all.extend(v);
            }
            Err(e) => w.ledger.gap(&format!("detected {name}"), e),
        }
    }
    // merge in table order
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
    let rd: observe_buildings::roof::Def = w.def("roof")?;
    let (learnt, _) = observe_buildings::roof::learnt_shapes(&w.bld, &rd);
    let mut by: BTreeMap<String, usize> = BTreeMap::new();
    for f in kept {
        let lot = w.lots.iter().position(|l| l.poly.contains(&geo::Point(f.c)));
        *by.entry(f.kind.clone()).or_default() += 1;
        if let Some(l) = lot {
            *w.lots[l].rec.facts.entry(f.kind.clone()).or_insert_with(|| "0".into()) = (w.lots[l].rec.facts.get(&f.kind).and_then(|n| n.parse::<usize>().ok()).unwrap_or(0) + 1).to_string();
        }
        // the yard object's record, whatever layer draws it; a model class's piece (seen_in) is sized
        // by its detector's drawing values, so it is inferred
        let measured = !f.attrs.contains_key("seen_in");
        w.map.yard_objects.push(map::schema::YardObject {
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
            "surface" => w.surface(&f.kind, &f.outline, lot, false, &f.source),
            "prop" => {
                let mut attrs = f.attrs.clone();
                let s = shape_of(&f);
                attrs.insert("length".into(), format!("{:.1}", 2.0 * s.0));
                attrs.insert("width".into(), format!("{:.1}", 2.0 * s.1));
                w.map.props.push(Prop { kind: f.kind.clone(), p: gx::round_pt(f.c), yaw: f.u.x.atan2(f.u.y), height: f.height, text: String::new(), source: f.source.clone(), inferred: false, attrs, filled_by: String::new() });
            }
            "building" => {
                let mut attrs = BTreeMap::new();
                attrs.insert("type".into(), serde_json::json!(f.kind));
                attrs.insert("height".into(), serde_json::json!(f.height));
                let c = map::claims::Claim { source: f.source.clone(), unit: "detected".into(), fid: format!("{}_{:.0}_{:.0}", f.kind, f.c.x, f.c.y), kind: "building".into(), geom: map::claims::Geom::Area(f.outline.clone()), attrs, priority: 0, attrs_only: false };
                let Some(mut b) = observe_buildings::building::make(w, &bd, c) else { continue };
                let half_short = gx::obb(&b.poly).map(|(.., h)| h).unwrap_or(0.0);
                b.b.roof = observe_buildings::roof::guess_shape(&rd, &learnt, &b.b.class, half_short);
                b.b.roof_material = observe_buildings::roof::class_material(&rd, &b.b.class);
                b.b.inferred.extend(["roof".to_string(), "roof_material".to_string()]);
                if map::claims::matches(Some(&b.b.roof), &rd.sloped) {
                    // the lidar measured the top: the roof's guessed rise comes off it, at most half
                    let rise = observe_buildings::roof::guess_height(&rd, half_short).min(f.height * 0.5);
                    b.b.eave = b.b.ridge - rise;
                    b.b.inferred.push("roof_height".into());
                }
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

/// half length and half width of a detection's outline along its axis
fn shape_of(f: &Found) -> (f64, f64) {
    let v = gx::perp(f.u);
    let pts: Vec<P> = f.outline.0.iter().flat_map(|p| p.exterior().0.clone()).collect();
    let ext = |a: P| pts.iter().map(|p| gx::dot(gx::sub(*p, f.c), a).abs()).fold(0.0, f64::max);
    (ext(f.u), ext(v))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_piece_of_cells_has_its_box() {
        // a 4 m x 2 m block of 0.25 m cells, turned 30 degrees
        let (c, s) = (std::f64::consts::FRAC_PI_6.cos(), std::f64::consts::FRAC_PI_6.sin());
        let mut pts = vec![];
        for i in 0..16 {
            for j in 0..8 {
                let (x, y) = (-1.875 + i as f64 * 0.25, -0.875 + j as f64 * 0.25);
                pts.push(P { x: 10.0 + x * c - y * s, y: 5.0 + x * s + y * c });
            }
        }
        let sh = shape(&pts, 0.25).unwrap();
        assert!((sh.area - 8.0).abs() < 1e-9);
        assert!((sh.hl - 2.0).abs() < 0.05 && (sh.hw - 1.0).abs() < 0.05, "{} {}", sh.hl, sh.hw);
        assert!((sh.c.x - 10.0).abs() < 0.05 && (sh.c.y - 5.0).abs() < 0.05);
        assert!(gx::dot(sh.u, P { x: c, y: s }).abs() > 0.99);
        assert!(sh.fill > 0.95);
    }
}
