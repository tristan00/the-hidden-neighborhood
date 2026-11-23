//! Small HTTP helpers on the system `curl` (the crate stays free of an HTTP stack) and a disk cache.

use std::path::Path;
use std::process::Command;

pub const USER_AGENT: &str = "urban-life-mapgen/0.1";

/// GET `url` and return the body. Fails on an HTTP error status.
pub fn get(url: &str, max_secs: u32) -> Result<Vec<u8>, String> {
    let out = Command::new("curl")
        .args(["-s", "-f", "-L", "--connect-timeout", "10", "-m", &max_secs.to_string(), "-A", USER_AGENT])
        .arg(url)
        .output()
        .map_err(|e| format!("cannot run curl: {e}"))?;
    if !out.status.success() {
        return Err(format!("{url}: curl {}", out.status));
    }
    Ok(out.stdout)
}

/// GET `len` bytes of `url` from byte `start` (an HTTP range request). Fails when the server answers with
/// more than was asked (it ignored the range) or with nothing; a short answer means the range ran past the end.
pub fn get_range(url: &str, start: u64, len: u64) -> Result<Vec<u8>, String> {
    if len == 0 {
        return Ok(Vec::new());
    }
    let range = format!("{start}-{}", start + len - 1);
    // --max-filesize stops a server that ignores the range from sending a whole multi-GB archive.
    let out = Command::new("curl")
        .args(["-s", "-f", "-L", "--connect-timeout", "10", "-m", "120", "-A", USER_AGENT, "-r", &range])
        .args(["--max-filesize", &len.to_string()])
        .arg(url)
        .output()
        .map_err(|e| format!("cannot run curl: {e}"))?;
    if !out.status.success() {
        return Err(format!("{url} [{range}]: curl {}", out.status));
    }
    if out.stdout.is_empty() || out.stdout.len() as u64 > len {
        return Err(format!("{url} [{range}]: got {} bytes for a {len}-byte range", out.stdout.len()));
    }
    Ok(out.stdout)
}

/// GET `url` a few times with growing waits (public services answer 5xx when busy).
pub fn get_retry(url: &str, max_secs: u32, tries: u32) -> Result<Vec<u8>, String> {
    let mut last = String::new();
    for k in 0..tries.max(1) {
        match get(url, max_secs) {
            Ok(b) => return Ok(b),
            Err(e) => last = e,
        }
        std::thread::sleep(std::time::Duration::from_millis(1500 * (k as u64 + 1)));
    }
    Err(last)
}

/// Percent-encode a query value.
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

/// The bytes at `path` if present, else `make()` saved there first.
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

#[cfg(test)]
mod tests {
    #[test]
    fn encodes_reserved_characters() {
        assert_eq!(super::enc("a b,c=1|2"), "a%20b%2Cc%3D1%7C2");
    }
}
