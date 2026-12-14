//! Observed lots: blocks, lots, frontages, drives, walks, barriers, gates, yards, and what detectors
//! find in lots (pools, decks, sheds, parking bays, parked cars).
//! Each concept is a module plus `defs/concepts/<name>.toml`, run in the order of
//! `defs/pipeline.toml` against the shared world.

pub mod block;
pub mod detected;
pub mod lot;
pub mod frontage;
pub mod drive;
pub mod walk;
pub mod barrier;
pub mod gate;

use anyhow::Result;
use observe::world::World;

/// Run the concept `name` if this area owns it; None if it does not.
pub fn run(name: &str, w: &mut World) -> Option<Result<()>> {
    Some(match name {
        "block" => block::run(w),
        "lot" => lot::run(w),
        "frontage" => frontage::run(w),
        "drive" => drive::run(w),
        "walk" => walk::run(w),
        "barrier" => barrier::run(w),
        "barrier_photos" => barrier::photos::run(w),
        "gate" => gate::run(w),
        "yard" => lot::yard::run(w),
        "detected" => detected::run(w),
        _ => return None,
    })
}

/// a concept's definition as a test reads it: measured values at their defaults (no evidence)
#[cfg(test)]
pub(crate) fn test_def<T: serde::de::DeserializeOwned>(name: &str) -> T {
    map::defs::init(&map::defs::test_root());
    let key = format!("concepts/{name}");
    let mut v = map::defs::raw(&key).unwrap();
    observe::est::resolve(&mut v, name, &Default::default(), &mut Default::default()).unwrap();
    map::defs::typed(v, &key).unwrap()
}
