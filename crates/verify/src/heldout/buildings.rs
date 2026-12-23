use super::matching::overlap;
use super::stats::{commonest, share, Cat, Num};
use super::{def_range, Def, Holdout};
use anyhow::{bail, Result};
use geo::{Area, BooleanOps, BoundingRect, MultiPolygon, Rect};
use map::claims::{matches, Claim};
use observe::world::{Bld, World};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};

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
    pub(crate) fn stated(&self, b: &Bld, attrs: &str) -> bool {
        self.facts.get(&b.claim.key()).is_some_and(|c| attrs.split('|').any(|k| c.attrs.get(k).is_some_and(|v| !v.is_null())))
    }
    pub(crate) fn has_source(b: &Bld, name: &str) -> bool {
        b.b.attr_sources.contains_key(name)
    }
    pub(crate) fn height_how(&self, b: &Bld) -> String {
        if let Some(src) = b.b.attr_sources.get("eave").or_else(|| b.b.attr_sources.get("ridge")).or_else(|| b.b.attr_sources.get("height")) {
            src.clone()
        } else if self.stated(b, "height|eave_height") {
            "stated by another source".into()
        } else {
            "measured in the lidar".into()
        }
    }
    fn levels_how(&self, b: &Bld) -> String {
        if let Some(src) = b.b.attr_sources.get("levels") {
            src.clone()
        } else if self.stated(b, "levels") {
            "stated by another source".into()
        } else {
            "observed".into()
        }
    }
}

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
    let (mut unmatched, mut top_unobs, mut eave_unobs, mut lv_unobs) = (0, 0, 0, 0);
    for c in withheld {
        let Some(a) = c.area() else { continue };
        let Some(b) = bs.on(a) else {
            unmatched += 1;
            continue;
        };
        let base = b.b.base.unwrap_or(0.0);
        if let Some(h) = c.f("height").filter(|h| *h >= h0 && *h <= h1) {
            if let Some(r) = b.b.ridge {
                top.add(h, r - base, &bs.height_how(b));
            } else {
                top_unobs += 1;
            }
        }
        if let Some(h) = c.f("eave_height").filter(|h| *h >= h0 && *h <= h1) {
            if let Some(ev) = b.b.eave {
                eave.add(h, ev - base, &bs.height_how(b));
            } else {
                eave_unobs += 1;
            }
        }
        if let Some(l) = c.f("levels").filter(|l| *l >= lv0 && *l <= lv1) {
            if let Some(lv) = b.b.levels {
                let how = bs.levels_how(b);
                storeys.add(&format!("{l}"), &format!("{lv}"), &how);
                let e = within.entry(how.clone()).or_default();
                e.0 += 1;
                e.1 += ((lv - l).abs() < within_one) as usize;
                stated_levels.push(l);
                levels.add(l, lv, &how);
            } else {
                lv_unobs += 1;
            }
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
        "compare": "stated heights and storeys against Stage 1 observed building covering most of the footprint",
        "no_map_building": unmatched,
        "height_coverage": share(top.out()["n"].as_u64().unwrap_or(0) as usize, top.out()["n"].as_u64().unwrap_or(0) as usize + top_unobs),
        "eave_coverage": share(eave.out()["n"].as_u64().unwrap_or(0) as usize, eave.out()["n"].as_u64().unwrap_or(0) as usize + eave_unobs),
        "levels_coverage": share(n, n + lv_unobs),
        "height": top.out(),
        "eave_height": eave.out(),
        "storeys": s,
        "storeys_error": levels.out(),
    }))
}

pub(crate) fn roofs(d: &Def, h: &Holdout, withheld: &[Claim], w: &World) -> Result<Value> {
    let bs = Blds::new(w, d.building_match);
    let kind = |s: &str| if matches(Some(s), &h.kinds) { "sloped" } else { "flat" };
    let (mut shape, mut sloped) = (Cat::default(), Cat::default());
    let (mut unmatched, mut unobs) = (0, 0);
    for c in withheld {
        let (Some(a), Some(stated)) = (c.area(), c.s("roof_shape")) else { continue };
        let Some(b) = bs.on(a) else {
            unmatched += 1;
            continue;
        };
        let Some(roof) = b.b.roof.as_deref() else {
            unobs += 1;
            continue;
        };
        let stated = stated.to_lowercase();
        let hw = b.b.attr_sources.get("roof").cloned().unwrap_or_else(|| "observed".into());
        shape.add(&stated, roof, &hw);
        sloped.add(kind(&stated), kind(roof), &hw);
    }
    let obs = shape.n();
    Ok(json!({
        "compare": "stated roof shape against Stage 1 observed roof on the same footprint",
        "no_map_building": unmatched,
        "unobserved": unobs,
        "coverage": share(obs, obs + unobs),
        "shape": shape.out(),
        "kind": sloped.out(),
    }))
}

pub(crate) fn materials(d: &Def, h: &Holdout, withheld: &[Claim], w: &World) -> Result<Value> {
    let bs = Blds::new(w, d.building_match);
    let get: fn(&Bld) -> Option<&str> = match h.attrs.as_str() {
        "wall_material" => |b| b.b.wall_material.as_deref(),
        "roof_material" => |b| b.b.roof_material.as_deref(),
        other => bail!("defs/verify.toml: holdout {}: materials compares wall_material or roof_material, not {other}", h.name),
    };
    let mut cat = Cat::default();
    let (mut unmatched, mut unobs) = (0, 0);
    for c in withheld {
        let (Some(a), Some(stated)) = (c.area(), c.s(&h.attrs)) else { continue };
        let Some(b) = bs.on(a) else {
            unmatched += 1;
            continue;
        };
        let Some(got) = get(b) else {
            unobs += 1;
            continue;
        };
        let how = b.b.attr_sources.get(&h.attrs).cloned().unwrap_or_else(|| "stated by another source".into());
        cat.add(&stated.to_lowercase(), got, &how);
    }
    let obs = cat.n();
    Ok(json!({
        "compare": format!("stated {} against Stage 1 observed value on the same footprint", h.attrs),
        "no_map_building": unmatched,
        "unobserved": unobs,
        "coverage": share(obs, obs + unobs),
        "material": cat.out(),
    }))
}
