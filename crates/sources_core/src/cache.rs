//! The cache (`out/cache`): anything in it can be deleted and is fetched again. Each entry has a
//! lifetime class (`defs/net.toml` ttl): catalogue answers and dataset indexes are asked again
//! after a day (new editions appear in them), fetched data after a month, and what code computes
//! from cached inputs (rasters, model outputs, keyed by those inputs) never expires. Offline, every
//! entry is served whatever its age. An error page a server answers with 200 (an HTML page, an OGC
//! exception report, a JSON error) is never cached: one bad body would otherwise poison a place
//! for good. Two threads asking for one entry fetch it once.

use crate::net::def;
use anyhow::{bail, Context, Result};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

/// seconds in an hour and in a day (SI Brochure table 8)
const S_PER_HOUR: f64 = map::units::MIN_PER_HOUR * map::units::MIN_PER_HOUR;
const S_PER_DAY: f64 = S_PER_HOUR * map::units::HOURS_PER_DAY;

/// how long an entry stays fresh
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ttl {
    /// catalogue answers, dataset indexes, release listings
    Index,
    /// fetched data
    Data,
    /// computed from cached inputs and keyed by them: never stale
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

/// the entry at `path` is there and, online, still fresh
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

/// why a body is a server's error page and not what was asked for (None: it is not one).
/// `page`: an HTML page is what was asked for (a directory listing).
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

/// one lock per cache entry being made, so that two threads asking for it fetch it once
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
    // another thread may have made it while this one waited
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

/// The cached bytes at `path` (fetched data), or `make()` written there atomically.
pub fn cached_bytes(path: &Path, make: impl FnOnce() -> Result<Vec<u8>>) -> Result<(Vec<u8>, bool)> {
    cached_class(path, Ttl::Data, false, make)
}

/// a catalogue answer or a dataset index
pub fn cached_index(path: &Path, make: impl FnOnce() -> Result<Vec<u8>>) -> Result<(Vec<u8>, bool)> {
    cached_class(path, Ttl::Index, false, make)
}

/// an HTML page that is the data (a directory listing of published files)
pub fn cached_page(path: &Path, make: impl FnOnce() -> Result<Vec<u8>>) -> Result<(Vec<u8>, bool)> {
    cached_class(path, Ttl::Index, true, make)
}

/// computed from cached inputs and keyed by them (a raster, a model's output)
pub fn cached_derived(path: &Path, make: impl FnOnce() -> Result<Vec<u8>>) -> Result<(Vec<u8>, bool)> {
    cached_class(path, Ttl::Derived, false, make)
}

pub fn write_atomic(path: &Path, b: &[u8]) -> Result<()> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    // a name of its own per writer: threads of one process may write the same file at once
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

#[cfg(test)]
mod tests {
    use super::*;

    /// error pages answered with 200 are recognised, data is not mistaken for one, and a soft
    /// error never reaches the cache (ported from v13 net.rs soft_error_bodies_are_never_cached)
    #[test]
    fn soft_error_bodies_are_never_cached() {
        map::defs::init(&map::defs::test_root());
        assert!(soft_error(b"<!DOCTYPE html><html><body>Service unavailable</body></html>", false).is_some());
        assert!(soft_error(b"  <html><head><title>Error</title>", false).is_some());
        assert!(soft_error(b"<html><body><a href=\"tile_1.laz\">tile_1.laz</a>", true).is_none());
        assert!(soft_error(b"<?xml version=\"1.0\"?><ServiceExceptionReport version=\"1.3.0\"><ServiceException>Layer not defined", true).is_some());
        assert!(soft_error(b"<?xml version=\"1.0\"?><ows:ExceptionReport><ows:Exception exceptionCode=\"NoApplicableCode\">", false).is_some());
        assert!(soft_error(b"{\"error\":{\"code\":500,\"message\":\"Unable to complete operation.\"}}", false).is_some());
        assert!(soft_error(b"{\"type\":\"FeatureCollection\",\"features\":[]}", false).is_none());
        assert!(soft_error(b"\x89PNG\r\n\x1a\n", false).is_none());
        assert!(soft_error(b"<?xml version=\"1.0\"?><wfs:FeatureCollection>", false).is_none());
        let dir = std::env::temp_dir().join(format!("soft_error_{}", std::process::id()));
        let p = dir.join("x.json");
        let r = cached_bytes(&p, || Ok(b"<html><body>Too busy</body></html>".to_vec()));
        assert!(r.is_err());
        assert!(!p.exists(), "a soft error was cached");
        let (b, hit) = cached_bytes(&p, || Ok(b"{\"ok\":1}".to_vec())).unwrap();
        assert!(!hit && b == b"{\"ok\":1}");
        let (_, hit) = cached_bytes(&p, || bail!("not asked again")).unwrap();
        assert!(hit);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// a short Retry-After is a number of seconds; a date counts as longer than any wait
    #[test]
    fn retry_after_seconds_or_date() {
        map::defs::init(&map::defs::test_root());
        assert_eq!(crate::net::retry_after_s(Some("30")), Some(30));
        assert_eq!(crate::net::retry_after_s(Some("Wed, 21 Oct 2026 07:28:00 GMT")), Some(u64::MAX));
        assert_eq!(crate::net::retry_after_s(None), None);
    }
}
