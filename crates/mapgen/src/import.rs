
use crate::priors;
use area::{Area, BarrierKind, BarrierMaterial, FeatureKind, GroundKind};
use sim::map::{
    dist_seg, dist_to_boundary, dist_to_way, point_in_polygon, Area as MapArea, AreaKind, Building, BuildingKind, BuildingPart, Fence, FenceMaterial, Hours, Kerb, Lot, MapData, Prop, PropKind, Roof, RoofShape, Source, Store,
    StoreCategory, StreetClass, Vec2, WallKind, WallStyle, Wire, YardKind, YardObject,
};

const FIRM_M: f32 = 30.0;

pub struct Evidence {
    pub sides: Vec<Vec<area::Side>>,
    pub elevation: bool,
    pub dense: bool,
}

pub struct Imported {
    pub map: MapData,
    pub firm: Vec<Fence>,
    pub loose: Vec<Fence>,
    pub evidence: Evidence,
    pub crowns: Vec<(Vec2, f32, f32)>,
}

fn clamp_line(pts: &[area::Vec2], size: f32) -> Option<Vec<Vec2>> {
    (pts.len() >= 2 && pts.iter().all(|p| p.x.is_finite() && p.y.is_finite()))
        .then(|| pts.iter().map(|p| Vec2::new(p.x.clamp(0.0, size), p.y.clamp(0.0, size))).collect())
}

fn clamp_poly(pts: &[area::Vec2], size: f32) -> Option<Vec<Vec2>> {
    (pts.len() >= 3 && pts.iter().all(|p| p.x.is_finite() && p.y.is_finite()))
        .then(|| pts.iter().map(|p| Vec2::new(p.x.clamp(0.0, size), p.y.clamp(0.0, size))).collect())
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
        country: a.place.country.as_deref().unwrap_or("").to_ascii_uppercase(),
        lat_lon: (lat, lon),
        driving_side: a.place.driving_side,
        speed_unit: a.place.speed_unit,
        utc_offset_min: a.place.utc_offset_min.unwrap_or_else(|| ((lon / 15.0).round() as i16) * 60),
        observes_dst: a.place.observes_dst,
        attribution: a.place.attribution.clone(),
        wires: a.wires.iter().filter_map(|w| Some(Wire { kind: w.kind, points: clamp_line(&w.line, size)?, height_m: if w.kind == area::WireKind::Power { 9.0 } else { 7.5 }, heights_m: Vec::new(), service_drop: false })).collect(),
        kerbs: a.kerbs.iter().filter_map(|k| Some(Kerb { points: clamp_line(&k.line, size)?, kind: k.kind })).collect(),
        demographics: a.demographics.clone(),
        climate: a.climate.clone(),
        ecology: a.ecology.clone(),
        transit: a.transit.clone(),
        civic: a.civic.clone(),
        ..Default::default()
    };
    crate::streets::import(a, &mut m);
    for g in &a.ground { m.areas.extend(ground(g, size)); }
    if !m.is_arid() {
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
        let mut input = b.clone();
        input.kind = complete_kind(a, b);
        let Some(mut generated) = building(&input, size) else { return };
        ids.push((b.id.clone(), m.buildings.len() as u32));
        known.push((b.wall.is_some(), b.roof.material.is_some()));
        generated.kind_source = if b.kind == area::BuildingKind::Other { Source::Generated } else { Source::Observed };
        m.buildings.push(generated);
    };
    for &i in &order {
        let p = &a.properties[i];
        for b in &p.buildings {
            add_building(&mut m, &mut ids, b);
        }
        let main = p.buildings.iter().find(|b| !b.kind.is_outbuilding());
        if let Some(outline) = clamp_poly(&p.lot.boundary, size) {
            m.lots.push(Lot {
                outline,
                storeys: main.and_then(|b| b.storeys.or(b.modelled.storeys)).filter(|v| v.is_finite() && *v >= 0.0).unwrap_or(0.0),
                year_built: main.and_then(|b| b.year_built).unwrap_or(0),
                residential: p.lot.residential,
            });
            sides.push(p.lot.sides.clone());
        }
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
    let explicit_marking: Vec<bool> = m.roads.iter().map(|w| w.center_marking.is_some()).collect();
    crate::streets::sections(a, &mut m);
    infer_center_markings(&mut m, &explicit_marking);
    let barriers = merge_barriers(a);
    let (mut firm, mut loose) = (Vec::new(), Vec::new());
    for b in &barriers {
        if b.kind == BarrierKind::RetainingWall {
            let Some(line) = clamp_line(&b.line, size) else { continue };
            let wall = m.walls.len() as u32;
            m.walls.push(line);
            let height_m = b.height_m.filter(|h| h.is_finite() && *h > 0.0);
            if height_m.is_some() || b.material.is_some() || b.colour.is_some() {
                m.wall_styles.push(WallStyle { wall, height_m, material: b.material.map(Into::into), colour: b.colour });
            }
            continue;
        }
        let Some(f) = barrier(&m, &firm, b, walled) else { continue };
        if mapped(b) || b.colour.is_some() || b.base.is_some() || f.length() >= FIRM_M { firm.push(f) } else { loose.push(f) }
    }
    synthesize_guardrails(&m, &mut firm, &loose);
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
            entrance: s.entrance.filter(|p| p.x.is_finite() && p.y.is_finite()),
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
        elevation: a.known.cloud_elevation(),
        dense: a.known.barriers_seen(),
    };
    Imported { map: m, firm, loose, evidence, crowns }
}

fn ground(g: &area::Ground, size: f32) -> Option<MapArea> {
    if g.modelled && matches!(g.kind, GroundKind::Carriageway | GroundKind::Footway | GroundKind::Cycleway | GroundKind::ParkingBay | GroundKind::SpeedHump | GroundKind::Platform) {
        return None;
    }
    let closed = |r: &[area::Vec2]| {
        let Some(mut p) = clamp_poly(r, size) else { return Vec::new() };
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
    out.modelled = g.modelled;
    (out.polygon.len() > 2).then_some(out)
}

fn building(b: &area::Building, size: f32) -> Option<Building> {
    let footprint = clamp_poly(&b.footprint, size)?;
    let kind = match b.kind {
        area::BuildingKind::House | area::BuildingKind::Terrace if sim::map::signed_area(&footprint).abs() > BLOCK_M2 => BuildingKind::Apartments,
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
    let obs_eaves = b.eaves_m.filter(|v| v.is_finite() && *v > 0.0);
    let eaves = obs_eaves.or(b.modelled.eaves_m.filter(|v| v.is_finite() && *v > 0.0));
    let ridge = b.ridge_m.or(b.modelled.ridge_m).filter(|v| v.is_finite() && *v > 0.0);
    let obs_storeys = b.storeys.filter(|v| v.is_finite() && *v >= 0.0);
    let storeys_opt = obs_storeys.or(b.modelled.storeys.filter(|v| v.is_finite() && *v >= 0.0));
    let mut height = eaves.unwrap_or_else(|| priors::height(kind, storeys_opt));
    let mut storeys = storeys_opt.unwrap_or(0.0);
    if matches!(kind, BuildingKind::Garage | BuildingKind::Shed) {
        storeys = storeys.min(1.0);
    }
    if obs_eaves.is_none() && storeys >= 1.0 {
        height = height.clamp(storeys.floor() * 2.5 + 0.4, storeys.ceil() * 4.5);
    }
    height = if height.is_finite() && height > 0.0 { height } else { priors::height(kind, None) };
    let industrial = kind == BuildingKind::Other && b.purpose.as_deref().is_some_and(|p| ["industrial", "warehouse", "manufactur", "storage", "hangar", "factory"].iter().any(|k| p.contains(k)));
    let map_wall = |w: area::Wall| match w {
        area::Wall::Brick => WallKind::Brick,
        area::Wall::Stone => WallKind::Stone,
        area::Wall::Concrete => WallKind::Concrete,
        area::Wall::Glass => WallKind::Glass,
        area::Wall::Metal => WallKind::Metal,
        area::Wall::Wood => WallKind::Wood,
        area::Wall::Plaster => WallKind::Plaster,
    };
    let wall = b.wall.or(b.modelled.wall).map(map_wall).unwrap_or(if industrial { WallKind::Metal } else { kind.default_wall() });
    let shape = b.roof.shape.or(b.modelled.roof_shape).map_or(RoofShape::Auto, roof_shape);
    let rise_m = match (eaves, ridge) {
        (Some(e), Some(r)) if shape != RoofShape::Flat => (r - e).max(0.0),
        _ => 0.0,
    };
    if obs_eaves.is_some() && storeys >= 1.0 && !matches!(kind, BuildingKind::Garage | BuildingKind::Shed) {
        let max_eave = ((height - 0.04) / 2.35).floor().max(1.0);
        let roof_extra = if shape != RoofShape::Flat && (rise_m >= 1.8 || b.roof.levels.unwrap_or(0.0) >= 0.5) { 1.0 } else { 0.0 };
        if storeys.floor() > max_eave + roof_extra {
            storeys = max_eave + roof_extra;
        } else if matches!(kind, BuildingKind::House | BuildingKind::Terrace | BuildingKind::Apartments) && height / storeys.floor() > 5.0 {
            storeys = ((height - 0.4) / 2.9).round().max(storeys);
        }
    }
    let bearing = |d: Option<f32>| d.filter(|v| v.is_finite()).map_or(Vec2::ZERO, |d| Vec2::new(d.to_radians().sin(), d.to_radians().cos()));
    let ridge_dir = bearing(b.roof.ridge_bearing_deg);
    let source = if b.roof.shape.is_some() || !b.roof_faces.is_empty() { Source::Observed } else { Source::Generated };
    let roof_material = b.roof.material.or(b.modelled.roof_material);
    let mut out = Building {
        kind,
        kind_source: if b.kind == area::BuildingKind::Other { Source::Generated } else { Source::Observed },
        footprint,
        holes: b.holes.iter().filter_map(|h| clamp_poly(h, size)).collect(),
        parts: b.parts.iter().filter_map(|p| {
            let outline = clamp_poly(&p.outline, size)?;
            let base_m = p.base_m.filter(|v| v.is_finite()).unwrap_or(0.0);
            let p_storeys = p.storeys.filter(|v| v.is_finite() && *v >= 0.0).unwrap_or(0.0);
            let p_shape = p.roof.shape.map_or(RoofShape::Auto, roof_shape);
            let p_dir = bearing(p.roof.ridge_bearing_deg);
            let p_top = p.top_m.filter(|v| v.is_finite()).unwrap_or_else(|| {
                if p_storeys > 0.0 { (p_storeys * 3.0).clamp(p_storeys.floor() * 1.75, p_storeys.ceil() * 4.5) } else { height }
            });
            if !(p_top > base_m) { return None }
            let p_rise = if p_shape == RoofShape::Flat { 0.0 } else {
                let short = area::geom::obb_axes(&outline).4;
                if p_shape == RoofShape::Skillion { (short * 0.15).clamp(0.4, 1.5) } else { (short * 0.28).clamp(0.8, 2.2) }
            };
            Some(BuildingPart {
                outline,
                storeys: p_storeys,
                base_m,
                top_m: p_top,
                roof: Roof { shape: p_shape, rise_m: p_rise, ridge_dir: p_dir, source: if p.roof.shape.is_some() { Source::Observed } else { Source::Generated }, material: p.roof.material, colour: p.roof.colour, levels: p.roof.levels.filter(|v| v.is_finite() && *v >= 0.0) },
                wall: p.wall.map(map_wall),
                wall_colour: p.wall_colour,
            })
        }).collect(),
        height,
        base_m: 0.0,
        ground_elevation_m: b.ground_elevation_m.filter(|v| v.is_finite()),
        wall,
        wall_source: if b.wall.is_some() || b.wall_colour.is_some() { Source::Observed } else { Source::Generated },
        wall_colour: b.wall_colour,
        roof_faces: b.roof_faces.iter().filter(|f| f.vertices.len() >= 3 && f.vertices.iter().flatten().all(|v| v.is_finite())).cloned().collect(),
        roof_completion: Vec::new(),
        roof: Roof { shape, rise_m, ridge_dir, source, material: roof_material, colour: b.roof.colour, levels: b.roof.levels.filter(|v| v.is_finite() && *v >= 0.0) },
        storeys,
        entrance: None,
        entrance_t: None,
        secondary_entrances: Vec::new(),
        year: b.year_built,
        style: b.style.or(b.modelled.style),
        purpose: b.purpose.clone(),
        units: b.units.unwrap_or(0),
        frame: b.frame,
        basement: b.basement,
        solar: b.solar == Some(true),
        garage: b.garage,
    };
    if let Some(ridge) = ridge.filter(|_| eaves.is_none()) {
        let rise = sim::map::pitched_roof(&out).map_or(0.0, |r| (r.ridge - out.height).max(0.0)).min(ridge * 0.4);
        out.height = (ridge - rise).max(0.5);
        out.roof.rise_m = rise;
    }
    Some(out)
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
    let Some(outline) = clamp_poly(&f.outline, m.width.min(m.height)) else { return };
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
const GUARDRAIL_CLEAR_M: f32 = 2.0;
const STEEP_SLOPE_TAN: f32 = 0.3249197;
const SLOPE_PROBE_M: f32 = 2.5;

fn infer_center_markings(m: &mut MapData, explicit: &[bool]) {
    for (w, &known) in m.roads.iter_mut().zip(explicit) {
        if known {
            continue;
        }
        if w.unpaved || w.service || w.oneway == Some(true) {
            w.center_marking = Some(false);
        } else if matches!(w.class, Some(StreetClass::Motorway | StreetClass::Arterial | StreetClass::Collector))
            && (w.lanes.is_some_and(|n| n >= 2) || w.width >= 6.5)
        {
            w.center_marking = Some(true);
        }
    }
}

fn synthesize_guardrails(m: &MapData, firm: &mut Vec<Fence>, loose: &[Fence]) {
    let h = priors::barrier_height(FenceMaterial::GuardRail);
    let mut added: Vec<Fence> = Vec::new();
    let blocked_by_barrier = |p: Vec2, firm: &[Fence], added: &[Fence]| {
        firm.iter()
            .chain(loose)
            .chain(added)
            .any(|f| f.points.windows(2).any(|s| dist_seg(p, s[0], s[1]) < GUARDRAIL_CLEAR_M))
            || m.walls.iter().any(|w| w.windows(2).any(|s| dist_seg(p, s[0], s[1]) < GUARDRAIL_CLEAR_M))
    };
    let push_run = |run: &mut Vec<Vec2>, min_len: f32, tol: f32, added: &mut Vec<Fence>| {
        let pts = area::geom::simplify_line(run, tol);
        run.clear();
        if pts.len() >= 2 && area::geom::line_length(&pts) >= min_len {
            added.push(Fence::of(pts, h, FenceMaterial::GuardRail));
        }
    };
    for (ri, w) in m.roads.iter().enumerate() {
        if w.points.len() < 2 {
            continue;
        }
        let total = w.along_to(w.points.len() - 1);
        if total < 2.0 {
            continue;
        }
        let steps = (total / 2.0).ceil().max(1.0) as usize;
        let mut road_added = Vec::new();
        if w.bridge {
            let off = (w.width * 0.5 - 0.05).max(0.3);
            for side in [1.0f32, -1.0] {
                let mut run = Vec::new();
                for i in 0..=steps {
                    let (q, u) = w.at(total * i as f32 / steps as f32);
                    let p = q + u.perp() * (side * off);
                    let ok = m.in_bounds(p)
                        && !blocked_by_barrier(p, firm, &added)
                        && !m.buildings.iter().any(|b| point_in_polygon(p, &b.footprint));
                    if ok {
                        run.push(p);
                    } else {
                        push_run(&mut run, 2.0, 0.1, &mut road_added);
                    }
                }
                push_run(&mut run, 2.0, 0.1, &mut road_added);
            }
            added.extend(road_added);
            continue;
        }
        let Some(terrain) = m.terrain.as_ref().filter(|_| !w.unpaved && w.drawn && !w.service) else {
            continue;
        };
        for left in [true, false] {
            let side = if left { 1.0f32 } else { -1.0 };
            let off = w.width * 0.5 + w.edge(left).reach().max(0.1) + 0.15;
            let mut run = Vec::new();
            for i in 0..=steps {
                let (q, u) = w.at(total * i as f32 / steps as f32);
                let n = u.perp() * side;
                let p = q + n * off;
                let probe = q + n * (off + SLOPE_PROBE_M);
                let steep = terrain
                    .sample(p)
                    .zip(terrain.sample(probe))
                    .is_some_and(|(z0, z1)| z0 - z1 > SLOPE_PROBE_M * STEEP_SLOPE_TAN);
                let ok = steep
                    && m.in_bounds(p)
                    && !blocked_by_barrier(p, firm, &added)
                    && !m.roads.iter().enumerate().any(|(j, o)| j != ri && dist_to_way(p, o) < o.width * 0.5 + 0.5)
                    && !m.buildings.iter().any(|b| point_in_polygon(p, &b.footprint) || dist_to_boundary(&b.footprint, p) < 0.5);
                if ok {
                    run.push(p);
                } else {
                    push_run(&mut run, 4.0, 0.15, &mut road_added);
                }
            }
            push_run(&mut run, 4.0, 0.15, &mut road_added);
        }
        added.extend(road_added);
    }
    firm.extend(added);
}

fn barrier(m: &MapData, laid: &[Fence], b: &area::Barrier, walled: bool) -> Option<Fence> {
    let line = clamp_line(&b.line, m.width.min(m.height))?;
    let hedge = b.kind == BarrierKind::Hedge;
    let mid = line[line.len() / 2];
    let in_park = m.areas.iter().any(|a| a.kind.green() && (a.contains(mid) || a.edge_distance(mid) < 1.5))
        && !m.lots.iter().any(|l| l.residential && sim::map::point_in_polygon(mid, &l.outline));
    let bh = b.height_m.filter(|h| h.is_finite() && *h > 0.0);
    let material = match (b.kind, b.material) {
        (BarrierKind::Hedge, _) => FenceMaterial::Hedge,
        (BarrierKind::GuardRail, _) => FenceMaterial::GuardRail,
        (BarrierKind::TrafficBarrier, _) => FenceMaterial::TrafficBarrier,
        (_, Some(BarrierMaterial::Wood)) => FenceMaterial::Wood,
        (_, Some(BarrierMaterial::Metal)) => FenceMaterial::Metal,
        (_, Some(BarrierMaterial::ChainLink)) => FenceMaterial::ChainLink,
        (_, Some(BarrierMaterial::Brick)) => FenceMaterial::Brick,
        (_, Some(BarrierMaterial::Stone)) => FenceMaterial::Stone,
        (BarrierKind::Wall | BarrierKind::RetainingWall, None) => if walled { FenceMaterial::Stone } else { FenceMaterial::Brick },
        (BarrierKind::Fence, None) if in_park => FenceMaterial::Metal,
        (BarrierKind::Fence, None) => priors::fence_material(walled),
    };
    let public = !m.lots.iter().any(|l| l.residential && (sim::map::point_in_polygon(mid, &l.outline) || sim::map::dist_to_boundary(&l.outline, mid) < 1.5));
    let h = bh.unwrap_or(if b.kind == BarrierKind::Wall && public { LOW_WALL_M } else if in_park && material == FenceMaterial::Metal { 1.1 } else { priors::barrier_height(material) });
    let on = |p: Vec2| laid.iter().filter(|f| (f.material == FenceMaterial::Hedge) == hedge && f.material == material && f.form == b.form && f.colour == b.colour && f.base == b.base && (f.height - h).abs() < 0.25).any(|f| f.points.windows(2).any(|w| dist_seg(p, w[0], w[1]) <= 0.3));
    if line.windows(2).flat_map(|w| (0..=4).map(move |k| w[0].lerp(w[1], k as f32 / 4.0))).all(on) { return None; }
    let final_h = if material == FenceMaterial::Hedge { h.max(1.0) } else { h };
    let mut f = Fence::of(line, final_h, material);
    f.form = b.form;
    f.colour = b.colour;
    f.base = b.base.filter(|bs| bs.height_m.is_finite() && bs.height_m > 0.0 && bs.height_m < final_h);
    f.source = if mapped(b) { Source::Observed } else { Source::Lidar };
    if material == FenceMaterial::Hedge { f.top_width_cm = 0.0; }
    Some(f)
}

fn tree(m: &mut MapData, crowns: &mut Vec<(Vec2, f32, f32)>, t: &area::Tree) {
    if !t.position.x.is_finite() || !t.position.y.is_finite() || !m.in_bounds(t.position) { return }
    let rad = t.crown_radius_m.filter(|v| v.is_finite() && *v > 0.0).unwrap_or(0.0);
    let ht = t.height_m.filter(|v| v.is_finite() && *v > 0.0).unwrap_or(0.0);
    if let Some((_, radius, height)) = crowns.iter_mut().find(|(p, _, _)| (p.x - t.position.x).abs() < 0.01 && (p.y - t.position.y).abs() < 0.01) {
        if *radius <= 0.0 { *radius = rad; }
        if *height <= 0.0 { *height = ht; }
        return;
    }
    m.props.push(Prop { kind: PropKind::Tree, pos: t.position });
    crowns.push((t.position, rad, ht));
}

pub fn mapped(b: &area::Barrier) -> bool {
    b.material.is_some() || b.form.is_some() || b.height_m.is_none()
}

fn merge_barriers(a: &Area) -> Vec<area::Barrier> {
    let corridor = 1.4;
    let mut source: Vec<_> = a.barriers.iter().chain(a.properties.iter().flat_map(|p| &p.yard.barriers))
        .filter(|b| b.line.len() >= 2 && b.line.iter().all(|p| p.x.is_finite() && p.y.is_finite()))
        .cloned()
        .collect();
    source.sort_by_key(|b| {
        let attrs = b.material.is_some() as u8 + b.form.is_some() as u8 + b.colour.is_some() as u8 + b.height_m.is_some() as u8 + b.base.is_some() as u8;
        let len_cm = (area::geom::line_length(&b.line) * 100.0) as u32;
        std::cmp::Reverse((mapped(b), attrs, len_cm))
    });
    let parallel_near = |a: &[area::Vec2], b: &[area::Vec2], tol: f32| {
        a.windows(2).all(|w| {
            let d = w[1] - w[0];
            let l = d.len();
            if l < 1e-5 { return true }
            let u = d / l;
            (0..=4).all(|i| {
                let p = w[0].lerp(w[1], i as f32 / 4.0);
                b.windows(2).any(|s| {
                    let sb = s[1] - s[0];
                    let sl = sb.len();
                    sl >= 1e-5 && (sb / sl).dot(u).abs() > 0.90 && area::geom::dist_seg(p, s[0], s[1]) < tol
                })
            })
        })
    };
    let mut out: Vec<area::Barrier> = Vec::new();
    for b in source {
        let tol = if mapped(&b) { 0.35 } else { corridor };
        if let Some(existing) = out.iter_mut().find(|e| e.kind == b.kind && parallel_near(&b.line, &e.line, tol)) {
            existing.material = existing.material.or(b.material);
            existing.form = existing.form.or(b.form);
            existing.colour = existing.colour.or(b.colour);
            existing.height_m = existing.height_m.or(b.height_m);
            existing.base = existing.base.or(b.base);
        } else { out.push(b); }
    }
    out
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn synthesizes_bridge_and_steep_slope_guardrails_and_infers_center_markings() {
        let mut a = Area {
            schema: area::SCHEMA.into(),
            place: area::Place { lat: 45.0, lon: 5.0, size_m: 120.0, ..Default::default() },
            ..Default::default()
        };
        let mut elev = Vec::with_capacity(13 * 13);
        for iy in 0..13 {
            for _ix in 0..13 {
                let y = iy as f32 * 10.0;
                let z = if y < 60.0 { 100.0 } else { 100.0 - (y - 60.0) * 0.55 };
                elev.push(Some(z));
            }
        }
        a.terrain = Some(area::Terrain {
            origin: area::Vec2::new(0.0, 0.0),
            spacing_m: 10.0,
            width: 13,
            height: 13,
            elevations_m: elev,
            reference_m: 100.0,
        });
        a.streets.push(area::Street {
            kind: area::StreetKind::Road,
            line: vec![Vec2::new(10.0, 30.0), Vec2::new(110.0, 30.0)],
            width_m: Some(8.0),
            paved: true,
            bridge: true,
            class: Some(StreetClass::Arterial),
            lanes: Some(2),
            ..Default::default()
        });
        a.streets.push(area::Street {
            kind: area::StreetKind::Road,
            line: vec![Vec2::new(10.0, 62.0), Vec2::new(110.0, 62.0)],
            width_m: Some(7.0),
            paved: true,
            class: Some(StreetClass::Collector),
            ..Default::default()
        });
        a.streets.push(area::Street {
            kind: area::StreetKind::Road,
            line: vec![Vec2::new(10.0, 95.0), Vec2::new(110.0, 95.0)],
            width_m: Some(7.0),
            paved: false,
            class: Some(StreetClass::Collector),
            ..Default::default()
        });
        a.barriers.push(area::Barrier {
            kind: BarrierKind::Wall,
            line: vec![Vec2::new(10.0, 26.0), Vec2::new(110.0, 26.0)],
            height_m: Some(1.0),
            material: Some(BarrierMaterial::Stone),
            form: None,
            colour: None,
            base: None,
        });

        let imp = import(&a, false);
        assert_eq!(imp.map.roads[0].center_marking, Some(true));
        assert_eq!(imp.map.roads[1].center_marking, Some(true));
        assert_eq!(imp.map.roads[2].center_marking, Some(false));

        let rails: Vec<&Fence> = imp.firm.iter().filter(|f| f.material == FenceMaterial::GuardRail).collect();
        assert!(rails.iter().any(|f| f.points.iter().all(|p| (p.y - 33.95).abs() < 0.3)), "north bridge edge needs guardrail");
        assert!(!rails.iter().any(|f| f.points.iter().all(|p| (p.y - 26.05).abs() < 0.3)), "south bridge edge has existing barrier within 2 m");
        assert!(rails.iter().any(|f| f.points.iter().any(|p| p.y > 65.0 && p.y < 70.0)), "steep downhill side needs guardrail");
    }
}
