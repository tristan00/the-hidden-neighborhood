//! The player's keys in a play run (GAM300, GAM303): the action slots (use, knock, carry, call,
//! swipe) and jump, drop and skip become sim commands for the next tick; sneak is held or toggled;
//! pause opens the interactive Pause/Death modal (keyboard or mouse); save writes the run's log
//! (a save is the log: loading replays it, sim/replay/log.rs) and the explored map to a slot beside
//! the map; load resumes the newest save. Every key is a binding of defs/render/controls.toml.

use super::explore::Explored;
use super::overlay::{ActionRow, PauseCard, PauseClose, PauseRow};
use super::{pause_items, PauseItem, Play};
use crate::audio;
use crate::camera::controls::View;
use crate::defs::Defs;
use crate::ui::hud::Notice;
use crate::ui::marks::MapDir;
use crate::ui::minimap::Plan;
use crate::ui::settings::{node_hovered, Settings};
use bevy::app::AppExit;
use bevy::prelude::*;
use bevy::ui::UiGlobalTransform;
use bevy::window::PrimaryWindow;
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
        Command::Eat => Some("eat"),
        Command::Drink => Some("drink"),
        Command::Carry | Command::Stash => Some("rummage"),
        Command::Swipe => Some("swipe"),
        Command::Greet => Some("chatter"),
        Command::Jump => Some("jump"),
        Command::Drop => Some("step"),
        Command::Skip
        | Command::JoinKingdom(_)
        | Command::LeaveKingdom
        | Command::AcceptQuest(_)
        | Command::JoinCampaign(_)
        | Command::StartCampaign { .. }
        | Command::SetDiplomacy { .. } => Some("click"),
        _ => None,
    }
}

/// the saves folder of a map
pub fn saves(dir: &MapDir, defs: &Defs) -> std::path::PathBuf {
    dir.0.join(&defs.play.saves)
}

fn do_save(
    play: &mut Play,
    explored: &Explored,
    folder: &std::path::Path,
    defs: &Defs,
    now: f64,
    notice: &mut Notice,
    sound: &mut MessageWriter<audio::Play>,
) {
    let slot = log::slot(folder, &defs.play.quick_slot);
    let wrote = std::fs::create_dir_all(folder)
        .map_err(anyhow::Error::from)
        .and_then(|_| play.rec.save(&slot))
        .and_then(|_| explored.save(&slot.with_extension(&defs.play.fog_ext)));
    if wrote.is_ok() {
        play.has_save = true;
    }
    sound.write(audio::Play::ui(if wrote.is_ok() { "save_ok" } else { "ui_deny" }));
    *notice = Notice {
        text: match wrote {
            Ok(()) => format!("Saved {}", defs.play.quick_slot),
            Err(e) => format!("Not saved: {e:#}"),
        },
        until: now + defs.ui.notice_s,
    };
}

fn do_load(
    play: &mut Play,
    explored: &mut Explored,
    folder: &std::path::Path,
    defs: &Defs,
    now: f64,
    notice: &mut Notice,
    sound: &mut MessageWriter<audio::Play>,
) {
    if !play.has_save {
        sound.write(audio::Play::ui("ui_deny"));
        *notice = Notice { text: "No saved game yet".into(), until: now + defs.ui.notice_s };
        return;
    }
    let loaded = load(play, explored, folder, None, &defs.play.fog_ext);
    if loaded.is_ok() {
        play.paused = false;
    }
    sound.write(audio::Play::ui(if loaded.is_ok() { "save_ok" } else { "ui_deny" }));
    *notice = Notice {
        text: match loaded {
            Ok(name) => format!("Loaded {name}"),
            Err(e) => format!("Not loaded: {e:#}"),
        },
        until: now + defs.ui.notice_s,
    };
}

#[derive(bevy::ecs::system::SystemParam)]
pub struct ActionsUi<'w, 's> {
    pause_rows: Query<'w, 's, (&'static PauseRow, &'static ComputedNode, &'static UiGlobalTransform)>,
    pause_card: Query<'w, 's, (&'static ComputedNode, &'static UiGlobalTransform), (With<PauseCard>, Without<PauseRow>)>,
    pause_close: Query<'w, 's, (&'static ComputedNode, &'static UiGlobalTransform), (With<PauseClose>, Without<PauseRow>, Without<PauseCard>)>,
    action_rows: Query<'w, 's, (&'static ActionRow, &'static ComputedNode, &'static UiGlobalTransform), (Without<PauseRow>, Without<PauseCard>, Without<PauseClose>)>,
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn keys(
    input: Res<ButtonInput<KeyCode>>,
    buttons: Res<ButtonInput<MouseButton>>,
    mut settings: ResMut<Settings>,
    mut help: Option<ResMut<crate::ui::hud::Help>>,
    plan: Option<Res<Plan>>,
    defs: Res<Defs>,
    dir: Res<MapDir>,
    view: Res<View>,
    time: Res<Time<Real>>,
    windows: Query<&Window, With<PrimaryWindow>>,
    ui: ActionsUi,
    mut play: ResMut<Play>,
    mut explored: ResMut<Explored>,
    mut notice: ResMut<Notice>,
    mut sound: MessageWriter<audio::Play>,
    mut exit: MessageWriter<AppExit>,
) {
    let play = &mut *play;
    let opened_now = std::mem::take(&mut play.pause_opened_frame);
    if crate::ui::modal_open(&settings, help.as_deref()) {
        return;
    }
    let now = time.elapsed_secs_f64();
    let pressed = |a: &str| settings.keys.get(a).is_some_and(|k| input.just_pressed(*k));
    let held = |a: &str| settings.keys.get(a).is_some_and(|k| input.pressed(*k));
    let dead = play.dead();
    let folder = saves(&dir, &defs);

    if !dead && !opened_now && pressed("pause") {
        play.paused = !play.paused;
        if play.paused {
            play.pause_sel = 0;
            notice.text.clear();
            notice.until = 0.0;
        }
        sound.write(audio::Play::ui(if play.paused { "ui_open" } else { "ui_close" }));
        return;
    }
    if !dead && pressed("save") {
        do_save(play, &explored, &folder, &defs, now, &mut notice, &mut sound);
        return;
    }
    if pressed("load") {
        do_load(play, &mut explored, &folder, &defs, now, &mut notice, &mut sound);
        return;
    }
    if play.blocking_overlay() {
        if opened_now {
            return;
        }
        let items = pause_items(dead);
        let n = items.len();
        play.pause_sel = play.pause_sel.min(n.saturating_sub(1));
        if input.just_pressed(KeyCode::ArrowDown) || input.just_pressed(KeyCode::KeyS) {
            play.pause_sel = (play.pause_sel + 1) % n;
            sound.write(audio::Play::ui_soft("ui_tick", 0.55));
        } else if input.just_pressed(KeyCode::ArrowUp) || input.just_pressed(KeyCode::KeyW) {
            play.pause_sel = (play.pause_sel + n - 1) % n;
            sound.write(audio::Play::ui_soft("ui_tick", 0.55));
        }
        let cursor = windows.single().ok().and_then(|w| w.physical_cursor_position());
        let mut chosen: Option<PauseItem> = None;
        if !view.captured && buttons.just_pressed(MouseButton::Left) {
            let mut hit_row = false;
            for (PauseRow(idx), node, at) in &ui.pause_rows {
                if node.size.y > 0.0 && node_hovered(cursor, node, at) {
                    if let Some(&item) = items.get(*idx) {
                        play.pause_sel = *idx;
                        chosen = Some(item);
                        hit_row = true;
                        break;
                    }
                }
            }
            if !hit_row && !dead && cursor.is_some() {
                let over_close = ui.pause_close.iter().any(|(cn, at)| cn.size.y > 0.0 && node_hovered(cursor, cn, at));
                let over_card = ui.pause_card.iter().any(|(cn, at)| cn.size.x > 0.0 && cn.size.y > 0.0 && node_hovered(cursor, cn, at));
                if over_close || !over_card {
                    chosen = Some(PauseItem::Resume);
                }
            }
        } else if input.just_pressed(KeyCode::Enter) || input.just_pressed(KeyCode::Space) {
            chosen = items.get(play.pause_sel).copied();
        }
        if let Some(item) = chosen {
            match item {
                PauseItem::Resume => {
                    play.paused = false;
                    sound.write(audio::Play::ui("ui_close"));
                }
                PauseItem::Save => do_save(play, &explored, &folder, &defs, now, &mut notice, &mut sound),
                PauseItem::Load => do_load(play, &mut explored, &folder, &defs, now, &mut notice, &mut sound),
                PauseItem::Controls => {
                    if let Some(h) = help.as_mut() {
                        h.0 = true;
                        sound.write(audio::Play::ui("ui_open"));
                    }
                }
                PauseItem::Settings => {
                    settings.open_modal(&defs);
                    sound.write(audio::Play::ui("ui_open"));
                }
                PauseItem::Quit => {
                    exit.write(AppExit::Success);
                }
            }
        }
        return;
    }
    if plan.is_some_and(|p| p.big) {
        return;
    }
    if pressed("sneak_toggle") {
        play.sneak_toggled = !play.sneak_toggled;
        sound.write(audio::Play::ui(if play.sneak_toggled { "ui_open" } else { "ui_close" }));
    }
    play.sneaking = play.sneak_toggled || held("sneak");
    if let Some(i) = play.rec.sim.player {
        let mut offered = None;
        if !view.captured && buttons.just_pressed(MouseButton::Left) {
            let cursor = windows.single().ok().and_then(|w| w.physical_cursor_position());
            for (ActionRow(idx), node, at) in &ui.action_rows {
                if node.size.y > 0.0 && node_hovered(cursor, node, at) {
                    let list = offered.get_or_insert_with(|| sim::act::actions(&play.rec.sim, i));
                    if let Some((_, c, _)) = list.get(*idx) {
                        if let Some(cue) = action_sound(c) {
                            sound.write(audio::Play::world(cue, 0.85));
                        } else {
                            sound.write(audio::Play::ui("click"));
                        }
                        play.pending.push(c.clone());
                    }
                    break;
                }
            }
        }
        for slot in ["use", "knock", "carry", "kingdom", "call", "swipe", "greet"] {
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
                        *notice = Notice { text: format!("Nothing to {slot} here"), until: now + defs.ui.notice_s };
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
