//! Stores and brands: which business is in which building, which chain it belongs to, what it is (its category)
//! and when it is open.
//!
//! * **Sources.** OSM points and outlines tagged `shop=*`, food and service `amenity=*`, or `brand=*` (one
//!   Overpass query, [`poi_query`], cached and bundled like the map extract); AllThePlaces chain points where they
//!   are given (`atp.rs`), for chains OSM has not mapped. Both become [`Place`]s.
//! * **Matching.** A place belongs to the building whose footprint holds it, else to the nearest non-house
//!   building within [`MATCH_M`]. Two places of the same brand within [`SAME_M`] are one store (OSM wins: it has
//!   the branch's own name and hours). A place with no building near it is dropped (a sign by the road, an ATM).
//! * **What it changes.** The building becomes a shop or a restaurant (food service) unless it is flats over the
//!   shop; [`crate::interior`] fits the inside to the store's category; [`add_dumpsters`] puts the store's bins
//!   behind it; [`apply_hours`] opens its front door while it is open (automatic doors, a door propped open), so
//!   an animal walks in by day and finds the gap under a shut door at night.
//!
//! Brand names are kept as data (name, brand, Wikidata id). Nothing of a brand's artwork is reproduced: the client
//! draws every store from its category with a sign colour picked from the game's own palette by the brand name.

use crate::build::Projection;
use crate::json::{self, Json};
use sim::map::{door_of, point_in_polygon, BuildingKind, Hours, MapData, PassageKind, Prop, PropKind, Source, Store, StoreCategory, Vec2};
use std::path::{Path, PathBuf};

/// A place belongs to a building this close to it when no footprint holds it, metres.
pub const MATCH_M: f32 = 20.0;
/// Two places of one brand this close are the same store, metres.
pub const SAME_M: f32 = 60.0;

/// A business as a data source gives it.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub lat: f64,
    pub lon: f64,
    pub name: String,
    pub brand: String,
    pub brand_wikidata: String,
    /// `key=value`: `shop=supermarket`, `amenity=fast_food`.
    pub category: String,
    /// OSM `opening_hours` syntax, or empty.
    pub opening_hours: String,
    pub source: Source,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct BrandReport {
    pub places: usize,
    pub stores: usize,
    pub branded: usize,
    pub hours_known: usize,
    pub unmatched: usize,
    pub merged: usize,
    pub from_atp: usize,
    pub dumpsters: usize,
    /// Stores by category name.
    pub by_category: Vec<(&'static str, usize)>,
}

/// Whether an OSM-style `key=value` names a store (a shop, or a food or service amenity).
pub fn is_store_tag(category: &str) -> bool {
    match category.split_once('=') {
        Some(("shop", v)) => !matches!(v, "vacant" | "no"),
        Some(("amenity", v)) => matches!(
            v,
            "restaurant" | "fast_food" | "cafe" | "pub" | "bar" | "biergarten" | "ice_cream" | "pharmacy" | "bank" | "fuel" | "food_court" | "veterinary" | "post_office"
        ),
        _ => false,
    }
}

/// A store from a places database (AllThePlaces, Overture), if it is one (see [`is_store_tag`]).
pub fn from_brand_point(p: &crate::atp::BrandPoint) -> Option<Place> {
    if !is_store_tag(&p.category) {
        return None;
    }
    Some(Place {
        lat: p.lat,
        lon: p.lon,
        name: p.name.clone(),
        brand: p.brand.clone(),
        brand_wikidata: p.brand_wikidata.clone(),
        category: p.category.clone(),
        opening_hours: p.opening_hours.clone(),
        source: Source::Places,
    })
}

/// The Overpass query for every business in the box: shops, food and service amenities, anything branded.
pub fn poi_query((s, w, n, e): (f64, f64, f64, f64)) -> String {
    let bb = format!("{s:.6},{w:.6},{n:.6},{e:.6}");
    format!(
        "[out:json][timeout:60];(nwr[\"shop\"]({bb});\
nwr[\"amenity\"~\"^(restaurant|fast_food|cafe|pub|bar|biergarten|ice_cream|pharmacy|bank|fuel|food_court|veterinary)$\"]({bb});\
nwr[\"brand\"]({bb}););out center tags;"
    )
}

pub fn pois_cache_path(dir: &Path, (s, w, n, e): (f64, f64, f64, f64)) -> PathBuf {
    dir.join(format!("pois_{s:.5}_{w:.5}_{n:.5}_{e:.5}.json"))
}

/// The businesses in `bbox`: from `dir` if saved, else one Overpass query, saved there.
pub fn fetch_pois_cached(bbox: (f64, f64, f64, f64), dir: &Path) -> Result<String, String> {
    let path = pois_cache_path(dir, bbox);
    let b = crate::net::cached(&path, || {
        crate::fetch::overpass(&poi_query(bbox)).or_else(|e| {
            // Overpass down or refusing: the OSM API's map call has the same shops and brands.
            let (s, w, n, ea) = bbox;
            let url = format!("https://api.openstreetmap.org/api/0.6/map?bbox={w:.6},{s:.6},{ea:.6},{n:.6}");
            let xml = crate::net::get(&url, 120).map_err(|e2| format!("{e}; OSM API: {e2}"))?;
            crate::osmxml::to_poi_json(&String::from_utf8_lossy(&xml))
        }).map(|t| t.into_bytes())
    })?;
    String::from_utf8(b).map_err(|e| e.to_string())
}

fn tag<'a>(tags: &'a Json, k: &str) -> &'a str {
    tags.get(k).and_then(|v| v.as_str()).unwrap_or("")
}

/// Parse the POI answer into places. Elements without a position or anything to say what they are are skipped.
pub fn parse_pois(text: &str) -> Result<Vec<Place>, String> {
    let j = json::parse(text)?;
    let els = j.get("elements").and_then(|e| e.as_arr()).ok_or("no elements")?;
    let mut out = Vec::new();
    for e in els {
        let Some(tags) = e.get("tags") else { continue };
        let pos = e.get("center").unwrap_or(e);
        let (Some(lat), Some(lon)) = (pos.get("lat").and_then(|v| v.as_f64()), pos.get("lon").and_then(|v| v.as_f64())) else { continue };
        let (shop, amenity) = (tag(tags, "shop"), tag(tags, "amenity"));
        // A store is a shop, a listed food or service amenity, or a branded place with no other main purpose (lockers,
        // post boxes, chargers, cash machines, offices, hotels, gyms and clinics are not stores).
        let listed = matches!(amenity, "restaurant" | "fast_food" | "cafe" | "pub" | "bar" | "biergarten" | "ice_cream" | "pharmacy" | "bank" | "fuel" | "food_court" | "veterinary" | "post_office");
        let other_purpose = !amenity.is_empty() || ["office", "tourism", "leisure", "healthcare", "man_made", "craft", "club", "vending", "emergency", "public_transport"].iter().any(|k| !tag(tags, k).is_empty());
        if shop.is_empty() && !listed && other_purpose {
            continue;
        }
        if matches!(shop, "vacant" | "no") {
            continue;
        }
        let category = if !shop.is_empty() {
            format!("shop={shop}")
        } else if !amenity.is_empty() {
            format!("amenity={amenity}")
        } else {
            // Branded but neither a shop nor a listed amenity (a hotel, an office, a car dealer): kept only if it
            // has a brand, as "other".
            if tag(tags, "brand").is_empty() {
                continue;
            }
            String::from("shop=yes")
        };
        // Vending machines, ATMs, parking and the like are not stores.
        if matches!(amenity, "atm" | "vending_machine" | "parking" | "charging_station" | "bicycle_parking") {
            continue;
        }
        out.push(Place {
            lat,
            lon,
            name: tag(tags, "name").to_string(),
            brand: tag(tags, "brand").to_string(),
            brand_wikidata: tag(tags, "brand:wikidata").to_string(),
            category,
            opening_hours: tag(tags, "opening_hours").to_string(),
            source: Source::Osm,
        });
    }
    Ok(out)
}

fn day_index(s: &str) -> Option<usize> {
    ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"].iter().position(|d| *d == s)
}

fn minutes(s: &str) -> Option<u16> {
    let (h, m) = s.trim().split_once(':')?;
    let (h, m): (u16, u16) = (h.trim().parse().ok()?, m.trim().parse().ok()?);
    (h <= 48 && m < 60).then_some(h * 60 + m)
}

/// The common forms of OSM `opening_hours`: `24/7`; `Mo-Fr 08:00-20:00; Sa 09:00-18:00; Su off`; day lists
/// (`Sa,Su`), several time ranges a day (the earliest opening to the latest closing is kept), ranges past midnight
/// (`18:00-02:00`). Public-holiday rules are ignored. `None` for anything else, so the category's default is used.
pub fn parse_hours(s: &str) -> Option<Hours> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    if s == "24/7" {
        return Some(Hours::ALWAYS);
    }
    let mut days = [(0u16, 0u16); 7];
    let mut any = false;
    for rule in s.split(';') {
        let rule = rule.trim();
        if rule.is_empty() || rule.starts_with("PH") || rule.starts_with("SH") {
            continue;
        }
        // "Mo-Fr 08:00-20:00" or "08:00-20:00" (every day).
        let (dayspec, times) = match rule.split_once(' ') {
            Some((d, t)) if d.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) => (d.trim_end_matches(':'), t.trim()),
            _ => ("Mo-Su", rule),
        };
        let mut which = [false; 7];
        for part in dayspec.split(',') {
            let part = part.trim();
            if part == "PH" || part == "SH" {
                continue;
            }
            if let Some((a, b)) = part.split_once('-') {
                let (a, b) = (day_index(a)?, day_index(b)?);
                let mut k = a;
                loop {
                    which[k] = true;
                    if k == b {
                        break;
                    }
                    k = (k + 1) % 7;
                }
            } else {
                which[day_index(part)?] = true;
            }
        }
        let span = if times == "off" || times == "closed" {
            (0, 0)
        } else {
            let mut lo = u16::MAX;
            let mut hi = 0u16;
            for r in times.split(',') {
                let (a, b) = r.split_once('-')?;
                let (a, mut b) = (minutes(a)?, minutes(b.trim_end_matches('+'))?);
                if b <= a {
                    b += 1440;
                }
                lo = lo.min(a);
                hi = hi.max(b);
            }
            (lo, hi.min(2880))
        };
        for (d, on) in which.iter().enumerate() {
            if *on {
                days[d] = span;
                any = true;
            }
        }
    }
    any.then_some(Hours { days })
}

/// Turn places into stores in the buildings of `m` (see the module doc). Sets building kinds.
pub fn apply(m: &mut MapData, places: &[Place], proj: &Projection, rep: &mut BrandReport) {
    rep.places += places.len();
    // OSM first, then the others, so a duplicate keeps OSM's name and hours.
    let mut order: Vec<&Place> = places.iter().collect();
    order.sort_by_key(|p| p.source != Source::Osm);
    let mut stores: Vec<(Store, Vec2)> = Vec::new();
    for p in order {
        let (x, y) = proj.project((p.lat, p.lon));
        let at = Vec2::new(x as f32, y as f32);
        if !(at.x >= 0.0 && at.y >= 0.0 && at.x <= m.width && at.y <= m.height) {
            continue;
        }
        // The same store from another source (or mapped twice): same brand, or names that are one another's start
        // ("The Paper Store" and "The Paper Store Of Natick"), within SAME_M. It fills in what the kept one lacks.
        let near = |s: &(Store, Vec2)| (s.1.x - at.x).hypot(s.1.y - at.y) < SAME_M;
        let dup = stores.iter_mut().find(|s| near(s) && same_store(&s.0.brand, &s.0.name, &p.brand, &p.name));
        if let Some((s, _)) = dup {
            if !s.hours_known {
                if let Some(h) = parse_hours(&p.opening_hours) {
                    s.hours = h;
                    s.hours_known = true;
                }
            }
            if s.brand.is_empty() {
                s.brand = p.brand.clone();
            }
            if s.brand_wikidata.is_empty() {
                s.brand_wikidata = p.brand_wikidata.clone();
            }
            rep.merged += 1;
            continue;
        }
        let holder = (0..m.buildings.len()).find(|&bi| point_in_polygon(at, &m.buildings[bi].footprint));
        let building = holder.or_else(|| {
            (0..m.buildings.len())
                .filter(|&bi| !matches!(m.buildings[bi].kind, BuildingKind::House | BuildingKind::Shed | BuildingKind::Garage))
                .map(|bi| (bi, sim::map::dist_to_boundary(&m.buildings[bi].footprint, at)))
                .filter(|(_, d)| *d <= MATCH_M)
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(bi, _)| bi)
        });
        let Some(bi) = building else {
            rep.unmatched += 1;
            continue;
        };
        let (k, v) = p.category.split_once('=').unwrap_or(("shop", "yes"));
        let category = StoreCategory::from_tag(k, v);
        let parsed = parse_hours(&p.opening_hours);
        let name = if p.name.is_empty() { p.brand.clone() } else { p.name.clone() };
        stores.push((
            Store {
                building: bi as u32,
                name,
                brand: p.brand.clone(),
                brand_wikidata: p.brand_wikidata.clone(),
                category,
                hours: parsed.unwrap_or_else(|| category.default_hours()),
                hours_known: parsed.is_some(),
                source: p.source,
            },
            at,
        ));
        rep.from_atp += (p.source != Source::Osm) as usize;
    }
    stores.sort_by(|a, b| a.0.building.cmp(&b.0.building).then(a.0.name.cmp(&b.0.name)));
    m.stores = stores.into_iter().map(|(s, _)| s).collect();
    rep.stores = m.stores.len();
    rep.branded = m.stores.iter().filter(|s| !s.brand.is_empty()).count();
    rep.hours_known = m.stores.iter().filter(|s| s.hours_known).count();
    for s in &m.stores {
        match rep.by_category.iter_mut().find(|(n, _)| *n == s.category.name()) {
            Some(e) => e.1 += 1,
            None => rep.by_category.push((s.category.name(), 1)),
        }
    }
    // Building kinds: a store's building is a shop or a restaurant (the main store decides), unless it is flats with a
    // shop on the ground floor, a school, or already the right kind.
    for bi in 0..m.buildings.len() {
        let st = m.stores_in(bi);
        if st.is_empty() {
            continue;
        }
        let food = st.iter().filter(|s| s.category.serves_food()).count() * 2 > st.len();
        let b = &mut m.buildings[bi];
        match b.kind {
            BuildingKind::Apartments | BuildingKind::School => {}
            _ => {
                let kind = if food { BuildingKind::Restaurant } else { BuildingKind::Shop };
                if b.kind != kind {
                    b.kind = kind;
                    if b.wall == BuildingKind::House.default_wall() || b.wall == BuildingKind::Other.default_wall() {
                        b.wall = kind.default_wall();
                    }
                }
            }
        }
    }
}

/// Lower-case letters and digits only, with the words that vary between sources dropped.
fn norm(s: &str) -> String {
    let s = s.to_lowercase();
    let mut out = String::new();
    for w in s.split(|c: char| !c.is_alphanumeric()) {
        if matches!(w, "" | "the" | "of" | "and" | "inc" | "llc" | "store" | "shop" | "natick" | "framingham") {
            continue;
        }
        out.push_str(w);
    }
    out
}

/// Whether two (brand, name) pairs are the same business: same brand, or one normalised name (or brand) starting
/// the other (at least 4 letters).
pub fn same_store(brand_a: &str, name_a: &str, brand_b: &str, name_b: &str) -> bool {
    if !brand_a.is_empty() && brand_a.eq_ignore_ascii_case(brand_b) {
        return true;
    }
    let a: Vec<String> = [brand_a, name_a].iter().map(|s| norm(s)).filter(|s| s.len() >= 4).collect();
    let b: Vec<String> = [brand_b, name_b].iter().map(|s| norm(s)).filter(|s| s.len() >= 4).collect();
    a.iter().any(|x| b.iter().any(|y| x.starts_with(y.as_str()) || y.starts_with(x.as_str())))
}

/// The main store of a building: the biggest category (supermarket and department stores first), else the first.
pub fn main_store(m: &MapData, bi: usize) -> Option<&Store> {
    let st = m.stores_in(bi);
    st.iter().find(|s| matches!(s.category, StoreCategory::Supermarket | StoreCategory::Department)).or_else(|| st.first())
}

/// Dumpsters behind every store building (by its stores' categories, see [`StoreCategory::dumpsters`]), on the
/// ground beside its back wall, where none stands within 4 m already.
pub fn add_dumpsters(m: &mut MapData, rep: &mut BrandReport) {
    m.build_index();
    let mut add = Vec::new();
    for bi in 0..m.buildings.len() {
        let want: usize = m.stores_in(bi).iter().map(|s| s.category.dumpsters()).sum::<usize>().min(4);
        if want == 0 {
            continue;
        }
        let b = &m.buildings[bi];
        let door = door_of(b, &m.roads);
        let poly = &b.footprint;
        let n = poly.len();
        let sgn = if sim::map::signed_area(poly) > 0.0 { 1.0 } else { -1.0 };
        // The wall facing most away from the door (or from the nearest road).
        let away = door.map(|d| Vec2::new(-d.out.x, -d.out.y)).unwrap_or(Vec2::new(0.0, 1.0));
        let best = (0..n)
            .filter_map(|i| {
                let (a, c) = (poly[i], poly[(i + 1) % n]);
                let len = (c.x - a.x).hypot(c.y - a.y);
                (len >= 3.0).then(|| {
                    let o = Vec2::new((c.y - a.y) / len * sgn, -(c.x - a.x) / len * sgn);
                    (i, len, o, o.x * away.x + o.y * away.y)
                })
            })
            .max_by(|a, b| a.3.total_cmp(&b.3));
        let Some((i, len, o, _)) = best else { continue };
        let (a, c) = (poly[i], poly[(i + 1) % n]);
        let mut placed = 0;
        for k in 0..want {
            let t = (k as f32 + 1.0) / (want as f32 + 1.0);
            let p = Vec2::new(a.x + (c.x - a.x) * t + o.x * 1.6, a.y + (c.y - a.y) * t + o.y * 1.6);
            let _ = len;
            // One the fill (or OSM) already put here counts.
            let near = m.props.iter().any(|q| q.kind == PropKind::Dumpster && (q.pos.x - p.x).hypot(q.pos.y - p.y) < 4.0);
            if near || m.is_blocked(p) || !m.in_bounds(p) || (p.x - m.spawn.x).hypot(p.y - m.spawn.y) < 2.0 {
                continue;
            }
            if m.roads.iter().any(|w| sim::map::dist_to_way(p, w) < w.width * 0.5 + 0.5) {
                continue;
            }
            add.push(Prop { kind: PropKind::Dumpster, pos: p });
            placed += 1;
        }
        rep.dumpsters += placed;
    }
    m.props.extend(add);
}

/// Open the front doors of the stores open on `day` (0 = Monday) at `minute`, and shut those that are not: the
/// gap under a shut door becomes an open doorway and back. For the sandbox and tests, before building the
/// traversal world.
pub fn apply_hours(m: &mut MapData, day: usize, minute: u16) {
    for k in 0..m.interiors.len() {
        let bi = m.interiors[k].building as usize;
        let open = match main_store(m, bi) {
            Some(s) => s.hours.open_at(day, minute),
            None => continue,
        };
        let Some(d) = door_of(&m.buildings[bi], &m.roads) else { continue };
        let b = m.buildings[bi].clone();
        let it = &mut m.interiors[k];
        for p in it.passages.iter_mut() {
            // The building's front door, and every unit's door along the front wall.
            let on_front = sim::map::dist_seg(p.centre(), b.footprint[d.edge], b.footprint[(d.edge + 1) % b.footprint.len()]) < 0.6;
            let front = matches!(p.kind, PassageKind::DoorGap | PassageKind::OpenDoor) && p.gap_w_cm >= 80.0 && on_front;
            if !front {
                continue;
            }
            if open {
                p.kind = PassageKind::OpenDoor;
                p.headroom_m = 2.0;
                p.gap_h_cm = 200.0;
            } else {
                p.kind = PassageKind::DoorGap;
                p.headroom_m = 0.015;
                p.gap_h_cm = 1.5;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn natick() -> (MapData, crate::SourcesReport) {
        let f = crate::usfixtures::find("us-natick-rt9").unwrap();
        let (m, r, _) = crate::usfixtures::build(f, crate::fill::DEFAULT_SEED).unwrap();
        (m, r)
    }

    #[test]
    fn the_natick_chains_are_in_their_buildings_with_the_right_kind_of_inside() {
        let (m, r) = natick();
        m.validate().unwrap();
        let b = &r.brands;
        println!("{b:?}");
        assert!(b.stores >= 25 && b.branded >= 12, "{b:?}");
        assert!(b.from_atp >= 5, "the places databases add stores OSM lacks: {b:?}");
        for (brand, cat) in [("Barnes & Noble", StoreCategory::Books), ("Starbucks", StoreCategory::Cafe), ("The Cheesecake Factory", StoreCategory::Restaurant), ("Crate & Barrel", StoreCategory::Furniture), ("Dick's Sporting Goods", StoreCategory::Sports)] {
            let s = m.stores.iter().find(|s| s.brand == brand).unwrap_or_else(|| panic!("{brand} is a store"));
            assert_eq!(s.category, cat, "{brand}");
            let bk = m.buildings[s.building as usize].kind;
            assert!(matches!(bk, BuildingKind::Shop | BuildingKind::Restaurant), "{brand} is in a shop or restaurant building, not {bk:?}");
        }
        assert!(m.stores.iter().any(|s| s.hours_known), "some hours come from the data");
        // Food: a restaurant building has a kitchen with stores of food; a supermarket unit has stock on its shelves.
        let food_bi = m.stores.iter().find(|s| s.brand == "The Cheesecake Factory").unwrap().building as usize;
        let it = m.interior_of(food_bi).unwrap();
        assert!(it.stashes.iter().any(|s| s.kind == sim::map::StashKind::Restaurant), "a restaurant kitchen");
        assert!(m.interiors.iter().flat_map(|i| &i.stashes).filter(|s| s.kind == sim::map::StashKind::ShopStock).count() >= 20, "shelves of stock");
        // Dumpsters behind the stores.
        assert!(b.dumpsters >= 3, "{b:?}");
        assert!(m.props.iter().filter(|p| p.kind == PropKind::Dumpster).any(|p| sim::map::dist_to_boundary(&m.buildings[food_bi].footprint, p.pos) < 3.0), "one behind the restaurant");
    }

    #[test]
    fn store_doors_stand_open_in_business_hours_and_shut_at_night() {
        let (mut m, _) = natick();
        let front_open = |m: &MapData| m.interiors.iter().flat_map(|i| &i.passages).filter(|p| p.kind == PassageKind::OpenDoor).count();
        apply_hours(&mut m, 2, 13 * 60);
        let day = front_open(&m);
        apply_hours(&mut m, 2, 3 * 60);
        let night = front_open(&m);
        assert!(day >= 5, "doors open by day: {day}");
        assert!(night < day, "fewer at 3 am: {night} vs {day}");
        m.validate().unwrap();
    }

    #[test]
    fn london_hackney_has_its_supermarkets_and_pubs() {
        let m = crate::load_bundled("london-hackney").unwrap();
        assert!(m.stores.len() >= 50, "{} stores", m.stores.len());
        for brand in ["Tesco", "Iceland", "Marks & Spencer"] {
            let s = m.stores.iter().find(|s| s.brand == brand).unwrap_or_else(|| panic!("{brand}"));
            assert_eq!(s.category, StoreCategory::Supermarket, "{brand}");
        }
        assert!(m.stores.iter().filter(|s| s.category == StoreCategory::Bar).count() >= 5, "pubs");
    }

    #[test]
    fn the_same_store_from_two_sources_is_one() {
        assert!(same_store("", "The Paper Store", "Hallmark", "The Paper Store Of Natick"));
        assert!(same_store("Skechers", "Skechers", "", "Skechers Warehouse Outlet"));
        assert!(!same_store("Starbucks", "Starbucks", "Gong Cha", "Gong Cha"));
        assert!(!same_store("", "Bar", "", "Barnes & Noble"), "too short to say");
    }

    #[test]
    fn opening_hours_in_common_forms() {
        let h = parse_hours("Mo-Fr 08:00-20:00; Sa 09:00-18:00; Su off").unwrap();
        assert_eq!(h.days[0], (480, 1200));
        assert_eq!(h.days[5], (540, 1080));
        assert_eq!(h.days[6], (0, 0));
        assert_eq!(parse_hours("24/7"), Some(Hours::ALWAYS));
        let late = parse_hours("Mo-Su 11:00-14:00,17:00-02:00").unwrap();
        assert_eq!(late.days[3], (660, 1560));
        assert!(late.open_at(4, 60), "1 am Friday is still Thursday's late shift");
        let we = parse_hours("Sa,Su 10:00-16:00").unwrap();
        assert_eq!(we.days[0], (0, 0));
        assert_eq!(we.days[6], (600, 960));
        assert_eq!(parse_hours("sunrise-sunset"), None);
        assert_eq!(parse_hours(""), None);
    }
}
