//! Held-out comparisons of building attributes, land cover, lots and street widths (ported from the
//! earlier versions' evaluation: `tools/eval_describer.py` roof, storeys, height and material scores,
//! `tools/lots/score.py` panoptic quality and boundary F1, `streets.py` carriageway width error,
//! `surface.py` per-class cover agreement). Every comparison reports its counts, a confusion where
//! the values are classes, the split by how the map got its value, and a trivial baseline beside it
//! (always the commonest withheld class, or always the median withheld value). Nothing here is read
//! by the builder, and no number here sets anything.

use crate::core::claims::{matches, Claim};
use crate::core::gx::{self, P};
use crate::core::world::{Bld, World};
use crate::verify::heldout::{round, Def, Holdout};
use anyhow::{bail, Context, Result};
use geo::{Area, BooleanOps, BoundingRect, Contains, InteriorPoint, MultiPolygon, Rect};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};

/// one class of withheld land cover
#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Truth {
    /// the name reported for it
    pub class: String,
    /// withheld claims of this kind ...
    pub kind: String,
    /// ... whose attributes match these patterns
    #[serde(default)]
    pub r#where: BTreeMap<String, String>,
    /// the map's cover classes that agree with it
    pub agrees: String,
}

fn need<T: Copy>(v: Option<T>, h: &Holdout, what: &str) -> Result<T> {
    v.with_context(|| format!("defs/verify.toml: holdout {} needs `{what}`", h.name))
}

/// a number from a concept's definition (a plain value, not a measured one)
fn def_num(concept: &str, path: &[&str]) -> Result<toml::Value> {
    let mut v = crate::core::defs::raw(&format!("concepts/{concept}"))?;
    for k in path {
        v = v.get(k).cloned().with_context(|| format!("defs/concepts/{concept}.toml: no {k}"))?;
    }
    Ok(v)
}

fn def_range(concept: &str, key: &str) -> Result<[f64; 2]> {
    let v = def_num(concept, &[key])?;
    let a = v.as_array().with_context(|| format!("defs/concepts/{concept}.toml: {key} is not [low, high]"))?;
    let f = |x: &toml::Value| x.as_float().or_else(|| x.as_integer().map(|i| i as f64));
    match (a.first().and_then(f), a.get(1).and_then(f)) {
        (Some(lo), Some(hi)) => Ok([lo, hi]),
        _ => bail!("defs/concepts/{concept}.toml: {key} is not [low, high]"),
    }
}

/// k of n as a share (null when nothing was compared)
fn share(k: usize, n: usize) -> Value {
    if n == 0 {
        Value::Null
    } else {
        json!(round(k as f64 / n as f64))
    }
}

fn quantile(v: &[f64], q: f64) -> Value {
    if v.is_empty() {
        return Value::Null;
    }
    let mut s = v.to_vec();
    s.sort_by(|a, b| a.total_cmp(b));
    json!(round(s[((s.len() - 1) as f64 * q).round() as usize]))
}

fn median(v: &[f64]) -> Option<f64> {
    if v.is_empty() {
        return None;
    }
    let mut s = v.to_vec();
    s.sort_by(|a, b| a.total_cmp(b));
    Some(s[(s.len() - 1) / 2])
}

fn overlap(a: &Rect, b: &Rect) -> bool {
    a.min().x <= b.max().x && b.min().x <= a.max().x && a.min().y <= b.max().y && b.min().y <= a.max().y
}

fn commonest(n: &BTreeMap<String, usize>) -> Option<(&String, usize)> {
    n.iter().max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(a.0))).map(|(k, v)| (k, *v))
}

/// stated classes against the map's, with how the map got each value
#[derive(Default)]
struct Cat {
    stated: BTreeMap<String, usize>,
    conf: BTreeMap<String, BTreeMap<String, usize>>,
    how: BTreeMap<String, (usize, usize)>,
    right: usize,
}

impl Cat {
    fn add(&mut self, stated: &str, map: &str, how: &str) {
        let ok = stated == map;
        *self.stated.entry(stated.into()).or_default() += 1;
        *self.conf.entry(stated.into()).or_default().entry(map.into()).or_default() += 1;
        let e = self.how.entry(how.into()).or_default();
        e.0 += 1;
        e.1 += ok as usize;
        self.right += ok as usize;
    }
    fn n(&self) -> usize {
        self.stated.values().sum()
    }
    fn out(&self) -> Value {
        let n = self.n();
        let base = commonest(&self.stated);
        json!({
            "compared": n,
            "exact": share(self.right, n),
            "baseline": {
                "always": base.map(|b| b.0.clone()),
                "exact": share(base.map_or(0, |b| b.1), n),
            },
            "by_how": self.how.iter().map(|(k, (n, r))| (k.clone(), json!({"compared": n, "exact": share(*r, *n)}))).collect::<serde_json::Map<_, _>>(),
            "stated_to_map": self.conf,
        })
    }
}

/// stated numbers against the map's, with how the map got each value
#[derive(Default)]
struct Num {
    v: Vec<(f64, f64, String)>,
}

impl Num {
    fn add(&mut self, stated: f64, map: f64, how: &str) {
        self.v.push((stated, map, how.into()));
    }
    fn errors(v: &[&(f64, f64, String)]) -> Value {
        let abs: Vec<f64> = v.iter().map(|x| (x.1 - x.0).abs()).collect();
        let signed: Vec<f64> = v.iter().map(|x| x.1 - x.0).collect();
        json!({
            "compared": v.len(),
            "median_abs_error_m": quantile(&abs, 0.5),
            "p90_abs_error_m": quantile(&abs, 0.9),
            "median_signed_error_m": quantile(&signed, 0.5),
        })
    }
    fn out(&self) -> Value {
        let all: Vec<&(f64, f64, String)> = self.v.iter().collect();
        let mut r = Self::errors(&all);
        let stated: Vec<f64> = self.v.iter().map(|x| x.0).collect();
        if let Some(m) = median(&stated) {
            let abs: Vec<f64> = stated.iter().map(|s| (m - s).abs()).collect();
            r["baseline"] = json!({"always_m": round(m), "median_abs_error_m": quantile(&abs, 0.5), "p90_abs_error_m": quantile(&abs, 0.9)});
        }
        let mut hows: BTreeMap<&str, Vec<&(f64, f64, String)>> = BTreeMap::new();
        for x in &self.v {
            hows.entry(x.2.as_str()).or_default().push(x);
        }
        r["by_how"] = hows.iter().map(|(k, v)| (k.to_string(), Self::errors(v))).collect::<serde_json::Map<_, _>>().into();
        r
    }
}

/// the map's buildings with their boxes, and the fused facts they came from
struct Blds<'a> {
    w: &'a World,
    boxes: Vec<Option<Rect>>,
    facts: HashMap<String, &'a Claim>,
    share: f64,
}

impl<'a> Blds<'a> {
    fn new(w: &'a World, share: f64) -> Self {
        Blds { w, boxes: w.bld.iter().map(|b| b.poly.bounding_rect()).collect(), facts: w.facts.get("building").iter().map(|c| (c.key(), c)).collect(), share }
    }
    /// the map building covering more than `share` of a withheld footprint
    fn on(&self, a: &MultiPolygon) -> Option<&'a Bld> {
        let r = a.bounding_rect()?;
        let least = self.share * a.unsigned_area();
        self.w
            .bld
            .iter()
            .zip(&self.boxes)
            .filter(|(_, bx)| bx.is_some_and(|bx| overlap(&bx, &r)))
            .map(|(b, _)| (b, a.intersection(&b.poly).unsigned_area()))
            .filter(|(_, ov)| *ov > least)
            .max_by(|x, y| x.1.total_cmp(&y.1))
            .map(|(b, _)| b)
    }
    /// the building's fused claim states one of the attributes (another source than the withheld one)
    fn stated(&self, b: &Bld, attrs: &str) -> bool {
        self.facts.get(&b.claim.key()).is_some_and(|c| attrs.split('|').any(|k| c.attrs.get(k).is_some_and(|v| !v.is_null())))
    }
    fn guessed(b: &Bld, name: &str) -> bool {
        b.b.inferred.iter().any(|x| x == name)
    }
    /// an inferred value that is its class's: measured around the place, or the definition's own
    fn class_value(&self, param: &str) -> String {
        match self.w.ledger.params.get(param).map(|p| p.how) {
            Some("measured") => "inferred: its class's value measured around the place".into(),
            _ => "inferred: its class's value in defs".into(),
        }
    }
    fn height_how(&self, b: &Bld) -> String {
        if Self::guessed(b, "height") {
            if Self::guessed(b, "levels") {
                "inferred: its class's storeys times the storey height".into()
            } else {
                "inferred: stated storeys times the storey height".into()
            }
        } else if self.stated(b, "height|eave_height") {
            "stated by another source".into()
        } else {
            "measured in the lidar".into()
        }
    }
    fn levels_how(&self, b: &Bld) -> String {
        if Self::guessed(b, "levels") {
            self.class_value(&format!("building.class.{}.levels", b.b.class))
        } else if self.stated(b, "levels") {
            "stated by another source".into()
        } else {
            "counted from the wall height".into()
        }
    }
}

/// stated heights (total and eave) and storeys against the map building on the same footprint
pub fn heights(d: &Def, withheld: &[Claim], w: &World) -> Result<Value> {
    let bs = Blds::new(w, d.building_match);
    let [lv0, lv1] = def_range("building", "levels_valid")?;
    let [h0, h1] = def_range("building", "height_valid")?;
    let (mut top, mut eave) = (Num::default(), Num::default());
    let mut storeys = Cat::default();
    let mut within: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    let mut stated_levels: Vec<f64> = vec![];
    let mut unmatched = 0;
    for c in withheld {
        let Some(a) = c.area() else { continue };
        let Some(b) = bs.on(a) else {
            unmatched += 1;
            continue;
        };
        if let Some(h) = c.f("height").filter(|h| *h >= h0 && *h <= h1) {
            top.add(h, b.b.ridge - b.b.base, &bs.height_how(b));
        }
        if let Some(h) = c.f("eave_height").filter(|h| *h >= h0 && *h <= h1) {
            eave.add(h, b.b.eave - b.b.base, &bs.height_how(b));
        }
        if let Some(l) = c.f("levels").filter(|l| *l >= lv0 && *l <= lv1) {
            let how = bs.levels_how(b);
            storeys.add(&format!("{l}"), &format!("{}", b.b.levels), &how);
            let e = within.entry(how).or_default();
            e.0 += 1;
            e.1 += ((b.b.levels - l).abs() < 1.5) as usize;
            stated_levels.push(l);
        }
    }
    let mut s = storeys.out();
    let n = storeys.n();
    s["within_one"] = share(within.values().map(|x| x.1).sum(), n);
    if let Some((always, _)) = commonest(&storeys.stated) {
        let a: f64 = always.parse().unwrap_or(f64::NAN);
        s["baseline"]["within_one"] = share(stated_levels.iter().filter(|l| (*l - a).abs() < 1.5).count(), n);
    }
    for (how, (k, r)) in &within {
        s["by_how"][how]["within_one"] = share(*r, *k);
    }
    Ok(json!({
        "compare": "stated heights and storeys against the map building covering most of the footprint: total height against the roof top above the base, eave height against the walls' top, storeys exactly and within one",
        "no_map_building": unmatched,
        "height": top.out(),
        "eave_height": eave.out(),
        "storeys": s,
    }))
}

/// each stated roof shape against the roof of the map building on its footprint: the same shape,
/// and the same kind (sloped or flat, `kinds` naming the sloped shapes)
pub fn roofs(d: &Def, h: &Holdout, withheld: &[Claim], w: &World) -> Result<Value> {
    let bs = Blds::new(w, d.building_match);
    let wide = def_num("roof", &["max_pitched_width"])?.as_float().context("defs/concepts/roof.toml: max_pitched_width")?;
    let how = |b: &Bld| -> String {
        if Blds::guessed(b, "roof") {
            let short = gx::obb(&b.poly).map_or(0.0, |o| 2.0 * o.3);
            if short > wide {
                "inferred: footprint too wide for a pitched roof".into()
            } else {
                bs.class_value(&format!("roof.class.{}.shape", b.b.class))
            }
        } else if bs.stated(b, "roof_shape") {
            "stated by another source".into()
        } else {
            "measured in the lidar".into()
        }
    };
    let kind = |s: &str| if matches(Some(s), &h.kinds) { "sloped" } else { "flat" };
    let (mut shape, mut sloped) = (Cat::default(), Cat::default());
    let mut unmatched = 0;
    for c in withheld {
        let (Some(a), Some(stated)) = (c.area(), c.s("roof_shape")) else { continue };
        let Some(b) = bs.on(a) else {
            unmatched += 1;
            continue;
        };
        let stated = stated.to_lowercase();
        let hw = how(b);
        shape.add(&stated, &b.b.roof, &hw);
        sloped.add(kind(&stated), kind(&b.b.roof), &hw);
    }
    Ok(json!({
        "compare": "stated roof shape against the map roof on the same footprint: the same shape, and the same kind (sloped or flat)",
        "no_map_building": unmatched,
        "shape": shape.out(),
        "kind": sloped.out(),
    }))
}

/// a stated material (`attrs`: wall_material or roof_material) against the map building's
pub fn materials(d: &Def, h: &Holdout, withheld: &[Claim], w: &World) -> Result<Value> {
    let bs = Blds::new(w, d.building_match);
    let (get, param): (fn(&Bld) -> &str, &str) = match h.attrs.as_str() {
        "wall_material" => (|b| b.b.wall_material.as_str(), "building.class.{}.wall_material"),
        "roof_material" => (|b| b.b.roof_material.as_str(), "roof.class.{}.material"),
        other => bail!("defs/verify.toml: holdout {}: materials compares wall_material or roof_material, not {other}", h.name),
    };
    let mut cat = Cat::default();
    let mut unmatched = 0;
    for c in withheld {
        let (Some(a), Some(stated)) = (c.area(), c.s(&h.attrs)) else { continue };
        let Some(b) = bs.on(a) else {
            unmatched += 1;
            continue;
        };
        let how = if Blds::guessed(b, &h.attrs) {
            bs.class_value(&param.replace("{}", &b.b.class))
        } else {
            "stated by another source".into()
        };
        cat.add(&stated.to_lowercase(), get(b), &how);
    }
    Ok(json!({
        "compare": format!("stated {} against the map building's on the same footprint", h.attrs),
        "no_map_building": unmatched,
        "material": cat.out(),
    }))
}

/// withheld land-cover areas against the map's aerial cover, per cell, outside every mapped
/// footprint (a roof covers the ground there)
pub fn cover(h: &Holdout, withheld: &[Claim], w: &World) -> Result<Value> {
    if h.truth.is_empty() {
        bail!("defs/verify.toml: holdout {} needs [[holdout.truth]] classes", h.name);
    }
    let Some(cv) = &w.cover else {
        return Ok(json!({"compare": "aerial cover", "result": "the map has no aerial cover here"}));
    };
    let (nx, ny) = (cv.nx, cv.ny);
    let px = |m: &MultiPolygon| -> Vec<Vec<(f64, f64)>> { gx::rings_of(m).iter().map(|r| r.iter().map(|q| ((q[0] - cv.x0) / cv.cell, (q[1] - cv.y0) / cv.cell)).collect()).collect() };
    let mut areas: Vec<(f64, usize, &MultiPolygon)> = withheld
        .iter()
        .filter_map(|c| {
            let a = c.area()?;
            let t = h.truth.iter().position(|t| matches(Some(&c.kind), &t.kind) && t.r#where.iter().all(|(k, p)| matches(c.s(k), p)))?;
            Some((a.unsigned_area(), t, a))
        })
        .collect();
    // larger areas first: an area inside another (a pitch in a park) is what that ground is
    areas.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut label = vec![u16::MAX; nx * ny];
    for (_, t, a) in &areas {
        crate::render::scan_fill(&px(a), nx as i64, ny as i64, |i, j| label[j as usize * nx + i as usize] = *t as u16);
    }
    for c in w.facts.get("building") {
        if let Some(a) = c.area() {
            crate::render::scan_fill(&px(a), nx as i64, ny as i64, |i, j| label[j as usize * nx + i as usize] = u16::MAX);
        }
    }
    let mut by: Vec<BTreeMap<String, usize>> = vec![BTreeMap::new(); h.truth.len()];
    for (k, l) in label.iter().enumerate() {
        if *l != u16::MAX {
            *by[*l as usize].entry(cv.names[cv.class[k] as usize].clone()).or_default() += 1;
        }
    }
    let m2 = cv.cell * cv.cell;
    let (mut cells, mut agree) = (0usize, 0usize);
    let mut per: serde_json::Map<String, Value> = serde_json::Map::new();
    let mut truth_cells: BTreeMap<String, usize> = BTreeMap::new();
    for (t, counts) in h.truth.iter().zip(&by) {
        let n: usize = counts.values().sum();
        if n == 0 {
            continue;
        }
        let ok: usize = counts.iter().filter(|(k, _)| matches(Some(k), &t.agrees)).map(|(_, v)| v).sum();
        cells += n;
        agree += ok;
        *truth_cells.entry(t.class.clone()).or_default() += n;
        let e = per.entry(t.class.clone()).or_insert_with(|| json!({"m2": 0.0, "agreeing_m2": 0.0, "map_m2": {}}));
        e["m2"] = json!(round(e["m2"].as_f64().unwrap_or(0.0) + n as f64 * m2));
        e["agreeing_m2"] = json!(round(e["agreeing_m2"].as_f64().unwrap_or(0.0) + ok as f64 * m2));
        e["agrees_with"] = json!(t.agrees);
        for (k, v) in counts {
            let x = e["map_m2"][k].as_f64().unwrap_or(0.0);
            e["map_m2"][k] = json!(round(x + *v as f64 * m2));
        }
    }
    for e in per.values_mut() {
        let (a, n) = (e["agreeing_m2"].as_f64().unwrap_or(0.0), e["m2"].as_f64().unwrap_or(0.0));
        e["agrees"] = if n > 0.0 { json!(round(a / n)) } else { Value::Null };
    }
    let base = commonest(&truth_cells);
    Ok(json!({
        "compare": "withheld land-cover areas against the map's aerial cover per cell, outside mapped footprints (the confusion is in m2 per map cover class)",
        "map_classes": cv.names,
        "compared_m2": round(cells as f64 * m2),
        "agrees": share(agree, cells),
        "baseline": {"always": base.map(|b| b.0.clone()), "agrees": share(base.map_or(0, |b| b.1), cells)},
        "by_class": per,
    }))
}

/// samples every `step` m along a ring or line, with the direction there
fn along(l: &[P], step: f64) -> Vec<(P, P)> {
    let len = gx::length(l);
    if len <= 0.0 {
        return vec![];
    }
    let n = (len / step).ceil().max(1.0) as usize;
    (0..n).map(|k| gx::along(l, len * (k as f64 + 0.5) / n as f64)).collect()
}

fn rings(m: &MultiPolygon) -> Vec<Vec<P>> {
    m.0.iter().flat_map(|p| std::iter::once(p.exterior().0.clone()).chain(p.interiors().iter().map(|r| r.0.clone()))).collect()
}

struct Partition {
    pq: Value,
    sq: Value,
    rq: Value,
    matched: usize,
    compared: usize,
    bp: Value,
    br: Value,
    bf1: Value,
    houses: (usize, usize),
}

/// panoptic quality (lots matched one to one above `miou`, Kirillov et al. 2019) and boundary F1
/// at `tol` of predicted lots against withheld parcels (`all` the parcels, `truth` the compared ones)
#[allow(clippy::too_many_arguments)]
fn partition(all: &[MultiPolygon], truth: &[MultiPolygon], pred: &[MultiPolygon], all_pred: &[MultiPolygon], miou: f64, tol: f64, step: f64, win: f64, houses: &[P]) -> Partition {
    let pb: Vec<Option<Rect>> = pred.iter().map(|m| m.bounding_rect()).collect();
    let ab: Vec<Option<Rect>> = all.iter().map(|m| m.bounding_rect()).collect();
    let mut used = vec![false; pred.len()];
    let mut ious: Vec<f64> = vec![];
    let mut matched_truth = vec![false; truth.len()];
    for (ti, t) in truth.iter().enumerate() {
        let Some(tr) = t.bounding_rect() else { continue };
        let ta = t.unsigned_area();
        let best = pred
            .iter()
            .enumerate()
            .filter(|(j, _)| !used[*j] && pb[*j].is_some_and(|r| overlap(&r, &tr)))
            .map(|(j, p)| {
                let i = t.intersection(p).unsigned_area();
                (j, i / (ta + p.unsigned_area() - i).max(f64::MIN_POSITIVE))
            })
            .filter(|x| x.1 > miou)
            .max_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((j, iou)) = best {
            used[j] = true;
            matched_truth[ti] = true;
            ious.push(iou);
        }
    }
    // a predicted lot counts (as a false one when unmatched) where it stands on withheld parcels:
    // elsewhere the withheld source says nothing
    let on_parcels = |p: P| all.iter().zip(&ab).any(|(a, r)| r.is_some_and(|r| r.min().x <= p.x && p.x <= r.max().x && r.min().y <= p.y && p.y <= r.max().y) && a.contains(&geo::Point(p)));
    let fp = pred.iter().enumerate().filter(|(j, p)| !used[*j] && p.interior_point().is_some_and(|q| on_parcels(q.0))).count();
    let tp = ious.len();
    let fneg = truth.len() - tp;
    let sq = if tp > 0 { Some(ious.iter().sum::<f64>() / tp as f64) } else { None };
    let rq_den = tp as f64 + 0.5 * fp as f64 + 0.5 * fneg as f64;
    let rq = (rq_den > 0.0).then(|| tp as f64 / rq_den);
    // boundaries
    let mut ti = gx::SegIndex::new();
    for a in all {
        for r in rings(a) {
            ti.add_line(&r, 0);
        }
    }
    let mut pi = gx::SegIndex::new();
    for a in all_pred {
        for r in rings(a) {
            pi.add_line(&r, 0);
        }
    }
    let inside = |p: &P| p.x.abs() <= win && p.y.abs() <= win;
    let (mut rn, mut rk) = (0usize, 0usize);
    for t in truth {
        for r in rings(t) {
            for (p, _) in along(&r, step).into_iter().filter(|(p, _)| inside(p)) {
                rn += 1;
                rk += pi.near(p, tol).is_some() as usize;
            }
        }
    }
    let (mut pn, mut pk) = (0usize, 0usize);
    for a in pred {
        for r in rings(a) {
            for (p, _) in along(&r, step).into_iter().filter(|(p, _)| inside(p)) {
                let near = ti.near(p, tol).is_some();
                if near || on_parcels(p) {
                    pn += 1;
                    pk += near as usize;
                }
            }
        }
    }
    let bp = (pn > 0).then(|| pk as f64 / pn as f64);
    let br = (rn > 0).then(|| rk as f64 / rn as f64);
    let bf1 = match (bp, br) {
        (Some(p), Some(r)) if p + r > 0.0 => Some(2.0 * p * r / (p + r)),
        (Some(_), Some(_)) => Some(0.0),
        _ => None,
    };
    // parcels holding a map house: does a map lot match them
    let (mut hn, mut hk) = (0, 0);
    for (k, t) in truth.iter().enumerate() {
        if houses.iter().any(|q| t.contains(&geo::Point(*q))) {
            hn += 1;
            hk += matched_truth[k] as usize;
        }
    }
    let opt = |v: Option<f64>| v.map_or(Value::Null, |x| json!(round(x)));
    Partition {
        pq: opt(sq.zip(rq).map(|(s, r)| s * r).or(rq)),
        sq: opt(sq),
        rq: opt(rq),
        matched: tp,
        compared: pred.len(),
        bp: opt(bp),
        br: opt(br),
        bf1: opt(bf1),
        houses: (hn, hk),
    }
}

fn partition_json(p: &Partition) -> Value {
    json!({
        "lots_compared": p.compared,
        "matched": p.matched,
        "panoptic_quality": p.pq,
        "segmentation_quality": p.sq,
        "recognition_quality": p.rq,
        "boundary_f1": p.bf1,
        "boundary_precision": p.bp,
        "boundary_recall": p.br,
        "parcels_with_a_map_house": p.houses.0,
        "of_them_matched": share(p.houses.1, p.houses.0),
    })
}

/// withheld parcels against the map's lots: panoptic quality and boundary F1, beside the same for
/// the trivial partition (each block one lot)
pub fn lots(h: &Holdout, withheld: &[Claim], w: &World) -> Result<Value> {
    let (miou, tol, edge, [amin, amax]) = (need(h.match_iou, h, "match_iou")?, need(h.tolerance, h, "tolerance")?, need(h.edge, h, "edge")?, need(h.area, h, "area")?);
    let step = tol / 2.0;
    let win = w.half - edge;
    let ok = |m: &MultiPolygon| {
        let a = m.unsigned_area();
        a >= amin && a <= amax && m.interior_point().is_some_and(|p| p.x().abs() <= win && p.y().abs() <= win)
    };
    let mut all: Vec<MultiPolygon> = withheld.iter().filter_map(|c| c.area().cloned()).collect();
    // a parcel stacked on a larger one (a condominium unit) is part of it
    all.sort_by(|a, b| b.unsigned_area().total_cmp(&a.unsigned_area()));
    let boxes: Vec<Option<Rect>> = all.iter().map(|m| m.bounding_rect()).collect();
    let stacked: Vec<bool> = (0..all.len())
        .map(|i| {
            let Some(p) = all[i].interior_point() else { return true };
            (0..i).any(|j| boxes[j].is_some_and(|r| r.min().x <= p.x() && p.x() <= r.max().x && r.min().y <= p.y() && p.y() <= r.max().y) && all[j].contains(&p))
        })
        .collect();
    let all: Vec<MultiPolygon> = all.into_iter().zip(stacked).filter(|(_, s)| !s).map(|(m, _)| m).collect();
    let truth: Vec<MultiPolygon> = all.iter().filter(|m| ok(m)).cloned().collect();
    let all_lots: Vec<MultiPolygon> = w.lots.iter().map(|l| l.poly.clone()).collect();
    let lots: Vec<MultiPolygon> = all_lots.iter().filter(|m| ok(m)).cloned().collect();
    let houses: Vec<P> = w.lots.iter().filter_map(|l| l.house).filter_map(|b| w.bld.get(b)?.poly.interior_point().map(|p| p.0)).collect();
    let mut by_source: BTreeMap<String, usize> = BTreeMap::new();
    for l in w.lots.iter().filter(|l| ok(&l.poly)) {
        *by_source.entry(l.rec.source.clone()).or_default() += 1;
    }
    let map = partition(&all, &truth, &lots, &all_lots, miou, tol, step, win, &houses);
    let all_blocks: Vec<MultiPolygon> = w.blocks.0.iter().map(|p| gx::mp(p.clone())).collect();
    let blocks: Vec<MultiPolygon> = all_blocks.iter().filter(|m| ok(m)).cloned().collect();
    let base = partition(&all, &truth, &blocks, &all_blocks, miou, tol, step, win, &houses);
    let mut m = partition_json(&map);
    m["lots_by_source"] = json!(by_source);
    Ok(json!({
        "compare": format!("withheld parcels ({amin}-{amax} m2, inside the square less {edge} m) against the map's lots: panoptic quality (one-to-one matches above IoU {miou}), boundary F1 within {tol} m"),
        "parcels_compared": truth.len(),
        "map": m,
        "baseline": {"what": "each block one lot", "scores": partition_json(&base)},
    }))
}

/// stated carriageway widths against the map street along each withheld road
pub fn widths(d: &Def, h: &Holdout, withheld: &[Claim], w: &World) -> Result<Value> {
    let (parallel, min_len) = (need(h.parallel, h, "parallel")?, need(h.min_length, h, "min_length")?);
    let [v0, v1] = def_range("street", "width_valid")?;
    let half = w.half;
    let streets = &w.map.streets;
    let lines: Vec<Vec<P>> = streets.iter().map(|s| s.line.iter().map(|q| P { x: q[0], y: q[1] }).collect()).collect();
    let mut idx = gx::SegIndex::new();
    for (i, l) in lines.iter().enumerate() {
        idx.add_line(l, i);
    }
    let how = |i: usize| -> String {
        let s = &streets[i];
        let has = |n: &str| s.inferred.iter().any(|x| x == n);
        if has("width") {
            match w.ledger.params.get(&format!("street.class.{}.width", s.class)).map(|p| p.how) {
                Some("measured") => "inferred: its class's width measured around the place".into(),
                _ => "inferred: its class's width in defs".into(),
            }
        } else if has("width_from_continuing_street") {
            "inferred: copied from a continuing street".into()
        } else if !has("lanes") {
            "stated lanes times the lane width".into()
        } else {
            "measured in the imagery".into()
        }
    };
    let (mut num, mut by_class) = (Num::default(), BTreeMap::<String, Vec<(f64, f64)>>::new());
    let (mut short, mut unmatched) = (0, 0);
    for c in withheld {
        let (Some(l), Some(stated)) = (c.line(), c.f("width").filter(|x| *x >= v0 && *x <= v1)) else { continue };
        let ss: Vec<(P, P)> = along(l, d.sample).into_iter().filter(|(p, _)| p.x.abs() <= half && p.y.abs() <= half).collect();
        if (ss.len() as f64) * d.sample < min_len {
            short += 1;
            continue;
        }
        let mut got: Vec<(f64, usize)> = vec![];
        for (p, t) in &ss {
            let best = idx
                .tags_near(*p, h.reach)
                .into_iter()
                .filter_map(|i| {
                    let seg = lines[i].windows(2).min_by(|a, b| gx::seg_dist(*p, a[0], a[1]).total_cmp(&gx::seg_dist(*p, b[0], b[1])))?;
                    let dir = gx::norm(gx::sub(seg[1], seg[0]));
                    (gx::dot(dir, *t).abs() >= parallel).then(|| (gx::seg_dist(*p, seg[0], seg[1]), i))
                })
                .min_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((_, i)) = best {
                got.push((streets[i].half[0] + streets[i].half[1], i));
            }
        }
        // most of the road must lie along map streets
        if got.len() * 2 < ss.len() {
            unmatched += 1;
            continue;
        }
        let width = median(&got.iter().map(|g| g.0).collect::<Vec<_>>()).unwrap_or(f64::NAN);
        let mut hows: BTreeMap<String, usize> = BTreeMap::new();
        for g in &got {
            *hows.entry(how(g.1)).or_default() += 1;
        }
        let hw = commonest(&hows).map(|x| x.0.clone()).unwrap_or_default();
        num.add(stated, width, &hw);
        by_class.entry(c.s("class").unwrap_or("").to_string()).or_default().push((stated, width));
    }
    let mut r = num.out();
    // a second baseline: each road the median stated width of its class
    let mut cls_err: Vec<f64> = vec![];
    for v in by_class.values() {
        if let Some(m) = median(&v.iter().map(|x| x.0).collect::<Vec<_>>()) {
            cls_err.extend(v.iter().map(|x| (m - x.0).abs()));
        }
    }
    r["baseline_by_class"] = json!({"what": "each road the median stated width of its class here", "median_abs_error_m": quantile(&cls_err, 0.5), "p90_abs_error_m": quantile(&cls_err, 0.9)});
    Ok(json!({
        "compare": format!("stated road width against the carriageway width of the parallel map street within {} m, sampled every {} m (median along the road)", h.reach, d.sample),
        "too_short_here": short,
        "not_along_a_map_street": unmatched,
        "width": r,
    }))
}
