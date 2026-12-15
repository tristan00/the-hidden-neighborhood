//! The redesigned play HUD: a compact 2x2 vitals dock (health, stamina, fed, watered + cargo),
//! an acute-only perimeter hurt flash, structured pause/death modal, keycap action prompts cleanly
//! separated from wildlife impressions/feed, a non-overlapping big-map kingdoms sidebar, and 3D
//! world cues (reach rings, scent food, seats, campaigns, paw tracks).

use super::{pause_items, PauseItem, Play};
use crate::audio;
use crate::camera::to_bevy;
use crate::defs::Defs;
use crate::ui::hud::{clean_place_label, format_hour, Help, HudVisible};
use crate::ui::minimap::{sidebar_width, Plan};
use crate::ui::settings::{node_hovered, Settings};
use crate::ui::{
    card_border, format_date, hud_suppressed, kingdom_color, modal_bg, panel_bg, scrim_bg,
    scroll_node, set_bc, set_bg, set_disp, set_tc, set_text, spawn_keycap, text_color, title_case,
    HudBlock, UiFonts, ViewportSize, COL_ACCENT, COL_DANGER, COL_DIVIDER, COL_MUTED, COL_OK,
    COL_ROW_HOVER, COL_ROW_SELECTED, COL_WARN, RADIUS_CARD, RADIUS_PILL,
};
use bevy::input::mouse::AccumulatedMouseScroll;
use bevy::prelude::*;
use bevy::ui::UiGlobalTransform;

const MAX_ACTION_PROMPTS: usize = 8;
const MAX_PAUSE_ROWS: usize = 6;
const MAX_KINGDOM_SLOTS: usize = 12;
const MAX_CARD_ACTIONS: usize = 5;

/// marker on the Pause/Death modal card so clicking outside it on the scrim can resume
#[derive(Component)]
pub struct PauseCard;

/// clickable header close (`×`) button on the Pause modal
#[derive(Component)]
pub struct PauseClose;

/// clickable/hoverable option row inside the Pause/Death modal
#[derive(Component, Clone, Copy)]
pub struct PauseRow(pub usize);

/// clickable action prompt row inside the bottom-right play prompts card
#[derive(Component, Clone, Copy)]
pub struct ActionRow(pub usize);

/// clickable kingdom overview card inside the expanded-map Living Kingdoms sidebar
#[derive(Component, Clone, Copy)]
pub struct KingdomCard(pub usize);

/// clickable command chip inside a kingdom card (Join, Leave, Join Campaign, Skirmish, Raid, Diplomacy)
#[derive(Component, Clone, Copy)]
pub struct KingdomActionBtn(pub usize, pub usize);

/// single source of truth for contextual action chips on kingdom `k`'s Big Map card
pub fn card_actions(s: &sim::Sim, k: usize) -> Vec<(String, sim::act::Command, Color)> {
    use sim::act::Command;
    use sim::kingdom::{self, CampaignKind, Diplomacy, Rank};
    let Some(p) = s.player else { return vec![] };
    let a = &s.agents[p];
    if a.body.t.person || k >= s.kingdoms.len() {
        return vec![];
    }
    let mut out = Vec::new();
    if kingdom::can_join(s, p, k) {
        out.push(("Join".into(), Command::JoinKingdom(k), COL_OK));
    }
    if a.kingdom == Some(k) {
        out.push(("Leave".into(), Command::LeaveKingdom, COL_MUTED));
    }
    if let Some(c) = s.campaigns.iter().find(|c| c.attacker == k && kingdom::can_join_campaign(s, p, c.id)) {
        out.push((format!("Join {}", c.kind.name()), Command::JoinCampaign(c.id), COL_ACCENT));
    }
    if let Some(my_k) = a.kingdom.filter(|&mk| mk != k) {
        if kingdom::can_start(s, p, CampaignKind::Skirmish, k) {
            out.push(("Skirmish".into(), Command::StartCampaign { kind: CampaignKind::Skirmish, target: k }, COL_DANGER));
        }
        if kingdom::can_start(s, p, CampaignKind::Raid, k) {
            out.push(("Raid".into(), Command::StartCampaign { kind: CampaignKind::Raid, target: k }, COL_WARN));
        }
        if a.rank == Rank::Ruler {
            let cur = kingdom::diplomacy_of(s, my_k, k);
            for (st, lbl, col) in [
                (Diplomacy::Peace, "Peace", COL_OK),
                (Diplomacy::Tense, "Tense", COL_WARN),
                (Diplomacy::War, "War", COL_DANGER),
            ] {
                if st != cur {
                    out.push((lbl.into(), Command::SetDiplomacy { target: k, state: st }, col));
                }
            }
        }
    }
    out.truncate(MAX_CARD_ACTIONS);
    out
}

/// formats a feed/impression line with clean sentence-case start and capitalized parenthesized species names
pub fn format_feed_line(raw: &str) -> String {
    let sp = crate::ui::format_species_parens(raw).replace('_', " ");
    let mut chars = sp.chars();
    let capped = match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    };
    format!("• {capped}")
}

struct KingdomSlotEntities {
    card: Entity,
    swatch: Entity,
    name: Entity,
    you_pill: Entity,
    dip_pill: Entity,
    dip_text: Entity,
    unexplored_pill: Entity,
    stats: Entity,
    actions_row: Entity,
    action_btns: [(Entity, Entity); MAX_CARD_ACTIONS],
}

/// direct entity handles for play HUD nodes spawned at startup
#[derive(Resource)]
pub struct OverlayHandles {
    vitals_root: Entity,
    follow_header: Entity,
    bars: [Entity; 4],
    pcts: [Entity; 4],
    cargo: Entity,
    cargo_text: Entity,
    flash: Entity,
    screen: Entity,
    screen_title: Entity,
    screen_sub: Entity,
    screen_close: Entity,
    screen_footer: Entity,
    pause_rows: [(Entity, Entity, Entity, Entity); MAX_PAUSE_ROWS],
    right_dock: Entity,
    prompts_card: Entity,
    actions: [(Entity, Entity, Entity); MAX_ACTION_PROMPTS],
    feed_card: Entity,
    feed_text: Entity,
    kingdom_panel: Entity,
    kingdom_sub: Entity,
    player_banner: Entity,
    player_banner_text: Entity,
    kingdom_slots: Vec<KingdomSlotEntities>,
    chronicle_block: Entity,
    chronicle_text: Entity,
}

/// the vitals the bars show: name and share full (hunger and thirst shown as how fed and watered)
pub fn vitals(v: &sim::mind::needs::Vitals) -> [(&'static str, f64); 4] {
    [("Health", v.health), ("Stamina", v.stamina), ("Fed", 1.0 - v.hunger), ("Watered", 1.0 - v.thirst)]
}

/// classifies a per-frame health drop into `(flash_strength, sound_gain)` so slow starvation or
/// dehydration attrition never permanently tints the screen red or spams hurt audio
pub fn classify_damage(
    drop: f64,
    now: f64,
    hurt_acc: &mut f64,
    last_attrition_at: &mut f64,
) -> Option<(f64, f32)> {
    if drop <= 0.0 {
        return None;
    }
    if drop >= 0.015 {
        *hurt_acc = 0.0;
        return Some(((drop * 4.5).clamp(0.45, 1.0), 0.85));
    }
    *hurt_acc += drop;
    if *hurt_acc >= 0.05 && now - *last_attrition_at >= 5.0 {
        *hurt_acc = 0.0;
        *last_attrition_at = now;
        return Some((0.35, 0.35));
    }
    None
}

pub fn spawn(mut commands: Commands, defs: Res<Defs>, fonts: Res<UiFonts>) {
    let (u, d) = (&defs.ui, &defs.play);
    let m = Val::Px(u.margin as f32);
    let b = UiRect::all(Val::Px(u.border_px as f32));
    let fs = u.font_size as f32;
    let colour = |c: [u8; 3]| Color::srgb_u8(c[0], c[1], c[2]);
    let all_vitals = vitals(&Default::default());

    let mut follow_header = Entity::PLACEHOLDER;
    let mut bars = [Entity::PLACEHOLDER; 4];
    let mut pcts = [Entity::PLACEHOLDER; 4];
    let mut cargo = Entity::PLACEHOLDER;
    let mut cargo_text = Entity::PLACEHOLDER;
    let bar_w = d.bar_px[0] as f32;
    let bar_h = d.bar_px[1] as f32;

    // 1. Bottom-center compact 2x2 vitals dock + optional cargo badge
    let vitals_root = commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                bottom: m,
                left: Val::Px(0.0),
                right: Val::Px(0.0),
                justify_content: JustifyContent::Center,
                ..default()
            },
            GlobalZIndex(crate::ui::Z_HUD),
            Pickable::IGNORE,
        ))
        .with_children(|f| {
            f.spawn((
                Node {
                    flex_direction: FlexDirection::Column,
                    row_gap: Val::Px(d.bar_gap as f32),
                    padding: UiRect::axes(Val::Px(14.0), Val::Px(10.0)),
                    border: b,
                    border_radius: BorderRadius::all(Val::Px(RADIUS_CARD)),
                    ..default()
                },
                card_border(u),
                panel_bg(u),
                HudBlock,
            ))
            .with_children(|card| {
                follow_header = card
                    .spawn((
                        Text::new(""),
                        fonts.font_bold((fs - 1.5).max(11.5)),
                        TextColor(COL_ACCENT),
                        Node { align_self: AlignSelf::Center, display: Display::None, ..default() },
                    ))
                    .id();
                cargo = card
                    .spawn((
                        Node {
                            flex_direction: FlexDirection::Row,
                            column_gap: Val::Px(6.0),
                            align_items: AlignItems::Center,
                            align_self: AlignSelf::Center,
                            padding: UiRect::axes(Val::Px(8.0), Val::Px(2.0)),
                            border_radius: BorderRadius::all(Val::Px(RADIUS_PILL)),
                            display: Display::None,
                            ..default()
                        },
                        BackgroundColor(Color::srgba_u8(94, 58, 20, 210)),
                    ))
                    .with_children(|r| {
                        r.spawn((
                            Node { width: Val::Px(d.cargo_px as f32), height: Val::Px(d.cargo_px as f32), border_radius: BorderRadius::MAX, ..default() },
                            BackgroundColor(colour(d.cargo_colour)),
                        ));
                        cargo_text = r.spawn((Text::new(""), fonts.font_bold((fs - 2.0).max(11.0)), TextColor(COL_WARN))).id();
                    })
                    .id();

                for pair in [[0usize, 1usize], [2usize, 3usize]] {
                    card.spawn(Node { flex_direction: FlexDirection::Row, column_gap: Val::Px(16.0), ..default() })
                        .with_children(|row| {
                            for i in pair {
                                row.spawn(Node {
                                    width: Val::Px(bar_w),
                                    flex_direction: FlexDirection::Column,
                                    row_gap: Val::Px(3.0),
                                    ..default()
                                })
                                .with_children(|cell| {
                                    cell.spawn(Node {
                                        flex_direction: FlexDirection::Row,
                                        justify_content: JustifyContent::SpaceBetween,
                                        align_items: AlignItems::Center,
                                        ..default()
                                    })
                                    .with_children(|hdr| {
                                        hdr.spawn((Text::new(all_vitals[i].0), fonts.font_regular((fs - 2.0).max(11.0)), TextColor(COL_MUTED)));
                                        pcts[i] = hdr.spawn((Text::new("100%"), fonts.font_bold((fs - 2.0).max(11.0)), TextColor(text_color(u)))).id();
                                    });
                                    cell.spawn((
                                        Node {
                                            width: Val::Px(bar_w),
                                            height: Val::Px(bar_h),
                                            border_radius: BorderRadius::MAX,
                                            overflow: Overflow::clip(),
                                            ..default()
                                        },
                                        BackgroundColor(Color::srgba_u8(d.bar_back[0], d.bar_back[1], d.bar_back[2], 220)),
                                    ))
                                    .with_children(|track| {
                                        bars[i] = track
                                            .spawn((
                                                Node { width: Val::Px(bar_w), height: Val::Percent(100.0), border_radius: BorderRadius::MAX, ..default() },
                                                BackgroundColor(colour(d.bar_colours[i])),
                                            ))
                                            .id();
                                    });
                                });
                            }
                        });
                }
            });
        })
        .id();

    // 2. Non-blinding perimeter hurt flash & structured Pause / Death modal
    let whole = || Node {
        position_type: PositionType::Absolute,
        left: Val::Px(0.0),
        right: Val::Px(0.0),
        top: Val::Px(0.0),
        bottom: Val::Px(0.0),
        justify_content: JustifyContent::Center,
        align_items: AlignItems::Center,
        ..default()
    };
    let flash = commands
        .spawn((
            Node { border: UiRect::all(Val::Px(14.0)), ..whole() },
            BackgroundColor(Color::NONE),
            BorderColor::all(Color::NONE),
            GlobalZIndex(crate::ui::Z_FLASH),
            Pickable::IGNORE,
        ))
        .id();
    let mut screen_title = Entity::PLACEHOLDER;
    let mut screen_sub = Entity::PLACEHOLDER;
    let mut screen_close = Entity::PLACEHOLDER;
    let mut screen_footer = Entity::PLACEHOLDER;
    let mut pause_rows = [(Entity::PLACEHOLDER, Entity::PLACEHOLDER, Entity::PLACEHOLDER, Entity::PLACEHOLDER); MAX_PAUSE_ROWS];
    let screen = commands
        .spawn((Node { display: Display::None, ..whole() }, scrim_bg(), GlobalZIndex(crate::ui::Z_PLAY_MODAL)))
        .with_children(|scrim| {
            scrim
                .spawn((
                    Node {
                        width: Val::Px(380.0),
                        max_width: Val::Percent(90.0),
                        flex_direction: FlexDirection::Column,
                        row_gap: Val::Px(6.0),
                        padding: UiRect::axes(Val::Px(22.0), Val::Px(18.0)),
                        border: b,
                        border_radius: BorderRadius::all(Val::Px(10.0)),
                        ..default()
                    },
                    card_border(u),
                    modal_bg(u),
                    PauseCard,
                ))
                .with_children(|card| {
                    card.spawn((
                        Node {
                            flex_direction: FlexDirection::Row,
                            justify_content: JustifyContent::SpaceBetween,
                            align_items: AlignItems::FlexStart,
                            column_gap: Val::Px(10.0),
                            margin: UiRect::bottom(Val::Px(6.0)),
                            padding: UiRect::bottom(Val::Px(10.0)),
                            border: UiRect::bottom(Val::Px(1.0)),
                            ..default()
                        },
                        BorderColor::all(COL_DIVIDER),
                    ))
                    .with_children(|hdr| {
                        hdr.spawn(Node { flex_direction: FlexDirection::Column, row_gap: Val::Px(2.0), ..default() })
                            .with_children(|lhs| {
                                screen_title = lhs.spawn((Text::new(""), fonts.font_bold(fs + 8.0), TextColor(text_color(u)))).id();
                                screen_sub = lhs.spawn((Text::new(""), fonts.font_regular((fs - 1.5).max(11.5)), TextColor(COL_MUTED))).id();
                            });
                        screen_close = hdr
                            .spawn(Node { margin: UiRect::top(Val::Px(2.0)), ..default() })
                            .with_children(|rhs| {
                                crate::ui::spawn_close_btn(rhs, &fonts, fs, PauseClose);
                            })
                            .id();
                    });
                    for (idx, slot) in pause_rows.iter_mut().enumerate() {
                        let mut lbl_e = Entity::PLACEHOLDER;
                        let mut cap_e = Entity::PLACEHOLDER;
                        let mut key_e = Entity::PLACEHOLDER;
                        let row_e = card
                            .spawn((
                                Node {
                                    flex_direction: FlexDirection::Row,
                                    justify_content: JustifyContent::SpaceBetween,
                                    align_items: AlignItems::Center,
                                    padding: UiRect::axes(Val::Px(12.0), Val::Px(8.0)),
                                    border: UiRect::left(Val::Px(3.0)),
                                    border_radius: BorderRadius::all(Val::Px(6.0)),
                                    display: Display::None,
                                    ..default()
                                },
                                BackgroundColor(Color::NONE),
                                BorderColor::all(Color::NONE),
                                PauseRow(idx),
                            ))
                            .with_children(|r| {
                                lbl_e = r.spawn((Text::new(""), fonts.font_bold(fs), TextColor(text_color(u)))).id();
                                (cap_e, key_e) = spawn_keycap(r, &fonts, (fs - 2.0).max(11.0), "", COL_MUTED);
                            })
                            .id();
                        *slot = (row_e, lbl_e, cap_e, key_e);
                    }
                    card.spawn((
                        Node {
                            margin: UiRect::top(Val::Px(6.0)),
                            padding: UiRect::top(Val::Px(8.0)),
                            border: UiRect::top(Val::Px(1.0)),
                            ..default()
                        },
                        BorderColor::all(COL_DIVIDER),
                    ))
                    .with_children(|ft| {
                        screen_footer = ft.spawn((Text::new(""), fonts.font_regular((fs - 2.0).max(11.0)), TextColor(COL_MUTED))).id();
                    });
                });
        })
        .id();

    // 3. Bottom-right dock: keycap action prompts cleanly separated from impressions & feed
    let mut feed_card = Entity::PLACEHOLDER;
    let mut feed_text = Entity::PLACEHOLDER;
    let mut prompts_card = Entity::PLACEHOLDER;
    let mut actions = [(Entity::PLACEHOLDER, Entity::PLACEHOLDER, Entity::PLACEHOLDER); MAX_ACTION_PROMPTS];
    let right_dock = commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                right: m,
                bottom: m,
                max_width: Val::Px(340.0),
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::FlexEnd,
                row_gap: Val::Px(8.0),
                ..default()
            },
            GlobalZIndex(crate::ui::Z_HUD),
            Pickable::IGNORE,
        ))
        .with_children(|dock| {
            feed_card = dock
                .spawn((
                    Node {
                        max_width: Val::Px(340.0),
                        padding: UiRect::axes(Val::Px(12.0), Val::Px(8.0)),
                        border: b,
                        border_radius: BorderRadius::all(Val::Px(RADIUS_CARD)),
                        display: Display::None,
                        ..default()
                    },
                    card_border(u),
                    panel_bg(u),
                    HudBlock,
                ))
                .with_children(|fc| {
                    feed_text = fc.spawn((Text::new(""), fonts.font_regular((fs - 1.5).max(11.5)), TextColor(Color::srgb_u8(216, 224, 236)))).id();
                })
                .id();
            prompts_card = dock
                .spawn((
                    Node {
                        flex_direction: FlexDirection::Column,
                        row_gap: Val::Px(4.0),
                        padding: UiRect::axes(Val::Px(10.0), Val::Px(8.0)),
                        border: b,
                        border_radius: BorderRadius::all(Val::Px(RADIUS_CARD)),
                        display: Display::None,
                        ..default()
                    },
                    card_border(u),
                    panel_bg(u),
                    HudBlock,
                ))
                .with_children(|pc| {
                    for (idx, slot) in actions.iter_mut().enumerate() {
                        let mut k_e = Entity::PLACEHOLDER;
                        let mut h_e = Entity::PLACEHOLDER;
                        let r_e = pc
                            .spawn((
                                Node {
                                    flex_direction: FlexDirection::Row,
                                    column_gap: Val::Px(8.0),
                                    align_items: AlignItems::Center,
                                    padding: UiRect::axes(Val::Px(4.0), Val::Px(2.5)),
                                    border_radius: BorderRadius::all(Val::Px(RADIUS_PILL)),
                                    display: Display::None,
                                    ..default()
                                },
                                BackgroundColor(Color::NONE),
                                ActionRow(idx),
                            ))
                            .with_children(|row| {
                                (_, k_e) = spawn_keycap(row, &fonts, (fs - 2.0).max(11.0), "", COL_ACCENT);
                                h_e = row.spawn((Text::new(""), fonts.font_regular((fs - 0.5).max(12.0)), TextColor(text_color(u)))).id();
                            })
                            .id();
                        *slot = (r_e, k_e, h_e);
                    }
                })
                .id();
        })
        .id();

    // 4. Non-overlapping big-map kingdoms & chronicle sidebar (color-coded to match big-map markers)
    let mut kingdom_sub = Entity::PLACEHOLDER;
    let mut player_banner = Entity::PLACEHOLDER;
    let mut player_banner_text = Entity::PLACEHOLDER;
    let mut kingdom_slots = Vec::with_capacity(MAX_KINGDOM_SLOTS);
    let mut chronicle_block = Entity::PLACEHOLDER;
    let mut chronicle_text = Entity::PLACEHOLDER;
    let kingdom_panel = commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: m,
                top: m,
                width: Val::Px(300.0),
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(7.0),
                padding: UiRect::axes(Val::Px(14.0), Val::Px(14.0)),
                border: b,
                border_radius: BorderRadius::all(Val::Px(RADIUS_CARD)),
                overflow: Overflow::scroll_y(),
                display: Display::None,
                ..default()
            },
            ScrollPosition::default(),
            card_border(u),
            modal_bg(u),
            GlobalZIndex(crate::ui::Z_BIG_MAP + 1),
        ))
        .with_children(|kp| {
            kp.spawn((
                Node {
                    flex_direction: FlexDirection::Column,
                    row_gap: Val::Px(2.0),
                    padding: UiRect::bottom(Val::Px(6.0)),
                    border: UiRect::bottom(Val::Px(1.0)),
                    ..default()
                },
                BorderColor::all(COL_DIVIDER),
            ))
            .with_children(|hdr| {
                hdr.spawn((Text::new("Living Kingdoms"), fonts.font_bold(fs + 3.0), TextColor(COL_ACCENT)));
                kingdom_sub = hdr.spawn((Text::new("Click a kingdom to walk to its seat"), fonts.font_regular((fs - 2.5).max(10.5)), TextColor(COL_MUTED))).id();
            });
            player_banner = kp
                .spawn((
                    Node {
                        flex_direction: FlexDirection::Column,
                        padding: UiRect::axes(Val::Px(9.0), Val::Px(6.0)),
                        border: UiRect::all(Val::Px(1.0)),
                        border_radius: BorderRadius::all(Val::Px(6.0)),
                        display: Display::None,
                        ..default()
                    },
                    BackgroundColor(Color::srgba_u8(20, 32, 48, 210)),
                    BorderColor::all(Color::srgba_u8(116, 184, 248, 90)),
                ))
                .with_children(|pb| {
                    player_banner_text = pb.spawn((Text::new(""), fonts.font_regular((fs - 2.0).max(11.0)), TextColor(text_color(u)))).id();
                })
                .id();
            for slot_idx in 0..MAX_KINGDOM_SLOTS {
                let mut swatch = Entity::PLACEHOLDER;
                let mut name = Entity::PLACEHOLDER;
                let mut you_pill = Entity::PLACEHOLDER;
                let mut dip_pill = Entity::PLACEHOLDER;
                let mut dip_text = Entity::PLACEHOLDER;
                let mut unexplored_pill = Entity::PLACEHOLDER;
                let mut stats = Entity::PLACEHOLDER;
                let mut actions_row = Entity::PLACEHOLDER;
                let mut action_btns = [(Entity::PLACEHOLDER, Entity::PLACEHOLDER); MAX_CARD_ACTIONS];
                let card = kp
                    .spawn((
                        Node {
                            flex_direction: FlexDirection::Column,
                            row_gap: Val::Px(3.0),
                            padding: UiRect::axes(Val::Px(10.0), Val::Px(7.0)),
                            border: UiRect::all(Val::Px(1.0)),
                            border_radius: BorderRadius::all(Val::Px(6.0)),
                            display: Display::None,
                            ..default()
                        },
                        BackgroundColor(Color::srgba_u8(22, 29, 42, 190)),
                        BorderColor::all(Color::srgba_u8(90, 108, 134, 70)),
                        KingdomCard(slot_idx),
                    ))
                    .with_children(|c| {
                        c.spawn(Node {
                            flex_direction: FlexDirection::Row,
                            flex_wrap: FlexWrap::Wrap,
                            align_items: AlignItems::Center,
                            column_gap: Val::Px(6.0),
                            row_gap: Val::Px(3.0),
                            ..default()
                        })
                        .with_children(|hdr| {
                            swatch = hdr
                                .spawn((
                                    Node {
                                        width: Val::Px(9.0),
                                        height: Val::Px(9.0),
                                        border_radius: BorderRadius::MAX,
                                        flex_shrink: 0.0,
                                        ..default()
                                    },
                                    BackgroundColor(COL_ACCENT),
                                ))
                                .id();
                            name = hdr.spawn((Text::new(""), fonts.font_bold((fs - 1.0).max(12.0)), TextColor(text_color(u)))).id();
                            let pill_fs = (fs - 3.5).max(9.5);
                            let spawn_pill = |parent: &mut ChildSpawnerCommands, lbl: &str, bg: Color, fg: Color| -> (Entity, Entity) {
                                let mut txt = Entity::PLACEHOLDER;
                                let pill = parent
                                    .spawn((
                                        Node {
                                            padding: UiRect::axes(Val::Px(5.0), Val::Px(1.0)),
                                            border_radius: BorderRadius::all(Val::Px(RADIUS_PILL)),
                                            display: Display::None,
                                            ..default()
                                        },
                                        BackgroundColor(bg),
                                    ))
                                    .with_children(|p| {
                                        txt = p.spawn((Text::new(lbl), fonts.font_bold(pill_fs), TextColor(fg))).id();
                                    })
                                    .id();
                                (pill, txt)
                            };
                            (you_pill, _) = spawn_pill(hdr, "YOU", Color::srgba_u8(28, 92, 58, 220), COL_OK);
                            (dip_pill, dip_text) = spawn_pill(hdr, "PEACE", Color::srgba_u8(44, 52, 66, 200), COL_OK);
                            (unexplored_pill, _) = spawn_pill(hdr, "UNEXPLORED", Color::srgba_u8(44, 52, 66, 200), COL_MUTED);
                        });
                        stats = c.spawn((Text::new(""), fonts.font_regular((fs - 2.0).max(11.0)), TextColor(COL_MUTED))).id();
                        actions_row = c
                            .spawn(Node {
                                flex_direction: FlexDirection::Row,
                                flex_wrap: FlexWrap::Wrap,
                                column_gap: Val::Px(4.0),
                                row_gap: Val::Px(4.0),
                                margin: UiRect::top(Val::Px(3.0)),
                                display: Display::None,
                                ..default()
                            })
                            .with_children(|ar| {
                                for (btn_idx, slot) in action_btns.iter_mut().enumerate() {
                                    let mut lbl_e = Entity::PLACEHOLDER;
                                    let btn_e = ar
                                        .spawn((
                                            Node {
                                                padding: UiRect::axes(Val::Px(7.0), Val::Px(2.0)),
                                                border: UiRect::all(Val::Px(1.0)),
                                                border_radius: BorderRadius::all(Val::Px(RADIUS_PILL)),
                                                display: Display::None,
                                                ..default()
                                            },
                                            BackgroundColor(Color::srgba_u8(28, 38, 54, 225)),
                                            BorderColor::all(Color::srgba_u8(110, 130, 160, 120)),
                                            KingdomActionBtn(slot_idx, btn_idx),
                                        ))
                                        .with_children(|b| {
                                            lbl_e = b.spawn((Text::new(""), fonts.font_bold((fs - 3.0).max(10.0)), TextColor(text_color(u)))).id();
                                        })
                                        .id();
                                    *slot = (btn_e, lbl_e);
                                }
                            })
                            .id();
                    })
                    .id();
                kingdom_slots.push(KingdomSlotEntities { card, swatch, name, you_pill, dip_pill, dip_text, unexplored_pill, stats, actions_row, action_btns });
            }
            chronicle_block = kp
                .spawn((
                    Node {
                        flex_direction: FlexDirection::Column,
                        row_gap: Val::Px(4.0),
                        margin: UiRect::top(Val::Px(4.0)),
                        padding: UiRect::top(Val::Px(8.0)),
                        border: UiRect::top(Val::Px(1.0)),
                        display: Display::None,
                        ..default()
                    },
                    BorderColor::all(COL_DIVIDER),
                ))
                .with_children(|ch| {
                    ch.spawn((Text::new("RECENT CHRONICLE"), fonts.font_bold((fs - 2.5).max(10.5)), TextColor(COL_ACCENT)));
                    chronicle_text = ch.spawn((Text::new(""), fonts.font_regular((fs - 2.0).max(11.0)), TextColor(Color::srgb_u8(204, 214, 228)))).id();
                })
                .id();
        })
        .id();

    commands.insert_resource(OverlayHandles {
        vitals_root,
        follow_header,
        bars,
        pcts,
        cargo,
        cargo_text,
        flash,
        screen,
        screen_title,
        screen_sub,
        screen_close,
        screen_footer,
        pause_rows,
        right_dock,
        prompts_card,
        actions,
        feed_card,
        feed_text,
        kingdom_panel,
        kingdom_sub,
        player_banner,
        player_banner_text,
        kingdom_slots,
        chronicle_block,
        chronicle_text,
    });
}

#[allow(clippy::too_many_arguments)]
pub fn update(
    defs: Res<Defs>,
    settings: Res<Settings>,
    help: Option<Res<Help>>,
    hud_visible: Option<Res<HudVisible>>,
    plan: Option<Res<Plan>>,
    time: Res<Time<Real>>,
    handles: Res<OverlayHandles>,
    windows: Query<&Window>,
    row_geo: Query<(&ComputedNode, &UiGlobalTransform)>,
    mut play: ResMut<Play>,
    mut nodes: Query<&mut Node>,
    mut texts: Query<&mut Text>,
    mut text_colors: Query<&mut TextColor>,
    mut bgs: Query<&mut BackgroundColor>,
    mut borders: Query<&mut BorderColor>,
    mut sound: MessageWriter<audio::Play>,
) {
    let d = &defs.play;
    let now = time.elapsed_secs_f64();
    let play = &mut *play;
    let suppressed = hud_suppressed(hud_visible.as_deref(), &settings, help.as_deref(), plan.as_deref(), Some(play));
    let modal = crate::ui::modal_open(&settings, help.as_deref()) || plan.is_some_and(|p| p.big);
    let Some(i) = play.rec.sim.player else { return };
    let a = &play.rec.sim.agents[i];
    let followed = play.follow.and_then(|f| play.rec.sim.agents.iter().find(|o| o.id == f && o.present));
    let observer = a.body.t.person && a.kingdom.is_none();
    let shown_agent = followed.unwrap_or(a);
    let dead = a.vitals.health <= 0.0;
    let show_screen = !modal && (dead || play.paused);

    // keep Pause / Death modal selection & hover highlights responsive every frame while open
    let cursor = windows.iter().next().and_then(|w| w.physical_cursor_position());
    set_disp(&mut nodes, handles.screen, if show_screen { Display::Flex } else { Display::None });
    if show_screen {
        let (title, title_col, sub, footer) = if dead {
            ("YOU DIED", COL_DANGER, "Your run has ended".to_string(), "Arrows navigate  ·  Enter or click select  ·  Esc quit")
        } else {
            let place = clean_place_label(&play.rec.sim.map.meta.label);
            let clock = format!("{}  ·  {}", format_hour(play.sim_hour()), format_date(play.year, play.sim_day_of_year()));
            let sub = if place.is_empty() { clock } else { format!("{clock}  ·  {place}") };
            ("PAUSED", COL_ACCENT, sub, "Arrows navigate  ·  Enter or click select  ·  Esc resume")
        };
        set_text(&mut texts, handles.screen_title, title);
        set_tc(&mut text_colors, handles.screen_title, title_col);
        set_text(&mut texts, handles.screen_sub, &sub);
        set_disp(&mut nodes, handles.screen_close, if dead { Display::None } else { Display::Flex });
        set_text(&mut texts, handles.screen_footer, footer);
        let items = pause_items(dead);
        let sel = play.pause_sel.min(items.len().saturating_sub(1));
        let norm_fg = text_color(&defs.ui);
        for (idx, &(row_e, lbl_e, cap_e, key_e)) in handles.pause_rows.iter().enumerate() {
            match items.get(idx) {
                Some(&item) => {
                    set_disp(&mut nodes, row_e, Display::Flex);
                    let selected = idx == sel;
                    let hovered = row_geo.get(row_e).is_ok_and(|(cn, at)| cn.size.y > 0.0 && node_hovered(cursor, cn, at));
                    let is_quit = item == PauseItem::Quit;
                    let bg = if selected {
                        if is_quit { Color::srgba_u8(126, 34, 38, 210) } else { COL_ROW_SELECTED }
                    } else if hovered {
                        COL_ROW_HOVER
                    } else {
                        Color::NONE
                    };
                    let rim = if selected { if is_quit { COL_DANGER } else { COL_ACCENT } } else { Color::NONE };
                    set_bg(&mut bgs, row_e, bg);
                    set_bc(&mut borders, row_e, rim);
                    let missing_save = item == PauseItem::Load && !play.has_save;
                    let (label, key_str): (&str, String) = match item {
                        PauseItem::Resume => ("Resume", format!("{} / Esc", settings.label("pause"))),
                        PauseItem::Save => ("Quick save", settings.label("save")),
                        PauseItem::Load => ("Load last save", if play.has_save { settings.label("load") } else { "No save".into() }),
                        PauseItem::Controls => ("Controls", settings.label("help")),
                        PauseItem::Settings => ("Settings", settings.label("settings")),
                        PauseItem::Quit => ("Quit to desktop", if dead { "Esc".into() } else { String::new() }),
                    };
                    set_text(&mut texts, lbl_e, label);
                    set_tc(
                        &mut text_colors,
                        lbl_e,
                        if is_quit && (selected || hovered) {
                            COL_DANGER
                        } else if missing_save {
                            COL_MUTED
                        } else {
                            norm_fg
                        },
                    );
                    set_disp(&mut nodes, cap_e, if key_str.is_empty() { Display::None } else { Display::Flex });
                    if !key_str.is_empty() {
                        set_text(&mut texts, key_e, &key_str);
                        set_tc(&mut text_colors, key_e, if selected && !missing_save { COL_ACCENT } else { COL_MUTED });
                    }
                }
                None => set_disp(&mut nodes, row_e, Display::None),
            }
        }
    }

    // responsive hover highlight on clickable action prompt rows
    if !suppressed {
        for &(row_e, _, _) in &handles.actions {
            let hovered = row_geo.get(row_e).is_ok_and(|(cn, at)| cn.size.y > 0.0 && node_hovered(cursor, cn, at));
            set_bg(&mut bgs, row_e, if hovered { COL_ROW_HOVER } else { Color::NONE });
        }
    }

    let hud_key = (play.rec.sim.clock.tick, play.paused, play.follow, suppressed, modal);
    let feed_expired = play.feed.first().is_some_and(|(t, _)| now - *t >= d.feed_s);
    let hud_changed = play.last_hud != Some(hud_key) || feed_expired || !play.rec.sim.journal.is_empty();
    let v = vitals(&shown_agent.vitals);
    let any_low = v.iter().any(|(_, share)| *share < 0.25);

    // 1. Non-blinding acute hurt flash (active survival players only, not detached observers)
    let drop = (play.last_health - a.vitals.health).max(0.0);
    play.last_health = a.vitals.health;
    if !observer {
        if let Some((strength, gain)) = classify_damage(drop, now, &mut play.hurt_acc, &mut play.last_attrition_at) {
            play.hurt_at = Some(now);
            play.hurt_strength = strength;
            sound.write(audio::Play::world("hurt", gain));
        }
    }
    let u = play.hurt_at.map_or(0.0, |t| (1.0 - (now - t) / d.flash_s).clamp(0.0, 1.0));
    if u == 0.0 {
        play.hurt_at = None;
    }
    let strength = u * u * play.hurt_strength;
    let fc = d.flash_colour;
    let flash_bg = Color::srgba_u8(fc[0], fc[1], fc[2], (strength * d.flash_alpha * 0.28 * u8::MAX as f64) as u8);
    let flash_border = Color::srgba_u8(fc[0], fc[1], fc[2], (strength * (d.flash_alpha * 1.4).min(0.75) * u8::MAX as f64) as u8);
    set_bg(&mut bgs, handles.flash, flash_bg);
    set_bc(&mut borders, handles.flash, flash_border);

    // 2. Vitals bars (pulse smoothly when low; otherwise skip idle-frame rebuilds)
    let show_vitals = !suppressed && (!observer || followed.is_some());
    if (show_vitals && any_low) || hud_changed {
        let pulse = (0.5 + 0.5 * (now * 5.0).sin()) as f32;
        for k in 0..4 {
            let share = v[k].1.clamp(0.0, 1.0);
            if let Ok(mut n) = nodes.get_mut(handles.bars[k]) {
                let w = Val::Px((share * d.bar_px[0]).round() as f32);
                if n.width != w {
                    n.width = w;
                }
            }
            let base = d.bar_colours[k];
            let want_col = if share < 0.25 {
                let mix = 0.42 * pulse;
                Color::srgb(
                    (base[0] as f32 / 255.0) * (1.0 - mix) + mix,
                    (base[1] as f32 / 255.0) * (1.0 - mix) + mix * 0.22,
                    (base[2] as f32 / 255.0) * (1.0 - mix) + mix * 0.22,
                )
            } else {
                Color::srgb_u8(base[0], base[1], base[2])
            };
            set_bg(&mut bgs, handles.bars[k], want_col);
        }
    }
    if !hud_changed {
        return;
    }
    play.last_hud = Some(hud_key);

    set_disp(&mut nodes, handles.vitals_root, if show_vitals { Display::Flex } else { Display::None });
    match followed {
        Some(fa) => {
            let kind = title_case(&fa.body.t.kind);
            let lbl = if fa.name.is_empty() {
                format!("Following {kind}  ·  Tab next")
            } else {
                format!("Following {}  ·  {kind}  ·  Tab next", fa.name)
            };
            set_disp(&mut nodes, handles.follow_header, Display::Flex);
            set_text(&mut texts, handles.follow_header, &lbl);
        }
        None => set_disp(&mut nodes, handles.follow_header, Display::None),
    }
    let norm_col = text_color(&defs.ui);
    for k in 0..4 {
        let share = v[k].1.clamp(0.0, 1.0);
        set_text(&mut texts, handles.pcts[k], &format!("{:.0}%", share * 100.0));
        let pct_col = if share < 0.15 { COL_DANGER } else if share < 0.25 { COL_WARN } else { norm_col };
        set_tc(&mut text_colors, handles.pcts[k], pct_col);
    }
    set_disp(&mut nodes, handles.cargo, if shown_agent.cargo > 0 { Display::Flex } else { Display::None });
    if shown_agent.cargo > 0 {
        set_text(&mut texts, handles.cargo_text, &format!("Carrying {}", shown_agent.cargo));
    }

    // 3. Bottom-right dock: keycap action prompts cleanly separated from impressions & feed
    // strip raw UTC date prefixes from drained journal lines so HUD lines read naturalistically
    let me = if a.name.is_empty() { a.body.t.kind.clone() } else { a.name.clone() };
    let my_kingdom = a.kingdom.map(|k| sim::kingdom::name_of(&play.rec.sim.layer, k).to_string());
    let mut fresh = Vec::new();
    for l in play.rec.sim.drain_journal() {
        if l.contains(&me) || my_kingdom.as_deref().is_some_and(|kn| l.contains(kn)) {
            // journal entries start with "YYYY-MM-DD HH:MM:SS " (20 chars)
            let clean = l.get(20..).unwrap_or(&l).to_string();
            fresh.push((now, clean));
        }
    }
    play.feed.extend(fresh);
    play.feed.retain(|(t, _)| now - *t < d.feed_s);
    let keep = play.feed.len().saturating_sub(d.feed_lines);
    play.feed.drain(..keep);

    let s = &play.rec.sim;
    let followed_idx = play.follow.and_then(|f| s.agents.iter().position(|o| o.id == f && o.present));
    // when following another animal with Tab, show its senses/impressions instead of the player's distant prompts
    let actions: Vec<(String, String)> = if followed_idx.is_some() {
        vec![]
    } else {
        sim::act::actions(s, i)
            .into_iter()
            .take(MAX_ACTION_PROMPTS)
            .map(|(slot, _, hint)| (settings.label(slot), hint))
            .collect()
    };
    let mut feed_lines: Vec<String> = Vec::new();
    let sense_idx = followed_idx.unwrap_or(i);
    // naturalistic nose/track impression for a wild animal player (or the followed wild animal)
    if let Some(scent) = sim::kingdom::scent_impression(s, sense_idx) {
        feed_lines.push(scent);
    }
    // species-grounded unspoken body-language impressions (skip for detached observers not following):
    // prioritize active reactions and non-kin notices, and cap calm kin to 1 (ruler first) so
    // resting kin never crowd out meaningful sensory or territorial cues
    if !observer || followed_idx.is_some() {
        let sub = &s.agents[sense_idx];
        let mut noticed: Vec<(u8, f64, usize, bool)> = s
            .agents
            .iter()
            .enumerate()
            .filter(|(_, o)| o.present && !o.sheltered && o.id != sub.id && o.mind.aware.get(&sub.id).is_some_and(|w| *w >= d.noticed))
            .map(|(j, o)| {
                let dist = (o.body.p[0] - sub.body.p[0]).hypot(o.body.p[1] - sub.body.p[1]);
                let same_k = sub.kingdom.is_some() && sub.kingdom == o.kingdom;
                let active_react = o.mind.threat == Some(sub.id) || o.mind.react.as_ref().is_some_and(|r| r.at == sub.id);
                let prio = if active_react {
                    0
                } else if !same_k {
                    1
                } else if o.rank == sim::kingdom::Rank::Ruler {
                    2
                } else {
                    3
                };
                (prio, dist, j, same_k && !active_react)
            })
            .collect();
        noticed.sort_by(|x, y| x.0.cmp(&y.0).then(x.1.total_cmp(&y.1)));
        let mut calm_kin_shown = 0usize;
        let mut shown_impressions = 0usize;
        for (_, _, j, calm_kin) in noticed {
            if shown_impressions >= 3 {
                break;
            }
            if calm_kin {
                if calm_kin_shown >= 1 {
                    continue;
                }
                calm_kin_shown += 1;
            }
            feed_lines.push(sim::kingdom::impression(s, j, sense_idx));
            shown_impressions += 1;
        }
    }
    if (observer || followed_idx.is_some()) && !s.chronicle.is_empty() {
        let start = s.chronicle.len().saturating_sub(d.feed_lines.min(3));
        for e in &s.chronicle[start..] {
            feed_lines.push(format!("{} {}", e.local, e.text));
        }
    } else {
        feed_lines.extend(play.feed.iter().map(|(_, l)| l.clone()));
    }

    set_disp(&mut nodes, handles.right_dock, if suppressed || (actions.is_empty() && feed_lines.is_empty()) { Display::None } else { Display::Flex });
    set_disp(&mut nodes, handles.prompts_card, if actions.is_empty() { Display::None } else { Display::Flex });
    for (idx, &(row_e, key_e, hint_e)) in handles.actions.iter().enumerate() {
        match actions.get(idx) {
            Some((k, h)) => {
                set_disp(&mut nodes, row_e, Display::Flex);
                set_text(&mut texts, key_e, k);
                set_text(&mut texts, hint_e, &crate::ui::format_species_parens(&title_case(h)));
            }
            None => set_disp(&mut nodes, row_e, Display::None),
        }
    }
    set_disp(&mut nodes, handles.feed_card, if feed_lines.is_empty() { Display::None } else { Display::Flex });
    if !feed_lines.is_empty() {
        let formatted: Vec<String> = feed_lines.iter().map(|l| format_feed_line(l)).collect();
        set_text(&mut texts, handles.feed_text, &formatted.join("\n"));
    }
}

/// active kingdoms ordered by standing (single source of truth for sidebar rendering and clicking)
pub fn ordered_kingdoms(s: &sim::Sim) -> Vec<usize> {
    let mut order: Vec<usize> = (0..s.kingdoms.len()).filter(|&k| s.layer.kingdoms[k].members > 0).collect();
    order.sort_by_key(|&k| sim::kingdom::rank_of(s, k));
    order
}

#[derive(bevy::ecs::system::SystemParam)]
pub struct KingdomCtx<'w, 's> {
    defs: Res<'w, Defs>,
    settings: Res<'w, Settings>,
    help: Option<Res<'w, Help>>,
    plan: Option<Res<'w, Plan>>,
    play: Res<'w, Play>,
    view: Res<'w, crate::camera::controls::View>,
    explored: Res<'w, super::explore::Explored>,
    scroll: Res<'w, AccumulatedMouseScroll>,
    handles: Res<'w, OverlayHandles>,
    windows: Query<'w, 's, &'static Window>,
    viewport: Option<Res<'w, ViewportSize>>,
    panel_geo: Query<'w, 's, (&'static ComputedNode, &'static UiGlobalTransform)>,
}

/// big-map kingdom overview & live chronicle sidebar, color-coded to match the map and scrollable
#[allow(clippy::too_many_arguments)]
pub fn kingdom_panel(
    ctx: KingdomCtx,
    mut scroll_pos: Query<&mut ScrollPosition>,
    mut nodes: Query<&mut Node>,
    mut texts: Query<&mut Text>,
    mut text_colors: Query<&mut TextColor>,
    mut bgs: Query<&mut BackgroundColor>,
    mut borders: Query<&mut BorderColor>,
    mut last: Local<Option<(u64, bool, bool, u32, u32)>>,
) {
    let defs = &ctx.defs;
    let settings = &ctx.settings;
    let help = ctx.help.as_deref();
    let plan = ctx.plan.as_deref();
    let play = &ctx.play;
    let explored = &ctx.explored;
    let scroll = &ctx.scroll;
    let handles = &ctx.handles;
    let s = &play.rec.sim;
    let show = plan.is_some_and(|p| p.big) && !crate::ui::modal_open(settings, help) && !play.blocking_overlay() && !s.kingdoms.is_empty();
    let win = ctx.windows.iter().next();
    let (win_w, win_h) = win
        .map(|w| (w.width() as f64, w.height() as f64))
        .or_else(|| ctx.viewport.as_deref().map(|v| (v.0.x as f64, v.0.y as f64)))
        .unwrap_or((1280.0, 800.0));
    let cursor = win.and_then(|w| w.physical_cursor_position());
    let my_k = s.player.and_then(|i| s.agents[i].kingdom);
    let observer = s.player.is_none_or(|i| s.agents[i].body.t.person);
    let seat_known = |k: usize| observer || my_k == Some(k) || s.kingdom_seat(k).is_some_and(|seat| explored.is_seen(seat));
    let mut order_cache: Option<Vec<usize>> = None;
    if show {
        if scroll.delta.y != 0.0 {
            if let (Ok((pn, pat)), Ok(mut sp)) = (ctx.panel_geo.get(handles.kingdom_panel), scroll_pos.get_mut(handles.kingdom_panel)) {
                scroll_node(cursor, scroll, pn, pat, &mut sp);
            }
        }
        let order = order_cache.insert(ordered_kingdoms(s));
        // keep hover highlights on kingdom cards responsive every frame while the big map is open
        for (idx, slot) in handles.kingdom_slots.iter().enumerate() {
            let Some(&k) = order.get(idx) else { continue };
            let is_mine = my_k == Some(k);
            let known = seat_known(k);
            let hovered = known && ctx.panel_geo.get(slot.card).is_ok_and(|(cn, at)| cn.size.y > 0.0 && node_hovered(cursor, cn, at));
            let (bg, rim) = if hovered {
                (COL_ROW_HOVER, COL_ACCENT)
            } else if is_mine {
                (Color::srgba_u8(28, 46, 66, 205), Color::srgba_u8(116, 184, 248, 120))
            } else if !known {
                (Color::srgba_u8(16, 21, 30, 165), Color::srgba_u8(70, 82, 100, 55))
            } else {
                (Color::srgba_u8(22, 29, 42, 190), Color::srgba_u8(90, 108, 134, 70))
            };
            set_bg(&mut bgs, slot.card, bg);
            set_bc(&mut borders, slot.card, rim);
        }
    }
    let flying = ctx.view.mode == crate::camera::Mode::Fly;
    let key = (s.clock.tick, show, flying, win_w as u32, win_h as u32);
    if *last == Some(key) {
        return;
    }
    *last = Some(key);
    let disp = if show { Display::Flex } else { Display::None };
    let sw = Val::Px(sidebar_width(win_w, settings.ui_scale) as f32);
    let max_h = Val::Px(((win_h / settings.ui_scale.max(0.25)) - 2.0 * defs.ui.margin).max(120.0) as f32);
    if let Ok(mut n) = nodes.get_mut(handles.kingdom_panel) {
        if n.display != disp || n.width != sw || n.max_height != max_h {
            (n.display, n.width, n.max_height) = (disp, sw, max_h);
        }
    }
    if !show {
        return;
    }
    set_text(
        &mut texts,
        handles.kingdom_sub,
        match (observer, flying) {
            (true, true) => "Click a kingdom to fly to its seat",
            (true, false) => "Click a kingdom to walk to its seat",
            (false, true) => "Click a discovered kingdom to fly to its seat",
            (false, false) => "Click a discovered kingdom to walk to its seat",
        },
    );
    // player standing, active quest, and active campaigns summary banner
    if !observer {
        if let Some(p) = s.player {
            let pa = &s.agents[p];
            let mut blines = Vec::new();
            match pa.kingdom {
                Some(k) => {
                    let kname = title_case(sim::kingdom::name_of(&s.layer, k));
                    let c = sim::kingdom::cred_of(s, k);
                    blines.push(format!("{} of {kname}  ·  Cred {c}", pa.rank.label()));
                }
                None => {
                    blines.push("Independent  ·  Earn cred via stashes, favors, or campaigns".into());
                }
            }
            if let Some(q) = &s.active_quest {
                blines.push(format!("Favor: {}", q.description));
            }
            if let Some(c) = sim::kingdom::active_for_agent(s, pa.id) {
                let an = title_case(sim::kingdom::name_of(&s.layer, c.attacker));
                let tn = title_case(sim::kingdom::name_of(&s.layer, c.target_kingdom));
                blines.push(format!("Active {}: {an} vs {tn}", c.kind.label()));
            }
            set_disp(&mut nodes, handles.player_banner, Display::Flex);
            set_text(&mut texts, handles.player_banner_text, &blines.join("\n"));
        } else {
            set_disp(&mut nodes, handles.player_banner, Display::None);
        }
    } else {
        set_disp(&mut nodes, handles.player_banner, Display::None);
    }
    let norm_fg = text_color(&defs.ui);
    let order = order_cache.as_deref().unwrap_or(&[]);
    for (idx, slot) in handles.kingdom_slots.iter().enumerate() {
        match order.get(idx).copied() {
            Some(k) => {
                let kg = &s.layer.kingdoms[k];
                let st = &s.kingdoms[k];
                let active = s
                    .agents
                    .iter()
                    .enumerate()
                    .filter(|(i, x)| Some(*i) != s.player && x.kingdom == Some(k) && x.den.is_some() && x.present && !sim::kingdom::is_asleep(s, *i) && x.vitals.health > 0.0)
                    .count();
                let ruler = sim::kingdom::ruler_of(s, k)
                    .map_or_else(|| "Unled".into(), |r| format!("Led by {} ({})", r.name, title_case(&r.body.t.kind)));
                let is_mine = my_k == Some(k);
                let known = seat_known(k);
                // diplomacy pill: relative to player's kingdom, or highest active frontier posture
                let shown_dip = if let Some(mk) = my_k.filter(|&mk| mk != k) {
                    Some(sim::kingdom::diplomacy_of(s, mk, k))
                } else {
                    let max_dip = sim::kingdom::neighbors(s, k)
                        .into_iter()
                        .map(|nb| sim::kingdom::diplomacy_of(s, k, nb))
                        .max_by_key(|d| *d as u8);
                    max_dip.filter(|&d| d != sim::kingdom::Diplomacy::Peace)
                };
                set_disp(&mut nodes, slot.card, Display::Flex);
                set_bg(&mut bgs, slot.swatch, kingdom_color(k));
                set_text(&mut texts, slot.name, &title_case(&kg.name));
                set_tc(&mut text_colors, slot.name, if known { norm_fg } else { COL_MUTED });
                set_disp(&mut nodes, slot.you_pill, if is_mine { Display::Flex } else { Display::None });
                set_disp(&mut nodes, slot.unexplored_pill, if !known { Display::Flex } else { Display::None });
                if known {
                    if let Some(dip) = shown_dip {
                        let (lbl, bg, fg) = match dip {
                            sim::kingdom::Diplomacy::Peace => ("PEACE", Color::srgba_u8(28, 76, 52, 210), COL_OK),
                            sim::kingdom::Diplomacy::Tense => ("TENSE", Color::srgba_u8(96, 66, 20, 220), COL_WARN),
                            sim::kingdom::Diplomacy::War => ("WAR", Color::srgba_u8(126, 30, 30, 225), COL_DANGER),
                        };
                        set_disp(&mut nodes, slot.dip_pill, Display::Flex);
                        set_bg(&mut bgs, slot.dip_pill, bg);
                        set_text(&mut texts, slot.dip_text, lbl);
                        set_tc(&mut text_colors, slot.dip_text, fg);
                    } else {
                        set_disp(&mut nodes, slot.dip_pill, Display::None);
                    }
                    let mut stat_lines = vec![
                        ruler,
                        format!("{active}/{} active  ·  Larder {}", kg.members, st.stash),
                    ];
                    if !observer && !is_mine {
                        let cred = sim::kingdom::cred_of(s, k);
                        if sim::kingdom::is_exiled(s, k) {
                            stat_lines.push("Exiled".into());
                        } else if cred != 0 {
                            stat_lines.push(format!("Cred {cred}/{}", sim::kingdom::def().join_cred));
                        }
                    }
                    if let Some(c) = s.campaigns.iter().find(|c| c.attacker == k) {
                        let tn = title_case(sim::kingdom::name_of(&s.layer, c.target_kingdom));
                        stat_lines.push(format!("{} vs {tn} ({})", c.kind.label(), c.members.len()));
                    }
                    set_text(&mut texts, slot.stats, &stat_lines.join("\n"));
                    let acts = card_actions(s, k);
                    set_disp(&mut nodes, slot.actions_row, if acts.is_empty() { Display::None } else { Display::Flex });
                    for (bidx, &(btn_e, lbl_e)) in slot.action_btns.iter().enumerate() {
                        match acts.get(bidx) {
                            Some((lbl, _, col)) => {
                                set_disp(&mut nodes, btn_e, Display::Flex);
                                set_text(&mut texts, lbl_e, lbl);
                                set_tc(&mut text_colors, lbl_e, *col);
                                set_bc(&mut borders, btn_e, *col);
                            }
                            None => set_disp(&mut nodes, btn_e, Display::None),
                        }
                    }
                } else {
                    set_disp(&mut nodes, slot.dip_pill, Display::None);
                    set_disp(&mut nodes, slot.actions_row, Display::None);
                    set_text(&mut texts, slot.stats, "Scout its borders to discover\nits seat, leader, and larder");
                }
            }
            None => set_disp(&mut nodes, slot.card, Display::None),
        }
    }
    set_disp(&mut nodes, handles.chronicle_block, if s.chronicle.is_empty() { Display::None } else { Display::Flex });
    if !s.chronicle.is_empty() {
        let start = s.chronicle.len().saturating_sub(6);
        let lines: Vec<String> = s.chronicle[start..].iter().rev().map(|e| format!("• {} {}", e.local, e.text)).collect();
        set_text(&mut texts, handles.chronicle_text, &lines.join("\n"));
    }
}

#[derive(Default)]
pub struct CueCache {
    key: Option<(u64, u32, Option<usize>)>,
    rings: Vec<(Vec3, f32, Color)>,
    lines: Vec<(Vec3, Vec3, Color)>,
}

/// rings in the world: what the tracked body (player or followed animal) can use within reach,
/// food lying dropped, smelled food, seats, active campaign beacons, paw tracks, and readying reactions.
/// Recomputed only when the sim tick or focus changes and replayed cheaply between ticks.
pub fn cues(play: Res<Play>, defs: Res<Defs>, mut gizmos: Gizmos, mut cache: Local<CueCache>) {
    let d = &defs.play;
    let s = &play.rec.sim;
    let Some(me) = play
        .follow
        .and_then(|f| s.agents.iter().find(|a| a.id == f && a.present))
        .or_else(|| s.player.map(|i| &s.agents[i]))
    else {
        return;
    };
    let key = (s.clock.tick, me.id, me.body.indoor);
    if cache.key != Some(key) {
        let cache = &mut *cache;
        cache.key = Some(key);
        cache.rings.clear();
        cache.lines.clear();
        let rings = &mut cache.rings;
        let lines = &mut cache.lines;
        let ground = |p: [f64; 2]| s.map.terrain.as_ref().map_or(0.0, |t| t.at(p));
        let mut push_ring = |p: [f64; 2], z: f64, r: f64, c: [u8; 3]| {
            rings.push((to_bevy([p[0], p[1], z + d.cue_lift]), r as f32, Color::srgb_u8(c[0], c[1], c[2])));
        };
        let reach2 = d.cue_reach * d.cue_reach;
        let smell2 = me.body.t.smell * me.body.t.smell;
        let track_reach = me.body.t.smell.max(d.track_reach);
        let track_reach2 = track_reach * track_reach;
        let seat_reach2 = d.seat_reach * d.seat_reach;
        let mut smelled_food: Vec<(f64, [f64; 2], f64)> = vec![];
        for &ti in s.food_things() {
            let t = &s.things[ti];
            if (t.food == 0 && !t.tipped) || t.indoor != me.body.indoor {
                continue;
            }
            let dx = t.p[0] - me.body.p[0];
            let dy = t.p[1] - me.body.p[1];
            let d2 = dx * dx + dy * dy;
            if t.tipped && t.food > 0 {
                push_ring(t.p, t.z.max(ground(t.p)), d.cue_ring, d.cue_dropped);
            } else if d2 <= reach2 {
                push_ring(t.p, t.z.max(ground(t.p)), d.cue_ring, d.cue_use);
            } else if t.food > 0 && smell2 > 0.0 && d2 <= smell2 {
                let td = s.thing_def(ti);
                if !td.food.is_empty()
                    && me.body.t.diet.iter().any(|x| x == &td.food)
                    && sim::senses::Senses::smells(&me.body.t, me.body.p, t.p, t.lid > 0 && !t.tipped)
                {
                    smelled_food.push((d2, t.p, t.z.max(ground(t.p))));
                }
            }
        }
        if smelled_food.len() > d.scent_food_max {
            smelled_food.select_nth_unstable_by(d.scent_food_max, |a, b| a.0.total_cmp(&b.0));
            smelled_food.truncate(d.scent_food_max);
        }
        for (_, p, z) in smelled_food {
            push_ring(p, z, d.cue_ring * 0.85, d.cue_scent_food);
        }
        for dr in &s.drops {
            push_ring(dr.p, dr.z.max(ground(dr.p)), d.cue_ring, d.cue_dropped);
        }
        let now = s.now();
        for k in 0..s.kingdoms.len() {
            let Some(seat) = s.kingdom_seat(k) else { continue };
            let dx = seat[0] - me.body.p[0];
            let dy = seat[1] - me.body.p[1];
            if dx * dx + dy * dy > seat_reach2 {
                continue;
            }
            let is_mine = me.kingdom == Some(k);
            if !is_mine && s.kingdoms[k].stash == 0 && me.kingdom.is_some() {
                continue;
            }
            let colour = if is_mine { d.cue_seat_ally } else { d.cue_seat_rival };
            push_ring(seat, ground(seat), d.seat_ring, colour);
        }
        // campaign objective beacon when tracking a member of an active campaign
        if let Some(c) = sim::kingdom::active_for_agent(s, me.id) {
            let col = match c.kind {
                sim::kingdom::CampaignKind::Skirmish => d.cue_campaign_skirmish,
                sim::kingdom::CampaignKind::Raid => d.cue_campaign_raid,
                sim::kingdom::CampaignKind::Defence => d.cue_campaign_defence,
            };
            push_ring(c.objective, ground(c.objective), d.seat_ring * 1.2, col);
        }
        for tr in &s.tracks {
            let dx = tr.p[0] - me.body.p[0];
            let dy = tr.p[1] - me.body.p[1];
            if dx * dx + dy * dy > track_reach2 {
                continue;
            }
            let strength = tr.strength(now);
            if strength <= 0.05 {
                continue;
            }
            let z = ground(tr.p) + d.cue_lift * 0.7;
            let len = 0.22 * strength;
            let (fx, fy) = (tr.yaw.cos() * len, tr.yaw.sin() * len);
            let a = to_bevy([tr.p[0] - fx, tr.p[1] - fy, z]);
            let b = to_bevy([tr.p[0] + fx, tr.p[1] + fy, z]);
            let col = if me.kingdom.is_some() && me.kingdom == tr.kingdom { d.cue_track_ally } else { d.cue_track_rival };
            lines.push((a, b, Color::srgba_u8(col[0], col[1], col[2], (strength * 180.0) as u8)));
        }
        for o in s.agents.iter().filter(|o| o.present && !o.sheltered && o.id != me.id) {
            if let Some(r) = o.mind.react.as_ref().filter(|r| r.at == me.id) {
                let colour = if d.strike_does.contains(&r.does) {
                    Some(d.cue_strike)
                } else if r.does == "warn" {
                    Some(d.cue_dropped)
                } else if r.does == "greet" {
                    Some(d.cue_track_ally)
                } else {
                    None
                };
                if let Some(c) = colour {
                    push_ring(o.body.p, o.body.z, o.body.t.radius + d.cue_ring, c);
                }
            }
        }
    }
    let flat = Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2);
    for &(pos, r, col) in &cache.rings {
        gizmos.circle(Isometry3d::new(pos, flat), r, col);
    }
    for &(a, b, col) in &cache.lines {
        gizmos.line(a, b, col);
    }
}
