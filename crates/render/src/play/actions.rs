//! The player's keys in a play run (GAM300, GAM303): the action slots (use, knock, carry, call,
//! swipe) and jump, drop and skip become sim commands for the next tick; sneak is held or toggled;
//! pause stops the sim's clock; save writes the run's log (a save is the log: loading replays it,
//! sim/replay/log.rs) and the explored map to a slot beside the map; load resumes the newest save.
//! Every key is a binding of defs/render/controls.toml, rebound on the settings screen.

use super::explore::Explored;
use super::Play;
use crate::audio;
use crate::defs::Defs;
use crate::ui::hud::Notice;
use crate::ui::marks::MapDir;
use crate::ui::settings::Settings;
use bevy::prelude::*;
use sim::act::Command;
use sim::replay::log;

/// the commands an action slot gives, from what the sim offers the player there (act::actions):
/// the slot's offered command, or its plain one where nothing is offered
fn slot_command(offered: &[(&'static str, Command, String)], slot: &str) -> Option<Command> {
    offered.iter().find(|(s, _, _)| *s == slot).map(|(_, c, _)| c.clone())
}

/// immediate feedback sound for a player command (sim noises also play bin/lid/vocal/threaten sounds)
fn action_sound(c: &Command) -> Option<&'static str> {
    match c {
        Command::Eat | Command::Drink => Some("eat"),
        Command::Carry | Command::Stash => Some("rummage"),
        Command::Mark => Some("spray"),
        Command::Swipe => Some("swipe"),
        Command::Greet => Some("chatter"),
        Command::Jump => Some("jump"),
        Command::Drop => Some("step"),
        Command::Skip => Some("click"),
        _ => None,
    }
}

/// the saves folder of a map
pub fn saves(dir: &MapDir, defs: &Defs) -> std::path::PathBuf {
    dir.0.join(&defs.play.saves)
}

#[allow(clippy::too_many_arguments)]
pub fn keys(
    input: Res<ButtonInput<KeyCode>>,
    settings: Res<Settings>,
    help: Option<Res<crate::ui::hud::Help>>,
    defs: Res<Defs>,
    dir: Res<MapDir>,
    time: Res<Time<Real>>,
    mut play: ResMut<Play>,
    mut explored: ResMut<Explored>,
    mut notice: ResMut<Notice>,
    mut sound: MessageWriter<audio::Play>,
) {
    if crate::ui::modal_open(&settings, help.as_deref()) {
        return;
    }
    let pressed = |a: &str| settings.keys.get(a).is_some_and(|k| input.just_pressed(*k));
    let held = |a: &str| settings.keys.get(a).is_some_and(|k| input.pressed(*k));
    let play = &mut *play;
    let mut say = |text: String| *notice = Notice { text, until: time.elapsed_secs_f64() + defs.ui.notice_s };
    let dead = play.dead();
    if !dead && pressed("pause") {
        play.paused = !play.paused;
        sound.write(audio::Play::ui(if play.paused { "ui_open" } else { "ui_close" }));
    }
    let folder = saves(&dir, &defs);
    if !dead && pressed("save") {
        let slot = log::slot(&folder, &defs.play.quick_slot);
        let wrote = std::fs::create_dir_all(&folder).map_err(anyhow::Error::from).and_then(|_| play.rec.save(&slot)).and_then(|_| explored.save(&slot.with_extension(&defs.play.fog_ext)));
        sound.write(audio::Play::ui(if wrote.is_ok() { "save_ok" } else { "ui_deny" }));
        say(match wrote {
            Ok(()) => format!("saved {}", slot.display()),
            Err(e) => format!("not saved: {e:#}"),
        });
    }
    if pressed("load") {
        let loaded = load(play, &mut explored, &folder, None, &defs.play.fog_ext);
        if loaded.is_ok() {
            play.paused = false;
        }
        sound.write(audio::Play::ui(if loaded.is_ok() { "save_ok" } else { "ui_deny" }));
        say(match loaded {
            Ok(name) => format!("loaded {name}"),
            Err(e) => format!("not loaded: {e:#}"),
        });
        return;
    }
    if play.blocking_overlay() {
        return;
    }
    if pressed("sneak_toggle") {
        play.sneak_toggled = !play.sneak_toggled;
        sound.write(audio::Play::ui("click"));
    }
    play.sneaking = play.sneak_toggled || held("sneak");
    if let Some(i) = play.rec.sim.player {
        let mut offered = None;
        for slot in ["use", "knock", "carry", "scent", "call", "swipe", "greet"] {
            if pressed(slot) {
                let list = offered.get_or_insert_with(|| sim::act::actions(&play.rec.sim, i));
                match slot_command(list, slot) {
                    Some(c) => {
                        if let Some(cue) = action_sound(&c) {
                            sound.write(audio::Play::world(cue, 0.85));
                        }
                        play.pending.push(c);
                    }
                    None => {
                        sound.write(audio::Play::ui("ui_deny"));
                        say(format!("nothing to {slot} here"));
                    }
                }
            }
        }
        for (key, c) in [("jump", Command::Jump), ("drop", Command::Drop), ("skip", Command::Skip)] {
            if pressed(key) {
                if let Some(cue) = action_sound(&c) {
                    sound.write(audio::Play::world(cue, 0.8));
                }
                play.pending.push(c);
            }
        }
    }
}

/// resume a save (the named slot, or the newest) in place of the run
pub fn load(play: &mut Play, explored: &mut Explored, folder: &std::path::Path, name: Option<&str>, fog_ext: &str) -> anyhow::Result<String> {
    let slots = log::slots(folder)?;
    let (slot, path, _) = match name {
        Some(n) => slots.into_iter().find(|s| s.0 == n),
        None => slots.into_iter().next(),
    }
    .ok_or_else(|| anyhow::anyhow!("no save in {}", folder.display()))?;
    let text = std::fs::read_to_string(&path)?;
    let s = &play.rec.sim;
    play.rec = log::resume(std::sync::Arc::clone(&s.map), s.layer.clone(), &play.files, &text)?;
    play.rec.sim.watch = true;
    explored.load(&path.with_extension(fog_ext));
    play.goal = None;
    play.follow = None;
    play.last_steer = None;
    play.pending.clear();
    play.feed.clear();
    play.hurt_at = None;
    play.hurt_strength = 0.0;
    play.hurt_acc = 0.0;
    play.last_attrition_at = -10.0;
    play.last_health = play.rec.sim.player.map_or(1.0, |i| play.rec.sim.agents[i].vitals.health);
    play.noise_at = play.rec.sim.now();
    play.step_clock = 0.0;
    play.last_mode = None;
    Ok(slot)
}
