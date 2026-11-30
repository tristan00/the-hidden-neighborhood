use std::cell::Cell;
use std::collections::BTreeMap;
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub const USER_AGENT: &str = "urban-life-mapgen/0.1";
const GAP: Duration = Duration::from_millis(1050);

static LAST: Mutex<BTreeMap<String, Instant>> = Mutex::new(BTreeMap::new());
static IN_FLIGHT: Mutex<()> = Mutex::new(());
static REFUSED: Mutex<Vec<String>> = Mutex::new(Vec::new());

thread_local! {
    static REQUESTS: Cell<usize> = const { Cell::new(0) };
}

pub fn requests() -> usize {
    REQUESTS.get()
}

fn host(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |p| p.1);
    rest.split(['/', '?']).next().unwrap_or(rest)
}

pub fn turn(url: &str) -> Result<(), String> {
    let h = host(url).to_string();
    if REFUSED.lock().unwrap().contains(&h) {
        return Err(format!("{h} refused an earlier request of this run"));
    }
    REQUESTS.set(REQUESTS.get() + 1);
    let mut last = LAST.lock().unwrap();
    if let Some(wait) = last.get(&h).and_then(|t| GAP.checked_sub(t.elapsed())) {
        std::thread::sleep(wait);
    }
    last.insert(h, Instant::now());
    Ok(())
}

struct Failure {
    message: String,
    retry: Option<Duration>,
}

fn run(args: &[&str], url: &str) -> Result<Vec<u8>, Failure> {
    let _one = IN_FLIGHT.lock().unwrap();
    turn(url).map_err(|message| Failure { message, retry: None })?;
    let out: Output = Command::new("curl")
        .args(["-s", "-f", "-L", "--connect-timeout", "10", "-A", USER_AGENT, "-w", "%{stderr}%{http_code} %header{retry-after}"])
        .args(args)
        .arg("--")
        .arg(url)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| Failure { message: format!("cannot run curl: {e}"), retry: None })?;
    LAST.lock().unwrap().insert(host(url).to_string(), Instant::now());
    if out.status.success() {
        return Ok(out.stdout);
    }
    let note = String::from_utf8_lossy(&out.stderr).into_owned();
    let mut words = note.split_whitespace();
    let code: u16 = words.next().and_then(|w| w.parse().ok()).unwrap_or(0);
    if matches!(code, 406 | 429) {
        REFUSED.lock().unwrap().push(host(url).to_string());
    }
    let retry = match code {
        400..=499 => None,
        _ => Some(words.next().and_then(|w| w.parse().ok()).map_or(Duration::from_millis(1500), |s: u64| Duration::from_secs(s.min(120)))),
    };
    Err(Failure { message: format!("{url}: HTTP {code}, curl {}", out.status), retry })
}

pub fn get(url: &str, max_secs: u32) -> Result<Vec<u8>, String> {
    run(&["--compressed", "-m", &max_secs.to_string()], url).map_err(|f| f.message)
}

pub fn get_with(args: &[&str], url: &str) -> Result<Vec<u8>, String> {
    run(args, url).map_err(|f| f.message)
}

pub fn get_range(url: &str, start: u64, len: u64) -> Result<Vec<u8>, String> {
    if len == 0 {
        return Ok(Vec::new());
    }
    let range = format!("{start}-{}", start + len - 1);
    let body = get_with(&["-m", "120", "-r", &range, "--max-filesize", &len.to_string()], url)?;
    if body.is_empty() || body.len() as u64 > len {
        return Err(format!("{url} [{range}]: got {} bytes for a {len}-byte range", body.len()));
    }
    Ok(body)
}

pub fn get_retry(url: &str, max_secs: u32, tries: u32) -> Result<Vec<u8>, String> {
    let mut k = 1;
    loop {
        match run(&["--compressed", "-m", &max_secs.to_string()], url) {
            Ok(b) => return Ok(b),
            Err(Failure { retry: Some(wait), .. }) if k < tries => std::thread::sleep(wait),
            Err(f) => return Err(f.message),
        }
        k += 1;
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

pub fn cached(path: &Path, make: impl FnOnce() -> Result<Vec<u8>, String>) -> Result<Vec<u8>, String> {
    if let Ok(b) = std::fs::read(path) {
        if !b.is_empty() {
            return Ok(b);
        }
    }
    let b = make()?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    std::fs::write(path, &b).map_err(|e| e.to_string())?;
    Ok(b)
}
