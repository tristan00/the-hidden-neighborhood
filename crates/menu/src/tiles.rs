//! Slippy-map tiles for the location picker (VIS-177, GAM316): which tiles cover a view (Web
//! Mercator, map/proj.rs), fetched by a few worker threads in the order asked, a newer view
//! cancelling what an older one asked and nobody fetched yet, each tile kept on disk and fetched
//! again once older than the cache's age.

use crate::def::MenuDef;
use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};

/// a tile: zoom, column, row
pub type Key = (u32, u32, u32);

/// the side of the Web Mercator square (m) and of one tile at a zoom
pub fn world_m() -> f64 {
    2.0 * std::f64::consts::PI * map::proj::geodesy().mercator_radius
}
pub fn tile_m(z: u32) -> f64 {
    world_m() / (1u64 << z) as f64
}

/// the tiles covering a view: its centre (Mercator m), its size (px) and its zoom
pub fn cover(centre: [f64; 2], size_px: [f64; 2], z: u32, tile_px: f64) -> Vec<Key> {
    let t = tile_m(z);
    let m_per_px = t / tile_px;
    let half = world_m() / 2.0;
    let n = 1i64 << z;
    let col = |x: f64| ((x + half) / t).floor() as i64;
    let row = |y: f64| ((half - y) / t).floor() as i64;
    let (x0, x1) = (col(centre[0] - size_px[0] / 2.0 * m_per_px), col(centre[0] + size_px[0] / 2.0 * m_per_px));
    let (y0, y1) = (row(centre[1] + size_px[1] / 2.0 * m_per_px), row(centre[1] - size_px[1] / 2.0 * m_per_px));
    let mut out = vec![];
    for j in y0.max(0)..=y1.min(n - 1) {
        for i in x0.max(0)..=x1.min(n - 1) {
            out.push((z, i as u32, j as u32));
        }
    }
    out
}

/// a tile's top-left corner (Mercator m)
pub fn corner(k: Key) -> [f64; 2] {
    let t = tile_m(k.0);
    let half = world_m() / 2.0;
    [k.1 as f64 * t - half, half - k.2 as f64 * t]
}

pub struct Fetcher {
    jobs: Arc<Mutex<VecDeque<(u64, Key)>>>,
    generation: Arc<AtomicU64>,
    done: Mutex<Receiver<(Key, Option<Vec<u8>>)>>,
    workers: Vec<std::thread::Thread>,
    pub asked: BTreeMap<Key, ()>,
}

fn path_of(cache: &std::path::Path, k: Key) -> PathBuf {
    cache.join(k.0.to_string()).join(k.1.to_string()).join(format!("{}.png", k.2))
}

/// a tile from the cache when fresh enough, otherwise from the server (and kept)
fn fetch(url: &str, cache: &std::path::Path, max_age: std::time::Duration, k: Key) -> anyhow::Result<Vec<u8>> {
    let p = path_of(cache, k);
    let fresh = std::fs::metadata(&p).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|age| age < max_age);
    if fresh {
        return Ok(std::fs::read(&p)?);
    }
    let u = url.replace("{z}", &k.0.to_string()).replace("{x}", &k.1.to_string()).replace("{y}", &k.2.to_string());
    let b = sources_core::net::get(&u)?;
    if let Some(dir) = p.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(&p, &b)?;
    Ok(b)
}

impl Fetcher {
    pub fn new(d: &MenuDef, root: &std::path::Path) -> Fetcher {
        let jobs: Arc<Mutex<VecDeque<(u64, Key)>>> = Arc::default();
        let generation: Arc<AtomicU64> = Arc::default();
        let (tx, rx) = channel::<(Key, Option<Vec<u8>>)>();
        let cache = root.join(&d.tile_cache);
        let max_age = std::time::Duration::from_millis((d.tile_max_age_days * map::units::MS_PER_DAY) as u64);
        let idle = std::time::Duration::from_millis(d.tile_idle_ms);
        let mut workers = Vec::new();
        for _ in 0..d.tile_threads.max(1) {
            let (jobs, generation, tx, cache, url) = (jobs.clone(), generation.clone(), tx.clone(), cache.clone(), d.tile_url.clone());
            let h = std::thread::spawn(move || loop {
                let job = jobs.lock().ok().and_then(|mut q| q.pop_front());
                match job {
                    // a job of an older view is dropped unfetched (cancelled)
                    Some((g, _)) if g != generation.load(Ordering::SeqCst) => {}
                    Some((_, k)) => {
                        let res = fetch(&url, &cache, max_age, k).ok();
                        if tx.send((k, res)).is_err() {
                            return;
                        }
                    }
                    None => std::thread::park_timeout(idle),
                }
            });
            workers.push(h.thread().clone());
        }
        Fetcher { jobs, generation, done: Mutex::new(rx), workers, asked: BTreeMap::new() }
    }

    /// ask for a view's tiles, cancelling what an older view asked and is not yet fetched
    pub fn want(&mut self, keys: &[Key]) {
        let g = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        let mut added = false;
        if let Ok(mut q) = self.jobs.lock() {
            // any tile cleared before a worker picked it up was never fetched and may be asked again
            for (_, cancelled) in q.drain(..) {
                self.asked.remove(&cancelled);
            }
            for &k in keys {
                if self.asked.insert(k, ()).is_none() {
                    q.push_back((g, k));
                    added = true;
                }
            }
        }
        if added {
            for w in &self.workers {
                w.unpark();
            }
        }
    }

    /// tiles fetched since the last call; failed fetches are cleared from `asked` so they can retry
    pub fn fetched(&mut self) -> Vec<(Key, Vec<u8>)> {
        let mut out = vec![];
        if let Ok(r) = self.done.lock() {
            for (k, bytes) in r.try_iter() {
                match bytes {
                    Some(b) => out.push((k, b)),
                    None => {
                        self.asked.remove(&k);
                    }
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancelled_and_failed_tiles_can_be_re_requested() {
        let jobs: Arc<Mutex<VecDeque<(u64, Key)>>> = Arc::default();
        let (tx, rx) = channel();
        let mut f = Fetcher { jobs: jobs.clone(), generation: Arc::default(), done: Mutex::new(rx), workers: vec![], asked: BTreeMap::new() };
        let a = (16, 10, 20);
        let b = (16, 11, 20);
        f.want(&[a]);
        assert!(f.asked.contains_key(&a));
        // pan away before any worker popped `a`: `a` is cancelled and removed from `asked`
        f.want(&[b]);
        assert!(!f.asked.contains_key(&a));
        assert!(f.asked.contains_key(&b));
        // transient fetch failure for `b` clears `asked` so panning back retries it
        tx.send((b, None)).unwrap();
        assert!(f.fetched().is_empty());
        assert!(!f.asked.contains_key(&b));
        // pan back: `a` is queued again instead of being stuck permanently missing
        f.want(&[a]);
        assert!(f.asked.contains_key(&a));
        let q = jobs.lock().unwrap();
        assert_eq!(q.len(), 1);
        assert_eq!(q[0].1, a);
    }
}
