//! Starting kingdoms: compact, non-overlapping mixed-species neighborhood wards anchored on animal
//! core den clusters, built through the shared Voronoi partitioning path (`map::kingdoms`).

use super::WildlifeDef;
use crate::Ctx;
use anyhow::Result;

pub fn run(c: &mut Ctx, w: &WildlifeDef) -> Result<()> {
    let d = &w.kingdom;
    map::kingdoms::partition(c.map, &mut c.layer, d.ha_per_kingdom, d.rounds);
    Ok(())
}
