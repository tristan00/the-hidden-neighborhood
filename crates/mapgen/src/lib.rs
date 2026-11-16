//! Map generation: OpenStreetMap (Overpass, cached or bundled) -> `sim::map::MapData`.
//!
//! * [`load_bundled`] builds a map offline from a bundled extract (or the hand-made test map).
//! * [`map_for_latlon`] builds a ~600 m neighbourhood around any lat/lon, fetching from Overpass
//!   once and caching the response on disk.
//! * Building the same extract always yields the same `MapData::content_hash()`.
//!
//! After the import, [`fill::fill`] adds deterministic procedural fill where OSM runs out (yards,
//! fences, sheds, decks, bins, drains, streetlights, ...) from a seed; see `fill.rs`.

pub mod build;
pub mod fill;
pub mod passages;
pub mod fetch;
pub mod geocode;
pub mod json;
pub mod osm;
pub mod osmxml;
pub mod place;
pub mod png;
pub mod presets;
pub mod region;

use sim::map::MapData;
use std::fmt;
use std::path::Path;

pub use build::BuildReport;

pub const TEST_MAP_NAME: &str = "test-map";

/// Attribution string stored in every imported map and shown in-game.
pub const OSM_ATTRIBUTION: &str =
    "Map data \u{a9} OpenStreetMap contributors, available under the Open Database Licence (ODbL) - openstreetmap.org/copyright";

#[derive(Clone, Debug, PartialEq)]
pub enum MapgenError {
    /// No map is known by that name.
    UnknownMap(String),
    /// Bad lat/lon.
    BadPlace(String),
    /// The OSM data could not be parsed.
    Parse(String),
    /// Network / cache failure.
    Fetch(String),
    /// The generated map failed `MapData::validate`.
    Invalid(String),
}

impl fmt::Display for MapgenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MapgenError::UnknownMap(n) => {
                let names: Vec<&str> = presets::PRESETS.iter().map(|p| p.name).collect();
                write!(f, "unknown map '{n}' (available: {TEST_MAP_NAME}, {})", names.join(", "))
            }
            MapgenError::BadPlace(m) => write!(f, "bad place: {m}"),
            MapgenError::Parse(m) => write!(f, "cannot parse OSM data: {m}"),
            MapgenError::Fetch(m) => write!(f, "cannot fetch OSM data: {m}"),
            MapgenError::Invalid(m) => write!(f, "generated map is invalid: {m}"),
        }
    }
}
impl std::error::Error for MapgenError {}

/// Build a map from Overpass JSON text for the square centred on (lat, lon).
pub fn build_from_overpass_json(name: &str, lat: f64, lon: f64, json: &str) -> Result<(MapData, BuildReport), MapgenError> {
    build_from_overpass_json_seeded(name, lat, lon, json, fill::DEFAULT_SEED).map(|(m, r, _)| (m, r))
}

/// As [`build_from_overpass_json`] with an explicit fill seed; also returns what the fill added.
pub fn build_from_overpass_json_seeded(
    name: &str,
    lat: f64,
    lon: f64,
    json: &str,
    seed: u64,
) -> Result<(MapData, BuildReport, fill::FillReport), MapgenError> {
    if !(lat.is_finite() && lon.is_finite() && (-85.0..=85.0).contains(&lat) && (-180.0..=180.0).contains(&lon)) {
        return Err(MapgenError::BadPlace(format!("lat/lon out of range: {lat}, {lon}")));
    }
    let osm = osm::parse(json).map_err(MapgenError::Parse)?;
    let proj = build::Projection::new(lat, lon);
    let (mut map, report) = build::build_map(name, &osm, &proj, region::region_code(lat, lon), OSM_ATTRIBUTION);
    let filled = fill::fill(&mut map, seed);
    passages::open_passages(&mut map);
    map.spawn = open_ground_spawn(&map);
    map.validate().map_err(|e| MapgenError::Invalid(format!("{e:?}")))?;
    Ok((map, report, filled))
}

/// Where a new animal starts: the walkable spot nearest the centre of the map that lies in the largest
/// connected stretch of open ground. The centre itself can be a walled-in courtyard (the Berlin extract's was:
/// 344 free square metres, no water or food within reach, so every run died of thirst), or a pocket cut off
/// from most of the neighbourhood by buildings and water.
pub fn open_ground_spawn(map: &MapData) -> sim::map::Vec2 {
    use sim::map::Vec2;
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
    // Keep the original spawn if it is already in the big stretch.
    let (ox, oy) = (map.spawn.x.floor() as i32, map.spawn.y.floor() as i32);
    if ox >= 0 && oy >= 0 && ox < w && oy < h && label[idx(ox, oy)] == big && !m.is_blocked(map.spawn) {
        return map.spawn;
    }
    let (cx, cy) = (m.width / 2.0, m.height / 2.0);
    let mut best: Option<(f32, Vec2)> = None;
    for y in 0..h {
        for x in 0..w {
            if label[idx(x, y)] == big {
                let p = centre(x, y);
                let d = (p.x - cx).powi(2) + (p.y - cy).powi(2);
                if best.map_or(true, |(bd, _)| d < bd) {
                    best = Some((d, p));
                }
            }
        }
    }
    best.map_or(map.spawn, |(_, p)| p)
}

/// Load a bundled map by name: `test-map` or one of [`presets::PRESETS`]. Works offline.
pub fn load_bundled(name: &str) -> Result<MapData, MapgenError> {
    load_bundled_seeded(name, fill::DEFAULT_SEED)
}

/// As [`load_bundled`] with an explicit seed for the procedural fill.
pub fn load_bundled_seeded(name: &str, seed: u64) -> Result<MapData, MapgenError> {
    if name == TEST_MAP_NAME {
        return Ok(sim::map::test_map());
    }
    let p = presets::find(name).ok_or_else(|| MapgenError::UnknownMap(name.to_string()))?;
    build_from_overpass_json_seeded(p.name, p.lat, p.lon, p.data, seed).map(|(m, _, _)| m)
}

/// Build a map for any lat/lon. Uses the cache in `cache_dir`; fetches from Overpass only on a miss.
pub fn map_for_latlon(lat: f64, lon: f64, cache_dir: &Path) -> Result<MapData, MapgenError> {
    let text = fetch::fetch_cached(lat, lon, cache_dir).map_err(MapgenError::Fetch)?;
    let name = format!("osm_{lat:.4}_{lon:.4}");
    build_from_overpass_json(&name, lat, lon, &text).map(|(m, _)| m)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_test_map_and_rejects_unknown() {
        let m = load_bundled(TEST_MAP_NAME).unwrap();
        m.validate().unwrap();
        assert!(matches!(load_bundled("atlantis"), Err(MapgenError::UnknownMap(_))));
    }

    #[test]
    fn rejects_bad_latlon() {
        assert!(matches!(build_from_overpass_json("x", 123.0, 0.0, "{}"), Err(MapgenError::BadPlace(_))));
    }
}
