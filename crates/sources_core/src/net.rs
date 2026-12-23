use map::defs;
use anyhow::{anyhow, bail, Context, Result};
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap};
use std::io::Read;
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub use crate::cache::{bypass_cache, cache_root, cached_bytes, cached_derived, cached_index, cached_json, cached_json_derived, cached_json_index, cached_page, is_fresh, mark_refreshed, offline, soft_error, write_atomic, Ttl};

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
    #[serde(default = "default_core_timeout_s")]
    pub core_timeout_s: u64,
    #[serde(default = "default_enrichment_timeout_s")]
    pub enrichment_timeout_s: u64,
    #[serde(default = "default_ml_timeout_s")]
    pub ml_timeout_s: u64,
    #[serde(default)]
    pub host: Vec<HostDef>,
}

fn default_core_timeout_s() -> u64 {
    75
}

fn default_enrichment_timeout_s() -> u64 {
    25
}

fn default_ml_timeout_s() -> u64 {
    300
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

const POLITE_HOSTS: &[(&str, usize, f64)] = &[
    ("environment.data.gov.uk", 2, 0.35),
    ("ogcapi.dgterritorio.gov.pt", 1, 0.6),
];

#[derive(Default)]
struct HostState {
    in_flight: usize,
    last: Option<Instant>,
    refused_until: Option<(Instant, String)>,
    rate_until: Option<Instant>,
    rate_gap: Duration,
    failures: u32,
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

fn load_down_if_missing(g: &mut HashMap<String, HostState>, host: &str) {
    if !g.contains_key(host) {
        if let Some((left, why)) = down_elsewhere(host) {
            g.entry(host.to_string()).or_default().refused_until = Some((Instant::now() + left, why));
        }
    }
}

pub fn check_host(url: &str) -> Result<()> {
    let host = host_of(url);
    if host.is_empty() {
        return Ok(());
    }
    let (m, _) = gates();
    let mut g = m.lock().unwrap_or_else(|e| e.into_inner());
    load_down_if_missing(&mut g, &host);
    if let Some((until, why)) = g.get(&host).and_then(|st| st.refused_until.as_ref()) {
        if Instant::now() < *until {
            bail!("{host} is left alone for {:.0} s more ({why})", (*until - Instant::now()).as_secs_f64());
        }
    }
    Ok(())
}

fn host_policy(d: &NetDef, host: &str) -> (usize, Duration) {
    if let Some(h) = d.host.iter().find(|h| host == h.name || host.ends_with(&format!(".{}", h.name))) {
        return (h.in_flight, Duration::from_secs_f64(h.gap_s));
    }
    if let Some(&(_, in_flight, gap_s)) = POLITE_HOSTS.iter().find(|&&(name, _, _)| host == name || host.ends_with(&format!(".{name}"))) {
        return (in_flight, Duration::from_secs_f64(gap_s));
    }
    (d.per_host, Duration::ZERO)
}

pub fn slot(url: &str, limit: usize) -> Result<Slot> {
    let host = host_of(url);
    let d = def();
    let (policy_limit, base_gap) = host_policy(d, &host);
    let limit = policy_limit.min(limit).max(1);
    let (m, cv) = gates();
    let mut g = m.lock().unwrap_or_else(|e| e.into_inner());
    load_down_if_missing(&mut g, &host);
    loop {
        let now = Instant::now();
        let st = g.entry(host.clone()).or_default();
        if let Some((until, why)) = &st.refused_until {
            if now < *until {
                bail!("{host} is left alone for {:.0} s more ({why})", (*until - now).as_secs_f64());
            }
        }
        let gap = base_gap.max(st.rate_gap);
        let wait_gap = st.last.map(|l| (l + gap).saturating_duration_since(now)).unwrap_or_default();
        let wait_rate = st.rate_until.map(|u| u.saturating_duration_since(now)).unwrap_or_default();
        let wait = wait_gap.max(wait_rate);
        if st.in_flight < limit && wait.is_zero() {
            st.in_flight += 1;
            st.last = Some(now);
            return Ok(Slot(host));
        }
        g = if wait.is_zero() { cv.wait(g).unwrap_or_else(|e| e.into_inner()) } else { cv.wait_timeout(g, wait).unwrap_or_else(|e| e.into_inner()).0 };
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

fn is_socket_timeout(e: &ureq::Error) -> bool {
    match e {
        ureq::Error::Timeout(_) => true,
        ureq::Error::Io(io) => io.kind() == std::io::ErrorKind::TimedOut,
        _ => false,
    }
}

fn is_io_timeout(e: &std::io::Error) -> bool {
    if e.kind() == std::io::ErrorKind::TimedOut {
        return true;
    }
    let low = e.to_string().to_ascii_lowercase();
    low.contains("timed out") || low.contains("timeout")
}

fn unreachable(e: &ureq::Error) -> bool {
    match e {
        ureq::Error::HostNotFound | ureq::Error::ConnectionFailed => true,
        ureq::Error::Timeout(t) => matches!(t, ureq::Timeout::Resolve | ureq::Timeout::Connect),
        ureq::Error::Io(io) => io.kind() == std::io::ErrorKind::ConnectionRefused,
        _ => false,
    }
}

pub fn mark_host_down(url: &str, why: &str) {
    let host = host_of(url);
    if host.is_empty() {
        return;
    }
    let secs = def().down_s;
    refuse_host(url, Duration::from_secs(secs), why.to_string());
    let until = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs() + secs;
    let dir = crate::cache::cache_root().join(DOWN_DIR);
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(dir.join(host.replace(':', "_")), format!("{until} {why}"));
}

fn mark_down(url: &str, e: &ureq::Error) {
    if unreachable(e) {
        mark_host_down(url, &format!("not reached: {e}"));
    }
}

const DOWN_DIR: &str = "_hosts_down";

fn down_elsewhere(host: &str) -> Option<(Duration, String)> {
    if crate::cache::bypass_cache() {
        return None;
    }
    let s = std::fs::read_to_string(crate::cache::cache_root().join(DOWN_DIR).join(host.replace(':', "_"))).ok()?;
    let (until, why) = s.split_once(' ')?;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
    let left = until.parse::<u64>().ok()?.checked_sub(now).filter(|l| *l > 0)?;
    Some((Duration::from_secs(left), format!("{why}, found by another run")))
}

fn refuse_host(url: &str, wait: Duration, why: String) {
    let (m, cv) = gates();
    let mut g = m.lock().unwrap_or_else(|e| e.into_inner());
    g.entry(host_of(url)).or_default().refused_until = Some((Instant::now() + wait, why));
    cv.notify_all();
}

pub fn reset_host(url: &str) {
    let host = host_of(url);
    if host.is_empty() {
        return;
    }
    let (m, cv) = gates();
    let mut g = m.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(st) = g.get_mut(&host) {
        st.failures = 0;
        st.refused_until = None;
        st.rate_until = None;
        st.rate_gap = Duration::ZERO;
    }
    let _ = std::fs::remove_file(crate::cache::cache_root().join(DOWN_DIR).join(host.replace(':', "_")));
    cv.notify_all();
}

pub fn record_host_failure(url: &str, why: &str, min_wait_s: u64) {
    let host = host_of(url);
    if host.is_empty() {
        return;
    }
    let d = def();
    let (m, cv) = gates();
    let mut g = m.lock().unwrap_or_else(|e| e.into_inner());
    let st = g.entry(host).or_default();
    st.failures = st.failures.saturating_add(1);
    let exp = d.pause_s.max(2).saturating_mul(1u64 << st.failures.saturating_sub(1).min(5));
    let wait = exp.max(min_wait_s).min(d.down_s);
    if min_wait_s >= 15 || st.failures >= 3 {
        st.refused_until = Some((Instant::now() + Duration::from_secs(wait), why.to_string()));
    } else {
        let until = Instant::now() + Duration::from_secs(wait);
        st.rate_until = Some(st.rate_until.map_or(until, |cur| cur.max(until)));
    }
    cv.notify_all();
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = y - i64::from(m <= 2);
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = m + if m > 2 { -3 } else { 9 };
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

fn parse_http_date(s: &str) -> Option<u64> {
    let parts: Vec<&str> = s.split_whitespace().collect();
    if parts.len() < 5 {
        return None;
    }
    let (day_s, mon_s, year_s, time_s) = (parts[1], parts[2], parts[3], parts[4]);
    let day = day_s.parse::<i64>().ok()?;
    let mon = match mon_s.to_ascii_lowercase().as_str() {
        "jan" => 1,
        "feb" => 2,
        "mar" => 3,
        "apr" => 4,
        "may" => 5,
        "jun" => 6,
        "jul" => 7,
        "aug" => 8,
        "sep" => 9,
        "oct" => 10,
        "nov" => 11,
        "dec" => 12,
        _ => return None,
    };
    let year = year_s.parse::<i64>().ok()?;
    let mut t = time_s.split(':');
    let h = t.next()?.parse::<i64>().ok()?;
    let min = t.next()?.parse::<i64>().ok()?;
    let sec = t.next()?.parse::<i64>().ok()?;
    if !(1..=31).contains(&day) || !(0..=23).contains(&h) || !(0..=59).contains(&min) || !(0..=60).contains(&sec) {
        return None;
    }
    let target = days_from_civil(year, mon, day) * 86400 + h * 3600 + min * 60 + sec;
    let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs() as i64;
    Some(target.saturating_sub(now).max(0) as u64)
}

pub fn retry_after_s(v: Option<&str>) -> Option<u64> {
    let v = v?.trim();
    if let Ok(n) = v.parse::<u64>() {
        return Some(n);
    }
    Some(parse_http_date(v).unwrap_or(u64::MAX))
}

pub fn pace_host(url: &str, wait: Duration, min_gap: Duration) {
    let host = host_of(url);
    if host.is_empty() {
        return;
    }
    let (m, cv) = gates();
    let mut g = m.lock().unwrap_or_else(|e| e.into_inner());
    let st = g.entry(host).or_default();
    let target = Instant::now() + wait;
    st.rate_until = Some(st.rate_until.map_or(target, |prev| prev.max(target)));
    st.rate_gap = st.rate_gap.max(min_gap).min(Duration::from_secs(30));
    cv.notify_all();
}

fn build_agent(answer_s: u64, global_s: u64) -> ureq::Agent {
    let d = def();
    ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(d.connect_s)))
        .timeout_recv_response(Some(Duration::from_secs(answer_s)))
        .timeout_recv_body(Some(Duration::from_secs(answer_s)))
        .timeout_global(Some(Duration::from_secs(global_s)))
        .max_redirects(4)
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

fn backoff_sleep(d: &NetDef) {
    std::thread::sleep(Duration::from_secs(d.pause_s));
}

fn read_excerpt(resp: &mut ureq::http::Response<ureq::Body>, limit: usize) -> String {
    let mut v = vec![];
    let _ = resp.body_mut().as_reader().take(limit as u64).read_to_end(&mut v);
    excerpt(&v)
}

fn rate_limit_wait(resp: &ureq::http::Response<ureq::Body>, d: &NetDef) -> u64 {
    let ra = resp.headers().get("retry-after").and_then(|v| v.to_str().ok());
    retry_after_s(ra).unwrap_or_else(|| d.pause_s.max(2)).clamp(d.pause_s.max(1), d.retry_after_max_s.max(2))
}

fn handle_rate_limit(url: &str, code: u16, resp: &mut ureq::http::Response<ureq::Body>, slot: Slot, d: &NetDef) -> (anyhow::Error, u64) {
    let wait = rate_limit_wait(resp, d);
    let ex = read_excerpt(resp, d.error_excerpt);
    drop(slot);
    let why = format!("status {code}");
    pace_host(url, Duration::from_secs(wait), Duration::from_secs(1));
    (anyhow!("GET {url}: {why}: {ex}"), wait)
}

fn sanitize_url(url: &str) -> String {
    let scheme_end = url.find("://").map(|i| i + 3).unwrap_or(0);
    let auth_end = url[scheme_end..].find(['/', '?', '#']).map(|i| scheme_end + i).unwrap_or(url.len());
    let mut out = String::with_capacity(url.len());
    for (idx, b) in url.bytes().enumerate() {
        let keep = match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b':' | b'/' | b'?' | b'#' | b'@' | b'!' | b'$' | b'&' | b'\'' | b'(' | b')' | b'*' | b'+' | b',' | b';' | b'=' | b'%' => true,
            b'[' | b']' => idx < auth_end,
            _ => false,
        };
        if keep {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn is_local_uri_error(e: &ureq::Error) -> bool {
    matches!(e, ureq::Error::BadUri(_) | ureq::Error::Http(_))
}

pub fn get_req(url: &str, rq: &Req) -> Result<Option<Vec<u8>>> {
    let clean = sanitize_url(url);
    let url = clean.as_str();
    if offline() {
        bail!("offline and not cached: {url}");
    }
    let d = def();
    let custom = rq.answer_s.map(|a| build_agent(a.max(d.silence_s), a.max(d.request_s)));
    let ag = custom.as_ref().unwrap_or_else(|| agent());
    let silent_rounds = if rq.named { d.named_silent_rounds } else { 0 };
    let mut last = anyhow!("no attempt");
    let mut silences = 0;
    let mut round = 0;
    while round < d.rounds + silences.min(silent_rounds) {
        if round > 0 {
            backoff_sleep(d);
        }
        round += 1;
        let got: Result<Answer, (anyhow::Error, bool, Option<ureq::Error>, Option<u64>)> = {
            let _slot = slot(url, rq.parallel.unwrap_or(d.per_host))?;
            let mut r = ag.get(url);
            for (k, v) in &rq.headers {
                r = r.header(k.as_str(), v.as_str());
            }
            if let Some((start, len)) = rq.range {
                r = r.header("Range", format!("bytes={}-{}", start, start + len - 1));
            }
            match r.call() {
                Err(e) => {
                    if is_local_uri_error(&e) {
                        return Err(anyhow!("{e}").context(format!("GET {url}")));
                    }
                    if unreachable(&e) {
                        drop(_slot);
                        mark_host_down(url, &format!("{e}"));
                        return Err(anyhow!("{e}").context(format!("GET {url}")));
                    }
                    let stalled = matches!(e, ureq::Error::Io(_)) || is_socket_timeout(&e);
                    Err((anyhow!("{e}"), stalled, Some(e), None))
                }
                Ok(mut resp) => {
                    let code = resp.status().as_u16();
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
                            Err(e) => {
                                let stalled = is_io_timeout(&e) || e.kind() != std::io::ErrorKind::InvalidInput;
                                Err((anyhow!("body stalled: {e}"), stalled, None, None))
                            }
                        }
                    } else if code == TOO_MANY || code == UNAVAILABLE {
                        let (err, wait) = handle_rate_limit(url, code, &mut resp, _slot, d);
                        if wait > 15 {
                            record_host_failure(url, &format!("status {code}"), wait);
                            return Err(err);
                        }
                        Err((err, false, None, Some(wait)))
                    } else if SERVER_ERRORS.contains(&code) {
                        Err((anyhow!("status {code}"), false, None, None))
                    } else {
                        return Err(anyhow!("GET {url}: status {code}: {}", read_excerpt(&mut resp, d.error_excerpt)));
                    }
                }
            }
        };
        match got {
            Ok(Answer::Body(b)) => {
                reset_host(url);
                return Ok(Some(b));
            }
            Ok(Answer::NotFound) => {
                reset_host(url);
                return Ok(None);
            }
            Err((e, stalled, cause, rate_wait)) => {
                silences += usize::from(stalled);
                let max_rounds = d.rounds + silences.min(silent_rounds);
                if (stalled && silences > silent_rounds) || round >= max_rounds {
                    if let Some(wait) = rate_wait {
                        record_host_failure(url, &format!("{e}"), wait);
                        return Err(e);
                    } else if let Some(c) = &cause {
                        mark_down(url, c);
                        if !unreachable(c) {
                            record_host_failure(url, &format!("{c}"), d.pause_s.max(5));
                        }
                    } else {
                        record_host_failure(url, &format!("{e}"), d.pause_s.max(5));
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
    let r = match agent().get(url).header("Range", "bytes=0-0").call() {
        Ok(r) => r,
        Err(e) => {
            if unreachable(&e) {
                drop(_slot);
                mark_host_down(url, &format!("{e}"));
            }
            return Err(anyhow!("{e}").context(format!("GET {url} (length)")));
        }
    };
    let code = r.status().as_u16();
    if code == TOO_MANY || code == UNAVAILABLE {
        let wait = rate_limit_wait(&r, def());
        drop(_slot);
        record_host_failure(url, &format!("status {code}"), wait);
        bail!("{url}: status {code}");
    }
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
    if crate::cache::is_fresh(path, Ttl::Data) {
        return Ok(true);
    }
    if offline() {
        bail!("offline and not cached: {url}");
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let _file_lock = crate::cache::FileLock::acquire(path)?;
    if crate::cache::is_fresh(path, Ttl::Data) {
        return Ok(true);
    }
    let d = def();
    static DL_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let part = path.with_extension(format!("part_{}_{}", std::process::id(), DL_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    let mut last = anyhow!("no attempt");
    for round in 0..d.rounds.max(1) {
        if round > 0 {
            backoff_sleep(d);
        }
        let _slot = slot(url, d.per_host)?;
        match downloader().get(url).call() {
            Ok(mut r) => {
                let code = r.status().as_u16();
                if SUCCESS.contains(&code) {
                    let mut f = std::fs::File::create(&part)?;
                    match std::io::copy(&mut r.body_mut().as_reader(), &mut f) {
                        Ok(n) => {
                            drop(f);
                            count(url, n as usize);
                            reset_host(url);
                            for attempt in 0..5 {
                                match std::fs::rename(&part, path) {
                                    Ok(()) => {
                                        crate::cache::mark_refreshed(path);
                                        return Ok(false);
                                    }
                                    Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied && attempt < 4 => {
                                        std::thread::sleep(Duration::from_millis(10 * (attempt as u64 + 1)));
                                    }
                                    Err(e) => {
                                        let _ = std::fs::remove_file(&part);
                                        return Err(e.into());
                                    }
                                }
                            }
                            crate::cache::mark_refreshed(path);
                            return Ok(false);
                        }
                        Err(e) => {
                            drop(f);
                            let _ = std::fs::remove_file(&part);
                            if is_io_timeout(&e) {
                                drop(_slot);
                                record_host_failure(url, &format!("downloading: {e}"), d.pause_s.max(5));
                                return Err(anyhow!("downloading {url}: {e}"));
                            }
                            last = anyhow!("downloading {url}: {e}");
                        }
                    }
                } else if code == TOO_MANY || code == UNAVAILABLE {
                    let (err, wait) = handle_rate_limit(url, code, &mut r, _slot, d);
                    if wait > 15 || round + 1 >= d.rounds.max(1) {
                        record_host_failure(url, &format!("status {code}"), wait);
                        return Err(err);
                    }
                    last = err;
                } else if SERVER_ERRORS.contains(&code) {
                    last = anyhow!("status {code}");
                } else {
                    return Err(anyhow!("GET {url}: status {code}: {}", read_excerpt(&mut r, d.error_excerpt)));
                }
            }
            Err(e) => {
                if unreachable(&e) {
                    drop(_slot);
                    mark_host_down(url, &format!("{e}"));
                    return Err(anyhow!("{e}").context(format!("GET {url}")));
                }
                if is_socket_timeout(&e) {
                    drop(_slot);
                    record_host_failure(url, &format!("{e}"), d.pause_s.max(5));
                    return Err(anyhow!("{e}").context(format!("GET {url}")));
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
        let mut r = match self.0.get(url).call() {
            Ok(r) => r,
            Err(e) => {
                if unreachable(&e) {
                    drop(_slot);
                    mark_host_down(url, &format!("{e}"));
                }
                return Err(anyhow!("{e}").context(format!("GET {url}")));
            }
        };
        let code = r.status().as_u16();
        if code == TOO_MANY || code == UNAVAILABLE {
            let (err, wait) = handle_rate_limit(url, code, &mut r, _slot, d);
            record_host_failure(url, &format!("status {code}"), wait);
            return Err(err);
        }
        let mut v = vec![];
        if let Err(e) = r.body_mut().as_reader().take(d.max_body_bytes).read_to_end(&mut v) {
            if is_io_timeout(&e) {
                drop(_slot);
                record_host_failure(url, &format!("{e}"), d.pause_s.max(5));
            }
            return Err(e.into());
        }
        count(url, v.len());
        if !SUCCESS.contains(&code) {
            bail!("GET {url}: status {code}: {}", excerpt(&v));
        }
        reset_host(url);
        Ok(v)
    }
}

impl Default for Session {
    fn default() -> Self {
        Self::new()
    }
}

pub fn post_form(endpoints: &[String], first: usize, form: &[(&str, &str)], timeout_s: u64, valid: impl Fn(&[u8]) -> Result<()>) -> Result<Vec<u8>> {
    if offline() {
        bail!("offline and not cached: POST {}", endpoints.join(" | "));
    }
    let d = def();
    let timeout_s = timeout_s.max(5);
    let fast_agent = build_agent(timeout_s.min(d.silence_s), timeout_s);
        let mut errs = vec![];
        let rounds = d.rounds.min(2).max(1);
        for round in 0..rounds {
            if round > 0 {
                if endpoints.iter().all(|u| check_host(u).is_err()) {
                    break;
                }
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
                let r = fast_agent.post(url).send_form(form.iter().copied());
                match r {
                    Ok(mut r) => {
                        let code = r.status().as_u16();
                        let ra = r.headers().get("retry-after").and_then(|v| v.to_str().ok()).map(str::to_string);
                        let mut b = vec![];
                        match r.body_mut().as_reader().take(d.max_body_bytes).read_to_end(&mut b) {
                            Ok(_) if code == TOO_MANY || code == UNAVAILABLE => {
                                let wait = retry_after_s(ra.as_deref()).unwrap_or(15).clamp(d.pause_s.max(2), d.retry_after_max_s.max(15));
                                drop(slot);
                                pace_host(url, Duration::from_secs(wait), Duration::from_secs(1));
                                record_host_failure(url, &format!("status {code}"), wait);
                                errs.push(format!("{url}: status {code}: {}", excerpt(&b)));
                            }
                            Ok(_) if code == 504 => {
                                drop(slot);
                                let after = retry_after_s(ra.as_deref());
                                let wait = after.unwrap_or(15).min(d.down_s).max(15);
                                record_host_failure(url, &format!("status {code}"), wait);
                                errs.push(format!("{url}: status {code}: {}", excerpt(&b)));
                            }
                            Ok(_) if !SUCCESS.contains(&code) => {
                                drop(slot);
                                if SERVER_ERRORS.contains(&code) {
                                    record_host_failure(url, &format!("status {code}"), 15);
                                }
                                errs.push(format!("{url}: status {code}: {}", excerpt(&b)));
                            }
                            Ok(_) => {
                                drop(slot);
                                match valid(&b) {
                                    Ok(()) => {
                                        reset_host(url);
                                        count(url, b.len());
                                        return Ok(b);
                                    }
                                    Err(e) => {
                                        record_host_failure(url, &format!("{e}"), 15);
                                        errs.push(format!("{url}: {e}"));
                                    }
                                }
                            }
                            Err(e) => {
                                drop(slot);
                                record_host_failure(url, &format!("{e}"), 15);
                                errs.push(format!("{url}: {e}"));
                            }
                        }
                    }
                    Err(e) => {
                        drop(slot);
                        if unreachable(&e) {
                            mark_host_down(url, &format!("{e}"));
                        } else {
                            record_host_failure(url, &format!("{e}"), 20);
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

pub fn is_holdout_photo(id: &str) -> bool {
    let key = id.strip_prefix("commons_").unwrap_or(id);
    let mut h: u64 = FNV_OFFSET;
    for &b in key.as_bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(FNV_PRIME);
    }
    ((h ^ (h >> 32)) & 3) == 0
}

pub fn tokenize(s: &str) -> Vec<String> {
    let mut out = vec![];
    let mut cur = String::new();
    let chars: Vec<char> = s.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        if !c.is_ascii_alphanumeric() {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            continue;
        }
        let prev = i.checked_sub(1).map(|j| chars[j]).filter(|p| p.is_ascii_alphanumeric());
        let next = chars.get(i + 1).copied().filter(|n| n.is_ascii_alphanumeric());
        let split = match prev {
            Some(p) if p.is_ascii_digit() != c.is_ascii_digit() => true,
            Some(p) if p.is_ascii_lowercase() && c.is_ascii_uppercase() => true,
            Some(p) if p.is_ascii_uppercase() && c.is_ascii_uppercase() && next.is_some_and(|n| n.is_ascii_lowercase()) => true,
            _ => false,
        };
        if split && !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
        }
        cur.push(c.to_ascii_lowercase());
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn token_matches(tok: &str, w: &str) -> bool {
    tok == w
        || tok.strip_suffix('s').is_some_and(|b| b == w)
        || tok.strip_suffix("es").is_some_and(|b| b == w)
        || w.strip_suffix('y').is_some_and(|stem| tok.strip_suffix("ies").is_some_and(|b| b == stem))
}

pub fn matching_word(texts: &[&str], words: &[String]) -> Option<String> {
    if words.is_empty() {
        return None;
    }
    let toks: Vec<String> = texts.iter().flat_map(|t| tokenize(t)).collect();
    for w in words {
        let wt = tokenize(w);
        if wt.len() == 1 {
            let t0 = &wt[0];
            if toks.iter().any(|t| token_matches(t, t0)) {
                return Some(w.clone());
            }
        } else if !wt.is_empty() && toks.windows(wt.len()).any(|win| win == wt.as_slice()) {
            return Some(w.clone());
        }
    }
    None
}

const DEFAULT_BLOCKED_WORDS: &[&str] = &["superseded", "deprecated", "obsolete", "archived", "dispensary", "dispensaries"];

pub fn blocked_layer(texts: &[&str], extra_not: &[String]) -> Option<String> {
    if let Some(w) = matching_word(texts, extra_not) {
        return Some(w);
    }
    let defaults: Vec<String> = DEFAULT_BLOCKED_WORDS.iter().map(|s| (*s).to_string()).collect();
    matching_word(texts, &defaults)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn circuit_breaker_trips_and_resets_and_photo_split_is_deterministic() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let url = "https://circuit-breaker-test.invalid/api";
        assert!(check_host(url).is_ok());
        record_host_failure(url, "status 504", 15);
        assert!(check_host(url).is_err());
        reset_host(url);
        assert!(check_host(url).is_ok());

        assert_eq!(is_holdout_photo("123456"), is_holdout_photo("commons_123456"));
        let holdout_n = (0..200).filter(|i| is_holdout_photo(&format!("id_{i}"))).count();
        assert!(holdout_n > 20 && holdout_n < 90);

        assert_eq!(retry_after_s(Some("7")), Some(7));
        assert_eq!(retry_after_s(Some(" 12 ")), Some(12));
        assert_eq!(retry_after_s(Some("Wed, 21 Oct 2015 07:28:00 GMT")), Some(0));
        assert_eq!(retry_after_s(Some("Wed, 21 Oct 2099 07:28:00 GMT")).unwrap() > 1_000_000, true);
        assert_eq!(retry_after_s(Some("not-a-date")), Some(u64::MAX));

        let d = def();
        assert_eq!(host_policy(d, "environment.data.gov.uk"), (2, Duration::from_secs_f64(0.35)));
        assert_eq!(host_policy(d, "ogcapi.dgterritorio.gov.pt"), (1, Duration::from_secs_f64(0.6)));
        assert_eq!(host_policy(d, "www.wikidata.org"), (1, Duration::from_secs_f64(0.5)));

        let pace_url = "https://rate-pace-test.invalid/api";
        pace_host(pace_url, Duration::from_millis(60), Duration::from_millis(120));
        assert!(check_host(pace_url).is_ok());
        record_host_failure(pace_url, "status 429", 2);
        assert!(check_host(pace_url).is_ok());
        reset_host(pace_url);
        pace_host(pace_url, Duration::from_millis(60), Duration::from_millis(120));
        let t0 = Instant::now();
        let _s = slot(pace_url, 4).unwrap();
        assert!(t0.elapsed() >= Duration::from_millis(45));
        drop(_s);
        reset_host(pace_url);

        assert_eq!(sanitize_url("https://services.arcgis.com/x/San Jose Street Tree Data/FeatureServer?f=json"), "https://services.arcgis.com/x/San%20Jose%20Street%20Tree%20Data/FeatureServer?f=json");
        assert!(is_local_uri_error(&ureq::Error::BadUri("bad".into())));

        assert_eq!(d.request_s, 20);
        assert_eq!(d.named_silent_rounds, 1);
        assert_eq!(d.download_s, 1800);
        assert_eq!(d.down_s, 300);
        assert!(is_socket_timeout(&ureq::Error::Timeout(ureq::Timeout::RecvResponse)));
        assert!(is_socket_timeout(&ureq::Error::Io(std::io::Error::new(std::io::ErrorKind::TimedOut, "timed out"))));
        let ag = build_agent(d.silence_s, d.request_s);
        assert_eq!(ag.config().max_redirects(), 4);
        let down_url = "https://mark-down-test.invalid/api";
        mark_host_down(down_url, "timeout");
        assert!(check_host(down_url).is_err());
        reset_host(down_url);
        assert!(check_host(down_url).is_ok());

        let recv_url = "https://recv-timeout-no-poison.invalid/api";
        mark_down(recv_url, &ureq::Error::Timeout(ureq::Timeout::RecvResponse));
        assert!(check_host(recv_url).is_ok());
        mark_down(recv_url, &ureq::Error::Timeout(ureq::Timeout::Connect));
        assert!(check_host(recv_url).is_err());
        reset_host(recv_url);

        assert_eq!(matching_word(&["Survey Benchmarks"], &["bench".into()]), None);
        assert_eq!(matching_word(&["Survey Benchmarks"], &["benchmark".into()]), Some("benchmark".into()));
        assert_eq!(matching_word(&["Park Benches"], &["bench".into()]), Some("bench".into()));
        assert_eq!(matching_word(&["[Superseded] Parcels"], &["superseded".into()]), Some("superseded".into()));
        assert_eq!(matching_word(&["Cannabis Dispensaries"], &["dispensary".into()]), Some("dispensary".into()));
    }
}
