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
    grounds::closed_off(map);
    placing::sanitize_yard_objects(map);
    map.build_index();
    map.spawn = open_ground_spawn(map);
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
    let mut best_clear: Option<(f32, Vec2)> = None;
    let mut best_any: Option<(f32, Vec2)> = None;
    for i in 0..w * h {
        if !best_comp[i] { continue; }
        let p = centre(i % w, i / w);
        let d = p.dist(mid);
        if best_any.is_none_or(|(bd, _)| d < bd) {
            best_any = Some((d, p));
        }
        if best_clear.is_some_and(|(bd, _)| d >= bd) { continue; }
        let mut ok = true;
        m.buildings_near(p, &mut |bi| {
            if ok && sim::map::dist_to_boundary(&m.buildings[bi].footprint, p) <= 1.0 { ok = false; }
        });
        if ok {
            best_clear = Some((d, p));
        }
    }
    best_clear.or(best_any).map_or(m.spawn, |(_, p)| p)
}
