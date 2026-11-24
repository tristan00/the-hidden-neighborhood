//! mapgen CLI.
//!   mapgen preview <preset|test-map> <out.png> [seed]
//!   mapgen preview-all <out_dir> [seed]                     (one <preset>.png per preset)
//!   mapgen preview-latlon <lat> <lon> <cache_dir> <out.png>   (fetches from Overpass on a cache miss)
//!   mapgen fetch-city <place name> <cache_dir>               (search answer, map tiles and OSM data for the menu)
//!   mapgen stats <preset|all>                               (counts, fill and routes; `all` prints a markdown table)
//!   mapgen list
//!   mapgen us-fetch <name|all>                              (OSM, parcels and NAIP for the US fixtures; network)
//!   mapgen atp-fetch <lat> <lon> <size_m> <fixture_dir> <cache_dir>      (AllThePlaces chain points; network)
//!   mapgen overture-fetch <lat> <lon> <size_m> <fixture_dir> <cache_dir> (Overture places; network)
//!   mapgen us-stats <name|all>                              (what each source added)
//!   mapgen us-compare <name|all> <out_dir>                  (yard-by-yard pages: generated map next to the photo)
//!   mapgen ortho-fetch <lat> <lon> <size_m> <cache_dir>     (MassGIS 15 cm photo of a square; network on a miss)
//!   mapgen us-fine <name|all> <out_dir> [tile_px] [zoom] [kinds]
//!                                                           (fine detections on the MassGIS photo: counts, a
//!                                                            detections.tsv, a crop gallery per kind and overlay
//!                                                            tiles; FINE_DEBUG=x,y explains pieces near a point)
//!   mapgen us-fine-probe <name> <col,row>...                (pixel features of the fine photo, for tuning)

use mapgen::{build_from_overpass_json_seeded, features, fill::DEFAULT_SEED, load_bundled_seeded, map_for_latlon, png, presets};
use std::path::Path;

fn preview(name: &str, out: &str, seed: u64) -> Result<(), Box<dyn std::error::Error>> {
    let m = load_bundled_seeded(name, seed)?;
    std::fs::write(out, png::preview_png(&m))?;
    println!("wrote {out} (region {}, seed {seed}, map hash {:016x})", m.region, m.content_hash());
    Ok(())
}

fn run(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let a: Vec<&str> = args.iter().map(String::as_str).collect();
    match a.as_slice() {
        ["list"] => {
            for p in presets::PRESETS {
                println!("{}\t{}\t{}, {}", p.name, p.title, p.lat, p.lon);
            }
        }
        ["geocode", query, cache] => {
            // Nominatim, cached and rate-limited like the menu's search. One line per hit: lat, lon, name.
            let (hits, cached) = mapgen::geocode::search(query, Path::new(cache))?;
            for h in &hits {
                println!("{:.6}\t{:.6}\t{}", h.lat, h.lon, h.name);
            }
            eprintln!("{} hit(s){}", hits.len(), if cached { " (cached)" } else { "" });
        }
        ["area-preview", lat, lon, size, cache, out] => {
            // The map the sandbox builds for `--bbox` (the menu's box) round (lat, lon), drawn flat.
            let (la, lo, sz): (f64, f64, f64) = (lat.parse()?, lon.parse()?, size.parse()?);
            let m = mapgen::load_area(mapgen::square_bbox(la, lo, sz), DEFAULT_SEED, Path::new(cache))?;
            std::fs::write(out, png::preview_png(&m))?;
            println!(
                "wrote {out}: {:.0} m, {} buildings, {} roads, {} fences, {} lots, {} yard objects, {} stores, spawn {:.1},{:.1}",
                m.width,
                m.buildings.len(),
                m.roads.len(),
                m.fences.len(),
                m.lots.len(),
                m.yard_objects.len(),
                m.stores.len(),
                m.spawn.x,
                m.spawn.y
            );
        }
        ["overture-buildings", lat, lon, size] => {
            // Counts at each stage of reading Overture's building tiles for a square (diagnostics).
            let (la, lo, sz): (f64, f64, f64) = (lat.parse()?, lon.parse()?, size.parse()?);
            let bbox = mapgen::square_bbox(la, lo, sz);
            let cache = mapgen::cache_dir();
            let release = mapgen::overture::latest_release(&cache)?;
            let mut info = mapgen::atp::FetchInfo::default();
            let tiles = mapgen::atp::read_tiles(&mapgen::overture::buildings_url(&release), &cache.join("overture-buildings").join(&release), bbox, &mut info)?;
            for ((x, y, z), layers) in &tiles {
                for l in layers {
                    let polys = l.features.iter().filter(|f| f.geom_type == 3).count();
                    let with_id = l.features.iter().filter(|f| f.props.iter().any(|(k, _)| k == "id")).count();
                    let ids: std::collections::BTreeSet<u64> = l.features.iter().map(|f| f.id).collect();
                    println!("tile {z}/{x}/{y} layer {}: {} features, {polys} polygons, {with_id} with an id property, {} distinct MVT ids", l.name, l.features.len(), ids.len());
                }
            }
            let fps = mapgen::overture::fetch_buildings(bbox, &cache)?;
            println!("{} footprints with their centroid in the square", fps.len());
        }
        ["sources", lat, lon, rest @ ..] => {
            // Which source covers what for the square round (lat, lon), then the map built from them.
            // `mapgen sources LAT LON [SIZE] [CACHE] [OUT.png]`.
            let (la, lo): (f64, f64) = (lat.parse()?, lon.parse()?);
            let size: f64 = rest.first().map_or(Ok(800.0), |s| s.parse())?;
            let cache = rest.get(1).map_or_else(mapgen::cache_dir, std::path::PathBuf::from);
            let cache = cache.as_path();
            let g = mapgen::gather::gather(la, lo, size, cache)?;
            for n in &g.notes {
                println!("{:<9} {:<26} {:<4} {}", n.kind.name(), n.source, if n.ok { "ok" } else { "--" }, n.detail);
            }
            let (m, r) = mapgen::build_from_sources(&format!("osm_{la:.5}_{lo:.5}"), la, lo, size, DEFAULT_SEED, &g.sources())?;
            let rr = &r.real;
            println!("build: {} buildings imported ({} dropped, {} clipped), {} added from Overture, {} from LiDAR roofs ({} blocks); rows split into homes: {} along lot lines, {} by length, {} homes; {} big houses typed", r.build.buildings, r.build.buildings_dropped, r.build.buildings_clipped, r.overture_buildings_added, r.roof_homes.buildings, r.roof_homes.blocks, rr.split.rows_by_lots, rr.split.rows_by_length, rr.split.units, rr.split.houses_from_other);
            println!(
                "map: {} buildings, {} lots, {} yard objects ({} from the photo: {} pools, {} patios, {} driveways, {} decks, {} beds, {} trampolines, {} sheds), {} trees ({} from the photo, {} heights and {} more from elevation, {} photo crowns dropped, {} young), {} roofs measured, {} storeys from elevation, {} fences ({} from elevation), {} stores",
                m.buildings.len(),
                m.lots.len(),
                m.yard_objects.len(),
                m.yard_objects.iter().filter(|y| y.source == sim::map::Source::Aerial).count(),
                rr.pools,
                rr.patios,
                rr.driveways,
                rr.decks,
                rr.raised_beds + rr.garden_beds,
                rr.trampolines,
                rr.sheds,
                m.trees.len(),
                rr.trees,
                rr.lidar_tree_heights,
                rr.lidar_trees_added,
                rr.lidar_trees_dropped,
                rr.lidar_trees_young,
                rr.lidar_roofs,
                rr.lidar_storeys,
                m.fences.len(),
                rr.lidar_fences,
                m.stores.len()
            );
            // Lot-line fence coverage: of the residential lots' boundary length, the share within 1 m of a fence.
            let near_fence = |q: sim::map::Vec2| {
                m.fences.iter().any(|f| {
                    f.points.windows(2).any(|s| {
                        let (a, b) = (s[0], s[1]);
                        let (dx, dy) = (b.x - a.x, b.y - a.y);
                        let t = (((q.x - a.x) * dx + (q.y - a.y) * dy) / (dx * dx + dy * dy).max(1e-6)).clamp(0.0, 1.0);
                        (a.x + dx * t - q.x).hypot(a.y + dy * t - q.y) <= 1.0
                    })
                })
            };
            let near_road = |q: sim::map::Vec2| {
                m.roads.iter().any(|w| {
                    w.points.windows(2).any(|s| {
                        let (a, b) = (s[0], s[1]);
                        let (dx, dy) = (b.x - a.x, b.y - a.y);
                        let t = (((q.x - a.x) * dx + (q.y - a.y) * dy) / (dx * dx + dy * dy).max(1e-6)).clamp(0.0, 1.0);
                        (a.x + dx * t - q.x).hypot(a.y + dy * t - q.y) <= w.width / 2.0 + 8.0
                    })
                })
            };
            let (mut tot, mut hit, mut btot, mut bhit) = (0usize, 0usize, 0usize, 0usize);
            for l in m.lots.iter().filter(|l| l.residential) {
                let o = &l.outline;
                for i in 0..o.len() {
                    let (a, b) = (o[i], o[(i + 1) % o.len()]);
                    let n = ((b.x - a.x).hypot(b.y - a.y) / 2.0).ceil().max(1.0) as usize;
                    for k in 0..n {
                        let t = (k as f32 + 0.5) / n as f32;
                        let q = sim::map::Vec2::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t);
                        let fenced = near_fence(q) as usize;
                        tot += 1;
                        hit += fenced;
                        if !near_road(q) {
                            btot += 1;
                            bhit += fenced;
                        }
                    }
                }
            }
            let f = &r.fill;
            println!(
                "fill: {} yards ({} real lots), {} houses without a yard, {} lot-line fence runs ({} measured from elevation); residential lot lines fenced: {:.0} % (fronts included), {:.0} % of those more than 8 m from a road",
                f.yards,
                f.lot_yards,
                f.houses_without_yard,
                f.lot_fences,
                f.measured_lot_fences,
                100.0 * hit as f64 / tot.max(1) as f64,
                100.0 * bhit as f64 / btot.max(1) as f64
            );
            println!("bays: {}", r.bays);
            if std::env::var("MAPGEN_DEBUG_BAYS").is_ok() {
                for y in m.yard_objects.iter().filter(|y| y.kind == sim::map::YardKind::Bay).take(12) {
                    let c = y.outline.iter().fold((0.0, 0.0), |a, p| (a.0 + p.x / 4.0, a.1 + p.y / 4.0));
                    println!("  bay at {:.1},{:.1} h {:.1}", c.0, c.1, y.height_m);
                }
            }
            println!("planting: {} shrubs and {} flower boxes round {} houses", r.planting.shrubs, r.planting.flower_boxes, r.planting.houses);
            println!("street furniture: {:?}", r.furniture); println!("BD TOPO: {:?}", r.real.fr); println!("photo shifted by ({:.1}, {:.1}) m", r.real.aerial_shift_m.0, r.real.aerial_shift_m.1); { use sim::map::Source as S; let t = |k: S| m.trees.iter().filter(|x| x.source == k).count(); let f = |k: S| m.fences.iter().filter(|x| x.source == k).map(|x| x.length()).sum::<f32>(); println!("sources: trees {} mapped, {} photo, {} LiDAR, {} generated ({} heights measured); fences {:.0} m mapped, {:.0} m measured, {:.0} m generated", t(S::Osm), t(S::Aerial), t(S::Lidar), t(S::Generated), m.trees.iter().filter(|x| x.height_measured).count(), f(S::Osm), f(S::Lidar), f(S::Generated)); } println!("streets: {} of {} roads measured on the photo, mean width {:.1} -> {:.1} m, {} with sidewalks ({} on one side only)", r.streets.measured, r.streets.roads, r.streets.width_before, r.streets.width_after, r.streets.with_walk, r.streets.one_sided_walk); println!("ground: {} woodland pieces from elevation, {} paved pieces from the photo", r.real.lidar_wood_areas, r.real.paved_areas); println!("homes: {} two-part homes joined, {} common outbuildings, {} duplicate buildings dropped", r.real.halves_joined, r.real.common_outbuildings, r.real.duplicate_buildings); println!("elevation shifted onto the footprints by ({:.2}, {:.2}) m", r.real.lidar_shift_m.0, r.real.lidar_shift_m.1); println!("parcel lots shifted onto the LiDAR fences by ({:.2}, {:.2}) m", r.real.lot_shift_m.0, r.real.lot_shift_m.1); println!("photo hot tubs and decks the LiDAR rejected: {}; from the LiDAR: {} sheds, {} decks, {} above-ground pools, {} platforms gone by the photo", r.real.lidar_yard_objects_dropped, r.real.lidar_sheds_added, r.real.lidar_decks_added, r.real.lidar_above_ground_pools, r.real.lidar_platforms_gone);
            // MAPGEN_DEBUG_AT=x,y: what stands within 1.5 m of a map point.
            if let Some((x, y)) = std::env::var("MAPGEN_DEBUG_AT").ok().and_then(|v| v.split_once(',').and_then(|(a, b)| Some((a.parse::<f32>().ok()?, b.parse::<f32>().ok()?)))) {
                let q = sim::map::Vec2::new(x, y);
                for (i, f) in m.fences.iter().enumerate() {
                    let d = f.points.windows(2).map(|w| sim::map::dist_seg(q, w[0], w[1])).fold(f32::MAX, f32::min);
                    if d < 1.5 {
                        println!("  fence {i}: {:?} h {:.2} top {:.0} cm see {:.0} cm, {:.2} m away, {:?}", f.material, f.height, f.top_width_cm, f.see_through_cm, d, f.points);
                    }
                }
                for y in m.yard_objects.iter().filter(|o| sim::map::point_in_polygon(q, &o.outline) || sim::map::dist_to_boundary(&o.outline, q) < 1.5) {
                    println!("  yard object {:?} h {:.2} {:?}", y.kind, y.height_m, y.source);
                }
                for (i, b) in m.buildings.iter().enumerate().filter(|(_, b)| sim::map::dist_to_boundary(&b.footprint, q) < 1.5 || sim::map::point_in_polygon(q, &b.footprint)) {
                    println!("  building {i}: {:?} {:?} h {:.1} roof {:?} rise {:.1} tile {} metal {} storeys {} inside {} footprint {:?}", b.kind, b.wall, b.height, b.roof.shape, b.roof.rise_m, b.roof.clay_tile, b.roof.metal, b.storeys, sim::map::point_in_polygon(q, &b.footprint), b.footprint);
                }
            }
            if std::env::var("MAPGEN_DEBUG_YARD").is_ok() {
                for y in m.yard_objects.iter().filter(|y| y.source != sim::map::Source::Generated) {
                    let n = y.outline.len().max(1) as f32;
                    let c = y.outline.iter().fold((0.0f32, 0.0f32), |a, p| (a.0 + p.x / n, a.1 + p.y / n));
                    println!("  yard {:?} {:?} at ({:.1},{:.1}) {:.0} m2", y.kind, y.source, c.0, c.1, sim::map::signed_area(&y.outline).abs());
                }
            }
            if std::env::var("MAPGEN_DEBUG_ROADS").is_ok() {
                let ws: Vec<String> = m.roads.iter().map(|w| format!("{:.1}/{:.1}/{:.1}{} ({:.0},{:.0})..({:.0},{:.0})", w.width, w.verge_m, w.walk_m, match w.walk_sides { sim::map::WalkSides::Both => "", sim::map::WalkSides::Left => "L", sim::map::WalkSides::Right => "R" }, w.points[0].x, w.points[0].y, w.points[w.points.len() - 1].x, w.points[w.points.len() - 1].y)).collect();
                println!("  roads w/verge/walk: {}  alleys {}", ws.join(" "), m.alleys.len());
            }
            {
                use sim::map::{FenceMaterial as F, WallKind as W};
                let mats = [F::Wood, F::ChainLink, F::Metal, F::Brick, F::Stone, F::Hedge];
                let fences: Vec<String> = mats
                    .iter()
                    .map(|k| {
                        let fs: Vec<&sim::map::Fence> = m.fences.iter().filter(|f| f.material == *k).collect();
                        let at = fs.iter().max_by(|a, b| a.length().total_cmp(&b.length())).map_or(String::new(), |f| format!(" (longest at {:.0},{:.0})", f.points[0].x, f.points[0].y));
                        format!("{:?} {} = {:.0} m{}", k, fs.len(), fs.iter().map(|f| f.length()).sum::<f32>(), at)
                    })
                    .collect();
                println!("fences: {}", fences.join(", "));
                let walls = [W::Brick, W::Wood, W::Plaster, W::Stone, W::Concrete, W::Glass, W::Metal];
                let homes: Vec<String> = walls
                    .iter()
                    .map(|k| format!("{:?} {}", k, m.buildings.iter().filter(|b| matches!(b.kind, sim::map::BuildingKind::House | sim::map::BuildingKind::Terrace) && b.wall == *k).count()))
                    .collect();
                println!("home walls: {}", homes.join(", "));
                println!("clay tile roofs: {} of {} buildings ({} roofs seen in the photo)", m.buildings.iter().filter(|b| b.roof.clay_tile).count(), m.buildings.len(), r.real.roofs_seen);
                {
                    use sim::map::BuildingKind as K;
                    let kinds = [K::House, K::Terrace, K::Apartments, K::Shop, K::School, K::Restaurant, K::Shed, K::Garage, K::Other];
                    let ks: Vec<String> = kinds
                        .iter()
                        .map(|k| {
                            let bs: Vec<&sim::map::Building> = m.buildings.iter().filter(|b| b.kind == *k).collect();
                            let mut areas: Vec<f32> = bs.iter().map(|b| sim::map::signed_area(&b.footprint).abs()).collect();
                            areas.sort_by(|a, b| a.total_cmp(b));
                            format!("{:?} {} (median {:.0} m2)", k, bs.len(), areas.get(areas.len() / 2).copied().unwrap_or(0.0))
                        })
                        .collect();
                    println!("building kinds: {}", ks.join(", "));
                    if std::env::var("MAPGEN_DEBUG_TERRACE").is_ok() {
                        for b in m.buildings.iter().filter(|b| b.kind == K::Terrace).take(4) {
                            println!("  terrace {:?} area {:.1} h {:.1}", &b.footprint[..b.footprint.len().min(4)], sim::map::signed_area(&b.footprint).abs(), b.height);
                        }
                    }
                }
                let cars: Vec<&sim::map::YardObject> = m.yard_objects.iter().filter(|y| y.kind == sim::map::YardKind::Car).collect();
                let at = |y: &sim::map::YardObject| {
                    let (lo, hi) = sim::map::bbox(&y.outline);
                    format!("{:.1},{:.1}", (lo.x + hi.x) * 0.5, (lo.y + hi.y) * 0.5)
                };
                println!(
                    "generated drives (to streets and alleys): {}, alleys {}",
                    m.yard_objects.iter().filter(|y| y.kind == sim::map::YardKind::Driveway && y.source == sim::map::Source::Generated).count(),
                    m.alleys.len()
                );
                println!("cars: {} ({})", cars.len(), cars.iter().take(3).map(|y| at(y)).collect::<Vec<_>>().join(" "));
            }
            if let Some(out) = rest.get(2) {
                std::fs::write(out, png::preview_png(&m))?;
                println!("wrote {out}");
            }
        }
        ["survey", lat, lon] => {
            // One place's survey record (what the sources measured), to stdout.
            let (la, lo): (f64, f64) = (lat.parse()?, lon.parse()?);
            let meta = mapgen::survey::PlaceMeta { id: format!("pt_{la:.5}_{lo:.5}"), lat: la, lon: lo, ..Default::default() };
            println!("{}", mapgen::survey::survey_place(&meta, 300.0, &mapgen::cache_dir())?);
        }
        ["survey-plan", geonames, out] => {
            // A place list (candidate spots round cities per country) from the GeoNames cities15000.txt dump.
            let places = mapgen::survey::plan(&std::fs::read_to_string(geonames)?, mapgen::survey::QUOTAS, 20261123);
            let mut text = String::from(mapgen::survey::LIST_HEADER);
            for p in &places {
                text.push_str("\n");
                text.push_str(&mapgen::survey::list_line(p));
            }
            text.push_str("\n");
            std::fs::write(out, text)?;
            println!("wrote {out}: {} candidates", places.len());
        }
        ["survey-stats", list, out] => {
            // homes.csv (one row per home, with its place's covariates) and summary.csv (one row per place).
            let centres = mapgen::survey::read_list(&std::fs::read_to_string(list)?).into_iter().map(|p| (p.id.clone(), (p.centre_lat, p.centre_lon, p.city_pop))).collect();
            let (places, homes) = mapgen::survey_stats::write_tables(Path::new(out), &centres)?;
            println!("survey tables: {places} places, {homes} homes");
        }
        ["survey-covariates", out] => {
            // Climate (everywhere) and census (US) covariates for every surveyed place that has none yet.
            let (written, had, uncovered, failed) = mapgen::covariates::run(Path::new(out))?;
            println!("covariates: {written} written, {had} already there, {uncovered} without census coverage, {failed} failed");
        }
        ["survey-run", list, out, rest @ ..] => {
            // Survey every place in a list (CSV: id,lat,lon,country,admin1,city) into OUT/places/, resumable.
            let workers = rest.iter().find_map(|a| a.strip_prefix("--workers=")).map_or(Ok(2), |v| v.parse())?;
            let keep = rest.contains(&"--keep-cache");
            let places = mapgen::survey::read_list(&std::fs::read_to_string(list)?);
            let check = !rest.contains(&"--no-check");
            let (done, skipped, failed) = mapgen::survey::run_list(&places, Path::new(out), 300.0, workers, keep, check)?;
            println!("survey: {} places: {done} surveyed, {skipped} already done, {failed} failed", places.len());
        }
        ["aerial", lat, lon, size, cache, out] => {
            // The NAIP photo (Planetary Computer, keyless) of the same box as `area-preview`, north up, as a PNG.
            let (la, lo, sz): (f64, f64, f64) = (lat.parse()?, lon.parse()?, size.parse()?);
            let a = mapgen::aerial::fetch_cached(mapgen::square_bbox(la, lo, sz), sz, Path::new(cache))?;
            std::fs::write(out, png::encode_png_rgb(a.w, a.h, &a.rgb))?;
            println!("wrote {out}: {} x {} px, {:.2} m/px, NAIP {} ({})", a.w, a.h, a.m_per_px(), a.date, a.items);
        }
        ["gamify", lat, lon, rest @ ..] => {
            // Both phases for the square round (lat, lon): the map from every source, then the people, their homes,
            // things, cars and weeks. `mapgen gamify LAT LON [--size M] [--when "YYYY-MM-DD HH:MM"] [--residents N]
            // [--garden]`; prints phase 2's report.
            let (la, lo): (f64, f64) = (lat.parse()?, lon.parse()?);
            let opt = |k: &str| rest.iter().position(|a| *a == k).and_then(|i| rest.get(i + 1)).copied();
            let size: f64 = opt("--size").map_or(Ok(300.0), |s| s.parse())?;
            let when = mapgen::gamify::When::parse(opt("--when").unwrap_or("2026-05-16 14:00"))?;
            let residents: usize = opt("--residents").map_or(Ok(5), |s| s.parse())?;
            let stage = if rest.contains(&"--garden") { mapgen::gamify::Stage::GardenSit } else { mapgen::gamify::Stage::Life };
            let t0 = std::time::Instant::now();
            let (mut m, r) = mapgen::load_area_report(mapgen::square_bbox(la, lo, size), DEFAULT_SEED, &mapgen::cache_dir())?;
            println!("phase 1: {} buildings, {} lots ({} real), {} yard objects, in {:.1} s", m.buildings.len(), m.lots.len(), r.real.lots, m.yard_objects.len(), t0.elapsed().as_secs_f64());
            let t1 = std::time::Instant::now();
            let o = mapgen::gamify::Options { lat: la, lon: lo, when, residents, seed: DEFAULT_SEED, stage, days: 7 };
            let g = mapgen::gamify::gamify(&mut m, r.real.lots, &o)?;
            println!("phase 2 in {:.1} s:", t1.elapsed().as_secs_f64());
            for line in &g.report {
                println!("  {line}");
            }
        }
        ["preview", name, out] => preview(name, out, DEFAULT_SEED)?,
        ["preview", name, out, seed] => preview(name, out, seed.parse()?)?,
        ["preview-all", dir] | ["preview-all", dir, _] => {
            let seed = if let ["preview-all", _, s] = a.as_slice() { s.parse()? } else { DEFAULT_SEED };
            std::fs::create_dir_all(dir)?;
            for p in presets::PRESETS {
                preview(p.name, &format!("{dir}/{}.png", p.name), seed)?;
            }
        }
        ["preview-latlon", lat, lon, cache, out] => {
            let m = map_for_latlon(lat.parse()?, lon.parse()?, Path::new(cache))?;
            std::fs::write(out, png::preview_png(&m))?;
            println!("wrote {out} (map hash {:016x})", m.content_hash());
        }
        ["fetch", lat, lon, out] => {
            // Fetch (Overpass, then OSM API fallback) into a temp cache dir and copy to `out`.
            let (la, lo): (f64, f64) = (lat.parse()?, lon.parse()?);
            let dir = Path::new(out).parent().unwrap_or(Path::new(".")).join(".fetch-cache");
            let text = mapgen::fetch::fetch_cached(la, lo, &dir)?;
            std::fs::write(out, text)?;
            println!("wrote {out}");
        }
        ["fetch-city", query, cache] => {
            // Save everything the menu needs for a city: the search answer, the map tiles and the OSM data
            // under them (what `fixtures/` holds, so the menu works offline).
            let dir = Path::new(cache);
            let (hits, _) = mapgen::geocode::search(query, dir)?;
            let hit = hits.first().ok_or("no place by that name")?;
            let view = mapgen::tiles::View::city(hit.lat, hit.lon);
            for (x, y) in view.tiles() {
                mapgen::tiles::fetch_tile(dir, view.zoom, x, y)?;
            }
            let text = mapgen::fetch::fetch_area(view.bbox(), dir)?;
            println!("{}: {} tiles, {} bytes of OSM data for {:?}", hit.name, view.tiles().len(), text.len(), view.bbox());
        }
        ["stats", "all"] => {
            println!("| preset | yards | min entrances | gaps | holes (dug) | climbables (pipes + trees) | roof gaps |");
            println!("|---|---|---|---|---|---|---|");
            for p in presets::PRESETS {
                let mut m = load_bundled_seeded(p.name, DEFAULT_SEED)?;
                m.build_index();
                let f = features::summary(&m);
                println!(
                    "| {} | {} | {} | {} | {} ({}) | {} ({} + {}) | {} |",
                    p.name, f.yards, f.min_entrances, f.gaps, f.holes, f.dug_holes, f.climbables, f.pipes, f.trees, f.roof_gaps
                );
            }
        }
        ["stats", name] => {
            let p = presets::find(name).ok_or("unknown preset")?;
            let (m, r, f) = build_from_overpass_json_seeded(p.name, p.lat, p.lon, &presets::osm_json(p)?, DEFAULT_SEED)?;
            println!("{name}: region {} hash {:016x}", m.region, m.content_hash());
            println!(
                "buildings {} roads {} alleys {} paths {} railways {} areas {}",
                m.buildings.len(), m.roads.len(), m.alleys.len(), m.paths.len(), m.railways.len(), m.areas.len()
            );
            println!("{r:?}");
            println!("fill: {f:?}");
            let mut m = m;
            m.build_index();
            println!("routes: {:?}", features::summary(&m));
        }
        ["us-fetch", which] | ["us-stats", which] => {
            for f in us_fixtures(which)? {
                let (m, r, _) = mapgen::usfixtures::build(f, DEFAULT_SEED)?;
                println!("{}: hash {:016x}, {} buildings, {} lots, {} yard objects, {} fences, {} trees", f.name, m.content_hash(), m.buildings.len(), m.lots.len(), m.yard_objects.len(), m.fences.len(), m.trees.len());
                println!("  real: {:?}", r.real);
                println!("  fill: {:?}", r.fill);
                println!("  osm:  fences {} trees {} pools {}", r.build.fences, r.build.trees, r.build.pools);
                println!("  inside: {:?}", r.interior);
                println!("  streets: {:?}", r.streets);
                println!("  porches: {:?}", r.porches);
                println!("  brands: {:?}", r.brands);
            }
        }
        ["atp-fetch", lat, lon, size, dir, cache] => {
            let (la, lo, sz): (f64, f64, f64) = (lat.parse()?, lon.parse()?, size.parse()?);
            let bbox = mapgen::build::Projection::with_size(la, lo, sz).bbox();
            let (pts, info) = mapgen::atp::fetch(bbox, Path::new(cache))?;
            let path = mapgen::atp::save_fixture(&pts, &info, Path::new(dir), bbox)?;
            println!(
                "{} points -> {} ({} tiles, {} ranges, {} from the network, {:.1} kB, {:.1} s)",
                pts.len(),
                path.display(),
                info.tiles_present,
                info.reads,
                info.requests,
                info.bytes as f64 / 1e3,
                info.secs
            );
        }
        ["overture-fetch", lat, lon, size, dir, cache] => {
            let (la, lo, sz): (f64, f64, f64) = (lat.parse()?, lon.parse()?, size.parse()?);
            let bbox = mapgen::build::Projection::with_size(la, lo, sz).bbox();
            let (pts, info) = mapgen::overture::fetch(bbox, Path::new(cache))?;
            let path = mapgen::overture::save_fixture(&pts, &info, Path::new(dir), bbox)?;
            println!(
                "{} places -> {} ({} tiles, {} ranges, {} from the network, {:.1} kB, {:.1} s)",
                pts.len(),
                path.display(),
                info.tiles_present,
                info.reads,
                info.requests,
                info.bytes as f64 / 1e3,
                info.secs
            );
        }
        ["pois-presets", dir] => {
            // The businesses of every preset's bundled square (Overpass, one query each, 15 s apart), saved in DIR
            // (the game reads them from `<data_dir>/presets/pois/`).
            std::fs::create_dir_all(dir)?;
            for p in presets::PRESETS {
                let out = Path::new(dir).join(format!("{}.json", p.name));
                if std::fs::metadata(&out).is_ok_and(|m| m.len() > 100) {
                    continue;
                }
                let bbox = mapgen::build::Projection::with_size(p.lat, p.lon, mapgen::BUNDLED_SIZE_M).bbox();
                let text = mapgen::fetch::overpass(&mapgen::brands::poi_query(bbox))?;
                std::fs::write(Path::new(dir).join(format!("{}.json", p.name)), &text)?;
                println!("{}: {} places", p.name, mapgen::brands::parse_pois(&text)?.len());
                std::thread::sleep(std::time::Duration::from_secs(15));
            }
        }
        ["stores", name] => {
            let m = load_bundled_seeded(name, DEFAULT_SEED)?;
            for s in &m.stores {
                let c = mapgen::interior::centroid_pub(&m.buildings[s.building as usize].footprint);
                println!("building {} at {:.0},{:.0}: {} [{}] {} hours {:?}{}", s.building, c.x, c.y, s.name, s.brand, s.category.name(), s.hours.days[0], if s.hours_known { "" } else { " (default)" });
            }
        }
        ["interiors", name] | ["interiors", name, _] => {
            // Buildings with their levels, rooms (centre, floor height) and ways in: for aiming the sandbox (--at X,Y).
            let m = load_bundled_seeded(name, DEFAULT_SEED)?;
            let only: Option<usize> = if let ["interiors", _, n] = a.as_slice() { Some(n.parse()?) } else { None };
            for it in &m.interiors {
                let bi = it.building as usize;
                if only.is_some_and(|n| n != bi) {
                    continue;
                }
                let b = &m.buildings[bi];
                let levels: Vec<String> = it.levels.iter().map(|l| format!("{:?} {:.2}", l.kind, l.floor_z)).collect();
                println!("building {bi} {:?} storeys {} roof {:?}: {}", b.kind, b.storey_count(), b.roof.shape, levels.join(", "));
                if only.is_some() {
                    for r in &it.rooms {
                        let c = r.outline.iter().fold((0.0, 0.0), |a, p| (a.0 + p.x / r.outline.len() as f32, a.1 + p.y / r.outline.len() as f32));
                        println!("  room L{} {:<12} at {:.1},{:.1} floor {:.2}", r.level, r.kind.name(), c.0, c.1, it.levels[r.level as usize].floor_z);
                    }
                    for p in &it.passages {
                        if p.kind.is_entry() || p.kind.is_hidden() || p.kind == sim::map::PassageKind::Stair {
                            let c = p.centre();
                            println!("  {:<26} at {:.2},{:.2} z {:.2}..{:.2} gap {:.0}x{:.0} cm", p.kind.name(), c.x, c.y, p.bottom_z, p.top_z(), p.gap_w_cm, p.gap_h_cm);
                        }
                    }
                }
            }
        }
        ["us-compare", which, out] => {
            for f in us_fixtures(which)? {
                let (m, r, l) = mapgen::usfixtures::build(f, DEFAULT_SEED)?;
                let a = l.aerial.as_ref().ok_or("no aerial photo")?;
                let (rgb, _, _) = mapgen::aerial::cache_paths(&f.dir(), f.bbox());
                let jpg = std::fs::read(rgb)?;
                let d = mapgen::detect::detect(a, &m_without_fill(f, &l)?);
                let dir = Path::new(out).join(f.name);
                let fine_jpg = match l.fine.as_ref() {
                    Some(_) => Some(std::fs::read(mapgen::ortho::cache_paths(&f.dir(), f.bbox()).0)?),
                    None => None,
                };
                let fine = l.fine.as_ref().zip(fine_jpg.as_deref());
                let n = mapgen::compare::write_page(&dir, f.title, f.kind, &m, &r, a, &jpg, Some(&d.classes), fine)?;
                println!("wrote {} ({n} yards)", dir.join("index.html").display());
            }
        }
        ["us-fine", which, out, rest @ ..] => {
            // Fine detections on the 15 cm MassGIS photo, with debug pictures (tiles of `tile` photo pixels).
            let tile: usize = rest.first().map(|s| s.parse()).transpose()?.unwrap_or(500);
            let zoom: f64 = rest.get(1).map(|s| s.parse()).transpose()?.unwrap_or(1.6);
            for f in us_fixtures(which)? {
                let l = mapgen::usfixtures::sources(f, &f.dir())?;
                let Some(a) = l.fine.as_ref() else {
                    println!("{}: no fine photo", f.name);
                    continue;
                };
                let m = m_without_fill(f, &l)?;
                let t = std::time::Instant::now();
                let mut d = mapgen::detect_fine::detect(a, &m);
                // Optional third argument: only draw these kinds (e.g. "Car,Trampoline"; "Shed" for outbuildings).
                if let Some(only) = rest.get(2) {
                    let keep: Vec<&str> = only.split(',').collect();
                    d.objects.retain(|o| keep.contains(&format!("{:?}", o.kind).as_str()));
                    if !keep.contains(&"Shed") {
                        d.outbuildings.clear();
                    }
                }
                println!("{}: {:.1} s, shift {:?} m, shadows toward {:?}", f.name, t.elapsed().as_secs_f64(), d.shift_m, d.shadow_dir);
                println!("  {:?}", mapgen::detect_fine::counts(&d.objects));
                println!("  outbuildings: {} ({} garages)", d.outbuildings.len(), d.outbuildings.iter().filter(|o| o.1).count());
                if let Some(naip) = l.aerial.as_ref() {
                    let n = mapgen::detect::detect(naip, &m).objects;
                    println!("  NAIP alone: {:?}", mapgen::detect_fine::counts(&n));
                    println!("  merged:     {:?}", mapgen::detect_fine::counts(&mapgen::detect_fine::merge(n, d.objects.clone())));
                }
                let dir = Path::new(out).join(f.name);
                std::fs::create_dir_all(&dir)?;
                // A gallery per kind: a 15 m crop round every detection, 6 to a row, in list order.
                let mut kinds: Vec<sim::map::YardKind> = d.objects.iter().map(|o| o.kind).collect();
                kinds.dedup();
                kinds.sort_by_key(|k| *k as u8);
                kinds.dedup();
                let crops = |cs: Vec<sim::map::Vec2>| -> (usize, usize, Vec<u8>) {
                    let (side, zoom, per) = (100usize, 1.8, 6usize);
                    let cw = (side as f64 * zoom) as usize;
                    let rows = cs.len().div_ceil(per).max(1);
                    let (gw, gh) = (per * (cw + 3), rows * (cw + 3));
                    let mut img = vec![40u8; gw * gh * 3];
                    for (k, c) in cs.iter().enumerate() {
                        let (pc, pr) = ((c.x as f64 / d.m_per_px) as i64 - side as i64 / 2, ((a.size - c.y as f64) / d.m_per_px) as i64 - side as i64 / 2);
                        let (pc, pr) = (pc.clamp(0, (a.w - side) as i64) as usize, pr.clamp(0, (a.h - side) as i64) as usize);
                        let (w, _, px) = mapgen::detect_fine::debug_picture(a, &m, &d, (pc, pr, side), zoom);
                        let (ox, oy) = ((k % per) * (cw + 3), (k / per) * (cw + 3));
                        for y in 0..w {
                            for x in 0..w {
                                let (s, t) = ((y * w + x) * 3, ((oy + y) * gw + ox + x) * 3);
                                img[t..t + 3].copy_from_slice(&px[s..s + 3]);
                            }
                        }
                    }
                    (gw, gh, img)
                };
                for k in kinds {
                    let cs: Vec<sim::map::Vec2> = d.objects.iter().filter(|o| o.kind == k).map(|o| {
                        let (lo, hi) = sim::map::bbox(&o.outline);
                        sim::map::Vec2::new((lo.x + hi.x) / 2.0, (lo.y + hi.y) / 2.0)
                    }).collect();
                    for (part, chunk) in cs.chunks(48).enumerate() {
                        let (gw, gh, img) = crops(chunk.to_vec());
                        std::fs::write(dir.join(format!("gallery_{k:?}_{part}.jpg")), mapgen::ortho::encode_jpeg(gw, gh, &img, 3, 85)?)?;
                    }
                }
                if !d.outbuildings.is_empty() {
                    let cs: Vec<sim::map::Vec2> = d.outbuildings.iter().map(|(o, _)| {
                        let (lo, hi) = sim::map::bbox(o);
                        sim::map::Vec2::new((lo.x + hi.x) / 2.0, (lo.y + hi.y) / 2.0)
                    }).collect();
                    for (part, chunk) in cs.chunks(48).enumerate() {
                        let (gw, gh, img) = crops(chunk.to_vec());
                        std::fs::write(dir.join(format!("gallery_Outbuilding_{part}.jpg")), mapgen::ortho::encode_jpeg(gw, gh, &img, 3, 85)?)?;
                    }
                }
                let mut list = String::new();
                for o in &d.objects {
                    let (lo, hi) = sim::map::bbox(&o.outline);
                    let c = sim::map::Vec2::new((lo.x + hi.x) / 2.0, (lo.y + hi.y) / 2.0);
                    let (pc, pr) = (c.x as f64 / d.m_per_px, (a.size - c.y as f64) / d.m_per_px);
                    list += &format!("{:?}\t({:.1}, {:.1})\tpx ({:.0}, {:.0})\t{:.1} m2\n", o.kind, c.x, c.y, pc, pr, sim::map::signed_area(&o.outline).abs());
                }
                for (o, g) in &d.outbuildings {
                    let (lo, hi) = sim::map::bbox(o);
                    list += &format!("{}\t({:.1}, {:.1})\t{:.1} m2\n", if *g { "Garage" } else { "Shed" }, (lo.x + hi.x) / 2.0, (lo.y + hi.y) / 2.0, sim::map::signed_area(o).abs());
                }
                std::fs::write(dir.join("detections.tsv"), list)?;
                let n = a.w.div_ceil(tile);
                for j in 0..n {
                    for i in 0..n {
                        let (w, h, px) = mapgen::detect_fine::debug_picture(a, &m, &d, (i * tile, j * tile, tile), zoom);
                        std::fs::write(dir.join(format!("tile_{i}_{j}.jpg")), mapgen::ortho::encode_jpeg(w, h, &px, 3, 88)?)?;
                    }
                }
            }
        }
        ["ortho-fetch", lat, lon, size, cache] => {
            // The MassGIS 15 cm photo of a square (cached in `cache`), with the time it took.
            let (la, lo, sz): (f64, f64, f64) = (lat.parse()?, lon.parse()?, size.parse()?);
            let bbox = mapgen::build::Projection::with_size(la, lo, sz).bbox();
            let t = std::time::Instant::now();
            let a = mapgen::ortho::fetch_cached(bbox, sz, Path::new(cache))?;
            println!("{} x {} px ({:.3} m/px), {}, near-infrared {}, {:.1} s", a.w, a.h, a.m_per_px(), a.date, a.has_nir(), t.elapsed().as_secs_f64());
        }
        ["us-fine-probe", name, pts @ ..] => {
            let f = mapgen::usfixtures::find(name).ok_or("unknown US fixture")?;
            let l = mapgen::usfixtures::sources(f, &f.dir())?;
            let a = l.fine.as_ref().ok_or("no fine photo")?;
            let pts: Vec<(usize, usize)> = pts.iter().filter_map(|s| s.split_once(',')).map(|(c, r)| (c.parse().unwrap(), r.parse().unwrap())).collect();
            mapgen::detect_fine::probe(a, &pts);
        }
        _ => return Err("usage: mapgen list | preview <name> <out.png> [seed] | preview-all <dir> [seed] | preview-latlon <lat> <lon> <cache_dir> <out.png> | stats <name|all>".into()),
    }
    Ok(())
}

fn us_fixtures(which: &str) -> Result<Vec<&'static mapgen::usfixtures::UsFixture>, Box<dyn std::error::Error>> {
    if which == "all" {
        return Ok(mapgen::usfixtures::US_FIXTURES.iter().collect());
    }
    Ok(vec![mapgen::usfixtures::find(which).ok_or("unknown US fixture")?])
}

/// The map as the detection saw it (OSM and lots, before the fill), for the class picture.
fn m_without_fill(f: &mapgen::usfixtures::UsFixture, l: &mapgen::usfixtures::Loaded) -> Result<sim::map::MapData, Box<dyn std::error::Error>> {
    Ok(mapgen::usfixtures::detection_map(f, l)?)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Err(e) = run(&args) {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}
