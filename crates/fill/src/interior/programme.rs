//! What a level holds before it is cut: the building's layout (by its kind, else its class), and
//! for dwellings the rooms the floor-plan corpus gives a dwelling of that floor area (bedrooms,
//! bathrooms, kitchen, store, dining room by area band), spread over a house's storeys by zone.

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

/// a room the plan is asked for: its kind, target floor area (m2), side and dwelling
#[derive(Clone, Debug)]
pub struct Want {
    pub kind: String,
    pub area: f64,
    pub side: Side,
    pub unit: Option<usize>,
    /// its least side (m): the corpus's short side p10 for its kind (0 for kinds it lacks)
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

/// an integral garage where a mapped drive meets a house's wall
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Garage {
    pub kind: String,
    pub drive: Vec<String>,
    pub reach: f64,
    pub width: f64,
    pub depth: f64,
    /// the layout of a garage that stands apart: a lot holding one has no garage in its house
    pub detached: String,
}

/// defs/fill/interior/rooms.toml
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

    /// the floor finish of a kind of room
    pub fn floor_of(&self, kind: &str) -> String {
        self.floor.get(kind).or(self.floor.get("default")).cloned().unwrap_or_default()
    }

    /// where a kind stands in the order rooms are laid along a strip (unknown kinds last)
    pub fn rank(&self, kind: &str) -> usize {
        self.order.iter().position(|k| k == kind).unwrap_or(self.order.len())
    }
}

/// the least side of a kind of room: the corpus's short side p10 (0 for kinds it lacks)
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

/// the rooms a list of specs asks of a storey of `floor` m2: a `fill` room is repeated at its size
/// to fill what the others leave, or is one room for all of it when it has no size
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
        // repeated at its size when it has one, else one room for all that is left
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

/// the rooms of one dwelling of `area` m2 (its halls come from the plan, not from here): by the
/// corpus's band for that area. The corpus types an unnamed room as a bedroom, so where under half of
/// a band's dwellings have a living room, one of its bedrooms is taken as the living room.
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

/// a house: one dwelling over its storeys (floor areas `cap`, the entrance storey first). Day rooms
/// and stores on the entrance storey, bedrooms on the others as their floors hold them (spilling
/// down when they are full), a bathroom on every storey with a bedroom and then on the entrance
/// storey; a storey left with nothing takes a bedroom.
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
    // bedrooms to the storey with the most room left, the entrance storey last
    for w in beds {
        let free = |i: usize, per: &Vec<Vec<Want>>| cap[i] - load(&per[i]);
        let best = (1..cap.len()).max_by(|a, c| free(*a, &per).total_cmp(&free(*c, &per))).filter(|i| free(*i, &per) >= w.area || free(0, &per) < w.area).unwrap_or(0);
        per[best].push(w);
    }
    // a storey with nothing takes a bedroom from the fullest storey holding two, else a new one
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
    // bathrooms: storeys with bedrooms first (most bedrooms first), then the entrance storey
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
