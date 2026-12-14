//! Every observe concept, by name: the dispatcher over the area crates that `observe::build` runs
//! in the order of `defs/pipeline.toml`.

use anyhow::Result;
use observe::world::World;

/// Run the concept `name` in the area that owns it; None if no area does.
pub fn run(name: &str, w: &mut World) -> Option<Result<()>> {
    observe_buildings::run(name, w)
        .or_else(|| observe_streets::run(name, w))
        .or_else(|| observe_lots::run(name, w))
        .or_else(|| observe_land::run(name, w))
}
