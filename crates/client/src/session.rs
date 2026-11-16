//! The sim session: owns the `Recorder`, steps it at a fixed 20 Hz from the player's
//! intent, exposes interpolation state to rendering and writes the action log on quit.

use std::path::PathBuf;

use bevy::app::{AppExit, OnAppExitSystems};
use bevy::prelude::*;
use sim::map::Vec2 as MapVec2;
use sim::{Command, Gait, Recorder, Sim, SimConfig, TICKS_PER_SECOND};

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
}

impl Session {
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

    fn tick_once(&mut self, intent: &mut PlayerIntent) {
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
        self.saved = true;
        Ok(self.log_path.clone())
    }
}

pub struct SessionPlugin;

impl Plugin for SessionPlugin {
    fn build(&self, app: &mut App) {
        let settings = app.world().resource::<Settings>().clone();
        let fail = |e: String| -> ! {
            eprintln!("pest_heist: {e}");
            std::process::exit(2);
        };
        let map = mapgen::load_bundled(&settings.map).unwrap_or_else(|e| fail(e.to_string()));
        let sim = Sim::new(SimConfig { seed: settings.seed, species: settings.species }, map)
            .unwrap_or_else(|e| fail(e.to_string()));
        let spawn = sim.map().spawn;
        let rec = Recorder::new(sim).expect("fresh sim starts at tick 0");
        app.insert_resource(Session {
            rec,
            prev: spawn,
            cur: spawn,
            heading: MapVec2::new(0.0, 1.0),
            gait: None,
            last_error: None,
            log_path: settings.log_path.clone(),
            saved: false,
        })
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
        Err(e) => eprintln!("pest_heist: could not save action log: {e}"),
    }
}
