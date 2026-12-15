use anyhow::Result;
use observe::world::World;

pub fn run(name: &str, w: &mut World) -> Option<Result<()>> {
    observe_buildings::run(name, w)
        .or_else(|| observe_streets::run(name, w))
        .or_else(|| observe_lots::run(name, w))
        .or_else(|| observe_land::run(name, w))
}
