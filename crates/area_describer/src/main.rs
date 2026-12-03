
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let num = |s: &String| s.parse::<f64>().ok();
    if args.first().is_some_and(|a| a == "heights") {
        let [_, lat, lon, size, out] = &args[..] else { fail("usage: area_describer heights LAT LON SIZE OUT.bin") };
        match (num(lat), num(lon), num(size)) {
            (Some(lat), Some(lon), Some(size)) => match area_describer::heights(lat, lon, size, 0.5) {
                Ok(v) => std::fs::write(out, v.iter().flat_map(|h| h.to_le_bytes()).collect::<Vec<u8>>()).unwrap_or_else(|e| fail(e)),
                Err(e) => fail(e),
            },
            _ => fail("bad numbers"),
        }
        return;
    }
    let sources = args.first().is_some_and(|a| a == "sources");
    let roof_audit = args.first().is_some_and(|a| a == "roof-audit");
    let canopy_audit = args.first().is_some_and(|a| a == "canopy-audit");
    let a: Vec<String> = if sources || roof_audit || canopy_audit { args[1..].to_vec() } else { args };
    let (Some(lat), Some(lon)) = (a.first().and_then(num), a.get(1).and_then(num)) else {
        eprintln!("usage: area_describer LAT LON [SIZE] [COPY.json] | area_describer sources|roof-audit|canopy-audit LAT LON [SIZE]");
        std::process::exit(2);
    };
    let size = a.get(2).and_then(num).unwrap_or(area_describer::DEFAULT_SIZE_M);
    if roof_audit || canopy_audit {
        let audit = if roof_audit { area_describer::audit_roof_heights } else { area_describer::audit_canopy };
        match audit(lat, lon, size) { Ok(json) => println!("{json}"), Err(e) => fail(e) }
        return;
    }
    if sources {
        for n in area_describer::gather::gather(lat, lon, size, &mut |_, _| ()).notes {
            println!("{:9} {:42} {} {}", n.kind.name(), n.source, if n.ok { "ok" } else { "--" }, n.detail);
        }
        return;
    }
    let out = a.iter().skip(2).find(|s| num(s).is_none());
    let t = std::time::Instant::now();
    match area_describer::describe_into_store(lat, lon, size, &mut |_, _| ()) {
        Ok(area) => {
            if let Some(out) = out {
                if let Err(e) = std::fs::write(out, area.to_json()) {
                    fail(e);
                }
            }
            let stored = area_describer::store().path(area::store::Key::of(&area));
            let b: usize = area.properties.iter().map(|p| p.buildings.len()).sum::<usize>() + area.buildings.len();
            eprintln!(
                "stored {}{}: {} properties, {b} buildings, {} streets in {:.0} s",
                stored.display(),
                out.map(|o| format!(" (copy in {o})")).unwrap_or_default(),
                area.properties.len(),
                area.streets.len(),
                t.elapsed().as_secs_f32()
            );
        }
        Err(e) => fail(e),
    }
}

fn fail(e: impl std::fmt::Display) -> ! {
    eprintln!("area_describer: {e}");
    std::process::exit(1);
}
