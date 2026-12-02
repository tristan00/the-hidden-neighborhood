
use crate::osm::{assemble_rings, LatLon, Osm, Tags};
use area::{GroundKind, RoofMaterial};
use crate::scene::{Area, AreaKind, Building, BuildingKind, Fence, FenceMaterial, Scene, Prop, PropKind, RoofShape, Source, Vec2, WallKind, Way, YardKind, YardObject};

const EARTH_R: f64 = 6_371_008.8;

#[derive(Clone, Copy, Debug)]
pub struct Projection {
    lat0: f64,
    lon0: f64,
    pub size: f64,
    kx: f64,
    ky: f64,
}

impl Projection {
    pub fn with_size(lat0: f64, lon0: f64, size: f64) -> Projection {
        let ky = EARTH_R * std::f64::consts::PI / 180.0;
        Projection { lat0, lon0, size, kx: ky * lat0.to_radians().cos(), ky }
    }
    pub fn project(&self, (lat, lon): LatLon) -> (f64, f64) {
        let r = |v: f64| (v * 100.0).round() / 100.0;
        (r((lon - self.lon0) * self.kx + self.size / 2.0), r((lat - self.lat0) * self.ky + self.size / 2.0))
    }
    pub fn unproject(&self, x: f64, y: f64) -> LatLon {
        (self.lat0 + (y - self.size / 2.0) / self.ky, self.lon0 + (x - self.size / 2.0) / self.kx)
    }
    pub fn bbox(&self) -> (f64, f64, f64, f64) {
        let (dlat, dlon) = (self.size / 2.0 / self.ky, self.size / 2.0 / self.kx);
        (self.lat0 - dlat, self.lon0 - dlon, self.lat0 + dlat, self.lon0 + dlon)
    }
}

type Pt = (f64, f64);

pub(crate) fn tag<'a>(t: &'a Tags, k: &str) -> Option<&'a str> {
    t.get(k).map(String::as_str)
}
fn is(t: &Tags, k: &str, vals: &[&str]) -> bool {
    tag(t, k).is_some_and(|v| vals.contains(&v))
}

pub(crate) fn metres(v: &str) -> Option<f64> {
    let v = v.trim();
    let end = v.find(|c: char| !(c.is_ascii_digit() || c == '.')).unwrap_or(v.len());
    let n: f64 = v[..end].parse().ok()?;
    let rest = v[end..].trim();
    let n = if rest.starts_with('\'') || rest.starts_with("ft") { n * 0.3048 } else { n };
    (n.is_finite() && n > 0.0).then_some(n)
}


fn area_m2(p: &[Pt]) -> f64 {
    let mut s = 0.0;
    for i in 0..p.len() {
        let (a, b) = (p[i], p[(i + 1) % p.len()]);
        s += a.0 * b.1 - b.0 * a.1;
    }
    s.abs() / 2.0
}

pub(crate) fn clip_polygon_pub(poly: &[(f64, f64)], size: f64) -> Vec<(f64, f64)> {
    clip_polygon(poly, size)
}

fn clip_polygon(poly: &[Pt], size: f64) -> Vec<Pt> {
    type Inside = fn(Pt, f64) -> bool;
    type Cut = fn(Pt, Pt, f64) -> Pt;
    let edges: [(Inside, Cut, f64); 4] = [
        (|p, _| p.0 >= 0.0, |a, b, _| (0.0, a.1 + (b.1 - a.1) * (0.0 - a.0) / (b.0 - a.0)), 0.0),
        (|p, s| p.0 <= s, |a, b, s| (s, a.1 + (b.1 - a.1) * (s - a.0) / (b.0 - a.0)), size),
        (|p, _| p.1 >= 0.0, |a, b, _| (a.0 + (b.0 - a.0) * (0.0 - a.1) / (b.1 - a.1), 0.0), 0.0),
        (|p, s| p.1 <= s, |a, b, s| (a.0 + (b.0 - a.0) * (s - a.1) / (b.1 - a.1), s), size),
    ];
    let mut cur = poly.to_vec();
    for (inside, cut, s) in edges {
        if cur.is_empty() {
            break;
        }
        let mut out = Vec::new();
        for i in 0..cur.len() {
            let (a, b) = (cur[i], cur[(i + 1) % cur.len()]);
            match (inside(a, s), inside(b, s)) {
                (true, true) => out.push(b),
                (true, false) => out.push(cut(a, b, s)),
                (false, true) => {
                    out.push(cut(a, b, s));
                    out.push(b);
                }
                _ => {}
            }
        }
        cur = out;
    }
    cur.dedup();
    if cur.len() > 1 && cur.first() == cur.last() {
        cur.pop();
    }
    cur
}

pub(crate) fn clip_line(line: &[Pt], size: f64) -> Vec<Vec<Pt>> {
    let mut pieces: Vec<Vec<Pt>> = Vec::new();
    let mut cur: Vec<Pt> = Vec::new();
    for w in line.windows(2) {
        let (a, b) = (w[0], w[1]);
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let (mut t0, mut t1) = (0.0f64, 1.0f64);
        let mut ok = true;
        for (p, q) in [(-dx, a.0), (dx, size - a.0), (-dy, a.1), (dy, size - a.1)] {
            if p == 0.0 {
                if q < 0.0 {
                    ok = false;
                }
            } else {
                let r = q / p;
                if p < 0.0 {
                    t0 = t0.max(r);
                } else {
                    t1 = t1.min(r);
                }
            }
        }
        if !ok || t0 > t1 {
            if cur.len() >= 2 {
                pieces.push(std::mem::take(&mut cur));
            }
            cur.clear();
            continue;
        }
        let s = ((a.0 + dx * t0).clamp(0.0, size), (a.1 + dy * t0).clamp(0.0, size));
        let e = ((a.0 + dx * t1).clamp(0.0, size), (a.1 + dy * t1).clamp(0.0, size));
        if cur.last() != Some(&s) {
            if cur.len() >= 2 {
                pieces.push(std::mem::take(&mut cur));
            }
            cur.clear();
            cur.push(s);
        }
        if cur.last() != Some(&e) {
            cur.push(e);
        }
        if t1 < 1.0 {
            if cur.len() >= 2 {
                pieces.push(std::mem::take(&mut cur));
            }
            cur.clear();
        }
    }
    if cur.len() >= 2 {
        pieces.push(cur);
    }
    pieces
}

pub(crate) fn v2(p: Pt) -> Vec2 {
    Vec2::new(p.0 as f32, p.1 as f32)
}

fn point_in_poly(p: Pt, poly: &[Pt]) -> bool {
    let mut inside = false;
    let mut j = poly.len() - 1;
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[j]);
        if (a.1 > p.1) != (b.1 > p.1) && p.0 < (b.0 - a.0) * (p.1 - a.1) / (b.1 - a.1) + a.0 {
            inside = !inside;
        }
        j = i;
    }
    inside
}


fn kinds_from_land(m: &mut Scene, polys: &[(&Tags, Vec<Pt>)]) {
    let land = |keys: &[(&str, &[&str])]| -> Vec<&Vec<Pt>> { polys.iter().filter(|(t, _)| !t.contains_key("building") && keys.iter().any(|(k, v)| is(t, k, v))).map(|(_, r)| r).collect() };
    let plots = land(&[("landuse", &["allotments"])]);
    let other = land(&[
        ("landuse", &["industrial", "commercial", "retail", "railway", "forest", "farmland", "orchard", "vineyard", "cemetery", "recreation_ground"]),
        ("natural", &["wood", "scrub"]),
        ("leisure", &["park", "playground", "pitch", "sports_centre", "golf_course"]),
        ("amenity", &["school", "kindergarten", "college", "university", "hospital"]),
    ]);
    for b in &mut m.buildings {
        let c = area::geom::centroid(&b.footprint);
        let on = |rings: &[&Vec<Pt>]| rings.iter().any(|r| point_in_poly((c.x as f64, c.y as f64), r));
        let small = crate::scene::signed_area(&b.footprint).abs() < 60.0;
        if small && (b.untyped || matches!(b.kind, BuildingKind::Garage | BuildingKind::House)) && on(&plots) {
            b.retype(BuildingKind::Shed);
        } else if b.untyped && on(&other) {
            b.retype(if b.kind == BuildingKind::House { BuildingKind::Other } else { b.kind });
        }
    }
}

pub fn home_minimums(osm_home_areas: &[f64], region: &str) -> (f64, f64) {
    let mut v: Vec<f64> = osm_home_areas.iter().copied().filter(|a| (30.0..=400.0).contains(a)).collect();
    if v.len() >= 12 {
        v.sort_by(|a, b| a.total_cmp(b));
        let med = v[v.len() / 2];
        return ((0.4 * med).clamp(25.0, 60.0), (0.32 * med).clamp(18.0, 48.0));
    }
    if matches!(region, "na_east" | "na_west" | "") { (50.0, 40.0) } else { (35.0, 25.0) }
}

pub fn classify_building_with(t: &Tags, footprint_m2: f64, (min_home, min_tagged_home): (f64, f64)) -> BuildingKind {
    let b = tag(t, "building").unwrap_or("yes");
    let levels = tag(t, "building:levels").and_then(|v| v.parse::<f64>().ok());
    if is(t, "amenity", &["school", "kindergarten", "college", "university"])
        || is(t, "building", &["school", "kindergarten", "college", "university"])
    {
        return BuildingKind::School;
    }
    if is(t, "amenity", &["restaurant", "cafe", "fast_food", "pub", "bar", "food_court"])
        || b == "restaurant"
    {
        return BuildingKind::Restaurant;
    }
    if t.contains_key("shop") || is(t, "building", &["retail", "commercial", "supermarket", "kiosk", "shop"]) {
        return BuildingKind::Shop;
    }
    match b {
        "house" | "detached" | "bungalow" if footprint_m2 < min_tagged_home && levels.is_none_or(|l| l <= 1.0) => {
            if footprint_m2 >= 18.0 { BuildingKind::Garage } else { BuildingKind::Shed }
        }
        "house" | "detached" | "semidetached_house" | "bungalow" | "villa" => BuildingKind::House,
        "terrace" | "terraced_house" if footprint_m2 < 25.0 => BuildingKind::Shed,
        "terrace" | "terraced_house" => BuildingKind::Terrace,
        "residential" if footprint_m2 <= 220.0 && levels.is_none_or(|l| l <= 3.0) => BuildingKind::House,
        "apartments" | "flats" if footprint_m2 < 30.0 => BuildingKind::Other,
        "apartments" | "residential" | "dormitory" | "flats" => BuildingKind::Apartments,
        "greenhouse" => BuildingKind::Greenhouse,
        "shed" | "hut" | "cabin" | "garden_shed" | "service" | "barn" => BuildingKind::Shed,
        "garage" | "garages" | "carport" => BuildingKind::Garage,
        "yes" | "" if levels.is_some_and(|l| l >= 5.0) => BuildingKind::Apartments,
        "yes" if (min_home..=300.0).contains(&footprint_m2) && levels.is_none_or(|l| l <= 3.0)
            && !t.contains_key("amenity") && !t.contains_key("office") && !t.contains_key("tourism") =>
        {
            BuildingKind::House
        }
        "yes" if (18.0..min_home).contains(&footprint_m2) && levels.is_none_or(|l| l <= 1.0) && !t.contains_key("amenity") && !t.contains_key("shop") => {
            BuildingKind::Garage
        }
        "yes" if footprint_m2 < 18.0 && levels.is_none_or(|l| l <= 1.0) && !t.contains_key("amenity") && !t.contains_key("shop") => BuildingKind::Shed,
        _ => BuildingKind::Other,
    }
}

fn building_height(t: &Tags, kind: BuildingKind) -> f32 {
    if let Some(h) = tag(t, "height").and_then(metres) {
        return h.clamp(2.0, 300.0) as f32;
    }
    if let Some(l) = tag(t, "building:levels").and_then(|v| v.parse::<f64>().ok()).filter(|l| *l > 0.0) {
        return (l * 3.0 + 1.0).clamp(2.0, 300.0) as f32;
    }
    default_height(kind)
}

pub fn default_height(kind: BuildingKind) -> f32 {
    match kind {
        BuildingKind::House => 7.0,
        BuildingKind::Terrace => 9.0,
        BuildingKind::Apartments => 15.0,
        BuildingKind::Shop => 5.0,
        BuildingKind::Restaurant => 5.0,
        BuildingKind::School => 9.0,
        BuildingKind::Shed | BuildingKind::Greenhouse => 2.5,
        BuildingKind::Garage => 3.0,
        BuildingKind::Other => 6.0,
    }
}

pub fn osm_roof(t: &Tags, b: &mut Building) {
    b.roof.colour = tag(t, "roof:colour").or_else(|| tag(t, "roof:color")).and_then(crate::observations::colour);
    if let Some(l) = tag(t, "building:levels").and_then(|v| v.parse::<f64>().ok()).filter(|l| *l >= 1.0) {
        b.storeys = l.round().clamp(1.0, 60.0) as u8;
        b.observed_storeys = Some(l as f32);
    }
    match tag(t, "roof:material") {
        Some("metal" | "tin" | "zinc" | "copper" | "steel" | "metal_sheet" | "aluminium") => b.roof.material = Some(RoofMaterial::Metal),
        Some("roof_tiles" | "tile" | "clay" | "terracotta") => b.roof.material = Some(RoofMaterial::ClayTile),
        Some("slate") => b.roof.material = Some(RoofMaterial::Slate),
        Some("asphalt" | "asphalt_shingle" | "shingle") => b.roof.material = Some(RoofMaterial::Shingle),
        Some("tar_paper" | "bitumen" | "gravel" | "roofing_felt") => b.roof.material = Some(RoofMaterial::Bitumen),
        Some("wood" | "thatch") => b.roof.material = Some(RoofMaterial::Wood),
        Some("glass") => b.roof.material = Some(RoofMaterial::Glass),
        Some("grass" | "plants") => b.roof.material = Some(RoofMaterial::Green),
        Some("concrete" | "eternit" | "stone") => b.roof.material = Some(RoofMaterial::Other),
        _ => {}
    }
    let shape = match tag(t, "roof:shape") {
        Some("flat") => RoofShape::Flat,
        Some("gabled" | "saltbox") => RoofShape::Gabled,
        Some("gambrel") => RoofShape::Gambrel,
        Some("half-hipped" | "half_hipped" | "side_hipped") => RoofShape::HalfHip,
        Some("pyramidal") => RoofShape::Pyramid,
        Some("mansard") => RoofShape::Mansard,
        Some("hipped") => RoofShape::Hipped,
        Some("many" | "complex" | "dome" | "onion") => RoofShape::Complex,
        Some("skillion" | "lean_to") => RoofShape::Skillion,
        _ => return,
    };
    b.roof.shape = shape;
    b.roof.source = Source::Osm;
    let rise = tag(t, "roof:height").and_then(metres).or_else(|| tag(t, "roof:levels").and_then(|v| v.parse::<f64>().ok()).map(|l| l * 2.5));
    if let Some(r) = rise.filter(|r| *r > 0.2 && *r < 15.0) {
        b.roof.rise_m = r as f32;
        if tag(t, "height").and_then(metres).is_some() {
            b.height = (b.height - r as f32).max(2.0);
        }
    }
    if let Some(d) = tag(t, "roof:direction").and_then(|v| v.parse::<f64>().ok()) {
        let a = (90.0 - d).to_radians();
        b.roof.ridge_dir = Vec2::new(-(a.sin() as f32), a.cos() as f32);
    }
}

pub fn classify_barrier(t: &Tags) -> Option<(FenceMaterial, f32)> {
    let h = tag(t, "height").and_then(metres).map_or(0.0, |v| v.clamp(0.3, 6.0) as f32);
    let stone = is(t, "material", &["stone", "rock", "concrete"]) || is(t, "wall", &["dry_stone", "stone"]);
    let brick = is(t, "material", &["brick"]);
    Some(match tag(t, "barrier")? {
        "fence" => match tag(t, "fence_type").or_else(|| tag(t, "material")).unwrap_or("") {
            "chain_link" | "wire" | "mesh" | "electric" | "barbed_wire" => (FenceMaterial::ChainLink, h),
            "metal" | "railing" | "bars" | "metal_bars" | "pipe" => (FenceMaterial::Metal, h),
            "wood" | "board" | "panel" | "picket" | "split_rail" | "pole" => (FenceMaterial::Wood, h),
            "brick" => (FenceMaterial::Brick, h),
            "stone" => (FenceMaterial::Stone, h),
            _ => (FenceMaterial::Unknown, h),
        },
        "wall" if stone => (FenceMaterial::Stone, h),
        "wall" if brick => (FenceMaterial::Brick, h),
        "wall" => (FenceMaterial::Wall, h),
        "city_wall" => (FenceMaterial::Stone, h),
        "retaining_wall" => (FenceMaterial::Retaining, h),
        "jersey_barrier" => (FenceMaterial::Wall, h),
        "handrail" => (FenceMaterial::Metal, h),
        "hedge" => (FenceMaterial::Hedge, h),
        "guard_rail" => (FenceMaterial::GuardRail, h),
        _ => return None,
    })
}

fn is_pool(t: &Tags) -> bool {
    is(t, "leisure", &["swimming_pool"]) && !is(t, "indoor", &["yes"]) && !is(t, "location", &["indoor", "roof", "underground"]) && !t.contains_key("building")
}

fn along_line(line: &[Pt], step: f64) -> Vec<Pt> {
    let mut out = Vec::new();
    let mut next = step / 2.0;
    let mut walked = 0.0;
    for w in line.windows(2) {
        let l = ((w[1].0 - w[0].0).powi(2) + (w[1].1 - w[0].1).powi(2)).sqrt();
        while l > 0.0 && next <= walked + l {
            let t = (next - walked) / l;
            out.push((w[0].0 + (w[1].0 - w[0].0) * t, w[0].1 + (w[1].1 - w[0].1) * t));
            next += step;
        }
        walked += l;
    }
    out
}

enum Linear {
    Road(f64),
    ServiceRoad(f64),
    Driveway(f64),
    Alley(f64),
    Path(f64),
    Railway(f64),
}

fn classify_linear(t: &Tags) -> Option<Linear> {
    if is(t, "tunnel", &["yes", "culvert"]) && tag(t, "layer").is_none_or(|l| l.starts_with('-')) {
        return None;
    }
    if let Some(h) = tag(t, "highway") {
        if is(t, "area", &["yes"]) || is(t, "highway", &["proposed", "construction", "razed", "abandoned", "platform", "bus_stop", "services", "rest_area", "elevator", "corridor"]) {
            return None;
        }
        let w = tag(t, "width").and_then(metres);
        let lanes = tag(t, "lanes").and_then(|v| v.parse::<f64>().ok()).filter(|l| *l >= 1.0);
        let bike = if is(t, "cycleway", &["lane"]) || is(t, "cycleway:both", &["lane"]) { 3.0 } else if is(t, "cycleway:right", &["lane"]) || is(t, "cycleway:left", &["lane"]) { 1.5 } else { 0.0 };
        let divided = is(t, "dual_carriageway", &["yes"]) || lanes.is_some_and(|l| l >= 4.0);
        let road = |d: f64| Linear::Road(w.unwrap_or(lanes.map_or(d, |l| (l * 3.3 + bike + if divided { 2.0 } else { 0.0 }).max(d.min(3.0)))).clamp(2.5, 40.0));
        return Some(match h {
            "motorway" | "trunk" | "motorway_link" | "trunk_link" => road(12.0),
            "primary" | "primary_link" => road(10.0),
            "secondary" | "secondary_link" => road(9.0),
            "tertiary" | "tertiary_link" => road(8.0),
            "residential" | "unclassified" | "living_street" | "road" => road(6.5),
            "service" => match tag(t, "service") {
                Some("alley") => Linear::Alley(w.unwrap_or(3.5).clamp(1.5, 8.0)),
                Some("driveway") => Linear::Driveway(w.unwrap_or(3.0).clamp(1.5, 8.0)),
                _ => match road(4.5) {
                    Linear::Road(wd) => Linear::ServiceRoad(wd),
                    other => other,
                },
            },
            "pedestrian" | "footway" | "path" | "steps" | "cycleway" | "bridleway" | "track" => {
                let d = match (h, tag(t, "footway")) {
                    ("cycleway", _) => 2.0,
                    ("track", _) => 2.5,
                    (_, Some("crossing")) => 2.5,
                    (_, Some("sidewalk")) => 1.5,
                    ("pedestrian", _) => 4.0,
                    _ => 1.5,
                };
                Linear::Path(w.unwrap_or(d).clamp(0.8, 10.0))
            }
            _ => return None,
        });
    }
    if is(t, "railway", &["rail", "light_rail", "tram", "subway", "narrow_gauge", "funicular", "monorail"]) {
        return Some(Linear::Railway(3.0));
    }
    None
}

pub(crate) fn classify_ground(t: &Tags) -> Option<GroundKind> {
    use GroundKind::*;
    if is(t, "natural", &["water"]) || t.contains_key("water") || is(t, "waterway", &["riverbank", "dock"]) || is(t, "landuse", &["reservoir", "basin"]) {
        return Some(Water);
    }
    if is(t, "natural", &["wetland"]) {
        return Some(Wetland);
    }
    if let Some(v) = tag(t, "area:highway") {
        return Some(match v {
            "footway" | "pedestrian" | "sidewalk" | "path" => Footway,
            "cycleway" => Cycleway,
            "steps" => return None,
            _ => Carriageway,
        });
    }
    if is(t, "area", &["yes"]) && t.contains_key("highway") {
        return Some(if is(t, "highway", &["pedestrian", "footway", "path", "living_street"]) { Footway } else { Paved });
    }
    if is(t, "highway", &["platform"]) || is(t, "railway", &["platform"]) || is(t, "public_transport", &["platform"]) {
        return Some(Platform);
    }
    if is(t, "leisure", &["garden"]) && (is(t, "access", &["private"]) || is(t, "garden:type", &["residential"])) {
        return Some(Garden);
    }
    if is(t, "barrier", &["hedge"]) && is(t, "area", &["yes"]) || is(t, "natural", &["scrub", "shrubbery"]) {
        return Some(Shrubs);
    }
    if is(t, "landuse", &["forest"]) || is(t, "natural", &["wood"]) {
        return Some(Wood);
    }
    if is(t, "amenity", &["parking_space"]) || is(t, "parking", &["street_side", "lane", "on_kerb", "half_on_kerb"]) && is(t, "amenity", &["parking"]) {
        return Some(ParkingBay);
    }
    if is(t, "amenity", &["parking"]) && !is(t, "parking", &["underground", "multi-storey", "rooftop"]) {
        return Some(CarPark);
    }
    if is(t, "leisure", &["pitch", "track"]) {
        return Some(Pitch);
    }
    if is(t, "leisure", &["playground"]) {
        return Some(Playground);
    }
    if is(t, "leisure", &["park", "garden", "common", "recreation_ground", "dog_park", "nature_reserve"])
        || is(t, "landuse", &["recreation_ground", "village_green", "cemetery", "allotments"])
    {
        return Some(Park);
    }
    if is(t, "landuse", &["grass", "meadow"]) || is(t, "natural", &["grassland", "heath"]) {
        return Some(Grass);
    }
    if is(t, "landuse", &["flowerbed"]) {
        return Some(Planting);
    }
    if is(t, "natural", &["sand", "beach", "bare_rock", "scree", "shingle"]) || is(t, "landuse", &["brownfield", "construction"]) {
        return Some(Bare);
    }
    is(t, "landuse", &["orchard", "vineyard", "farmland", "plant_nursery", "greenhouse_horticulture"]).then_some(Field)
}

fn area_kind(g: GroundKind) -> Option<AreaKind> {
    Some(match g {
        GroundKind::Water => AreaKind::Water,
        GroundKind::Field | GroundKind::Wetland => AreaKind::Field,
        GroundKind::Wood | GroundKind::Shrubs => AreaKind::Wood,
        GroundKind::Garden | GroundKind::Planting => AreaKind::Yard,
        GroundKind::Park | GroundKind::Grass | GroundKind::Pitch | GroundKind::Playground => AreaKind::Park,
        GroundKind::Bare => return None,
        _ => AreaKind::Paved,
    })
}

fn street_class(t: &Tags) -> Option<area::StreetClass> {
    use area::StreetClass::*;
    let footway = match tag(t, "footway").or_else(|| tag(t, "path")) {
        Some("sidewalk") => Some(Sidewalk),
        Some("crossing") => Some(Crossing),
        _ => None,
    };
    Some(match tag(t, "highway") {
        Some("motorway" | "motorway_link" | "trunk" | "trunk_link") => Motorway,
        Some("primary" | "primary_link" | "secondary" | "secondary_link") => Arterial,
        Some("tertiary" | "tertiary_link") => Collector,
        Some("residential" | "unclassified") => Residential,
        Some("living_street") => LivingStreet,
        Some("service") if is(t, "service", &["parking_aisle"]) => ParkingAisle,
        Some("pedestrian") => Pedestrian,
        Some("footway" | "path" | "steps") => footway.unwrap_or(Footway),
        Some("cycleway") => footway.filter(|f| *f == Crossing).unwrap_or(Cycleway),
        Some("track") => Track,
        Some("bridleway") => Bridleway,
        Some(_) => return None,
        None => match tag(t, "railway")? {
            "tram" => Tram,
            _ => Railway,
        },
    })
}

fn waterway_width(t: &Tags) -> Option<f64> {
    if is(t, "tunnel", &["yes", "culvert"]) || is(t, "waterway", &["riverbank", "dock"]) {
        return None;
    }
    let d = match tag(t, "waterway")? {
        "river" => 12.0,
        "canal" => 8.0,
        "stream" => 2.5,
        "ditch" | "drain" => 1.5,
        _ => return None,
    };
    Some(tag(t, "width").and_then(metres).unwrap_or(d).clamp(1.0, 60.0))
}

fn buffer_line(line: &[Pt], width: f64) -> Vec<Vec<Pt>> {
    let h = width / 2.0;
    line.windows(2)
        .filter_map(|w| {
            let (dx, dy) = (w[1].0 - w[0].0, w[1].1 - w[0].1);
            let l = (dx * dx + dy * dy).sqrt();
            if l < 1e-6 {
                return None;
            }
            let (nx, ny) = (-dy / l * h, dx / l * h);
            Some(vec![
                (w[0].0 + nx, w[0].1 + ny),
                (w[1].0 + nx, w[1].1 + ny),
                (w[1].0 - nx, w[1].1 - ny),
                (w[0].0 - nx, w[0].1 - ny),
            ])
        })
        .collect()
}


pub fn clay_tile_country(lat: f64, lon: f64) -> bool {
    let california = (32.5..42.0).contains(&lat) && (-124.5..-114.1).contains(&lon);
    let southwest = (31.3..37.3).contains(&lat) && (-115.0..-103.0).contains(&lon);
    let texas = ((25.8..29.9).contains(&lat) && (-100.5..-96.5).contains(&lon)) || ((31.3..32.2).contains(&lat) && (-106.7..-104.0).contains(&lon));
    let florida = (24.4..31.0).contains(&lat) && (-87.7..-79.8).contains(&lon);
    california || southwest || texas || florida
}

pub fn tile_roofs_common(lat: f64, lon: f64) -> bool {
    let europe = (35.0..61.0).contains(&lat) && (-11.0..25.0).contains(&lon);
    let australia = (-45.0..-10.0).contains(&lat) && (110.0..155.0).contains(&lon);
    clay_tile_country(lat, lon) || europe || australia
}

fn year(v: &str) -> Option<u16> {
    let digits: String = v.trim_start_matches(|c: char| !c.is_ascii_digit()).chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok().filter(|y| (1000..=2100).contains(y))
}

fn purpose(t: &Tags) -> Option<String> {
    let building = tag(t, "building").filter(|v| !matches!(*v, "yes" | "house" | "detached" | "semidetached_house" | "terrace" | "apartments" | "residential" | "garage" | "garages" | "shed" | "bungalow" | "roof"));
    ["amenity", "tourism", "leisure", "office", "healthcare", "emergency", "religion"].iter().find_map(|k| tag(t, k)).or(building).filter(|v| *v != "yes").map(str::to_string)
}

pub fn tagged_wall(t: &Tags) -> Option<WallKind> {
    let tagged = tag(t, "building:material").or_else(|| tag(t, "building:facade:material")).unwrap_or("");
    Some(match tagged {
        "brick" | "masonry" | "clay" => WallKind::Brick,
        "stone" | "sandstone" | "limestone" | "granite" => WallKind::Stone,
        "concrete" | "cement_block" | "reinforced_concrete" => WallKind::Concrete,
        "glass" | "mirror" => WallKind::Glass,
        "metal" | "steel" | "aluminium" => WallKind::Metal,
        "wood" | "timber_framing" | "vinyl" | "wood_siding" | "plastic" | "log" => WallKind::Wood,
        "plaster" | "stucco" | "render" | "rendered" | "adobe" => WallKind::Plaster,
        _ => return None,
    })
}

pub fn shares_wall(a: &[Vec2], b: &[Vec2], samples: usize) -> bool {
    let mut n = 0;
    for i in 0..a.len() {
        let (p, q) = (a[i], a[(i + 1) % a.len()]);
        let len = (q.x - p.x).hypot(q.y - p.y);
        let k = (len / 0.5).ceil().max(1.0) as usize;
        for j in 0..k {
            let t = j as f32 / k as f32;
            let s = Vec2::new(p.x + (q.x - p.x) * t, p.y + (q.y - p.y) * t);
            if crate::scene::dist_to_boundary(b, s) < 0.3 {
                n += 1;
                if n >= samples {
                    return true;
                }
            }
        }
    }
    false
}

pub fn mark_terraces(m: &mut Scene) {
    {
        let homes: Vec<usize> = (0..m.buildings.len()).filter(|&i| matches!(m.buildings[i].kind, BuildingKind::House | BuildingKind::Terrace)).collect();
        let area = |i: usize| crate::scene::signed_area(&m.buildings[i].footprint).abs();
        let mut ext: Vec<(usize, usize)> = Vec::new();
        for &i in &homes {
            let (lo, hi) = crate::scene::bbox(&m.buildings[i].footprint);
            let host = homes.iter().copied().filter(|&j| j != i && area(j) * 0.6 >= area(i)).find(|&j| {
                let (l2, h2) = crate::scene::bbox(&m.buildings[j].footprint);
                !(l2.x > hi.x + 0.5 || h2.x < lo.x - 0.5 || l2.y > hi.y + 0.5 || h2.y < lo.y - 0.5) && shares_wall(&m.buildings[i].footprint, &m.buildings[j].footprint, 4)
            });
            if let Some(j) = host {
                ext.push((i, j));
            }
        }
        for (i, j) in ext {
            m.buildings[i].kind = BuildingKind::Other;
            m.buildings[i].wall = m.buildings[j].wall;
        }
    }
    let homes: Vec<usize> = (0..m.buildings.len()).filter(|&i| matches!(m.buildings[i].kind, BuildingKind::House | BuildingKind::Terrace)).collect();
    let neighbours: Vec<usize> = (0..m.buildings.len())
        .filter(|&i| !matches!(m.buildings[i].kind, BuildingKind::Shed | BuildingKind::Garage) && crate::scene::signed_area(&m.buildings[i].footprint).abs() >= 30.0)
        .collect();
    let boxes: Vec<(Vec2, Vec2)> = neighbours.iter().map(|&i| crate::scene::bbox(&m.buildings[i].footprint)).collect();
    let touching = |a: &[Vec2], b: &[Vec2]| shares_wall(a, b, 6);
    let mut terrace = Vec::new();
    for &i in &homes {
        let (lo, hi) = crate::scene::bbox(&m.buildings[i].footprint);
        let mut sides = 0;
        for (bi, &j) in neighbours.iter().enumerate() {
            if i == j {
                continue;
            }
            let (l2, h2) = boxes[bi];
            if l2.x > hi.x + 0.5 || h2.x < lo.x - 0.5 || l2.y > hi.y + 0.5 || h2.y < lo.y - 0.5 {
                continue;
            }
            if touching(&m.buildings[i].footprint, &m.buildings[j].footprint) {
                sides += 1;
            }
        }
        if sides >= 2 {
            terrace.push(i);
        }
    }
    for i in terrace {
        m.buildings[i].kind = BuildingKind::Terrace;
    }
}

pub fn build_scene(osm: &Osm, proj: &Projection, region: &str, attribution: &str) -> Scene {
    let mut m = Scene { width: proj.size as f32, height: proj.size as f32, region: region.to_string(), attribution: attribution.to_string(), ..Default::default() };
    let pj = |g: &[LatLon]| -> Vec<Pt> {
        let mut v: Vec<Pt> = g.iter().map(|&p| proj.project(p)).collect();
        v.dedup();
        v
    };

    let mut polys: Vec<(&Tags, Vec<Pt>)> = Vec::new();
    let mut holes: Vec<Vec<Vec<Pt>>> = Vec::new();
    for w in &osm.ways {
        if w.geom.len() >= 4 && w.geom.first() == w.geom.last() {
            let mut r = pj(&w.geom);
            if r.len() > 1 && r.first() == r.last() {
                r.pop();
            }
            if r.len() >= 3 {
                polys.push((&w.tags, r));
                holes.push(Vec::new());
            }
        }
    }
    for r in &osm.relations {
        if is(&r.tags, "type", &["multipolygon"]) || r.tags.contains_key("building") {
            let inner: Vec<Vec<Pt>> = assemble_rings(&r.inners).iter().map(|g| pj(g)).filter(|g| g.len() >= 3).collect();
            for ring in assemble_rings(&r.outers) {
                let ring = pj(&ring);
                if ring.len() >= 3 {
                    holes.push(inner.iter().filter(|g| point_in_poly(g[0], &ring) || point_in_poly(g[g.len() / 2], &ring)).cloned().collect());
                    polys.push((&r.tags, ring));
                }
            }
        }
    }

    let home_areas: Vec<f64> = polys
        .iter()
        .filter(|(t, _)| is(t, "building", &["house", "detached", "semidetached_house", "terrace", "terraced_house", "bungalow", "villa"]))
        .map(|(_, r)| area_m2(&clip_polygon(r, proj.size)))
        .collect();
    let minimums = home_minimums(&home_areas, region);
    for ((t, ring), holes) in polys.iter().zip(&holes) {
        let holes: Vec<Vec<Vec2>> = holes.iter().filter_map(|h| crate::found::clip_ring(h, proj.size)).collect();
        let (is_building, ground) = (
            t.contains_key("building") && !is(t, "building", &["no"]) && !is(t, "location", &["underground"]),
            classify_ground(t),
        );
        if is_building {
            let clipped = clip_polygon(ring, proj.size);
            if clipped.len() < 3 || area_m2(&clipped) < 4.0 {
                continue;
            }
            let kind = classify_building_with(t, area_m2(&clipped), minimums);
            let kind = if kind == BuildingKind::House && is(t, "house", &["terraced", "terrace", "semi-detached", "semi", "end_of_terrace"]) { BuildingKind::Terrace } else { kind };
            let mut b = Building::new(kind, clipped.iter().map(|&p| v2(p)).collect(), building_height(t, kind));
            let storeys = tag(t, "building:levels").and_then(|v| v.parse::<f64>().ok());
            b.untyped = is(t, "building", &["yes"]) && storeys.is_none_or(|l| l <= 3.0) && ["amenity", "shop", "office", "tourism"].iter().all(|k| !t.contains_key(*k));
            if area_m2(&clipped) < 20.0 && tag(t, "height").is_none() && tag(t, "building:levels").is_none() {
                b.height = b.height.min(3.0);
            }
            b.source = match tag(t, "source").filter(|s| s.starts_with("Overture (")) {
                Some(s) if ["Microsoft", "Google", "FEMA"].iter().any(|m| s.contains(m)) => Source::Aerial,
                Some(s) if !s.contains("OpenStreetMap") => Source::Parcels,
                _ => Source::Osm,
            };
            b.wall = tagged_wall(t);
            b.holes = holes;
            b.year_built = tag(t, "start_date").or_else(|| tag(t, "construction_date")).and_then(year);
            b.purpose = purpose(t);
            b.wall_colour = tag(t, "building:colour").or_else(|| tag(t, "building:color")).and_then(crate::observations::colour);
            if kind == BuildingKind::Greenhouse {
                b.wall = Some(WallKind::Glass);
            }
            osm_roof(t, &mut b);
            b.observed_ridge_m = tag(t, "height").and_then(metres).map(|h| h as f32);
            b.height_measured = b.observed_ridge_m.is_some_and(|top| b.roof.shape == RoofShape::Flat || tag(t, "roof:height").and_then(metres).is_some_and(|rise| rise > 0.2 && rise < top as f64));
            m.buildings.push(b);
        } else if is_pool(t) {
            let clipped = clip_polygon(ring, proj.size);
            let a = area_m2(&clipped);
            if clipped.len() >= 3 && a >= 2.0 {
                let poly: Vec<Vec2> = clipped.iter().map(|&p| v2(p)).collect();
                m.areas.push(Area::new(AreaKind::Water, poly.clone()));
                if a <= 400.0 {
                    let kind = if a < 7.5 { YardKind::HotTub } else { YardKind::Pool };
                    m.yard_objects.push(YardObject { kind, outline: poly, height_m: kind.default_height_m(), source: Source::Osm, colour: None, surface: tag(t, "surface").and_then(crate::observations::surface) });
                }
            }
        } else if let Some(kind) = ground {
            let clipped = clip_polygon(ring, proj.size);
            if clipped.len() >= 3 && area_m2(&clipped) >= 4.0 {
                let kind = if kind == GroundKind::ParkingBay && is(t, "amenity", &["parking_space"]) && area_m2(&clipped) > 60.0 { GroundKind::CarPark } else { kind };
                let mut g = area::Ground::new(kind, clipped.iter().map(|&p| v2(p)).collect());
                crate::found::describe_ground(&mut g, t);
                g.holes = holes;
                match area_kind(kind) {
                    Some(k) => m.areas.push(Area { kind: k, polygon: g.outline.clone(), ground: Some(Box::new(g)) }),
                    None => m.bare.push(g),
                }
            }
        }
    }

    let mut street_walk: std::collections::BTreeMap<(String, String), Option<String>> = std::collections::BTreeMap::new();
    for w in osm.ways.iter() {
        let (Some(name), Some(h), Some(sw)) = (tag(&w.tags, "name"), tag(&w.tags, "highway"), tag(&w.tags, "sidewalk")) else { continue };
        let e = street_walk.entry((name.to_string(), h.to_string())).or_insert_with(|| Some(sw.to_string()));
        if e.as_deref() != Some(sw) {
            *e = None;
        }
    }
    for w in &osm.ways {
        let line = pj(&w.geom);
        if line.len() < 2 {
            continue;
        }
        if let Some(width) = waterway_width(&w.tags) {
            let pts: Vec<Vec2> = line.iter().map(|&p| v2(p)).collect();
            let clear = m.buildings.iter().flat_map(|b| b.footprint.iter()).map(|p| area::geom::dist_to_line(*p, &pts) as f64).fold(f64::MAX, f64::min);
            let width = if tag(&w.tags, "width").is_none() { width.min((2.0 * (clear - 3.0)).max(2.5)) } else { width };
            let quads: Vec<Vec<Vec2>> = buffer_line(&line, width).iter().map(|q| clip_polygon(q, proj.size)).filter(|c| c.len() >= 3).map(|c| c.iter().map(|&p| v2(p)).collect()).collect();
            m.areas.extend(quads.iter().map(|q| Area::new(AreaKind::Water, q.clone())));
            let lines = clip_line(&line, proj.size).iter().map(|p| p.iter().map(|&p| v2(p)).collect()).collect();
            m.watercourses.push(crate::scene::Watercourse { lines, width: width as f32, quads });
            continue;
        }
        if let Some((material, height)) = classify_barrier(&w.tags).filter(|_| !is(&w.tags, "area", &["yes"])) {
            for p in clip_line(&line, proj.size) {
                let mut fence = Fence::of(p.iter().map(|&q| v2(q)).collect(), height, material);
                fence.form = crate::observations::barrier_form(&w.tags);
                fence.colour = tag(&w.tags, "colour").or_else(|| tag(&w.tags, "color")).and_then(crate::observations::colour);
                m.fences.push(fence);
            }
            continue;
        }
        if is(&w.tags, "natural", &["tree_row"]) {
            for p in clip_line(&line, proj.size) {
                for q in along_line(&p, 6.0) {
                    m.props.push(Prop { kind: PropKind::Tree, pos: v2(q) });
                }
            }
            continue;
        }
        let Some(lin) = classify_linear(&w.tags) else { continue };
        let pieces = clip_line(&line, proj.size);
        if let Linear::Driveway(wd) = lin {
            for p in &pieces {
                for s in p.windows(2) {
                    let (a, b) = (v2(s[0]), v2(s[1]));
                    let l = (b.x - a.x).hypot(b.y - a.y);
                    if l < 0.5 {
                        continue;
                    }
                    let h = wd as f32 * 0.5;
                    let n = Vec2::new(-(b.y - a.y) / l * h, (b.x - a.x) / l * h);
                    let poly = vec![Vec2::new(a.x + n.x, a.y + n.y), Vec2::new(b.x + n.x, b.y + n.y), Vec2::new(b.x - n.x, b.y - n.y), Vec2::new(a.x - n.x, a.y - n.y)];
                    if poly.iter().all(|q| q.x >= 0.0 && q.y >= 0.0 && q.x <= proj.size as f32 && q.y <= proj.size as f32) {
                        m.yard_objects.push(YardObject { kind: YardKind::Driveway, outline: poly, height_m: YardKind::Driveway.default_height_m(), source: Source::Osm, colour: None, surface: tag(&w.tags, "surface").and_then(crate::observations::surface) });
                    }
                }
            }
            continue;
        }
        let (target, width) = match lin {
            Linear::Road(wd) | Linear::ServiceRoad(wd) => (&mut m.roads, wd),
            Linear::Alley(wd) => (&mut m.alleys, wd),
            Linear::Driveway(_) => unreachable!(),
            Linear::Path(wd) => (&mut m.paths, wd),
            Linear::Railway(wd) => (&mut m.railways, wd),
        };
        let service = matches!(lin, Linear::ServiceRoad(_));
        let t = &w.tags;
        let unlit = is(t, "lit", &["no", "disused"]);
        let unpaved = is(t, "highway", &["track"])
            || is(t, "surface", &["unpaved", "gravel", "fine_gravel", "dirt", "ground", "grass", "earth", "compacted", "sand", "mud", "pebblestone", "woodchips", "grass_paver"])
            || is(t, "tracktype", &["grade2", "grade3", "grade4", "grade5"]);
        let side = |k: &str| tag(t, k).map(|v| !matches!(v, "no" | "none" | "separate"));
        let street_tag = match (tag(t, "name"), tag(t, "highway")) {
            (Some(n), Some(h)) => street_walk.get(&(n.to_string(), h.to_string())).cloned().flatten(),
            _ => None,
        };
        let sw_raw = tag(t, "sidewalk").or(street_tag.as_deref());
        let sw_separate = sw_raw == Some("separate") || tag(t, "sidewalk:both") == Some("separate") || (tag(t, "sidewalk:left") == Some("separate") && tag(t, "sidewalk:right") == Some("separate"));
        let sides = match (sw_raw, side("sidewalk:left").or(side("sidewalk:both")), side("sidewalk:right").or(side("sidewalk:both"))) {
            (Some("no" | "none" | "separate"), _, _) => Some((false, false)),
            (Some("left"), _, _) => Some((true, false)),
            (Some("right"), _, _) => Some((false, true)),
            (Some("both" | "yes"), _, _) => Some((true, true)),
            (_, l, r) if l.is_some() || r.is_some() => Some((l.unwrap_or(false), r.unwrap_or(false))),
            _ => None,
        };
        for p in pieces {
            let mut way = Way::new(p.iter().map(|&q| v2(q)).collect(), width as f32);
            crate::observations::road_tags(&mut way, t);
            way.service = service;
            way.unlit = unlit;
            way.lit = is(t, "lit", &["yes", "24/7", "automatic", "limited", "interval", "sunset-sunrise"]);
            way.name = tag(t, "name").filter(|n| !n.trim().is_empty()).map(str::to_string);
            way.unpaved = unpaved;
            way.class = street_class(t);
            way.steps = is(t, "highway", &["steps"]);
            way.handrail = tag(t, "handrail").map(|v| v != "no");
            if matches!(lin, Linear::Alley(_)) {
                way.walk_m = 0.0;
            }
            match sides {
                Some((false, false)) if sw_separate => {
                    way.set_sidewalk(crate::authority::SourceKind::Osm, crate::authority::SidewalkClaim::SeparatePaths);
                }
                Some((false, false)) => {
                    way.set_sidewalk(crate::authority::SourceKind::Osm, crate::authority::SidewalkClaim::Absent);
                }
                Some((l, r)) => {
                    let s = match (l, r) {
                        (true, false) => crate::scene::WalkSides::Left,
                        (false, true) => crate::scene::WalkSides::Right,
                        _ => crate::scene::WalkSides::Both,
                    };
                    way.set_sidewalk(crate::authority::SourceKind::Osm, crate::authority::SidewalkClaim::Present { walk_m: None, verge_m: None, sides: s });
                }
                None if service || unpaved => way.walk_m = 0.0,
                None => {}
            }
            if tag(t, "oneway") == Some("-1") {
                crate::observations::reverse(&mut way);
            }
            target.push(way);
        }
    }

    for n in &osm.nodes {
        if is(&n.tags, "natural", &["tree"]) {
            let p = proj.project(n.pos);
            if (0.0..=proj.size).contains(&p.0) && (0.0..=proj.size).contains(&p.1) {
                m.props.push(Prop { kind: PropKind::Tree, pos: v2(p) });
                m.observed_trees.push(crate::observations::tree(&n.tags, v2(p)));
            }
        }
    }

    kinds_from_land(&mut m, &polys);
    let bridges: Vec<Way> = m.roads.iter().filter(|w| w.bridge).cloned().collect();
    m.buildings.retain(|b| !b.untyped || !bridges.iter().any(|w| crate::scene::dist_to_way(area::geom::centroid(&b.footprint), w) < w.width * 0.5));
    mark_terraces(&mut m);
    m
}
