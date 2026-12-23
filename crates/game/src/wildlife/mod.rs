pub mod dens;
pub mod kingdoms;
pub mod population;
pub mod presence;
pub mod shelters;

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

#[derive(Deserialize, Clone, Debug)]
pub struct SpeciesDef {
    pub name: String,
    pub taxon: String,
    #[serde(default)]
    pub ranges: Vec<[f64; 4]>,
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
    pub ha_per_kingdom: f64,
    pub rounds: usize,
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

pub const M2_PER_HA: f64 = 10_000.0;

pub fn run(c: &mut Ctx) -> Result<()> {
    let w = wd()?;
    let proj = map::proj::Proj::new(c.map.meta.lat, c.map.meta.lon);
    let claims = sources::fetch_game(&map::defs::root().join("sources"), &proj, c.map.meta.half_size, c.ledger)?;
    let mut records: BTreeMap<String, u64> = BTreeMap::new();
    for cl in claims.iter().filter(|cl| cl.kind == "animal_records") {
        let (Some(name), Some(n)) = (cl.attrs.get("name").and_then(|v| v.as_str()), cl.attrs.get("records").and_then(|v| v.as_u64())) else { continue };
        *records.entry(name.to_string()).or_default() += n;
    }
    let food_kinds = crate::things::food_kinds()?;
    let food: Vec<map::schema::Pt> = c.layer.things.iter().filter(|t| food_kinds.contains(&t.kind)).map(|t| t.p).collect();
    let open_buildings = crate::grid::gd()?.open_buildings;
    let route = c.layer.route.clone();
    let g = c.grid()?;
    let seed = c.layer.seed;
    let ((species, notes), shelters) = rayon::join(
        || presence::compute(c.map, g, &w, &records, food.len()),
        || shelters::survey(c.map, g, &route, &w, &food, &open_buildings, seed),
    );
    c.layer.species = species;
    for note in notes {
        c.note("wildlife", "presence", note);
    }
    dens::assign(c, &w, &shelters)?;
    population::run(c, &w)?;
    kingdoms::run(c, &w)?;
    Ok(())
}
