//! `area_describer LAT LON [SIZE] OUT.json [--cache DIR]`: describe the square of SIZE metres (default 600) centred on
//! LAT, LON and write its `area::Area` as JSON. `area_describer sources LAT LON [SIZE]` lists what each source gives.
//! `area_describer names AREA.json...` gives the streets of stored descriptions their names (from the place's
//! OpenStreetMap extract) and writes each file back.

use std::path::PathBuf;

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let cache = match args.iter().position(|a| a == "--cache") {
        Some(i) if i + 1 < args.len() => {
            let d = PathBuf::from(args.remove(i + 1));
            args.remove(i);
            d
        }
        _ => area_describer::cache_dir(),
    };
    if args.first().is_some_and(|a| a == "signage") {
        let mut failed = false;
        for path in &args[1..] {
            let r = std::fs::read_to_string(path).map_err(|e| e.to_string()).and_then(|t| area::Area::from_json(&t).map_err(|e| e.to_string())).and_then(|mut a| {
                area_describer::add_signage(&mut a, &cache)?;
                let count = |k: area::FixtureKind| a.fixtures.iter().filter(|f| f.kind == k).count();
                let line = format!(
                    "{} stop signs, {} give-way signs, {} traffic signals, {} marked crossings",
                    count(area::FixtureKind::StopSign),
                    count(area::FixtureKind::GiveWay),
                    count(area::FixtureKind::TrafficSignals),
                    count(area::FixtureKind::Crossing)
                );
                std::fs::write(path, a.to_json()).map_err(|e| e.to_string())?;
                Ok(line)
            });
            match r {
                Ok(line) => println!("{path}: {line}"),
                Err(e) => {
                    failed = true;
                    eprintln!("{path}: {e}");
                }
            }
        }
        std::process::exit(failed as i32);
    }
    if args.first().is_some_and(|a| a == "names") {
        let mut failed = false;
        for path in &args[1..] {
            let r = std::fs::read_to_string(path).map_err(|e| e.to_string()).and_then(|t| area::Area::from_json(&t).map_err(|e| e.to_string())).and_then(|mut a| {
                let n = area_describer::add_street_names(&mut a, &cache)?;
                let named = a.streets.iter().filter(|s| s.name.is_some()).count();
                let roads = a.streets.iter().filter(|s| matches!(s.kind, area::StreetKind::Road | area::StreetKind::Service | area::StreetKind::Alley)).count();
                std::fs::write(path, a.to_json()).map_err(|e| e.to_string())?;
                Ok((n, named, roads))
            });
            match r {
                Ok((n, named, roads)) => println!("{path}: {n} streets named now; {named} of {roads} roads, service roads and alleys have a name"),
                Err(e) => {
                    failed = true;
                    eprintln!("{path}: {e}");
                }
            }
        }
        std::process::exit(failed as i32);
    }
    let num = |s: &String| s.parse::<f64>().ok();
    let sources = args.first().is_some_and(|a| a == "sources");
    let a: Vec<String> = if sources { args[1..].to_vec() } else { args };
    let (Some(lat), Some(lon)) = (a.first().and_then(num), a.get(1).and_then(num)) else {
        eprintln!("usage: area_describer LAT LON [SIZE] OUT.json [--cache DIR] | area_describer sources LAT LON [SIZE]");
        std::process::exit(2);
    };
    let size = a.get(2).and_then(num).unwrap_or(area_describer::DEFAULT_SIZE_M);
    if sources {
        match area_describer::gather::gather(lat, lon, size, &cache) {
            Ok(g) => {
                for n in &g.notes {
                    println!("{:9} {:42} {} {}", n.kind.name(), n.source, if n.ok { "ok" } else { "--" }, n.detail);
                }
            }
            Err(e) => fail(e),
        }
        return;
    }
    let Some(out) = a.iter().skip(2).find(|s| num(s).is_none()) else {
        eprintln!("usage: area_describer LAT LON [SIZE] OUT.json");
        std::process::exit(2);
    };
    let t = std::time::Instant::now();
    match area_describer::describe(lat, lon, size, &cache) {
        Ok(area) => {
            if let Err(e) = std::fs::write(out, area.to_json()) {
                fail(e);
            }
            let b: usize = area.properties.iter().map(|p| p.buildings.len()).sum::<usize>() + area.buildings.len();
            eprintln!("wrote {out}: {} properties, {b} buildings, {} streets in {:.0} s", area.properties.len(), area.streets.len(), t.elapsed().as_secs_f32());
        }
        Err(e) => fail(e),
    }
}

fn fail(e: impl std::fmt::Display) -> ! {
    eprintln!("area_describer: {e}");
    std::process::exit(1);
}
