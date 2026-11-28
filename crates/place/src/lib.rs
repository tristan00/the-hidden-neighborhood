
use area_describer::{presets, region};
use sim::map::MapData;
use area::store::Key;
use std::path::Path;

pub use mapgen::{DEFAULT_SEED, TEST_MAP_NAME};

/// The map of a described square: its stored description, gamified. Nothing is looked up: a square that was never
/// described is an error naming the describer command.
pub fn at(lat: f64, lon: f64, size: f64, seed: u64) -> Result<(MapData, area::Area), String> {
    let a = area_describer::store().load(Key::new(lat, lon, size))?;
    let m = mapgen::gamify_area(&a, seed).map_err(|e| e.to_string())?;
    Ok((m, a))
}

/// The centre and side of a square box in degrees.
pub fn box_square(bbox: (f64, f64, f64, f64)) -> Result<Key, String> {
    let (lat, lon, h, w) = area_describer::bbox_square(bbox);
    if !(h.is_finite() && w.is_finite()) || (h - w).abs() > 2.0 {
        return Err(format!("the box is not square ({h:.0} m by {w:.0} m)"));
    }
    Ok(Key::new(lat, lon, h.round()))
}

pub fn in_box(bbox: (f64, f64, f64, f64), seed: u64) -> Result<MapData, String> {
    let k = box_square(bbox)?;
    at(k.lat, k.lon, k.size_m, seed).map(|(m, _)| m)
}

/// Runs the describer for a square the store lacks (the menu's step before play). A described square is left as it is.
pub fn describe_if_new(key: Key, cache_dir: &Path) -> Result<(), String> {
    if area_describer::store().contains(key) {
        return Ok(());
    }
    area_describer::describe_into_store(key.lat, key.lon, key.size_m, cache_dir).map(|_| ()).map_err(|e| e.to_string())
}

pub fn load(name: &str, seed: u64) -> Result<MapData, String> {
    load_sized(name, seed, area_describer::DEFAULT_SIZE_M)
}

pub fn load_sized(name: &str, seed: u64, size: f64) -> Result<MapData, String> {
    if name == TEST_MAP_NAME {
        return Ok(mapgen::test_map(seed));
    }
    if let Ok(PlaceSpec::LatLon { lat, lon }) = PlaceSpec::parse(name) {
        return at(lat, lon, size, seed).map(|(m, _)| m);
    }
    let p = presets::find(name).ok_or_else(|| {
        let names: Vec<&str> = presets::PRESETS.iter().map(|p| p.name).collect();
        format!("unknown map '{name}' (available: {TEST_MAP_NAME}, {})", names.join(", "))
    })?;
    at(p.lat, p.lon, size, seed).map(|(m, _)| m)
}

#[derive(Clone, Debug, PartialEq)]
pub enum PlaceSpec {
    Preset(String),
    LatLon { lat: f64, lon: f64 },
}

impl PlaceSpec {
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

    pub fn region(&self) -> Option<&'static str> {
        self.coordinates().map(|(la, lo)| region::region_code(la, lo))
    }

    pub fn title(&self) -> String {
        match self {
            PlaceSpec::Preset(n) => presets::find(n).map_or(n.clone(), |p| p.title.to_string()),
            PlaceSpec::LatLon { lat, lon } => format!("{lat:.4}, {lon:.4}"),
        }
    }

    pub fn build(&self, seed: u64) -> Result<MapData, String> {
        match self {
            PlaceSpec::Preset(n) => load_sized(n, seed, area_describer::DEFAULT_SIZE_M),
            PlaceSpec::LatLon { lat, lon } => at(*lat, *lon, area_describer::DEFAULT_SIZE_M, seed).map(|(m, _)| m),
        }
    }
}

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

    pub fn read_for(log: &Path) -> Option<RunNote> {
        std::fs::read_to_string(Self::path_for(log)).ok().and_then(|t| RunNote::parse(&t).ok())
    }
}

pub fn map_for_log(note: Option<&RunNote>, log_seed: u64, map_hash: u64) -> Result<(MapData, PlaceSpec), String> {
    if let Some(n) = note {
        let m = n.place.build(n.seed)?;
        return Ok((m, n.place.clone()));
    }
    let mut names = vec![TEST_MAP_NAME.to_string()];
    names.extend(presets::PRESETS.iter().map(|p| p.name.to_string()));
    for name in names {
        for seed in [log_seed, DEFAULT_SEED] {
            let m = load_sized(&name, seed, area_describer::DEFAULT_SIZE_M)?;
            if m.content_hash() == map_hash {
                return Ok((m, PlaceSpec::Preset(name)));
            }
        }
    }
    Err(format!("the map this log was recorded on ({map_hash:016x}): no matching place found and no .run note beside the log"))
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlanSpec {
    pub when: String,
    pub residents: Option<usize>,
    pub stage: String,
    pub days: u32,
}

impl PlanSpec {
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

pub const TEST_MAP_LAT_LON: (f64, f64) = (43.67, -79.40);

pub fn level(place: &PlaceSpec, seed: u64, spec: &PlanSpec) -> Result<(MapData, mapgen::gamify::Gamified), String> {
    let (mut map, lat, lon, lots) = match place {
        PlaceSpec::Preset(n) if n == TEST_MAP_NAME => (mapgen::test_map(seed), TEST_MAP_LAT_LON.0, TEST_MAP_LAT_LON.1, 0),
        PlaceSpec::Preset(n) => {
            let p = presets::find(n).ok_or_else(|| format!("unknown map '{n}'"))?;
            let (m, a) = at(p.lat, p.lon, area_describer::DEFAULT_SIZE_M, seed)?;
            (m, p.lat, p.lon, mapgen::surveyed_lots(&a))
        }
        PlaceSpec::LatLon { lat, lon } => {
            let (m, a) = at(*lat, *lon, area_describer::DEFAULT_SIZE_M, seed)?;
            (m, *lat, *lon, mapgen::surveyed_lots(&a))
        }
    };
    let g = plan(&mut map, lat, lon, lots, spec, seed)?;
    Ok((map, g))
}
