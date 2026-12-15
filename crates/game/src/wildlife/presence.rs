//! Which species live at the place: occurrence records counted around it by the game's sources
//! (`sources/` manifests of role "game", e.g. GBIF), never a region list. A species with fewer
//! records than the gate has no dens and no animals.

use super::WildlifeDef;
use crate::Ctx;
use anyhow::Result;
use map::game::Presence;
use std::collections::BTreeMap;

pub fn run(c: &mut Ctx, w: &WildlifeDef) -> Result<()> {
    let proj = map::proj::Proj::new(c.map.meta.lat, c.map.meta.lon);
    let claims = sources::fetch_game(&map::defs::root().join("sources"), &proj, c.map.meta.half_size, c.ledger)?;
    let mut records: BTreeMap<String, u64> = BTreeMap::new();
    for cl in claims.iter().filter(|cl| cl.kind == "animal_records") {
        let (Some(name), Some(n)) = (cl.attrs.get("name").and_then(|v| v.as_str()), cl.attrs.get("records").and_then(|v| v.as_u64())) else { continue };
        *records.entry(name.to_string()).or_default() += n;
    }
    c.layer.species = w
        .species
        .iter()
        .map(|s| {
            let n = records.get(&s.name).copied().unwrap_or(0);
            Presence { species: s.name.clone(), taxon: s.taxon.clone(), records: n, present: n >= w.least_records }
        })
        .collect();
    if c.layer.species.iter().all(|p| !p.present) {
        let fallback = map::wildlife::biogeographic_species(c.map.meta.lat, c.map.meta.lon);
        for p in &mut c.layer.species {
            if fallback.iter().any(|name| name == &p.species) {
                p.present = true;
            }
        }
        c.note(
            "wildlife",
            "species",
            "no GBIF occurrence records fetched here: fell back to biogeographic urban species ranges (defs/game/wildlife.toml)",
        );
    }
    if c.map.season.is_none() {
        c.note("wildlife", "cold-winter den sharing", "no climate source is read: dens sleep their warm-season number all year");
    }
    Ok(())
}
