use super::FloorPlans;
use anyhow::{bail, Result};
use map::schema::Building;
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Side {
    Any,
    Front,
    Back,
}

#[derive(Clone, Debug)]
pub struct Want {
    pub kind: String,
    pub area: f64,
    pub side: Side,
    pub unit: Option<usize>,
    pub min_side: f64,
}

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Spec {
    pub kind: String,
    #[serde(default)]
    pub area: Option<f64>,
    #[serde(default)]
    pub share: Option<f64>,
    #[serde(default)]
    pub like: Option<String>,
    #[serde(default)]
    pub fill: bool,
    #[serde(default)]
    pub side: Option<String>,
}

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Layout {
    #[serde(default)]
    pub dwelling: Option<String>,
    #[serde(default)]
    pub ground: Vec<Spec>,
    #[serde(default)]
    pub upper: Vec<Spec>,
    #[serde(default)]
    pub row: Option<String>,
    #[serde(default)]
    pub ground_with_business: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Garage {
    pub kind: String,
    pub width: f64,
    pub depth: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    pub corridor_kind: String,
    pub depth_kind: String,
    pub door_side: f64,
    pub sliver_kind: String,
    pub wall: f64,
    pub max_depth_per_height: f64,
    pub rect_fill: f64,
    pub garage: Garage,
    pub floor: BTreeMap<String, String>,
    pub day: Vec<String>,
    pub night: Vec<String>,
    pub back: Vec<String>,
    pub front: Vec<String>,
    pub order: Vec<String>,
    pub layout_of_kind: BTreeMap<String, String>,
    pub layout_of_class: BTreeMap<String, String>,
    pub layout: BTreeMap<String, Layout>,
}

impl Def {
    pub fn load() -> Result<Def> {
        let d: Def = map::defs::load("fill/interior/rooms")?;
        for name in d.layout_of_kind.values().chain(d.layout_of_class.values()) {
            if !d.layout.contains_key(name) {
                bail!("defs/fill/interior/rooms.toml: no [layout.{name}]");
            }
        }
        if !d.layout.contains_key("rooms") {
            bail!("defs/fill/interior/rooms.toml: no [layout.rooms] (the layout of buildings no table names)");
        }
        Ok(d)
    }

    pub fn layout_of(&self, b: &Building) -> (&str, &Layout) {
        let name = self.layout_of_kind.get(&b.kind).or_else(|| self.layout_of_class.get(&b.class)).map_or("rooms", String::as_str);
        (name, &self.layout[name])
    }

    pub fn side_of(&self, kind: &str) -> Side {
        if self.front.iter().any(|k| k == kind) {
            Side::Front
        } else if self.back.iter().any(|k| k == kind) {
            Side::Back
        } else {
            Side::Any
        }
    }

    pub fn floor_of(&self, kind: &str) -> String {
        self.floor.get(kind).or(self.floor.get("default")).cloned().unwrap_or_default()
    }

    pub fn rank(&self, kind: &str) -> usize {
        self.order.iter().position(|k| k == kind).unwrap_or(self.order.len())
    }
}

pub fn min_side(fp: &FloorPlans, kind: &str) -> f64 {
    fp.room.get(kind).map_or(0.0, |r| r.short_p10)
}

fn side(s: &Option<String>) -> Side {
    match s.as_deref() {
        Some("front") => Side::Front,
        Some("back") => Side::Back,
        _ => Side::Any,
    }
}

pub fn of_specs(specs: &[Spec], floor: f64, fp: &FloorPlans, unit: Option<usize>) -> Result<Vec<Want>> {
    let target = |s: &Spec| -> Result<f64> {
        Ok(match (s.area, s.share) {
            (Some(a), _) => a,
            (None, Some(sh)) => sh * floor,
            (None, None) => fp.kind(s.like.as_deref().unwrap_or(&s.kind))?.area_p50,
        })
    };
    let mut out = vec![];
    let mut fixed = 0.0;
    for s in specs.iter().filter(|s| !s.fill) {
        let a = target(s)?;
        fixed += a;
        out.push(Want { kind: s.kind.clone(), area: a, side: side(&s.side), unit, min_side: min_side(fp, &s.kind) });
    }
    for s in specs.iter().filter(|s| s.fill) {
        let left = floor - fixed;
        let sized = s.area.is_some() || s.share.is_some() || s.like.is_some();
        let one = if sized { target(s)? } else { left };
        let n = if sized { (left / one).round().max(1.0) as usize } else { 1 };
        let each = if left > 0.0 { left / n as f64 } else { one };
        for _ in 0..n {
            out.push(Want { kind: s.kind.clone(), area: each, side: side(&s.side), unit, min_side: min_side(fp, &s.kind) });
        }
    }
    Ok(out)
}

pub fn dwelling(area: f64, fp: &FloorPlans, d: &Def, b: &Building, unit: usize) -> Result<Vec<Want>> {
    let dw = &fp.dwelling;
    let i = fp.band(area);
    let draw = |what: &str| super::draw(b, &format!("{what}.{unit}"));
    let mut kinds: Vec<&str> = vec!["living"];
    let bedrooms = (dw.bedrooms[i].round() as usize).saturating_sub((dw.living[i] < 0.5) as usize);
    kinds.extend(std::iter::repeat_n("bedroom", bedrooms));
    kinds.extend(std::iter::repeat_n("bathroom", (dw.bathrooms[i].round() as usize).max(1)));
    for (k, share) in [("kitchen", dw.kitchen[i]), ("store", dw.store[i]), ("dining", dw.dining[i])] {
        if draw(k) < share {
            kinds.push(k);
        }
    }
    kinds.iter().map(|k| Ok(Want { kind: k.to_string(), area: fp.kind(k)?.area_p50, side: d.side_of(k), unit: Some(unit), min_side: min_side(fp, k) })).collect()
}

pub fn house(cap: &[f64], fp: &FloorPlans, d: &Def, b: &Building) -> Result<Vec<Vec<Want>>> {
    let all = dwelling(cap.iter().sum(), fp, d, b, 0)?;
    let mut per: Vec<Vec<Want>> = vec![vec![]; cap.len()];
    let load = |v: &Vec<Want>| v.iter().map(|w| w.area).sum::<f64>();
    let (mut baths, mut beds): (Vec<Want>, Vec<Want>) = (vec![], vec![]);
    for w in all {
        if w.kind == "bathroom" {
            baths.push(w);
        } else if d.night.contains(&w.kind) && cap.len() > 1 {
            beds.push(w);
        } else {
            per[0].push(w);
        }
    }
    for w in beds {
        let free = |i: usize, per: &Vec<Vec<Want>>| cap[i] - load(&per[i]);
        let best = (1..cap.len()).max_by(|a, c| free(*a, &per).total_cmp(&free(*c, &per))).filter(|i| free(*i, &per) >= w.area || free(0, &per) < w.area).unwrap_or(0);
        per[best].push(w);
    }
    for i in 0..cap.len() {
        if per[i].is_empty() {
            let from = (0..cap.len()).filter(|j| per[*j].iter().filter(|w| d.night.contains(&w.kind)).count() >= 2).max_by(|a, c| load(&per[*a]).total_cmp(&load(&per[*c])));
            let w = match from {
                Some(j) => {
                    let k = per[j].iter().position(|w| d.night.contains(&w.kind)).unwrap_or_default();
                    per[j].remove(k)
                }
                None => Want { kind: "bedroom".into(), area: fp.kind("bedroom")?.area_p50, side: d.side_of("bedroom"), unit: Some(0), min_side: min_side(fp, "bedroom") },
            };
            per[i].push(w);
        }
    }
    let mut order: Vec<usize> = (0..cap.len()).filter(|i| per[*i].iter().any(|w| d.night.contains(&w.kind))).collect();
    order.sort_by_key(|i| std::cmp::Reverse(per[*i].iter().filter(|w| d.night.contains(&w.kind)).count()));
    if !order.contains(&0) {
        order.push(0);
    }
    for (k, w) in baths.into_iter().enumerate() {
        per[order[k % order.len()]].push(w);
    }
    Ok(per)
}
