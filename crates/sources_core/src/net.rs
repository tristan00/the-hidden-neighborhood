//! Network access and the cache. The data folder (`out/cache`) is only a cache: anything in it
//! can be deleted and is fetched again. `MAPMAKER_OFFLINE=1` serves the cache only and fails at
//! once on anything missing.

use map::defs;
use anyhow::{anyhow, bail, Context, Result};
use serde::Deserialize;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NetDef {
    pub user_agent: String,
    /// seconds to connect before a server counts as down
    pub connect_s: u64,
    /// longest silence while waiting for an answer or its body, seconds
    pub silence_s: u64,
    /// longest a whole request may take, seconds
    pub request_s: u64,
    /// longest a whole-file download (`download`) may take, seconds
    pub download_s: u64,
    pub max_body_bytes: u64,
    /// times a named service (one a manifest gives, not one found by search) is asked again after
    /// going silent: national services stall now and then under load and answer on asking again
    pub named_silent_rounds: usize,
    /// rounds through a list of endpoints before giving up
    pub rounds: usize,
    pub pause_s: u64,
    pub error_excerpt: usize,
    pub cache_dir: String,
    /// requests in flight to one host at a time (sources fetch in parallel; a national service
    /// answers 429 when one map asks it dozens of things at once)
    pub per_host: usize,
}

/// HTTP status codes (RFC 9110, section 15): not found
pub const NOT_FOUND: u16 = 404;
/// partial content: the answer to a byte-range request (RFC 9110, 15.3.7)
pub const PARTIAL_CONTENT: u16 = 206;
/// the client-error class 4xx (RFC 9110, 15.5): the request was refused, asking again will not help
pub const CLIENT_ERRORS: std::ops::Range<i64> = 400..500;
/// FNV-1a 64-bit offset basis and prime (Fowler, Noll, Vo; IETF draft-eastlake-fnv, section 2.3)
const FNV_OFFSET: u64 = 0xcbf29ce484222325;
const FNV_PRIME: u64 = 0x100000001b3;

/// a slot for one request to the url's host, held until dropped
struct Slot(String);
static GATES: OnceLock<(std::sync::Mutex<std::collections::HashMap<String, usize>>, std::sync::Condvar)> = OnceLock::new();
fn gates() -> &'static (std::sync::Mutex<std::collections::HashMap<String, usize>>, std::sync::Condvar) {
    GATES.get_or_init(|| (std::sync::Mutex::new(std::collections::HashMap::new()), std::sync::Condvar::new()))
}
fn host_of(url: &str) -> String {
    url.split("://").nth(1).unwrap_or(url).split(['/', '?']).next().unwrap_or("").to_lowercase()
}
fn slot(url: &str) -> Slot {
    let host = host_of(url);
    let (m, cv) = gates();
    let mut g = m.lock().unwrap_or_else(|e| e.into_inner());
    while g.get(&host).copied().unwrap_or(0) >= def().per_host {
        g = cv.wait(g).unwrap_or_else(|e| e.into_inner());
    }
    *g.entry(host.clone()).or_default() += 1;
    Slot(host)
}
impl Drop for Slot {
    fn drop(&mut self) {
        let (m, cv) = gates();
        let mut g = m.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(n) = g.get_mut(&self.0) {
            *n = n.saturating_sub(1);
        }
        cv.notify_all();
    }
}

static D: OnceLock<NetDef> = OnceLock::new();
pub fn def() -> &'static NetDef {
    defs::once(&D, "net")
}

static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
fn agent() -> &'static ureq::Agent {
    AGENT.get_or_init(|| {
        let d = def();
        ureq::Agent::config_builder()
            .timeout_connect(Some(Duration::from_secs(d.connect_s)))
            .timeout_recv_response(Some(Duration::from_secs(d.silence_s)))
            .timeout_recv_body(Some(Duration::from_secs(d.silence_s)))
            .timeout_global(Some(Duration::from_secs(d.request_s)))
            .user_agent(&d.user_agent)
            .build()
            .into()
    })
}

static DOWNLOADER: OnceLock<ureq::Agent> = OnceLock::new();
fn downloader() -> &'static ureq::Agent {
    DOWNLOADER.get_or_init(|| {
        let d = def();
        ureq::Agent::config_builder()
            .timeout_connect(Some(Duration::from_secs(d.connect_s)))
            .timeout_recv_response(Some(Duration::from_secs(d.silence_s)))
            .timeout_global(Some(Duration::from_secs(d.download_s)))
            .user_agent(&d.user_agent)
            .build()
            .into()
    })
}

/// a large file streamed to `path` once (kept as the cache); returns whether it was cached
pub fn download(url: &str, path: &Path) -> Result<bool> {
    if path.exists() {
        return Ok(true);
    }
    if offline() {
        bail!("offline and not cached: {url}");
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let d = def();
    let part = path.with_extension("part");
    let mut last = anyhow!("no attempt");
    for round in 0..d.rounds {
        if round > 0 {
            std::thread::sleep(Duration::from_secs(d.pause_s));
        }
        let _slot = slot(url);
        match downloader().get(url).call() {
            Ok(mut r) => {
                let mut f = std::fs::File::create(&part)?;
                std::io::copy(&mut r.body_mut().as_reader(), &mut f).with_context(|| format!("downloading {url}"))?;
                drop(f);
                std::fs::rename(&part, path)?;
                return Ok(false);
            }
            Err(e) => last = anyhow!("{e}"),
        }
    }
    Err(last.context(format!("GET {url}")))
}

pub fn offline() -> bool {
    std::env::var("MAPMAKER_OFFLINE").map(|v| v == "1").unwrap_or(false)
}

pub fn cache_root() -> PathBuf {
    match std::env::var_os("MAPMAKER_CACHE") {
        Some(p) => PathBuf::from(p),
        None => defs::root().join(&def().cache_dir),
    }
}

pub fn excerpt(b: &[u8]) -> String {
    String::from_utf8_lossy(&b[..b.len().min(def().error_excerpt)]).replace('\n', " ")
}

fn read_body(mut r: ureq::http::Response<ureq::Body>) -> Result<Vec<u8>> {
    let mut v = vec![];
    r.body_mut().as_reader().take(def().max_body_bytes).read_to_end(&mut v)?;
    Ok(v)
}

/// GET; `Ok(None)` only when the server answers 404 (the thing does not exist there).
pub fn get_opt(url: &str) -> Result<Option<Vec<u8>>> {
    get_opt_with(url, 0)
}

/// GET from a service a manifest names: one that goes silent is asked again (`named_silent_rounds`)
pub fn get_opt_named(url: &str) -> Result<Option<Vec<u8>>> {
    get_opt_with(url, def().named_silent_rounds)
}

fn get_opt_with(url: &str, silent_rounds: usize) -> Result<Option<Vec<u8>>> {
    if offline() {
        bail!("offline and not cached: {url}");
    }
    let d = def();
    let mut last = anyhow!("no attempt");
    let mut silences = 0;
    for round in 0..d.rounds + silent_rounds {
        if round > 0 {
            std::thread::sleep(Duration::from_secs(d.pause_s));
        }
        let got = {
            let _slot = slot(url);
            agent().get(url).call().and_then(|r| Ok(read_body(r)))
        };
        match got {
            Ok(Ok(b)) => return Ok(Some(b)),
            // the body stalled part way
            Ok(Err(e)) => {
                silences += 1;
                if silences > silent_rounds {
                    return Err(e.context(format!("GET {url}")));
                }
                last = e;
            }
            Err(ureq::Error::StatusCode(NOT_FOUND)) => return Ok(None),
            Err(e @ ureq::Error::StatusCode(_)) => {
                if round + 1 >= d.rounds + silences {
                    return Err(anyhow!("{e}").context(format!("GET {url}")));
                }
                last = anyhow!("{e}");
            }
            Err(e) => {
                // a server that goes silent is not asked again, unless a manifest names it
                if matches!(e, ureq::Error::Timeout(_)) {
                    silences += 1;
                    if silences > silent_rounds {
                        return Err(anyhow!("{e}").context(format!("GET {url}")));
                    }
                }
                last = anyhow!("{e}");
            }
        }
    }
    Err(last.context(format!("GET {url}")))
}

pub fn get(url: &str) -> Result<Vec<u8>> {
    get_opt(url)?.ok_or_else(|| anyhow!("404 from {url}"))
}

pub fn get_json_named(url: &str) -> Result<serde_json::Value> {
    let b = get_opt_named(url)?.ok_or_else(|| anyhow!("404 from {url}"))?;
    serde_json::from_slice(&b).with_context(|| format!("not JSON from {url}: {}", excerpt(&b)))
}

pub fn get_json(url: &str) -> Result<serde_json::Value> {
    let b = get(url)?;
    serde_json::from_slice(&b).with_context(|| format!("not JSON from {url}: {}", excerpt(&b)))
}

/// GET a byte range; the server must answer 206.
pub fn get_range(url: &str, start: u64, len: u64) -> Result<Vec<u8>> {
    if offline() {
        bail!("offline and not cached: {url} [{start}+{len}]");
    }
    let _slot = slot(url);
    let r = agent()
        .get(url)
        .header("Range", format!("bytes={}-{}", start, start + len - 1))
        .call()
        .with_context(|| format!("GET {url} range {start}+{len}"))?;
    if r.status().as_u16() != PARTIAL_CONTENT {
        bail!("{url} ignored the byte range (status {})", r.status());
    }
    read_body(r)
}

/// POST a form to a list of equivalent endpoints, starting at `first`; `valid` rejects answers that
/// came back 200 but are errors. Each endpoint is tried in turn, for `rounds` rounds.
pub fn post_form(endpoints: &[String], first: usize, form: &[(&str, &str)], valid: impl Fn(&[u8]) -> Result<()>) -> Result<Vec<u8>> {
    if offline() {
        bail!("offline and not cached: POST {}", endpoints.join(" | "));
    }
    let d = def();
    let mut errs = vec![];
    for round in 0..d.rounds {
        if round > 0 {
            std::thread::sleep(Duration::from_secs(d.pause_s));
        }
        for k in 0..endpoints.len() {
            let url = &endpoints[(first + k) % endpoints.len()];
            match agent().post(url).send_form(form.iter().copied()) {
                Ok(r) => match read_body(r) {
                    Ok(b) => match valid(&b) {
                        Ok(()) => return Ok(b),
                        Err(e) => errs.push(format!("{url}: {e}")),
                    },
                    Err(e) => errs.push(format!("{url}: {e}")),
                },
                Err(e) => errs.push(format!("{url}: {e}")),
            }
        }
    }
    bail!("every endpoint failed: {}", errs.join("; "))
}

/// The cached bytes at `path`, or `make()` written there atomically.
pub fn cached_bytes(path: &Path, make: impl FnOnce() -> Result<Vec<u8>>) -> Result<(Vec<u8>, bool)> {
    if let Ok(b) = std::fs::read(path) {
        return Ok((b, true));
    }
    let b = make()?;
    write_atomic(path, &b)?;
    Ok((b, false))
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

/// A short stable hash for cache keys (FNV-1a).
pub fn hash8(s: &str) -> String {
    hash_bytes(s.as_bytes())
}

pub fn hash_bytes(b: &[u8]) -> String {
    let mut h: u64 = FNV_OFFSET;
    for x in b {
        h ^= *x as u64;
        h = h.wrapping_mul(FNV_PRIME);
    }
    format!("{:016x}", h)
}

pub fn urlenc(s: &str) -> String {
    let mut o = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => o.push(b as char),
            _ => o.push_str(&format!("%{b:02X}")),
        }
    }
    o
}
