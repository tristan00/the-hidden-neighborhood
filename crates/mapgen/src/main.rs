//! mapgen CLI.
//!   mapgen preview <preset|test-map> <out.png>
//!   mapgen preview-latlon <lat> <lon> <cache_dir> <out.png>   (fetches from Overpass on a cache miss)
//!   mapgen stats <preset>
//!   mapgen list

use mapgen::{build_from_overpass_json, load_bundled, map_for_latlon, png, presets};
use std::path::Path;

fn run(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let a: Vec<&str> = args.iter().map(String::as_str).collect();
    match a.as_slice() {
        ["list"] => {
            for p in presets::PRESETS {
                println!("{}\t{}\t{}, {}", p.name, p.title, p.lat, p.lon);
            }
        }
        ["preview", name, out] => {
            let m = load_bundled(name)?;
            std::fs::write(out, png::preview_png(&m))?;
            println!("wrote {out} (map hash {:016x})", m.content_hash());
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
        ["stats", name] => {
            let p = presets::find(name).ok_or("unknown preset")?;
            let (m, r) = build_from_overpass_json(p.name, p.lat, p.lon, p.data)?;
            println!("{name}: region {} hash {:016x}", m.region, m.content_hash());
            println!(
                "buildings {} roads {} alleys {} paths {} railways {} areas {}",
                m.buildings.len(), m.roads.len(), m.alleys.len(), m.paths.len(), m.railways.len(), m.areas.len()
            );
            println!("{r:?}");
        }
        _ => return Err("usage: mapgen list | preview <name> <out.png> | preview-latlon <lat> <lon> <cache_dir> <out.png> | stats <name>".into()),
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
