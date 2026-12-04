use std::collections::BTreeMap;
use std::io::Read;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant, SystemTime};

use sha2::{Digest, Sha256};

pub const USER_AGENT: &str = "urban-life-mapgen/0.1";
const CACHE_VERSION: &str = "http_v2";
const MAX_CACHE_BYTES: usize = 64 * 1024 * 1024;
static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CacheMode {
    ReadWrite,
    ReadOnly,
    Disabled,
}

#[derive(Clone, Debug)]
pub struct NetPolicy {
    pub cache: CacheMode,
    pub cache_dir: PathBuf,
    pub default_concurrency: usize,
    pub polite_gap: Duration,
    pub volatile_ttl: Duration,
    pub static_ttl: Duration,
}

impl Default for NetPolicy {
    fn default() -> Self {
        let cache = match std::env::var("URBAN_LIFE_CACHE").ok().as_deref() {
            Some("0" | "off" | "false" | "disabled") => CacheMode::Disabled,
            Some("ro" | "readonly") => CacheMode::ReadOnly,
            _ => CacheMode::ReadWrite,
        };
        let default_concurrency = std::env::var("URBAN_LIFE_NET_CONCURRENCY")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(8usize)
            .clamp(1, 32);
        Self {
            cache,
            cache_dir: crate::data_dir().join("cache").join(CACHE_VERSION),
            default_concurrency,
            polite_gap: Duration::from_millis(1050),
            volatile_ttl: Duration::from_secs(24 * 3600),
            static_ttl: Duration::from_secs(30 * 24 * 3600),
        }
    }
}

struct HostRule {
    max_concurrent: usize,
    min_gap: Duration,
}

struct GateState {
    active: usize,
    last: Option<Instant>,
}

struct HostGate {
    state: Mutex<GateState>,
    cv: Condvar,
}

pub struct Permit {
    gate: Arc<HostGate>,
    gap: Duration,
}

impl Drop for Permit {
    fn drop(&mut self) {
        let mut st = lock(&self.gate.state);
        st.active = st.active.saturating_sub(1);
        if !self.gap.is_zero() {
            st.last = Some(Instant::now());
        }
        self.gate.cv.notify_one();
    }
}

struct Failure {
    message: String,
    retry: Option<Duration>,
}

pub struct HttpClient {
    policy: NetPolicy,
    agent: ureq::Agent,
    raw_agent: ureq::Agent,
    hosts: Mutex<BTreeMap<String, Arc<HostGate>>>,
    refused_until: Mutex<BTreeMap<String, Instant>>,
    in_flight: Mutex<BTreeMap<String, Weak<Mutex<()>>>>,
}

struct PermitReader {
    _permit: Permit,
    inner: Box<dyn Read + Send + Sync>,
}

impl Read for PermitReader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.inner.read(buf)
    }
}

impl HttpClient {
    pub fn new(policy: NetPolicy) -> Self {
        let max_per_host = policy.default_concurrency.max(12);
        let builder = || {
            ureq::AgentBuilder::new()
                .timeout_connect(Duration::from_secs(10))
                .user_agent(USER_AGENT)
                .max_idle_connections(64)
                .max_idle_connections_per_host(max_per_host)
        };
        Self {
            agent: builder().build(),
            raw_agent: builder().redirects(0).build(),
            policy,
            hosts: Mutex::new(BTreeMap::new()),
            refused_until: Mutex::new(BTreeMap::new()),
            in_flight: Mutex::new(BTreeMap::new()),
        }
    }

    pub fn policy(&self) -> &NetPolicy {
        &self.policy
    }

    fn host_rule(&self, h: &str) -> HostRule {
        let polite = h.contains("nominatim")
            || h.contains("overpass")
            || h == "api.openstreetmap.org"
            || h == "maps.mail.ru"
            || h.contains("wikidata.org")
            || h.contains("wikimedia.org");
        if polite {
            HostRule { max_concurrent: 1, min_gap: self.policy.polite_gap }
        } else if h == "tile.openstreetmap.org" {
            HostRule { max_concurrent: self.policy.default_concurrency.min(4), min_gap: Duration::ZERO }
        } else {
            HostRule { max_concurrent: self.policy.default_concurrency, min_gap: Duration::ZERO }
        }
    }

    fn host_gate(&self, h: &str) -> Arc<HostGate> {
        lock(&self.hosts)
            .entry(h.to_string())
            .or_insert_with(|| Arc::new(HostGate { state: Mutex::new(GateState { active: 0, last: None }), cv: Condvar::new() }))
            .clone()
    }

    fn acquire(&self, h: &str) -> Result<Permit, String> {
        if let Some(&until) = lock(&self.refused_until).get(h) {
            if Instant::now() < until {
                return Err(format!("{h} is cooling down after rate limiting"));
            }
        }
        let rule = self.host_rule(h);
        let gate = self.host_gate(h);
        let mut st = lock(&gate.state);
        loop {
            while st.active >= rule.max_concurrent {
                st = gate.cv.wait(st).unwrap_or_else(|e| e.into_inner());
            }
            if !rule.min_gap.is_zero() {
                if let Some(wait) = st.last.and_then(|t| rule.min_gap.checked_sub(t.elapsed())) {
                    drop(st);
                    std::thread::sleep(wait);
                    st = lock(&gate.state);
                    continue;
                }
                st.last = Some(Instant::now());
            }
            st.active += 1;
            return Ok(Permit { gate: gate.clone(), gap: rule.min_gap });
        }
    }

    pub fn hold(&self, url: &str) -> Result<Permit, String> {
        self.acquire(host(url))
    }

    fn cache_ttl(&self, url: &str) -> Option<Duration> {
        if self.policy.cache == CacheMode::Disabled {
            return None;
        }
        let volatile = url.contains("latest.json")
            || url.contains("catalog.json")
            || url.contains("resources.geojson")
            || url.contains("kaartbladindex.json");
        Some(if volatile { self.policy.volatile_ttl } else { self.policy.static_ttl })
    }

    fn cache_path(&self, key: &str) -> PathBuf {
        self.policy.cache_dir.join(&key[..2]).join(key)
    }

    fn in_flight_lock(&self, key: &str) -> Arc<Mutex<()>> {
        let mut map = lock(&self.in_flight);
        if let Some(existing) = map.get(key).and_then(Weak::upgrade) {
            return existing;
        }
        if map.len() > 256 {
            map.retain(|_, v| v.strong_count() > 0);
        }
        let arc = Arc::new(Mutex::new(()));
        map.insert(key.to_string(), Arc::downgrade(&arc));
        arc
    }

    fn send_once(
        &self,
        method: &str,
        url: &str,
        headers: &[(&str, &str)],
        form_body: Option<&str>,
        max_secs: u32,
        max_bytes: Option<usize>,
        expect_partial: bool,
    ) -> Result<Vec<u8>, Failure> {
        let h = host(url);
        let _permit = self.acquire(h).map_err(|message| Failure { message, retry: None })?;
        let mut req = self.agent.request(method, url).timeout(Duration::from_secs(max_secs.max(1) as u64));
        for &(k, v) in headers {
            req = req.set(k, v);
        }
        let resp = match form_body {
            Some(body) => req.set("Content-Type", "application/x-www-form-urlencoded").send_string(body),
            None => req.call(),
        };
        match resp {
            Ok(r) => {
                if expect_partial && r.status() != 206 {
                    return Err(Failure { message: format!("{url}: expected HTTP 206 for Range request, got {}", r.status()), retry: None });
                }
                let mut buf = Vec::new();
                let mut reader = r.into_reader();
                let read_res = match max_bytes {
                    Some(limit) => reader.take(limit as u64 + 1).read_to_end(&mut buf),
                    None => reader.read_to_end(&mut buf),
                };
                read_res.map_err(|e| Failure { message: format!("{url}: read failed: {e}"), retry: Some(Duration::from_millis(1200)) })?;
                if let Some(limit) = max_bytes {
                    if buf.len() > limit {
                        return Err(Failure { message: format!("{url}: response exceeded {limit} bytes"), retry: None });
                    }
                }
                Ok(buf)
            }
            Err(ureq::Error::Status(code, r)) => {
                if matches!(code, 406 | 429) {
                    let cool = r
                        .header("retry-after")
                        .and_then(|s| s.trim().parse::<u64>().ok())
                        .map_or(Duration::from_secs(60), |s| Duration::from_secs(s.clamp(5, 120)));
                    lock(&self.refused_until).insert(h.to_string(), Instant::now() + cool);
                }
                let retry = match code {
                    400..=499 => None,
                    _ => {
                        let wait = r
                            .header("retry-after")
                            .and_then(|s| s.trim().parse::<u64>().ok())
                            .map_or(Duration::from_millis(1500), |s| Duration::from_secs(s.min(120)));
                        Some(wait)
                    }
                };
                Err(Failure { message: format!("{url}: HTTP {code}"), retry })
            }
            Err(ureq::Error::Transport(t)) => Err(Failure {
                message: format!("{url}: {t}"),
                retry: Some(Duration::from_millis(1500)),
            }),
        }
    }

    fn fetch_uncached(
        &self,
        method: &str,
        url: &str,
        headers: &[(&str, &str)],
        form_body: Option<&str>,
        max_secs: u32,
        tries: u32,
        max_bytes: Option<usize>,
        expect_partial: bool,
    ) -> Result<Vec<u8>, String> {
        let mut k = 1;
        loop {
            match self.send_once(method, url, headers, form_body, max_secs, max_bytes, expect_partial) {
                Ok(b) => return Ok(b),
                Err(Failure { retry: Some(wait), .. }) if k < tries => std::thread::sleep(wait),
                Err(f) => return Err(f.message),
            }
            k += 1;
        }
    }

    fn fetch(
        &self,
        method: &str,
        url: &str,
        headers: &[(&str, &str)],
        form_body: Option<&str>,
        max_secs: u32,
        tries: u32,
        max_bytes: Option<usize>,
        expect_partial: bool,
    ) -> Result<Vec<u8>, String> {
        let ttl = self.cache_ttl(url);
        let key = ttl.map(|_| cache_key(method, url, headers, form_body));
        if let (Some(ttl), Some(key)) = (ttl, &key) {
            let path = self.cache_path(key);
            if let Some(hit) = read_cache(&path, ttl) {
                return Ok(hit);
            }
            let guard = self.in_flight_lock(key);
            let _lock = lock(&guard);
            if let Some(hit) = read_cache(&path, ttl) {
                return Ok(hit);
            }
            let data = self.fetch_uncached(method, url, headers, form_body, max_secs, tries, max_bytes, expect_partial)?;
            if self.policy.cache == CacheMode::ReadWrite {
                write_cache(&path, &data);
            }
            return Ok(data);
        }
        self.fetch_uncached(method, url, headers, form_body, max_secs, tries, max_bytes, expect_partial)
    }

    pub fn get(&self, url: &str, max_secs: u32) -> Result<Vec<u8>, String> {
        self.fetch("GET", url, &[], None, max_secs, 1, None, false)
    }

    pub fn get_limited(&self, url: &str, max_secs: u32, max_bytes: usize) -> Result<Vec<u8>, String> {
        self.fetch("GET", url, &[], None, max_secs, 1, Some(max_bytes), false)
    }

    pub fn get_retry(&self, url: &str, max_secs: u32, tries: u32) -> Result<Vec<u8>, String> {
        self.fetch("GET", url, &[], None, max_secs, tries.max(1), None, false)
    }

    pub fn get_with_headers(&self, url: &str, headers: &[(&str, &str)], max_secs: u32) -> Result<Vec<u8>, String> {
        self.fetch("GET", url, headers, None, max_secs, 2, None, false)
    }

    pub fn get_json(&self, url: &str, max_secs: u32, tries: u32) -> Result<serde_json::Value, String> {
        let bytes = self.get_retry(url, max_secs, tries)?;
        serde_json::from_slice(&bytes).map_err(|e| format!("{url}: {e}"))
    }

    pub fn get_json_headers(&self, url: &str, headers: &[(&str, &str)], max_secs: u32) -> Result<serde_json::Value, String> {
        let bytes = self.get_with_headers(url, headers, max_secs)?;
        serde_json::from_slice(&bytes).map_err(|e| format!("{url}: {e}"))
    }

    pub fn post_form(&self, url: &str, fields: &[(&str, &str)], max_secs: u32) -> Result<Vec<u8>, String> {
        let body = fields.iter().map(|(k, v)| format!("{}={}", enc(k), enc(v))).collect::<Vec<_>>().join("&");
        self.fetch("POST", url, &[], Some(&body), max_secs, 2, None, false)
    }

    pub fn get_range(&self, url: &str, start: u64, len: u64) -> Result<Vec<u8>, String> {
        if len == 0 {
            return Ok(Vec::new());
        }
        let range = format!("bytes={start}-{}", start + len - 1);
        let body = self.fetch("GET", url, &[("Range", &range)], None, 120, 3, Some(len as usize), start > 0)?;
        if body.is_empty() || body.len() as u64 > len {
            return Err(format!("{url} [{range}]: got {} bytes for a {len}-byte range", body.len()));
        }
        Ok(body)
    }

    fn open_stream(&self, url: &str, init_cookie: Option<&str>, max_secs: u32) -> Result<(ureq::Response, Permit, String), String> {
        let mut jar: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
        let mut current = url.to_string();
        if let Some(c) = init_cookie {
            let entry = jar.entry(host(&current).to_string()).or_default();
            for part in c.split(';') {
                if let Some((k, v)) = part.trim().split_once('=') {
                    entry.insert(k.trim().to_string(), v.trim().to_string());
                }
            }
        }
        for _ in 0..10 {
            let h = host(&current).to_string();
            let permit = self.acquire(&h)?;
            let mut req = self.raw_agent.get(&current).timeout(Duration::from_secs(max_secs.max(1) as u64));
            if let Some(host_jar) = jar.get(&h).filter(|m| !m.is_empty()) {
                let header = host_jar.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("; ");
                req = req.set("Cookie", &header);
            }
            let resp = match req.call() {
                Ok(r) => r,
                Err(ureq::Error::Status(code @ (429 | 406), _)) => {
                    lock(&self.refused_until).insert(h, Instant::now() + Duration::from_secs(60));
                    return Err(format!("{current}: HTTP {code}"));
                }
                Err(e) => return Err(format!("{current}: {e}")),
            };
            let host_jar = jar.entry(h).or_default();
            for sc in resp.all("set-cookie") {
                if let Some((k, v)) = sc.split(';').next().and_then(|p| p.split_once('=')) {
                    host_jar.insert(k.trim().to_string(), v.trim().to_string());
                }
            }
            let code = resp.status();
            if matches!(code, 301 | 302 | 303 | 307 | 308) {
                let Some(loc) = resp.header("location") else { return Err(format!("{current}: HTTP {code} without Location")) };
                current = resolve_redirect(&current, loc);
                continue;
            }
            let cookies = host_jar.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("; ");
            return Ok((resp, permit, cookies));
        }
        Err(format!("{url}: too many redirects"))
    }

    pub fn get_reader(&self, url: &str, cookies: Option<&str>, max_secs: u32) -> Result<Box<dyn Read + Send + Sync>, String> {
        let (resp, permit, _) = self.open_stream(url, cookies, max_secs)?;
        Ok(Box::new(PermitReader { _permit: permit, inner: resp.into_reader() }))
    }

    pub fn get_with_cookies(&self, url: &str, max_secs: u32) -> Result<(Vec<u8>, String), String> {
        let (resp, _permit, cookies) = self.open_stream(url, None, max_secs)?;
        let mut buf = Vec::new();
        resp.into_reader().read_to_end(&mut buf).map_err(|e| format!("{url}: read failed: {e}"))?;
        Ok((buf, cookies))
    }
}

fn resolve_redirect(base: &str, loc: &str) -> String {
    if loc.starts_with("http://") || loc.starts_with("https://") {
        return loc.to_string();
    }
    let Some((scheme, rest)) = base.split_once("://") else { return loc.to_string() };
    let authority = rest.split(['/', '?']).next().unwrap_or(rest);
    if loc.starts_with('/') {
        format!("{scheme}://{authority}{loc}")
    } else {
        let dir = base.split('?').next().unwrap_or(base);
        let prefix = dir.rsplit_once('/').map_or(dir, |p| p.0);
        format!("{prefix}/{loc}")
    }
}

fn host(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |p| p.1);
    rest.split(['/', '?']).next().unwrap_or(rest)
}

fn cache_key(method: &str, url: &str, headers: &[(&str, &str)], body: Option<&str>) -> String {
    let mut h = Sha256::new();
    h.update(method.as_bytes());
    h.update(b"\0");
    h.update(url.as_bytes());
    for (k, v) in headers {
        h.update(b"\0");
        h.update(k.as_bytes());
        h.update(b"=");
        h.update(v.as_bytes());
    }
    if let Some(b) = body {
        h.update(b"\0");
        h.update(b.as_bytes());
    }
    let digest = h.finalize();
    let mut hex = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{b:02x}");
    }
    hex
}

fn read_cache(path: &PathBuf, ttl: Duration) -> Option<Vec<u8>> {
    let meta = std::fs::metadata(path).ok()?;
    let modified = meta.modified().ok()?;
    let age = SystemTime::now().duration_since(modified).unwrap_or(Duration::ZERO);
    if age > ttl || meta.len() == 0 {
        return None;
    }
    std::fs::read(path).ok().filter(|b| !b.is_empty())
}

pub(crate) fn has_json_remark(data: &[u8]) -> bool {
    let tail_start = data.len().saturating_sub(4096);
    let head = &data[..data.len().min(1024)];
    let tail = &data[tail_start..];
    let has_word = |b: &[u8]| b.windows(8).any(|w| w.eq_ignore_ascii_case(b"\"remark\""));
    if !has_word(head) && !has_word(tail) {
        return false;
    }
    serde_json::from_slice::<serde_json::Value>(data).ok().is_some_and(|v| v.get("remark").is_some())
}

fn is_cacheable(data: &[u8]) -> bool {
    if data.is_empty() || data.len() > MAX_CACHE_BYTES {
        return false;
    }
    let head = String::from_utf8_lossy(&data[..data.len().min(512)]);
    let trimmed = head.trim_start();
    if trimmed.is_empty() {
        return true;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("<!doctype html") || lower.starts_with("<html") || lower.contains("<serviceexceptionreport") || lower.contains("<exceptionreport") || lower.contains("<ows:exception") {
        return false;
    }
    if trimmed.starts_with('{') && (lower.starts_with("{\"error\"") || has_json_remark(data)) {
        return false;
    }
    true
}

fn write_cache(path: &PathBuf, data: &[u8]) {
    if !is_cacheable(data) {
        return;
    }
    let Some(dir) = path.parent() else { return };
    if std::fs::create_dir_all(dir).is_err() {
        return;
    }
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = path.with_extension(format!("part.{}.{seq}", std::process::id()));
    if std::fs::write(&tmp, data).is_ok() && std::fs::rename(&tmp, path).is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
}

pub fn enc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            o.push(b as char);
        } else {
            o.push_str(&format!("%{b:02X}"));
        }
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distinct_hosts_do_not_block_each_other() {
        let client = HttpClient::new(NetPolicy::default());
        let t0 = Instant::now();
        std::thread::scope(|s| {
            let a = s.spawn(|| client.hold("https://alpha.example.invalid/a"));
            let b = s.spawn(|| client.hold("https://beta.example.invalid/b"));
            a.join().unwrap().unwrap();
            b.join().unwrap().unwrap();
        });
        assert!(t0.elapsed() < Duration::from_millis(500));
    }

    #[test]
    fn fast_host_allows_concurrent_requests() {
        let client = HttpClient::new(NetPolicy::default());
        let t0 = Instant::now();
        std::thread::scope(|s| {
            let a = s.spawn(|| client.hold("https://tiles.arcgis.com/tile/1"));
            let b = s.spawn(|| client.hold("https://tiles.arcgis.com/tile/2"));
            a.join().unwrap().unwrap();
            b.join().unwrap().unwrap();
        });
        assert!(t0.elapsed() < Duration::from_millis(200));
    }

    #[test]
    fn soft_error_bodies_are_never_cached() {
        assert!(!is_cacheable(b"<html><body>502 Bad Gateway</body></html>"));
        assert!(!is_cacheable(b"{\"error\":{\"code\":400,\"message\":\"bad\"}}"));
        assert!(!is_cacheable(b"<ServiceExceptionReport><ServiceException>err</ServiceException></ServiceExceptionReport>"));
        assert!(is_cacheable(b"{\"elements\":[]}"));
        assert!(is_cacheable(b"\x89PNG\r\n\x1a\n"));
        let pad = " ".repeat(1024);
        let timeout = format!("{{\"version\":0.6,\"elements\":[{pad}],\"remark\":\"runtime error: timeout\"}}");
        assert!(!is_cacheable(timeout.as_bytes()));
        let osm_tag = format!("{{\"version\":0.6,\"elements\":[{{\"type\":\"node\",\"id\":1,\"tags\":{{\"remark\":\"historic\"}}}}{pad}]}}");
        assert!(is_cacheable(osm_tag.as_bytes()));
    }

    #[test]
    fn cache_mode_disabled_skips_cache_ttl() {
        let mut p = NetPolicy::default();
        p.cache = CacheMode::Disabled;
        let off = HttpClient::new(p.clone());
        assert_eq!(off.policy().cache, CacheMode::Disabled);
        assert!(off.cache_ttl("https://tiles.arcgis.com/tile/1").is_none());
        p.cache = CacheMode::ReadWrite;
        let rw = HttpClient::new(p.clone());
        assert_eq!(rw.cache_ttl("https://example.com/catalog.json"), Some(p.volatile_ttl));
        assert_eq!(rw.cache_ttl("https://tiles.arcgis.com/tile/1"), Some(p.static_ttl));
    }
}
