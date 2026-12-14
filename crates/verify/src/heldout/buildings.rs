//! Held-out building attributes: stated heights, storeys, roof shapes and materials against the
//! map building on the same footprint (ported from the earlier evaluation, `tools/eval_describer.py`
//! roof, storeys, height and material scores). Each gives its counts, a confusion where the values
//! are classes, the split by how the map got its value, and the trivial baseline beside it (always
//! the commonest stated class, always the median stated value).

use super::matching::overlap;
use super::stats::{commonest, share, Cat, Num};
use super::{def_num, def_range, Def, Holdout};
use anyhow::{bail, Context, Result};
use geo::{Area, BooleanOps, BoundingRect, MultiPolygon, Rect};
use map::claims::{matches, Claim};
use map::gx;
use observe::world::{Bld, World};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};

/// the map's buildings with their boxes, and the fused facts they came from
pub(crate) struct Blds<'a> {
    w: &'a World,
    boxes: Vec<Option<Rect>>,
    facts: HashMap<String, &'a Claim>,
    share: f64,
}

impl<'a> Blds<'a> {
    pub(crate) fn new(w: &'a World, share: f64) -> Self {
        Blds { w, boxes: w.bld.iter().map(|b| b.poly.bounding_rect()).collect(), facts: w.facts.get("building").iter().map(|c| (c.key(), c)).collect(), share }
    }
    /// the map building covering more than `share` of a withheld footprint
    pub(crate) fn on(&self, a: &MultiPolygon) -> Option<&'a Bld> {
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
    pub(crate) fn stated(&self, b: &Bld, attrs: &str) -> bool {
        self.facts.get(&b.claim.key()).is_some_and(|c| attrs.split('|').any(|k| c.attrs.get(k).is_some_and(|v| !v.is_null())))
    }
    pub(crate) fn guessed(b: &Bld, name: &str) -> bool {
        b.b.inferred.iter().any(|x| x == name)
    }
    /// an inferred value that is its class's: measured around the place, or the definition's own
    pub(crate) fn class_value(&self, param: &str) -> String {
        match self.w.ledger.params.get(param).map(|p| p.how) {
            Some("measured") => "inferred: its class's value measured around the place".into(),
            _ => "inferred: its class's value in defs".into(),
        }
    }
    pub(crate) fn height_how(&self, b: &Bld) -> String {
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
pub(crate) fn heights(d: &Def, withheld: &[Claim], w: &World) -> Result<Value> {
    let within_one = d.within_one;
    let bs = Blds::new(w, d.building_match);
    let [lv0, lv1] = def_range("building", "levels_valid")?;
    let [h0, h1] = def_range("building", "height_valid")?;
    let (mut top, mut eave) = (Num::default(), Num::default());
    let mut storeys = Cat::default();
    let mut within: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    let mut stated_levels: Vec<f64> = vec![];
    let mut levels = Num::default();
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
            let e = within.entry(how.clone()).or_default();
            e.0 += 1;
            e.1 += ((b.b.levels - l).abs() < within_one) as usize;
            stated_levels.push(l);
            levels.add(l, b.b.levels, &how);
        }
    }
    let mut s = storeys.out();
    let n = storeys.n();
    s["within_one"] = share(within.values().map(|x| x.1).sum(), n);
    if let Some((always, _)) = commonest(&storeys.stated) {
        let a: f64 = always.parse().unwrap_or(f64::NAN);
        s["baseline"]["within_one"] = share(stated_levels.iter().filter(|l| (*l - a).abs() < within_one).count(), n);
    }
    for (how, (k, r)) in &within {
        s["by_how"][how]["within_one"] = share(*r, *k);
    }
    Ok(json!({
        "compare": "stated heights and storeys against the map building covering most of the footprint: total height against the roof top above the base, eave height against the walls' top, storeys exactly, within one, and their error (map minus stated)",
        "no_map_building": unmatched,
        "height": top.out(),
        "eave_height": eave.out(),
        "storeys": s,
        "storeys_error": levels.out(),
    }))
}

/// each stated roof shape against the roof of the map building on its footprint: the same shape,
/// and the same kind (sloped or flat, `kinds` naming the sloped shapes)
pub(crate) fn roofs(d: &Def, h: &Holdout, withheld: &[Claim], w: &World) -> Result<Value> {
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
pub(crate) fn materials(d: &Def, h: &Holdout, withheld: &[Claim], w: &World) -> Result<Value> {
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

