use crate::net::def;
use anyhow::{bail, Context, Result};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

const S_PER_HOUR: f64 = map::units::MIN_PER_HOUR * map::units::MIN_PER_HOUR;
const S_PER_DAY: f64 = S_PER_HOUR * map::units::HOURS_PER_DAY;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ttl {
    Index,
    Data,
    Derived,
}

pub fn offline() -> bool {
    std::env::var("MAPMAKER_OFFLINE").map(|v| v == "1").unwrap_or(false)
}

pub fn cache_root() -> PathBuf {
    match std::env::var_os("MAPMAKER_CACHE") {
        Some(p) => PathBuf::from(p),
        None => map::defs::root().join(&def().cache_dir),
    }
}

fn lifetime(t: Ttl) -> Option<Duration> {
    let d = &def().ttl;
    match t {
        Ttl::Index => Some(Duration::from_secs_f64(d.index_h * S_PER_HOUR)),
        Ttl::Data => Some(Duration::from_secs_f64(d.data_d * S_PER_DAY)),
        Ttl::Derived => None,
    }
}

fn fresh(path: &Path, t: Ttl) -> bool {
    let Ok(meta) = std::fs::metadata(path) else { return false };
    if offline() {
        return true;
    }
    match (lifetime(t), meta.modified().ok().and_then(|m| m.elapsed().ok())) {
        (Some(life), Some(age)) => age <= life,
        _ => true,
    }
}

pub fn soft_error(b: &[u8], page: bool) -> Option<String> {
    let head = String::from_utf8_lossy(&b[..b.len().min(def().soft_error_bytes)]).trim_start_matches('\u{feff}').trim_start().to_lowercase();
    if !page && (head.starts_with("<!doctype html") || head.starts_with("<html")) {
        return Some("an HTML page".into());
    }
    if head.starts_with('<') && ["serviceexceptionreport", "<serviceexception", "exceptionreport", "ows:exception"].iter().any(|m| head.contains(m)) {
        return Some("an OGC exception report".into());
    }
    if head.starts_with("{\"error\"") {
        return Some("a JSON error".into());
    }
    None
}

fn entry_lock(path: &Path) -> Arc<Mutex<()>> {
    static LOCKS: OnceLock<Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>> = OnceLock::new();
    let mut g = LOCKS.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    g.entry(path.to_path_buf()).or_default().clone()
}

fn cached_class(path: &Path, t: Ttl, page: bool, make: impl FnOnce() -> Result<Vec<u8>>) -> Result<(Vec<u8>, bool)> {
    if fresh(path, t) {
        if let Ok(b) = std::fs::read(path) {
            return Ok((b, true));
        }
    }
    let lock = entry_lock(path);
    let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
    if fresh(path, t) {
        if let Ok(b) = std::fs::read(path) {
            return Ok((b, true));
        }
    }
    let b = make()?;
    if t != Ttl::Derived {
        if let Some(why) = soft_error(&b, page) {
            bail!("the answer for {} is {why}, not data (not cached): {}", path.display(), crate::net::excerpt(&b));
        }
    }
    write_atomic(path, &b)?;
    Ok((b, false))
}

pub fn cached_bytes(path: &Path, make: impl FnOnce() -> Result<Vec<u8>>) -> Result<(Vec<u8>, bool)> {
    cached_class(path, Ttl::Data, false, make)
}

pub fn cached_index(path: &Path, make: impl FnOnce() -> Result<Vec<u8>>) -> Result<(Vec<u8>, bool)> {
    cached_class(path, Ttl::Index, false, make)
}

pub fn cached_page(path: &Path, make: impl FnOnce() -> Result<Vec<u8>>) -> Result<(Vec<u8>, bool)> {
    cached_class(path, Ttl::Index, true, make)
}

pub fn cached_derived(path: &Path, make: impl FnOnce() -> Result<Vec<u8>>) -> Result<(Vec<u8>, bool)> {
    cached_class(path, Ttl::Derived, false, make)
}

pub fn write_atomic(path: &Path, b: &[u8]) -> Result<()> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let tmp = path.with_extension(format!("part{}_{}", std::process::id(), SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    std::fs::write(&tmp, b)?;
    std::fs::rename(&tmp, path).with_context(|| format!("writing {}", path.display()))?;
    Ok(())
}

pub fn cached_json(path: &Path, make: impl FnOnce() -> Result<serde_json::Value>) -> Result<(serde_json::Value, bool)> {
    let (b, hit) = cached_bytes(path, || Ok(serde_json::to_vec(&make()?)?))?;
    Ok((serde_json::from_slice(&b)?, hit))
}

pub fn cached_json_index(path: &Path, make: impl FnOnce() -> Result<serde_json::Value>) -> Result<(serde_json::Value, bool)> {
    let (b, hit) = cached_index(path, || Ok(serde_json::to_vec(&make()?)?))?;
    Ok((serde_json::from_slice(&b)?, hit))
}

pub fn cached_json_derived(path: &Path, make: impl FnOnce() -> Result<serde_json::Value>) -> Result<(serde_json::Value, bool)> {
    let (b, hit) = cached_derived(path, || Ok(serde_json::to_vec(&make()?)?))?;
    Ok((serde_json::from_slice(&b)?, hit))
}
