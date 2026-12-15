pub mod street;
pub mod street_tags;
pub mod street_profile;
pub mod street_zone;
pub mod street_surface;
pub mod street_areas;
pub mod street_tone;
pub mod structure;
pub mod marking;
pub mod cycle_lane;
pub mod path;
pub mod prop;

use anyhow::Result;
use observe::world::World;

pub fn run(name: &str, w: &mut World) -> Option<Result<()>> {
    Some(match name {
        "street" => street::run(w),
        "street_profile" => street_profile::run(w),
        "street_zone" => street_zone::run(w),
        "street_surface" => street_surface::run(w),
        "structure" => structure::run(w),
        "marking" => marking::run(w),
        "cycle_lane" => cycle_lane::run(w),
        "path" => path::run(w),
        "prop" => prop::run(w),
        _ => return None,
    })
}
