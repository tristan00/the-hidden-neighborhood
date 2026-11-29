
pub mod audit;
pub mod access;
pub mod bays;
pub mod features;
pub mod fixtures;
pub mod floorplan;
pub mod furnishing;
pub mod fill;
pub mod gamify;
pub mod import;
pub mod interior;
pub mod lots;
pub mod parking;
pub mod passages;
pub mod planting;
pub mod png;
pub mod porches;
pub mod roof_completion;
pub mod priors;
pub mod probe;
pub mod stores;
pub mod signage;
pub mod steps;
pub mod street_furniture;

#[cfg(test)]
mod tests;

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
    let import::Imported { mut map, evidence, crowns } = import::import(a, walled);
    let envelopes: Vec<Vec<Vec2>> = map.buildings.iter().map(|b| b.footprint.clone()).chain(map.areas.iter().filter(|a| a.kind == sim::map::AreaKind::Water).map(|a| a.polygon.clone())).collect();
    let origins: Vec<(Vec2, Source)> = crowns.iter().map(|&(p, _, _)| (p, Source::Observed)).collect();
    porches::add_porches(&mut map, seed);
    lots::alley_aprons(&mut map);
    lots::street_drives(&mut map);
    lots::connect_drives(&mut map);
    let generated_from = map.buildings.len();
    let opts = fill::FillOptions {
        observed: a.known.yards,
        trees_observed: a.known.trees,
        evidence: Some(&evidence),
        walled,
        hedged: fill::hedged_at(lat, lon),
        desert: fill::desert_at(lat, lon),
        privacy_fenced: fill::privacy_fenced_at(lat, lon),
    };
    fill::fill_with(&mut map, seed, &opts);
    lots::garage_drives(&mut map, generated_from);
    fill::drop_fences_in_hedges(&mut map);
    fill::open_driveways(&mut map);
    fill::cut_fences_in_buildings(&mut map);
    fill::cut_fences_on_carriageways(&mut map);
    lots::front_boundaries_with(&mut map, seed, Some(&evidence), walled);
    fill::add_measured_sides(&mut map, &evidence, walled);
    let before: Vec<Vec<Vec2>> = map.buildings.iter().map(|b| b.footprint.clone()).collect();
    passages::open_passages(&mut map, &envelopes);
    passages::open_houses(&mut map, &envelopes);
    fill::heal_fences(&mut map, &before);
    fill::continue_lot_line_fences(&mut map);
    fill::join_fence_ends(&mut map);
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
        }
    }
    priors::evergreens(&mut map);
    let (palm_street, palm_yard) = lots::palm_share_at(lat, lon);
    lots::make_palms(&mut map, palm_street, palm_yard);
    bays::add_bays(&mut map, seed);
    planting::add_planting(&mut map, seed);
    street_furniture::add_street_furniture(&mut map, seed);
    stores::add_benches(&mut map, seed);
    signage::add_mapped(&mut map, a);
    fixtures::add_observed(&mut map, a);
    parking::park(&mut map, seed);
    fixtures::details(&mut map, a);
    interior::add_interiors(&mut map, seed);
    map.place_on_terrain();
    steps::add_steps(&mut map);
    features::ensure_entrances(&mut map, seed);
    furnishing::furnish(&mut map, seed, surveyed_lots(a));
    map.spawn = open_ground_spawn(&map);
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
                if best.is_none_or(|(bd, _)| d < bd) {
                    best = Some((d, p));
                }
            }
        }
    }
    best.map_or(map.spawn, |(_, p)| p)
}
