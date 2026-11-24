//! Overture Maps places (<https://overturemaps.org/>), read from the release's places PMTiles.
//!
//! Overture publishes places as GeoParquet on S3 and, for each release, as a PMTiles archive
//! (`tiles.overturemaps.org/<release>/places.pmtiles`, one `place` layer at z14, ~20 GB). The tiles carry the same
//! record per place (id, names, brand, basic_category, taxonomy, confidence, operating_status, sources, ...;
//! nested fields as JSON strings), so the square needs only the PMTiles range reads of [`crate::atp`] (header +
//! root, one leaf directory, one to four tiles) instead of a Parquet/Arrow stack.
//!
//! * [`latest_release`]: `stac.overturemaps.org/catalog.json` (`latest`), cached for a day.
//! * [`fetch`] / [`fetch_cached`]: the places in a box as [`BrandPoint`]s (open places only, with
//!   [`MIN_CONFIDENCE`] or more); byte ranges cached under `<cache_dir>/overture/<release>/`.
//! * [`save_fixture`] / [`load_fixture`]: `overture_<s>_<w>_<n>_<e>.json` (same format as the ATP fixture) + `.txt`.
//!
//! Licence: the places theme has no single licence; each source's applies (most CDLA Permissive 2.0, Foursquare
//! Apache 2.0 with a NOTICE, AllThePlaces CC0). See [`ATTRIBUTION`] and the `source` field of each point.

use crate::atp::{self, BrandPoint, FetchInfo, Run};
use crate::json::{self, Json};
use crate::net;
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime};

pub const CATALOG_URL: &str = "https://stac.overturemaps.org/catalog.json";
pub const ATTRIBUTION: &str = "Overture Maps Foundation, overturemaps.org (places theme); per source: Meta, Microsoft, BrightQuery, Uberall and others CDLA Permissive 2.0, Foursquare Apache 2.0 (NOTICE), AllThePlaces CC0 - https://docs.overturemaps.org/attribution/";
/// Places below this confidence are dropped (Overture's own score of how likely the place exists).
pub const MIN_CONFIDENCE: f64 = 0.5;

/// The latest release (`2026-11-18.0`, ...) from the STAC catalog, cached for a day under `<cache_dir>/overture/`.
pub fn latest_release(cache_dir: &Path) -> Result<String, String> {
    let path = cache_dir.join("overture").join("catalog.json");
    let fresh = std::fs::metadata(&path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| SystemTime::now().duration_since(t).ok())
        .is_some_and(|age| age < atp::LATEST_MAX_AGE);
    if !fresh {
        match net::get_retry(CATALOG_URL, 30, 3) {
            Ok(b) => {
                let text = String::from_utf8(b).map_err(|e| e.to_string())?;
                let rel = parse_catalog(&text)?;
                std::fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
                std::fs::write(&path, &text).map_err(|e| e.to_string())?;
                return Ok(rel);
            }
            Err(e) if !path.exists() => return Err(e),
            Err(e) => eprintln!("mapgen: Overture catalog: {e}; using the cached copy"),
        }
    }
    parse_catalog(&std::fs::read_to_string(&path).map_err(|e| e.to_string())?)
}

/// The `latest` release named by the root STAC catalog.
pub fn parse_catalog(text: &str) -> Result<String, String> {
    let j = json::parse(text)?;
    let rel = j.get("latest").and_then(Json::as_str).ok_or("Overture catalog: no `latest`")?;
    if rel.is_empty() || !rel.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.') {
        return Err(format!("Overture catalog: odd release {rel:?}"));
    }
    Ok(rel.to_string())
}

pub fn pmtiles_url(release: &str) -> String {
    format!("https://tiles.overturemaps.org/{release}/places.pmtiles")
}

/// Overture category (the `taxonomy.primary` leaf, else `basic_category`) -> OSM `key=value`, for the kinds a
/// commercial strip has. [`osm_category`] also maps `*_restaurant` and `*clothing_store`; anything else becomes
/// `overture=<category>`.
pub const CATEGORY_MAP: &[(&str, &str)] = &[
    ("fast_food_restaurant", "amenity=fast_food"),
    ("hot_dog_restaurant", "amenity=fast_food"),
    ("burger_restaurant", "amenity=fast_food"),
    ("sandwich_shop", "amenity=fast_food"),
    ("delicatessen", "shop=deli"),
    ("casual_eatery", "amenity=restaurant"),
    ("restaurant", "amenity=restaurant"),
    ("coffee_shop", "amenity=cafe"),
    ("cafe", "amenity=cafe"),
    ("tea_room", "amenity=cafe"),
    ("bubble_tea_shop", "amenity=cafe"),
    ("juice_bar", "amenity=cafe"),
    ("ice_cream_shop", "amenity=ice_cream"),
    ("dessert_shop", "shop=confectionery"),
    ("bakery", "shop=bakery"),
    ("bar", "amenity=bar"),
    ("pub", "amenity=pub"),
    ("bank_or_credit_union", "amenity=bank"),
    ("bank", "amenity=bank"),
    ("atm", "amenity=atm"),
    ("pharmacy", "amenity=pharmacy"),
    ("gas_station", "amenity=fuel"),
    ("ev_charging_station", "amenity=charging_station"),
    ("parking", "amenity=parking"),
    ("post_office", "amenity=post_office"),
    ("dental_clinic", "amenity=dentist"),
    ("dentist", "amenity=dentist"),
    ("doctor", "amenity=doctors"),
    ("clinic", "amenity=clinic"),
    ("hospital", "amenity=hospital"),
    ("optometry", "shop=optician"),
    ("eyewear_store", "shop=optician"),
    ("movie_theater", "amenity=cinema"),
    ("place_of_worship", "amenity=place_of_worship"),
    ("school", "amenity=school"),
    ("gym", "leisure=fitness_centre"),
    ("fitness_center", "leisure=fitness_centre"),
    ("miniature_golf_course", "leisure=miniature_golf"),
    ("park", "leisure=park"),
    ("hotel", "tourism=hotel"),
    ("grocery_store", "shop=supermarket"),
    ("organic_grocery_store", "shop=supermarket"),
    ("supermarket", "shop=supermarket"),
    ("convenience_store", "shop=convenience"),
    ("department_store", "shop=department_store"),
    ("shopping_mall", "shop=mall"),
    ("fashion_and_apparel_store", "shop=clothes"),
    ("t_shirt_store", "shop=clothes"),
    ("shoe_store", "shop=shoes"),
    ("bookstore", "shop=books"),
    ("flowers_and_gifts_store", "shop=gift"),
    ("gift_shop", "shop=gift"),
    ("party_supply_store", "shop=party"),
    ("toy_store", "shop=toys"),
    ("hobby_shop", "shop=hobby"),
    ("furniture_store", "shop=furniture"),
    ("home_goods_store", "shop=houseware"),
    ("electronics_store", "shop=electronics"),
    ("mobile_phone_store", "shop=mobile_phone"),
    ("jewelry_store", "shop=jewelry"),
    ("cosmetics_store", "shop=cosmetics"),
    ("beauty_salon", "shop=beauty"),
    ("nail_salon", "shop=beauty"),
    ("day_spa", "shop=beauty"),
    ("medical_spa", "shop=beauty"),
    ("hair_salon", "shop=hairdresser"),
    ("barber", "shop=hairdresser"),
    ("tattoo_and_piercing", "shop=tattoo"),
    ("sporting_goods_store", "shop=sports"),
    ("pet_store", "shop=pet"),
    ("pet_groomer", "shop=pet_grooming"),
    ("hardware_store", "shop=hardware"),
    ("video_game_store", "shop=video_games"),
    ("candle_store", "shop=candles"),
    ("dry_cleaning", "shop=dry_cleaning"),
    ("car_dealer", "shop=car"),
    ("auto_repair", "shop=car_repair"),
];

/// The OSM-style category of a place from its `taxonomy.primary` and `basic_category` (see [`CATEGORY_MAP`]).
pub fn osm_category(primary: &str, basic: &str) -> String {
    for c in [primary, basic].into_iter().filter(|c| !c.is_empty()) {
        if let Some((_, v)) = CATEGORY_MAP.iter().find(|(k, _)| *k == c) {
            return v.to_string();
        }
        if c.ends_with("_restaurant") {
            return "amenity=restaurant".into();
        }
        if c.ends_with("clothing_store") {
            return "shop=clothes".into();
        }
    }
    match [primary, basic].into_iter().find(|c| !c.is_empty()) {
        Some(c) => format!("overture={c}"),
        None => String::new(),
    }
}

/// A nested field the tiles carry as a JSON string.
fn nested(props: &[(String, atp::Value)], key: &str) -> Option<Json> {
    props.iter().find(|(k, _)| k == key).and_then(|(_, v)| json::parse(&v.text()).ok())
}

/// One place feature -> a point (None when closed or below [`MIN_CONFIDENCE`]).
pub fn place_point(props: &[(String, atp::Value)], lat: f64, lon: f64) -> Option<BrandPoint> {
    let get = |k: &str| props.iter().find(|(pk, _)| pk == k).map(|(_, v)| v.text()).unwrap_or_default();
    let status = get("operating_status");
    if !status.is_empty() && status != "open" {
        return None;
    }
    let conf = props.iter().find(|(k, _)| k == "confidence").map_or(1.0, |(_, v)| match v {
        atp::Value::F64(c) => *c,
        v => v.text().parse().unwrap_or(1.0),
    });
    if conf < MIN_CONFIDENCE {
        return None;
    }
    let brand = nested(props, "brand");
    let brand_name = brand.as_ref().and_then(|b| b.get("names")).and_then(|n| n.get("primary")).and_then(Json::as_str).unwrap_or("").to_string();
    let wikidata = brand.as_ref().and_then(|b| b.get("wikidata")).and_then(Json::as_str).unwrap_or("").to_string();
    let mut name = get("@name");
    if name.is_empty() {
        name = nested(props, "names").as_ref().and_then(|n| n.get("primary")).and_then(Json::as_str).unwrap_or("").to_string();
    }
    let mut datasets: Vec<String> = nested(props, "sources")
        .as_ref()
        .and_then(|s| {
            s.as_arr().map(|a| {
                // Overture's own entries (confidence and operating-status signals) say nothing about where the place came from.
                a.iter()
                    .filter(|x| x.get("provider").and_then(Json::as_str) != Some("overture"))
                    .filter_map(|x| x.get("dataset").and_then(Json::as_str).map(str::to_string))
                    .collect()
            })
        })
        .unwrap_or_default();
    datasets.sort();
    datasets.dedup();
    Some(BrandPoint {
        lat,
        lon,
        brand: brand_name,
        brand_wikidata: wikidata,
        name,
        category: osm_category(
            nested(props, "taxonomy").as_ref().and_then(|t| t.get("primary")).and_then(Json::as_str).unwrap_or(""),
            &get("basic_category"),
        ),
        opening_hours: String::new(),
        source: format!("overture:{}", if datasets.is_empty() { "unknown".to_string() } else { datasets.join("+") }),
    })
}

/// Fetch the Overture places inside `bbox` (south, west, north, east) from the latest release.
pub fn fetch(bbox: (f64, f64, f64, f64), cache_dir: &Path) -> Result<(Vec<BrandPoint>, FetchInfo), String> {
    let t = Instant::now();
    let release = latest_release(cache_dir)?;
    let url = pmtiles_url(&release);
    let mut info = FetchInfo {
        run: Some(Run { run_id: release.clone(), pmtiles_url: url.clone(), start_time: String::new(), end_time: String::new() }),
        ..Default::default()
    };
    let tiles = atp::read_tiles(&url, &cache_dir.join("overture").join(&release), bbox, &mut info)?;
    atp::note_keys(&tiles, bbox, &mut info);
    let mut points = Vec::new();
    for (xyz, layers) in &tiles {
        for l in layers {
            for f in &l.features {
                for (lat, lon) in atp::owned_points(f, l.extent, *xyz, bbox) {
                    points.extend(place_point(&f.props, lat, lon));
                }
            }
        }
    }
    atp::sort_points(&mut points);
    info.secs = t.elapsed().as_secs_f64();
    Ok((points, info))
}

/// [`fetch`] without the notes.
pub fn fetch_cached(bbox: (f64, f64, f64, f64), cache_dir: &Path) -> Result<Vec<BrandPoint>, String> {
    fetch(bbox, cache_dir).map(|(p, _)| p)
}

/// `overture_<s>_<w>_<n>_<e>.json` and `.txt` in `dir`.
pub fn fixture_paths(dir: &Path, (s, w, n, e): (f64, f64, f64, f64)) -> (PathBuf, PathBuf) {
    let stem = format!("overture_{s:.5}_{w:.5}_{n:.5}_{e:.5}");
    (dir.join(format!("{stem}.json")), dir.join(format!("{stem}.txt")))
}

/// Save the points for `bbox` in `dir` (JSON array as [`atp::to_json`] + a `.txt` note).
pub fn save_fixture(points: &[BrandPoint], info: &FetchInfo, dir: &Path, bbox: (f64, f64, f64, f64)) -> Result<PathBuf, String> {
    let (js, txt) = fixture_paths(dir, bbox);
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let mut v = points.to_vec();
    atp::sort_points(&mut v);
    std::fs::write(&js, atp::to_json(&v)).map_err(|e| e.to_string())?;
    let release = info.run.as_ref().map_or("?", |r| r.run_id.as_str());
    let mut brands: Vec<&str> = v.iter().map(|p| p.brand.as_str()).filter(|b| !b.is_empty()).collect();
    brands.sort();
    brands.dedup();
    let note = format!(
        "source: {ATTRIBUTION}\n\
         release: {release} (latest in {CATALOG_URL})\n\
         archive: {}\n\
         box (s, w, n, e): {:.6}, {:.6}, {:.6}, {:.6}\n\
         read: z{} tiles {} touching the box ({} in the archive), {} point features in them; {} byte ranges, {} from the network ({:.1} kB) in {:.1} s\n\
         kept: open places with confidence >= {MIN_CONFIDENCE}: {} ({} with a brand, {} with brand wikidata); no opening hours in Overture\n\
         brands: {}\n\
         property keys on the places in the box: {}\n",
        pmtiles_url(release),
        bbox.0,
        bbox.1,
        bbox.2,
        bbox.3,
        info.zoom,
        info.tiles,
        info.tiles_present,
        info.features_in_tiles,
        info.reads,
        info.requests,
        info.bytes as f64 / 1e3,
        info.secs,
        v.len(),
        v.iter().filter(|p| !p.brand.is_empty()).count(),
        v.iter().filter(|p| !p.brand_wikidata.is_empty()).count(),
        brands.join("; "),
        info.keys.join(" "),
    );
    std::fs::write(&txt, note).map_err(|e| e.to_string())?;
    Ok(js)
}

pub fn load_fixture(path: &Path) -> Result<Vec<BrandPoint>, String> {
    atp::load_fixture(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::atp::Value;

    #[test]
    fn catalog_and_categories() {
        assert_eq!(parse_catalog(r#"{"type":"Catalog","latest":"2026-11-18.0","links":[]}"#).unwrap(), "2026-11-18.0");
        assert!(parse_catalog(r#"{"latest":"../x"}"#).is_err());
        assert_eq!(pmtiles_url("2026-11-18.0"), "https://tiles.overturemaps.org/2026-11-18.0/places.pmtiles");
        assert_eq!(osm_category("coffee_shop", "coffee_shop"), "amenity=cafe");
        assert_eq!(osm_category("bookstore", "books_music_and_video_store"), "shop=books");
        assert_eq!(osm_category("indian_restaurant", "restaurant"), "amenity=restaurant");
        assert_eq!(osm_category("womens_clothing_store", "fashion_and_apparel_store"), "shop=clothes");
        assert_eq!(osm_category("weight_loss_center", "wellness_service"), "overture=weight_loss_center");
        assert_eq!(osm_category("", "escape_room"), "overture=escape_room");
        assert_eq!(osm_category("", ""), "");
    }

    #[test]
    fn place_properties_become_a_point() {
        let s = |k: &str, v: &str| (k.to_string(), Value::Str(v.to_string()));
        let mut props = vec![
            s("@name", "Starbucks"),
            s("brand", r#"{"names":{"primary":"Starbucks"},"wikidata":"Q37158"}"#),
            s("basic_category", "coffee_shop"),
            s("taxonomy", r#"{"primary":"coffee_shop","hierarchy":["food_and_drink","cafe","coffee_shop"]}"#),
            ("confidence".to_string(), Value::F64(0.93)),
            s("operating_status", "open"),
            s("sources", r#"[{"dataset":"meta","record_id":"1"},{"dataset":"Foursquare"},{"dataset":"meta"},{"dataset":"Overture","provider":"overture"}]"#),
        ];
        let p = place_point(&props, 42.3, -71.38).unwrap();
        assert_eq!((p.brand.as_str(), p.brand_wikidata.as_str(), p.name.as_str()), ("Starbucks", "Q37158", "Starbucks"));
        assert_eq!((p.category.as_str(), p.source.as_str(), p.opening_hours.as_str()), ("amenity=cafe", "overture:Foursquare+meta", ""));
        props[4].1 = Value::F64(0.2);
        assert!(place_point(&props, 42.3, -71.38).is_none());
        props[4].1 = Value::F64(0.9);
        props[5].1 = Value::Str("permanently_closed".into());
        assert!(place_point(&props, 42.3, -71.38).is_none());
    }

    fn natick() -> ((f64, f64, f64, f64), PathBuf) {
        let bbox = crate::build::Projection::with_size(42.2990, -71.3858, 300.0).bbox();
        (bbox, crate::usfixtures::root().join("us-natick-rt9"))
    }

    #[test]
    fn natick_fixture_has_the_known_places() {
        let (bbox, dir) = natick();
        let v = load_fixture(&fixture_paths(&dir, bbox).0).unwrap();
        assert_eq!(v.len(), 42);
        assert_eq!(v.iter().filter(|p| !p.brand.is_empty()).count(), 15);
        // Stores also mapped in OSM (Overpass 2026-11-22; way centres for buildings): Overture is within 30 m.
        for (name, lat, lon, category) in [
            ("The Cheesecake Factory", 42.3000756, -71.3847186, "amenity=restaurant"),
            ("California Pizza Kitchen", 42.3002219, -71.3853855, "amenity=restaurant"),
            ("Dick's Sporting Goods", 42.2980441, -71.3867439, "shop=sports"),
            ("Barnes & Noble", 42.2980627, -71.3863266, "shop=books"),
            ("Starbucks", 42.2980006, -71.3870017, "amenity=cafe"),
        ] {
            let p = v
                .iter()
                .find(|p| p.name == name && ((p.lat - lat) * 111_195.0).hypot((p.lon - lon) * 82_250.0) < 30.0)
                .unwrap_or_else(|| panic!("{name} missing near {lat},{lon}"));
            assert_eq!(p.category, category, "{name}");
            assert!(p.opening_hours.is_empty());
        }
        // A chain Overture names but does not brand, and the one brand with a Wikidata id.
        assert!(v.iter().any(|p| p.name == "The Children's Place" && p.brand.is_empty() && p.category == "shop=clothes"));
        let spirit = v.iter().find(|p| p.brand == "Spirit Halloween").unwrap();
        assert_eq!((spirit.brand_wikidata.as_str(), spirit.source.as_str()), ("Q25212133", "overture:AllThePlaces+BrightQuery"));
    }

    #[test]
    fn natick_fixture_loads_and_is_sorted() {
        let (bbox, dir) = natick();
        let (js, _) = fixture_paths(&dir, bbox);
        let text = std::fs::read_to_string(&js).unwrap();
        let v = load_fixture(&js).unwrap();
        assert!(v.len() >= 20, "{} places", v.len());
        assert!(v.iter().all(|p| (bbox.0..=bbox.2).contains(&p.lat) && (bbox.1..=bbox.3).contains(&p.lon) && p.source.starts_with("overture:")));
        let mut sorted = v.clone();
        atp::sort_points(&mut sorted);
        assert_eq!(sorted, v);
        assert_eq!(atp::to_json(&v), text.replace("\r\n", "\n"));
    }
}

// ------------------------------------------------------------------------------------------------ buildings

/// The release's buildings archive (`building` layer to z14: footprints conflated from OSM, Microsoft and Google
/// ML building footprints and others, with `height`, `num_floors`, `class` where known).
pub fn buildings_url(release: &str) -> String {
    format!("https://tiles.overturemaps.org/{release}/buildings.pmtiles")
}

/// One building footprint from Overture, in lat/lon.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Footprint {
    /// Outer ring, not closed.
    pub ring: Vec<crate::osm::LatLon>,
    pub height_m: Option<f64>,
    pub floors: Option<f64>,
    /// Overture's building class (`house`, `apartments`, `garage`, ...), or empty.
    pub class: String,
    /// Where the geometry came from (`OpenStreetMap`, `Microsoft ML Buildings`, `Google Open Buildings`, ...).
    pub source: String,
    /// Overture's subtype (`residential`, `outbuilding`, `commercial`, ...), roof shape, roof height (m) and roof
    /// material where a source gave them, and where the height came from; empty or `None` otherwise.
    pub subtype: String,
    pub roof_shape: String,
    pub roof_height_m: Option<f64>,
    pub roof_material: String,
    pub facade_material: String,
    pub height_source: String,
}

fn ring_area_deg(r: &[crate::osm::LatLon]) -> f64 {
    (0..r.len()).map(|i| r[i].1 * r[(i + 1) % r.len()].0 - r[(i + 1) % r.len()].1 * r[i].0).sum::<f64>().abs() / 2.0
}

/// The buildings whose centroid lies in `bbox` (south, west, north, east), from the latest release's buildings
/// archive. A building cut by a tile edge appears in each tile; the largest piece (by `id`) is kept.
pub fn fetch_buildings(bbox: (f64, f64, f64, f64), cache_dir: &Path) -> Result<Vec<Footprint>, String> {
    let release = latest_release(cache_dir)?;
    let url = buildings_url(&release);
    let mut info = FetchInfo::default();
    let tiles = atp::read_tiles(&url, &cache_dir.join("overture-buildings").join(&release), bbox, &mut info)?;
    let (s, w, n, e) = bbox;
    let mut by_id: std::collections::BTreeMap<String, Footprint> = std::collections::BTreeMap::new();
    for ((x, y, z), layers) in &tiles {
        for l in layers.iter().filter(|l| l.name == "building") {
            let ext = l.extent.max(1) as f64;
            for f in &l.features {
                let Some(outer) = f.rings.first() else { continue };
                let ring: Vec<crate::osm::LatLon> =
                    outer.iter().map(|&(px, py)| atp::tile_latlon(*x as f64 + px as f64 / ext, *y as f64 + py as f64 / ext, *z)).collect();
                if ring.len() < 3 {
                    continue;
                }
                let k = ring.len() as f64;
                let (clat, clon) = (ring.iter().map(|p| p.0).sum::<f64>() / k, ring.iter().map(|p| p.1).sum::<f64>() / k);
                if !((s..=n).contains(&clat) && (w..=e).contains(&clon)) {
                    continue;
                }
                let prop = |key: &str| f.props.iter().find(|(k, _)| k == key).map(|(_, v)| v.text());
                if std::env::var("MAPGEN_DEBUG_OVERTURE_KEYS").is_ok() {
                    eprintln!("overture-keys: {:?}", f.props.iter().map(|(k, v)| format!("{k}={}", v.text())).collect::<Vec<_>>());
                }
                if prop("is_underground").is_some_and(|v| v == "yes" || v == "true") {
                    continue;
                }
                let num = |key: &str| prop(key).and_then(|v| v.parse::<f64>().ok()).filter(|v| v.is_finite() && *v > 0.0);
                let fp = Footprint {
                    ring,
                    height_m: num("height"),
                    floors: num("num_floors"),
                    class: prop("class").unwrap_or_default(),
                    source: prop("@geometry_source").unwrap_or_default(),
                    subtype: prop("subtype").unwrap_or_default(),
                    roof_shape: prop("roof_shape").unwrap_or_default(),
                    roof_height_m: num("roof_height"),
                    roof_material: prop("roof_material").unwrap_or_default(),
                    facade_material: prop("facade_material").unwrap_or_default(),
                    height_source: prop("@height_source").unwrap_or_default(),
                };
                let id = prop("id").unwrap_or_else(|| format!("{x}/{y}/{}", f.id));
                match by_id.get(&id) {
                    Some(old) if ring_area_deg(&old.ring) >= ring_area_deg(&fp.ring) => {}
                    _ => {
                        by_id.insert(id, fp);
                    }
                }
            }
        }
    }
    Ok(by_id.into_values().collect())
}

/// Add to `osm` (as building ways) the footprints no OSM building already covers: a footprint whose centroid is
/// inside an OSM building, or that holds an OSM building's centroid, is that building. Returns how many were added.
pub fn add_missing_buildings(osm: &mut crate::osm::Osm, fps: &[Footprint]) -> usize {
    use crate::osm::{LatLon, OsmWay};
    fn centroid(r: &[LatLon]) -> LatLon {
        let k = r.len() as f64;
        (r.iter().map(|p| p.0).sum::<f64>() / k, r.iter().map(|p| p.1).sum::<f64>() / k)
    }
    fn inside((la, lo): LatLon, r: &[LatLon]) -> bool {
        let mut c = false;
        let mut j = r.len() - 1;
        for i in 0..r.len() {
            let ((yi, xi), (yj, xj)) = (r[i], r[j]);
            if (yi > la) != (yj > la) && lo < (xj - xi) * (la - yi) / (yj - yi) + xi {
                c = !c;
            }
            j = i;
        }
        c
    }
    fn bbox(r: &[LatLon]) -> (f64, f64, f64, f64) {
        r.iter().fold((f64::MAX, f64::MAX, f64::MIN, f64::MIN), |b, p| (b.0.min(p.0), b.1.min(p.1), b.2.max(p.0), b.3.max(p.1)))
    }
    let mut existing: Vec<(Vec<LatLon>, (f64, f64, f64, f64), LatLon)> = Vec::new();
    let is_building = |t: &crate::osm::Tags| t.get("building").is_some_and(|v| v != "no");
    for w in osm.ways.iter().filter(|w| is_building(&w.tags) && w.geom.len() >= 3) {
        existing.push((w.geom.clone(), bbox(&w.geom), centroid(&w.geom)));
    }
    for r in osm.relations.iter().filter(|r| is_building(&r.tags)) {
        for o in r.outers.iter().filter(|o| o.len() >= 3) {
            existing.push((o.clone(), bbox(o), centroid(o)));
        }
    }
    let mut next_id = -1i64;
    let mut added = 0;
    for fp in fps {
        let c = centroid(&fp.ring);
        let fb = bbox(&fp.ring);
        let covered = existing.iter().any(|(r, b, ec)| {
            let overlap = b.0 <= fb.2 && fb.0 <= b.2 && b.1 <= fb.3 && fb.1 <= b.3;
            overlap && (inside(c, r) || inside(*ec, &fp.ring))
        });
        if covered {
            continue;
        }
        let mut tags = crate::osm::Tags::new();
        tags.insert("building".into(), if fp.class.is_empty() { "yes".into() } else { fp.class.clone() });
        if let Some(h) = fp.height_m {
            tags.insert("height".into(), format!("{h:.1}"));
        }
        if let Some(f) = fp.floors {
            tags.insert("building:levels".into(), format!("{f}"));
        }
        for (k, v) in [("roof:shape", &fp.roof_shape), ("roof:material", &fp.roof_material), ("building:material", &fp.facade_material), ("overture:subtype", &fp.subtype), ("overture:height_source", &fp.height_source)] {
            if !v.is_empty() {
                tags.insert(k.into(), v.clone());
            }
        }
        if let Some(h) = fp.roof_height_m {
            tags.insert("roof:height".into(), format!("{h:.1}"));
        }
        tags.insert("source".into(), format!("Overture ({})", fp.source));
        // An OSM area is a closed way (first point repeated); a vector-tile ring is not.
        let mut geom = fp.ring.clone();
        if geom.first() != geom.last() {
            geom.push(geom[0]);
        }
        osm.ways.push(OsmWay { id: next_id, tags, geom });
        existing.push((fp.ring.clone(), fb, c));
        next_id -= 1;
        added += 1;
    }
    added
}

#[cfg(test)]
mod building_tests {
    use super::*;
    use crate::osm::{Osm, OsmWay, Tags};

    fn square(lat: f64, lon: f64, d: f64) -> Vec<crate::osm::LatLon> {
        vec![(lat, lon), (lat, lon + d), (lat + d, lon + d), (lat + d, lon)]
    }

    #[test]
    fn only_footprints_osm_lacks_are_added() {
        let mut tags = Tags::new();
        tags.insert("building".into(), "house".into());
        let mut osm = Osm { nodes: vec![], ways: vec![OsmWay { id: 1, tags, geom: square(10.0, 20.0, 0.0001) }], relations: vec![] };
        let same = Footprint { ring: square(10.00001, 20.00001, 0.00008), height_m: None, floors: None, class: String::new(), source: "OpenStreetMap".into(), ..Default::default() };
        let missing = Footprint { ring: square(10.001, 20.001, 0.0001), height_m: Some(7.5), floors: Some(2.0), class: "house".into(), source: "Microsoft ML Buildings".into(), ..Default::default() };
        assert_eq!(add_missing_buildings(&mut osm, &[same, missing]), 1);
        let w = osm.ways.last().unwrap();
        assert!(w.id < 0);
        assert_eq!(w.geom.first(), w.geom.last(), "a closed way, as OSM areas are");
        assert_eq!(w.tags.get("building").map(String::as_str), Some("house"));
        assert_eq!(w.tags.get("height").map(String::as_str), Some("7.5"));
        assert_eq!(w.tags.get("building:levels").map(String::as_str), Some("2"));
    }
}
