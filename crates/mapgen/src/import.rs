
use crate::priors;
use area::{Area, BarrierKind, BarrierMaterial, FeatureKind, GroundKind};
use sim::map::{
    dist_seg, Area as MapArea, AreaKind, Building, BuildingKind, BuildingPart, Fence, FenceMaterial, Hours, Kerb, Lot, MapData, Prop, PropKind, Roof, RoofShape, Source, Store,
    StoreCategory, Vec2, WallKind, WallStyle, Wire, YardKind, YardObject,
};

const FIRM_M: f32 = 30.0;

pub struct Evidence {
    pub sides: Vec<Vec<area::Side>>,
    pub elevation: bool,
    pub dense: bool,
    #[cfg(test)]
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
        region: a.place.region.clone(),
        country: a.place.country.clone().unwrap_or_default(),
        lat_lon: (lat, lon),
        attribution: a.place.attribution.clone(),
        wires: a.wires.iter().filter(|w| w.line.len() > 1).map(|w| Wire { kind: w.kind, points: w.line.clone(), height_m: if w.kind == area::WireKind::Power { 9.0 } else { 7.5 } }).collect(),
        kerbs: a.kerbs.iter().filter(|k| !k.line.is_empty()).map(|k| Kerb { points: k.line.clone(), kind: k.kind }).collect(),
        ..Default::default()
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
            outline: p.lot.boundary.clone(),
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
        if b.kind == BarrierKind::RetainingWall && b.line.len() > 1 {
            let wall = m.walls.len() as u32;
            m.walls.push(b.line.clone());
            if b.height_m.is_some() || b.material.is_some() || b.colour.is_some() {
                m.wall_styles.push(WallStyle { wall, height_m: b.height_m, material: b.material.map(Into::into), colour: b.colour });
            }
            continue;
        }
        let Some(f) = barrier(&m, &firm, b, walled) else { continue };
        if mapped(b) || b.colour.is_some() || b.base.is_some() || f.length() >= FIRM_M { firm.push(f) } else { loose.push(f) }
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
            entrance: s.entrance,
            drive_through: s.drive_through,
            outdoor_seating: s.outdoor_seating,
            takeaway: s.takeaway,
        });
    }
    m.stores.sort_by(|x, y| x.building.cmp(&y.building).then(x.name.cmp(&y.name)));
    let (walls, roofs): (Vec<bool>, Vec<bool>) = known.into_iter().unzip();
    priors::materials(&mut m, &walls, &roofs);
    let evidence = Evidence {
        sides,
        elevation: a.known.elevation.is_some(),
        dense: a.known.barriers_seen(),
        #[cfg(test)]
        metadata_conflicts,
    };
    let _ = metadata_conflicts;
    Imported { map: m, firm, loose, evidence, crowns }
}

fn ground(g: &area::Ground, size: f32) -> Option<MapArea> {
    let closed = |r: &[area::Vec2]| {
        let mut p: Vec<Vec2> = r.iter().map(|q| Vec2::new(q.x.clamp(0.0, size), q.y.clamp(0.0, size))).collect();
        p.push(p[0]);
        let mut p = area::geom::simplify_line(&p, 0.04);
        p.pop();
        p
    };
    let mut out = MapArea::new(match g.kind {
        GroundKind::Park => AreaKind::Park,
        GroundKind::Water => AreaKind::Water,
        GroundKind::Wetland => AreaKind::Wetland,
        GroundKind::Field => AreaKind::Field,
        GroundKind::Wood => AreaKind::Wood,
        GroundKind::Shrubs => AreaKind::Shrubs,
        GroundKind::Paved => AreaKind::Paved,
        GroundKind::CarPark => AreaKind::CarPark,
        GroundKind::Garden => AreaKind::Yard,
        GroundKind::Carriageway => AreaKind::Carriageway,
        GroundKind::Footway => AreaKind::Footway,
        GroundKind::Platform => AreaKind::Platform,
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
    out.name = g.name.clone();
    out.height_m = g.height_m;
    out.leaf_type = g.leaf_type;
    out.capacity = g.capacity;
    (out.polygon.len() > 2).then_some(out)
}

fn building(b: &area::Building) -> Building {
    let kind = match b.kind {
        area::BuildingKind::House | area::BuildingKind::Terrace if sim::map::signed_area(&b.footprint).abs() > BLOCK_M2 => BuildingKind::Apartments,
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
    let mut height = b.eaves_m.unwrap_or_else(|| priors::height(kind, b.storeys));
    let storeys = b.storeys.unwrap_or(0.0);
    if b.eaves_m.is_none() && storeys >= 1.0 {
        height = height.clamp(storeys.floor() * 1.75, storeys.ceil() * 4.5);
    }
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
    let bearing = |d: Option<f32>| d.map_or(Vec2::ZERO, |d| Vec2::new(d.to_radians().sin(), d.to_radians().cos()));
    let ridge_dir = bearing(b.roof.ridge_bearing_deg);
    let source = if shape == RoofShape::Auto && b.roof_faces.is_empty() { Source::Generated } else { Source::Observed };
    let mut out = Building {
        kind,
        kind_source: if b.kind == area::BuildingKind::Other { Source::Generated } else { Source::Observed },
        footprint: b.footprint.clone(),
        holes: b.holes.iter().filter(|h| h.len() > 2).cloned().collect(),
        parts: b.parts.iter().filter(|p| p.outline.len() > 2).map(|p| {
            let p_shape = p.roof.shape.map_or(RoofShape::Auto, roof_shape);
            let p_dir = bearing(p.roof.ridge_bearing_deg);
            let p_top = p.top_m.unwrap_or_else(|| {
                p.storeys.map_or(height, |s| (s * 3.0).clamp(s.floor() * 1.75, s.ceil() * 4.5))
            });
            BuildingPart {
                outline: p.outline.clone(),
                storeys: p.storeys.unwrap_or(0.0),
                base_m: p.base_m.unwrap_or(0.0),
                top_m: p_top,
                roof: Roof { shape: p_shape, rise_m: 0.0, ridge_dir: p_dir, source: if p.roof.shape.is_some() { Source::Observed } else { Source::Generated }, material: p.roof.material, colour: p.roof.colour },
            }
        }).collect(),
        height,
        base_m: 0.0,
        ground_elevation_m: b.ground_elevation_m,
        wall,
        wall_source: if b.wall.is_some() || b.wall_colour.is_some() { Source::Observed } else { Source::Generated },
        wall_colour: b.wall_colour,
        roof_faces: b.roof_faces.clone(),
        roof_completion: Vec::new(),
        roof: Roof { shape, rise_m, ridge_dir, source, material: b.roof.material, colour: b.roof.colour },
        storeys,
        entrance: None,
        entrance_t: None,
        secondary_entrances: Vec::new(),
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
        let d = area::geom::centroid(&q.footprint).dist(c);
        (d < 70.0).then_some((d, q.kind))
    }).collect();
    nearby.sort_by(|a, b| a.0.total_cmp(&b.0)); nearby.truncate(6);
    if !residential && (nearby.len() < 3 || nearby.iter().filter(|(_, k)| home(*k)).count() * 5 < nearby.len() * 4) { return b.kind; }
    let bounds = area::geom::min_rect(&b.footprint);
    if size >= 160.0 && bounds.is_some_and(|(_, length, width, _)| width < 16.0 && length / width.max(0.1) >= 1.8) { K::Terrace }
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
        FeatureKind::Porch => YardKind::Porch,
        FeatureKind::Canopy => YardKind::Canopy,
        FeatureKind::Greenhouse => YardKind::Greenhouse,
        FeatureKind::Shrub => YardKind::Shrub,
    }
}

fn feature(m: &mut MapData, f: &area::Feature) {
    let outline: Vec<Vec2> = f.outline.iter().map(|p| Vec2::new(p.x.clamp(0.0, m.width), p.y.clamp(0.0, m.height))).collect();
    if outline.len() < 3 || outline.iter().any(|p| !p.x.is_finite() || !p.y.is_finite()) { return }
    let kind = yard_kind(f.kind);
    if matches!(kind, YardKind::Pool | YardKind::HotTub) {
        m.areas.push(MapArea::new(AreaKind::Water, outline.clone()));
    }
    let height_m = f.height_m.filter(|h| h.is_finite() && *h >= 0.0).unwrap_or(kind.default_height_m());
    m.yard_objects.push(YardObject { colour: f.colour, surface: f.surface, kind, outline, height_m, source: Source::Observed });
}

const WASTE_M2: f32 = 500.0;
const BLOCK_M2: f32 = 850.0;
const LOW_WALL_M: f32 = 0.6;

fn barrier(m: &MapData, laid: &[Fence], b: &area::Barrier, walled: bool) -> Option<Fence> {
    let line = &b.line;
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
    if line.windows(2).flat_map(|w| (0..=4).map(move |k| w[0].lerp(w[1], k as f32 / 4.0))).all(on) { return None; }
    let mut f = Fence::of(line.clone(), if material == FenceMaterial::Hedge { h.max(1.0) } else { h }, material);
    f.form = b.form;
    f.colour = b.colour;
    f.base = b.base;
    f.source = if mapped(b) { Source::Observed } else { Source::Lidar };
    if material == FenceMaterial::Hedge { f.top_width_cm = 0.0; }
    Some(f)
}

fn tree(m: &mut MapData, crowns: &mut Vec<(Vec2, f32, f32)>, t: &area::Tree) {
    if let Some((_, radius, height)) = crowns.iter_mut().find(|(p, _, _)| (p.x - t.position.x).abs() < 0.01 && (p.y - t.position.y).abs() < 0.01) {
        if *radius <= 0.0 { *radius = t.crown_radius_m.unwrap_or(0.0); }
        if *height <= 0.0 { *height = t.height_m.unwrap_or(0.0); }
        return;
    }
    m.props.push(Prop { kind: PropKind::Tree, pos: t.position });
    crowns.push((t.position, t.crown_radius_m.unwrap_or(0.0), t.height_m.unwrap_or(0.0)));
}

pub fn mapped(b: &area::Barrier) -> bool {
    b.material.is_some() || b.form.is_some() || b.height_m.is_none()
}

fn merge_barriers(a: &Area) -> (Vec<area::Barrier>, usize) {
    let corridor = 1.4;
    let mut source: Vec<_> = a.barriers.iter().chain(a.properties.iter().flat_map(|p| &p.yard.barriers)).cloned().collect();
    source.sort_by_key(|b| {
        let attrs = b.material.is_some() as u8 + b.form.is_some() as u8 + b.colour.is_some() as u8 + b.height_m.is_some() as u8 + b.base.is_some() as u8;
        let len_cm = (area::geom::line_length(&b.line) * 100.0) as u32;
        std::cmp::Reverse((mapped(b), attrs, len_cm))
    });
    let dir_of = |line: &[area::Vec2]| {
        if line.len() < 2 { return area::Vec2::ZERO; }
        (*line.last().unwrap() - line[0]).norm()
    };
    let parallel_near = |a: &[area::Vec2], b: &[area::Vec2], tol: f32| {
        let (da, db) = (dir_of(a), dir_of(b));
        let aligned = da.len_sq() < 1e-6 || db.len_sq() < 1e-6 || da.dot(db).abs() > 0.90;
        aligned && a.windows(2).all(|w| (0..=4).all(|i| area::geom::dist_to_line(w[0].lerp(w[1], i as f32 / 4.0), b) < tol))
    };
    let mut out: Vec<area::Barrier> = Vec::new();
    let mut conflicts = 0;
    for b in source {
        let tol = if mapped(&b) { 0.35 } else { corridor };
        if let Some(existing) = out.iter_mut().find(|e| parallel_near(&b.line, &e.line, tol)) {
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
