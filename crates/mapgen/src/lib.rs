//! Turn a described place into a game: [`gamify_area`] makes the `sim::map::MapData` an animal plays on from an
//! [`area::Area`] (what `area_describer` found there), and [`gamify::gamify`] plans its people's week. mapgen never
//! looks at the world itself. It only adds what play needs and the description cannot give:
//!
//! * what no survey showed: lot lines' fences at the local rates, what a back yard usually holds where the survey
//!   of that lot does not show it, drives to every garage, parked cars, street furniture no city records, porches,
//!   bay windows, foundation planting;
//! * what no survey can see: fence gaps and holes, garden entrances, drainpipes, roof-to-roof jumps, passages
//!   through blocks, every building's inside;
//! * the regional habits for values the description leaves unknown (wall and roof materials, heights).
//!
//! The same area and seed always give the same map (`MapData::content_hash`).

pub mod audit;
pub mod bays;
pub mod features;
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
pub mod priors;
pub mod stores;
pub mod signage;
pub mod street_furniture;

use sim::map::{MapData, PropKind, Source, Vec2};
use std::fmt;

pub use fill::DEFAULT_SEED;

pub const TEST_MAP_NAME: &str = "test-map";

#[derive(Clone, Debug, PartialEq)]
pub enum Error {
    /// The area could not be read.
    Area(String),
    /// The generated map failed `MapData::validate`.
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

/// The game map for a described place, deterministically from `seed`.
pub fn gamify_area(a: &area::Area, seed: u64) -> Result<MapData, Error> {
    let (lat, lon) = (a.place.lat, a.place.lon);
    let walled = fill::walled_at(lat, lon, a.place.country.as_deref());
    let import::Imported { mut map, evidence, crowns } = import::import(a, walled);
    // Every tree the area lists is real: measured where it has a height, mapped or photographed where not.
    let origins: Vec<(Vec2, Source)> = crowns.iter().map(|&(p, _, h)| (p, if h > 0.0 { Source::Lidar } else { Source::Aerial })).collect();
    if a.known.elevation.is_none() {
        porches::add_porches(&mut map, seed);
    }
    lots::alley_aprons(&mut map);
    lots::street_drives(&mut map);
    lots::connect_drives(&mut map);
    let generated_from = map.buildings.len();
    let opts = fill::FillOptions {
        observed: a.known.yards,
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
    lots::front_boundaries_with(&mut map, seed, Some(&evidence));
    fill::add_measured_sides(&mut map, &evidence, walled);
    let before: Vec<Vec<Vec2>> = map.buildings.iter().map(|b| b.footprint.clone()).collect();
    passages::open_passages(&mut map);
    passages::open_houses(&mut map);
    fill::heal_fences(&mut map, &before);
    stores::add_dumpsters(&mut map);
    features::add_features_with(&mut map, seed, &crowns, &origins);
    let (palm_street, palm_yard) = lots::palm_share_at(lat, lon);
    lots::make_palms(&mut map, palm_street, palm_yard);
    parking::park(&mut map, seed);
    bays::add_bays(&mut map, seed);
    planting::add_planting(&mut map, seed);
    street_furniture::add_street_furniture(&mut map, seed);
    // The traffic control the map source records: real stop and give-way signs, signals and crossings.
    signage::add_mapped(&mut map, a);
    // Street lights and hydrants a city records replace the generated ones of their kind.
    for kind in &a.known.fixtures {
        let pk = match kind {
            area::FixtureKind::StreetLight => PropKind::Streetlamp,
            area::FixtureKind::Hydrant => PropKind::Hydrant,
            // Signage is never complete, so never listed as known (see `signage`).
            _ => continue,
        };
        map.props.retain(|p| p.kind != pk);
        map.props.extend(a.fixtures.iter().filter(|f| f.kind == *kind).map(|f| sim::map::Prop { kind: pk, pos: Vec2::new(f.position.x, f.position.y) }));
    }
    features::ensure_entrances(&mut map, seed);
    interior::add_interiors(&mut map, seed);
    map.spawn = open_ground_spawn(&map);
    map.validate().map_err(|e| Error::Invalid(format!("{e:?}")))?;
    Ok(map)
}

/// How many of a gamified map's lots are surveyed parcels (they come first): the rest were estimated.
pub fn surveyed_lots(a: &area::Area) -> usize {
    a.properties.iter().filter(|p| p.lot.surveyed).count()
}

/// The hand-made test map, with its interiors.
pub fn test_map(seed: u64) -> MapData {
    let mut m = sim::map::test_map();
    interior::add_interiors(&mut m, seed);
    m
}

/// Where a new animal starts: the walkable spot nearest the centre of the map that lies in the largest
/// connected stretch of open ground. The centre itself can be a walled-in courtyard (the Berlin extract's was:
/// 344 free square metres, no water or food within reach, so every run died of thirst), or a pocket cut off
/// from most of the neighbourhood by buildings and water.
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
