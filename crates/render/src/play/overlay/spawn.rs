use super::*;
use crate::ui::{card_border, modal_bg, panel_bg, scrim_bg, spawn_keycap, HudBlock, COL_DIVIDER, RADIUS_CARD, RADIUS_PILL};

pub(super) fn suspicion_arc_image(size: u32) -> Image {
    let n = size.max(32);
    let nf = n as f32;
    let mut data = vec![0u8; (n * n * 4) as usize];
    for j in 0..n {
        let v = ((j as f32 + 0.5) / nf) * 2.0 - 1.0;
        for i in 0..n {
            let u = ((i as f32 + 0.5) / nf) * 2.0 - 1.0;
            let r = u.hypot(v);
            let ring = (1.0 - ((r - 0.72).abs() / 0.085)).clamp(0.0, 1.0);
            let ang = u.atan2(-v).abs();
            let arc = (1.0 - ((ang - 0.22).max(0.0) / 0.78)).clamp(0.0, 1.0);
            let a = (ring * ring * arc * 255.0).round().clamp(0.0, 255.0) as u8;
            let k = ((j * n + i) * 4) as usize;
            data[k..k + 4].copy_from_slice(&[255, 255, 255, a]);
        }
    }
    Image::new(
        bevy::render::render_resource::Extent3d { width: n, height: n, depth_or_array_layers: 1 },
        bevy::render::render_resource::TextureDimension::D2,
        data,
        bevy::render::render_resource::TextureFormat::Rgba8UnormSrgb,
        bevy::asset::RenderAssetUsages::default(),
    )
}

fn edge_glow_image(side: usize) -> Image {
    let n = 32u32;
    let nf = n as f32;
    let mut data = vec![0u8; (n * n * 4) as usize];
    for j in 0..n {
        let v = (j as f32 + 0.5) / nf;
        for i in 0..n {
            let u = (i as f32 + 0.5) / nf;
            let (across, along) = match side {
                0 => (1.0 - u, v),
                1 => (u, v),
                2 => (1.0 - v, u),
                _ => (v, u),
            };
            let fade = across * across;
            let taper = 1.0 - ((along - 0.5) * 2.0).powi(2) * 0.55;
            let a = (fade * taper * 255.0).round().clamp(0.0, 255.0) as u8;
            let k = ((j * n + i) * 4) as usize;
            data[k..k + 4].copy_from_slice(&[255, 255, 255, a]);
        }
    }
    Image::new(
        bevy::render::render_resource::Extent3d { width: n, height: n, depth_or_array_layers: 1 },
        bevy::render::render_resource::TextureDimension::D2,
        data,
        bevy::render::render_resource::TextureFormat::Rgba8UnormSrgb,
        bevy::asset::RenderAssetUsages::default(),
    )
}


pub fn spawn(mut commands: Commands, defs: Res<Defs>, fonts: Res<UiFonts>, mut images: ResMut<Assets<Image>>) {
    let (u, d) = (&defs.ui, &defs.play);
    let m = Val::Px(u.margin as f32);
    let b = UiRect::all(Val::Px(u.border_px as f32));
    let fs = u.font_size as f32;
    let colour = |c: [u8; 3]| Color::srgb_u8(c[0], c[1], c[2]);

    let mut subtitle_pill = Entity::PLACEHOLDER;
    let mut subtitle_text = Entity::PLACEHOLDER;
    let mut vital_icons_e = [Entity::PLACEHOLDER; 4];
    let mut trend_arrows = [Entity::PLACEHOLDER; 4];
    let mut bar_tracks = [Entity::PLACEHOLDER; 4];
    let mut bars = [Entity::PLACEHOLDER; 4];
    let mut bar_trails = [Entity::PLACEHOLDER; 4];
    let mut state_icons_row = Entity::PLACEHOLDER;
    let mut sneak_icon = Entity::PLACEHOLDER;
    let mut cargo = Entity::PLACEHOLDER;
    let mut cargo_icon = Entity::PLACEHOLDER;
    let mut cargo_text = Entity::PLACEHOLDER;
    let bar_w = d.bar_px[0].round() as f32;
    let bar_h = d.bar_px[1].round() as f32;
    let vital_icons = ["health", "stamina", "hunger", "thirst"];

    let subtitle_wrap = commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                bottom: m,
                left: Val::Px(0.0),
                right: Val::Px(0.0),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                display: Display::None,
                ..default()
            },
            GlobalZIndex(crate::ui::Z_HUD),
            Pickable::IGNORE,
            DespawnOnExit(crate::AppState::Playing),
        ))
        .with_children(|f| {
            subtitle_pill = f
                .spawn((
                    Node {
                        max_width: Val::Px(720.0),
                        padding: UiRect::axes(Val::Px(14.0), Val::Px(4.0)),
                        border_radius: BorderRadius::all(Val::Px(RADIUS_PILL)),
                        ..default()
                    },
                    BackgroundColor(Color::srgba_u8(8, 12, 18, 140)),
                    Pickable::IGNORE,
                ))
                .with_children(|p| {
                    subtitle_text = p
                        .spawn((
                            Text::new(""),
                            TextLayout::justify(Justify::Center),
                            fonts.font_regular((fs - 1.5).max(11.5)),
                            TextColor(text_color(u)),
                        ))
                        .id();
                })
                .id();
        })
        .id();

    let vitals_root = commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                bottom: m,
                left: m,
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::FlexStart,
                row_gap: Val::Px(4.0),
                ..default()
            },
            GlobalZIndex(crate::ui::Z_HUD),
            HudBlock,
            Pickable::IGNORE,
            DespawnOnExit(crate::AppState::Playing),
        ))
        .with_children(|root| {
            root.spawn(Node {
                flex_direction: FlexDirection::Row,
                align_items: AlignItems::FlexEnd,
                column_gap: Val::Px(12.0),
                ..default()
            })
            .with_children(|cluster| {
                cluster
                    .spawn(Node {
                        flex_direction: FlexDirection::Column,
                        align_items: AlignItems::FlexStart,
                        row_gap: Val::Px(d.bar_gap as f32),
                        ..default()
                    })
                    .with_children(|col| {
                        for i in 0..4 {
                            col.spawn(Node {
                                flex_direction: FlexDirection::Row,
                                align_items: AlignItems::Center,
                                column_gap: Val::Px(6.0),
                                ..default()
                            })
                            .with_children(|cell| {
                                vital_icons_e[i] = crate::ui::spawn_icon(cell, &fonts, vital_icons[i], 13.0, colour(d.bar_colours[i]))
                                    .unwrap_or(Entity::PLACEHOLDER);
                                trend_arrows[i] = cell
                                    .spawn((
                                        Text::new("↓"),
                                        fonts.font_bold(11.0),
                                        TextColor(COL_WARN),
                                        Node {
                                            margin: UiRect::left(Val::Px(-3.0)),
                                            display: Display::None,
                                            ..default()
                                        },
                                    ))
                                    .id();
                                bar_tracks[i] = cell
                                    .spawn((
                                        Node {
                                            width: Val::Px(bar_w),
                                            height: Val::Px(bar_h),
                                            border_radius: BorderRadius::MAX,
                                            overflow: Overflow::clip(),
                                            ..default()
                                        },
                                        BackgroundColor(Color::srgba_u8(d.bar_back[0], d.bar_back[1], d.bar_back[2], 148)),
                                    ))
                                    .with_children(|track| {
                                        bar_trails[i] = track
                                            .spawn((
                                                Node {
                                                    position_type: PositionType::Absolute,
                                                    left: Val::Px(0.0),
                                                    top: Val::Px(0.0),
                                                    width: Val::Px(bar_w),
                                                    height: Val::Percent(100.0),
                                                    border_radius: BorderRadius::MAX,
                                                    ..default()
                                                },
                                                BackgroundColor(Color::srgba_u8(245, 240, 232, 135)),
                                            ))
                                            .id();
                                        bars[i] = track
                                            .spawn((
                                                Node {
                                                    position_type: PositionType::Absolute,
                                                    left: Val::Px(0.0),
                                                    top: Val::Px(0.0),
                                                    width: Val::Px(bar_w),
                                                    height: Val::Percent(100.0),
                                                    border_radius: BorderRadius::MAX,
                                                    ..default()
                                                },
                                                BackgroundColor(colour(d.bar_colours[i])),
                                            ))
                                            .id();
                                    })
                                    .id();
                            });
                        }
                    });
                state_icons_row = cluster
                    .spawn(Node {
                        flex_direction: FlexDirection::Row,
                        align_items: AlignItems::Center,
                        column_gap: Val::Px(8.0),
                        display: Display::None,
                        ..default()
                    })
                    .with_children(|icons_row| {
                        sneak_icon = icons_row
                            .spawn((
                                ImageNode::new(fonts.icon("stealth").unwrap_or_default())
                                    .with_color(Color::srgba_u8(168, 212, 236, 224)),
                                Node {
                                    width: Val::Px(18.0),
                                    height: Val::Px(18.0),
                                    display: Display::None,
                                    ..default()
                                },
                            ))
                            .id();
                        cargo = icons_row
                            .spawn(Node {
                                flex_direction: FlexDirection::Row,
                                align_items: AlignItems::Center,
                                column_gap: Val::Px(3.0),
                                display: Display::None,
                                ..default()
                            })
                            .with_children(|cg| {
                                cargo_icon = cg
                                    .spawn((
                                        ImageNode::new(fonts.icon("food").unwrap_or_default()).with_color(colour(d.cargo_colour)),
                                        Node { width: Val::Px(16.0), height: Val::Px(16.0), ..default() },
                                    ))
                                    .id();
                                cargo_text = cg
                                    .spawn((
                                        Text::new(""),
                                        fonts.font_bold((fs - 2.5).max(10.5)),
                                        TextColor(colour(d.cargo_colour)),
                                    ))
                                    .id();
                            })
                            .id();
                    })
                    .id();
            });
        })
        .id();

    let arc_tex = images.add(suspicion_arc_image(144));
    let mut suspicion_arc = Entity::PLACEHOLDER;
    let mut suspicion_eye = Entity::PLACEHOLDER;
    let suspicion_wrap = commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                right: Val::Px(0.0),
                top: Val::Px(0.0),
                bottom: Val::Px(0.0),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                display: Display::None,
                ..default()
            },
            GlobalZIndex(crate::ui::Z_HUD),
            HudBlock,
            Pickable::IGNORE,
            DespawnOnExit(crate::AppState::Playing),
        ))
        .with_children(|wrap| {
            wrap.spawn(Node { width: Val::Px(156.0), height: Val::Px(156.0), ..default() })
                .with_children(|ring| {
                    suspicion_arc = ring
                        .spawn((
                            ImageNode::new(arc_tex).with_color(COL_WARN),
                            Node {
                                position_type: PositionType::Absolute,
                                left: Val::Px(0.0),
                                top: Val::Px(0.0),
                                width: Val::Px(156.0),
                                height: Val::Px(156.0),
                                ..default()
                            },
                            UiTransform::IDENTITY,
                        ))
                        .id();
                    suspicion_eye = ring
                        .spawn((
                            ImageNode::new(fonts.icon("stealth").unwrap_or_default()).with_color(COL_WARN),
                            Node {
                                position_type: PositionType::Absolute,
                                left: Val::Px(70.0),
                                top: Val::Px(10.0),
                                width: Val::Px(16.0),
                                height: Val::Px(16.0),
                                ..default()
                            },
                        ))
                        .id();
                });
        })
        .id();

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
    let vig_tex = images.add(crate::ui::vignette_image(128));
    let flash = commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                top: Val::Px(0.0),
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                ..default()
            },
            ImageNode::new(vig_tex).with_color(Color::NONE).with_mode(NodeImageMode::Stretch),
            BackgroundColor(Color::NONE),
            GlobalZIndex(crate::ui::Z_FLASH),
            Pickable::IGNORE,
            DespawnOnExit(crate::AppState::Playing),
        ))
        .id();
    let edge_nodes = [
        Node { position_type: PositionType::Absolute, left: Val::Px(0.0), top: Val::Px(0.0), width: Val::Percent(14.0), height: Val::Percent(100.0), ..default() },
        Node { position_type: PositionType::Absolute, right: Val::Px(0.0), top: Val::Px(0.0), width: Val::Percent(14.0), height: Val::Percent(100.0), ..default() },
        Node { position_type: PositionType::Absolute, left: Val::Px(0.0), top: Val::Px(0.0), width: Val::Percent(100.0), height: Val::Percent(14.0), ..default() },
        Node { position_type: PositionType::Absolute, left: Val::Px(0.0), bottom: Val::Px(0.0), width: Val::Percent(100.0), height: Val::Percent(14.0), ..default() },
    ];
    let mut threat_edges = [Entity::PLACEHOLDER; 4];
    for (side, node) in edge_nodes.into_iter().enumerate() {
        let tex = images.add(edge_glow_image(side));
        threat_edges[side] = commands
            .spawn((
                node,
                ImageNode::new(tex).with_color(Color::NONE).with_mode(NodeImageMode::Stretch),
                GlobalZIndex(crate::ui::Z_FLASH),
                Pickable::IGNORE,
            ))
            .id();
    }
    let mut screen_title = Entity::PLACEHOLDER;
    let mut screen_sub = Entity::PLACEHOLDER;
    let mut screen_close = Entity::PLACEHOLDER;
    let mut screen_footer = Entity::PLACEHOLDER;
    let mut pause_rows = [(Entity::PLACEHOLDER, Entity::PLACEHOLDER, Entity::PLACEHOLDER, Entity::PLACEHOLDER); MAX_PAUSE_ROWS];
    let screen = commands
        .spawn((Node { display: Display::None, ..whole() }, scrim_bg(), GlobalZIndex(crate::ui::Z_PLAY_MODAL), DespawnOnExit(crate::AppState::Playing)))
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

    let mut actions = [(Entity::PLACEHOLDER, Entity::PLACEHOLDER, Entity::PLACEHOLDER, Entity::PLACEHOLDER, Entity::PLACEHOLDER); MAX_ACTION_PROMPTS];
    let prompt_layer = commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                right: Val::Px(0.0),
                top: Val::Px(0.0),
                bottom: Val::Px(0.0),
                ..default()
            },
            GlobalZIndex(crate::ui::Z_HUD),
            HudBlock,
            Pickable::IGNORE,
            DespawnOnExit(crate::AppState::Playing),
        ))
        .with_children(|layer| {
            for (idx, slot) in actions.iter_mut().enumerate() {
                let mut cap_e = Entity::PLACEHOLDER;
                let mut k_e = Entity::PLACEHOLDER;
                let mut ic_e = Entity::PLACEHOLDER;
                let mut h_e = Entity::PLACEHOLDER;
                let r_e = layer
                    .spawn((
                        Node {
                            position_type: PositionType::Absolute,
                            left: Val::Px(0.0),
                            top: Val::Px(0.0),
                            flex_direction: FlexDirection::Row,
                            column_gap: Val::Px(6.0),
                            align_items: AlignItems::Center,
                            padding: UiRect::axes(Val::Px(7.0), Val::Px(3.5)),
                            border: UiRect::all(Val::Px(1.0)),
                            border_radius: BorderRadius::all(Val::Px(RADIUS_PILL)),
                            display: Display::None,
                            ..default()
                        },
                        BackgroundColor(Color::srgba_u8(10, 14, 22, 188)),
                        BorderColor::all(Color::srgba_u8(140, 162, 192, 72)),
                        ActionRow(idx),
                    ))
                    .with_children(|row| {
                        (cap_e, k_e) = spawn_keycap(row, &fonts, (fs - 2.0).max(11.0), "", COL_ACCENT);
                        ic_e = row
                            .spawn((
                                ImageNode::new(fonts.icon("paw").unwrap_or_default()).with_color(COL_ACCENT),
                                Node { width: Val::Px(13.0), height: Val::Px(13.0), flex_shrink: 0.0, ..default() },
                            ))
                            .id();
                        h_e = row
                            .spawn((
                                Text::new(""),
                                fonts.font_regular((fs - 0.5).max(12.0)),
                                TextColor(text_color(u)),
                                Node { flex_shrink: 1.0, ..default() },
                            ))
                            .id();
                    })
                    .id();
                *slot = (r_e, cap_e, k_e, ic_e, h_e);
            }
        })
        .id();

    let mut kingdom_sub = Entity::PLACEHOLDER;
    let mut player_banner = Entity::PLACEHOLDER;
    let mut char_name = Entity::PLACEHOLDER;
    let mut char_rank_pill = Entity::PLACEHOLDER;
    let mut char_rank_text = Entity::PLACEHOLDER;
    let mut char_meta = Entity::PLACEHOLDER;
    let mut player_banner_text = Entity::PLACEHOLDER;
    let mut skill_bars = [(Entity::PLACEHOLDER, Entity::PLACEHOLDER, Entity::PLACEHOLDER); 7];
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
            DespawnOnExit(crate::AppState::Playing),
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
                kingdom_sub = hdr.spawn((Text::new("Discovered kingdoms"), fonts.font_regular((fs - 2.5).max(10.5)), TextColor(COL_MUTED))).id();
            });
            player_banner = kp
                .spawn((
                    Node {
                        flex_direction: FlexDirection::Column,
                        row_gap: Val::Px(4.0),
                        padding: UiRect::axes(Val::Px(9.0), Val::Px(7.0)),
                        border: UiRect::all(Val::Px(1.0)),
                        border_radius: BorderRadius::all(Val::Px(6.0)),
                        display: Display::None,
                        ..default()
                    },
                    BackgroundColor(Color::srgba_u8(20, 32, 48, 216)),
                    BorderColor::all(Color::srgba_u8(116, 184, 248, 96)),
                ))
                .with_children(|pb| {
                    pb.spawn(Node {
                        flex_direction: FlexDirection::Row,
                        justify_content: JustifyContent::SpaceBetween,
                        align_items: AlignItems::Center,
                        column_gap: Val::Px(6.0),
                        ..default()
                    })
                    .with_children(|row| {
                        char_name = row.spawn((Text::new(""), fonts.font_bold((fs - 0.5).max(12.0)), TextColor(text_color(u)))).id();
                        char_rank_pill = row
                            .spawn((
                                Node {
                                    padding: UiRect::axes(Val::Px(6.0), Val::Px(1.5)),
                                    border_radius: BorderRadius::all(Val::Px(RADIUS_PILL)),
                                    ..default()
                                },
                                BackgroundColor(Color::srgba_u8(34, 62, 92, 220)),
                            ))
                            .with_children(|rp| {
                                char_rank_text = rp.spawn((Text::new(""), fonts.font_bold((fs - 3.5).max(9.5)), TextColor(COL_ACCENT))).id();
                            })
                            .id();
                    });
                    char_meta = pb.spawn((Text::new(""), fonts.font_regular((fs - 2.5).max(10.5)), TextColor(COL_MUTED))).id();
                    player_banner_text = pb.spawn((Text::new(""), fonts.font_regular((fs - 2.0).max(11.0)), TextColor(Color::srgb_u8(210, 222, 238)))).id();
                    pb.spawn((
                        Node {
                            flex_direction: FlexDirection::Column,
                            row_gap: Val::Px(3.0),
                            margin: UiRect::top(Val::Px(3.0)),
                            padding: UiRect::top(Val::Px(5.0)),
                            border: UiRect::top(Val::Px(1.0)),
                            ..default()
                        },
                        BorderColor::all(COL_DIVIDER),
                    ))
                    .with_children(|sk_box| {
                        let sk_fs = (fs - 3.2).max(10.0);
                        for (idx, skill) in sim::skills::Skill::ALL.into_iter().enumerate() {
                            let mut cap_e = Entity::PLACEHOLDER;
                            let mut val_e = Entity::PLACEHOLDER;
                            let mut txt_e = Entity::PLACEHOLDER;
                            sk_box
                                .spawn(Node {
                                    flex_direction: FlexDirection::Row,
                                    align_items: AlignItems::Center,
                                    column_gap: Val::Px(6.0),
                                    ..default()
                                })
                                .with_children(|row| {
                                    row.spawn((
                                        Text::new(skill.label()),
                                        fonts.font_regular(sk_fs),
                                        TextColor(Color::srgb_u8(186, 198, 214)),
                                        Node { width: Val::Px(74.0), flex_shrink: 0.0, ..default() },
                                    ));
                                    row.spawn((
                                        Node {
                                            flex_grow: 1.0,
                                            height: Val::Px(6.0),
                                            border_radius: BorderRadius::MAX,
                                            overflow: Overflow::clip(),
                                            ..default()
                                        },
                                        BackgroundColor(Color::srgba_u8(26, 34, 46, 230)),
                                    ))
                                    .with_children(|tr| {
                                        cap_e = tr
                                            .spawn((
                                                Node {
                                                    position_type: PositionType::Absolute,
                                                    left: Val::Px(0.0),
                                                    top: Val::Px(0.0),
                                                    width: Val::Percent(80.0),
                                                    height: Val::Percent(100.0),
                                                    border_radius: BorderRadius::MAX,
                                                    ..default()
                                                },
                                                BackgroundColor(Color::srgba_u8(62, 76, 98, 170)),
                                            ))
                                            .id();
                                        val_e = tr
                                            .spawn((
                                                Node {
                                                    position_type: PositionType::Absolute,
                                                    left: Val::Px(0.0),
                                                    top: Val::Px(0.0),
                                                    width: Val::Percent(25.0),
                                                    height: Val::Percent(100.0),
                                                    border_radius: BorderRadius::MAX,
                                                    ..default()
                                                },
                                                BackgroundColor(skill_bar_color(skill)),
                                            ))
                                            .id();
                                    });
                                    txt_e = row
                                        .spawn((
                                            Text::new("0/0"),
                                            fonts.font_bold(sk_fs),
                                            TextColor(text_color(u)),
                                            Node { width: Val::Px(40.0), flex_shrink: 0.0, ..default() },
                                        ))
                                        .id();
                                });
                            skill_bars[idx] = (cap_e, val_e, txt_e);
                        }
                    });
                })
                .id();
            for slot_idx in 0..MAX_KINGDOM_SLOTS {
                let mut swatch = Entity::PLACEHOLDER;
                let mut name = Entity::PLACEHOLDER;
                let mut you_pill = Entity::PLACEHOLDER;
                let mut dip_pill = Entity::PLACEHOLDER;
                let mut dip_text = Entity::PLACEHOLDER;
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
                kingdom_slots.push(KingdomSlotEntities { card, swatch, name, you_pill, dip_pill, dip_text, stats, actions_row, action_btns });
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

    let mut tactical_summary = Entity::PLACEHOLDER;
    let mut band_group_btns = [(Entity::PLACEHOLDER, Entity::PLACEHOLDER, Entity::PLACEHOLDER); 3];
    let mut band_move_btns = [(Entity::PLACEHOLDER, Entity::PLACEHOLDER, Entity::PLACEHOLDER); 8];
    let mut band_form_key = Entity::PLACEHOLDER;
    let mut band_form_btns = [(Entity::PLACEHOLDER, Entity::PLACEHOLDER); 4];
    let mut band_stance_key = Entity::PLACEHOLDER;
    let mut band_stance_btns = [(Entity::PLACEHOLDER, Entity::PLACEHOLDER); 2];
    let chip_fs = (fs - 2.8).max(10.5);
    let key_fs = (fs - 3.5).max(9.5);
    let tactical_dock = commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: m,
                bottom: Val::Px(104.0),
                width: Val::Px(404.0),
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(5.0),
                padding: UiRect::axes(Val::Px(10.0), Val::Px(8.0)),
                border: b,
                border_radius: BorderRadius::all(Val::Px(RADIUS_CARD)),
                display: Display::None,
                ..default()
            },
            card_border(u),
            panel_bg(u),
            GlobalZIndex(crate::ui::Z_HUD),
            HudBlock,
            DespawnOnExit(crate::AppState::Playing),
        ))
        .with_children(|dock| {
            dock.spawn(Node {
                flex_direction: FlexDirection::Row,
                justify_content: JustifyContent::SpaceBetween,
                align_items: AlignItems::Center,
                column_gap: Val::Px(8.0),
                ..default()
            })
            .with_children(|hdr| {
                hdr.spawn((Text::new("PARTY COMMANDS · Esc closes"), fonts.font_bold(key_fs + 0.5), TextColor(COL_ACCENT)));
                tactical_summary = hdr.spawn((Text::new(""), fonts.font_regular(key_fs + 0.5), TextColor(COL_MUTED))).id();
            });
            dock.spawn(Node {
                flex_direction: FlexDirection::Row,
                column_gap: Val::Px(5.0),
                ..default()
            })
            .with_children(|gr| {
                for (idx, grp) in sim::kingdom::PartyGroup::ALL.into_iter().enumerate() {
                    let mut ke = Entity::PLACEHOLDER;
                    let mut le = Entity::PLACEHOLDER;
                    let dot_col = match grp {
                        sim::kingdom::PartyGroup::All => COL_ACCENT,
                        sim::kingdom::PartyGroup::Heavy => COL_WARN,
                        sim::kingdom::PartyGroup::Agile => Color::srgb_u8(110, 210, 255),
                    };
                    let be = gr
                        .spawn((
                            Node {
                                flex_grow: 1.0,
                                flex_direction: FlexDirection::Row,
                                justify_content: JustifyContent::Center,
                                align_items: AlignItems::Center,
                                column_gap: Val::Px(5.0),
                                padding: UiRect::axes(Val::Px(6.0), Val::Px(3.0)),
                                border: UiRect::all(Val::Px(1.0)),
                                border_radius: BorderRadius::all(Val::Px(RADIUS_PILL)),
                                ..default()
                            },
                            BackgroundColor(Color::srgba_u8(22, 30, 42, 220)),
                            BorderColor::all(Color::srgba_u8(90, 108, 134, 90)),
                            BandGroupBtn(grp),
                        ))
                        .with_children(|c| {
                            ke = c.spawn((Text::new(""), fonts.font_bold(key_fs), TextColor(dot_col))).id();
                            le = c.spawn((Text::new(grp.label()), fonts.font_bold(chip_fs), TextColor(text_color(u)))).id();
                        })
                        .id();
                    band_group_btns[idx] = (be, ke, le);
                }
            });
            dock.spawn(Node {
                flex_direction: FlexDirection::Row,
                flex_wrap: FlexWrap::Wrap,
                column_gap: Val::Px(4.0),
                row_gap: Val::Px(4.0),
                ..default()
            })
            .with_children(|mv| {
                for (idx, spec) in BAND_MOVE_SPECS.iter().enumerate() {
                    let mut ke = Entity::PLACEHOLDER;
                    let mut le = Entity::PLACEHOLDER;
                    let be = mv
                        .spawn((
                            Node {
                                width: Val::Px(92.0),
                                flex_direction: FlexDirection::Row,
                                justify_content: JustifyContent::Center,
                                align_items: AlignItems::Center,
                                column_gap: Val::Px(4.0),
                                padding: UiRect::axes(Val::Px(4.0), Val::Px(3.0)),
                                border: UiRect::all(Val::Px(1.0)),
                                border_radius: BorderRadius::all(Val::Px(RADIUS_PILL)),
                                ..default()
                            },
                            BackgroundColor(Color::srgba_u8(20, 27, 38, 215)),
                            BorderColor::all(Color::srgba_u8(84, 102, 128, 85)),
                            BandMoveBtn(idx),
                        ))
                        .with_children(|c| {
                            ke = c.spawn((Text::new(""), fonts.font_bold(key_fs), TextColor(COL_ACCENT))).id();
                            le = c.spawn((Text::new(spec.short), fonts.font_regular(chip_fs), TextColor(text_color(u)))).id();
                        })
                        .id();
                    band_move_btns[idx] = (be, ke, le);
                }
            });
            dock.spawn((
                Node {
                    flex_direction: FlexDirection::Row,
                    justify_content: JustifyContent::SpaceBetween,
                    align_items: AlignItems::Center,
                    column_gap: Val::Px(6.0),
                    padding: UiRect::top(Val::Px(5.0)),
                    border: UiRect::top(Val::Px(1.0)),
                    ..default()
                },
                BorderColor::all(COL_DIVIDER),
            ))
            .with_children(|bot| {
                bot.spawn(Node {
                    flex_direction: FlexDirection::Row,
                    align_items: AlignItems::Center,
                    column_gap: Val::Px(3.0),
                    ..default()
                })
                .with_children(|fg| {
                    band_form_key = fg.spawn((Text::new(";"), fonts.font_bold(key_fs), TextColor(COL_ACCENT))).id();
                    for (idx, form) in sim::kingdom::Formation::ALL.into_iter().enumerate() {
                        let mut le = Entity::PLACEHOLDER;
                        let be = fg
                            .spawn((
                                Node {
                                    padding: UiRect::axes(Val::Px(6.0), Val::Px(2.0)),
                                    border: UiRect::all(Val::Px(1.0)),
                                    border_radius: BorderRadius::all(Val::Px(RADIUS_PILL)),
                                    ..default()
                                },
                                BackgroundColor(Color::srgba_u8(20, 27, 38, 215)),
                                BorderColor::all(Color::srgba_u8(84, 102, 128, 85)),
                                BandFormBtn(form),
                            ))
                            .with_children(|c| {
                                le = c.spawn((Text::new(form.label()), fonts.font_bold(key_fs + 0.5), TextColor(COL_MUTED))).id();
                            })
                            .id();
                        band_form_btns[idx] = (be, le);
                    }
                });
                bot.spawn(Node {
                    flex_direction: FlexDirection::Row,
                    align_items: AlignItems::Center,
                    column_gap: Val::Px(3.0),
                    ..default()
                })
                .with_children(|sg| {
                    band_stance_key = sg.spawn((Text::new("'"), fonts.font_bold(key_fs), TextColor(COL_ACCENT))).id();
                    for (idx, st) in sim::kingdom::Stance::ALL.into_iter().enumerate() {
                        let mut le = Entity::PLACEHOLDER;
                        let be = sg
                            .spawn((
                                Node {
                                    padding: UiRect::axes(Val::Px(6.0), Val::Px(2.0)),
                                    border: UiRect::all(Val::Px(1.0)),
                                    border_radius: BorderRadius::all(Val::Px(RADIUS_PILL)),
                                    ..default()
                                },
                                BackgroundColor(Color::srgba_u8(20, 27, 38, 215)),
                                BorderColor::all(Color::srgba_u8(84, 102, 128, 85)),
                                BandStanceBtn(st),
                            ))
                            .with_children(|c| {
                                le = c.spawn((Text::new(st.label()), fonts.font_bold(key_fs + 0.5), TextColor(COL_MUTED))).id();
                            })
                            .id();
                        band_stance_btns[idx] = (be, le);
                    }
                });
            });
        })
        .id();

    commands.insert_resource(OverlayHandles {
        vitals_root,
        subtitle_wrap,
        subtitle_pill,
        subtitle_text,
        vital_icons: vital_icons_e,
        trend_arrows,
        bar_tracks,
        bars,
        bar_trails,
        state_icons_row,
        sneak_icon,
        cargo,
        cargo_icon,
        cargo_text,
        suspicion_wrap,
        suspicion_arc,
        suspicion_eye,
        flash,
        threat_edges,
        screen,
        screen_title,
        screen_sub,
        screen_close,
        screen_footer,
        pause_rows,
        prompt_layer,
        actions,
        kingdom_panel,
        kingdom_sub,
        player_banner,
        char_name,
        char_rank_pill,
        char_rank_text,
        char_meta,
        player_banner_text,
        skill_bars,
        kingdom_slots,
        chronicle_block,
        chronicle_text,
        tactical_dock,
        tactical_summary,
        band_group_btns,
        band_move_btns,
        band_form_key,
        band_form_btns,
        band_stance_key,
        band_stance_btns,
    });
}
