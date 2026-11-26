//! A described place -> the game map's real parts: every building, street, ground area, lot, yard feature, barrier,
//! tree and business the area holds, in the game's terms. Where the area says a value is not known, the place's
//! usual one is used ([`crate::priors`]). Nothing is generated here beyond those values; [`crate::gamify_area`]
//! fills the rest.

use crate::priors;
use area::{Area, BarrierKind, BarrierMaterial, FeatureKind, GroundKind, RoofMaterial, StreetKind};
use sim::map::{
    dist_seg, Area as MapArea, AreaKind, Building, BuildingKind, Fence, FenceMaterial, Hours, Lot, MapData, Prop, PropKind, Roof, RoofShape, Source, Store,
    StoreCategory, Vec2, WalkSides, WallKind, Way, YardKind, YardObject,
};

fn v(p: area::Vec2) -> Vec2 {
    Vec2::new(p.x, p.y)
}

fn ring(ps: &[area::Vec2]) -> Vec<Vec2> {
    ps.iter().map(|&p| v(p)).collect()
}

/// What the area measured along each lot's lines, for the fill: lot `i` of the map is property `i` of the area.
pub struct Evidence {
    pub sides: Vec<Vec<area::Side>>,
    /// A point cloud or surface model covered the place.
    pub elevation: bool,
    /// The cloud was dense enough that a line with nothing on it has nothing.
    pub dense: bool,
    /// Lots from a parcel register come first: how many.
    pub surveyed_lots: usize,
}

impl Evidence {
    /// The sides of lot `lot` running along segment a-b, each as (overlap start, end, side).
    fn along(&self, lot: usize, a: Vec2, b: Vec2) -> Vec<(Vec2, Vec2, &area::Side)> {
        let len = (b.x - a.x).hypot(b.y - a.y);
        if len < 1e-3 {
            return Vec::new();
        }
        let t_of = |p: Vec2| ((p.x - a.x) * (b.x - a.x) + (p.y - a.y) * (b.y - a.y)) / (len * len);
        let at = |t: f32| Vec2::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t);
        let mut out = Vec::new();
        for s in self.sides.get(lot).into_iter().flatten() {
            for w in s.line.windows(2) {
                let (p, q) = (v(w[0]), v(w[1]));
                if dist_seg(p, a, b) > 0.1 || dist_seg(q, a, b) > 0.1 {
                    continue;
                }
                let (tp, tq) = (t_of(p).clamp(0.0, 1.0), t_of(q).clamp(0.0, 1.0));
                let (t0, t1) = (tp.min(tq), tp.max(tq));
                if (t1 - t0) * len > 0.05 {
                    out.push((at(t0), at(t1), s));
                }
            }
        }
        out
    }

    /// The stretches of a-b where something stands: (start, end, height, hedge).
    pub fn runs(&self, lot: usize, a: Vec2, b: Vec2) -> Vec<(Vec2, Vec2, f32, bool)> {
        self.along(lot, a, b).into_iter().filter_map(|(p, q, s)| s.barrier.map(|x| (p, q, x.height_m, x.kind == BarrierKind::Hedge))).collect()
    }

    /// What stands along most of a-b: (height, hedge), `None` where nothing was seen.
    pub fn seen(&self, lot: usize, a: Vec2, b: Vec2) -> Option<(f32, bool)> {
        let parts = self.along(lot, a, b);
        let total: f32 = parts.iter().map(|(p, q, _)| (q.x - p.x).hypot(q.y - p.y)).sum();
        let with = parts.iter().filter(|(_, _, s)| s.barrier.is_some());
        let covered: f32 = with.clone().map(|(p, q, _)| (q.x - p.x).hypot(q.y - p.y)).sum();
        if total <= 0.0 || covered < 0.5 * total {
            return None;
        }
        let best = with.max_by(|x, y| (x.1.x - x.0.x).hypot(x.1.y - x.0.y).total_cmp(&(y.1.x - y.0.x).hypot(y.1.y - y.0.y)))?;
        best.2.barrier.map(|x| (x.height_m, x.kind == BarrierKind::Hedge))
    }

    /// Share of a-b under tree cover in the photo (0 where no photo).
    pub fn canopy(&self, lot: usize, a: Vec2, b: Vec2) -> f32 {
        let parts = self.along(lot, a, b);
        let (mut w, mut c) = (0.0, 0.0);
        for (p, q, s) in &parts {
            let l = (q.x - p.x).hypot(q.y - p.y);
            w += l;
            c += l * s.canopy.unwrap_or(0.0);
        }
        if w > 0.0 { c / w } else { 0.0 }
    }
}

/// The map's real parts, the evidence for the fill, and the measured crowns (position, radius, height; 0 = not
/// measured) for the tree records.
pub struct Imported {
    pub map: MapData,
    pub evidence: Evidence,
    pub crowns: Vec<(Vec2, f32, f32)>,
}

pub fn import(a: &Area, walled: bool) -> Imported {
    let (lat, lon) = (a.place.lat, a.place.lon);
    let size = a.place.size_m;
    let mut m = MapData {
        name: format!("area_{lat:.5}_{lon:.5}"),
        width: size,
        height: size,
        spawn: Vec2::new(size / 2.0, size / 2.0),
        buildings: Vec::new(),
        roads: Vec::new(),
        paths: Vec::new(),
        alleys: Vec::new(),
        railways: Vec::new(),
        region: a.place.region.clone(),
        attribution: a.place.attribution.clone(),
        areas: Vec::new(),
        fences: Vec::new(),
        props: Vec::new(),
        openings: Vec::new(),
        drainpipes: Vec::new(),
        trees: Vec::new(),
        roof_links: Vec::new(),
        lots: Vec::new(),
        yard_objects: Vec::new(),
        interiors: Vec::new(),
        stores: Vec::new(),
        sign_names: Vec::new(),
        prop_facing: Vec::new(),
        crossings: Vec::new(),
        index: Default::default(),
    };
    for s in &a.streets {
        let mut w = Way::new(ring(&s.line), s.width_m);
        if matches!(s.kind, StreetKind::Road | StreetKind::Service | StreetKind::Alley) {
            w.verge_m = s.verge_m.unwrap_or(0.0);
            if let Some(walk) = s.sidewalk_m {
                w.walk_m = walk;
            }
            w.walk_sides = match s.sidewalk_sides {
                area::Sides::Both => WalkSides::Both,
                area::Sides::Left => WalkSides::Left,
                area::Sides::Right => WalkSides::Right,
            };
        }
        w.service = s.kind == StreetKind::Service;
        w.lit = s.lit == Some(true);
        w.unlit = s.lit == Some(false);
        w.unpaved = !s.paved;
        w.deck_m = s.deck_m;
        w.name = s.name.clone();
        match s.kind {
            StreetKind::Road | StreetKind::Service => m.roads.push(w),
            StreetKind::Alley => m.alleys.push(w),
            StreetKind::Path => m.paths.push(w),
            StreetKind::Rail => m.railways.push(w),
        }
    }
    for g in &a.ground {
        let kind = match g.kind {
            GroundKind::Park => AreaKind::Park,
            GroundKind::Water => AreaKind::Water,
            GroundKind::Field => AreaKind::Field,
            GroundKind::Wood => AreaKind::Wood,
            GroundKind::Paved => AreaKind::Paved,
            GroundKind::Garden => AreaKind::Yard,
        };
        m.areas.push(MapArea { kind, polygon: ring(&g.outline) });
    }
    // Surveyed lots first (the gamifier tells them apart by position), each property's order kept otherwise.
    let mut order: Vec<usize> = (0..a.properties.len()).collect();
    order.sort_by_key(|&i| !a.properties[i].lot.surveyed);
    let mut ids: Vec<(String, u32)> = Vec::new();
    let mut crowns = Vec::new();
    let mut sides = Vec::new();
    let add_building = |m: &mut MapData, ids: &mut Vec<(String, u32)>, b: &area::Building| {
        ids.push((b.id.clone(), m.buildings.len() as u32));
        m.buildings.push(building(b, lat, lon));
    };
    for &i in &order {
        let p = &a.properties[i];
        for b in &p.buildings {
            add_building(&mut m, &mut ids, b);
        }
        let main = p.buildings.iter().find(|b| !b.kind.is_outbuilding());
        m.lots.push(Lot {
            outline: ring(&p.lot.boundary),
            storeys: main.and_then(|b| b.storeys).unwrap_or(0.0),
            year_built: main.and_then(|b| b.year_built).unwrap_or(0),
            residential: p.lot.residential,
        });
        sides.push(p.lot.sides.clone());
        for f in &p.yard.features {
            feature(&mut m, f);
        }
        for b in &p.yard.barriers {
            barrier(&mut m, b, walled);
        }
        for t in &p.yard.trees {
            tree(&mut m, &mut crowns, t);
        }
    }
    for b in &a.buildings {
        add_building(&mut m, &mut ids, b);
    }
    for b in &a.barriers {
        barrier(&mut m, b, walled);
    }
    for t in &a.trees {
        tree(&mut m, &mut crowns, t);
    }
    for s in &a.businesses {
        let Some(&(_, bi)) = ids.iter().find(|(id, _)| *id == s.building) else { continue };
        let category = category(s.category);
        m.stores.push(Store {
            building: bi,
            name: s.name.clone(),
            brand: s.brand.clone(),
            brand_wikidata: s.brand_wikidata.clone(),
            category,
            hours: s.hours.map_or_else(|| category.default_hours(), |h| Hours { days: h.map(|[o, c]| (o, c)) }),
            hours_known: s.hours.is_some(),
            source: Source::Places,
        });
    }
    m.stores.sort_by(|x, y| x.building.cmp(&y.building).then(x.name.cmp(&y.name)));
    let surveyed_lots = a.properties.iter().filter(|p| p.lot.surveyed).count();
    let evidence = Evidence { sides, elevation: a.known.elevation.is_some(), dense: a.known.barriers_seen(), surveyed_lots };
    Imported { map: m, evidence, crowns }
}

fn building(b: &area::Building, lat: f64, lon: f64) -> Building {
    let kind = match b.kind {
        area::BuildingKind::House => BuildingKind::House,
        area::BuildingKind::Terrace => BuildingKind::Terrace,
        area::BuildingKind::Apartments => BuildingKind::Apartments,
        area::BuildingKind::Shop => BuildingKind::Shop,
        area::BuildingKind::School => BuildingKind::School,
        area::BuildingKind::Restaurant => BuildingKind::Restaurant,
        area::BuildingKind::Shed => BuildingKind::Shed,
        area::BuildingKind::Garage => BuildingKind::Garage,
        area::BuildingKind::Other => BuildingKind::Other,
    };
    let c = area::geom::centroid(&b.footprint);
    let height = b.eaves_m.unwrap_or_else(|| priors::height(kind, b.storeys));
    let wall = match b.wall {
        Some(area::Wall::Brick) => WallKind::Brick,
        Some(area::Wall::Stone) => WallKind::Stone,
        Some(area::Wall::Concrete) => WallKind::Concrete,
        Some(area::Wall::Glass) => WallKind::Glass,
        Some(area::Wall::Metal) => WallKind::Metal,
        Some(area::Wall::Wood) => WallKind::Wood,
        Some(area::Wall::Plaster) => WallKind::Plaster,
        None => priors::wall(kind, lat, lon, c.x, c.y),
    };
    let shape = match b.roof.shape {
        None => RoofShape::Auto,
        Some(area::RoofShape::Flat) => RoofShape::Flat,
        Some(area::RoofShape::Gable) => RoofShape::Gabled,
        Some(area::RoofShape::Shed) => RoofShape::Skillion,
        Some(area::RoofShape::Hip | area::RoofShape::HalfHip | area::RoofShape::Mansard | area::RoofShape::Pyramid | area::RoofShape::Complex) => RoofShape::Hipped,
    };
    let rise_m = match (b.eaves_m, b.ridge_m) {
        (Some(e), Some(r)) if shape != RoofShape::Flat => (r - e).max(0.0),
        _ => 0.0,
    };
    let ridge_dir = b.roof.ridge_bearing_deg.map_or(Vec2::new(0.0, 0.0), |d| Vec2::new(d.to_radians().sin(), d.to_radians().cos()));
    let (clay_tile, metal) = match b.roof.material {
        Some(RoofMaterial::ClayTile) => (true, false),
        Some(RoofMaterial::Metal) => (false, true),
        Some(RoofMaterial::Other) => (false, false),
        None => (shape != RoofShape::Flat && priors::clay_tile(wall, lat, lon, c.x, c.y), false),
    };
    let source = if shape == RoofShape::Auto { Source::Generated } else { Source::Lidar };
    Building {
        kind,
        footprint: ring(&b.footprint),
        height,
        wall,
        roof: Roof { shape, rise_m, ridge_dir, source, clay_tile, metal },
        storeys: b.storeys.map_or(0, |s| s.round().clamp(1.0, 60.0) as u8),
    }
}

fn feature(m: &mut MapData, f: &area::Feature) {
    let kind = match f.kind {
        FeatureKind::Pool => YardKind::Pool,
        FeatureKind::HotTub => YardKind::HotTub,
        FeatureKind::Patio => YardKind::Patio,
        FeatureKind::Driveway => YardKind::Driveway,
        FeatureKind::Deck => YardKind::Deck,
        FeatureKind::RaisedBed => YardKind::RaisedBed,
        FeatureKind::GardenBed => YardKind::GardenBed,
        FeatureKind::Trampoline => YardKind::Trampoline,
        FeatureKind::PlaySet => YardKind::PlaySet,
        FeatureKind::Woodpile => YardKind::Woodpile,
        FeatureKind::Car => YardKind::Car,
        FeatureKind::Porch => YardKind::Porch,
        FeatureKind::Greenhouse => YardKind::Greenhouse,
        FeatureKind::Shrub => YardKind::Shrub,
    };
    // A pool's water is what blocks walking and holds drinkable water; the yard object is its look.
    if matches!(kind, YardKind::Pool | YardKind::HotTub) {
        m.areas.push(MapArea { kind: AreaKind::Water, polygon: ring(&f.outline) });
    }
    m.yard_objects.push(YardObject { kind, outline: ring(&f.outline), height_m: f.height_m.unwrap_or(kind.default_height_m()), source: Source::Aerial });
}

fn barrier(m: &mut MapData, b: &area::Barrier, walled: bool) {
    let line = ring(&b.line);
    let mid = line[line.len() / 2];
    let front = m.roads.iter().any(|w| sim::map::dist_to_way(mid, w) < w.width * 0.5 + w.verge_m + w.walk_m + 7.0);
    let material = match (b.kind, b.material) {
        (BarrierKind::Hedge, _) => FenceMaterial::Hedge,
        (_, Some(BarrierMaterial::Wood)) => FenceMaterial::Wood,
        (_, Some(BarrierMaterial::Metal)) => FenceMaterial::Metal,
        (_, Some(BarrierMaterial::ChainLink)) => FenceMaterial::ChainLink,
        (_, Some(BarrierMaterial::Brick)) => FenceMaterial::Brick,
        (_, Some(BarrierMaterial::Stone)) => FenceMaterial::Stone,
        (BarrierKind::Wall, None) => if walled { FenceMaterial::Stone } else { FenceMaterial::Brick },
        (BarrierKind::Fence, None) => priors::fence_material(&m.region, b.height_m.unwrap_or(1.5), front, walled),
    };
    let h = b.height_m.unwrap_or(priors::barrier_height(material));
    let mut f = Fence::of(line.clone(), if material == FenceMaterial::Hedge { h.max(1.0) } else { h }, material);
    f.source = Source::Lidar;
    if material == FenceMaterial::Hedge {
        f.top_width_cm = 0.0;
        hedge_markers(m, &line);
    }
    m.fences.push(f);
}

/// A hedge is drawn from its fence record and its section markers, one every 1.8 m or so.
pub fn hedge_markers(m: &mut MapData, line: &[Vec2]) {
    for w in line.windows(2) {
        let (a, b) = (w[0], w[1]);
        let n = ((b.x - a.x).hypot(b.y - a.y) / 1.8).ceil().max(1.0) as usize;
        for k in 0..n {
            let t = (k as f32 + 0.5) / n as f32;
            m.props.push(Prop { kind: PropKind::Hedge, pos: Vec2::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t) });
        }
    }
}

fn tree(m: &mut MapData, crowns: &mut Vec<(Vec2, f32, f32)>, t: &area::Tree) {
    m.props.push(Prop { kind: PropKind::Tree, pos: v(t.position) });
    crowns.push((v(t.position), t.crown_radius_m.unwrap_or(0.0), t.height_m.unwrap_or(0.0)));
}

fn category(c: area::Category) -> StoreCategory {
    use area::Category as C;
    match c {
        C::Supermarket => StoreCategory::Supermarket,
        C::Convenience => StoreCategory::Convenience,
        C::FastFood => StoreCategory::FastFood,
        C::Restaurant => StoreCategory::Restaurant,
        C::Cafe => StoreCategory::Cafe,
        C::Bakery => StoreCategory::Bakery,
        C::IceCream => StoreCategory::IceCream,
        C::Bar => StoreCategory::Bar,
        C::Alcohol => StoreCategory::Alcohol,
        C::Pharmacy => StoreCategory::Pharmacy,
        C::Hardware => StoreCategory::Hardware,
        C::PetStore => StoreCategory::PetStore,
        C::Clothing => StoreCategory::Clothing,
        C::Department => StoreCategory::Department,
        C::Electronics => StoreCategory::Electronics,
        C::Furniture => StoreCategory::Furniture,
        C::Books => StoreCategory::Books,
        C::Sports => StoreCategory::Sports,
        C::Bank => StoreCategory::Bank,
        C::Fuel => StoreCategory::Fuel,
        C::Other => StoreCategory::Other,
    }
}
