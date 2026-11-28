
use sim::{SimConfig, TICKS_PER_SECOND};
use mechanics::{Recorder, Play};

use crate::Settings;

pub fn run(s: &Settings) -> Result<(), String> {
    let spec = place::PlanSpec::life_at(s.species.active_hours().start_hour());
    let place = place::PlaceSpec::Preset(s.map.clone());
    let (map, g) = place::level(&place, mapgen::DEFAULT_SEED, &spec)?;
    let sim = Play::new(SimConfig { seed: s.seed, species: s.species }, map, g.plan).map_err(|e| e.to_string())?;
    let mut rec = Recorder::new(sim).map_err(|e| e.to_string())?;
    rec.set_plan_note(&spec.to_note());
    for t in 0..s.ticks {
        let cmds: Vec<_> = crate::demo::script(t as f32 / TICKS_PER_SECOND as f32)
            .map(|(x, y, gait)| mechanics::Command::Move { x, y, gait })
            .into_iter()
            .collect();
        rec.step(&cmds).map_err(|e| format!("tick {t}: {e}"))?;
    }
    if let Some(dir) = s.log_path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    std::fs::write(&s.log_path, rec.log().to_text()).map_err(|e| format!("{}: {e}", s.log_path.display()))?;
    println!("{} ticks, hash {:016x}, log saved to {}", rec.sim().tick(), rec.sim().state_hash(), s.log_path.display());
    Ok(())
}
