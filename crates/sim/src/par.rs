const BANDS: usize = 16;

pub fn map<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    if items.len() < BANDS {
        return items.iter().map(f).collect();
    }
    let size = items.len().div_ceil(BANDS * 4).max(1);
    let next = std::sync::atomic::AtomicUsize::new(0);
    let mut parts: Vec<(usize, Vec<R>)> = std::thread::scope(|s| {
        let jobs: Vec<_> = (0..BANDS).map(|_| s.spawn(|| {
            let mut done = Vec::new();
            loop {
                let k = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(part) = items.chunks(size).nth(k) else { return done };
                done.push((k, part.iter().map(&f).collect()));
            }
        })).collect();
        jobs.into_iter().flat_map(|j| j.join().unwrap()).collect()
    });
    parts.sort_by_key(|p| p.0);
    parts.into_iter().flat_map(|p| p.1).collect()
}
