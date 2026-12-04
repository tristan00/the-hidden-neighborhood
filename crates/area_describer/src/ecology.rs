use crate::net::HttpClient;
use area::{Ecology, TreeGenus};
use serde_json::Value;

const ARECACEAE_FAMILY: u64 = 7681;

pub(crate) const WILDLIFE: &[(u64, &str, &str)] = &[
    (5218786, "Procyon lotor", "raccoon"),
    (5219243, "Vulpes vulpes", "red_fox"),
    (2439261, "Rattus norvegicus", "brown_rat"),
    (5218887, "Martes foina", "stone_marten"),
    (2439923, "Didelphis virginiana", "virginia_opossum"),
    (5219681, "Sciurus carolinensis", "grey_squirrel"),
    (5219380, "Mephitis mephitis", "striped_skunk"),
    (5219616, "Erinaceus europaeus", "european_hedgehog"),
    (2433875, "Meles meles", "eurasian_badger"),
    (2440254, "Trichosurus vulpecula", "brushtail_possum"),
    (2440062, "Pseudocheirus peregrinus", "common_ringtail_possum"),
];

const GENERA_KEYS: &[(u64, TreeGenus, bool)] = &[
    (3189834, TreeGenus::Acer, false),
    (2875008, TreeGenus::Betula, false),
    (3152811, TreeGenus::Platanus, false),
    (2877951, TreeGenus::Quercus, false),
    (3040183, TreeGenus::Populus, false),
    (3039576, TreeGenus::Salix, false),
    (2684241, TreeGenus::Pinus, true),
    (7606064, TreeGenus::Picea, true),
    (2684876, TreeGenus::Abies, true),
    (3020559, TreeGenus::Prunus, false),
    (3152041, TreeGenus::Tilia, false),
    (3172323, TreeGenus::Fraxinus, false),
    (2984510, TreeGenus::Ulmus, false),
    (3189801, TreeGenus::Aesculus, false),
    (10225588, TreeGenus::Cupressus, true),
    (3152823, TreeGenus::Liquidambar, false),
    (2888195, TreeGenus::Magnolia, false),
    (2952066, TreeGenus::Robinia, false),
    (2874875, TreeGenus::Fagus, false),
    (2684168, TreeGenus::Thuja, true),
    (2683908, TreeGenus::Sequoia, true),
    (2875770, TreeGenus::Carpinus, false),
    (3012146, TreeGenus::Sorbus, false),
    (2959442, TreeGenus::Gleditsia, false),
    (3013395, TreeGenus::Crataegus, false),
    (3001068, TreeGenus::Malus, false),
    (2986532, TreeGenus::Pyrus, false),
    (2875967, TreeGenus::Corylus, false),
    (2687884, TreeGenus::Ginkgo, false),
    (2984479, TreeGenus::Celtis, false),
    (2876099, TreeGenus::Alnus, false),
    (3054350, TreeGenus::Juglans, false),
    (3190652, TreeGenus::Ailanthus, false),
    (2984588, TreeGenus::Ficus, true),
    (7493935, TreeGenus::Eucalyptus, true),
    (3082226, TreeGenus::Cornus, false),
    (2955919, TreeGenus::Cercis, false),
    (2984531, TreeGenus::Zelkova, false),
    (3172244, TreeGenus::Olea, true),
    (2970763, TreeGenus::Prosopis, false),
    (2964820, TreeGenus::Parkinsonia, false),
    (2732076, TreeGenus::Phoenix, true),
    (2686156, TreeGenus::Larix, false),
    (2684902, TreeGenus::Taxus, true),
    (10792217, TreeGenus::Ilex, true),
];

pub fn fetch(http: &HttpClient, lat: f64, lon: f64) -> Result<Ecology, String> {
    gbif(http, lat, lon).or_else(|e1| inat(http, lat, lon).map_err(|e2| format!("GBIF: {e1}; iNaturalist: {e2}")))
}

fn facet_counts(v: &Value, field: &str) -> Vec<(u64, u32)> {
    let Some(facets) = v.get("facets").and_then(Value::as_array) else { return Vec::new() };
    let Some(f) = facets.iter().find(|f| f.get("field").and_then(Value::as_str) == Some(field)) else { return Vec::new() };
    f.get("counts")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice)
        .iter()
        .filter_map(|c| Some((c.get("name")?.as_str()?.parse::<u64>().ok()?, c.get("count")?.as_u64()? as u32)))
        .collect()
}

fn gbif(http: &HttpClient, lat: f64, lon: f64) -> Result<Ecology, String> {
    let dlat_w = 0.25;
    let dlon_w = (0.25 / lat.to_radians().cos().abs().max(0.25)).min(1.0);
    let w_url = format!(
        "https://api.gbif.org/v1/occurrence/search?decimalLatitude={:.4},{:.4}&decimalLongitude={:.4},{:.4}&classKey=359&limit=0&facet=speciesKey&facetLimit=150",
        (lat - dlat_w).clamp(-85.0, 85.0),
        (lat + dlat_w).clamp(-85.0, 85.0),
        (lon - dlon_w).clamp(-180.0, 180.0),
        (lon + dlon_w).clamp(-180.0, 180.0),
    );
    let dlat_p = 0.15;
    let dlon_p = (0.15 / lat.to_radians().cos().abs().max(0.25)).min(0.6);
    let p_url = format!(
        "https://api.gbif.org/v1/occurrence/search?decimalLatitude={:.4},{:.4}&decimalLongitude={:.4},{:.4}&kingdomKey=6&limit=0&facet=familyKey&facet=genusKey&facetLimit=150",
        (lat - dlat_p).clamp(-85.0, 85.0),
        (lat + dlat_p).clamp(-85.0, 85.0),
        (lon - dlon_p).clamp(-180.0, 180.0),
        (lon + dlon_p).clamp(-180.0, 180.0),
    );
    let w_val = http.get_json(&w_url, 25, 2)?;
    let p_val = http.get_json(&p_url, 25, 2)?;
    let mut wildlife: Vec<(String, u32)> = Vec::new();
    for (k, cnt) in facet_counts(&w_val, "SPECIES_KEY") {
        if let Some(&(_, _, id)) = WILDLIFE.iter().find(|&&(wk, _, _)| wk == k) {
            wildlife.push((id.to_string(), cnt));
        }
    }
    wildlife.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    let fams = facet_counts(&p_val, "FAMILY_KEY");
    let gens = facet_counts(&p_val, "GENUS_KEY");
    let palm_obs = fams.iter().find(|&&(k, _)| k == ARECACEAE_FAMILY).map_or(0u32, |&(_, c)| c);
    let mut genus_counts: Vec<(TreeGenus, u32, bool)> = Vec::new();
    for (k, cnt) in gens {
        if let Some(&(_, g, eg)) = GENERA_KEYS.iter().find(|&&(gk, _, _)| gk == k) {
            genus_counts.push((g, cnt, eg));
        }
    }
    genus_counts.sort_by_key(|g| std::cmp::Reverse(g.1));
    let total_trees: u32 = genus_counts.iter().map(|g| g.1).sum();
    let evergreen_obs: u32 = genus_counts.iter().filter(|g| g.2).map(|g| g.1).sum();
    let evergreen_share = (total_trees >= 10).then(|| (evergreen_obs as f32 / total_trees as f32).clamp(0.0, 1.0));
    let palm_share = if palm_obs >= 5 && total_trees + palm_obs > 0 {
        ((palm_obs as f32 / (total_trees + palm_obs) as f32) * 1.8).clamp(0.0, 0.65)
    } else {
        0.0
    };
    let tree_genera: Vec<(TreeGenus, f32)> = if total_trees > 0 {
        genus_counts.into_iter().take(12).map(|(g, c, _)| (g, (c as f32 / total_trees as f32 * 1000.0).round() / 1000.0)).collect()
    } else {
        Vec::new()
    };
    if wildlife.is_empty() && tree_genera.is_empty() && palm_obs == 0 {
        return Err("GBIF: no matching local wildlife or tree records".into());
    }
    Ok(Ecology {
        source: "GBIF occurrence facets (CC0 / CC BY)".into(),
        palm_share: (palm_share * 1000.0).round() / 1000.0,
        evergreen_share: evergreen_share.map(|v| (v * 1000.0).round() / 1000.0),
        tree_genera,
        wildlife,
        modelled: false,
    })
}

fn inat(http: &HttpClient, lat: f64, lon: f64) -> Result<Ecology, String> {
    let url = format!(
        "https://api.inaturalist.org/v1/observations/species_counts?lat={lat:.4}&lng={lon:.4}&radius=15&iconic_taxa=Mammalia&verifiable=true&per_page=50"
    );
    let v = http.get_json(&url, 25, 2)?;
    let mut wildlife = Vec::new();
    for r in v.get("results").and_then(Value::as_array).map_or(&[][..], Vec::as_slice) {
        let Some(name) = r.get("taxon").and_then(|t| t.get("name")).and_then(Value::as_str) else { continue };
        let cnt = r.get("count").and_then(Value::as_u64).unwrap_or(0) as u32;
        if let Some(&(_, _, id)) = WILDLIFE.iter().find(|&&(_, sci, _)| sci == name) {
            wildlife.push((id.to_string(), cnt));
        }
    }
    if wildlife.is_empty() {
        return Err("iNaturalist: no matching urban wildlife species".into());
    }
    Ok(Ecology {
        source: "iNaturalist verifiable observations".into(),
        palm_share: 0.0,
        evergreen_share: None,
        tree_genera: Vec::new(),
        wildlife,
        modelled: false,
    })
}
