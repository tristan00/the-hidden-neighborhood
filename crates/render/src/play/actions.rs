use super::explore::Explored;
use super::overlay::{
    ActionRow, BandFormBtn, BandGroupBtn, BandMoveBtn, BandStanceBtn, PauseCard, PauseClose,
    PauseRow,
};
use super::{aim_ground_point, issue_band_order, pause_items, ActionFx, FxKind, PauseItem, Play};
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

pub fn gaze_dir(view: &View) -> Option<[f64; 3]> {
    if view.cam.top.is_none() && view.mode != crate::camera::Mode::Fly {
        Some(view.cam.forward())
    } else {
        None
    }
}

pub fn offered_actions(s: &sim::Sim, i: usize, gaze: Option<[f64; 3]>) -> Vec<(&'static str, Command, String)> {
    sim::act::actions_with_gaze(s, i, gaze)
        .into_iter()
        .map(|(slot, cmd, raw, _)| (slot, cmd, raw))
        .collect()
}

pub fn prompt_icon(cmd: &Command) -> &'static str {
    match cmd {
        Command::ClaimDen | Command::Build | Command::Skip | Command::Stash(_) => "den",
        Command::Drink => "thirst",
        Command::Eat | Command::Carry | Command::PickUp(_) | Command::Drop => "food",
        Command::Knock => "pick",
        Command::Greet => "ally",
        Command::Swipe => "sword",
        Command::Threaten => "shield",
        Command::JoinKingdom(_) | Command::JoinCampaign(_) | Command::AcceptQuest(_) => "crown",
        _ => "paw",
    }
}

fn slot_command(offered: &[(&'static str, Command, String)], slot: &str) -> Option<Command> {
    offered.iter().find(|(s, _, _)| *s == slot).map(|(_, c, _)| c.clone())
}

fn action_sound(c: &Command, at_den: bool, near_thing: Option<&str>, near_cat: bool) -> Option<&'static str> {
    match c {
        Command::Knock => match near_thing {
            Some("home_bin" | "street_bin" | "dumpster" | "kitchen_bin") => Some("bin_open"),
            _ => None,
        },
        Command::Stash(_) | Command::Build => Some("stash"),
        Command::ClaimDen => Some("kingdom"),
        Command::Swipe | Command::Threaten => None,
        Command::Greet => Some(if near_cat { "cat_purr" } else { "chatter" }),
        Command::Drop => Some("drop_item"),
        Command::Skip => Some(if at_den { "rest" } else { "time_skip" }),
        Command::AcceptQuest(_) => Some("ui_quest"),
        Command::JoinKingdom(_)
        | Command::JoinCampaign(_)
        | Command::StartCampaign { .. } => Some("kingdom"),
        Command::LeaveKingdom | Command::SetDiplomacy { .. } => Some("click"),
        _ => None,
    }
}

fn trigger_action_feedback(
    c: &Command,
    slot: &str,
    play: &mut Play,
    view: &mut View,
    defs: &Defs,
    now: f64,
    sound: &mut MessageWriter<audio::Play>,
) {
    play.action_flash = Some((slot.to_string(), now + 0.32));
    let player_info = play.rec.sim.player.map(|i| {
        let a = &play.rec.sim.agents[i];
        let at_den = sim::kingdom::at_friendly_den(&play.rec.sim, i);
        let near_thing = play
            .rec
            .sim
            .things
            .iter()
            .filter(|t| t.active && t.indoor == a.body.indoor)
            .filter_map(|t| {
                let d = (t.p[0] - a.body.p[0]).hypot(t.p[1] - a.body.p[1]);
                (d <= 2.6).then_some((d, t.kind.as_str()))
            })
            .min_by(|x, y| x.0.total_cmp(&y.0))
            .map(|(_, k)| k.to_string());
        let near_cat = play.rec.sim.agents.iter().enumerate().any(|(j, o)| {
            j != i
                && o.present
                && !o.sheltered
                && o.body.t.kind.contains("cat")
                && (o.body.p[0] - a.body.p[0]).hypot(o.body.p[1] - a.body.p[1]) <= 4.5
        });
        (a.body.p, a.body.z, a.body.yaw, a.body.t.height, a.body.t.kind.clone(), a.kingdom, at_den, near_thing, near_cat)
    });
    let height = player_info.as_ref().map_or(0.52, |x| x.3);
    let kind = player_info.as_ref().map(|x| x.4.as_str()).unwrap_or("");
    let at_den = player_info.as_ref().is_some_and(|x| x.6);
    let near_thing = player_info.as_ref().and_then(|x| x.7.as_deref());
    let near_cat = player_info.as_ref().is_some_and(|x| x.8);
    if let Some(base_cue) = action_sound(c, at_den, near_thing, near_cat) {
        let cue = if matches!(c, Command::Greet) && base_cue == "chatter" {
            audio::species_vocal_cue(kind, base_cue)
        } else {
            base_cue
        };
        let pitch = if matches!(c, Command::Greet) && !near_cat {
            audio::species_pitch(height, false)
        } else {
            1.0
        };
        let gain = if matches!(c, Command::JoinKingdom(_) | Command::StartCampaign { .. } | Command::JoinCampaign(_) | Command::AcceptQuest(_)) {
            0.92
        } else {
            0.85
        };
        if matches!(c, Command::AcceptQuest(_)) {
            sound.write(audio::Play::ui(cue));
        } else {
            sound.write(audio::Play::world(cue, gain).with_pitch(pitch));
        }
    }
    let Some((p, z, yaw, _, _, _, _, _, _)) = player_info else { return };
    let d = &defs.play;
    let pos = [p[0], p[1], z + d.cue_lift + 0.12];
    match c {
        Command::Swipe | Command::Threaten => {}
        Command::Knock => {
            view.kick(0.32, -1.4, 1.2, 1.0, -0.03);
            if kind != "striped_skunk" {
                play.push_fx(ActionFx { p: pos, yaw, kind: FxKind::Burst, started: now, duration: 0.48, max_radius: 1.9, colour: d.cue_dropped });
            }
        }
        Command::Eat => {
            view.kick(0.0, -0.75, 0.0, 0.0, -0.02);
            play.push_fx(ActionFx { p: pos, yaw, kind: FxKind::Ring, started: now, duration: 0.42, max_radius: 0.95, colour: d.cue_scent_food });
        }
        Command::Drink => {
            view.kick(0.0, -0.75, 0.0, 0.0, -0.02);
            play.push_fx(ActionFx { p: pos, yaw, kind: FxKind::Ring, started: now, duration: 0.45, max_radius: 1.0, colour: [100, 185, 245] });
        }
        Command::Carry | Command::PickUp(_) => {
            view.kick(0.0, -0.5, 0.0, 0.0, -0.015);
            play.push_fx(ActionFx { p: pos, yaw, kind: FxKind::Ring, started: now, duration: 0.36, max_radius: 0.85, colour: d.cue_dropped });
        }
        Command::Drop => {
            view.kick(0.0, -0.45, 0.0, 0.0, -0.012);
            play.push_fx(ActionFx { p: pos, yaw, kind: FxKind::Ring, started: now, duration: 0.34, max_radius: 0.75, colour: d.cue_dropped });
        }
        Command::Stash(_) => {
            view.kick(0.10, -0.55, 0.0, 1.1, -0.015);
            play.push_fx(ActionFx { p: pos, yaw: f64::NAN, kind: FxKind::DualRing, started: now, duration: 0.65, max_radius: 1.8, colour: d.cue_scent_food });
            sound.write(audio::Play::world("rustle", 0.55));
        }
        Command::ClaimDen => {
            view.kick(0.08, 0.55, 0.0, 1.2, 0.0);
            play.push_fx(ActionFx { p: pos, yaw: f64::NAN, kind: FxKind::DualRing, started: now, duration: 0.90, max_radius: 2.6, colour: [228, 178, 92] });
            sound.write(audio::Play::ui_soft("rest", 0.55));
        }
        Command::Build => {
            view.kick(0.14, -0.65, 0.0, 1.0, -0.02);
            play.push_fx(ActionFx { p: pos, yaw: f64::NAN, kind: FxKind::Burst, started: now, duration: 0.45, max_radius: 0.72, colour: [138, 108, 76] });
        }
        Command::Greet => {
            view.kick(0.0, 0.4, 0.0, 0.0, 0.0);
        }
        Command::JoinKingdom(_)
        | Command::AcceptQuest(_)
        | Command::JoinCampaign(_)
        | Command::StartCampaign { .. } => {
            view.kick(0.10, 0.65, 0.0, 1.5, 0.0);
        }
        Command::Skip => {
            play.skip_before_hour = Some(play.sim_hour());
            play.skip_flash_until = now + 0.55;
        }
        _ => {}
    }
}

pub fn saves(dir: &MapDir, defs: &Defs) -> std::path::PathBuf {
    dir.0.join(&defs.play.saves)
}

pub fn write_save(
    play: &mut Play,
    explored: &Explored,
    folder: &std::path::Path,
    d: &super::PlayDef,
) -> anyhow::Result<()> {
    let slot = log::slot(folder, &d.quick_slot);
    std::fs::create_dir_all(folder)?;
    play.rec.save(&slot)?;
    explored.save(&slot.with_extension(&d.fog_ext))?;
    play.has_save = true;
    Ok(())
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
    let wrote = write_save(play, explored, folder, &defs.play);
    sound.write(audio::Play::ui(if wrote.is_ok() { "save_ok" } else { "ui_deny" }));
    *notice = match wrote {
        Ok(()) => Notice::ok(format!("Saved {}", defs.play.quick_slot), now + defs.ui.notice_s),
        Err(e) => Notice::warn(format!("Not saved: {e:#}"), now + defs.ui.notice_s),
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
        *notice = Notice::warn("No saved game yet", now + defs.ui.notice_s);
        return;
    }
    let loaded = load(play, explored, folder, None, &defs.play.fog_ext);
    if loaded.is_ok() {
        play.paused = false;
    }
    sound.write(audio::Play::ui(if loaded.is_ok() { "save_ok" } else { "ui_deny" }));
    *notice = match loaded {
        Ok(name) => Notice::ok(format!("Loaded {name}"), now + defs.ui.notice_s),
        Err(e) => Notice::warn(format!("Not loaded: {e:#}"), now + defs.ui.notice_s),
    };
}

#[derive(bevy::ecs::system::SystemParam)]
pub struct ActionsUi<'w, 's> {
    pause_rows: Query<'w, 's, (&'static PauseRow, &'static ComputedNode, &'static UiGlobalTransform)>,
    pause_card: Query<'w, 's, (&'static ComputedNode, &'static UiGlobalTransform), (With<PauseCard>, Without<PauseRow>)>,
    pause_close: Query<'w, 's, (&'static ComputedNode, &'static UiGlobalTransform), (With<PauseClose>, Without<PauseRow>, Without<PauseCard>)>,
    action_rows: Query<'w, 's, (&'static ActionRow, &'static ComputedNode, &'static UiGlobalTransform), (Without<PauseRow>, Without<PauseCard>, Without<PauseClose>)>,
    band_groups: Query<'w, 's, (&'static BandGroupBtn, &'static ComputedNode, &'static UiGlobalTransform)>,
    band_moves: Query<'w, 's, (&'static BandMoveBtn, &'static ComputedNode, &'static UiGlobalTransform)>,
    band_forms: Query<'w, 's, (&'static BandFormBtn, &'static ComputedNode, &'static UiGlobalTransform)>,
    band_stances: Query<'w, 's, (&'static BandStanceBtn, &'static ComputedNode, &'static UiGlobalTransform)>,
    next_state: ResMut<'w, NextState<crate::AppState>>,
    exit: MessageWriter<'w, AppExit>,
    scroll: Res<'w, bevy::input::mouse::AccumulatedMouseScroll>,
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
    mut view: ResMut<View>,
    time: Res<Time<Real>>,
    windows: Query<&Window, With<PrimaryWindow>>,
    mut ui: ActionsUi,
    mut play: ResMut<Play>,
    mut explored: ResMut<Explored>,
    mut notice: ResMut<Notice>,
    mut sound: MessageWriter<audio::Play>,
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

    if !dead && pressed("save") {
        do_save(play, &explored, &folder, &defs, now, &mut notice, &mut sound);
        return;
    }
    if pressed("load") {
        do_load(play, &mut explored, &folder, &defs, now, &mut notice, &mut sound);
        return;
    }
    if opened_now {
        play.party_menu_open = false;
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
                PauseItem::MainMenu => {
                    play.paused = false;
                    sound.write(audio::Play::ui("ui_close"));
                    ui.next_state.set(crate::AppState::Menu);
                    return;
                }
                PauseItem::Quit => {
                    ui.exit.write(AppExit::Success);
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
        let gaze = gaze_dir(&view);
        if sim::kingdom::can_command_party(&play.rec.sim, i) {
            if pressed("party_menu") {
                play.party_menu_open = !play.party_menu_open;
                sound.write(audio::Play::ui(if play.party_menu_open { "ui_open" } else { "ui_close" }));
            }
            let select_group = |play: &mut Play, g: sim::kingdom::PartyGroup, notice: &mut Notice, sound: &mut MessageWriter<audio::Play>| {
                play.party_group = g;
                sound.write(audio::Play::ui_soft("ui_tick", 0.72));
                *notice = Notice::info(format!("Party group: {}", g.label()), now + 1.4);
            };
            let dispatch_move = |play: &mut Play, view: &View, idx: usize, notice: &mut Notice, sound: &mut MessageWriter<audio::Play>| {
                let g = play.party_group;
                let (ord, fx_pt) = match idx {
                    0 => {
                        let pt = aim_ground_point(&play.rec.sim, &view.cam, defs.camera.top_height);
                        (sim::kingdom::MoveOrder::MoveTo(pt), Some(pt))
                    }
                    1 => (sim::kingdom::MoveOrder::Follow, None),
                    2 => (sim::kingdom::MoveOrder::Advance, None),
                    3 => (sim::kingdom::MoveOrder::Charge, None),
                    4 => (sim::kingdom::MoveOrder::Hold, None),
                    5 => (sim::kingdom::MoveOrder::Fallback, None),
                    6 => (sim::kingdom::MoveOrder::Flank, None),
                    _ => (sim::kingdom::MoveOrder::Loot, None),
                };
                let toast = format!("{}: {}", g.label(), ord.label());
                let key = format!("move:{idx}");
                issue_band_order(play, Command::PartyMove { group: g, order: ord }, fx_pt, &key, toast, now, defs.ui.notice_s, notice, sound);
            };
            if play.party_menu_open && !view.captured && buttons.just_pressed(MouseButton::Left) {
                let cursor = windows.single().ok().and_then(|w| w.physical_cursor_position());
                let mut handled = false;
                for (BandGroupBtn(g), node, at) in &ui.band_groups {
                    if node.size.y > 0.0 && node_hovered(cursor, node, at) {
                        select_group(play, *g, &mut notice, &mut sound);
                        handled = true;
                        break;
                    }
                }
                if !handled {
                    for (BandMoveBtn(idx), node, at) in &ui.band_moves {
                        if node.size.y > 0.0 && node_hovered(cursor, node, at) {
                            dispatch_move(play, &view, *idx, &mut notice, &mut sound);
                            play.party_menu_open = false;
                            handled = true;
                            break;
                        }
                    }
                }
                if !handled {
                    for (BandFormBtn(f), node, at) in &ui.band_forms {
                        if node.size.y > 0.0 && node_hovered(cursor, node, at) {
                            let g = play.party_group;
                            let toast = format!("{}: {} formation", g.label(), f.label());
                            let key = format!("form:{}", f.name());
                            issue_band_order(play, Command::PartyFormation { group: g, formation: *f }, None, &key, toast, now, defs.ui.notice_s, &mut notice, &mut sound);
                            handled = true;
                            break;
                        }
                    }
                }
                if !handled {
                    for (BandStanceBtn(st), node, at) in &ui.band_stances {
                        if node.size.y > 0.0 && node_hovered(cursor, node, at) {
                            let g = play.party_group;
                            let toast = format!("{}: {} stance", g.label(), st.label());
                            let key = format!("stance:{}", st.name());
                            issue_band_order(play, Command::PartyStance { group: g, stance: *st }, None, &key, toast, now, defs.ui.notice_s, &mut notice, &mut sound);
                            break;
                        }
                    }
                }
            }
            if pressed("party_all") {
                select_group(play, sim::kingdom::PartyGroup::All, &mut notice, &mut sound);
            } else if pressed("party_heavy") {
                select_group(play, sim::kingdom::PartyGroup::Heavy, &mut notice, &mut sound);
            } else if pressed("party_agile") {
                select_group(play, sim::kingdom::PartyGroup::Agile, &mut notice, &mut sound);
            }
            if pressed("party_follow") {
                let aid = play.rec.sim.agents[i].id;
                let cur = sim::kingdom::active_for_agent(&play.rec.sim, aid)
                    .map(|c| c.order_for(play.party_group).move_order);
                let idx = if matches!(cur, Some(sim::kingdom::MoveOrder::Follow)) { 4 } else { 1 };
                dispatch_move(play, &view, idx, &mut notice, &mut sound);
            }
            if pressed("party_advance") {
                let aid = play.rec.sim.agents[i].id;
                let cur = sim::kingdom::active_for_agent(&play.rec.sim, aid)
                    .map(|c| c.order_for(play.party_group).move_order);
                let idx = if matches!(cur, Some(sim::kingdom::MoveOrder::Advance)) { 3 } else { 2 };
                dispatch_move(play, &view, idx, &mut notice, &mut sound);
            }
            if pressed("party_move_here") {
                dispatch_move(play, &view, 0, &mut notice, &mut sound);
            }
            if pressed("party_formation") {
                let aid = play.rec.sim.agents[i].id;
                let cur = sim::kingdom::active_for_agent(&play.rec.sim, aid)
                    .map_or(sim::kingdom::Formation::Loose, |c| c.order_for(play.party_group).formation);
                let forms = sim::kingdom::Formation::ALL;
                let next_idx = forms.iter().position(|f| *f == cur).map_or(0, |p| (p + 1) % forms.len());
                let next = forms[next_idx];
                let g = play.party_group;
                let toast = format!("{}: {} formation", g.label(), next.label());
                let key = format!("form:{}", next.name());
                issue_band_order(play, Command::PartyFormation { group: g, formation: next }, None, &key, toast, now, defs.ui.notice_s, &mut notice, &mut sound);
            }
            if pressed("party_stance") {
                let aid = play.rec.sim.agents[i].id;
                let cur = sim::kingdom::active_for_agent(&play.rec.sim, aid)
                    .map_or(sim::kingdom::Stance::Engage, |c| c.order_for(play.party_group).stance);
                let next = match cur {
                    sim::kingdom::Stance::Engage => sim::kingdom::Stance::Stealth,
                    sim::kingdom::Stance::Stealth => sim::kingdom::Stance::Engage,
                };
                let g = play.party_group;
                let toast = format!("{}: {} stance", g.label(), next.label());
                let key = format!("stance:{}", next.name());
                issue_band_order(play, Command::PartyStance { group: g, stance: next }, None, &key, toast, now, defs.ui.notice_s, &mut notice, &mut sound);
            }
        } else {
            play.party_menu_open = false;
        }
        let mut offered = None;
        if !view.captured && buttons.just_pressed(MouseButton::Left) {
            let cursor = windows.single().ok().and_then(|w| w.physical_cursor_position());
            for (ActionRow(idx), node, at) in &ui.action_rows {
                if node.size.y > 0.0 && node_hovered(cursor, node, at) {
                    if let Some(fa) = play.focus.actions.get(*idx).cloned() {
                        trigger_action_feedback(&fa.cmd, "use", play, &mut view, &defs, now, &mut sound);
                        play.pending.push(fa.cmd);
                    }
                    break;
                }
            }
        }
        let focus_held = view.captured
            && !play.party_menu_open
            && view.cam.top.is_none()
            && view.mode != crate::camera::Mode::Fly
            && buttons.pressed(MouseButton::Right);
        if focus_held {
            if let Some(offer) = sim::act::resolve_focus(&play.rec.sim, i, gaze) {
                let target_changed = play.focus.target.as_ref() != Some(&offer.target);
                play.focus.active = true;
                play.focus.target = Some(offer.target);
                play.focus.title = offer.title;
                play.focus.point = Some(offer.point);
                play.focus.actions = offer.actions;
                if target_changed {
                    play.focus.selected = 0;
                } else if !play.focus.actions.is_empty() {
                    play.focus.selected = play.focus.selected.min(play.focus.actions.len() - 1);
                }
                let n = play.focus.actions.len();
                if n > 1 {
                    let prev_sel = play.focus.selected;
                    let steps = crate::camera::zoom::scroll_steps(&ui.scroll);
                    if steps > 0.1 || input.just_pressed(KeyCode::ArrowUp) {
                        play.focus.selected = (play.focus.selected + n - 1) % n;
                    } else if steps < -0.1 || input.just_pressed(KeyCode::ArrowDown) {
                        play.focus.selected = (play.focus.selected + 1) % n;
                    }
                    let digits = [
                        KeyCode::Digit1,
                        KeyCode::Digit2,
                        KeyCode::Digit3,
                        KeyCode::Digit4,
                        KeyCode::Digit5,
                        KeyCode::Digit6,
                        KeyCode::Digit7,
                        KeyCode::Digit8,
                    ];
                    for (di, &kc) in digits.iter().enumerate() {
                        if di < n && input.just_pressed(kc) {
                            play.focus.selected = di;
                        }
                    }
                    if play.focus.selected != prev_sel {
                        sound.write(audio::Play::ui_soft("ui_tick", 0.35));
                    }
                }
            } else {
                play.focus.active = false;
                play.focus.target = None;
                play.focus.actions.clear();
                play.focus.selected = 0;
            }
        } else {
            play.focus.active = false;
            play.focus.target = None;
            play.focus.actions.clear();
            play.focus.selected = 0;
        }
        let lmb_swipe = view.captured
            && !view.captured_frame
            && !play.party_menu_open
            && view.cam.top.is_none()
            && view.mode != crate::camera::Mode::Fly
            && buttons.just_pressed(MouseButton::Left);
        if lmb_swipe {
            play.action_flash = Some(("swipe".to_string(), now + 0.28));
            play.pending.push(Command::Swipe);
        }
        if pressed("use") {
            if play.focus.active {
                if let Some(fa) = play.focus.actions.get(play.focus.selected).cloned() {
                    trigger_action_feedback(&fa.cmd, "use", play, &mut view, &defs, now, &mut sound);
                    play.pending.push(fa.cmd);
                }
            } else {
                let list = offered.get_or_insert_with(|| offered_actions(&play.rec.sim, i, gaze));
                match slot_command(list, "use") {
                    Some(c) => {
                        trigger_action_feedback(&c, "use", play, &mut view, &defs, now, &mut sound);
                        play.pending.push(c);
                    }
                    None => {
                        sound.write(audio::Play::ui_soft("ui_deny", 0.55));
                    }
                }
            }
        }
        if let Some(carry_key) = settings.keys.get("carry").copied() {
            if input.just_pressed(carry_key) {
                play.carry_hold_at = Some(now);
                play.carry_hold_fired = false;
            }
            if input.pressed(carry_key)
                && !play.carry_hold_fired
                && play.carry_hold_at.is_some_and(|t| now - t >= 0.35)
            {
                play.carry_hold_fired = true;
                let a = &play.rec.sim.agents[i];
                if a.cargo > 0 || matches!(a.body.mode, sim::body::Mode::Climb { .. }) {
                    trigger_action_feedback(&Command::Drop, "carry", play, &mut view, &defs, now, &mut sound);
                    play.pending.push(Command::Drop);
                } else {
                    sound.write(audio::Play::ui("ui_deny"));
                    *notice = Notice::warn("Nothing to drop", now + defs.ui.notice_s);
                }
            }
            if input.just_released(carry_key) {
                let was_tap = !play.carry_hold_fired && play.carry_hold_at.take().is_some();
                play.carry_hold_fired = false;
                if was_tap {
                    let list = offered.get_or_insert_with(|| offered_actions(&play.rec.sim, i, gaze));
                    let a = &play.rec.sim.agents[i];
                    if let Some(c) = slot_command(list, "carry") {
                        trigger_action_feedback(&c, "carry", play, &mut view, &defs, now, &mut sound);
                        play.pending.push(c);
                    } else if a.cargo > 0 || matches!(a.body.mode, sim::body::Mode::Climb { .. }) {
                        sound.write(audio::Play::ui_soft("ui_deny", 0.55));
                        *notice = Notice::info(format!("Hold {} to drop", settings.label("carry")), now + 1.6);
                    } else {
                        sound.write(audio::Play::ui_soft("ui_deny", 0.55));
                    }
                }
            } else if !input.pressed(carry_key) {
                play.carry_hold_at = None;
                play.carry_hold_fired = false;
            }
        }
        if pressed("knock") {
            trigger_action_feedback(&Command::Threaten, "knock", play, &mut view, &defs, now, &mut sound);
            play.pending.push(Command::Threaten);
        }
        let want_scent = held("scent");
        let sprinting = held("run");
        let climbing_or_air = matches!(play.rec.sim.agents[i].body.mode, sim::body::Mode::Climb { .. } | sim::body::Mode::Air);
        let attacking = now < play.rec.sim.agents[i].attack_until
            || pressed("jump")
            || (buttons.just_pressed(MouseButton::Left) && !play.party_menu_open);
        let next_scent = want_scent && !sprinting && !climbing_or_air && !attacking;
        if next_scent && (!play.scent_active || now - play.sniff_at >= defs.play.sniff_every_s) {
            play.sniff_at = now;
            play.pending.push(Command::Sniff);
        }
        play.scent_active = next_scent;
        if play.scent_active {
            let me_p = play.rec.sim.agents[i].body.p;
            for di in 0..play.rec.sim.layer.dens.len() {
                if play.rec.sim.is_den_discovered(di) {
                    continue;
                }
                if let Some(spot) = play.rec.sim.den_spot(di) {
                    let dist = (spot[0] - me_p[0]).hypot(spot[1] - me_p[1]);
                    let dz = play.rec.sim.layer.dens[di].z + 0.25;
                    if dist <= 12.0 && play.rec.sim.can_interact_point(i, spot, dz, None, false) {
                        play.pending.push(Command::DiscoverDen(di));
                    }
                }
            }
        }
        if pressed("greet") {
            trigger_action_feedback(&Command::Greet, "greet", play, &mut view, &defs, now, &mut sound);
            play.pending.push(Command::Greet);
        }
        if pressed("jump") {
            let b = &play.rec.sim.agents[i].body;
            let species_jumps = b.t.person || sim::mind::traits::table().kind.get(&b.t.kind).is_some_and(|k| k.jump_m > 0.0);
            let can_jump = species_jumps || matches!(b.mode, sim::body::Mode::Climb { .. });
            if can_jump {
                if matches!(b.mode, sim::body::Mode::Air) {
                    play.jump_buffer_until = now + 0.15;
                } else {
                    play.jump_buffer_until = 0.0;
                    play.pending.push(Command::Jump);
                }
            } else {
                sound.write(audio::Play::ui_soft("ui_deny", 0.55));
            }
        }
    }
}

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
    play.last_steer = None;
    play.pending.clear();
    play.hurt_at = None;
    play.hurt_strength = 0.0;
    play.hurt_acc = 0.0;
    play.last_attrition_at = -10.0;
    play.last_health = play.rec.sim.player.map_or(1.0, |i| play.rec.sim.agents[i].vitals.health);
    let loaded_v = play.rec.sim.player.map_or([1.0; 4], |i| {
        let v = &play.rec.sim.agents[i].vitals;
        [v.health, v.stamina, 1.0 - v.hunger, 1.0 - v.thirst]
    });
    play.vitals_disp = loaded_v;
    play.vitals_trail = loaded_v;
    play.vitals_prev = loaded_v;
    play.vitals_gain = [0.0; 4];
    play.observer_subtitle = None;
    play.fx.clear();
    play.action_flash = None;
    play.noise_at = play.rec.sim.now();
    play.step_clock = 0.0;
    play.last_mode = None;
    play.last_vz = 0.0;
    play.last_rank = play.rec.sim.player.map(|i| play.rec.sim.agents[i].rank);
    play.last_quests_completed = play.rec.sim.quests_completed;
    play.last_cred_total = (0..play.rec.sim.kingdoms.len()).map(|k| sim::kingdom::cred_of(&play.rec.sim, k)).sum();
    play.skip_before_hour = None;
    play.skip_flash_until = 0.0;
    play.celebrate_until = 0.0;
    play.jump_buffer_until = 0.0;
    play.was_sprinting = false;
    play.party_group = sim::kingdom::PartyGroup::All;
    play.party_menu_open = false;
    play.carry_hold_at = None;
    play.carry_hold_fired = false;
    play.tactical_flash = None;
    play.scent_active = false;
    play.scent_blend = 0.0;
    play.trail_blend = 0.0;
    play.scent_seen_at = f64::MIN;
    play.hurt_from = None;
    play.agent_audio_state.clear();
    Ok(slot)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gaze_filtering_blocks_behind_camera_and_keeps_in_front() {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let mut layer = map::game::GameLayer::default();
        layer.dens.push(map::game::Den {
            kind: "earth".into(),
            p: [2.0, 0.0],
            z: 0.0,
            facing: [-1.0, 0.0],
            ..Default::default()
        });
        let spec = sim::Spec {
            start: "2026-06-15 22:00:00".into(),
            seed: 7,
            bare: true,
            player: Some(sim::world::Spawn {
                kind: "red_fox".into(),
                at: [0.0, 0.0],
                age: 2.0,
                name: "you".into(),
                goal: None,
                gait: None,
            }),
            ..sim::Spec::default()
        };
        let s = sim::Sim::new(map::schema::Map::default(), layer, spec).expect("sim");
        let pi = s.player.expect("player");
        let fwd_prompts = offered_actions(&s, pi, Some([1.0, 0.0, 0.0]));
        assert!(fwd_prompts.iter().any(|(_, c, _)| matches!(c, Command::ClaimDen)));
        let back_prompts = offered_actions(&s, pi, Some([-1.0, 0.0, 0.0]));
        assert!(!back_prompts.iter().any(|(_, c, _)| matches!(c, Command::ClaimDen)));
        assert!(s.visible_den_near_gaze(pi, sim::world::DEN_SIGHT_M, Some([1.0, 0.0, 0.0])).is_some());
        assert!(s.visible_den_near_gaze(pi, sim::world::DEN_SIGHT_M, Some([-1.0, 0.0, 0.0])).is_none());
    }

    #[test]
    fn hostile_cat_surfaces_swipe_prompt_and_suppresses_greet() {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let spec = sim::Spec {
            start: "2026-06-15 22:00:00".into(),
            seed: 9,
            bare: true,
            player: Some(sim::world::Spawn {
                kind: "stone_marten".into(),
                at: [0.0, 0.0],
                age: 2.0,
                name: "Sable".into(),
                goal: None,
                gait: None,
            }),
            spawns: vec![sim::world::Spawn {
                kind: "cat".into(),
                at: [0.40, 0.0],
                age: 3.0,
                name: "Milo".into(),
                goal: None,
                gait: None,
            }],
            ..sim::Spec::default()
        };
        let mut s = sim::Sim::new(map::schema::Map::default(), map::game::GameLayer::default(), spec).expect("sim");
        let pi = s.player.expect("player");
        let pid = s.agents[pi].id;
        s.agents[0].role = "cat".into();
        s.agents[0].mind.react = Some(sim::mind::Reaction {
            does: "chase".into(),
            at: pid,
            until: s.now() + 10.0,
        });
        let prompts = offered_actions(&s, pi, Some([1.0, 0.0, 0.0]));
        assert!(
            prompts.iter().any(|(sl, c, _)| *sl == "swipe" && matches!(c, Command::Swipe)),
            "expected [LMB] Swipe prompt for hostile cat in melee range, got {prompts:?}"
        );
        assert!(
            !prompts.iter().any(|(_, c, _)| matches!(c, Command::Greet)),
            "must never offer Greet for hostile cat, got {prompts:?}"
        );
    }

    #[test]
    fn session_start_save_roundtrip_enables_load_after_death() {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let tmp = std::env::temp_dir().join(format!("hk_autosave_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let defs = Defs::load().expect("defs");
        let cam = crate::camera::Cam::at(0.0, 0.0, 0.0, 0.0, 0.0);
        let cond = crate::light::Conditions {
            time: crate::light::sky::RenderTime { year: 2026, day: 166, minutes_utc: 1320.0, zone_min: 0.0 },
            weather: defs
                .weather
                .get(&defs.weather.default)
                .expect("default weather"),
        };
        let boot = crate::play::boot::Boot {
            kind: Some("stone_marten".into()),
            name: Some("Sable".into()),
            ..Default::default()
        };
        let (mut play, mut explored) = crate::play::prepare(
            std::sync::Arc::new(map::schema::Map::default()),
            map::game::GameLayer::default(),
            "test".into(),
            &tmp,
            &boot,
            &cond,
            &cam,
            &defs.play,
        )
        .expect("prepare");
        assert!(!play.has_save);
        write_save(&mut play, &explored, &tmp, &defs.play).expect("session start save");
        assert!(play.has_save);
        let pi = play.rec.sim.player.expect("player");
        play.rec.sim.agents[pi].vitals.hurt(2.0);
        assert!(play.dead());
        load(&mut play, &mut explored, &tmp, None, &defs.play.fog_ext).expect("reload");
        assert!(!play.dead());
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
