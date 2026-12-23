pub mod api;
pub mod hash;
pub mod log;
pub mod rng;

use serde::Deserialize;
use std::sync::OnceLock;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    pub hash_every: u64,
    pub journal_tail: usize,
}

static D: OnceLock<Def> = OnceLock::new();
pub fn def() -> &'static Def {
    map::defs::once(&D, "sim/replay")
}
