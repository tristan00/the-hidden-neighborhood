pub mod cover;
pub mod plants;
pub mod terrain;

use anyhow::Result;
use observe::world::World;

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
