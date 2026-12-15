//! The redesigned window HUD: top-left structured location/compass/time card with optional F3
//! debug section, centered top toast for notices, subtle bottom-left key-hint bar, mouse-lock
//! reticle, and rich structured modals for Settings (F10) and Controls Reference (F1).

use super::cutaway::Cutaway;
use super::settings::{category_of, node_hovered, CategoryTab, RowSlot, RowValue, ScrollRail, Settings, SliderTrack, CATEGORIES};
use super::video::Recording;
use super::{
    card_border, format_date, hud_suppressed, modal_bg, panel_bg, scrim_bg, set_bc, set_bg,
    set_disp, set_tc, set_text, spawn_close_btn, spawn_keycap, text_color, title_case, HudBlock,
    UiFonts, COL_ACCENT, COL_DANGER, COL_DIVIDER, COL_KEYCAP_BG, COL_KEYCAP_BORDER, COL_MUTED,
    COL_OK, COL_ROW_HOVER, COL_ROW_SELECTED, COL_WARN, RADIUS_CARD, RADIUS_PILL,
};
use crate::audio;
use crate::camera::controls::View;
use crate::camera::zoom::Zoom;
use crate::camera::{Cam, Mode};
use crate::defs::Defs;
use crate::light::{Conditions, Lighting};
use crate::stream::stats::Stats;
use crate::TheMap;
use bevy::diagnostic::{DiagnosticsStore, FrameTimeDiagnosticsPlugin};
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::ui::UiGlobalTransform;
use map::schema::Map;
use render_kit::plane::{inside, line_near};

/// what the map has where the camera stands
#[derive(Debug, Default, PartialEq)]
pub struct Here {
    pub lat: f64,
    pub lon: f64,
    pub street: String,
    pub lot: String,
    pub building: String,
}

#[inline]
fn ring_may_hold(rings: &[Vec<[f64; 2]>], p: [f64; 2]) -> bool {
    let Some(outer) = rings.first() else { return false };
    let (mut x0, mut y0, mut x1, mut y1) = (f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
    for q in outer {
        x0 = x0.min(q[0]);
        y0 = y0.min(q[1]);
        x1 = x1.max(q[0]);
        y1 = y1.max(q[1]);
    }
    p[0] >= x0 && p[0] <= x1 && p[1] >= y0 && p[1] <= y1
}

pub fn here(map: &Map, x: f64, y: f64) -> Here {
    let p = [x, y];
    let (lat, lon) = map::proj::Proj::new(map.meta.lat, map.meta.lon).inv(geo::Coord { x, y });
    let mut best_d = f64::INFINITY;
    let mut street_name: Option<&str> = None;
    for s in &map.streets {
        if s.name.is_empty() || s.line.is_empty() {
            continue;
        }
        let (mut x0, mut y0, mut x1, mut y1) = (f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
        for q in &s.line {
            x0 = x0.min(q[0]);
            y0 = y0.min(q[1]);
            x1 = x1.max(q[0]);
            y1 = y1.max(q[1]);
        }
        if x < x0 - best_d || x > x1 + best_d || y < y0 - best_d || y > y1 + best_d {
            continue;
        }
        if let Some((d, _, _)) = line_near(&s.line, p) {
            if d < best_d {
                best_d = d;
                street_name = Some(s.name.as_str());
            }
        }
    }
    let street = street_name.unwrap_or_default().to_string();
    let lot = map
        .lots
        .iter()
        .find(|l| ring_may_hold(&l.rings, p) && inside(&l.rings, p))
        .map(|l| title_case(l.land_use.trim()))
        .unwrap_or_default();
    let building = map
        .buildings
        .iter()
        .find(|b| ring_may_hold(&b.rings, p) && inside(&b.rings, p))
        .map(|b| {
            let kind = title_case(if !b.use_.is_empty() { &b.use_ } else { &b.kind });
            let year = b.year.map(|y| format!(", {y}")).unwrap_or_default();
            format!("{kind} ({} storeys, {:.0} m{year})", b.levels, b.eave)
        })
        .unwrap_or_default();
    Here { lat, lon, street, lot, building }
}

/// strips an internal site-code prefix like `"de_0045 (commercial_strip), "` when a human place label follows
pub fn clean_place_label(raw: &str) -> &str {
    let trimmed = raw.trim();
    if let Some((head, tail)) = trimmed.split_once(", ") {
        let has_code = head.contains('_') && head.contains('(') && head.ends_with(')');
        if has_code && !tail.trim().is_empty() {
            return tail.trim();
        }
    }
    trimmed
}

/// truncates `s` to at most `max_chars` characters, appending `…` when trimmed
fn truncate_ellipsis(s: String, max_chars: usize) -> String {
    if s.chars().count() > max_chars {
        let trunc: String = s.chars().take(max_chars.saturating_sub(1)).collect();
        format!("{}…", trunc.trim_end())
    } else {
        s
    }
}

/// formats a raw geocoder/Nominatim address concisely for a single-line HUD subtitle so long
/// addresses never wrap into 3 lines or clip the environment line below
pub fn format_place_label(raw: &str, current_street: &str) -> String {
    let cleaned = clean_place_label(raw);
    let parts: Vec<&str> = cleaned.split(',').map(str::trim).filter(|s| !s.is_empty()).collect();
    let concise = if parts.len() <= 2 {
        cleaned.to_string()
    } else {
        let is_postal_or_num = |s: &str| {
            let digits = s.chars().filter(|c| c.is_ascii_digit()).count();
            digits > 0 && digits * 2 >= s.len()
        };
        let is_admin_clutter = |s: &str| {
            let lo = s.to_lowercase();
            lo.contains("county")
                || lo.contains("arrondissement")
                || lo.contains("metropolitan")
                || lo.contains("borough of")
                || lo.starts_with("district ")
        };
        let mut kept: Vec<&str> = parts
            .iter()
            .copied()
            .filter(|s| !is_postal_or_num(s) && !is_admin_clutter(s))
            .collect();
        // drop trailing country when at least city + region/state remain
        if kept.len() >= 3 {
            kept.pop();
        }
        // drop leading street when primary street title is already shown and city + region remain
        if kept.len() >= 3 && !current_street.is_empty() {
            kept.remove(0);
        }
        if kept.len() > 2 {
            let n = kept.len();
            kept = vec![kept[n - 2], kept[n - 1]];
        }
        if kept.is_empty() {
            cleaned.to_string()
        } else {
            kept.join(", ")
        }
    };
    truncate_ellipsis(concise, 44)
}

pub fn mode_name(cam: &Cam, mode: Mode) -> &'static str {
    match (cam.top, mode) {
        (Some(_), _) => "Top",
        (None, Mode::Walk) => "Walk",
        (None, Mode::Third) => "Third",
        (None, Mode::Fly) => "Fly",
    }
}

/// 8-point cardinal compass label for a bearing in degrees (0 = N, 90 = E)
pub fn compass(yaw: f64) -> &'static str {
    const DIRS: [&str; 8] = ["N", "NE", "E", "SE", "S", "SW", "W", "NW"];
    let idx = ((yaw.rem_euclid(360.0) + 22.5) / 45.0).floor() as usize % 8;
    DIRS[idx]
}

/// formats decimal hours (0..24) cleanly as HH:MM
pub fn format_hour(h: f64) -> String {
    let total_min = (h.rem_euclid(24.0) * 60.0).floor() as u32 % (24 * 60);
    format!("{:02}:{:02}", total_min / 60, total_min % 60)
}

/// a line shown briefly in the top-center toast (saved screenshots, marks, follow changes, feedback)
#[derive(Resource, Default)]
pub struct Notice {
    pub text: String,
    pub until: f64,
}

#[derive(Resource, Default)]
pub struct Debug(pub bool);

#[derive(Resource, Default)]
pub struct Help(pub bool);

/// whether the corner HUD (readout, minimap, play bars) is shown; toggled by the `hud` key
#[derive(Resource)]
pub struct HudVisible(pub bool);

impl Default for HudVisible {
    fn default() -> Self {
        HudVisible(true)
    }
}

/// marker on centered modal cards so clicking outside them on the scrim closes the modal
#[derive(Component)]
pub struct ModalCard;

/// clickable header close (`×`) button on the Settings and Controls modals
#[derive(Component)]
pub struct ModalClose;

/// clickable hotkey chip in the bottom-left HUD hint strip
#[derive(Component, Clone, Copy)]
pub struct HintSlot(pub usize);

/// action triggered by clicking a chip in the bottom-left HUD hint strip
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HintAction {
    Help,
    Settings,
    Hud,
    Map,
    CameraMode,
    Follow,
    Pause,
}

/// single source of truth for the bottom-left hotkey strip labels and click actions
pub fn hint_entries(settings: &Settings, play: Option<&crate::play::Play>) -> Vec<(String, &'static str, HintAction)> {
    match play {
        Some(p) => {
            let fourth = if p.is_following() {
                ("Tab".into(), "Next", HintAction::Follow)
            } else if p.has_followable() {
                ("Tab".into(), "Follow", HintAction::Follow)
            } else {
                (settings.label("mode"), "Camera", HintAction::CameraMode)
            };
            vec![
                (settings.label("help"), "Controls", HintAction::Help),
                (settings.label("settings"), "Settings", HintAction::Settings),
                (settings.label("map"), "Map", HintAction::Map),
                fourth,
                ("Esc".into(), "Pause", HintAction::Pause),
            ]
        }
        None => vec![
            (settings.label("help"), "Controls", HintAction::Help),
            (settings.label("hud"), "HUD", HintAction::Hud),
            (settings.label("settings"), "Settings", HintAction::Settings),
            (settings.label("map"), "Map", HintAction::Map),
        ],
    }
}

const MAX_HELP_ROWS: usize = 8;
const HINT_SLOTS: usize = 5;

struct SlotEntities {
    section: Entity,
    section_text: Entity,
    row: Entity,
    label: Entity,
    conflict: Entity,
    slider_track: Entity,
    slider_fill: Entity,
    slider_thumb: Entity,
    value_pill: Entity,
    value_text: Entity,
}

struct HelpGroupEntities {
    container: Entity,
    header: Entity,
    rows: [(Entity, Entity, Entity); MAX_HELP_ROWS],
}

/// direct entity handles for every HUD and modal node spawned at startup (zero disjoint query boilerplate)
#[derive(Resource)]
pub struct HudHandles {
    readout: Entity,
    title: Entity,
    mode_text: Entity,
    status_chip: Entity,
    status_text: Entity,
    sub: Entity,
    env: Entity,
    debug_block: Entity,
    debug_text: Entity,
    toast: Entity,
    toast_text: Entity,
    hint_bar: Entity,
    hint_items: [(Entity, Entity, Entity); HINT_SLOTS],
    reticle: Entity,
    scrim: Entity,
    settings_card: Entity,
    settings_count: Entity,
    cat_tabs: [(Entity, Entity); 6],
    up_hint: Entity,
    down_hint: Entity,
    scroll_thumb: Entity,
    slots: Vec<SlotEntities>,
    help_card: Entity,
    help_close: Entity,
    help_footer: Entity,
    help_groups: [HelpGroupEntities; 4],
}

/// grouped controls reference sections built dynamically from the player's current bindings
pub fn help_sections(s: &Settings, play_mode: bool) -> (Vec<(&'static str, Vec<(String, &'static str)>)>, Vec<(&'static str, Vec<(String, &'static str)>)>) {
    let k = |a: &str| s.label(a);
    let left = vec![
        (
            "MOVEMENT",
            vec![
                (format!("{} {} {} {}", k("forward"), k("left"), k("back"), k("right")), "Move"),
                (k("run"), "Run / fast fly"),
                (format!("{} / {}", k("up"), k("down")), "Fly up / down"),
                (format!("{} / {}", k("turn_left"), k("turn_right")), "Turn left / right"),
                ("Drag L/R · dbl-click".into(), "Look / lock mouse"),
                ("Wheel · middle-click".into(), "Zoom / reset zoom"),
            ],
        ),
        (
            "CAMERA",
            vec![
                (k("mode"), "Cycle walk / third / fly"),
                (k("fly"), "Toggle free fly"),
                (k("top"), "Top view (L-pan, R-rotate)"),
                (k("cutaway"), "Third-person wall cutaway"),
                (format!("{} / Shift+{}", k("view"), k("view")), "Next / prev viewpoint"),
                (k("markers"), "Toggle viewpoint markers"),
            ],
        ),
    ];
    let mut right = vec![(
        "INTERFACE",
        vec![
            (format!("{} / click map", k("map")), "Expand whole map"),
            (k("settings"), "Open settings"),
            (k("hud"), "Hide / show HUD"),
            (k("fullscreen"), "Toggle fullscreen"),
            (k("debug"), "Toggle debug stats"),
            (format!("{} / {} / {}", k("screenshot"), k("mark"), k("record")), "Shot / mark / record"),
            ("Esc".into(), if play_mode { "Pause / close overlays" } else { "Close overlays / quit" }),
        ],
    )];
    if play_mode {
        right.push((
            "PLAY & ACTIONS",
            vec![
                ("Click ground / map".into(), "Walk to point"),
                ("0–4 · Tab / Shift+Tab".into(), "Sim speed / follow wildlife"),
                (format!("{} / {} / {}", k("pause"), k("save"), k("load")), "Pause / quick save / load"),
                (format!("{} {} {} {}", k("use"), k("knock"), k("carry"), k("drop")), "Use / knock / carry / drop"),
                (format!("{} {} {} {}", k("kingdom"), k("call"), k("swipe"), k("greet")), "Kingdom / call / swipe / greet"),
                (format!("{} · {} ({})", k("jump"), k("sneak"), k("sneak_toggle")), "Jump / sneak (toggle)"),
                (format!("{} / {}", k("skip"), k("reach")), "Skip time / reach overlay"),
            ],
        ));
    }
    (left, right)
}

/// flattened controls reference summary built from `help_sections`
#[cfg(test)]
pub fn help_text(s: &Settings, play_mode: bool) -> String {
    let (left, right) = help_sections(s, play_mode);
    let mut out = vec![format!("Controls (Esc or {} closes)", s.label("help"))];
    for (heading, rows) in left.into_iter().chain(right) {
        out.push(format!("\n{heading}"));
        for (keys, desc) in rows {
            out.push(format!("  {keys} — {desc}"));
        }
    }
    out.join("\n")
}

/// concise human-readable triangle count for the F3 debug readout
pub fn format_tris(n: usize) -> String {
    if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1_000_000.0)
    } else if n >= 1_000 {
        format!("{:.1}k", n as f64 / 1_000.0)
    } else {
        n.to_string()
    }
}

const SLIDER_W: f32 = 112.0;
const SLIDER_THUMB: f32 = 10.0;

pub fn spawn(mut commands: Commands, defs: Res<Defs>, fonts: Res<UiFonts>) {
    let d = &defs.ui;
    let m = Val::Px(d.margin as f32);
    let b = UiRect::all(Val::Px(d.border_px as f32));
    let fs = d.font_size as f32;

    // 1. Top-left structured location, compass, and environment card
    let mut title = Entity::PLACEHOLDER;
    let mut mode_text = Entity::PLACEHOLDER;
    let mut status_chip = Entity::PLACEHOLDER;
    let mut status_text = Entity::PLACEHOLDER;
    let mut sub = Entity::PLACEHOLDER;
    let mut env = Entity::PLACEHOLDER;
    let mut debug_block = Entity::PLACEHOLDER;
    let mut debug_text = Entity::PLACEHOLDER;
    let readout = commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: m,
                top: m,
                max_width: Val::Px(460.0),
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(5.0),
                padding: UiRect::axes(Val::Px(14.0), Val::Px(11.0)),
                border: b,
                border_radius: BorderRadius::all(Val::Px(RADIUS_CARD)),
                ..default()
            },
            card_border(d),
            panel_bg(d),
            GlobalZIndex(super::Z_HUD),
            HudBlock,
        ))
        .with_children(|card| {
            card.spawn(Node {
                flex_direction: FlexDirection::Row,
                flex_wrap: FlexWrap::Wrap,
                align_items: AlignItems::Center,
                column_gap: Val::Px(8.0),
                row_gap: Val::Px(4.0),
                ..default()
            })
            .with_children(|row| {
                title = row.spawn((Text::new(""), fonts.font_bold(fs + 1.5), TextColor(text_color(d)))).id();
                row.spawn((
                    Node {
                        padding: UiRect::axes(Val::Px(7.0), Val::Px(2.0)),
                        border_radius: BorderRadius::all(Val::Px(RADIUS_PILL)),
                        ..default()
                    },
                    BackgroundColor(Color::srgba_u8(46, 78, 118, 210)),
                ))
                .with_children(|pill| {
                    mode_text = pill.spawn((Text::new(""), fonts.font_bold((fs - 2.0).max(11.0)), TextColor(COL_ACCENT))).id();
                });
                status_chip = row
                    .spawn((
                        Node {
                            padding: UiRect::axes(Val::Px(7.0), Val::Px(2.0)),
                            border_radius: BorderRadius::all(Val::Px(RADIUS_PILL)),
                            display: Display::None,
                            ..default()
                        },
                        BackgroundColor(Color::srgba_u8(96, 62, 24, 220)),
                    ))
                    .with_children(|pill| {
                        status_text = pill.spawn((Text::new(""), fonts.font_bold((fs - 2.0).max(11.0)), TextColor(COL_WARN))).id();
                    })
                    .id();
            });
            sub = card.spawn((Text::new(""), TextLayout::no_wrap(), fonts.font_regular((fs - 1.5).max(11.5)), TextColor(COL_MUTED))).id();
            env = card.spawn((Text::new(""), TextLayout::no_wrap(), fonts.font_regular((fs - 1.0).max(12.0)), TextColor(Color::srgb_u8(206, 216, 230)))).id();
            debug_block = card
                .spawn((
                    Node {
                        width: Val::Percent(100.0),
                        flex_direction: FlexDirection::Column,
                        row_gap: Val::Px(4.0),
                        margin: UiRect::top(Val::Px(4.0)),
                        padding: UiRect::top(Val::Px(6.0)),
                        border: UiRect::top(Val::Px(1.0)),
                        display: Display::None,
                        ..default()
                    },
                    BorderColor::all(COL_DIVIDER),
                ))
                .with_children(|dbg| {
                    debug_text = dbg
                        .spawn((
                            Text::new(""),
                            TextLayout::no_wrap(),
                            fonts.font_regular((fs - 2.0).max(11.0)),
                            TextColor(COL_MUTED),
                        ))
                        .id();
                })
                .id();
        })
        .id();

    // 2. Centered top toast pill for transient notices
    let mut toast_text = Entity::PLACEHOLDER;
    let toast = commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                top: Val::Px(14.0),
                left: Val::Px(0.0),
                right: Val::Px(0.0),
                justify_content: JustifyContent::Center,
                display: Display::None,
                ..default()
            },
            GlobalZIndex(super::Z_PLAY_MODAL + 2),
            Pickable::IGNORE,
        ))
        .with_children(|wrap| {
            wrap.spawn((
                Node {
                    padding: UiRect::axes(Val::Px(14.0), Val::Px(7.0)),
                    border: b,
                    border_radius: BorderRadius::all(Val::Px(RADIUS_CARD)),
                    ..default()
                },
                BorderColor::all(Color::srgba_u8(116, 184, 248, 150)),
                modal_bg(d),
            ))
            .with_children(|pill| {
                toast_text = pill.spawn((Text::new(""), fonts.font_bold(fs - 0.5), TextColor(text_color(d)))).id();
            });
        })
        .id();

    // 3. Minimal bottom-left keycap hotkey strip
    let mut hint_items = [(Entity::PLACEHOLDER, Entity::PLACEHOLDER, Entity::PLACEHOLDER); HINT_SLOTS];
    let hint_bar = commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: m,
                bottom: m,
                flex_direction: FlexDirection::Row,
                align_items: AlignItems::Center,
                column_gap: Val::Px(10.0),
                padding: UiRect::axes(Val::Px(10.0), Val::Px(5.0)),
                border: b,
                border_radius: BorderRadius::all(Val::Px(6.0)),
                ..default()
            },
            card_border(d),
            BackgroundColor(Color::srgba_u8(d.panel[0], d.panel[1], d.panel[2], 196)),
            GlobalZIndex(super::Z_HUD),
            HudBlock,
        ))
        .with_children(|bar| {
            let cap_fs = (fs - 2.5).max(10.5);
            let lbl_fs = (fs - 2.0).max(11.0);
            for (idx, slot) in hint_items.iter_mut().enumerate() {
                let mut key_e = Entity::PLACEHOLDER;
                let mut lbl_e = Entity::PLACEHOLDER;
                let item_e = bar
                    .spawn((
                        Node {
                            flex_direction: FlexDirection::Row,
                            align_items: AlignItems::Center,
                            column_gap: Val::Px(5.0),
                            padding: UiRect::axes(Val::Px(4.0), Val::Px(2.0)),
                            border_radius: BorderRadius::all(Val::Px(RADIUS_PILL)),
                            display: Display::None,
                            ..default()
                        },
                        BackgroundColor(Color::NONE),
                        HintSlot(idx),
                    ))
                    .with_children(|it| {
                        (_, key_e) = spawn_keycap(it, &fonts, cap_fs, "", COL_ACCENT);
                        lbl_e = it.spawn((Text::new(""), fonts.font_regular(lbl_fs), TextColor(Color::srgb_u8(188, 200, 216)))).id();
                    })
                    .id();
                *slot = (item_e, key_e, lbl_e);
            }
        })
        .id();

    // 4. Subtle center reticle shown only while mouse capture is locked
    let full = Node {
        position_type: PositionType::Absolute,
        left: Val::Px(0.0),
        right: Val::Px(0.0),
        top: Val::Px(0.0),
        bottom: Val::Px(0.0),
        justify_content: JustifyContent::Center,
        align_items: AlignItems::Center,
        display: Display::None,
        ..default()
    };
    let reticle = commands
        .spawn((full.clone(), GlobalZIndex(super::Z_HUD), Pickable::IGNORE))
        .with_children(|c| {
            c.spawn((
                Node { width: Val::Px(6.0), height: Val::Px(6.0), border: UiRect::all(Val::Px(1.0)), border_radius: BorderRadius::MAX, ..default() },
                BackgroundColor(Color::srgba_u8(245, 245, 240, 215)),
                BorderColor::all(Color::srgba_u8(10, 12, 16, 210)),
                Pickable::IGNORE,
            ));
        })
        .id();

    // 5. Centered modal scrim hosting SettingsCard (F10) or HelpCard (F1)
    let vis_slots = d.settings_visible.max(1);
    let mut settings_card = Entity::PLACEHOLDER;
    let mut settings_count = Entity::PLACEHOLDER;
    let mut cat_tabs = [(Entity::PLACEHOLDER, Entity::PLACEHOLDER); 6];
    let mut up_hint = Entity::PLACEHOLDER;
    let mut down_hint = Entity::PLACEHOLDER;
    let mut scroll_thumb = Entity::PLACEHOLDER;
    let mut slots = Vec::with_capacity(vis_slots);
    let mut help_card = Entity::PLACEHOLDER;
    let mut help_close = Entity::PLACEHOLDER;
    let mut help_footer = Entity::PLACEHOLDER;
    let mut help_groups = std::array::from_fn(|_| HelpGroupEntities {
        container: Entity::PLACEHOLDER,
        header: Entity::PLACEHOLDER,
        rows: [(Entity::PLACEHOLDER, Entity::PLACEHOLDER, Entity::PLACEHOLDER); MAX_HELP_ROWS],
    });

    let scrim = commands
        .spawn((full, scrim_bg(), GlobalZIndex(super::Z_MODAL)))
        .with_children(|sc| {
            settings_card = sc
                .spawn((
                    Node {
                        width: Val::Px(660.0),
                        max_width: Val::Percent(92.0),
                        flex_direction: FlexDirection::Column,
                        row_gap: Val::Px(4.0),
                        padding: UiRect::axes(Val::Px(20.0), Val::Px(16.0)),
                        border: b,
                        border_radius: BorderRadius::all(Val::Px(10.0)),
                        display: Display::None,
                        ..default()
                    },
                    card_border(d),
                    modal_bg(d),
                    ModalCard,
                ))
                .with_children(|card| {
                    card.spawn((
                        Node {
                            flex_direction: FlexDirection::Row,
                            justify_content: JustifyContent::SpaceBetween,
                            align_items: AlignItems::Center,
                            margin: UiRect::bottom(Val::Px(6.0)),
                            padding: UiRect::bottom(Val::Px(8.0)),
                            border: UiRect::bottom(Val::Px(1.0)),
                            ..default()
                        },
                        BorderColor::all(COL_DIVIDER),
                    ))
                    .with_children(|hdr| {
                        hdr.spawn((Text::new("Settings"), fonts.font_bold(fs + 6.0), TextColor(text_color(d))));
                        hdr.spawn(Node { flex_direction: FlexDirection::Row, align_items: AlignItems::Center, column_gap: Val::Px(10.0), ..default() })
                            .with_children(|rhs| {
                                settings_count = rhs.spawn((Text::new(""), fonts.font_regular(fs - 1.0), TextColor(COL_MUTED))).id();
                                spawn_close_btn(rhs, &fonts, fs, ModalClose);
                            });
                    });
                    card.spawn(Node {
                        flex_direction: FlexDirection::Row,
                        flex_wrap: FlexWrap::Wrap,
                        column_gap: Val::Px(6.0),
                        row_gap: Val::Px(4.0),
                        margin: UiRect::bottom(Val::Px(6.0)),
                        ..default()
                    })
                    .with_children(|bar| {
                        let tab_fs = (fs - 2.5).max(10.5);
                        for (idx, &cat_name) in CATEGORIES.iter().enumerate() {
                            let mut txt_e = Entity::PLACEHOLDER;
                            let pill_e = bar
                                .spawn((
                                    Node {
                                        padding: UiRect::axes(Val::Px(9.0), Val::Px(3.5)),
                                        border: UiRect::all(Val::Px(1.0)),
                                        border_radius: BorderRadius::all(Val::Px(RADIUS_PILL)),
                                        ..default()
                                    },
                                    BackgroundColor(Color::srgba_u8(26, 34, 48, 200)),
                                    BorderColor::all(Color::srgba_u8(96, 114, 140, 90)),
                                    CategoryTab(idx),
                                ))
                                .with_children(|t| {
                                    txt_e = t.spawn((Text::new(cat_name), fonts.font_bold(tab_fs), TextColor(COL_MUTED))).id();
                                })
                                .id();
                            cat_tabs[idx] = (pill_e, txt_e);
                        }
                    });
                    up_hint = card
                        .spawn((
                            Text::new(""),
                            fonts.font_regular((fs - 2.0).max(11.0)),
                            TextColor(COL_MUTED),
                            Node { display: Display::None, margin: UiRect::bottom(Val::Px(2.0)), ..default() },
                        ))
                        .id();
                    card.spawn(Node {
                        flex_direction: FlexDirection::Row,
                        column_gap: Val::Px(10.0),
                        align_items: AlignItems::Stretch,
                        ..default()
                    })
                    .with_children(|body| {
                        body.spawn(Node {
                            flex_grow: 1.0,
                            min_height: Val::Px(460.0),
                            flex_direction: FlexDirection::Column,
                            row_gap: Val::Px(3.0),
                            ..default()
                        })
                        .with_children(|list| {
                            for slot in 0..vis_slots {
                                let mut section_text = Entity::PLACEHOLDER;
                                let section = list
                                    .spawn(Node {
                                        margin: UiRect::new(Val::Px(4.0), Val::Px(0.0), Val::Px(6.0), Val::Px(2.0)),
                                        display: Display::None,
                                        ..default()
                                    })
                                    .with_children(|sec| {
                                        section_text = sec.spawn((Text::new(""), fonts.font_bold((fs - 2.5).max(10.5)), TextColor(COL_ACCENT))).id();
                                    })
                                    .id();
                                let mut label = Entity::PLACEHOLDER;
                                let mut conflict = Entity::PLACEHOLDER;
                                let mut slider_track = Entity::PLACEHOLDER;
                                let mut slider_fill = Entity::PLACEHOLDER;
                                let mut slider_thumb = Entity::PLACEHOLDER;
                                let mut value_pill = Entity::PLACEHOLDER;
                                let mut value_text = Entity::PLACEHOLDER;
                                let row = list
                                    .spawn((
                                        Node {
                                            flex_direction: FlexDirection::Row,
                                            justify_content: JustifyContent::SpaceBetween,
                                            align_items: AlignItems::Center,
                                            padding: UiRect::axes(Val::Px(10.0), Val::Px(5.0)),
                                            border: UiRect::left(Val::Px(3.0)),
                                            border_radius: BorderRadius::all(Val::Px(5.0)),
                                            display: Display::None,
                                            ..default()
                                        },
                                        BackgroundColor(Color::NONE),
                                        BorderColor::all(Color::NONE),
                                        RowSlot(slot),
                                    ))
                                    .with_children(|r| {
                                        label = r.spawn((Text::new(""), fonts.font_regular(fs), TextColor(text_color(d)))).id();
                                        r.spawn(Node {
                                            flex_direction: FlexDirection::Row,
                                            align_items: AlignItems::Center,
                                            column_gap: Val::Px(8.0),
                                            ..default()
                                        })
                                        .with_children(|rhs| {
                                            conflict = rhs
                                                .spawn((
                                                    Text::new(""),
                                                    fonts.font_regular((fs - 2.0).max(11.0)),
                                                    TextColor(COL_WARN),
                                                    Node { display: Display::None, ..default() },
                                                ))
                                                .id();
                                            slider_track = rhs
                                                .spawn((
                                                    Node {
                                                        width: Val::Px(SLIDER_W),
                                                        height: Val::Px(18.0),
                                                        align_items: AlignItems::Center,
                                                        display: Display::None,
                                                        ..default()
                                                    },
                                                    SliderTrack(slot),
                                                ))
                                                .with_children(|hit| {
                                                    hit.spawn((
                                                        Node {
                                                            width: Val::Percent(100.0),
                                                            height: Val::Px(6.0),
                                                            border: UiRect::all(Val::Px(1.0)),
                                                            border_radius: BorderRadius::MAX,
                                                            overflow: Overflow::clip(),
                                                            ..default()
                                                        },
                                                        BackgroundColor(Color::srgba_u8(12, 16, 26, 235)),
                                                        BorderColor::all(Color::srgba_u8(110, 130, 160, 96)),
                                                    ))
                                                    .with_children(|tr| {
                                                        slider_fill = tr
                                                            .spawn((
                                                                Node { width: Val::Px(0.0), height: Val::Percent(100.0), border_radius: BorderRadius::MAX, ..default() },
                                                                BackgroundColor(COL_ACCENT),
                                                            ))
                                                            .id();
                                                    });
                                                    slider_thumb = hit
                                                        .spawn((
                                                            Node {
                                                                position_type: PositionType::Absolute,
                                                                left: Val::Px(0.0),
                                                                top: Val::Px((18.0 - SLIDER_THUMB) * 0.5),
                                                                width: Val::Px(SLIDER_THUMB),
                                                                height: Val::Px(SLIDER_THUMB),
                                                                border: UiRect::all(Val::Px(1.5)),
                                                                border_radius: BorderRadius::MAX,
                                                                ..default()
                                                            },
                                                            BackgroundColor(text_color(d)),
                                                            BorderColor::all(Color::srgba_u8(16, 24, 36, 230)),
                                                        ))
                                                        .id();
                                                })
                                                .id();
                                            value_pill = rhs
                                                .spawn((
                                                    Node {
                                                        min_width: Val::Px(54.0),
                                                        justify_content: JustifyContent::Center,
                                                        padding: UiRect::axes(Val::Px(8.0), Val::Px(2.0)),
                                                        border: UiRect::all(Val::Px(1.0)),
                                                        border_radius: BorderRadius::all(Val::Px(RADIUS_PILL)),
                                                        ..default()
                                                    },
                                                    BackgroundColor(COL_KEYCAP_BG),
                                                    BorderColor::all(COL_KEYCAP_BORDER),
                                                ))
                                                .with_children(|pill| {
                                                    value_text = pill.spawn((Text::new(""), fonts.font_bold((fs - 1.5).max(11.5)), TextColor(text_color(d)))).id();
                                                })
                                                .id();
                                        });
                                    })
                                    .id();
                                slots.push(SlotEntities {
                                    section,
                                    section_text,
                                    row,
                                    label,
                                    conflict,
                                    slider_track,
                                    slider_fill,
                                    slider_thumb,
                                    value_pill,
                                    value_text,
                                });
                            }
                        });
                        // clickable vertical scrollbar rail indicating position within the full settings list
                        body.spawn((
                            Node {
                                width: Val::Px(10.0),
                                padding: UiRect::horizontal(Val::Px(3.0)),
                                margin: UiRect::vertical(Val::Px(4.0)),
                                ..default()
                            },
                            ScrollRail,
                        ))
                        .with_children(|hit| {
                            hit.spawn((
                                Node {
                                    width: Val::Px(4.0),
                                    height: Val::Percent(100.0),
                                    border_radius: BorderRadius::MAX,
                                    overflow: Overflow::clip(),
                                    ..default()
                                },
                                BackgroundColor(Color::srgba_u8(54, 66, 84, 130)),
                            ))
                            .with_children(|rail| {
                                scroll_thumb = rail
                                    .spawn((
                                        Node {
                                            position_type: PositionType::Absolute,
                                            left: Val::Px(0.0),
                                            right: Val::Px(0.0),
                                            top: Val::Percent(0.0),
                                            height: Val::Percent(25.0),
                                            border_radius: BorderRadius::MAX,
                                            ..default()
                                        },
                                        BackgroundColor(COL_ACCENT),
                                    ))
                                    .id();
                            });
                        });
                    });
                    down_hint = card
                        .spawn((
                            Text::new(""),
                            fonts.font_regular((fs - 2.0).max(11.0)),
                            TextColor(COL_MUTED),
                            Node { display: Display::None, margin: UiRect::top(Val::Px(2.0)), ..default() },
                        ))
                        .id();
                    card.spawn((
                        Node {
                            margin: UiRect::top(Val::Px(8.0)),
                            padding: UiRect::top(Val::Px(8.0)),
                            border: UiRect::top(Val::Px(1.0)),
                            ..default()
                        },
                        BorderColor::all(COL_DIVIDER),
                    ))
                    .with_children(|ft| {
                        ft.spawn((
                            Text::new("Arrows / Wheel navigate  ·  Tab sections  ·  Left / Right or drag sliders  ·  Enter rebind  ·  Del reset  ·  Esc close"),
                            fonts.font_regular((fs - 2.0).max(11.0)),
                            TextColor(COL_MUTED),
                        ));
                    });
                })
                .id();

            help_card = sc
                .spawn((
                    Node {
                        width: Val::Px(840.0),
                        max_width: Val::Percent(94.0),
                        flex_direction: FlexDirection::Column,
                        row_gap: Val::Px(12.0),
                        padding: UiRect::axes(Val::Px(22.0), Val::Px(18.0)),
                        border: b,
                        border_radius: BorderRadius::all(Val::Px(10.0)),
                        display: Display::None,
                        ..default()
                    },
                    card_border(d),
                    modal_bg(d),
                    ModalCard,
                ))
                .with_children(|card| {
                    card.spawn((
                        Node {
                            flex_direction: FlexDirection::Row,
                            justify_content: JustifyContent::SpaceBetween,
                            align_items: AlignItems::Center,
                            padding: UiRect::bottom(Val::Px(8.0)),
                            border: UiRect::bottom(Val::Px(1.0)),
                            ..default()
                        },
                        BorderColor::all(COL_DIVIDER),
                    ))
                    .with_children(|hdr| {
                        hdr.spawn((Text::new("Controls"), fonts.font_bold(fs + 6.0), TextColor(text_color(d))));
                        hdr.spawn(Node { flex_direction: FlexDirection::Row, align_items: AlignItems::Center, column_gap: Val::Px(10.0), ..default() })
                            .with_children(|rhs| {
                                help_close = rhs.spawn((Text::new(""), fonts.font_regular(fs - 1.0), TextColor(COL_MUTED))).id();
                                spawn_close_btn(rhs, &fonts, fs, ModalClose);
                            });
                    });
                    card.spawn(Node {
                        flex_direction: FlexDirection::Row,
                        column_gap: Val::Px(28.0),
                        align_items: AlignItems::FlexStart,
                        ..default()
                    })
                    .with_children(|cols| {
                        let cap_fs = (fs - 2.5).max(10.5);
                        let desc_fs = (fs - 1.0).max(12.0);
                        for col_idx in 0..2 {
                            cols.spawn(Node {
                                flex_grow: 1.0,
                                flex_basis: Val::Px(0.0),
                                flex_direction: FlexDirection::Column,
                                row_gap: Val::Px(14.0),
                                ..default()
                            })
                            .with_children(|col| {
                                for sub_idx in 0..2 {
                                    let g_idx = col_idx * 2 + sub_idx;
                                    let mut hdr = Entity::PLACEHOLDER;
                                    let mut rows = [(Entity::PLACEHOLDER, Entity::PLACEHOLDER, Entity::PLACEHOLDER); MAX_HELP_ROWS];
                                    let grp = col
                                        .spawn(Node { flex_direction: FlexDirection::Column, row_gap: Val::Px(5.0), ..default() })
                                        .with_children(|g| {
                                            hdr = g.spawn((Text::new(""), fonts.font_bold((fs - 2.0).max(11.0)), TextColor(COL_ACCENT))).id();
                                            for (r_idx, slot) in rows.iter_mut().enumerate() {
                                                let mut key_e = Entity::PLACEHOLDER;
                                                let mut desc_e = Entity::PLACEHOLDER;
                                                let row_bg = if r_idx % 2 == 0 { Color::srgba_u8(28, 37, 52, 90) } else { Color::NONE };
                                                let row_e = g
                                                    .spawn((
                                                        Node {
                                                            flex_direction: FlexDirection::Row,
                                                            justify_content: JustifyContent::SpaceBetween,
                                                            align_items: AlignItems::Center,
                                                            column_gap: Val::Px(12.0),
                                                            padding: UiRect::axes(Val::Px(8.0), Val::Px(3.5)),
                                                            border_radius: BorderRadius::all(Val::Px(RADIUS_PILL)),
                                                            display: Display::None,
                                                            ..default()
                                                        },
                                                        BackgroundColor(row_bg),
                                                    ))
                                                    .with_children(|r| {
                                                        desc_e = r.spawn((Text::new(""), fonts.font_regular(desc_fs), TextColor(text_color(d)))).id();
                                                        (_, key_e) = spawn_keycap(r, &fonts, cap_fs, "", COL_ACCENT);
                                                    })
                                                    .id();
                                                *slot = (row_e, key_e, desc_e);
                                            }
                                        })
                                        .id();
                                    help_groups[g_idx] = HelpGroupEntities { container: grp, header: hdr, rows };
                                }
                            });
                        }
                    });
                    card.spawn((
                        Node {
                            margin: UiRect::top(Val::Px(4.0)),
                            padding: UiRect::top(Val::Px(8.0)),
                            border: UiRect::top(Val::Px(1.0)),
                            ..default()
                        },
                        BorderColor::all(COL_DIVIDER),
                    ))
                    .with_children(|ft| {
                        help_footer = ft.spawn((Text::new(""), fonts.font_regular((fs - 2.0).max(11.0)), TextColor(COL_MUTED))).id();
                    });
                })
                .id();
        })
        .id();

    commands.insert_resource(HudHandles {
        readout,
        title,
        mode_text,
        status_chip,
        status_text,
        sub,
        env,
        debug_block,
        debug_text,
        toast,
        toast_text,
        hint_bar,
        hint_items,
        reticle,
        scrim,
        settings_card,
        settings_count,
        cat_tabs,
        up_hint,
        down_hint,
        scroll_thumb,
        slots,
        help_card,
        help_close,
        help_footer,
        help_groups,
    });
}

#[derive(SystemParam)]
pub struct HudState<'w> {
    view: Res<'w, View>,
    map: Res<'w, TheMap>,
    defs: Res<'w, Defs>,
    settings: Res<'w, Settings>,
    lighting: Res<'w, Lighting>,
    conditions: Res<'w, Conditions>,
    stats: Res<'w, Stats>,
    diag: Res<'w, DiagnosticsStore>,
    notice: Res<'w, Notice>,
    debug: Res<'w, Debug>,
    help: Res<'w, Help>,
    hud_visible: Res<'w, HudVisible>,
    cut: Res<'w, Cutaway>,
    rec: Res<'w, Recording>,
    plan: Option<Res<'w, super::minimap::Plan>>,
    zoom: Option<Res<'w, Zoom>>,
    views: Option<Res<'w, crate::camera::views::Views>>,
    play: Option<Res<'w, crate::play::Play>>,
    reach: Option<Res<'w, crate::play::reach::Overlay>>,
    time: Res<'w, Time<Real>>,
}

#[derive(Default)]
pub struct HudCache {
    here: Option<(f64, f64, Here)>,
    mode_yaw: Option<(bool, Mode, i32)>,
    env_key: Option<(i64, u32, u32, String)>,
    title_key: Option<(bool, Mode, String)>,
}

#[allow(clippy::too_many_arguments)]
pub fn update(
    s: HudState,
    handles: Res<HudHandles>,
    mut cache: Local<HudCache>,
    mut nodes: Query<&mut Node>,
    mut texts: Query<&mut Text>,
    mut text_colors: Query<&mut TextColor>,
    mut bgs: Query<&mut BackgroundColor>,
    mut borders: Query<&mut BorderColor>,
    row_geo: Query<(&ComputedNode, &UiGlobalTransform)>,
    mut window: Query<&mut Window>,
) {
    let c = &s.view.cam;
    let cache = &mut *cache;
    let refresh = cache.here.as_ref().is_none_or(|(hx, hy, _)| (c.x - hx).hypot(c.y - hy) >= 0.25);
    if refresh {
        cache.here = Some((c.x, c.y, here(&s.map.0, c.x, c.y)));
    }
    let h = &cache.here.as_ref().unwrap().2;
    let eye = c.eye(s.defs.camera.top_height);
    let fps = s.diag.get(&FrameTimeDiagnosticsPlugin::FPS).and_then(|f| f.smoothed()).unwrap_or(0.0);
    let suppressed = hud_suppressed(Some(&s.hud_visible), &s.settings, Some(&s.help), s.plan.as_deref(), s.play.as_deref());
    set_disp(&mut nodes, handles.readout, if suppressed { Display::None } else { Display::Flex });

    let place_name = format_place_label(&s.map.0.meta.label, &h.street);
    let primary_title = if !h.street.is_empty() { h.street.as_str() } else { place_name.as_str() };
    set_text(&mut texts, handles.title, primary_title);
    let mode_yaw = (c.top.is_some(), s.view.mode, c.yaw.round() as i32);
    if cache.mode_yaw != Some(mode_yaw) {
        cache.mode_yaw = Some(mode_yaw);
        set_text(&mut texts, handles.mode_text, &format!("{}  ·  {} {:.0}°", mode_name(c, s.view.mode), compass(c.yaw), c.yaw));
    }

    let mut flags: Vec<String> = vec![];
    let mut recording = false;
    if let Some(secs) = s.rec.elapsed(s.time.elapsed_secs_f64()) {
        let total = secs as u64;
        flags.push(format!("REC {}:{:02}", total / 60, total % 60));
        recording = true;
    }
    if let Some(span) = c.top {
        if (span - s.defs.camera.top_span).abs() > 5.0 {
            flags.push(format!("{span:.0} m"));
        }
    } else if let Some(z) = s.zoom.as_ref().filter(|z| z.current > 1.02) {
        flags.push(format!("{:.1}x", z.current));
    }
    if s.cut.on && s.view.mode == Mode::Third && c.top.is_none() {
        flags.push("Cutaway".into());
    }
    if s.views.as_ref().is_some_and(|v| v.show_markers()) {
        flags.push("Markers".into());
    }
    if s.settings.volume <= 0.001 {
        flags.push("Muted".into());
    }
    if s.view.captured {
        flags.push("Mouse locked".into());
    }
    if let Some(p) = s.play.as_ref() {
        let pace = p.pace_label();
        if pace != "1x" {
            flags.push(pace);
        }
    }
    set_disp(&mut nodes, handles.status_chip, if flags.is_empty() { Display::None } else { Display::Flex });
    if !flags.is_empty() {
        set_text(&mut texts, handles.status_text, &flags.join(" · "));
        set_bg(&mut bgs, handles.status_chip, if recording { Color::srgba_u8(120, 26, 26, 230) } else { Color::srgba_u8(88, 60, 22, 220) });
        set_tc(&mut text_colors, handles.status_text, if recording { COL_DANGER } else { COL_WARN });
    }

    if refresh {
        let mut sub_parts: Vec<&str> = Vec::with_capacity(2);
        if !h.street.is_empty() && !place_name.is_empty() {
            sub_parts.push(place_name.as_str());
        }
        if !h.building.is_empty() {
            sub_parts.push(h.building.as_str());
        } else if !h.lot.is_empty() {
            sub_parts.push(h.lot.as_str());
        }
        let sub_str = truncate_ellipsis(sub_parts.join("  ·  "), 54);
        set_disp(&mut nodes, handles.sub, if sub_str.is_empty() { Display::None } else { Display::Flex });
        set_text(&mut texts, handles.sub, &sub_str);
    }

    let l = &*s.lighting;
    let (year, day, hour) = match s.play.as_ref() {
        Some(p) => (s.conditions.time.year, p.sim_day_of_year(), p.sim_hour()),
        None => (s.conditions.time.year, s.conditions.time.day, s.conditions.time.hour(s.map.0.meta.lon)),
    };
    let minute = (hour.rem_euclid(24.0) * 60.0).floor() as u32 % (24 * 60);
    let env_changed = cache.env_key.as_ref().is_none_or(|(y, d, m, w)| *y != year || *d != day || *m != minute || w != &s.conditions.weather.name);
    if env_changed {
        cache.env_key = Some((year, day, minute, s.conditions.weather.name.clone()));
        let env_str = format!("{}  ·  {}  ·  {}", format_hour(hour), format_date(year, day), title_case(&s.conditions.weather.name));
        set_text(&mut texts, handles.env, &env_str);
    }

    set_disp(&mut nodes, handles.debug_block, if s.debug.0 { Display::Flex } else { Display::None });
    if s.debug.0 {
        let budget = if s.stats.draws > s.defs.stream.draw_call_budget {
            format!(" (budget {})", s.defs.stream.draw_call_budget)
        } else {
            String::new()
        };
        let dbg_str = format!(
            "{fps:.0} fps  ·  pos {:.1}, {:.1}, {:.1} m  ·  {:.5}, {:.5}\n{} tris  ·  {} chunks{budget}  ·  built {:.1}s\nsun {:.1}°  ·  daylight {:.0} lux  ·  EV100 {:.2}  ·  lamps {}",
            c.x,
            c.y,
            eye[2],
            h.lat,
            h.lon,
            format_tris(s.stats.triangles),
            s.stats.draws,
            s.stats.build_s,
            l.elevation,
            l.daylight_lux,
            l.ev100,
            if l.lamps_on { "on" } else { "off" }
        );
        set_text(&mut texts, handles.debug_text, &dbg_str);
        let warn_perf = fps > 0.5 && fps < 30.0;
        set_tc(&mut text_colors, handles.debug_text, if warn_perf { COL_WARN } else { COL_MUTED });
    }

    let show_toast = s.time.elapsed_secs_f64() < s.notice.until && !s.notice.text.is_empty() && !s.settings.open && !s.help.0;
    set_disp(&mut nodes, handles.toast, if show_toast { Display::Flex } else { Display::None });
    if show_toast {
        set_text(&mut texts, handles.toast_text, &s.notice.text);
    }

    let cursor = window.single().ok().and_then(|w| w.physical_cursor_position());
    let reach_on = s.reach.as_ref().is_some_and(|r| r.on);
    let show_hint = !suppressed && !reach_on;
    set_disp(&mut nodes, handles.hint_bar, if show_hint { Display::Flex } else { Display::None });
    if show_hint {
        let items = hint_entries(&s.settings, s.play.as_deref());
        for (idx, &(item_e, key_e, lbl_e)) in handles.hint_items.iter().enumerate() {
            match items.get(idx) {
                Some((k, l, _)) => {
                    set_disp(&mut nodes, item_e, Display::Flex);
                    set_text(&mut texts, key_e, k);
                    set_text(&mut texts, lbl_e, l);
                    let hovered = row_geo.get(item_e).is_ok_and(|(cn, at)| cn.size.y > 0.0 && node_hovered(cursor, cn, at));
                    set_bg(&mut bgs, item_e, if hovered { COL_ROW_HOVER } else { Color::NONE });
                }
                None => set_disp(&mut nodes, item_e, Display::None),
            }
        }
    }

    if let Ok(mut w) = window.single_mut() {
        let need_title = cache.title_key.as_ref().is_none_or(|(t, m, st)| *t != c.top.is_some() || *m != s.view.mode || st != &h.street);
        if need_title {
            cache.title_key = Some((c.top.is_some(), s.view.mode, h.street.clone()));
            let title = [place_name.as_str(), &h.street, mode_name(c, s.view.mode)]
                .iter()
                .filter(|x| !x.is_empty())
                .cloned()
                .collect::<Vec<_>>()
                .join(" · ");
            if w.title != title {
                w.title = title;
            }
        }
    }

    set_disp(&mut nodes, handles.reticle, if !suppressed && s.view.captured && c.top.is_none() { Display::Flex } else { Display::None });

    let show_modal = s.settings.open || s.help.0;
    set_disp(&mut nodes, handles.scrim, if show_modal { Display::Flex } else { Display::None });
    set_disp(&mut nodes, handles.settings_card, if s.settings.open { Display::Flex } else { Display::None });
    set_disp(&mut nodes, handles.help_card, if !s.settings.open && s.help.0 { Display::Flex } else { Display::None });

    if s.settings.open {
        let all = s.settings.rows(&s.defs);
        let ordered = s.settings.ordered_keys();
        let active_cat = category_of(s.settings.line, &ordered);
        for (idx, &(pill_e, txt_e)) in handles.cat_tabs.iter().enumerate() {
            let active = idx == active_cat;
            let hovered = row_geo.get(pill_e).is_ok_and(|(cn, at)| cn.size.y > 0.0 && node_hovered(cursor, cn, at));
            let (bg, rim, fg) = if active {
                (COL_ROW_SELECTED, COL_ACCENT, text_color(&s.defs.ui))
            } else if hovered {
                (COL_ROW_HOVER, COL_KEYCAP_BORDER, text_color(&s.defs.ui))
            } else {
                (Color::srgba_u8(26, 34, 48, 200), Color::srgba_u8(96, 114, 140, 90), COL_MUTED)
            };
            set_bg(&mut bgs, pill_e, bg);
            set_bc(&mut borders, pill_e, rim);
            set_tc(&mut text_colors, txt_e, fg);
        }
        let vis = handles.slots.len().max(1).min(all.len().max(1));
        let top = s.settings.scroll.min(all.len().saturating_sub(vis));
        let end = (top + vis).min(all.len());
        set_text(&mut texts, handles.settings_count, &format!("{} / {}", s.settings.line + 1, all.len()));
        set_disp(&mut nodes, handles.up_hint, if top > 0 { Display::Flex } else { Display::None });
        if top > 0 {
            set_text(&mut texts, handles.up_hint, &format!("↑ {top} more above"));
        }
        let down_rem = all.len().saturating_sub(end);
        set_disp(&mut nodes, handles.down_hint, if down_rem > 0 { Display::Flex } else { Display::None });
        if down_rem > 0 {
            set_text(&mut texts, handles.down_hint, &format!("↓ {down_rem} more below"));
        }
        if let Ok(mut thumb) = nodes.get_mut(handles.scroll_thumb) {
            let total = all.len().max(1) as f32;
            let h_pct = ((vis as f32 / total) * 100.0).clamp(12.0, 100.0);
            let max_scroll = all.len().saturating_sub(vis).max(1) as f32;
            let t_pct = (top as f32 / max_scroll) * (100.0 - h_pct);
            let (nt, nh) = (Val::Percent(t_pct), Val::Percent(h_pct));
            if thumb.top != nt || thumb.height != nh {
                (thumb.top, thumb.height) = (nt, nh);
            }
        }
        let norm_fg = text_color(&s.defs.ui);
        for (slot_idx, slot) in handles.slots.iter().enumerate() {
            let row_idx = top + slot_idx;
            let Some(row) = all.get(row_idx).filter(|_| row_idx < end) else {
                set_disp(&mut nodes, slot.section, Display::None);
                set_disp(&mut nodes, slot.row, Display::None);
                continue;
            };
            let sec_heading = super::settings::section_before(row_idx, &ordered)
                .or_else(|| (slot_idx == 0 && top > 0).then(|| super::settings::section_of(row_idx, &ordered)));
            set_disp(&mut nodes, slot.section, if sec_heading.is_some() { Display::Flex } else { Display::None });
            if let Some(h) = sec_heading {
                set_text(&mut texts, slot.section_text, h);
            }
            set_disp(&mut nodes, slot.row, Display::Flex);
            let selected = row_idx == s.settings.line;
            let hovered = row_geo.get(slot.row).is_ok_and(|(cn, at)| cn.size.y > 0.0 && node_hovered(cursor, cn, at));
            set_bg(&mut bgs, slot.row, if selected { COL_ROW_SELECTED } else if hovered { COL_ROW_HOVER } else { Color::NONE });
            set_bc(&mut borders, slot.row, if selected { COL_ACCENT } else { Color::NONE });
            set_text(&mut texts, slot.label, &row.label);
            match &row.value {
                RowValue::Slider { frac, label, muted } => {
                    set_disp(&mut nodes, slot.conflict, Display::None);
                    set_disp(&mut nodes, slot.slider_track, Display::Flex);
                    let f = frac.clamp(0.0, 1.0);
                    let fill_px = (f * SLIDER_W).round();
                    if let Ok(mut fn_node) = nodes.get_mut(slot.slider_fill) {
                        let w = Val::Px(fill_px);
                        if fn_node.width != w {
                            fn_node.width = w;
                        }
                    }
                    if let Ok(mut th_node) = nodes.get_mut(slot.slider_thumb) {
                        let left = Val::Px((fill_px - SLIDER_THUMB * 0.5).clamp(0.0, SLIDER_W - SLIDER_THUMB));
                        if th_node.left != left {
                            th_node.left = left;
                        }
                    }
                    set_bg(&mut bgs, slot.slider_fill, if *muted { COL_MUTED } else if selected { Color::srgb_u8(168, 218, 255) } else { COL_ACCENT });
                    set_bg(&mut bgs, slot.slider_thumb, if *muted { COL_MUTED } else { norm_fg });
                    set_bg(&mut bgs, slot.value_pill, Color::srgba_u8(26, 34, 46, 220));
                    set_bc(&mut borders, slot.value_pill, Color::srgba_u8(96, 114, 140, 110));
                    set_text(&mut texts, slot.value_text, label);
                    set_tc(&mut text_colors, slot.value_text, if *muted { COL_MUTED } else { norm_fg });
                }
                RowValue::Toggle(on) => {
                    set_disp(&mut nodes, slot.conflict, Display::None);
                    set_disp(&mut nodes, slot.slider_track, Display::None);
                    let (bg, rim, lbl, fg) = if *on {
                        (Color::srgba_u8(28, 92, 58, 225), Color::srgba_u8(102, 208, 138, 170), "ON", COL_OK)
                    } else {
                        (Color::srgba_u8(38, 44, 54, 210), Color::srgba_u8(100, 112, 130, 110), "OFF", COL_MUTED)
                    };
                    set_bg(&mut bgs, slot.value_pill, bg);
                    set_bc(&mut borders, slot.value_pill, rim);
                    set_text(&mut texts, slot.value_text, lbl);
                    set_tc(&mut text_colors, slot.value_text, fg);
                }
                RowValue::Key { key, conflict, binding } => {
                    set_disp(&mut nodes, slot.slider_track, Display::None);
                    set_disp(&mut nodes, slot.conflict, if conflict.is_empty() { Display::None } else { Display::Flex });
                    set_text(&mut texts, slot.conflict, conflict);
                    let (bg, rim, fg) = if *binding {
                        (Color::srgba_u8(106, 76, 22, 235), COL_WARN, COL_WARN)
                    } else if !conflict.is_empty() {
                        (Color::srgba_u8(78, 56, 22, 220), COL_WARN, norm_fg)
                    } else {
                        (COL_KEYCAP_BG, COL_KEYCAP_BORDER, norm_fg)
                    };
                    set_bg(&mut bgs, slot.value_pill, bg);
                    set_bc(&mut borders, slot.value_pill, rim);
                    set_text(&mut texts, slot.value_text, key);
                    set_tc(&mut text_colors, slot.value_text, fg);
                }
                RowValue::Reset { label, armed } => {
                    set_disp(&mut nodes, slot.conflict, Display::None);
                    set_disp(&mut nodes, slot.slider_track, Display::None);
                    let (bg, rim, fg) = if *armed {
                        (Color::srgba_u8(132, 34, 34, 235), COL_DANGER, COL_DANGER)
                    } else {
                        (COL_KEYCAP_BG, COL_KEYCAP_BORDER, norm_fg)
                    };
                    set_bg(&mut bgs, slot.value_pill, bg);
                    set_bc(&mut borders, slot.value_pill, rim);
                    set_text(&mut texts, slot.value_text, label);
                    set_tc(&mut text_colors, slot.value_text, fg);
                }
            }
        }
    } else if s.help.0 {
        set_text(&mut texts, handles.help_close, &format!("Esc, {}, or click outside to close", s.settings.label("help")));
        set_text(&mut texts, handles.help_footer, &format!("Press {} to rebind keys or tune camera & audio in Settings", s.settings.label("settings")));
        let (left, right) = help_sections(&s.settings, s.play.is_some());
        let slots: [Option<&(&'static str, Vec<(String, &'static str)>)>; 4] = [left.first(), left.get(1), right.first(), right.get(1)];
        for (slot, grp) in slots.iter().zip(handles.help_groups.iter()) {
            match slot {
                Some((heading, rows)) => {
                    set_disp(&mut nodes, grp.container, Display::Flex);
                    set_text(&mut texts, grp.header, heading);
                    for (idx, &(row_e, key_e, desc_e)) in grp.rows.iter().enumerate() {
                        match rows.get(idx) {
                            Some((k, desc)) => {
                                set_disp(&mut nodes, row_e, Display::Flex);
                                set_text(&mut texts, key_e, k);
                                set_text(&mut texts, desc_e, desc);
                            }
                            None => set_disp(&mut nodes, row_e, Display::None),
                        }
                    }
                }
                None => set_disp(&mut nodes, grp.container, Display::None),
            }
        }
    }
}

pub fn toggle_debug(keys: Res<ButtonInput<KeyCode>>, settings: Res<Settings>, help: Res<Help>, mut debug: ResMut<Debug>, mut sound: MessageWriter<audio::Play>) {
    if !super::modal_open(&settings, Some(&help)) && settings.keys.get("debug").is_some_and(|k| keys.just_pressed(*k)) {
        debug.0 = !debug.0;
        sound.write(audio::Play::ui(if debug.0 { "ui_open" } else { "ui_close" }));
    }
}

pub fn toggle_help(keys: Res<ButtonInput<KeyCode>>, settings: Res<Settings>, mut help: ResMut<Help>, mut sound: MessageWriter<audio::Play>) {
    if !settings.open && !settings.closed_frame && settings.keys.get("help").is_some_and(|k| keys.just_pressed(*k)) {
        help.0 = !help.0;
        sound.write(audio::Play::ui(if help.0 { "ui_open" } else { "ui_close" }));
    }
}

pub fn toggle_hud(keys: Res<ButtonInput<KeyCode>>, settings: Res<Settings>, help: Res<Help>, mut hud: ResMut<HudVisible>, mut sound: MessageWriter<audio::Play>) {
    if !super::modal_open(&settings, Some(&help)) && settings.keys.get("hud").is_some_and(|k| keys.just_pressed(*k)) {
        hud.0 = !hud.0;
        sound.write(audio::Play::ui(if hud.0 { "ui_open" } else { "ui_close" }));
    }
}

/// mouse clicks on the bottom-left hotkey strip trigger the corresponding HUD/menu action directly
#[allow(clippy::too_many_arguments)]
pub fn hint_clicks(
    buttons: Res<ButtonInput<MouseButton>>,
    defs: Res<Defs>,
    map: Res<TheMap>,
    walls: Option<Res<crate::camera::controls::Walls>>,
    time: Res<Time<Real>>,
    windows: Query<&Window>,
    slots: Query<(&HintSlot, &ComputedNode, &UiGlobalTransform)>,
    mut settings: ResMut<Settings>,
    mut help: ResMut<Help>,
    mut hud: ResMut<HudVisible>,
    mut plan: Option<ResMut<super::minimap::Plan>>,
    mut play: Option<ResMut<crate::play::Play>>,
    reach: Option<Res<crate::play::reach::Overlay>>,
    mut view: ResMut<View>,
    mut notice: ResMut<Notice>,
    mut sound: MessageWriter<audio::Play>,
) {
    if !buttons.just_pressed(MouseButton::Left)
        || view.captured
        || hud_suppressed(Some(&hud), &settings, Some(&help), plan.as_deref(), play.as_deref())
        || reach.as_deref().is_some_and(|r| r.on)
    {
        return;
    }
    let Some(cursor) = windows.iter().next().and_then(|w| w.physical_cursor_position()) else { return };
    let Some(idx) = slots.iter().find_map(|(HintSlot(i), cn, at)| (cn.size.y > 0.0 && node_hovered(Some(cursor), cn, at)).then_some(*i)) else {
        return;
    };
    let Some(&(_, _, action)) = hint_entries(&settings, play.as_deref()).get(idx) else {
        return;
    };
    view.drag_suppressed = true;
    match action {
        HintAction::Help => {
            help.0 = true;
            sound.write(audio::Play::ui("ui_open"));
        }
        HintAction::Settings => {
            settings.open_modal(&defs);
            sound.write(audio::Play::ui("ui_open"));
        }
        HintAction::Hud => {
            hud.0 = false;
            sound.write(audio::Play::ui("ui_close"));
        }
        HintAction::Map => {
            if let Some(p) = plan.as_mut() {
                p.big = true;
                p.opened_frame = true;
                sound.write(audio::Play::ui("ui_open"));
            }
        }
        HintAction::CameraMode => {
            let next = match view.mode {
                Mode::Walk => Mode::Third,
                Mode::Third => Mode::Fly,
                Mode::Fly => Mode::Walk,
            };
            crate::camera::controls::switch_mode(
                &mut view,
                next,
                &defs,
                map.0.terrain.as_ref(),
                walls.as_ref().map(|w| &w.0),
                play.is_some(),
            );
            sound.write(audio::Play::ui("click"));
        }
        HintAction::Follow => {
            if let Some(pl) = play.as_mut() {
                crate::play::cycle_follow(pl, &mut view, &mut notice, &mut sound, time.elapsed_secs_f64(), defs.ui.notice_s, false);
            }
        }
        HintAction::Pause => {
            if let Some(pl) = play.as_mut() {
                pl.open_pause(Some(&mut notice));
                sound.write(audio::Play::ui("ui_open"));
            }
        }
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_place_label_keeps_long_nominatim_addresses_single_line() {
        let us = format_place_label(
            "120, Oak Street, Brookline, Norfolk County, Massachusetts, 02445, United States",
            "Maple Avenue",
        );
        assert_eq!(us, "Brookline, Massachusetts");
        assert!(us.chars().count() <= 44);

        let eu = format_place_label("nl_0028 (campus_park), Gelderland, Netherlands", "Apeldoornseweg");
        assert_eq!(eu, "Gelderland, Netherlands");

        let long = format_place_label("Very Long Hypothetical Neighborhood Name That Exceeds Width Limits", "");
        assert!(long.chars().count() <= 44);
        assert!(long.ends_with('…'));
    }
}
