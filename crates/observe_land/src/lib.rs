//! Observed land: terrain, canopy, aerial cover, mapped areas, ground, trees, shrubs.
//! Each concept is a module plus `defs/concepts/<name>.toml`, run in the order of
//! `defs/pipeline.toml` against the shared world.

pub mod terrain;
pub mod canopy;
pub mod aerial_cover;
pub mod mapped_area;
pub mod ground;
pub mod tree;
pub mod tree_name;
pub mod shrub;

use anyhow::Result;
use observe::world::World;

/// Run the concept `name` if this area owns it; None if it does not.
pub fn run(name: &str, w: &mut World) -> Option<Result<()>> {
    Some(match name {
        "terrain" => terrain::run(w),
        "canopy" => canopy::run(w),
        "aerial_cover" => aerial_cover::run(w),
        "mapped_area" => mapped_area::run(w),
        "ground" => ground::run(w),
        "tree" => tree::run(w),
        "shrub" => shrub::run(w),
        _ => return None,
    })
}
