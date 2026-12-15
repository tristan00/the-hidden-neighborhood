//! The title screen (GAM314) and the run screen (GAM315). The title screen stands over the night
//! skyline: the places built (a choice), who to play there (the species of its region, a choice),
//! play, the place's saves with their play time (each loads), the scenarios (a choice) and run,
//! a new place (the picker) and quit. The run screen follows a build or a scenario: its stages,
//! its sources by state and its last lines; once a build has ended well it can be played.

use crate::def::MenuDef;
use crate::launch::{self, Run};
use crate::widgets::{button, choice, muted_text, primary_button, section_heading, text, Icon, Icons, MenuFonts, ScrollPanel};
use crate::{Menu, Root, Screen};
use bevy::prelude::*;

/// live status text on the title and run screens
#[derive(Component)]
pub struct StatusText;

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

fn panel(d: &MenuDef) -> (Node, BackgroundColor, BorderColor, ScrollPosition, ScrollPanel) {
    let m = Val::Px((d.margin * 2.0).max(24.0) as f32);
    let n = Node {
        min_width: Val::Px(400.0),
        max_width: Val::Px(540.0),
        flex_direction: FlexDirection::Column,
        row_gap: Val::Px(d.gap as f32),
        padding: UiRect::axes(Val::Px(22.0), Val::Px(20.0)),
        margin: UiRect::all(m),
        border: UiRect::all(Val::Px(1.0)),
        border_radius: BorderRadius::all(Val::Px(10.0)),
        align_self: AlignSelf::FlexStart,
        max_height: Val::Percent(92.0),
        overflow: Overflow::scroll_y(),
        ..default()
    };
    (
        n,
        BackgroundColor(Color::srgba_u8(d.panel[0], d.panel[1], d.panel[2], d.panel[3].max(225))),
        BorderColor::all(Color::srgba_u8(d.panel_border[0], d.panel_border[1], d.panel_border[2], 120)),
        ScrollPosition::default(),
        ScrollPanel,
    )
}

pub fn title(commands: &mut Commands, d: &MenuDef, fonts: &MenuFonts, icons: &Icons, menu: &Menu, skyline: Handle<Image>) {
    commands.spawn((whole(), ImageNode::new(skyline), Root)).with_children(|r| {
        r.spawn(panel(d)).with_children(|c| {
            c.spawn((
                Node {
                    flex_direction: FlexDirection::Column,
                    row_gap: Val::Px(2.0),
                    margin: UiRect::bottom(Val::Px(4.0)),
                    padding: UiRect::bottom(Val::Px(10.0)),
                    border: UiRect::bottom(Val::Px(1.0)),
                    ..default()
                },
                BorderColor::all(Color::srgba_u8(140, 160, 188, 64)),
            ))
            .with_children(|hdr| {
                hdr.spawn((
                    Text::new(d.title.clone()),
                    fonts.font_bold(d.heading_size as f32),
                    TextColor(Color::srgb_u8(d.text[0], d.text[1], d.text[2])),
                ));
                hdr.spawn(muted_text(d, fonts, "Explore real places  ·  Live among urban wildlife"));
            });
            let mut order = 0;
            let mut next = || {
                order += 1;
                order
            };
            if menu.builds.is_empty() {
                c.spawn(muted_text(d, fonts, "No place built yet — pick a location to build"));
            } else {
                c.spawn(section_heading(d, fonts, "PLAY"));
                let names = menu.builds.iter().map(launch::Build::display_name).collect();
                choice(c, d, fonts, icons, "place", "Place", names, menu.place, next());
                if let Some(b) = menu.chosen() {
                    let mut facts = vec![];
                    if b.half_size > 0.0 {
                        let side = b.half_size * 2.0;
                        facts.push(format!("{side:.0} × {side:.0} m"));
                    }
                    facts.push(format!("{} species", menu.species.len()));
                    facts.push(if menu.saves.is_empty() { "No saves".into() } else { format!("{} saves", menu.saves.len()) });
                    c.spawn(muted_text(d, fonts, &facts.join("  ·  ")));
                }
                let species_labels = menu.species.iter().map(|s| launch::title_case(s)).collect();
                choice(c, d, fonts, icons, "as", "Play as", species_labels, menu.kind, next());
                primary_button(c, d, fonts, icons, "play", "Play", Icon::Play, next());
                if !menu.saves.is_empty() {
                    c.spawn(section_heading(d, fonts, "SAVES"));
                    const MAX_SAVES: usize = 5;
                    for (slot, secs) in menu.saves.iter().take(MAX_SAVES) {
                        button(c, d, fonts, icons, &format!("load:{slot}"), &format!("Load {slot} ({} played)", clock(*secs)), Icon::Load, next());
                    }
                    if menu.saves.len() > MAX_SAVES {
                        c.spawn(muted_text(d, fonts, &format!("+{} older saves", menu.saves.len() - MAX_SAVES)));
                    }
                }
                c.spawn(section_heading(d, fonts, "SCENARIOS"));
                let all = sim::replay::scenario::ALL.iter().map(|s| launch::title_case(s)).collect();
                choice(c, d, fonts, icons, "scenario", "Scenario", all, menu.scenario, next());
                button(c, d, fonts, icons, "run", "Run scenario", Icon::Play, next());
            }
            c.spawn(section_heading(d, fonts, "PLACES"));
            if menu.builds.is_empty() {
                primary_button(c, d, fonts, icons, "new", "Build a new place", Icon::Pin, next());
            } else {
                button(c, d, fonts, icons, "new", "Build a new place", Icon::Pin, next());
            }
            button(c, d, fonts, icons, "quit", "Quit", Icon::Quit, next());
            let hint = if menu.builds.is_empty() {
                "Arrows / Tab move  ·  Enter select"
            } else {
                "Arrows / Tab move  ·  Left / Right / Wheel cycle  ·  Enter select"
            };
            c.spawn(muted_text(d, fonts, hint));
            c.spawn((
                text(d, fonts, &menu.status),
                Node { display: if menu.status.is_empty() { Display::None } else { Display::Flex }, ..default() },
                StatusText,
            ));
        });
    });
}

/// the run screen's lines: a build's progress and last lines, or a scenario's last lines
pub fn run_lines(run: &Run, d: &MenuDef) -> String {
    let all = run.text();
    let mut out = vec![run.title.clone()];
    out.extend(launch::summary(&launch::progress(&all)));
    out.extend(all.iter().rev().take(d.build_lines).rev().cloned());
    out.join("\n")
}

#[derive(Component)]
pub struct RunText;

pub fn run(commands: &mut Commands, d: &MenuDef, fonts: &MenuFonts, icons: &Icons, menu: &Menu, skyline: Handle<Image>) {
    commands.spawn((whole(), ImageNode::new(skyline), Root)).with_children(|r| {
        r.spawn(panel(d)).with_children(|c| {
            let (badge_lbl, badge_bg, badge_fg) = match menu.run.as_ref().map(|r| r.done) {
                Some(None) => ("RUNNING", Color::srgba_u8(36, 72, 112, 230), Color::srgb_u8(116, 184, 248)),
                Some(Some(true)) => ("DONE", Color::srgba_u8(28, 92, 58, 225), Color::srgb_u8(102, 208, 138)),
                Some(Some(false)) => ("FAILED", Color::srgba_u8(126, 34, 38, 225), Color::srgb_u8(236, 92, 86)),
                None => ("IDLE", Color::srgba_u8(42, 48, 58, 210), Color::srgb_u8(152, 166, 188)),
            };
            c.spawn(Node {
                flex_direction: FlexDirection::Row,
                justify_content: JustifyContent::SpaceBetween,
                align_items: AlignItems::Center,
                ..default()
            })
            .with_children(|hdr| {
                hdr.spawn(section_heading(d, fonts, "BACKGROUND RUN"));
                hdr.spawn((
                    Node {
                        padding: UiRect::axes(Val::Px(8.0), Val::Px(2.0)),
                        border_radius: BorderRadius::all(Val::Px(4.0)),
                        ..default()
                    },
                    BackgroundColor(badge_bg),
                ))
                .with_children(|p| {
                    p.spawn((Text::new(badge_lbl), fonts.font_bold((d.font_size * 0.72) as f32), TextColor(badge_fg)));
                });
            });
            if menu.run.is_none() {
                c.spawn(muted_text(d, fonts, "No build or scenario currently running."));
            } else {
                c.spawn((
                    Node {
                        width: Val::Percent(100.0),
                        padding: UiRect::axes(Val::Px(12.0), Val::Px(10.0)),
                        border: UiRect::all(Val::Px(1.0)),
                        border_radius: BorderRadius::all(Val::Px(6.0)),
                        ..default()
                    },
                    BackgroundColor(Color::srgba_u8(6, 9, 15, 225)),
                    BorderColor::all(Color::srgba_u8(90, 108, 134, 90)),
                ))
                .with_children(|log_box| {
                    log_box.spawn((
                        Text::new(""),
                        fonts.font_regular((d.font_size * 0.84) as f32),
                        TextColor(Color::srgb_u8(208, 218, 232)),
                        RunText,
                    ));
                });
            }
            let running = menu.run.as_ref().is_some_and(|r| r.done.is_none());
            if menu.run.as_ref().is_some_and(|r| r.done == Some(true) && r.out.is_some()) {
                primary_button(c, d, fonts, icons, "play_built", "Play there", Icon::Play, 1);
            }
            if running {
                button(c, d, fonts, icons, "cancel", "Cancel", Icon::Quit, 2);
            }
            button(c, d, fonts, icons, "back", if running { "Cancel & back (Esc)" } else { "Back (Esc)" }, Icon::Back, 3);
            c.spawn((
                text(d, fonts, &menu.status),
                Node { display: if menu.status.is_empty() { Display::None } else { Display::Flex }, ..default() },
                StatusText,
            ));
        });
    });
}

/// semantic color for menu status banners (coral for errors, accent blue for active actions)
fn status_color(msg: &str) -> Color {
    let lower = msg.to_ascii_lowercase();
    if lower.contains("failed") || lower.contains("error") || lower.contains("not found") || lower.contains("cannot") {
        Color::srgb_u8(236, 104, 96)
    } else {
        Color::srgb_u8(136, 194, 248)
    }
}

/// keeps live status text updated on the title and run screens and follows background runs
#[allow(clippy::type_complexity)]
pub fn follow(
    d: Res<MenuDef>,
    mut menu: ResMut<Menu>,
    mut run_texts: Query<(&mut Node, &mut Text), (With<RunText>, Without<StatusText>)>,
    mut status_texts: Query<(&mut Node, &mut Text, &mut TextColor), (With<StatusText>, Without<RunText>)>,
) {
    if matches!(menu.screen, Screen::Title | Screen::Run) {
        let want_disp = if menu.status.is_empty() { Display::None } else { Display::Flex };
        let want_col = status_color(&menu.status);
        for (mut n, mut t, mut tc) in &mut status_texts {
            if n.display != want_disp {
                n.display = want_disp;
            }
            if t.0 != menu.status {
                t.0 = menu.status.clone();
            }
            if tc.0 != want_col {
                tc.0 = want_col;
            }
        }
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
    for (mut n, mut t) in &mut run_texts {
        if n.display != Display::Flex {
            n.display = Display::Flex;
        }
        if t.0 != s {
            t.0 = s.clone();
        }
    }
}
