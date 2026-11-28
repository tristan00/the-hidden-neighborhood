
use crate::osm::{assemble_rings, LatLon, Osm, Tags};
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

fn clip_line(line: &[Pt], size: f64) -> Vec<Vec<Pt>> {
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

fn v2(p: Pt) -> Vec2 {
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


fn guessed_homes_on_other_land(m: &mut Scene, guessed: &[bool], polys: &[(&Tags, Vec<Pt>)]) -> usize {
    let centre = |f: &[Vec2]| Vec2::new(f.iter().map(|p| p.x).sum::<f32>() / f.len() as f32, f.iter().map(|p| p.y).sum::<f32>() / f.len() as f32);
    let other_land: Vec<&Vec<Pt>> = polys
        .iter()
        .filter(|(t, _)| {
            !t.contains_key("building")
                && (is(t, "landuse", &["industrial", "commercial", "retail", "railway", "forest", "farmland", "orchard", "vineyard"]) || is(t, "natural", &["wood", "scrub"]))
        })
        .map(|(_, r)| r)
        .collect();
    let homeish: Vec<Vec2> = m
        .buildings
        .iter()
        .filter(|b| matches!(b.kind, BuildingKind::House | BuildingKind::Terrace | BuildingKind::Apartments) && crate::scene::signed_area(&b.footprint).abs() >= 35.0)
        .map(|b| centre(&b.footprint))
        .collect();
    let mut n = 0;
    for (i, b) in m.buildings.iter_mut().enumerate() {
        if !guessed.get(i).copied().unwrap_or(false) || b.kind != BuildingKind::House {
            continue;
        }
        let c = centre(&b.footprint);
        let cp = (c.x as f64, c.y as f64);
        let on_other = other_land.iter().any(|r| point_in_poly(cp, r));
        let area = crate::scene::signed_area(&b.footprint).abs();
        let lone = area < 80.0 && !homeish.iter().any(|h| (h.x - c.x).hypot(h.y - c.y) > 0.5 && (h.x - c.x).hypot(h.y - c.y) < 80.0);
        if on_other || lone {
            b.kind = BuildingKind::Other;
            n += 1;
        }
    }
    n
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

pub fn classify_building_with(t: &Tags, footprint_m2: f64, (min_home, min_tagged_home): (f64, f64)) -> (BuildingKind, bool) {
    let b = tag(t, "building").unwrap_or("yes");
    let levels = tag(t, "building:levels").and_then(|v| v.parse::<f64>().ok());
    if is(t, "amenity", &["school", "kindergarten", "college", "university"])
        || is(t, "building", &["school", "kindergarten", "college", "university"])
    {
        return (BuildingKind::School, false);
    }
    if is(t, "amenity", &["restaurant", "cafe", "fast_food", "pub", "bar", "food_court"])
        || b == "restaurant"
    {
        return (BuildingKind::Restaurant, false);
    }
    if t.contains_key("shop") || is(t, "building", &["retail", "commercial", "supermarket", "kiosk", "shop"]) {
        return (BuildingKind::Shop, false);
    }
    match b {
        "house" | "detached" | "bungalow" if footprint_m2 < min_tagged_home && levels.is_none_or(|l| l <= 1.0) => {
            if footprint_m2 >= 18.0 { (BuildingKind::Garage, true) } else { (BuildingKind::Shed, true) }
        }
        "house" | "detached" | "semidetached_house" | "bungalow" | "villa" => (BuildingKind::House, false),
        "terrace" | "terraced_house" if footprint_m2 < 25.0 => (BuildingKind::Shed, true),
        "terrace" | "terraced_house" => (BuildingKind::Terrace, false),
        "residential" if footprint_m2 <= 220.0 && levels.is_none_or(|l| l <= 3.0) => (BuildingKind::House, true),
        "apartments" | "flats" if footprint_m2 < 30.0 => (BuildingKind::Other, true),
        "apartments" | "residential" | "dormitory" | "flats" => (BuildingKind::Apartments, false),
        "greenhouse" => (BuildingKind::Greenhouse, false),
        "shed" | "hut" | "cabin" | "garden_shed" | "service" | "barn" => (BuildingKind::Shed, false),
        "garage" | "garages" | "carport" => (BuildingKind::Garage, false),
        "yes" | "" if levels.is_some_and(|l| l >= 5.0) => (BuildingKind::Apartments, false),
        "yes" if (min_home..=300.0).contains(&footprint_m2) && levels.is_none_or(|l| l <= 3.0)
            && !t.contains_key("amenity") && !t.contains_key("office") && !t.contains_key("tourism") =>
        {
            (BuildingKind::House, true)
        }
        "yes" if (18.0..min_home).contains(&footprint_m2) && levels.is_none_or(|l| l <= 1.0) && !t.contains_key("amenity") && !t.contains_key("shop") => {
            (BuildingKind::Garage, true)
        }
        "yes" if footprint_m2 < 18.0 && levels.is_none_or(|l| l <= 1.0) && !t.contains_key("amenity") && !t.contains_key("shop") => (BuildingKind::Shed, true),
        _ => (BuildingKind::Other, false),
    }
}

fn building_height(t: &Tags, kind: BuildingKind) -> f32 {
    if let Some(h) = tag(t, "height").and_then(metres) {
        return h.clamp(2.0, 300.0) as f32;
    }
    if let Some(l) = tag(t, "building:levels").and_then(|v| v.parse::<f64>().ok()).filter(|l| *l > 0.0) {
        return (l * 3.0 + 1.0).clamp(2.0, 300.0) as f32;
    }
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
        Some("metal" | "tin" | "zinc" | "copper" | "steel" | "metal_sheet" | "aluminium") => {
            b.roof.metal = true;
            b.roof.clay_tile = false;
            b.roof.seen = true;
        }
        Some("roof_tiles" | "tile" | "clay" | "terracotta") => {
            b.roof.clay_tile = true;
            b.roof.seen = true;
        }
        Some("slate" | "asphalt" | "asphalt_shingle" | "tar_paper" | "concrete" | "glass" | "grass" | "plants" | "eternit") => {
            b.roof.clay_tile = false;
            b.roof.seen = true;
        }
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
        "city_wall" | "retaining_wall" => (FenceMaterial::Stone, h),
        "hedge" => (FenceMaterial::Hedge, h),
        "guard_rail" => (FenceMaterial::Metal, h),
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
    if is(t, "tunnel", &["yes", "building_passage", "culvert"]) && tag(t, "layer").is_none_or(|l| l.starts_with('-')) {
        return None;
    }
    if let Some(h) = tag(t, "highway") {
        if is(t, "area", &["yes"]) || is(t, "highway", &["proposed", "construction", "platform", "bus_stop", "services", "rest_area", "elevator", "corridor"]) {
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
                Some("parking_aisle") | Some("drive-through") | Some("emergency_access") => return None,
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

fn classify_area(t: &Tags) -> Option<AreaKind> {
    if is(t, "natural", &["water"]) || t.contains_key("water") || is(t, "waterway", &["riverbank", "dock"])
        || is(t, "landuse", &["reservoir", "basin"])
    {
        return Some(AreaKind::Water);
    }
    if is(t, "leisure", &["garden"]) && (is(t, "access", &["private"]) || is(t, "garden:type", &["residential"])) {
        return Some(AreaKind::Yard);
    }
    if is(t, "landuse", &["forest"]) || is(t, "natural", &["wood", "scrub"]) {
        return Some(AreaKind::Wood);
    }
    if is(t, "amenity", &["parking"]) && !is(t, "parking", &["underground", "multi-storey", "rooftop"]) {
        return Some(AreaKind::Paved);
    }
    if is(t, "leisure", &["park", "garden", "common", "playground", "pitch", "recreation_ground", "dog_park", "nature_reserve"])
        || is(t, "landuse", &["grass", "recreation_ground", "village_green", "meadow", "cemetery", "allotments"])
        || is(t, "natural", &["grassland", "heath"])
    {
        return Some(AreaKind::Park);
    }
    if is(t, "landuse", &["orchard", "vineyard", "farmland", "plant_nursery", "greenhouse_horticulture"]) {
        return Some(AreaKind::Field);
    }
    None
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
    for w in &osm.ways {
        if w.geom.len() >= 4 && w.geom.first() == w.geom.last() {
            let mut r = pj(&w.geom);
            if r.len() > 1 && r.first() == r.last() {
                r.pop();
            }
            if r.len() >= 3 {
                polys.push((&w.tags, r));
            }
        }
    }
    for r in &osm.relations {
        if is(&r.tags, "type", &["multipolygon"]) || r.tags.contains_key("building") {
            if r.inner_count > 0 {
            }
            for ring in assemble_rings(&r.outers) {
                let ring = pj(&ring);
                if ring.len() >= 3 {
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
    let mut guessed_home: Vec<bool> = Vec::new();
    for (t, ring) in &polys {
        let (is_building, area_kind) = (
            t.contains_key("building") && !is(t, "building", &["no"]) && !is(t, "location", &["underground"]),
            classify_area(t),
        );
        if is_building {
            let clipped = clip_polygon(ring, proj.size);
            if clipped.len() < 3 || area_m2(&clipped) < 4.0 {
                continue;
            }
            if clipped.len() != ring.len() || area_m2(&clipped) < area_m2(ring) - 0.01 {
            }
            let (kind, guessed) = classify_building_with(t, area_m2(&clipped), minimums);
            guessed_home.push(guessed && kind == BuildingKind::House && is(t, "building", &["yes"]));
            let mut b = Building::new(kind, clipped.iter().map(|&p| v2(p)).collect(), building_height(t, kind));
            if area_m2(&clipped) < 20.0 && tag(t, "height").is_none() && tag(t, "building:levels").is_none() {
                b.height = b.height.min(3.0);
            }
            b.wall = tagged_wall(t);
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
                m.areas.push(Area { kind: AreaKind::Water, polygon: poly.clone() });
                if a <= 400.0 {
                    let kind = if a < 7.5 { YardKind::HotTub } else { YardKind::Pool };
                    m.yard_objects.push(YardObject { kind, outline: poly, height_m: kind.default_height_m(), source: Source::Osm, colour: None });
                }
            }
        } else if let Some(kind) = area_kind {
            let clipped = clip_polygon(ring, proj.size);
            if clipped.len() >= 3 && area_m2(&clipped) >= 4.0 {
                m.areas.push(Area { kind, polygon: clipped.iter().map(|&p| v2(p)).collect() });
            } else {
            }
        }
    }

    guessed_homes_on_other_land(&mut m, &guessed_home, &polys);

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
        let closed = w.geom.first() == w.geom.last() && w.geom.len() >= 4;
        if let Some(width) = waterway_width(&w.tags) {
            let pts: Vec<Vec2> = line.iter().map(|&p| v2(p)).collect();
            let clear = m.buildings.iter().flat_map(|b| b.footprint.iter()).map(|p| area::geom::dist_to_line(*p, &pts) as f64).fold(f64::MAX, f64::min);
            let width = if tag(&w.tags, "width").is_none() { width.min((2.0 * (clear - 3.0)).max(2.5)) } else { width };
            for quad in buffer_line(&line, width) {
                let c = clip_polygon(&quad, proj.size);
                if c.len() >= 3 {
                    m.areas.push(Area { kind: AreaKind::Water, polygon: c.iter().map(|&p| v2(p)).collect() });
                }
            }
            continue;
        }
        if let Some((material, height)) = classify_barrier(&w.tags) {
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
        let _ = closed;
        let pieces = clip_line(&line, proj.size);
        if pieces.len() > 1 {
        }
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
                        m.yard_objects.push(YardObject { kind: YardKind::Driveway, outline: poly, height_m: YardKind::Driveway.default_height_m(), source: Source::Osm, colour: None });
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
        let sides = match (tag(t, "sidewalk").or(street_tag.as_deref()), side("sidewalk:left").or(side("sidewalk:both")), side("sidewalk:right").or(side("sidewalk:both"))) {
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
            if matches!(lin, Linear::Alley(_)) {
                way.walk_m = 0.0;
            }
            match sides {
                Some((false, false)) => way.walk_m = 0.0,
                Some((true, false)) => way.walk_sides = crate::scene::WalkSides::Left,
                Some((false, true)) => way.walk_sides = crate::scene::WalkSides::Right,
                Some(_) => {}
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

    mark_terraces(&mut m);
    m
}
