//! Usage: soak [--preset NAME|all] [--days N] [--seed N] [--ticks N] [--save-log DIR]
//! Plays the headless season bot on each preset (in parallel), replays every run and prints the report.
//! Exit code 0 when every run replayed identically.

use std::process::ExitCode;

fn main() -> ExitCode {
    let mut preset = "all".to_string();
    let (mut days, mut seed, mut ticks, mut save) = (60u32, 1u64, None::<u64>, None::<String>);
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let mut val = |what: &str| args.next().unwrap_or_else(|| panic!("{what} needs a value"));
        match a.as_str() {
            "--preset" => preset = val("--preset"),
            "--days" => days = val("--days").parse().expect("--days is a number"),
            "--seed" => seed = val("--seed").parse().expect("--seed is a number"),
            "--ticks" => ticks = Some(val("--ticks").parse().expect("--ticks is a number")),
            "--save-log" => save = Some(val("--save-log")),
            other => {
                eprintln!("soak: unknown argument '{other}'");
                return ExitCode::FAILURE;
            }
        }
    }
    let names: Vec<&str> = if preset == "all" { mapgen::presets::PRESETS.iter().map(|p| p.name).collect() } else { vec![preset.as_str()] };
    let results: Vec<(replay::soak::SoakReport, Result<replay::ReplayReport, replay::ReplayError>)> = std::thread::scope(|s| {
        let handles: Vec<_> = names
            .iter()
            .map(|name| {
                let save = save.clone();
                s.spawn(move || {
                    let cfg = replay::soak::SoakConfig { preset: name.to_string(), species: replay::soak::species_for(name), seed, max_days: days, max_ticks: ticks };
                    let (report, log) = replay::soak::play(&cfg);
                    if let Some(dir) = save {
                        let _ = std::fs::create_dir_all(&dir);
                        let _ = replay::save_log(&format!("{dir}/{name}.log"), &log);
                    }
                    let verdict = replay::soak::verify(name, &log);
                    (report, verdict)
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().expect("soak thread panicked")).collect()
    });
    let mut ok = true;
    for (r, v) in &results {
        println!("{r:#?}");
        match v {
            Ok(rep) => println!("replay {}: OK, {} ticks, final hash {:016x}\n", r.preset, rep.ticks, rep.final_hash.unwrap_or(0)),
            Err(e) => {
                ok = false;
                println!("replay {}: FAILED: {e}\n", r.preset);
            }
        }
    }
    if ok { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}
