//! The sim session: owns the `Recorder`, steps it at a fixed 20 Hz from the player's
//! intent, exposes interpolation state to rendering and writes the action log on quit.

use std::path::PathBuf;

use bevy::app::{AppExit, OnAppExitSystems};
use bevy::prelude::*;
use sim::map::Vec2 as MapVec2;
use mapgen::place::RunNote;
use sim::{ActionLog, Command, Gait, Recorder, Sim, SimConfig, TICKS_PER_SECOND};

use crate::Settings;

/// What the player wants this tick. Written by input (or the demo script) every frame,
/// consumed by the fixed step.
#[derive(Resource, Default, Clone, Copy, Debug)]
pub struct PlayerIntent {
    /// Move axes in permille (+x east, +y north) and gait; `None` = stand still.
    pub movement: Option<(i16, i16, Gait)>,
    /// One-shot: sleep until the next active hours.
    pub skip: bool,
    /// One-shot: eat or drink at the source in reach.
    pub interact: bool,
    /// One-shot: share food with the nearest animal in reach.
    pub share: bool,
    /// One-shot: promise the nearest animal in reach to bring it food.
    pub promise: bool,
    /// One-shot: make a call from the call wheel (planned into a command against the current world).
    pub call: Option<crate::ui::calls::CallChoice>,
    /// One-shot: a scheme command (role, pitch or split) built by the scheme planner.
    pub scheme: Option<Command>,
}

/// Where a replay of a saved log stands.
#[derive(Clone, Debug, PartialEq)]
pub enum ReplayStatus {
    Playing,
    /// Every logged tick was re-simulated and every state hash matched.
    Verified,
    /// The state differed from the recording at `tick` (the replay stops there).
    Diverged { tick: u64, expected: u64, actual: u64 },
}

/// Replay mode: the sim is driven by a saved action log instead of the keyboard.
pub struct ReplayState {
    pub log: ActionLog,
    next: usize,
    pub status: ReplayStatus,
    pub name: String,
    pub place: String,
}

#[derive(Resource)]
pub struct Session {
    pub rec: Recorder,
    /// Player position at the previous and current tick, for render interpolation.
    pub prev: MapVec2,
    pub cur: MapVec2,
    pub heading: MapVec2,
    /// Gait of the last tick if the player moved.
    pub gait: Option<Gait>,
    /// Last sim error, shown by the HUD.
    pub last_error: Option<String>,
    pub log_path: PathBuf,
    pub saved: bool,
    /// What a menu-started run was built from, saved beside the log so it can be replayed.
    pub note: Option<RunNote>,
    pub replay: Option<ReplayState>,
}

impl Session {
    /// Build the session for this launch (a fresh run, a menu-chosen place, or a log to replay).
    pub fn new(settings: &Settings) -> Result<Session, String> {
        let (map, config, replay, note, log_path) = start_run(settings)?;
        println!(
            "map loaded: {} ({:.0} x {:.0} m, {} buildings, {} roads, fingerprint {:016x})",
            map.name,
            map.width,
            map.height,
            map.buildings.len(),
            map.roads.len(),
            map.content_hash()
        );
        let sim = Sim::new(config, map).map_err(|e| e.to_string())?;
        let spawn = sim.map().spawn;
        let rec = Recorder::new(sim).expect("fresh sim starts at tick 0");
        Ok(Session {
            rec,
            prev: spawn,
            cur: spawn,
            heading: MapVec2::new(0.0, 1.0),
            gait: None,
            last_error: None,
            log_path,
            // A replay re-records itself; never write that over anything.
            saved: replay.is_some(),
            note,
            replay,
        })
    }

    pub fn sim(&self) -> &Sim {
        self.rec.sim()
    }

    pub fn is_active_hours(&self) -> bool {
        let s = &self.sim().world().shared;
        s.clock.is_active(s.species.active_hours())
    }

    /// The run has ended (death or end of season); the sim accepts no more input.
    pub fn is_over(&self) -> bool {
        self.sim().is_over()
    }

    /// One replay tick: feed the logged commands for this tick and compare the state hash.
    fn replay_tick(&mut self) {
        self.gait = None;
        let tick = self.rec.sim().tick();
        let Some(r) = self.replay.as_mut() else { return };
        if r.status != ReplayStatus::Playing {
            return;
        }
        if tick >= r.log.ticks() {
            r.status = ReplayStatus::Verified;
            return;
        }
        let start = r.next;
        while r.next < r.log.commands.len() && r.log.commands[r.next].0 == tick {
            r.next += 1;
        }
        let cmds: Vec<Command> = r.log.commands[start..r.next].iter().map(|(_, c)| *c).collect();
        let expected = r.log.hashes[tick as usize];
        self.prev = self.cur;
        match self.rec.step(&cmds) {
            Ok(actual) if actual == expected => {
                if tick + 1 == r.log.ticks() {
                    r.status = ReplayStatus::Verified;
                }
            }
            Ok(actual) => r.status = ReplayStatus::Diverged { tick, expected, actual },
            Err(e) => {
                self.last_error = Some(e.to_string());
                r.status = ReplayStatus::Diverged { tick, expected, actual: 0 };
            }
        }
        let w = self.rec.sim().world();
        let b = &w.shared.bodies[&w.shared.player];
        self.cur = b.pos;
        self.heading = b.heading;
        if let Some(Command::Move { gait, .. }) = cmds.iter().find(|c| matches!(c, Command::Move { .. })) {
            self.gait = Some(*gait);
        }
    }

    fn tick_once(&mut self, intent: &mut PlayerIntent) {
        if self.replay.is_some() {
            *intent = PlayerIntent::default();
            self.replay_tick();
            return;
        }
        if self.is_over() {
            // Nothing more to step; the survival UI shows the run summary.
            *intent = PlayerIntent::default();
            self.gait = None;
            return;
        }
        let mut cmds = Vec::with_capacity(5);
        let active = self.is_active_hours();
        if intent.skip && !active {
            cmds.push(Command::SkipToActive);
        }
        if intent.interact {
            cmds.push(Command::Interact);
        }
        if intent.share {
            cmds.push(Command::Share);
        }
        if intent.promise {
            cmds.push(Command::Promise);
        }
        if let Some(choice) = intent.call.take() {
            match crate::ui::calls::plan_call(self.rec.sim(), choice) {
                Ok(c) => cmds.push(c),
                Err(why) => self.last_error = Some(why),
            }
        }
        if let Some(c) = intent.scheme.take() {
            cmds.push(c);
        }
        intent.skip = false;
        intent.interact = false;
        intent.share = false;
        intent.promise = false;
        self.gait = None;
        if active {
            if let Some((x, y, g)) = intent.movement {
                if x != 0 || y != 0 {
                    cmds.push(Command::Move { x, y, gait: g });
                    self.gait = Some(g);
                }
            }
        }
        self.prev = self.cur;
        if let Err(e) = self.rec.step(&cmds) {
            self.last_error = Some(e.to_string());
        }
        let w = self.rec.sim().world();
        let b = &w.shared.bodies[&w.shared.player];
        self.cur = b.pos;
        self.heading = b.heading;
    }

    /// Write the log file. Returns the path on success.
    pub fn save_log(&mut self) -> Result<PathBuf, String> {
        if let Some(dir) = self.log_path.parent() {
            if !dir.as_os_str().is_empty() {
                std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            }
        }
        std::fs::write(&self.log_path, self.rec.log().to_text())
            .map_err(|e| format!("{}: {e}", self.log_path.display()))?;
        if let Some(note) = &self.note {
            let p = RunNote::path_for(&self.log_path);
            std::fs::write(&p, note.to_text()).map_err(|e| format!("{}: {e}", p.display()))?;
        }
        self.saved = true;
        Ok(self.log_path.clone())
    }
}

pub struct SessionPlugin;

impl Plugin for SessionPlugin {
    fn build(&self, app: &mut App) {
        let settings = app.world().resource::<Settings>().clone();
        let fail = |e: String| -> ! {
            eprintln!("urban_life: {e}");
            std::process::exit(2);
        };
        app.insert_resource(Session::new(&settings).unwrap_or_else(|e| fail(e)))
        .init_resource::<PlayerIntent>()
        .insert_resource(Time::<Fixed>::from_hz(TICKS_PER_SECOND as f64))
        .add_systems(FixedUpdate, step_sim)
        .add_systems(Update, quit_on_escape)
        .add_systems(Last, save_log_on_exit.in_set(OnAppExitSystems));
    }
}

fn step_sim(mut session: ResMut<Session>, mut intent: ResMut<PlayerIntent>) {
    session.tick_once(&mut intent);
}

fn quit_on_escape(keys: Res<ButtonInput<KeyCode>>, mut exit: MessageWriter<AppExit>) {
    if keys.just_pressed(KeyCode::Escape) {
        exit.write(AppExit::Success);
    }
}

/// Runs after any exit request (Esc, window close, demo timeout), before the app ends.
fn save_log_on_exit(mut exits: MessageReader<AppExit>, mut session: ResMut<Session>) {
    if exits.read().next().is_none() || session.saved {
        return;
    }
    match session.save_log() {
        Ok(p) => println!("action log saved to {} ({} ticks)", p.display(), session.rec.log().ticks()),
        Err(e) => eprintln!("urban_life: could not save action log: {e}"),
    }
}

type Started = (sim::map::MapData, SimConfig, Option<ReplayState>, Option<RunNote>, PathBuf);

/// Build the map and sim settings for this launch: replay a saved log, start a menu-chosen place,
/// or load a bundled map by name.
fn start_run(settings: &Settings) -> Result<Started, String> {
    if let Some(path) = &settings.replay {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let log = ActionLog::parse(&text).map_err(|e| e.to_string())?;
        let note = RunNote::read_for(path);
        let (map, place) = mapgen::place::map_for_log(note.as_ref(), log.seed, log.map_hash, &settings.cache_dir)
            .map_err(|e| e.to_string())?;
        let name = path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned());
        let state = ReplayState { place: place.title(), name, log: log.clone(), next: 0, status: ReplayStatus::Playing };
        let config = SimConfig { seed: log.seed, species: log.species };
        return Ok((map, config, Some(state), None, path.clone()));
    }
    let config = SimConfig { seed: settings.seed, species: settings.species };
    if let Some(place) = &settings.place {
        let map = place.build(settings.seed, &settings.cache_dir).map_err(|e| e.to_string())?;
        let note = RunNote { place: place.clone(), seed: settings.seed };
        return Ok((map, config, None, Some(note), settings.log_path.clone()));
    }
    let map = mapgen::load_bundled(&settings.map).map_err(|e| e.to_string())?;
    Ok((map, config, None, None, settings.log_path.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use sim::species::Species;

    fn settings(place: Option<mapgen::place::PlaceSpec>, seed: u64, log: &Path) -> Settings {
        let mut s = Settings::test_defaults();
        s.place = place;
        s.seed = seed;
        s.log_path = log.to_path_buf();
        s
    }

    /// The whole menu promise: a run started on a place + seed can be saved and replayed from the log alone.
    #[test]
    fn saved_run_log_replays_on_its_own_map_for_every_species() {
        use mapgen::place::PlaceSpec;
        let dir = std::env::temp_dir().join(format!("urban_life_menu_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for (i, (place, species)) in [
            ("toronto-annex", Species::Raccoon),
            ("melbourne-fitzroy", Species::Possum),
            ("london-hackney", Species::Hedgehog),
        ]
        .into_iter()
        .enumerate()
        {
            let log_path = dir.join(format!("run{i}.log"));
            let mut s = settings(Some(PlaceSpec::Preset(place.into())), 40 + i as u64, &log_path);
            s.species = species;
            let mut play = Session::new(&s).unwrap();
            let mut intent = PlayerIntent { movement: Some((700, 300, Gait::Walk)), ..Default::default() };
            for t in 0..160 {
                if t == 80 {
                    intent.movement = Some((-500, 800, Gait::Run));
                }
                play.tick_once(&mut intent);
            }
            play.save_log().unwrap();
            let final_hash = *play.rec.log().hashes.last().unwrap();

            let mut r = settings(None, 1, &log_path);
            r.replay = Some(log_path.clone());
            let mut watch = Session::new(&r).unwrap();
            assert_eq!(watch.sim().map_hash(), play.sim().map_hash(), "{place}: same map");
            for _ in 0..200 {
                watch.tick_once(&mut PlayerIntent::default());
            }
            assert_eq!(watch.replay.as_ref().unwrap().status, ReplayStatus::Verified, "{place}");
            assert_eq!(*watch.rec.log().hashes.last().unwrap(), final_hash);
        }
    }

    #[test]
    fn replay_stops_at_a_tampered_tick() {
        use mapgen::place::PlaceSpec;
        let dir = std::env::temp_dir().join(format!("urban_life_menu_bad_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let log_path = dir.join("run.log");
        let mut play = Session::new(&settings(Some(PlaceSpec::Preset("berlin-prenzlauerberg".into())), 3, &log_path)).unwrap();
        let mut intent = PlayerIntent { movement: Some((1000, 0, Gait::Walk)), ..Default::default() };
        for _ in 0..100 {
            play.tick_once(&mut intent);
        }
        play.save_log().unwrap();
        let text = std::fs::read_to_string(&log_path).unwrap();
        let at = text.find("
h ").unwrap() + 3 + 15;
        let flipped = if &text[at..=at] == "0" { "1" } else { "0" };
        let bad = format!("{}{flipped}{}", &text[..at], &text[at + 1..]);
        std::fs::write(&log_path, bad).unwrap();
        let mut r = settings(None, 1, &log_path);
        r.replay = Some(log_path);
        let mut watch = Session::new(&r).unwrap();
        for _ in 0..120 {
            watch.tick_once(&mut PlayerIntent::default());
        }
        assert!(matches!(watch.replay.unwrap().status, ReplayStatus::Diverged { tick: 0, .. }));
    }
}
