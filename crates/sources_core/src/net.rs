//! Network access. Every request goes through one place, which keeps to each host's limits (in
//! flight at once, gap between requests: `defs/net.toml`), waits out a server's Retry-After when
//! it is short and fails at once when it is long, and asks a stalled named service again.
//! `MAPMAKER_OFFLINE=1` serves the cache only and fails at once on anything missing.
//! The cache itself is `cache`; its functions are re-exported here.

use map::defs;
use anyhow::{anyhow, bail, Context, Result};
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap};
use std::io::Read;
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

pub use crate::cache::{cache_root, cached_bytes, cached_derived, cached_index, cached_json, cached_json_derived, cached_json_index, cached_page, offline, soft_error, write_atomic, Ttl};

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
    /// threads one fan-out of requests (`par_map`) runs on: its own threads, never the shared
    /// pool, so a call waiting on a busy host holds up only itself
    pub fan_out: usize,
    /// a Retry-After up to this long is waited out; a longer one fails the request at once and the
    /// host is not asked again until it has passed (seconds)
    pub retry_after_max_s: u64,
    /// a host that could not be reached on a request's last try is not asked again for this long
    /// (seconds): every other request to it fails at once instead of waiting out the connect timeout
    pub down_s: u64,
    /// cache lifetimes by class
    pub ttl: TtlDef,
    /// bytes at the start of a body examined for an error page
    pub soft_error_bytes: usize,
    /// hosts with their own limits (usage policies)
    #[serde(default)]
    pub host: Vec<HostDef>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TtlDef {
    /// catalogue answers and dataset indexes (new editions appear in them), hours
    pub index_h: f64,
    /// everything else fetched, days
    pub data_d: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HostDef {
    pub name: String,
    pub in_flight: usize,
    /// seconds between the starts of two requests
    pub gap_s: f64,
    /// where the limit comes from (the host's usage policy)
    #[allow(dead_code)]
    pub policy: String,
}

/// HTTP status codes (RFC 9110, section 15): not found
pub const NOT_FOUND: u16 = 404;
/// partial content: the answer to a byte-range request (RFC 9110, 15.3.7)
pub const PARTIAL_CONTENT: u16 = 206;
/// the client-error class 4xx (RFC 9110, 15.5): the request was refused, asking again will not help
pub const CLIENT_ERRORS: std::ops::Range<i64> = 400..500;
/// too many requests (RFC 6585, section 4) and service unavailable (RFC 9110, 15.6.4): the two
/// answers that come with a Retry-After
pub const TOO_MANY: u16 = 429;
pub const UNAVAILABLE: u16 = 503;
/// the success class 2xx (RFC 9110, 15.3)
const SUCCESS: std::ops::Range<u16> = 200..300;
/// the server-error class 5xx (RFC 9110, 15.6)
const SERVER_ERRORS: std::ops::Range<u16> = 500..600;
/// FNV-1a 64-bit offset basis and prime (Fowler, Noll, Vo; IETF draft-eastlake-fnv, section 2.3)
const FNV_OFFSET: u64 = 0xcbf29ce484222325;
const FNV_PRIME: u64 = 0x100000001b3;

static D: OnceLock<NetDef> = OnceLock::new();
pub fn def() -> &'static NetDef {
    defs::once(&D, "net")
}

/// per host: requests in flight, when the last one started, and until when it is not asked
#[derive(Default)]
struct HostState {
    in_flight: usize,
    last: Option<Instant>,
    refused_until: Option<(Instant, String)>,
}

static GATES: OnceLock<(Mutex<HashMap<String, HostState>>, Condvar)> = OnceLock::new();
fn gates() -> &'static (Mutex<HashMap<String, HostState>>, Condvar) {
    GATES.get_or_init(|| (Mutex::new(HashMap::new()), Condvar::new()))
}

/// requests answered and bytes read per host in this run (SRC116), for the ledger
static TRAFFIC: OnceLock<Mutex<BTreeMap<String, (usize, usize)>>> = OnceLock::new();

fn count(url: &str, bytes: usize) {
    let mut t = TRAFFIC.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    let e = t.entry(host_of(url)).or_default();
    e.0 += 1;
    e.1 += bytes;
}

/// requests answered and bytes read per host so far in this run
pub fn traffic() -> BTreeMap<String, (usize, usize)> {
    TRAFFIC.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner()).clone()
}

pub fn host_of(url: &str) -> String {
    url.split("://").nth(1).unwrap_or(url).split(['/', '?']).next().unwrap_or("").to_lowercase()
}

/// a slot for one request to the url's host, held until dropped
pub struct Slot(String);

/// wait for a slot: at most `limit` (or the host's own limit, if lower) in flight, and the host's
/// gap since the last start; fails when the host asked to be left alone for longer than we wait
pub fn slot(url: &str, limit: usize) -> Result<Slot> {
    let host = host_of(url);
    let d = def();
    let own = d.host.iter().find(|h| host == h.name || host.ends_with(&format!(".{}", h.name)));
    let limit = own.map(|h| h.in_flight).unwrap_or(d.per_host).min(limit).max(1);
    let gap = Duration::from_secs_f64(own.map(|h| h.gap_s).unwrap_or(0.0));
    let (m, cv) = gates();
    let mut g = m.lock().unwrap_or_else(|e| e.into_inner());
    if !g.contains_key(&host) {
        // another process (a parallel dump, an earlier build) may have found the host unreachable
        if let Some((left, why)) = down_elsewhere(&host) {
            g.entry(host.clone()).or_default().refused_until = Some((Instant::now() + left, why));
        }
    }
    loop {
        let st = g.entry(host.clone()).or_default();
        if let Some((until, why)) = &st.refused_until {
            if Instant::now() < *until {
                bail!("{host} is left alone for {:.0} s more ({why})", (*until - Instant::now()).as_secs_f64());
            }
        }
        let wait_gap = st.last.map(|l| (l + gap).saturating_duration_since(Instant::now())).unwrap_or_default();
        if st.in_flight < limit && wait_gap.is_zero() {
            st.in_flight += 1;
            st.last = Some(Instant::now());
            return Ok(Slot(host));
        }
        g = if wait_gap.is_zero() { cv.wait(g).unwrap_or_else(|e| e.into_inner()) } else { cv.wait_timeout(g, wait_gap).unwrap_or_else(|e| e.into_inner()).0 };
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        let (m, cv) = gates();
        let mut g = m.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(st) = g.get_mut(&self.0) {
            st.in_flight = st.in_flight.saturating_sub(1);
        }
        cv.notify_all();
    }
}

/// the request never reached the host: its name did not resolve or no connection was made
fn unreachable(e: &ureq::Error) -> bool {
    match e {
        ureq::Error::HostNotFound | ureq::Error::ConnectionFailed => true,
        ureq::Error::Timeout(t) => matches!(t, ureq::Timeout::Resolve | ureq::Timeout::Connect),
        ureq::Error::Io(io) => io.kind() == std::io::ErrorKind::ConnectionRefused,
        _ => false,
    }
}

/// the host is left alone for `down_s` after a request's last try could not reach it, by this
/// process and (through a file in the cache) by the others started in that time
fn mark_down(url: &str, e: &ureq::Error) {
    if unreachable(e) {
        let why = format!("not reached: {e}");
        refuse_host(url, Duration::from_secs(def().down_s), why.clone());
        let until = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs() + def().down_s;
        let dir = crate::cache::cache_root().join(DOWN_DIR);
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::fs::write(dir.join(host_of(url).replace(':', "_")), format!("{until} {why}"));
    }
}

/// the folder in the cache naming hosts found unreachable: one file per host, "<until unix s> <why>"
const DOWN_DIR: &str = "_hosts_down";

/// how much longer another process asked to leave the host alone, and why
fn down_elsewhere(host: &str) -> Option<(Duration, String)> {
    let s = std::fs::read_to_string(crate::cache::cache_root().join(DOWN_DIR).join(host.replace(':', "_"))).ok()?;
    let (until, why) = s.split_once(' ')?;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
    let left = until.parse::<u64>().ok()?.checked_sub(now).filter(|l| *l > 0)?;
    Some((Duration::from_secs(left), format!("{why}, found by another run")))
}

fn refuse_host(url: &str, wait: Duration, why: String) {
    let (m, _) = gates();
    let mut g = m.lock().unwrap_or_else(|e| e.into_inner());
    g.entry(host_of(url)).or_default().refused_until = Some((Instant::now() + wait, why));
}

/// the seconds a Retry-After header asks for: a number of seconds, or an HTTP date (RFC 9110,
/// 10.2.3) which is not parsed here and counts as longer than any wait
pub fn retry_after_s(v: Option<&str>) -> Option<u64> {
    let v = v?.trim();
    Some(v.parse::<u64>().unwrap_or(u64::MAX))
}

fn build_agent(answer_s: u64, global_s: u64) -> ureq::Agent {
    let d = def();
    ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(d.connect_s)))
        .timeout_recv_response(Some(Duration::from_secs(answer_s)))
        .timeout_recv_body(Some(Duration::from_secs(answer_s)))
        .timeout_global(Some(Duration::from_secs(global_s)))
        .user_agent(&d.user_agent)
        .http_status_as_error(false)
        .build()
        .into()
}

static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
fn agent() -> &'static ureq::Agent {
    AGENT.get_or_init(|| build_agent(def().silence_s, def().request_s))
}

/// how one request is made: extra headers, a longer answer time (slow registers), fewer requests
/// in flight than the host's limit, whether a stalled service is asked again
#[derive(Clone, Debug, Default)]
pub struct Req {
    pub headers: BTreeMap<String, String>,
    pub answer_s: Option<u64>,
    pub parallel: Option<usize>,
    pub named: bool,
    pub range: Option<(u64, u64)>,
}

/// one HTTP exchange's outcome
enum Answer {
    Body(Vec<u8>),
    NotFound,
}

const MAX_RATE_RETRIES: usize = 3;

fn backoff_sleep(d: &NetDef, rate_hits: usize) {
    let secs = if rate_hits > 0 {
        d.pause_s.saturating_mul(1u64 << rate_hits.min(4)).min(d.retry_after_max_s)
    } else {
        d.pause_s
    };
    std::thread::sleep(Duration::from_secs(secs));
}

fn read_excerpt(resp: &mut ureq::http::Response<ureq::Body>, limit: usize) -> String {
    let mut v = vec![];
    let _ = resp.body_mut().as_reader().take(limit as u64).read_to_end(&mut v);
    excerpt(&v)
}

/// handles a 429/503 response: waits out short `Retry-After` (returning `Ok(note)` to retry),
/// or refuses the host and returns `Err(fatal)` for long/date `Retry-After`
fn handle_rate_limit(url: &str, code: u16, after: Option<u64>, resp: &mut ureq::http::Response<ureq::Body>, slot: Slot, d: &NetDef) -> Result<anyhow::Error> {
    let ex = read_excerpt(resp, d.error_excerpt);
    match after {
        Some(s) if s <= d.retry_after_max_s => {
            drop(slot);
            std::thread::sleep(Duration::from_secs(s));
            Ok(anyhow!("status {code}, waited the {s} s it asked"))
        }
        Some(s) => {
            let why = format!("status {code}, Retry-After {}", if s == u64::MAX { "a date".to_string() } else { format!("{s} s") });
            refuse_host(url, Duration::from_secs(s.min(d.retry_after_max_s.saturating_mul(d.rounds as u64 + 1))), why.clone());
            Err(anyhow!("GET {url}: {why}: {ex}"))
        }
        None => Ok(anyhow!("status {code}: {ex}")),
    }
}

/// GET under the host's limits; `Ok(None)` only for 404. 429/503 with a short Retry-After are
/// waited out; 5xx and stalls are asked again (`rounds`, plus `named_silent_rounds` for a named
/// service); other 4xx fail at once.
pub fn get_req(url: &str, rq: &Req) -> Result<Option<Vec<u8>>> {
    if offline() {
        bail!("offline and not cached: {url}");
    }
    let d = def();
    let custom = rq.answer_s.map(|a| build_agent(a.max(d.silence_s), a.max(d.request_s)));
    let ag = custom.as_ref().unwrap_or_else(|| agent());
    let silent_rounds = if rq.named { d.named_silent_rounds } else { 0 };
    let mut last = anyhow!("no attempt");
    let mut silences = 0;
    let mut rate_hits = 0;
    let mut round = 0;
    while round < d.rounds + silences.min(silent_rounds) + rate_hits.min(MAX_RATE_RETRIES) {
        if round > 0 {
            backoff_sleep(d, rate_hits);
        }
        round += 1;
        let got: Result<Answer, (anyhow::Error, bool, bool, Option<ureq::Error>)> = {
            let _slot = slot(url, rq.parallel.unwrap_or(d.per_host))?;
            let mut r = ag.get(url);
            for (k, v) in &rq.headers {
                r = r.header(k.as_str(), v.as_str());
            }
            if let Some((start, len)) = rq.range {
                r = r.header("Range", format!("bytes={}-{}", start, start + len - 1));
            }
            match r.call() {
                Err(e) => Err((anyhow!("{e}"), matches!(e, ureq::Error::Timeout(_)) || matches!(e, ureq::Error::Io(_)), false, Some(e))),
                Ok(mut resp) => {
                    let code = resp.status().as_u16();
                    let after = retry_after_s(resp.headers().get("retry-after").and_then(|v| v.to_str().ok()));
                    if code == NOT_FOUND {
                        Ok(Answer::NotFound)
                    } else if SUCCESS.contains(&code) {
                        if rq.range.is_some() && code != PARTIAL_CONTENT {
                            return Err(anyhow!("{url} ignored the byte range (status {code})"));
                        }
                        let mut v = vec![];
                        match resp.body_mut().as_reader().take(d.max_body_bytes).read_to_end(&mut v) {
                            Ok(_) => {
                                count(url, v.len());
                                Ok(Answer::Body(v))
                            }
                            Err(e) => Err((anyhow!("body stalled: {e}"), true, false, None)),
                        }
                    } else if code == TOO_MANY || code == UNAVAILABLE {
                        let note = handle_rate_limit(url, code, after, &mut resp, _slot, d)?;
                        Err((note, false, true, None))
                    } else if SERVER_ERRORS.contains(&code) {
                        Err((anyhow!("status {code}"), false, false, None))
                    } else {
                        return Err(anyhow!("GET {url}: status {code}: {}", read_excerpt(&mut resp, d.error_excerpt)));
                    }
                }
            }
        };
        match got {
            Ok(Answer::Body(b)) => return Ok(Some(b)),
            Ok(Answer::NotFound) => return Ok(None),
            Err((e, stalled, throttled, cause)) => {
                silences += usize::from(stalled);
                rate_hits += usize::from(throttled);
                let max_rounds = d.rounds + silences.min(silent_rounds) + rate_hits.min(MAX_RATE_RETRIES);
                // a stall past the silent rounds ends it, as does the last round
                if (stalled && silences > silent_rounds) || (throttled && rate_hits > MAX_RATE_RETRIES) || round >= max_rounds {
                    if let Some(c) = &cause {
                        mark_down(url, c);
                    }
                    return Err(e.context(format!("GET {url}")));
                }
                last = e;
            }
        }
    }
    Err(last.context(format!("GET {url}")))
}

/// GET; `Ok(None)` only when the server answers 404 (the thing does not exist there).
pub fn get_opt(url: &str) -> Result<Option<Vec<u8>>> {
    get_req(url, &Req::default())
}

/// GET from a service a manifest names: one that goes silent is asked again (`named_silent_rounds`)
pub fn get_opt_named(url: &str) -> Result<Option<Vec<u8>>> {
    get_req(url, &Req { named: true, ..Default::default() })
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
    get_req(url, &Req { range: Some((start, len)), ..Default::default() })?.ok_or_else(|| anyhow!("404 from {url} [{start}+{len}]"))
}

/// a remote file's length, from the total in the server's answer to a one-byte range
/// (Content-Range "bytes 0-0/<total>", RFC 9110, 14.4)
pub fn size_of(url: &str) -> Result<u64> {
    if offline() {
        bail!("offline: the length of {url} is not cached");
    }
    let _slot = slot(url, def().per_host)?;
    let r = agent().get(url).header("Range", "bytes=0-0").call().with_context(|| format!("GET {url} (length)"))?;
    let code = r.status().as_u16();
    if code != PARTIAL_CONTENT {
        bail!("{url}: no byte ranges (status {code})");
    }
    let cr = r.headers().get("content-range").and_then(|v| v.to_str().ok()).with_context(|| format!("{url}: no Content-Range"))?;
    cr.rsplit('/').next().and_then(|t| t.trim().parse::<u64>().ok()).with_context(|| format!("{url}: Content-Range {cr} gives no length"))
}

pub fn excerpt(b: &[u8]) -> String {
    String::from_utf8_lossy(&b[..b.len().min(def().error_excerpt)]).replace('\n', " ")
}

static DOWNLOADER: OnceLock<ureq::Agent> = OnceLock::new();
fn downloader() -> &'static ureq::Agent {
    DOWNLOADER.get_or_init(|| build_agent(def().silence_s, def().download_s))
}

/// a large file streamed to `path` once (kept as the cache); returns whether it was cached.
/// Handles 429/503 Retry-After and exponential backoff like `get_req`.
pub fn download(url: &str, path: &std::path::Path) -> Result<bool> {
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
    let mut rate_hits = 0usize;
    let mut round = 0usize;
    while round < d.rounds + rate_hits.min(MAX_RATE_RETRIES) {
        if round > 0 {
            backoff_sleep(d, rate_hits);
        }
        round += 1;
        let _slot = slot(url, d.per_host)?;
        match downloader().get(url).call() {
            Ok(mut r) => {
                let code = r.status().as_u16();
                let after = retry_after_s(r.headers().get("retry-after").and_then(|v| v.to_str().ok()));
                if SUCCESS.contains(&code) {
                    let mut f = std::fs::File::create(&part)?;
                    match std::io::copy(&mut r.body_mut().as_reader(), &mut f) {
                        Ok(n) => {
                            drop(f);
                            count(url, n as usize);
                            std::fs::rename(&part, path)?;
                            return Ok(false);
                        }
                        Err(e) => {
                            drop(f);
                            let _ = std::fs::remove_file(&part);
                            last = anyhow!("downloading {url}: {e}");
                        }
                    }
                } else if code == TOO_MANY || code == UNAVAILABLE {
                    last = handle_rate_limit(url, code, after, &mut r, _slot, d)?;
                    rate_hits += 1;
                    if rate_hits > MAX_RATE_RETRIES {
                        return Err(last.context(format!("GET {url}")));
                    }
                } else if SERVER_ERRORS.contains(&code) {
                    last = anyhow!("status {code}");
                } else {
                    return Err(anyhow!("GET {url}: status {code}: {}", read_excerpt(&mut r, d.error_excerpt)));
                }
            }
            Err(e) => {
                if round >= d.rounds + rate_hits.min(MAX_RATE_RETRIES) {
                    mark_down(url, &e);
                }
                last = anyhow!("{e}");
            }
        }
    }
    Err(last.context(format!("GET {url}")))
}

/// A download portal's session: one cookie jar for a sequence of requests that follow redirects
/// (a portal sets a cookie on its landing page and serves files only to clients holding it).
pub struct Session(ureq::Agent);

impl Session {
    pub fn new() -> Session {
        Session(build_agent(def().silence_s, def().download_s))
    }
    /// GET within the session; 404 and other refusals fail
    pub fn get(&self, url: &str) -> Result<Vec<u8>> {
        if offline() {
            bail!("offline and not cached: {url}");
        }
        let d = def();
        let _slot = slot(url, d.per_host)?;
        let mut r = self.0.get(url).call().with_context(|| format!("GET {url}"))?;
        let code = r.status().as_u16();
        let mut v = vec![];
        r.body_mut().as_reader().take(d.max_body_bytes).read_to_end(&mut v)?;
        count(url, v.len());
        if !SUCCESS.contains(&code) {
            bail!("GET {url}: status {code}: {}", excerpt(&v));
        }
        Ok(v)
    }
}

impl Default for Session {
    fn default() -> Self {
        Self::new()
    }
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
            let slot = match slot(url, d.per_host) {
                Ok(s) => s,
                Err(e) => {
                    errs.push(format!("{url}: {e}"));
                    continue;
                }
            };
            let r = agent().post(url).send_form(form.iter().copied());
            drop(slot);
            match r {
                Ok(mut r) => {
                    let code = r.status().as_u16();
                    let ra = r.headers().get("retry-after").and_then(|v| v.to_str().ok()).map(str::to_string);
                    let mut b = vec![];
                    match r.body_mut().as_reader().take(d.max_body_bytes).read_to_end(&mut b) {
                        Ok(_) if code == TOO_MANY || code == UNAVAILABLE || code == 504 => {
                            // back off throttled/overloaded mirrors so concurrent tiles fail over immediately
                            let wait = retry_after_s(ra.as_deref()).unwrap_or(d.retry_after_max_s).min(d.down_s).max(15);
                            refuse_host(url, Duration::from_secs(wait), format!("status {code}"));
                            errs.push(format!("{url}: status {code}: {}", excerpt(&b)));
                        }
                        Ok(_) if !SUCCESS.contains(&code) => errs.push(format!("{url}: status {code}: {}", excerpt(&b))),
                        Ok(_) => match valid(&b) {
                            Ok(()) => {
                                count(url, b.len());
                                return Ok(b);
                            }
                            Err(e) => errs.push(format!("{url}: {e}")),
                        },
                        Err(e) => errs.push(format!("{url}: {e}")),
                    }
                }
                Err(e) => {
                    if endpoints.len() > 1 && matches!(e, ureq::Error::Timeout(_)) {
                        refuse_host(url, Duration::from_secs(d.retry_after_max_s), format!("{e}"));
                    }
                    if round + 1 == d.rounds {
                        mark_down(url, &e);
                    }
                    errs.push(format!("{url}: {e}"));
                }
            }
        }
    }
    bail!("every endpoint failed: {}", errs.join("; "))
}

/// `f` over `items` on threads of this call's own (at most `fan_out`), results in the items' order.
/// Network work does not go through rayon's shared pool: there a call blocked on one busy host's
/// limit holds pool threads every other source (and every cached read) is waiting for.
pub fn par_map<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let next = std::sync::atomic::AtomicUsize::new(0);
    let out: Vec<Mutex<Option<R>>> = items.iter().map(|_| Mutex::new(None)).collect();
    let width = def().fan_out.min(items.len());
    std::thread::scope(|sc| {
        for _ in 0..width {
            sc.spawn(|| loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(x) = items.get(i) else { break };
                *out[i].lock().unwrap() = Some(f(x));
            });
        }
    });
    out.into_iter().map(|m| m.into_inner().unwrap().expect("every item mapped")).collect()
}

/// `par_map` as a method of a slice: `xs.net_map(f)` where rayon's would be `xs.par_iter().map(f)`
pub trait NetMap<T> {
    fn net_map<R: Send>(&self, f: impl Fn(&T) -> R + Sync) -> Vec<R>;
}

impl<T: Sync> NetMap<T> for [T] {
    fn net_map<R: Send>(&self, f: impl Fn(&T) -> R + Sync) -> Vec<R> {
        par_map(self, f)
    }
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
