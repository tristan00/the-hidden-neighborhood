//! The reach overlay and roster ledger (GAM312), on the reach key: where the player's body can get
//! from where it stands, by the game's own rules (game/route/reach.rs: the walk grid's parts joined
//! by the route links the body can use), each route node marked reached or not by what it stands
//! on (ground, roof, fence top, tree); and a structured reachability ledger of the game's bodies.
//! Built when the key is first pressed.

use super::Play;
use crate::camera::to_bevy;
use crate::defs::Defs;
use crate::ui::settings::{node_hovered, Settings};
use crate::ui::{
    card_border, panel_bg, scroll_node, set_bc, set_bg, set_disp, set_tc, set_text,
    spawn_close_btn, text_color, title_case, HudBlock, ViewportSize, COL_ACCENT, COL_DIVIDER,
    COL_MUTED, COL_ROW_SELECTED, RADIUS_CARD,
};
use anyhow::Result;
use bevy::ecs::system::SystemParam;
use bevy::input::mouse::AccumulatedMouseScroll;
use bevy::prelude::*;
use bevy::ui::UiGlobalTransform;
use game::grid::pass::Walker;
use game::grid::Grid;
use game::route::reach::Reach;
use map::game::GameLayer;
use map::schema::Map;
use std::collections::{BTreeMap, BTreeSet};

const MAX_REACH_ROWS: usize = 16;

#[derive(Clone, Debug)]
pub struct ReachEntry {
    pub name: String,
    pub is_player: bool,
    pub is_local: bool,
    pub stats: String,
    pub detail: String,
}

#[derive(Resource, Default)]
pub struct Overlay {
    pub on: bool,
    /// per route node: reached by the player's body
    pub nodes: Vec<(Vec3, String, bool)>,
    pub entries: Vec<ReachEntry>,
}

/// clickable header close (`×`) button on the Reachability overlay
#[derive(Component)]
pub struct ReachClose;

#[derive(Resource)]
pub struct LedgerHandles {
    root: Entity,
    list: Entity,
    close_hint: Entity,
    scroll_hint: Entity,
    rows: [(Entity, Entity, Entity, Entity); MAX_REACH_ROWS],
}

/// one body's reach from a point: the route nodes it reaches, the ground cells, the roofs
pub struct Reached {
    pub nodes: Vec<bool>,
    pub cells: usize,
    pub roofs: usize,
}

pub fn reached(map: &Map, layer: &GameLayer, g: &Grid, private: &[bool], b: &game::body::Body, from: [f64; 2], snap: f64) -> Reached {
    let route = &layer.route;
    let w = Walker::new(g, b, map, private);
    let mut r = Reach::new(&w, route, snap);
    let Some(start) = game::path::nearest(&w, from, snap).and_then(|k| r.of_cell(k)) else {
        return Reached { nodes: vec![false; route.nodes.len()], cells: 0, roofs: 0 };
    };
    let nodes: Vec<bool> = (0..route.nodes.len()).map(|n| r.of_node(n) == start).collect();
    let cells = (0..g.f.len()).filter(|k| r.of_cell(*k) == Some(start)).count();
    let roofs: BTreeSet<&str> = route.nodes.iter().zip(&nodes).filter(|(n, on)| **on && n.kind == "roof").map(|(n, _)| n.from.as_str()).collect();
    Reached { nodes, cells, roofs: roofs.len() }
}

fn format_area(m2: f64) -> String {
    if m2 >= 10_000.0 {
        format!("{:.1}k m²", m2 / 1000.0)
    } else {
        format!("{m2:.0} m²")
    }
}

fn build(play: &Play, kind: &str) -> Result<Overlay> {
    let s = &play.rec.sim;
    let (map, layer) = (&s.map, &s.layer);
    let from = s.player.map(|i| s.agents[i].body.p).unwrap_or_default();
    let g = Grid::build(map)?;
    let private = game::access::private_lots(map)?;
    let snap = game::path::pd()?.snap;
    let bodies = game::body::all()?;
    let cell_m2 = g.f.cell * g.f.cell;
    let local: BTreeSet<String> = layer.species.iter().filter(|sp| sp.present).map(|sp| sp.species.clone()).collect();
    let mut entries = vec![];
    let mut mine = None;
    for (name, b) in &bodies {
        let r = reached(map, layer, &g, &private, b, from, snap);
        let is_player = name == kind || sim::mind::traits::kind_for(name).as_deref() == Some(kind);
        let is_local = is_player || name == sim::mind::traits::PERSON || local.contains(name);
        let climbs = if b.climbs.is_empty() { "none".into() } else { b.climbs.join(", ") };
        let label = if is_player {
            format!("{} (you)", title_case(name))
        } else if !is_local {
            format!("{} · other region", title_case(name))
        } else {
            title_case(name)
        };
        entries.push(ReachEntry {
            name: label,
            is_player,
            is_local,
            stats: format!("{} · {} roofs", format_area(r.cells as f64 * cell_m2), r.roofs),
            detail: format!("squeeze {:.2} m · hop {:.2} m · jump {:.1} m · drop {:.1} m · climbs {climbs}", b.width, b.hop, b.jump, b.drop),
        });
        if is_player {
            mine = Some(r);
        }
    }
    // sort player first, then local species present on this map, then other global species
    entries.sort_by(|a, b| (!a.is_player, !a.is_local, &a.name).cmp(&(!b.is_player, !b.is_local, &b.name)));
    let mine = mine.ok_or_else(|| anyhow::anyhow!("no body {kind} in defs/game"))?;
    let nodes = layer.route.nodes.iter().zip(mine.nodes).map(|(n, on)| (to_bevy([n.p[0], n.p[1], n.z]), n.kind.clone(), on)).collect();
    Ok(Overlay { on: true, nodes, entries })
}

pub fn spawn(mut commands: Commands, defs: Res<Defs>, fonts: Res<crate::ui::UiFonts>) {
    let d = &defs.ui;
    let m = Val::Px(d.margin as f32);
    let b = UiRect::all(Val::Px(d.border_px as f32));
    let fs = d.font_size as f32;
    let mut close_hint = Entity::PLACEHOLDER;
    let mut list = Entity::PLACEHOLDER;
    let mut scroll_hint = Entity::PLACEHOLDER;
    let mut rows = [(Entity::PLACEHOLDER, Entity::PLACEHOLDER, Entity::PLACEHOLDER, Entity::PLACEHOLDER); MAX_REACH_ROWS];
    let legend_keys = [("ground", "Ground"), ("indoor", "Indoor"), ("roof", "Roof"), ("fence_top", "Fence"), ("tree", "Tree"), ("drain", "Drain")];

    let root = commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: m,
                bottom: m,
                width: Val::Px(436.0),
                max_height: Val::Px(480.0),
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(6.0),
                padding: UiRect::axes(Val::Px(14.0), Val::Px(12.0)),
                border: b,
                border_radius: BorderRadius::all(Val::Px(RADIUS_CARD)),
                display: Display::None,
                ..default()
            },
            card_border(d),
            panel_bg(d),
            GlobalZIndex(crate::ui::Z_HUD),
            HudBlock,
        ))
        .with_children(|card| {
            card.spawn((
                Node {
                    flex_direction: FlexDirection::Row,
                    justify_content: JustifyContent::SpaceBetween,
                    align_items: AlignItems::Center,
                    padding: UiRect::bottom(Val::Px(6.0)),
                    border: UiRect::bottom(Val::Px(1.0)),
                    ..default()
                },
                BorderColor::all(COL_DIVIDER),
            ))
            .with_children(|hdr| {
                hdr.spawn((Text::new("Reachability"), fonts.font_bold(fs + 1.5), TextColor(COL_ACCENT)));
                hdr.spawn(Node { flex_direction: FlexDirection::Row, align_items: AlignItems::Center, column_gap: Val::Px(8.0), ..default() })
                    .with_children(|rhs| {
                        close_hint = rhs.spawn((Text::new(""), fonts.font_regular((fs - 2.0).max(11.0)), TextColor(COL_MUTED))).id();
                        spawn_close_btn(rhs, &fonts, fs, ReachClose);
                    });
            });
            // 3D route plate colour legend
            card.spawn(Node {
                flex_direction: FlexDirection::Row,
                flex_wrap: FlexWrap::Wrap,
                column_gap: Val::Px(10.0),
                row_gap: Val::Px(3.0),
                margin: UiRect::bottom(Val::Px(2.0)),
                ..default()
            })
            .with_children(|leg| {
                for (key, lbl) in legend_keys {
                    let c = defs.play.reach_colours.get(key).copied().unwrap_or([0.8; 3]);
                    leg.spawn(Node { flex_direction: FlexDirection::Row, align_items: AlignItems::Center, column_gap: Val::Px(4.0), ..default() })
                        .with_children(|item| {
                            item.spawn((
                                Node { width: Val::Px(7.0), height: Val::Px(7.0), border_radius: BorderRadius::MAX, ..default() },
                                BackgroundColor(Color::srgb(c[0], c[1], c[2])),
                            ));
                            item.spawn((Text::new(lbl), fonts.font_regular((fs - 2.5).max(10.5)), TextColor(COL_MUTED)));
                        });
                }
            });
            list = card
                .spawn((
                    Node {
                        flex_direction: FlexDirection::Column,
                        row_gap: Val::Px(5.0),
                        flex_shrink: 1.0,
                        min_height: Val::Px(0.0),
                        overflow: Overflow::scroll_y(),
                        ..default()
                    },
                    ScrollPosition::default(),
                ))
                .with_children(|scroller| {
                    for slot in &mut rows {
                        let mut name_e = Entity::PLACEHOLDER;
                        let mut stats_e = Entity::PLACEHOLDER;
                        let mut detail_e = Entity::PLACEHOLDER;
                        let row_e = scroller
                            .spawn((
                                Node {
                                    flex_direction: FlexDirection::Column,
                                    row_gap: Val::Px(2.0),
                                    padding: UiRect::axes(Val::Px(8.0), Val::Px(5.0)),
                                    border: UiRect::left(Val::Px(3.0)),
                                    border_radius: BorderRadius::all(Val::Px(5.0)),
                                    display: Display::None,
                                    ..default()
                                },
                                BackgroundColor(Color::srgba_u8(24, 32, 44, 150)),
                                BorderColor::all(Color::NONE),
                            ))
                            .with_children(|r| {
                                r.spawn(Node {
                                    flex_direction: FlexDirection::Row,
                                    justify_content: JustifyContent::SpaceBetween,
                                    align_items: AlignItems::Center,
                                    ..default()
                                })
                                .with_children(|top| {
                                    name_e = top.spawn((Text::new(""), fonts.font_bold((fs - 1.5).max(11.5)), TextColor(text_color(d)))).id();
                                    stats_e = top.spawn((Text::new(""), fonts.font_bold((fs - 2.0).max(11.0)), TextColor(COL_ACCENT))).id();
                                });
                                detail_e = r.spawn((Text::new(""), fonts.font_regular((fs - 2.5).max(10.5)), TextColor(COL_MUTED))).id();
                            })
                            .id();
                        *slot = (row_e, name_e, stats_e, detail_e);
                    }
                })
                .id();
            scroll_hint = card
                .spawn((
                    Text::new("↓ Scroll or PgDn for more"),
                    fonts.font_regular((fs - 2.5).max(10.5)),
                    TextColor(COL_MUTED),
                    Node {
                        align_self: AlignSelf::Center,
                        padding: UiRect::top(Val::Px(2.0)),
                        display: Display::None,
                        ..default()
                    },
                ))
                .id();
        })
        .id();
    commands.insert_resource(LedgerHandles { root, list, close_hint, scroll_hint, rows });
}

#[derive(SystemParam)]
pub struct ReachCtx<'w, 's> {
    input: Res<'w, ButtonInput<KeyCode>>,
    buttons: Res<'w, ButtonInput<MouseButton>>,
    scroll: Res<'w, AccumulatedMouseScroll>,
    settings: Res<'w, Settings>,
    help: Option<Res<'w, crate::ui::hud::Help>>,
    hud_visible: Option<Res<'w, crate::ui::hud::HudVisible>>,
    plan: Option<Res<'w, crate::ui::minimap::Plan>>,
    defs: Res<'w, Defs>,
    play: Res<'w, Play>,
    handles: Res<'w, LedgerHandles>,
    windows: Query<'w, 's, &'static Window>,
    viewport: Option<Res<'w, ViewportSize>>,
    panel_geo: Query<'w, 's, (&'static ComputedNode, &'static UiGlobalTransform), Without<ReachClose>>,
    close_geo: Query<'w, 's, (&'static ComputedNode, &'static UiGlobalTransform), With<ReachClose>>,
    time: Res<'w, Time<Real>>,
}

#[allow(clippy::too_many_arguments)]
pub fn keys(
    ctx: ReachCtx,
    mut overlay: ResMut<Overlay>,
    mut scroll_pos: Query<&mut ScrollPosition>,
    mut nodes: Query<&mut Node>,
    mut texts: Query<&mut Text>,
    mut text_colors: Query<&mut TextColor>,
    mut bgs: Query<&mut BackgroundColor>,
    mut borders: Query<&mut BorderColor>,
    mut notice: ResMut<crate::ui::hud::Notice>,
    mut sound: MessageWriter<crate::audio::Play>,
) {
    let settings = &ctx.settings;
    let help = ctx.help.as_deref();
    let hud_visible = ctx.hud_visible.as_deref();
    let plan = ctx.plan.as_deref();
    let defs = &ctx.defs;
    let play = &ctx.play;
    let handles = &ctx.handles;
    let modal = crate::ui::modal_open(settings, help) || plan.is_some_and(|p| p.big) || play.blocking_overlay();
    if !modal && settings.keys.get("reach").is_some_and(|k| ctx.input.just_pressed(*k)) {
        if overlay.on {
            overlay.on = false;
            sound.write(crate::audio::Play::ui("ui_close"));
        } else {
            let kind = play.rec.sim.player.map(|i| play.rec.sim.agents[i].body.t.kind.clone()).unwrap_or_default();
            match build(play, &kind) {
                Ok(o) => {
                    *overlay = o;
                    sound.write(crate::audio::Play::ui("ui_open"));
                }
                Err(e) => {
                    sound.write(crate::audio::Play::ui("ui_deny"));
                    *notice = crate::ui::hud::Notice { text: format!("no reach: {e:#}"), until: ctx.time.elapsed_secs_f64() + defs.ui.notice_s };
                }
            }
        }
    }
    let cursor = ctx.windows.iter().next().and_then(|w| w.physical_cursor_position());
    if !modal
        && overlay.on
        && ctx.buttons.just_pressed(MouseButton::Left)
        && ctx.close_geo.iter().any(|(cn, at)| cn.size.y > 0.0 && node_hovered(cursor, cn, at))
    {
        overlay.on = false;
        sound.write(crate::audio::Play::ui("ui_close"));
    }
    let show = overlay.on && !crate::ui::hud_suppressed(hud_visible, settings, help, plan, Some(play));
    let win_h = ctx
        .windows
        .iter()
        .next()
        .map(|w| w.height() as f64)
        .or_else(|| ctx.viewport.as_deref().map(|v| v.0.y as f64))
        .unwrap_or(720.0);
    let max_h = Val::Px(((win_h / settings.ui_scale.max(0.25)) - 150.0).clamp(220.0, 480.0) as f32);
    if let Ok(mut n) = nodes.get_mut(handles.root) {
        let want = if show { Display::Flex } else { Display::None };
        if n.display != want || n.max_height != max_h {
            (n.display, n.max_height) = (want, max_h);
        }
    }
    if !show {
        return;
    }
    if let (Ok((pn, pat)), Ok(mut sp)) = (ctx.panel_geo.get(handles.list), scroll_pos.get_mut(handles.list)) {
        if ctx.scroll.delta.y != 0.0 {
            scroll_node(cursor, &ctx.scroll, pn, pat, &mut sp);
        }
        let max_y = (pn.content_size.y - pn.size.y).max(0.0) * pn.inverse_scale_factor();
        let key_dy = if ctx.input.just_pressed(KeyCode::PageDown) {
            160.0
        } else if ctx.input.just_pressed(KeyCode::PageUp) {
            -160.0
        } else if ctx.input.just_pressed(KeyCode::ArrowDown) {
            48.0
        } else if ctx.input.just_pressed(KeyCode::ArrowUp) {
            -48.0
        } else {
            0.0
        };
        if key_dy != 0.0 {
            sp.y = (sp.y + key_dy).clamp(0.0, max_y);
        }
        let more_below = max_y > 4.0 && sp.y + 4.0 < max_y;
        set_disp(&mut nodes, handles.scroll_hint, if more_below { Display::Flex } else { Display::None });
    }
    set_text(&mut texts, handles.close_hint, &format!("{} bodies · {} / Esc", overlay.entries.len(), settings.label("reach")));
    let norm = text_color(&defs.ui);
    for (idx, &(row_e, name_e, stats_e, detail_e)) in handles.rows.iter().enumerate() {
        match overlay.entries.get(idx) {
            Some(e) => {
                set_disp(&mut nodes, row_e, Display::Flex);
                set_bg(&mut bgs, row_e, if e.is_player { COL_ROW_SELECTED } else { Color::srgba_u8(24, 32, 44, 150) });
                set_bc(&mut borders, row_e, if e.is_player { COL_ACCENT } else { Color::NONE });
                set_text(&mut texts, name_e, &e.name);
                set_tc(&mut text_colors, name_e, if e.is_local { norm } else { COL_MUTED });
                set_text(&mut texts, stats_e, &e.stats);
                set_tc(&mut text_colors, stats_e, if e.is_player { norm } else if e.is_local { Color::srgb_u8(186, 204, 224) } else { COL_MUTED });
                set_text(&mut texts, detail_e, &e.detail);
                set_tc(&mut text_colors, detail_e, if e.is_player { Color::srgb_u8(216, 228, 244) } else { COL_MUTED });
            }
            None => set_disp(&mut nodes, row_e, Display::None),
        }
    }
}

/// a plate over each route node: reached or not, coloured by what it stands on
pub fn draw(overlay: Res<Overlay>, defs: Res<Defs>, mut gizmos: Gizmos) {
    if !overlay.on {
        return;
    }
    let d = &defs.play;
    let colours: BTreeMap<&str, [f32; 3]> = d.reach_colours.iter().map(|(k, v)| (k.as_str(), *v)).collect();
    for (p, kind, on) in &overlay.nodes {
        let c = colours.get(kind.as_str()).or(colours.get("other")).copied().unwrap_or([1.0; 3]);
        let k = if *on { 1.0 } else { d.reach_dim };
        let iso = Isometry3d::new(*p + Vec3::Y * d.reach_lift, Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2));
        gizmos.circle(iso, d.reach_plate, Color::srgb(c[0] * k, c[1] * k, c[2] * k));
        if !*on {
            gizmos.cross(iso, d.reach_plate, Color::srgb(c[0] * k, c[1] * k, c[2] * k));
        }
    }
}
