//! Usage: replay <log-file> [--map NAME]   (default map: test-map)
//! Exit code 0 when every per-tick hash matches, 1 otherwise.

use std::process::ExitCode;

fn run() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let path = args.next().ok_or("usage: replay <log-file> [--map NAME]")?;
    let mut map_name = mapgen::TEST_MAP_NAME.to_string();
    while let Some(flag) = args.next() {
        match flag.as_str() {
            "--map" => map_name = args.next().ok_or("--map needs a name")?,
            other => return Err(format!("unknown argument '{other}'")),
        }
    }
    let map = mapgen::load_bundled(&map_name).map_err(|e| e.to_string())?;
    let log = replay::load_log(&path).map_err(|e| e.to_string())?;
    let report = replay::replay(&log, map).map_err(|e| e.to_string())?;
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
