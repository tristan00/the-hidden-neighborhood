use std::path::{Path, PathBuf};

use crate::Area;

/// Which square a stored description covers: its centre and side.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Key {
    pub lat: f64,
    pub lon: f64,
    pub size_m: f64,
}

impl Key {
    pub fn new(lat: f64, lon: f64, size_m: f64) -> Key {
        Key { lat, lon, size_m }
    }

    pub fn of(a: &Area) -> Key {
        Key::new(a.place.lat, a.place.lon, a.place.size_m as f64)
    }

    fn file_name(&self) -> String {
        format!("{:.5}_{:.5}_{:.0}.json", self.lat, self.lon, self.size_m)
    }
}

/// The stored descriptions: one JSON file per square in one folder. The describer is the only writer; everything
/// else reads, and a square nobody described is an error, never a reason to look anything up.
#[derive(Clone, Debug)]
pub struct Store {
    dir: PathBuf,
}

impl Store {
    pub fn at(dir: impl Into<PathBuf>) -> Store {
        Store { dir: dir.into() }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn path(&self, key: Key) -> PathBuf {
        self.dir.join(key.file_name())
    }

    pub fn contains(&self, key: Key) -> bool {
        self.path(key).is_file()
    }

    /// The stored description of the square, `None` when it was never described.
    pub fn get(&self, key: Key) -> Result<Option<Area>, String> {
        let path = self.path(key);
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(format!("{}: {e}", path.display())),
        };
        Area::from_json(&text).map(Some).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// The stored description of the square; an error naming the command that describes it when there is none.
    pub fn load(&self, key: Key) -> Result<Area, String> {
        self.get(key)?.ok_or_else(|| {
            format!(
                "{:.5}, {:.5} ({:.0} m) is not described yet: run `area_describer {:.5} {:.5} {:.0}` first",
                key.lat, key.lon, key.size_m, key.lat, key.lon, key.size_m
            )
        })
    }

    /// Saves a complete description under its own place, all at once: it is written beside the final file and
    /// renamed over it, so a reader sees the old description or the new one, never part of one. Only the describer
    /// calls this.
    pub fn put(&self, a: &Area) -> Result<PathBuf, String> {
        std::fs::create_dir_all(&self.dir).map_err(|e| format!("{}: {e}", self.dir.display()))?;
        let path = self.path(Key::of(a));
        let tmp = path.with_extension("json.part");
        let err = |e: std::io::Error| format!("{}: {e}", path.display());
        std::fs::write(&tmp, a.to_json()).map_err(err)?;
        std::fs::rename(&tmp, &path).map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            err(e)
        })?;
        Ok(path)
    }
}
