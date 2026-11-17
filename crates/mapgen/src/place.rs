//! A place a run can start in, and how to rebuild its map exactly.
//!
//! A map is a function of (place, seed): the place fixes the OSM extract and the seed drives the
//! procedural fill, so the same pair always gives the same `MapData::content_hash()`.
//! The menu builds maps through [`PlaceSpec::build`]; the client writes a small `.run` file
//! beside every action log (see [`RunNote`]) so a log can be replayed on exactly its map.

use crate::{build_from_overpass_json_seeded, fetch, load_bundled_seeded, presets, region, MapgenError};
use sim::map::MapData;
use std::path::Path;

#[derive(Clone, Debug, PartialEq)]
pub enum PlaceSpec {
    /// One of [`presets::PRESETS`] (bundled, works offline) or `test-map`.
    Preset(String),
    /// Any coordinate; the extract is fetched from Overpass once and cached.
    LatLon { lat: f64, lon: f64 },
}

impl PlaceSpec {
    /// `preset:toronto-annex` or `latlon:43.67,-79.4` (the form used on the command line and in `.run` files).
    pub fn parse(s: &str) -> Result<PlaceSpec, String> {
        if let Some(n) = s.strip_prefix("preset:") {
            return Ok(PlaceSpec::Preset(n.to_string()));
        }
        if let Some(rest) = s.strip_prefix("latlon:") {
            let (a, b) = rest.split_once(',').ok_or("expected latlon:LAT,LON")?;
            let lat = a.trim().parse::<f64>().map_err(|_| "bad latitude")?;
            let lon = b.trim().parse::<f64>().map_err(|_| "bad longitude")?;
            return PlaceSpec::lat_lon(lat, lon);
        }
        Err(format!("unknown place '{s}' (use preset:NAME or latlon:LAT,LON)"))
    }

    pub fn lat_lon(lat: f64, lon: f64) -> Result<PlaceSpec, String> {
        if lat.is_finite() && lon.is_finite() && (-85.0..=85.0).contains(&lat) && (-180.0..=180.0).contains(&lon) {
            Ok(PlaceSpec::LatLon { lat, lon })
        } else {
            Err("latitude must be -85..85 and longitude -180..180".into())
        }
    }

    pub fn to_arg(&self) -> String {
        match self {
            PlaceSpec::Preset(n) => format!("preset:{n}"),
            PlaceSpec::LatLon { lat, lon } => format!("latlon:{lat:.5},{lon:.5}"),
        }
    }

    pub fn coordinates(&self) -> Option<(f64, f64)> {
        match self {
            PlaceSpec::Preset(n) => presets::find(n).map(|p| (p.lat, p.lon)),
            PlaceSpec::LatLon { lat, lon } => Some((*lat, *lon)),
        }
    }

    /// Region code (species eligibility) of the place; `None` for the hand-made test map.
    pub fn region(&self) -> Option<&'static str> {
        self.coordinates().map(|(la, lo)| region::region_code(la, lo))
    }

    pub fn title(&self) -> String {
        match self {
            PlaceSpec::Preset(n) => presets::find(n).map_or(n.clone(), |p| p.title.to_string()),
            PlaceSpec::LatLon { lat, lon } => format!("{lat:.4}, {lon:.4}"),
        }
    }

    /// Build the map. `cache_dir` is only used by `LatLon` (cached Overpass answers).
    pub fn build(&self, seed: u64, cache_dir: &Path) -> Result<MapData, MapgenError> {
        match self {
            PlaceSpec::Preset(n) => load_bundled_seeded(n, seed),
            PlaceSpec::LatLon { lat, lon } => {
                let text = fetch::fetch_cached(*lat, *lon, cache_dir).map_err(MapgenError::Fetch)?;
                let name = format!("osm_{lat:.4}_{lon:.4}");
                build_from_overpass_json_seeded(&name, *lat, *lon, &text, seed).map(|(m, _, _)| m)
            }
        }
    }
}

/// What a run was started on; stored as `<log>.run` next to the action log.
#[derive(Clone, Debug, PartialEq)]
pub struct RunNote {
    pub place: PlaceSpec,
    pub seed: u64,
}

impl RunNote {
    pub fn to_text(&self) -> String {
        format!("pest-heist-run 1\nplace {}\nseed {}\n", self.place.to_arg(), self.seed)
    }

    pub fn parse(text: &str) -> Result<RunNote, String> {
        let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
        if lines.next() != Some("pest-heist-run 1") {
            return Err("not a run note".into());
        }
        let (mut place, mut seed) = (None, None);
        for l in lines {
            match l.split_once(' ') {
                Some(("place", v)) => place = Some(PlaceSpec::parse(v.trim())?),
                Some(("seed", v)) => seed = Some(v.trim().parse::<u64>().map_err(|_| "bad seed")?),
                _ => return Err(format!("unexpected line '{l}'")),
            }
        }
        Ok(RunNote { place: place.ok_or("missing place")?, seed: seed.ok_or("missing seed")? })
    }

    pub fn path_for(log: &Path) -> std::path::PathBuf {
        let mut s = log.as_os_str().to_owned();
        s.push(".run");
        s.into()
    }

    /// The note beside a log file, if there is a valid one.
    pub fn read_for(log: &Path) -> Option<RunNote> {
        std::fs::read_to_string(Self::path_for(log)).ok().and_then(|t| RunNote::parse(&t).ok())
    }
}

/// Find the map an action log was recorded on: the `.run` note if there is one, otherwise by
/// trying `test-map` and every preset (with the log's seed, then the default fill seed) until the
/// content hash matches `map_hash`.
pub fn map_for_log(note: Option<&RunNote>, log_seed: u64, map_hash: u64, cache_dir: &Path) -> Result<(MapData, PlaceSpec), MapgenError> {
    if let Some(n) = note {
        let m = n.place.build(n.seed, cache_dir)?;
        return Ok((m, n.place.clone()));
    }
    let mut names = vec![crate::TEST_MAP_NAME.to_string()];
    names.extend(presets::PRESETS.iter().map(|p| p.name.to_string()));
    for name in names {
        for seed in [log_seed, crate::fill::DEFAULT_SEED] {
            let m = load_bundled_seeded(&name, seed)?;
            if m.content_hash() == map_hash {
                return Ok((m, PlaceSpec::Preset(name)));
            }
        }
    }
    Err(MapgenError::UnknownMap(format!(
        "the map this log was recorded on ({map_hash:016x}) - no matching place found and no .run note beside the log"
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn place_args_round_trip() {
        for p in [PlaceSpec::Preset("toronto-annex".into()), PlaceSpec::LatLon { lat: 43.67, lon: -79.4 }] {
            assert_eq!(PlaceSpec::parse(&p.to_arg()).unwrap(), p);
        }
        assert!(PlaceSpec::parse("latlon:99,0").is_err());
        assert!(PlaceSpec::parse("nowhere").is_err());
    }

    #[test]
    fn run_note_round_trips() {
        let n = RunNote { place: PlaceSpec::Preset("london-hackney".into()), seed: 77 };
        assert_eq!(RunNote::parse(&n.to_text()).unwrap(), n);
        assert!(RunNote::parse("hello").is_err());
    }

    #[test]
    fn same_place_and_seed_give_the_same_map() {
        let dir = std::env::temp_dir();
        for name in ["toronto-annex", "melbourne-fitzroy", "berlin-prenzlauerberg"] {
            let p = PlaceSpec::Preset(name.into());
            let a = p.build(1234, &dir).unwrap();
            let b = p.build(1234, &dir).unwrap();
            assert_eq!(a.content_hash(), b.content_hash(), "{name}");
            let c = p.build(1235, &dir).unwrap();
            assert_ne!(a.content_hash(), c.content_hash(), "{name}: another seed fills differently");
        }
    }

    #[test]
    fn log_map_is_found_by_hash_without_a_note() {
        let dir = std::env::temp_dir();
        let m = PlaceSpec::Preset("london-hackney".into()).build(9, &dir).unwrap();
        let (found, place) = map_for_log(None, 9, m.content_hash(), &dir).unwrap();
        assert_eq!(found.content_hash(), m.content_hash());
        assert_eq!(place, PlaceSpec::Preset("london-hackney".into()));
        assert!(map_for_log(None, 9, 1, &dir).is_err());
    }

    #[test]
    fn presets_cover_three_regions_with_different_species() {
        let db = sim::species::SpeciesDb::load(include_str!("../../../assets/data/species.ron")).unwrap();
        let mut sets = Vec::new();
        for p in presets::PRESETS {
            let r = region::region_code(p.lat, p.lon);
            let ids: Vec<String> = db.eligible(r).unwrap().playable.iter().map(|s| s.id.clone()).collect();
            assert!(ids.len() >= 2, "{} has too few species", p.name);
            if !sets.contains(&ids) {
                sets.push(ids);
            }
        }
        assert!(sets.len() >= 3, "presets should offer at least three different species sets");
    }
}
