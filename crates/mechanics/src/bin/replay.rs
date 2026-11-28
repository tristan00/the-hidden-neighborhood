
use std::process::ExitCode;

fn run() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let path = args.next().ok_or("usage: replay <log-file> [--map NAME]")?;
    let mut map_name = None;
    while let Some(flag) = args.next() {
        match flag.as_str() {
            "--map" => map_name = Some(args.next().ok_or("--map needs a name")?),
            other => return Err(format!("unknown argument '{other}'")),
        }
    }
    let log = mechanics::replay::load_log(&path).map_err(|e| e.to_string())?;
    let note = place::RunNote::read_for(std::path::Path::new(&path));
    let (spec, seed) = match (note, map_name) {
        (Some(n), _) => (n.place, n.seed),
        (None, Some(m)) => (place::PlaceSpec::Preset(m), place::DEFAULT_SEED),
        (None, None) => (place::PlaceSpec::Preset(place::TEST_MAP_NAME.into()), place::DEFAULT_SEED),
    };
    let plan_spec = place::PlanSpec::parse(&log.plan_note)?;
    let (map, g) = place::level(&spec, seed, &plan_spec)?;
    let report = mechanics::replay::replay(&log, map, g.plan).map_err(|e| e.to_string())?;
    println!(
        "OK: {} ticks verified, final hash {}",
        report.ticks,
        report.final_hash.map(|h| format!("{h:016x}")).unwrap_or_else(|| "none".into())
    );
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("replay: {e}");
            ExitCode::FAILURE
        }
    }
}
