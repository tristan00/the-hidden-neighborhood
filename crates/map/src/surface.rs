pub fn normalize_surface(raw: &str) -> Option<&'static str> {
    let tok = raw.split(';').next().unwrap_or(raw).trim().to_ascii_lowercase();
    if tok.is_empty() {
        return None;
    }
    let prefix = tok.split(':').next().unwrap_or(tok.as_str());
    match prefix {
        "concrete" => return Some("concrete"),
        "paving_stones" => return Some("paving"),
        "cobblestone" => return Some("sett"),
        _ => {}
    }
    match tok.as_str() {
        "asphalt" | "chipseal" | "tarmac" | "bitumen" | "surface_dressing" => Some("asphalt"),
        "concrete_road" => Some("concrete_road"),
        "sett" | "unhewn_cobblestone" | "stone" | "granite" | "basalt" => Some("sett"),
        "paved" | "paving" | "bricks" | "brick" | "pavers" | "interlock" | "flagstone" | "tiles" => Some("paving"),
        "gravel" | "fine_gravel" | "compacted" | "pebblestone" | "crushed_limestone" | "shingle" | "rock" => Some("gravel"),
        "unpaved" | "dirt" | "ground" | "earth" | "mud" | "soil" | "bare" => Some("bare"),
        "sand" => Some("sand"),
        "clay" => Some("clay"),
        "grass" | "grass_paver" | "meadow" | "lawn" => Some("grass"),
        "wood" | "metal" | "metal_grid" | "timber" | "boardwalk" | "steel" | "iron" | "grating" | "deck" => Some("deck"),
        "artificial_turf" | "turf" => Some("turf"),
        "tartan" | "rubber" | "acrylic" | "track" => Some("track"),
        "woodchips" | "bark_mulch" | "mulch" | "bark" => Some("mulch"),
        "water" => Some("water"),
        "pool" => Some("pool"),
        "wetland" => Some("wetland"),
        "forest_floor" => Some("forest_floor"),
        "long_grass" => Some("long_grass"),
        "scrub" => Some("scrub"),
        "allotment" => Some("allotment"),
        "verge" => Some("verge"),
        "vegetation" => Some("vegetation"),
        "bed" => Some("bed"),
        "allotment_bed" => Some("allotment_bed"),
        "pitch" => Some("pitch"),
        "turning_head" => Some("turning_head"),
        "parking_lane" => Some("parking_lane"),
        "parking_bay" => Some("parking_bay"),
        "cycle_track" => Some("cycle_track"),
        "island" => Some("island"),
        "driveway" => Some("driveway"),
        "walk" => Some("walk"),
        "apron" => Some("apron"),
        "tree_pit" => Some("tree_pit"),
        "patio" => Some("patio"),
        "pool_deck" => Some("pool_deck"),
        "hot_tub" => Some("hot_tub"),
        _ => None,
    }
}

pub fn normalize_carriageway_surface(raw: &str) -> Option<&'static str> {
    if raw.split(';').next().unwrap_or(raw).trim().eq_ignore_ascii_case("paved") {
        return Some("asphalt");
    }
    match normalize_surface(raw)? {
        "concrete" => Some("concrete_road"),
        other => Some(other),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalized_surfaces_strictly_match_palette_surface_order() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        crate::defs::init(&root);
        let pal = crate::defs::raw("render/palette").expect("render/palette.toml loads");
        let order: Vec<&str> = pal["surface_order"]
            .as_array()
            .expect("surface_order array")
            .iter()
            .filter_map(|v| v.as_str())
            .collect();

        let samples = [
            "compacted",
            "fine_gravel",
            "pebblestone",
            "gravel",
            "concrete",
            "concrete:plates",
            "concrete:lanes",
            "concrete:plates;gravel",
            "concrete_road",
            "unpaved",
            "dirt",
            "earth",
            "ground",
            "mud",
            "paving_stones",
            "paving_stones:30",
            "sett",
            "cobblestone",
            "cobblestone:flattened",
            "woodchips",
            "grass_paver",
            "tarmac",
            "chipseal",
            "asphalt",
            "paved",
            "sand",
            "clay",
            "rock",
            "wood",
            "deck",
            "artificial_turf",
            "tartan",
            "rubber",
            "acrylic",
            "walk",
            "driveway",
            "mulch",
            "  ASPHALT ; concrete ",
        ];

        for raw in samples {
            let s = normalize_surface(raw).unwrap_or_else(|| panic!("expected Some for {raw:?}"));
            assert!(order.contains(&s), "normalize_surface({raw:?}) -> {s:?} not in surface_order");
            let cw = normalize_carriageway_surface(raw).unwrap_or_else(|| panic!("expected Some cw for {raw:?}"));
            assert!(order.contains(&cw), "normalize_carriageway_surface({raw:?}) -> {cw:?} not in surface_order");
        }

        assert_eq!(normalize_surface("concrete"), Some("concrete"));
        assert_eq!(normalize_surface("concrete:plates"), Some("concrete"));
        assert_eq!(normalize_surface("concrete:lanes"), Some("concrete"));
        assert_eq!(normalize_carriageway_surface("concrete"), Some("concrete_road"));
        assert_eq!(normalize_carriageway_surface("concrete:plates;gravel"), Some("concrete_road"));
        assert_eq!(normalize_carriageway_surface("concrete:lanes"), Some("concrete_road"));
        assert_eq!(normalize_surface("compacted"), Some("gravel"));
        assert_eq!(normalize_surface("fine_gravel"), Some("gravel"));
        assert_eq!(normalize_surface("pebblestone"), Some("gravel"));
        assert_eq!(normalize_surface("unpaved"), Some("bare"));
        assert_eq!(normalize_surface("dirt"), Some("bare"));
        assert_eq!(normalize_surface("earth"), Some("bare"));
        assert_eq!(normalize_surface("ground"), Some("bare"));
        assert_eq!(normalize_surface("mud"), Some("bare"));
        assert_eq!(normalize_surface("paving_stones:30"), Some("paving"));
        assert_eq!(normalize_surface("woodchips"), Some("mulch"));
        assert_eq!(normalize_surface("grass_paver"), Some("grass"));
        assert_eq!(normalize_surface("tarmac"), Some("asphalt"));
        assert_eq!(normalize_surface("chipseal"), Some("asphalt"));
        assert_eq!(normalize_surface("paved"), Some("paving"));
        assert_eq!(normalize_surface(" paved;asphalt "), Some("paving"));
        assert_eq!(normalize_carriageway_surface("paved"), Some("asphalt"));
        assert_eq!(normalize_carriageway_surface(" paved;concrete "), Some("asphalt"));
        assert_eq!(normalize_carriageway_surface("paving_stones"), Some("paving"));
        assert_eq!(normalize_surface(""), None);
        assert_eq!(normalize_surface("   "), None);
        assert_eq!(normalize_surface("unknown"), None);
        assert_eq!(normalize_surface("totally_unknown_surface"), None);
        assert_eq!(normalize_carriageway_surface("totally_unknown_surface"), None);
    }
}
