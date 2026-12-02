
pub mod audit;
pub mod access;
pub mod bays;
pub mod boundaries;
pub mod drainage;
pub mod enclosure;
pub mod features;
pub mod fixtures;
pub mod floorplan;
pub mod furnishing;
pub mod fill;
pub mod gamify;
pub mod grading;
pub mod grounds;
pub mod import;
pub mod interior;
pub mod interior_model;
pub mod lots;
pub mod parking;
pub mod parks;
pub mod passages;
pub mod paving;
pub mod placing;
pub mod planting;
pub mod plots;
pub mod png;
pub mod porches;
pub mod roof_completion;
pub mod priors;
pub mod probe;
pub mod stores;
pub mod signage;
pub mod steps;
pub mod street_furniture;
pub mod streets;

#[cfg(test)]
mod tests;

use sim::par;
use sim::progress::{self, Phase};
use sim::map::{MapData, Source, Vec2};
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

pub fn gamify_area(a: &area::Area, seed: u64) -> Result<MapData, Error> {
    let (lat, lon) = (a.place.lat, a.place.lon);
    let walled = fill::walled_at(lat, lon, a.place.country.as_deref());
    progress::at(Phase::Streets, 0.0);
    let import::Imported { mut map, firm, loose, evidence, crowns } = import::import(a, walled);
    let envelopes: Vec<Vec<Vec2>> = map.buildings.iter().map(|b| b.footprint.clone()).chain(map.areas.iter().filter(|a| a.kind == sim::map::AreaKind::Water).map(|a| a.polygon.clone())).collect();
    let origins: Vec<(Vec2, Source)> = crowns.iter().map(|&(p, _, _)| (p, Source::Observed)).collect();
    streets::islands(&mut map);
    drainage::watercourses(&mut map, a);
    let barriers: Vec<(Vec2, Vec2)> = firm.iter().chain(&loose).flat_map(|f| f.points.windows(2).map(|s| (s[0], s[1]))).chain(evidence.sides.iter().flatten().filter(|s| s.barrier.is_some()).flat_map(|s| s.line.windows(2).map(|w| (Vec2::new(w[0].x, w[0].y), Vec2::new(w[1].x, w[1].y))))).collect();
    plots::complete(a, &mut map, &barriers);
    plots::entrances(a, &mut map);
    let seen = paving::interpret(&mut map, a.known.objects);
    let sites = plots::sites(&map);
    lots::alley_aprons(&mut map);
    paving::drives(&mut map, &seen, &sites);
    lots::connect_drives(&mut map);
    lots::garage_drives(&mut map);
    lots::connect_drives(&mut map);
    lots::attached_garages(&mut map, &sites);
    lots::connect_drives(&mut map);
    lots::drop_stranded(&mut map);
    porches::add_porches(&mut map, seed);
    paving::patios(&mut map, &seen, &sites);
    paving::walks(&mut map);
    let options = enclosure::Options { walled, hedged: fill::hedged_at(lat, lon), desert: fill::desert_at(lat, lon), privacy_fenced: fill::privacy_fenced_at(lat, lon), old_rows: streets::old(&map) };
    enclosure::enclose(&mut map, &evidence, &sites, firm, loose, &options);
    if !plots::cadastral(a) {
        let laid: Vec<(Vec2, Vec2)> = map.fences.iter().flat_map(|f| f.points.windows(2).map(|s| (s[0], s[1]))).collect();
        plots::onto_barriers(&mut map, &laid, 0);
    }
    progress::at(Phase::Yards, 0.0);
    grounds::forecourts(&mut map);
    grounds::yards(&mut map, &seen);
    grounds::allotments(&mut map);
    grounds::aisles(&mut map);
    fill::fill_with(&mut map, seed, &fill::FillOptions { observed: a.known.yards, objects: a.known.objects, trees_observed: a.known.trees, elevation: evidence.elevation }, &sites);
    passages::open_passages(&mut map, &envelopes);
    passages::open_houses(&mut map, &envelopes);
    priors::dress_fences(&mut map);
    stores::set_store_entrances(&mut map);
    stores::add_dumpsters(&mut map);
    roof_completion::complete(&mut map);
    features::add_features_with(&mut map, seed, &crowns, &origins);
    for t in &mut map.trees {
        let p = map.props[t.prop as usize].pos;
        for observed in a.trees.iter().chain(a.properties.iter().flat_map(|p| &p.yard.trees)).filter(|t| (t.position.x - p.x).abs() < 0.01 && (t.position.y - p.y).abs() < 0.01) {
            t.leaf_type = t.leaf_type.or(observed.leaf_type);
            t.leaf_cycle = t.leaf_cycle.or(observed.leaf_cycle);
            t.genus = t.genus.or(observed.genus);
            t.species = t.species.take().or_else(|| observed.species.clone());
        }
    }
    priors::evergreens(&mut map);
    let (palm_street, palm_yard) = lots::palm_share_at(lat, lon);
    lots::make_palms(&mut map, palm_street, palm_yard);
    bays::add_bays(&mut map, seed);
    planting::add_planting(&mut map, seed);
    street_furniture::add_street_furniture(&mut map, seed);
    stores::add_benches(&mut map, seed);
    fixtures::crossings(&mut map, a);
    signage::add_mapped(&mut map, a);
    fixtures::add_observed(&mut map, a);
    parks::furnish(&mut map, seed);
    grounds::pools(&mut map);
    drainage::drains(&mut map, a);
    parking::park(&mut map, seed);
    fixtures::details(&mut map, a);
    interior::add_interiors(&mut map, seed);
    lots::doorless_garages(&mut map);
    progress::at(Phase::Doors, 0.0);
    map.place_on_terrain();
    grading::grade(&mut map);
    steps::add_steps(&mut map);
    progress::at(Phase::Doors, 0.2);
    features::ensure_entrances(&mut map);
    grounds::clear(&mut map);
    progress::at(Phase::Doors, 0.9);
    boundaries::prune_gates(&mut map);
    boundaries::prune_stubs(&mut map);
    placing::trees(&mut map, a);
    placing::settle(&mut map);
    access::open_remaining(&mut map);
    progress::at(Phase::Rooms, 0.0);
    furnishing::furnish(&mut map, seed, surveyed_lots(a));
    map.spawn = open_ground_spawn(&map);
    grounds::closed_off(&mut map);
    map.validate().map_err(|e| Error::Invalid(format!("{e:?}")))?;
    Ok(map)
}

pub fn surveyed_lots(a: &area::Area) -> usize {
    a.properties.iter().filter(|p| p.lot.surveyed).count()
}

pub fn test_map(seed: u64) -> MapData {
    let mut m = sim::map::test_map();
    interior::add_interiors(&mut m, seed);
    m
}

pub fn open_ground_spawn(map: &MapData) -> Vec2 {
    let mut m = map.clone();
    m.build_index();
    let (w, h) = (m.width.floor() as i32, m.height.floor() as i32);
    if w <= 0 || h <= 0 {
        return map.spawn;
    }
    let centre = |x: i32, y: i32| Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
    let idx = |x: i32, y: i32| (y * w + x) as usize;
    let mut label = vec![u32::MAX; (w * h) as usize];
    let mut sizes: Vec<u32> = Vec::new();
    let mut stack: Vec<(i32, i32)> = Vec::new();
    for sy in 0..h {
        for sx in 0..w {
            if label[idx(sx, sy)] != u32::MAX || m.is_blocked(centre(sx, sy)) {
                continue;
            }
            let id = sizes.len() as u32;
            let mut n = 0u32;
            label[idx(sx, sy)] = id;
            stack.push((sx, sy));
            while let Some((x, y)) = stack.pop() {
                n += 1;
                for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                    let (nx, ny) = (x + dx, y + dy);
                    if nx < 0 || ny < 0 || nx >= w || ny >= h || label[idx(nx, ny)] != u32::MAX || m.is_blocked(centre(nx, ny)) {
                        continue;
                    }
                    label[idx(nx, ny)] = id;
                    stack.push((nx, ny));
                }
            }
            sizes.push(n);
        }
    }
    let Some(big) = sizes.iter().enumerate().max_by_key(|(i, n)| (**n, std::cmp::Reverse(*i))).map(|(i, _)| i as u32) else {
        return map.spawn;
    };
    let (cx, cy) = (m.width / 2.0, m.height / 2.0);
    let mut best: Option<(f32, Vec2)> = None;
    for y in 0..h {
        for x in 0..w {
            if label[idx(x, y)] == big {
                let p = centre(x, y);
                let d = (p.x - cx).powi(2) + (p.y - cy).powi(2);
                if best.is_none_or(|(bd, _)| d < bd) && m.buildings.iter().all(|b| sim::map::dist_to_boundary(&b.footprint, p) > 1.0) {
                    best = Some((d, p));
                }
            }
        }
    }
    best.map_or(map.spawn, |(_, p)| p)
}
