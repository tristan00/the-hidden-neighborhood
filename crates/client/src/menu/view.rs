#![allow(deprecated)]

use area_describer::gather::Status;
use bevy::prelude::*;
use bevy::ui::RelativeCursorPosition;

use crate::ui::style::*;
use crate::ui::widgets::*;

use super::launch::Launch;
use super::state::{species_name, species_tagline, split_name, Action, Menu, Mode, Screen, FIELD_CHARS, MAP_PX, NIGHT, PAGE_SAVES, SIDE_PX, SIZE_STEP_M};
use super::tiles::{BoxMarker, MapSurface, TileSlot, TILE_SLOTS};

const PIN: Color = Color::srgb(0.80, 0.16, 0.16);
const PIN_PX: f32 = 16.0;
const HIT_SLOTS: usize = 5;
const SOURCE_ROWS: usize = 18;
const SOURCE_COLS: usize = 2;
const SOURCE_SLOTS: usize = SOURCE_ROWS * SOURCE_COLS;
const SOURCE_PX: f32 = 372.0;
const STEP_PX: f32 = 380.0;
const BAR_PX: f32 = 780.0;
const PREVIEW_PX: f32 = 340.0;

#[derive(Component)]
pub(super) struct MenuRoot;
#[derive(Component)]
pub(super) struct StartSide;
#[derive(Component)]
pub(super) enum MapPart { Empty, Inner, Unavail, Pin }
#[derive(Component)]
pub(super) enum LoadPart { Clock, Bar }

fn spawn_title(root: &mut Kids, menu: &Menu) {
    root.spawn((Node { position_type: PositionType::Absolute, right: Val::Px(150.0), top: Val::Px(60.0), width: Val::Px(84.0), height: Val::Px(84.0), border_radius: BorderRadius::MAX, ..default() }, BackgroundColor(Color::srgb(0.86, 0.86, 0.78))));
    root.spawn(Node { position_type: PositionType::Absolute, bottom: Val::Px(0.0), left: Val::Px(0.0), width: Val::Percent(100.0), height: Val::Px(300.0), align_items: AlignItems::FlexEnd, justify_content: JustifyContent::SpaceEvenly, ..default() }).with_children(|row| {
        let mut r: u32 = 11;
        let mut next = |n: u32| { r = r.wrapping_mul(1664525).wrapping_add(1013904223); (r >> 16) % n };
        for _ in 0..9 {
            let (w, h) = (96 + next(70), 120 + next(130));
            row.spawn((Node { width: Val::Px(w as f32), height: Val::Px(h as f32), flex_wrap: FlexWrap::Wrap, align_content: AlignContent::FlexStart, padding: UiRect::all(Val::Px(10.0)), column_gap: Val::Px(10.0), row_gap: Val::Px(14.0), ..default() }, BackgroundColor(Color::srgb(0.07, 0.075, 0.12)))).with_children(|house| {
                for _ in 0..(((w - 20) / 26) * ((h - 20) / 32)).min(12) {
                    let lit = next(100) < 38;
                    house.spawn((Node { width: Val::Px(14.0), height: Val::Px(18.0), ..default() }, BackgroundColor(if lit { Color::srgb(0.95, 0.70, 0.32) } else { Color::srgb(0.10, 0.11, 0.17) })));
                }
            });
        }
    });
    root.spawn((Node { margin: UiRect::bottom(Val::Px(16.0)), ..default() }, Text::new("HIDDEN NEIGHBORHOOD"), text(92.0, INK)));
    let newest = menu.saves.newest();
    root.spawn(Node { width: Val::Px(260.0), margin: UiRect::bottom(Val::Px(180.0)), ..column(10.0) }).with_children(|c| {
        button(c, "Continue", Action::Load(newest.unwrap_or(0)), newest.is_some(), newest.is_some(), 0.0);
        button(c, "New game", Action::Go(Screen::Start), newest.is_none(), true, 0.0);
        button(c, "Scenarios", Action::Go(Screen::Scenarios), false, true, 0.0);
        button(c, "Load game", Action::Go(Screen::Saves), false, !menu.saves.as_slice().is_empty(), 0.0);
        button(c, "Settings", Action::Settings, false, true, 0.0);
        button(c, "Quit", Action::Quit, false, true, 0.0);
    });
}

fn spawn_start_shell(root: &mut Kids) {
    root.spawn(row(24.0)).with_children(|cols| {
        cols.spawn((MapSurface, RelativeCursorPosition::default(), Node { width: Val::Px(MAP_PX), height: Val::Px(MAP_PX), overflow: Overflow::clip(), justify_content: JustifyContent::Center, align_items: AlignItems::Center, ..default() }, BackgroundColor(BTN_OFF))).with_children(|map| {
            map.spawn((MapPart::Empty, Text::new("Search for an address, or pick a place on the right"), text(SMALL_SIZE, INK_DIM)));
            map.spawn((MapPart::Inner, Node { position_type: PositionType::Absolute, width: Val::Px(MAP_PX), height: Val::Px(MAP_PX), display: Display::None, justify_content: JustifyContent::Center, align_items: AlignItems::Center, ..default() }, Visibility::Hidden)).with_children(|inner| {
                let tile = MAP_PX / 4.0;
                for i in 0..TILE_SLOTS {
                    let node = Node { position_type: PositionType::Absolute, left: Val::Px((i % 4) as f32 * tile), top: Val::Px((i / 4) as f32 * tile), width: Val::Px(tile + 2.0), height: Val::Px(tile + 2.0), ..default() };
                    inner.spawn((TileSlot(i), node, ImageNode::default(), Visibility::Hidden));
                }
                inner.spawn((MapPart::Unavail, Text::new("Map unavailable"), text(SMALL_SIZE, WARN), Visibility::Hidden));
                let border = UiRect::all(Val::Px(3.0));
                inner.spawn((BoxMarker, Node { position_type: PositionType::Absolute, border, ..default() }, BackgroundColor(AMBER.with_alpha(0.16)), BorderColor::all(AMBER)));
                inner.spawn((MapPart::Pin, Node { position_type: PositionType::Absolute, width: Val::Px(PIN_PX), height: Val::Px(PIN_PX), border, border_radius: BorderRadius::MAX, ..default() }, BackgroundColor(PIN), BorderColor::all(Color::WHITE)));
                inner.spawn((Node { position_type: PositionType::Absolute, bottom: Val::Px(8.0), padding: UiRect::axes(Val::Px(10.0), Val::Px(4.0)), border_radius: round(), ..default() }, BackgroundColor(NIGHT.with_alpha(0.85)), children![(Text::new("Drag the box, or move it with the arrow keys"), text(13.0, INK))]));
            });
        });
        cols.spawn((StartSide, Node { width: Val::Px(SIDE_PX), min_height: Val::Px(MAP_PX), justify_content: JustifyContent::SpaceBetween, ..column(12.0) }));
    });
}

fn spawn_start_side(side: &mut Kids, menu: &Menu) {
    side.spawn(column(5.0)).with_children(|top| {
        top.spawn((Text::new("Place"), text(13.0, AMBER)));
        top.spawn(row(8.0)).with_children(|r| {
            let (shown, ink) = if menu.search.is_empty() {
                (if menu.search_focused { "|Address, city or coordinates".into() } else { "Click or press / to search place".into() }, INK_DIM)
            } else {
                let tail: String = menu.search.chars().skip(menu.search.chars().count().saturating_sub(FIELD_CHARS)).collect();
                (if menu.search_focused { format!("{tail}|") } else { tail }, INK)
            };
            r.spawn((Btn { base: BTN_OFF, hover: BTN, live: true }, Action::FocusSearch, Node { flex_grow: 1.0, padding: UiRect::axes(Val::Px(12.0), Val::Px(10.0)), border: UiRect::all(Val::Px(1.0)), border_radius: round(), ..default() }, BackgroundColor(BTN_OFF), BorderColor::all(if menu.search_focused { AMBER } else { INK_DIM.with_alpha(0.45) })))
                .with_child((Text::new(shown), text(15.0, ink)));
            let searching = menu.search_rx.is_some();
            button(r, if searching { "..." } else { "Search" }, Action::Search, menu.spot.is_none(), !searching, 0.0);
        });
        if let Some(why) = &menu.problem { top.spawn((Text::new(why), text(SMALL_SIZE, WARN))); }
        let picked = menu.spot.as_ref().map(|s| s.hit);
        for (i, h) in menu.hits.iter().take(HIT_SLOTS).enumerate() {
            let (title, detail) = split_name(&h.name);
            choice(top, Val::Percent(100.0), Action::PickHit(i), picked == Some(i), true, &clip(&format!("{title}, {detail}"), 44), None);
        }
    });
    side.spawn(column(8.0)).with_children(|bottom| {
        bottom.spawn((Text::new("Map size"), text(13.0, AMBER)));
        bottom.spawn(Node { align_items: AlignItems::Center, ..row(8.0) }).with_children(|r| {
            button(r, "-", Action::Resize(-SIZE_STEP_M), false, menu.size_m > area::MIN_SIZE_M, 0.0);
            r.spawn(Node { width: Val::Px(90.0), justify_content: JustifyContent::Center, ..default() }).with_child((Text::new(format!("{:.0} m", menu.size_m)), text(TEXT_SIZE, INK)));
            button(r, "+", Action::Resize(SIZE_STEP_M), false, menu.size_m < area::MAX_SIZE_M, 0.0);
            r.spawn((Text::new("Bigger takes longer"), text(SMALL_SIZE, INK_DIM)));
        });
        bottom.spawn((Text::new("Animal"), text(13.0, AMBER)));
        let half = Val::Px((SIDE_PX - 6.0) / 2.0);
        bottom.spawn(Node { flex_wrap: FlexWrap::Wrap, ..row(6.0) }).with_children(|r| {
            for (sp, def) in menu.eligible() {
                choice(r, half, Action::PickSpecies(sp), menu.species == Some(sp), true, &def.name, Some(&species_tagline(sp)));
            }
        });
        bottom.spawn(row(6.0)).with_children(|r| {
            for (mode, title) in [(Mode::Main, "Full game"), (Mode::Sandbox, "Sandbox")] {
                choice(r, half, Action::SetMode(mode), menu.mode == mode, true, title, None);
            }
        });
        bottom.spawn(row(6.0)).with_children(|r| {
            choice(r, half, Action::SetCache(true), menu.use_cache, true, "Cache: ON", Some("Load saved area"));
            choice(r, half, Action::SetCache(false), !menu.use_cache, true, "Cache: OFF", Some("Fetch fresh data"));
        });
        let play = menu.spot.as_ref().and(menu.species);
        let note = if play.is_none() {
            "Choose a place to continue."
        } else if !menu.use_cache {
            "Cache OFF - fresh map data will be fetched."
        } else if menu.cached_fresh {
            "Saved locally - instant load."
        } else {
            "Map data will be downloaded and cached."
        };
        bottom.spawn((Text::new(note), text(SMALL_SIZE, INK_DIM)));
        let label = play.map_or_else(|| "Play".into(), |sp| format!("Play as {}", species_name(sp)));
        bottom.spawn(row(8.0)).with_children(|r| {
            button(r, "Back", Action::Go(Screen::Title), false, true, 0.0);
            button(r, &label, Action::Start, true, play.is_some(), 1.0);
        });
    });
}

fn spawn_scenarios(root: &mut Kids) {
    root.spawn(Node { width: Val::Px(SIDE_PX + 140.0), ..column(8.0) }).with_children(|col| {
        col.spawn((Text::new("Scenarios"), text(30.0, INK)));
        col.spawn((Text::new("Instant presets on the built-in test neighborhood."), text(SMALL_SIZE, INK_DIM)));
        for (i, sc) in mechanics::game::SCENARIOS.iter().enumerate() {
            choice(col, Val::Percent(100.0), Action::Scenario(i), false, true, sc.name, Some(sc.summary));
        }
        col.spawn(row(8.0)).with_children(|r| {
            button(r, "Back", Action::Go(Screen::Title), false, true, 1.0);
        });
    });
}

fn spawn_saves(root: &mut Kids, menu: &Menu) {
    let saves = menu.saves.as_slice();
    root.spawn(Node { width: Val::Px(SIDE_PX + 120.0), ..column(8.0) }).with_children(|col| {
        col.spawn((Text::new("Load game"), text(30.0, INK)));
        if let Some(msg) = menu.saves.is_loading().then_some("Loading saves...").or_else(|| saves.is_empty().then_some("No saved games")) {
            col.spawn((Text::new(msg), text(TEXT_SIZE, INK_DIM)));
        }
        let start = menu.page * PAGE_SAVES;
        for (i, s) in saves.iter().skip(start).take(PAGE_SAVES).enumerate() {
            let abs = start + i;
            let line = match &s.detail { Ok(d) => d.clone(), Err(e) => clip(&format!("Unreadable: {e}"), 54) };
            col.spawn(row(8.0)).with_children(|r| {
                r.spawn(Node { flex_grow: 1.0, ..default() }).with_children(|c| choice(c, Val::Percent(100.0), Action::Load(abs), false, s.detail.is_ok(), &s.title, Some(&line)));
                button(r, if menu.sure == Some(abs) { "Sure?" } else { "Delete" }, Action::Forget(abs), false, true, 0.0);
            });
        }
        col.spawn(row(8.0)).with_children(|r| {
            button(r, "Back", Action::Go(Screen::Title), false, true, 1.0);
            if saves.len() > PAGE_SAVES {
                button(r, "<", Action::Page(menu.page.saturating_sub(1)), false, menu.page > 0, 0.0);
                button(r, ">", Action::Page(menu.page + 1), false, (menu.page + 1) * PAGE_SAVES < saves.len(), 0.0);
            }
        });
    });
}

fn clock_text(l: &Launch, secs: u64) -> String {
    format!("Step {} of {}: {}  {}:{:02}", l.took.len() + 1, l.steps.len(), l.step().label(), secs / 60, secs % 60)
}

fn spawn_loading(root: &mut Kids, l: &Launch) {
    let faint = INK_DIM.with_alpha(0.5);
    let has_err = l.error.is_some();
    root.spawn((Text::new(&l.title), text(30.0, INK)));
    if let Some((why, log)) = &l.error {
        root.spawn((Text::new(*why), text(TEXT_SIZE, WARN)));
        root.spawn((Text::new(format!("Details saved in {}", log.display())), text(SMALL_SIZE, INK_DIM)));
    } else {
        root.spawn((LoadPart::Clock, Text::new(clock_text(l, l.started.elapsed().as_secs())), text(TEXT_SIZE, AMBER)));
        root.spawn((Node { width: Val::Px(BAR_PX), height: Val::Px(10.0), border_radius: BorderRadius::MAX, overflow: Overflow::clip(), ..default() }, BackgroundColor(BTN)))
            .with_child((LoadPart::Bar, Node { width: Val::Percent(l.done() * 100.0), height: Val::Percent(100.0), ..default() }, BackgroundColor(AMBER)));
    }
    root.spawn(row(28.0)).with_children(|r| {
        r.spawn(Node { width: Val::Px(STEP_PX), ..column(6.0) }).with_children(|c| {
            for (i, step) in l.steps.iter().enumerate() {
                let (label, ink) = match l.took.get(i) {
                    Some(s) => (format!("Done, {s:.0} s"), INK),
                    None if i > l.took.len() => ("Waiting".into(), faint),
                    None if has_err => ("Failed".into(), WARN),
                    None => ("Working".into(), AMBER),
                };
                kv_row(c, step.label(), &label, ink);
            }
        });
        if let Some(h) = &l.preview {
            r.spawn((Node { width: Val::Px(PREVIEW_PX), height: Val::Px(PREVIEW_PX), ..default() }, ImageNode::new(h.clone())));
        } else {
            for chunk in l.sources[..l.sources.len().min(SOURCE_SLOTS)].chunks(SOURCE_ROWS).take(SOURCE_COLS) {
                r.spawn(Node { width: Val::Px(SOURCE_PX), ..column(4.0) }).with_children(|c| {
                    for (name, status) in chunk {
                        let (label, ink) = match status { Status::Waiting => ("Waiting", faint), Status::Loading => ("Loading", AMBER), Status::Loaded => ("Loaded", INK), Status::Unavailable => ("Unavailable", WARN), Status::Skipped => ("Not needed", faint) };
                        kv_row(c, &clip(&name.split(" (").next().unwrap_or(name).replace('_', " "), 28), label, ink);
                    }
                });
            }
        }
    });
    root.spawn(row(8.0)).with_children(|r| {
        if has_err { button(r, "Try again", Action::Retry, true, true, 0.0); }
        button(r, if has_err { "Back" } else { "Cancel" }, Action::Cancel, false, true, 0.0);
    });
}

pub(super) fn sync_ui(
    mut commands: Commands,
    mut menu: ResMut<Menu>,
    settings_ui: Res<crate::ui::settings::SettingsUi>,
    mut roots: Query<(Entity, &mut Visibility), With<MenuRoot>>,
    sides: Query<Entity, With<StartSide>>,
    mut rendered: Local<Option<Screen>>,
) {
    let want_vis = if settings_ui.open { Visibility::Hidden } else { Visibility::Inherited };
    for (_, mut v) in &mut roots {
        v.set_if_neq(want_vis);
    }
    if roots.is_empty() { *rendered = None; }
    let screen = menu.screen;
    let changed = *rendered != Some(screen);
    if !changed && !menu.dirty_ui { return; }
    menu.dirty_ui = false;
    if screen == Screen::Start && !changed {
        if let Ok(side) = sides.single() {
            commands.entity(side).despawn_related::<Children>().with_children(|s| spawn_start_side(s, &menu));
            return;
        }
    }
    *rendered = Some(screen);
    for (e, _) in &roots { commands.entity(e).despawn(); }
    commands.spawn((MenuRoot, cover(), want_vis)).with_children(|root| {
        match screen {
            Screen::Title => spawn_title(root, &menu),
            Screen::Start => { spawn_start_shell(root); menu.dirty_map = true; }
            Screen::Scenarios => spawn_scenarios(root),
            Screen::Saves => spawn_saves(root, &menu),
            Screen::Loading => if let Some(l) = &menu.launch { spawn_loading(root, l); },
        }
        if screen != Screen::Title {
            root.spawn((Node { position_type: PositionType::Absolute, bottom: Val::Px(10.0), right: Val::Px(14.0), ..default() }, Text::new(area_describer::OSM_ATTRIBUTION.replace('\u{a9}', "(c)")), text(11.0, INK_DIM)));
        }
    });
    if screen == Screen::Start { menu.dirty_ui = true; }
}

pub(super) fn sync_map(
    mut menu: ResMut<Menu>,
    mut parts: Query<(&MapPart, &mut Node, &mut Visibility), Without<TileSlot>>,
    mut slots: Query<(&TileSlot, &mut Node, &mut ImageNode, &mut Visibility), Without<MapPart>>,
) {
    if !menu.dirty_map || menu.screen != Screen::Start || parts.is_empty() { return; }
    menu.dirty_map = false;
    let has_spot = menu.spot.is_some();
    for (part, mut node, mut vis) in &mut parts {
        match part {
            MapPart::Empty => (node.display, *vis) = if has_spot { (Display::None, Visibility::Hidden) } else { (Display::Flex, Visibility::Inherited) },
            MapPart::Inner => (node.display, *vis) = if has_spot { (Display::Flex, Visibility::Inherited) } else { (Display::None, Visibility::Hidden) },
            MapPart::Unavail => { vis.set_if_neq(if menu.spot.as_ref().is_some_and(|c| c.failed) { Visibility::Inherited } else { Visibility::Hidden }); }
            MapPart::Pin => if let Some(c) = &menu.spot {
                let (k, (x, y)) = (MAP_PX as f64 / c.view.size_px(), c.view.px_of(c.lat, c.lon));
                (node.left, node.top) = (Val::Px((x * k) as f32 - PIN_PX / 2.0), Val::Px((y * k) as f32 - PIN_PX / 2.0));
            },
        }
    }
    let Some(c) = &menu.spot else { return };
    let (n_side, tile) = (c.view.n as usize, MAP_PX / c.view.n as f32);
    for (TileSlot(i), mut node, mut img, mut vis) in &mut slots {
        let Some(slot) = c.tiles.get(*i) else { vis.set_if_neq(Visibility::Hidden); continue; };
        let (l, t, s) = (Val::Px((*i % n_side) as f32 * tile), Val::Px((*i / n_side) as f32 * tile), Val::Px(tile + 2.0));
        if node.left != l || node.top != t || node.width != s { (node.left, node.top, node.width, node.height) = (l, t, s, s); }
        match slot {
            Some(h) => { if img.image != *h { img.image = h.clone(); } vis.set_if_neq(Visibility::Inherited); }
            None => { vis.set_if_neq(Visibility::Hidden); }
        }
    }
}

pub(super) fn tick_loading(menu: Res<Menu>, mut parts: Query<(&LoadPart, &mut Node, Option<&mut Text>)>) {
    let Some(l) = menu.launch.as_ref().filter(|l| menu.screen == Screen::Loading && l.error.is_none()) else { return };
    for (part, mut node, txt) in &mut parts {
        match part {
            LoadPart::Clock => if let Some(mut t) = txt {
                let s = clock_text(l, l.started.elapsed().as_secs());
                if t.0 != s { t.0 = s; }
            },
            LoadPart::Bar => {
                let w = Val::Percent(l.done() * 100.0);
                if node.width != w { node.width = w; }
            }
        }
    }
}
