use crate::net;
use anyhow::{bail, Context, Result};
use std::collections::HashSet;
use std::process::Command;
use std::sync::{Mutex, OnceLock};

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
    let o = Command::new(python).args(["-c", &probe]).output().with_context(|| format!("running {python}"))?;
    if !o.status.success() {
        bail!("{python} could not check its packages: {}", String::from_utf8_lossy(&o.stderr).lines().last().unwrap_or(""));
    }
    let missing: HashSet<String> = String::from_utf8_lossy(&o.stdout).lines().map(str::to_string).collect();
    for (module, req) in &todo {
        if missing.contains(module) {
            if net::offline() {
                bail!("python package {module} missing and offline");
            }
            let o = Command::new(python).args(["-m", "pip", "install", "--user", req]).output()?;
            if !o.status.success() {
                bail!("installing {req} failed: {}", String::from_utf8_lossy(&o.stderr).lines().last().unwrap_or(""));
            }
        }
        known().lock().unwrap().insert((python.to_string(), module.clone()));
    }
    Ok(())
}
