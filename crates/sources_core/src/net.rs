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
    pub connect_s: u64,
    pub silence_s: u64,
    pub request_s: u64,
    pub download_s: u64,
    pub max_body_bytes: u64,
    pub named_silent_rounds: usize,
    pub rounds: usize,
    pub pause_s: u64,
    pub error_excerpt: usize,
    pub cache_dir: String,
    pub per_host: usize,
    pub fan_out: usize,
    pub retry_after_max_s: u64,
    pub down_s: u64,
    pub ttl: TtlDef,
    pub soft_error_bytes: usize,
    #[serde(default)]
    pub host: Vec<HostDef>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TtlDef {
    pub index_h: f64,
    pub data_d: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HostDef {
    pub name: String,
    pub in_flight: usize,
    pub gap_s: f64,
    #[allow(dead_code)]
    pub policy: String,
}

pub const NOT_FOUND: u16 = 404;
pub const PARTIAL_CONTENT: u16 = 206;
pub const CLIENT_ERRORS: std::ops::Range<i64> = 400..500;
pub const TOO_MANY: u16 = 429;
pub const UNAVAILABLE: u16 = 503;
const SUCCESS: std::ops::Range<u16> = 200..300;
const SERVER_ERRORS: std::ops::Range<u16> = 500..600;
const FNV_OFFSET: u64 = 0xcbf29ce484222325;
const FNV_PRIME: u64 = 0x100000001b3;

static D: OnceLock<NetDef> = OnceLock::new();
pub fn def() -> &'static NetDef {
    defs::once(&D, "net")
}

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

static TRAFFIC: OnceLock<Mutex<BTreeMap<String, (usize, usize)>>> = OnceLock::new();

fn count(url: &str, bytes: usize) {
    let mut t = TRAFFIC.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    let e = t.entry(host_of(url)).or_default();
    e.0 += 1;
    e.1 += bytes;
}

pub fn traffic() -> BTreeMap<String, (usize, usize)> {
    TRAFFIC.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner()).clone()
}

pub fn host_of(url: &str) -> String {
    url.split("://").nth(1).unwrap_or(url).split(['/', '?']).next().unwrap_or("").to_lowercase()
}

pub struct Slot(String);

pub fn slot(url: &str, limit: usize) -> Result<Slot> {
    let host = host_of(url);
    let d = def();
    let own = d.host.iter().find(|h| host == h.name || host.ends_with(&format!(".{}", h.name)));
    let limit = own.map(|h| h.in_flight).unwrap_or(d.per_host).min(limit).max(1);
    let gap = Duration::from_secs_f64(own.map(|h| h.gap_s).unwrap_or(0.0));
    let (m, cv) = gates();
    let mut g = m.lock().unwrap_or_else(|e| e.into_inner());
    if !g.contains_key(&host) {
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

fn unreachable(e: &ureq::Error) -> bool {
    match e {
        ureq::Error::HostNotFound | ureq::Error::ConnectionFailed => true,
        ureq::Error::Timeout(t) => matches!(t, ureq::Timeout::Resolve | ureq::Timeout::Connect),
        ureq::Error::Io(io) => io.kind() == std::io::ErrorKind::ConnectionRefused,
        _ => false,
    }
}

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

const DOWN_DIR: &str = "_hosts_down";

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

#[derive(Clone, Debug, Default)]
pub struct Req {
    pub headers: BTreeMap<String, String>,
    pub answer_s: Option<u64>,
    pub parallel: Option<usize>,
    pub named: bool,
    pub range: Option<(u64, u64)>,
}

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

pub fn get_opt(url: &str) -> Result<Option<Vec<u8>>> {
    get_req(url, &Req::default())
}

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

pub fn get_range(url: &str, start: u64, len: u64) -> Result<Vec<u8>> {
    if offline() {
        bail!("offline and not cached: {url} [{start}+{len}]");
    }
    get_req(url, &Req { range: Some((start, len)), ..Default::default() })?.ok_or_else(|| anyhow!("404 from {url} [{start}+{len}]"))
}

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

pub struct Session(ureq::Agent);

impl Session {
    pub fn new() -> Session {
        Session(build_agent(def().silence_s, def().download_s))
    }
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

pub trait NetMap<T> {
    fn net_map<R: Send>(&self, f: impl Fn(&T) -> R + Sync) -> Vec<R>;
}

impl<T: Sync> NetMap<T> for [T] {
    fn net_map<R: Send>(&self, f: impl Fn(&T) -> R + Sync) -> Vec<R> {
        par_map(self, f)
    }
}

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
