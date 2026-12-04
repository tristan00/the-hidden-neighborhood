pub mod audit;
pub(crate) mod access;
pub(crate) mod bays;
pub(crate) mod boundaries;
pub(crate) mod drainage;
pub(crate) mod enclosure;
pub(crate) mod features;
pub(crate) mod fill;
pub(crate) mod fixtures;
pub mod floorplan;
pub(crate) mod furnishing;
pub mod gamify;
pub(crate) mod grading;
pub(crate) mod grounds;
pub(crate) mod import;
pub(crate) mod interior;
pub(crate) mod interior_model;
pub(crate) mod lots;
pub(crate) mod parking;
pub(crate) mod parks;
pub(crate) mod passages;
pub(crate) mod paving;
pub(crate) mod placing;
pub(crate) mod planting;
pub mod plots;
pub mod png;
pub(crate) mod porches;
pub(crate) mod priors;
pub mod probe;
pub(crate) mod roof_completion;
pub(crate) mod signage;
pub(crate) mod steps;
pub mod stores;
pub(crate) mod street_furniture;
pub(crate) mod streets;
pub(crate) mod verticality;

#[cfg(test)]
mod tests;

use sim::map::{MapData, Source, Vec2};
use sim::progress::{self, Phase};
use std::fmt;

pub use fill::DEFAULT_SEED;

pub const TEST_MAP_NAME: &str = "test-map";

#[derive(Clone, Debug, PartialEq)]
pub enum Error {
    Area(String),
    Invalid(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Area(m) => write!(f, "cannot read the area: {m}"),
            Error::Invalid(m) => write!(f, "generated map is invalid: {m}"),
        }
    }
}

impl std::error::Error for Error {}

struct StageContext {
    envelopes: Vec<Vec<Vec2>>,
    crowns: Vec<(Vec2, f32, f32)>,
    origins: Vec<(Vec2, Source)>,
    evidence: import::Evidence,
    seen: paving::Seen,
    sites: Vec<plots::Site>,
}

pub fn gamify_area(a: &area::Area, seed: u64) -> Result<MapData, Error> {
    let (mut map, ctx) = stage_import_and_parcels(a, seed);
    stage_yards_and_features(&mut map, a, seed, &ctx);
    stage_streetscape(&mut map, a, seed);
    stage_terrain_access_and_settle(&mut map, a, seed);
    stage_finalize(&mut map, a, seed)?;
    Ok(map)
}

fn stage_import_and_parcels(a: &area::Area, seed: u64) -> (MapData, StageContext) {
    let (walled, hedged, privacy_fenced) = fill::enclosure_hints(a);
    progress::at(Phase::Streets, 0.0);
    let import::Imported { mut map, firm, loose, evidence, crowns } = import::import(a, walled);
    let origins: Vec<(Vec2, Source)> = crowns.iter().map(|&(p, _, _)| (p, Source::Observed)).collect();
    streets::islands(&mut map);
    drainage::watercourses(&mut map, a);
    let envelopes: Vec<Vec<Vec2>> = map
        .buildings
        .iter()
        .map(|b| b.footprint.clone())
        .chain(map.areas.iter().filter(|a| a.kind == sim::map::AreaKind::Water).map(|a| a.polygon.clone()))
        .collect();
    let barriers: Vec<(Vec2, Vec2)> = firm
        .iter()
        .chain(&loose)
        .flat_map(|f| f.points.windows(2).map(|s| (s[0], s[1])))
        .chain(evidence.sides.iter().flatten().filter(|s| s.barrier.is_some()).flat_map(|s| s.line.windows(2).map(|w| (w[0], w[1]))))
        .collect();
    plots::complete(a, &mut map, &barriers);
    plots::entrances(a, &mut map);
    let seen = paving::interpret(&mut map, a.known.objects);
    let sites = plots::sites(&map);
    lots::alley_aprons(&mut map);
    paving::drives(&mut map, &seen, &sites);
    lots::garage_drives(&mut map);
    lots::attached_garages(&mut map, &sites);
    lots::connect_drives(&mut map);
    lots::drop_stranded(&mut map);
    porches::add_porches(&mut map, seed);
    paving::patios(&mut map, &seen, &sites);
    paving::walks(&mut map);
    let options = enclosure::Options {
        walled,
        hedged,
        desert: map.is_arid(),
        privacy_fenced,
        old_rows: streets::old(&map),
    };
    enclosure::enclose(&mut map, &evidence, &sites, firm, loose, &options);
    if !plots::cadastral(a) {
        let laid: Vec<(Vec2, Vec2)> = map.fences.iter().flat_map(|f| f.points.windows(2).map(|s| (s[0], s[1]))).collect();
        plots::onto_barriers(&mut map, &laid, 0);
    }
    (map, StageContext { envelopes, crowns, origins, evidence, seen, sites })
}

fn stage_yards_and_features(map: &mut MapData, a: &area::Area, seed: u64, ctx: &StageContext) {
    progress::at(Phase::Yards, 0.0);
    grounds::forecourts(map);
    grounds::yards(map, &ctx.seen);
    grounds::allotments(map);
    grounds::aisles(map);
    fill::fill_with(
        map,
        seed,
        &fill::FillOptions {
            observed: a.known.yards,
            objects: a.known.objects,
            trees_observed: a.known.trees,
            public_trees_observed: a.known.public_trees,
            elevation: ctx.evidence.elevation,
        },
        &ctx.sites,
    );
    passages::open_passages(map, &ctx.envelopes);
    passages::open_houses(map, &ctx.envelopes);
    priors::dress_fences(map);
    stores::set_store_entrances(map);
    stores::add_dumpsters(map);
    stores::add_back_of_house(map, seed);
    roof_completion::complete(map);
    features::add_features_with(map, seed, &ctx.crowns, &ctx.origins);
    features::enrich_trees(map, a);
    priors::evergreens(map);
    let (palm_street, palm_yard) = lots::palm_shares(a);
    lots::make_palms(map, palm_street, palm_yard);
    bays::add_bays(map, seed);
    verticality::add_verticality(map, seed);
    planting::add_planting(map, seed);
}

fn stage_streetscape(map: &mut MapData, a: &area::Area, seed: u64) {
    street_furniture::add_street_furniture(map, seed);
    stores::add_benches(map, seed);
    fixtures::crossings(map, a);
    signage::add_mapped(map, a);
    fixtures::add_observed(map, a);
    parks::furnish(map, seed);
    grounds::pools(map);
    parking::park(map, seed);
    fixtures::details(map, a);
}

fn stage_terrain_access_and_settle(map: &mut MapData, a: &area::Area, seed: u64) {
    progress::at(Phase::Doors, 0.0);
    grounds::clear(map);
    map.place_on_terrain();
    grading::grade(map);
    drainage::drains(map, a);
    steps::add_steps(map);
    progress::at(Phase::Doors, 0.2);
    features::ensure_entrances(map);
    fill::cut_fences_on_streets(map);
    access::open_remaining(map);
    progress::at(Phase::Doors, 0.9);
    boundaries::prune_gates(map);
    boundaries::prune_stubs(map);
    placing::trees(map, a);
    placing::settle(map);
    fixtures::synthesize_wires(map);
    interior::add_interiors(map, seed);
    lots::doorless_garages(map);
}

fn stage_finalize(map: &mut MapData, a: &area::Area, seed: u64) -> Result<(), Error> {
    progress::at(Phase::Rooms, 0.0);
    furnishing::furnish(map, seed, surveyed_lots(a));
    map.spawn = open_ground_spawn(map);
    grounds::closed_off(map);
    placing::sanitize_yard_objects(map);
    map.validate().map_err(|e| Error::Invalid(format!("{e:?}")))
}

pub fn surveyed_lots(a: &area::Area) -> usize {
    a.properties.iter().filter(|p| p.lot.surveyed).count()
}

pub fn test_map(seed: u64) -> MapData {
    let mut m = sim::map::test_map();
    interior::add_interiors(&mut m, seed);
    m
}

pub(crate) fn open_ground_spawn(m: &MapData) -> Vec2 {
    let (w, h) = (m.width.floor() as usize, m.height.floor() as usize);
    if w == 0 || h == 0 {
        return m.spawn;
    }
    let centre = |x: usize, y: usize| Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
    let mut seen = vec![false; w * h];
    let mut best_comp: Vec<bool> = Vec::new();
    let mut best_n = 0usize;
    for sy in 0..h {
        for sx in 0..w {
            if seen[sy * w + sx] || m.is_blocked(centre(sx, sy)) { continue }
            let comp = area::geom::flood_fill(w, h, |x, y| !seen[y * w + x] && !m.is_blocked(centre(x, y)), (sx, sy));
            let mut n = 0usize;
            for (i, &hit) in comp.iter().enumerate() {
                if hit { seen[i] = true; n += 1; }
            }
            if n > best_n { best_n = n; best_comp = comp; }
        }
    }
    if best_n == 0 { return m.spawn }
    let mid = Vec2::new(m.width * 0.5, m.height * 0.5);
    (0..w * h).filter(|&i| best_comp[i]).map(|i| centre(i % w, i / w))
        .filter(|&p| m.buildings.iter().all(|b| sim::map::dist_to_boundary(&b.footprint, p) > 1.0))
        .min_by(|a, b| (a.dist(mid)).total_cmp(&b.dist(mid)))
        .unwrap_or(m.spawn)
}

#[cfg(test)]
mod parity_tests {
    use super::*;

    #[test]
    fn from_area_represents_extended_area_schema() {
        let sq = |x: f32, y: f32, s: f32| vec![area::Vec2::new(x, y), area::Vec2::new(x + s, y), area::Vec2::new(x + s, y + s), area::Vec2::new(x, y + s)];
        let mut a = area::Area {
            schema: area::SCHEMA.into(),
            place: area::Place { lat: 37.0, lon: -122.0, size_m: 120.0, region: "us_ca".into(), country: Some("US".into()), attribution: String::new() },
            ..Default::default()
        };
        a.streets.push(area::Street {
            kind: area::StreetKind::Road,
            line: vec![area::Vec2::new(5.0, 60.0), area::Vec2::new(115.0, 60.0)],
            width_m: Some(8.0),
            paved: true,
            name: Some("Oak Ave".into()),
            class: Some(area::StreetClass::Residential),
            speed_limit_kph: Some(40),
            smoothness: Some(area::Smoothness::Good),
            ..Default::default()
        });
        a.streets.push(area::Street {
            kind: area::StreetKind::Steps,
            line: vec![area::Vec2::new(20.0, 45.0), area::Vec2::new(20.0, 52.0)],
            width_m: Some(2.0),
            paved: true,
            handrail: Some(true),
            ..Default::default()
        });
        a.ground.push(area::Ground { kind: area::GroundKind::Platform, outline: sq(10.0, 80.0, 12.0), name: Some("Stop A".into()), height_m: Some(0.4), ..Default::default() });
        a.ground.push(area::Ground { kind: area::GroundKind::Shrubs, outline: sq(30.0, 80.0, 8.0), leaf_type: Some(area::LeafType::Broadleaved), ..Default::default() });
        a.ground.push(area::Ground { kind: area::GroundKind::CarPark, outline: sq(50.0, 80.0, 14.0), capacity: Some(12), ..Default::default() });
        let mut b = area::Building {
            id: "b1".into(),
            kind: area::BuildingKind::Shop,
            footprint: sq(60.0, 15.0, 16.0),
            holes: vec![sq(66.0, 21.0, 4.0)],
            eaves_m: Some(6.0),
            storeys: Some(2.0),
            entrances: vec![
                area::Entrance { position: area::Vec2::new(68.0, 31.0), main: true },
                area::Entrance { position: area::Vec2::new(68.0, 15.0), main: false },
            ],
            parts: vec![area::BuildingPart { outline: sq(62.0, 17.0, 6.0), storeys: Some(3.0), base_m: Some(0.0), top_m: Some(9.5), roof: Default::default() }],
            ..Default::default()
        };
        b.roof.shape = Some(area::RoofShape::Flat);
        a.buildings.push(b);
        a.features.push(area::Feature { kind: area::FeatureKind::Canopy, outline: sq(85.0, 20.0, 5.0), height_m: Some(3.0), colour: None, surface: None });
        a.trees.push(area::Tree { position: area::Vec2::new(40.0, 25.0), height_m: Some(9.0), crown_radius_m: Some(3.0), trunk_diameter_m: Some(0.6), leaf_type: None, leaf_cycle: None, genus: None, species: None });
        let mut xing = area::Fixture::at(area::FixtureKind::Crossing, area::Vec2::new(50.0, 60.0));
        xing.crossing = Some(area::Crossing { markings: Some(area::CrossingMarkings::Marked), signals: Some(true), island: Some(true), tactile: Some(true), raised: None, kerb: Some(area::KerbKind::Flush) });
        a.fixtures.push(xing);
        a.fixtures.push(area::Fixture::at(area::FixtureKind::MiniRoundabout, area::Vec2::new(95.0, 60.0)));
        a.kerbs.push(area::Kerb { line: vec![area::Vec2::new(10.0, 56.0), area::Vec2::new(40.0, 56.0)], kind: Some(area::KerbKind::Raised) });
        a.wires.push(area::Wire { line: vec![area::Vec2::new(10.0, 50.0), area::Vec2::new(40.0, 50.0)], kind: area::WireKind::Power });
        a.watercourses.push(area::Watercourse { kind: area::WatercourseKind::Stream, line: vec![area::Vec2::new(10.0, 105.0), area::Vec2::new(60.0, 105.0)], width_m: Some(2.0), culvert: false, name: Some("Creek".into()) });
        a.watercourses.push(area::Watercourse { kind: area::WatercourseKind::Stream, line: vec![area::Vec2::new(70.0, 105.0), area::Vec2::new(110.0, 105.0)], width_m: Some(2.0), culvert: true, name: None });

        let m = gamify_area(&a, DEFAULT_SEED).expect("map builds");
        assert!(m.roads.iter().any(|w| w.speed_limit_kph == Some(40) && w.smoothness == Some(area::Smoothness::Good)));
        assert!(m.paths.iter().any(|w| w.handrail));
        assert!(m.areas.iter().any(|ar| ar.kind == sim::map::AreaKind::Platform && ar.name.as_deref() == Some("Stop A") && ar.height_m == Some(0.4)));
        assert!(m.areas.iter().any(|ar| ar.kind == sim::map::AreaKind::Shrubs && ar.leaf_type == Some(area::LeafType::Broadleaved)));
        assert!(m.areas.iter().any(|ar| ar.kind == sim::map::AreaKind::CarPark && ar.capacity == Some(12)));
        assert!(m.buildings.iter().any(|bd| !bd.holes.is_empty() && !bd.parts.is_empty() && !bd.secondary_entrances.is_empty()));
        assert!(m.yard_objects.iter().any(|y| y.kind == sim::map::YardKind::Canopy));
        assert!(m.trees.iter().any(|t| (t.trunk_radius_m - 0.3).abs() < 0.05));
        assert!(m.crossings.iter().any(|c| c.island && c.tactile && c.signals));
        assert!(m.props.iter().any(|p| p.kind == sim::map::PropKind::Fixture(sim::map::FixtureKind::MiniRoundabout)));
        assert!(!m.kerbs.is_empty());
        assert!(!m.wires.is_empty());
        assert!(m.areas.iter().any(|ar| ar.kind == sim::map::AreaKind::Water && ar.name.as_deref() == Some("Creek")));
        assert!(m.drain_nodes.iter().any(|n| n.kind == sim::map::DrainNodeKind::CulvertPortal && (n.pos.x - 70.0).hypot(n.pos.y - 105.0) < 4.0));
        assert!(m.drain_pipes.iter().any(|p| p.kind == sim::map::DrainPipeKind::Culvert));
        assert!(m.drain_nodes.iter().filter(|n| n.kind == sim::map::DrainNodeKind::CurbInlet).count() >= 2);
        assert!(m.drain_pipes.iter().any(|p| p.kind == sim::map::DrainPipeKind::Lateral));
    }
}
