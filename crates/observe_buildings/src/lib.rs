//! Observed buildings: footprints, checks, records, businesses, walls, heights, roofs, storeys, parts, doors.
//! Each concept is a module plus `defs/concepts/<name>.toml`, run in the order of
//! `defs/pipeline.toml` against the shared world.

pub mod building;
pub mod building_check;
pub mod building_seen;
pub mod record;
pub mod business;
pub mod walls;
pub mod building_height;
pub mod building_attach;
pub mod building_bridge;
pub mod building_units;
pub mod touch;
pub mod roof_lidar;
pub mod roof;
pub mod roof_colour;
pub mod roof_imagery;
pub mod ridge_aerial;
pub mod roof_parts;
pub mod roof_wings;
pub mod building_elements;
pub mod storeys;
pub mod building_part;
pub mod door;
pub mod fit;
pub mod lidar_grid;

use anyhow::Result;
use observe::world::World;

/// Run the concept `name` if this area owns it; None if it does not.
pub fn run(name: &str, w: &mut World) -> Option<Result<()>> {
    Some(match name {
        "building" => building::run(w),
        "building_check" => building_check::run(w),
        "building_seen" => building_seen::run(w),
        "building_units" => building_units::run(w),
        "record" => record::run(w),
        "business" => business::run(w),
        "walls" => walls::run(w),
        "building_height" => building_height::run(w),
        "building_attach" => building_attach::run(w),
        "roof_lidar" => roof_lidar::run(w),
        "roof" => roof::run(w),
        "roof_colour" => roof_colour::run(w),
        "roof_imagery" => roof_imagery::run(w),
        "roof_parts" => roof_parts::run(w),
        "roof_wings" => roof_wings::run(w),
        "building_elements" => building_elements::run(w),
        "storeys" => storeys::run(w),
        "building_part" => building_part::run(w),
        "door" => door::run(w),
        _ => return None,
    })
}
