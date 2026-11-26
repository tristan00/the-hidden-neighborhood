//! Where a run is played, and how to rebuild its map exactly.
//!
//! A map is made in two separate steps: [`area_describer`] describes the place (an [`area::Area`], stored in the data
//! folder on first use), then [`mapgen`] turns the description into the game map. A map is a function of (place,
//! seed): the stored description fixes the place and the seed drives the gamifier, so the same pair always gives the
//! same `MapData::content_hash()`. The client writes a small `.run` file beside every action log (see [`RunNote`]) so
//! a log can be replayed on exactly its map.

use area_describer::{presets, region};
use sim::map::MapData;
use std::path::Path;

pub use mapgen::{DEFAULT_SEED, TEST_MAP_NAME};

/// The described area at (lat, lon), `size` metres a side (stored after the first description), and its game map.
pub fn at(lat: f64, lon: f64, size: f64, seed: u64, cache_dir: &Path) -> Result<(MapData, area::Area), String> {
    let a = area_describer::describe_cached(lat, lon, size, cache_dir).map_err(|e| e.to_string())?;
    let m = mapgen::gamify_area(&a, seed).map_err(|e| e.to_string())?;
    Ok((m, a))
}

/// The map for a box (south, west, north, east): its centre and side come from the box, which must be square to
/// within 2 m.
pub fn in_box(bbox: (f64, f64, f64, f64), seed: u64, cache_dir: &Path) -> Result<MapData, String> {
    let (lat, lon, h, w) = area_describer::bbox_square(bbox);
    if !(h.is_finite() && w.is_finite()) || (h - w).abs() > 2.0 {
        return Err(format!("the box is not square ({h:.0} m by {w:.0} m)"));
    }
    at(lat, lon, h.round(), seed, cache_dir).map(|(m, _)| m)
}

/// A named map: the hand-made `test-map`, or a preset place at the default size.
pub fn load(name: &str, seed: u64) -> Result<MapData, String> {
    load_sized(name, seed, area_describer::DEFAULT_SIZE_M, &area_describer::cache_dir())
}

/// As [`load`], `size` metres a side.
pub fn load_sized(name: &str, seed: u64, size: f64, cache_dir: &Path) -> Result<MapData, String> {
    if name == TEST_MAP_NAME {
        return Ok(mapgen::test_map(seed));
    }
    // Any coordinate: `latlon:LAT,LON` (as `PlaceSpec`).
    if let Ok(PlaceSpec::LatLon { lat, lon }) = PlaceSpec::parse(name) {
        return at(lat, lon, size, seed, cache_dir).map(|(m, _)| m);
    }
    let p = presets::find(name).ok_or_else(|| {
        let names: Vec<&str> = presets::PRESETS.iter().map(|p| p.name).collect();
        format!("unknown map '{name}' (available: {TEST_MAP_NAME}, {})", names.join(", "))
    })?;
    at(p.lat, p.lon, size, seed, cache_dir).map(|(m, _)| m)
}

#[derive(Clone, Debug, PartialEq)]
pub enum PlaceSpec {
    /// One of [`presets::PRESETS`] or `test-map`.
    Preset(String),
    /// Any coordinate.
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

    /// Build the map (describing the place first if no description is stored).
    pub fn build(&self, seed: u64, cache_dir: &Path) -> Result<MapData, String> {
        match self {
            PlaceSpec::Preset(n) => load_sized(n, seed, area_describer::DEFAULT_SIZE_M, cache_dir),
            PlaceSpec::LatLon { lat, lon } => at(*lat, *lon, area_describer::DEFAULT_SIZE_M, seed, cache_dir).map(|(m, _)| m),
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
        format!("urban-life-run 1\nplace {}\nseed {}\n", self.place.to_arg(), self.seed)
    }

    pub fn parse(text: &str) -> Result<RunNote, String> {
        let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
        if lines.next() != Some("urban-life-run 1") {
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
pub fn map_for_log(note: Option<&RunNote>, log_seed: u64, map_hash: u64, cache_dir: &Path) -> Result<(MapData, PlaceSpec), String> {
    if let Some(n) = note {
        let m = n.place.build(n.seed, cache_dir)?;
        return Ok((m, n.place.clone()));
    }
    let mut names = vec![TEST_MAP_NAME.to_string()];
    names.extend(presets::PRESETS.iter().map(|p| p.name.to_string()));
    for name in names {
        for seed in [log_seed, DEFAULT_SEED] {
            let m = load_sized(&name, seed, area_describer::DEFAULT_SIZE_M, cache_dir)?;
            if m.content_hash() == map_hash {
                return Ok((m, PlaceSpec::Preset(name)));
            }
        }
    }
    Err(format!("the map this log was recorded on ({map_hash:016x}): no matching place found and no .run note beside the log"))
}

/// How a run's people are planned (phase 2 of the map generation, `mapgen::gamify`): when the run starts, at most
/// how many residents (all, unless a test caps it) and the stage. Its text form is the action log's `plan` line, so
/// a replay can plan the same people again.
#[derive(Clone, Debug, PartialEq)]
pub struct PlanSpec {
    /// "2026-05-16T19:00".
    pub when: String,
    pub residents: Option<usize>,
    /// `life` (people living their week) or `garden` (the gardener sitting among seeded pots at the start).
    pub stage: String,
    pub days: u32,
}

impl PlanSpec {
    /// Everyone living their week from `hour` on 16 May 2026.
    pub fn life_at(hour: u32) -> PlanSpec {
        PlanSpec { when: format!("2026-05-16T{hour:02}:00"), residents: None, stage: "life".into(), days: 7 }
    }

    pub fn to_note(&self) -> String {
        let r = self.residents.map_or("all".to_string(), |n| n.to_string());
        format!("when={} residents={r} stage={} days={}", self.when, self.stage, self.days)
    }

    pub fn parse(note: &str) -> Result<PlanSpec, String> {
        let mut s = PlanSpec::life_at(12);
        for kv in note.split_whitespace() {
            let (k, v) = kv.split_once('=').ok_or_else(|| format!("plan note: '{kv}' is not key=value"))?;
            match k {
                "when" => s.when = v.to_string(),
                "residents" => s.residents = if v == "all" { None } else { Some(v.parse().map_err(|_| "plan note: bad residents")?) },
                "stage" => s.stage = v.to_string(),
                "days" => s.days = v.parse().map_err(|_| "plan note: bad days")?,
                _ => return Err(format!("plan note: unknown key '{k}'")),
            }
        }
        Ok(s)
    }
}

/// Phase 2 on a map made by phase 1: the people, their homes' things, cars and weeks. The map is changed (cars the
/// photo showed become the people's cars, and move). `lat`/`lon` place the sun; `surveyed_lots` is how many lots came
/// from a parcel register (`mapgen::surveyed_lots`).
pub fn plan(map: &mut MapData, lat: f64, lon: f64, surveyed_lots: usize, spec: &PlanSpec, seed: u64) -> Result<mapgen::gamify::Gamified, String> {
    let when = mapgen::gamify::When::parse(&spec.when)?;
    let stage = match spec.stage.as_str() {
        "life" => mapgen::gamify::Stage::Life,
        "garden" => mapgen::gamify::Stage::GardenSit,
        s => return Err(format!("unknown stage '{s}' (life or garden)")),
    };
    let o = mapgen::gamify::Options { lat, lon, when, residents: spec.residents.unwrap_or(usize::MAX), seed, stage, days: spec.days };
    let g = mapgen::gamify::gamify(map, surveyed_lots, &o)?;
    map.validate().map_err(|e| format!("map after phase 2: {e:?}"))?;
    let hour = (when.hour as f32) + when.minute as f32 / 60.0;
    mapgen::stores::apply_hours(map, 2, (hour * 60.0) as u16);
    Ok(g)
}

/// Where the hand-made test map pretends to be (for the sun).
pub const TEST_MAP_LAT_LON: (f64, f64) = (43.67, -79.40);

/// A whole level for a place: its map (phase 1) and its people (phase 2), as a run or a replay needs them.
pub fn level(place: &PlaceSpec, seed: u64, spec: &PlanSpec, cache_dir: &Path) -> Result<(MapData, mapgen::gamify::Gamified), String> {
    let (mut map, lat, lon, lots) = match place {
        PlaceSpec::Preset(n) if n == TEST_MAP_NAME => (mapgen::test_map(seed), TEST_MAP_LAT_LON.0, TEST_MAP_LAT_LON.1, 0),
        PlaceSpec::Preset(n) => {
            let p = presets::find(n).ok_or_else(|| format!("unknown map '{n}'"))?;
            let (m, a) = at(p.lat, p.lon, area_describer::DEFAULT_SIZE_M, seed, cache_dir)?;
            (m, p.lat, p.lon, mapgen::surveyed_lots(&a))
        }
        PlaceSpec::LatLon { lat, lon } => {
            let (m, a) = at(*lat, *lon, area_describer::DEFAULT_SIZE_M, seed, cache_dir)?;
            (m, *lat, *lon, mapgen::surveyed_lots(&a))
        }
    };
    let g = plan(&mut map, lat, lon, lots, spec, seed)?;
    Ok((map, g))
}
