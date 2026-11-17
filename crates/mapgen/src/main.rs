//! mapgen CLI.
//!   mapgen preview <preset|test-map> <out.png> [seed]
//!   mapgen preview-all <out_dir> [seed]                     (one <preset>.png per preset)
//!   mapgen preview-latlon <lat> <lon> <cache_dir> <out.png>   (fetches from Overpass on a cache miss)
//!   mapgen fetch-city <place name> <cache_dir>               (search answer, map tiles and OSM data for the menu)
//!   mapgen stats <preset>
//!   mapgen list

use mapgen::{build_from_overpass_json_seeded, fill::DEFAULT_SEED, load_bundled_seeded, map_for_latlon, png, presets};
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
        ["stats", name] => {
            let p = presets::find(name).ok_or("unknown preset")?;
            let (m, r, f) = build_from_overpass_json_seeded(p.name, p.lat, p.lon, p.data, DEFAULT_SEED)?;
            println!("{name}: region {} hash {:016x}", m.region, m.content_hash());
            println!(
                "buildings {} roads {} alleys {} paths {} railways {} areas {}",
                m.buildings.len(), m.roads.len(), m.alleys.len(), m.paths.len(), m.railways.len(), m.areas.len()
            );
            println!("{r:?}");
            println!("fill: {f:?}");
        }
        _ => return Err("usage: mapgen list | preview <name> <out.png> [seed] | preview-all <dir> [seed] | preview-latlon <lat> <lon> <cache_dir> <out.png> | stats <name>".into()),
    }
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Err(e) = run(&args) {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}
