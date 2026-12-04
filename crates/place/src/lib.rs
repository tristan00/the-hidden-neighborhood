use area::store::{Key, Store, StorePolicy};
use area_describer::gather::Status;
use area_describer::net::{CacheMode, HttpClient, NetPolicy};
use area_describer::{presets, Event, EventSink};
use sim::map::MapData;

pub use mapgen::{DEFAULT_SEED, TEST_MAP_NAME};

const TEST_MAP_LAT_LON: (f64, f64) = (43.67, -79.40);

pub struct Pipeline {
    pub http: HttpClient,
    pub store: Store,
}

impl Default for Pipeline {
    fn default() -> Self {
        Self { http: HttpClient::new(NetPolicy::default()), store: Store::default_areas() }
    }
}

impl Pipeline {
    pub fn new(http: HttpClient, store: Store) -> Self {
        Self { http, store }
    }

    pub fn with_cache(enabled: bool) -> Self {
        let mut net = NetPolicy::default();
        net.cache = if enabled { CacheMode::ReadWrite } else { CacheMode::Disabled };
        let store = Store::with_policy(
            area::areas_dir(),
            StorePolicy { enabled, min_version: area::DESCRIBER_VERSION },
        );
        Self { http: HttpClient::new(net), store }
    }

    pub fn describe(&self, key: Key, on_event: &mut EventSink<'_>) -> Result<(), String> {
        if self.store.is_fresh(key) {
            on_event(Event::Source("Saved map data", Status::Loaded));
            return Ok(());
        }
        area_describer::describe_into_store_with(&self.http, &self.store, key.lat, key.lon, key.size_m, on_event)
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    pub fn describe_with_cache(&self, key: Key, use_cache: bool, on_event: &mut EventSink<'_>) -> Result<(), String> {
        if use_cache {
            self.describe(key, on_event)
        } else {
            Pipeline::with_cache(false).describe(key, on_event)
        }
    }

    pub fn at(&self, lat: f64, lon: f64, size: f64, seed: u64) -> Result<(MapData, area::Area), String> {
        let a = self.store.load(Key::new(lat, lon, size))?;
        let m = mapgen::gamify_area(&a, seed).map_err(|e| e.to_string())?;
        Ok((m, a))
    }

    fn load_json(name: &str, seed: u64) -> Result<(MapData, area::Area), String> {
        let txt = std::fs::read_to_string(name).map_err(|e| format!("reading {name}: {e}"))?;
        let a = area::Area::from_json(&txt).map_err(|e| format!("parsing {name}: {e}"))?;
        Ok((mapgen::gamify_area(&a, seed).map_err(|e| e.to_string())?, a))
    }

    pub fn load_sized(&self, name: &str, seed: u64, size: f64) -> Result<MapData, String> {
        if name == TEST_MAP_NAME {
            return Ok(mapgen::test_map(seed));
        }
        if is_json(name) {
            return Self::load_json(name, seed).map(|(m, _)| m);
        }
        if let Ok(PlaceSpec::LatLon { lat, lon }) = PlaceSpec::parse(name) {
            return self.at(lat, lon, size, seed).map(|(m, _)| m);
        }
        let p = presets::find(name).ok_or_else(|| {
            let names: Vec<&str> = presets::all().iter().map(|p| p.name.as_str()).collect();
            format!("unknown map '{name}' (available: {TEST_MAP_NAME}, {})", names.join(", "))
        })?;
        self.at(p.lat, p.lon, size, seed).map(|(m, _)| m)
    }

    pub fn level(&self, place: &PlaceSpec, size_m: f64, seed: u64, spec: &PlanSpec) -> Result<(MapData, mapgen::gamify::Gamified), String> {
        let (mut map, lat, lon, lots) = match place {
            PlaceSpec::Preset(n) if n == TEST_MAP_NAME => (mapgen::test_map(seed), TEST_MAP_LAT_LON.0, TEST_MAP_LAT_LON.1, 0),
            PlaceSpec::Preset(n) if is_json(n) => {
                let (m, a) = Self::load_json(n, seed)?;
                (m, a.place.lat, a.place.lon, mapgen::surveyed_lots(&a))
            }
            _ => {
                let (lat, lon) = place.coords()?;
                let (m, a) = self.at(lat, lon, size_m, seed)?;
                (m, lat, lon, mapgen::surveyed_lots(&a))
            }
        };
        let g = plan(&mut map, lat, lon, lots, spec, seed)?;
        map.build_index();
        Ok((map, g))
    }
}

fn is_json(path: &str) -> bool {
    std::path::Path::new(path).extension().is_some_and(|e| e.eq_ignore_ascii_case("json"))
}

pub fn at(lat: f64, lon: f64, size: f64, seed: u64) -> Result<(MapData, area::Area), String> {
    Pipeline::default().at(lat, lon, size, seed)
}

pub fn box_square(bbox: (f64, f64, f64, f64)) -> Result<Key, String> {
    let (lat, lon, h, w) = area_describer::bbox_square(bbox);
    if !(h.is_finite() && w.is_finite()) || (h - w).abs() > 2.0 {
        return Err(format!("the box is not square ({h:.0} m by {w:.0} m)"));
    }
    Ok(Key::new(lat, lon, h.round()))
}

pub fn describe(key: Key, on_event: &mut EventSink<'_>) -> Result<(), String> {
    Pipeline::default().describe(key, on_event)
}

pub fn load_sized(name: &str, seed: u64, size: f64) -> Result<MapData, String> {
    Pipeline::default().load_sized(name, seed, size)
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

    pub fn coords(&self) -> Result<(f64, f64), String> {
        match self {
            PlaceSpec::LatLon { lat, lon } => Ok((*lat, *lon)),
            PlaceSpec::Preset(n) => presets::find(n).map(|p| (p.lat, p.lon)).ok_or_else(|| format!("unknown map '{n}'")),
        }
    }

    pub fn to_arg(&self) -> String {
        match self {
            PlaceSpec::Preset(n) => format!("preset:{n}"),
            PlaceSpec::LatLon { lat, lon } => format!("latlon:{lat:.5},{lon:.5}"),
        }
    }

    pub fn title(&self) -> String {
        match self {
            PlaceSpec::Preset(n) => presets::find(n).map_or(n.clone(), |p| p.title.clone()),
            PlaceSpec::LatLon { lat, lon } => format!("{lat:.4}, {lon:.4}"),
        }
    }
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

pub fn level(place: &PlaceSpec, size_m: f64, seed: u64, spec: &PlanSpec) -> Result<(MapData, mapgen::gamify::Gamified), String> {
    Pipeline::default().level(place, size_m, seed, spec)
}

#[cfg(test)]
mod tests {
    use super::*;
    use area::store::StorePolicy;
    use area_describer::net::CacheMode;

    #[test]
    fn pipeline_respects_injected_store_and_http_policy() {
        let dir = std::env::temp_dir().join(format!("urban_life_pipeline_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut net = NetPolicy::default();
        net.cache = CacheMode::Disabled;
        let store = Store::with_policy(&dir, StorePolicy { enabled: true, min_version: 1 });
        let mut a = area::Area::default();
        a.schema = area::SCHEMA.into();
        a.describer_version = 1;
        a.place.lat = 43.67;
        a.place.lon = -79.40;
        a.place.size_m = 400.0;
        store.put(&a).unwrap();
        let pipe = Pipeline::new(HttpClient::new(net), store);
        let mut saw_saved = false;
        pipe.describe(Key::new(43.67, -79.40, 400.0), &mut |ev| {
            if matches!(ev, Event::Source("Saved map data", Status::Loaded)) {
                saw_saved = true;
            }
        }).unwrap();
        assert!(saw_saved);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
