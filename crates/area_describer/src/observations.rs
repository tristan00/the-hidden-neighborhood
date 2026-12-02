use crate::build::{metres, tag};
use crate::osm::Tags;
use crate::scene::{Vec2, WalkSides, Way};
use area::{LeafCycle, LeafType, ParkingKind, Sides, Smoothness, StreetSurface, Tree, TreeGenus};

pub fn colour(value: &str) -> Option<[u8; 3]> {
    let v = value.trim().to_ascii_lowercase();
    if let Some(hex) = v.strip_prefix('#') {
        return match hex.len() {
            6 if hex.is_ascii() => Some([u8::from_str_radix(&hex[0..2], 16).ok()?, u8::from_str_radix(&hex[2..4], 16).ok()?, u8::from_str_radix(&hex[4..6], 16).ok()?]),
            3 if hex.is_ascii() => Some([u8::from_str_radix(&hex[0..1], 16).ok()? * 17, u8::from_str_radix(&hex[1..2], 16).ok()? * 17, u8::from_str_radix(&hex[2..3], 16).ok()? * 17]),
            _ => None,
        };
    }
    Some(match v.as_str() {
        "white" => [255, 255, 255], "black" => [0, 0, 0], "grey" | "gray" => [128, 128, 128],
        "lightgrey" | "lightgray" => [211, 211, 211], "darkgrey" | "darkgray" => [169, 169, 169],
        "red" => [255, 0, 0], "brown" => [165, 42, 42], "beige" => [245, 245, 220], "yellow" => [255, 255, 0],
        "green" => [0, 128, 0], "blue" => [0, 0, 255], "pink" => [255, 192, 203], "orange" => [255, 165, 0],
        "ivory" => [255, 255, 240], "silver" => [192, 192, 192], "maroon" => [128, 0, 0],
        _ => return None,
    })
}

pub fn genus(value: &str) -> Option<TreeGenus> {
    use TreeGenus::*;
    Some(match value.split_whitespace().next()?.to_ascii_lowercase().as_str() {
        "acer" => Acer,
        "betula" => Betula,
        "platanus" => Platanus,
        "quercus" => Quercus,
        "populus" => Populus,
        "salix" => Salix,
        "pinus" => Pinus,
        "picea" => Picea,
        "abies" => Abies,
        "prunus" => Prunus,
        "tilia" => Tilia,
        "fraxinus" => Fraxinus,
        "ulmus" => Ulmus,
        "aesculus" => Aesculus,
        "cupressus" => Cupressus,
        "liquidambar" => Liquidambar,
        "magnolia" => Magnolia,
        "robinia" => Robinia,
        "fagus" => Fagus,
        "cedrus" => Cedrus,
        "thuja" => Thuja,
        "sequoia" => Sequoia,
        "carpinus" => Carpinus,
        "sorbus" => Sorbus,
        "gleditsia" => Gleditsia,
        "crataegus" => Crataegus,
        "malus" => Malus,
        "pyrus" => Pyrus,
        "corylus" => Corylus,
        "ginkgo" => Ginkgo,
        "celtis" => Celtis,
        "alnus" => Alnus,
        "juglans" => Juglans,
        "ailanthus" => Ailanthus,
        "ficus" => Ficus,
        "eucalyptus" => Eucalyptus,
        "cornus" => Cornus,
        "cercis" => Cercis,
        "zelkova" => Zelkova,
        "koelreuteria" => Koelreuteria,
        "paulownia" => Paulownia,
        "catalpa" => Catalpa,
        "larix" => Larix,
        "taxus" => Taxus,
        "ilex" => Ilex,
        "olea" => Olea,
        "prosopis" => Prosopis,
        "parkinsonia" => Parkinsonia,
        "washingtonia" => Washingtonia,
        "phoenix" => Phoenix,
        _ => return None,
    })
}

pub fn leaf(g: TreeGenus) -> (LeafType, Option<LeafCycle>) {
    use TreeGenus::*;
    match g {
        Pinus | Picea | Abies | Cupressus | Cedrus | Thuja | Sequoia | Taxus => (LeafType::Needleleaved, Some(LeafCycle::Evergreen)),
        Larix => (LeafType::Needleleaved, Some(LeafCycle::Deciduous)),
        Eucalyptus | Olea | Ilex | Washingtonia | Phoenix => (LeafType::Broadleaved, Some(LeafCycle::Evergreen)),
        Quercus | Magnolia | Prunus | Ficus | Cornus => (LeafType::Broadleaved, None),
        _ => (LeafType::Broadleaved, Some(LeafCycle::Deciduous)),
    }
}

pub fn named(t: &mut Tree, species: &str) {
    let species = species.trim();
    if species.is_empty() {
        return;
    }
    t.genus = genus(species);
    t.species = Some(species.to_string());
    if let Some((kind, cycle)) = t.genus.map(leaf) {
        t.leaf_type = t.leaf_type.or(Some(kind));
        t.leaf_cycle = t.leaf_cycle.or(cycle);
    }
}

pub fn tree(t: &Tags, position: Vec2) -> Tree {
    let mut out = Tree::at(position);
    out.height_m = tag(t, "height").and_then(metres).filter(|h| *h <= 120.0).map(|h| h as f32);
    out.crown_radius_m = tag(t, "diameter_crown").and_then(metres).filter(|d| *d <= 80.0).map(|d| d as f32 * 0.5);
    out.trunk_diameter_m = tag(t, "circumference").and_then(metres).filter(|c| *c <= 20.0).map(|c| c as f32 / std::f32::consts::PI);
    out.leaf_type = match tag(t, "leaf_type") { Some("broadleaved") => Some(LeafType::Broadleaved), Some("needleleaved") => Some(LeafType::Needleleaved), _ => None };
    out.leaf_cycle = match tag(t, "leaf_cycle") { Some("deciduous") => Some(LeafCycle::Deciduous), Some("evergreen") => Some(LeafCycle::Evergreen), _ => None };
    if let Some(species) = tag(t, "species").or_else(|| tag(t, "genus")) {
        named(&mut out, species);
    }
    out
}

pub fn surface(v: &str) -> Option<StreetSurface> {
    Some(match v {
        "asphalt" | "chipseal" | "paved" => StreetSurface::Asphalt,
        "concrete" | "concrete:plates" | "concrete:lanes" => StreetSurface::Concrete,
        "paving_stones" | "paving_stones:30" | "paving_stones:20" | "bricks" | "brick" => StreetSurface::PavingStones,
        "sett" | "cobblestone" | "unhewn_cobblestone" | "cobblestone:flattened" => StreetSurface::Sett,
        "gravel" | "fine_gravel" | "pebblestone" | "compacted" => StreetSurface::Gravel,
        "dirt" | "earth" | "ground" | "mud" => StreetSurface::Dirt,
        "sand" => StreetSurface::Sand,
        "grass" | "grass_paver" => StreetSurface::Grass,
        "tartan" | "rubber" | "rubbercrumb" => StreetSurface::Rubber,
        "artificial_turf" => StreetSurface::ArtificialTurf,
        "woodchips" | "bark" => StreetSurface::Woodchips,
        "wood" => StreetSurface::Wood,
        "clay" => StreetSurface::Clay,
        _ => return None,
    })
}

fn speed(v: &str) -> Option<u16> {
    let n = v.split([' ', ':', ';']).find_map(|w| w.trim_start_matches(|c: char| c.is_ascii_alphabetic()).parse::<f32>().ok())?;
    let kph = (if v.contains("mph") { n * 1.609344 } else { n }).round() as u16;
    (kph > 0 && kph <= 160).then_some(kph)
}

fn parking(t: &Tags, side: &str) -> Option<ParkingKind> {
    let kind = tag(t, &format!("parking:{side}:orientation")).or_else(|| tag(t, "parking:both:orientation"))
        .or_else(|| tag(t, &format!("parking:lane:{side}"))).or_else(|| tag(t, "parking:lane:both"))
        .or_else(|| tag(t, &format!("parking:{side}"))).or_else(|| tag(t, "parking:both"));
    match kind {
        Some("parallel") => Some(ParkingKind::Parallel), Some("diagonal") => Some(ParkingKind::Diagonal),
        Some("perpendicular") => Some(ParkingKind::Perpendicular), Some("no" | "none" | "separate") => Some(ParkingKind::None), _ => None,
    }
}

pub fn road_tags(w: &mut Way, t: &Tags) {
    w.bridge = tag(t, "bridge").is_some_and(|v| !matches!(v, "no" | "false" | "0"));
    w.foot_access = match tag(t, "foot").or_else(|| tag(t, "access")) {
        Some("yes" | "designated" | "official") => Some(area::FootAccess::Public),
        Some("permissive") => Some(area::FootAccess::Permissive),
        Some("destination" | "customers" | "delivery") => Some(area::FootAccess::Destination),
        Some("private") => Some(area::FootAccess::Private),
        Some("no") => Some(area::FootAccess::No),
        _ => None,
    };
    if let Some(width) = tag(t, "width").and_then(metres).filter(|v| v.is_finite() && *v > 0.0 && *v <= 100.0) {
        w.set_width(crate::authority::SourceKind::Osm, width as f32);
    }
    w.surface = tag(t, "surface").and_then(surface);
    w.sidewalk_surface = ["both", "left", "right"].iter().find_map(|s| tag(t, &format!("sidewalk:{s}:surface"))).or_else(|| tag(t, "sidewalk:surface")).and_then(surface);
    w.smoothness = match tag(t, "smoothness") {
        Some("excellent" | "good") => Some(Smoothness::Good),
        Some("intermediate") => Some(Smoothness::Intermediate),
        Some("bad" | "very_bad" | "horrible" | "very_horrible" | "impassable") => Some(Smoothness::Bad),
        _ => None,
    };
    w.speed_limit_kph = tag(t, "maxspeed").and_then(speed);
    w.oneway = match tag(t, "oneway") { Some("yes" | "1" | "true" | "-1") => Some(true), Some("no" | "0" | "false") => Some(false), _ => None };
    w.lanes = tag(t, "lanes").and_then(|v| v.parse::<u8>().ok()).filter(|v| *v > 0 && *v <= 20);
    w.center_marking = match tag(t, "centreline").or_else(|| tag(t, "centerline")) { Some("no") => Some(false), Some("yes") => Some(true), _ if tag(t, "lane_markings") == Some("no") => Some(false), _ => None };
    let lane = |side: &str| tag(t, &format!("cycleway:{side}")).or_else(|| tag(t, "cycleway:both")).or_else(|| tag(t, "cycleway")).is_some_and(|s| matches!(s, "lane" | "opposite_lane"));
    w.cycle_lane_sides = match (lane("left"), lane("right")) { (true, true) => Some(Sides::Both), (true, false) => Some(Sides::Left), (false, true) => Some(Sides::Right), _ => None };
    w.parking_left = parking(t, "left");
    w.parking_right = parking(t, "right");
}

pub fn reverse(w: &mut Way) {
    let flip = |s| match s { WalkSides::Left => WalkSides::Right, WalkSides::Right => WalkSides::Left, s => s };
    w.points.reverse();
    w.walk_sides = flip(w.walk_sides);
    if let Some(crate::authority::SidewalkClaim::Present { sides, .. }) = &mut w.walk_claim.value {
        *sides = flip(*sides);
    }
    w.cycle_lane_sides = w.cycle_lane_sides.map(|s| match s { Sides::Left => Sides::Right, Sides::Right => Sides::Left, s => s });
    std::mem::swap(&mut w.parking_left, &mut w.parking_right);
}

pub fn barrier_form(t: &Tags) -> Option<area::BarrierForm> {
    Some(match tag(t, "fence_type")? {
        "panel" => area::BarrierForm::Panel,
        "picket" | "paling" => area::BarrierForm::Picket,
        "post_and_rail" | "split_rail" | "roundpole" | "railing" => area::BarrierForm::Rail,
        "slatted" | "slat" => area::BarrierForm::Slat,
        "chain_link" | "mesh" => area::BarrierForm::ChainLink,
        _ => return None,
    })
}

pub fn speed_sign(t: &Tags) -> Option<(area::FixtureKind, u16)> {
    let sign = tag(t, "traffic_sign")?;
    let zone = sign.split(';').any(|s| s == "FR:B30" || s.starts_with("DE:274.1"));
    if !zone && !sign.split(';').any(|s| s == "maxspeed" || s.starts_with("FR:B14[") || s.starts_with("DE:274[")) { return None; }
    let value = tag(t, "maxspeed").or_else(|| sign.split_once('[').and_then(|s| s.1.split_once(']').map(|s| s.0)));
    let speed = match value {
        Some(v) => {
            let n = v.split_whitespace().next()?.parse::<f32>().ok()?;
            (if v.contains("mph") { n * 1.609344 } else { n }).round() as u16
        }
        None if zone => 30,
        None => return None,
    };
    (speed > 0 && speed <= 160).then_some((if zone { area::FixtureKind::SpeedZone } else { area::FixtureKind::SpeedLimit }, speed))
}

pub fn feature_colour(image: &crate::aerial::Aerial, outline: &[Vec2], shift: (f64, f64)) -> Option<[u8; 3]> {
    if outline.len() < 3 { return None; }
    let (lo, hi) = area::geom::bbox(outline);
    let step = (image.m_per_px() as f32).max(0.25);
    let inset = (image.m_per_px() as f32 * 1.5).max(0.3);
    let mut channels = [Vec::new(), Vec::new(), Vec::new()];
    let mut total = 0;
    let mut y = lo.y + step * 0.5;
    while y < hi.y {
        let mut x = lo.x + step * 0.5;
        while x < hi.x {
            let p = Vec2::new(x, y);
            if area::geom::point_in_polygon(p, outline) && area::geom::dist_to_boundary(outline, p) >= inset {
                total += 1;
                if let Some((col, row)) = image.px(x as f64 - shift.0, y as f64 - shift.1) {
                    let rgb = image.rgb_at(col, row);
                    let bright = (rgb[0] as u32 + rgb[1] as u32 + rgb[2] as u32) / 3;
                    if (18..=238).contains(&bright) {
                        for k in 0..3 { channels[k].push(rgb[k]); }
                    }
                }
            }
            x += step;
        }
        y += step;
    }
    if channels[0].len() < 9 || channels[0].len() * 2 < total { return None; }
    for channel in &mut channels { channel.sort_unstable(); }
    Some(channels.map(|c| c[c.len() / 2]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn directional_road_observations_survive_reversal() {
        let t = [("surface", "asphalt"), ("oneway", "-1"), ("lanes", "2"), ("cycleway:left", "lane"), ("parking:right:orientation", "diagonal"), ("lane_markings", "no"), ("bridge", "yes"), ("layer", "2"), ("access", "private"), ("foot", "permissive")].into_iter().map(|(k, v)| (k.into(), v.into())).collect();
        let mut w = Way::new(vec![Vec2::new(1.0, 2.0), Vec2::new(3.0, 4.0)], 6.0);
        road_tags(&mut w, &t);
        reverse(&mut w);
        assert_eq!((w.surface, w.oneway, w.lanes, w.center_marking), (Some(StreetSurface::Asphalt), Some(true), Some(2), Some(false)));
        assert_eq!((w.cycle_lane_sides, w.parking_left), (Some(Sides::Right), Some(ParkingKind::Diagonal)));
        assert_eq!(w.points[0], Vec2::new(3.0, 4.0));
        assert_eq!((w.bridge, w.deck_elevation_m, w.foot_access), (true, None, Some(area::FootAccess::Permissive)));
    }

    #[test]
    fn observed_tree_dimensions_and_unknown_taxa_remain_distinct() {
        let t = [("height", "30 ft"), ("diameter_crown", "8"), ("species", "Acer rubrum"), ("leaf_cycle", "deciduous")].into_iter().map(|(k, v)| (k.into(), v.into())).collect();
        let tree = tree(&t, Vec2::new(0.0, 0.0));
        assert_eq!((tree.genus, tree.leaf_cycle, tree.crown_radius_m), (Some(TreeGenus::Acer), Some(LeafCycle::Deciduous), Some(4.0)));
        assert!((tree.height_m.unwrap() - 9.144).abs() < 0.001);
        assert_eq!(genus("Unknown tree"), None);
        assert_eq!(colour("#e8c"), Some([238, 136, 204]));
        assert_eq!(colour("#notrgb"), None);
    }

    #[test]
    fn feature_colour_excludes_empty_imagery_and_unresolvable_objects() {
        let mut image = crate::aerial::Aerial { w: 20, h: 20, size: 10.0, rgb: [70, 180, 220].repeat(400), nir: Vec::new(), date: String::new(), items: String::new() };
        let outline = [Vec2::new(2.0, 2.0), Vec2::new(8.0, 2.0), Vec2::new(8.0, 8.0), Vec2::new(2.0, 8.0)];
        assert_eq!(feature_colour(&image, &outline, (0.0, 0.0)), Some([70, 180, 220]));
        let tiny = outline.map(|p| Vec2::new(p.x * 0.1, p.y * 0.1));
        assert_eq!(feature_colour(&image, &tiny, (0.0, 0.0)), None);
        image.rgb.fill(0);
        assert_eq!(feature_colour(&image, &outline, (0.0, 0.0)), None);
    }
}
