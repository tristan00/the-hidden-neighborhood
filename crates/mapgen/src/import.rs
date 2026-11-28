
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

pub struct Evidence {
    pub sides: Vec<Vec<area::Side>>,
    pub elevation: bool,
    pub dense: bool,
    pub surveyed_lots: usize,
    pub metadata_conflicts: usize,
}

impl Evidence {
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

    pub fn runs(&self, lot: usize, a: Vec2, b: Vec2) -> Vec<(Vec2, Vec2, f32, bool)> {
        self.along(lot, a, b).into_iter().filter_map(|(p, q, s)| s.barrier.map(|x| (p, q, x.height_m, x.kind == BarrierKind::Hedge))).collect()
    }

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
        terrain: a.terrain.clone().filter(|t| t.valid()),
        buildings: Vec::new(),
        roads: Vec::new(),
        paths: Vec::new(),
        alleys: Vec::new(),
        railways: Vec::new(),
        region: a.place.region.clone(),
        country: a.place.country.clone().unwrap_or_default(),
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
        fixture_details: Vec::new(),
        things: Vec::new(),
        index: Default::default(),
    };
    for s in &a.streets {
        let mut w = Way::new(ring(&s.line), street_width(a, s));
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
        w.deck_elevation_m = s.deck_elevation_m;
        w.bridge = s.bridge;
        w.foot_access = s.foot_access;
        w.name = s.name.clone();
        w.surface = s.surface;
        w.oneway = s.oneway;
        w.lanes = s.lanes;
        w.center_marking = s.center_marking;
        w.cycle_lane_sides = s.cycle_lane_sides;
        w.parking_left = s.parking_left;
        w.parking_right = s.parking_right;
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
    let mut order: Vec<usize> = (0..a.properties.len()).collect();
    order.sort_by_key(|&i| !a.properties[i].lot.surveyed);
    let mut ids: Vec<(String, u32)> = Vec::new();
    let mut crowns = Vec::new();
    let mut sides = Vec::new();
    let add_building = |m: &mut MapData, ids: &mut Vec<(String, u32)>, b: &area::Building| {
        ids.push((b.id.clone(), m.buildings.len() as u32));
        let mut input = b.clone();
        input.kind = complete_kind(a, b);
        let mut generated = building(&input, lat, lon);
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
    let (barriers, metadata_conflicts) = merge_barriers(a);
    for b in &barriers {
        barrier(&mut m, b, walled);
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
        });
    }
    m.stores.sort_by(|x, y| x.building.cmp(&y.building).then(x.name.cmp(&y.name)));
    local_materials(&mut m, a, &ids);
    let surveyed_lots = a.properties.iter().filter(|p| p.lot.surveyed).count();
    let evidence = Evidence { sides, elevation: a.known.elevation.is_some(), dense: a.known.barriers_seen(), surveyed_lots, metadata_conflicts };
    Imported { map: m, evidence, crowns }
}

fn street_width(a: &Area, s: &area::Street) -> f32 {
    if let Some(width) = s.width_m.filter(|w| w.is_finite() && *w > 0.0) { return width; }
    let c = area::geom::centroid(&s.line);
    let public = |w: &area::Street| !matches!(w.foot_access, Some(area::FootAccess::Private | area::FootAccess::Destination | area::FootAccess::No));
    let mut nearby: Vec<_> = a.streets.iter().filter(|w| w.kind == s.kind && public(w) == public(s)).filter_map(|w| w.width_m.filter(|v| v.is_finite() && *v > 0.0).filter(|_| area::geom::dist_to_line(c, &w.line) < 150.0)).collect();
    nearby.sort_by(f32::total_cmp);
    if nearby.len() >= 3 && nearby.last().unwrap() / nearby[0] < 1.7 { return nearby[nearby.len() / 2]; }
    if matches!(s.kind, StreetKind::Road | StreetKind::Service | StreetKind::Alley) {
        if let Some(lanes) = s.lanes.filter(|n| *n > 0) {
            let parking: f32 = [s.parking_left, s.parking_right].into_iter().flatten().map(sim::map::parking_depth).sum();
            return lanes as f32 * 3.0 + parking;
        }
    }
    match s.kind { StreetKind::Road => 6.5, StreetKind::Service => 4.0, StreetKind::Alley => 3.0, StreetKind::Path => 1.5, StreetKind::Rail => 4.0 }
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
        area::BuildingKind::Greenhouse => BuildingKind::Greenhouse,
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
    let shape = b.roof.shape.map_or(RoofShape::Auto, roof_shape);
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
        roof: Roof { shape, rise_m, ridge_dir, source, clay_tile, metal, colour: b.roof.colour },
        storeys: b.storeys.unwrap_or(0.0),
        entrance: None,
        year: b.year_built,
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
        FeatureKind::Porch => YardKind::Porch,
        FeatureKind::Greenhouse => YardKind::Greenhouse,
        FeatureKind::Shrub => YardKind::Shrub,
    }
}

fn feature(m: &mut MapData, f: &area::Feature) {
    let kind = yard_kind(f.kind);
    if matches!(kind, YardKind::Pool | YardKind::HotTub) {
        m.areas.push(MapArea { kind: AreaKind::Water, polygon: ring(&f.outline) });
    }
    m.yard_objects.push(YardObject { colour: f.colour, kind, outline: ring(&f.outline), height_m: f.height_m.unwrap_or(kind.default_height_m()), source: Source::Observed });
}

fn barrier(m: &mut MapData, b: &area::Barrier, walled: bool) {
    let line = ring(&b.line);
    let hedge = b.kind == BarrierKind::Hedge;
    let mid = line[line.len() / 2];
    let front = m.roads.iter().any(|w| sim::map::dist_to_way(mid, w) < w.width * 0.5 + w.verge_m + w.walk_m + 7.0);
    let in_park = m.areas.iter().any(|a| a.kind == AreaKind::Park && (sim::map::point_in_polygon(mid, &a.polygon) || sim::map::dist_to_boundary(&a.polygon, mid) < 1.5))
        && !m.lots.iter().any(|l| l.residential && sim::map::point_in_polygon(mid, &l.outline));
    let material = match (b.kind, b.material) {
        (BarrierKind::Hedge, _) => FenceMaterial::Hedge,
        (_, Some(BarrierMaterial::Wood)) => FenceMaterial::Wood,
        (_, Some(BarrierMaterial::Metal)) => FenceMaterial::Metal,
        (_, Some(BarrierMaterial::ChainLink)) => FenceMaterial::ChainLink,
        (_, Some(BarrierMaterial::Brick)) => FenceMaterial::Brick,
        (_, Some(BarrierMaterial::Stone)) => FenceMaterial::Stone,
        (BarrierKind::Wall, None) => if walled { FenceMaterial::Stone } else { FenceMaterial::Brick },
        (BarrierKind::Fence, None) if in_park => FenceMaterial::Metal,
        (BarrierKind::Fence, None) => priors::fence_material(&m.region, b.height_m.unwrap_or(1.5), front, walled),
    };
    let h = b.height_m.unwrap_or(if in_park && material == FenceMaterial::Metal { 1.1 } else { priors::barrier_height(material) });
    let on = |p: Vec2| m.fences.iter().filter(|f| (f.material == FenceMaterial::Hedge) == hedge && f.material == material && f.form == b.form && f.colour == b.colour && f.base == b.base && (f.height - h).abs() < 0.25).any(|f| f.points.windows(2).any(|w| dist_seg(p, w[0], w[1]) <= 0.3));
    if line.windows(2).flat_map(|w| (0..=4).map(move |k| Vec2::new(w[0].x + (w[1].x - w[0].x) * k as f32 / 4.0, w[0].y + (w[1].y - w[0].y) * k as f32 / 4.0))).all(on) { return; }
    let mut f = Fence::of(line.clone(), if material == FenceMaterial::Hedge { h.max(1.0) } else { h }, material);
    f.form = b.form;
    f.colour = b.colour;
    f.base = b.base;
    f.source = Source::Observed;
    if material == FenceMaterial::Hedge {
        f.top_width_cm = 0.0;
        hedge_markers(m, &line);
    }
    m.fences.push(f);
}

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
    if let Some((_, radius, height)) = crowns.iter_mut().find(|(p, _, _)| (p.x - t.position.x).abs() < 0.01 && (p.y - t.position.y).abs() < 0.01) {
        if *radius <= 0.0 { *radius = t.crown_radius_m.unwrap_or(0.0); }
        if *height <= 0.0 { *height = t.height_m.unwrap_or(0.0); }
        return;
    }
    m.props.push(Prop { kind: PropKind::Tree, pos: v(t.position) });
    crowns.push((v(t.position), t.crown_radius_m.unwrap_or(0.0), t.height_m.unwrap_or(0.0)));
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

fn local_materials(m: &mut MapData, a: &Area, ids: &[(String, u32)]) {
    let sources: Vec<_> = a.buildings.iter().chain(a.properties.iter().flat_map(|p| &p.buildings)).collect();
    let observed: Vec<_> = sources.iter().filter(|b| b.wall.is_some() && !b.kind.is_outbuilding()).filter_map(|b| {
        ids.iter().find(|(id, _)| id == &b.id).map(|(_, i)| (b.kind, area::geom::centroid(&b.footprint), m.buildings[*i as usize].wall))
    }).collect();
    for b in sources.iter().filter(|b| b.wall.is_none() && !b.kind.is_outbuilding()) {
        let p = area::geom::centroid(&b.footprint);
        let nearby: Vec<_> = observed.iter().filter(|(kind, q, _)| *kind == b.kind && (p.x - q.x).hypot(p.y - q.y) < 100.0).collect();
        if nearby.len() < 3 { continue; }
        let Some(wall) = nearby.iter().map(|(_, _, w)| *w).find(|w| nearby.iter().filter(|(_, _, other)| w == other).count() * 4 >= nearby.len() * 3) else { continue; };
        if let Some((_, i)) = ids.iter().find(|(id, _)| id == &b.id) {
            let target = &mut m.buildings[*i as usize];
            target.wall = wall;
            if b.roof.material.is_none() && target.roof.shape != RoofShape::Flat {
                target.roof.clay_tile = priors::clay_tile(wall, a.place.lat, a.place.lon, p.x, p.y);
            }
        }
    }
}
