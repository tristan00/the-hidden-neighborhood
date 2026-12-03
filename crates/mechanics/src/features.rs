use area::geom::{centroid, dist_to_boundary, dist_to_polygon, nearest_on_polyline};
use crate::dens::{SiteKey, SiteKind};
use crate::ops::Target;
use crate::survival::{FoodKind, WaterKind};
use sim::humans::{HumansState, ThingKind, TownPlan};
use sim::map::{nearest_on_boundary, AreaKind, BuildingKind, FixtureKind, MapData, PropKind, Vec2, Way, YardKind};
use sim::species::{DietItem, Shelter};

pub fn prop_is_bin(kind: PropKind) -> bool {
    matches!(kind, PropKind::Bin | PropKind::Fixture(FixtureKind::WasteBin | FixtureKind::Recycling))
}

pub fn prop_is_bench(kind: PropKind) -> bool {
    matches!(kind, PropKind::Bench | PropKind::Fixture(FixtureKind::Bench | FixtureKind::PicnicTable))
}

pub fn thing_is_bin(kind: ThingKind) -> bool {
    matches!(kind, ThingKind::TrashCan | ThingKind::Dumpster)
}

pub fn bin_positions<'a>(map: &'a MapData, plan: &'a TownPlan) -> impl Iterator<Item = Vec2> + 'a {
    map.props
        .iter()
        .filter(|p| prop_is_bin(p.kind) || p.kind == PropKind::Dumpster)
        .map(|p| p.pos)
        .chain(plan.things.iter().filter(|t| thing_is_bin(t.kind)).map(|t| t.pos))
}

pub fn prop_food(kind: PropKind) -> Option<(FoodKind, f32)> {
    Some(match kind {
        k if prop_is_bin(k) => (FoodKind::Bin, 0.5),
        PropKind::Dumpster => (FoodKind::Dumpster, 1.0),
        PropKind::Compost => (FoodKind::Garden, 0.8),
        PropKind::Tree => (FoodKind::Tree, 1.0),
        k if prop_is_bench(k) => (FoodKind::Takeaway, 0.5),
        _ => return None,
    })
}

pub fn prop_water(kind: PropKind) -> Option<(WaterKind, f32)> {
    Some(match kind {
        PropKind::Drain => (WaterKind::Drain, 0.5),
        PropKind::Fixture(FixtureKind::DrinkingFountain | FixtureKind::Fountain) => (WaterKind::Pond, 0.8),
        _ => return None,
    })
}

pub fn thing_food_kind(kind: ThingKind) -> Option<FoodKind> {
    Some(match kind {
        ThingKind::TrashCan => FoodKind::Bin,
        ThingKind::Dumpster => FoodKind::Dumpster,
        ThingKind::Compost | ThingKind::RaisedBed | ThingKind::Pot => FoodKind::Garden,
        ThingKind::PetBowl => FoodKind::PetBowl,
        ThingKind::Bbq => FoodKind::Takeaway,
        _ => return None,
    })
}

pub fn thing_source_food(kind: ThingKind) -> Option<(FoodKind, f32)> {
    Some(match kind {
        ThingKind::TrashCan => (FoodKind::Bin, 0.5),
        ThingKind::Dumpster => (FoodKind::Dumpster, 1.0),
        ThingKind::Compost | ThingKind::RaisedBed => (FoodKind::Garden, 0.8),
        ThingKind::PetBowl => (FoodKind::PetBowl, 0.8),
        _ => return None,
    })
}

pub fn area_food(kind: AreaKind) -> bool {
    matches!(kind, AreaKind::Yard | AreaKind::Wetland | AreaKind::Park | AreaKind::Wood | AreaKind::Field | AreaKind::Shrubs)
}

pub fn area_water(kind: AreaKind) -> bool {
    matches!(kind, AreaKind::Water | AreaKind::Wetland)
}

pub fn yard_food(kind: YardKind) -> bool {
    matches!(kind, YardKind::GardenBed | YardKind::RaisedBed | YardKind::Greenhouse | YardKind::Shrub)
}

pub fn yard_water(kind: YardKind) -> bool {
    matches!(kind, YardKind::Pool | YardKind::HotTub)
}

pub fn building_shelters(kind: BuildingKind) -> &'static [Shelter] {
    match kind {
        BuildingKind::Shed | BuildingKind::Greenhouse => &[Shelter::UnderShed],
        BuildingKind::Garage => &[Shelter::Garage, Shelter::Vehicle],
        BuildingKind::House | BuildingKind::Terrace => &[Shelter::UnderDeck, Shelter::Attic, Shelter::RoofVoid, Shelter::Chimney, Shelter::WallCavity, Shelter::Rooftop, Shelter::BuildingLedge],
        BuildingKind::Apartments | BuildingKind::Shop | BuildingKind::School | BuildingKind::Restaurant | BuildingKind::Other => &[Shelter::Rooftop, Shelter::BuildingLedge, Shelter::WallCavity, Shelter::RoofVoid],
    }
}

pub fn prop_shelters(kind: PropKind) -> &'static [Shelter] {
    match kind {
        PropKind::Drain => &[Shelter::Drain, Shelter::Culvert],
        PropKind::Tree => &[Shelter::HollowTree, Shelter::Drey, Shelter::Treetop],
        PropKind::Compost => &[Shelter::Compost],
        PropKind::Deck => &[Shelter::UnderDeck],
        PropKind::Hedge => &[Shelter::Hedge],
        PropKind::Fixture(FixtureKind::Shelter | FixtureKind::Toilets | FixtureKind::PlayEquipment) => &[Shelter::UnderShed, Shelter::UnderDeck],
        PropKind::Fixture(FixtureKind::UtilityPole | FixtureKind::Mast | FixtureKind::Flagpole) => &[Shelter::Treetop],
        _ => &[],
    }
}

pub fn yard_shelters(kind: YardKind) -> &'static [Shelter] {
    match kind {
        YardKind::Deck | YardKind::Porch => &[Shelter::UnderDeck],
        YardKind::Canopy => &[Shelter::UnderDeck, Shelter::BuildingLedge],
        YardKind::Woodpile | YardKind::Greenhouse => &[Shelter::UnderShed, Shelter::Burrow],
        YardKind::Shrub => &[Shelter::Hedge],
        YardKind::Car => &[Shelter::Vehicle],
        _ => &[],
    }
}

pub fn area_shelters(kind: AreaKind) -> &'static [Shelter] {
    match kind {
        AreaKind::Yard => &[Shelter::Hedge, Shelter::Compost],
        AreaKind::Park | AreaKind::Field | AreaKind::Wood | AreaKind::Wetland => &[Shelter::Burrow, Shelter::Hedge],
        AreaKind::Planting | AreaKind::Shrubs => &[Shelter::Hedge, Shelter::Burrow],
        _ => &[],
    }
}

pub fn bridges(map: &MapData) -> impl Iterator<Item = &Way> {
    map.roads.iter().chain(&map.alleys).chain(&map.paths).chain(&map.railways).filter(|w| w.is_bridge() && w.points.len() >= 2)
}

#[derive(Clone, Copy)]
pub enum SiteGeom<'a> {
    Point(Vec2),
    Boundary(&'a [Vec2]),
    Polygon(&'a [Vec2]),
    Line(&'a [Vec2], f32),
}

impl SiteGeom<'_> {
    pub fn within(self, p: Vec2, reach: f32) -> bool {
        match self {
            SiteGeom::Point(q) => q.dist(p) <= reach + 0.5,
            SiteGeom::Boundary(poly) => dist_to_boundary(poly, p) <= reach,
            SiteGeom::Polygon(poly) => dist_to_polygon(p, poly) <= reach,
            SiteGeom::Line(pts, half_w) => nearest_on_polyline(pts, p).1 <= reach + half_w,
        }
    }

    pub fn mouth(self, p: Vec2) -> Vec2 {
        match self {
            SiteGeom::Point(q) => q,
            SiteGeom::Boundary(poly) | SiteGeom::Polygon(poly) => nearest_on_boundary(poly, p).0,
            SiteGeom::Line(pts, _) => nearest_on_polyline(pts, p).2,
        }
    }

    pub fn center(self) -> Vec2 {
        match self {
            SiteGeom::Point(q) => q,
            SiteGeom::Boundary(pts) | SiteGeom::Polygon(pts) | SiteGeom::Line(pts, _) => centroid(pts),
        }
    }
}

pub fn for_each_shelter_site(map: &MapData, mut f: impl FnMut(SiteKey, &'static [Shelter], SiteGeom<'_>) -> bool) {
    for (i, b) in map.buildings.iter().enumerate() {
        let c = building_shelters(b.kind);
        if !b.footprint.is_empty() && !c.is_empty() && !f(SiteKey { kind: SiteKind::Building, index: i as u32 }, c, SiteGeom::Boundary(&b.footprint)) {
            return;
        }
    }
    for (i, p) in map.props.iter().enumerate() {
        let c = prop_shelters(p.kind);
        if !c.is_empty() && !f(SiteKey { kind: SiteKind::Prop, index: i as u32 }, c, SiteGeom::Point(p.pos)) {
            return;
        }
    }
    for (i, y) in map.yard_objects.iter().enumerate() {
        let c = yard_shelters(y.kind);
        if !y.outline.is_empty() && !c.is_empty() && !f(SiteKey { kind: SiteKind::Yard, index: i as u32 }, c, SiteGeom::Polygon(&y.outline)) {
            return;
        }
    }
    for (i, a) in map.areas.iter().enumerate() {
        let c = area_shelters(a.kind);
        if !a.polygon.is_empty() && !c.is_empty() && !f(SiteKey { kind: SiteKind::Area, index: i as u32 }, c, SiteGeom::Polygon(&a.polygon)) {
            return;
        }
    }
    for (i, w) in bridges(map).enumerate() {
        if !f(SiteKey { kind: SiteKind::Way, index: i as u32 }, &[Shelter::Bridge], SiteGeom::Line(&w.points, w.width * 0.5)) {
            return;
        }
    }
}

pub fn shelter_site(map: &MapData, key: SiteKey) -> Option<(&'static [Shelter], SiteGeom<'_>)> {
    let i = key.index as usize;
    match key.kind {
        SiteKind::Building => map.buildings.get(i).filter(|b| !b.footprint.is_empty()).map(|b| (building_shelters(b.kind), SiteGeom::Boundary(&b.footprint))),
        SiteKind::Prop => map.props.get(i).map(|p| (prop_shelters(p.kind), SiteGeom::Point(p.pos))),
        SiteKind::Yard => map.yard_objects.get(i).filter(|y| !y.outline.is_empty()).map(|y| (yard_shelters(y.kind), SiteGeom::Polygon(&y.outline))),
        SiteKind::Area => map.areas.get(i).filter(|a| !a.polygon.is_empty()).map(|a| (area_shelters(a.kind), SiteGeom::Polygon(&a.polygon))),
        SiteKind::Way => bridges(map).nth(i).map(|w| (&[Shelter::Bridge][..], SiteGeom::Line(&w.points, w.width * 0.5))),
    }
}

pub fn shelter_points(map: &MapData, s: Shelter) -> Vec<Vec2> {
    let mut v = Vec::new();
    for_each_shelter_site(map, |_, cands, geom| {
        if cands.contains(&s) {
            match geom {
                SiteGeom::Point(p) => v.push(p),
                SiteGeom::Boundary(pts) | SiteGeom::Polygon(pts) | SiteGeom::Line(pts, _) => v.extend_from_slice(pts),
            }
        }
        true
    });
    if v.is_empty() && matches!(s, Shelter::Bridge | Shelter::Vehicle) {
        v.extend(map.alleys.iter().chain(&map.roads).flat_map(|w| w.points.iter().copied()));
    }
    v
}

pub fn prop_matches_practice(prop: PropKind, target: PropKind) -> bool {
    prop == target || target == PropKind::Bin && prop_is_bin(prop) || target == PropKind::Bench && prop_is_bench(prop)
}

pub fn thing_matches_practice(thing: ThingKind, target: PropKind) -> bool {
    match target {
        PropKind::Bin => thing_is_bin(thing),
        PropKind::Compost => thing == ThingKind::Compost,
        _ => false,
    }
}

pub fn target_spots(target: Target, map: &MapData, humans: &HumansState) -> Vec<Vec2> {
    let things = humans.plan.things.iter().filter(|t| target == Target::Thing(t.kind)).map(|t| t.pos);
    let props = map
        .props
        .iter()
        .filter(|p| match target {
            Target::Bench => prop_is_bench(p.kind),
            Target::Thing(ThingKind::TrashCan) => prop_is_bin(p.kind),
            Target::Thing(ThingKind::Compost) => p.kind == PropKind::Compost,
            Target::Thing(ThingKind::Dumpster) => p.kind == PropKind::Dumpster,
            _ => false,
        })
        .map(|p| p.pos);
    let decks = map
        .yard_objects
        .iter()
        .filter(|y| target == Target::Deck && matches!(y.kind, YardKind::Deck | YardKind::Canopy) && !y.outline.is_empty())
        .map(|y| centroid(&y.outline));
    things.chain(props).chain(decks).collect()
}

const SCRAPS: &[DietItem] = &[DietItem::Scraps];
const COMPOST: &[DietItem] = &[DietItem::Scraps, DietItem::Invertebrates, DietItem::Fruit];
const TREE: &[DietItem] = &[DietItem::Fruit, DietItem::Seeds, DietItem::Eggs, DietItem::Invertebrates];
const HEDGE: &[DietItem] = &[DietItem::Invertebrates, DietItem::Fruit, DietItem::Seeds];
const PARK: &[DietItem] = &[DietItem::Invertebrates, DietItem::Vegetation, DietItem::Seeds, DietItem::Grain, DietItem::SmallVertebrates];
const YARD: &[DietItem] = &[DietItem::Invertebrates, DietItem::Vegetation, DietItem::Fruit, DietItem::SmallVertebrates, DietItem::Seeds];
const SHORE: &[DietItem] = &[DietItem::Fish, DietItem::Invertebrates];
const PORCH: &[DietItem] = &[DietItem::PetFood];
const ROAD: &[DietItem] = &[DietItem::Carrion];

pub fn forage_spots(map: &MapData, humans: &HumansState) -> Vec<(Vec2, &'static [DietItem])> {
    let mut v = Vec::new();
    let mut add = |p: Vec2, items: &'static [DietItem]| v.push((p, items));
    for p in &map.props {
        match p.kind {
            k if prop_is_bin(k) || prop_is_bench(k) || k == PropKind::Dumpster => add(p.pos, SCRAPS),
            PropKind::Compost => add(p.pos, COMPOST),
            PropKind::Tree => add(p.pos, TREE),
            PropKind::Hedge => add(p.pos, HEDGE),
            _ => {}
        }
    }
    for t in &humans.plan.things {
        match t.kind {
            k if thing_is_bin(k) => add(t.pos, SCRAPS),
            ThingKind::Compost => add(t.pos, COMPOST),
            ThingKind::RaisedBed => add(t.pos, YARD),
            ThingKind::PetBowl => add(t.pos, PORCH),
            _ => {}
        }
    }
    for a in map.areas.iter().filter(|a| !a.polygon.is_empty()) {
        match a.kind {
            AreaKind::Park | AreaKind::Field | AreaKind::Wood | AreaKind::Wetland => add(centroid(&a.polygon), PARK),
            AreaKind::Shrubs => add(centroid(&a.polygon), HEDGE),
            AreaKind::Yard => add(centroid(&a.polygon), YARD),
            AreaKind::Water => a.polygon.iter().for_each(|p| add(*p, SHORE)),
            _ => {}
        }
    }
    for b in &map.buildings {
        if let Some(&p) = b.footprint.first() {
            match b.kind {
                BuildingKind::House | BuildingKind::Terrace => add(p, PORCH),
                BuildingKind::Shop | BuildingKind::Restaurant => add(p, SCRAPS),
                _ => {}
            }
        }
    }
    for y in map.yard_objects.iter().filter(|y| !y.outline.is_empty()) {
        match y.kind {
            YardKind::GardenBed | YardKind::RaisedBed | YardKind::Greenhouse => add(centroid(&y.outline), YARD),
            YardKind::Shrub => add(centroid(&y.outline), HEDGE),
            _ => {}
        }
    }
    for w in &map.alleys {
        if let Some(&p) = w.points.get(w.points.len() / 2) {
            add(p, SCRAPS);
        }
    }
    for w in &map.roads {
        if let Some(&p) = w.points.get(w.points.len() / 2) {
            add(p, ROAD);
        }
    }
    v
}
