//! HUD shell: clock, needs bars, alert indicator, current gait, the sleep prompt outside active
//! hours, and key hints. Feature UIs extend it without editing this file:
//!
//! * `HudStatus` marks the top-right status panel; spawn extra rows as its children
//!   (`.after(HudSet::Spawn)` in `Startup`).
//! * `need_bar(parent, label, colour, read)` adds a needs bar; `read(&Session)` gives 0..1 (1 = fine).
//! * Anything on the HUD should carry `GlobalZIndex(HUD_Z)` so it stays above the overhead view.

use bevy::prelude::*;
use sim::{EventKind, Gait};

use super::overhead::HUD_Z;
use super::style::*;
use crate::knowledge::Knowledge;
use sim::humans::Alert;
use crate::lighting::{sky, TimeOfDay};
use crate::session::Session;

pub struct HudPlugin;

impl Plugin for HudPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, spawn_hud.in_set(HudSet::Spawn))
            .add_systems(Update, (update_hud, update_needs, update_alert));
    }
}

/// Feature UIs that add rows to the shell order their `Startup` system after this.
#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HudSet {
    Spawn,
}

/// The top-right status panel (needs bars, alert indicator). Add rows as children.
#[derive(Component)]
pub struct HudStatus;

/// A needs-bar fill: its width follows `read(session)`, 0..1 where 1 is fine.
#[derive(Component)]
pub struct NeedFill {
    pub read: fn(&Session) -> f32,
    pub colour: Color,
}

#[derive(Component)]
struct AlertLamp;
#[derive(Component)]
struct AlertText;

const BAR_W: f32 = 150.0;

/// One labelled needs bar. Below a quarter it turns to the warning colour.
pub fn need_bar(parent: &mut ChildSpawnerCommands, label: &str, colour: Color, read: fn(&Session) -> f32) {
    parent
        .spawn(Node { flex_direction: FlexDirection::Row, align_items: AlignItems::Center, column_gap: Val::Px(8.0), ..default() })
        .with_children(|row| {
            row.spawn((Node { width: Val::Px(52.0), ..default() }, Text::new(label), text(SMALL_SIZE, INK_DIM)));
            row.spawn((
                Node { width: Val::Px(BAR_W), height: Val::Px(10.0), border: UiRect::all(Val::Px(1.0)), ..default() },
                BorderColor::all(INK_DIM),
            ))
            .with_children(|track| {
                track.spawn((Node { width: Val::Percent(100.0), height: Val::Percent(100.0), ..default() }, BackgroundColor(colour), NeedFill { read, colour }));
            });
        });
}

#[derive(Component)]
struct ClockText;
#[derive(Component)]
struct GaitText;
#[derive(Component)]
struct NoticeText;
#[derive(Component)]
struct NoticePanel;

fn spawn_hud(mut commands: Commands, session: Res<Session>) {
    let species = session.sim().world().shared.species.name();
    commands
        .spawn((
            Node { right: Val::Px(16.0), top: Val::Px(16.0), ..panel() },
            BackgroundColor(PANEL_BG),
            panel_border(),
            GlobalZIndex(HUD_Z),
            HudStatus,
        ))
        .with_children(|p| {
            need_bar(p, "Fed", Color::srgb(0.85, 0.62, 0.30), |s| 1.0 - s.sim().world().modules.survival.hunger);
            need_bar(p, "Energy", Color::srgb(0.55, 0.78, 0.66), |s| s.sim().world().modules.survival.stamina);
            p.spawn(Node { flex_direction: FlexDirection::Row, align_items: AlignItems::Center, column_gap: Val::Px(8.0), ..default() })
                .with_children(|row| {
                    row.spawn((Node { width: Val::Px(52.0), ..default() }, Text::new("Alert"), text(SMALL_SIZE, INK_DIM)));
                    row.spawn((Node { width: Val::Px(12.0), height: Val::Px(12.0), ..default() }, BackgroundColor(INK_DIM), AlertLamp));
                    row.spawn((Text::new("unnoticed"), text(SMALL_SIZE, INK), AlertText));
                });
        });
    commands
        .spawn((
            Node { left: Val::Px(16.0), top: Val::Px(16.0), ..panel() },
            BackgroundColor(PANEL_BG),
            panel_border(),
            GlobalZIndex(HUD_Z),
        ))
        .with_children(|p| {
            p.spawn((Text::new(""), text(TEXT_SIZE + 2.0, INK), ClockText));
            p.spawn((Text::new(""), text(SMALL_SIZE, INK_DIM), GaitText));
            p.spawn((Text::new(format!("you are a {species}")), text(SMALL_SIZE, INK_DIM)));
        });
    commands
        .spawn((
            Node { left: Val::Px(16.0), bottom: Val::Px(16.0), ..panel() },
            BackgroundColor(PANEL_BG),
            panel_border(),
            GlobalZIndex(HUD_Z),
        ))
        .with_children(|p| {
            let play: &[&str] = &[
                "WASD / arrows  move      Shift  run      Ctrl / C  sneak",
                "F  eat or drink at a glowing spot      Enter  sleep (outside active hours)",
                "G  share food with a nearby animal      P  promise to bring it food",
                "Q / E  turn camera       right-drag  orbit      wheel  zoom",
                "Tab / M  overhead blueprint of what you know",
                "H  pitch a scheme (T X V Y choose, 1-9 roles, Space pitch)      J / K / L  split cached loot",
                "Esc  quit (saves the action log)",
            ];
            let watch: &[&str] = &[
                "Watching a saved run: nothing you press changes it.",
                "Q / E  turn camera       right-drag  orbit      wheel  zoom",
                "Tab / M  overhead blueprint of what the animal knew",
                "Esc  quit",
            ];
            for line in if session.replay.is_some() { watch } else { play } {
                p.spawn((Text::new(*line), text(SMALL_SIZE, INK_DIM)));
            }
        });
    commands
        .spawn((
            Node {
                left: Val::Percent(50.0),
                top: Val::Px(90.0),
                margin: UiRect::left(Val::Px(-210.0)),
                width: Val::Px(420.0),
                ..panel()
            },
            BackgroundColor(PANEL_BG),
            panel_border(),
            Visibility::Hidden,
            GlobalZIndex(HUD_Z),
            NoticePanel,
        ))
        .with_children(|p| {
            p.spawn((Text::new(""), text(TEXT_SIZE, WARN), NoticeText));
        });
}

fn update_hud(
    session: Res<Session>,
    tod: Res<TimeOfDay>,
    time: Res<Time>,
    mut clock: Query<&mut Text, (With<ClockText>, Without<GaitText>, Without<NoticeText>)>,
    mut gait: Query<&mut Text, (With<GaitText>, Without<ClockText>, Without<NoticeText>)>,
    mut notice: Query<&mut Text, (With<NoticeText>, Without<ClockText>, Without<GaitText>)>,
    mut panel: Query<&mut Visibility, With<NoticePanel>>,
    mut toast: Local<Option<(String, f32)>>,
    mut seen: Local<usize>,
) {
    let w = session.sim().world();
    let c = &w.shared.clock;
    let (hour, minutes) = (tod.hour.floor() as u32, (tod.hour.fract() * 60.0) as u32);
    if let Ok(mut t) = clock.single_mut() {
        let label = if sky(tod.hour).daylight > 0.5 { "Day" } else { "Night" };
        **t = format!("{label} {} - {hour:02}:{minutes:02}", c.day);
    }
    if let Ok(mut t) = gait.single_mut() {
        **t = match session.gait {
            Some(Gait::Sneak) => "sneaking".to_string(),
            Some(Gait::Walk) => "walking".to_string(),
            Some(Gait::Run) => "running".to_string(),
            None => "still".to_string(),
        };
    }

    // Announce each "slept through the day" journal entry once.
    for e in w.shared.journal.iter().skip(*seen) {
        if let EventKind::DefenceAdded { household, place, defence } = &e.kind {
            *toast = Some((
                format!("{} remembers the {}: they put up {}.", super::changes::household_name(*household), place.label(), defence.label()),
                time.elapsed_secs() + 5.0,
            ));
            continue;
        }
        let EventKind::DaySkipped { from_day, to_day, ticks } = &e.kind else { continue };
        let hours = ticks / 360;
        *toast = Some((
            format!("Slept {hours} hours through the daylight (day {from_day} to day {to_day}). Dusk again."),
            time.elapsed_secs() + 5.0,
        ));
    }
    *seen = w.shared.journal.len();

    let msg = if !session.is_active_hours() {
        Some("The sun is up and you should be asleep.\nPress Enter to curl up until dusk.".to_string())
    } else if let Some(e) = &session.last_error {
        Some(format!("Something went wrong: {e}"))
    } else if let Some((m, until)) = &*toast {
        (time.elapsed_secs() < *until).then(|| m.clone())
    } else {
        None
    };
    if let (Ok(mut vis), Ok(mut t)) = (panel.single_mut(), notice.single_mut()) {
        match msg {
            Some(m) => {
                *vis = Visibility::Inherited;
                **t = m;
            }
            None => *vis = Visibility::Hidden,
        }
    }
}

fn update_needs(session: Res<Session>, mut fills: Query<(&mut Node, &mut BackgroundColor, &NeedFill)>) {
    for (mut node, mut bg, f) in &mut fills {
        let v = (f.read)(&session).clamp(0.0, 1.0);
        node.width = Val::Percent(v * 100.0);
        bg.0 = if v < 0.25 { WARN } else { f.colour };
    }
}

/// The lamp shows the highest alert among people you have seen lately (what you know), so it
/// is the same in the street and in the overhead view.
fn update_alert(
    session: Res<Session>,
    knowledge: Res<Knowledge>,
    mut lamp: Query<&mut BackgroundColor, With<AlertLamp>>,
    mut label: Query<&mut Text, With<AlertText>>,
) {
    let (name, colour) = match knowledge.alert_level(session.sim().world().shared.tick) {
        Alert::Unaware => ("unnoticed", INK_DIM),
        Alert::Curious => ("somebody noticed", Color::srgb(1.0, 0.93, 0.45)),
        Alert::Searching => ("being searched for", Color::srgb(1.0, 0.65, 0.30)),
        Alert::Chasing => ("CHASED", Color::srgb(1.0, 0.42, 0.36)),
    };
    if let Ok(mut l) = lamp.single_mut() {
        l.0 = colour;
    }
    if let Ok(mut t) = label.single_mut() {
        **t = name.to_string();
    }
}
