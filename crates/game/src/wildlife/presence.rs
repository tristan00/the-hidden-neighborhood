use super::{SpeciesDef, WildlifeDef, M2_PER_HA};
use crate::grid::Grid;
use map::game::Presence;
use map::schema::Map;
use std::collections::BTreeMap;

const NOCTURNAL_DENSITY_BOOST: f64 = 1.35;
const MIN_LOCAL_SUITABILITY: f64 = 0.15;

#[derive(Clone, Debug, Default)]
pub struct HabitatProfile {
    pub ha: f64,
    pub soft_share: f64,
    pub built_share: f64,
    pub canopy_share: f64,
    pub tree_per_ha: f64,
    pub tall_tree_per_ha: f64,
    pub shrub_hedge_per_ha: f64,
    pub building_per_ha: f64,
    pub shed_porch_per_ha: f64,
    pub food_per_ha: f64,
}

impl HabitatProfile {
    pub fn measure(map: &Map, g: &Grid, w: &WildlifeDef, food_count: usize) -> Self {
        let ha = ((2.0 * map.meta.half_size).powi(2) / M2_PER_HA).max(0.01);
        let total = g.f.len().max(1) as f64;
        let mut soft_cells = 0usize;
        let mut built_cells = 0usize;
        let mut canopy_cells = 0usize;
        let soft_class: Vec<bool> = g.classes.iter().map(|c| matches!(c.as_str(), "soft" | "ground")).collect();
        for k in 0..g.f.len() {
            if g.bld[k] != 0 || g.road[k] {
                built_cells += 1;
            } else if g.water[k] <= 0.0 && soft_class.get(g.class[k] as usize).copied().unwrap_or(false) {
                soft_cells += 1;
            }
            if g.cover[k] > 0.0 {
                canopy_cells += 1;
            }
        }
        let tall_trees = map.trees.iter().filter(|t| t.height >= 6.5).count();
        let hedges = map.barriers.iter().filter(|b| b.kind == "hedge").count();
        let under_kd = w.kind.get("under");
        let shed_porch = map
            .buildings
            .iter()
            .filter(|b| {
                under_kd.is_some_and(|uk| {
                    uk.buildings.contains(&b.kind) || b.elements.iter().any(|e| uk.elements.contains(&e.kind))
                })
            })
            .count();
        HabitatProfile {
            ha,
            soft_share: soft_cells as f64 / total,
            built_share: built_cells as f64 / total,
            canopy_share: canopy_cells as f64 / total,
            tree_per_ha: map.trees.len() as f64 / ha,
            tall_tree_per_ha: tall_trees as f64 / ha,
            shrub_hedge_per_ha: (map.shrubs.len() + hedges) as f64 / ha,
            building_per_ha: map.buildings.len() as f64 / ha,
            shed_porch_per_ha: shed_porch as f64 / ha,
            food_per_ha: food_count as f64 / ha,
        }
    }
}

pub fn is_nocturnal_ground(s: &SpeciesDef) -> bool {
    !s.body.can_fly && (s.active[0] >= 17.0 || s.active[1] <= 7.0)
}

pub fn local_suitability(s: &SpeciesDef, h: &HabitatProfile) -> f64 {
    let has_kind = |k: &str| s.kinds.contains_key(k);
    let soil_only = !s.ground.is_empty() && !has_kind("under") && !has_kind("roof") && !has_kind("burrow");
    if soil_only {
        if h.soft_share < 0.14 || (s.needs_cover && h.canopy_share < 0.04 && h.shrub_hedge_per_ha < 0.5) {
            return 0.0;
        }
        let soil_k = ((h.soft_share - 0.10) / 0.35).clamp(0.0, 1.3);
        let cover_k = (h.canopy_share / 0.18 + h.shrub_hedge_per_ha / 6.0).clamp(0.2, 1.2);
        return (soil_k * cover_k).clamp(0.0, 1.4);
    }

    let arboreal_only = s.drey.is_some() && !s.body.can_fly && !has_kind("under") && !has_kind("burrow");
    if arboreal_only {
        if h.tall_tree_per_ha < 0.4 && h.canopy_share < 0.04 {
            return 0.0;
        }
        return (h.tall_tree_per_ha / 4.0 + h.canopy_share / 0.25).clamp(0.0, 1.4);
    }

    let mut score = 0.0;
    let mut weight = 0.0;
    for (kind, &w) in &s.kinds {
        let k_score = match kind.as_str() {
            "earth" | "sett" => {
                if h.soft_share < 0.06 {
                    0.0
                } else {
                    (h.soft_share / 0.28).clamp(0.0, 1.3)
                }
            }
            "under" => ((h.shed_porch_per_ha / 1.5) + (h.building_per_ha / 12.0) * 0.4).clamp(0.0, 1.3),
            "bed" | "nest" => ((h.shrub_hedge_per_ha / 3.0) + (h.soft_share / 0.35) * 0.4).clamp(0.0, 1.3),
            "burrow" => ((h.building_per_ha / 4.0) * 0.6 + (h.food_per_ha / 2.0) * 0.6).clamp(0.0, 1.4),
            "roof" | "chimney" => (h.building_per_ha / 3.0).clamp(0.0, 1.3),
            "drey" | "hollow" => (h.tree_per_ha / 3.5 + h.canopy_share / 0.2).clamp(0.0, 1.3),
            _ => 0.5,
        };
        score += k_score * w;
        weight += w;
    }
    if weight <= 0.0 {
        return 0.0;
    }
    let mut suit = score / weight;
    if s.needs_cover && h.canopy_share < 0.03 && h.shrub_hedge_per_ha < 0.4 && h.shed_porch_per_ha < 0.4 {
        suit *= 0.25;
    }
    suit.clamp(0.0, 1.4)
}

pub fn compute(
    map: &Map,
    g: &Grid,
    w: &WildlifeDef,
    records: &BTreeMap<String, u64>,
    food_count: usize,
) -> (Vec<Presence>, Vec<String>) {
    let lat = map.meta.lat;
    let lon = map.meta.lon;
    let habitat = HabitatProfile::measure(map, g, w, food_count);
    let any_records = records.values().any(|&v| v > 0);
    let bio_fallback = map::wildlife::biogeographic_species(lat, lon);
    let mut notes = Vec::new();

    let mut out = Vec::with_capacity(w.species.len());
    for s in &w.species {
        let n = records.get(&s.name).copied().unwrap_or(0);
        let in_rng = s.ranges.is_empty() || map::wildlife::in_range(&s.ranges, lat, lon);
        let regionally_present = if any_records {
            if is_nocturnal_ground(s) {
                in_rng && (n > 0 || bio_fallback.iter().any(|b| b == &s.name))
            } else {
                in_rng && n >= w.least_records
            }
        } else {
            bio_fallback.iter().any(|b| b == &s.name)
        };
        let suit = if regionally_present { local_suitability(s, &habitat) } else { 0.0 };
        let present = regionally_present && suit >= MIN_LOCAL_SUITABILITY;
        let boost = if is_nocturnal_ground(s) { NOCTURNAL_DENSITY_BOOST } else { 1.0 };
        let local_density = if present {
            (s.animals_per_hectare * suit * boost).max(0.04)
        } else {
            0.0
        };
        out.push(Presence {
            species: s.name.clone(),
            taxon: s.taxon.clone(),
            records: n,
            present,
            local_density,
        });
    }

    if !any_records {
        notes.push("no GBIF occurrence records fetched here: combined biogeographic ranges with local 500x500m habitat profile".into());
    }
    if map.season.is_none() {
        notes.push("no climate source is read: dens sleep their warm-season number all year".into());
    }
    (out, notes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn concrete_downtown_excludes_soil_obligate_badger_but_keeps_urban_species() {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let w = crate::wildlife::wd().expect("wildlife.toml");
        let concrete = HabitatProfile {
            ha: 25.0,
            soft_share: 0.01,
            built_share: 0.94,
            canopy_share: 0.01,
            tree_per_ha: 0.1,
            tall_tree_per_ha: 0.0,
            shrub_hedge_per_ha: 0.0,
            building_per_ha: 22.0,
            shed_porch_per_ha: 0.2,
            food_per_ha: 5.0,
        };
        let badger = w.species.iter().find(|s| s.name == "badger").unwrap();
        let rat = w.species.iter().find(|s| s.name == "brown_rat").unwrap();
        let pigeon = w.species.iter().find(|s| s.name == "feral_pigeon").unwrap();
        assert!(local_suitability(badger, &concrete) < MIN_LOCAL_SUITABILITY);
        assert!(local_suitability(rat, &concrete) >= 0.5);
        assert!(local_suitability(pigeon, &concrete) >= 0.5);
    }

    #[test]
    fn leafy_town_supports_badger_fox_and_hedgehog() {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let w = crate::wildlife::wd().expect("wildlife.toml");
        let leafy = HabitatProfile {
            ha: 25.0,
            soft_share: 0.32,
            built_share: 0.40,
            canopy_share: 0.20,
            tree_per_ha: 8.0,
            tall_tree_per_ha: 4.0,
            shrub_hedge_per_ha: 6.0,
            building_per_ha: 6.0,
            shed_porch_per_ha: 2.0,
            food_per_ha: 2.0,
        };
        for name in ["badger", "fox", "hedgehog", "brown_rat"] {
            let sp = w.species.iter().find(|s| s.name == name).unwrap();
            assert!(local_suitability(sp, &leafy) >= MIN_LOCAL_SUITABILITY, "{name} should be suitable");
        }
    }
}
