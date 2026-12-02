
use crate::priors;
use area::{Area, BarrierKind, BarrierMaterial, FeatureKind, GroundKind};
use sim::map::{
    dist_seg, Area as MapArea, AreaKind, Building, BuildingKind, Fence, FenceMaterial, Hours, Lot, MapData, Prop, PropKind, Roof, RoofShape, Source, Store,
    StoreCategory, Vec2, WallKind, YardKind, YardObject,
};

fn v(p: area::Vec2) -> Vec2 {
    Vec2::new(p.x, p.y)
}

fn ring(ps: &[area::Vec2]) -> Vec<Vec2> {
    ps.iter().map(|&p| v(p)).collect()
}

const FIRM_M: f32 = 30.0;
const CANOPY_FLOOR_M: f32 = 0.06;

pub struct Evidence {
    pub sides: Vec<Vec<area::Side>>,
    pub elevation: bool,
    pub dense: bool,
    pub surveyed_lots: usize,
    pub metadata_conflicts: usize,
}

pub struct Imported {
    pub map: MapData,
    pub firm: Vec<Fence>,
    pub loose: Vec<Fence>,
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
        terrain: a.terrain.clone().filter(|t| t.valid()),
        buildings: Vec::new(),
        roads: Vec::new(),
        paths: Vec::new(),
        alleys: Vec::new(),
        railways: Vec::new(),
        region: a.place.region.clone(),
        country: a.place.country.clone().unwrap_or_default(),
        kerb_m: 0.0,
        lat_lon: (lat, lon),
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
        marks: Vec::new(),
        walls: Vec::new(),
        fixture_details: Vec::new(),
        things: Vec::new(),
        index: Default::default(),
    };
    crate::streets::import(a, &mut m);
    for g in &a.ground { m.areas.extend(ground(g, size)); }
    if !sim::map::desert_at(m.lat_lon.0, m.lat_lon.1) {
        for a in m.areas.iter_mut().filter(|a| a.kind == AreaKind::Bare && a.surface.is_none() && sim::map::signed_area(&a.polygon).abs() > WASTE_M2) { a.kind = AreaKind::Field; }
    }
    m.areas.sort_by(|x, y| sim::map::signed_area(&y.polygon).abs().total_cmp(&sim::map::signed_area(&x.polygon).abs()));
    crate::streets::drawn(a, &mut m);
    let mut order: Vec<usize> = (0..a.properties.len()).collect();
    order.sort_by_key(|&i| !a.properties[i].lot.surveyed);
    let mut ids: Vec<(String, u32)> = Vec::new();
    let mut crowns = Vec::new();
    let mut sides = Vec::new();
    let mut known: Vec<(bool, bool)> = Vec::new();
    let mut add_building = |m: &mut MapData, ids: &mut Vec<(String, u32)>, b: &area::Building| {
        ids.push((b.id.clone(), m.buildings.len() as u32));
        known.push((b.wall.is_some(), b.roof.material.is_some()));
        let mut input = b.clone();
        input.kind = complete_kind(a, b);
        let mut generated = building(&input);
        generated.kind_source = if b.kind == area::BuildingKind::Other { Source::Generated } else { Source::Observed };
        m.buildings.push(generated);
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
        for t in &p.yard.trees {
            tree(&mut m, &mut crowns, t);
        }
    }
    for b in &a.buildings {
        add_building(&mut m, &mut ids, b);
    }
    crate::streets::sections(a, &mut m);
    let (barriers, metadata_conflicts) = merge_barriers(a);
    let (mut firm, mut loose) = (Vec::new(), Vec::new());
    for b in &barriers {
        if b.kind == BarrierKind::RetainingWall && b.line.len() > 1 { m.walls.push(ring(&b.line)); continue }
        let Some(f) = barrier(&m, &firm, b, walled) else { continue };
        if mapped(b) || b.colour.is_some() || b.base.is_some() || f.length() >= FIRM_M { firm.push(f) } else { loose.push(Fence { source: Source::Lidar, ..f }) }
    }
    for f in &a.features {
        feature(&mut m, f);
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
            brand_colour: s.brand_colour,
            secondary_colour: s.secondary_colour,
            cuisine: s.cuisine.clone(),
            entrance: s.entrance.map(v),
            drive_through: s.drive_through,
            outdoor_seating: s.outdoor_seating,
            takeaway: s.takeaway,
        });
    }
    m.stores.sort_by(|x, y| x.building.cmp(&y.building).then(x.name.cmp(&y.name)));
    let (walls, roofs): (Vec<bool>, Vec<bool>) = known.into_iter().unzip();
    priors::materials(&mut m, &walls, &roofs);
    let surveyed_lots = a.properties.iter().filter(|p| p.lot.surveyed).count();
    let evidence = Evidence { sides, elevation: a.known.elevation.is_some(), dense: a.known.barriers_seen(), surveyed_lots, metadata_conflicts };
    Imported { map: m, firm, loose, evidence, crowns }
}

fn ground(g: &area::Ground, size: f32) -> Option<MapArea> {
    let closed = |r: &[area::Vec2]| {
        let mut p: Vec<Vec2> = r.iter().map(|q| Vec2::new(q.x.clamp(0.0, size), q.y.clamp(0.0, size))).collect();
        p.push(p[0]);
        let mut p = crate::streets::simplify(p, 0.04);
        p.pop();
        p
    };
    let mut out = MapArea::new(match g.kind {
        GroundKind::Park => AreaKind::Park,
        GroundKind::Water => AreaKind::Water,
        GroundKind::Wetland => AreaKind::Wetland,
        GroundKind::Field => AreaKind::Field,
        GroundKind::Wood | GroundKind::Shrubs => AreaKind::Wood,
        GroundKind::Paved => AreaKind::Paved,
        GroundKind::CarPark => AreaKind::CarPark,
        GroundKind::Garden => AreaKind::Yard,
        GroundKind::Carriageway => AreaKind::Carriageway,
        GroundKind::Footway | GroundKind::Platform => AreaKind::Footway,
        GroundKind::Cycleway => AreaKind::Cycleway,
        GroundKind::ParkingBay => AreaKind::Bay,
        GroundKind::SpeedHump => AreaKind::Hump,
        GroundKind::Grass => AreaKind::Grass,
        GroundKind::Planting => AreaKind::Planting,
        GroundKind::Bare => AreaKind::Bare,
        GroundKind::Pitch => AreaKind::Pitch,
        GroundKind::Playground => AreaKind::Playground,
    }, closed(&g.outline));
    out.holes = g.holes.iter().map(|h| closed(h)).filter(|h| h.len() > 2).collect();
    out.surface = g.surface;
    out.sport = g.sport.clone();
    (out.polygon.len() > 2).then_some(out)
}

fn building(b: &area::Building) -> Building {
    let kind = match b.kind {
        area::BuildingKind::House | area::BuildingKind::Terrace if sim::map::signed_area(&b.footprint.iter().map(|p| Vec2::new(p.x, p.y)).collect::<Vec<_>>()).abs() > BLOCK_M2 => BuildingKind::Apartments,
        area::BuildingKind::House => BuildingKind::House,
        area::BuildingKind::Terrace => BuildingKind::Terrace,
        area::BuildingKind::Apartments => BuildingKind::Apartments,
        area::BuildingKind::Shop => BuildingKind::Shop,
        area::BuildingKind::School => BuildingKind::School,
        area::BuildingKind::Restaurant => BuildingKind::Restaurant,
        area::BuildingKind::Shed => BuildingKind::Shed,
        area::BuildingKind::Garage => BuildingKind::Garage,
        area::BuildingKind::Greenhouse => BuildingKind::Greenhouse,
        area::BuildingKind::Other => BuildingKind::Other,
    };
    let height = b.eaves_m.unwrap_or_else(|| priors::height(kind, b.storeys));
    let wall = match b.wall {
        Some(area::Wall::Brick) => WallKind::Brick,
        Some(area::Wall::Stone) => WallKind::Stone,
        Some(area::Wall::Concrete) => WallKind::Concrete,
        Some(area::Wall::Glass) => WallKind::Glass,
        Some(area::Wall::Metal) => WallKind::Metal,
        Some(area::Wall::Wood) => WallKind::Wood,
        Some(area::Wall::Plaster) => WallKind::Plaster,
        None => kind.default_wall(),
    };
    let shape = b.roof.shape.map_or(RoofShape::Auto, roof_shape);
    let rise_m = match (b.eaves_m, b.ridge_m) {
        (Some(e), Some(r)) if shape != RoofShape::Flat => (r - e).max(0.0),
        _ => 0.0,
    };
    let ridge_dir = b.roof.ridge_bearing_deg.map_or(Vec2::new(0.0, 0.0), |d| Vec2::new(d.to_radians().sin(), d.to_radians().cos()));
    let source = if shape == RoofShape::Auto && b.roof_faces.is_empty() { Source::Generated } else { Source::Observed };
    let mut out = Building {
        kind,
        kind_source: if b.kind == area::BuildingKind::Other { Source::Generated } else { Source::Observed },
        footprint: ring(&b.footprint),
        height,
        base_m: 0.0,
        ground_elevation_m: b.ground_elevation_m,
        wall,
        wall_source: if b.wall.is_some() || b.wall_colour.is_some() { Source::Observed } else { Source::Generated },
        wall_colour: b.wall_colour,
        roof_faces: b.roof_faces.clone(),
        roof_completion: Vec::new(),
        roof: Roof { shape, rise_m, ridge_dir, source, material: b.roof.material, colour: b.roof.colour },
        storeys: b.storeys.unwrap_or(0.0),
        entrance: None,
        entrance_t: None,
        year: b.year_built,
        style: b.style,
        purpose: b.purpose.clone(),
        units: b.units.unwrap_or(0),
        frame: b.frame,
        basement: b.basement,
        solar: b.solar == Some(true),
        garage: b.garage,
    };
    if let Some(ridge) = b.ridge_m.filter(|z| b.eaves_m.is_none() && z.is_finite() && *z > 0.0) {
        let rise = sim::map::pitched_roof(&out).map_or(0.0, |r| r.ridge - out.height).min(ridge * 0.4);
        out.height = ridge - rise;
        out.roof.rise_m = rise;
    }
    out
}

fn complete_kind(a: &Area, b: &area::Building) -> area::BuildingKind {
    use area::BuildingKind as K;
    if b.kind != K::Other || a.businesses.iter().any(|s| s.building == b.id) || matches!(b.wall, Some(area::Wall::Metal | area::Wall::Glass)) { return b.kind; }
    let size = area::geom::signed_area(&b.footprint).abs();
    if !(30.0..=900.0).contains(&size) || b.eaves_m.is_some_and(|z| !(2.5..=12.0).contains(&z)) || b.storeys.is_some_and(|s| s > 3.5) { return b.kind; }
    let c = area::geom::centroid(&b.footprint);
    let residential = a.properties.iter().any(|p| p.lot.residential && area::geom::point_in_polygon(c, &p.lot.boundary));
    let home = |k| matches!(k, K::House | K::Terrace | K::Apartments);
    let mut nearby: Vec<_> = a.buildings.iter().chain(a.properties.iter().flat_map(|p| &p.buildings)).filter(|q| q.id != b.id && q.kind != K::Other && !q.kind.is_outbuilding()).filter_map(|q| {
        let p = area::geom::centroid(&q.footprint);
        let d = (p.x - c.x).hypot(p.y - c.y);
        (d < 70.0).then_some((d, q.kind))
    }).collect();
    nearby.sort_by(|a, b| a.0.total_cmp(&b.0)); nearby.truncate(6);
    if !residential && (nearby.len() < 3 || nearby.iter().filter(|(_, k)| home(*k)).count() * 5 < nearby.len() * 4) { return b.kind; }
    let bounds = (0..b.footprint.len()).filter_map(|i| {
        let (p, q) = (b.footprint[i], b.footprint[(i + 1) % b.footprint.len()]);
        let len = (q.x - p.x).hypot(q.y - p.y);
        if len < 0.1 { return None; }
        let u = area::Vec2::new((q.x - p.x) / len, (q.y - p.y) / len);
        let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
        for p in &b.footprint { for (j, v) in [p.x * u.x + p.y * u.y, -p.x * u.y + p.y * u.x].into_iter().enumerate() { lo[j] = lo[j].min(v); hi[j] = hi[j].max(v); } }
        let (x, y) = (hi[0] - lo[0], hi[1] - lo[1]);
        Some((x * y, x.min(y), x.max(y)))
    }).min_by(|a, b| a.0.total_cmp(&b.0));
    if size >= 160.0 && bounds.is_some_and(|(_, width, length)| width < 16.0 && length / width.max(0.1) >= 1.8) { K::Terrace }
    else if size > 260.0 { K::Apartments } else { K::House }
}

pub(crate) fn roof_shape(shape: area::RoofShape) -> RoofShape {
    match shape {
        area::RoofShape::Flat => RoofShape::Flat,
        area::RoofShape::Gable => RoofShape::Gabled,
        area::RoofShape::Shed => RoofShape::Skillion,
        area::RoofShape::Hip => RoofShape::Hipped,
        area::RoofShape::HalfHip => RoofShape::HalfHip,
        area::RoofShape::Mansard => RoofShape::Mansard,
        area::RoofShape::Gambrel => RoofShape::Gambrel,
        area::RoofShape::Pyramid => RoofShape::Pyramid,
        area::RoofShape::Complex => RoofShape::Complex,
    }
}

pub(crate) fn yard_kind(kind: FeatureKind) -> YardKind {
    match kind {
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
        FeatureKind::Porch | FeatureKind::Canopy => YardKind::Porch,
        FeatureKind::Greenhouse => YardKind::Greenhouse,
        FeatureKind::Shrub => YardKind::Shrub,
    }
}

fn feature(m: &mut MapData, f: &area::Feature) {
    let kind = yard_kind(f.kind);
    if matches!(kind, YardKind::Pool | YardKind::HotTub) {
        m.areas.push(MapArea::new(AreaKind::Water, ring(&f.outline)));
    }
    m.yard_objects.push(YardObject { colour: f.colour, surface: f.surface, kind, outline: ring(&f.outline), height_m: if f.kind == FeatureKind::Canopy { CANOPY_FLOOR_M } else { f.height_m.unwrap_or(kind.default_height_m()) }, source: Source::Observed });
}

const WASTE_M2: f32 = 500.0;
const BLOCK_M2: f32 = 850.0;
const LOW_WALL_M: f32 = 0.6;

fn barrier(m: &MapData, laid: &[Fence], b: &area::Barrier, walled: bool) -> Option<Fence> {
    let line = ring(&b.line);
    let hedge = b.kind == BarrierKind::Hedge;
    let mid = line[line.len() / 2];
    let front = m.roads.iter().any(|w| sim::map::dist_to_way(mid, w) < w.outer_half() + 7.0);
    let in_park = m.areas.iter().any(|a| a.kind.green() && (a.contains(mid) || a.edge_distance(mid) < 1.5))
        && !m.lots.iter().any(|l| l.residential && sim::map::point_in_polygon(mid, &l.outline));
    let material = match (b.kind, b.material) {
        (BarrierKind::Hedge, _) => FenceMaterial::Hedge,
        (_, Some(BarrierMaterial::Wood)) => FenceMaterial::Wood,
        (_, Some(BarrierMaterial::Metal)) => FenceMaterial::Metal,
        (_, Some(BarrierMaterial::ChainLink)) => FenceMaterial::ChainLink,
        (_, Some(BarrierMaterial::Brick)) => FenceMaterial::Brick,
        (_, Some(BarrierMaterial::Stone)) => FenceMaterial::Stone,
        (BarrierKind::Wall | BarrierKind::RetainingWall, None) => if walled { FenceMaterial::Stone } else { FenceMaterial::Brick },
        (BarrierKind::GuardRail, None) => FenceMaterial::Metal,
        (BarrierKind::Fence, None) if in_park => FenceMaterial::Metal,
        (BarrierKind::Fence, None) => priors::fence_material(&m.region, b.height_m.unwrap_or(1.5), front, walled),
    };
    let public = !m.lots.iter().any(|l| l.residential && (sim::map::point_in_polygon(mid, &l.outline) || sim::map::dist_to_boundary(&l.outline, mid) < 1.5));
    let h = b.height_m.unwrap_or(if b.kind == BarrierKind::Wall && public { LOW_WALL_M } else if in_park && material == FenceMaterial::Metal { 1.1 } else { priors::barrier_height(material) });
    let on = |p: Vec2| laid.iter().filter(|f| (f.material == FenceMaterial::Hedge) == hedge && f.material == material && f.form == b.form && f.colour == b.colour && f.base == b.base && (f.height - h).abs() < 0.25).any(|f| f.points.windows(2).any(|w| dist_seg(p, w[0], w[1]) <= 0.3));
    if line.windows(2).flat_map(|w| (0..=4).map(move |k| Vec2::new(w[0].x + (w[1].x - w[0].x) * k as f32 / 4.0, w[0].y + (w[1].y - w[0].y) * k as f32 / 4.0))).all(on) { return None; }
    let mut f = Fence::of(line.clone(), if material == FenceMaterial::Hedge { h.max(1.0) } else { h }, material);
    f.form = b.form;
    f.colour = b.colour;
    f.base = b.base;
    f.source = Source::Observed;
    if material == FenceMaterial::Hedge { f.top_width_cm = 0.0; }
    Some(f)
}

fn tree(m: &mut MapData, crowns: &mut Vec<(Vec2, f32, f32)>, t: &area::Tree) {
    if let Some((_, radius, height)) = crowns.iter_mut().find(|(p, _, _)| (p.x - t.position.x).abs() < 0.01 && (p.y - t.position.y).abs() < 0.01) {
        if *radius <= 0.0 { *radius = t.crown_radius_m.unwrap_or(0.0); }
        if *height <= 0.0 { *height = t.height_m.unwrap_or(0.0); }
        return;
    }
    m.props.push(Prop { kind: PropKind::Tree, pos: v(t.position) });
    crowns.push((v(t.position), t.crown_radius_m.unwrap_or(0.0), t.height_m.unwrap_or(0.0)));
}

pub fn mapped(b: &area::Barrier) -> bool {
    b.material.is_some() || b.form.is_some() || b.height_m.is_none()
}

fn merge_barriers(a: &Area) -> (Vec<area::Barrier>, usize) {
    let mut source: Vec<_> = a.barriers.iter().chain(a.properties.iter().flat_map(|p| &p.yard.barriers)).cloned().collect();
    source.sort_by_key(|b| std::cmp::Reverse(b.material.is_some() as u8 + b.form.is_some() as u8 + b.colour.is_some() as u8 + b.height_m.is_some() as u8 + b.base.is_some() as u8));
    let covers = |a: &[area::Vec2], b: &[area::Vec2]| a.windows(2).all(|w| (0..=4).all(|i| area::geom::dist_to_line(area::Vec2::new(w[0].x + (w[1].x - w[0].x) * i as f32 / 4.0, w[0].y + (w[1].y - w[0].y) * i as f32 / 4.0), b) < 0.1));
    let mut out: Vec<area::Barrier> = Vec::new();
    let mut conflicts = 0;
    for b in source {
        if let Some(existing) = out.iter_mut().find(|e| e.kind == b.kind && covers(&e.line, &b.line) && covers(&b.line, &e.line)) {
            conflicts += (existing.material.zip(b.material).is_some_and(|(x, y)| x != y)) as usize;
            conflicts += (existing.form.zip(b.form).is_some_and(|(x, y)| x != y)) as usize;
            conflicts += (existing.colour.zip(b.colour).is_some_and(|(x, y)| x != y)) as usize;
            conflicts += (existing.height_m.zip(b.height_m).is_some_and(|(x, y)| (x - y).abs() > 0.25)) as usize;
            conflicts += (existing.base.zip(b.base).is_some_and(|(x, y)| x != y)) as usize;
            existing.material = existing.material.or(b.material);
            existing.form = existing.form.or(b.form);
            existing.colour = existing.colour.or(b.colour);
            existing.height_m = existing.height_m.or(b.height_m);
            existing.base = existing.base.or(b.base);
        } else { out.push(b); }
    }
    (out, conflicts)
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
