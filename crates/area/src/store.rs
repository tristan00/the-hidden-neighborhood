use std::io::Read;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::{areas_dir, Area, DESCRIBER_VERSION};

static PUT_SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Key {
    pub lat: f64,
    pub lon: f64,
    pub size_m: f64,
}

impl Key {
    pub fn new(lat: f64, lon: f64, size_m: f64) -> Key {
        let round5 = |v: f64| (v * 1e5).round() / 1e5;
        Key { lat: round5(lat), lon: round5(lon), size_m: size_m.round() }
    }

    pub fn of(a: &Area) -> Key {
        Key::new(a.place.lat, a.place.lon, a.place.size_m as f64)
    }

    fn file_name(&self) -> String {
        format!("{:.5}_{:.5}_{:.0}.json", self.lat, self.lon, self.size_m)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StorePolicy {
    pub enabled: bool,
    pub min_version: u32,
}

impl Default for StorePolicy {
    fn default() -> Self {
        let enabled = !matches!(
            std::env::var("HIDDEN_NEIGHBORHOOD_CACHE").ok().as_deref(),
            Some("0" | "off" | "false" | "disabled")
        );
        Self { enabled, min_version: DESCRIBER_VERSION }
    }
}

#[derive(Clone, Debug)]
pub struct Store {
    dir: PathBuf,
    policy: StorePolicy,
}

impl Store {
    pub fn default_areas() -> Store {
        Store::at(areas_dir())
    }

    pub fn at(dir: impl Into<PathBuf>) -> Store {
        Store { dir: dir.into(), policy: StorePolicy::default() }
    }

    pub fn with_policy(dir: impl Into<PathBuf>, policy: StorePolicy) -> Store {
        Store { dir: dir.into(), policy }
    }

    pub fn path(&self, key: Key) -> PathBuf {
        self.dir.join(key.file_name())
    }

    pub fn get(&self, key: Key) -> Result<Option<Area>, String> {
        let path = self.path(key);
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(format!("{}: {e}", path.display())),
        };
        Area::from_json(&text).map(Some).map_err(|e| format!("{}: {e}", path.display()))
    }

    pub fn is_fresh(&self, key: Key) -> bool {
        if !self.policy.enabled {
            return false;
        }
        let Ok(mut f) = std::fs::File::open(self.path(key)) else { return false };
        let mut head = [0u8; 512];
        let Ok(n) = f.read(&mut head) else { return false };
        let s = String::from_utf8_lossy(&head[..n]);
        if !s.contains("\"schema\"") {
            return false;
        }
        let ver = s
            .split("\"describer_version\"")
            .nth(1)
            .and_then(|r| r.split(':').nth(1))
            .map(str::trim_start)
            .and_then(|r| r.split(|c: char| !c.is_ascii_digit()).next())
            .and_then(|d| d.parse::<u32>().ok())
            .unwrap_or(0);
        ver >= self.policy.min_version
    }

    pub fn get_fresh(&self, key: Key) -> Result<Option<Area>, String> {
        if !self.policy.enabled {
            return Ok(None);
        }
        let path = self.path(key);
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(format!("{}: {e}", path.display())),
        };
        match Area::from_json(&text) {
            Ok(a) if a.describer_version >= self.policy.min_version => Ok(Some(a)),
            Ok(_) | Err(_) => Ok(None),
        }
    }

    pub fn load(&self, key: Key) -> Result<Area, String> {
        self.get(key)?.ok_or_else(|| format!("area {:.5}, {:.5} ({:.0} m) is not stored", key.lat, key.lon, key.size_m))
    }

    pub fn put(&self, a: &Area) -> Result<PathBuf, String> {
        let path = self.path(Key::of(a));
        std::fs::create_dir_all(&self.dir).map_err(|e| format!("{}: {e}", self.dir.display()))?;
        let seq = PUT_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp = path.with_extension(format!("json.{}.{seq}.part", std::process::id()));
        let err = |e: std::io::Error| format!("{}: {e}", path.display());
        std::fs::write(&tmp, a.to_json()).map_err(err)?;
        std::fs::rename(&tmp, &path).map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            err(e)
        })?;
        Ok(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn store_policy_invalidates_old_versions_and_canonicalizes_keys() {
        let k1 = Key::new(42.4440001, -71.2280004, 400.2);
        let k2 = Key::new(42.4439999, -71.2279996, 399.8);
        assert_eq!(k1, k2);
        let dir = std::env::temp_dir().join(format!("hidden_neighborhood_store_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = Store::at(&dir);
        let mut a = Area::default();
        a.schema = crate::SCHEMA.into();
        a.describer_version = 1;
        a.place.lat = k1.lat;
        a.place.lon = k1.lon;
        a.place.size_m = k1.size_m as f32;
        store.put(&a).unwrap();
        let strict = Store::with_policy(&dir, StorePolicy { enabled: true, min_version: 2 });
        assert!(!strict.is_fresh(k2));
        assert!(strict.get_fresh(k2).unwrap().is_none());
        let off = Store::with_policy(&dir, StorePolicy { enabled: false, min_version: 0 });
        assert!(!off.is_fresh(k2));
        assert!(off.get_fresh(k2).unwrap().is_none());
        let v1 = Store::with_policy(&dir, StorePolicy { enabled: true, min_version: 1 });
        assert!(v1.is_fresh(k2));
        a.describer_version = 2;
        store.put(&a).unwrap();
        assert!(strict.get_fresh(k2).unwrap().is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
