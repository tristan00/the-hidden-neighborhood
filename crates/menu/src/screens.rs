//! The title screen (GAM314) and the run screen (GAM315). The title screen stands over the night
//! skyline: the places built (a choice), who to play there (the species of its region, a choice),
//! play, the place's saves with their play time (each loads), the scenarios (a choice) and run,
//! a new place (the picker) and quit. The run screen follows a build or a scenario: its stages,
//! its sources by state and its last lines; once a build has ended well it can be played.

use crate::def::MenuDef;
use crate::launch::{self, Run};
use crate::widgets::{button, choice, muted_text, primary_button, text, Icon};
use crate::{Menu, Root, Screen};
use bevy::prelude::*;

/// live status text on the title screen
#[derive(Component)]
pub struct TitleStatus;

/// the hours and minutes of a play time
fn clock(s: f64) -> String {
    let m = (s / map::units::MIN_PER_HOUR) as u64;
    let per_hour = map::units::MIN_PER_HOUR as u64;
    format!("{}:{:02}", m / per_hour, m % per_hour)
}

/// a node over the whole window
pub fn whole() -> Node {
    let z = Val::Px(0.0);
    Node { position_type: PositionType::Absolute, left: z, right: z, top: z, bottom: z, ..default() }
}

fn panel(d: &MenuDef) -> (Node, BackgroundColor, BorderColor) {
    let m = Val::Px(d.margin as f32);
    let n = Node {
        flex_direction: FlexDirection::Column,
        row_gap: Val::Px(d.gap as f32),
        padding: UiRect::all(m),
        margin: UiRect::all(m),
        border: UiRect::all(Val::Px(d.border_px as f32)),
        align_self: AlignSelf::FlexStart,
        max_height: Val::Percent(94.0),
        overflow: Overflow::scroll_y(),
        ..default()
    };
    (
        n,
        BackgroundColor(Color::srgba_u8(d.panel[0], d.panel[1], d.panel[2], d.panel[3])),
        BorderColor::all(Color::srgb_u8(d.panel_border[0], d.panel_border[1], d.panel_border[2])),
    )
}

pub fn title(commands: &mut Commands, d: &MenuDef, images: &mut Assets<Image>, menu: &Menu, skyline: Handle<Image>) {
    commands.spawn((whole(), ImageNode::new(skyline), Root)).with_children(|r| {
        r.spawn(panel(d)).with_children(|c| {
            c.spawn((Text::new(d.title.clone()), TextFont { font_size: FontSize::Px(d.heading_size as f32), ..default() }));
            let mut order = 0;
            let mut next = || {
                order += 1;
                order
            };
            if menu.builds.is_empty() {
                c.spawn(muted_text(d, "no place built yet — pick a location to build"));
            } else {
                c.spawn(muted_text(d, "PLAY"));
                let names = menu.builds.iter().map(launch::Build::display_name).collect();
                choice(c, d, images, "place", "place", names, menu.place, next());
                if let Some(b) = menu.chosen() {
                    let mut facts = vec![];
                    if b.half_size > 0.0 {
                        let side = b.half_size * 2.0;
                        facts.push(format!("{side:.0}x{side:.0} m"));
                    }
                    facts.push(format!("{} species", menu.species.len()));
                    facts.push(if menu.saves.is_empty() { "no saves".into() } else { format!("{} saves", menu.saves.len()) });
                    c.spawn(muted_text(d, &facts.join(" · ")));
                }
                choice(c, d, images, "as", "play as", menu.species.clone(), menu.kind, next());
                primary_button(c, d, images, "play", "play", Icon::Play, next());
                if !menu.saves.is_empty() {
                    c.spawn(muted_text(d, "SAVES"));
                    const MAX_SAVES: usize = 5;
                    for (slot, secs) in menu.saves.iter().take(MAX_SAVES) {
                        button(c, d, images, &format!("load:{slot}"), &format!("load {slot} ({} played)", clock(*secs)), Icon::Load, next());
                    }
                    if menu.saves.len() > MAX_SAVES {
                        c.spawn(muted_text(d, &format!("+{} older saves", menu.saves.len() - MAX_SAVES)));
                    }
                }
                c.spawn(muted_text(d, "SCENARIOS"));
                let all = sim::replay::scenario::ALL.iter().map(|s| s.to_string()).collect();
                choice(c, d, images, "scenario", "scenario", all, menu.scenario, next());
                button(c, d, images, "run", "run the scenario", Icon::Play, next());
            }
            c.spawn(muted_text(d, "PLACES"));
            if menu.builds.is_empty() {
                primary_button(c, d, images, "new", "a new place", Icon::Pin, next());
            } else {
                button(c, d, images, "new", "a new place", Icon::Pin, next());
            }
            button(c, d, images, "quit", "quit", Icon::Quit, next());
            c.spawn(muted_text(d, "Arrows/Tab move · Left/Right/Wheel cycle · Enter/Space select"));
            c.spawn((text(d, &menu.status), TitleStatus));
        });
    });
}

/// the run screen's lines: a build's progress and last lines, or a scenario's last lines
pub fn run_lines(run: &Run, d: &MenuDef) -> String {
    let all = run.text();
    let mut out = vec![run.title.clone()];
    out.extend(launch::summary(&launch::progress(&all)));
    out.extend(all.iter().rev().take(d.build_lines).rev().cloned());
    out.push(match run.done {
        None => "running".into(),
        Some(true) => "done".into(),
        Some(false) => "failed".into(),
    });
    out.join("\n")
}

#[derive(Component)]
pub struct RunText;

pub fn run(commands: &mut Commands, d: &MenuDef, images: &mut Assets<Image>, menu: &Menu, skyline: Handle<Image>) {
    commands.spawn((whole(), ImageNode::new(skyline), Root)).with_children(|r| {
        r.spawn(panel(d)).with_children(|c| {
            c.spawn((text(d, ""), RunText));
            let running = menu.run.as_ref().is_some_and(|r| r.done.is_none());
            if menu.run.as_ref().is_some_and(|r| r.done == Some(true) && r.out.is_some()) {
                primary_button(c, d, images, "play_built", "play there", Icon::Play, 1);
            }
            if running {
                button(c, d, images, "cancel", "cancel", Icon::Quit, 2);
            }
            button(c, d, images, "back", if running { "cancel & back (Esc)" } else { "back (Esc)" }, Icon::Back, 3);
        });
    });
}

/// keeps live status text updated on the title screen and follows background runs on the run screen
pub fn follow(
    d: Res<MenuDef>,
    mut menu: ResMut<Menu>,
    mut run_texts: Query<&mut Text, (With<RunText>, Without<TitleStatus>)>,
    mut status_texts: Query<&mut Text, (With<TitleStatus>, Without<RunText>)>,
) {
    if menu.screen == Screen::Title {
        for mut t in &mut status_texts {
            if t.0 != menu.status {
                t.0 = menu.status.clone();
            }
        }
        return;
    }
    if menu.screen != Screen::Run {
        return;
    }
    let menu = &mut *menu;
    let Some(r) = menu.run.as_mut() else { return };
    let was = r.done;
    if r.poll() != was {
        menu.dirty = true;
    }
    let s = run_lines(r, &d);
    for mut t in &mut run_texts {
        if t.0 != s {
            t.0 = s.clone();
        }
    }
}
