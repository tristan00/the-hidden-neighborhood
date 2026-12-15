//! The redesigned play HUD: a compact 2x2 vitals dock (health, stamina, fed, watered + cargo),
//! an acute-only perimeter hurt flash, structured pause/death modal, keycap action prompts cleanly
//! separated from wildlife impressions/feed, a non-overlapping big-map kingdoms sidebar, and 3D
//! world cues (reach rings, scent food, territory marks, seats, paw tracks).

use super::Play;
use crate::audio;
use crate::camera::to_bevy;
use crate::defs::Defs;
use crate::ui::hud::{Help, HudVisible};
use crate::ui::minimap::{sidebar_width, Plan};
use crate::ui::settings::Settings;
use crate::ui::{
    card_border, hud_suppressed, modal_bg, panel_bg, scrim_bg, text_color, UiFonts, ViewportSize,
    COL_ACCENT, COL_DANGER, COL_DIVIDER, COL_KEYCAP_BG, COL_KEYCAP_BORDER, COL_MUTED, COL_WARN,
    RADIUS_CARD, RADIUS_PILL,
};
use bevy::prelude::*;

const MAX_ACTION_PROMPTS: usize = 8;

/// direct entity handles for play HUD nodes spawned at startup
#[derive(Resource)]
pub struct OverlayHandles {
    vitals_root: Entity,
    bars: [Entity; 4],
    pcts: [Entity; 4],
    cargo: Entity,
    cargo_text: Entity,
    flash: Entity,
    screen: Entity,
    screen_title: Entity,
    screen_body: Entity,
    right_dock: Entity,
    prompts_card: Entity,
    actions: [(Entity, Entity, Entity); MAX_ACTION_PROMPTS],
    feed_card: Entity,
    feed_text: Entity,
    kingdom_panel: Entity,
    kingdom_body: Entity,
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
            ))
            .with_children(|card| {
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
    let mut screen_body = Entity::PLACEHOLDER;
    let screen = commands
        .spawn((Node { display: Display::None, ..whole() }, scrim_bg(), GlobalZIndex(crate::ui::Z_PLAY_MODAL)))
        .with_children(|scrim| {
            scrim
                .spawn((
                    Node {
                        width: Val::Px(420.0),
                        max_width: Val::Percent(90.0),
                        flex_direction: FlexDirection::Column,
                        row_gap: Val::Px(10.0),
                        padding: UiRect::axes(Val::Px(24.0), Val::Px(20.0)),
                        border: b,
                        border_radius: BorderRadius::all(Val::Px(10.0)),
                        ..default()
                    },
                    card_border(u),
                    modal_bg(u),
                ))
                .with_children(|card| {
                    card.spawn((
                        Node { padding: UiRect::bottom(Val::Px(8.0)), border: UiRect::bottom(Val::Px(1.0)), ..default() },
                        BorderColor::all(COL_DIVIDER),
                    ))
                    .with_children(|hdr| {
                        screen_title = hdr.spawn((Text::new(""), fonts.font_bold(fs + 10.0), TextColor(text_color(u)))).id();
                    });
                    screen_body = card.spawn((Text::new(""), fonts.font_regular(fs), TextColor(Color::srgb_u8(206, 216, 230)))).id();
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
                ))
                .with_children(|fc| {
                    feed_text = fc.spawn((Text::new(""), fonts.font_regular((fs - 1.5).max(11.5)), TextColor(Color::srgb_u8(216, 224, 236)))).id();
                })
                .id();
            prompts_card = dock
                .spawn((
                    Node {
                        flex_direction: FlexDirection::Column,
                        row_gap: Val::Px(5.0),
                        padding: UiRect::axes(Val::Px(12.0), Val::Px(9.0)),
                        border: b,
                        border_radius: BorderRadius::all(Val::Px(RADIUS_CARD)),
                        display: Display::None,
                        ..default()
                    },
                    card_border(u),
                    panel_bg(u),
                ))
                .with_children(|pc| {
                    for slot in &mut actions {
                        let mut k_e = Entity::PLACEHOLDER;
                        let mut h_e = Entity::PLACEHOLDER;
                        let r_e = pc
                            .spawn(Node {
                                flex_direction: FlexDirection::Row,
                                column_gap: Val::Px(8.0),
                                align_items: AlignItems::Center,
                                display: Display::None,
                                ..default()
                            })
                            .with_children(|row| {
                                row.spawn((
                                    Node {
                                        min_width: Val::Px(24.0),
                                        justify_content: JustifyContent::Center,
                                        padding: UiRect::axes(Val::Px(6.0), Val::Px(1.5)),
                                        border: UiRect::all(Val::Px(1.0)),
                                        border_radius: BorderRadius::all(Val::Px(RADIUS_PILL)),
                                        ..default()
                                    },
                                    BackgroundColor(COL_KEYCAP_BG),
                                    BorderColor::all(COL_KEYCAP_BORDER),
                                ))
                                .with_children(|cap| {
                                    k_e = cap.spawn((Text::new(""), fonts.font_bold((fs - 2.0).max(11.0)), TextColor(COL_ACCENT))).id();
                                });
                                h_e = row.spawn((Text::new(""), fonts.font_regular((fs - 0.5).max(12.0)), TextColor(text_color(u)))).id();
                            })
                            .id();
                        *slot = (r_e, k_e, h_e);
                    }
                })
                .id();
        })
        .id();

    // 4. Non-overlapping big-map kingdoms & chronicle sidebar
    let mut kingdom_body = Entity::PLACEHOLDER;
    let kingdom_panel = commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: m,
                top: m,
                width: Val::Px(300.0),
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(8.0),
                padding: UiRect::axes(Val::Px(16.0), Val::Px(14.0)),
                border: b,
                border_radius: BorderRadius::all(Val::Px(RADIUS_CARD)),
                overflow: Overflow::clip(),
                display: Display::None,
                ..default()
            },
            card_border(u),
            modal_bg(u),
            GlobalZIndex(crate::ui::Z_BIG_MAP + 1),
        ))
        .with_children(|kp| {
            kp.spawn((
                Node { padding: UiRect::bottom(Val::Px(6.0)), border: UiRect::bottom(Val::Px(1.0)), ..default() },
                BorderColor::all(COL_DIVIDER),
            ))
            .with_children(|hdr| {
                hdr.spawn((Text::new("Living Kingdoms"), fonts.font_bold(fs + 3.0), TextColor(COL_ACCENT)));
            });
            kingdom_body = kp.spawn((Text::new(""), fonts.font_regular((fs - 1.5).max(11.5)), TextColor(text_color(u)))).id();
        })
        .id();

    commands.insert_resource(OverlayHandles {
        vitals_root,
        bars,
        pcts,
        cargo,
        cargo_text,
        flash,
        screen,
        screen_title,
        screen_body,
        right_dock,
        prompts_card,
        actions,
        feed_card,
        feed_text,
        kingdom_panel,
        kingdom_body,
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
    mut play: ResMut<Play>,
    mut nodes: Query<&mut Node>,
    mut texts: Query<&mut Text>,
    mut text_colors: Query<&mut TextColor>,
    mut bgs: Query<&mut BackgroundColor>,
    mut borders: Query<&mut BorderColor>,
    mut sound: MessageWriter<audio::Play>,
) {
    let set_disp = |nodes: &mut Query<&mut Node>, e: Entity, d: Display| {
        if let Ok(mut n) = nodes.get_mut(e) {
            if n.display != d {
                n.display = d;
            }
        }
    };
    let set_text = |texts: &mut Query<&mut Text>, e: Entity, s: &str| {
        if let Ok(mut t) = texts.get_mut(e) {
            if t.0 != s {
                t.0 = s.to_string();
            }
        }
    };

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
    let flash_border = BorderColor::all(Color::srgba_u8(fc[0], fc[1], fc[2], (strength * (d.flash_alpha * 1.4).min(0.75) * u8::MAX as f64) as u8));
    if let Ok(mut bg) = bgs.get_mut(handles.flash) {
        if bg.0 != flash_bg {
            bg.0 = flash_bg;
        }
    }
    if let Ok(mut br) = borders.get_mut(handles.flash) {
        if *br != flash_border {
            *br = flash_border;
        }
    }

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
            if let Ok(mut bg) = bgs.get_mut(handles.bars[k]) {
                if bg.0 != want_col {
                    bg.0 = want_col;
                }
            }
        }
    }
    if !hud_changed {
        return;
    }
    play.last_hud = Some(hud_key);

    set_disp(&mut nodes, handles.vitals_root, if show_vitals { Display::Flex } else { Display::None });
    let norm_col = text_color(&defs.ui);
    for k in 0..4 {
        let share = v[k].1.clamp(0.0, 1.0);
        set_text(&mut texts, handles.pcts[k], &format!("{:.0}%", share * 100.0));
        let pct_col = if share < 0.15 { COL_DANGER } else if share < 0.25 { COL_WARN } else { norm_col };
        if let Ok(mut tc) = text_colors.get_mut(handles.pcts[k]) {
            if tc.0 != pct_col {
                tc.0 = pct_col;
            }
        }
    }
    set_disp(&mut nodes, handles.cargo, if shown_agent.cargo > 0 { Display::Flex } else { Display::None });
    if shown_agent.cargo > 0 {
        set_text(&mut texts, handles.cargo_text, &format!("Carrying {}", shown_agent.cargo));
    }

    // 3. Structured Pause / Death modal
    let dead = a.vitals.health <= 0.0;
    let screen_state: Option<(&str, Color, String)> = if modal {
        None
    } else if dead {
        Some((
            "YOU DIED",
            COL_DANGER,
            format!("{}   Load last save\n{}   Settings\n{}   Controls\nEsc   Quit", settings.label("load"), settings.label("settings"), settings.label("help")),
        ))
    } else if play.paused {
        Some((
            "PAUSED",
            COL_ACCENT,
            format!(
                "{} / Esc   Resume\n{}   Quick save\n{}   Load last save\n{}   Controls\n{}   Settings",
                settings.label("pause"),
                settings.label("save"),
                settings.label("load"),
                settings.label("help"),
                settings.label("settings"),
            ),
        ))
    } else {
        None
    };
    set_disp(&mut nodes, handles.screen, if screen_state.is_some() { Display::Flex } else { Display::None });
    if let Some((title, title_col, body)) = screen_state {
        set_text(&mut texts, handles.screen_title, title);
        if let Ok(mut tc) = text_colors.get_mut(handles.screen_title) {
            if tc.0 != title_col {
                tc.0 = title_col;
            }
        }
        set_text(&mut texts, handles.screen_body, &body);
    }

    // 4. Bottom-right dock: keycap action prompts cleanly separated from impressions & feed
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
    let a = &s.agents[i];
    let actions: Vec<(String, String)> = sim::act::actions(s, i)
        .into_iter()
        .take(MAX_ACTION_PROMPTS)
        .map(|(slot, _, hint)| (settings.label(slot), hint))
        .collect();
    let mut feed_lines: Vec<String> = Vec::new();
    // naturalistic nose/track impression for wild animal players
    if let Some(scent) = sim::kingdom::scent_impression(s, i) {
        feed_lines.push(scent);
    }
    // species-grounded unspoken body-language impressions (skip for detached observers, cap to 3 nearest)
    if !observer {
        let mut noticed: Vec<(f64, usize)> = s
            .agents
            .iter()
            .enumerate()
            .filter(|(_, o)| o.present && !o.sheltered && o.id != a.id && o.mind.aware.get(&a.id).is_some_and(|w| *w >= d.noticed))
            .map(|(j, o)| ((o.body.p[0] - a.body.p[0]).hypot(o.body.p[1] - a.body.p[1]), j))
            .collect();
        noticed.sort_by(|x, y| x.0.total_cmp(&y.0));
        for (_, j) in noticed.into_iter().take(3) {
            feed_lines.push(sim::kingdom::impression(s, j, i));
        }
    }
    if a.kingdom.is_none() && !s.chronicle.is_empty() {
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
                set_text(&mut texts, hint_e, h);
            }
            None => set_disp(&mut nodes, row_e, Display::None),
        }
    }
    set_disp(&mut nodes, handles.feed_card, if feed_lines.is_empty() { Display::None } else { Display::Flex });
    if !feed_lines.is_empty() {
        set_text(&mut texts, handles.feed_text, &feed_lines.join("\n"));
    }
}

/// big-map kingdom overview & live chronicle sidebar, sized cleanly beside the expanded map
#[allow(clippy::too_many_arguments)]
pub fn kingdom_panel(
    defs: Res<Defs>,
    settings: Res<Settings>,
    help: Option<Res<Help>>,
    plan: Option<Res<Plan>>,
    play: Res<Play>,
    handles: Res<OverlayHandles>,
    windows: Query<&Window>,
    viewport: Option<Res<ViewportSize>>,
    mut nodes: Query<&mut Node>,
    mut texts: Query<&mut Text>,
    mut last: Local<Option<(u64, bool, u32, u32)>>,
) {
    let s = &play.rec.sim;
    let show = plan.is_some_and(|p| p.big) && !crate::ui::modal_open(&settings, help.as_deref()) && !play.blocking_overlay() && !s.kingdoms.is_empty();
    let (win_w, win_h) = windows
        .iter()
        .next()
        .map(|w| (w.width() as f64, w.height() as f64))
        .or_else(|| viewport.map(|v| (v.0.x as f64, v.0.y as f64)))
        .unwrap_or((1280.0, 800.0));
    let key = (s.clock.tick, show, win_w as u32, win_h as u32);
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
    let my_k = s.player.and_then(|i| s.agents[i].kingdom);
    let mut rows: Vec<String> = Vec::new();
    let mut order: Vec<usize> = (0..s.kingdoms.len()).filter(|&k| s.layer.kingdoms[k].members > 0).collect();
    order.sort_by_key(|&k| sim::kingdom::rank_of(s, k));
    for k in order {
        let kg = &s.layer.kingdoms[k];
        let st = &s.kingdoms[k];
        let active = s
            .agents
            .iter()
            .enumerate()
            .filter(|(idx, x)| x.kingdom == Some(k) && x.den.is_some() && x.present && !sim::kingdom::is_asleep(s, *idx) && x.vitals.health > 0.0)
            .count();
        let ruler = sim::kingdom::ruler_of(s, k).map_or_else(|| "unled".into(), |r| format!("led by {} ({})", r.name, r.body.t.kind.replace('_', " ")));
        let marks = sim::kingdom::active_marks_of(s, k);
        let cont = sim::kingdom::seat_contested(s, k).map(|rk| format!(" · CONTESTED by {}", sim::kingdom::name_of(&s.layer, rk))).unwrap_or_default();
        let you = if my_k == Some(k) { " [you]" } else { "" };
        rows.push(format!("{}{you} · {ruler}\n   {active}/{} active · cache {} · {marks} marks{cont}", kg.name, kg.members, st.stash));
    }
    if !s.chronicle.is_empty() {
        rows.push("\nRECENT CHRONICLE".into());
        let start = s.chronicle.len().saturating_sub(6);
        for e in s.chronicle[start..].iter().rev() {
            rows.push(format!("• {} {}", e.local, e.text));
        }
    }
    let text = rows.join("\n");
    if let Ok(mut t) = texts.get_mut(handles.kingdom_body) {
        if t.0 != text {
            t.0 = text;
        }
    }
}

/// rings in the world: what the player can use within reach, food lying dropped, a body readying
/// to strike at the player
pub fn cues(play: Res<Play>, defs: Res<Defs>, mut gizmos: Gizmos) {
    let d = &defs.play;
    let s = &play.rec.sim;
    let Some(i) = s.player else { return };
    let me = &s.agents[i];
    let ground = |p: [f64; 2]| s.map.terrain.as_ref().map_or(0.0, |t| t.at(p));
    let flat = Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2);
    let ring = |g: &mut Gizmos, p: [f64; 2], z: f64, r: f64, c: [u8; 3]| {
        g.circle(Isometry3d::new(to_bevy([p[0], p[1], z + d.cue_lift]), flat), r as f32, Color::srgb_u8(c[0], c[1], c[2]));
    };
    let reach2 = d.cue_reach * d.cue_reach;
    let smell2 = me.body.t.smell * me.body.t.smell;
    let mark_reach = me.body.t.smell.max(d.mark_reach);
    let mark_reach2 = mark_reach * mark_reach;
    let seat_reach2 = d.seat_reach * d.seat_reach;
    let act_things = &sim::act::def().thing;
    let mut smelled_food: Vec<(f64, [f64; 2], f64)> = vec![];
    for t in &s.things {
        if (t.food == 0 && !t.tipped) || t.indoor != me.body.indoor {
            continue;
        }
        let dx = t.p[0] - me.body.p[0];
        let dy = t.p[1] - me.body.p[1];
        let d2 = dx * dx + dy * dy;
        if t.tipped && t.food > 0 {
            ring(&mut gizmos, t.p, t.z.max(ground(t.p)), d.cue_ring, d.cue_dropped);
        } else if d2 <= reach2 {
            ring(&mut gizmos, t.p, t.z.max(ground(t.p)), d.cue_ring, d.cue_use);
        } else if t.food > 0 && smell2 > 0.0 && d2 <= smell2 {
            if let Some(td) = act_things.get(&t.kind) {
                if !td.food.is_empty()
                    && me.body.t.diet.iter().any(|x| x == &td.food)
                    && sim::senses::Senses::smells(&me.body.t, me.body.p, t.p, t.lid > 0 && !t.tipped)
                {
                    smelled_food.push((d2, t.p, t.z.max(ground(t.p))));
                }
            }
        }
    }
    if smelled_food.len() > d.scent_food_max {
        smelled_food.select_nth_unstable_by(d.scent_food_max, |a, b| a.0.total_cmp(&b.0));
        smelled_food.truncate(d.scent_food_max);
    }
    for (_, p, z) in smelled_food {
        ring(&mut gizmos, p, z, d.cue_ring * 0.85, d.cue_scent_food);
    }
    for dr in &s.drops {
        if dr.buried {
            if me.body.t.smell > 0.0 && sim::senses::Senses::smells(&me.body.t, me.body.p, dr.p, dr.muffled_for(me.kingdom)) {
                ring(&mut gizmos, dr.p, dr.z.max(ground(dr.p)), d.cue_ring * 0.9, d.cue_buried);
            }
        } else {
            ring(&mut gizmos, dr.p, dr.z.max(ground(dr.p)), d.cue_ring, d.cue_dropped);
        }
    }
    let now = s.now();
    let mark_life = sim::kingdom::def().mark_hours * sim::clock::Clock::hour_secs();
    for m in &s.marks {
        let dx = m.p[0] - me.body.p[0];
        let dy = m.p[1] - me.body.p[1];
        if dx * dx + dy * dy > mark_reach2 {
            continue;
        }
        let strength = m.strength_with(now, mark_life);
        if strength <= 0.0 {
            continue;
        }
        let colour = if me.kingdom == Some(m.kingdom) { d.cue_mark_ally } else { d.cue_mark_rival };
        ring(&mut gizmos, m.p, ground(m.p), d.mark_ring * strength, colour);
    }
    for k in 0..s.kingdoms.len() {
        let Some(seat) = s.kingdom_seat(k) else { continue };
        let dx = seat[0] - me.body.p[0];
        let dy = seat[1] - me.body.p[1];
        if dx * dx + dy * dy > seat_reach2 {
            continue;
        }
        let is_mine = me.kingdom == Some(k);
        let contested = sim::kingdom::seat_contested(s, k).is_some();
        if !is_mine && !contested && s.kingdoms[k].stash == 0 {
            continue;
        }
        let colour = if contested {
            d.cue_seat_contested
        } else if is_mine {
            d.cue_seat_ally
        } else {
            d.cue_seat_rival
        };
        let z = ground(seat);
        ring(&mut gizmos, seat, z, d.seat_ring, colour);
        if contested {
            ring(&mut gizmos, seat, z, d.seat_ring * 1.35, colour);
        }
    }
    for tr in &s.tracks {
        let dx = tr.p[0] - me.body.p[0];
        let dy = tr.p[1] - me.body.p[1];
        if dx * dx + dy * dy > mark_reach2 {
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
        let col = if me.kingdom.is_some() && me.kingdom == tr.kingdom { d.cue_mark_ally } else { d.cue_buried };
        gizmos.line(a, b, Color::srgba_u8(col[0], col[1], col[2], (strength * 180.0) as u8));
    }
    for o in s.agents.iter().filter(|o| o.present && !o.sheltered && o.id != me.id) {
        if let Some(r) = o.mind.react.as_ref().filter(|r| r.at == me.id) {
            let colour = if d.strike_does.contains(&r.does) {
                Some(d.cue_strike)
            } else if r.does == "warn" {
                Some(d.cue_dropped)
            } else if r.does == "greet" {
                Some(d.cue_mark_ally)
            } else {
                None
            };
            if let Some(c) = colour {
                ring(&mut gizmos, o.body.p, o.body.z, o.body.t.radius + d.cue_ring, c);
            }
        }
    }
}
