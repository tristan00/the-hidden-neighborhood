//! Wildlife: which species live at the place (measured from occurrence records there), their den
//! sites (from the den rules of `defs/game/wildlife.toml` on the hosts the map has), how many
//! animals and which dens each uses, and the starting kingdoms. Nothing here is in the map.

pub mod dens;
pub mod kingdoms;
pub mod population;
pub mod presence;

use crate::body::SpeciesBody;
use crate::{def, Ctx};
use anyhow::Result;
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize, Clone, Debug, Default)]
#[serde(deny_unknown_fields)]
pub struct Drey {
    pub min_tree_height_m: f64,
    pub height_of_tree: f64,
    pub highest_m: f64,
    pub ball_cm: f64,
}

/// (no deny_unknown_fields: serde does not support it with the flattened body)
#[derive(Deserialize, Clone, Debug)]
pub struct SpeciesDef {
    pub name: String,
    pub taxon: String,
    pub sites_per_hectare: f64,
    pub animals_per_hectare: f64,
    pub keep_apart_m: f64,
    pub entrance_cm: [f64; 2],
    pub sleeps: u32,
    pub nursery_share: f64,
    #[serde(default)]
    pub latrine_m: Option<[f64; 2]>,
    #[serde(default)]
    pub roof_on: Vec<String>,
    #[serde(default)]
    pub ground: Vec<String>,
    #[serde(default)]
    pub needs_cover: bool,
    #[serde(default)]
    pub drey: Option<Drey>,
    #[serde(default)]
    pub hollow_at_base: bool,
    #[serde(default)]
    pub burrow_by: Vec<String>,
    pub kinds: BTreeMap<String, f64>,
    pub active: [f64; 2],
    pub walk: f64,
    pub run: f64,
    #[serde(flatten)]
    pub body: SpeciesBody,
}

/// a den kind: its host and how it sits there (only the fields its host reads are given)
#[derive(Deserialize, Clone, Debug, Default)]
#[serde(deny_unknown_fields, default)]
pub struct KindDef {
    pub host: String,
    pub min_eave_m: f64,
    pub below_eave_m: f64,
    pub min_tree_height_m: f64,
    pub low_of_branch: f64,
    pub low_min_m: f64,
    pub high_above_branch_m: f64,
    pub high_of_height: f64,
    pub base_m: f64,
    pub buildings: Vec<String>,
    pub elements: Vec<String>,
    pub min_height_m: f64,
    pub cover_reach_m: f64,
    pub building_clear_m: f64,
    pub way_clear_m: f64,
    pub fence_clear_m: f64,
    pub prop_clear_m: f64,
    pub min_ground_m2: f64,
    pub holes: [u32; 2],
    pub hole_spacing_m: [f64; 2],
    pub sleeps: u32,
    pub wall_out_m: f64,
    pub food_reach_m: f64,
    pub hedge_out_m: f64,
    pub every_m: f64,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct KingdomDef {
    pub method: String,
    pub ha_per_kingdom: f64,
    pub ward_roads: Vec<String>,
    pub min_ward_m2: f64,
    pub rounds: usize,
    pub simplify_m: f64,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct WildlifeDef {
    pub least_records: u64,
    pub grade: f64,
    pub host_clear_m: f64,
    pub ground_stride: usize,
    pub max_candidates: usize,
    pub dens_per_animal: usize,
    pub kind: BTreeMap<String, KindDef>,
    pub kingdom: KingdomDef,
    pub species: Vec<SpeciesDef>,
}

pub fn wd() -> Result<WildlifeDef> {
    def("wildlife")
}

/// square metres in a hectare (SI Brochure, table 8)
pub const M2_PER_HA: f64 = 10_000.0;

pub fn run(c: &mut Ctx) -> Result<()> {
    let w = wd()?;
    presence::run(c, &w)?;
    dens::run(c, &w)?;
    population::run(c, &w)?;
    kingdoms::run(c, &w)?;
    Ok(())
}
