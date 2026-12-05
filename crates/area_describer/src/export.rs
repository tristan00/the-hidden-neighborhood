
use crate::authority::{rank, Attr, SourceKind};
use crate::scene::{self, point_in_polygon, AreaKind, FenceMaterial, PropKind, RoofShape, Scene, Vec2, WalkSides, YardKind};
use crate::{found::Found, reconcile, Observed};
use area::geom::{centroid, dist_to_boundary, line_length, signed_area};

pub fn export(o: &Observed, lat: f64, lon: f64, size: f64, layers: &[Found]) -> area::Area {
    let m = &o.scene;
    let lot_near = |p: Vec2| {
        m.lot_of(p).or_else(|| {
            m.lots.iter().enumerate()
                .map(|(i, l)| (i, dist_to_boundary(&l.outline, p)))
                .filter(|(_, d)| *d < 1.0)
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(i, _)| i)
        })
    };
    let mut props: Vec<area::Property> = m
        .lots
        .iter()
        .enumerate()
        .map(|(i, l)| area::Property {
            id: format!("p{i}"),
            lot: area::Lot {
                boundary: l.outline.clone(),
                area_m2: r2(signed_area(&l.outline).abs()),
                surveyed: l.surveyed,
                residential: l.residential,
                sides: sides(&o.sides[i]),
            },
            buildings: Vec::new(),
            yard: area::Yard { features: Vec::new(), barriers: Vec::new(), trees: Vec::new() },
        })
        .collect();
    let cc = country(lat, lon);
    let (utc_offset_min, observes_dst) = area::timezone_for(lat, lon);
    let mut out = area::Area {
        schema: area::SCHEMA.to_string(),
        describer_version: area::DESCRIBER_VERSION,
        place: area::Place {
            lat,
            lon,
            size_m: size as f32,
            region: m.region.clone(),
            country: cc.map(str::to_string),
            attribution: m.attribution.clone(),
            driving_side: area::driving_side_for(cc),
            speed_unit: area::speed_unit_for(cc),
            utc_offset_min: Some(utc_offset_min),
            observes_dst,
        },
        known: area::Known {
            lot_lines: m.lots.iter().any(|l| l.surveyed),
            yards: o.photo,
            objects: o.objects_seen,
            elevation: o.elevation,
            fixtures: Vec::new(),
            trees: o.trees_seen,
            street_surfaces: layers.iter().any(|l| l.street_surfaces && !l.source.is_modelled()),
            public_trees: layers.iter().any(|l| l.public_trees),
        },
        terrain: o.terrain.clone(),
        streets: streets(m),
        ground: Vec::new(),
        properties: Vec::new(),
        buildings: Vec::new(),
        barriers: Vec::new(),
        trees: Vec::new(),
        fixtures: Vec::new(),
        businesses: Vec::new(),
        features: Vec::new(),
        kerbs: Vec::new(),
        wires: Vec::new(),
        watercourses: Vec::new(),
        demographics: o.demographics.clone(),
        climate: o.climate.clone(),
        ecology: o.ecology.clone(),
        transit: o.transit.clone(),
        civic: o.civic.clone(),
        drainage: None,
    };
    let mut layers: Vec<Found> = layers.to_vec();
    layers.push(o.osm.clone());
    layers.extend(o.yard.clone());
    layers.sort_by(|a, b| rank(b.source, Attr::Geometry).cmp(&rank(a.source, Attr::Geometry)));
    let mut surveyed: Vec<Vec<Vec2>> = layers.iter()
        .filter(|l| !l.source.is_modelled())
        .flat_map(|l| &l.features)
        .map(|f| f.outline.clone())
        .collect();
    surveyed.extend(m.yard_objects.iter().filter(|y| matches!(y.source, SourceKind::Osm | SourceKind::Register)).map(|y| y.outline.clone()));
    for l in layers.iter_mut().filter(|l| l.source.is_modelled()) {
        l.features.retain(|f| !surveyed.iter().any(|s| reconcile::overlap(&f.outline, s) > 0.4));
    }
    let public: Vec<&area::Ground> = layers.iter().filter(|l| l.street_surfaces && !l.source.is_modelled()).flat_map(|l| &l.ground).filter(|g| reconcile::is_street_surface(g.kind)).collect();
    let on_street = |b: &scene::Building| b.kind.is_outbuilding() && !matches!(b.source, SourceKind::Osm | SourceKind::Register) && {
        let c = centroid(&b.footprint);
        public.iter().any(|g| point_in_polygon(c, &g.outline) && !g.holes.iter().any(|h| point_in_polygon(c, h)))
    };
    let mut buildings: Vec<area::Building> = Vec::new();
    let mut initial_src: Vec<[SourceKind; 8]> = Vec::new();
    let mut roof_rgb: Vec<[f32; 3]> = Vec::new();
    for (i, b) in m.buildings.iter().enumerate() {
        if on_street(b) {
            continue;
        }
        let lot_year = m.lot_of(centroid(&b.footprint)).map(|l| m.lots[l].year_built).filter(|&y| y > 0 && !b.kind.is_outbuilding());
        buildings.push(building(i, b, lot_year));
        let year_src = if b.year_built.is_known() { b.year_built.source } else if lot_year.is_some() { SourceKind::Register } else { SourceKind::Default };
        initial_src.push([b.observed_storeys.source, year_src, b.wall.source, b.roof.material.source, b.purpose.source, b.units.source, b.basement.source, b.style.source]);
        roof_rgb.push(o.roof_rgb.get(i).copied().unwrap_or([f32::NAN; 3]));
    }
    reconcile::buildings(&mut buildings, &initial_src, &layers);
    crate::priors::fill_buildings(&mut buildings, m, &roof_rgb, lat, lon, out.place.country.as_deref(), out.climate.as_ref());
    reconcile::streets(&mut out.streets, &layers);
    crate::priors::fill_aadt(&mut out.streets, &buildings, lat, lon, out.place.country.as_deref());
    for b in buildings {
        match m.lot_of(centroid(&b.footprint)) {
            Some(l) => props[l].buildings.push(b),
            None => out.buildings.push(b),
        }
    }
    for p in &mut props {
        p.buildings.sort_by(|a, b| signed_area(&b.footprint).abs().total_cmp(&signed_area(&a.footprint).abs()));
        let home = p.buildings.iter().any(|b| matches!(b.kind, area::BuildingKind::House | area::BuildingKind::Terrace | area::BuildingKind::Apartments));
        let big_other = p.buildings.iter().any(|b| !b.kind.is_outbuilding() && !matches!(b.kind, area::BuildingKind::House | area::BuildingKind::Terrace | area::BuildingKind::Apartments) && signed_area(&b.footprint).abs() >= 300.0);
        if p.lot.residential && !home && big_other {
            p.lot.residential = false;
        }
    }
    let is_pool_water = |poly: &[Vec2]| m.yard_objects.iter().any(|y| matches!(y.kind, YardKind::Pool | YardKind::HotTub) && y.outline.first() == poly.first());
    let mut mapped = m.bare.clone();
    let mut seen: Vec<area::Ground> = m.covered.iter().cloned().map(|mut g| { g.modelled = true; g }).collect();
    for a in &m.areas {
        match &a.ground {
            Some(g) => mapped.push((**g).clone()),
            None if is_pool_water(&a.polygon) => {}
            None => {
                let mut g = area::Ground::new(match a.kind {
                    AreaKind::Park => area::GroundKind::Park,
                    AreaKind::Water => area::GroundKind::Water,
                    AreaKind::Field => area::GroundKind::Field,
                    AreaKind::Wood => area::GroundKind::Wood,
                    AreaKind::Paved => area::GroundKind::Paved,
                    AreaKind::Yard => area::GroundKind::Garden,
                }, a.polygon.clone());
                g.modelled = a.kind == AreaKind::Paved;
                seen.push(g);
            }
        }
    }
    let (ground, cover) = reconcile::ground(&mut layers, mapped, seen, size as f32);
    out.ground = ground;
    const BLOCKING: [u16; 8] = [
        area::GroundKind::Water as u16 + 1,
        area::GroundKind::Wetland as u16 + 1,
        area::GroundKind::Carriageway as u16 + 1,
        area::GroundKind::Footway as u16 + 1,
        area::GroundKind::Cycleway as u16 + 1,
        area::GroundKind::ParkingBay as u16 + 1,
        area::GroundKind::SpeedHump as u16 + 1,
        area::GroundKind::Platform as u16 + 1,
    ];
    let claimed: Vec<&area::Feature> = layers.iter().flat_map(|l| &l.features).collect();
    for y in &m.yard_objects {
        if cover.share(&y.outline, &[], |c| BLOCKING.contains(&c)) > 0.5 {
            continue;
        }
        let kind = feature_kind(y.kind);
        let clashes = claimed.iter().any(|f| {
            let allow = kind == area::FeatureKind::HotTub && matches!(f.kind, area::FeatureKind::Deck | area::FeatureKind::Patio);
            !allow && reconcile::overlap(&y.outline, &f.outline) > 0.5
        });
        if clashes {
            continue;
        }
        let f = area::Feature { kind, outline: y.outline.clone(), height_m: (y.source == SourceKind::Sensor && y.height_m > 0.0).then_some(r2(y.height_m)), colour: y.colour, surface: y.surface };
        if let Some(l) = m.lot_of(centroid(&y.outline)) {
            props[l].yard.features.push(f);
        } else {
            out.features.push(f);
        }
    }
    for f in layers.iter_mut().flat_map(|l| std::mem::take(&mut l.features)) {
        match lot_near(centroid(&f.outline)) {
            Some(l) => props[l].yard.features.push(f),
            None => out.features.push(f),
        }
    }
    let mut lists: Vec<Vec<area::Barrier>> = Vec::new();
    let osm_fences: Vec<area::Barrier> = m.fences.iter().filter(|f| f.source == SourceKind::Osm).filter_map(barrier).collect();
    let other_fences: Vec<area::Barrier> = m.fences.iter().filter(|f| f.source != SourceKind::Osm).filter_map(barrier).collect();
    for l in layers.iter_mut().filter(|l| !l.source.is_modelled()) {
        lists.push(std::mem::take(&mut l.barriers));
    }
    lists.push(osm_fences);
    for l in layers.iter_mut().filter(|l| l.source.is_modelled()) {
        lists.push(std::mem::take(&mut l.barriers));
    }
    lists.push(other_fences);
    for b in reconcile::barriers(lists) {
        match lot_near(b.line[b.line.len() / 2]) {
            Some(l) => props[l].yard.barriers.push(b),
            None => out.barriers.push(b),
        }
    }
    let mut lists: Vec<Vec<area::Tree>> = layers.iter_mut().map(|l| std::mem::take(&mut l.trees)).collect();
    lists.push(m.props.iter().filter(|p| p.kind == PropKind::Tree).map(|t| {
        let (r, h) = o.crowns.iter().find(|c| (c.0.x - t.pos.x).abs() < 0.01 && (c.0.y - t.pos.y).abs() < 0.01).map_or((0.0, 0.0), |c| (c.1, c.2));
        let mut tree = m.observed_trees.iter().find(|v| (v.position.x - t.pos.x).hypot(v.position.y - t.pos.y) < 0.1).cloned().unwrap_or_else(|| area::Tree::at(t.pos));
        tree.height_m = tree.height_m.or((h > 0.0).then_some(r2(h)));
        tree.crown_radius_m = tree.crown_radius_m.or((r > 0.0).then_some(r2(r)));
        tree.leaf_type = tree.leaf_type.or(o.leaves.iter().find(|l| l.0 == t.pos).map(|l| l.1));
        tree
    }).collect());
    for tree in reconcile::trees(lists) {
        match m.lot_of(tree.position) {
            Some(l) => props[l].yard.trees.push(tree),
            None => out.trees.push(tree),
        }
    }
    let mut fixture_lists: Vec<Vec<area::Fixture>> = layers.iter_mut().map(|l| std::mem::take(&mut l.fixtures)).collect();
    if !m.lidar_fixtures.is_empty() {
        fixture_lists.push(m.lidar_fixtures.clone());
    }
    out.fixtures = reconcile::fixtures(fixture_lists);
    out.kerbs = reconcile::kerbs(layers.iter_mut().map(|l| std::mem::take(&mut l.kerbs)).collect());
    out.watercourses = reconcile::watercourses(layers.iter_mut().map(|l| std::mem::take(&mut l.watercourses)).collect());
    for l in &mut layers {
        out.wires.append(&mut l.wires);
        for k in l.complete.drain(..) {
            if !out.known.fixtures.contains(&k) {
                out.known.fixtures.push(k);
            }
        }
        if !l.title.is_empty() && !out.place.attribution.contains(&l.title) {
            out.place.attribution.push_str(&format!("; {}", l.title));
        }
    }
    for s in &m.stores {
        out.businesses.push(area::Business {
            building: format!("b{}", s.building),
            name: s.name.clone(),
            brand: s.brand.clone(),
            brand_wikidata: s.brand_wikidata.clone(),
            category: s.category,
            hours: s.hours_known.then(|| s.hours.days.map(|(a, b)| [a, b])),
            brand_colour: None,
            secondary_colour: None,
            cuisine: s.cuisine.clone(),
            entrance: s.entrance,
            drive_through: s.drive_through,
            outdoor_seating: s.outdoor_seating,
            takeaway: s.takeaway,
        });
    }
    out.properties = props;
    crate::priors::fill_demographics(&mut out);
    crate::priors::fill_ecology(&mut out);
    crate::priors::fill_drainage(&mut out);
    out
}

fn sides(runs: &[crate::sides::SideRun]) -> Vec<area::Side> {
    let mut out: Vec<area::Side> = Vec::new();
    for r in runs {
        let barrier = r.barrier.map(|(h, hedge)| area::SideBarrier { kind: if hedge { area::BarrierKind::Hedge } else { area::BarrierKind::Fence }, height_m: r2(h) });
        if let Some(last) = out.last_mut() {
            if last.barrier == barrier && last.line.last() == Some(&r.a) {
                last.line.push(r.b);
                continue;
            }
        }
        out.push(area::Side { line: vec![r.a, r.b], barrier });
    }
    out
}

pub(crate) fn roof(b: &scene::Building) -> (area::Roof, Option<f32>, Option<f32>) {
    let shape = match b.roof.shape {
        RoofShape::Auto => None,
        RoofShape::Flat => Some(area::RoofShape::Flat),
        RoofShape::Gabled => Some(area::RoofShape::Gable),
        RoofShape::Hipped => Some(area::RoofShape::Hip),
        RoofShape::Skillion => Some(area::RoofShape::Shed),
        RoofShape::Complex => Some(area::RoofShape::Complex),
        RoofShape::HalfHip => Some(area::RoofShape::HalfHip),
        RoofShape::Mansard => Some(area::RoofShape::Mansard),
        RoofShape::Gambrel => Some(area::RoofShape::Gambrel),
        RoofShape::Pyramid => Some(area::RoofShape::Pyramid),
    };
    let d = b.roof.ridge_dir;
    let bearing = (shape != Some(area::RoofShape::Flat) && d.x.hypot(d.y) > 0.1).then(|| (d.x.atan2(d.y).to_degrees().rem_euclid(180.0) * 10.0).round() / 10.0);
    let eaves = b.eave.value.map(r2);
    let ridge = match shape {
        Some(area::RoofShape::Flat) => eaves.or(b.ridge.value.map(r2)),
        _ => b.ridge.value.map(r2).or_else(|| match (eaves, shape) {
            (Some(e), Some(_)) if b.roof.rise_m > 0.0 => Some(r2(e + b.roof.rise_m)),
            _ => None,
        }),
    };
    let (eaves, ridge) = match (eaves, ridge, shape) {
        (Some(e), Some(_), Some(area::RoofShape::Flat)) => (Some(e), Some(e)),
        (Some(e), Some(r), _) if r < e => (Some(e), Some(e)),
        (None, Some(r), Some(area::RoofShape::Flat)) => (Some(r), Some(r)),
        _ => (eaves, ridge),
    };
    let material = b.roof.material.value.filter(|&m| !(m == area::RoofMaterial::ClayTile && shape == Some(area::RoofShape::Flat)));
    (area::Roof { shape, ridge_bearing_deg: bearing, material, colour: b.roof.colour, levels: b.roof.levels }, eaves, ridge)
}

fn building(i: usize, b: &scene::Building, year: Option<u16>) -> area::Building {
    let (roof, eaves_m, ridge_m) = roof(b);
    area::Building {
        id: format!("b{i}"),
        kind: b.kind,
        footprint: b.footprint.clone(),
        holes: b.holes.clone(),
        eaves_m,
        ridge_m,
        storeys: b.observed_storeys.value.or((b.storeys > 0).then_some(b.storeys as f32)),
        roof,
        wall: b.wall.value,
        year_built: b.year_built.value.or(year),
        wall_colour: b.wall_colour,
        roof_faces: b.roof_faces.clone(),
        parts: b.parts.clone(),
        ground_elevation_m: b.ground_elevation_m,
        purpose: b.purpose.value.clone(),
        units: b.units.value,
        basement: b.basement.value,
        style: b.style.value,
        ..Default::default()
    }
}

fn r2(v: f32) -> f32 {
    (v * 100.0).round() / 100.0
}

fn barrier(f: &scene::Fence) -> Option<area::Barrier> {
    if f.points.len() < 2 || line_length(&f.points) < 0.5 {
        return None;
    }
    let (kind, material) = match f.material {
        FenceMaterial::Hedge => (area::BarrierKind::Hedge, None),
        FenceMaterial::Brick => (area::BarrierKind::Wall, Some(area::BarrierMaterial::Brick)),
        FenceMaterial::Stone => (area::BarrierKind::Wall, Some(area::BarrierMaterial::Stone)),
        FenceMaterial::Wood => (area::BarrierKind::Fence, Some(area::BarrierMaterial::Wood)),
        FenceMaterial::Metal => (area::BarrierKind::Fence, Some(area::BarrierMaterial::Metal)),
        FenceMaterial::ChainLink => (area::BarrierKind::Fence, Some(area::BarrierMaterial::ChainLink)),
        FenceMaterial::Wall => (area::BarrierKind::Wall, None),
        FenceMaterial::Retaining => (area::BarrierKind::RetainingWall, None),
        FenceMaterial::GuardRail => (area::BarrierKind::GuardRail, Some(area::BarrierMaterial::Metal)),
        FenceMaterial::TrafficBarrier => (area::BarrierKind::TrafficBarrier, None),
        FenceMaterial::Unknown => (area::BarrierKind::Fence, None),
    };
    Some(area::Barrier { kind, line: f.points.clone(), height_m: (f.height > 0.0).then_some(r2(f.height)), material, form: f.form, colour: f.colour, base: f.base })
}

fn feature_kind(k: YardKind) -> area::FeatureKind {
    use area::FeatureKind as F;
    match k {
        YardKind::Pool => F::Pool,
        YardKind::HotTub => F::HotTub,
        YardKind::Patio => F::Patio,
        YardKind::Driveway => F::Driveway,
        YardKind::Deck => F::Deck,
        YardKind::RaisedBed => F::RaisedBed,
        YardKind::GardenBed => F::GardenBed,
        YardKind::Trampoline => F::Trampoline,
        YardKind::PlaySet => F::PlaySet,
        YardKind::Woodpile => F::Woodpile,
        YardKind::Car => F::Car,
        YardKind::Porch => F::Porch,
        YardKind::Greenhouse => F::Greenhouse,
        YardKind::Shrub => F::Shrub,
    }
}

fn streets(m: &Scene) -> Vec<area::Street> {
    let mut out = Vec::new();
    for (list, kind) in [(&m.roads, area::StreetKind::Road), (&m.alleys, area::StreetKind::Alley), (&m.paths, area::StreetKind::Path), (&m.railways, area::StreetKind::Rail)] {
        for w in list.iter() {
            let kind = match kind {
                area::StreetKind::Road if w.service => area::StreetKind::Service,
                area::StreetKind::Path if w.steps => area::StreetKind::Steps,
                k => k,
            };
            let road = matches!(kind, area::StreetKind::Road | area::StreetKind::Service | area::StreetKind::Alley);
            let (verge_m, sidewalk_m, walk_sides, sidewalk_modelled) = if road {
                w.export_sidewalk()
            } else {
                (None, None, w.walk_sides, false)
            };
            out.push(area::Street {
                kind,
                line: w.points.clone(),
                width_m: w.width_claim.value,
                width_modelled: w.width_claim.is_modelled(),
                sidewalk_modelled,
                verge_m,
                sidewalk_m,
                sidewalk_sides: match walk_sides {
                    WalkSides::Both => area::Sides::Both,
                    WalkSides::Left => area::Sides::Left,
                    WalkSides::Right => area::Sides::Right,
                },
                lit: if w.lit {
                    Some(true)
                } else if w.unlit {
                    Some(false)
                } else {
                    None
                },
                paved: !w.unpaved,
                name: w.name.clone(),
                deck_elevation_m: w.deck_elevation_m,
                bridge: w.bridge,
                foot_access: w.foot_access,
                surface: w.surface,
                oneway: w.oneway,
                lanes: w.lanes,
                center_marking: w.center_marking,
                cycle_lane_sides: w.cycle_lane_sides,
                parking_left: w.parking_left,
                parking_right: w.parking_right,
                class: w.class,
                speed_limit_kph: w.speed_limit_kph,
                smoothness: w.smoothness,
                sidewalk_surface: w.sidewalk_surface,
                handrail: w.handrail,
                aadt: None,
                aadt_modelled: false,
            });
        }
    }
    out
}

pub(crate) fn country(lat: f64, lon: f64) -> Option<&'static str> {
    if crate::swiss::covers(lat, lon) {
        return Some("CH");
    }
    if crate::borders::in_netherlands(lat, lon) {
        return Some("NL");
    }
    area::country_at(lat, lon)
}

pub(crate) fn in_us(lat: f64, lon: f64) -> bool {
    country(lat, lon) == Some("US")
}
