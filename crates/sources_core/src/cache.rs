use crate::net::def;
use anyhow::{bail, Context, Result};
use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

const S_PER_HOUR: f64 = map::units::MIN_PER_HOUR * map::units::MIN_PER_HOUR;
const S_PER_DAY: f64 = S_PER_HOUR * map::units::HOURS_PER_DAY;
const LOCK_STALE_S: u64 = 600;
const LOCK_WAIT_MIN_S: u64 = 120;
const LOCK_POLL_MS: u64 = 25;

pub struct FileLock(PathBuf);

impl FileLock {
    pub fn acquire(target: &Path) -> Result<Self> {
        if let Some(d) = target.parent() {
            std::fs::create_dir_all(d)?;
        }
        let lock_path = PathBuf::from(format!("{}.lock", target.display()));
        let wait_limit = Duration::from_secs(def().download_s.max(LOCK_WAIT_MIN_S));
        let start = Instant::now();
        loop {
            match std::fs::OpenOptions::new().write(true).create_new(true).open(&lock_path) {
                Ok(mut f) => {
                    let _ = writeln!(f, "{}", std::process::id());
                    return Ok(Self(lock_path));
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    let stale = std::fs::metadata(&lock_path)
                        .and_then(|m| m.modified())
                        .ok()
                        .and_then(|m| m.elapsed().ok())
                        .is_some_and(|age| age > Duration::from_secs(LOCK_STALE_S));
                    if stale {
                        let _ = std::fs::remove_file(&lock_path);
                        continue;
                    }
                    if start.elapsed() >= wait_limit {
                        bail!("timed out waiting for lockfile {}", lock_path.display());
                    }
                    std::thread::sleep(Duration::from_millis(LOCK_POLL_MS));
                }
                Err(e) => return Err(e).with_context(|| format!("creating lockfile {}", lock_path.display())),
            }
        }
    }
}

impl Drop for FileLock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ttl {
    Index,
    Data,
    Derived,
}

static BYPASS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn refreshed() -> &'static Mutex<HashSet<PathBuf>> {
    static R: OnceLock<Mutex<HashSet<PathBuf>>> = OnceLock::new();
    R.get_or_init(Default::default)
}

pub fn set_bypass(v: bool) {
    BYPASS.store(v, std::sync::atomic::Ordering::Release);
    if v {
        refreshed().lock().unwrap_or_else(|e| e.into_inner()).clear();
    }
}

pub fn bypass_cache() -> bool {
    BYPASS.load(std::sync::atomic::Ordering::Acquire) || std::env::var("MAPMAKER_FRESH").is_ok_and(|v| v == "1")
}

pub fn mark_refreshed(path: &Path) {
    if bypass_cache() {
        refreshed().lock().unwrap_or_else(|e| e.into_inner()).insert(path.to_path_buf());
    }
}

pub fn offline() -> bool {
    std::env::var("MAPMAKER_OFFLINE").is_ok_and(|v| v == "1")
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

pub fn is_fresh(path: &Path, t: Ttl) -> bool {
    if bypass_cache() && !offline() {
        return refreshed().lock().unwrap_or_else(|e| e.into_inner()).contains(path) && path.exists();
    }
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
    if is_fresh(path, t) {
        if let Ok(b) = std::fs::read(path) {
            return Ok((b, true));
        }
    }
    let lock = entry_lock(path);
    let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
    let _file_lock = FileLock::acquire(path)?;
    if is_fresh(path, t) {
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
    mark_refreshed(path);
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
    for attempt in 0..5 {
        match std::fs::rename(&tmp, path) {
            Ok(()) => return Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied && attempt < 4 => {
                std::thread::sleep(Duration::from_millis(10 * (attempt as u64 + 1)));
            }
            Err(e) => {
                let _ = std::fs::remove_file(&tmp);
                return Err(e).with_context(|| format!("writing {}", path.display()));
            }
        }
    }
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

    #[test]
    fn bypass_forces_miss_and_rewrites_atomically() {
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                set_bypass(false);
            }
        }
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let dir = std::env::temp_dir().join(format!("hk_cache_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let p = dir.join("entry.bin");
        let _reset = Reset;
        let (v1, hit1) = cached_derived(&p, || Ok(b"one".to_vec())).unwrap();
        assert!(!hit1);
        assert_eq!(v1, b"one");
        let (v2, hit2) = cached_derived(&p, || Ok(b"two".to_vec())).unwrap();
        assert!(hit2);
        assert_eq!(v2, b"one");
        set_bypass(true);
        assert!(!is_fresh(&p, Ttl::Derived));
        let (v3, hit3) = cached_derived(&p, || Ok(b"two".to_vec())).unwrap();
        assert!(!hit3);
        assert_eq!(v3, b"two");
        assert!(is_fresh(&p, Ttl::Derived));
        let (v4, hit4) = cached_derived(&p, || Ok(b"three".to_vec())).unwrap();
        assert!(hit4);
        assert_eq!(v4, b"two");
        set_bypass(true);
        assert!(!is_fresh(&p, Ttl::Derived));
        let (v5, hit5) = cached_derived(&p, || Ok(b"three".to_vec())).unwrap();
        assert!(!hit5);
        assert_eq!(v5, b"three");
        let fp = dir.join("file.bin");
        std::fs::write(&fp, b"old").unwrap();
        assert!(!is_fresh(&fp, Ttl::Data));
        mark_refreshed(&fp);
        assert!(is_fresh(&fp, Ttl::Data));
        set_bypass(false);
        assert!(is_fresh(&fp, Ttl::Data));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn file_lock_creates_and_releases_lockfile() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let dir = std::env::temp_dir().join(format!("hk_lock_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let target = dir.join("item.bin");
        let lock_file = PathBuf::from(format!("{}.lock", target.display()));
        {
            let _guard = FileLock::acquire(&target).unwrap();
            assert!(lock_file.is_file());
        }
        assert!(!lock_file.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
