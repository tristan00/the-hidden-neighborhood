//! Usage: soak [--preset NAME|all] [--days N] [--seed N] [--ticks N] [--save-log DIR] [--twice]
//! Plays the headless season bot on each preset (in parallel), replays every run and prints the report.
//! `--twice` plays each run a second time from a freshly built map and requires the same final hash and tick count
//! (map build, bot and sim together are deterministic; replay alone reuses one map), and fails on any command the sim
//! refused. Exit code 0 when every run replayed identically (and, with `--twice`, matched and refused nothing).

use std::process::ExitCode;

fn main() -> ExitCode {
    let mut preset = "all".to_string();
    let (mut days, mut seed, mut ticks, mut save) = (60u32, 1u64, None::<u64>, None::<String>);
    let mut twice = false;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let mut val = |what: &str| args.next().unwrap_or_else(|| panic!("{what} needs a value"));
        match a.as_str() {
            "--preset" => preset = val("--preset"),
            "--days" => days = val("--days").parse().expect("--days is a number"),
            "--seed" => seed = val("--seed").parse().expect("--seed is a number"),
            "--ticks" => ticks = Some(val("--ticks").parse().expect("--ticks is a number")),
            "--save-log" => save = Some(val("--save-log")),
            "--twice" => twice = true,
            other => {
                eprintln!("soak: unknown argument '{other}'");
                return ExitCode::FAILURE;
            }
        }
    }
    let names: Vec<&str> = if preset == "all" { area_describer::presets::PRESETS.iter().map(|p| p.name).collect() } else { vec![preset.as_str()] };
    type Run = (replay::soak::SoakReport, Result<replay::ReplayReport, replay::ReplayError>, Option<replay::soak::SoakReport>);
    let results: Vec<Run> = std::thread::scope(|s| {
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
                    let second = twice.then(|| replay::soak::play(&cfg).0);
                    (report, verdict, second)
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().expect("soak thread panicked")).collect()
    });
    let mut ok = true;
    for (r, v, second) in &results {
        println!("{r:#?}");
        if let Some(b) = second {
            let same = b.final_hash == r.final_hash && b.ticks == r.ticks;
            ok &= same;
            println!("twice {}: {} (hash {:016x} vs {:016x}, {} vs {} ticks)", r.preset, if same { "OK, identical" } else { "FAILED, differs" }, r.final_hash, b.final_hash, r.ticks, b.ticks);
            ok &= r.rejected_commands.is_empty();
            println!("refused commands {}: {}", r.preset, if r.rejected_commands.is_empty() { "none".to_string() } else { format!("FAILED, {}: {:?}", r.rejected_commands.len(), &r.rejected_commands[..r.rejected_commands.len().min(3)]) });
            println!("unreachable goals {}: {} (route failures {})", r.preset, r.unreachable_goals, r.route_failed_events);
        }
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
