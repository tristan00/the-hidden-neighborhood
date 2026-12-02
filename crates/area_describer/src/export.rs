
use crate::authority::{rank, Attr, SourceKind};
use crate::scene::{self, point_in_polygon, AreaKind, BuildingKind, FenceMaterial, PropKind, RoofShape, Scene, Vec2, WalkSides, WallKind, YardKind};
use crate::{found::Found, reconcile, Observed};
use area::geom::{centroid, dist_to_boundary, line_length, signed_area};

pub fn export(o: &Observed, lat: f64, lon: f64, size: f64, layers: &[Found]) -> area::Area {
    let m = &o.scene;
    let lot_of = |p: Vec2| m.lots.iter().position(|l| point_in_polygon(p, &l.outline));
    let lot_near = |p: Vec2| lot_of(p).or_else(|| m.lots.iter().position(|l| dist_to_boundary(&l.outline, p) < 1.0));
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
    let mut out = area::Area {
        schema: area::SCHEMA.to_string(),
        place: area::Place { lat, lon, size_m: size as f32, region: m.region.clone(), country: country(lat, lon), attribution: m.attribution.clone() },
        known: area::Known {
            lot_lines: m.lots.iter().any(|l| l.surveyed),
            yards: o.photo,
            objects: o.objects_seen,
            elevation: o.elevation,
            fixtures: Vec::new(),
            trees: o.trees_seen,
            street_surfaces: layers.iter().any(|l| l.street_surfaces),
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
    };
    let mut layers: Vec<Found> = layers.to_vec();
    layers.push(o.osm.clone());
    layers.extend(o.yard.clone());
    layers.sort_by(|a, b| rank(b.source, Attr::Geometry).cmp(&rank(a.source, Attr::Geometry)));
    let surveyed: Vec<Vec<Vec2>> = layers.iter()
        .filter(|l| !l.source.is_modelled())
        .flat_map(|l| &l.features)
        .map(|f| f.outline.clone())
        .collect();
    for l in layers.iter_mut().filter(|l| l.source.is_modelled()) {
        l.features.retain(|f| !surveyed.iter().any(|s| reconcile::overlap(&f.outline, s) > 0.4));
    }
    let street_surface = |k: area::GroundKind| matches!(k, area::GroundKind::Carriageway | area::GroundKind::Footway | area::GroundKind::Cycleway | area::GroundKind::ParkingBay | area::GroundKind::SpeedHump | area::GroundKind::Platform);
    let public: Vec<&area::Ground> = layers.iter().filter(|l| l.street_surfaces).flat_map(|l| &l.ground).filter(|g| street_surface(g.kind)).collect();
    let on_street = |b: &scene::Building| b.kind_is_outbuilding() && b.source != scene::Source::Osm && {
        let c = centroid(&b.footprint);
        public.iter().any(|g| point_in_polygon(c, &g.outline) && !g.holes.iter().any(|h| point_in_polygon(c, h)))
    };
    let mut buildings: Vec<area::Building> = Vec::new();
    let mut initial_src: Vec<SourceKind> = Vec::new();
    let mut roof_rgb: Vec<[f32; 3]> = Vec::new();
    for (i, b) in m.buildings.iter().enumerate() {
        if on_street(b) {
            continue;
        }
        let year = lot_of(centroid(&b.footprint)).map(|l| m.lots[l].year_built).filter(|&y| y > 0 && !b.kind_is_outbuilding());
        buildings.push(building(i, b, year));
        let src = match b.source {
            scene::Source::Parcels => SourceKind::Register,
            scene::Source::Lidar => SourceKind::Sensor,
            scene::Source::Osm | scene::Source::Places => SourceKind::Osm,
            scene::Source::Aerial => SourceKind::FineModel,
            scene::Source::Estimated => SourceKind::Prior,
        };
        initial_src.push(src);
        roof_rgb.push(o.roof_rgb.get(i).copied().unwrap_or([f32::NAN; 3]));
    }
    reconcile::buildings(&mut buildings, &initial_src, &layers);
    crate::priors::fill_buildings(&mut buildings, m, &roof_rgb, lat, lon, out.place.country.as_deref());
    reconcile::streets(&mut out.streets, &layers);
    for b in buildings {
        match lot_of(centroid(&b.footprint)) {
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
    let mut seen = m.covered.clone();
    for a in &m.areas {
        match &a.ground {
            Some(g) => mapped.push((**g).clone()),
            None if is_pool_water(&a.polygon) => {}
            None => seen.push(area::Ground::new(match a.kind {
                AreaKind::Park => area::GroundKind::Park,
                AreaKind::Water => area::GroundKind::Water,
                AreaKind::Field => area::GroundKind::Field,
                AreaKind::Wood => area::GroundKind::Wood,
                AreaKind::Paved => area::GroundKind::Paved,
                AreaKind::Yard => area::GroundKind::Garden,
            }, a.polygon.clone())),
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
        let f = area::Feature { kind, outline: y.outline.clone(), height_m: (y.source == scene::Source::Lidar).then_some(r2(y.height_m)), colour: y.colour, surface: y.surface };
        if let Some(l) = lot_of(centroid(&y.outline)) {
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
    let osm_fences: Vec<area::Barrier> = m.fences.iter().filter(|f| f.source == scene::Source::Osm).filter_map(barrier).collect();
    let other_fences: Vec<area::Barrier> = m.fences.iter().filter(|f| f.source != scene::Source::Osm).filter_map(barrier).collect();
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
        match lot_of(tree.position) {
            Some(l) => props[l].yard.trees.push(tree),
            None => out.trees.push(tree),
        }
    }
    out.fixtures = reconcile::fixtures(layers.iter_mut().map(|l| std::mem::take(&mut l.fixtures)).collect());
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
    out
}

fn sides(runs: &[crate::sides::SideRun]) -> Vec<area::Side> {
    let mut out: Vec<area::Side> = Vec::new();
    for r in runs {
        let barrier = r.barrier.map(|(h, hedge)| area::SideBarrier { kind: if hedge { area::BarrierKind::Hedge } else { area::BarrierKind::Fence }, height_m: r2(h) });
        let canopy = r.canopy.map(|c| (c * 100.0).round() / 100.0);
        if let Some(last) = out.last_mut() {
            if last.barrier == barrier && last.canopy == canopy && last.line.last() == Some(&r.a) {
                last.line.push(r.b);
                continue;
            }
        }
        out.push(area::Side { line: vec![r.a, r.b], barrier, canopy });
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
    let bearing = (shape.is_some_and(|s| s != area::RoofShape::Flat) && d.x.hypot(d.y) > 0.1).then(|| (d.x.atan2(d.y).to_degrees().rem_euclid(180.0) * 10.0).round() / 10.0);
    let eaves = b.height_measured.then_some(r2(b.height));
    let ridge = match shape {
        Some(area::RoofShape::Flat) => eaves.or(b.observed_ridge_m.map(r2)),
        _ => b.observed_ridge_m.map(r2).or_else(|| match (eaves, shape) {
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
    let material = b.roof.material.and_then(|m| if m == area::RoofMaterial::ClayTile && shape == Some(area::RoofShape::Flat) { None } else { Some(m) });
    (area::Roof { shape, ridge_bearing_deg: bearing, material, colour: b.roof.colour }, eaves, ridge)
}

fn building(i: usize, b: &scene::Building, year: Option<u16>) -> area::Building {
    let (roof, eaves_m, ridge_m) = roof(b);
    area::Building {
        id: format!("b{i}"),
        kind: match b.kind {
            BuildingKind::House => area::BuildingKind::House,
            BuildingKind::Terrace => area::BuildingKind::Terrace,
            BuildingKind::Apartments => area::BuildingKind::Apartments,
            BuildingKind::Shop => area::BuildingKind::Shop,
            BuildingKind::School => area::BuildingKind::School,
            BuildingKind::Restaurant => area::BuildingKind::Restaurant,
            BuildingKind::Shed => area::BuildingKind::Shed,
            BuildingKind::Garage => area::BuildingKind::Garage,
            BuildingKind::Greenhouse => area::BuildingKind::Greenhouse,
            BuildingKind::Other => area::BuildingKind::Other,
        },
        footprint: b.footprint.clone(),
        holes: b.holes.clone(),
        eaves_m,
        ridge_m,
        storeys: b.observed_storeys.or((b.storeys > 0).then_some(b.storeys as f32)),
        roof,
        wall: b.wall.map(|w| match w {
            WallKind::Brick => area::Wall::Brick,
            WallKind::Stone => area::Wall::Stone,
            WallKind::Concrete => area::Wall::Concrete,
            WallKind::Glass => area::Wall::Glass,
            WallKind::Metal => area::Wall::Metal,
            WallKind::Wood => area::Wall::Wood,
            WallKind::Plaster => area::Wall::Plaster,
        }),
        year_built: b.year_built.or(year),
        wall_colour: b.wall_colour,
        roof_faces: b.roof_faces.clone(),
        ground_elevation_m: b.ground_elevation_m,
        purpose: b.purpose.clone(),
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
            });
        }
    }
    out
}

impl scene::Building {
    pub(crate) fn kind_is_outbuilding(&self) -> bool {
        matches!(self.kind, BuildingKind::Shed | BuildingKind::Garage | BuildingKind::Greenhouse)
    }
}

pub(crate) fn country(lat: f64, lon: f64) -> Option<String> {
    let c = if crate::swiss::covers(lat, lon) {
        "CH"
    } else if crate::borders::in_netherlands(lat, lon) {
        "NL"
    } else if crate::de::state_at(lat, lon).is_some() {
        "DE"
    } else if crate::fr_buildings::covers(lat, lon) {
        "FR"
    } else if crate::gather::in_us(lat, lon) {
        "US"
    } else if (49.5..51.5).contains(&lat) && (2.5..6.1).contains(&lon) {
        "BE"
    } else if (47.6..54.8).contains(&lat) && (6.1..15.1).contains(&lon) && !(lat < 50.4 && lon > 12.6) && !(lat > 52.5 && lon > 14.2) && !(lat < 47.8 && lon > 12.9) {
        "DE"
    } else if (51.4..55.4).contains(&lat) && (-10.6..-6.0).contains(&lon) && !(lat > 54.0 && lon > -8.2) {
        "IE"
    } else if (49.9..60.9).contains(&lat) && (-8.2..1.8).contains(&lon) {
        "GB"
    } else if (41.6..83.0).contains(&lat) && (-141.0..-52.0).contains(&lon) {
        "CA"
    } else if (-44.0..-10.0).contains(&lat) && (112.0..154.0).contains(&lon) {
        "AU"
    } else if (-47.5..-34.0).contains(&lat) && (166.0..179.0).contains(&lon) {
        "NZ"
    } else {
        return None;
    };
    Some(c.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x0: f32, y0: f32, x1: f32, y1: f32) -> Vec<Vec2> {
        vec![Vec2::new(x0, y0), Vec2::new(x1, y0), Vec2::new(x1, y1), Vec2::new(x0, y1)]
    }

    #[test]
    fn yard_objects_survive_on_lawn_and_bare_but_not_on_carriageway_or_driveway() {
        let mut scene = Scene { width: 100.0, height: 100.0, ..Default::default() };
        scene.buildings.push(scene::Building { source: scene::Source::Aerial, ..scene::Building::new(BuildingKind::Shed, rect(12.0, 12.0, 16.0, 16.0), 2.4) });
        for (kind, poly) in [
            (YardKind::RaisedBed, rect(20.0, 20.0, 23.0, 22.0)),
            (YardKind::Trampoline, rect(30.0, 20.0, 33.0, 23.0)),
            (YardKind::HotTub, rect(42.0, 22.0, 44.0, 24.0)),
            (YardKind::RaisedBed, rect(52.0, 22.0, 55.0, 24.0)),
            (YardKind::RaisedBed, rect(62.0, 22.0, 65.0, 24.0)),
        ] {
            scene.yard_objects.push(scene::YardObject { kind, outline: poly, height_m: 0.4, source: scene::Source::Aerial, colour: None, surface: None });
        }
        let yard = Found {
            street_surfaces: true,
            ground: vec![
                area::Ground::new(area::GroundKind::Grass, rect(0.0, 0.0, 35.0, 35.0)),
                area::Ground::new(area::GroundKind::Bare, rect(35.0, 0.0, 50.0, 35.0)),
                area::Ground::new(area::GroundKind::Carriageway, rect(50.0, 0.0, 60.0, 35.0)),
            ],
            features: vec![
                area::Feature { kind: area::FeatureKind::Deck, outline: rect(40.0, 20.0, 46.0, 26.0), height_m: None, colour: None, surface: None },
                area::Feature { kind: area::FeatureKind::Driveway, outline: rect(60.0, 20.0, 68.0, 26.0), height_m: None, colour: None, surface: None },
            ],
            ..Default::default()
        };
        let obs = Observed { scene, crowns: Vec::new(), sides: Vec::new(), photo: true, elevation: None, leaves: Vec::new(), osm: Found::default(), yard: Some(yard), objects_seen: true, terrain: None, trees_seen: false, roof_rgb: Vec::new() };
        let a = export(&obs, 41.0, -70.0, 100.0, &[]);
        assert_eq!(a.buildings.len(), 1);
        let kinds: Vec<area::FeatureKind> = a.features.iter().map(|f| f.kind).collect();
        assert_eq!(kinds.iter().filter(|&&k| k == area::FeatureKind::RaisedBed).count(), 1);
        assert!(kinds.contains(&area::FeatureKind::Trampoline));
        assert!(kinds.contains(&area::FeatureKind::HotTub));
    }
}
