//! HUD: day/time, current gait, the sleep prompt outside active hours, and key hints.

use bevy::prelude::*;
use sim::{EventKind, Gait};

use super::style::*;
use crate::lighting::{sky, TimeOfDay};
use crate::session::Session;

pub struct HudPlugin;

impl Plugin for HudPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, spawn_hud).add_systems(Update, update_hud);
    }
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
            Node { left: Val::Px(16.0), top: Val::Px(16.0), ..panel() },
            BackgroundColor(PANEL_BG),
            panel_border(),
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
        ))
        .with_children(|p| {
            for line in [
                "WASD / arrows  move      Shift  run      Ctrl / C  sneak",
                "F  eat or drink at a glowing spot      Enter  sleep (outside active hours)",
                "G  share food with a nearby animal      P  promise to bring it food",
                "Q / E  turn camera       right-drag  orbit      wheel  zoom",
                "Esc  quit (saves the action log)",
            ] {
                p.spawn((Text::new(line), text(SMALL_SIZE, INK_DIM)));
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
                format!("House {household} remembers the {}: they put up {}.", place.label(), defence.label()),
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
