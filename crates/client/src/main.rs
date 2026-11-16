//! `pest_heist` client. Stub: no engine yet. Runs the sim headless with a scripted walk,
//! prints a summary and optionally saves the action log.
//!
//! Usage: pest_heist [--seed N] [--species NAME] [--ticks N] [--save-log PATH]

use std::process::ExitCode;

use sim::species::Species;
use sim::{Command, Gait, Recorder, Sim, SimConfig};

struct Args {
    seed: u64,
    species: Species,
    ticks: u64,
    save_log: Option<String>,
}

fn parse_args(mut it: impl Iterator<Item = String>) -> Result<Args, String> {
    let mut a = Args { seed: 1, species: Species::Raccoon, ticks: 400, save_log: None };
    while let Some(flag) = it.next() {
        let mut val = |name: &str| it.next().ok_or_else(|| format!("{name} needs a value"));
        match flag.as_str() {
            "--seed" => a.seed = val("--seed")?.parse().map_err(|_| "bad --seed")?,
            "--ticks" => a.ticks = val("--ticks")?.parse().map_err(|_| "bad --ticks")?,
            "--species" => {
                let v = val("--species")?;
                a.species = Species::parse(&v).ok_or(format!("unknown species '{v}'"))?;
            }
            "--save-log" => a.save_log = Some(val("--save-log")?),
            other => return Err(format!("unknown argument '{other}'")),
        }
    }
    Ok(a)
}

fn run(args: Args) -> Result<(), String> {
    let map = mapgen::load_bundled(mapgen::TEST_MAP_NAME).map_err(|e| e.to_string())?;
    let sim = Sim::new(SimConfig { seed: args.seed, species: args.species }, map)
        .map_err(|e| e.to_string())?;
    let mut rec = Recorder::new(sim).map_err(|e| e.to_string())?;
    for t in 0..args.ticks {
        // Scripted walk: east for 100 ticks, north for 100, repeat.
        let cmd = if (t / 100) % 2 == 0 {
            Command::Move { x: 1000, y: 0, gait: Gait::Walk }
        } else {
            Command::Move { x: 0, y: 1000, gait: Gait::Run }
        };
        rec.step(&[cmd]).map_err(|e| format!("tick {t}: {e}"))?;
    }
    let w = rec.sim().world();
    let p = &w.shared.bodies[&w.shared.player];
    println!(
        "{} ticks, day {} hour {}, player at ({:.1}, {:.1}), hash {:016x}",
        rec.sim().tick(),
        w.shared.clock.day,
        w.shared.clock.hour(),
        p.pos.x,
        p.pos.y,
        rec.sim().state_hash()
    );
    if let Some(path) = args.save_log {
        std::fs::write(&path, rec.log().to_text()).map_err(|e| format!("writing {path}: {e}"))?;
        println!("log saved to {path}");
    }
    Ok(())
}

fn main() -> ExitCode {
    match parse_args(std::env::args().skip(1)).and_then(run) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("pest_heist: {e}");
            ExitCode::FAILURE
        }
    }
}
