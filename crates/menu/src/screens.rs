//! The title screen (GAM314) and the run screen (GAM315). The title screen stands over the night
//! skyline: the places built (a choice), who to play there (the species of its region, a choice),
//! play, the place's saves with their play time (each loads), the scenarios (a choice) and run,
//! a new place (the picker) and quit. The run screen follows a build or a scenario: its stages,
//! its sources by state and its last lines; once a build has ended well it can be played.

use crate::def::MenuDef;
use crate::launch::{self, Run};
use crate::widgets::{button, choice, text, Icon};
use crate::{Menu, Root, Screen};
use bevy::prelude::*;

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

fn panel(d: &MenuDef) -> (Node, BackgroundColor) {
    let m = Val::Px(d.margin as f32);
    let n = Node { flex_direction: FlexDirection::Column, row_gap: Val::Px(d.gap as f32), padding: UiRect::all(m), margin: UiRect::all(m), align_self: AlignSelf::FlexStart, ..default() };
    (n, BackgroundColor(Color::srgba_u8(d.panel[0], d.panel[1], d.panel[2], d.panel[3])))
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
                c.spawn(text(d, "no place built yet: pick one"));
            } else {
                let names = menu.builds.iter().map(|b| b.name.clone()).collect();
                choice(c, d, images, "place", "place", names, menu.place, next());
                choice(c, d, images, "as", "play as", menu.species.clone(), menu.kind, next());
                button(c, d, images, "play", "play", Icon::Play, next());
                for (slot, secs) in &menu.saves {
                    button(c, d, images, &format!("load:{slot}"), &format!("load {slot} ({} played)", clock(*secs)), Icon::Load, next());
                }
                let all = sim::replay::scenario::ALL.iter().map(|s| s.to_string()).collect();
                choice(c, d, images, "scenario", "scenario", all, menu.scenario, next());
                button(c, d, images, "run", "run the scenario", Icon::Play, next());
            }
            button(c, d, images, "new", "a new place", Icon::Pin, next());
            button(c, d, images, "quit", "quit", Icon::Quit, next());
            c.spawn(text(d, "Arrows/Tab move · Left/Right cycle · Enter select"));
            if !menu.status.is_empty() {
                c.spawn(text(d, &menu.status));
            }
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
            if menu.run.as_ref().is_some_and(|r| r.done == Some(true) && r.out.is_some()) {
                button(c, d, images, "play_built", "play there", Icon::Play, 1);
            }
            button(c, d, images, "back", "back (Esc)", Icon::Back, 2);
        });
    });
}

/// the run screen follows its run; when the run ends the screen is drawn again (its play button)
pub fn follow(d: Res<MenuDef>, mut menu: ResMut<Menu>, mut texts: Query<&mut Text, With<RunText>>) {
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
    for mut t in &mut texts {
        t.0 = s.clone();
    }
}
