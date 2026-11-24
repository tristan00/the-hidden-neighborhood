//! The US test neighbourhoods: three suburbs of different kinds, each with every source the game uses
//! there saved under `crates/mapgen/fixtures/us/<name>/` so tests and the comparison pages work offline.
//!
//! `mapgen us-fetch` downloads them (OSM, parcels, NAIP, USGS 3DEP LiDAR); `mapgen us-compare` writes the yard-by-yard
//! comparison pages under `docs/maps/us/`.

use crate::{aerial, build::Projection, fetch, lidar, ortho, parcels, MapgenError, Sources, SourcesReport};
use sim::map::MapData;
use std::path::{Path, PathBuf};

pub struct UsFixture {
    pub name: &'static str,
    pub title: &'static str,
    /// What kind of suburb it is, and why it is in the set.
    pub kind: &'static str,
    pub lat: f64,
    pub lon: f64,
    pub size: f64,
    /// A residential suburb (the yard, lot and fence checks apply); else a commercial strip (the store checks do).
    pub residential: bool,
}

pub const US_FIXTURES: &[UsFixture] = &[
    UsFixture {
        name: "us-arlington-ma",
        title: "Arlington, Massachusetts",
        kind: "older streetcar suburb: irregular lots on curving streets, big old trees, a few pools (NAIP 0.3 m)",
        lat: 42.4127,
        lon: -71.1630,
        size: 300.0,
        residential: true,
    },
    UsFixture {
        name: "us-framingham-ma",
        title: "Framingham, Massachusetts",
        kind: "newer cul-de-sacs: large wooded lots, pools, long driveways (NAIP 0.3 m)",
        lat: 42.2800,
        lon: -71.4560,
        size: 300.0,
        residential: true,
    },
    UsFixture {
        name: "us-bayview-wi",
        title: "Bay View, Milwaukee, Wisconsin",
        kind: "dense grid: narrow deep lots, back alleys, detached garages (NAIP 0.6 m, no assessor storeys)",
        lat: 42.9930,
        lon: -87.8960,
        size: 300.0,
        residential: true,
    },
    UsFixture {
        name: "us-natick-rt9",
        title: "Route 9 by the Natick Mall, Massachusetts",
        kind: "commercial strip: chain stores, restaurants and a mall behind big parking lots (for brands; NAIP 0.3 m)",
        lat: 42.2990,
        lon: -71.3858,
        size: 300.0,
        residential: false,
    },
];

pub fn find(name: &str) -> Option<&'static UsFixture> {
    US_FIXTURES.iter().find(|f| f.name == name)
}

/// `<data_dir>/fixtures/us` (data never lives in the repository; see [`crate::data_dir`]).
pub fn root() -> PathBuf {
    crate::data_dir().join("fixtures").join("us")
}

impl UsFixture {
    pub fn dir(&self) -> PathBuf {
        root().join(self.name)
    }
    pub fn bbox(&self) -> (f64, f64, f64, f64) {
        Projection::with_size(self.lat, self.lon, self.size).bbox()
    }
}

/// Everything loaded for a fixture.
pub struct Loaded {
    pub osm: String,
    pub parcels: Option<Vec<parcels::Parcel>>,
    pub aerial: Option<aerial::Aerial>,
    /// USGS 3DEP points (compact, thinned); `None` where no 3DEP work unit covers the square.
    pub lidar: Option<lidar::Cloud>,
    /// The MassGIS 15 cm leaf-off orthophoto ([`ortho`]) on the same grid as `aerial`; None outside Massachusetts.
    pub fine: Option<aerial::Aerial>,
    /// Businesses: OSM's (saved `pois_*.json`), plus AllThePlaces chain points where saved.
    pub places: Option<Vec<crate::brands::Place>>,
}

/// Read the fixture's sources from `dir` (fetching and saving any that are missing).
pub fn sources(f: &UsFixture, dir: &Path) -> Result<Loaded, MapgenError> {
    let bbox = f.bbox();
    let osm = fetch::fetch_cached_sized(f.lat, f.lon, f.size, dir).map_err(MapgenError::Fetch)?;
    let parcels = match parcels::provider_for(f.lat, f.lon) {
        Some(p) => Some(parcels::parse(p, &parcels::fetch_cached(p, bbox, dir).map_err(MapgenError::Fetch)?).map_err(MapgenError::Parse)?),
        None => None,
    };
    let aerial = Some(aerial::fetch_cached(bbox, f.size, dir).map_err(MapgenError::Fetch)?);
    let proj = Projection::with_size(f.lat, f.lon, f.size);
    let lidar = lidar::for_fixture(bbox, &proj, dir).map_err(MapgenError::Fetch)?;
    let fine = if ortho::covers(f.lat, f.lon) { Some(ortho::fetch_cached(bbox, f.size, dir).map_err(MapgenError::Fetch)?) } else { None };
    let pois = crate::brands::fetch_pois_cached(bbox, dir).map_err(MapgenError::Fetch)?;
    let mut places = crate::brands::parse_pois(&pois).map_err(MapgenError::Parse)?;
    // Chain points from the places databases, where saved for the fixture (AllThePlaces, then Overture).
    for (path, load) in [
        (crate::atp::fixture_paths(dir, bbox).0, crate::atp::load_fixture as fn(&Path) -> Result<Vec<crate::atp::BrandPoint>, String>),
        (crate::overture::fixture_paths(dir, bbox).0, crate::overture::load_fixture),
    ] {
        if path.exists() {
            places.extend(load(&path).map_err(MapgenError::Parse)?.iter().filter_map(crate::brands::from_brand_point));
        }
    }
    let places = Some(places);
    Ok(Loaded { osm, parcels, aerial, lidar, fine, places })
}

/// The map as the photo detections see it: the OSM import plus the lots, before anything from a photo or
/// the fill (what `detect::detect` and `detect_fine::detect` take).
pub fn detection_map(f: &UsFixture, l: &Loaded) -> Result<MapData, MapgenError> {
    let osm = crate::osm::parse(&l.osm).map_err(MapgenError::Parse)?;
    let proj = Projection::with_size(f.lat, f.lon, f.size);
    let (mut m, rep) = crate::build::build_map(f.name, &osm, &proj, crate::region::region_code(f.lat, f.lon), "");
    if let Some(p) = &l.parcels {
        crate::real::apply_lots(&mut m, p, &proj, &rep.height_tagged, &mut Default::default());
    }
    Ok(m)
}

/// Build a fixture's map from its saved sources.
pub fn build(f: &UsFixture, seed: u64) -> Result<(MapData, SourcesReport, Loaded), MapgenError> {
    let l = sources(f, &f.dir())?;
    let (m, r) = crate::build_from_sources(
        f.name,
        f.lat,
        f.lon,
        f.size,
        seed,
        &Sources { overpass: &l.osm, parcels: l.parcels.as_deref(), aerial: l.aerial.as_ref(), lidar: l.lidar.as_ref(), fine: l.fine.as_ref(), places: l.places.as_deref(), buildings: None, street_points: None, fr_buildings: None, ch: None, de: None },
    )?;
    Ok((m, r, l))
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim::map::{AreaKind, FenceMaterial, Source, Vec2, YardKind};

    fn dist_seg(p: Vec2, a: Vec2, b: Vec2) -> f32 {
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let l2 = dx * dx + dy * dy;
        let t = if l2 < 1e-12 { 0.0 } else { (((p.x - a.x) * dx + (p.y - a.y) * dy) / l2).clamp(0.0, 1.0) };
        (p.x - a.x - dx * t).hypot(p.y - a.y - dy * t)
    }

    fn on_a_lot_line(m: &MapData, p: Vec2) -> bool {
        m.lots.iter().any(|l| (0..l.outline.len()).any(|i| dist_seg(p, l.outline[i], l.outline[(i + 1) % l.outline.len()]) < 0.05))
    }

    #[test]
    fn every_fixture_builds_offline_validly_and_deterministically() {
        for f in US_FIXTURES.iter().filter(|f| f.residential) {
            let (a, ra, _) = build(f, 7).unwrap();
            let (b, _, _) = build(f, 7).unwrap();
            assert_eq!(a.content_hash(), b.content_hash(), "{}", f.name);
            a.validate().unwrap();
            assert!(ra.real.lots >= 40, "{}: {} lots", f.name, ra.real.lots);
            assert!(ra.fill.lot_yards >= 30, "{}: {} yards on real lots", f.name, ra.fill.lot_yards);
            assert!(ra.real.trees >= 100, "{}: {} trees from the photo", f.name, ra.real.trees);
            assert!(a.attribution.contains("NAIP") && a.attribution.contains("lot lines"), "{}", a.attribution);
        }
    }

    #[test]
    fn generated_fences_stand_on_real_lot_lines() {
        for f in US_FIXTURES.iter().filter(|f| f.residential) {
            let (m, r, _) = build(f, 7).unwrap();
            assert!(r.fill.lot_fences + r.real.lidar_fences > 20, "{}: {} generated and {} measured fences", f.name, r.fill.lot_fences, r.real.lidar_fences);
            // No OSM fences in these extracts. The LiDAR's fences and hedges come first and stand where they were
            // measured (snapped onto a lot line they run along); every generated one after them is on a lot line.
            assert_eq!(r.build.fences, 0);
            let measured = r.real.lidar_fences + r.real.lidar_hedges;
            assert!(measured > 20, "{}: {measured} fence and hedge lines from LiDAR", f.name);
            let on_lots = m.fences[..measured].iter().filter(|fe| fe.points.iter().all(|p| on_a_lot_line(&m, *p))).count();
            assert!(on_lots * 6 >= measured, "{}: only {on_lots} of {measured} measured fences on lot lines", f.name);
            for (i, fence) in m.fences.iter().enumerate().skip(measured) {
                for p in &fence.points {
                    assert!(on_a_lot_line(&m, *p), "{}: fence {i} point {p:?} is off every lot line: {:?} h {} pts {:?}", f.name, fence.material, fence.height, fence.points);
                }
            }
            let generated = &m.fences[measured..];
            let hedges = generated.iter().filter(|f| f.material == FenceMaterial::Hedge).count();
            assert!(hedges * 2 < generated.len().max(1), "{}: {hedges} of {} generated runs are hedges", f.name, generated.len());
        }
    }

    #[test]
    fn a_photographed_map_invents_no_trees_sheds_or_ponds() {
        for f in US_FIXTURES.iter().filter(|f| f.residential) {
            let (_, r, _) = build(f, 7).unwrap();
            assert_eq!((r.fill.trees, r.fill.sheds, r.fill.garages, r.fill.ponds, r.fill.decks), (0, 0, 0, 0, 0), "{}", f.name);
        }
    }

    #[test]
    fn the_framingham_pools_are_where_the_photo_has_them() {
        // Five back-yard pools are plain in the 2023 photo; each must come out as a pool, in a home's lot, of a pool's size.
        let (m, r, _) = build(find("us-framingham-ma").unwrap(), 7).unwrap();
        assert_eq!(r.real.pools, 5);
        for p in m.yard_objects.iter().filter(|y| y.kind == YardKind::Pool) {
            assert_eq!(p.source, Source::Aerial);
            let n = p.outline.len() as f32;
            let c = Vec2::new(p.outline.iter().map(|q| q.x).sum::<f32>() / n, p.outline.iter().map(|q| q.y).sum::<f32>() / n);
            assert!(m.lots.iter().any(|l| l.residential && crate::features::point_in(c, &l.outline)), "pool at {c:?} is in no home's lot");
            let a = sim::map::signed_area(&p.outline).abs();
            assert!((12.0..=120.0).contains(&a), "pool of {a} m2");
            // Its water blocks walking.
            assert!(m.areas.iter().any(|w| w.kind == AreaKind::Water && w.polygon == p.outline));
        }
    }

    #[test]
    fn assessor_storeys_set_house_heights() {
        let (m, r, _) = build(find("us-arlington-ma").unwrap(), 7).unwrap();
        assert!(r.real.storeys_applied >= 60, "{}", r.real.storeys_applied);
        // Arlington's lots are 1 to 3 storey homes: heights 4 to 10 m.
        let tall = m.buildings.iter().filter(|b| b.height > 10.5).count();
        assert!(tall <= 3, "{tall} buildings over 10.5 m");
    }
}

