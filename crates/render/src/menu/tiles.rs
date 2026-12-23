use super::def::MenuDef;
use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};

pub type Key = (u32, u32, u32);

pub fn world_m() -> f64 {
    2.0 * std::f64::consts::PI * map::proj::geodesy().mercator_radius
}

pub fn tile_m(z: u32) -> f64 {
    world_m() / (1u64 << z) as f64
}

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

pub fn corner(k: Key) -> [f64; 2] {
    let t = tile_m(k.0);
    let half = world_m() / 2.0;
    [k.1 as f64 * t - half, half - k.2 as f64 * t]
}

pub fn grade_nocturnal_tile(rgba: &mut [u8]) {
    for px in rgba.chunks_exact_mut(4) {
        let r = px[0] as f32 / 255.0;
        let g = px[1] as f32 / 255.0;
        let b = px[2] as f32 / 255.0;
        let max_c = r.max(g).max(b);
        let min_c = r.min(g).min(b);
        let sat = max_c - min_c;
        let luma = 0.299 * r + 0.587 * g + 0.114 * b;
        let out: [f32; 3] = if luma >= 0.965 && sat < 0.06 {
            [74.0, 84.0, 98.0]
        } else if sat >= 0.08 && r > b + 0.07 && luma >= 0.55 {
            [114.0 * luma, 98.0 * luma, 72.0 * luma]
        } else if g > r + 0.03 && g > b + 0.015 && luma > 0.42 {
            let k = 0.75 + 0.25 * luma;
            [22.0 * k, 46.0 * k, 42.0 * k]
        } else if b > r + 0.05 && b >= g && luma > 0.42 {
            let k = 0.75 + 0.25 * luma;
            [12.0 * k, 25.0 * k, 46.0 * k]
        } else if luma < 0.48 {
            let t = ((0.48 - luma) / 0.48).clamp(0.0, 1.0);
            [52.0 + 112.0 * t, 64.0 + 114.0 * t, 82.0 + 112.0 * t]
        } else {
            let inv = ((0.965 - luma) / 0.485).clamp(0.0, 1.0);
            [17.0 + 26.0 * inv, 24.0 + 30.0 * inv, 35.0 + 36.0 * inv]
        };
        px[0] = out[0].clamp(0.0, 255.0) as u8;
        px[1] = out[1].clamp(0.0, 255.0) as u8;
        px[2] = out[2].clamp(0.0, 255.0) as u8;
    }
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

fn fetch(url: &str, cache: &std::path::Path, max_age: std::time::Duration, k: Key) -> anyhow::Result<Vec<u8>> {
    let p = path_of(cache, k);
    let fresh = std::fs::metadata(&p)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.elapsed().ok())
        .is_some_and(|age| age < max_age);
    if fresh {
        return Ok(std::fs::read(&p)?);
    }
    let u = url
        .replace("{z}", &k.0.to_string())
        .replace("{x}", &k.1.to_string())
        .replace("{y}", &k.2.to_string());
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

    pub fn want(&mut self, keys: &[Key]) {
        let g = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        let mut added = false;
        if let Ok(mut q) = self.jobs.lock() {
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
        f.want(&[b]);
        assert!(!f.asked.contains_key(&a));
        assert!(f.asked.contains_key(&b));
        tx.send((b, None)).unwrap();
        assert!(f.fetched().is_empty());
        assert!(!f.asked.contains_key(&b));
        f.want(&[a]);
        assert!(f.asked.contains_key(&a));
        let q = jobs.lock().unwrap();
        assert_eq!(q.len(), 1);
        assert_eq!(q[0].1, a);
    }

    #[test]
    fn nocturnal_tile_grading_darkens_daytime_osm_into_prussian_slate() {
        let mut px = [
            242, 239, 233, 255,
            255, 255, 255, 255,
            200, 250, 204, 255,
            170, 211, 223, 255,
            252, 214, 164, 255,
        ];
        grade_nocturnal_tile(&mut px);
        assert!(px[0] < 35 && px[1] < 40 && px[2] < 50 && px[2] > px[0]);
        assert!(px[4] > px[0] && px[4] < 110);
        assert!(px[9] > px[8] && px[9] < 60);
        assert!(px[14] > px[12] && px[14] < 60);
        assert!(px[16] > px[18] && px[16] < 130);
    }
}
