//! Definitions: every value the builder uses lives in `defs/*.toml`, never in code.

use anyhow::{Context, Result};
use serde::de::DeserializeOwned;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

static ROOT: OnceLock<PathBuf> = OnceLock::new();

pub fn init(root: &Path) {
    let _ = ROOT.set(root.to_path_buf());
}

pub fn root() -> &'static Path {
    ROOT.get().expect("defs::init not called")
}

pub fn path(name: &str) -> PathBuf {
    root().join("defs").join(format!("{name}.toml"))
}

pub fn raw(name: &str) -> Result<toml::Value> {
    let p = path(name);
    let s = std::fs::read_to_string(&p).with_context(|| format!("reading {}", p.display()))?;
    toml::from_str(&s).with_context(|| format!("parsing {}", p.display()))
}

/// A definition with no measured values.
pub fn load<T: DeserializeOwned>(name: &str) -> Result<T> {
    typed(raw(name)?, name)
}


pub fn typed<T: DeserializeOwned>(v: toml::Value, name: &str) -> Result<T> {
    v.try_into().with_context(|| format!("defs/{name}.toml does not match what the code expects"))
}

/// A process-wide definition loaded once.
pub fn once<T: DeserializeOwned>(cell: &'static OnceLock<T>, name: &str) -> &'static T {
    cell.get_or_init(|| load(name).unwrap_or_else(|e| panic!("{e:#}")))
}

/// the workspace root as it was at compile time: where tests in any crate find defs/
pub fn test_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}
