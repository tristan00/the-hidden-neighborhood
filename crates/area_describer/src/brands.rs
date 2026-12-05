
use crate::authority::SourceKind;
use crate::build::Projection;
use crate::osm::{LatLon, Osm};
use crate::scene::{point_in_polygon, BuildingKind, Hours, Scene, Store, StoreCategory, Vec2};

pub const MATCH_M: f32 = 20.0;
pub const SAME_M: f32 = 60.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub lat: f64,
    pub lon: f64,
    pub name: String,
    pub brand: String,
    pub brand_wikidata: String,
    pub category: String,
    pub opening_hours: String,
    pub source: SourceKind,
    pub cuisine: Option<String>,
    pub drive_through: bool,
    pub outdoor_seating: bool,
    pub takeaway: bool,
    pub is_node: bool,
}

pub fn is_store_tag(category: &str) -> bool {
    match category.split_once('=') {
        Some(("shop", v)) => !matches!(v, "vacant" | "no"),
        Some(("amenity", v)) => matches!(
            v,
            "restaurant"
                | "fast_food"
                | "cafe"
                | "pub"
                | "bar"
                | "biergarten"
                | "ice_cream"
                | "pharmacy"
                | "bank"
                | "fuel"
                | "food_court"
                | "veterinary"
                | "post_office"
                | "clinic"
                | "doctors"
                | "dentist"
                | "hospital"
                | "cinema"
                | "theatre"
                | "car_wash"
                | "car_rental"
                | "nightclub"
                | "studio"
                | "library"
        ),
        Some(("office", v)) => !matches!(v, "no" | "vacant"),
        Some(("craft", v)) => v != "no",
        Some(("healthcare", v)) => v != "no",
        Some(("tourism", v)) => matches!(v, "hotel" | "motel" | "hostel" | "guest_house" | "apartment" | "gallery" | "museum"),
        Some(("leisure", v)) => matches!(v, "fitness_centre" | "sports_centre" | "bowling_alley" | "amusement_arcade"),
        Some(("overture", v)) => !v.is_empty() && !matches!(v, "park" | "parking" | "landmark_and_historical_building" | "bridge" | "plaza" | "neighborhood" | "locality" | "residential_building" | "school" | "place_of_worship" | "atm"),
        _ => false,
    }
}

pub fn from_brand_point(p: &crate::atp::BrandPoint) -> Option<Place> {
    if !is_store_tag(&p.category) || (p.category.starts_with("overture=") && p.name.is_empty() && p.brand.is_empty()) {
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
        source: SourceKind::Overture,
        cuisine: None,
        drive_through: false,
        outdoor_seating: false,
        takeaway: false,
        is_node: true,
    })
}

fn clean_cuisine(raw: &str) -> Option<String> {
    let first = raw.split([';', ',']).next()?.trim();
    if first.is_empty() || first.len() > 32 {
        return None;
    }
    Some(first.to_lowercase().replace('_', " "))
}

pub fn pois(osm: &Osm) -> Vec<Place> {
    let middle = |g: &[LatLon]| (g.iter().map(|p| p.0).sum::<f64>() / g.len().max(1) as f64, g.iter().map(|p| p.1).sum::<f64>() / g.len().max(1) as f64);
    let nodes = osm.nodes.iter().map(|n| (&n.tags, n.pos, true));
    let ways = osm.ways.iter().filter(|w| !w.geom.is_empty()).map(|w| (&w.tags, middle(&w.geom), false));
    let relations: Vec<_> = osm.relations.iter().filter(|r| !r.outers.is_empty()).map(|r| {
        let rings = crate::osm::assemble_rings(&r.outers);
        let ring = rings.first().map(Vec::as_slice).unwrap_or(&r.outers[0]);
        (&r.tags, middle(ring), false)
    }).collect();
    let mut out = Vec::new();
    for (tags, (lat, lon), is_node) in nodes.chain(ways).chain(relations) {
        let tag = |k: &str| tags.get(k).map_or("", String::as_str);
        if matches!(tag("shop"), "vacant" | "no") {
            continue;
        }
        let category = ["shop", "amenity", "healthcare", "office", "craft", "tourism", "leisure"]
            .iter()
            .filter_map(|&k| {
                let v = tag(k);
                (!v.is_empty()).then(|| format!("{k}={v}")).filter(|c| is_store_tag(c))
            })
            .next()
            .or_else(|| (!tag("brand").is_empty()).then(|| "shop=yes".to_string()));
        let Some(category) = category else {
            continue;
        };
        out.push(Place {
            lat,
            lon,
            name: tag("name").to_string(),
            brand: tag("brand").to_string(),
            brand_wikidata: tag("brand:wikidata").to_string(),
            category,
            opening_hours: tag("opening_hours").to_string(),
            source: SourceKind::Osm,
            cuisine: clean_cuisine(tag("cuisine")),
            drive_through: tag("drive_through") == "yes",
            outdoor_seating: tag("outdoor_seating") == "yes",
            takeaway: matches!(tag("takeaway"), "yes" | "only"),
            is_node,
        });
    }
    out
}

fn day_index(s: &str) -> Option<usize> {
    ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"].iter().position(|d| *d == s)
}

fn minutes(s: &str) -> Option<u16> {
    let (h, m) = s.trim().split_once(':')?;
    let (h, m): (u16, u16) = (h.trim().parse().ok()?, m.trim().parse().ok()?);
    (h <= 48 && m < 60).then_some(h * 60 + m)
}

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

pub fn apply(m: &mut Scene, places: &[Place], proj: &Projection) {
    let mut order: Vec<&Place> = places.iter().collect();
    order.sort_by_key(|p| p.source != SourceKind::Osm);
    let mut stores: Vec<(Store, Vec2)> = Vec::new();
    for p in order {
        let (x, y) = proj.project((p.lat, p.lon));
        let at = Vec2::new(x as f32, y as f32);
        if !(at.x >= 0.0 && at.y >= 0.0 && at.x <= m.width && at.y <= m.height) {
            continue;
        }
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
            if s.cuisine.is_none() {
                s.cuisine = p.cuisine.clone();
            }
            if s.entrance.is_none() && p.is_node {
                s.entrance = Some(at);
            }
            s.drive_through |= p.drive_through;
            s.outdoor_seating |= p.outdoor_seating;
            s.takeaway |= p.takeaway;
            continue;
        }
        let holder = (0..m.buildings.len()).find(|&bi| point_in_polygon(at, &m.buildings[bi].footprint));
        let building = holder.or_else(|| {
            (0..m.buildings.len())
                .filter(|&bi| !matches!(m.buildings[bi].kind, BuildingKind::House | BuildingKind::Shed | BuildingKind::Garage))
                .map(|bi| (bi, crate::scene::dist_to_boundary(&m.buildings[bi].footprint, at)))
                .filter(|(_, d)| *d <= MATCH_M)
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(bi, _)| bi)
        });
        let Some(bi) = building else {
            continue;
        };
        let (k, v) = p.category.split_once('=').unwrap_or(("shop", "yes"));
        let category = StoreCategory::from_tag(k, v);
        let parsed = parse_hours(&p.opening_hours);
        let name = if p.name.is_empty() { p.brand.clone() } else { p.name.clone() };
        stores.push((
            Store {
                building: bi as u32,
                pos: at,
                name,
                brand: p.brand.clone(),
                brand_wikidata: p.brand_wikidata.clone(),
                category,
                hours: parsed.unwrap_or(Hours::ALWAYS),
                hours_known: parsed.is_some(),
                source: p.source,
                cuisine: p.cuisine.clone(),
                entrance: p.is_node.then_some(at),
                drive_through: p.drive_through,
                outdoor_seating: p.outdoor_seating,
                takeaway: p.takeaway,
            },
            at,
        ));
    }
    stores.sort_by(|a, b| a.0.building.cmp(&b.0.building).then(a.0.name.cmp(&b.0.name)));
    m.stores = stores.into_iter().map(|(s, _)| s).collect();
    for bi in 0..m.buildings.len() {
        let st: Vec<&Store> = m.stores.iter().filter(|s| s.building as usize == bi).collect();
        if st.is_empty() {
            continue;
        }
        let food = st.iter().filter(|s| s.category.serves_food()).count() * 2 > st.len();
        let b = &mut m.buildings[bi];
        match b.kind {
            BuildingKind::Apartments | BuildingKind::School => {}
            _ => {
                b.retype(if food { BuildingKind::Restaurant } else { BuildingKind::Shop });
            }
        }
    }
}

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

pub fn same_store(brand_a: &str, name_a: &str, brand_b: &str, name_b: &str) -> bool {
    if !brand_a.is_empty() && brand_a.eq_ignore_ascii_case(brand_b) {
        return true;
    }
    let a: Vec<String> = [brand_a, name_a].iter().map(|s| norm(s)).filter(|s| s.len() >= 4).collect();
    let b: Vec<String> = [brand_b, name_b].iter().map(|s| norm(s)).filter(|s| s.len() >= 4).collect();
    a.iter().any(|x| b.iter().any(|y| x.starts_with(y.as_str()) || y.starts_with(x.as_str())))
}
