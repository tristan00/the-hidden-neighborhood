//! Concepts: each is a module plus `defs/concepts/<name>.toml`, run in the order of
//! `defs/pipeline.toml` against the shared world.

pub mod aerial_cover;
pub mod barrier;
pub mod block;
pub mod bridge;
pub mod building;
pub mod building_part;
pub mod canopy;
pub mod lot;
pub mod mapped_area;
pub mod marking;
pub mod walk;
pub mod ground;
pub mod frontage;
pub mod gate;
pub mod door;
pub mod drive;
pub mod building_check;
pub mod building_height;
pub mod building_seen;
pub mod storeys;
pub mod street;
pub mod prop;
pub mod cycle_lane;
pub mod rail;
pub mod roof;
pub mod roof_lidar;
pub mod shrub;
pub mod street_profile;
pub mod street_surface;
pub mod street_zone;
pub mod terrain;
pub mod tree;
pub mod tree_name;

use crate::core::world::World;
use anyhow::{bail, Result};

pub fn run(name: &str, w: &mut World) -> Result<()> {
    match name {
        "street" => street::run(w),
        "street_surface" => street_surface::run(w),
        "street_profile" => street_profile::run(w),
        "street_zone" => street_zone::run(w),
        "tree" => tree::run(w),
        "terrain" => terrain::run(w),
        "building_height" => building_height::run(w),
        "storeys" => storeys::run(w),
        "building_seen" => building_seen::run(w),
        "shrub" => shrub::run(w),
        "bridge" => bridge::run(w),
        "building" => building::run(w),
        "building_part" => building_part::run(w),
        "block" => block::run(w),
        "lot" => lot::run(w),
        "mapped_area" => mapped_area::run(w),
        "marking" => marking::run(w),
        "building_check" => building_check::run(w),
        "frontage" => frontage::run(w),
        "drive" => drive::run(w),
        "barrier" => barrier::run(w),
        "gate" => gate::run(w),
        "door" => door::run(w),
        "roof" => roof::run(w),
        "cycle_lane" => cycle_lane::run(w),
        "rail" => rail::run(w),
        "roof_lidar" => roof_lidar::run(w),
        "canopy" => canopy::run(w),
        "prop" => prop::run(w),
        "walk" => walk::run(w),
        "ground" => ground::run(w),
        "aerial_cover" => aerial_cover::run(w),
        _ => bail!("pipeline names concept {name:?}, which does not exist"),
    }
}
