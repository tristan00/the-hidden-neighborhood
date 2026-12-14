//! Observed land: plants (canopy, crowns, trees, woods, shrubs, the season), cover (aerial cover,
//! mapped areas, ground) and terrain (elevation, water, culverts, the backdrop). Each concept is a
//! module plus `defs/concepts/<name>.toml`, run in the order of `defs/pipeline.toml` against the
//! shared world.

pub mod cover;
pub mod plants;
pub mod terrain;

use anyhow::Result;
use observe::world::World;

/// Run the concept `name` if this area owns it; None if it does not.
pub fn run(name: &str, w: &mut World) -> Option<Result<()>> {
    Some(match name {
        "terrain" => terrain::elevation::run(w),
        "water" => terrain::water::run(w),
        "culvert" => terrain::culvert::run(w),
        "backdrop" => terrain::backdrop::run(w),
        "canopy" => plants::canopy::run(w),
        "tree" => plants::tree::run(w),
        "tree_photos" => plants::photo_kind::run(w),
        "season" => plants::season::run(w),
        "woods" => plants::woods::run(w),
        "shrub" => plants::shrub::run(w),
        "aerial_cover" => cover::aerial_cover::run(w),
        "mapped_area" => cover::mapped_area::run(w),
        "ground" => cover::ground::run(w),
        _ => return None,
    })
}
