use sim::humans::{Thing, ThingKind, TownPlan};
use sim::map::{is_fruit_tree, AreaKind, MapData, PropKind, Vec2};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FoodKind {
    Bin,
    Dumpster,
    Tree,
    Garden,
    PetBowl,
    Takeaway,
}

impl FoodKind {
    pub fn stock(self) -> u32 {
        match self {
            FoodKind::Bin => 4,
            FoodKind::Dumpster => 8,
            FoodKind::Tree => 5,
            FoodKind::Garden => 4,
            FoodKind::PetBowl => 3,
            FoodKind::Takeaway => 4,
        }
    }
}

pub fn thing_food_kind(kind: ThingKind) -> Option<FoodKind> {
    match kind {
        ThingKind::TrashCan => Some(FoodKind::Bin),
        ThingKind::Dumpster | ThingKind::Compost => Some(FoodKind::Dumpster),
        ThingKind::RaisedBed | ThingKind::Pot => Some(FoodKind::Garden),
        ThingKind::PetBowl => Some(FoodKind::PetBowl),
        ThingKind::Bbq => Some(FoodKind::Takeaway),
        _ => None,
    }
}

pub fn is_open_bin(t: &Thing, open: bool, knocked: bool) -> bool {
    t.kind != ThingKind::TrashCan || open || knocked
}

pub fn initial_food(map: &MapData, plan: &TownPlan) -> Vec<(FoodKind, Vec2, f32, Option<u32>, Option<usize>)> {
    let mut out = Vec::new();
    for (i, t) in plan.things.iter().enumerate() {
        if let Some(kind) = thing_food_kind(t.kind) {
            out.push((kind, t.pos, t.radius_m + 0.5, Some(i as u32), None));
        }
    }
    for (i, p) in map.props.iter().enumerate() {
        if p.kind == PropKind::Tree && is_fruit_tree(map, i) {
            out.push((FoodKind::Tree, p.pos, 1.6, None, None));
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
