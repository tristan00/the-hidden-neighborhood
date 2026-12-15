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
