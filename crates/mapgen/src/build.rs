//! OSM -> `MapData`: projection to local metres, clipping to the neighbourhood square and
//! classification of buildings, roads, alleys, paths, parks, water and railways.
//!
//! Every non-trivial change made to the source data is counted in [`BuildReport`] so a value
//! can be traced back to its OSM element (see `docs/maps/PROVENANCE.md`).

use crate::osm::{assemble_rings, LatLon, Osm, Tags};
use sim::map::{Area, AreaKind, Building, BuildingKind, Fence, FenceMaterial, MapData, Prop, PropKind, RoofShape, Source, Vec2, Way, YardKind, YardObject};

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
        "house" | "detached" | "semidetached_house" | "bungalow" | "villa" => (BuildingKind::House, false),
        "terrace" | "terraced_house" => (BuildingKind::Terrace, false),
        "apartments" | "residential" | "dormitory" | "flats" => (BuildingKind::Apartments, false),
        "shed" | "hut" | "cabin" | "greenhouse" | "garden_shed" | "service" | "barn" => (BuildingKind::Shed, false),
        "garage" | "garages" | "carport" => (BuildingKind::Garage, false),
        "yes" | "" if levels.is_some_and(|l| l >= 5.0) => (BuildingKind::Apartments, false),
        // Untyped small low building: most are houses in a residential neighbourhood. A heuristic,
        // counted in the report so it can be audited.
        "yes" if (50.0..=300.0).contains(&footprint_m2) && levels.is_none_or(|l| l <= 3.0)
            && !t.contains_key("amenity") && !t.contains_key("office") && !t.contains_key("tourism") =>
        {
            (BuildingKind::House, true)
        }
        // Small untagged outbuildings: in suburbs these are detached garages (18-50 m2) and sheds. Also a guess.
        "yes" if (18.0..50.0).contains(&footprint_m2) && levels.is_none_or(|l| l <= 1.0) && !t.contains_key("amenity") && !t.contains_key("shop") => {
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
    let shape = match tag(t, "roof:shape") {
        Some("flat") => RoofShape::Flat,
        Some("gabled" | "saltbox" | "gambrel" | "mansard" | "half-hipped" | "side_hipped") => RoofShape::Gabled,
        Some("hipped" | "pyramidal" | "dome" | "onion") => RoofShape::Hipped,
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
        let road = |d: f64| Linear::Road(w.unwrap_or(lanes.map_or(d, |l| (l * 3.2).max(d.min(3.0)))).clamp(2.5, 40.0));
        return Some(match h {
            "motorway" | "trunk" | "motorway_link" | "trunk_link" => road(12.0),
            "primary" | "primary_link" => road(10.0),
            "secondary" | "secondary_link" => road(9.0),
            "tertiary" | "tertiary_link" => road(8.0),
            "residential" | "unclassified" | "living_street" | "road" => road(6.5),
            "service" => match tag(t, "service") {
                Some("alley") => Linear::Alley(w.unwrap_or(3.5).clamp(1.5, 8.0)),
                Some("driveway") => Linear::Alley(w.unwrap_or(3.0).clamp(1.5, 8.0)),
                Some("parking_aisle") | Some("drive-through") | Some("emergency_access") => return None,
                _ => road(4.5),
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
    if is(t, "leisure", &["park", "garden", "common", "playground", "pitch", "recreation_ground", "dog_park", "nature_reserve"])
        || is(t, "landuse", &["grass", "recreation_ground", "village_green", "meadow", "cemetery", "forest", "allotments"])
        || is(t, "natural", &["wood", "grassland", "scrub", "heath"])
    {
        return Some(AreaKind::Park);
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
            let (kind, guessed) = classify_building(t, area_m2(&clipped));
            rep.building_kind_guessed_house += guessed as usize;
            let mut b = Building::new(kind, clipped.iter().map(|&p| v2(p)).collect(), building_height(t, kind));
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
                m.fences.push(Fence::of(p.iter().map(|&q| v2(q)).collect(), height, material));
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
        let (target, width, counter) = match lin {
            Linear::Road(wd) => (&mut m.roads, wd, &mut rep.roads),
            Linear::Alley(wd) => (&mut m.alleys, wd, &mut rep.alleys),
            Linear::Path(wd) => (&mut m.paths, wd, &mut rep.paths),
            Linear::Railway(wd) => (&mut m.railways, wd, &mut rep.railways),
        };
        for p in pieces {
            target.push(Way::new(p.iter().map(|&q| v2(q)).collect(), width as f32));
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
