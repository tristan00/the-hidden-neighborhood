//! `mapgen AREA.json [--seed N] [--png OUT.png]`: gamify a described place (an `area_describer` output) and report
//! what the map holds; `--png` writes a top-down preview.
//!
//! `mapgen week AREA.json [--when "YYYY-MM-DD HH:MM"] [--residents N] [--garden]`: also plan its people's week and
//! print that plan's report. Every home gets its household; `--residents N` (for tests) caps it to the N best-described.
//!
//! `mapgen audit AREA.json... [--seeds N]`: check mapgen against its own job on each area (`audit`): a valid,
//! deterministic map; everything the area says kept; invented fences at the claimed rates; every yard reachable
//! with its entrances. Exits 1 when a hard check fails.

use mapgen::{gamify, png, DEFAULT_SEED};

fn main() {
    if let Err(e) = run() {
        eprintln!("mapgen: {e}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == "audit") {
        return audit(&args[1..]);
    }
    let opt = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).map(String::as_str);
    let week = args.first().is_some_and(|a| a == "week");
    let path = args.iter().skip(week as usize).find(|a| a.ends_with(".json")).ok_or("usage: mapgen [week] AREA.json [--seed N] [--png OUT.png]")?;
    let area = area::Area::from_json(&std::fs::read_to_string(path)?)?;
    let seed: u64 = opt("--seed").map_or(Ok(DEFAULT_SEED), str::parse)?;
    let t = std::time::Instant::now();
    let mut m = mapgen::gamify_area(&area, seed)?;
    println!(
        "{}: {} buildings, {} lots, {} yard objects, {} fences, {} openings, {} trees, {} props, {} interiors, {} stores in {:.1} s (hash {:016x})",
        m.name,
        m.buildings.len(),
        m.lots.len(),
        m.yard_objects.len(),
        m.fences.len(),
        m.openings.len(),
        m.trees.len(),
        m.props.len(),
        m.interiors.len(),
        m.stores.len(),
        t.elapsed().as_secs_f32(),
        m.content_hash()
    );
    {
        let signs = m.props.iter().filter(|p| p.kind == sim::map::PropKind::StreetSign).count();
        let eg: Vec<String> = m.sign_names.iter().take(4).map(|(p, n)| format!("{n} at ({:.0},{:.0})", p.x, p.y)).collect();
        println!("street-name signs: {signs}, {} saying the real names of the streets that meet there; e.g. {}", m.sign_names.len(), eg.join("; "));
    }
    if let Some(out) = opt("--png") {
        std::fs::write(out, png::preview_png(&m))?;
        println!("wrote {out}");
    }
    if week {
        let when = gamify::When::parse(opt("--when").unwrap_or("2026-05-16 14:00"))?;
        let residents: usize = opt("--residents").map_or(Ok(0), str::parse)?;
        let stage = if args.iter().any(|a| a == "--garden") { gamify::Stage::GardenSit } else { gamify::Stage::Life };
        let o = gamify::Options { lat: area.place.lat, lon: area.place.lon, when, residents, seed, stage, days: 7 };
        let g = gamify::gamify(&mut m, mapgen::surveyed_lots(&area), &o)?;
        for line in &g.report {
            println!("  {line}");
        }
    }
    Ok(())
}

fn audit(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let n: u64 = args.iter().position(|a| a == "--seeds").and_then(|i| args.get(i + 1)).map_or(Ok(3), |s| s.parse())?;
    let seeds: Vec<u64> = (0..n.max(1)).map(|k| DEFAULT_SEED.wrapping_add(k)).collect();
    let mut failed = 0;
    for path in args.iter().filter(|a| a.ends_with(".json")) {
        let area = area::Area::from_json(&std::fs::read_to_string(path)?)?;
        let t = std::time::Instant::now();
        let checks = mapgen::audit::audit(&area, &seeds);
        println!("{path} ({:.0} s)", t.elapsed().as_secs_f32());
        for c in &checks {
            let tag = match (c.pass, c.hard) {
                (true, _) => "ok  ",
                (false, true) => "FAIL",
                (false, false) => "off ",
            };
            println!("  {tag} {:58} {}", c.name, c.value);
            failed += (!c.pass && c.hard) as usize;
        }
    }
    if failed > 0 {
        return Err(format!("{failed} hard checks failed").into());
    }
    Ok(())
}
