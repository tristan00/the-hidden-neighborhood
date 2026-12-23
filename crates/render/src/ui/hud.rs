use super::settings::{category_of, node_hovered, CategoryTab, RowSlot, RowValue, ScrollRail, Settings, SliderTrack, CATEGORIES};
use super::video::Recording;
use super::{
    card_border, format_date, hud_suppressed, modal_bg, panel_bg, scrim_bg, set_bc, set_bg,
    set_disp, set_tc, set_text, spawn_close_btn, spawn_icon, spawn_keycap, text_color, title_case,
    HudBlock, UiFonts, COL_ACCENT, COL_DANGER, COL_DIVIDER, COL_KEYCAP_BG, COL_KEYCAP_BORDER,
    COL_MUTED, COL_OK, COL_ROW_HOVER, COL_ROW_SELECTED, COL_WARN, RADIUS_CARD, RADIUS_PILL,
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
            let unit = if (b.levels - 1.0).abs() < 1e-6 { "storey" } else { "storeys" };
            format!("{kind} ({} {unit}, {:.0} m{year})", b.levels, b.eave)
        })
        .unwrap_or_default();
    Here { lat, lon, street, lot, building }
}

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

fn truncate_ellipsis(s: String, max_chars: usize) -> String {
    if s.chars().count() > max_chars {
        let trunc: String = s.chars().take(max_chars.saturating_sub(1)).collect();
        format!("{}…", trunc.trim_end())
    } else {
        s
    }
}

pub fn format_place_label(raw: &str, current_street: &str) -> String {
    let cleaned = clean_place_label(raw);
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
    let parts: Vec<&str> = cleaned.split(',').map(str::trim).filter(|s| !s.is_empty()).collect();
    let mut kept: Vec<&str> = parts.iter().copied().filter(|s| !is_postal_or_num(s)).collect();
    if kept.len() >= 3 {
        kept.retain(|s| !is_admin_clutter(s));
        if kept.len() >= 3 {
            kept.pop();
        }
        if kept.len() >= 3 && !current_street.is_empty() {
            kept.remove(0);
        }
        if kept.len() > 2 {
            let n = kept.len();
            kept = vec![kept[n - 2], kept[n - 1]];
        }
    }
    truncate_ellipsis(kept.join(", "), 44)
}

pub fn mode_name(cam: &Cam, mode: Mode) -> &'static str {
    match (cam.top, mode) {
        (Some(_), _) => "Top",
        (None, Mode::Walk) => "Walk",
        (None, Mode::Third) => "Third",
        (None, Mode::Fly) => "Fly",
    }
}

pub fn compass(yaw: f64) -> &'static str {
    const DIRS: [&str; 8] = ["N", "NE", "E", "SE", "S", "SW", "W", "NW"];
    let idx = ((yaw.rem_euclid(360.0) + 22.5) / 45.0).floor() as usize % 8;
    DIRS[idx]
}

pub fn format_hour(h: f64) -> String {
    let total_min = (h.rem_euclid(24.0) * 60.0).floor() as u32 % (24 * 60);
    format!("{:02}:{:02}", total_min / 60, total_min % 60)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NoticeKind {
    #[default]
    Info,
    Success,
    Warn,
}

#[derive(Resource, Default)]
pub struct Notice {
    pub text: String,
    pub until: f64,
    pub kind: NoticeKind,
}

impl Notice {
    pub fn info(text: impl Into<String>, until: f64) -> Notice {
        Notice { text: text.into(), until, kind: NoticeKind::Info }
    }
    pub fn ok(text: impl Into<String>, until: f64) -> Notice {
        Notice { text: text.into(), until, kind: NoticeKind::Success }
    }
    pub fn warn(text: impl Into<String>, until: f64) -> Notice {
        Notice { text: text.into(), until, kind: NoticeKind::Warn }
    }
}

#[derive(Resource, Default)]
pub struct Debug(pub bool);

#[derive(Resource, Default)]
pub struct Help(pub bool);

#[derive(Resource)]
pub struct HudVisible(pub bool);

impl Default for HudVisible {
    fn default() -> Self {
        HudVisible(true)
    }
}

#[derive(Component)]
pub struct ModalCard;

#[derive(Component)]
pub struct ModalClose;

const MAX_HELP_ROWS: usize = 8;
const COMPASS_WIDTH: f32 = 280.0;
const COMPASS_TICKS: usize = 24;
const COMPASS_PIPS: usize = 4;

struct CompassTickEntities {
    wrap: Entity,
    bar: Entity,
    label: Option<Entity>,
    deg: f64,
    major: bool,
}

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

#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HintAction {
    Help,
    Settings,
    Hud,
    Map,
    CameraMode,
    Pause,
}

#[cfg(test)]
pub fn hint_entries(settings: &Settings, play: Option<&crate::play::Play>) -> Vec<(String, &'static str, HintAction)> {
    match play {
        Some(_) => vec![
            (settings.label("help"), "Help", HintAction::Help),
            (settings.label("settings"), "Settings", HintAction::Settings),
            (settings.label("map"), "Map", HintAction::Map),
            (settings.label("mode"), "Camera", HintAction::CameraMode),
            ("Esc".into(), "Pause", HintAction::Pause),
        ],
        None => vec![
            (settings.label("help"), "Help", HintAction::Help),
            (settings.label("hud"), "HUD", HintAction::Hud),
            (settings.label("settings"), "Settings", HintAction::Settings),
            (settings.label("map"), "Map", HintAction::Map),
        ],
    }
}

#[derive(Resource)]
pub struct HudHandles {
    corner_bar: Entity,
    mode_pill: Entity,
    mode_text: Entity,
    status_chip: Entity,
    status_text: Entity,
    debug_block: Entity,
    debug_text: Entity,
    compass_ribbon: Entity,
    compass_ticks: Vec<CompassTickEntities>,
    compass_pips: [Entity; COMPASS_PIPS],
    arrival_wrap: Entity,
    arrival_title: Entity,
    arrival_rule: Entity,
    arrival_sub: Entity,
    toast: Entity,
    toast_pill: Entity,
    toast_text: Entity,
    fps_pill: Entity,
    fps_text: Entity,
    reticle: Entity,
}

#[derive(Resource)]
pub struct ModalHandles {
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

pub fn help_sections(s: &Settings, play_mode: bool, can_command_party: bool) -> (Vec<(&'static str, Vec<(String, &'static str)>)>, Vec<(&'static str, Vec<(String, &'static str)>)>) {
    let k = |a: &str| s.label(a);
    let left = vec![
        (
            "MOVEMENT",
            vec![
                (format!("{} {} {} {}", k("forward"), k("left"), k("back"), k("right")), "Move"),
                (k("run"), "Sprint"),
                (k("jump"), "Jump / vault"),
                (format!("{} / {}", k("sneak_toggle"), k("sneak")), "Sneak (toggle / hold)"),
                ("Mouse · Alt".into(), "Look · release / lock cursor"),
                ("Wheel · MMB / Home".into(), "Zoom 1st↔3rd · re-centre"),
            ],
        ),
        (
            "CAMERA & INTERFACE",
            vec![
                (k("mode"), "Toggle 1st / 3rd view"),
                (format!("{} / click map", k("map")), "Expand whole map"),
                (k("hud"), "Hide / show HUD"),
                ("Reticle arc".into(), "Someone has noticed you, from that side"),
                (k("fullscreen"), "Fullscreen / windowed"),
                (format!("Esc / {}", k("settings")), if play_mode { "Pause & settings" } else { "Settings / quit" }),
            ],
        ),
    ];
    let right = if play_mode {
        let mut sections = vec![(
            "ACTIONS & SENSE",
            vec![
                ("LMB".into(), "Paw: swipe / tip bin"),
                ("Hold RMB".into(), "Focus target (Wheel + E)"),
                (k("use"), "Mouth: eat / drink / confirm"),
                (k("carry"), "Carry (tap) / Drop & stash (hold)"),
                (k("knock"), "Species defence (stomp / spray / curl)"),
                (k("greet"), "Voice: Greet / call"),
                (k("scent"), "Nose: scent sense (hold)"),
                (format!("{} / {}", k("save"), k("load")), "Quick save / load"),
            ],
        )];
        if can_command_party {
            sections.push((
                "PARTY COMMANDS",
                vec![
                    (format!("{} / {} / {}", k("party_all"), k("party_heavy"), k("party_agile")), "Group: All / Heavy / Agile"),
                    (format!("{} / {} / {}", k("party_follow"), k("party_advance"), k("party_move_here")), "Follow-Hold / Advance-Charge / Move"),
                    (format!("{} / {}", k("party_formation"), k("party_stance")), "Cycle formation / stance"),
                    (k("party_menu"), "Party commands"),
                ],
            ));
        }
        sections
    } else {
        vec![(
            "VIEWER",
            vec![
                (k("screenshot"), "Screenshot"),
                ("Esc".into(), "Close overlays / quit"),
            ],
        )]
    };
    (left, right)
}

#[cfg(test)]
pub fn help_text(s: &Settings, play_mode: bool, can_command_party: bool) -> String {
    let (left, right) = help_sections(s, play_mode, can_command_party);
    let mut out = vec![format!("Controls (Esc or {} closes)", s.label("help"))];
    for (heading, rows) in left.into_iter().chain(right) {
        out.push(format!("\n{heading}"));
        for (keys, desc) in rows {
            out.push(format!("  {keys} — {desc}"));
        }
    }
    out.join("\n")
}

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

    let mut mode_pill = Entity::PLACEHOLDER;
    let mut mode_text = Entity::PLACEHOLDER;
    let mut status_chip = Entity::PLACEHOLDER;
    let mut status_text = Entity::PLACEHOLDER;
    let mut debug_block = Entity::PLACEHOLDER;
    let mut debug_text = Entity::PLACEHOLDER;
    let corner_bar = commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: m,
                top: m,
                max_width: Val::Px(420.0),
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::FlexStart,
                row_gap: Val::Px(5.0),
                ..default()
            },
            GlobalZIndex(super::Z_HUD),
            Pickable::IGNORE,
            HudBlock,
            DespawnOnExit(crate::AppState::Playing),
        ))
        .with_children(|col| {
            col.spawn(Node {
                flex_direction: FlexDirection::Row,
                flex_wrap: FlexWrap::Wrap,
                align_items: AlignItems::Center,
                column_gap: Val::Px(6.0),
                row_gap: Val::Px(7.0),
                ..default()
            })
            .with_children(|row| {
                mode_pill = row
                    .spawn((
                        Node {
                            flex_direction: FlexDirection::Row,
                            align_items: AlignItems::Center,
                            column_gap: Val::Px(5.0),
                            padding: UiRect::axes(Val::Px(7.0), Val::Px(2.0)),
                            border_radius: BorderRadius::all(Val::Px(RADIUS_PILL)),
                            display: Display::None,
                            ..default()
                        },
                        BackgroundColor(Color::srgba_u8(18, 26, 38, 175)),
                    ))
                    .with_children(|pill| {
                        spawn_icon(pill, &fonts, "compass", 12.0, COL_ACCENT);
                        mode_text = pill.spawn((Text::new(""), fonts.font_bold((fs - 2.5).max(10.5)), TextColor(COL_ACCENT))).id();
                    })
                    .id();
                status_chip = row
                    .spawn((
                        Node {
                            padding: UiRect::axes(Val::Px(7.0), Val::Px(2.0)),
                            border_radius: BorderRadius::all(Val::Px(RADIUS_PILL)),
                            display: Display::None,
                            ..default()
                        },
                        BackgroundColor(Color::srgba_u8(46, 34, 18, 185)),
                    ))
                    .with_children(|pill| {
                        status_text = pill.spawn((Text::new(""), fonts.font_bold((fs - 2.5).max(10.5)), TextColor(COL_WARN))).id();
                    })
                    .id();
            });
            debug_block = col
                .spawn((
                    Node {
                        flex_direction: FlexDirection::Column,
                        row_gap: Val::Px(3.0),
                        padding: UiRect::axes(Val::Px(10.0), Val::Px(7.0)),
                        border: b,
                        border_radius: BorderRadius::all(Val::Px(RADIUS_CARD)),
                        display: Display::None,
                        ..default()
                    },
                    card_border(d),
                    panel_bg(d),
                ))
                .with_children(|dbg| {
                    debug_text = dbg
                        .spawn((
                            Text::new(""),
                            TextLayout::no_wrap(),
                            fonts.font_mono((fs - 2.5).max(10.5)),
                            TextColor(COL_MUTED),
                        ))
                        .id();
                })
                .id();
        })
        .id();

    let mut compass_ticks = Vec::with_capacity(COMPASS_TICKS);
    let mut compass_pips = [Entity::PLACEHOLDER; COMPASS_PIPS];
    let compass_ribbon = commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                top: Val::Px(10.0),
                left: Val::Px(0.0),
                right: Val::Px(0.0),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
            GlobalZIndex(super::Z_HUD),
            Pickable::IGNORE,
            HudBlock,
            DespawnOnExit(crate::AppState::Playing),
        ))
        .with_children(|wrap| {
            wrap.spawn(Node {
                width: Val::Px(COMPASS_WIDTH),
                height: Val::Px(24.0),
                overflow: Overflow::clip(),
                ..default()
            })
            .with_children(|strip| {
                strip.spawn((
                    Node {
                        position_type: PositionType::Absolute,
                        left: Val::Px(0.0),
                        right: Val::Px(0.0),
                        top: Val::Px(15.0),
                        height: Val::Px(1.0),
                        ..default()
                    },
                    BackgroundColor(Color::srgba_u8(216, 224, 236, 54)),
                ));
                strip.spawn((
                    Node {
                        position_type: PositionType::Absolute,
                        left: Val::Px(COMPASS_WIDTH * 0.5 - 0.75),
                        top: Val::Px(12.0),
                        width: Val::Px(1.5),
                        height: Val::Px(7.0),
                        ..default()
                    },
                    BackgroundColor(Color::srgba_u8(238, 241, 246, 170)),
                ));
                const CARDINALS: [&str; 8] = ["N", "NE", "E", "SE", "S", "SW", "W", "NW"];
                for idx in 0..COMPASS_TICKS {
                    let deg = idx as f64 * 15.0;
                    let major = idx % 3 == 0;
                    let mut bar = Entity::PLACEHOLDER;
                    let mut label = None;
                    let tick_w = if major { 24.0 } else { 4.0 };
                    let tick_wrap = strip
                        .spawn(Node {
                            position_type: PositionType::Absolute,
                            left: Val::Px(0.0),
                            top: Val::Px(0.0),
                            width: Val::Px(tick_w),
                            height: Val::Px(22.0),
                            flex_direction: FlexDirection::Column,
                            align_items: AlignItems::Center,
                            display: Display::None,
                            ..default()
                        })
                        .with_children(|t| {
                            if major {
                                let name = CARDINALS[(idx / 3) % 8];
                                let lbl_fs = if idx % 6 == 0 { 11.0 } else { 9.5 };
                                label = Some(
                                    t.spawn((
                                        Text::new(name),
                                        fonts.font_bold(lbl_fs),
                                        TextColor(text_color(d)),
                                        Node { height: Val::Px(13.0), ..default() },
                                    ))
                                    .id(),
                                );
                                bar = t
                                    .spawn((
                                        Node {
                                            margin: UiRect::top(Val::Px(1.0)),
                                            width: Val::Px(1.2),
                                            height: Val::Px(4.5),
                                            ..default()
                                        },
                                        BackgroundColor(Color::srgba_u8(226, 232, 242, 165)),
                                    ))
                                    .id();
                            } else {
                                bar = t
                                    .spawn((
                                        Node {
                                            margin: UiRect::top(Val::Px(14.0)),
                                            width: Val::Px(1.0),
                                            height: Val::Px(3.0),
                                            ..default()
                                        },
                                        BackgroundColor(Color::srgba_u8(186, 198, 216, 105)),
                                    ))
                                    .id();
                            }
                        })
                        .id();
                    compass_ticks.push(CompassTickEntities { wrap: tick_wrap, bar, label, deg, major });
                }
                for pip in &mut compass_pips {
                    *pip = strip
                        .spawn((
                            Node {
                                position_type: PositionType::Absolute,
                                left: Val::Px(0.0),
                                top: Val::Px(12.5),
                                width: Val::Px(6.0),
                                height: Val::Px(6.0),
                                border_radius: BorderRadius::MAX,
                                display: Display::None,
                                ..default()
                            },
                            BackgroundColor(COL_WARN),
                        ))
                        .id();
                }
            });
        })
        .id();

    let mut arrival_title = Entity::PLACEHOLDER;
    let mut arrival_rule = Entity::PLACEHOLDER;
    let mut arrival_sub = Entity::PLACEHOLDER;
    let arrival_wrap = commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                top: Val::Px(52.0),
                left: Val::Px(0.0),
                right: Val::Px(0.0),
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                row_gap: Val::Px(7.0),
                display: Display::None,
                ..default()
            },
            GlobalZIndex(super::Z_HUD),
            Pickable::IGNORE,
            HudBlock,
            DespawnOnExit(crate::AppState::Playing),
        ))
        .with_children(|col| {
            arrival_title = col.spawn((Text::new(""), fonts.font_bold(fs + 9.0), TextColor(text_color(d)))).id();
            arrival_rule = col
                .spawn((
                    Node { width: Val::Px(120.0), height: Val::Px(1.0), ..default() },
                    BackgroundColor(Color::srgba_u8(226, 232, 240, 95)),
                ))
                .id();
            arrival_sub = col.spawn((Text::new(""), fonts.font_regular((fs - 1.5).max(11.5)), TextColor(COL_MUTED))).id();
        })
        .id();

    let mut toast_pill = Entity::PLACEHOLDER;
    let mut toast_text = Entity::PLACEHOLDER;
    let toast = commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                top: Val::Px(38.0),
                left: Val::Px(0.0),
                right: Val::Px(0.0),
                justify_content: JustifyContent::Center,
                display: Display::None,
                ..default()
            },
            GlobalZIndex(super::Z_PLAY_MODAL + 2),
            Pickable::IGNORE,
            DespawnOnExit(crate::AppState::Playing),
        ))
        .with_children(|wrap| {
            toast_pill = wrap
                .spawn((
                    Node {
                        padding: UiRect::axes(Val::Px(14.0), Val::Px(5.0)),
                        border_radius: BorderRadius::all(Val::Px(RADIUS_PILL)),
                        ..default()
                    },
                    BackgroundColor(Color::srgba_u8(10, 14, 22, 168)),
                ))
                .with_children(|pill| {
                    toast_text = pill.spawn((Text::new(""), fonts.font_bold(fs - 0.5), TextColor(text_color(d)))).id();
                })
                .id();
        })
        .id();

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
        .spawn((full, GlobalZIndex(super::Z_HUD), Pickable::IGNORE, DespawnOnExit(crate::AppState::Playing)))
        .with_children(|c| {
            c.spawn((
                Node { width: Val::Px(6.0), height: Val::Px(6.0), border: UiRect::all(Val::Px(1.0)), border_radius: BorderRadius::MAX, ..default() },
                BackgroundColor(Color::srgba_u8(245, 245, 240, 215)),
                BorderColor::all(Color::srgba_u8(10, 12, 16, 210)),
                Pickable::IGNORE,
            ));
        })
        .id();

    let mut fps_text = Entity::PLACEHOLDER;
    let fps_pill = commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                top: Val::Px(10.0),
                right: Val::Px(d.minimap_px as f32 + d.margin as f32 + 10.0),
                padding: UiRect::axes(Val::Px(8.0), Val::Px(2.5)),
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::all(Val::Px(RADIUS_PILL)),
                ..default()
            },
            panel_bg(d),
            card_border(d),
            GlobalZIndex(super::Z_HUD + 1),
            Pickable::IGNORE,
            DespawnOnExit(crate::AppState::Playing),
        ))
        .with_children(|pill| {
            fps_text = pill
                .spawn((
                    Text::new("-- FPS"),
                    TextLayout::no_wrap(),
                    fonts.font_mono((fs - 2.0).max(11.0)),
                    TextColor(COL_MUTED),
                ))
                .id();
        })
        .id();

    commands.insert_resource(HudHandles {
        corner_bar,
        mode_pill,
        mode_text,
        status_chip,
        status_text,
        debug_block,
        debug_text,
        compass_ribbon,
        compass_ticks,
        compass_pips,
        arrival_wrap,
        arrival_title,
        arrival_rule,
        arrival_sub,
        toast,
        toast_pill,
        toast_text,
        fps_pill,
        fps_text,
        reticle,
    });
}

pub fn spawn_modals(mut commands: Commands, defs: Res<Defs>, fonts: Res<UiFonts>) {
    let d = &defs.ui;
    let b = UiRect::all(Val::Px(d.border_px as f32));
    let fs = d.font_size as f32;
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

    let vis_slots = super::settings::visible_rows(&defs);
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
                        max_height: Val::Percent(92.0),
                        flex_direction: FlexDirection::Column,
                        row_gap: Val::Px(3.0),
                        padding: UiRect::axes(Val::Px(18.0), Val::Px(12.0)),
                        border: b,
                        border_radius: BorderRadius::all(Val::Px(10.0)),
                        overflow: Overflow::clip(),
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
                            margin: UiRect::bottom(Val::Px(4.0)),
                            padding: UiRect::bottom(Val::Px(6.0)),
                            border: UiRect::bottom(Val::Px(1.0)),
                            ..default()
                        },
                        BorderColor::all(COL_DIVIDER),
                    ))
                    .with_children(|hdr| {
                        hdr.spawn(Node { flex_direction: FlexDirection::Row, align_items: AlignItems::Center, column_gap: Val::Px(8.0), ..default() })
                            .with_children(|lhs| {
                                spawn_icon(lhs, &fonts, "settings", 18.0, COL_ACCENT);
                                lhs.spawn((Text::new("Settings"), fonts.font_bold(fs + 6.0), TextColor(text_color(d))));
                            });
                        hdr.spawn(Node { flex_direction: FlexDirection::Row, align_items: AlignItems::Center, column_gap: Val::Px(10.0), ..default() })
                            .with_children(|rhs| {
                                settings_count = rhs.spawn((Text::new(""), fonts.font_mono(fs - 1.5), TextColor(COL_MUTED))).id();
                                spawn_close_btn(rhs, &fonts, fs, ModalClose);
                            });
                    });
                    card.spawn(Node {
                        flex_direction: FlexDirection::Row,
                        flex_wrap: FlexWrap::Wrap,
                        column_gap: Val::Px(6.0),
                        row_gap: Val::Px(7.0),
                        margin: UiRect::bottom(Val::Px(4.0)),
                        ..default()
                    })
                    .with_children(|bar| {
                        let tab_fs = (fs - 2.5).max(10.5);
                        let tab_icons = ["audio", "settings", "paw", "camera", "play", "back"];
                        for (idx, &cat_name) in CATEGORIES.iter().enumerate() {
                            let mut txt_e = Entity::PLACEHOLDER;
                            let pill_e = bar
                                .spawn((
                                    Node {
                                        flex_direction: FlexDirection::Row,
                                        align_items: AlignItems::Center,
                                        column_gap: Val::Px(5.0),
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
                                    if let Some(&ic) = tab_icons.get(idx) {
                                        spawn_icon(t, &fonts, ic, 12.0, COL_MUTED);
                                    }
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
                            min_height: Val::Px(310.0),
                            flex_direction: FlexDirection::Column,
                            row_gap: Val::Px(2.5),
                            ..default()
                        })
                        .with_children(|list| {
                            for slot in 0..vis_slots {
                                let mut section_text = Entity::PLACEHOLDER;
                                let section = list
                                    .spawn(Node {
                                        margin: UiRect::new(Val::Px(4.0), Val::Px(0.0), Val::Px(4.0), Val::Px(1.0)),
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
                                            padding: UiRect::axes(Val::Px(10.0), Val::Px(4.0)),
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
                            margin: UiRect::top(Val::Px(10.0)),
                            padding: UiRect::top(Val::Px(6.0)),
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
                            margin: UiRect::top(Val::Px(10.0)),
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

    commands.insert_resource(ModalHandles {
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
    rec: Res<'w, Recording>,
    plan: Option<Res<'w, super::minimap::Plan>>,
    ready: Option<Res<'w, crate::shots::PipelinesReady>>,
    zoom: Option<Res<'w, Zoom>>,
    play: Option<Res<'w, crate::play::Play>>,
    time: Res<'w, Time<Real>>,
}

#[derive(Default)]
pub struct HudCache {
    world_gen: u64,
    here: Option<(f64, f64, Here)>,
    indoor: Option<bool>,
    mode_yaw: Option<(bool, Mode, i32)>,
    arrival_start: Option<f64>,
    title_key: Option<(bool, Mode, String)>,
    fps_at: f64,
}

#[allow(clippy::too_many_arguments)]
pub fn update(
    s: HudState,
    world_gen: Res<crate::WorldGen>,
    handles: Res<HudHandles>,
    mut cache: Local<HudCache>,
    mut nodes: Query<&mut Node>,
    mut texts: Query<&mut Text>,
    mut text_colors: Query<&mut TextColor>,
    mut bgs: Query<&mut BackgroundColor>,
    mut window: Query<&mut Window>,
    exposures: Query<&bevy::camera::Exposure, (With<Camera3d>, Without<super::minimap::PlanCamera>)>,
) {
    if cache.world_gen != world_gen.0 {
        *cache = HudCache { world_gen: world_gen.0, ..default() };
    }
    let c = &s.view.cam;
    let cache = &mut *cache;
    let show_building = s.play.as_ref().is_none_or(|p| p.indoor());
    let refresh = cache.here.as_ref().is_none_or(|(hx, hy, _)| (c.x - hx).hypot(c.y - hy) >= 0.25)
        || cache.indoor != Some(show_building);
    if refresh {
        cache.here = Some((c.x, c.y, here(&s.map.0, c.x, c.y)));
        cache.indoor = Some(show_building);
    }
    let h = &cache.here.as_ref().unwrap().2;
    let eye = c.eye(s.defs.camera.top_height);
    let fps = s.diag.get(&FrameTimeDiagnosticsPlugin::FPS).and_then(|f| f.smoothed()).unwrap_or(0.0);
    let suppressed = hud_suppressed(Some(&s.hud_visible), &s.settings, Some(&s.help), s.plan.as_deref(), s.play.as_deref());
    set_disp(&mut nodes, handles.corner_bar, if suppressed { Display::None } else { Display::Flex });

    let place_name = format_place_label(&s.map.0.meta.label, &h.street);
    let show_mode_pill = s.play.is_none() || c.top.is_some() || s.view.mode == Mode::Fly;
    set_disp(&mut nodes, handles.mode_pill, if show_mode_pill { Display::Flex } else { Display::None });
    if show_mode_pill {
        let mode_yaw = (c.top.is_some(), s.view.mode, c.yaw.round() as i32);
        if cache.mode_yaw != Some(mode_yaw) {
            cache.mode_yaw = Some(mode_yaw);
            set_text(&mut texts, handles.mode_text, &format!("{}  ·  {} {:.0}°", mode_name(c, s.view.mode), compass(c.yaw), c.yaw));
        }
    }

    let mut flags: Vec<String> = vec![];
    let mut recording = false;
    let now_s = s.time.elapsed_secs_f64();
    if let Some(secs) = s.rec.elapsed(now_s) {
        let total = secs as u64;
        flags.push(format!("REC {}:{:02}", total / 60, total % 60));
        recording = true;
    }
    if let Some(span) = c.top {
        if (span - s.defs.camera.top_span).abs() > 5.0 {
            flags.push(format!("{span:.0}\u{00A0}m"));
        }
        flags.push("L-pan · R-rotate · Home reset".into());
    } else if s.view.mode == Mode::Walk {
        if let Some(z) = s.zoom.as_ref().filter(|z| z.current > 1.02) {
            flags.push(format!("{:.1}x", z.current));
        }
    }
    if s.settings.volume <= 0.001 {
        flags.push("Muted".into());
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
        set_bg(&mut bgs, handles.status_chip, if recording { Color::srgba_u8(120, 26, 26, 210) } else { Color::srgba_u8(46, 34, 18, 185) });
        set_tc(&mut text_colors, handles.status_text, if recording { COL_DANGER } else { COL_WARN });
    }

    let l = &*s.lighting;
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
            exposures.iter().next().map_or(l.ev100, |e| e.ev100 as f64),
            if l.lamps_on { "on" } else { "off" }
        );
        set_text(&mut texts, handles.debug_text, &dbg_str);
        let warn_perf = fps > 0.5 && fps < 30.0;
        set_tc(&mut text_colors, handles.debug_text, if warn_perf { COL_WARN } else { COL_MUTED });
    }

    let show_compass = !suppressed && c.top.is_none();
    set_disp(&mut nodes, handles.compass_ribbon, if show_compass { Display::Flex } else { Display::None });
    if show_compass {
        let norm_fg = text_color(&s.defs.ui);
        for tick in &handles.compass_ticks {
            let delta = ((tick.deg - c.yaw + 540.0) % 360.0) - 180.0;
            if delta.abs() > 72.0 {
                set_disp(&mut nodes, tick.wrap, Display::None);
                continue;
            }
            let x = (COMPASS_WIDTH * 0.5 + (delta as f32 / 75.0) * (COMPASS_WIDTH * 0.48))
                - if tick.major { 12.0 } else { 2.0 };
            let edge = (1.0 - (delta.abs() as f32 / 72.0).powi(2)).clamp(0.0, 1.0);
            set_disp(&mut nodes, tick.wrap, Display::Flex);
            if let Ok(mut n) = nodes.get_mut(tick.wrap) {
                let lx = Val::Px(x.round());
                if n.left != lx {
                    n.left = lx;
                }
            }
            if tick.major {
                set_bg(&mut bgs, tick.bar, Color::srgba_u8(226, 232, 242, (165.0 * edge) as u8));
                if let Some(le) = tick.label {
                    set_tc(&mut text_colors, le, norm_fg.with_alpha(0.88 * edge));
                }
            } else {
                set_bg(&mut bgs, tick.bar, Color::srgba_u8(186, 198, 216, (105.0 * edge) as u8));
            }
        }
        let pip_targets = s.play.as_ref().map(|p| p.compass_targets([c.x, c.y], s.defs.play.cue_scent_shelter)).unwrap_or_default();
        for (idx, &pip_e) in handles.compass_pips.iter().enumerate() {
            match pip_targets.get(idx) {
                Some(&(tp, col, clamp_edge)) => {
                    let brg = crate::camera::bearing((tp[0] - c.x).atan2(tp[1] - c.y).to_degrees());
                    let delta = ((brg - c.yaw + 540.0) % 360.0) - 180.0;
                    if !clamp_edge && delta.abs() > 72.0 {
                        set_disp(&mut nodes, pip_e, Display::None);
                        continue;
                    }
                    let clamped = delta.clamp(-72.0, 72.0);
                    let x = COMPASS_WIDTH * 0.5 + (clamped as f32 / 75.0) * (COMPASS_WIDTH * 0.48) - 3.0;
                    let alpha = if delta.abs() > 72.0 {
                        0.45
                    } else {
                        (1.0 - (delta.abs() as f32 / 72.0).powi(2) * 0.55).clamp(0.35, 1.0)
                    };
                    set_disp(&mut nodes, pip_e, Display::Flex);
                    if let Ok(mut n) = nodes.get_mut(pip_e) {
                        let lx = Val::Px(x.round());
                        if n.left != lx {
                            n.left = lx;
                        }
                    }
                    set_bg(&mut bgs, pip_e, col.with_alpha(alpha));
                }
                None => set_disp(&mut nodes, pip_e, Display::None),
            }
        }
    }

    let settled = s.plan.as_ref().is_none_or(|p| p.frames > s.defs.window.settle_frames)
        && s.ready.as_ref().is_none_or(|r| r.0.load(std::sync::atomic::Ordering::Relaxed));
    let arrival_elapsed = if settled {
        let arrival_start = *cache.arrival_start.get_or_insert(now_s);
        (now_s - arrival_start).max(0.0)
    } else {
        0.0
    };
    let show_title = settled && !suppressed && arrival_elapsed <= 3.5;
    set_disp(&mut nodes, handles.arrival_wrap, if show_title { Display::Flex } else { Display::None });
    set_disp(&mut nodes, handles.arrival_title, if show_title { Display::Flex } else { Display::None });
    set_disp(&mut nodes, handles.arrival_rule, if show_title { Display::Flex } else { Display::None });
    set_disp(&mut nodes, handles.arrival_sub, if show_title { Display::Flex } else { Display::None });
    if show_title {
        let fade_in = (arrival_elapsed / 0.45).clamp(0.0, 1.0);
        let fade_out = ((3.5 - arrival_elapsed) / 0.90).clamp(0.0, 1.0);
        let alpha = fade_in.min(fade_out) as f32;
        let (year, day, hour) = match s.play.as_ref() {
            Some(p) => (s.conditions.time.year, p.local_day_of_year(), p.local_hour()),
            None => (s.conditions.time.year, s.conditions.time.day, s.conditions.time.local_hour()),
        };
        let primary_title = if !h.street.is_empty() { h.street.as_str() } else { place_name.as_str() };
        let sub_str = if !h.street.is_empty() && !place_name.is_empty() {
            format!("{place_name}  ·  {}", format_hour(hour))
        } else if !primary_title.is_empty() {
            format_hour(hour)
        } else {
            format!("{}  ·  {}", format_hour(hour), format_date(year, day))
        };
        set_text(&mut texts, handles.arrival_title, primary_title);
        set_tc(&mut text_colors, handles.arrival_title, text_color(&s.defs.ui).with_alpha(0.95 * alpha));
        set_bg(&mut bgs, handles.arrival_rule, Color::srgba_u8(226, 232, 240, (95.0 * alpha) as u8));
        set_text(&mut texts, handles.arrival_sub, &sub_str);
        set_tc(&mut text_colors, handles.arrival_sub, COL_MUTED.with_alpha(0.85 * alpha));
    }

    let show_fps = s.debug.0 && s.hud_visible.0 && !s.settings.open && !s.help.0;
    set_disp(&mut nodes, handles.fps_pill, if show_fps { Display::Flex } else { Display::None });
    if show_fps && (cache.fps_at <= 0.0 || now_s - cache.fps_at >= 0.25) {
        cache.fps_at = now_s;
        let (lbl, col) = if fps < 0.5 {
            ("-- FPS".to_string(), COL_MUTED)
        } else {
            let col = if fps >= 45.0 {
                COL_OK
            } else if fps >= 25.0 {
                COL_WARN
            } else {
                COL_DANGER
            };
            (format!("{:.0} FPS", fps.round()), col)
        };
        set_text(&mut texts, handles.fps_text, &lbl);
        set_tc(&mut text_colors, handles.fps_text, col);
    }

    let rem_toast = (s.notice.until - now_s).max(0.0);
    let show_toast = rem_toast > 0.0 && !s.notice.text.is_empty() && !s.settings.open && !s.help.0 && !s.plan.as_deref().is_some_and(|p| p.big);
    set_disp(&mut nodes, handles.toast, if show_toast { Display::Flex } else { Display::None });
    if show_toast {
        let fade = (rem_toast / 0.35).clamp(0.0, 1.0) as f32;
        let fg = match s.notice.kind {
            NoticeKind::Info => text_color(&s.defs.ui),
            NoticeKind::Success => COL_OK,
            NoticeKind::Warn => COL_WARN,
        };
        let p = s.defs.ui.panel;
        set_bg(&mut bgs, handles.toast_pill, Color::srgba_u8(p[0], p[1], p[2], (168.0 * fade) as u8));
        set_tc(&mut text_colors, handles.toast_text, fg.with_alpha(fade));
        set_text(&mut texts, handles.toast_text, &s.notice.text);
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
}

#[allow(clippy::too_many_arguments)]
pub fn update_modals(
    defs: Res<Defs>,
    settings: Res<Settings>,
    help: Option<Res<Help>>,
    play: Option<Res<crate::play::Play>>,
    handles: Option<Res<ModalHandles>>,
    mut nodes: Query<&mut Node>,
    mut texts: Query<&mut Text>,
    mut text_colors: Query<&mut TextColor>,
    mut bgs: Query<&mut BackgroundColor>,
    mut borders: Query<&mut BorderColor>,
    row_geo: Query<(&ComputedNode, &UiGlobalTransform)>,
    window: Query<&Window>,
) {
    let Some(handles) = handles else { return };
    let help_on = help.as_deref().is_some_and(|h| h.0);
    let show_modal = settings.open || help_on;
    set_disp(&mut nodes, handles.scrim, if show_modal { Display::Flex } else { Display::None });
    set_disp(&mut nodes, handles.settings_card, if settings.open { Display::Flex } else { Display::None });
    set_disp(&mut nodes, handles.help_card, if !settings.open && help_on { Display::Flex } else { Display::None });
    if !show_modal {
        return;
    }
    let cursor = window.single().ok().and_then(|w| w.physical_cursor_position());
    if settings.open {
        let all = settings.rows(&defs);
        let ordered = settings.ordered_keys();
        let active_cat = category_of(settings.line, &ordered);
        for (idx, &(pill_e, txt_e)) in handles.cat_tabs.iter().enumerate() {
            let active = idx == active_cat;
            let hovered = row_geo.get(pill_e).is_ok_and(|(cn, at)| cn.size.y > 0.0 && node_hovered(cursor, cn, at));
            let (bg, rim, fg) = if active {
                (COL_ROW_SELECTED, COL_ACCENT, text_color(&defs.ui))
            } else if hovered {
                (COL_ROW_HOVER, COL_KEYCAP_BORDER, text_color(&defs.ui))
            } else {
                (Color::srgba_u8(26, 34, 48, 200), Color::srgba_u8(96, 114, 140, 90), COL_MUTED)
            };
            set_bg(&mut bgs, pill_e, bg);
            set_bc(&mut borders, pill_e, rim);
            set_tc(&mut text_colors, txt_e, fg);
        }
        let vis = handles.slots.len().max(1).min(all.len().max(1));
        let top = settings.scroll.min(all.len().saturating_sub(vis));
        let end = (top + vis).min(all.len());
        set_text(&mut texts, handles.settings_count, &format!("{} / {}", settings.line + 1, all.len()));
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
        let norm_fg = text_color(&defs.ui);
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
            let selected = row_idx == settings.line;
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
                RowValue::Choice(lbl) => {
                    set_disp(&mut nodes, slot.conflict, Display::None);
                    set_disp(&mut nodes, slot.slider_track, Display::None);
                    set_bg(&mut bgs, slot.value_pill, COL_KEYCAP_BG);
                    set_bc(&mut borders, slot.value_pill, if selected { COL_ACCENT } else { COL_KEYCAP_BORDER });
                    set_text(&mut texts, slot.value_text, lbl);
                    set_tc(&mut text_colors, slot.value_text, if selected { COL_ACCENT } else { norm_fg });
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
    } else if help_on {
        set_text(&mut texts, handles.help_close, &format!("Esc, {}, or click outside to close", settings.label("help")));
        set_text(&mut texts, handles.help_footer, &format!("Press {} to rebind keys or tune camera & audio in Settings", settings.label("settings")));
        let (left, right) = help_sections(&settings, play.is_some(), play.as_deref().is_some_and(|p| p.can_command_party()));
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

pub fn toggle_debug(
    keys: Res<ButtonInput<KeyCode>>,
    settings: Res<Settings>,
    help: Res<Help>,
    play: Option<Res<crate::play::Play>>,
    viewer: Option<Res<crate::ViewerMode>>,
    mut debug: ResMut<Debug>,
    mut sound: MessageWriter<audio::Play>,
) {
    if play.is_some() && !viewer.is_some_and(|v| v.0) {
        return;
    }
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

pub fn toggle_hud(
    keys: Res<ButtonInput<KeyCode>>,
    settings: Res<Settings>,
    help: Res<Help>,
    play: Option<Res<crate::play::Play>>,
    plan: Option<Res<super::minimap::Plan>>,
    mut view: Option<ResMut<View>>,
    mut hud: ResMut<HudVisible>,
    mut sound: MessageWriter<audio::Play>,
) {
    if !super::modal_open(&settings, Some(&help)) && settings.keys.get("hud").is_some_and(|k| keys.just_pressed(*k)) {
        hud.0 = !hud.0;
        if let Some(v) = view.as_deref_mut() {
            if !hud.0 {
                v.captured = false;
                v.ignore_motion = true;
            } else if play.is_some()
                && v.cam.top.is_none()
                && !plan.as_deref().is_some_and(|p| p.big)
                && !play.as_deref().is_some_and(|p| p.blocking_overlay() || p.party_menu_open)
                && !v.alt_unlocked
            {
                v.captured = true;
                v.ignore_motion = true;
            }
        }
        sound.write(audio::Play::ui(if hud.0 { "ui_open" } else { "ui_close" }));
    }
}

pub fn hint_clicks() {}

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

        assert_eq!(format_place_label("37.27897,-121.97914", "Weston Drive"), "");
        assert_eq!(format_place_label("37.27897, -121.97914", ""), "");
        assert_eq!(format_place_label("Campbell, California", ""), "Campbell, California");
    }

    #[test]
    fn here_uses_singular_storey_and_play_controls_exclude_dev_tools() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let defs = Defs::load().expect("defs");
        let s = Settings::defaults(&defs).expect("defaults");
        for key in ["fly", "cutaway", "reach", "view", "markers", "mark", "record", "skip", "up", "down", "top", "debug", "pause", "drop", "swipe"] {
            assert!(!s.keys.contains_key(key), "dev key {key} should not be in defaults");
        }
        let h_play = help_text(&s, true, true);
        for banned in ["Follow NPC", "free fly", "cutaway", "Reachability", "viewpoint", "Skip time", "record", "Sim speed", "Top view", "Debug"] {
            assert!(!h_play.contains(banned), "help text should not contain {banned}");
        }

        let mut map = Map::default();
        map.buildings.push(map::schema::Building {
            rings: vec![vec![[-5.0, -5.0], [5.0, -5.0], [5.0, 5.0], [-5.0, 5.0], [-5.0, -5.0]]],
            kind: "house".into(),
            levels: 1.0,
            eave: 3.5,
            ..Default::default()
        });
        let h1 = here(&map, 0.0, 0.0);
        assert!(h1.building.contains("1 storey,"), "expected singular storey, got {}", h1.building);
        assert!(!h1.building.contains("1 storeys"));

        map.buildings[0].levels = 2.0;
        let h2 = here(&map, 0.0, 0.0);
        assert!(h2.building.contains("2 storeys,"), "expected plural storeys, got {}", h2.building);
    }

    #[test]
    fn settings_modal_fits_inside_1280x720() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let defs = Defs::load().expect("defs");
        let mut s = Settings::defaults(&defs).expect("defaults");
        s.open_modal(&defs);

        let mut app = App::new();
        app.add_plugins(
            DefaultPlugins
                .set(bevy::window::WindowPlugin {
                    primary_window: None,
                    exit_condition: bevy::window::ExitCondition::DontExit,
                    ..default()
                })
                .disable::<bevy::winit::WinitPlugin>()
                .disable::<bevy::audio::AudioPlugin>()
                .disable::<bevy::log::LogPlugin>(),
        );
        app.insert_resource(defs);
        app.insert_resource(s);
        app.insert_resource(Help::default());
        crate::ui::init_fonts(&mut app);
        let mut img = Image::new_target_texture(1280, 720, bevy::render::render_resource::TextureFormat::Rgba8UnormSrgb, None);
        img.texture_descriptor.usage |= bevy::render::render_resource::TextureUsages::COPY_SRC;
        let h = app.world_mut().resource_mut::<Assets<Image>>().add(img);
        app.world_mut().spawn((Camera2d, IsDefaultUiCamera, bevy::camera::RenderTarget::Image(h.into())));
        app.add_systems(Startup, spawn_modals);
        app.add_systems(Update, update_modals);
        app.finish();
        app.cleanup();

        app.update();
        app.update();

        let world = app.world_mut();
        let handles = world.resource::<ModalHandles>();
        let card_e = handles.settings_card;
        let (cn, at) = world.query::<(&ComputedNode, &UiGlobalTransform)>().get(world, card_e).expect("settings card layout");
        let top = at.translation.y - cn.size.y * 0.5;
        let bottom = at.translation.y + cn.size.y * 0.5;
        assert!(cn.size.y > 200.0 && top >= 0.0 && bottom <= 720.0, "settings modal overflowed 720p: h={}, top={top}, bottom={bottom}", cn.size.y);
    }
}
