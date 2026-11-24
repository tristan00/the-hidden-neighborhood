//! `--headless`: run the scripted walk through the sim with no window and save the log.
//! Used by smoke tests; the real game is the windowed app.

use sim::{Recorder, Sim, SimConfig, TICKS_PER_SECOND};

use crate::Settings;

pub fn run(s: &Settings) -> Result<(), String> {
    let map = mapgen::load_bundled(&s.map).map_err(|e| e.to_string())?;
    let sim = Sim::new(SimConfig { seed: s.seed, species: s.species }, map).map_err(|e| e.to_string())?;
    let mut rec = Recorder::new(sim).map_err(|e| e.to_string())?;
    for t in 0..s.ticks {
        let cmds: Vec<_> = crate::demo::script(t as f32 / TICKS_PER_SECOND as f32)
            .map(|(x, y, gait)| sim::Command::Move { x, y, gait })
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn client_written_log_is_verified_by_replay() {
        let path: PathBuf = std::env::temp_dir().join(format!("urban_life_client_{}.log", std::process::id()));
        let s = Settings {
            seed: 7,
            species: sim::species::Species::Fox,
            map: mapgen::TEST_MAP_NAME.to_string(),
            log_path: path.clone(),
            demo: true,
            quit_after: None,
            headless: true,
            ticks: 800,
            screenshot: None,
            screenshot_at: 5.0,
            cam_distance: Some(8.0),
            hour: None,
            gallery: false,
            overhead: false,
            place: None,
            cache_dir: mapgen::cache_dir(),
            replay: None,
            ready_file: None,
            menu: false,
            sandbox: false,
            cam: crate::sandbox::CamMode::Third,
            cam_at: Vec::new(),
            route: Vec::new(),
            explore_secs: 300.0,
            debug: false,
            size: crate::sandbox::DEFAULT_MAP_SIZE_M,
            at: None,
            heading: 0.0,
            cam_pitch: None,
            cam_eye: None,
            cam_yaw: None,
            no_vsync: false,
            style: None,
            view: None,
            stress: 0,
            shots: Vec::new(),
            presses: Vec::new(),
            animal: None,
            script: None,
            spots: Vec::new(),
            reach: false,
            shots_on: Vec::new(),
            bbox: None,
            menu_script: None,
            dev_level: None,
            when: None,
            residents: 5,
            size_given: false,
        };
        run(&s).unwrap();
        let log = replay::load_log(path.to_str().unwrap()).unwrap();
        let report = replay::replay(&log, mapgen::load_bundled(mapgen::TEST_MAP_NAME).unwrap()).unwrap();
        assert_eq!(report.ticks, 800);
        let _ = std::fs::remove_file(path);
    }
}
