use crate::net;
use anyhow::{bail, Context, Result};
use std::collections::HashSet;
use std::fmt;
use std::io::Read;
use std::process::{Command, Output, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

#[derive(Debug)]
pub struct TimedOutError(pub String);

impl fmt::Display for TimedOutError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for TimedOutError {}

pub fn is_timeout(err: &anyhow::Error) -> bool {
    err.chain().any(|e| e.downcast_ref::<TimedOutError>().is_some())
}

fn kill_tree(child: &mut std::process::Child) {
    #[cfg(windows)]
    {
        let pid = child.id().to_string();
        let _ = Command::new("taskkill").args(["/F", "/T", "/PID", &pid]).output();
    }
    let _ = child.kill();
    let _ = child.wait();
}

pub fn run_command_timeout(cmd: &mut Command, timeout: Duration, label: &str) -> Result<Output> {
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = cmd.spawn().with_context(|| format!("running {label}"))?;
    let stdout = child.stdout.take().context("stdout")?;
    let stderr = child.stderr.take().context("stderr")?;
    let start = Instant::now();
    std::thread::scope(|sc| {
        let out_h = sc.spawn(move || {
            let mut r = stdout;
            let mut buf = Vec::new();
            let _ = r.read_to_end(&mut buf);
            buf
        });
        let err_h = sc.spawn(move || {
            let mut r = stderr;
            let mut buf = Vec::new();
            let _ = r.read_to_end(&mut buf);
            buf
        });
        let status = loop {
            if let Some(s) = child.try_wait().with_context(|| format!("waiting for {label}"))? {
                break s;
            }
            if start.elapsed() >= timeout {
                kill_tree(&mut child);
                drop(out_h.join());
                drop(err_h.join());
                return Err(anyhow::Error::new(TimedOutError(format!("{label} timed out after {:.1}s", timeout.as_secs_f64()))));
            }
            std::thread::sleep(Duration::from_millis(25));
        };
        let stdout_bytes = out_h.join().unwrap_or_default();
        let stderr_bytes = err_h.join().unwrap_or_default();
        Ok(Output { status, stdout: stdout_bytes, stderr: stderr_bytes })
    })
}

fn known() -> &'static Mutex<HashSet<(String, String)>> {
    static KNOWN: OnceLock<Mutex<HashSet<(String, String)>>> = OnceLock::new();
    KNOWN.get_or_init(|| Mutex::new(HashSet::new()))
}

pub fn ensure(python: &str, packages: &[(String, String)]) -> Result<()> {
    let todo: Vec<&(String, String)> = {
        let k = known().lock().unwrap();
        packages.iter().filter(|(m, _)| !k.contains(&(python.to_string(), m.clone()))).collect()
    };
    if todo.is_empty() {
        return Ok(());
    }
    let probe = todo.iter().map(|(m, _)| format!("\ntry:\n import {m}\nexcept Exception:\n print({m:?})")).collect::<String>();
    let t = Duration::from_secs(net::def().core_timeout_s);
    let mut cmd = Command::new(python);
    cmd.args(["-c", &probe]);
    let o = run_command_timeout(&mut cmd, t, python)?;
    if !o.status.success() {
        bail!("{python} could not check its packages: {}", String::from_utf8_lossy(&o.stderr).lines().last().unwrap_or(""));
    }
    let missing: HashSet<String> = String::from_utf8_lossy(&o.stdout).lines().map(str::to_string).collect();
    for (module, req) in &todo {
        if missing.contains(module) {
            if net::offline() {
                bail!("python package {module} missing and offline");
            }
            let mut pip = Command::new(python);
            pip.args(["-m", "pip", "install", "--user", req]);
            let o = run_command_timeout(&mut pip, Duration::from_secs(net::def().core_timeout_s.max(120)), &format!("pip install {req}"))?;
            if !o.status.success() {
                bail!("installing {req} failed: {}", String::from_utf8_lossy(&o.stderr).lines().last().unwrap_or(""));
            }
        }
        known().lock().unwrap().insert((python.to_string(), module.clone()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hung_subprocess_is_killed_and_marked_timeout() {
        #[cfg(windows)]
        let mut cmd = {
            let mut c = Command::new("powershell");
            c.args(["-NoProfile", "-Command", "Start-Sleep -Seconds 30"]);
            c
        };
        #[cfg(not(windows))]
        let mut cmd = {
            let mut c = Command::new("sleep");
            c.arg("30");
            c
        };
        let t0 = Instant::now();
        let err = run_command_timeout(&mut cmd, Duration::from_millis(150), "hung test child").unwrap_err();
        assert!(is_timeout(&err));
        assert!(t0.elapsed() < Duration::from_secs(5));
    }
}
