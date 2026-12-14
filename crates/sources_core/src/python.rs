//! The Python that runner scripts (lidar rasterising, reprojection, models) run in: pinned
//! packages installed by code, never by hand.

use crate::net;
use anyhow::{bail, Context, Result};
use std::process::Command;

/// install pinned packages the python cannot import yet
pub fn ensure(python: &str, packages: &[(String, String)]) -> Result<()> {
    for (module, req) in packages {
        let ok = Command::new(python).args(["-c", &format!("import {module}")]).output().with_context(|| format!("running {python}"))?.status.success();
        if !ok {
            if net::offline() {
                bail!("python package {module} missing and offline");
            }
            let o = Command::new(python).args(["-m", "pip", "install", "--user", req]).output()?;
            if !o.status.success() {
                bail!("installing {req} failed: {}", String::from_utf8_lossy(&o.stderr).lines().last().unwrap_or(""));
            }
        }
    }
    Ok(())
}
