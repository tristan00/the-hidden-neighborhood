//! Map generation. Stub: only the bundled hand-made test map exists so far.
//! Real implementations (OSM fetch/cache, bundled extracts, procedural fill) return
//! `sim::map::MapData` and must pass `MapData::validate`.

use std::fmt;

use sim::map::MapData;

pub const TEST_MAP_NAME: &str = "test-map";

#[derive(Clone, Debug, PartialEq)]
pub enum MapgenError {
    /// No map is known by that name.
    UnknownMap(String),
}

impl fmt::Display for MapgenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MapgenError::UnknownMap(n) => {
                write!(f, "unknown map '{n}' (only '{TEST_MAP_NAME}' is available)")
            }
        }
    }
}
impl std::error::Error for MapgenError {}

/// Load a bundled map by name.
pub fn load_bundled(name: &str) -> Result<MapData, MapgenError> {
    match name {
        TEST_MAP_NAME => Ok(sim::map::test_map()),
        other => Err(MapgenError::UnknownMap(other.to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_test_map_and_rejects_unknown() {
        let m = load_bundled(TEST_MAP_NAME).unwrap();
        m.validate().unwrap();
        assert_eq!(
            load_bundled("atlantis"),
            Err(MapgenError::UnknownMap("atlantis".to_string()))
        );
    }
}
