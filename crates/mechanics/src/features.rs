use sim::humans::{Thing, ThingKind, TownPlan};
use sim::map::{is_fruit_tree, AreaKind, MapData, PropKind, Vec2, YardKind};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FoodKind {
    Bin,
    Dumpster,
    Tree,
    Garden,
    PetBowl,
    Takeaway,
    Feeder,
    Coop,
}

impl FoodKind {
    pub fn stock(self) -> u32 {
        match self {
            FoodKind::Bin => 4,
            FoodKind::Dumpster => 8,
            FoodKind::Tree => 5,
            FoodKind::Garden => 4,
            FoodKind::PetBowl => 3,
            FoodKind::Takeaway => 3,
            FoodKind::Feeder => 5,
            FoodKind::Coop => 4,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaterKind {
    BirdBath,
    PetBowl,
    Pond,
    Puddle,
    Pool,
    Stream,
    Fountain,
}

pub fn thing_food_kind(kind: ThingKind) -> Option<FoodKind> {
    match kind {
        k if k.is_bin() || k == ThingKind::StreetBin => Some(FoodKind::Bin),
        ThingKind::Dumpster | ThingKind::Compost | ThingKind::CompostTumbler | ThingKind::GreaseTrap => Some(FoodKind::Dumpster),
        k if k.is_plant_food() => Some(FoodKind::Garden),
        ThingKind::PetBowl => Some(FoodKind::PetBowl),
        ThingKind::Bbq => Some(FoodKind::Takeaway),
        ThingKind::BirdFeeder => Some(FoodKind::Feeder),
        ThingKind::ChickenCoop => Some(FoodKind::Coop),
        _ => None,
    }
}

pub fn is_open_bin(t: &Thing, open: bool, knocked: bool) -> bool {
    !t.kind.has_lid() || open || knocked
}

pub fn initial_food(map: &MapData, plan: &TownPlan) -> Vec<(FoodKind, Vec2, f32, Option<u32>, Option<usize>)> {
    let mut out = Vec::new();
    for (i, t) in plan.things.iter().enumerate() {
        if let Some(kind) = thing_food_kind(t.kind) {
            out.push((kind, t.pos, t.radius_m + 0.5, Some(i as u32), None));
        }
    }
    for (i, p) in map.props.iter().enumerate() {
        if p.kind == PropKind::Tree && (is_fruit_tree(map, i) || map.trees.iter().any(|t| t.prop as usize == i && t.nest)) {
            out.push((FoodKind::Tree, p.pos, 1.6, None, None));
        } else if matches!(p.kind.fixture(), Some(area::FixtureKind::PicnicTable | area::FixtureKind::BusStop)) {
            out.push((FoodKind::Takeaway, p.pos, 1.1, None, None));
        }
    }
    for y in &map.yard_objects {
        if y.kind == YardKind::Bramble && !y.outline.is_empty() {
            let c = area::geom::centroid(&y.outline);
            out.push((FoodKind::Garden, c, 1.5, None, None));
        }
    }
    for (i, a) in map.areas.iter().enumerate() {
        if matches!(a.kind, AreaKind::Planting | AreaKind::Shrubs) && !a.polygon.is_empty() {
            let c = area::geom::centroid(&a.polygon);
            out.push((FoodKind::Garden, c, 2.0, None, Some(i)));
        }
    }
    out
}

pub fn initial_water(map: &MapData, plan: &TownPlan) -> Vec<(WaterKind, Vec2, f32)> {
    let mut out = Vec::new();
    for t in &plan.things {
        match t.kind {
            ThingKind::BirdBath => out.push((WaterKind::BirdBath, t.pos, t.radius_m + 0.55)),
            ThingKind::PetBowl => out.push((WaterKind::PetBowl, t.pos, t.radius_m + 0.45)),
            _ => {}
        }
    }
    for y in &map.yard_objects {
        if y.outline.len() < 3 {
            continue;
        }
        let c = area::geom::centroid(&y.outline);
        let r = y.outline.iter().map(|p| p.dist(c)).fold(0.5f32, f32::max);
        match y.kind {
            YardKind::Pond => out.push((WaterKind::Pond, c, r + 0.6)),
            YardKind::Puddle => out.push((WaterKind::Puddle, c, r + 0.5)),
            YardKind::Pool => {
                for &pt in y.outline.iter().step_by((y.outline.len() / 4).max(1)) {
                    out.push((WaterKind::Pool, pt, 1.0));
                }
            }
            _ => {}
        }
    }
    for p in &map.props {
        if matches!(p.kind.fixture(), Some(area::FixtureKind::Fountain | area::FixtureKind::DrinkingFountain)) {
            out.push((WaterKind::Fountain, p.pos, 1.4));
        }
    }
    for a in &map.areas {
        if a.polygon.len() < 3 {
            continue;
        }
        match a.kind {
            AreaKind::Water => {
                for seg in a.polygon.windows(2) {
                    let len = seg[0].dist(seg[1]);
                    let k = (len / 6.0).ceil().clamp(1.0, 8.0) as usize;
                    for i in 0..k {
                        out.push((WaterKind::Stream, seg[0].lerp(seg[1], i as f32 / k as f32), 1.2));
                    }
                }
            }
            AreaKind::Wetland => {
                out.push((WaterKind::Stream, area::geom::centroid(&a.polygon), 2.5));
            }
            _ => {}
        }
    }
    out
}
