//! OSM -> `MapData`: projection to local metres, clipping to the neighbourhood square and
//! classification of buildings, roads, alleys, paths, parks, water and railways.
//!
//! Every non-trivial change made to the source data is counted in [`BuildReport`] so a value
//! can be traced back to its OSM element (see `docs/maps/PROVENANCE.md`).

use crate::osm::{assemble_rings, LatLon, Osm, Tags};
use sim::map::{Area, AreaKind, Building, BuildingKind, Fence, FenceMaterial, MapData, Prop, PropKind, RoofShape, Source, Vec2, WallKind, Way, YardKind, YardObject};

/// Side length of the generated square when none is asked for, metres. See `docs/sandbox/audit.md` (Budget):
/// the largest size measured to meet the load, frame-time, draw-call and memory limits.
pub const SIZE_M: f64 = 600.0;
const EARTH_R: f64 = 6_371_008.8;

/// Equirectangular projection around the place's centre; the centre maps to (300, 300).
#[derive(Clone, Copy, Debug)]
pub struct Projection {
    lat0: f64,
    lon0: f64,
    /// Side of the square the centre maps into, metres.
    pub size: f64,
    kx: f64,
    ky: f64,
}

impl Projection {
    pub fn new(lat0: f64, lon0: f64) -> Projection {
        Projection::with_size(lat0, lon0, SIZE_M)
    }
    /// As [`Projection::new`] for a square of `size` metres a side.
    pub fn with_size(lat0: f64, lon0: f64, size: f64) -> Projection {
        let ky = EARTH_R * std::f64::consts::PI / 180.0;
        Projection { lat0, lon0, size, kx: ky * lat0.to_radians().cos(), ky }
    }
    /// Metres from the SW corner, rounded to centimetres (keeps hashes stable).
    pub fn project(&self, (lat, lon): LatLon) -> (f64, f64) {
        let r = |v: f64| (v * 100.0).round() / 100.0;
        (r((lon - self.lon0) * self.kx + self.size / 2.0), r((lat - self.lat0) * self.ky + self.size / 2.0))
    }
    /// The inverse of [`Projection::project`]: (lat, lon) of a point in map metres.
    pub fn unproject(&self, x: f64, y: f64) -> LatLon {
        (self.lat0 + (y - self.size / 2.0) / self.ky, self.lon0 + (x - self.size / 2.0) / self.kx)
    }
    /// Bounding box (south, west, north, east) of the neighbourhood square in degrees.
    pub fn bbox(&self) -> (f64, f64, f64, f64) {
        let (dlat, dlon) = (self.size / 2.0 / self.ky, self.size / 2.0 / self.kx);
        (self.lat0 - dlat, self.lon0 - dlon, self.lat0 + dlat, self.lon0 + dlon)
    }
}

/// Counts of what the import kept, reshaped or dropped.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BuildReport {
    pub buildings: usize,
    pub buildings_clipped: usize,
    pub buildings_dropped: usize,
    pub building_kind_guessed_house: usize,
    /// Of those, the ones on non-residential land or alone and small, made `Other` instead.
    pub guessed_homes_retyped: usize,
    pub multipolygon_holes_ignored: usize,
    pub roads: usize,
    pub alleys: usize,
    pub paths: usize,
    pub railways: usize,
    pub areas: usize,
    pub waterway_lines_buffered: usize,
    pub ways_split_by_clip: usize,
    pub elements_skipped: usize,
    /// Fences, walls and hedges mapped in OSM (`barrier=*`), kept as real fences.
    pub fences: usize,
    /// Trees mapped in OSM (`natural=tree` nodes and points along `natural=tree_row`).
    pub trees: usize,
    /// Swimming pools mapped in OSM.
    pub pools: usize,
    /// Per building (in `MapData::buildings` order): whether its height came from a `height` or
    /// `building:levels` tag (then the assessor's storeys do not override it).
    pub height_tagged: Vec<bool>,
}

type Pt = (f64, f64);

fn tag<'a>(t: &'a Tags, k: &str) -> Option<&'a str> {
    t.get(k).map(String::as_str)
}
fn is(t: &Tags, k: &str, vals: &[&str]) -> bool {
    tag(t, k).is_some_and(|v| vals.contains(&v))
}

/// Parse "12", "12.5", "12 m", "3'"-style values to metres (feet if marked).
fn metres(v: &str) -> Option<f64> {
    let v = v.trim();
    let end = v.find(|c: char| !(c.is_ascii_digit() || c == '.')).unwrap_or(v.len());
    let n: f64 = v[..end].parse().ok()?;
    let rest = v[end..].trim();
    let n = if rest.starts_with('\'') || rest.starts_with("ft") { n * 0.3048 } else { n };
    (n.is_finite() && n > 0.0).then_some(n)
}

// ---------- geometry ----------

fn area_m2(p: &[Pt]) -> f64 {
    let mut s = 0.0;
    for i in 0..p.len() {
        let (a, b) = (p[i], p[(i + 1) % p.len()]);
        s += a.0 * b.1 - b.0 * a.1;
    }
    s.abs() / 2.0
}

/// [`clip_polygon`] for other modules (parcels, detections).
pub(crate) fn clip_polygon_pub(poly: &[(f64, f64)], size: f64) -> Vec<(f64, f64)> {
    clip_polygon(poly, size)
}

/// Sutherland-Hodgman against the square [0, size]^2.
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

/// Clip a polyline to the square; returns the in-bounds pieces (Liang-Barsky per segment).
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

fn dist_to_seg(p: Pt, a: Pt, b: Pt) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let l2 = dx * dx + dy * dy;
    let t = if l2 == 0.0 { 0.0 } else { (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / l2).clamp(0.0, 1.0) };
    ((p.0 - (a.0 + t * dx)).powi(2) + (p.1 - (a.1 + t * dy)).powi(2)).sqrt()
}

// ---------- classification ----------

pub fn classify_building(t: &Tags, footprint_m2: f64) -> (BuildingKind, bool) {
    classify_building_in(t, footprint_m2, "")
}

/// An untagged building the import guessed a home is not one where the map shows otherwise: on land OSM maps as
/// industrial, commercial, retail, railway, forest, wood, scrub or farmland, or small (under 80 m2) with no other
/// home-sized building within 80 m (a utility hut at a forest's edge: Duesseldorf audit, the map's only household).
/// Where nothing is mapped either way (US suburbs of untagged footprints), the guess stands. Returns how many changed.
fn guessed_homes_on_other_land(m: &mut MapData, guessed: &[bool], polys: &[(&Tags, Vec<Pt>)]) -> usize {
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
        .filter(|b| matches!(b.kind, BuildingKind::House | BuildingKind::Terrace | BuildingKind::Apartments) && sim::map::signed_area(&b.footprint).abs() >= 35.0)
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
        let area = sim::map::signed_area(&b.footprint).abs();
        let lone = area < 80.0 && !homeish.iter().any(|h| (h.x - c.x).hypot(h.y - c.y) > 0.5 && (h.x - c.x).hypot(h.y - c.y) < 80.0);
        if on_other || lone {
            b.kind = BuildingKind::Other;
            n += 1;
        }
    }
    n
}

/// The smallest untagged home and the smallest `building=house`, m2, for a place: 0.4 and 0.32 of the median footprint
/// of its homes (tagged house, detached, semi-detached, terrace, bungalow or villa, 30-400 m2), from 12 or more of them
/// (Atlanta's 125 m2 houses: 50 and 40 m2, below which a "house" is a detached garage; a Victorian terrace's 70 m2:
/// 28 and 22). With fewer, North America's 50 and 40 and 35 and 25 elsewhere.
pub fn home_minimums(osm_home_areas: &[f64], region: &str) -> (f64, f64) {
    let mut v: Vec<f64> = osm_home_areas.iter().copied().filter(|a| (30.0..=400.0).contains(a)).collect();
    if v.len() >= 12 {
        v.sort_by(|a, b| a.total_cmp(b));
        let med = v[v.len() / 2];
        return ((0.4 * med).clamp(25.0, 60.0), (0.32 * med).clamp(18.0, 48.0));
    }
    if matches!(region, "na_east" | "na_west" | "") { (50.0, 40.0) } else { (35.0, 25.0) }
}

/// As [`classify_building`] for a place (see [`home_minimums`]).
pub fn classify_building_in(t: &Tags, footprint_m2: f64, region: &str) -> (BuildingKind, bool) {
    classify_building_with(t, footprint_m2, home_minimums(&[], region))
}

/// As [`classify_building`] with the place's (smallest untagged home, smallest `building=house`).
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
    // Mappers tag garden sheds and garages behind a house `building=house` too: one far below the smallest home is an
    // outbuilding (counted as a guess).
    match b {
        "house" | "detached" | "bungalow" if footprint_m2 < min_tagged_home && levels.is_none_or(|l| l <= 1.0) => {
            if footprint_m2 >= 18.0 { (BuildingKind::Garage, true) } else { (BuildingKind::Shed, true) }
        }
        "house" | "detached" | "semidetached_house" | "bungalow" | "villa" => (BuildingKind::House, false),
        // A tiny "terrace" is a garden terrace (Danish and German "Terrasse": a patio or deck someone traced), not a row
        // house.
        "terrace" | "terraced_house" if footprint_m2 < 25.0 => (BuildingKind::Shed, true),
        "terrace" | "terraced_house" => (BuildingKind::Terrace, false),
        // `residential` is what British mappers put on a terraced or semi-detached house: one that is small and low is a
        // home (counted as a guess), a big or tall one a block of flats.
        "residential" if footprint_m2 <= 220.0 && levels.is_none_or(|l| l <= 3.0) => (BuildingKind::House, true),
        // A block of flats under 30 m2 is a part of one (a stairwell, an annexe: cadastre imports split blocks).
        "apartments" | "flats" if footprint_m2 < 30.0 => (BuildingKind::Other, true),
        "apartments" | "residential" | "dormitory" | "flats" => (BuildingKind::Apartments, false),
        "shed" | "hut" | "cabin" | "greenhouse" | "garden_shed" | "service" | "barn" => (BuildingKind::Shed, false),
        "garage" | "garages" | "carport" => (BuildingKind::Garage, false),
        "yes" | "" if levels.is_some_and(|l| l >= 5.0) => (BuildingKind::Apartments, false),
        // Untyped small low building: most are houses in a residential neighbourhood. A heuristic,
        // counted in the report so it can be audited.
        "yes" if (min_home..=300.0).contains(&footprint_m2) && levels.is_none_or(|l| l <= 3.0)
            && !t.contains_key("amenity") && !t.contains_key("office") && !t.contains_key("tourism") =>
        {
            (BuildingKind::House, true)
        }
        // Small untagged outbuildings: in suburbs these are detached garages (18-50 m2) and sheds. Also a guess.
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
        BuildingKind::Shed => 2.5,
        BuildingKind::Garage => 3.0,
        BuildingKind::Other => 6.0,
    }
}

/// The roof and storeys OSM tags give: `roof:shape`, `roof:height` (or `roof:levels`), `roof:direction` and
/// `building:levels`. OSM `height` is the whole height including the roof, so with a tagged roof height the
/// wall top is lowered by it.
pub fn osm_roof(t: &Tags, b: &mut Building) {
    if let Some(l) = tag(t, "building:levels").and_then(|v| v.parse::<f64>().ok()).filter(|l| *l >= 1.0) {
        b.storeys = l.round().clamp(1.0, 60.0) as u8;
    }
    match tag(t, "roof:material") {
        Some("metal" | "tin" | "zinc" | "copper" | "steel" | "metal_sheet" | "aluminium") => {
            b.roof.metal = true;
            b.roof.clay_tile = false;
        }
        Some("roof_tiles" | "tile" | "clay" | "terracotta") => b.roof.clay_tile = true,
        Some("slate" | "asphalt" | "asphalt_shingle" | "tar_paper" | "concrete" | "glass" | "grass" | "plants" | "eternit") => b.roof.clay_tile = false,
        _ => {}
    }
    let shape = match tag(t, "roof:shape") {
        Some("flat") => RoofShape::Flat,
        Some("gabled" | "saltbox" | "gambrel" | "half-hipped" | "side_hipped") => RoofShape::Gabled,
        // A mansard slopes on all four sides: hipped (Bern audit, #58 and #59).
        Some("hipped" | "pyramidal" | "mansard" | "dome" | "onion") => RoofShape::Hipped,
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
        // The direction the slope faces; the ridge runs across it.
        let a = (90.0 - d).to_radians();
        b.roof.ridge_dir = Vec2::new(-(a.sin() as f32), a.cos() as f32);
    }
}

/// A `barrier=*` way as a fence: material and height in metres.
pub fn classify_barrier(t: &Tags) -> Option<(FenceMaterial, f32)> {
    let h = tag(t, "height").and_then(metres).map(|v| v.clamp(0.3, 6.0) as f32);
    let stone = is(t, "material", &["stone", "rock", "concrete"]) || is(t, "wall", &["dry_stone", "stone"]);
    Some(match tag(t, "barrier")? {
        "fence" => {
            let ft = tag(t, "fence_type").unwrap_or("");
            match ft {
                "chain_link" | "wire" | "mesh" | "electric" | "barbed_wire" => (FenceMaterial::ChainLink, h.unwrap_or(1.2)),
                "metal" | "railing" | "bars" | "metal_bars" | "pipe" => (FenceMaterial::Metal, h.unwrap_or(1.2)),
                _ => (FenceMaterial::Wood, h.unwrap_or(1.5)),
            }
        }
        "wall" => (if stone { FenceMaterial::Stone } else { FenceMaterial::Brick }, h.unwrap_or(1.5)),
        "city_wall" => (FenceMaterial::Stone, h.unwrap_or(4.0)),
        "retaining_wall" => (FenceMaterial::Stone, h.unwrap_or(1.0)),
        "hedge" => (FenceMaterial::Hedge, h.unwrap_or(1.4)),
        "guard_rail" => (FenceMaterial::Metal, h.unwrap_or(0.8)),
        _ => return None,
    })
}

/// An outdoor swimming pool small enough to be a garden one (larger ones are public pools: water only).
fn is_pool(t: &Tags) -> bool {
    is(t, "leisure", &["swimming_pool"]) && !is(t, "indoor", &["yes"]) && !is(t, "location", &["indoor", "roof", "underground"]) && !t.contains_key("building")
}

/// Points every `step` metres along a polyline (the first at half a step).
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
    /// A `highway=service` road that is not an alley or a driveway (parking access, a private drive).
    ServiceRoad(f64),
    /// `service=driveway`: a home's drive, paved ground on its lot (no sidewalk, lamps or poles).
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
        // Width: tagged, else from the lanes (3.3 m each, plus a 2 m median on a four-lane or wider road and 1.5 m bike lanes
        // where tagged), else the class default.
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
    // Scrub is woodland ground too: shrubs and young trees, no benches or lawn (Duesseldorf: a fenced brownfield under
    // scrub drawn as a park with benches).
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

/// One quad per segment: a cheap, overlapping buffer of a waterway centre line.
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

// ---------- build ----------

/// What a building's walls are made of: OSM's `building:material` (or `building:facade:material`) where tagged, else
/// for homes the local mix (US South brick, Northeast and Midwest siding, Southwest stucco, Pacific Northwest siding,
/// Britain and the Low Countries brick, France and southern Germany render), picked per house from its position so a
/// street has the local share of each; other kinds keep their default.
/// Where stucco homes wear clay tile roofs in North America: California, the desert Southwest (Arizona, New Mexico,
/// southern Nevada), south Texas and El Paso, and Florida. Not the Mountain West (Salt Lake City, Denver), where stucco has shingles.
pub fn clay_tile_country(lat: f64, lon: f64) -> bool {
    let california = (32.5..42.0).contains(&lat) && (-124.5..-114.1).contains(&lon);
    let southwest = (31.3..37.3).contains(&lat) && (-115.0..-103.0).contains(&lon);
    // Texas: San Antonio and the south, and El Paso; Austin, Dallas and Houston roofs are mostly shingle.
    let texas = ((25.8..29.9).contains(&lat) && (-100.5..-96.5).contains(&lon)) || ((31.3..32.2).contains(&lat) && (-106.7..-104.0).contains(&lon));
    let florida = (24.4..31.0).contains(&lat) && (-87.7..-79.8).contains(&lon);
    california || southwest || texas || florida
}

/// Where clay or concrete tile is the usual roof: the US tile regions, continental Europe and Britain, Australia.
pub fn tile_roofs_common(lat: f64, lon: f64) -> bool {
    let europe = (35.0..61.0).contains(&lat) && (-11.0..25.0).contains(&lon);
    let australia = (-45.0..-10.0).contains(&lat) && (110.0..155.0).contains(&lon);
    clay_tile_country(lat, lon) || europe || australia
}

/// A stable number from a ring's first point (spreads choices across a street without a generator).
fn vary_ring(ring: &[(f64, f64)]) -> u32 {
    let (a, b) = ring.first().copied().unwrap_or((0.0, 0.0));
    sim::map::vary((a * 1e5) as f32, (b * 1e5) as f32, 811)
}

pub fn facade_material(t: &Tags, kind: BuildingKind, lat: f64, lon: f64, ring: &[(f64, f64)]) -> WallKind {
    let tagged = tag(t, "building:material").or_else(|| tag(t, "building:facade:material")).unwrap_or("");
    match tagged {
        "brick" | "masonry" | "clay" => return WallKind::Brick,
        "stone" | "sandstone" | "limestone" | "granite" => return WallKind::Stone,
        "concrete" | "cement_block" | "reinforced_concrete" => return WallKind::Concrete,
        "glass" | "mirror" => return WallKind::Glass,
        "metal" | "steel" | "aluminium" => return WallKind::Metal,
        "wood" | "timber_framing" | "vinyl" | "wood_siding" | "plastic" | "log" => return WallKind::Wood,
        "plaster" | "stucco" | "render" | "rendered" | "adobe" => return WallKind::Plaster,
        _ => {}
    }
    // Blocks of flats are built like the houses round them (brick in Britain and the Low Countries, render on the
    // Continent), except in North America, where a block is mostly brick.
    let flats = kind == BuildingKind::Apartments;
    if !matches!(kind, BuildingKind::House | BuildingKind::Terrace) && !flats {
        return kind.default_wall();
    }
    if flats && (24.0..50.0).contains(&lat) && (-125.0..-66.0).contains(&lon) {
        return WallKind::Brick;
    }
    // (brick, siding, render, stone) shares for the place.
    let mix: [f64; 4] = if (24.0..50.0).contains(&lat) && (-125.0..-66.0).contains(&lon) {
        if (37.0..49.0).contains(&lat) && (-117.0..-104.0).contains(&lon) {
            [0.55, 0.3, 0.13, 0.02] // the Mountain West (Salt Lake City, Denver, Boise): brick bungalows, siding
        } else if lon < -104.0 && lat >= 42.0 {
            [0.05, 0.85, 0.1, 0.0] // Pacific Northwest
        } else if lon < -104.0 {
            [0.05, 0.12, 0.83, 0.0] // California and the desert Southwest
        } else if lat >= 41.0 && lon > -74.0 {
            [0.1, 0.85, 0.02, 0.03] // New England: wood-frame colonials and triple-deckers in clapboard and vinyl
        } else if lat < 37.0 && lon < -97.5 {
            [0.6, 0.1, 0.3, 0.0] // Texas west of Dallas, Oklahoma: brick and stucco
        } else if lat < 37.0 {
            [0.75, 0.2, 0.05, 0.0] // the South: brick veneer
        } else {
            [0.27, 0.53, 0.15, 0.05] // the Northeast and Midwest: siding, brick in the older cities, 1920s stucco
        }
    } else if (41.0..72.0).contains(&lat) && (-141.0..-52.0).contains(&lon) {
        [0.35, 0.6, 0.05, 0.0] // Canada
    } else if (51.25..51.6).contains(&lat) && (-2.8..-2.2).contains(&lon) {
        [0.25, 0.0, 0.35, 0.4] // Bristol and Bath: Pennant and Bath stone, render, some brick
    } else if (49.8..61.0).contains(&lat) && (-11.0..2.0).contains(&lon) {
        [0.8, 0.02, 0.15, 0.03] // Britain and Ireland
    } else if (50.6..54.0).contains(&lat) && (2.5..7.5).contains(&lon) {
        [0.92, 0.0, 0.08, 0.0] // the Netherlands and Flanders
    } else if (51.5..56.0).contains(&lat) && (7.5..15.0).contains(&lon) {
        [0.55, 0.0, 0.45, 0.0] // northern Germany
    } else if (43.0..44.4).contains(&lat) && (0.6..2.4).contains(&lon) {
        [0.45, 0.0, 0.5, 0.05] // Toulouse, the pink city: brick and pink or ochre render
    } else if (35.0..72.0).contains(&lat) && (-10.0..45.0).contains(&lon) {
        [0.05, 0.0, 0.85, 0.1] // France, southern Germany and the rest of Europe: render
    } else if lat < -10.0 && lon > 110.0 {
        [0.65, 0.25, 0.1, 0.0] // Australia and New Zealand
    } else {
        [0.4, 0.3, 0.3, 0.0]
    };
    let (cx, cy) = ring.iter().fold((0.0, 0.0), |(a, b), p| (a + p.0, b + p.1));
    let n = ring.len().max(1) as f64;
    let mut h = ((cx / n * 3.1).floor() as i64 as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ ((cy / n * 2.3).floor() as i64 as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
    h ^= h >> 29;
    h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h ^= h >> 32;
    let r = (h % 10_000) as f64 / 10_000.0;
    let kinds = [WallKind::Brick, WallKind::Wood, WallKind::Plaster, WallKind::Stone];
    let mut acc = 0.0;
    for (k, share) in kinds.iter().zip(mix) {
        acc += share;
        if r < acc {
            return *k;
        }
    }
    WallKind::Brick
}

/// Whether outline `a` runs along `b` for at least `samples` half-metre samples (within 0.3 m): a shared wall.
pub fn shares_wall(a: &[Vec2], b: &[Vec2], samples: usize) -> bool {
    let mut n = 0;
    for i in 0..a.len() {
        let (p, q) = (a[i], a[(i + 1) % a.len()]);
        let len = (q.x - p.x).hypot(q.y - p.y);
        let k = (len / 0.5).ceil().max(1.0) as usize;
        for j in 0..k {
            let t = j as f32 / k as f32;
            let s = Vec2::new(p.x + (q.x - p.x) * t, p.y + (q.y - p.y) * t);
            if sim::map::dist_to_boundary(b, s) < 0.3 {
                n += 1;
                if n >= samples {
                    return true;
                }
            }
        }
    }
    false
}

/// A house whose walls touch other homes on two sides is a mid-terrace house (a Victorian row, a townhouse row): it
/// gets a terrace's narrow front and back garden rather than a detached house's yard all round. One neighbour is a
/// semi-detached pair or an end of terrace and stays a house.
pub fn mark_terraces(m: &mut MapData) {
    // First the extensions: a rear outrigger or side extension mapped as its own small building, touching a home at least
    // 1/0.6 its size, is part of that home: same walls, no door or garden of its own (kind `Other`).
    {
        let homes: Vec<usize> = (0..m.buildings.len()).filter(|&i| matches!(m.buildings[i].kind, BuildingKind::House | BuildingKind::Terrace)).collect();
        let area = |i: usize| sim::map::signed_area(&m.buildings[i].footprint).abs();
        let mut ext: Vec<(usize, usize)> = Vec::new();
        for &i in &homes {
            let (lo, hi) = sim::map::bbox(&m.buildings[i].footprint);
            let host = homes.iter().copied().filter(|&j| j != i && area(j) * 0.6 >= area(i)).find(|&j| {
                let (l2, h2) = sim::map::bbox(&m.buildings[j].footprint);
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
    // Neighbours: any building of a home's size or more that is not an outbuilding (a row's end house can be an
    // untyped block or a shop; Bordeaux's échoppes stood between such).
    let neighbours: Vec<usize> = (0..m.buildings.len())
        .filter(|&i| !matches!(m.buildings[i].kind, BuildingKind::Shed | BuildingKind::Garage) && sim::map::signed_area(&m.buildings[i].footprint).abs() >= 30.0)
        .collect();
    let boxes: Vec<(Vec2, Vec2)> = neighbours.iter().map(|&i| sim::map::bbox(&m.buildings[i].footprint)).collect();
    let touching = |a: &[Vec2], b: &[Vec2]| shares_wall(a, b, 6);
    let mut terrace = Vec::new();
    for &i in &homes {
        let (lo, hi) = sim::map::bbox(&m.buildings[i].footprint);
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

pub fn build_map(name: &str, osm: &Osm, proj: &Projection, region: &str, attribution: &str) -> (MapData, BuildReport) {
    let mut rep = BuildReport::default();
    let mut m = MapData {
        name: name.to_string(),
        width: proj.size as f32,
        height: proj.size as f32,
        spawn: Vec2::new((proj.size / 2.0) as f32, (proj.size / 2.0) as f32),
        buildings: vec![],
        roads: vec![],
        paths: vec![],
        alleys: vec![],
        railways: vec![],
        region: region.to_string(),
        attribution: attribution.to_string(),
        areas: vec![],
        fences: vec![],
        props: vec![],
        openings: vec![],
        drainpipes: vec![],
        trees: vec![],
        roof_links: vec![],
        lots: vec![],
        yard_objects: vec![],
        interiors: vec![],
            stores: vec![],
        index: Default::default(),
    };
    let pj = |g: &[LatLon]| -> Vec<Pt> {
        let mut v: Vec<Pt> = g.iter().map(|&p| proj.project(p)).collect();
        v.dedup();
        v
    };

    // Closed polygons from ways and multipolygon relations: (tags, ring).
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
                rep.multipolygon_holes_ignored += r.inner_count;
            }
            for ring in assemble_rings(&r.outers) {
                let ring = pj(&ring);
                if ring.len() >= 3 {
                    polys.push((&r.tags, ring));
                }
            }
        }
    }

    // How big homes are here sets how small a "house" can be before it is a garage or shed.
    let home_areas: Vec<f64> = polys
        .iter()
        .filter(|(t, _)| is(t, "building", &["house", "detached", "semidetached_house", "terrace", "terraced_house", "bungalow", "villa"]))
        .map(|(_, r)| area_m2(&clip_polygon(r, proj.size)))
        .collect();
    let minimums = home_minimums(&home_areas, region);
    // Per building: an untagged one the import guessed a home (see `guessed_homes_on_other_land`).
    let mut guessed_home: Vec<bool> = Vec::new();
    for (t, ring) in &polys {
        let (is_building, area_kind) = (
            t.contains_key("building") && !is(t, "building", &["no"]) && !is(t, "location", &["underground"]),
            classify_area(t),
        );
        if is_building {
            let clipped = clip_polygon(ring, proj.size);
            if clipped.len() < 3 || area_m2(&clipped) < 4.0 {
                rep.buildings_dropped += 1;
                continue;
            }
            if clipped.len() != ring.len() || area_m2(&clipped) < area_m2(ring) - 0.01 {
                rep.buildings_clipped += 1;
            }
            let (kind, guessed) = classify_building_with(t, area_m2(&clipped), minimums);
            rep.building_kind_guessed_house += guessed as usize;
            guessed_home.push(guessed && kind == BuildingKind::House && is(t, "building", &["yes"]));
            let mut b = Building::new(kind, clipped.iter().map(|&p| v2(p)).collect(), building_height(t, kind));
            // A building under 20 m2 with no height of its own is a box, a kiosk or a shed, not a 6 m block (Duesseldorf:
            // a 7.7 m2 utility box under shrubs, 1.9 m, drawn 6 m).
            if area_m2(&clipped) < 20.0 && tag(t, "height").is_none() && tag(t, "building:levels").is_none() {
                b.height = b.height.min(3.0);
            }
            b.wall = facade_material(t, kind, proj.lat0, proj.lon0, &clipped);
            // A prior the photo's roof colour or a building register overrides: in the US tile regions most stucco
            // houses have tile; in Europe and Australia most roofs are tile of any wall.
            b.roof.clay_tile = if clay_tile_country(proj.lat0, proj.lon0) {
                b.wall == WallKind::Plaster && vary_ring(&clipped) % 3 != 0
            } else {
                tile_roofs_common(proj.lat0, proj.lon0) && vary_ring(&clipped) % 10 < 7
            };
            osm_roof(t, &mut b);
            m.buildings.push(b);
            rep.height_tagged.push(tag(t, "height").and_then(metres).is_some() || tag(t, "building:levels").and_then(|v| v.parse::<f64>().ok()).is_some_and(|l| l > 0.0));
            rep.buildings += 1;
        } else if is_pool(t) {
            let clipped = clip_polygon(ring, proj.size);
            let a = area_m2(&clipped);
            if clipped.len() >= 3 && a >= 2.0 {
                let poly: Vec<Vec2> = clipped.iter().map(|&p| v2(p)).collect();
                m.areas.push(Area { kind: AreaKind::Water, polygon: poly.clone() });
                if a <= 400.0 {
                    let kind = if a < 7.5 { YardKind::HotTub } else { YardKind::Pool };
                    m.yard_objects.push(YardObject { kind, outline: poly, height_m: kind.default_height_m(), source: Source::Osm });
                }
                rep.pools += 1;
            }
        } else if let Some(kind) = area_kind {
            let clipped = clip_polygon(ring, proj.size);
            if clipped.len() >= 3 && area_m2(&clipped) >= 4.0 {
                m.areas.push(Area { kind, polygon: clipped.iter().map(|&p| v2(p)).collect() });
                rep.areas += 1;
            } else {
                rep.elements_skipped += 1;
            }
        }
    }

    rep.guessed_homes_retyped = guessed_homes_on_other_land(&mut m, &guessed_home, &polys);

    // Sidewalk tags by street: mappers tag one segment of a street and leave the rest (Duesseldorf: Am Kleinforst's
    // west segment `sidewalk=no`, the others untagged). An untagged segment takes its street's tag, where the street's
    // tagged segments agree.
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
            for quad in buffer_line(&line, width) {
                let c = clip_polygon(&quad, proj.size);
                if c.len() >= 3 {
                    m.areas.push(Area { kind: AreaKind::Water, polygon: c.iter().map(|&p| v2(p)).collect() });
                }
            }
            rep.waterway_lines_buffered += 1;
            continue;
        }
        if let Some((material, height)) = classify_barrier(&w.tags) {
            for p in clip_line(&line, proj.size) {
                if material == FenceMaterial::Hedge {
                    for q in along_line(&p, 2.0) {
                        m.props.push(Prop { kind: PropKind::Hedge, pos: v2(q) });
                    }
                }
                let mut f = Fence::of(p.iter().map(|&q| v2(q)).collect(), height, material);
                f.source = Source::Osm;
                m.fences.push(f);
                rep.fences += 1;
            }
            continue;
        }
        if is(&w.tags, "natural", &["tree_row"]) {
            for p in clip_line(&line, proj.size) {
                for q in along_line(&p, 6.0) {
                    m.props.push(Prop { kind: PropKind::Tree, pos: v2(q) });
                    rep.trees += 1;
                }
            }
            continue;
        }
        let Some(lin) = classify_linear(&w.tags) else { continue };
        let _ = closed;
        let pieces = clip_line(&line, proj.size);
        if pieces.len() > 1 {
            rep.ways_split_by_clip += 1;
        }
        if let Linear::Driveway(wd) = lin {
            // Each straight piece becomes a paved strip.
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
                        m.yard_objects.push(YardObject { kind: YardKind::Driveway, outline: poly, height_m: YardKind::Driveway.default_height_m(), source: Source::Osm });
                    }
                }
            }
            rep.alleys += 1;
            continue;
        }
        let (target, width, counter) = match lin {
            Linear::Road(wd) | Linear::ServiceRoad(wd) => (&mut m.roads, wd, &mut rep.roads),
            Linear::Alley(wd) => (&mut m.alleys, wd, &mut rep.alleys),
            Linear::Driveway(_) => unreachable!(),
            Linear::Path(wd) => (&mut m.paths, wd, &mut rep.paths),
            Linear::Railway(wd) => (&mut m.railways, wd, &mut rep.railways),
        };
        let service = matches!(lin, Linear::ServiceRoad(_));
        let t = &w.tags;
        let unlit = is(t, "lit", &["no", "disused"]);
        let unpaved = is(t, "highway", &["track"])
            || is(t, "surface", &["unpaved", "gravel", "fine_gravel", "dirt", "ground", "grass", "earth", "compacted", "sand", "mud", "pebblestone", "woodchips", "grass_paver"])
            || is(t, "tracktype", &["grade2", "grade3", "grade4", "grade5"]);
        // Sidewalks as mapped: none (`no`, `none`, or `separate`: drawn as its own footway), one side, both. Untagged, a
        // public road has them and a service road, track or unpaved way does not (Duesseldorf audit: a forest lane
        // tagged `sidewalk=no` and two gravel tracks drawn with 1.8 m sidewalks).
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
            way.service = service;
            way.unlit = unlit;
            // A bridge path (footbridge over rails or a road) stands on its deck: OSM's `layer` at about 5 m a level
            // until the elevation survey measures it (`real::measure_bridges`).
            if matches!(lin, Linear::Path(_)) && is(t, "bridge", &["yes", "viaduct", "boardwalk", "suspension", "movable"]) {
                let layer = tag(t, "layer").and_then(|v| v.parse::<f32>().ok()).unwrap_or(1.0);
                if layer >= 1.0 {
                    way.deck_m = (layer * 5.0).clamp(3.0, 20.0);
                }
            }
            way.lit = is(t, "lit", &["yes", "24/7", "automatic", "limited", "interval", "sunset-sunrise"]);
            way.unpaved = unpaved;
            // An alley is a lane between back fences: no sidewalks.
            if matches!(lin, Linear::Alley(_)) {
                way.walk_m = 0.0;
            }
            match sides {
                Some((false, false)) => way.walk_m = 0.0,
                Some((true, false)) => way.walk_sides = sim::map::WalkSides::Left,
                Some((false, true)) => way.walk_sides = sim::map::WalkSides::Right,
                Some(_) => {}
                None if service || unpaved => way.walk_m = 0.0,
                None => {}
            }
            target.push(way);
            *counter += 1;
        }
    }

    for n in &osm.nodes {
        if is(&n.tags, "natural", &["tree"]) {
            let p = proj.project(n.pos);
            if (0.0..=proj.size).contains(&p.0) && (0.0..=proj.size).contains(&p.1) {
                m.props.push(Prop { kind: PropKind::Tree, pos: v2(p) });
                rep.trees += 1;
            }
        }
    }

    m.spawn = pick_spawn(&m, proj.size);
    mark_terraces(&mut m);
    (m, rep)
}

/// First free spot (not in a building/water, clear of roads) spiralling out from the centre.
fn pick_spawn(m: &MapData, size: f64) -> Vec2 {
    let clear_of = |p: Pt| {
        m.roads.iter().chain(&m.railways).all(|w| {
            w.points.windows(2).all(|s| dist_to_seg(p, (s[0].x as f64, s[0].y as f64), (s[1].x as f64, s[1].y as f64)) > w.width as f64 / 2.0 + 1.0)
        })
    };
    let blocked = |p: Pt| {
        m.is_blocked(v2(p))
            || m.buildings.iter().any(|b| {
                let f: Vec<Pt> = b.footprint.iter().map(|q| (q.x as f64, q.y as f64)).collect();
                point_in_poly(p, &f)
            })
    };
    let c = size / 2.0;
    for r in (0..(size / 2.0 - 10.0) as i32).step_by(2) {
        let n = (r / 2).max(1) * 8;
        for k in 0..n {
            let a = std::f64::consts::TAU * k as f64 / n as f64;
            let p = ((c + r as f64 * a.cos()).round(), (c + r as f64 * a.sin()).round());
            if !blocked(p) && clear_of(p) {
                return v2(p);
            }
        }
    }
    v2((c, c))
}
